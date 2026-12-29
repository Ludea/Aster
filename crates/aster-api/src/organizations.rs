use crate::ingestion::AppState;
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use chrono::{Duration, Utc};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use url::Url;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateInvitation {
    email: String,
    role: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptInvitation {
    invitation_id: Uuid,
    token: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateMemberRole {
    role: String,
}

#[derive(Debug)]
pub(crate) enum OrganizationApiError {
    Unauthorized,
    Forbidden,
    Invalid(&'static str),
    EmailUnavailable,
    Internal,
    Storage(aster_storage::StorageError),
}

impl From<aster_storage::StorageError> for OrganizationApiError {
    fn from(error: aster_storage::StorageError) -> Self {
        match error {
            aster_storage::StorageError::OrganizationAccess(_) => Self::Forbidden,
            other => Self::Storage(other),
        }
    }
}

impl IntoResponse for OrganizationApiError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "authentication required"),
            Self::Forbidden => (StatusCode::FORBIDDEN, "organization permission denied"),
            Self::Invalid(message) => (StatusCode::BAD_REQUEST, message),
            Self::EmailUnavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "invitation email is not configured",
            ),
            Self::Internal => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "organization operation failed",
            ),
            Self::Storage(error) => {
                tracing::error!(%error, "organization operation failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "organization operation failed",
                )
            }
        };
        (status, Json(serde_json::json!({"error": message}))).into_response()
    }
}

async fn require_user(
    state: &AppState,
    headers: &axum::http::HeaderMap,
) -> Result<Uuid, OrganizationApiError> {
    crate::auth::authenticated_user_id(state, headers)
        .await
        .map_err(OrganizationApiError::Storage)?
        .ok_or(OrganizationApiError::Unauthorized)
}

