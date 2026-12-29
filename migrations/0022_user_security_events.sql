-- User-scoped security history, kept separate from organization audit events.
CREATE TABLE user_security_events (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    action TEXT NOT NULL,
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT user_security_events_action_nonempty CHECK (length(btrim(action)) > 0)
);

CREATE INDEX user_security_events_user_created_idx
    ON user_security_events (user_id, created_at DESC, id DESC);
