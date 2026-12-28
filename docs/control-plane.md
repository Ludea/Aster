# Control-plane API

The control plane manages organizations, projects and project credentials. Every route under
`/api/v1/admin` requires an administrator bearer token configured with `ASTER_ADMIN_TOKEN`.
If the setting is empty, these endpoints reject every request.

Do not expose the admin token to browser clients. Use it only from a trusted backend or operator
CLI, and protect the API with TLS.

## Organizations

List organizations:

```http
GET /api/v1/admin/organizations
Authorization: Bearer <ASTER_ADMIN_TOKEN>
```

Create an organization:

```http
POST /api/v1/admin/organizations
Authorization: Bearer <ASTER_ADMIN_TOKEN>
Content-Type: application/json

{
  "name": "Example",
  "slug": "example"
}
```

The slug must contain 1–63 lowercase ASCII letters, digits or hyphens and must be unique.

## Projects

List projects in an organization:

```http
GET /api/v1/admin/organizations/<organization-id>/projects
Authorization: Bearer <ASTER_ADMIN_TOKEN>
```

Create a project:

```http
POST /api/v1/admin/organizations/<organization-id>/projects
Authorization: Bearer <ASTER_ADMIN_TOKEN>
Content-Type: application/json

{
  "name": "Website",
  "platform": "web",
  "timezone": "Europe/Paris"
}
```

`platform` accepts `web`, `native` or `server`. It defaults to `web`; timezone defaults to
`UTC`.

## Project goals

Create a goal by mapping a human-readable name to an event name:

```http
POST /api/v1/admin/projects/<project-id>/goals
Authorization: Bearer <ASTER_ADMIN_TOKEN>
Content-Type: application/json

{
  "name": "Signups",
  "event_name": "signup"
}
```

List configured goals:

```http
GET /api/v1/admin/projects/<project-id>/goals
Authorization: Bearer <ASTER_ADMIN_TOKEN>
```

Goal names must contain 1–120 bytes and event names 1–100 bytes. A project
can have up to 100 goals. Goal names are unique within a project. Goal metrics
are available to read-scoped project API keys at
`GET /api/v1/analytics/goals`.

## Project domain verification

Assign a domain to a project:

```http
PUT /api/v1/admin/projects/<project-id>/domain
Authorization: Bearer <ASTER_ADMIN_TOKEN>
Content-Type: application/json

{
  "domain": "www.example.com"
}
```

Aster returns a DNS TXT challenge. Publish the returned value at the returned record name.
The record name is `_aster-verification.<domain>` and the TXT value starts with `aster-`.
Domains must be ASCII DNS names; internationalized names should be supplied in punycode.

Ask Aster to verify the TXT record:

```http
POST /api/v1/admin/projects/<project-id>/domain/verify
Authorization: Bearer <ASTER_ADMIN_TOKEN>
```

Aster checks the TXT record using Cloudflare's DNS-over-HTTPS resolver, so the queried domain is disclosed to Cloudflare. A successful response
sets `domain_verified_at`; a missing record returns `409 Conflict`. Verification requests
time out after five seconds. Changing a project's domain resets its verification status.

## Project API keys

Project key metadata can be listed with `GET /api/v1/admin/projects/<project-id>/keys`.
The response includes the key ID, visible prefix, scope, creation time, last use and revocation
time. It never includes the stored hash or secret.

Revoke one active key belonging to a project:

```http
DELETE /api/v1/admin/projects/<project-id>/keys/<key-id>
Authorization: Bearer <ASTER_ADMIN_TOKEN>
```

A successful revocation returns `204 No Content`. Missing, already revoked, and cross-project
keys return `404 Not Found`.

Rotate an active key:

```http
POST /api/v1/admin/projects/<project-id>/keys/<key-id>/rotate
Authorization: Bearer <ASTER_ADMIN_TOKEN>
```

