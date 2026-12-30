use crate::{
    auth::bearer_token,
    geoip::{GeoIpResolver, resolve_client_ip},
};
use aster_storage::{ClickHouseStore, DomainVerifier, PostgresStore, StorageError};
use axum::{
    Json,
    extract::{ConnectInfo, Path, Query, State},
    http::{HeaderMap, StatusCode, header::USER_AGENT},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use ipnet::IpNet;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashSet,
    net::{IpAddr, SocketAddr},
};
use uuid::Uuid;
use woothee::parser::Parser as UserAgentParser;

#[derive(Clone)]
pub struct AppState {
    pub postgres: PostgresStore,
    pub clickhouse: ClickHouseStore,
    pub admin_token: String,
    pub domain_verifier: DomainVerifier,
    pub geoip: Option<GeoIpResolver>,
    pub trusted_proxies: Vec<IpNet>,
    pub google_oauth_client_id: Option<String>,
    pub google_oauth_client_secret: Option<String>,
    pub google_oauth_refresh_token: Option<String>,
    pub email_api_key: Option<String>,
    pub email_from: Option<String>,
    pub allowed_origins: Vec<String>,
    pub oidc: Option<aster_config::OidcSettings>,
    pub oidc_metadata: Option<crate::auth::OidcProviderMetadata>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventBatch {
    pub events: Vec<EventPayload>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventPayload {
    pub event_id: Option<Uuid>,
    pub event_name: String,
    pub occurred_at: Option<DateTime<Utc>>,
    pub distinct_id: String,
    pub session_id: Option<String>,
    pub hostname: String,
    pub pathname: String,
    pub referrer_source: Option<String>,
    pub page_title: Option<String>,
    pub screen_width: Option<u16>,
    pub properties: Option<Value>,
    pub utm_source: Option<String>,
    pub utm_medium: Option<String>,
    pub utm_campaign: Option<String>,
    pub utm_content: Option<String>,
    pub utm_term: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct EventRecord {
    pub event_id: Uuid,
    pub project_id: Uuid,
    pub event_name: String,
    pub occurred_at: String,
    pub distinct_id: String,
    pub session_id: Option<String>,
    pub hostname: String,
    pub pathname: String,
    pub referrer_source: String,
    pub page_title: String,
    pub country_code: String,
    pub region: String,
    pub city: String,
    pub device_type: String,
    pub browser: String,
    pub operating_system: String,
    pub browser_version: String,
    pub operating_system_version: String,
    pub screen_width: u16,
    pub properties: String,
    pub utm_source: String,
    pub utm_medium: String,
    pub utm_campaign: String,
    pub utm_content: String,
    pub utm_term: String,
}

#[derive(Debug, Default)]
struct ClientInfo {
    device_type: String,
    browser: String,
    browser_version: String,
    operating_system: String,
    operating_system_version: String,
}

fn is_excluded_ip(client_ip: IpAddr, excluded_ranges: &[String]) -> bool {
    excluded_ranges
        .iter()
        .filter_map(|range| range.parse::<IpNet>().ok())
        .any(|range| range.contains(&client_ip))
}

fn is_excluded_hostname(hostname: &str, excluded_hostnames: &[String]) -> bool {
    let hostname = hostname.trim().trim_end_matches('.').to_ascii_lowercase();
    let hostname = hostname
        .parse::<IpAddr>()
        .map(|address| address.to_string())
        .unwrap_or(hostname);
    excluded_hostnames.iter().any(|excluded| {
        if let Some(suffix) = excluded.strip_prefix('*') {
            hostname.len() > suffix.len() && hostname.ends_with(suffix)
        } else {
            hostname == *excluded
        }
    })
}

fn parse_user_agent(user_agent: Option<&str>) -> ClientInfo {
    let Some(parsed) = user_agent.and_then(|value| UserAgentParser::new().parse(value)) else {
        return ClientInfo {
            device_type: "unknown".into(),
            ..ClientInfo::default()
        };
    };

    let device_type = match parsed.category {
        "pc" => "desktop",
        "smartphone" | "mobilephone" => "mobile",
        "tablet" => "tablet",
        "crawler" => "bot",
        _ => "unknown",
    };

    let normalize = |value: &str| {
        if value.is_empty() || value == "UNKNOWN" {
            String::new()
        } else {
            value.to_owned()
        }
    };

    ClientInfo {
        device_type: device_type.into(),
        browser: normalize(parsed.name),
        browser_version: normalize(parsed.version),
        operating_system: normalize(parsed.os),
        operating_system_version: normalize(parsed.os_version.as_ref()),
    }
}

#[derive(Debug, Serialize)]
pub struct IngestResponse {
    pub accepted: usize,
    pub event_ids: Vec<Uuid>,
}

#[derive(Debug, Serialize)]
struct ErrorResponse {
    error: &'static str,
}

pub(crate) enum IngestError {
    Unauthorized,
    Forbidden,
    Invalid(&'static str),
    Storage(StorageError),
}

impl From<StorageError> for IngestError {
    fn from(error: StorageError) -> Self {
        Self::Storage(error)
    }
}

impl IntoResponse for IngestError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "invalid API key"),
            Self::Forbidden => (
                StatusCode::FORBIDDEN,
                "API key does not allow event ingestion",
            ),
            Self::Invalid(message) => (StatusCode::BAD_REQUEST, message),
            Self::Storage(StorageError::RateLimited(retry_after)) => {
                return (
                    StatusCode::TOO_MANY_REQUESTS,
                    [(axum::http::header::RETRY_AFTER, retry_after.to_string())],
                    Json(ErrorResponse {
                        error: "project ingestion rate limit exceeded; retry later",
                    }),
                )
                    .into_response();
            }
            Self::Storage(StorageError::QueueFull) => {
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    [(axum::http::header::RETRY_AFTER, "5")],
                    Json(ErrorResponse {
                        error: "ingestion queue is full; retry later",
                    }),
                )
                    .into_response();
            }
            Self::Storage(error) => {
                tracing::error!(%error, "event ingestion failed");
                (StatusCode::INTERNAL_SERVER_ERROR, "event ingestion failed")
            }
        };

