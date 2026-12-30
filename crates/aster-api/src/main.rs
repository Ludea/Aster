mod alerts;
mod analytics;
mod auth;
mod control_plane;
mod geoip;
mod ingestion;
mod mcp;
mod organizations;
mod search_console;

use analytics::{
    ai_traffic, analytics_settings, annotations, browsers, campaigns, channels, cities,
    contact_links, content_performance, countries, create_annotation, create_goal_definition,
    create_saved_funnel, create_saved_segment, create_share_link, delete_annotation,
    delete_goal_definition, delete_saved_funnel, delete_saved_segment, devices, entry_pages,
    exit_pages, file_downloads, form_submissions, funnel, funnel_comparison, goal_definitions,
    goals, journeys, list_share_links, new_returning_visitors, not_found_pages, operating_systems,
    outbound_links, properties, property_values, raw_events, realtime, regions, retention_cohorts,
    revoke_share_link, saved_funnels, saved_segments, scroll_depth, site_search, stats_query,
    summary, time_on_page, timeseries, top_events, top_pages, top_referrers,
    update_goal_definition, update_saved_funnel, update_saved_segment, url_query_parameters,
};
use anyhow::Context;
use aster_config::Settings;
use aster_core::ServiceHealth;
use aster_storage::{ClickHouseStore, DomainVerifier, PostgresStore};
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{DefaultBodyLimit, Request},
    http::{
        HeaderValue, Method, StatusCode, Uri,
        header::{AUTHORIZATION, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE},
    },
    middleware::Next,
    response::Response,
    routing::{delete, get, patch, post, put},
};
use control_plane::{
    bootstrap_organization_owner, create_api_key, create_goal, create_organization, create_project,
    get_project_alert_settings, get_project_internal_traffic_settings, list_api_keys, list_goals,
    list_organizations, list_projects, revoke_api_key, revoke_project_api_key, rotate_api_key,
    set_project_domain, update_project_alert_settings, update_project_internal_traffic_settings,
    update_project_timezone, verify_project_domain,
};
use geoip::GeoIpResolver;
use ingestion::{
    AppState, import_historical_events, ingest_events, ingestion_queue_metrics,
    ingestion_queue_metrics_by_project, list_failed_event_batches, replay_failed_event_batch,
    run_worker,
};
use ipnet::IpNet;
use mcp::handle as mcp_handler;
use search_console::{
    get_settings as get_search_console_settings, report as search_console_report,
    update_settings as update_search_console_settings,
};
use std::net::SocketAddr;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let settings = Settings::from_env().context("failed to load Aster configuration")?;

    let filter =
        EnvFilter::try_new(&settings.log_filter).unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let postgres = PostgresStore::connect(&settings.postgres_url)
        .await
        .context("could not connect to PostgreSQL")?;
    let clickhouse = ClickHouseStore::new(
        &settings.clickhouse_url,
        &settings.clickhouse_user,
        &settings.clickhouse_password,
    )
    .context("could not initialize ClickHouse HTTP client")?;

    let trusted_proxies = settings
        .trusted_proxies
        .iter()
        .map(|network| network.parse::<IpNet>())
        .collect::<Result<Vec<_>, _>>()
        .context("invalid CIDR in ASTER_TRUSTED_PROXIES")?;
    let geoip = settings
        .geoip_database
        .as_deref()
        .map(GeoIpResolver::open)
        .transpose()
        .context("could not open MaxMind GeoIP database")?;

    let domain_verifier = DomainVerifier::new().context("could not initialize DNS TXT verifier")?;
    let oidc_metadata = if let Some(oidc) = settings.oidc.as_ref() {
        Some(
            auth::discover_oidc_provider(oidc, &domain_verifier)
                .await
                .context("could not discover or validate the configured OIDC provider")?,
        )
    } else {
        None
    };
    if let Some(metadata) = &oidc_metadata {
        tracing::info!(issuer = %metadata.issuer, "OIDC provider discovery validated");
    }

    let state = AppState {
        postgres,
        clickhouse,
        admin_token: settings.admin_token.clone(),
        domain_verifier,
        geoip,
        trusted_proxies,
        google_oauth_client_id: settings.google_oauth_client_id.clone(),
        google_oauth_client_secret: settings.google_oauth_client_secret.clone(),
        google_oauth_refresh_token: settings.google_oauth_refresh_token.clone(),
        email_api_key: settings.email_api_key.clone(),
        email_from: settings.email_from.clone(),
        allowed_origins: settings.cors_origins.clone(),
        oidc: settings.oidc.clone(),
        oidc_metadata,
    };

    let alert_state = state.clone();
    tokio::spawn(async move {
        alerts::run_worker(alert_state).await;
    });

    let ingestion_state = state.clone();
    tokio::spawn(async move {
        run_worker(ingestion_state).await;
    });

    let allowed_origins = settings
        .cors_origins
        .iter()
        .map(|origin| {
            origin
                .parse::<HeaderValue>()
                .with_context(|| format!("invalid origin in ASTER_CORS_ORIGINS: {origin}"))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;

    let cors = if allowed_origins.is_empty() {
        CorsLayer::new()
    } else {
        CorsLayer::new()
            .allow_origin(AllowOrigin::list(allowed_origins))
            .allow_credentials(true)
            .allow_methods([
                Method::GET,
                Method::POST,
                Method::PUT,
                Method::PATCH,
                Method::DELETE,
                Method::OPTIONS,
            ])
            .allow_headers([
                AUTHORIZATION,
                CONTENT_TYPE,
                axum::http::HeaderName::from_static("x-aster-project-id"),
            ])
    };

    let app = Router::new()
        .route("/mcp", post(mcp_handler))
        .route("/health", get(health))
        .route("/api/v1/auth/oidc/login", get(auth::oidc_login))
        .route("/api/v1/auth/me", get(auth::oidc_me))
        .route("/api/v1/auth/oidc/callback", get(auth::oidc_callback))
        .route("/api/v1/auth/oidc/logout", post(auth::oidc_logout))
        .route("/api/v1/auth/sessions", get(auth::oidc_sessions))
        .route(
            "/api/v1/auth/security-events",
            get(auth::oidc_security_events),
        )
        .route(
            "/api/v1/auth/sessions/{session_id}",
            delete(auth::revoke_oidc_session),
        )
        .route(
            "/api/v1/organizations",
            post(organizations::create_organization),
        )
        .route(
            "/api/v1/organizations/{organization_id}/projects",
            get(organizations::list_projects).post(organizations::create_project),
        )
        .route(
            "/api/v1/projects/{project_id}/timezone",
            put(organizations::update_project_timezone),
        )
        .route(
            "/api/v1/organizations/{organization_id}/members",
            get(organizations::list_members),
        )
        .route(
            "/api/v1/organizations/{organization_id}/audit-log",
            get(organizations::list_audit_log),
        )
        .route(
            "/api/v1/organizations/{organization_id}/invitations",
            get(organizations::list_invitations).post(organizations::create_invitation),
        )
        .route(
            "/api/v1/organizations/{organization_id}/invitations/{invitation_id}",
            delete(organizations::revoke_invitation),
        )
        .route(
            "/api/v1/organizations/{organization_id}/members/{user_id}",
            patch(organizations::update_member_role).delete(organizations::remove_member),
        )
        .route(
            "/api/v1/organizations/{organization_id}/transfer-ownership",
            post(organizations::transfer_ownership),
        )
        .route(
            "/api/v1/invitations/accept",
            post(organizations::accept_invitation),
        )
        .route("/api/v1/health", get(health))
        .route("/api/v2/query", post(stats_query))
        .route("/api/v1/events", post(ingest_events))
        .route(
            "/api/v1/admin/projects/{project_id}/import-events",
            post(import_historical_events),
        )
        .route(
            "/api/v1/admin/ingestion/queue",
            get(ingestion_queue_metrics),
        )
        .route(
            "/api/v1/admin/ingestion/projects",
            get(ingestion_queue_metrics_by_project),
        )
        .route(
            "/api/v1/admin/ingestion/failed",
            get(list_failed_event_batches),
        )
        .route(
            "/api/v1/admin/ingestion/failed/{batch_id}/replay",
            post(replay_failed_event_batch),
        )
        .route("/api/v1/analytics/settings", get(analytics_settings))
        .route(
            "/api/v1/analytics/search-console",
            get(search_console_report),
        )
        .route("/api/v1/analytics/raw-events", get(raw_events))
        .route("/api/v1/analytics/summary", get(summary))
        .route("/api/v1/analytics/realtime", get(realtime))
        .route("/api/v1/analytics/timeseries", get(timeseries))
        .route("/api/v1/analytics/top-pages", get(top_pages))
        .route(
            "/api/v1/analytics/retention-cohorts",
            get(retention_cohorts),
        )
        .route(
            "/api/v1/analytics/new-returning-visitors",
            get(new_returning_visitors),
        )
        .route("/api/v1/analytics/top-referrers", get(top_referrers))
        .route("/api/v1/analytics/top-events", get(top_events))
        .route("/api/v1/analytics/outbound-links", get(outbound_links))
        .route("/api/v1/analytics/file-downloads", get(file_downloads))
        .route("/api/v1/analytics/form-submissions", get(form_submissions))
        .route(
            "/api/v1/analytics/content-performance",
            get(content_performance),
        )
        .route("/api/v1/analytics/campaigns", get(campaigns))
        .route("/api/v1/analytics/channels", get(channels))
        .route("/api/v1/analytics/entry-pages", get(entry_pages))
        .route("/api/v1/analytics/exit-pages", get(exit_pages))
        .route("/api/v1/analytics/devices", get(devices))
        .route("/api/v1/analytics/browsers", get(browsers))
        .route(
            "/api/v1/analytics/operating-systems",
            get(operating_systems),
        )
        .route("/api/v1/analytics/countries", get(countries))
        .route("/api/v1/analytics/regions", get(regions))
        .route("/api/v1/analytics/cities", get(cities))
        .route("/api/v1/analytics/scroll-depth", get(scroll_depth))
        .route("/api/v1/analytics/time-on-page", get(time_on_page))
        .route("/api/v1/analytics/site-search", get(site_search))
        .route("/api/v1/analytics/contact-links", get(contact_links))
        .route("/api/v1/analytics/not-found-pages", get(not_found_pages))
        .route("/api/v1/analytics/query-params", get(url_query_parameters))
        .route("/api/v1/analytics/ai-traffic", get(ai_traffic))
        .route(
            "/api/v1/analytics/share-links",
            get(list_share_links).post(create_share_link),
        )
        .route(
            "/api/v1/analytics/share-links/{link_id}",
            delete(revoke_share_link),
        )
        .route(
            "/api/v1/analytics/annotations",
            get(annotations).post(create_annotation),
        )
        .route(
            "/api/v1/analytics/annotations/{annotation_id}",
            delete(delete_annotation),
        )
        .route(
            "/api/v1/analytics/segments",
            get(saved_segments).post(create_saved_segment),
        )
        .route(
            "/api/v1/analytics/funnels",
            get(saved_funnels).post(create_saved_funnel),
        )
        .route(
            "/api/v1/analytics/funnels/{funnel_id}",
            put(update_saved_funnel).delete(delete_saved_funnel),
        )
        .route(
            "/api/v1/analytics/segments/{segment_id}",
            put(update_saved_segment).delete(delete_saved_segment),
        )
        .route("/api/v1/analytics/properties", get(properties))
        .route("/api/v1/analytics/property-values", get(property_values))
        .route("/api/v1/analytics/goals", get(goals))
        .route(
            "/api/v1/analytics/goal-definitions",
            get(goal_definitions).post(create_goal_definition),
        )
        .route(
            "/api/v1/analytics/goal-definitions/{goal_id}",
            put(update_goal_definition).delete(delete_goal_definition),
        )
        .route("/api/v1/analytics/journeys", get(journeys))
        .route("/api/v1/analytics/funnel", get(funnel))
        .route("/api/v1/analytics/funnel/compare", get(funnel_comparison))
        .route(
            "/api/v1/admin/organizations",
            get(list_organizations).post(create_organization),
        )
        .route(
            "/api/v1/admin/organizations/{organization_id}/bootstrap-owner",
            post(bootstrap_organization_owner),
        )
        .route(
            "/api/v1/admin/organizations/{organization_id}/projects",
            get(list_projects).post(create_project),
        )
        .route(
            "/api/v1/admin/projects/{project_id}/keys",
            get(list_api_keys).post(create_api_key),
        )
        .route(
            "/api/v1/admin/projects/{project_id}/goals",
            get(list_goals).post(create_goal),
        )
        .route(
            "/api/v1/admin/projects/{project_id}/keys/{key_id}/rotate",
            post(rotate_api_key),
        )
        .route(
            "/api/v1/admin/projects/{project_id}/keys/{key_id}",
            delete(revoke_project_api_key),
        )
        .route("/api/v1/admin/keys/{key_id}/revoke", post(revoke_api_key))
        .route(
            "/api/v1/admin/projects/{project_id}/search-console",
            get(get_search_console_settings).put(update_search_console_settings),
        )
        .route(
            "/api/v1/admin/projects/{project_id}/alerts",
            get(get_project_alert_settings).put(update_project_alert_settings),
        )
        .route(
            "/api/v1/admin/projects/{project_id}/internal-traffic",
            get(get_project_internal_traffic_settings)
                .put(update_project_internal_traffic_settings),
        )
        .route(
            "/api/v1/admin/projects/{project_id}/timezone",
            put(update_project_timezone),
        )
        .route(
            "/api/v1/admin/projects/{project_id}/domain",
            put(set_project_domain),
        )
        .route(
            "/api/v1/admin/projects/{project_id}/domain/verify",
            post(verify_project_domain),
        )
        .layer(cors)
        .layer(DefaultBodyLimit::max(256 * 1024))
        .layer(axum::middleware::from_fn(auth::attach_request_uri))
        .layer(axum::middleware::from_fn(csv_export_middleware))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            auth::enforce_session_origin,
        ))
        .with_state(state);

    let address: SocketAddr = settings
        .bind_addr
        .parse()
        .with_context(|| format!("invalid bind address: {}", settings.bind_addr))?;
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .with_context(|| format!("could not bind API listener to {address}"))?;

    tracing::info!(%address, "Aster API listening");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .context("API server failed")?;

    Ok(())
}

