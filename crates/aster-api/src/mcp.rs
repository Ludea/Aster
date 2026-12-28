use crate::{
    analytics::{self, AnalyticsQuery},
    ingestion::AppState,
    search_console::{self, SearchConsoleQuery},
};
use axum::{
    Json,
    extract::{Query, State},
    http::{
        HeaderMap, StatusCode,
        header::{ACCEPT, ORIGIN},
    },
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};

const LEGACY_PROTOCOL_VERSION: &str = "2025-11-25";
const CURRENT_PROTOCOL_VERSION: &str = "2026-07-28";
const SERVER_NAME: &str = "aster-analytics";
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

pub async fn handle(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(message): Json<Value>,
) -> Response {
    if !valid_origin(&state.allowed_origins, &headers) {
        return StatusCode::FORBIDDEN.into_response();
    }

    let id = message.get("id").cloned();
    let method = message
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0") || method.is_empty() {
        return rpc_error(
            StatusCode::BAD_REQUEST,
            id,
            -32600,
            "Invalid JSON-RPC request",
        );
    }

    let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
    if let Some(version) = headers
        .get("MCP-Protocol-Version")
        .and_then(|value| value.to_str().ok())
        && version != LEGACY_PROTOCOL_VERSION
        && version != CURRENT_PROTOCOL_VERSION
    {
        return rpc_error_with_data(
            StatusCode::BAD_REQUEST,
            id,
            -32022,
            "Unsupported protocol version",
            json!({
                "supported": [CURRENT_PROTOCOL_VERSION, LEGACY_PROTOCOL_VERSION],
                "requested": version
            }),
        );
    }
    if let Err((status, code, error)) = validate_protocol(&headers, method, &params) {
        return rpc_error(status, id, code, &error);
    }

    if id.is_none() {
        return StatusCode::ACCEPTED.into_response();
    }

    match method {
        "initialize" => Json(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": LEGACY_PROTOCOL_VERSION,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": SERVER_NAME, "version": SERVER_VERSION }
            }
        }))
        .into_response(),
        "notifications/initialized" | "notifications/cancelled" => {
            StatusCode::ACCEPTED.into_response()
        }
        "ping" => rpc_result(id, json!({})),
        "server/discover" => rpc_result(
            id,
            json!({
                "supportedVersions": [CURRENT_PROTOCOL_VERSION, LEGACY_PROTOCOL_VERSION],
                "capabilities": { "tools": { "listChanged": false } },
                "_meta": {
                    "io.modelcontextprotocol/serverInfo": {
                        "name": SERVER_NAME,
                        "version": SERVER_VERSION
                    }
                },
                "instructions": "Use the read-only analytics tools to answer questions about the authenticated project. Supply inclusive date ranges when comparing periods.",
                "ttlMs": 300000,
                "cacheScope": "public"
            }),
        ),
        "tools/list" => {
            if analytics::authenticate_project(&state, &headers)
                .await
                .is_err()
            {
                return rpc_error(
                    StatusCode::UNAUTHORIZED,
                    id,
                    -32001,
                    "A valid project read key is required",
                );
            }
            rpc_result(
                id,
                json!({
                    "tools": tools(),
                    "_meta": {
                        "io.modelcontextprotocol/serverInfo": {
                            "name": SERVER_NAME,
                            "version": SERVER_VERSION
                        }
                    },
                    "ttlMs": 300000,
                    "cacheScope": "private"
                }),
            )
        }
        "tools/call" => {
            if analytics::authenticate_project(&state, &headers)
                .await
                .is_err()
            {
                return rpc_error(
                    StatusCode::UNAUTHORIZED,
                    id,
                    -32001,
                    "A valid project read key is required",
                );
            }
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match execute_tool(name, arguments, state, headers).await {
                Ok(data) => rpc_result(
                    id,
                    json!({
                        "content": [{ "type": "text", "text": serde_json::to_string(&data).unwrap_or_default() }],
                        "structuredContent": data,
                        "isError": false
                    }),
                ),
                Err(error) => rpc_result(
                    id,
                    json!({
                        "content": [{ "type": "text", "text": error }],
                        "isError": true
                    }),
                ),
            }
        }
        _ => rpc_error(StatusCode::NOT_FOUND, id, -32601, "Method not found"),
    }
}