        (status, Json(ErrorResponse { error: message })).into_response()
    }
}

pub(crate) async fn ingest_events(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(batch): Json<EventBatch>,
) -> Result<(StatusCode, Json<IngestResponse>), IngestError> {
    let token = bearer_token(&headers).ok_or(IngestError::Unauthorized)?;

    let api_key = state
        .postgres
        .authenticate_api_key(token)
        .await?
        .ok_or(IngestError::Unauthorized)?;
    if api_key.scope != "ingest" {
        return Err(IngestError::Forbidden);
    }
    let project_id = api_key.project_id;

    validate_batch(&batch.events)?;
    let user_agent = headers
        .get(USER_AGENT)
        .and_then(|value| value.to_str().ok());
    let client_info = parse_user_agent(user_agent);
    let client_ip = resolve_client_ip(peer.ip(), &headers, &state.trusted_proxies);
    let excluded_ip_ranges = state
        .postgres
        .project_excluded_ip_ranges(project_id)
        .await?;
    if is_excluded_ip(client_ip, &excluded_ip_ranges) {
        return Ok((
            StatusCode::ACCEPTED,
            Json(IngestResponse {
                accepted: 0,
                event_ids: Vec::new(),
            }),
        ));
    }
    let excluded_hostnames = state
        .postgres
        .project_excluded_hostnames(project_id)
        .await?;
    let events: Vec<_> = batch
        .events
        .into_iter()
        .filter(|event| !is_excluded_hostname(&event.hostname, &excluded_hostnames))
        .collect();
    if events.is_empty() {
        return Ok((
            StatusCode::ACCEPTED,
            Json(IngestResponse {
                accepted: 0,
                event_ids: Vec::new(),
            }),
        ));
    }
    let geo_location = state
        .geoip
        .as_ref()
        .and_then(|resolver| resolver.lookup(client_ip))
        .unwrap_or_default();

    let records: Vec<EventRecord> = events
        .into_iter()
        .map(|event| {
            let event_id = event.event_id.unwrap_or_else(Uuid::new_v4);
            let occurred_at = event
                .occurred_at
                .unwrap_or_else(Utc::now)
                .format("%Y-%m-%d %H:%M:%S%.3f")
                .to_string();
            let properties = event
                .properties
                .unwrap_or_else(|| serde_json::json!({}))
                .to_string();

            EventRecord {
                event_id,
                project_id,
                event_name: event.event_name,
                occurred_at,
                distinct_id: event.distinct_id,
                session_id: event.session_id,
                hostname: event.hostname,
                pathname: event.pathname,
                referrer_source: event.referrer_source.unwrap_or_default(),
                page_title: event.page_title.unwrap_or_default(),
                country_code: geo_location.country_code.clone(),
                region: geo_location.region.clone(),
                city: geo_location.city.clone(),
                device_type: client_info.device_type.clone(),
                browser: client_info.browser.clone(),
                operating_system: client_info.operating_system.clone(),
                browser_version: client_info.browser_version.clone(),
                operating_system_version: client_info.operating_system_version.clone(),
                screen_width: event.screen_width.unwrap_or_default(),
                properties,
                utm_source: event.utm_source.unwrap_or_default(),
                utm_medium: event.utm_medium.unwrap_or_default(),
                utm_campaign: event.utm_campaign.unwrap_or_default(),
                utm_content: event.utm_content.unwrap_or_default(),
                utm_term: event.utm_term.unwrap_or_default(),
            }
        })
        .collect();

    let event_ids = state
        .postgres
        .enqueue_event_batch_idempotent(project_id, &records)
        .await?;
    let accepted = event_ids.len();

    Ok((
        StatusCode::ACCEPTED,
        Json(IngestResponse {
            accepted,
            event_ids,
        }),
    ))
}