/// Converts successful analytics JSON GET responses to downloadable CSV when
/// callers request `?format=csv`. The original handlers still enforce access
/// controls and apply all report filters.
async fn csv_export_middleware(request: Request, next: Next) -> Response {
    let is_get = request.method() == Method::GET;
    let path = request.uri().path();
    let is_analytics_get = is_get && path.starts_with("/api/v1/analytics/");
    let is_audit_log_get =
        is_get && path.starts_with("/api/v1/organizations/") && path.ends_with("/audit-log");
    let is_export_get = is_analytics_get || is_audit_log_get;
    let wants_csv = request.uri().query().is_some_and(|query| {
        url::form_urlencoded::parse(query.as_bytes())
            .any(|(key, value)| key == "format" && value.eq_ignore_ascii_case("csv"))
    });

    let mut request = request;
    if wants_csv {
        let path = request.uri().path().to_owned();
        let query = request.uri().query().unwrap_or_default();
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
            if key != "format" {
                serializer.append_pair(&key, &value);
            }
        }
        let remaining_query = serializer.finish();
        let uri = if remaining_query.is_empty() {
            path
        } else {
            format!("{path}?{remaining_query}")
        };
        if let Ok(uri) = uri.parse::<Uri>() {
            *request.uri_mut() = uri;
        }
    }

    let response = next.run(request).await;
    if !is_export_get || !wants_csv || !response.status().is_success() {
        return response;
    }

    let (mut parts, body) = response.into_parts();
    let bytes = match to_bytes(body, usize::MAX).await {
        Ok(bytes) => bytes,
        Err(_) => {
            parts.status = StatusCode::INTERNAL_SERVER_ERROR;
            return Response::from_parts(parts, Body::empty());
        }
    };
    let value: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => return Response::from_parts(parts, Body::from(bytes)),
    };
    let Some(csv) = analytics_json_to_csv(&value) else {
        return Response::from_parts(parts, Body::from(bytes));
    };

    parts.headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    let filename = if is_audit_log_get {
        "attachment; filename=aster-audit-log.csv"
    } else {
        "attachment; filename=aster-analytics.csv"
    };
    parts
        .headers
        .insert(CONTENT_DISPOSITION, HeaderValue::from_static(filename));
    parts.headers.remove(CONTENT_LENGTH);
    Response::from_parts(parts, Body::from(csv))
}