fn valid_origin(allowed_origins: &[String], headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(ORIGIN) else {
        return true;
    };
    let Ok(origin) = origin.to_str() else {
        return false;
    };
    allowed_origins.iter().any(|allowed| allowed == origin)
}

fn validate_protocol(
    headers: &HeaderMap,
    method: &str,
    params: &Value,
) -> Result<(), (StatusCode, i32, String)> {
    let version = headers
        .get("MCP-Protocol-Version")
        .and_then(|value| value.to_str().ok());

    match version {
        Some(LEGACY_PROTOCOL_VERSION) => Ok(()),
        Some(CURRENT_PROTOCOL_VERSION) => {
            let metadata_version = params
                .get("_meta")
                .and_then(|meta| meta.get("io.modelcontextprotocol/protocolVersion"))
                .and_then(Value::as_str);
            if metadata_version != Some(CURRENT_PROTOCOL_VERSION) {
                return Err((
                    StatusCode::BAD_REQUEST,
                    -32020,
                    "MCP-Protocol-Version does not match request metadata".to_owned(),
                ));
            }
            if params
                .get("_meta")
                .and_then(|meta| meta.get("io.modelcontextprotocol/clientCapabilities"))
                .and_then(Value::as_object)
                .is_none()
            {
                return Err((
                    StatusCode::BAD_REQUEST,
                    -32602,
                    "Request metadata must include clientCapabilities".to_owned(),
                ));
            }
            let accept = headers
                .get(ACCEPT)
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default();
            if !accept.contains("application/json") || !accept.contains("text/event-stream") {
                return Err((
                    StatusCode::BAD_REQUEST,
                    -32020,
                    "Accept must include application/json and text/event-stream".to_owned(),
                ));
            }
            let method_header = headers
                .get("Mcp-Method")
                .and_then(|value| value.to_str().ok());
            if method_header != Some(method) {
                return Err((
                    StatusCode::BAD_REQUEST,
                    -32020,
                    "Mcp-Method does not match the JSON-RPC method".to_owned(),
                ));
            }
            if method == "tools/call" {
                let name = params.get("name").and_then(Value::as_str);
                let name_header = headers
                    .get("Mcp-Name")
                    .and_then(|value| value.to_str().ok());
                if name != name_header {
                    return Err((
                        StatusCode::BAD_REQUEST,
                        -32020,
                        "Mcp-Name does not match the requested tool".to_owned(),
                    ));
                }
            }
            Ok(())
        }
        None if method == "initialize" => Ok(()),
        _ => Err((
            StatusCode::BAD_REQUEST,
            -32600,
            format!(
                "Unsupported or missing MCP protocol version; supported versions: {LEGACY_PROTOCOL_VERSION}, {CURRENT_PROTOCOL_VERSION}"
            ),
        )),
    }
}

fn rpc_result(id: Option<Value>, result: Value) -> Response {
    Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })).into_response()
}

fn rpc_error_with_data(
    status: StatusCode,
    id: Option<Value>,
    code: i32,
    message: &str,
    data: Value,
) -> Response {
    (
        status,
        Json(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message, "data": data }
        })),
    )
        .into_response()
}

fn rpc_error(status: StatusCode, id: Option<Value>, code: i32, message: &str) -> Response {
    (
        status,
        Json(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message }
        })),
    )
        .into_response()
}

