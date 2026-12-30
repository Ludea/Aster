//! PostgreSQL and ClickHouse storage adapters.

mod organization_access;
pub use organization_access::{
    OidcLoginTransaction, OidcUser, OrganizationAuditEvent, OrganizationAuditFilter,
    OrganizationInvitation, OrganizationMembership, UserSecurityEvent, UserSession,
    UserSessionRecord,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use chrono::{DateTime, NaiveDate, Utc};
use http_body_util::{BodyExt, Full};
use hyper::{
    Request, StatusCode, Uri,
    header::{AUTHORIZATION, CONTENT_TYPE},
};
use hyper_util::{
    client::legacy::{
        Client,
        connect::{Connected, Connection},
    },
    rt::{TokioExecutor, TokioIo},
};
use pin_project_lite::pin_project;
use rustls::{ClientConfig, RootCertStore};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{
    future::Future,
    io,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};
use thiserror::Error;
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
};
use tokio_rustls::{TlsConnector, client::TlsStream};
use tower_service::Service;
use url::Url;
use uuid::Uuid;

type BoxError = Box<dyn std::error::Error + Send + Sync>;
type ConnectFuture = Pin<Box<dyn Future<Output = Result<HyperConnection, BoxError>> + Send>>;
type ClickHouseHttpClient = Client<TcpConnector, Full<Bytes>>;

pin_project! {
    #[project = MaybeTlsStreamProj]
    enum MaybeTlsStream {
        Plain {
            #[pin]
            stream: TcpStream,
        },
        Tls {
            #[pin]
            stream: TlsStream<TcpStream>,
        },
    }
}

impl AsyncRead for MaybeTlsStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.project() {
            MaybeTlsStreamProj::Plain { stream } => stream.poll_read(cx, buffer),
            MaybeTlsStreamProj::Tls { stream } => stream.poll_read(cx, buffer),
        }
    }
}

impl AsyncWrite for MaybeTlsStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.project() {
            MaybeTlsStreamProj::Plain { stream } => stream.poll_write(cx, buffer),
            MaybeTlsStreamProj::Tls { stream } => stream.poll_write(cx, buffer),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.project() {
            MaybeTlsStreamProj::Plain { stream } => stream.poll_flush(cx),
            MaybeTlsStreamProj::Tls { stream } => stream.poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.project() {
            MaybeTlsStreamProj::Plain { stream } => stream.poll_shutdown(cx),
            MaybeTlsStreamProj::Tls { stream } => stream.poll_shutdown(cx),
        }
    }
}

pin_project! {
    struct HyperConnection {
        #[pin]
        io: TokioIo<MaybeTlsStream>,
    }
}

impl hyper::rt::Read for HyperConnection {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: hyper::rt::ReadBufCursor<'_>,
    ) -> Poll<io::Result<()>> {
        self.project().io.poll_read(cx, buffer)
    }
}

impl hyper::rt::Write for HyperConnection {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.project().io.poll_write(cx, buffer)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.project().io.poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.project().io.poll_shutdown(cx)
    }
}

impl Connection for HyperConnection {
    fn connected(&self) -> Connected {
        Connected::new()
    }
}

#[derive(Clone)]
struct TcpConnector {
    tls: TlsConnector,
}

impl Service<Uri> for TcpConnector {
    type Response = HyperConnection;
    type Error = BoxError;
    type Future = ConnectFuture;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, uri: Uri) -> Self::Future {
        let tls = self.tls.clone();

        Box::pin(async move {
            let host = uri
                .host()
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "URI has no host"))?
                .to_owned();
            let use_tls = uri.scheme_str() == Some("https");
            let port = uri.port_u16().unwrap_or(if use_tls { 443 } else { 80 });
            let stream = TcpStream::connect((host.as_str(), port)).await?;

            let stream = if use_tls {
                let server_name =
                    rustls::pki_types::ServerName::try_from(host).map_err(io::Error::other)?;
                MaybeTlsStream::Tls {
                    stream: tls.connect(server_name, stream).await?,
                }
            } else {
                MaybeTlsStream::Plain { stream }
            };

            Ok(HyperConnection {
                io: TokioIo::new(stream),
            })
        })
    }
}

