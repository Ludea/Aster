use crate::ingestion::AppState;
use axum::{
    Json,
    extract::{Path, State},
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
enum OrganizationApiError {
    Unauthorized,
    Forbidden,
    NotFound,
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
            Self::NotFound => (StatusCode::NOT_FOUND, "resource not found"),
            Self::Invalid(message) => (StatusCode::BAD_REQUEST, message),
            Self::EmailUnavailable => (StatusCode::SERVICE_UNAVAILABLE, "invitation email is not configured"),
            Self::Internal => (StatusCode::INTERNAL_SERVER_ERROR, "organization operation failed"),
            Self::Storage(error) => {
                tracing::error!(%error, "organization operation failed");
                (StatusCode::INTERNAL_SERVER_ERROR, "organization operation failed")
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
        return Err(OrganizationApiError::Invalid("a valid email address is required"));
    }
    if !matches!(input.role.as_str(), "admin" | "editor" | "viewer") {
        return Err(OrganizationApiError::Invalid("role must be admin, editor, or viewer"));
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

    let mut invitation_url = Url::parse(&oidc.redirect_uri)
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
        return Err(OrganizationApiError::Invalid("role must be admin, editor, or viewer"));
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

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\'', "&#39;")
}