fn tools() -> Vec<Value> {
    let query_schema = json!({
        "type": "object",
        "properties": {
            "from": { "type": "string", "format": "date", "description": "Inclusive start date (YYYY-MM-DD)." },
            "to": { "type": "string", "format": "date", "description": "Inclusive end date (YYYY-MM-DD)." },
            "timezone": { "type": "string", "description": "IANA timezone, for example Europe/Paris." },
            "limit": { "type": "integer", "minimum": 1, "maximum": 50 },
            "offset": { "type": "integer", "minimum": 0, "maximum": 10000 },
            "device": { "type": "string" },
            "browser": { "type": "string" },
            "os": { "type": "string" },
            "source": { "type": "string" },
            "campaign": { "type": "string" },
            "pathname": { "type": "string" },
            "hostname": { "type": "string", "description": "Filter to an exact hostname, for example shop.example.com." },
            "property": { "type": "string" },
            "country": { "type": "string" },
            "region": { "type": "string" },
            "granularity": { "type": "string", "enum": ["day", "hour"] },
            "direction": { "type": "string", "enum": ["next", "previous"] },
            "depth": { "type": "integer", "minimum": 1, "maximum": 100 },
            "steps": { "type": "string", "description": "Comma-separated funnel steps." },
            "mode": { "type": "string", "enum": ["sequential", "flexible", "strict"] },
            "export_limit": { "type": "integer", "minimum": 1, "maximum": 1000 },
            "export_offset": { "type": "integer", "minimum": 0, "maximum": 100000 }
        },
        "additionalProperties": false
    });

    let search_console_schema = json!({
        "type": "object",
        "properties": {
            "from": { "type": "string", "format": "date" },
            "to": { "type": "string", "format": "date" },
            "dimension": { "type": "string", "enum": ["query", "page", "country", "device", "date", "searchAppearance"] },
            "limit": { "type": "integer", "minimum": 1, "maximum": 25000 },
            "start_row": { "type": "integer", "minimum": 0, "maximum": 250000 }
        },
        "additionalProperties": false
    });

    let definitions = [
        (
            "summary",
            "Get pageviews, unique visitors, sessions, bounce rate and average visit duration.",
        ),
        (
            "timeseries",
            "Get daily or hourly pageview and visitor trends.",
        ),
        (
            "realtime",
            "Get current active visitors, pageviews, top pages and top sources for the last five minutes.",
        ),
        (
            "top_pages",
            "Get the most viewed pages with visitors, visits and pageview share.",
        ),
        (
            "top_referrers",
            "Get the leading referrers with visitors, visits and pageview share.",
        ),
        (
            "top_events",
            "Get the most frequent event names and unique visitors.",
        ),
        ("campaigns", "Get UTM campaign performance."),
        ("channels", "Get acquisition channel performance."),
        (
            "goals",
            "Get configured goal conversions and revenue attribution.",
        ),
        (
            "funnel",
            "Analyze a sequence of two to eight page or event steps.",
        ),
        (
            "journeys",
            "Explore the next or previous pages and events in visitor journeys.",
        ),
        (
            "raw_events",
            "Export raw event records for a date range (maximum 1000 rows per request).",
        ),
        ("countries", "Get pageviews and visitors by country."),
        ("regions", "Get pageviews and visitors by region."),
        ("cities", "Get pageviews and visitors by city."),
        ("devices", "Get pageviews and visitors by device type."),
        ("browsers", "Get pageviews and visitors by browser."),
        (
            "operating_systems",
            "Get pageviews and visitors by operating system.",
        ),
        (
            "scroll_depth",
            "Get visitor engagement at 25%, 50%, 75% and 100% scroll milestones.",
        ),
        (
            "time_on_page",
            "Get total and average visible time on page by pathname.",
        ),
        ("ai_traffic", "Get traffic referrals from AI assistants."),
        ("properties", "Get custom event property breakdowns."),
        (
            "site_search",
            "Get on-site search terms and visitor counts.",
        ),
        (
            "entry_pages",
            "Get landing pages with bounce rate and visit duration.",
        ),
        (
            "exit_pages",
            "Get exit pages with bounce rate and visit duration.",
        ),
        ("not_found_pages", "Get 404 page reports."),
        ("outbound_links", "Get outbound link click reports."),
        ("file_downloads", "Get file download reports."),
        ("form_submissions", "Get form submission reports."),
        (
            "content_performance",
            "Get content impressions, clicks and click-through rates.",
        ),
        (
            "search_console",
            "Get Google Search Console queries, pages, countries or devices with clicks, impressions, CTR and average position.",
        ),
    ];

    definitions
        .into_iter()
        .map(|(name, description)| {
            json!({
                "name": name,
                "description": description,
                "annotations": {
                    "readOnlyHint": true,
                    "destructiveHint": false,
                    "idempotentHint": true,
                    "openWorldHint": false
                },
                "inputSchema": if name == "search_console" {
                    search_console_schema.clone()
                } else if name == "funnel" {
                    json!({
                        "type": "object",
                        "properties": query_schema["properties"],
                        "required": ["steps"],
                        "additionalProperties": false
                    })
                } else {
                    query_schema.clone()
                }
            })
        })
        .collect()
}

