-- Keep event idempotency keys for the full lifetime of their ClickHouse rows.
ALTER TABLE event_ingestion_dedup
    ADD COLUMN expires_at TIMESTAMPTZ NOT NULL
    DEFAULT (now() + INTERVAL '25 months');

CREATE INDEX event_ingestion_dedup_expires_at_idx
    ON event_ingestion_dedup (expires_at);
