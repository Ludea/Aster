CREATE TABLE IF NOT EXISTS saved_funnels (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    project_id UUID NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name VARCHAR(80) NOT NULL,
    steps JSONB NOT NULL,
    mode VARCHAR(16) NOT NULL DEFAULT 'sequential'
        CHECK (mode IN ('sequential', 'flexible', 'strict')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS saved_funnels_project_name_idx
    ON saved_funnels (project_id, name);