async fn execute_tool(
    name: &str,
    arguments: Value,
    state: AppState,
    headers: HeaderMap,
) -> Result<Value, String> {
    macro_rules! query_tool {
        ($endpoint:ident) => {{
            let query: AnalyticsQuery =
                serde_json::from_value(arguments.clone()).map_err(|error| error.to_string())?;
            let response =
                analytics::$endpoint(State(state.clone()), headers.clone(), Query(query))
                    .await
                    .map_err(|_| "Analytics query failed".to_owned())?;
            serde_json::to_value(response.0).map_err(|error| error.to_string())
        }};
    }

    match name {
        "summary" => query_tool!(summary),
        "timeseries" => query_tool!(timeseries),
        "top_pages" => query_tool!(top_pages),
        "top_referrers" => query_tool!(top_referrers),
        "top_events" => query_tool!(top_events),
        "campaigns" => query_tool!(campaigns),
        "channels" => query_tool!(channels),
        "goals" => query_tool!(goals),
        "funnel" => query_tool!(funnel),
        "journeys" => query_tool!(journeys),
        "raw_events" => query_tool!(raw_events),
        "countries" => query_tool!(countries),
        "regions" => query_tool!(regions),
        "cities" => query_tool!(cities),
        "devices" => query_tool!(devices),
        "browsers" => query_tool!(browsers),
        "operating_systems" => query_tool!(operating_systems),
        "scroll_depth" => query_tool!(scroll_depth),
        "time_on_page" => query_tool!(time_on_page),
        "ai_traffic" => query_tool!(ai_traffic),
        "properties" => query_tool!(properties),
        "site_search" => query_tool!(site_search),
        "entry_pages" => query_tool!(entry_pages),
        "exit_pages" => query_tool!(exit_pages),
        "not_found_pages" => query_tool!(not_found_pages),
        "outbound_links" => query_tool!(outbound_links),
        "file_downloads" => query_tool!(file_downloads),
        "form_submissions" => query_tool!(form_submissions),
        "content_performance" => query_tool!(content_performance),
        "search_console" => {
            let query: SearchConsoleQuery =
                serde_json::from_value(arguments).map_err(|error| error.to_string())?;
            let response = search_console::report(State(state), headers, Query(query))
                .await
                .map_err(|_| "Google Search Console query failed".to_owned())?;
            serde_json::to_value(response.0).map_err(|error| error.to_string())
        }
        "realtime" => {
            let response = analytics::realtime(State(state), headers)
                .await
                .map_err(|_| "Realtime analytics query failed".to_owned())?;
            serde_json::to_value(response.0).map_err(|error| error.to_string())
        }
        _ => Err(format!("Unknown Aster analytics tool: {name}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_are_read_only_and_expose_core_analytics_reports() {
        let definitions = tools();
        for expected in [
            "summary",
            "timeseries",
            "realtime",
            "goals",
            "funnel",
            "raw_events",
        ] {
            assert!(definitions.iter().any(|tool| tool["name"] == expected));
        }
        assert!(
            definitions
                .iter()
                .all(|tool| tool["name"].as_str().is_some_and(|name| {
                    !name.starts_with("create_")
                        && !name.starts_with("delete_")
                        && !name.starts_with("update_")
                }))
        );
    }

    #[test]
    fn current_protocol_requires_matching_metadata_and_method_headers() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "MCP-Protocol-Version",
            CURRENT_PROTOCOL_VERSION.parse().unwrap(),
        );
        headers.insert("Mcp-Method", "tools/list".parse().unwrap());
        headers.insert(
            ACCEPT,
            "application/json, text/event-stream".parse().unwrap(),
        );
        let params = json!({
            "_meta": {
                "io.modelcontextprotocol/protocolVersion": CURRENT_PROTOCOL_VERSION,
                "io.modelcontextprotocol/clientCapabilities": {}
            }
        });
        assert!(validate_protocol(&headers, "tools/list", &params).is_ok());
        assert!(validate_protocol(&headers, "tools/call", &params).is_err());
    }

    #[test]
    fn legacy_initialize_can_negotiate_without_protocol_header() {
        let headers = HeaderMap::new();
        assert!(validate_protocol(&headers, "initialize", &json!({})).is_ok());
        assert!(validate_protocol(&headers, "tools/list", &json!({})).is_err());
    }

    #[test]
    fn origins_are_restricted_to_the_configured_allowlist() {
        let mut headers = HeaderMap::new();
        headers.insert(ORIGIN, "https://dashboard.example".parse().unwrap());
        assert!(valid_origin(
            &["https://dashboard.example".to_owned()],
            &headers
        ));
        assert!(!valid_origin(&[], &headers));
    }
}