/// Read operational ingestion queue metrics using the administrator credential.
pub(crate) async fn ingestion_queue_metrics(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<aster_storage::IngestionQueueMetrics>, IngestError> {
    let token = bearer_token(&headers).ok_or(IngestError::Unauthorized)?;
    if state.admin_token.is_empty() || token != state.admin_token {
        return Err(IngestError::Unauthorized);
    }
    Ok(Json(state.postgres.ingestion_queue_metrics().await?))
}

/// Read queue health grouped by project for operational triage.
pub(crate) async fn ingestion_queue_metrics_by_project(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<aster_storage::ProjectIngestionQueueMetrics>>, IngestError> {
    let token = bearer_token(&headers).ok_or(IngestError::Unauthorized)?;
    if state.admin_token.is_empty() || token != state.admin_token {
        return Err(IngestError::Unauthorized);
    }
    Ok(Json(
        state.postgres.ingestion_queue_metrics_by_project().await?,
    ))
}

/// List dead-letter batches without returning their potentially sensitive event payloads.
#[derive(Debug, Deserialize)]
pub(crate) struct FailedEventBatchQuery {
    limit: Option<i64>,
    offset: Option<i64>,
}

/// List a bounded page of dead-letter metadata without returning event payloads.
pub(crate) async fn list_failed_event_batches(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<FailedEventBatchQuery>,
) -> Result<Json<Vec<aster_storage::FailedEventBatch>>, IngestError> {
    let token = bearer_token(&headers).ok_or(IngestError::Unauthorized)?;
    if state.admin_token.is_empty() || token != state.admin_token {
        return Err(IngestError::Unauthorized);
    }
    Ok(Json(
        state
            .postgres
            .list_failed_event_batches(query.limit.unwrap_or(100), query.offset.unwrap_or(0))
            .await?,
    ))
}

/// Explicitly replay one dead-letter batch. The operation is idempotent and only
/// transitions rows that are currently in the failed state.
pub(crate) async fn replay_failed_event_batch(
    State(state): State<AppState>,
    Path(batch_id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<serde_json::Value>), IngestError> {
    let token = bearer_token(&headers).ok_or(IngestError::Unauthorized)?;
    if state.admin_token.is_empty() || token != state.admin_token {
        return Err(IngestError::Unauthorized);
    }
    let replayed = state.postgres.replay_failed_event_batch(batch_id).await?;
    if !replayed {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "failed ingestion batch not found"})),
        ));
    }
    Ok((
        StatusCode::ACCEPTED,
        Json(serde_json::json!({"id": batch_id, "status": "pending"})),
    ))
}

/// ClickHouse client errors are permanent except for throttling and timeouts.
/// Retrying schema, type, or authorization errors only delays operator visibility.
fn is_permanent_clickhouse_rejection(error: &StorageError) -> bool {
    matches!(
        error,
        StorageError::ClickHouseRejected { status, .. }
            if status.is_client_error()
                && *status != StatusCode::REQUEST_TIMEOUT
                && *status != StatusCode::TOO_EARLY
                && *status != StatusCode::TOO_MANY_REQUESTS
    )
}

/// Run a bounded pool of durable ingestion workers.
pub(crate) async fn run_worker(state: AppState) {
    let concurrency = std::env::var("ASTER_INGESTION_WORKER_CONCURRENCY")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(1)
        .min(64);

    let mut workers = tokio::task::JoinSet::new();
    for _ in 0..concurrency {
        let worker_state = state.clone();
        workers.spawn(async move {
            run_worker_loop(worker_state).await;
        });
    }

    // Replace a worker if it exits or panics so one faulty task does not
    // permanently reduce ingestion capacity for this API replica.
    while let Some(result) = workers.join_next().await {
        match result {
            Ok(()) => tracing::warn!("event ingestion worker exited unexpectedly"),
            Err(error) => tracing::error!(%error, "event ingestion worker task failed"),
        }
        let worker_state = state.clone();
        workers.spawn(async move {
            run_worker_loop(worker_state).await;
        });
    }
}

