//! PostgreSQL and ClickHouse storage adapters.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{
    Request, StatusCode,
    header::{AUTHORIZATION, CONTENT_TYPE},
};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use rustls::crypto::ring;
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::{PgPool, postgres::PgPoolOptions};
use thiserror::Error;
use url::Url;
use uuid::Uuid;

type ClickHouseHttpClient = Client<HttpsConnector<HttpConnector>, Full<Bytes>>;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("PostgreSQL operation failed: {0}")]
    Postgres(#[from] sqlx::Error),
    #[error("ClickHouse TLS configuration failed: {0}")]
    Tls(#[from] rustls::Error),
    #[error("ClickHouse HTTP transport failed: {0}")]
    HttpTransport(#[from] hyper_util::client::legacy::Error),
    #[error("ClickHouse response body failed: {0}")]
    HttpBody(#[from] hyper::Error),
    #[error("invalid ClickHouse endpoint URL: {0}")]
    Endpoint(#[from] url::ParseError),
    #[error("invalid ClickHouse HTTP request: {0}")]
    HttpRequest(#[from] hyper::http::Error),
    #[error("event serialization failed: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("ClickHouse rejected the insert ({status}): {body}")]
    ClickHouseRejected { status: StatusCode, body: String },
}

#[derive(Clone)]
pub struct PostgresStore {
    pool: PgPool,
}

impl PostgresStore {
    pub async fn connect(url: &str) -> Result<Self, StorageError> {
        let pool = PgPoolOptions::new()
            .max_connections(10)
            .connect(url)
            .await?;

        Ok(Self { pool })
    }

    /// Validate a raw API key and atomically update its last-used timestamp.
    pub async fn authenticate_api_key(&self, raw_key: &str) -> Result<Option<Uuid>, StorageError> {
        let key_hash = hash_api_key(raw_key);
        let row = sqlx::query_as::<_, (Uuid,)>(
            "UPDATE api_keys \
             SET last_used_at = now() \
             WHERE key_hash = $1 AND revoked_at IS NULL \
             RETURNING project_id",
        )
        .bind(key_hash)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(|(project_id,)| project_id))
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
        let connector = HttpsConnectorBuilder::new()
            .with_provider_and_webpki_roots(ring::default_provider())?
            .https_or_http()
            .enable_http1()
            .build();
        let client = Client::builder(TokioExecutor::new()).build(connector);

        Ok(Self {
            client,
            endpoint: Url::parse(&endpoint.into())?,
            username: username.into(),
            password: password.into(),
        })
    }

    /// Insert a batch using ClickHouse's HTTP JSONEachRow interface.
    pub async fn insert_events<T: Serialize>(&self, events: &[T]) -> Result<(), StorageError> {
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
            .append_pair("query", "INSERT INTO events FORMAT JSONEachRow");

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

/// API keys are high-entropy random secrets, so a fast SHA-256 digest is
/// sufficient for lookup without storing the raw credential.
pub fn hash_api_key(raw_key: &str) -> String {
    hex::encode(Sha256::digest(raw_key.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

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

        let query = endpoint.query_pairs().collect::<Vec<_>>();
        assert_eq!(query[0].0, "database");
        assert_eq!(query[0].1, "aster");
        assert_eq!(query[1].0, "query");
        assert_eq!(query[1].1, "INSERT INTO events FORMAT JSONEachRow");
    }
}
