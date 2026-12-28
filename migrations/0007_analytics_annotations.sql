CREATE TABLE IF NOT EXISTS analytics_annotations (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    project_id UUID NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    annotation_date DATE NOT NULL,
    label VARCHAR(160) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS analytics_annotations_project_date_idx
    ON analytics_annotations (project_id, annotation_date);
