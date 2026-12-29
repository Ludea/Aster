use crate::{auth::bearer_token, ingestion::AppState};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    response::{IntoResponse, Response},
};
use chrono::{Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::{Host, Url};
use uuid::Uuid;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateSearchConsoleSettings {
    site_url: String,
}

#[derive(Debug, Deserialize)]
pub struct SearchConsoleQuery {
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    dimension: Option<String>,
    limit: Option<u16>,
    start_row: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct GoogleTokenResponse {
    access_token: String,
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    error: String,
}

#[derive(Debug)]
pub(crate) enum SearchConsoleError {
    Unauthorized,
    Forbidden,
    Invalid(&'static str),
    NotConfigured,
    NotFound,
    Storage(aster_storage::StorageError),
    Upstream,
}

impl From<aster_storage::StorageError> for SearchConsoleError {
    fn from(error: aster_storage::StorageError) -> Self {
        Self::Storage(error)
    }
}

impl IntoResponse for SearchConsoleError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "invalid bearer token"),
            Self::Forbidden => (StatusCode::FORBIDDEN, "read-scoped project key required"),
            Self::Invalid(message) => (StatusCode::BAD_REQUEST, message),
            Self::NotConfigured => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Google Search Console integration is not configured",
            ),
            Self::NotFound => (
                StatusCode::NOT_FOUND,
                "Search Console property is not configured for this project",
            ),
            Self::Storage(error) => {
                tracing::error!(%error, "Search Console storage request failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Search Console request failed",
                )
            }
            Self::Upstream => (
                StatusCode::BAD_GATEWAY,
                "Google Search Console request failed",
            ),
        };
        (
            status,
            Json(ErrorBody {
                error: message.to_owned(),
            }),
        )
            .into_response()
    }
}

fn authorize_admin(headers: &HeaderMap, expected: &str) -> Result<(), SearchConsoleError> {
    let supplied = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|value| !value.is_empty());
    if expected.is_empty() || supplied != Some(expected) {
        return Err(SearchConsoleError::Unauthorized);
    }
    Ok(())
}

