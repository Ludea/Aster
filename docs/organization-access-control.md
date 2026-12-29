# Organization access control

## Status

This document defines the implementation contract for multi-user organization access.
The current control plane is protected by a single `ASTER_ADMIN_TOKEN`; it does not
yet authenticate human users. Organization roles must not be presented as enforced
until the user-authentication layer and authorization checks are deployed together.

## Goals

- Allow an organization to be managed by multiple people.
- Keep organization membership separate from project API keys.
- Enforce authorization on the server for every organization and project operation.
- Support invitations, role changes, revocation, and auditable membership changes.
- Preserve existing single-operator deployments during migration.

## Identity boundary

Aster needs a stable authenticated principal before it can safely authorize a member.
The principal must contain a verified, normalized email address and a stable subject
identifier from the configured identity provider. Email alone is not a durable user ID:
it can change, and an invitation must not grant access merely because a request supplies
an email string.

The implementation uses provider-neutral OIDC Authorization Code flow with PKCE S256.
Kanidm is the deployment target: configure its client-specific issuer
`https://<kanidm-host>/oauth2/openid/<client-id>` (not the Kanidm server root), then
retrieve `/.well-known/openid-configuration` from that issuer. Kanidm requires client
authentication with HTTP Basic at the token endpoint and ES256 ID-token signatures;
the verifier must support ES256 rather than assuming RS256. Keep the protocol generic
so another compliant OIDC provider can be configured without provider-specific login
code.

Validate issuer, audience, signature, expiry, nonce, and state in the API. Provider
configuration must be explicit. Do not silently trust forwarded identity headers or
accept an email claim without a verified-email assertion.

## Roles

| Role | Organization settings | Projects | Members | Billing |
| --- | --- | --- | --- | --- |
| Owner | Manage | Full access | Invite, change roles, remove | Manage |
| Admin | Manage | Full access | Invite, change Editor/Viewer | View |
| Editor | View | Read analytics and manage analytics configuration | None | None |
| Viewer | View | Read analytics | None | None |

There must be exactly one active Owner per organization. Ownership transfer is an
explicit operation; deleting or suspending the last Owner is rejected. Admins cannot
grant Owner, promote themselves, or remove an Owner.

Project API keys remain machine credentials with their existing scopes. They must not
be treated as human sessions and must never inherit organization membership implicitly.

## Persistence model

Introduce:

- `users`: internal UUID, unique OIDC issuer/subject pair, verified email, timestamps.
- `organization_memberships`: organization/user pair, role, inviter, timestamps.
- `organization_invitations`: organization, normalized email, role, token digest,
  inviter, expiry, accepted/revoked timestamps.
- `organization_audit_log`: actor, organization, action, target, metadata, timestamp.

Use foreign keys with deliberate delete behavior, unique constraints for one membership
per user and one pending invitation per organization/email, and indexes for membership
lookup by user and organization. Store only a cryptographic digest of invitation tokens.
Tokens are single-use, high entropy, expire, and are returned only once at creation.

## API contract

All routes below require a validated human session, except invitation acceptance, which
requires a single-use invitation token and a matching verified email identity.

- `GET /api/v1/me`
- `GET /api/v1/organizations/{organization_id}/members`
- `POST /api/v1/organizations/{organization_id}/invitations`
- `DELETE /api/v1/organizations/{organization_id}/invitations/{invitation_id}`
- `POST /api/v1/invitations/accept`
- `PATCH /api/v1/organizations/{organization_id}/members/{user_id}`
- `DELETE /api/v1/organizations/{organization_id}/members/{user_id}`
- `POST /api/v1/organizations/{organization_id}/transfer-ownership`

Authorization is checked inside the API handler/service layer, not in the dashboard.
Every project-scoped handler resolves the project's organization and checks the caller's
membership role. Unknown organizations and unauthorized organizations should not leak
existence through distinguishable responses.

## Migration and compatibility

1. Add OIDC configuration and session validation without changing existing admin routes.
2. Add user, membership, invitation, and audit tables.
3. Add role checks to new organization routes and then to project administration routes.
4. Provide an explicit bootstrap path that assigns the configured initial administrator
   as Owner; never infer ownership from the first arbitrary request.
5. Keep `/api/v1/admin/*` behind `ASTER_ADMIN_TOKEN` for service administration.
6. Only after all human routes enforce membership should the dashboard switch from the
   admin token to user sessions.

## Security and test requirements

- Reject unverified email claims, issuer/subject mismatches, expired sessions, and replayed
  invitation tokens.
- Test every role against every mutation and read boundary (including direct API calls).
- Test last-Owner protection, ownership transfer, invitation expiry, revocation, duplicate
  invitations, and concurrent acceptance.
- Ensure audit records are written in the same database transaction as the mutation.
- Never put bearer tokens, invitation secrets, or OIDC tokens in logs.
- Do not expose admin credentials to browser code.

