ALTER TABLE event_ingestion_queue
    ADD COLUMN lease_token UUID;

CREATE INDEX event_ingestion_queue_lease_token_idx
    ON event_ingestion_queue (lease_token)
    WHERE lease_token IS NOT NULL;