async fn authenticate_project(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<Uuid, SearchConsoleError> {
    if let Some(token) = bearer_token(headers) {
        if token.starts_with("ast_share_") {
            return state
                .postgres
                .authenticate_share_link(token)
                .await?
                .ok_or(SearchConsoleError::Unauthorized);
        }
        if let Some(key) = state.postgres.authenticate_api_key(token).await? {
            if key.scope != "read" {
                return Err(SearchConsoleError::Forbidden);
            }
            return Ok(key.project_id);
        }
        return state
            .postgres
            .authenticate_share_link(token)
            .await?
            .ok_or(SearchConsoleError::Unauthorized);
    }

    let user_id = crate::auth::authenticated_user_id(state, headers)
        .await?
        .ok_or(SearchConsoleError::Unauthorized)?;
    let project_id = headers
        .get("x-aster-project-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<Uuid>().ok())
        .ok_or(SearchConsoleError::Unauthorized)?;
    state
        .postgres
        .project_member_role(project_id, user_id)
        .await?
        .ok_or(SearchConsoleError::Forbidden)?;
    Ok(project_id)
}

fn validate_site_url(value: &str) -> Result<String, SearchConsoleError> {
    let value = value.trim();
    if value.is_empty() || value.len() > 2048 {
        return Err(SearchConsoleError::Invalid(
            "site_url must contain 1 to 2048 bytes",
        ));
    }
    if let Some(domain) = value.strip_prefix("sc-domain:") {
        if domain.is_empty()
            || domain
                .chars()
                .any(|character| matches!(character, '/' | ':' | '?' | '#' | '@' | ' '))
            || Host::parse(domain).is_err()
        {
            return Err(SearchConsoleError::Invalid(
                "site_url must be a valid sc-domain property or HTTP(S) URL-prefix property",
            ));
        }
        return Ok(format!("sc-domain:{domain}"));
    }
    let url = Url::parse(value).map_err(|_| {
        SearchConsoleError::Invalid(
            "site_url must be a valid sc-domain property or HTTP(S) URL-prefix property",
        )
    })?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(SearchConsoleError::Invalid(
            "site_url must be a valid sc-domain property or HTTP(S) URL-prefix property",
        ));
    }
    Ok(value.to_owned())
}

fn resolve_query(
    query: SearchConsoleQuery,
) -> Result<(NaiveDate, NaiveDate, String, u16, u32), SearchConsoleError> {
    let to = query
        .to
        .unwrap_or_else(|| Utc::now().date_naive() - Duration::days(3));
    let from = query.from.unwrap_or(to - Duration::days(27));
    if from > to {
        return Err(SearchConsoleError::Invalid("from must be on or before to"));
    }
    if to > Utc::now().date_naive() {
        return Err(SearchConsoleError::Invalid("to cannot be in the future"));
    }
    if to.signed_duration_since(from).num_days() > 480 {
        return Err(SearchConsoleError::Invalid(
            "Search Console date range cannot exceed 16 months",
        ));
    }
    let dimension = query.dimension.unwrap_or_else(|| "query".to_owned());
    if ![
        "query",
        "page",
        "country",
        "device",
        "date",
        "searchAppearance",
    ]
    .contains(&dimension.as_str())
    {
        return Err(SearchConsoleError::Invalid(
            "dimension must be query, page, country, device, date or searchAppearance",
        ));
    }
    let limit = query.limit.unwrap_or(100);
    if !(1..=25_000).contains(&limit) {
        return Err(SearchConsoleError::Invalid(
            "limit must be between 1 and 25000",
        ));
    }
    let start_row = query.start_row.unwrap_or(0);
    if start_row > 250_000 {
        return Err(SearchConsoleError::Invalid(
            "start_row cannot exceed 250000",
        ));
    }
    Ok((from, to, dimension, limit, start_row))
}

async fn access_token(state: &AppState) -> Result<String, SearchConsoleError> {
    let (Some(client_id), Some(client_secret), Some(refresh_token)) = (
        state.google_oauth_client_id.as_deref(),
        state.google_oauth_client_secret.as_deref(),
        state.google_oauth_refresh_token.as_deref(),
    ) else {
        return Err(SearchConsoleError::NotConfigured);
    };
    let form = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("client_id", client_id)
        .append_pair("client_secret", client_secret)
        .append_pair("refresh_token", refresh_token)
        .append_pair("grant_type", "refresh_token")
        .finish();
    let response = state
        .clickhouse
        .refresh_google_access_token(&form)
        .await
        .map_err(|error| {
            tracing::warn!(%error, "Google OAuth token refresh failed");
            SearchConsoleError::Upstream
        })?;
    serde_json::from_str::<GoogleTokenResponse>(&response)
        .map(|token| token.access_token)
        .map_err(|error| {
            tracing::warn!(%error, "Google OAuth token response was invalid");
            SearchConsoleError::Upstream
        })
}

async fn authorize_project_role(
    state: &AppState,
    headers: &HeaderMap,
    project_id: Uuid,
    write: bool,
) -> Result<Option<Uuid>, SearchConsoleError> {
    if authorize_admin(headers, &state.admin_token).is_ok() {
        return Ok(None);
    }

    if let Some(token) = bearer_token(headers) {
        let key = state
            .postgres
            .authenticate_api_key(token)
            .await?
            .ok_or(SearchConsoleError::Unauthorized)?;
        if key.project_id == project_id
            && (key.scope == "manage" || (!write && key.scope == "read"))
        {
            return Ok(None);
        }
        return Err(SearchConsoleError::Forbidden);
    }

    let user_id = crate::auth::authenticated_user_id(state, headers)
        .await?
        .ok_or(SearchConsoleError::Unauthorized)?;
    let role = state
        .postgres
        .project_member_role(project_id, user_id)
        .await?
        .ok_or(SearchConsoleError::Forbidden)?;
    if write && !matches!(role.as_str(), "owner" | "admin" | "editor") {
        return Err(SearchConsoleError::Forbidden);
    }
    Ok(Some(user_id))
}

pub async fn get_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Value>, SearchConsoleError> {
    authorize_project_role(&state, &headers, project_id, false).await?;
    let site_url = state
        .postgres
        .project_search_console_site_url(project_id)
        .await?;
    Ok(Json(
        json!({ "project_id": project_id, "site_url": site_url }),
    ))
}

pub async fn update_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(input): Json<UpdateSearchConsoleSettings>,
) -> Result<Json<Value>, SearchConsoleError> {
    let actor_user_id = authorize_project_role(&state, &headers, project_id, true).await?;
    let site_url = validate_site_url(&input.site_url)?;
    if !state.postgres.project_exists(project_id).await? {
        return Err(SearchConsoleError::NotFound);
    }
    let site_url = state
        .postgres
        .set_project_search_console_site_url(project_id, &site_url, actor_user_id)
        .await?;
    Ok(Json(
        json!({ "project_id": project_id, "site_url": site_url }),
    ))
}