/// Converts row arrays and single-object summaries into RFC 4180-style CSV.
fn analytics_json_to_csv(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::Array(items) => {
            if items.is_empty() {
                return Some(String::new());
            }
            let rows = items
                .iter()
                .map(|item| item.as_object())
                .collect::<Option<Vec<_>>>()?;
            let mut headers = Vec::<String>::new();
            for row in &rows {
                for key in row.keys() {
                    if !headers.contains(key) {
                        headers.push(key.clone());
                    }
                }
            }
            let mut output = csv_encode_row(headers.clone());
            for row in rows {
                let cells = headers
                    .iter()
                    .map(|header| row.get(header).map(csv_cell).unwrap_or_default())
                    .collect();
                output.push_str(&csv_encode_row(cells));
            }
            Some(output)
        }
        serde_json::Value::Object(object) => {
            let headers = object.keys().cloned().collect::<Vec<_>>();
            let cells = object.values().map(csv_cell).collect::<Vec<_>>();
            Some(format!(
                "{}{}",
                csv_encode_row(headers),
                csv_encode_row(cells)
            ))
        }
        _ => None,
    }
}

fn csv_cell(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Null => String::new(),
        serde_json::Value::String(value) => {
            let formula = value.trim_start_matches(|character: char| {
                matches!(character, ' ' | '\t' | '\r' | '\n')
            });
            if formula.starts_with(['=', '+', '-', '@']) {
                format!("'{value}")
            } else {
                value.clone()
            }
        }
        value => value.to_string(),
    }
}

