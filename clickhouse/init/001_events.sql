CREATE TABLE IF NOT EXISTS events
(
    event_id UUID,
    project_id UUID,
    event_name LowCardinality(String),
    occurred_at DateTime64(3, 'UTC'),
    distinct_id String,
    session_id Nullable(String),
    hostname LowCardinality(String),
    pathname String,
    referrer_source LowCardinality(String) DEFAULT '',
    page_title String DEFAULT '',
    country_code LowCardinality(String) DEFAULT '',
    region LowCardinality(String) DEFAULT '',
    city LowCardinality(String) DEFAULT '',
    device_type LowCardinality(String) DEFAULT '',
    browser LowCardinality(String) DEFAULT '',
    operating_system LowCardinality(String) DEFAULT '',
    browser_version LowCardinality(String) DEFAULT '',
    operating_system_version LowCardinality(String) DEFAULT '',
    screen_width UInt16 DEFAULT 0,
    properties String DEFAULT '{}',
    utm_source LowCardinality(String) DEFAULT '',
    utm_medium LowCardinality(String) DEFAULT '',
    utm_campaign String DEFAULT '',
    utm_content String DEFAULT '',
    utm_term String DEFAULT '',
    ingested_at DateTime64(3, 'UTC') DEFAULT now64(3)
)
ENGINE = ReplacingMergeTree(ingested_at)
PARTITION BY toYYYYMM(occurred_at)
ORDER BY (project_id, toDate(occurred_at), event_name, occurred_at, event_id)
TTL occurred_at + INTERVAL 25 MONTH DELETE
SETTINGS index_granularity = 8192, non_replicated_deduplication_window = 10000;
