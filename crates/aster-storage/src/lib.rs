//! PostgreSQL and ClickHouse storage adapters.

use reqwest::{Client, StatusCode};
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::time::Duration;
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("PostgreSQL operation failed: {0}")]
    Postgres(#[from] sqlx::Error),
    #[error("ClickHouse HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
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
    client: Client,
    endpoint: String,
    username: String,
    password: String,
}

impl ClickHouseStore {
    pub fn new(
        endpoint: impl Into<String>,
        username: impl Into<String>,
        password: impl Into<String>,
    ) -> Result<Self, StorageError> {
        let client = Client::builder()
            .timeout(Duration::from_secs(10))
            .build()?;

        Ok(Self {
            client,
            endpoint: endpoint.into(),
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
            body.push_str(&serde_json::to_string(event).map_err(|error| {
                StorageError::ClickHouseRejected {
                    status: StatusCode::INTERNAL_SERVER_ERROR,
                    body: error.to_string(),
                }
            })?);
            body.push('\n');
        }

        let response = self
            .client
            .post(&self.endpoint)
            .basic_auth(&self.username, Some(&self.password))
            .query(&[("query", "INSERT INTO events FORMAT JSONEachRow")])
            .body(body)
            .send()
            .await?;

        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(StorageError::ClickHouseRejected { status, body });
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
}
