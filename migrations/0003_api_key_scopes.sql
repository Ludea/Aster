ALTER TABLE api_keys
    ADD COLUMN IF NOT EXISTS scope TEXT NOT NULL DEFAULT 'ingest';

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1
        FROM pg_constraint
        WHERE conname = 'api_keys_scope_check'
    ) THEN
        ALTER TABLE api_keys
            ADD CONSTRAINT api_keys_scope_check
            CHECK (scope IN ('ingest', 'read'));
    END IF;
END;
$$;
