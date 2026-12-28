-- Add a dedicated scope for trusted project integrations that manage analytics configuration.
ALTER TABLE api_keys
    DROP CONSTRAINT IF EXISTS api_keys_scope_check;

ALTER TABLE api_keys
    ADD CONSTRAINT api_keys_scope_check
    CHECK (scope IN ('ingest', 'read', 'manage'));