pub async fn list_members(
    State(state): State<AppState>,
    Path(organization_id): Path<Uuid>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Vec<aster_storage::OrganizationMembership>>, OrganizationApiError> {
    let actor = require_user(&state, &headers).await?;
    Ok(Json(
        state
            .postgres
            .list_organization_members(organization_id, actor)
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuditLogQuery {
    limit: Option<i64>,
    offset: Option<i64>,
    action: Option<String>,
    actor: Option<String>,
    from: Option<chrono::DateTime<chrono::Utc>>,
    to: Option<chrono::DateTime<chrono::Utc>>,
}

pub async fn list_audit_log(
    State(state): State<AppState>,
    Path(organization_id): Path<Uuid>,
    Query(query): Query<AuditLogQuery>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Vec<aster_storage::OrganizationAuditEvent>>, OrganizationApiError> {
    let actor_user_id = require_user(&state, &headers).await?;
    let limit = query.limit.unwrap_or(50);
    let offset = query.offset.unwrap_or(0);
    let action = query
        .action
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let actor_filter = query
        .actor
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if !(1..=100).contains(&limit) || offset < 0 {
        return Err(OrganizationApiError::Invalid(
            "limit must be between 1 and 100 and offset must be non-negative",
        ));
    }
    if action.is_some_and(|value| value.len() > 100)
        || actor_filter.is_some_and(|value| value.len() > 320)
    {
        return Err(OrganizationApiError::Invalid(
            "action filter must not exceed 100 bytes and actor filter must not exceed 320 bytes",
        ));
    }
    if query
        .from
        .as_ref()
        .zip(query.to.as_ref())
        .is_some_and(|(from, to)| from > to)
    {
        return Err(OrganizationApiError::Invalid(
            "from must be earlier than or equal to to",
        ));
    }
    Ok(Json(
        state
            .postgres
            .list_organization_audit_events(
                organization_id,
                actor_user_id,
                aster_storage::OrganizationAuditFilter {
                    action,
                    actor: actor_filter,
                    from: query.from,
                    to: query.to,
                },
                limit,
                offset,
            )
            .await?,
    ))
}

pub async fn list_invitations(
    State(state): State<AppState>,
    Path(organization_id): Path<Uuid>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Vec<aster_storage::OrganizationInvitation>>, OrganizationApiError> {
    let actor = require_user(&state, &headers).await?;
    Ok(Json(
        state
            .postgres
            .list_organization_invitations(organization_id, actor)
            .await?,
    ))
}

pub async fn create_invitation(
    State(state): State<AppState>,
    Path(organization_id): Path<Uuid>,
    headers: axum::http::HeaderMap,
    Json(input): Json<CreateInvitation>,
) -> Result<(StatusCode, Json<aster_storage::OrganizationInvitation>), OrganizationApiError> {
    let actor = require_user(&state, &headers).await?;
    let email = input.email.trim().to_ascii_lowercase();
    if email.len() > 320 || !email.contains('@') || email.starts_with('@') || email.ends_with('@') {
        return Err(OrganizationApiError::Invalid(
            "a valid email address is required",
        ));
    }
    if !matches!(input.role.as_str(), "admin" | "editor" | "viewer") {
        return Err(OrganizationApiError::Invalid(
            "role must be admin, editor, or viewer",
        ));
    }

    let (Some(api_key), Some(from), Some(oidc)) = (
        state.email_api_key.as_deref(),
        state.email_from.as_deref(),
        state.oidc.as_ref(),
    ) else {
        return Err(OrganizationApiError::EmailUnavailable);
    };

    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let digest = Sha256::digest(token.as_bytes());
    let expires_at = Utc::now() + Duration::days(7);
    let invitation = state
        .postgres
        .create_organization_invitation(
            organization_id,
            actor,
            &email,
            &input.role,
            &digest,
            expires_at,
        )
        .await?;

    let configured_web_origin = state
        .allowed_origins
        .iter()
        .find(|origin| origin.starts_with("https://"));
    let request_origin = headers
        .get("origin")
        .and_then(|value| value.to_str().ok())
        .filter(|origin| {
            state
                .allowed_origins
                .iter()
                .any(|allowed| allowed.trim_end_matches('/') == *origin)
        });
    let invitation_origin = configured_web_origin.map(String::as_str).or(request_origin);
    let mut invitation_url = match invitation_origin {
        Some(origin) => Url::parse(origin),
        None => Url::parse(&oidc.redirect_uri),
    }
    .map_err(|_| OrganizationApiError::Internal)?;
    invitation_url.set_path("/");
    invitation_url.set_query(None);
    invitation_url.set_fragment(None);
    invitation_url
        .query_pairs_mut()
        .append_pair("invitation_id", &invitation.id.to_string())
        .append_pair("invitation_token", &token);

    let escaped_url = escape_html(invitation_url.as_str());
    let html = format!(
        "<p>You have been invited to join an organization on Aster.</p><p><a href=\"{escaped_url}\">Accept invitation</a></p><p>This invitation expires in seven days.</p>"
    );
    let text = format!(
        "You have been invited to join an organization on Aster. Accept the invitation: {}\nThis invitation expires in seven days.",
        invitation_url
    );
    if state
        .clickhouse
        .send_email(
            api_key,
            from,
            std::slice::from_ref(&email),
            "Your Aster organization invitation",
            &html,
            &text,
        )
        .await
        .is_err()
    {
        if let Err(error) = state
            .postgres
            .revoke_organization_invitation(organization_id, invitation.id, actor)
            .await
        {
            tracing::error!(%error, invitation_id = %invitation.id, "failed to revoke undelivered invitation");
        }
        return Err(OrganizationApiError::Internal);
    }

    Ok((StatusCode::CREATED, Json(invitation)))
}

pub async fn accept_invitation(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(input): Json<AcceptInvitation>,
) -> Result<Json<aster_storage::OrganizationMembership>, OrganizationApiError> {
    let user_id = require_user(&state, &headers).await?;
    if input.token.len() != 64 || !input.token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(OrganizationApiError::Invalid("invalid invitation token"));
    }
    let digest = Sha256::digest(input.token.as_bytes());
    Ok(Json(
        state
            .postgres
            .accept_organization_invitation(input.invitation_id, &digest, user_id)
            .await?,
    ))
}

pub async fn revoke_invitation(
    State(state): State<AppState>,
    Path((organization_id, invitation_id)): Path<(Uuid, Uuid)>,
    headers: axum::http::HeaderMap,
) -> Result<StatusCode, OrganizationApiError> {
    let actor = require_user(&state, &headers).await?;
    state
        .postgres
        .revoke_organization_invitation(organization_id, invitation_id, actor)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn update_member_role(
    State(state): State<AppState>,
    Path((organization_id, user_id)): Path<(Uuid, Uuid)>,
    headers: axum::http::HeaderMap,
    Json(input): Json<UpdateMemberRole>,
) -> Result<Json<aster_storage::OrganizationMembership>, OrganizationApiError> {
    let actor = require_user(&state, &headers).await?;
    if !matches!(input.role.as_str(), "admin" | "editor" | "viewer") {
        return Err(OrganizationApiError::Invalid(
            "role must be admin, editor, or viewer",
        ));
    }
    Ok(Json(
        state
            .postgres
            .update_organization_member_role(organization_id, actor, user_id, &input.role)
            .await?,
    ))
}

pub async fn remove_member(
    State(state): State<AppState>,
    Path((organization_id, user_id)): Path<(Uuid, Uuid)>,
    headers: axum::http::HeaderMap,
) -> Result<StatusCode, OrganizationApiError> {
    let actor = require_user(&state, &headers).await?;
    state
        .postgres
        .remove_organization_member(organization_id, actor, user_id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn transfer_ownership(
    State(state): State<AppState>,
    Path(organization_id): Path<Uuid>,
    headers: axum::http::HeaderMap,
    Json(input): Json<TransferOwnership>,
) -> Result<StatusCode, OrganizationApiError> {
    let actor = require_user(&state, &headers).await?;
    state
        .postgres
        .transfer_organization_ownership(organization_id, actor, input.new_owner_id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransferOwnership {
    new_owner_id: Uuid,
}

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
    platform: Option<String>,
    timezone: Option<String>,
}

pub async fn create_organization(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(input): Json<CreateOrganization>,
) -> Result<(StatusCode, Json<aster_storage::Organization>), OrganizationApiError> {
    let owner = require_user(&state, &headers).await?;
    let name = input.name.trim();
    let slug = input.slug.trim();
    if name.is_empty() || name.len() > 120 {
        return Err(OrganizationApiError::Invalid(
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
        return Err(OrganizationApiError::Invalid(
            "slug must be 1 to 63 lowercase ASCII letters, digits, or hyphens",
        ));
    }
    let organization = state
        .postgres
        .create_organization_for_owner(owner, name, slug)
        .await?;
    Ok((StatusCode::CREATED, Json(organization)))
}

pub async fn list_projects(
    State(state): State<AppState>,
    Path(organization_id): Path<Uuid>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Vec<aster_storage::Project>>, OrganizationApiError> {
    let user_id = require_user(&state, &headers).await?;
    let memberships = state.postgres.list_user_organizations(user_id).await?;
    if !memberships
        .iter()
        .any(|membership| membership.organization_id == organization_id)
    {
        return Err(OrganizationApiError::Forbidden);
    }
    Ok(Json(state.postgres.list_projects(organization_id).await?))
}

pub async fn create_project(
    State(state): State<AppState>,
    Path(organization_id): Path<Uuid>,
    headers: axum::http::HeaderMap,
    Json(input): Json<CreateProject>,
) -> Result<(StatusCode, Json<aster_storage::Project>), OrganizationApiError> {
    let user_id = require_user(&state, &headers).await?;
    let name = input.name.trim();
    if name.is_empty() || name.len() > 120 {
        return Err(OrganizationApiError::Invalid(
            "project name must contain 1 to 120 bytes",
        ));
    }
    let platform = input.platform.as_deref().unwrap_or("web");
    if !matches!(platform, "web" | "native" | "server") {
        return Err(OrganizationApiError::Invalid(
            "platform must be web, native, or server",
        ));
    }
    let timezone = input.timezone.as_deref().unwrap_or("UTC");
    if timezone.parse::<chrono_tz::Tz>().is_err() {
        return Err(OrganizationApiError::Invalid(
            "timezone must be a valid IANA timezone",
        ));
    }
    let project = state
        .postgres
        .create_project_for_member(organization_id, user_id, name, platform, timezone)
        .await?;
    Ok((StatusCode::CREATED, Json(project)))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateProjectTimezone {
    timezone: String,
}

pub async fn update_project_timezone(
    State(state): State<AppState>,
    Path(project_id): Path<Uuid>,
    headers: axum::http::HeaderMap,
    Json(input): Json<UpdateProjectTimezone>,
) -> Result<Json<aster_storage::Project>, OrganizationApiError> {
    let user_id = require_user(&state, &headers).await?;
    if input.timezone.parse::<chrono_tz::Tz>().is_err() {
        return Err(OrganizationApiError::Invalid(
            "timezone must be a valid IANA timezone",
        ));
    }
    let role = state
        .postgres
        .project_member_role(project_id, user_id)
        .await?
        .ok_or(OrganizationApiError::Forbidden)?;
    if !matches!(role.as_str(), "owner" | "admin" | "editor") {
        return Err(OrganizationApiError::Forbidden);
    }
    let project = state
        .postgres
        .update_project_timezone(project_id, &input.timezone, Some(user_id))
        .await?
        .ok_or(OrganizationApiError::Forbidden)?;
    Ok(Json(project))
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\'', "&#39;")
}
