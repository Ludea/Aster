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

List project key metadata (the secret is never returned by this endpoint):

```http
GET /api/v1/admin/projects/<project-id>/keys
Authorization: Bearer <ASTER_ADMIN_TOKEN>
```

The response includes each key's ID, visible prefix, scope, creation time, last use and
revocation time. It never includes the stored hash or plaintext secret.

Revoke a project key:

```http
DELETE /api/v1/admin/projects/<project-id>/keys/<key-id>
Authorization: Bearer <ASTER_ADMIN_TOKEN>
```

The key must belong to the supplied project and still be active. A missing, already revoked,
or cross-project key returns `404 Not Found`; successful revocation returns `204 No Content`.

Rotate an active project key:

```http
POST /api/v1/admin/projects/<project-id>/keys/<key-id>/rotate
Authorization: Bearer <ASTER_ADMIN_TOKEN>
```

Rotation is atomic: Aster revokes the selected active key and creates a replacement with
the same scope. The response contains the new secret exactly once; store it securely before
closing the response. A key that is already revoked, or does not belong to the project,
returns `404 Not Found`.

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
