CREATE TABLE project_ingestion_rate_limits (
    project_id UUID PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    tokens DOUBLE PRECISION NOT NULL CHECK (tokens >= 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
