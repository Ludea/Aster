-- Keep event idempotency keys for the full lifetime of their ClickHouse rows.
ALTER TABLE event_ingestion_dedup
    ADD COLUMN expires_at TIMESTAMPTZ;

-- Preserve the existing retention deadline for rows already in the ledger.
UPDATE event_ingestion_dedup
SET expires_at = created_at + INTERVAL '25 months'
WHERE expires_at IS NULL;

ALTER TABLE event_ingestion_dedup
    ALTER COLUMN expires_at SET NOT NULL;

CREATE INDEX event_ingestion_dedup_expires_at_idx
    ON event_ingestion_dedup (expires_at);
