ALTER TABLE projects
    ADD COLUMN IF NOT EXISTS domain_verification_token TEXT,
    ADD COLUMN IF NOT EXISTS domain_verified_at TIMESTAMPTZ;

CREATE UNIQUE INDEX IF NOT EXISTS projects_domain_unique_idx
    ON projects (lower(domain))
    WHERE domain IS NOT NULL;