Rotation atomically revokes the old key and creates a replacement with the same scope. The
new secret is returned once and is never stored in plaintext. Save it securely before closing
the response. Missing, revoked, or cross-project keys return `404 Not Found`.



List project key metadata (the secret is never returned by this endpoint):

```http
GET /api/v1/admin/projects/<project-id>/keys
Authorization: Bearer <ASTER_ADMIN_TOKEN>
```

The response includes each key's ID, visible prefix, scope, creation time, last use and
revocation time. It never includes the stored hash or plaintext secret.

Create a project key:

```http
POST /api/v1/admin/projects/<project-id>/keys
Authorization: Bearer <ASTER_ADMIN_TOKEN>
Content-Type: application/json

{
  "scope": "ingest"
}
```

The `scope` is either `ingest` (the default) or `read`. Ingestion keys may submit events but
cannot query analytics. Read keys may query analytics but cannot submit events. Create a separate
read key for a browser dashboard; it grants read access to that project's aggregates and should
be treated as a public, read-only credential when embedded in a browser.

The response contains the key metadata, its scope and the plaintext `secret`. The secret is
returned only once; Aster stores only its SHA-256 hash and key prefix. Save it securely and send
it to the appropriate SDK or dashboard as `Authorization: Bearer <secret>`.

Revoke a key:

```http
POST /api/v1/admin/keys/<key-id>/revoke
Authorization: Bearer <ASTER_ADMIN_TOKEN>
```

A successful revocation returns `204 No Content`; a missing or already revoked key returns
`404 Not Found`.

## Scope

This initial control-plane API is protected by one deployment-level administrator token. It is
intended for trusted server-side provisioning. Per-user authentication, organization membership,
roles and audit history are not implemented yet. Domain ownership verification is available through the DNS TXT flow above.

## Goals

Create an event goal with `POST /api/v1/admin/projects/{project_id}/goals` and body `{"name":"Signup","event_name":"signup"}`. Pageview goals use `{"name":"Pricing page","goal_type":"pageview","pathname":"/pricing"}`. Event goals remain the default when `goal_type` is omitted. Pageview paths must be absolute and at most 2048 bytes. A project can have up to 100 goals.

Revenue goals use `{"name":"Purchases","goal_type":"revenue","event_name":"purchase","revenue_property":"amount","currency_property":"currency"}`. The `revenue_property` must reference a numeric JSON event property. `currency_property` is optional; when omitted, revenue is reported with an empty currency code rather than assuming a currency.


## Google Search Console property

Aster can query Google Search Console for a project. Configure a Google OAuth
client and a refresh token for an account that has access to the relevant
Search Console properties. The OAuth grant must include the read-only scope
`https://www.googleapis.com/auth/webmasters.readonly`.

Set these deployment environment variables together:

```sh
ASTER_GOOGLE_OAUTH_CLIENT_ID=<OAuth client ID>
ASTER_GOOGLE_OAUTH_CLIENT_SECRET=<OAuth client secret>
ASTER_GOOGLE_OAUTH_REFRESH_TOKEN=<refresh token>
```

All three settings are optional, but if one is set all three are required.
The refresh token is kept in the deployment's secret store/environment; Aster
does not persist Google credentials in PostgreSQL. The configured Google
account is shared by projects on this Aster deployment, so grant it access
only to the properties it should be able to report on.

Assign a Search Console property to a project:

```http
PUT /api/v1/admin/projects/<project-id>/search-console
Authorization: Bearer <ASTER_ADMIN_TOKEN>
Content-Type: application/json

{
  "site_url": "sc-domain:example.com"
}
```

URL-prefix properties are also accepted, for example
`https://www.example.com/`. The property must already be verified and
accessible to the Google account represented by the refresh token. Read the
configuration with `GET /api/v1/admin/projects/<project-id>/search-console`.

Keep the administrator token and Google OAuth credentials on trusted
server-side systems. Never pass either credential to the dashboard or a
browser client.
