use crate::ingestion::AppState;
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateOrganization {
    name: String,
    slug: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateProject {
    name: String,
    domain: Option<String>,
    platform: Option<String>,
    timezone: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CreatedApiKey {
    #[serde(flatten)]
    key: aster_storage::ApiKeyInfo,
    /// Returned only at creation time. Store it securely; Aster never stores it in plaintext.
    secret: String,
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    error: String,
}

enum ControlPlaneError {
    Unauthorized,
    Invalid(&'static str),
    Storage(aster_storage::StorageError),
}

impl From<aster_storage::StorageError> for ControlPlaneError {
    fn from(error: aster_storage::StorageError) -> Self {
        Self::Storage(error)
    }
}

impl IntoResponse for ControlPlaneError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "invalid admin token".to_owned()),
            Self::Invalid(message) => (StatusCode::BAD_REQUEST, message.to_owned()),
            Self::Storage(error) => {
                tracing::error!(%error, "control-plane request failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "control-plane request failed".to_owned(),
                )
            }
        };
        (status, Json(ErrorBody { error: message })).into_response()
    }
}

fn authorize(headers: &HeaderMap, expected: &str) -> Result<(), ControlPlaneError> {
    let supplied = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|value| !value.is_empty());

    if expected.is_empty() || supplied != Some(expected) {
        return Err(ControlPlaneError::Unauthorized);
    }
    Ok(())
}

pub async fn list_organizations(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<aster_storage::Organization>>, ControlPlaneError> {
    authorize(&headers, &state.admin_token)?;
    Ok(Json(state.postgres.list_organizations().await?))
}

pub async fn create_organization(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CreateOrganization>,
) -> Result<(StatusCode, Json<aster_storage::Organization>), ControlPlaneError> {
    authorize(&headers, &state.admin_token)?;
    let name = input.name.trim();
    let slug = input.slug.trim();
    if name.is_empty() || name.len() > 120 {
        return Err(ControlPlaneError::Invalid(
            "name must contain 1 to 120 bytes",
        ));
    }
    if slug.is_empty()
        || slug.len() > 63
        || !slug
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        || slug.starts_with('-')
        || slug.ends_with('-')
    {
        return Err(ControlPlaneError::Invalid(
            "slug must be 1-63 lowercase ASCII letters, digits or hyphens",
        ));
    }
    let organization = state.postgres.create_organization(name, slug).await?;
    Ok((StatusCode::CREATED, Json(organization)))
}

pub async fn list_projects(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(organization_id): Path<Uuid>,
) -> Result<Json<Vec<aster_storage::Project>>, ControlPlaneError> {
    authorize(&headers, &state.admin_token)?;
    Ok(Json(state.postgres.list_projects(organization_id).await?))
}

pub async fn create_project(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(organization_id): Path<Uuid>,
    Json(input): Json<CreateProject>,
) -> Result<(StatusCode, Json<aster_storage::Project>), ControlPlaneError> {
    authorize(&headers, &state.admin_token)?;
    let name = input.name.trim();
    let platform = input.platform.as_deref().unwrap_or("web");
    let timezone = input.timezone.as_deref().unwrap_or("UTC");
    let domain = input
        .domain
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if name.is_empty() || name.len() > 120 {
        return Err(ControlPlaneError::Invalid(
            "name must contain 1 to 120 bytes",
        ));
    }
    if !matches!(platform, "web" | "native" | "server") {
        return Err(ControlPlaneError::Invalid(
            "platform must be web, native or server",
        ));
    }
    if timezone.is_empty() || timezone.len() > 64 {
        return Err(ControlPlaneError::Invalid(
            "timezone must contain 1 to 64 bytes",
        ));
    }
    if domain.is_some_and(|value| value.len() > 253) {
        return Err(ControlPlaneError::Invalid(
            "domain must be at most 253 bytes",
        ));
    }
    let project = state
        .postgres
        .create_project(organization_id, name, domain, platform, timezone)
        .await?;
    Ok((StatusCode::CREATED, Json(project)))
}

pub async fn create_api_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<(StatusCode, Json<CreatedApiKey>), ControlPlaneError> {
    authorize(&headers, &state.admin_token)?;
    let secret = format!(
        "ast_live_{}{}",
        Uuid::new_v4().simple(),
        Uuid::new_v4().simple()
    );
    let key = state.postgres.create_api_key(project_id, &secret).await?;
    Ok((StatusCode::CREATED, Json(CreatedApiKey { key, secret })))
}

pub async fn revoke_api_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(key_id): Path<Uuid>,
) -> Result<StatusCode, ControlPlaneError> {
    authorize(&headers, &state.admin_token)?;
    if state.postgres.revoke_api_key(key_id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Ok(StatusCode::NOT_FOUND)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn organization_slug_policy_is_ascii_safe() {
        let valid = "my-product-2";
        assert!(
            valid
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        );
        assert!(
            !"My Product"
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        );
    }
}