/// Claim and persist batches until this worker task is cancelled or fails.
async fn run_worker_loop(state: AppState) {
    use std::time::Duration;

    let mut ticker = tokio::time::interval(Duration::from_secs(1));
    loop {
        ticker.tick().await;

        let batch = match state.postgres.claim_event_batch().await {
            Ok(Some(batch)) => batch,
            Ok(None) => continue,
            Err(error) => {
                tracing::warn!(%error, "could not claim an event ingestion batch");
                continue;
            }
        };

        let records = match serde_json::from_value::<Vec<EventRecord>>(batch.payload) {
            Ok(records) => records,
            Err(error) => {
                match state
                    .postgres
                    .fail_event_batch(batch.id, batch.lease_token, &error.to_string())
                    .await
                {
                    Ok(true) => tracing::error!(
                        batch_id = %batch.id,
                        project_id = %batch.project_id,
                        %error,
                        "event ingestion batch payload is permanently invalid and was dead-lettered"
                    ),
                    Ok(false) => tracing::warn!(
                        batch_id = %batch.id,
                        project_id = %batch.project_id,
                        "discarded malformed batch failure because its lease was lost"
                    ),
                    Err(storage_error) => tracing::error!(
                        batch_id = %batch.id,
                        project_id = %batch.project_id,
                        error = %storage_error,
                        "could not dead-letter malformed event batch"
                    ),
                }
                continue;
            }
        };

        // Keep long ClickHouse inserts alive by renewing the lease every minute.
        // The UUID fencing token prevents an expired worker from mutating a reclaimed row.
        let mut heartbeat = tokio::time::interval(Duration::from_secs(60));
        heartbeat.tick().await; // The first interval tick is immediate.
        // Reuse the durable queue batch ID as ClickHouse's insert deduplication token.
        // If ClickHouse committed the batch but the API lost the response, retrying this
        // exact batch is idempotent while its token remains in the table's deduplication log.
        let insert = state
            .clickhouse
            .insert_events(&records, batch.id);
        tokio::pin!(insert);

        let insert_result = loop {
            tokio::select! {
                result = &mut insert => break Some(result),
                _ = heartbeat.tick() => {
                    match state
                        .postgres
                        .renew_event_batch_lease(batch.id, batch.lease_token)
                        .await
                    {
                        Ok(true) => {}
                        Ok(false) => {
                            tracing::warn!(
                                batch_id = %batch.id,
                                project_id = %batch.project_id,
                                "event ingestion worker lost its lease; stopping batch processing"
                            );
                            break None;
                        }
                        Err(error) => tracing::warn!(
                            batch_id = %batch.id,
                            project_id = %batch.project_id,
                            %error,
                            "could not renew event ingestion lease; will retry heartbeat"
                        ),
                    }
                }
            }
        };

        let Some(insert_result) = insert_result else {
            continue;
        };

        match insert_result {
            Ok(()) => match state
                .postgres
                .complete_event_batch(batch.id, batch.lease_token)
                .await
            {
                Ok(true) => tracing::debug!(
                    batch_id = %batch.id,
                    project_id = %batch.project_id,
                    events = records.len(),
                    attempts = batch.attempts,
                    "event ingestion batch persisted"
                ),
                Ok(false) => tracing::warn!(
                    batch_id = %batch.id,
                    project_id = %batch.project_id,
                    "ClickHouse accepted the batch, but its lease was lost before acknowledgement"
                ),
                Err(error) => tracing::error!(
                    batch_id = %batch.id,
                    project_id = %batch.project_id,
                    %error,
                    "ClickHouse accepted an event batch but queue acknowledgement failed"
                ),
            },
            Err(error) if is_permanent_clickhouse_rejection(&error) => {
                match state
                    .postgres
                    .fail_event_batch(batch.id, batch.lease_token, &error.to_string())
                    .await
                {
                    Ok(true) => tracing::error!(
                        batch_id = %batch.id,
                        project_id = %batch.project_id,
                        attempts = batch.attempts,
                        %error,
                        "ClickHouse permanently rejected event batch; moved to dead-letter queue"
                    ),
                    Ok(false) => tracing::warn!(
                        batch_id = %batch.id,
                        project_id = %batch.project_id,
                        "discarded permanent ClickHouse rejection because its lease was lost"
                    ),
                    Err(storage_error) => tracing::error!(
                        batch_id = %batch.id,
                        project_id = %batch.project_id,
                        error = %storage_error,
                        "could not dead-letter permanently rejected event batch"
                    ),
                }
            }
            Err(error) => {
                match state
                    .postgres
                    .retry_event_batch(batch.id, batch.lease_token, &error.to_string())
                    .await
                {
                    Ok(Some(true)) => tracing::error!(
                        batch_id = %batch.id,
                        project_id = %batch.project_id,
                        attempts = batch.attempts,
                        %error,
                        "event ingestion batch exhausted its retry budget"
                    ),
                    Ok(Some(false)) => tracing::warn!(
                        batch_id = %batch.id,
                        project_id = %batch.project_id,
                        attempts = batch.attempts,
                        %error,
                        "event ingestion batch will be retried"
                    ),
                    Ok(None) => tracing::warn!(
                        batch_id = %batch.id,
                        project_id = %batch.project_id,
                        "discarded event batch retry because its lease was lost"
                    ),
                    Err(storage_error) => tracing::error!(
                        batch_id = %batch.id,
                        project_id = %batch.project_id,
                        error = %storage_error,
                        "could not schedule event ingestion retry"
                    ),
                }
            }
        }
    }
}

