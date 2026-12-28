CREATE TABLE project_search_console_settings (
    project_id UUID PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    site_url TEXT NOT NULL CHECK (length(site_url) BETWEEN 1 AND 2048),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
