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
  "domain": "www.example.com",
  "platform": "web",
  "timezone": "Europe/Paris"
}
```

`platform` accepts `web`, `native` or `server`. It defaults to `web`; timezone defaults to
`UTC`.

## Project API keys

Create a project key:

```http
POST /api/v1/admin/projects/<project-id>/keys
Authorization: Bearer <ASTER_ADMIN_TOKEN>
```

The response contains the key metadata and the plaintext `secret`. The secret is returned only
once; Aster stores only its SHA-256 hash and key prefix. Save it securely and send it to SDKs as
`Authorization: Bearer <secret>`.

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
roles, domain verification and audit history are not implemented yet. These are planned follow-up capabilities.
