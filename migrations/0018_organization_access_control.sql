-- Human identities and organization access control.
-- Authentication/session validation is deliberately implemented separately.

CREATE TABLE users (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    oidc_issuer TEXT NOT NULL,
    oidc_subject TEXT NOT NULL,
    email TEXT NOT NULL,
    email_verified BOOLEAN NOT NULL DEFAULT FALSE,
    display_name TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT users_oidc_identity_unique UNIQUE (oidc_issuer, oidc_subject),
    CONSTRAINT users_oidc_issuer_nonempty CHECK (length(btrim(oidc_issuer)) > 0),
    CONSTRAINT users_oidc_subject_nonempty CHECK (length(btrim(oidc_subject)) > 0),
    CONSTRAINT users_email_nonempty CHECK (length(btrim(email)) > 0)
);

CREATE UNIQUE INDEX users_email_lower_unique ON users (lower(email));

CREATE TABLE organization_memberships (
    organization_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    role TEXT NOT NULL CHECK (role IN ('owner', 'admin', 'editor', 'viewer')),
    invited_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (organization_id, user_id)
);

CREATE INDEX organization_memberships_user_id_idx
    ON organization_memberships (user_id, organization_id);

-- At most one active Owner. Ownership transfer must update both memberships
-- in a single transaction; service logic will additionally prevent zero Owners.
CREATE UNIQUE INDEX organization_memberships_one_owner_idx
    ON organization_memberships (organization_id)
    WHERE role = 'owner';

CREATE TABLE organization_invitations (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    organization_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    email TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('admin', 'editor', 'viewer')),
    token_digest BYTEA NOT NULL UNIQUE,
    invited_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'accepted', 'revoked', 'expired')),
    expires_at TIMESTAMPTZ NOT NULL,
    accepted_by UUID REFERENCES users(id) ON DELETE SET NULL,
    accepted_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT organization_invitations_email_nonempty CHECK (length(btrim(email)) > 0),
    CONSTRAINT organization_invitations_token_digest_length CHECK (octet_length(token_digest) = 32),
    CONSTRAINT organization_invitations_acceptance_consistent CHECK (
        (status = 'accepted' AND accepted_at IS NOT NULL AND accepted_by IS NOT NULL)
        OR (status <> 'accepted' AND accepted_at IS NULL AND accepted_by IS NULL)
    ),
    CONSTRAINT organization_invitations_revocation_consistent CHECK (
        (status = 'revoked' AND revoked_at IS NOT NULL)
        OR (status <> 'revoked' AND revoked_at IS NULL)
    )
);

CREATE UNIQUE INDEX organization_invitations_pending_email_unique
    ON organization_invitations (organization_id, lower(email))
    WHERE status = 'pending';

CREATE INDEX organization_invitations_expiry_idx
    ON organization_invitations (expires_at)
    WHERE status = 'pending';

CREATE TABLE organization_audit_log (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    organization_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    actor_user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    action TEXT NOT NULL,
    target_user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT organization_audit_action_nonempty CHECK (length(btrim(action)) > 0)
);

CREATE INDEX organization_audit_log_organization_created_idx
    ON organization_audit_log (organization_id, created_at DESC);

CREATE INDEX organization_audit_log_actor_created_idx
    ON organization_audit_log (actor_user_id, created_at DESC);
