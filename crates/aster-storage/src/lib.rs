//! Storage configuration and contracts.
//!
//! PostgreSQL owns control-plane data. ClickHouse owns event data and
//! analytical aggregates. Concrete clients are introduced with ingestion.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageEndpoints {
    pub postgres_url: String,
    pub clickhouse_url: String,
}

impl StorageEndpoints {
    pub fn new(postgres_url: impl Into<String>, clickhouse_url: impl Into<String>) -> Self {
        Self {
            postgres_url: postgres_url.into(),
            clickhouse_url: clickhouse_url.into(),
        }
    }
}
