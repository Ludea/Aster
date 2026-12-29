//! Transactional persistence operations for organization access control.
//!
//! These methods assume the caller has already authenticated a human identity.
//! They do not authenticate OIDC tokens or create browser sessions.

use crate::{PostgresStore, StorageError};
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::json;
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct OidcUser {
    pub id: Uuid,
    pub oidc_issuer: String,
    pub oidc_subject: String,
    pub email: String,
    pub email_verified: bool,
    pub display_name: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct OrganizationMembership {
    pub organization_id: Uuid,
    pub user_id: Uuid,
    pub role: String,
    pub invited_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub email: String,
    pub display_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct OrganizationInvitation {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub email: String,
    pub role: String,
    pub invited_by: Uuid,
    pub status: String,
    pub expires_at: DateTime<Utc>,
    pub accepted_by: Option<Uuid>,
    pub accepted_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
pub struct OidcLoginTransaction {
    pub nonce: String,
    pub code_verifier: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct UserSession {
    pub id: Uuid,
    pub user_id: Uuid,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: Option<DateTime<Utc>>,
}

pub struct OrganizationAuditFilter<'a> {
    pub action: Option<&'a str>,
    pub actor: Option<&'a str>,
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct OrganizationAuditEvent {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub actor_user_id: Option<Uuid>,
    pub action: String,
    pub target_user_id: Option<Uuid>,
    pub actor_email: Option<String>,
    pub target_email: Option<String>,
    pub metadata: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct UserSecurityEvent {
    pub id: Uuid,
    pub user_id: Uuid,
    pub action: String,
    pub metadata: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
pub struct UserSessionRecord {
    pub id: Uuid,
    pub token_digest: Vec<u8>,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: Option<DateTime<Utc>>,
}

fn can_invite(actor_role: &str, invited_role: &str) -> bool {
    match actor_role {
        "owner" => matches!(invited_role, "admin" | "editor" | "viewer"),
        "admin" => matches!(invited_role, "editor" | "viewer"),
        _ => false,
    }
}

fn can_manage_member(actor_role: &str, target_role: &str) -> bool {
    match actor_role {
        "owner" => target_role != "owner",
        "admin" => matches!(target_role, "editor" | "viewer"),
        _ => false,
    }
}

fn can_assign_member_role(actor_role: &str, target_role: &str, new_role: &str) -> bool {
    can_manage_member(actor_role, target_role)
        && match actor_role {
            "owner" => matches!(new_role, "admin" | "editor" | "viewer"),
            "admin" => matches!(new_role, "editor" | "viewer"),
            _ => false,
        }
}

impl PostgresStore {
    /// Explicitly bootstrap an existing organization with its first verified Owner.
    /// This is intended for a service-admin-only recovery/rollout endpoint.
    pub async fn bootstrap_organization_owner(
        &self,
        organization_id: Uuid,
        email: &str,
    ) -> Result<OidcUser, StorageError> {
        let email = email.trim().to_ascii_lowercase();
        if email.is_empty() {
            return Err(StorageError::OrganizationAccess("owner email is required"));
        }
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT id FROM organizations WHERE id = $1 FOR UPDATE")
            .bind(organization_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StorageError::OrganizationAccess("organization not found"))?;
        let has_members = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM organization_memberships WHERE organization_id = $1)",
        )
        .bind(organization_id)
        .fetch_one(&mut *tx)
        .await?;
        if has_members {
            return Err(StorageError::OrganizationAccess(
                "organization already has memberships; bootstrap is one-time only",
            ));
        }
        let user = sqlx::query_as::<_, OidcUser>(
            "SELECT id, oidc_issuer, oidc_subject, email, email_verified, display_name, created_at, updated_at \
             FROM users WHERE lower(email) = $1 AND email_verified = TRUE FOR UPDATE",
        )
        .bind(&email)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StorageError::OrganizationAccess(
            "verified OIDC user not found for owner email",
        ))?;
        sqlx::query(
            "INSERT INTO organization_memberships (organization_id, user_id, role) \
             VALUES ($1, $2, 'owner')",
        )
        .bind(organization_id)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO organization_audit_log (organization_id, target_user_id, action, metadata) \
             VALUES ($1, $2, 'organization.owner_bootstrapped', $3)",
        )
        .bind(organization_id)
        .bind(user.id)
        .bind(json!({"email": email, "source": "service_admin"}))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(user)
    }

    /// Create an organization and its first Owner atomically.
    pub async fn create_organization_for_owner(
        &self,
        owner_user_id: Uuid,
        name: &str,
        slug: &str,
    ) -> Result<crate::Organization, StorageError> {
        let mut tx = self.pool.begin().await?;
        let verified_owner = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM users WHERE id = $1 AND email_verified = TRUE)",
        )
        .bind(owner_user_id)
        .fetch_one(&mut *tx)
        .await?;
        if !verified_owner {
            return Err(StorageError::OrganizationAccess(
                "a verified OIDC identity is required to create an organization",
            ));
        }
        let organization = sqlx::query_as::<_, crate::Organization>(
            "INSERT INTO organizations (name, slug) VALUES ($1, $2) \
             RETURNING id, name, slug, created_at",
        )
        .bind(name)
        .bind(slug)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO organization_memberships (organization_id, user_id, role) \
             VALUES ($1, $2, 'owner')",
        )
        .bind(organization.id)
        .bind(owner_user_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO organization_audit_log (organization_id, actor_user_id, action, metadata) \
             VALUES ($1, $2, 'organization.created', $3)",
        )
        .bind(organization.id)
        .bind(owner_user_id)
        .bind(json!({"slug": slug}))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(organization)
    }

    /// Create a project only for an organization Owner or Admin.
    pub async fn create_project_for_member(
        &self,
        organization_id: Uuid,
        actor_user_id: Uuid,
        name: &str,
        platform: &str,
        timezone: &str,
    ) -> Result<crate::Project, StorageError> {
        let mut tx = self.pool.begin().await?;
        let role = sqlx::query_scalar::<_, String>(
            "SELECT role FROM organization_memberships \
             WHERE organization_id = $1 AND user_id = $2 FOR UPDATE",
        )
        .bind(organization_id)
        .bind(actor_user_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StorageError::OrganizationAccess(
            "organization membership required",
        ))?;
        if role != "owner" && role != "admin" {
            return Err(StorageError::OrganizationAccess(
                "insufficient role to create projects",
            ));
        }
        let project = sqlx::query_as::<_, crate::Project>(
            "INSERT INTO projects (organization_id, name, platform, timezone) \
             VALUES ($1, $2, $3, $4) \
             RETURNING id, organization_id, name, domain, domain_verified_at, platform, timezone, created_at",
        )
        .bind(organization_id)
        .bind(name)
        .bind(platform)
        .bind(timezone)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO organization_audit_log (organization_id, actor_user_id, action, metadata) \
             VALUES ($1, $2, 'project.created', $3)",
        )
        .bind(organization_id)
        .bind(actor_user_id)
        .bind(json!({"project_id": project.id, "name": name}))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(project)
    }

    /// Resolve the caller's organization role through a project. No project
    /// details are returned for non-members.
    pub async fn project_member_role(
        &self,
        project_id: Uuid,
        user_id: Uuid,
    ) -> Result<Option<String>, StorageError> {
        Ok(sqlx::query_scalar::<_, String>(
            "SELECT m.role FROM projects p \
             JOIN organization_memberships m ON m.organization_id = p.organization_id \
             JOIN users u ON u.id = m.user_id \
             WHERE p.id = $1 AND m.user_id = $2 AND u.email_verified = TRUE",
        )
        .bind(project_id)
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Return pending invitations to authorized organization managers.
    pub async fn list_organization_invitations(
        &self,
        organization_id: Uuid,
        actor_user_id: Uuid,
    ) -> Result<Vec<OrganizationInvitation>, StorageError> {
        let actor_role = sqlx::query_scalar::<_, String>(
            "SELECT role FROM organization_memberships WHERE organization_id = $1 AND user_id = $2",
        )
        .bind(organization_id)
        .bind(actor_user_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(StorageError::OrganizationAccess(
            "organization membership required",
        ))?;
        if actor_role != "owner" && actor_role != "admin" {
            return Err(StorageError::OrganizationAccess(
                "insufficient role to list invitations",
            ));
        }
        Ok(sqlx::query_as::<_, OrganizationInvitation>(
            "SELECT id, organization_id, email, role, invited_by, status, expires_at, \
             accepted_by, accepted_at, revoked_at, created_at \
             FROM organization_invitations WHERE organization_id = $1 \
             AND status = 'pending' AND expires_at > now() ORDER BY created_at DESC",
        )
        .bind(organization_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Persist the one-time OIDC callback state before redirecting the browser.
    /// The caller supplies SHA-256(state), never the raw state value.
    pub async fn create_oidc_login_transaction(
        &self,
        state_digest: &[u8],
        nonce: &str,
        code_verifier: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        if state_digest.len() != 32
            || nonce.is_empty()
            || !(43..=128).contains(&code_verifier.len())
            || expires_at <= Utc::now()
        {
            return Err(StorageError::OrganizationAccess(
                "invalid OIDC login transaction",
            ));
        }

        sqlx::query(
            "INSERT INTO oidc_login_transactions (state_digest, nonce, code_verifier, expires_at) \
             VALUES ($1, $2, $3, $4)",
        )
        .bind(state_digest)
        .bind(nonce)
        .bind(code_verifier)
        .bind(expires_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Atomically consume a valid state value. A callback replay receives None.
    pub async fn consume_oidc_login_transaction(
        &self,
        state_digest: &[u8],
    ) -> Result<Option<OidcLoginTransaction>, StorageError> {
        if state_digest.len() != 32 {
            return Err(StorageError::OrganizationAccess("invalid OIDC state"));
        }

        Ok(sqlx::query_as::<_, OidcLoginTransaction>(
            "DELETE FROM oidc_login_transactions \
             WHERE state_digest = $1 AND expires_at > now() \
             RETURNING nonce, code_verifier, expires_at",
        )
        .bind(state_digest)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Create a browser session from an opaque random token digest.
    pub async fn create_user_session(
        &self,
        user_id: Uuid,
        token_digest: &[u8],
        expires_at: DateTime<Utc>,
    ) -> Result<UserSession, StorageError> {
        if token_digest.len() != 32 || expires_at <= Utc::now() {
            return Err(StorageError::OrganizationAccess("invalid session"));
        }

        let mut tx = self.pool.begin().await?;
        let session = sqlx::query_as::<_, UserSession>(
            "INSERT INTO user_sessions (token_digest, user_id, expires_at) \
             VALUES ($1, $2, $3) \
             RETURNING id, user_id, expires_at, created_at, last_seen_at",
        )
        .bind(token_digest)
        .bind(user_id)
        .bind(expires_at)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO user_security_events (user_id, action, metadata) VALUES ($1, 'session.created', $2)",
        )
        .bind(user_id)
        .bind(json!({"session_id": session.id}))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(session)
    }

    /// Resolve and touch a session only while it is active and unexpired.
    pub async fn authenticate_user_session(
        &self,
        token_digest: &[u8],
    ) -> Result<Option<Uuid>, StorageError> {
        if token_digest.len() != 32 {
            return Err(StorageError::OrganizationAccess("invalid session token"));
        }

        Ok(sqlx::query_scalar::<_, Uuid>(
            "UPDATE user_sessions SET last_seen_at = now() \
             WHERE token_digest = $1 AND revoked_at IS NULL AND expires_at > now() \
             RETURNING user_id",
        )
        .bind(token_digest)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Revoke a session and append its security event atomically.
    pub async fn revoke_user_session(&self, token_digest: &[u8]) -> Result<(), StorageError> {
        if token_digest.len() != 32 {
            return Err(StorageError::OrganizationAccess("invalid session token"));
        }

        let mut tx = self.pool.begin().await?;
        if let Some((session_id, user_id)) = sqlx::query_as::<_, (Uuid, Uuid)>(
            "UPDATE user_sessions SET revoked_at = now() \
             WHERE token_digest = $1 AND revoked_at IS NULL \
             RETURNING id, user_id",
        )
        .bind(token_digest)
        .fetch_optional(&mut *tx)
        .await?
        {
            sqlx::query(
                "INSERT INTO user_security_events (user_id, action, metadata) VALUES ($1, 'session.revoked', $2)",
            )
            .bind(user_id)
            .bind(json!({"session_id": session_id, "reason": "logout"}))
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// List active, unexpired sessions owned by a user. Token digests remain internal
    /// so the API can identify the current session without exposing credentials.
    pub async fn list_active_user_sessions(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<UserSessionRecord>, StorageError> {
        Ok(sqlx::query_as::<_, UserSessionRecord>(
            "SELECT id, token_digest, expires_at, created_at, last_seen_at
             FROM user_sessions
             WHERE user_id = $1 AND revoked_at IS NULL AND expires_at > now()
             ORDER BY last_seen_at DESC NULLS LAST, created_at DESC, id DESC
             LIMIT 100",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Revoke one owned session and append its security event atomically.
    pub async fn revoke_user_session_by_id(
        &self,
        user_id: Uuid,
        session_id: Uuid,
    ) -> Result<bool, StorageError> {
        let mut tx = self.pool.begin().await?;
        let revoked = sqlx::query(
            "UPDATE user_sessions SET revoked_at = now()
             WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL AND expires_at > now()",
        )
        .bind(session_id)
        .bind(user_id)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            > 0;
        if revoked {
            sqlx::query(
                "INSERT INTO user_security_events (user_id, action, metadata) VALUES ($1, 'session.revoked', $2)",
            )
            .bind(user_id)
            .bind(json!({"session_id": session_id, "reason": "user_action"}))
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(revoked)
    }

    /// Return the most recent security events belonging to one authenticated user.
    pub async fn list_user_security_events(
        &self,
        user_id: Uuid,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<UserSecurityEvent>, StorageError> {
        if !(1..=100).contains(&limit) || !(0..=10_000).contains(&offset) {
            return Err(StorageError::OrganizationAccess(
                "invalid security event pagination",
            ));
        }
        Ok(sqlx::query_as::<_, UserSecurityEvent>(
            "SELECT id, user_id, action, metadata, created_at
             FROM user_security_events
             WHERE user_id = $1
             ORDER BY created_at DESC, id DESC
             LIMIT $2 OFFSET $3",
        )
        .bind(user_id)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Upsert a user after the OIDC layer has validated issuer, subject and claims.
    /// The caller must not use this method as a substitute for token validation.
    pub async fn upsert_oidc_user(
        &self,
        issuer: &str,
        subject: &str,
        email: &str,
        email_verified: bool,
        display_name: Option<&str>,
    ) -> Result<OidcUser, StorageError> {
        let issuer = issuer.trim();
        let subject = subject.trim();
        let email = email.trim().to_ascii_lowercase();
        if issuer.is_empty() || subject.is_empty() || email.is_empty() {
            return Err(StorageError::OrganizationAccess(
                "OIDC identity fields must not be empty",
            ));
        }

        Ok(sqlx::query_as::<_, OidcUser>(
            "INSERT INTO users (oidc_issuer, oidc_subject, email, email_verified, display_name) \
             VALUES ($1, $2, $3, $4, $5) \
             ON CONFLICT (oidc_issuer, oidc_subject) DO UPDATE SET \
             email = EXCLUDED.email, email_verified = EXCLUDED.email_verified, \
             display_name = EXCLUDED.display_name, updated_at = now() \
             RETURNING id, oidc_issuer, oidc_subject, email, email_verified, display_name, created_at, updated_at",
        )
        .bind(issuer)
        .bind(subject)
        .bind(email)
        .bind(email_verified)
        .bind(display_name)
        .fetch_one(&self.pool)
        .await?)
    }
    pub async fn get_oidc_user(&self, user_id: Uuid) -> Result<Option<OidcUser>, StorageError> {
        Ok(sqlx::query_as::<_, OidcUser>(
            "SELECT id, oidc_issuer, oidc_subject, email, email_verified, display_name, created_at, updated_at FROM users WHERE id = $1",
        )
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn list_user_organizations(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<OrganizationMembership>, StorageError> {
        Ok(sqlx::query_as::<_, OrganizationMembership>(
            "SELECT m.organization_id, m.user_id, m.role, m.invited_by, m.created_at, m.updated_at, \
             u.email, u.display_name \
             FROM organization_memberships m JOIN users u ON u.id = m.user_id \
             WHERE m.user_id = $1 ORDER BY m.created_at, m.organization_id",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn list_organization_members(
        &self,
        organization_id: Uuid,
        actor_user_id: Uuid,
    ) -> Result<Vec<OrganizationMembership>, StorageError> {
        let actor_role = sqlx::query_scalar::<_, String>(
            "SELECT role FROM organization_memberships WHERE organization_id = $1 AND user_id = $2",
        )
        .bind(organization_id)
        .bind(actor_user_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(StorageError::OrganizationAccess(
            "organization membership required",
        ))?;
        if actor_role != "owner" && actor_role != "admin" {
            return Err(StorageError::OrganizationAccess(
                "insufficient role to list organization members",
            ));
        }

        Ok(sqlx::query_as::<_, OrganizationMembership>(
            "SELECT m.organization_id, m.user_id, m.role, m.invited_by, m.created_at, m.updated_at, \
             u.email, u.display_name \
             FROM organization_memberships m JOIN users u ON u.id = m.user_id \
             WHERE m.organization_id = $1 ORDER BY m.created_at, u.email",
        )
        .bind(organization_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Create an invitation. Only Owners can invite Admins; Owners and Admins
    /// can invite Editors/Viewers. The raw invitation token is never persisted.
    pub async fn create_organization_invitation(
        &self,
        organization_id: Uuid,
        actor_user_id: Uuid,
        email: &str,
        role: &str,
        token_digest: &[u8],
        expires_at: DateTime<Utc>,
    ) -> Result<OrganizationInvitation, StorageError> {
        let email = email.trim().to_ascii_lowercase();
        if email.is_empty() || token_digest.len() != 32 || expires_at <= Utc::now() {
            return Err(StorageError::OrganizationAccess(
                "invalid invitation parameters",
            ));
        }
        if !matches!(role, "admin" | "editor" | "viewer") {
            return Err(StorageError::OrganizationAccess("invalid invitation role"));
        }

        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT id FROM organizations WHERE id = $1 FOR UPDATE")
            .bind(organization_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StorageError::OrganizationAccess("organization not found"))?;

        sqlx::query(
            "UPDATE organization_invitations SET status = 'expired' \
             WHERE organization_id = $1 AND status = 'pending' AND expires_at <= now()",
        )
        .bind(organization_id)
        .execute(&mut *tx)
        .await?;

        let actor_role = sqlx::query_scalar::<_, String>(
            "SELECT role FROM organization_memberships WHERE organization_id = $1 AND user_id = $2",
        )
        .bind(organization_id)
        .bind(actor_user_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StorageError::OrganizationAccess(
            "organization membership required",
        ))?;

        if !can_invite(&actor_role, role) {
            return Err(StorageError::OrganizationAccess(
                "insufficient role to invite this member",
            ));
        }

        let invitation = sqlx::query_as::<_, OrganizationInvitation>(
            "INSERT INTO organization_invitations \
             (organization_id, email, role, token_digest, invited_by, expires_at) \
             VALUES ($1, $2, $3, $4, $5, $6) \
             RETURNING id, organization_id, email, role, invited_by, status, expires_at, \
             accepted_by, accepted_at, revoked_at, created_at",
        )
        .bind(organization_id)
        .bind(&email)
        .bind(role)
        .bind(token_digest)
        .bind(actor_user_id)
        .bind(expires_at)
        .fetch_one(&mut *tx)
        .await?;

        sqlx::query(
            "INSERT INTO organization_audit_log (organization_id, actor_user_id, action, metadata) \
             VALUES ($1, $2, 'invitation.created', $3)",
        )
        .bind(organization_id)
        .bind(actor_user_id)
        .bind(json!({"invitation_id": invitation.id, "email": email, "role": role}))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(invitation)
    }

    /// Accept an invitation for an already authenticated, verified OIDC user.
    /// The invitation row is locked so concurrent acceptance cannot create two memberships.
    pub async fn accept_organization_invitation(
        &self,
        invitation_id: Uuid,
        token_digest: &[u8],
        user_id: Uuid,
    ) -> Result<OrganizationMembership, StorageError> {
        if token_digest.len() != 32 {
            return Err(StorageError::OrganizationAccess("invalid invitation token"));
        }

        let mut tx = self.pool.begin().await?;
        let invitation = sqlx::query_as::<_, OrganizationInvitation>(
            "SELECT id, organization_id, email, role, invited_by, status, expires_at, \
             accepted_by, accepted_at, revoked_at, created_at \
             FROM organization_invitations WHERE id = $1 AND token_digest = $2 FOR UPDATE",
        )
        .bind(invitation_id)
        .bind(token_digest)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StorageError::OrganizationAccess("invalid invitation token"))?;

        if invitation.status != "pending" {
            return Err(StorageError::OrganizationAccess(
                "invitation is no longer pending",
            ));
        }
        if invitation.expires_at <= Utc::now() {
            sqlx::query("UPDATE organization_invitations SET status = 'expired' WHERE id = $1")
                .bind(invitation_id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            return Err(StorageError::OrganizationAccess("invitation has expired"));
        }

        let user = sqlx::query_as::<_, (String, bool)>(
            "SELECT email, email_verified FROM users WHERE id = $1 FOR UPDATE",
        )
        .bind(user_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StorageError::OrganizationAccess(
            "authenticated user not found",
        ))?;
        if !user.1 || !user.0.eq_ignore_ascii_case(&invitation.email) {
            return Err(StorageError::OrganizationAccess(
                "invitation email does not match verified user email",
            ));
        }

        sqlx::query("SELECT id FROM organizations WHERE id = $1 FOR UPDATE")
            .bind(invitation.organization_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StorageError::OrganizationAccess("organization not found"))?;

        let membership = sqlx::query_as::<_, OrganizationMembership>(
            "INSERT INTO organization_memberships (organization_id, user_id, role, invited_by) \
             VALUES ($1, $2, $3, $4) \
             RETURNING organization_id, user_id, role, invited_by, created_at, updated_at, \
             (SELECT email FROM users WHERE id = user_id) AS email, \
             (SELECT display_name FROM users WHERE id = user_id) AS display_name",
        )
        .bind(invitation.organization_id)
        .bind(user_id)
        .bind(&invitation.role)
        .bind(invitation.invited_by)
        .fetch_one(&mut *tx)
        .await?;

        sqlx::query(
            "UPDATE organization_invitations SET status = 'accepted', accepted_by = $2, accepted_at = now() WHERE id = $1",
        )
        .bind(invitation_id)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "INSERT INTO organization_audit_log (organization_id, actor_user_id, action, target_user_id, metadata) \
             VALUES ($1, $2, 'invitation.accepted', $2, $3)",
        )
        .bind(invitation.organization_id)
        .bind(user_id)
        .bind(json!({"invitation_id": invitation_id, "role": invitation.role}))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(membership)
    }

    pub async fn revoke_organization_invitation(
        &self,
        organization_id: Uuid,
        invitation_id: Uuid,
        actor_user_id: Uuid,
    ) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT id FROM organizations WHERE id = $1 FOR UPDATE")
            .bind(organization_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StorageError::OrganizationAccess("organization not found"))?;
        let actor_role = sqlx::query_scalar::<_, String>(
            "SELECT role FROM organization_memberships WHERE organization_id = $1 AND user_id = $2",
        )
        .bind(organization_id)
        .bind(actor_user_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StorageError::OrganizationAccess(
            "organization membership required",
        ))?;
        if actor_role != "owner" && actor_role != "admin" {
            return Err(StorageError::OrganizationAccess(
                "insufficient role to revoke invitations",
            ));
        }

        let changed = sqlx::query(
            "UPDATE organization_invitations SET status = 'revoked', revoked_at = now() \
             WHERE id = $1 AND organization_id = $2 AND status = 'pending' \
             AND ($3 = 'owner' OR role IN ('editor', 'viewer'))",
        )
        .bind(invitation_id)
        .bind(organization_id)
        .bind(&actor_role)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if changed == 0 {
            return Err(StorageError::OrganizationAccess(
                "pending invitation not found",
            ));
        }
        sqlx::query(
            "INSERT INTO organization_audit_log (organization_id, actor_user_id, action, metadata) \
             VALUES ($1, $2, 'invitation.revoked', $3)",
        )
        .bind(organization_id)
        .bind(actor_user_id)
        .bind(json!({"invitation_id": invitation_id}))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Change a member's role. Owner changes are reserved for the explicit
    /// transfer operation, which updates both memberships atomically.
    pub async fn update_organization_member_role(
        &self,
        organization_id: Uuid,
        actor_user_id: Uuid,
        target_user_id: Uuid,
        new_role: &str,
    ) -> Result<OrganizationMembership, StorageError> {
        if !matches!(new_role, "admin" | "editor" | "viewer") {
            return Err(StorageError::OrganizationAccess("invalid member role"));
        }
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT id FROM organizations WHERE id = $1 FOR UPDATE")
            .bind(organization_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StorageError::OrganizationAccess("organization not found"))?;
        let actor_role = sqlx::query_scalar::<_, String>(
            "SELECT role FROM organization_memberships WHERE organization_id = $1 AND user_id = $2",
        )
        .bind(organization_id)
        .bind(actor_user_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StorageError::OrganizationAccess(
            "organization membership required",
        ))?;
        let target_role = sqlx::query_scalar::<_, String>(
            "SELECT role FROM organization_memberships WHERE organization_id = $1 AND user_id = $2",
        )
        .bind(organization_id)
        .bind(target_user_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StorageError::OrganizationAccess("target member not found"))?;

        if !can_assign_member_role(&actor_role, &target_role, new_role) {
            return Err(StorageError::OrganizationAccess(
                "insufficient role to change this member",
            ));
        }

        let member = sqlx::query_as::<_, OrganizationMembership>(
            "UPDATE organization_memberships SET role = $3, updated_at = now() \
             WHERE organization_id = $1 AND user_id = $2 \
             RETURNING organization_id, user_id, role, invited_by, created_at, updated_at, \
             (SELECT email FROM users WHERE id = user_id) AS email, \
             (SELECT display_name FROM users WHERE id = user_id) AS display_name",
        )
        .bind(organization_id)
        .bind(target_user_id)
        .bind(new_role)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO organization_audit_log (organization_id, actor_user_id, action, target_user_id, metadata) \
             VALUES ($1, $2, 'member.role_changed', $3, $4)",
        )
        .bind(organization_id)
        .bind(actor_user_id)
        .bind(target_user_id)
        .bind(json!({"role": new_role}))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(member)
    }

    pub async fn remove_organization_member(
        &self,
        organization_id: Uuid,
        actor_user_id: Uuid,
        target_user_id: Uuid,
    ) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT id FROM organizations WHERE id = $1 FOR UPDATE")
            .bind(organization_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StorageError::OrganizationAccess("organization not found"))?;
        let actor_role = sqlx::query_scalar::<_, String>(
            "SELECT role FROM organization_memberships WHERE organization_id = $1 AND user_id = $2",
        )
        .bind(organization_id)
        .bind(actor_user_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StorageError::OrganizationAccess(
            "organization membership required",
        ))?;
        let target_role = sqlx::query_scalar::<_, String>(
            "SELECT role FROM organization_memberships WHERE organization_id = $1 AND user_id = $2",
        )
        .bind(organization_id)
        .bind(target_user_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StorageError::OrganizationAccess("target member not found"))?;

        if !can_manage_member(&actor_role, &target_role) {
            return Err(StorageError::OrganizationAccess(
                "insufficient role to remove this member",
            ));
        }

        sqlx::query(
            "DELETE FROM organization_memberships WHERE organization_id = $1 AND user_id = $2",
        )
        .bind(organization_id)
        .bind(target_user_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO organization_audit_log (organization_id, actor_user_id, action, target_user_id) \
             VALUES ($1, $2, 'member.removed', $3)",
        )
        .bind(organization_id)
        .bind(actor_user_id)
        .bind(target_user_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn transfer_organization_ownership(
        &self,
        organization_id: Uuid,
        current_owner_id: Uuid,
        new_owner_id: Uuid,
    ) -> Result<(), StorageError> {
        if current_owner_id == new_owner_id {
            return Err(StorageError::OrganizationAccess(
                "new Owner must be a different member",
            ));
        }
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT id FROM organizations WHERE id = $1 FOR UPDATE")
            .bind(organization_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StorageError::OrganizationAccess("organization not found"))?;

        let current_role = sqlx::query_scalar::<_, String>(
            "SELECT role FROM organization_memberships WHERE organization_id = $1 AND user_id = $2 FOR UPDATE",
        )
        .bind(organization_id)
        .bind(current_owner_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StorageError::OrganizationAccess(
                "current Owner membership not found",
            ))?;
        if current_role != "owner" {
            return Err(StorageError::OrganizationAccess(
                "only the current Owner can transfer ownership",
            ));
        }
        let new_member_exists = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM organization_memberships WHERE organization_id = $1 AND user_id = $2)",
        )
        .bind(organization_id)
        .bind(new_owner_id)
        .fetch_one(&mut *tx)
        .await?;
        if !new_member_exists {
            return Err(StorageError::OrganizationAccess(
                "new Owner must already be a member",
            ));
        }

        sqlx::query(
            "UPDATE organization_memberships SET role = 'admin', updated_at = now() \
             WHERE organization_id = $1 AND user_id = $2",
        )
        .bind(organization_id)
        .bind(current_owner_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE organization_memberships SET role = 'owner', updated_at = now() \
             WHERE organization_id = $1 AND user_id = $2",
        )
        .bind(organization_id)
        .bind(new_owner_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO organization_audit_log (organization_id, actor_user_id, action, target_user_id, metadata) \
             VALUES ($1, $2, 'ownership.transferred', $3, $4)",
        )
        .bind(organization_id)
        .bind(current_owner_id)
        .bind(new_owner_id)
        .bind(json!({"previous_owner_id": current_owner_id}))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// List an organization's audit history. Only Owners and Admins may inspect it.
    /// The bounded page size prevents unbounded reads from the control-plane database.
    pub async fn list_organization_audit_events(
        &self,
        organization_id: Uuid,
        actor_user_id: Uuid,
        filter: OrganizationAuditFilter<'_>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<OrganizationAuditEvent>, StorageError> {
        let actor_role = sqlx::query_scalar::<_, String>(
            "SELECT role FROM organization_memberships WHERE organization_id = $1 AND user_id = $2",
        )
        .bind(organization_id)
        .bind(actor_user_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(StorageError::OrganizationAccess(
            "organization membership required",
        ))?;
        if actor_role != "owner" && actor_role != "admin" {
            return Err(StorageError::OrganizationAccess(
                "insufficient role to read organization audit history",
            ));
        }

        Ok(sqlx::query_as::<_, OrganizationAuditEvent>(
            "SELECT audit.id, audit.organization_id, audit.actor_user_id, audit.action, audit.target_user_id, actor.email AS actor_email, target.email AS target_email, audit.metadata, audit.created_at FROM organization_audit_log AS audit LEFT JOIN users AS actor ON actor.id = audit.actor_user_id LEFT JOIN users AS target ON target.id = audit.target_user_id WHERE audit.organization_id = $1 AND ($2::text IS NULL OR position(lower($2) in lower(audit.action)) > 0) AND ($3::text IS NULL OR position(lower($3) in lower(coalesce(actor.email, ''))) > 0) AND ($4::timestamptz IS NULL OR audit.created_at >= $4) AND ($5::timestamptz IS NULL OR audit.created_at <= $5) ORDER BY audit.created_at DESC, audit.id DESC LIMIT $6 OFFSET $7",
        )
        .bind(organization_id)
        .bind(filter.action)
        .bind(filter.actor)
        .bind(filter.from)
        .bind(filter.to)
        .bind(limit.clamp(1, 100))
        .bind(offset.max(0))
        .fetch_all(&self.pool)
        .await?)
    }
}

#[cfg(test)]
mod role_policy_tests {
    use super::{can_assign_member_role, can_invite, can_manage_member};
    use chrono::{Duration, Utc};
    use sqlx::Executor;
    use uuid::Uuid;

    #[test]
    fn owner_can_manage_every_non_owner_role() {
        for role in ["admin", "editor", "viewer"] {
            assert!(can_invite("owner", role));
            assert!(can_assign_member_role("owner", "viewer", role));
            assert!(can_manage_member("owner", role));
        }
        assert!(!can_manage_member("owner", "owner"));
        assert!(!can_assign_member_role("owner", "owner", "viewer"));
    }

    #[test]
    fn admin_is_limited_to_editor_and_viewer() {
        assert!(!can_invite("admin", "admin"));
        assert!(can_invite("admin", "editor"));
        assert!(can_invite("admin", "viewer"));
        assert!(!can_manage_member("admin", "admin"));
        assert!(can_manage_member("admin", "editor"));
        assert!(can_manage_member("admin", "viewer"));
        assert!(!can_assign_member_role("admin", "editor", "admin"));
        assert!(can_assign_member_role("admin", "editor", "viewer"));
    }

    #[test]
    fn editor_and_viewer_cannot_manage_members() {
        for role in ["editor", "viewer"] {
            assert!(!can_invite(role, "viewer"));
            assert!(!can_manage_member(role, "viewer"));
            assert!(!can_assign_member_role(role, "viewer", "editor"));
        }
    }

    #[tokio::test]
    async fn user_session_security_events_are_atomic_and_user_scoped() {
        let Ok(database_url) = std::env::var("ASTER_TEST_DATABASE_URL") else {
            eprintln!("skipping PostgreSQL integration test: ASTER_TEST_DATABASE_URL is unset");
            return;
        };

        let store = crate::PostgresStore::connect(&database_url)
            .await
            .expect("connect to PostgreSQL and apply migrations");
        let suffix = Uuid::new_v4();
        let user = store
            .upsert_oidc_user(
                "https://aster.integration.test",
                &suffix.to_string(),
                &format!("{suffix}@example.test"),
                true,
                Some("Security integration test"),
            )
            .await
            .expect("create isolated test user");

        store
            .pool
            .execute(
                "CREATE OR REPLACE FUNCTION aster_test_reject_session_event() RETURNS trigger
                 LANGUAGE plpgsql AS $aster_test$ BEGIN
                 IF NEW.action = 'session.created' THEN
                     RAISE EXCEPTION 'injected audit failure';
                 END IF;
                 RETURN NEW;
                 END; $aster_test$",
            )
            .await
            .expect("install failure-injection function");
        store
            .pool
            .execute(
                "CREATE TRIGGER aster_test_reject_session_event
                 BEFORE INSERT ON user_security_events
                 FOR EACH ROW EXECUTE FUNCTION aster_test_reject_session_event()",
            )
            .await
            .expect("install failure-injection trigger");

        let failed_digest = [0x31; 32];
        let failed = store
            .create_user_session(
                user.id,
                &failed_digest,
                Utc::now() + chrono::Duration::hours(1),
            )
            .await;
        assert!(
            failed.is_err(),
            "injected audit failure must abort session creation"
        );
        let persisted_sessions =
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM user_sessions WHERE user_id = $1")
                .bind(user.id)
                .fetch_one(&store.pool)
                .await
                .expect("count sessions after rollback");
        assert_eq!(
            persisted_sessions, 0,
            "session insert must roll back with its audit event"
        );

        store
            .pool
            .execute("DROP TRIGGER aster_test_reject_session_event ON user_security_events")
            .await
            .expect("remove failure-injection trigger");
        store
            .pool
            .execute("DROP FUNCTION aster_test_reject_session_event()")
            .await
            .expect("remove failure-injection function");

        let logout_digest = [0x32; 32];
        let session = store
            .create_user_session(
                user.id,
                &logout_digest,
                Utc::now() + chrono::Duration::hours(1),
            )
            .await
            .expect("create session and audit event");
        let created_events = store
            .list_user_security_events(user.id, 10, 0)
            .await
            .expect("list creation event");
        assert_eq!(created_events.len(), 1);
        assert_eq!(created_events[0].action, "session.created");
        assert_eq!(
            created_events[0].metadata["session_id"],
            session.id.to_string()
        );
        assert!(
            created_events[0].metadata.get("token_digest").is_none(),
            "security metadata must never expose the session token digest"
        );

        store
            .revoke_user_session(&logout_digest)
            .await
            .expect("revoke session");
        store
            .revoke_user_session(&logout_digest)
            .await
            .expect("repeated logout is idempotent");
        let logout_events = store
            .list_user_security_events(user.id, 10, 0)
            .await
            .expect("list logout events");
        assert_eq!(
            logout_events
                .iter()
                .filter(|event| event.action == "session.revoked")
                .count(),
            1,
            "repeated logout must not duplicate the revocation event"
        );

        let manual_digest = [0x33; 32];
        let manual_session = store
            .create_user_session(
                user.id,
                &manual_digest,
                Utc::now() + chrono::Duration::hours(1),
            )
            .await
            .expect("create second session");
        assert!(
            store
                .revoke_user_session_by_id(user.id, manual_session.id)
                .await
                .expect("revoke owned session")
        );
        assert!(
            !store
                .revoke_user_session_by_id(user.id, manual_session.id)
                .await
                .expect("repeated manual revocation")
        );

        let other_suffix = Uuid::new_v4();
        let other_user = store
            .upsert_oidc_user(
                "https://aster.integration.test",
                &other_suffix.to_string(),
                &format!("{other_suffix}@example.test"),
                true,
                None,
            )
            .await
            .expect("create second isolated user");
        assert!(
            !store
                .revoke_user_session_by_id(other_user.id, manual_session.id)
                .await
                .expect("reject revocation by a different user"),
            "a user must not be able to revoke another user's session"
        );
        let other_events = store
            .list_user_security_events(other_user.id, 10, 0)
            .await
            .expect("list second user's events");
        assert!(
            other_events.is_empty(),
            "security history must be user-scoped"
        );

        // The active-session listing must remain bounded even for accounts with
        // unusually many browser sessions. Insert rows directly so this assertion
        // focuses on the listing query rather than the audit-event transaction.
        for _ in 0..105 {
            let mut token_digest = [0_u8; 32];
            token_digest[..16].copy_from_slice(Uuid::new_v4().as_bytes());
            token_digest[16..].copy_from_slice(Uuid::new_v4().as_bytes());
            sqlx::query(
                "INSERT INTO user_sessions (token_digest, user_id, expires_at) \\
                 VALUES ($1, $2, $3)",
            )
            .bind(token_digest.as_slice())
            .bind(user.id)
            .bind(Utc::now() + chrono::Duration::hours(1))
            .execute(&store.pool)
            .await
            .expect("insert session for bounded-list test");
        }
        let active_sessions = store
            .list_active_user_sessions(user.id)
            .await
            .expect("list bounded active sessions");
        assert_eq!(
            active_sessions.len(),
            100,
            "active session listing must never return more than 100 rows"
        );
        let other_active_sessions = store
            .list_active_user_sessions(other_user.id)
            .await
            .expect("list another user's active sessions");
        assert!(
            other_active_sessions.is_empty(),
            "active session listing must remain scoped to its owner"
        );

        // Exercise the real organization authorization paths against PostgreSQL.
        let organization = store
            .create_organization_for_owner(
                user.id,
                "Access integration",
                &format!("access-{suffix}"),
            )
            .await
            .expect("create organization with verified Owner");
        sqlx::query(
            "INSERT INTO organization_memberships (organization_id, user_id, role) VALUES ($1, $2, 'editor')",
        )
        .bind(organization.id)
        .bind(other_user.id)
        .execute(&store.pool)
        .await
        .expect("add isolated Editor");

        // Invitation creation and its audit event must commit or roll back together.
        store
            .pool
            .execute(
                "CREATE OR REPLACE FUNCTION aster_test_reject_invitation_audit() RETURNS trigger
                 LANGUAGE plpgsql AS $aster_test$ BEGIN
                 IF NEW.action = 'invitation.created' THEN
                     RAISE EXCEPTION 'injected invitation audit failure';
                 END IF;
                 RETURN NEW;
                 END; $aster_test$",
            )
            .await
            .expect("install invitation audit failure function");
        store
            .pool
            .execute(
                "CREATE TRIGGER aster_test_reject_invitation_audit
                 BEFORE INSERT ON organization_audit_log
                 FOR EACH ROW EXECUTE FUNCTION aster_test_reject_invitation_audit()",
            )
            .await
            .expect("install invitation audit failure trigger");

        let failed_invitation = store
            .create_organization_invitation(
                organization.id,
                user.id,
                &format!("rollback-{suffix}@example.test"),
                "viewer",
                &[0x42; 32],
                Utc::now() + Duration::hours(1),
            )
            .await;
        assert!(
            failed_invitation.is_err(),
            "an audit failure must abort invitation creation"
        );
        let persisted_invitations = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM organization_invitations WHERE organization_id = $1",
        )
        .bind(organization.id)
        .fetch_one(&store.pool)
        .await
        .expect("count invitations after rollback");
        assert_eq!(
            persisted_invitations, 0,
            "invitation must roll back with its audit event"
        );

        store
            .pool
            .execute("DROP TRIGGER aster_test_reject_invitation_audit ON organization_audit_log")
            .await
            .expect("remove invitation audit failure trigger");
        store
            .pool
            .execute("DROP FUNCTION aster_test_reject_invitation_audit()")
            .await
            .expect("remove invitation audit failure function");

        let invitation_email = format!("invited-{suffix}@example.test");
        let invitation_digest = [0x24; 32];
        let invitation = store
            .create_organization_invitation(
                organization.id,
                user.id,
                &invitation_email,
                "viewer",
                &invitation_digest,
                Utc::now() + Duration::hours(1),
            )
            .await
            .expect("Owner can invite a Viewer");
        assert_eq!(invitation.email, invitation_email);
        assert_eq!(invitation.status, "pending");

        let persisted_digest = sqlx::query_scalar::<_, Vec<u8>>(
            "SELECT token_digest FROM organization_invitations WHERE id = $1",
        )
        .bind(invitation.id)
        .fetch_one(&store.pool)
        .await
        .expect("read persisted invitation digest");
        assert_eq!(persisted_digest, invitation_digest);
        assert!(
            store
                .create_organization_invitation(
                    organization.id,
                    other_user.id,
                    &format!("forbidden-{suffix}@example.test"),
                    "viewer",
                    &[0x25; 32],
                    Utc::now() + Duration::hours(1),
                )
                .await
                .is_err(),
            "Editors must not invite organization members"
        );
        assert!(
            store
                .create_organization_invitation(
                    organization.id,
                    other_user.id,
                    &format!("forbidden-admin-{suffix}@example.test"),
                    "admin",
                    &[0x26; 32],
                    Utc::now() + Duration::hours(1),
                )
                .await
                .is_err(),
            "Editors must not invite Admins"
        );

        // Acceptance must bind the invitation to a verified email and commit
        // membership, invitation status, and audit event atomically.
        let invitee_email = invitation_email.clone();
        let invitee_suffix = Uuid::new_v4();
        let invitee = store
            .upsert_oidc_user(
                "https://aster.integration.test",
                &invitee_suffix.to_string(),
                &invitee_email,
                true,
                None,
            )
            .await
            .expect("create verified invitation recipient");

        store
            .pool
            .execute(
                "CREATE OR REPLACE FUNCTION aster_test_reject_invitation_accept_audit() RETURNS trigger
                 LANGUAGE plpgsql AS $aster_test$ BEGIN
                 IF NEW.action = 'invitation.accepted' THEN
                     RAISE EXCEPTION 'injected invitation acceptance audit failure';
                 END IF;
                 RETURN NEW;
                 END; $aster_test$",
            )
            .await
            .expect("install invitation acceptance audit failure function");
        store
            .pool
            .execute(
                "CREATE TRIGGER aster_test_reject_invitation_accept_audit
                 BEFORE INSERT ON organization_audit_log
                 FOR EACH ROW EXECUTE FUNCTION aster_test_reject_invitation_accept_audit()",
            )
            .await
            .expect("install invitation acceptance audit failure trigger");

        assert!(
            store
                .accept_organization_invitation(invitation.id, &invitation_digest, invitee.id)
                .await
                .is_err(),
            "an audit failure must abort invitation acceptance"
        );
        let pending_after_rollback = sqlx::query_scalar::<_, String>(
            "SELECT status FROM organization_invitations WHERE id = $1",
        )
        .bind(invitation.id)
        .fetch_one(&store.pool)
        .await
        .expect("read invitation status after acceptance rollback");
        assert_eq!(pending_after_rollback, "pending");
        let memberships_after_rollback = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM organization_memberships WHERE organization_id = $1 AND user_id = $2",
        )
        .bind(organization.id)
        .bind(invitee.id)
        .fetch_one(&store.pool)
        .await
        .expect("count memberships after acceptance rollback");
        assert_eq!(memberships_after_rollback, 0);

        store
            .pool
            .execute(
                "DROP TRIGGER aster_test_reject_invitation_accept_audit ON organization_audit_log",
            )
            .await
            .expect("remove invitation acceptance audit failure trigger");
        store
            .pool
            .execute("DROP FUNCTION aster_test_reject_invitation_accept_audit()")
            .await
            .expect("remove invitation acceptance audit failure function");

        let wrong_email_suffix = Uuid::new_v4();
        let wrong_email_user = store
            .upsert_oidc_user(
                "https://aster.integration.test",
                &wrong_email_suffix.to_string(),
                &format!("wrong-{suffix}@example.test"),
                true,
                None,
            )
            .await
            .expect("create verified user with a different email");
        assert!(
            store
                .accept_organization_invitation(
                    invitation.id,
                    &invitation_digest,
                    wrong_email_user.id
                )
                .await
                .is_err(),
            "a verified user with a different email cannot accept the invitation"
        );
        let pending_after_email_mismatch = sqlx::query_scalar::<_, String>(
            "SELECT status FROM organization_invitations WHERE id = $1",
        )
        .bind(invitation.id)
        .fetch_one(&store.pool)
        .await
        .expect("read invitation status after email mismatch");
        assert_eq!(pending_after_email_mismatch, "pending");

        let accepted_membership = store
            .accept_organization_invitation(invitation.id, &invitation_digest, invitee.id)
            .await
            .expect("verified recipient can accept invitation");
        assert_eq!(accepted_membership.role, "viewer");
        assert!(
            store
                .accept_organization_invitation(invitation.id, &invitation_digest, invitee.id)
                .await
                .is_err(),
            "an invitation can only be accepted once"
        );
        let accepted_status = sqlx::query_scalar::<_, String>(
            "SELECT status FROM organization_invitations WHERE id = $1",
        )
        .bind(invitation.id)
        .fetch_one(&store.pool)
        .await
        .expect("read accepted invitation status");
        assert_eq!(accepted_status, "accepted");

        let revoke_digest = [0x27; 32];
        let revoke_invitation = store
            .create_organization_invitation(
                organization.id,
                user.id,
                &format!("revoke-{suffix}@example.test"),
                "viewer",
                &revoke_digest,
                Utc::now() + Duration::hours(1),
            )
            .await
            .expect("create invitation for revocation test");
        assert!(
            store
                .revoke_organization_invitation(
                    organization.id,
                    revoke_invitation.id,
                    other_user.id
                )
                .await
                .is_err(),
            "Editors cannot revoke invitations"
        );
        store
            .revoke_organization_invitation(organization.id, revoke_invitation.id, user.id)
            .await
            .expect("Owner can revoke a pending invitation");
        assert!(
            store
                .revoke_organization_invitation(organization.id, revoke_invitation.id, user.id)
                .await
                .is_err(),
            "a revoked invitation cannot be revoked again"
        );
        let revoked_status = sqlx::query_scalar::<_, String>(
            "SELECT status FROM organization_invitations WHERE id = $1",
        )
        .bind(revoke_invitation.id)
        .fetch_one(&store.pool)
        .await
        .expect("read revoked invitation status");
        assert_eq!(revoked_status, "revoked");
        let invitation_audit_count = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM organization_audit_log WHERE organization_id = $1 AND action IN ('invitation.accepted', 'invitation.revoked')",
        )
        .bind(organization.id)
        .fetch_one(&store.pool)
        .await
        .expect("count invitation audit events");
        assert_eq!(invitation_audit_count, 2);

        // Expired invitations transition to an explicit terminal state.
        let expired_digest = [0x28; 32];
        let expired_invitation = store
            .create_organization_invitation(
                organization.id,
                user.id,
                &format!("expired-{suffix}@example.test"),
                "viewer",
                &expired_digest,
                Utc::now() + Duration::hours(1),
            )
            .await
            .expect("create invitation for expiry test");
        sqlx::query("UPDATE organization_invitations SET expires_at = $2 WHERE id = $1")
            .bind(expired_invitation.id)
            .bind(Utc::now() - Duration::minutes(1))
            .execute(&store.pool)
            .await
            .expect("expire invitation");
        assert!(
            store
                .accept_organization_invitation(expired_invitation.id, &expired_digest, invitee.id)
                .await
                .is_err(),
            "expired invitation must not be accepted"
        );
        let expired_status = sqlx::query_scalar::<_, String>(
            "SELECT status FROM organization_invitations WHERE id = $1",
        )
        .bind(expired_invitation.id)
        .fetch_one(&store.pool)
        .await
        .expect("read expired invitation status");
        assert_eq!(expired_status, "expired");

        // Row locking guarantees that concurrent requests can consume a token once.
        let concurrent_email = format!("concurrent-{suffix}@example.test");
        let concurrent_user_suffix = Uuid::new_v4();
        let concurrent_user = store
            .upsert_oidc_user(
                "https://aster.integration.test",
                &concurrent_user_suffix.to_string(),
                &concurrent_email,
                true,
                None,
            )
            .await
            .expect("create concurrent invitation recipient");
        let concurrent_digest = [0x29; 32];
        let concurrent_invitation = store
            .create_organization_invitation(
                organization.id,
                user.id,
                &concurrent_email,
                "viewer",
                &concurrent_digest,
                Utc::now() + Duration::hours(1),
            )
            .await
            .expect("create invitation for concurrent acceptance");
        let (first_acceptance, second_acceptance) = tokio::join!(
            store.accept_organization_invitation(
                concurrent_invitation.id,
                &concurrent_digest,
                concurrent_user.id
            ),
            store.accept_organization_invitation(
                concurrent_invitation.id,
                &concurrent_digest,
                concurrent_user.id
            )
        );
        assert_ne!(
            first_acceptance.is_ok(),
            second_acceptance.is_ok(),
            "exactly one concurrent acceptance must succeed"
        );

        assert!(
            store
                .list_organization_members(organization.id, other_user.id)
                .await
                .is_err(),
            "Editors must not enumerate organization membership"
        );
        assert!(
            store
                .create_project_for_member(
                    organization.id,
                    other_user.id,
                    "Forbidden project",
                    "web",
                    "UTC",
                )
                .await
                .is_err(),
            "Editors must not create projects"
        );

        // A failed audit write must roll back a membership mutation too.
        store
            .pool
            .execute(
                "CREATE OR REPLACE FUNCTION aster_test_reject_member_audit() RETURNS trigger
                 LANGUAGE plpgsql AS $aster_test$ BEGIN
                 IF NEW.action = 'member.role_changed' THEN
                     RAISE EXCEPTION 'injected organization audit failure';
                 END IF;
                 RETURN NEW;
                 END; $aster_test$",
            )
            .await
            .expect("install organization audit failure function");
        store
            .pool
            .execute(
                "CREATE TRIGGER aster_test_reject_member_audit
                 BEFORE INSERT ON organization_audit_log
                 FOR EACH ROW EXECUTE FUNCTION aster_test_reject_member_audit()",
            )
            .await
            .expect("install organization audit failure trigger");

        assert!(
            store
                .update_organization_member_role(organization.id, user.id, other_user.id, "viewer")
                .await
                .is_err(),
            "audit failure must abort role update"
        );
        let role_after_rollback = sqlx::query_scalar::<_, String>(
            "SELECT role FROM organization_memberships WHERE organization_id = $1 AND user_id = $2",
        )
        .bind(organization.id)
        .bind(other_user.id)
        .fetch_one(&store.pool)
        .await
        .expect("read role after failed transaction");
        assert_eq!(
            role_after_rollback, "editor",
            "role update must roll back with audit event"
        );

        store
            .pool
            .execute("DROP TRIGGER aster_test_reject_member_audit ON organization_audit_log")
            .await
            .expect("remove organization audit failure trigger");
        store
            .pool
            .execute("DROP FUNCTION aster_test_reject_member_audit()")
            .await
            .expect("remove organization audit failure function");

        let project = store
            .create_project_for_member(organization.id, user.id, "Authorized project", "web", "UTC")
            .await
            .expect("Owner can create project");
        assert_eq!(project.organization_id, organization.id);

        store
            .update_organization_member_role(organization.id, user.id, other_user.id, "viewer")
            .await
            .expect("Owner can change Editor to Viewer");
        assert!(
            store
                .list_organization_members(organization.id, other_user.id)
                .await
                .is_err(),
            "Viewers must not enumerate organization membership"
        );

        store
            .transfer_organization_ownership(organization.id, user.id, other_user.id)
            .await
            .expect("Owner can transfer ownership to an existing member");
        let roles = sqlx::query_as::<_, (Uuid, String)>(
            "SELECT user_id, role FROM organization_memberships WHERE organization_id = $1",
        )
        .bind(organization.id)
        .fetch_all(&store.pool)
        .await
        .expect("read transferred organization roles");
        assert!(
            roles
                .iter()
                .any(|(id, role)| *id == user.id && role == "admin")
        );
        assert!(
            roles
                .iter()
                .any(|(id, role)| *id == other_user.id && role == "owner")
        );
        assert!(
            store
                .create_project_for_member(
                    organization.id,
                    user.id,
                    "Former owner project",
                    "web",
                    "UTC",
                )
                .await
                .is_ok(),
            "the former Owner becomes Admin and retains project creation rights"
        );

        sqlx::query("DELETE FROM organizations WHERE id = $1")
            .bind(organization.id)
            .execute(&store.pool)
            .await
            .expect("clean up isolated organization and project");

        sqlx::query("DELETE FROM users WHERE id IN ($1, $2, $3, $4, $5)")
            .bind(user.id)
            .bind(other_user.id)
            .bind(invitee.id)
            .bind(wrong_email_user.id)
            .bind(concurrent_user.id)
            .execute(&store.pool)
            .await
            .expect("clean up isolated users and dependent records");
    }
}
