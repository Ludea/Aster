CREATE TABLE event_ingestion_queue (
    id UUID PRIMARY KEY,
    project_id UUID NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    payload JSONB NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'processing', 'failed')),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    available_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    locked_at TIMESTAMPTZ,
    last_error TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT event_ingestion_queue_payload_array CHECK (jsonb_typeof(payload) = 'array')
);

CREATE INDEX event_ingestion_queue_pending_idx
    ON event_ingestion_queue (available_at, created_at, id)
    WHERE status = 'pending';

CREATE INDEX event_ingestion_queue_processing_idx
    ON event_ingestion_queue (locked_at, id)
    WHERE status = 'processing';
