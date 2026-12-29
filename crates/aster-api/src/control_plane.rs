use crate::ingestion::AppState;
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    response::{IntoResponse, Response},
};
use ipnet::IpNet;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
};
use uuid::Uuid;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateInternalTrafficSettings {
    excluded_ip_ranges: Option<Vec<String>>,
    excluded_hostnames: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateProjectAlertSettings {
    spike_enabled: bool,
    spike_threshold: i32,
    drop_enabled: bool,
    drop_threshold: i32,
    webhook_url: Option<String>,
    weekly_report_enabled: Option<bool>,
    monthly_report_enabled: Option<bool>,
    email_recipients: Option<Vec<String>>,
    weekly_email_report_enabled: Option<bool>,
    monthly_email_report_enabled: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateOrganization {
    name: String,
    slug: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateApiKeyRequest {
    scope: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateGoal {
    name: String,
    goal_type: Option<String>,
    event_name: Option<String>,
    pathname: Option<String>,
    revenue_property: Option<String>,
    currency_property: Option<String>,
    property_filters: Option<BTreeMap<String, serde_json::Value>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateProject {
    name: String,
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

#[derive(Debug)]
pub enum ControlPlaneError {
    Unauthorized,
    Forbidden,
    Invalid(&'static str),
    Storage(aster_storage::StorageError),
    NotFound,
    VerificationFailed,
}

impl From<aster_storage::StorageError> for ControlPlaneError {
    fn from(error: aster_storage::StorageError) -> Self {
        Self::Storage(error)
    }
}

impl IntoResponse for ControlPlaneError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::Unauthorized => (
                StatusCode::UNAUTHORIZED,
                "authentication required".to_owned(),
            ),
            Self::Forbidden => (
                StatusCode::FORBIDDEN,
                "project permission denied".to_owned(),
            ),
            Self::Invalid(message) => (StatusCode::BAD_REQUEST, message.to_owned()),
            Self::NotFound => (StatusCode::NOT_FOUND, "project not found".to_owned()),
            Self::VerificationFailed => (
                StatusCode::CONFLICT,
                "DNS TXT verification record not found".to_owned(),
            ),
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

#[derive(Clone, Copy)]
enum ProjectPermission {
    Read,
    Editor,
    OwnerOrAdmin,
}

async fn authorize_project_role(
    state: &AppState,
    headers: &HeaderMap,
    project_id: Uuid,
    permission: ProjectPermission,
) -> Result<Option<Uuid>, ControlPlaneError> {
    if authorize(headers, &state.admin_token).is_ok() {
        return Ok(None);
    }
    let user_id = crate::auth::authenticated_user_id(state, headers)
        .await?
        .ok_or(ControlPlaneError::Unauthorized)?;
    let role = state
        .postgres
        .project_member_role(project_id, user_id)
        .await?
        .ok_or(ControlPlaneError::Forbidden)?;
    let allowed = match permission {
        ProjectPermission::Read => true,
        ProjectPermission::Editor => matches!(role.as_str(), "owner" | "admin" | "editor"),
        ProjectPermission::OwnerOrAdmin => matches!(role.as_str(), "owner" | "admin"),
    };
    if allowed {
        Ok(Some(user_id))
    } else {
        Err(ControlPlaneError::Forbidden)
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

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BootstrapOrganizationOwner {
    email: String,
}

pub async fn bootstrap_organization_owner(
    State(state): State<AppState>,
    Path(organization_id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<BootstrapOrganizationOwner>,
) -> Result<Json<aster_storage::OidcUser>, ControlPlaneError> {
    authorize(&headers, &state.admin_token)?;
    let email = input.email.trim();
    if email.is_empty() || email.len() > 320 || !email.contains('@') {
        return Err(ControlPlaneError::Invalid(
            "a valid owner email is required",
        ));
    }
    Ok(Json(
        state
            .postgres
            .bootstrap_organization_owner(organization_id, email)
            .await?,
    ))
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

pub async fn list_goals(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Vec<aster_storage::Goal>>, ControlPlaneError> {
    authorize_project_role(&state, &headers, project_id, ProjectPermission::Read).await?;
    Ok(Json(state.postgres.list_goals(project_id).await?))
}

fn validate_goal_property_filters(
    filters: Option<BTreeMap<String, serde_json::Value>>,
) -> Result<serde_json::Value, ControlPlaneError> {
    let filters = filters.unwrap_or_default();
    if filters.len() > 3 {
        return Err(ControlPlaneError::Invalid(
            "goal property filters support at most three properties",
        ));
    }
    for (key, value) in &filters {
        if key.trim().is_empty() || key.trim() != key.as_str() || key.len() > 128 {
            return Err(ControlPlaneError::Invalid(
                "goal property names must contain 1 to 128 bytes",
            ));
        }
        match value {
            serde_json::Value::String(value) if !value.is_empty() && value.len() <= 256 => {}
            serde_json::Value::Number(value) if value.to_string().len() <= 256 => {}
            serde_json::Value::Bool(_) => {}
            _ => {
                return Err(ControlPlaneError::Invalid(
                    "goal property values must be non-empty strings, numbers or booleans of at most 256 bytes",
                ));
            }
        }
    }
    Ok(serde_json::to_value(filters).expect("serializing a property filter map cannot fail"))
}

pub async fn create_goal(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(input): Json<CreateGoal>,
) -> Result<(StatusCode, Json<aster_storage::Goal>), ControlPlaneError> {
    authorize_project_role(&state, &headers, project_id, ProjectPermission::Editor).await?;
    let name = input.name.trim();
    if name.is_empty() || name.len() > 120 {
        return Err(ControlPlaneError::Invalid(
            "goal name must contain 1 to 120 bytes",
        ));
    }

    let property_filters = validate_goal_property_filters(input.property_filters)?;
    let goal_type = input.goal_type.as_deref().unwrap_or("event");
    let (event_name, pathname, revenue_property, currency_property) = match goal_type {
        "event" => {
            let event_name = input.event_name.as_deref().unwrap_or("").trim();
            if event_name.is_empty() || event_name.len() > 100 {
                return Err(ControlPlaneError::Invalid(
                    "event goals require an event_name of 1 to 100 bytes",
                ));
            }
            if input.pathname.is_some()
                || input.revenue_property.is_some()
                || input.currency_property.is_some()
            {
                return Err(ControlPlaneError::Invalid(
                    "event goals cannot specify pageview or revenue properties",
                ));
            }
            (Some(event_name), None, None, None)
        }
        "pageview" => {
            let pathname = input.pathname.as_deref().unwrap_or("").trim();
            if !pathname.starts_with('/') || pathname.len() > 2048 {
                return Err(ControlPlaneError::Invalid(
                    "pageview goals require an absolute pathname of at most 2048 bytes",
                ));
            }
            if input.event_name.is_some()
                || input.revenue_property.is_some()
                || input.currency_property.is_some()
            {
                return Err(ControlPlaneError::Invalid(
                    "pageview goals cannot specify event or revenue properties",
                ));
            }
            (None, Some(pathname), None, None)
        }
        "revenue" => {
            let event_name = input.event_name.as_deref().unwrap_or("").trim();
            let revenue_property = input.revenue_property.as_deref().unwrap_or("").trim();
            let currency_property = input
                .currency_property
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty());
            if event_name.is_empty() || event_name.len() > 100 {
                return Err(ControlPlaneError::Invalid(
                    "revenue goals require an event_name of 1 to 100 bytes",
                ));
            }
            if revenue_property.is_empty() || revenue_property.len() > 128 {
                return Err(ControlPlaneError::Invalid(
                    "revenue goals require a revenue_property of 1 to 128 bytes",
                ));
            }
            if currency_property.is_some_and(|value| value.len() > 128) {
                return Err(ControlPlaneError::Invalid(
                    "currency_property must not exceed 128 bytes",
                ));
            }
            if input.pathname.is_some() {
                return Err(ControlPlaneError::Invalid(
                    "revenue goals cannot specify a pathname",
                ));
            }
            (
                Some(event_name),
                None,
                Some(revenue_property),
                currency_property,
            )
        }
        _ => {
            return Err(ControlPlaneError::Invalid(
                "goal_type must be event, pageview or revenue",
            ));
        }
    };

    let goals = state.postgres.list_goals(project_id).await?;
    if goals.len() >= 100 {
        return Err(ControlPlaneError::Invalid(
            "a project cannot have more than 100 goals",
        ));
    }
    let goal = state
        .postgres
        .create_goal(aster_storage::NewGoal {
            project_id,
            name,
            goal_type,
            event_name,
            pathname,
            revenue_property,
            currency_property,
            property_filters: &property_filters,
        })
        .await?;
    Ok((StatusCode::CREATED, Json(goal)))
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
    if timezone.parse::<chrono_tz::Tz>().is_err() {
        return Err(ControlPlaneError::Invalid(
            "timezone must be a valid IANA timezone such as Europe/Paris",
        ));
    }
    let project = state
        .postgres
        .create_project(organization_id, name, platform, timezone)
        .await?;
    Ok((StatusCode::CREATED, Json(project)))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetProjectDomain {
    domain: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetProjectTimezone {
    timezone: String,
}

#[derive(Debug, Serialize)]
pub struct DomainChallengeResponse {
    domain: String,
    record_name: String,
    record_type: &'static str,
    record_value: String,
}

#[derive(Debug, Serialize)]
pub struct DomainVerificationResponse {
    verified: bool,
    verified_at: chrono::DateTime<chrono::Utc>,
}

fn normalize_domain(input: &str) -> Result<String, ControlPlaneError> {
    let domain = input.trim().trim_end_matches('.').to_ascii_lowercase();
    if domain.len() > 253 || domain.is_empty() || !domain.is_ascii() {
        return Err(ControlPlaneError::Invalid(
            "domain must be a valid ASCII DNS name",
        ));
    }
    let labels = domain.split('.').collect::<Vec<_>>();
    if labels.len() < 2
        || labels.iter().any(|label| {
            label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
        || labels
            .last()
            .is_some_and(|label| !label.bytes().any(|byte| byte.is_ascii_lowercase()))
    {
        return Err(ControlPlaneError::Invalid(
            "domain must be a valid public DNS name",
        ));
    }
    Ok(domain)
}

pub async fn update_project_timezone(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(input): Json<SetProjectTimezone>,
) -> Result<Json<aster_storage::Project>, ControlPlaneError> {
    let actor_user_id = authorize_project_role(&state, &headers, project_id, ProjectPermission::Editor).await?;
    let timezone = input.timezone.trim();
    if timezone.parse::<chrono_tz::Tz>().is_err() {
        return Err(ControlPlaneError::Invalid(
            "timezone must be a valid IANA timezone such as Europe/Paris",
        ));
    }
    let project = state
        .postgres
        .update_project_timezone(project_id, timezone, actor_user_id)
        .await?
        .ok_or(ControlPlaneError::NotFound)?;
    Ok(Json(project))
}

pub async fn get_project_internal_traffic_settings(
    State(state): State<AppState>,
    Path(project_id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ControlPlaneError> {
    authorize_project_role(&state, &headers, project_id, ProjectPermission::Read).await?;
    if !state.postgres.project_exists(project_id).await? {
        return Err(ControlPlaneError::NotFound);
    }
    let excluded_ip_ranges = state
        .postgres
        .project_excluded_ip_ranges(project_id)
        .await?;
    let excluded_hostnames = state
        .postgres
        .project_excluded_hostnames(project_id)
        .await?;
    Ok(Json(serde_json::json!({
        "project_id": project_id,
        "excluded_ip_ranges": excluded_ip_ranges,
        "excluded_hostnames": excluded_hostnames
    })))
}

pub async fn update_project_internal_traffic_settings(
    State(state): State<AppState>,
    Path(project_id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<UpdateInternalTrafficSettings>,
) -> Result<Json<serde_json::Value>, ControlPlaneError> {
    authorize_project_role(&state, &headers, project_id, ProjectPermission::Editor).await?;
    if !state.postgres.project_exists(project_id).await? {
        return Err(ControlPlaneError::NotFound);
    }
    let excluded_ip_ranges = match input.excluded_ip_ranges.as_deref() {
        Some(values) => {
            let values = validate_excluded_ip_ranges(values)?;
            state
                .postgres
                .set_project_excluded_ip_ranges(project_id, &values)
                .await?
        }
        None => {
            state
                .postgres
                .project_excluded_ip_ranges(project_id)
                .await?
        }
    };
    let excluded_hostnames = match input.excluded_hostnames.as_deref() {
        Some(values) => {
            let values = validate_excluded_hostnames(values)?;
            state
                .postgres
                .set_project_excluded_hostnames(project_id, &values)
                .await?
        }
        None => {
            state
                .postgres
                .project_excluded_hostnames(project_id)
                .await?
        }
    };
    Ok(Json(serde_json::json!({
        "project_id": project_id,
        "excluded_ip_ranges": excluded_ip_ranges,
        "excluded_hostnames": excluded_hostnames
    })))
}

fn validate_excluded_hostnames(values: &[String]) -> Result<Vec<String>, ControlPlaneError> {
    if values.len() > 100 {
        return Err(ControlPlaneError::Invalid(
            "excluded_hostnames cannot contain more than 100 entries",
        ));
    }
    let mut hostnames = Vec::with_capacity(values.len());
    let mut unique = BTreeSet::new();
    for value in values {
        let value = value.trim().trim_end_matches('.').to_ascii_lowercase();
        let (wildcard, hostname) = match value.strip_prefix("*.") {
            Some(hostname) => (true, hostname),
            None => (false, value.as_str()),
        };
        if hostname.is_empty() || hostname.len() > 253 || !hostname.is_ascii() {
            return Err(ControlPlaneError::Invalid(
                "excluded_hostnames must contain valid hostnames or *.domain wildcard patterns",
            ));
        }
        if let Ok(address) = hostname.parse::<IpAddr>() {
            if wildcard {
                return Err(ControlPlaneError::Invalid(
                    "wildcard exclusions can only be used with domain names",
                ));
            }
            let normalized = address.to_string();
            if !unique.insert(normalized.clone()) {
                return Err(ControlPlaneError::Invalid(
                    "excluded_hostnames cannot contain duplicates",
                ));
            }
            hostnames.push(normalized);
            continue;
        }
        let labels: Vec<_> = hostname.split('.').collect();
        if labels.iter().any(|label| {
            label.is_empty()
                || label.len() > 63
                || !label.as_bytes()[0].is_ascii_alphanumeric()
                || !label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
                || !label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        }) {
            return Err(ControlPlaneError::Invalid(
                "excluded_hostnames must contain valid hostnames or *.domain wildcard patterns",
            ));
        }
        let normalized = if wildcard {
            format!("*.{hostname}")
        } else {
            hostname.to_owned()
        };
        if !unique.insert(normalized.clone()) {
            return Err(ControlPlaneError::Invalid(
                "excluded_hostnames cannot contain duplicates",
            ));
        }
        hostnames.push(normalized);
    }
    Ok(hostnames)
}

fn validate_excluded_ip_ranges(values: &[String]) -> Result<Vec<String>, ControlPlaneError> {
    if values.len() > 100 {
        return Err(ControlPlaneError::Invalid(
            "excluded_ip_ranges cannot contain more than 100 entries",
        ));
    }
    let mut ranges = Vec::with_capacity(values.len());
    let mut unique = BTreeSet::new();
    for value in values {
        let value = value.trim();
        if value.is_empty() || value.len() > 64 {
            return Err(ControlPlaneError::Invalid(
                "excluded_ip_ranges must contain valid IPv4 or IPv6 addresses or CIDR ranges",
            ));
        }
        let network = match value.parse::<IpNet>() {
            Ok(network) => network,
            Err(_) => {
                let address = value.parse::<IpAddr>().map_err(|_| {
                    ControlPlaneError::Invalid(
                        "excluded_ip_ranges must contain valid IPv4 or IPv6 addresses or CIDR ranges",
                    )
                })?;
                IpNet::from(address)
            }
        };
        let normalized = network.to_string();
        if !unique.insert(normalized.clone()) {
            return Err(ControlPlaneError::Invalid(
                "excluded_ip_ranges cannot contain duplicate ranges",
            ));
        }
        ranges.push(normalized);
    }
    Ok(ranges)
}

pub async fn get_project_alert_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<aster_storage::ProjectAlertSettings>, ControlPlaneError> {
    authorize_project_role(&state, &headers, project_id, ProjectPermission::Read).await?;
    Ok(Json(
        state.postgres.project_alert_settings(project_id).await?,
    ))
}

pub async fn update_project_alert_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(input): Json<UpdateProjectAlertSettings>,
) -> Result<Json<aster_storage::ProjectAlertSettings>, ControlPlaneError> {
    let actor_user_id = authorize_project_role(&state, &headers, project_id, ProjectPermission::Editor).await?;

    if !(1..=1_000_000).contains(&input.spike_threshold) {
        return Err(ControlPlaneError::Invalid(
            "spike_threshold must be between 1 and 1000000",
        ));
    }
    if !(0..=1_000_000).contains(&input.drop_threshold) {
        return Err(ControlPlaneError::Invalid(
            "drop_threshold must be between 0 and 1000000",
        ));
    }

    let existing = state.postgres.project_alert_settings(project_id).await?;
    let webhook_url = match input.webhook_url.as_deref() {
        Some(value) => {
            let value = value.trim();
            (!value.is_empty()).then_some(value)
        }
        None => existing.webhook_url.as_deref(),
    };
    if (input.spike_enabled
        || input.drop_enabled
        || input.weekly_report_enabled == Some(true)
        || input.monthly_report_enabled == Some(true))
        && webhook_url.is_none()
    {
        return Err(ControlPlaneError::Invalid(
            "a Slack incoming webhook URL is required when Slack alerts or reports are enabled",
        ));
    }

    let email_recipients = input
        .email_recipients
        .as_deref()
        .map(validate_email_recipients)
        .transpose()?
        .unwrap_or_else(|| existing.email_recipients.clone());
    let weekly_email_enabled = input
        .weekly_email_report_enabled
        .unwrap_or(existing.weekly_email_report_enabled);
    let monthly_email_enabled = input
        .monthly_email_report_enabled
        .unwrap_or(existing.monthly_email_report_enabled);
    if weekly_email_enabled || monthly_email_enabled {
        if state.email_api_key.is_none() || state.email_from.is_none() {
            return Err(ControlPlaneError::Invalid(
                "scheduled email reports require ASTER_EMAIL_API_KEY and ASTER_EMAIL_FROM",
            ));
        }
        if email_recipients.is_empty() {
            return Err(ControlPlaneError::Invalid(
                "at least one email recipient is required for scheduled email reports",
            ));
        }
    }
    if let Some(url) = webhook_url
        && (!url.starts_with("https://hooks.slack.com/services/")
            || url.len() > 512
            || url.bytes().any(|byte| byte.is_ascii_whitespace())
            || url.contains('?')
            || url.contains('#')
            || url.contains('@'))
    {
        return Err(ControlPlaneError::Invalid(
            "webhook_url must be a valid Slack incoming webhook URL",
        ));
    }

    Ok(Json(
        state
            .postgres
            .update_project_alert_settings(aster_storage::ProjectAlertSettingsInput {
                project_id,
                spike_enabled: input.spike_enabled,
                spike_threshold: input.spike_threshold,
                drop_enabled: input.drop_enabled,
                drop_threshold: input.drop_threshold,
                webhook_url,
                weekly_report_enabled: input.weekly_report_enabled,
                monthly_report_enabled: input.monthly_report_enabled,
                email_recipients: input
                    .email_recipients
                    .as_ref()
                    .map(|_| email_recipients.as_slice()),
                weekly_email_report_enabled: input.weekly_email_report_enabled,
                monthly_email_report_enabled: input.monthly_email_report_enabled,
            }, actor_user_id)
            .await?,
    ))
}

fn validate_email_recipients(values: &[String]) -> Result<Vec<String>, ControlPlaneError> {
    if values.len() > 20 {
        return Err(ControlPlaneError::Invalid(
            "email_recipients cannot contain more than 20 addresses",
        ));
    }
    let mut recipients = Vec::with_capacity(values.len());
    let mut unique = BTreeSet::new();
    for value in values {
        let address = value.trim();
        let Some((local, domain)) = address.split_once('@') else {
            return Err(ControlPlaneError::Invalid(
                "email_recipients must contain valid email addresses",
            ));
        };
        let valid_local = !local.is_empty()
            && local.len() <= 64
            && !local.starts_with('.')
            && !local.ends_with('.')
            && !local.contains("..")
            && local
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_{|}~-".contains(&byte));
        let labels: Vec<_> = domain.split('.').collect();
        let valid_domain = domain.len() <= 253
            && labels.len() >= 2
            && labels.iter().all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && label.as_bytes()[0].is_ascii_alphanumeric()
                    && label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
                    && label
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            });
        if address.len() > 254
            || address
                .bytes()
                .any(|byte| !byte.is_ascii() || byte.is_ascii_whitespace())
            || !valid_local
            || !valid_domain
        {
            return Err(ControlPlaneError::Invalid(
                "email_recipients must contain valid email addresses",
            ));
        }
        if !unique.insert(address.to_ascii_lowercase()) {
            return Err(ControlPlaneError::Invalid(
                "email_recipients cannot contain duplicate addresses",
            ));
        }
        recipients.push(address.to_owned());
    }
    Ok(recipients)
}

pub async fn set_project_domain(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(input): Json<SetProjectDomain>,
) -> Result<(StatusCode, Json<DomainChallengeResponse>), ControlPlaneError> {
    let actor_user_id = authorize_project_role(
        &state,
        &headers,
        project_id,
        ProjectPermission::OwnerOrAdmin,
    )
    .await?;
    let domain = normalize_domain(&input.domain)?;
    let token = format!("aster-{}", Uuid::new_v4().simple());
    if !state
        .postgres
        .set_project_domain(project_id, &domain, &token, actor_user_id)
        .await?
    {
        return Err(ControlPlaneError::NotFound);
    }
    Ok((
        StatusCode::CREATED,
        Json(DomainChallengeResponse {
            record_name: format!("_aster-verification.{domain}"),
            domain,
            record_type: "TXT",
            record_value: token,
        }),
    ))
}

pub async fn verify_project_domain(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<DomainVerificationResponse>, ControlPlaneError> {
    let actor_user_id = authorize_project_role(
        &state,
        &headers,
        project_id,
        ProjectPermission::OwnerOrAdmin,
    )
    .await?;
    let challenge = state
        .postgres
        .get_project_domain_challenge(project_id)
        .await?
        .ok_or(ControlPlaneError::NotFound)?;
    let record_name = format!("_aster-verification.{}", challenge.domain);
    if !state
        .domain_verifier
        .verify_txt_record(&record_name, &challenge.token)
        .await?
    {
        return Err(ControlPlaneError::VerificationFailed);
    }
    let verified_at = state
        .postgres
        .mark_project_domain_verified(project_id, &challenge.token, actor_user_id)
        .await?
        .ok_or(ControlPlaneError::NotFound)?;
    Ok(Json(DomainVerificationResponse {
        verified: true,
        verified_at,
    }))
}

pub async fn create_api_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(input): Json<CreateApiKeyRequest>,
) -> Result<(StatusCode, Json<CreatedApiKey>), ControlPlaneError> {
    let actor_user_id = authorize_project_role(
        &state,
        &headers,
        project_id,
        ProjectPermission::OwnerOrAdmin,
    )
    .await?;
    let scope = input.scope.as_deref().unwrap_or("ingest");
    if !matches!(scope, "ingest" | "read" | "manage") {
        return Err(ControlPlaneError::Invalid(
            "scope must be ingest, read, or manage",
        ));
    }
    let secret = generate_api_key();
    let key = state
        .postgres
        .create_api_key(project_id, &secret, scope, actor_user_id)
        .await?;
    Ok((StatusCode::CREATED, Json(CreatedApiKey { key, secret })))
}

pub async fn list_api_keys(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Vec<aster_storage::ApiKeyInfo>>, ControlPlaneError> {
    authorize_project_role(
        &state,
        &headers,
        project_id,
        ProjectPermission::OwnerOrAdmin,
    )
    .await?;
    Ok(Json(state.postgres.list_api_keys(project_id).await?))
}

fn generate_api_key() -> String {
    format!(
        "ast_live_{}{}",
        Uuid::new_v4().simple(),
        Uuid::new_v4().simple()
    )
}

pub async fn rotate_api_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project_id, key_id)): Path<(Uuid, Uuid)>,
) -> Result<(StatusCode, Json<CreatedApiKey>), ControlPlaneError> {
    let actor_user_id = authorize_project_role(
        &state,
        &headers,
        project_id,
        ProjectPermission::OwnerOrAdmin,
    )
    .await?;
    let secret = generate_api_key();
    let key = state
        .postgres
        .rotate_api_key(project_id, key_id, &secret, actor_user_id)
        .await?
        .ok_or(ControlPlaneError::NotFound)?;
    Ok((StatusCode::CREATED, Json(CreatedApiKey { key, secret })))
}

pub async fn revoke_project_api_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project_id, key_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ControlPlaneError> {
    let actor_user_id = authorize_project_role(
        &state,
        &headers,
        project_id,
        ProjectPermission::OwnerOrAdmin,
    )
    .await?;
    if state
        .postgres
        .revoke_project_api_key(project_id, key_id, actor_user_id)
        .await?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Ok(StatusCode::NOT_FOUND)
    }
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
    use super::*;

    #[test]
    fn goal_property_filters_accept_up_to_three_scalar_values() {
        let filters = BTreeMap::from([
            ("plan".to_owned(), serde_json::json!("pro")),
            ("cycle".to_owned(), serde_json::json!("annual")),
            ("trial".to_owned(), serde_json::json!(true)),
        ]);
        let validated = validate_goal_property_filters(Some(filters)).unwrap();
        assert_eq!(
            validated,
            serde_json::json!({
                "plan": "pro",
                "cycle": "annual",
                "trial": true
            })
        );
    }

    #[test]
    fn goal_property_filters_reject_too_many_or_complex_values() {
        let too_many = BTreeMap::from([
            ("one".to_owned(), serde_json::json!("1")),
            ("two".to_owned(), serde_json::json!("2")),
            ("three".to_owned(), serde_json::json!("3")),
            ("four".to_owned(), serde_json::json!("4")),
        ]);
        assert!(validate_goal_property_filters(Some(too_many)).is_err());

        let complex = BTreeMap::from([("plan".to_owned(), serde_json::json!({"tier": "pro"}))]);
        assert!(validate_goal_property_filters(Some(complex)).is_err());

        let empty = BTreeMap::from([("plan".to_owned(), serde_json::json!(""))]);
        assert!(validate_goal_property_filters(Some(empty)).is_err());

        assert_eq!(
            validate_goal_property_filters(None).unwrap(),
            serde_json::json!({})
        );
    }

    #[test]
    fn excluded_hostnames_are_normalized_and_support_wildcards() {
        let values = vec![
            " Example.COM. ".to_owned(),
            "*.Preview.Example.com".to_owned(),
            "192.0.2.10".to_owned(),
        ];
        assert_eq!(
            validate_excluded_hostnames(&values).unwrap(),
            ["example.com", "*.preview.example.com", "192.0.2.10"]
        );
    }

    #[test]
    fn excluded_hostnames_reject_invalid_duplicate_and_excessive_entries() {
        for values in [
            vec!["https://example.com".to_owned()],
            vec!["bad..example.com".to_owned()],
            vec!["*.192.0.2.10".to_owned()],
            vec!["example.com".to_owned(), "EXAMPLE.COM.".to_owned()],
        ] {
            assert!(validate_excluded_hostnames(&values).is_err());
        }
        let too_many = (0..101)
            .map(|index| format!("site{index}.example.com"))
            .collect::<Vec<_>>();
        assert!(validate_excluded_hostnames(&too_many).is_err());
    }

    #[test]
    fn excluded_ip_ranges_normalize_ipv4_and_ipv6_addresses() {
        let values = vec![
            " 192.168.1.10 ".to_owned(),
            "10.0.0.0/8".to_owned(),
            "2001:db8::1".to_owned(),
        ];
        assert_eq!(
            validate_excluded_ip_ranges(&values).unwrap(),
            ["192.168.1.10/32", "10.0.0.0/8", "2001:db8::1/128"]
        );
    }

    #[test]
    fn excluded_ip_ranges_reject_invalid_duplicate_and_excessive_entries() {
        for values in [
            vec!["not-an-ip".to_owned()],
            vec!["192.168.1.1".to_owned(), "192.168.1.1/32".to_owned()],
            vec!["".to_owned()],
        ] {
            assert!(validate_excluded_ip_ranges(&values).is_err());
        }
        let too_many = (0..101)
            .map(|index| format!("192.0.2.{index}/32"))
            .collect::<Vec<_>>();
        assert!(validate_excluded_ip_ranges(&too_many).is_err());
    }

    #[test]
    fn email_recipients_are_trimmed_and_validated() {
        let values = vec![
            " analytics@example.com ".to_owned(),
            "ops+weekly@example.org".to_owned(),
        ];
        assert_eq!(
            validate_email_recipients(&values).unwrap(),
            ["analytics@example.com", "ops+weekly@example.org"]
        );
    }

    #[test]
    fn email_recipients_reject_invalid_or_duplicate_addresses() {
        for values in [
            vec!["not-an-email".to_owned()],
            vec!["user@localhost".to_owned()],
            vec!["user @example.com".to_owned()],
            vec!["user@example.com".to_owned(), "USER@example.com".to_owned()],
        ] {
            assert!(validate_email_recipients(&values).is_err());
        }
        let too_many = (0..21)
            .map(|index| format!("user{index}@example.com"))
            .collect::<Vec<_>>();
        assert!(validate_email_recipients(&too_many).is_err());
    }

    #[test]
    fn generated_api_keys_have_expected_prefix_and_entropy_length() {
        let key = generate_api_key();
        assert!(key.starts_with("ast_live_"));
        assert_eq!(key.len(), 73);
    }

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

    #[test]
    fn domain_is_normalized_before_storage() {
        assert_eq!(
            normalize_domain(" WWW.Example.COM. ").unwrap(),
            "www.example.com"
        );
    }

    #[test]
    fn invalid_domains_are_rejected() {
        for domain in [
            "localhost",
            "127.0.0.1",
            "example.123",
            "-bad.example.com",
            "bad-.example.com",
            "bad..example.com",
            "https://example.com",
            "éxample.com",
        ] {
            assert!(normalize_domain(domain).is_err(), "{domain}");
        }
    }
}
