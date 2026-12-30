-- Durable event-level idempotency for retried ingestion requests.
CREATE TABLE event_ingestion_dedup (
    project_id UUID NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    event_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, event_id)
);

CREATE INDEX event_ingestion_dedup_created_at_idx
    ON event_ingestion_dedup (created_at);
