-- Short-lived, single-use OIDC login transactions and opaque browser sessions.
-- State/session tokens are stored as SHA-256 digests; PKCE verifier and nonce
-- are retained server-side only until the callback consumes the transaction.

CREATE TABLE oidc_login_transactions (
    state_digest BYTEA PRIMARY KEY,
    nonce TEXT NOT NULL,
    code_verifier TEXT NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT oidc_login_state_digest_length CHECK (octet_length(state_digest) = 32),
    CONSTRAINT oidc_login_nonce_nonempty CHECK (length(nonce) > 0),
    CONSTRAINT oidc_login_verifier_length CHECK (length(code_verifier) BETWEEN 43 AND 128),
    CONSTRAINT oidc_login_expiry_future CHECK (expires_at > created_at)
);

CREATE INDEX oidc_login_transactions_expiry_idx
    ON oidc_login_transactions (expires_at);

CREATE TABLE user_sessions (
    token_digest BYTEA PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ,
    CONSTRAINT user_sessions_token_digest_length CHECK (octet_length(token_digest) = 32),
    CONSTRAINT user_sessions_expiry_future CHECK (expires_at > created_at)
);

CREATE INDEX user_sessions_user_active_idx
    ON user_sessions (user_id, expires_at)
    WHERE revoked_at IS NULL;
CREATE INDEX user_sessions_expiry_idx
    ON user_sessions (expires_at);
