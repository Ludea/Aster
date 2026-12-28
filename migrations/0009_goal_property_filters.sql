ALTER TABLE goals
    ADD COLUMN IF NOT EXISTS property_filters JSONB NOT NULL DEFAULT '{}'::jsonb;

