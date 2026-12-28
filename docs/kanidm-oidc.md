# Kanidm OIDC setup

Aster uses standard OpenID Connect (OIDC). Kanidm is the identity provider and is
managed with the `kanidm` CLI; Aster does not call the Kanidm administration API
and does not need a Kanidm-specific authentication SDK.

## Register Aster as an OAuth2 client

Create a dedicated confidential/basic OAuth2 client in Kanidm. Replace the example
host, client ID, URLs, and group with the values from your deployment.

```sh
kanidm group create aster_users
kanidm group add-members aster_users <username>

kanidm system oauth2 create aster "Aster" https://aster.example.com
kanidm system oauth2 add-redirect-url aster https://aster.example.com/api/v1/auth/oidc/callback
kanidm system oauth2 update-scope-map aster aster_users openid email profile
kanidm system oauth2 show-basic-secret aster
```

Add the users allowed to sign in to the `aster_users` group (or replace that group
with an existing group). The `openid` scope is mandatory. The `email` scope asks
Kanidm to include the email claims, and `profile` requests profile claims. Aster
must still require `email_verified=true` before using an email address for account
matching or invitations.

Store the value returned by `show-basic-secret` in the server-side secret manager.
Never put it in the dashboard, browser SDK, URL, or source control.

## Configure Aster

Set these server-side environment variables:

```dotenv
ASTER_OIDC_ISSUER=https://idm.example.com/oauth2/openid/aster
ASTER_OIDC_CLIENT_ID=aster
ASTER_OIDC_CLIENT_SECRET=<basic-client-secret>
ASTER_OIDC_REDIRECT_URI=https://aster.example.com/api/v1/auth/oidc/callback
ASTER_SESSION_SECRET=<at-least-32-random-bytes>
```

The issuer is client-specific. Do not configure the Kanidm server root as issuer.
Aster obtains the discovery document from the client-specific discovery endpoint:

```text
https://idm.example.com/oauth2/openid/aster/.well-known/openid-configuration
```

Use the issuer value from the discovery document exactly as returned by Kanidm.
Do not manually substitute token, authorization, JWKS, or user-info endpoint URLs;
OIDC Discovery is the source of truth.

## Protocol requirements

Aster's server-side OIDC client must implement:

- Authorization Code flow with PKCE `S256`.
- Client authentication using HTTP Basic at the token endpoint.
- ID-token signature verification using the algorithm advertised by discovery;
  Kanidm currently requires `ES256`.
- Strict validation of `iss`, `aud` (and `azp` when applicable), `exp`,
  `iat`, `nonce`, and the verified-email claim.
- Single-use state and nonce binding, short-lived PKCE transactions, and secure,
  HttpOnly, SameSite cookies for Aster sessions.

Do not disable PKCE in Kanidm to accommodate Aster. Do not trust identity headers
from a reverse proxy as a substitute for validating OIDC tokens.

## Client administration

Use the Kanidm client for lifecycle operations (creating the OAuth2 resource server,
managing redirect URLs, scope maps, client secrets, and access groups). Aster only
uses the standard OIDC endpoints exposed for this client. The OIDC client is confidential;
its secret is only consumed by the backend. Rotating the client secret
in Kanidm requires updating `ASTER_OIDC_CLIENT_SECRET` in Aster's secret store.

## Current implementation status

The repository currently contains configuration validation, startup discovery, bounded
HTTPS metadata retrieval, Basic-authenticated authorization-code exchange, ES256/JWKS
signature verification, claim validation, one-time state/nonce/PKCE transactions,
browser-bound state cookies, opaque HMAC-digested sessions, and these endpoints:

- `GET /api/v1/auth/oidc/login`
- `GET /api/v1/auth/oidc/callback`
- `POST /api/v1/auth/oidc/logout`
- `GET /api/v1/auth/me`

The remaining work is to add authorization middleware for protected organization and
project operations, role-aware organization-management routes, JWKS caching/rotation
handling, invitation email delivery, bootstrap of existing organizations, and full
end-to-end tests against a real Kanidm test instance. The current login endpoints are
not a substitute for role enforcement on the existing admin and analytics routes.
