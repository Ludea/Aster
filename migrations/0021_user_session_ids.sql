-- Stable identifiers allow users to revoke individual browser sessions.
ALTER TABLE user_sessions
    ADD COLUMN id UUID NOT NULL DEFAULT gen_random_uuid();

CREATE UNIQUE INDEX user_sessions_id_idx ON user_sessions (id);