#[allow(deprecated)]
fn ring_crypto_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("PostgreSQL operation failed: {0}")]
    Postgres(#[from] sqlx::Error),
    #[error("PostgreSQL migration failed: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),
    #[error("organization access operation rejected: {0}")]
    OrganizationAccess(&'static str),
    #[error("event ingestion queue capacity reached")]
    QueueFull,
    #[error("event batch contains a missing or invalid event_id")]
    InvalidEventId,
    #[error("project ingestion rate limit exceeded; retry after {0} seconds")]
    RateLimited(u64),
    #[error("ClickHouse TLS configuration failed: {0}")]
    TlsConfig(#[from] rustls::Error),
    #[error("ClickHouse HTTP transport failed: {0}")]
    HttpTransport(#[from] hyper_util::client::legacy::Error),
    #[error("ClickHouse response body failed: {0}")]
    HttpBody(#[from] hyper::Error),
    #[error("invalid ClickHouse endpoint URL: {0}")]
    Endpoint(#[from] url::ParseError),
    #[error("unsafe Slack webhook URL")]
    UnsafeWebhookUrl,
    #[error("invalid Google Search Console site property")]
    UnsafeGoogleSiteUrl,
    #[error("Google API rejected the request ({status}): {body}")]
    GoogleApiRejected { status: StatusCode, body: String },
    #[error("Email API rejected the request ({status}): {body}")]
    EmailApiRejected { status: StatusCode, body: String },
    #[error("invalid ClickHouse HTTP request: {0}")]
    HttpRequest(#[from] hyper::http::Error),
    #[error("event serialization failed: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("ClickHouse rejected the insert ({status}): {body}")]
    ClickHouseRejected { status: StatusCode, body: String },
    #[error("ClickHouse rejected the query ({status}): {body}")]
    ClickHouseQueryRejected { status: StatusCode, body: String },
    #[error("DNS-over-HTTPS resolver rejected the query ({status}): {body}")]
    DnsResolverRejected { status: StatusCode, body: String },
    #[error("DNS-over-HTTPS query timed out")]
    DnsResolverTimeout,
    #[error("OIDC provider rejected the request ({status}): {body}")]
    OidcProviderRejected { status: StatusCode, body: String },
    #[error("OIDC provider request timed out")]
    OidcProviderTimeout,
    #[error("OIDC provider response exceeded the size limit")]
    OidcProviderResponseTooLarge,
    #[error("unsafe OIDC provider endpoint")]
    UnsafeOidcEndpoint,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Organization {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Project {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub name: String,
    pub domain: Option<String>,
    pub domain_verified_at: Option<DateTime<Utc>>,
    pub platform: String,
    pub timezone: String,
    pub created_at: DateTime<Utc>,
}

pub struct NewGoal<'a> {
    pub project_id: Uuid,
    pub name: &'a str,
    pub goal_type: &'a str,
    pub event_name: Option<&'a str>,
    pub pathname: Option<&'a str>,
    pub revenue_property: Option<&'a str>,
    pub currency_property: Option<&'a str>,
    pub property_filters: &'a serde_json::Value,
}

pub struct ProjectAlertSettingsInput<'a> {
    pub project_id: Uuid,
    pub spike_enabled: bool,
    pub spike_threshold: i32,
    pub drop_enabled: bool,
    pub drop_threshold: i32,
    pub webhook_url: Option<&'a str>,
    pub weekly_report_enabled: Option<bool>,
    pub monthly_report_enabled: Option<bool>,
    pub email_recipients: Option<&'a [String]>,
    pub weekly_email_report_enabled: Option<bool>,
    pub monthly_email_report_enabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct ProjectAlertSettings {
    pub project_id: Uuid,
    pub spike_enabled: bool,
    pub spike_threshold: i32,
    pub drop_enabled: bool,
    pub drop_threshold: i32,
    pub webhook_url: Option<String>,
    pub last_spike_notified_at: Option<DateTime<Utc>>,
    pub last_drop_notified_at: Option<DateTime<Utc>>,
    pub weekly_report_enabled: bool,
    pub monthly_report_enabled: bool,
    pub last_weekly_report_period: Option<String>,
    pub last_monthly_report_period: Option<String>,
    pub email_recipients: Vec<String>,
    pub weekly_email_report_enabled: bool,
    pub monthly_email_report_enabled: bool,
    pub last_weekly_email_report_period: Option<String>,
    pub last_monthly_email_report_period: Option<String>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Goal {
    pub id: Uuid,
    pub project_id: Uuid,
    pub name: String,
    pub goal_type: String,
    pub event_name: Option<String>,
    pub pathname: Option<String>,
    pub revenue_property: Option<String>,
    pub currency_property: Option<String>,
    pub property_filters: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ProjectDomainChallenge {
    pub domain: String,
    pub token: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct ApiKeyInfo {
    pub id: Uuid,
    pub project_id: Uuid,
    pub key_prefix: String,
    pub scope: String,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ApiKeyAuthorization {
    pub project_id: Uuid,
    pub scope: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct ShareLink {
    pub id: Uuid,
    pub project_id: Uuid,
    pub name: String,
    pub token_prefix: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct AnalyticsAnnotation {
    pub id: Uuid,
    pub project_id: Uuid,
    pub annotation_date: NaiveDate,
    pub label: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct SavedSegment {
    pub id: Uuid,
    pub project_id: Uuid,
    pub name: String,
    pub filters: serde_json::Value,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct SavedFunnel {
    pub id: Uuid,
    pub project_id: Uuid,
    pub name: String,
    pub steps: serde_json::Value,
    pub mode: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct IngestionQueueMetrics {
    pub pending_batches: i64,
    pub processing_batches: i64,
    pub stale_processing_batches: i64,
    pub failed_batches: i64,
    pub retrying_batches: i64,
    pub oldest_pending_age_seconds: i64,
    pub oldest_processing_age_seconds: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct ProjectIngestionQueueMetrics {
    pub project_id: Uuid,
    pub pending_batches: i64,
    pub processing_batches: i64,
    pub stale_processing_batches: i64,
    pub failed_batches: i64,
    pub retrying_batches: i64,
    pub oldest_pending_age_seconds: i64,
    pub oldest_processing_age_seconds: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct FailedEventBatch {
    pub id: Uuid,
    pub project_id: Uuid,
    pub attempts: i32,
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PendingEventBatch {
    pub id: Uuid,
    pub project_id: Uuid,
    pub payload: serde_json::Value,
    pub attempts: i32,
    pub lease_token: Uuid,
}

#[derive(Clone)]
pub struct PostgresStore {
    pub(crate) pool: PgPool,
}

impl PostgresStore {
    pub async fn connect(url: &str) -> Result<Self, StorageError> {
        let pool = PgPoolOptions::new()
            .max_connections(10)
            .connect(url)
            .await?;
        sqlx::migrate!("../../migrations").run(&pool).await?;

        Ok(Self { pool })
    }

    /// Persist an enriched batch before acknowledging it to the caller.
    ///
    /// The environment limits are shared by every API replica because admission is
    /// serialized with a PostgreSQL transaction-scoped advisory lock.
    pub async fn enqueue_event_batch<T: Serialize>(
        &self,
        project_id: Uuid,
        records: &[T],
    ) -> Result<Uuid, StorageError> {
        let global_limit = std::env::var("ASTER_INGESTION_QUEUE_MAX_PENDING")
            .ok()
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|value| *value > 0)
            .unwrap_or(100_000);
        let project_limit = std::env::var("ASTER_INGESTION_QUEUE_MAX_PENDING_PER_PROJECT")
            .ok()
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|value| *value > 0)
            .unwrap_or(10_000);
        let rate_per_second = std::env::var("ASTER_INGESTION_RATE_LIMIT_PER_SECOND")
            .ok()
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or(10.0);
        let burst = std::env::var("ASTER_INGESTION_RATE_LIMIT_BURST")
            .ok()
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|value| value.is_finite() && *value >= 1.0)
            .unwrap_or(100.0);

        self.enqueue_event_batch_with_limits(
            project_id,
            records,
            global_limit,
            project_limit,
            rate_per_second,
            burst,
        )
        .await
    }

    /// Enqueue with explicit queue and per-project rate limits. Limits are enforced
    /// inside the same transaction so rejected batches consume neither capacity nor tokens.
    pub async fn enqueue_event_batch_with_limits<T: Serialize>(
        &self,
        project_id: Uuid,
        records: &[T],
        global_limit: i64,
        project_limit: i64,
        rate_per_second: f64,
        burst: f64,
    ) -> Result<Uuid, StorageError> {
        let id = Uuid::new_v4();
        let payload = serde_json::to_value(records)?;
        let mut tx = self.pool.begin().await?;

        // A single database-wide lock makes queue capacity checks and admission atomic
        // across all API replicas. Token-bucket rows are additionally project-scoped.
        sqlx::query("SELECT pg_advisory_xact_lock(781234567890123)")
            .execute(&mut *tx)
            .await?;

        let global_pending = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM event_ingestion_queue WHERE status IN ('pending', 'processing')",
        )
        .fetch_one(&mut *tx)
        .await?;
        let project_pending = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM event_ingestion_queue WHERE project_id = $1 AND status IN ('pending', 'processing')",
        )
        .bind(project_id)
        .fetch_one(&mut *tx)
        .await?;

        if global_pending >= global_limit || project_pending >= project_limit {
            return Err(StorageError::QueueFull);
        }

        let admitted = sqlx::query_scalar::<_, Uuid>(
            r#"
            INSERT INTO project_ingestion_rate_limits (project_id, tokens, updated_at)
            VALUES ($1, $2 - 1, now())
            ON CONFLICT (project_id) DO UPDATE
            SET tokens = GREATEST(
                    0.0,
                    LEAST($2, project_ingestion_rate_limits.tokens
                        + EXTRACT(EPOCH FROM (now() - project_ingestion_rate_limits.updated_at)) * $3) - 1.0
                ),
                updated_at = now()
            WHERE LEAST($2, project_ingestion_rate_limits.tokens
                + EXTRACT(EPOCH FROM (now() - project_ingestion_rate_limits.updated_at)) * $3) >= 1.0
            RETURNING project_id
            "#,
        )
        .bind(project_id)
        .bind(burst)
        .bind(rate_per_second)
        .fetch_optional(&mut *tx)
        .await?;

        if admitted.is_none() {
            let retry_after = sqlx::query_scalar::<_, i64>(
                r#"
                SELECT GREATEST(
                    1,
                    CEIL((1.0 - LEAST($2, tokens
                        + EXTRACT(EPOCH FROM (now() - updated_at)) * $3)) / $3)::bigint
                )
                FROM project_ingestion_rate_limits
                WHERE project_id = $1
                "#,
            )
            .bind(project_id)
            .bind(burst)
            .bind(rate_per_second)
            .fetch_one(&mut *tx)
            .await?;
            return Err(StorageError::RateLimited(retry_after as u64));
        }

        sqlx::query(
            "INSERT INTO event_ingestion_queue (id, project_id, payload) VALUES ($1, $2, $3)",
        )
        .bind(id)
        .bind(project_id)
        .bind(payload)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Enqueue only event IDs that have not previously been accepted for this project.
    /// Deduplication and queue admission share one transaction across all API replicas.
    pub async fn enqueue_event_batch_idempotent<T: Serialize>(
        &self,
        project_id: Uuid,
        records: &[T],
    ) -> Result<Vec<Uuid>, StorageError> {
        let global_limit = std::env::var("ASTER_INGESTION_QUEUE_MAX_PENDING")
            .ok()
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|value| *value > 0)
            .unwrap_or(100_000);
        let project_limit = std::env::var("ASTER_INGESTION_QUEUE_MAX_PENDING_PER_PROJECT")
            .ok()
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|value| *value > 0)
            .unwrap_or(10_000);
        let rate_per_second = std::env::var("ASTER_INGESTION_RATE_LIMIT_PER_SECOND")
            .ok()
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or(10.0);
        let burst = std::env::var("ASTER_INGESTION_RATE_LIMIT_BURST")
            .ok()
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|value| value.is_finite() && *value >= 1.0)
            .unwrap_or(100.0);

        let serialized = serde_json::to_value(records)?;
        let serialized_records = serialized.as_array().ok_or(StorageError::InvalidEventId)?;
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(781234567890123)")
            .execute(&mut *tx)
            .await?;

        // Keep each key for at least as long as its ClickHouse row can exist.
        sqlx::query("DELETE FROM event_ingestion_dedup WHERE expires_at <= now()")
            .execute(&mut *tx)
            .await?;

        let mut accepted_records = Vec::with_capacity(serialized_records.len());
        let mut accepted_ids = Vec::with_capacity(serialized_records.len());
        for record in serialized_records {
            let event_id = record
                .get("event_id")
                .and_then(serde_json::Value::as_str)
                .and_then(|value| Uuid::parse_str(value).ok())
                .ok_or(StorageError::InvalidEventId)?;
            let inserted = sqlx::query_scalar::<_, Uuid>(
                r#"
                INSERT INTO event_ingestion_dedup (project_id, event_id, expires_at)
                VALUES (
                    $1,
                    $2,
                    GREATEST(
                        now(),
                        COALESCE(($3->>'occurred_at')::timestamptz, now())
                    ) + INTERVAL '25 months'
                )
                ON CONFLICT (project_id, event_id) DO NOTHING
                RETURNING event_id
                "#,
            )
            .bind(project_id)
            .bind(event_id)
            .bind(record)
            .fetch_optional(&mut *tx)
            .await?;
            if inserted.is_some() {
                accepted_records.push(record.clone());
                accepted_ids.push(event_id);
            }
        }

        if accepted_records.is_empty() {
            tx.commit().await?;
            return Ok(accepted_ids);
        }

        let global_pending = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM event_ingestion_queue WHERE status IN ('pending', 'processing')",
        )
        .fetch_one(&mut *tx)
        .await?;
        let project_pending = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM event_ingestion_queue WHERE project_id = $1 AND status IN ('pending', 'processing')",
        )
        .bind(project_id)
        .fetch_one(&mut *tx)
        .await?;
        if global_pending >= global_limit || project_pending >= project_limit {
            return Err(StorageError::QueueFull);
        }

        let admitted = sqlx::query_scalar::<_, Uuid>(
            r#"
            INSERT INTO project_ingestion_rate_limits (project_id, tokens, updated_at)
            VALUES ($1, $2 - 1, now())
            ON CONFLICT (project_id) DO UPDATE
            SET tokens = GREATEST(0.0, LEAST($2, project_ingestion_rate_limits.tokens
                + EXTRACT(EPOCH FROM (now() - project_ingestion_rate_limits.updated_at)) * $3) - 1.0),
                updated_at = now()
            WHERE LEAST($2, project_ingestion_rate_limits.tokens
                + EXTRACT(EPOCH FROM (now() - project_ingestion_rate_limits.updated_at)) * $3) >= 1.0
            RETURNING project_id
            "#,
        )
        .bind(project_id)
        .bind(burst)
        .bind(rate_per_second)
        .fetch_optional(&mut *tx)
        .await?;
        if admitted.is_none() {
            let retry_after = sqlx::query_scalar::<_, i64>(
                r#"
                SELECT GREATEST(1, CEIL((1.0 - LEAST($2, tokens
                    + EXTRACT(EPOCH FROM (now() - updated_at)) * $3)) / $3)::bigint)
                FROM project_ingestion_rate_limits WHERE project_id = $1
                "#,
            )
            .bind(project_id)
            .bind(burst)
            .bind(rate_per_second)
            .fetch_one(&mut *tx)
            .await?;
            return Err(StorageError::RateLimited(retry_after as u64));
        }

        sqlx::query(
            "INSERT INTO event_ingestion_queue (id, project_id, payload) VALUES ($1, $2, $3)",
        )
        .bind(Uuid::new_v4())
        .bind(project_id)
        .bind(serde_json::Value::Array(accepted_records))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(accepted_ids)
    }

    /// Claim one due batch. SKIP LOCKED allows multiple API replicas to run workers safely.
    pub async fn claim_event_batch(&self) -> Result<Option<PendingEventBatch>, StorageError> {
        self.claim_event_batch_for_project(None).await
    }

    /// Claim a due batch for one project. This scoped variant keeps integration tests
    /// independent when they share a PostgreSQL database and run concurrently.
    async fn claim_event_batch_for_project(
        &self,
        project_id: Option<Uuid>,
    ) -> Result<Option<PendingEventBatch>, StorageError> {
        let mut tx = self.pool.begin().await?;
        let lease_token = Uuid::new_v4();

        // A worker that repeatedly crashes on its final lease must not strand a row forever.
        sqlx::query(
            r#"
            UPDATE event_ingestion_queue
            SET status = 'failed',
                locked_at = NULL,
                lease_token = NULL,
                last_error = COALESCE(last_error, 'worker lease expired after retry budget')
            WHERE status = 'processing'
              AND attempts >= 10
              AND locked_at < now() - INTERVAL '5 minutes'
            "#,
        )
        .execute(&mut *tx)
        .await?;

        let batch = sqlx::query_as::<_, PendingEventBatch>(
            r#"
            WITH candidate AS (
                SELECT id
                FROM event_ingestion_queue
                WHERE ($1::uuid IS NULL OR project_id = $1)
                  AND (
                    (status = 'pending' AND available_at <= now())
                    OR (status = 'processing'
                        AND locked_at < now() - INTERVAL '5 minutes'
                        AND attempts < 10)
                  )
                ORDER BY available_at, created_at, id
                FOR UPDATE SKIP LOCKED
                LIMIT 1
            )
            UPDATE event_ingestion_queue AS queue
            SET status = 'processing',
                attempts = queue.attempts + 1,
                locked_at = now(),
                lease_token = $2
            FROM candidate
            WHERE queue.id = candidate.id
            RETURNING queue.id, queue.project_id, queue.payload, queue.attempts, queue.lease_token
            "#,
        )
        .bind(project_id)
        .bind(lease_token)
        .fetch_optional(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(batch)
    }

    /// Extend a live lease only while its fencing token still owns the batch.
    pub async fn renew_event_batch_lease(
        &self,
        id: Uuid,
        lease_token: Uuid,
    ) -> Result<bool, StorageError> {
        let renewed = sqlx::query_scalar::<_, Uuid>(
            r#"
            UPDATE event_ingestion_queue
            SET locked_at = now()
            WHERE id = $1
              AND lease_token = $2
              AND status = 'processing'
              AND locked_at > now() - INTERVAL '5 minutes'
            RETURNING id
            "#,
        )
        .bind(id)
        .bind(lease_token)
        .fetch_optional(&self.pool)
        .await?;
        Ok(renewed.is_some())
    }

    /// Remove a batch only after ClickHouse confirms the insert and the lease still matches.
    pub async fn complete_event_batch(
        &self,
        id: Uuid,
        lease_token: Uuid,
    ) -> Result<bool, StorageError> {
        let deleted = sqlx::query(
            "DELETE FROM event_ingestion_queue WHERE id = $1 AND lease_token = $2 AND status = 'processing' AND locked_at > now() - INTERVAL '5 minutes'",
        )
        .bind(id)
        .bind(lease_token)
        .execute(&self.pool)
        .await?;
        Ok(deleted.rows_affected() == 1)
    }

    /// Move a permanently invalid batch to the dead-letter queue without retrying it.
    /// The lease token fences stale workers from changing a reclaimed batch.
    pub async fn fail_event_batch(
        &self,
        id: Uuid,
        lease_token: Uuid,
        error: &str,
    ) -> Result<bool, StorageError> {
        let failed = sqlx::query_scalar::<_, Uuid>(
            r#"
            UPDATE event_ingestion_queue
            SET status = 'failed',
                available_at = now(),
                locked_at = NULL,
                lease_token = NULL,
                last_error = left($3, 1000)
            WHERE id = $1
              AND lease_token = $2
              AND status = 'processing'
              AND locked_at > now() - INTERVAL '5 minutes'
            RETURNING id
            "#,
        )
        .bind(id)
        .bind(lease_token)
        .bind(error)
        .fetch_optional(&self.pool)
        .await?;
        Ok(failed.is_some())
    }

    /// Retry transient failures with bounded exponential backoff; retain terminal failures.
    /// A missing result means the worker no longer owns the lease and must not mutate the row.
    pub async fn retry_event_batch(
        &self,
        id: Uuid,
        lease_token: Uuid,
        error: &str,
    ) -> Result<Option<bool>, StorageError> {
        let status = sqlx::query_scalar::<_, String>(
            r#"
            UPDATE event_ingestion_queue
            SET status = CASE WHEN attempts >= 10 THEN 'failed' ELSE 'pending' END,
                available_at = now() + make_interval(secs =>
                    LEAST(300, power(2, LEAST(attempts, 9))::integer)),
                locked_at = NULL,
                lease_token = NULL,
                last_error = left($3, 1000)
            WHERE id = $1
              AND lease_token = $2
              AND status = 'processing'
              AND locked_at > now() - INTERVAL '5 minutes'
            RETURNING status
            "#,
        )
        .bind(id)
        .bind(lease_token)
        .bind(error)
        .fetch_optional(&self.pool)
        .await?;
        Ok(status.map(|status| status == "failed"))
    }

    /// Aggregate queue health without exposing event payloads.
    pub async fn ingestion_queue_metrics(&self) -> Result<IngestionQueueMetrics, StorageError> {
        Ok(sqlx::query_as::<_, IngestionQueueMetrics>(
            r#"
            SELECT
                count(*) FILTER (WHERE status = 'pending')::bigint AS pending_batches,
                count(*) FILTER (WHERE status = 'processing')::bigint AS processing_batches,
                count(*) FILTER (
                    WHERE status = 'processing'
                      AND locked_at < now() - INTERVAL '5 minutes'
                )::bigint AS stale_processing_batches,
                count(*) FILTER (WHERE status = 'failed')::bigint AS failed_batches,
                count(*) FILTER (WHERE status = 'pending' AND attempts > 0)::bigint AS retrying_batches,
                COALESCE(
                    FLOOR(EXTRACT(EPOCH FROM (now() - min(created_at)
                        FILTER (WHERE status = 'pending'))))::bigint,
                    0
                ) AS oldest_pending_age_seconds,
                COALESCE(
                    FLOOR(EXTRACT(EPOCH FROM (now() - min(locked_at)
                        FILTER (WHERE status = 'processing'))))::bigint,
                    0
                ) AS oldest_processing_age_seconds
            FROM event_ingestion_queue
            "#,
        )
        .fetch_one(&self.pool)
        .await?)
    }

    /// Aggregate queue health independently for every project with queued work.
    pub async fn ingestion_queue_metrics_by_project(
        &self,
    ) -> Result<Vec<ProjectIngestionQueueMetrics>, StorageError> {
        Ok(sqlx::query_as::<_, ProjectIngestionQueueMetrics>(
            r#"
            SELECT
                project_id,
                count(*) FILTER (WHERE status = 'pending')::bigint AS pending_batches,
                count(*) FILTER (WHERE status = 'processing')::bigint AS processing_batches,
                count(*) FILTER (
                    WHERE status = 'processing'
                      AND locked_at < now() - INTERVAL '5 minutes'
                )::bigint AS stale_processing_batches,
                count(*) FILTER (WHERE status = 'failed')::bigint AS failed_batches,
                count(*) FILTER (WHERE status = 'pending' AND attempts > 0)::bigint AS retrying_batches,
                COALESCE(
                    FLOOR(EXTRACT(EPOCH FROM (now() - min(created_at)
                        FILTER (WHERE status = 'pending'))))::bigint,
                    0
                ) AS oldest_pending_age_seconds,
                COALESCE(
                    FLOOR(EXTRACT(EPOCH FROM (now() - min(locked_at)
                        FILTER (WHERE status = 'processing'))))::bigint,
                    0
                ) AS oldest_processing_age_seconds
            FROM event_ingestion_queue
            GROUP BY project_id
            ORDER BY project_id
            "#,
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// Return a bounded page of dead-letter metadata; payloads are intentionally omitted.
    pub async fn list_failed_event_batches(
        &self,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<FailedEventBatch>, StorageError> {
        Ok(sqlx::query_as::<_, FailedEventBatch>(
            r#"
            SELECT id, project_id, attempts, last_error, created_at
            FROM event_ingestion_queue
            WHERE status = 'failed'
            ORDER BY created_at, id
            LIMIT $1 OFFSET $2
            "#,
        )
        .bind(limit.clamp(1, 100))
        .bind(offset.clamp(0, 100_000))
        .fetch_all(&self.pool)
        .await?)
    }

    /// Requeue one dead-letter batch for an explicit operator replay.
    pub async fn replay_failed_event_batch(&self, id: Uuid) -> Result<bool, StorageError> {
        let result = sqlx::query(
            r#"
            UPDATE event_ingestion_queue
            SET status = 'pending',
                attempts = 0,
                available_at = now(),
                locked_at = NULL,
                lease_token = NULL,
                last_error = NULL
            WHERE id = $1 AND status = 'failed'
            "#,
        )
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn list_organizations(&self) -> Result<Vec<Organization>, StorageError> {
        Ok(sqlx::query_as::<_, Organization>(
            "SELECT id, name, slug, created_at FROM organizations ORDER BY created_at, name",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn create_organization(
        &self,
        name: &str,
        slug: &str,
    ) -> Result<Organization, StorageError> {
        Ok(sqlx::query_as::<_, Organization>(
            "INSERT INTO organizations (name, slug) VALUES ($1, $2) RETURNING id, name, slug, created_at",
        )
        .bind(name)
        .bind(slug)
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn list_projects(&self, organization_id: Uuid) -> Result<Vec<Project>, StorageError> {
        Ok(sqlx::query_as::<_, Project>(
            "SELECT id, organization_id, name, domain, domain_verified_at, platform, timezone, created_at FROM projects WHERE organization_id = $1 ORDER BY created_at, name",
        )
        .bind(organization_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn create_project(
        &self,
        organization_id: Uuid,
        name: &str,
        platform: &str,
        timezone: &str,
    ) -> Result<Project, StorageError> {
        Ok(sqlx::query_as::<_, Project>(
            "INSERT INTO projects (organization_id, name, platform, timezone) VALUES ($1, $2, $3, $4) RETURNING id, organization_id, name, domain, domain_verified_at, platform, timezone, created_at",
        )
        .bind(organization_id)
        .bind(name)
        .bind(platform)
        .bind(timezone)
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn project_exists(&self, project_id: Uuid) -> Result<bool, StorageError> {
        Ok(
            sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM projects WHERE id = $1)")
                .bind(project_id)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    pub async fn project_excluded_ip_ranges(
        &self,
        project_id: Uuid,
    ) -> Result<Vec<String>, StorageError> {
        Ok(sqlx::query_scalar::<_, Vec<String>>(
            "SELECT excluded_ip_ranges FROM project_internal_traffic_settings WHERE project_id = $1",
        )
        .bind(project_id)
        .fetch_optional(&self.pool)
        .await?
        .unwrap_or_default())
    }

    pub async fn project_excluded_hostnames(
        &self,
        project_id: Uuid,
    ) -> Result<Vec<String>, StorageError> {
        Ok(sqlx::query_scalar::<_, Vec<String>>(
            "SELECT excluded_hostnames FROM project_internal_traffic_settings WHERE project_id = $1",
        )
        .bind(project_id)
        .fetch_optional(&self.pool)
        .await?
        .unwrap_or_default())
    }

    pub async fn update_project_internal_traffic_settings(
        &self,
        project_id: Uuid,
        excluded_ip_ranges: Option<&[String]>,
        excluded_hostnames: Option<&[String]>,
        actor_user_id: Option<Uuid>,
    ) -> Result<(Vec<String>, Vec<String>), StorageError> {
        let mut tx = self.pool.begin().await?;
        if let Some(hostnames) = excluded_hostnames {
            sqlx::query(
                "INSERT INTO project_internal_traffic_settings (project_id, excluded_hostnames) VALUES ($1, $2) ON CONFLICT (project_id) DO UPDATE SET excluded_hostnames = EXCLUDED.excluded_hostnames, updated_at = now()",
            ).bind(project_id).bind(hostnames).execute(&mut *tx).await?;
        }
        if let Some(ranges) = excluded_ip_ranges {
            sqlx::query(
                "INSERT INTO project_internal_traffic_settings (project_id, excluded_ip_ranges) VALUES ($1, $2) ON CONFLICT (project_id) DO UPDATE SET excluded_ip_ranges = EXCLUDED.excluded_ip_ranges, updated_at = now()",
            ).bind(project_id).bind(ranges).execute(&mut *tx).await?;
        }
        let ranges = sqlx::query_scalar::<_, Vec<String>>(
            "SELECT excluded_ip_ranges FROM project_internal_traffic_settings WHERE project_id = $1",
        ).bind(project_id).fetch_optional(&mut *tx).await?.unwrap_or_default();
        let hostnames = sqlx::query_scalar::<_, Vec<String>>(
            "SELECT excluded_hostnames FROM project_internal_traffic_settings WHERE project_id = $1",
        ).bind(project_id).fetch_optional(&mut *tx).await?.unwrap_or_default();
        if excluded_ip_ranges.is_some() || excluded_hostnames.is_some() {
            sqlx::query(
                "INSERT INTO organization_audit_log (organization_id, actor_user_id, action, metadata) SELECT organization_id, $2, 'project.internal_traffic_settings_updated', $3 FROM projects WHERE id = $1",
            ).bind(project_id).bind(actor_user_id).bind(serde_json::json!({
                "project_id": project_id,
                "excluded_ip_ranges": ranges,
                "excluded_hostnames": hostnames
            })).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok((ranges, hostnames))
    }

    pub async fn set_project_excluded_ip_ranges(
        &self,
        project_id: Uuid,
        ranges: &[String],
    ) -> Result<Vec<String>, StorageError> {
        Ok(sqlx::query_scalar::<_, Vec<String>>(
            "INSERT INTO project_internal_traffic_settings (project_id, excluded_ip_ranges) VALUES ($1, $2) ON CONFLICT (project_id) DO UPDATE SET excluded_ip_ranges = EXCLUDED.excluded_ip_ranges, updated_at = now() RETURNING excluded_ip_ranges",
        )
        .bind(project_id)
        .bind(ranges)
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn project_search_console_site_url(
        &self,
        project_id: Uuid,
    ) -> Result<Option<String>, StorageError> {
        Ok(sqlx::query_scalar::<_, String>(
            "SELECT site_url FROM project_search_console_settings WHERE project_id = $1",
        )
        .bind(project_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn set_project_search_console_site_url(
        &self,
        project_id: Uuid,
        site_url: &str,
        actor_user_id: Option<Uuid>,
    ) -> Result<String, StorageError> {
        let mut tx = self.pool.begin().await?;
        let site_url = sqlx::query_scalar::<_, String>(
            "INSERT INTO project_search_console_settings (project_id, site_url) VALUES ($1, $2) ON CONFLICT (project_id) DO UPDATE SET site_url = EXCLUDED.site_url, updated_at = now() RETURNING site_url",
        )
        .bind(project_id)
        .bind(site_url)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO organization_audit_log (organization_id, actor_user_id, action, metadata) SELECT organization_id, $2, 'project.search_console_settings_updated', $3 FROM projects WHERE id = $1",
        )
        .bind(project_id)
        .bind(actor_user_id)
        .bind(serde_json::json!({"project_id": project_id, "site_url": site_url}))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(site_url)
    }

    pub async fn project_timezone(&self, project_id: Uuid) -> Result<String, StorageError> {
        Ok(
            sqlx::query_scalar::<_, String>("SELECT timezone FROM projects WHERE id = $1")
                .bind(project_id)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    pub async fn update_project_timezone(
        &self,
        project_id: Uuid,
        timezone: &str,
        actor_user_id: Option<Uuid>,
    ) -> Result<Option<Project>, StorageError> {
        let mut tx = self.pool.begin().await?;
        let project = sqlx::query_as::<_, Project>(
            "UPDATE projects SET timezone = $2 WHERE id = $1 RETURNING id, organization_id, name, domain, domain_verified_at, platform, timezone, created_at",
        ).bind(project_id).bind(timezone).fetch_optional(&mut *tx).await?;
        if project.is_some() {
            sqlx::query(
                "INSERT INTO organization_audit_log (organization_id, actor_user_id, action, metadata) SELECT organization_id, $2, 'project.timezone_updated', $3 FROM projects WHERE id = $1",
            ).bind(project_id).bind(actor_user_id).bind(serde_json::json!({"project_id": project_id, "timezone": timezone}))
            .execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(project)
    }

    pub async fn project_alert_settings(
        &self,
        project_id: Uuid,
    ) -> Result<ProjectAlertSettings, StorageError> {
        Ok(sqlx::query_as::<_, ProjectAlertSettings>(
            "SELECT project_id, spike_enabled, spike_threshold, drop_enabled, drop_threshold, webhook_url, last_spike_notified_at, last_drop_notified_at, weekly_report_enabled, monthly_report_enabled, last_weekly_report_period, last_monthly_report_period, email_recipients, weekly_email_report_enabled, monthly_email_report_enabled, last_weekly_email_report_period, last_monthly_email_report_period, updated_at FROM project_alert_settings WHERE project_id = $1",
        )
        .bind(project_id)
        .fetch_optional(&self.pool)
        .await?
        .unwrap_or(ProjectAlertSettings {
            project_id,
            spike_enabled: false,
            spike_threshold: 10,
            drop_enabled: false,
            drop_threshold: 1,
            webhook_url: None,
            last_spike_notified_at: None,
            last_drop_notified_at: None,
            weekly_report_enabled: false,
            monthly_report_enabled: false,
            last_weekly_report_period: None,
            last_monthly_report_period: None,
            email_recipients: Vec::new(),
            weekly_email_report_enabled: false,
            monthly_email_report_enabled: false,
            last_weekly_email_report_period: None,
            last_monthly_email_report_period: None,
            updated_at: Utc::now(),
        }))
    }

    pub async fn update_project_alert_settings(
        &self,
        input: ProjectAlertSettingsInput<'_>,
        actor_user_id: Option<Uuid>,
    ) -> Result<ProjectAlertSettings, StorageError> {
        let mut tx = self.pool.begin().await?;
        let settings = sqlx::query_as::<_, ProjectAlertSettings>(
            "INSERT INTO project_alert_settings (project_id, spike_enabled, spike_threshold, drop_enabled, drop_threshold, webhook_url, weekly_report_enabled, monthly_report_enabled, email_recipients, weekly_email_report_enabled, monthly_email_report_enabled) VALUES ($1, $2, $3, $4, $5, $6, COALESCE($7, FALSE), COALESCE($8, FALSE), COALESCE($9, '{}'), COALESCE($10, FALSE), COALESCE($11, FALSE)) ON CONFLICT (project_id) DO UPDATE SET spike_enabled = EXCLUDED.spike_enabled, spike_threshold = EXCLUDED.spike_threshold, drop_enabled = EXCLUDED.drop_enabled, drop_threshold = EXCLUDED.drop_threshold, webhook_url = EXCLUDED.webhook_url, weekly_report_enabled = COALESCE($7, project_alert_settings.weekly_report_enabled), monthly_report_enabled = COALESCE($8, project_alert_settings.monthly_report_enabled), email_recipients = COALESCE($9, project_alert_settings.email_recipients), weekly_email_report_enabled = COALESCE($10, project_alert_settings.weekly_email_report_enabled), monthly_email_report_enabled = COALESCE($11, project_alert_settings.monthly_email_report_enabled), updated_at = now() RETURNING project_id, spike_enabled, spike_threshold, drop_enabled, drop_threshold, webhook_url, last_spike_notified_at, last_drop_notified_at, weekly_report_enabled, monthly_report_enabled, last_weekly_report_period, last_monthly_report_period, email_recipients, weekly_email_report_enabled, monthly_email_report_enabled, last_weekly_email_report_period, last_monthly_email_report_period, updated_at",
        ).bind(input.project_id).bind(input.spike_enabled).bind(input.spike_threshold).bind(input.drop_enabled).bind(input.drop_threshold).bind(input.webhook_url).bind(input.weekly_report_enabled).bind(input.monthly_report_enabled).bind(input.email_recipients).bind(input.weekly_email_report_enabled).bind(input.monthly_email_report_enabled).fetch_one(&mut *tx).await?;
        sqlx::query(
            "INSERT INTO organization_audit_log (organization_id, actor_user_id, action, metadata) SELECT organization_id, $2, 'project.alert_settings_updated', $3 FROM projects WHERE id = $1",
        ).bind(input.project_id).bind(actor_user_id).bind(serde_json::json!({
            "project_id": input.project_id,
            "spike_enabled": settings.spike_enabled,
            "spike_threshold": settings.spike_threshold,
            "drop_enabled": settings.drop_enabled,
            "drop_threshold": settings.drop_threshold,
            "weekly_report_enabled": settings.weekly_report_enabled,
            "monthly_report_enabled": settings.monthly_report_enabled,
            "weekly_email_report_enabled": settings.weekly_email_report_enabled,
            "monthly_email_report_enabled": settings.monthly_email_report_enabled
        })).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(settings)
    }

    pub async fn list_enabled_project_alert_settings(
        &self,
    ) -> Result<Vec<ProjectAlertSettings>, StorageError> {
        Ok(sqlx::query_as::<_, ProjectAlertSettings>(
            "SELECT project_id, spike_enabled, spike_threshold, drop_enabled, drop_threshold, webhook_url, last_spike_notified_at, last_drop_notified_at, weekly_report_enabled, monthly_report_enabled, last_weekly_report_period, last_monthly_report_period, email_recipients, weekly_email_report_enabled, monthly_email_report_enabled, last_weekly_email_report_period, last_monthly_email_report_period, updated_at FROM project_alert_settings WHERE spike_enabled OR drop_enabled OR weekly_report_enabled OR monthly_report_enabled OR weekly_email_report_enabled OR monthly_email_report_enabled",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn mark_alert_notified(
        &self,
        project_id: Uuid,
        spike: bool,
    ) -> Result<bool, StorageError> {
        let query = if spike {
            "UPDATE project_alert_settings SET last_spike_notified_at = now() WHERE project_id = $1 AND (last_spike_notified_at IS NULL OR last_spike_notified_at < now() - INTERVAL '12 hours') RETURNING project_id"
        } else {
            "UPDATE project_alert_settings SET last_drop_notified_at = now() WHERE project_id = $1 AND (last_drop_notified_at IS NULL OR last_drop_notified_at < now() - INTERVAL '12 hours') RETURNING project_id"
        };
        Ok(sqlx::query_scalar::<_, Uuid>(query)
            .bind(project_id)
            .fetch_optional(&self.pool)
            .await?
            .is_some())
    }

    /// Release a notification cooldown claimed immediately before delivery.
    /// This is called only when the corresponding webhook request fails.
    pub async fn release_alert_notification(
        &self,
        project_id: Uuid,
        spike: bool,
    ) -> Result<(), StorageError> {
        let query = if spike {
            "UPDATE project_alert_settings SET last_spike_notified_at = NULL WHERE project_id = $1"
        } else {
            "UPDATE project_alert_settings SET last_drop_notified_at = NULL WHERE project_id = $1"
        };
        sqlx::query(query)
            .bind(project_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Atomically claim a scheduled report period before delivery. Stale claims
    /// expire after five minutes so a crashed worker cannot suppress a report.
    pub async fn claim_report_delivery(
        &self,
        project_id: Uuid,
        weekly: bool,
        period: &str,
    ) -> Result<bool, StorageError> {
        let query = if weekly {
            "UPDATE project_alert_settings SET last_weekly_report_period = 'pending:' || $2, last_weekly_report_claimed_at = now() WHERE project_id = $1 AND weekly_report_enabled AND last_weekly_report_period IS DISTINCT FROM $2 AND (last_weekly_report_period IS DISTINCT FROM 'pending:' || $2 OR last_weekly_report_claimed_at IS NULL OR last_weekly_report_claimed_at < now() - INTERVAL '5 minutes') RETURNING project_id"
        } else {
            "UPDATE project_alert_settings SET last_monthly_report_period = 'pending:' || $2, last_monthly_report_claimed_at = now() WHERE project_id = $1 AND monthly_report_enabled AND last_monthly_report_period IS DISTINCT FROM $2 AND (last_monthly_report_period IS DISTINCT FROM 'pending:' || $2 OR last_monthly_report_claimed_at IS NULL OR last_monthly_report_claimed_at < now() - INTERVAL '5 minutes') RETURNING project_id"
        };
        Ok(sqlx::query_scalar::<_, Uuid>(query)
            .bind(project_id)
            .bind(period)
            .fetch_optional(&self.pool)
            .await?
            .is_some())
    }

    /// Release a report claim after delivery fails so the next worker tick can retry.
    pub async fn release_report_delivery_claim(
        &self,
        project_id: Uuid,
        weekly: bool,
        period: &str,
    ) -> Result<(), StorageError> {
        let query = if weekly {
            "UPDATE project_alert_settings SET last_weekly_report_period = NULL, last_weekly_report_claimed_at = NULL WHERE project_id = $1 AND last_weekly_report_period = 'pending:' || $2"
        } else {
            "UPDATE project_alert_settings SET last_monthly_report_period = NULL, last_monthly_report_claimed_at = NULL WHERE project_id = $1 AND last_monthly_report_period = 'pending:' || $2"
        };
        sqlx::query(query)
            .bind(project_id)
            .bind(period)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn mark_report_sent(
        &self,
        project_id: Uuid,
        weekly: bool,
        period: &str,
    ) -> Result<bool, StorageError> {
        let query = if weekly {
            "UPDATE project_alert_settings SET last_weekly_report_period = $2, last_weekly_report_claimed_at = NULL WHERE project_id = $1 AND weekly_report_enabled AND last_weekly_report_period IS DISTINCT FROM $2 RETURNING project_id"
        } else {
            "UPDATE project_alert_settings SET last_monthly_report_period = $2, last_monthly_report_claimed_at = NULL WHERE project_id = $1 AND monthly_report_enabled AND last_monthly_report_period IS DISTINCT FROM $2 RETURNING project_id"
        };
        Ok(sqlx::query_scalar::<_, Uuid>(query)
            .bind(project_id)
            .bind(period)
            .fetch_optional(&self.pool)
            .await?
            .is_some())
    }

    /// Atomically claim a weekly or monthly email report period.
    pub async fn claim_email_report_delivery(
        &self,
        project_id: Uuid,
        weekly: bool,
        period: &str,
    ) -> Result<bool, StorageError> {
        let query = if weekly {
            "UPDATE project_alert_settings SET last_weekly_email_report_period = 'pending:' || $2, last_weekly_email_report_claimed_at = now() WHERE project_id = $1 AND weekly_email_report_enabled AND last_weekly_email_report_period IS DISTINCT FROM $2 AND (last_weekly_email_report_period IS DISTINCT FROM 'pending:' || $2 OR last_weekly_email_report_claimed_at IS NULL OR last_weekly_email_report_claimed_at < now() - INTERVAL '5 minutes') RETURNING project_id"
        } else {
            "UPDATE project_alert_settings SET last_monthly_email_report_period = 'pending:' || $2, last_monthly_email_report_claimed_at = now() WHERE project_id = $1 AND monthly_email_report_enabled AND last_monthly_email_report_period IS DISTINCT FROM $2 AND (last_monthly_email_report_period IS DISTINCT FROM 'pending:' || $2 OR last_monthly_email_report_claimed_at IS NULL OR last_monthly_email_report_claimed_at < now() - INTERVAL '5 minutes') RETURNING project_id"
        };
        Ok(sqlx::query_scalar::<_, Uuid>(query)
            .bind(project_id)
            .bind(period)
            .fetch_optional(&self.pool)
            .await?
            .is_some())
    }

    /// Release a failed email report claim so the next worker tick can retry.
    pub async fn release_email_report_delivery_claim(
        &self,
        project_id: Uuid,
        weekly: bool,
        period: &str,
    ) -> Result<(), StorageError> {
        let query = if weekly {
            "UPDATE project_alert_settings SET last_weekly_email_report_period = NULL, last_weekly_email_report_claimed_at = NULL WHERE project_id = $1 AND last_weekly_email_report_period = 'pending:' || $2"
        } else {
            "UPDATE project_alert_settings SET last_monthly_email_report_period = NULL, last_monthly_email_report_claimed_at = NULL WHERE project_id = $1 AND last_monthly_email_report_period = 'pending:' || $2"
        };
        sqlx::query(query)
            .bind(project_id)
            .bind(period)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Mark an email report delivered after the provider accepts it.
    pub async fn mark_email_report_sent(
        &self,
        project_id: Uuid,
        weekly: bool,
        period: &str,
    ) -> Result<bool, StorageError> {
        let query = if weekly {
            "UPDATE project_alert_settings SET last_weekly_email_report_period = $2, last_weekly_email_report_claimed_at = NULL WHERE project_id = $1 AND weekly_email_report_enabled AND last_weekly_email_report_period = 'pending:' || $2 RETURNING project_id"
        } else {
            "UPDATE project_alert_settings SET last_monthly_email_report_period = $2, last_monthly_email_report_claimed_at = NULL WHERE project_id = $1 AND monthly_email_report_enabled AND last_monthly_email_report_period = 'pending:' || $2 RETURNING project_id"
        };
        Ok(sqlx::query_scalar::<_, Uuid>(query)
            .bind(project_id)
            .bind(period)
            .fetch_optional(&self.pool)
            .await?
            .is_some())
    }

    pub async fn list_goals(&self, project_id: Uuid) -> Result<Vec<Goal>, StorageError> {
        Ok(sqlx::query_as::<_, Goal>(
            "SELECT id, project_id, name, goal_type, event_name, pathname, revenue_property, currency_property, property_filters, created_at FROM goals WHERE project_id = $1 ORDER BY created_at, name",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn create_goal(
        &self,
        input: NewGoal<'_>,
        actor_user_id: Option<Uuid>,
    ) -> Result<Goal, StorageError> {
        let mut tx = self.pool.begin().await?;
        let goal = sqlx::query_as::<_, Goal>(
            "INSERT INTO goals (project_id, name, goal_type, event_name, pathname, revenue_property, currency_property, property_filters) VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id, project_id, name, goal_type, event_name, pathname, revenue_property, currency_property, property_filters, created_at",
        ).bind(input.project_id).bind(input.name).bind(input.goal_type).bind(input.event_name).bind(input.pathname).bind(input.revenue_property).bind(input.currency_property).bind(input.property_filters).fetch_one(&mut *tx).await?;
        sqlx::query(
            "INSERT INTO organization_audit_log (organization_id, actor_user_id, action, metadata) SELECT organization_id, $2, 'project.goal_created', $3 FROM projects WHERE id = $1",
        ).bind(input.project_id).bind(actor_user_id).bind(serde_json::json!({
            "project_id": input.project_id,
            "goal_id": goal.id,
            "goal_name": goal.name,
            "goal_type": goal.goal_type
        })).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(goal)
    }

    pub async fn update_goal(
        &self,
        project_id: Uuid,
        goal_id: Uuid,
        input: NewGoal<'_>,
    ) -> Result<Option<Goal>, StorageError> {
        Ok(sqlx::query_as::<_, Goal>(
            "UPDATE goals SET name = $3, goal_type = $4, event_name = $5, pathname = $6, revenue_property = $7, currency_property = $8, property_filters = $9 WHERE project_id = $1 AND id = $2 RETURNING id, project_id, name, goal_type, event_name, pathname, revenue_property, currency_property, property_filters, created_at",
        )
        .bind(project_id)
        .bind(goal_id)
        .bind(input.name)
        .bind(input.goal_type)
        .bind(input.event_name)
        .bind(input.pathname)
        .bind(input.revenue_property)
        .bind(input.currency_property)
        .bind(input.property_filters)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn goal_used_by_saved_funnel(
        &self,
        project_id: Uuid,
        goal_id: Uuid,
    ) -> Result<bool, StorageError> {
        Ok(sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM saved_funnels WHERE project_id = $1 AND steps @> jsonb_build_array($2))",
        )
        .bind(project_id)
        .bind(format!("goal:{goal_id}"))
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn delete_goal(&self, project_id: Uuid, goal_id: Uuid) -> Result<bool, StorageError> {
        let deleted = sqlx::query_scalar::<_, Uuid>(
            "DELETE FROM goals WHERE project_id = $1 AND id = $2 RETURNING id",
        )
        .bind(project_id)
        .bind(goal_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(deleted.is_some())
    }

    pub async fn set_project_domain(
        &self,
        project_id: Uuid,
        domain: &str,
        token: &str,
        actor_user_id: Option<Uuid>,
    ) -> Result<bool, StorageError> {
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query_scalar::<_, Uuid>(
            "UPDATE projects SET domain = $2, domain_verification_token = $3, domain_verified_at = NULL WHERE id = $1 RETURNING id",
        ).bind(project_id).bind(domain).bind(token).fetch_optional(&mut *tx).await?;
        if row.is_some() {
            sqlx::query(
                "INSERT INTO organization_audit_log (organization_id, actor_user_id, action, metadata) SELECT organization_id, $2, 'project.domain_updated', $3 FROM projects WHERE id = $1",
            ).bind(project_id).bind(actor_user_id).bind(serde_json::json!({"project_id": project_id, "domain": domain}))
            .execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(row.is_some())
    }

    pub async fn get_project_domain_challenge(
        &self,
        project_id: Uuid,
    ) -> Result<Option<ProjectDomainChallenge>, StorageError> {
        Ok(sqlx::query_as::<_, ProjectDomainChallenge>(
            "SELECT domain, domain_verification_token AS token FROM projects WHERE id = $1 AND domain IS NOT NULL AND domain_verification_token IS NOT NULL",
        )
        .bind(project_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn mark_project_domain_verified(
        &self,
        project_id: Uuid,
        token: &str,
        actor_user_id: Option<Uuid>,
    ) -> Result<Option<DateTime<Utc>>, StorageError> {
        let mut tx = self.pool.begin().await?;
        let verified_at = sqlx::query_scalar::<_, DateTime<Utc>>(
            "UPDATE projects SET domain_verified_at = now() WHERE id = $1 AND domain_verification_token = $2 RETURNING domain_verified_at",
        ).bind(project_id).bind(token).fetch_optional(&mut *tx).await?;
        if verified_at.is_some() {
            sqlx::query(
                "INSERT INTO organization_audit_log (organization_id, actor_user_id, action, metadata) SELECT organization_id, $2, 'project.domain_verified', $3 FROM projects WHERE id = $1",
            ).bind(project_id).bind(actor_user_id).bind(serde_json::json!({"project_id": project_id}))
            .execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(verified_at)
    }

    pub async fn create_api_key(
        &self,
        project_id: Uuid,
        raw_key: &str,
        scope: &str,
        actor_user_id: Option<Uuid>,
    ) -> Result<ApiKeyInfo, StorageError> {
        let key_prefix = raw_key.chars().take(16).collect::<String>();
        let key_hash = hash_api_key(raw_key);
        let mut tx = self.pool.begin().await?;
        let key = sqlx::query_as::<_, ApiKeyInfo>(
            "INSERT INTO api_keys (project_id, key_prefix, key_hash, scope) VALUES ($1, $2, $3, $4) RETURNING id, project_id, key_prefix, scope, created_at, last_used_at, revoked_at",
        )
        .bind(project_id).bind(key_prefix).bind(key_hash).bind(scope)
        .fetch_one(&mut *tx).await?;
        sqlx::query(
            "INSERT INTO organization_audit_log (organization_id, actor_user_id, action, metadata) SELECT organization_id, $2, 'project.api_key_created', $3 FROM projects WHERE id = $1",
        ).bind(project_id).bind(actor_user_id).bind(serde_json::json!({"project_id": project_id, "key_id": key.id, "scope": scope}))
        .execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(key)
    }

    pub async fn list_api_keys(&self, project_id: Uuid) -> Result<Vec<ApiKeyInfo>, StorageError> {
        Ok(sqlx::query_as::<_, ApiKeyInfo>(
            "SELECT id, project_id, key_prefix, scope, created_at, last_used_at, revoked_at FROM api_keys WHERE project_id = $1 ORDER BY created_at DESC, id",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Atomically revoke an active project key and create a replacement with the same scope.
    /// Atomically revoke an active project key, create its replacement, and audit the change.
    pub async fn rotate_api_key(
        &self,
        project_id: Uuid,
        key_id: Uuid,
        raw_key: &str,
        actor_user_id: Option<Uuid>,
    ) -> Result<Option<ApiKeyInfo>, StorageError> {
        let key_prefix = raw_key.chars().take(16).collect::<String>();
        let key_hash = hash_api_key(raw_key);
        let mut tx = self.pool.begin().await?;
        let key = sqlx::query_as::<_, ApiKeyInfo>(
            "WITH revoked AS (
                UPDATE api_keys SET revoked_at = now()
                WHERE id = $1 AND project_id = $2 AND revoked_at IS NULL
                RETURNING project_id, scope
             )
             INSERT INTO api_keys (project_id, key_prefix, key_hash, scope)
             SELECT project_id, $3, $4, scope FROM revoked
             RETURNING id, project_id, key_prefix, scope, created_at, last_used_at, revoked_at",
        )
        .bind(key_id)
        .bind(project_id)
        .bind(key_prefix)
        .bind(key_hash)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(replacement) = &key {
            sqlx::query(
                "INSERT INTO organization_audit_log (organization_id, actor_user_id, action, metadata) SELECT organization_id, $2, 'project.api_key_rotated', $3 FROM projects WHERE id = $1",
            ).bind(project_id).bind(actor_user_id).bind(serde_json::json!({"project_id": project_id, "previous_key_id": key_id, "replacement_key_id": replacement.id}))
            .execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(key)
    }

    /// Revoke a project key and append its audit event in the same transaction.
    pub async fn revoke_project_api_key(
        &self,
        project_id: Uuid,
        key_id: Uuid,
        actor_user_id: Option<Uuid>,
    ) -> Result<bool, StorageError> {
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query_scalar::<_, Uuid>(
            "UPDATE api_keys SET revoked_at = now() WHERE id = $1 AND project_id = $2 AND revoked_at IS NULL RETURNING id",
        ).bind(key_id).bind(project_id).fetch_optional(&mut *tx).await?;
        if row.is_some() {
            sqlx::query(
                "INSERT INTO organization_audit_log (organization_id, actor_user_id, action, metadata) SELECT organization_id, $2, 'project.api_key_revoked', $3 FROM projects WHERE id = $1",
            ).bind(project_id).bind(actor_user_id).bind(serde_json::json!({"project_id": project_id, "key_id": key_id}))
            .execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(row.is_some())
    }

    pub async fn revoke_api_key(&self, key_id: Uuid) -> Result<bool, StorageError> {
        let row = sqlx::query_scalar::<_, Uuid>(
            "UPDATE api_keys SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL RETURNING id",
        )
        .bind(key_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.is_some())
    }

    /// Validate a raw API key and atomically update its last-used timestamp.
    pub async fn authenticate_api_key(
        &self,
        raw_key: &str,
    ) -> Result<Option<ApiKeyAuthorization>, StorageError> {
        let key_hash = hash_api_key(raw_key);
        Ok(sqlx::query_as::<_, ApiKeyAuthorization>(
            "UPDATE api_keys \
             SET last_used_at = now() \
             WHERE key_hash = $1 AND revoked_at IS NULL \
             RETURNING project_id, scope",
        )
        .bind(key_hash)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn create_share_link(
        &self,
        project_id: Uuid,
        name: &str,
        raw_token: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<ShareLink, StorageError> {
        let token_prefix = raw_token.chars().take(16).collect::<String>();
        let token_hash = hash_api_key(raw_token);
        Ok(sqlx::query_as::<_, ShareLink>("INSERT INTO share_links (project_id, name, token_prefix, token_hash, expires_at) VALUES ($1, $2, $3, $4, $5) RETURNING id, project_id, name, token_prefix, created_at, expires_at, last_used_at, revoked_at")
            .bind(project_id).bind(name).bind(token_prefix).bind(token_hash).bind(expires_at)
            .fetch_one(&self.pool).await?)
    }

    pub async fn list_share_links(&self, project_id: Uuid) -> Result<Vec<ShareLink>, StorageError> {
        Ok(sqlx::query_as::<_, ShareLink>("SELECT id, project_id, name, token_prefix, created_at, expires_at, last_used_at, revoked_at FROM share_links WHERE project_id = $1 ORDER BY created_at DESC, id")
            .bind(project_id).fetch_all(&self.pool).await?)
    }

    pub async fn revoke_share_link(
        &self,
        project_id: Uuid,
        link_id: Uuid,
    ) -> Result<bool, StorageError> {
        let row = sqlx::query_scalar::<_, Uuid>("UPDATE share_links SET revoked_at = now() WHERE project_id = $1 AND id = $2 AND revoked_at IS NULL RETURNING id")
            .bind(project_id).bind(link_id).fetch_optional(&self.pool).await?;
        Ok(row.is_some())
    }

    pub async fn authenticate_share_link(
        &self,
        raw_token: &str,
    ) -> Result<Option<Uuid>, StorageError> {
        let token_hash = hash_api_key(raw_token);
        Ok(sqlx::query_scalar::<_, Uuid>("WITH valid_link AS (SELECT id, project_id FROM share_links WHERE token_hash = $1 AND revoked_at IS NULL AND expires_at > now()), touched AS (UPDATE share_links SET last_used_at = now() WHERE id = (SELECT id FROM valid_link) AND (last_used_at IS NULL OR last_used_at < now() - INTERVAL '1 minute') RETURNING id) SELECT project_id FROM valid_link")
            .bind(token_hash).fetch_optional(&self.pool).await?)
    }

    pub async fn create_annotation(
        &self,
        project_id: Uuid,
        annotation_date: NaiveDate,
        label: &str,
    ) -> Result<AnalyticsAnnotation, StorageError> {
        Ok(sqlx::query_as::<_, AnalyticsAnnotation>("INSERT INTO analytics_annotations (project_id, annotation_date, label) VALUES ($1, $2, $3) RETURNING id, project_id, annotation_date, label, created_at")
            .bind(project_id).bind(annotation_date).bind(label).fetch_one(&self.pool).await?)
    }

    pub async fn list_annotations(
        &self,
        project_id: Uuid,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<Vec<AnalyticsAnnotation>, StorageError> {
        Ok(sqlx::query_as::<_, AnalyticsAnnotation>("SELECT id, project_id, annotation_date, label, created_at FROM analytics_annotations WHERE project_id = $1 AND annotation_date >= $2 AND annotation_date <= $3 ORDER BY annotation_date, created_at")
            .bind(project_id).bind(from).bind(to).fetch_all(&self.pool).await?)
    }

    pub async fn delete_annotation(
        &self,
        project_id: Uuid,
        annotation_id: Uuid,
    ) -> Result<bool, StorageError> {
        let deleted = sqlx::query_scalar::<_, Uuid>(
            "DELETE FROM analytics_annotations WHERE project_id = $1 AND id = $2 RETURNING id",
        )
        .bind(project_id)
        .bind(annotation_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(deleted.is_some())
    }

    pub async fn create_saved_segment(
        &self,
        project_id: Uuid,
        name: &str,
        filters: &serde_json::Value,
    ) -> Result<SavedSegment, StorageError> {
        Ok(sqlx::query_as::<_, SavedSegment>("INSERT INTO saved_segments (project_id, name, filters) VALUES ($1, $2, $3) RETURNING id, project_id, name, filters, created_at, updated_at")
            .bind(project_id).bind(name).bind(filters).fetch_one(&self.pool).await?)
    }
    pub async fn list_saved_segments(
        &self,
        project_id: Uuid,
    ) -> Result<Vec<SavedSegment>, StorageError> {
        Ok(sqlx::query_as::<_, SavedSegment>("SELECT id, project_id, name, filters, created_at, updated_at FROM saved_segments WHERE project_id = $1 ORDER BY name, created_at")
            .bind(project_id).fetch_all(&self.pool).await?)
    }
    pub async fn update_saved_segment(
        &self,
        project_id: Uuid,
        segment_id: Uuid,
        name: &str,
        filters: &serde_json::Value,
    ) -> Result<Option<SavedSegment>, StorageError> {
        Ok(sqlx::query_as::<_, SavedSegment>("UPDATE saved_segments SET name = $3, filters = $4, updated_at = now() WHERE project_id = $1 AND id = $2 RETURNING id, project_id, name, filters, created_at, updated_at")
            .bind(project_id).bind(segment_id).bind(name).bind(filters).fetch_optional(&self.pool).await?)
    }
    pub async fn delete_saved_segment(
        &self,
        project_id: Uuid,
        segment_id: Uuid,
    ) -> Result<bool, StorageError> {
        let deleted = sqlx::query_scalar::<_, Uuid>(
            "DELETE FROM saved_segments WHERE project_id = $1 AND id = $2 RETURNING id",
        )
        .bind(project_id)
        .bind(segment_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(deleted.is_some())
    }

    pub async fn create_saved_funnel(
        &self,
        project_id: Uuid,
        name: &str,
        steps: &serde_json::Value,
        mode: &str,
    ) -> Result<SavedFunnel, StorageError> {
        Ok(sqlx::query_as::<_, SavedFunnel>("INSERT INTO saved_funnels (project_id, name, steps, mode) VALUES ($1, $2, $3, $4) RETURNING id, project_id, name, steps, mode, created_at, updated_at")
            .bind(project_id).bind(name).bind(steps).bind(mode).fetch_one(&self.pool).await?)
    }

    pub async fn list_saved_funnels(
        &self,
        project_id: Uuid,
    ) -> Result<Vec<SavedFunnel>, StorageError> {
        Ok(sqlx::query_as::<_, SavedFunnel>("SELECT id, project_id, name, steps, mode, created_at, updated_at FROM saved_funnels WHERE project_id = $1 ORDER BY name, created_at")
            .bind(project_id).fetch_all(&self.pool).await?)
    }

    pub async fn update_saved_funnel(
        &self,
        project_id: Uuid,
        funnel_id: Uuid,
        name: &str,
        steps: &serde_json::Value,
        mode: &str,
    ) -> Result<Option<SavedFunnel>, StorageError> {
        Ok(sqlx::query_as::<_, SavedFunnel>("UPDATE saved_funnels SET name = $3, steps = $4, mode = $5, updated_at = now() WHERE project_id = $1 AND id = $2 RETURNING id, project_id, name, steps, mode, created_at, updated_at")
            .bind(project_id).bind(funnel_id).bind(name).bind(steps).bind(mode).fetch_optional(&self.pool).await?)
    }

    pub async fn delete_saved_funnel(
        &self,
        project_id: Uuid,
        funnel_id: Uuid,
    ) -> Result<bool, StorageError> {
        let deleted = sqlx::query_scalar::<_, Uuid>(
            "DELETE FROM saved_funnels WHERE project_id = $1 AND id = $2 RETURNING id",
        )
        .bind(project_id)
        .bind(funnel_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(deleted.is_some())
    }
}

fn encode_form_component(value: &str) -> String {
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    serializer.append_pair("v", value);
    serializer
        .finish()
        .strip_prefix("v=")
        .unwrap_or_default()
        .to_owned()
}

#[derive(Clone)]
pub struct DomainVerifier {
    client: ClickHouseHttpClient,
}

impl DomainVerifier {
    pub fn new() -> Result<Self, StorageError> {
        let mut roots = RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let tls_config = ClientConfig::builder_with_provider(Arc::new(ring_crypto_provider()))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let client = Client::builder(TokioExecutor::new()).build(TcpConnector {
            tls: TlsConnector::from(Arc::new(tls_config)),
        });
        Ok(Self { client })
    }

    /// Fetch bounded JSON metadata from a validated HTTPS OIDC endpoint.
    pub async fn fetch_oidc_json<T: DeserializeOwned>(
        &self,
        endpoint: &Url,
    ) -> Result<T, StorageError> {
        if endpoint.scheme() != "https"
            || endpoint.host_str().is_none()
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.fragment().is_some()
        {
            return Err(StorageError::UnsafeOidcEndpoint);
        }

        let request = Request::get(endpoint.as_str())
            .header("accept", "application/json")
            .body(Full::new(Bytes::new()))?;
        let (status, body) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            let response = self.client.request(request).await?;
            let status = response.status();
            let mut response_body = response.into_body();
            let mut body = Vec::new();

            while let Some(frame) = response_body.frame().await {
                let frame = frame?;
                if let Ok(data) = frame.into_data() {
                    if body.len() + data.len() > 1024 * 1024 {
                        return Err(StorageError::OidcProviderResponseTooLarge);
                    }
                    body.extend_from_slice(&data);
                }
            }

            Ok::<_, StorageError>((status, body))
        })
        .await
        .map_err(|_| StorageError::OidcProviderTimeout)??;
        if !status.is_success() {
            return Err(StorageError::OidcProviderRejected {
                status,
                body: String::from_utf8_lossy(&body[..body.len().min(512)]).into_owned(),
            });
        }

        Ok(serde_json::from_slice(&body)?)
    }

    /// Exchange an authorization code using confidential-client HTTP Basic auth.
    /// Responses are bounded and the entire request is subject to a timeout.
    pub async fn post_oidc_form<T: DeserializeOwned>(
        &self,
        endpoint: &Url,
        client_id: &str,
        client_secret: &str,
        form: &str,
    ) -> Result<T, StorageError> {
        if endpoint.scheme() != "https"
            || endpoint.host_str().is_none()
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.fragment().is_some()
        {
            return Err(StorageError::UnsafeOidcEndpoint);
        }

        let credentials = STANDARD.encode(format!(
            "{}:{}",
            encode_form_component(client_id),
            encode_form_component(client_secret)
        ));
        let request = Request::post(endpoint.as_str())
            .header(AUTHORIZATION, format!("Basic {credentials}"))
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header("accept", "application/json")
            .body(Full::new(Bytes::from(form.to_owned())))?;
        let (status, body) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            let response = self.client.request(request).await?;
            let status = response.status();
            let mut response_body = response.into_body();
            let mut body = Vec::new();
            while let Some(frame) = response_body.frame().await {
                let frame = frame?;
                if let Ok(data) = frame.into_data() {
                    if body.len() + data.len() > 1024 * 1024 {
                        return Err(StorageError::OidcProviderResponseTooLarge);
                    }
                    body.extend_from_slice(&data);
                }
            }
            Ok::<_, StorageError>((status, body))
        })
        .await
        .map_err(|_| StorageError::OidcProviderTimeout)??;
        if !status.is_success() {
            return Err(StorageError::OidcProviderRejected {
                status,
                body: String::from_utf8_lossy(&body[..body.len().min(512)]).into_owned(),
            });
        }
        Ok(serde_json::from_slice(&body)?)
    }

    /// Check a TXT record through Cloudflare's DNS-over-HTTPS JSON endpoint.
    pub async fn verify_txt_record(
        &self,
        name: &str,
        expected_value: &str,
    ) -> Result<bool, StorageError> {
        let mut endpoint = Url::parse("https://cloudflare-dns.com/dns-query")?;
        endpoint
            .query_pairs_mut()
            .append_pair("name", name)
            .append_pair("type", "TXT");
        let request = Request::get(endpoint.as_str())
            .header("accept", "application/dns-json")
            .body(Full::new(Bytes::new()))?;
        let (status, body) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            let response = self.client.request(request).await?;
            let status = response.status();
            let body = response.into_body().collect().await?.to_bytes();
            Ok::<_, StorageError>((status, body))
        })
        .await
        .map_err(|_| StorageError::DnsResolverTimeout)??;
        if !status.is_success() {
            return Err(StorageError::DnsResolverRejected {
                status,
                body: String::from_utf8_lossy(&body).into_owned(),
            });
        }
        let document: serde_json::Value = serde_json::from_slice(&body)?;
        Ok(dns_txt_record_matches(&document, expected_value))
    }
}

#[derive(Clone)]
pub struct ClickHouseStore {
    client: ClickHouseHttpClient,
    endpoint: Url,
    username: String,
    password: String,
}

impl ClickHouseStore {
    pub fn new(
        endpoint: impl Into<String>,
        username: impl Into<String>,
        password: impl Into<String>,
    ) -> Result<Self, StorageError> {
        let mut roots = RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let tls_config = ClientConfig::builder_with_provider(Arc::new(ring_crypto_provider()))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let client = Client::builder(TokioExecutor::new()).build(TcpConnector {
            tls: TlsConnector::from(Arc::new(tls_config)),
        });

        Ok(Self {
            client,
            endpoint: Url::parse(&endpoint.into())?,
            username: username.into(),
            password: password.into(),
        })
    }

    /// Execute a parameterized query and decode its JSONEachRow response.
    pub async fn query_json<T: DeserializeOwned>(
        &self,
        query: &str,
        parameters: &[(&str, &str)],
    ) -> Result<Vec<T>, StorageError> {
        let mut endpoint = self.endpoint.clone();
        {
            let mut query_pairs = endpoint.query_pairs_mut();
            for (name, value) in parameters {
                query_pairs.append_pair(&format!("param_{name}"), value);
            }
        }

        let credentials = STANDARD.encode(format!("{}:{}", self.username, self.password));
        let request = Request::post(endpoint.as_str())
            .header(AUTHORIZATION, format!("Basic {credentials}"))
            .header(CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Full::new(Bytes::from(query.to_owned())))?;

        let response = self.client.request(request).await?;
        let status = response.status();
        let body = response.into_body().collect().await?.to_bytes();
        if !status.is_success() {
            return Err(StorageError::ClickHouseQueryRejected {
                status,
                body: String::from_utf8_lossy(&body).into_owned(),
            });
        }

        String::from_utf8_lossy(&body)
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(serde_json::from_str)
            .collect::<Result<Vec<T>, _>>()
            .map_err(StorageError::from)
    }

    /// Deliver a JSON payload to a Slack incoming webhook over the shared TLS transport.
    pub async fn post_slack_webhook(
        &self,
        webhook_url: &str,
        payload: &serde_json::Value,
    ) -> Result<(), StorageError> {
        let endpoint = Url::parse(webhook_url)?;
        if endpoint.scheme() != "https"
            || endpoint.host_str() != Some("hooks.slack.com")
            || !endpoint.path().starts_with("/services/")
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
        {
            return Err(StorageError::UnsafeWebhookUrl);
        }
        let request = Request::post(endpoint.as_str())
            .header(CONTENT_TYPE, "application/json")
            .body(Full::new(Bytes::from(serde_json::to_vec(payload)?)))?;
        let response = self.client.request(request).await?;
        let status = response.status();
        let body = response.into_body().collect().await?.to_bytes();
        if !status.is_success() {
            return Err(StorageError::ClickHouseQueryRejected {
                status,
                body: String::from_utf8_lossy(&body).into_owned(),
            });
        }
        Ok(())
    }

    /// Send an email through the Resend HTTPS API using the shared TLS transport.
    pub async fn send_email(
        &self,
        api_key: &str,
        from: &str,
        recipients: &[String],
        subject: &str,
        html: &str,
        text: &str,
    ) -> Result<(), StorageError> {
        let payload = serde_json::json!({
            "from": from,
            "to": recipients,
            "subject": subject,
            "html": html,
            "text": text,
        });
        let request = Request::post("https://api.resend.com/emails")
            .header(AUTHORIZATION, format!("Bearer {api_key}"))
            .header(CONTENT_TYPE, "application/json")
            .body(Full::new(Bytes::from(serde_json::to_vec(&payload)?)))?;
        let response = self.client.request(request).await?;
        let status = response.status();
        let body = response.into_body().collect().await?.to_bytes();
        if !status.is_success() {
            return Err(StorageError::EmailApiRejected {
                status,
                body: String::from_utf8_lossy(&body).into_owned(),
            });
        }
        Ok(())
    }

    /// Exchange a Google OAuth refresh token for a short-lived access token.
    pub async fn refresh_google_access_token(&self, form: &str) -> Result<String, StorageError> {
        let request = Request::post("https://oauth2.googleapis.com/token")
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Full::new(Bytes::from(form.to_owned())))?;
        let response = self.client.request(request).await?;
        let status = response.status();
        let body = response.into_body().collect().await?.to_bytes();
        if !status.is_success() {
            return Err(StorageError::GoogleApiRejected {
                status,
                body: String::from_utf8_lossy(&body).into_owned(),
            });
        }
        Ok(String::from_utf8_lossy(&body).into_owned())
    }

    /// Query Search Console for a verified site property using a Google OAuth access token.
    pub async fn query_google_search_console(
        &self,
        access_token: &str,
        site_url: &str,
        payload: &serde_json::Value,
    ) -> Result<String, StorageError> {
        let mut endpoint = Url::parse("https://searchconsole.googleapis.com/webmasters/v3/sites/")?;
        endpoint
            .path_segments_mut()
            .map_err(|_| StorageError::UnsafeGoogleSiteUrl)?
            .push(site_url)
            .push("searchAnalytics")
            .push("query");
        let request = Request::post(endpoint.as_str())
            .header(AUTHORIZATION, format!("Bearer {access_token}"))
            .header(CONTENT_TYPE, "application/json")
            .body(Full::new(Bytes::from(serde_json::to_vec(payload)?)))?;
        let response = self.client.request(request).await?;
        let status = response.status();
        let body = response.into_body().collect().await?.to_bytes();
        if !status.is_success() {
            return Err(StorageError::GoogleApiRejected {
                status,
                body: String::from_utf8_lossy(&body).into_owned(),
            });
        }
        Ok(String::from_utf8_lossy(&body).into_owned())
    }

    /// Insert a batch using ClickHouse's HTTP JSONEachRow interface.
    pub async fn insert_events<T: Serialize>(
        &self,
        events: &[T],
        deduplication_token: Uuid,
    ) -> Result<(), StorageError> {
        if events.is_empty() {
            return Ok(());
        }

        let mut body = String::new();
        for event in events {
            body.push_str(&serde_json::to_string(event)?);
            body.push('\n');
        }

        let mut endpoint = self.endpoint.clone();
        endpoint
            .query_pairs_mut()
            .append_pair("query", "INSERT INTO events FORMAT JSONEachRow")
            .append_pair(
                "insert_deduplication_token",
                &deduplication_token.to_string(),
            );

        let credentials = STANDARD.encode(format!("{}:{}", self.username, self.password));
        let request = Request::post(endpoint.as_str())
            .header(AUTHORIZATION, format!("Basic {credentials}"))
            .header(CONTENT_TYPE, "application/x-ndjson")
            .body(Full::new(Bytes::from(body)))?;

        let response = self.client.request(request).await?;
        let status = response.status();
        if !status.is_success() {
            let body = response.into_body().collect().await?.to_bytes();
            return Err(StorageError::ClickHouseRejected {
                status,
                body: String::from_utf8_lossy(&body).into_owned(),
            });
        }

        Ok(())
    }
}

fn dns_txt_record_matches(document: &serde_json::Value, expected_value: &str) -> bool {
    document
        .get("Answer")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|answers| {
            answers.iter().any(|answer| {
                answer.get("type").and_then(serde_json::Value::as_u64) == Some(16)
                    && answer
                        .get("data")
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|value| value.trim_matches('"') == expected_value)
            })
        })
}

/// API keys are high-entropy random secrets, so a fast SHA-256 digest is
/// sufficient for lookup without storing the raw credential.
pub fn hash_api_key(raw_key: &str) -> String {
    hex::encode(Sha256::digest(raw_key.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oauth_basic_credentials_use_form_url_encoding() {
        assert_eq!(encode_form_component("client:id"), "client%3Aid");
        assert_eq!(
            encode_form_component("secret value+%"),
            "secret+value%2B%25"
        );
    }

    #[test]
    fn api_key_hash_is_stable_and_not_the_raw_key() {
        let first = hash_api_key("ast_live_example_secret");
        let second = hash_api_key("ast_live_example_secret");

        assert_eq!(first, second);
        assert_eq!(first.len(), 64);
        assert_ne!(first, "ast_live_example_secret");
    }

    #[test]
    fn clickhouse_insert_url_preserves_existing_query_parameters() {
        let mut endpoint = Url::parse("https://clickhouse.example.test:8443/?database=aster")
            .expect("valid endpoint");
        endpoint
            .query_pairs_mut()
            .append_pair("query", "INSERT INTO events FORMAT JSONEachRow");

        let token = Uuid::new_v4();
        endpoint
            .query_pairs_mut()
            .append_pair("insert_deduplication_token", &token.to_string());

        let query = endpoint.query_pairs().collect::<Vec<_>>();
        assert_eq!(query[0].0, "database");
        assert_eq!(query[0].1, "aster");
        assert_eq!(query[1].0, "query");
        assert_eq!(query[1].1, "INSERT INTO events FORMAT JSONEachRow");
        assert_eq!(query[2].0, "insert_deduplication_token");
        assert_eq!(query[2].1, token.to_string());
    }

    #[test]
    fn dns_txt_verification_matches_exact_token() {
        let answer = serde_json::json!({
            "Answer": [{"type": 16, "data": "\"aster-example-token\""}]
        });
        assert!(dns_txt_record_matches(&answer, "aster-example-token"));
        assert!(!dns_txt_record_matches(&answer, "aster-other-token"));
        let cname = serde_json::json!({
            "Answer": [{"type": 5, "data": "\"aster-example-token\""}]
        });
        assert!(!dns_txt_record_matches(&cname, "aster-example-token"));
        assert!(!dns_txt_record_matches(
            &serde_json::json!({}),
            "aster-example-token"
        ));
    }
    #[tokio::test]
    async fn event_ingestion_deduplicates_retried_event_ids_per_project() {
        let Ok(database_url) = std::env::var("ASTER_TEST_DATABASE_URL") else {
            eprintln!("skipping PostgreSQL integration test: ASTER_TEST_DATABASE_URL is unset");
            return;
        };

        let store = PostgresStore::connect(&database_url)
            .await
            .expect("connect to PostgreSQL and apply migrations");
        let suffix = Uuid::new_v4();
        let organization = store
            .create_organization(
                &format!("Ingestion idempotency {suffix}"),
                &format!("ingestion-idempotency-{suffix}"),
            )
            .await
            .expect("create isolated organization");
        let project = store
            .create_project(organization.id, "Idempotency test", "web", "UTC")
            .await
            .expect("create isolated project");

        let first_id = Uuid::new_v4();
        let second_id = Uuid::new_v4();
        let first_batch = [serde_json::json!({"event_id": first_id, "event_name": "pageview"})];
        assert_eq!(
            store
                .enqueue_event_batch_idempotent(project.id, &first_batch)
                .await
                .expect("enqueue initial event"),
            vec![first_id]
        );
        sqlx::query(
            "UPDATE event_ingestion_dedup SET created_at = now() - INTERVAL '26 months', expires_at = now() + INTERVAL '1 month' WHERE project_id = $1 AND event_id = $2",
        )
        .bind(project.id)
        .bind(first_id)
        .execute(&store.pool)
        .await
        .expect("simulate an event retained in ClickHouse beyond 25 months since ingestion");
        assert!(
            store
                .enqueue_event_batch_idempotent(project.id, &first_batch)
                .await
                .expect("retry identical event")
                .is_empty(),
            "a retried event ID must not be queued twice"
        );

        let future_id = Uuid::new_v4();
        let future_batch = [serde_json::json!({
            "event_id": future_id,
            "occurred_at": "2090-01-01T00:00:00Z"
        })];
        store
            .enqueue_event_batch_idempotent(project.id, &future_batch)
            .await
            .expect("enqueue future-dated event");
        let future_expiry = sqlx::query_scalar::<_, chrono::DateTime<Utc>>(
            "SELECT expires_at FROM event_ingestion_dedup WHERE project_id = $1 AND event_id = $2",
        )
        .bind(project.id)
        .bind(future_id)
        .fetch_one(&store.pool)
        .await
        .expect("read future event idempotency expiry");
        assert!(
            future_expiry
                > "2092-01-01T00:00:00Z"
                    .parse::<chrono::DateTime<Utc>>()
                    .unwrap(),
            "idempotency expiry must cover the event's full ClickHouse retention window"
        );

        let overlapping_batch = [
            serde_json::json!({"event_id": first_id, "event_name": "pageview"}),
            serde_json::json!({"event_id": second_id, "event_name": "signup"}),
        ];
        assert_eq!(
            store
                .enqueue_event_batch_idempotent(project.id, &overlapping_batch)
                .await
                .expect("enqueue only new event from overlapping batch"),
            vec![second_id]
        );

        let queued_events = sqlx::query_scalar::<_, i64>(
            "SELECT COALESCE(sum(jsonb_array_length(payload)), 0)::bigint FROM event_ingestion_queue WHERE project_id = $1",
        )
        .bind(project.id)
        .fetch_one(&store.pool)
        .await
        .expect("count queued events");
        assert_eq!(
            queued_events, 3,
            "each unique event ID should be queued exactly once"
        );

        sqlx::query("DELETE FROM organizations WHERE id = $1")
            .bind(organization.id)
            .execute(&store.pool)
            .await
            .expect("clean up isolated organization and idempotency rows");
    }

    #[tokio::test]
    async fn event_ingestion_queue_retries_and_retains_terminal_batches() {
        let Ok(database_url) = std::env::var("ASTER_TEST_DATABASE_URL") else {
            eprintln!("skipping PostgreSQL integration test: ASTER_TEST_DATABASE_URL is unset");
            return;
        };

        let store = PostgresStore::connect(&database_url)
            .await
            .expect("connect to PostgreSQL and apply migrations");
        let suffix = Uuid::new_v4();
        let organization = store
            .create_organization(
                &format!("Ingestion queue {suffix}"),
                &format!("ingestion-queue-{suffix}"),
            )
            .await
            .expect("create isolated organization");
        let project = store
            .create_project(organization.id, "Queue test", "web", "UTC")
            .await
            .expect("create isolated project");

        let first_event_id = Uuid::new_v4();
        let batch_id = store
            .enqueue_event_batch(
                project.id,
                &[serde_json::json!({"event_id": first_event_id})],
            )
            .await
            .expect("persist event batch");
        let claimed = store
            .claim_event_batch_for_project(Some(project.id))
            .await
            .expect("claim persisted batch")
            .expect("batch should be available");
        assert_eq!(claimed.id, batch_id);
        assert_eq!(claimed.project_id, project.id);
        assert_eq!(claimed.attempts, 1);
        assert_eq!(claimed.payload[0]["event_id"], first_event_id.to_string());

        assert_eq!(
            store
                .retry_event_batch(batch_id, claimed.lease_token, "temporary ClickHouse outage")
                .await
                .expect("schedule retry"),
            Some(false),
            "the first failure must remain retryable"
        );
        sqlx::query("UPDATE event_ingestion_queue SET available_at = now() WHERE id = $1")
            .bind(batch_id)
            .execute(&store.pool)
            .await
            .expect("make retry immediately available");
        let retried = store
            .claim_event_batch_for_project(Some(project.id))
            .await
            .expect("claim retried batch")
            .expect("retried batch should be available");
        assert_eq!(retried.id, batch_id);
        assert_eq!(retried.attempts, 2);
        assert!(
            store
                .complete_event_batch(batch_id, retried.lease_token)
                .await
                .expect("complete persisted batch"),
            "the current lease must be able to complete the batch"
        );

        let completed_count = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM event_ingestion_queue WHERE id = $1",
        )
        .bind(batch_id)
        .fetch_one(&store.pool)
        .await
        .expect("check completed batch");
        assert_eq!(completed_count, 0, "successful batches are removed");

        let invalid_payload_id = store
            .enqueue_event_batch(
                project.id,
                &[serde_json::json!({"event_id": Uuid::new_v4()})],
            )
            .await
            .expect("persist malformed-payload test batch");
        let invalid_payload_claim = store
            .claim_event_batch_for_project(Some(project.id))
            .await
            .expect("claim malformed-payload test batch")
            .expect("malformed-payload batch should be available");
        assert!(
            store
                .fail_event_batch(
                    invalid_payload_id,
                    invalid_payload_claim.lease_token,
                    "stored event payload is malformed",
                )
                .await
                .expect("dead-letter permanently invalid payload"),
            "the current lease must be able to fail a permanent payload"
        );
        let invalid_payload_state = sqlx::query_as::<_, (String, i32)>(
            "SELECT status, attempts FROM event_ingestion_queue WHERE id = $1",
        )
        .bind(invalid_payload_id)
        .fetch_one(&store.pool)
        .await
        .expect("read malformed-payload queue state");
        assert_eq!(invalid_payload_state, ("failed".into(), 1));

        let terminal_id = store
            .enqueue_event_batch(
                project.id,
                &[serde_json::json!({"event_id": Uuid::new_v4()})],
            )
            .await
            .expect("persist terminal test batch");
        let terminal_claim = store
            .claim_event_batch_for_project(Some(project.id))
            .await
            .expect("claim terminal test batch")
            .expect("terminal test batch should be available");
        sqlx::query("UPDATE event_ingestion_queue SET attempts = 10 WHERE id = $1")
            .bind(terminal_id)
            .execute(&store.pool)
            .await
            .expect("set exhausted retry count");
        assert_eq!(
            store
                .retry_event_batch(
                    terminal_id,
                    terminal_claim.lease_token,
                    "permanent test failure",
                )
                .await
                .expect("mark terminal failure"),
            Some(true),
            "an exhausted batch must be retained as failed"
        );
        let terminal_status = sqlx::query_scalar::<_, String>(
            "SELECT status FROM event_ingestion_queue WHERE id = $1",
        )
        .bind(terminal_id)
        .fetch_one(&store.pool)
        .await
        .expect("read terminal batch");
        assert_eq!(terminal_status, "failed");

        sqlx::query("DELETE FROM organizations WHERE id = $1")
            .bind(organization.id)
            .execute(&store.pool)
            .await
            .expect("clean up isolated organization and queue rows");
    }

    #[tokio::test]
    async fn concurrent_ingestion_workers_claim_distinct_batches() {
        let Ok(database_url) = std::env::var("ASTER_TEST_DATABASE_URL") else {
            eprintln!("skipping PostgreSQL integration test: ASTER_TEST_DATABASE_URL is unset");
            return;
        };

        let store = PostgresStore::connect(&database_url)
            .await
            .expect("connect to PostgreSQL and apply migrations");
        let suffix = Uuid::new_v4();
        let organization = store
            .create_organization(
                &format!("Concurrent ingestion {suffix}"),
                &format!("concurrent-ingestion-{suffix}"),
            )
            .await
            .expect("create isolated organization");
        let project = store
            .create_project(organization.id, "Concurrent workers", "web", "UTC")
            .await
            .expect("create isolated project");

        let first_id = store
            .enqueue_event_batch(project.id, &[serde_json::json!({"event": "first"})])
            .await
            .expect("enqueue first batch");
        let second_id = store
            .enqueue_event_batch(project.id, &[serde_json::json!({"event": "second"})])
            .await
            .expect("enqueue second batch");

        // Run two independent pool-backed claims concurrently, as separate API replicas do.
        let (first, second) = tokio::join!(
            store.claim_event_batch_for_project(Some(project.id)),
            store.claim_event_batch_for_project(Some(project.id)),
        );
        let first = first
            .expect("first worker claim should succeed")
            .expect("first batch");
        let second = second
            .expect("second worker claim should succeed")
            .expect("second batch");

        assert_ne!(first.id, second.id, "workers must never own the same batch");
        assert!(
            [first.id, second.id].contains(&first_id) && [first.id, second.id].contains(&second_id),
            "both queued batches should be claimed"
        );
        assert_ne!(first.lease_token, second.lease_token);

        assert!(
            store
                .complete_event_batch(first.id, first.lease_token)
                .await
                .expect("complete first batch"),
        );
        assert!(
            store
                .complete_event_batch(second.id, second.lease_token)
                .await
                .expect("complete second batch"),
        );

        sqlx::query("DELETE FROM organizations WHERE id = $1")
            .bind(organization.id)
            .execute(&store.pool)
            .await
            .expect("clean up isolated organization and queue rows");
    }

    #[tokio::test]
    async fn stale_ingestion_lease_cannot_renew_complete_or_retry_reclaimed_batch() {
        let Ok(database_url) = std::env::var("ASTER_TEST_DATABASE_URL") else {
            eprintln!("skipping PostgreSQL integration test: ASTER_TEST_DATABASE_URL is unset");
            return;
        };

        let store = PostgresStore::connect(&database_url)
            .await
            .expect("connect to PostgreSQL and apply migrations");
        let suffix = Uuid::new_v4();
        let organization = store
            .create_organization(
                &format!("Lease fencing {suffix}"),
                &format!("lease-fencing-{suffix}"),
            )
            .await
            .expect("create isolated organization");
        let project = store
            .create_project(organization.id, "Lease fencing test", "web", "UTC")
            .await
            .expect("create isolated project");
        let batch_id = store
            .enqueue_event_batch(project.id, &[serde_json::json!({"event": "lease"})])
            .await
            .expect("persist test batch");

        let first = store
            .claim_event_batch_for_project(Some(project.id))
            .await
            .expect("claim first lease")
            .expect("batch should be available");
        sqlx::query(
            "UPDATE event_ingestion_queue SET locked_at = now() - INTERVAL '6 minutes' WHERE id = $1",
        )
        .bind(batch_id)
        .execute(&store.pool)
        .await
        .expect("expire first lease");

        let second = store
            .claim_event_batch_for_project(Some(project.id))
            .await
            .expect("reclaim expired lease")
            .expect("expired batch should be reclaimed");
        assert_ne!(first.lease_token, second.lease_token);
        assert!(
            !store
                .renew_event_batch_lease(batch_id, first.lease_token)
                .await
                .expect("reject stale lease renewal")
        );
        assert!(
            !store
                .complete_event_batch(batch_id, first.lease_token)
                .await
                .expect("reject stale completion")
        );
        assert_eq!(
            store
                .retry_event_batch(batch_id, first.lease_token, "stale worker failure")
                .await
                .expect("reject stale retry"),
            None
        );
        assert!(
            store
                .renew_event_batch_lease(batch_id, second.lease_token)
                .await
                .expect("renew current lease")
        );
        assert!(
            store
                .complete_event_batch(batch_id, second.lease_token)
                .await
                .expect("complete with current lease")
        );

        sqlx::query("DELETE FROM organizations WHERE id = $1")
            .bind(organization.id)
            .execute(&store.pool)
            .await
            .expect("clean up isolated organization and queue rows");
    }

    #[tokio::test]
    async fn ingestion_queue_metrics_and_dead_letter_replay_are_consistent() {
        let Ok(database_url) = std::env::var("ASTER_TEST_DATABASE_URL") else {
            eprintln!("skipping PostgreSQL integration test: ASTER_TEST_DATABASE_URL is unset");
            return;
        };

        let store = PostgresStore::connect(&database_url)
            .await
            .expect("connect to PostgreSQL and apply migrations");
        let suffix = Uuid::new_v4();
        let organization = store
            .create_organization(
                &format!("Queue observability {suffix}"),
                &format!("queue-observability-{suffix}"),
            )
            .await
            .expect("create isolated organization");
        let project = store
            .create_project(organization.id, "Queue observability test", "web", "UTC")
            .await
            .expect("create isolated project");
        let batch_id = store
            .enqueue_event_batch(project.id, &[serde_json::json!({"event": "dead-letter"})])
            .await
            .expect("persist test batch");
        sqlx::query(
            "UPDATE event_ingestion_queue SET status = 'failed', attempts = 10, last_error = 'test failure' WHERE id = $1",
        )
        .bind(batch_id)
        .execute(&store.pool)
        .await
        .expect("move test batch to dead-letter state");

        let stale_batch_id = store
            .enqueue_event_batch(project.id, &[serde_json::json!({"event": "stale-worker"})])
            .await
            .expect("persist stale-worker test batch");
        sqlx::query(
            "UPDATE event_ingestion_queue SET status = 'processing', locked_at = now() - INTERVAL '6 minutes', lease_token = $2 WHERE id = $1",
        )
        .bind(stale_batch_id)
        .bind(Uuid::new_v4())
        .execute(&store.pool)
        .await
        .expect("simulate an expired worker lease");

        let metrics = store
            .ingestion_queue_metrics()
            .await
            .expect("read queue metrics");
        assert!(metrics.failed_batches >= 1);
        assert!(metrics.stale_processing_batches >= 1);
        assert!(metrics.oldest_pending_age_seconds >= 0);
        assert!(metrics.oldest_processing_age_seconds >= 0);

        let project_metrics = store
            .ingestion_queue_metrics_by_project()
            .await
            .expect("read per-project queue metrics");
        let project_metrics = project_metrics
            .iter()
            .find(|metrics| metrics.project_id == project.id)
            .expect("project metrics should include the isolated project");
        assert_eq!(project_metrics.failed_batches, 1);
        assert_eq!(project_metrics.pending_batches, 0);
        assert_eq!(project_metrics.processing_batches, 1);
        assert_eq!(project_metrics.stale_processing_batches, 1);
        assert!(project_metrics.oldest_processing_age_seconds >= 360);

        let failed = store
            .list_failed_event_batches(100, 0)
            .await
            .expect("list dead-letter batches");
        let listed = failed
            .iter()
            .find(|batch| batch.id == batch_id)
            .expect("dead-letter metadata should include test batch");
        assert_eq!(listed.project_id, project.id);
        assert_eq!(listed.attempts, 10);
        assert_eq!(listed.last_error.as_deref(), Some("test failure"));

        assert!(
            store
                .replay_failed_event_batch(batch_id)
                .await
                .expect("replay dead-letter batch")
        );
        assert!(
            !store
                .replay_failed_event_batch(batch_id)
                .await
                .expect("do not replay a batch twice")
        );
        let replayed = sqlx::query_as::<_, (String, i32, Option<String>)>(
            "SELECT status, attempts, last_error FROM event_ingestion_queue WHERE id = $1",
        )
        .bind(batch_id)
        .fetch_one(&store.pool)
        .await
        .expect("read replayed batch");
        assert_eq!(replayed.0, "pending");
        assert_eq!(replayed.1, 0);
        assert_eq!(replayed.2, None);

        sqlx::query("DELETE FROM organizations WHERE id = $1")
            .bind(organization.id)
            .execute(&store.pool)
            .await
            .expect("clean up isolated organization and queue rows");
    }

    #[tokio::test]
    async fn project_ingestion_rate_limit_is_shared_and_returns_retry_after() {
        let Ok(database_url) = std::env::var("ASTER_TEST_DATABASE_URL") else {
            eprintln!("skipping PostgreSQL integration test: ASTER_TEST_DATABASE_URL is unset");
            return;
        };

        let store = PostgresStore::connect(&database_url)
            .await
            .expect("connect to PostgreSQL and apply migrations");
        let suffix = Uuid::new_v4();
        let organization = store
            .create_organization(
                &format!("Rate limit {suffix}"),
                &format!("rate-limit-{suffix}"),
            )
            .await
            .expect("create isolated organization");
        let project = store
            .create_project(organization.id, "Rate limit test", "web", "UTC")
            .await
            .expect("create isolated project");

        store
            .enqueue_event_batch_with_limits(
                project.id,
                &[serde_json::json!({"event": 1})],
                100_000,
                100,
                0.01,
                1.0,
            )
            .await
            .expect("first batch should consume the burst token");

        let rejected = store
            .enqueue_event_batch_with_limits(
                project.id,
                &[serde_json::json!({"event": 2})],
                100_000,
                100,
                0.01,
                1.0,
            )
            .await;
        assert!(
            matches!(rejected, Err(StorageError::RateLimited(seconds)) if seconds >= 1),
            "second batch should be rate limited with a retry delay"
        );

        sqlx::query("DELETE FROM organizations WHERE id = $1")
            .bind(organization.id)
            .execute(&store.pool)
            .await
            .expect("clean up isolated organization and rate-limit rows");
    }

    #[tokio::test]
    async fn event_ingestion_queue_enforces_project_capacity_atomically() {
        let Ok(database_url) = std::env::var("ASTER_TEST_DATABASE_URL") else {
            eprintln!("skipping PostgreSQL integration test: ASTER_TEST_DATABASE_URL is unset");
            return;
        };

        let store = PostgresStore::connect(&database_url)
            .await
            .expect("connect to PostgreSQL and apply migrations");
        let suffix = Uuid::new_v4();
        let organization = store
            .create_organization(
                &format!("Queue capacity {suffix}"),
                &format!("queue-capacity-{suffix}"),
            )
            .await
            .expect("create isolated organization");
        let project = store
            .create_project(organization.id, "Capacity test", "web", "UTC")
            .await
            .expect("create isolated project");

        store
            .enqueue_event_batch_with_limits(
                project.id,
                &[serde_json::json!({"event": 1})],
                100_000,
                1,
                10.0,
                10.0,
            )
            .await
            .expect("first batch should fit the project capacity");

        let rejected = store
            .enqueue_event_batch_with_limits(
                project.id,
                &[serde_json::json!({"event": 2})],
                100_000,
                1,
                10.0,
                10.0,
            )
            .await;
        assert!(matches!(rejected, Err(StorageError::QueueFull)));

        sqlx::query("DELETE FROM organizations WHERE id = $1")
            .bind(organization.id)
            .execute(&store.pool)
            .await
            .expect("clean up isolated organization and queue rows");
    }

    #[tokio::test]
    async fn durable_ingestion_batch_survives_postgres_store_restart() {
        let Ok(database_url) = std::env::var("ASTER_TEST_DATABASE_URL") else {
            eprintln!("skipping PostgreSQL integration test: ASTER_TEST_DATABASE_URL is unset");
            return;
        };

        let store = PostgresStore::connect(&database_url)
            .await
            .expect("connect to PostgreSQL and apply migrations");
        let suffix = Uuid::new_v4();
        let organization = store
            .create_organization(
                &format!("Ingestion restart {suffix}"),
                &format!("ingestion-restart-{suffix}"),
            )
            .await
            .expect("create isolated organization");
        let project = store
            .create_project(organization.id, "Restart recovery", "web", "UTC")
            .await
            .expect("create isolated project");
        let event_id = Uuid::new_v4();
        let batch_id = store
            .enqueue_event_batch(
                project.id,
                &[serde_json::json!({"event_id": event_id, "event_name": "pageview"})],
            )
            .await
            .expect("commit batch to durable PostgreSQL queue");

        // Close the original pool to model the API process going away after
        // acknowledging the request but before a worker writes to ClickHouse.
        store.pool.close().await;

        let restarted = PostgresStore::connect(&database_url)
            .await
            .expect("reconnect as a fresh API process");
        let recovered = restarted
            .claim_event_batch_for_project(Some(project.id))
            .await
            .expect("claim batch after restart")
            .expect("acknowledged batch must remain available after restart");

        assert_eq!(recovered.id, batch_id);
        assert_eq!(recovered.project_id, project.id);
        assert_eq!(recovered.payload[0]["event_id"], event_id.to_string());
        assert!(
            restarted
                .complete_event_batch(recovered.id, recovered.lease_token)
                .await
                .expect("complete recovered batch"),
            "recovered worker should own the current lease"
        );

        sqlx::query("DELETE FROM organizations WHERE id = $1")
            .bind(organization.id)
            .execute(&restarted.pool)
            .await
            .expect("clean up isolated organization and queue rows");
    }

    #[tokio::test]
    async fn transient_ingestion_failures_exhaust_retry_budget_and_dead_letter() {
        let Ok(database_url) = std::env::var("ASTER_TEST_DATABASE_URL") else {
            eprintln!("skipping PostgreSQL integration test: ASTER_TEST_DATABASE_URL is unset");
            return;
        };

        let store = PostgresStore::connect(&database_url)
            .await
            .expect("connect to PostgreSQL and apply migrations");
        let suffix = Uuid::new_v4();
        let organization = store
            .create_organization(
                &format!("Retry exhaustion {suffix}"),
                &format!("retry-exhaustion-{suffix}"),
            )
            .await
            .expect("create isolated organization");
        let project = store
            .create_project(organization.id, "Retry exhaustion", "web", "UTC")
            .await
            .expect("create isolated project");
        let batch_id = store
            .enqueue_event_batch(
                project.id,
                &[serde_json::json!({"event_id": Uuid::new_v4(), "event_name": "pageview"})],
            )
            .await
            .expect("enqueue test batch");

        for attempt in 1..=10 {
            let batch = store
                .claim_event_batch_for_project(Some(project.id))
                .await
                .expect("claim batch for retry")
                .expect("batch should be claimable for each configured attempt");
            assert_eq!(batch.id, batch_id);
            assert_eq!(batch.attempts, attempt);

            let exhausted = store
                .retry_event_batch(batch.id, batch.lease_token, "simulated transient failure")
                .await
                .expect("record transient failure");
            assert_eq!(exhausted, Some(attempt == 10));

            if attempt < 10 {
                sqlx::query("UPDATE event_ingestion_queue SET available_at = now() WHERE id = $1")
                    .bind(batch_id)
                    .execute(&store.pool)
                    .await
                    .expect("make the next backoff retry immediately eligible");
            }
        }

        let terminal = sqlx::query_as::<_, (String, i32, Option<String>)>(
            "SELECT status, attempts, last_error FROM event_ingestion_queue WHERE id = $1",
        )
        .bind(batch_id)
        .fetch_one(&store.pool)
        .await
        .expect("read terminal batch");
        assert_eq!(terminal.0, "failed");
        assert_eq!(terminal.1, 10);
        assert_eq!(terminal.2.as_deref(), Some("simulated transient failure"));

        sqlx::query("DELETE FROM organizations WHERE id = $1")
            .bind(organization.id)
            .execute(&store.pool)
            .await
            .expect("clean up isolated organization and queue rows");
    }

    #[tokio::test]
    async fn replacing_merge_tree_final_collapses_duplicate_event_rows() {
        let Ok(endpoint) = std::env::var("ASTER_TEST_CLICKHOUSE_URL") else {
            eprintln!("skipping ClickHouse integration test: ASTER_TEST_CLICKHOUSE_URL is unset");
            return;
        };

        let store = ClickHouseStore::new(
            endpoint,
            std::env::var("ASTER_TEST_CLICKHOUSE_USER").unwrap_or_else(|_| "aster".into()),
            std::env::var("ASTER_TEST_CLICKHOUSE_PASSWORD").unwrap_or_else(|_| "aster".into()),
        )
        .expect("construct ClickHouse client");

        let project_id = Uuid::new_v4();
        let event_id = Uuid::new_v4();
        let occurred_at = "2026-12-30 10:00:00.000";
        let rows = [
            serde_json::json!({
                "project_id": project_id,
                "event_id": event_id,
                "event_name": "pageview",
                "occurred_at": occurred_at,
                "ingested_at": "2026-12-30 10:00:01.000"
            }),
            serde_json::json!({
                "project_id": project_id,
                "event_id": event_id,
                "event_name": "pageview",
                "occurred_at": occurred_at,
                "ingested_at": "2026-12-30 10:00:02.000"
            }),
        ];
        store
            .query_json::<serde_json::Value>("SYSTEM STOP MERGES aster_events_dedup_test", &[])
            .await
            .expect("stop background merges for deterministic duplicate-read assertion");
        for row in &rows {
            let insert = format!("INSERT INTO aster_events_dedup_test FORMAT JSONEachRow\n{row}");
            store
                .query_json::<serde_json::Value>(&insert, &[])
                .await
                .expect("insert a retried event delivery as a separate batch");
        }

        let predicate =
            format!("project_id = toUUID('{project_id}') AND event_id = toUUID('{event_id}')");
        let ordinary = store
            .query_json::<serde_json::Value>(
                &format!(
                    "SELECT count() AS count FROM aster_events_dedup_test WHERE {predicate} FORMAT JSONEachRow"
                ),
                &[],
            )
            .await;
        let deduplicated = store
            .query_json::<serde_json::Value>(
                &format!(
                    "SELECT count() AS count FROM aster_events_dedup_test FINAL WHERE {predicate} FORMAT JSONEachRow"
                ),
                &[],
            )
            .await;

        let retry_event_id = Uuid::new_v4();
        let retry_token = Uuid::new_v4();
        for ingested_at in ["2026-12-30 10:01:01.000", "2026-12-30 10:01:02.000"] {
            let retry_row = serde_json::json!({
                "project_id": project_id,
                "event_id": retry_event_id,
                "event_name": "pageview",
                "occurred_at": occurred_at,
                "ingested_at": ingested_at
            });
            let retry_insert = format!(
                "INSERT INTO aster_events_dedup_test SETTINGS insert_deduplication_token = '{retry_token}' FORMAT JSONEachRow\n{retry_row}"
            );
            store
                .query_json::<serde_json::Value>(&retry_insert, &[])
                .await
                .expect("retry the same ClickHouse batch with its stable deduplication token");
        }
        let retried_count = store
            .query_json::<serde_json::Value>(
                &format!(
                    "SELECT count() AS count FROM aster_events_dedup_test WHERE project_id = toUUID('{project_id}') AND event_id = toUUID('{retry_event_id}') FORMAT JSONEachRow"
                ),
                &[],
            )
            .await;

        // Always resume merges before asserting query results so a failed read
        // does not leave the shared integration-test table with merges disabled.
        let resume = store
            .query_json::<serde_json::Value>("SYSTEM START MERGES aster_events_dedup_test", &[])
            .await;
        resume.expect("resume background merges");

        let ordinary = ordinary.expect("count physical event rows");
        let deduplicated = deduplicated.expect("count replacing-merge-tree rows with FINAL");
        let retried_count = retried_count.expect("count rows after retry with stable insert token");
        assert_eq!(ordinary[0]["count"].as_u64(), Some(2));
        assert_eq!(deduplicated[0]["count"].as_u64(), Some(1));
        assert_eq!(retried_count[0]["count"].as_u64(), Some(1));
    }
}
