CREATE TABLE IF NOT EXISTS project_alert_settings (
    project_id UUID PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    spike_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    spike_threshold INTEGER NOT NULL DEFAULT 10 CHECK (spike_threshold BETWEEN 1 AND 1000000),
    drop_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    drop_threshold INTEGER NOT NULL DEFAULT 1 CHECK (drop_threshold BETWEEN 0 AND 1000000),
    webhook_url TEXT,
    last_spike_notified_at TIMESTAMPTZ,
    last_drop_notified_at TIMESTAMPTZ,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (NOT (spike_enabled OR drop_enabled) OR webhook_url IS NOT NULL)
);