pub async fn report(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SearchConsoleQuery>,
) -> Result<Json<Value>, SearchConsoleError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let site_url = state
        .postgres
        .project_search_console_site_url(project_id)
        .await?
        .ok_or(SearchConsoleError::NotFound)?;
    let (from, to, dimension, limit, start_row) = resolve_query(query)?;
    let token = access_token(&state).await?;
    let payload = json!({
        "startDate": from.format("%Y-%m-%d").to_string(),
        "endDate": to.format("%Y-%m-%d").to_string(),
        "dimensions": [dimension],
        "rowLimit": limit,
        "startRow": start_row,
        "dataState": "final"
    });
    let response = state
        .clickhouse
        .query_google_search_console(&token, &site_url, &payload)
        .await
        .map_err(|error| {
            tracing::warn!(%error, project_id = %project_id, "Google Search Console query failed");
            SearchConsoleError::Upstream
        })?;
    let data: Value = serde_json::from_str(&response).map_err(|error| {
        tracing::warn!(%error, "Google Search Console returned invalid JSON");
        SearchConsoleError::Upstream
    })?;
    Ok(Json(json!({
        "site_url": site_url,
        "from": from.format("%Y-%m-%d").to_string(),
        "to": to.format("%Y-%m-%d").to_string(),
        "dimension": dimension,
        "rows": data.get("rows").cloned().unwrap_or_else(|| json!([])),
        "row_count": data.get("rows").and_then(Value::as_array).map_or(0, Vec::len),
        "start_row": start_row,
        "limit": limit
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_search_console_properties() {
        assert_eq!(
            validate_site_url("sc-domain:example.com").unwrap(),
            "sc-domain:example.com"
        );
        assert_eq!(
            validate_site_url("https://example.com/").unwrap(),
            "https://example.com/"
        );
        for value in [
            "",
            "ftp://example.com",
            "https://user:pass@example.com",
            "https://example.com?q=x",
            "sc-domain:bad/path",
        ] {
            assert!(validate_site_url(value).is_err(), "{value}");
        }
    }

    #[test]
    fn validates_report_dimensions_and_limits() {
        let valid = SearchConsoleQuery {
            from: None,
            to: None,
            dimension: Some("page".into()),
            limit: Some(25),
            start_row: Some(10),
        };
        assert_eq!(resolve_query(valid).unwrap().2, "page");
        let invalid = SearchConsoleQuery {
            from: None,
            to: None,
            dimension: Some("email".into()),
            limit: None,
            start_row: None,
        };
        assert!(resolve_query(invalid).is_err());
    }
}