/// Import historical events for a project using the server-side administrator credential.
pub(crate) async fn import_historical_events(
    State(state): State<AppState>,
    Path(project_id): Path<Uuid>,
    headers: HeaderMap,
    Json(batch): Json<EventBatch>,
) -> Result<(StatusCode, Json<IngestResponse>), IngestError> {
    let token = bearer_token(&headers).ok_or(IngestError::Unauthorized)?;
    if state.admin_token.is_empty() || token != state.admin_token {
        return Err(IngestError::Unauthorized);
    }

    state.postgres.project_timezone(project_id).await?;
    validate_historical_batch(&batch.events)?;

    let records = batch
        .events
        .into_iter()
        .map(|event| {
            let occurred_at = event
                .occurred_at
                .ok_or(IngestError::Invalid("occurred_at is required"))?
                .format("%Y-%m-%d %H:%M:%S%.3f")
                .to_string();
            let properties = event
                .properties
                .unwrap_or_else(|| serde_json::json!({}))
                .to_string();

            Ok(EventRecord {
                event_id: event.event_id.unwrap_or_else(Uuid::new_v4),
                project_id,
                event_name: event.event_name,
                occurred_at,
                distinct_id: event.distinct_id,
                session_id: event.session_id,
                hostname: event.hostname,
                pathname: event.pathname,
                referrer_source: event.referrer_source.unwrap_or_default(),
                page_title: event.page_title.unwrap_or_default(),
                country_code: String::new(),
                region: String::new(),
                city: String::new(),
                device_type: "unknown".into(),
                browser: String::new(),
                operating_system: String::new(),
                browser_version: String::new(),
                operating_system_version: String::new(),
                screen_width: event.screen_width.unwrap_or_default(),
                properties,
                utm_source: event.utm_source.unwrap_or_default(),
                utm_medium: event.utm_medium.unwrap_or_default(),
                utm_campaign: event.utm_campaign.unwrap_or_default(),
                utm_content: event.utm_content.unwrap_or_default(),
                utm_term: event.utm_term.unwrap_or_default(),
            })
        })
        .collect::<Result<Vec<_>, IngestError>>()?;

    let event_ids = records.iter().map(|event| event.event_id).collect();
    let accepted = records.len();
    state
        .postgres
        .enqueue_event_batch(project_id, &records)
        .await?;

    Ok((
        StatusCode::ACCEPTED,
        Json(IngestResponse {
            accepted,
            event_ids,
        }),
    ))
}

fn validate_historical_batch(events: &[EventPayload]) -> Result<(), IngestError> {
    validate_batch(events)?;
    if events.iter().any(|event| event.occurred_at.is_none()) {
        return Err(IngestError::Invalid(
            "occurred_at is required for every imported event",
        ));
    }
    Ok(())
}