## Rollout constraint

This is a security-sensitive cross-cutting change. A schema-only migration or dashboard-only
role selector is not a functioning access-control implementation. The feature is complete
only when identity, persistence, API authorization, dashboard session handling, and tests
are delivered together.


## HTTP API and browser dashboard

The API exposes the organization workflow using the authenticated OIDC browser session:

- `POST /api/v1/organizations` creates an organization and atomically assigns its creator as the first Owner.
- `GET /api/v1/organizations/{organization_id}/projects` lists projects for any organization member.
- `POST /api/v1/organizations/{organization_id}/projects` creates a project for Owner/Admin.
- `GET /api/v1/organizations/{organization_id}/members`, `GET /api/v1/organizations/{organization_id}/invitations`, and `GET /api/v1/organizations/{organization_id}/audit-log` are available to Owner/Admin. The audit endpoint returns newest-first events with `limit` (default 50, maximum 100) and `offset` pagination. Add `format=csv&limit=100` to download up to the 100 newest matching events as a CSV file (the export uses the same authorization and filters). The dashboard exposes this as “Export latest 100 (CSV)”. Optional `action` and `actor` query parameters perform case-insensitive substring matches against action names and actor email addresses. Optional RFC 3339 `from` and `to` timestamps constrain the event creation time; `from` must not be later than `to`. It never exposes invitation tokens or authentication credentials.
- `POST /api/v1/organizations/{organization_id}/invitations` invites an Admin/Editor/Viewer according to the caller's role. Invitations expire after seven days and are sent by the configured email provider. The raw invitation token is never returned by the API.
- `POST /api/v1/invitations/accept` consumes an invitation once and requires the authenticated user's verified email to match.
- `DELETE /api/v1/organizations/{organization_id}/invitations/{invitation_id}` revokes an invitation.
- `PATCH /api/v1/organizations/{organization_id}/members/{user_id}` changes a member role.
- `DELETE /api/v1/organizations/{organization_id}/members/{user_id}` removes a member.
- `POST /api/v1/organizations/{organization_id}/transfer-ownership` transfers the Owner role transactionally.
- `PUT /api/v1/projects/{project_id}/timezone` lets Owner/Admin/Editor update the analytics timezone.

For an existing organization with no memberships, a service administrator can perform the one-time bootstrap using `POST /api/v1/admin/organizations/{organization_id}/bootstrap-owner` with a verified OIDC email. The operation locks the organization, refuses to run if any membership already exists, assigns the first Owner, and records an audit event. It is intentionally protected by `ASTER_ADMIN_TOKEN`; it is not a public self-service route.

### Analytics authorization

Analytics and Search Console report endpoints accept either their existing project-scoped read API key or an OIDC browser session. For browser sessions the dashboard sends `X-Aster-Project-Id`; the API resolves the project's organization and checks membership on every request. Viewer can read reports. Owner/Admin/Editor can use analytics configuration endpoints. The project ID header is untrusted input and never grants access by itself.

The dashboard can discover the signed-in user's organizations and projects through `/api/v1/auth/me` and the organization project endpoint. It sends browser cookies with credentialed CORS requests and uses the membership role to hide editing controls for Viewer. A supplied project API key remains supported for integrations and existing embeds.

Invitation links preserve the dashboard return URL across OIDC login. Relative paths stay on the API origin; absolute URLs are accepted only when their origin matches the API origin or exactly matches the configured CORS allowlist. Email invitations prefer a configured HTTPS dashboard origin, so links from the Lucle desktop shell can still open the web dashboard for recipients. This prevents open redirects.


### Additional project permissions

The service-admin project routes retain their `ASTER_ADMIN_TOKEN` path and also accept a validated OIDC session where appropriate:

- Any organization member can read goals, alert settings, and internal-traffic exclusions.
- Owner/Admin/Editor can create goals and update alert and internal-traffic settings.
- Owner/Admin can set and verify project domains and create, list, rotate, or revoke project API keys.
- Owner/Admin/Editor can update the project timezone.
- API-key creation and rotation remain unavailable to Editor and Viewer because they change integration credentials.

The OIDC JWKS document is cached per discovered JWKS URI for five minutes. If a token references an unknown `kid`, Aster serializes a forced JWKS refresh and retries signature verification once. This handles key rotation without accepting an unverified token or retaining stale keys indefinitely.

The remaining production validation is an end-to-end run against a real Kanidm instance, including SMTP/email delivery, browser cookie behavior across the actual Lucle deployment origin, concurrent invitation acceptance, and key rotation.

The CORS allowlist must contain the exact cross-origin browser dashboard origins (including scheme and non-default port). Same-origin requests need no CORS entry. Wildcard origins are not suitable for credentialed browser sessions. For Lucle/Tauri deployments, include the actual web dashboard origin used for invitations as well as any desktop development origin needed for credentialed API calls.