fn csv_encode_row(fields: Vec<String>) -> String {
    let encoded = fields
        .iter()
        .map(|field| {
            if field
                .chars()
                .any(|character| matches!(character, ',' | '"' | '\n' | '\r'))
            {
                format!("\"{}\"", field.replace('"', "\"\""))
            } else {
                field.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(",");
    format!("{encoded}\r\n")
}

async fn health() -> Json<ServiceHealth> {
    Json(ServiceHealth::api())
}

#[cfg(not(target_os = "wasi"))]
async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("shutdown signal received");
}

#[cfg(target_os = "wasi")]
async fn shutdown_signal() {
    // WASI components are stopped by their host; there is no Ctrl-C signal API.
    std::future::pending::<()>().await;
}

#[cfg(test)]
mod csv_export_tests {
    use super::analytics_json_to_csv;
    use serde_json::json;

    #[test]
    fn exports_report_rows_with_union_of_columns() {
        let value = json!([
            {"page": "/home", "visitors": 12},
            {"page": "/pricing", "pageviews": 20}
        ]);
        assert_eq!(
            analytics_json_to_csv(&value).as_deref(),
            Some("page,visitors,pageviews\r\n/home,12,\r\n/pricing,,20\r\n")
        );
    }

    #[test]
    fn escapes_csv_delimiters_quotes_and_newlines() {
        let value = json!([{"label": "hello, \"world\"\nnext"}]);
        assert_eq!(
            analytics_json_to_csv(&value).as_deref(),
            Some("label\r\n\"hello, \"\"world\"\"\nnext\"\r\n")
        );
    }

    #[test]
    fn neutralizes_spreadsheet_formulas_in_untrusted_text() {
        let value = json!([
            {"campaign": "=HYPERLINK(\"https://example.invalid\",\"click\")"},
            {"campaign": "  +SUM(1,2)"},
            {"count": -12}
        ]);
        let csv = analytics_json_to_csv(&value).expect("row array should export");
        assert!(csv.contains("\"'=HYPERLINK("));
        assert!(csv.contains("\"'  +SUM(1,2)\""));
        assert!(csv.ends_with(",-12\r\n"));
    }

    #[test]
    fn exports_summary_objects_and_empty_reports() {
        assert_eq!(
            analytics_json_to_csv(&json!({"visitors": 12, "bounce_rate": 40})).as_deref(),
            Some("bounce_rate,visitors\r\n40,12\r\n")
        );
        assert_eq!(analytics_json_to_csv(&json!([])).as_deref(), Some(""));
    }
}