fn validate_batch(events: &[EventPayload]) -> Result<(), IngestError> {
    if events.is_empty() {
        return Err(IngestError::Invalid("events must not be empty"));
    }
    if events.len() > 100 {
        return Err(IngestError::Invalid(
            "a batch cannot contain more than 100 events",
        ));
    }

    let mut supplied_ids = HashSet::with_capacity(events.len());
    for event in events {
        validate_event(event)?;
        if event
            .event_id
            .is_some_and(|event_id| !supplied_ids.insert(event_id))
        {
            return Err(IngestError::Invalid(
                "event_id values must be unique within a batch",
            ));
        }
    }

    Ok(())
}

fn validate_event(event: &EventPayload) -> Result<(), IngestError> {
    if event.event_name.trim().is_empty() || event.event_name.len() > 100 {
        return Err(IngestError::Invalid(
            "event_name must contain between 1 and 100 bytes",
        ));
    }
    if event.distinct_id.trim().is_empty() || event.distinct_id.len() > 128 {
        return Err(IngestError::Invalid(
            "distinct_id must contain between 1 and 128 bytes",
        ));
    }
    if event.hostname.trim().is_empty() || event.hostname.len() > 253 {
        return Err(IngestError::Invalid(
            "hostname must contain between 1 and 253 bytes",
        ));
    }
    if !event.pathname.starts_with('/') || event.pathname.len() > 2048 {
        return Err(IngestError::Invalid(
            "pathname must start with / and be at most 2048 bytes",
        ));
    }
    if event
        .session_id
        .as_ref()
        .is_some_and(|value| value.len() > 128)
    {
        return Err(IngestError::Invalid("session_id is too long"));
    }
    if event
        .referrer_source
        .as_ref()
        .is_some_and(|value| value.len() > 253)
    {
        return Err(IngestError::Invalid("referrer_source is too long"));
    }
    if event
        .page_title
        .as_ref()
        .is_some_and(|value| value.len() > 512)
    {
        return Err(IngestError::Invalid("page_title is too long"));
    }
    if event.screen_width.is_some_and(|width| width > 16_384) {
        return Err(IngestError::Invalid("screen_width exceeds 16384"));
    }
    for value in [
        event.utm_source.as_ref(),
        event.utm_medium.as_ref(),
        event.utm_campaign.as_ref(),
        event.utm_content.as_ref(),
        event.utm_term.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        if value.len() > 256 {
            return Err(IngestError::Invalid("UTM values must not exceed 256 bytes"));
        }
    }

    if let Some(properties) = &event.properties {
        if !properties.is_object() {
            return Err(IngestError::Invalid("properties must be a JSON object"));
        }
        if properties
            .as_object()
            .is_some_and(|object| object.len() > 64)
        {
            return Err(IngestError::Invalid(
                "properties cannot contain more than 64 fields",
            ));
        }
        if properties.to_string().len() > 8192 {
            return Err(IngestError::Invalid("properties exceed 8192 bytes"));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_event() -> EventPayload {
        EventPayload {
            event_id: None,
            event_name: "pageview".into(),
            occurred_at: None,
            distinct_id: "visitor-1".into(),
            session_id: None,
            hostname: "example.com".into(),
            pathname: "/pricing".into(),
            referrer_source: None,
            page_title: None,
            screen_width: None,
            properties: None,
            utm_source: None,
            utm_medium: None,
            utm_campaign: None,
            utm_content: None,
            utm_term: None,
        }
    }

    #[test]
    fn clickhouse_permanent_client_rejections_are_not_retried() {
        for status in [
            StatusCode::BAD_REQUEST,
            StatusCode::UNAUTHORIZED,
            StatusCode::FORBIDDEN,
            StatusCode::NOT_FOUND,
            StatusCode::UNPROCESSABLE_ENTITY,
        ] {
            let error = StorageError::ClickHouseRejected {
                status,
                body: "permanent rejection".into(),
            };
            assert!(is_permanent_clickhouse_rejection(&error), "{status}");
        }
    }

    #[test]
    fn clickhouse_transient_client_rejections_are_retried() {
        for status in [
            StatusCode::REQUEST_TIMEOUT,
            StatusCode::TOO_EARLY,
            StatusCode::TOO_MANY_REQUESTS,
            StatusCode::INTERNAL_SERVER_ERROR,
            StatusCode::BAD_GATEWAY,
            StatusCode::SERVICE_UNAVAILABLE,
        ] {
            let error = StorageError::ClickHouseRejected {
                status,
                body: "transient rejection".into(),
            };
            assert!(!is_permanent_clickhouse_rejection(&error), "{status}");
        }
    }

    #[test]
    fn batch_accepts_one_hundred_valid_events() {
        let events = (0..100).map(|_| valid_event()).collect::<Vec<_>>();
        assert!(validate_batch(&events).is_ok());
    }

    #[test]
    fn batch_rejects_empty_and_over_limit_event_counts() {
        assert!(validate_batch(&[]).is_err());

        let events = (0..101).map(|_| valid_event()).collect::<Vec<_>>();
        assert!(validate_batch(&events).is_err());
    }

    #[test]
    fn batch_rejects_duplicate_supplied_event_ids() {
        let event_id = Uuid::new_v4();
        let mut first = valid_event();
        first.event_id = Some(event_id);
        let mut second = valid_event();
        second.event_id = Some(event_id);

        assert!(validate_batch(&[first, second]).is_err());
    }

    #[test]
    fn batch_allows_distinct_supplied_event_ids() {
        let mut first = valid_event();
        first.event_id = Some(Uuid::new_v4());
        let mut second = valid_event();
        second.event_id = Some(Uuid::new_v4());

        assert!(validate_batch(&[first, second]).is_ok());
    }

    #[test]
    fn historical_import_requires_original_timestamps() {
        let event = valid_event();
        assert!(validate_historical_batch(&[event]).is_err());
    }

    #[test]
    fn historical_import_accepts_events_with_original_timestamps() {
        let mut event = valid_event();
        event.occurred_at = Some(
            "2024-01-02T03:04:05Z"
                .parse()
                .expect("valid RFC 3339 timestamp"),
        );
        assert!(validate_historical_batch(&[event]).is_ok());
    }

    #[test]
    fn valid_event_is_accepted() {
        assert!(validate_event(&valid_event()).is_ok());
    }

    #[test]
    fn event_path_must_be_absolute() {
        let mut event = valid_event();
        event.pathname = "pricing".into();

        assert!(validate_event(&event).is_err());
    }

    #[test]
    fn properties_must_be_an_object() {
        let mut event = valid_event();
        event.properties = Some(Value::String("not an object".into()));

        assert!(validate_event(&event).is_err());
    }

    #[test]
    fn payload_rejects_unrecognized_fields() {
        let payload = r#"{"event_name":"pageview","distinct_id":"v1","hostname":"example.com","pathname":"/","ip":"192.0.2.1"}"#;
        assert!(serde_json::from_str::<EventPayload>(payload).is_err());
    }

    #[test]
    fn accepts_event_fields_at_their_documented_limits() {
        let mut event = valid_event();
        event.event_name = "e".repeat(100);
        event.distinct_id = "v".repeat(128);
        event.hostname = "h".repeat(253);
        event.pathname = format!("/{}", "p".repeat(2047));
        event.session_id = Some("s".repeat(128));
        event.referrer_source = Some("r".repeat(253));
        event.page_title = Some("t".repeat(512));
        event.screen_width = Some(16_384);
        event.properties = Some(serde_json::json!({"value": "x".repeat(8_180)}));

        assert!(validate_event(&event).is_ok());
    }

    #[test]
    fn rejects_event_fields_over_their_documented_limits() {
        let mut event = valid_event();
        event.event_name = "e".repeat(101);
        assert!(validate_event(&event).is_err());

        let mut event = valid_event();
        event.distinct_id = "v".repeat(129);
        assert!(validate_event(&event).is_err());

        let mut event = valid_event();
        event.hostname = "h".repeat(254);
        assert!(validate_event(&event).is_err());

        let mut event = valid_event();
        event.pathname = format!("/{}", "p".repeat(2048));
        assert!(validate_event(&event).is_err());

        let mut event = valid_event();
        event.session_id = Some("s".repeat(129));
        assert!(validate_event(&event).is_err());

        let mut event = valid_event();
        event.referrer_source = Some("r".repeat(254));
        assert!(validate_event(&event).is_err());

        let mut event = valid_event();
        event.page_title = Some("t".repeat(513));
        assert!(validate_event(&event).is_err());

        let mut event = valid_event();
        event.screen_width = Some(16_385);
        assert!(validate_event(&event).is_err());
    }

    #[test]
    fn string_field_limits_are_measured_in_utf8_bytes() {
        let mut event = valid_event();
        event.event_name = "é".repeat(50);
        assert!(validate_event(&event).is_ok());
        event.event_name = "é".repeat(51);
        assert!(validate_event(&event).is_err());

        let mut event = valid_event();
        event.distinct_id = "é".repeat(64);
        assert!(validate_event(&event).is_ok());
        event.distinct_id = "é".repeat(65);
        assert!(validate_event(&event).is_err());

        let mut event = valid_event();
        event.pathname = format!("/{}", "é".repeat(1023));
        assert!(validate_event(&event).is_ok());
        event.pathname = format!("/{}", "é".repeat(1024));
        assert!(validate_event(&event).is_err());
    }

    #[test]
    fn properties_serialized_limit_counts_utf8_bytes() {
        let mut event = valid_event();
        event.properties = Some(serde_json::json!({"value": "é".repeat(4090)}));
        assert_eq!(event.properties.as_ref().unwrap().to_string().len(), 8192);
        assert!(validate_event(&event).is_ok());

        event.properties = Some(serde_json::json!({"value": "é".repeat(4091)}));
        assert!(event.properties.as_ref().unwrap().to_string().len() > 8192);
        assert!(validate_event(&event).is_err());
    }

    #[test]
    fn properties_obey_field_count_and_serialized_byte_limits() {
        let mut event = valid_event();
        let properties = (0..64)
            .map(|index| (format!("key-{index}"), Value::Null))
            .collect::<serde_json::Map<_, _>>();
        event.properties = Some(Value::Object(properties));
        assert!(validate_event(&event).is_ok());

        let mut event = valid_event();
        let properties = (0..65)
            .map(|index| (format!("key-{index}"), Value::Null))
            .collect::<serde_json::Map<_, _>>();
        event.properties = Some(Value::Object(properties));
        assert!(validate_event(&event).is_err());

        let mut event = valid_event();
        event.properties = Some(serde_json::json!({"value": "x".repeat(8_181)}));
        assert!(validate_event(&event).is_err());
    }
    #[test]
    fn validates_utm_dimensions_at_their_byte_limit() {
        let mut event = valid_event();
        event.utm_source = Some("é".repeat(128));
        event.utm_medium = Some("m".repeat(256));
        event.utm_campaign = Some("c".repeat(256));
        event.utm_content = Some("x".repeat(256));
        event.utm_term = Some("t".repeat(256));
        assert!(validate_event(&event).is_ok());

        event.utm_campaign = Some("é".repeat(129));
        assert!(validate_event(&event).is_err());
    }
    #[test]
    fn excludes_exact_hostnames_and_wildcard_subdomains_case_insensitively() {
        let excluded = vec![
            "internal.example.com".to_owned(),
            "*.preview.example.com".to_owned(),
            "2001:db8::1".to_owned(),
        ];
        assert!(is_excluded_hostname("internal.example.com", &excluded));
        assert!(is_excluded_hostname("INTERNAL.EXAMPLE.COM.", &excluded));
        assert!(is_excluded_hostname(
            "pr-123.preview.example.com",
            &excluded
        ));
        assert!(!is_excluded_hostname("preview.example.com", &excluded));
        assert!(!is_excluded_hostname("www.example.com", &excluded));
        assert!(is_excluded_hostname("2001:0db8:0:0:0:0:0:1", &excluded));
    }

    #[test]
    fn excludes_matching_ipv4_and_ipv6_addresses_and_networks() {
        let ranges = vec![
            "192.168.1.10/32".to_owned(),
            "10.0.0.0/8".to_owned(),
            "2001:db8::/32".to_owned(),
        ];
        assert!(is_excluded_ip("192.168.1.10".parse().unwrap(), &ranges));
        assert!(is_excluded_ip("10.2.3.4".parse().unwrap(), &ranges));
        assert!(is_excluded_ip("2001:db8::42".parse().unwrap(), &ranges));
        assert!(!is_excluded_ip("198.51.100.10".parse().unwrap(), &ranges));
        assert!(!is_excluded_ip("2001:4860::1".parse().unwrap(), &ranges));
    }

    #[test]
    fn parses_desktop_browser_and_operating_system() {
        let info = parse_user_agent(Some(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
        ));

        assert_eq!(info.device_type, "desktop");
        assert_eq!(info.browser, "Chrome");
        assert!(info.operating_system.starts_with("Windows"));
        assert_eq!(info.browser_version, "120.0.0.0");
    }

    #[test]
    fn classifies_mobile_devices_and_crawlers() {
        let mobile = parse_user_agent(Some(
            "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1",
        ));
        assert_eq!(mobile.device_type, "mobile");

        let crawler = parse_user_agent(Some(
            "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)",
        ));
        assert_eq!(crawler.device_type, "bot");
    }

    #[test]
    fn missing_user_agent_is_classified_as_unknown() {
        assert_eq!(parse_user_agent(None).device_type, "unknown");
    }
}