For HTTPS deployments with a dashboard on a separate allowed origin, the session cookie uses `SameSite=None; Secure` so credentialed dashboard requests can carry it. Aster also checks the `Origin` header on state-changing requests that contain a session cookie and rejects origins outside `ASTER_CORS_ORIGINS`. The OIDC state and return-path cookies remain `SameSite=Lax`.


Project API keys have three explicit scopes after migration `0020`: `ingest` for event ingestion, `read` for analytics/report reads, and `manage` for trusted integrations that also change analytics configuration. Owner/Admin can create, list, rotate, and revoke keys. A `read` key cannot create or modify analytics configuration. The dashboard host may pass `analyticsKeyScope="manage"` only when it intentionally supplies a manage-scoped project key; otherwise the dashboard treats keys as read-only.


### Browser session management

Authenticated users can inspect and revoke their own active browser sessions:

- `GET /api/v1/auth/sessions` returns session identifiers, creation/last-seen/expiry timestamps, and a `current` flag. It never returns session tokens or token digests. The result is capped at the 100 most recently active sessions, ordered deterministically by last-seen time, creation time, and session ID; older sessions are not included.
- `DELETE /api/v1/auth/sessions/{session_id}` revokes the selected session only when it belongs to the authenticated user. Unknown, expired, revoked, or foreign session IDs return `404`.
- Both endpoints require a valid Aster OIDC session. The existing session-origin middleware protects the state-changing DELETE request against cross-origin CSRF.

Session IDs are random UUIDs generated by PostgreSQL and are independent of the opaque browser cookie. The database continues to store only keyed token digests.

### Audit des opérations sur les clés API

Les opérations Owner/Admin sur les clés API de projet sont inscrites dans le journal d'audit de l'organisation dans la même transaction PostgreSQL que la mutation :

- `project.api_key_created` lors de la création (avec l'identifiant de clé et son scope, jamais le secret ni son hash) ;
- `project.api_key_rotated` lors de la rotation (identifiants de l'ancienne et de la nouvelle clé) ;
- `project.api_key_revoked` lors de la révocation.

Les mutations effectuées depuis une session OIDC enregistrent l'identifiant de l'utilisateur. Les mutations autorisées par `ASTER_ADMIN_TOKEN` sont conservées avec un acteur nul, ce qui les distingue des actions d'un membre. L'insertion de l'événement et la mutation de clé sont atomiques : en cas d'échec de l'audit, la transaction annule également la mutation.

### Audit des changements de configuration projet

Les changements de fuseau horaire, de configuration des alertes et de domaine sont également journalisés dans `organization_audit_log` :

- `project.timezone_updated` enregistre le nouveau fuseau IANA ;
- `project.alert_settings_updated` enregistre les états et seuils des alertes ainsi que les options des rapports programmés, sans enregistrer l'URL du webhook Slack ni les adresses e-mail ;
- `project.domain_updated` enregistre le domaine configuré, sans le jeton TXT de vérification ;
- `project.domain_verified` confirme la vérification DNS sans exposer le jeton.

Chaque événement est inséré dans la même transaction PostgreSQL que sa modification. Les actions OIDC conservent l'identifiant du membre ; les actions autorisées par le jeton administrateur ont un acteur nul.

Les objectifs et les exclusions de trafic interne sont également audités : `project.goal_created` décrit le nouvel objectif (sans donnée de secret) et `project.internal_traffic_settings_updated` enregistre les listes d'adresses IP/CIDR et d'hôtes exclues. La mise à jour des deux listes est réalisée dans une transaction unique, puis journalisée dans cette même transaction. Une requête qui ne modifie aucun champ ne crée pas d'événement.

### Paramètres Search Console

La modification de la propriété Google Search Console est tracée sous `project.search_console_settings_updated`. L'événement contient l'identifiant du projet et la propriété configurée, mais aucun jeton OAuth. La mise à jour et l'insertion de l'événement sont atomiques. Les sessions OIDC enregistrent l'identifiant du membre ; les modifications par clé API ou jeton administrateur sont attribuées à un acteur système (acteur nul).

### Historique de sécurité des comptes

Les événements de sécurité liés à l'identité sont stockés séparément du journal d'audit des organisations dans `user_security_events`. Les événements `session.created` et `session.revoked` sont ajoutés dans la même transaction PostgreSQL que la création ou la révocation de session. Les révocations par déconnexion et par l'interface de gestion sont distinguées dans les métadonnées (`reason=logout` ou `reason=user_action`). Aucun jeton de session, digest, cookie ou secret OIDC n'est enregistré.

L'API `GET /api/v1/auth/security-events?limit=50&offset=0` retourne uniquement l'historique de l'utilisateur authentifié par sa session navigateur. La pagination accepte une limite de 1 à 100 événements et un offset positif ou nul. Le panneau de gestion des sessions affiche les 50 événements les plus récents.
