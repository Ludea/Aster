# Internal traffic exclusions

Aster can exclude known office, VPN and monitoring networks at ingestion time.
Exclusions are configured per project with the admin control-plane API.

## Read current settings

```http
GET /api/v1/admin/projects/{project_id}/internal-traffic
Authorization: Bearer $ASTER_ADMIN_TOKEN
```

The response contains the project's `excluded_ip_ranges` list.

## Update exclusions

```http
PUT /api/v1/admin/projects/{project_id}/internal-traffic
Authorization: Bearer $ASTER_ADMIN_TOKEN
Content-Type: application/json

{
  "excluded_ip_ranges": [
    "192.168.10.25",
    "10.20.0.0/16",
    "2001:db8:1234::/48"
  ],
  "excluded_hostnames": [
    "staging.example.com",
    "*.preview.example.com"
  ]
}
```

A single IPv4 or IPv6 address is normalized to a host CIDR (`/32` or
`/128`). CIDR ranges are preserved in canonical form. A maximum of 100
entries is accepted. Send an empty array to disable internal traffic filtering.

## Behavior and proxy configuration

The ingestion API resolves the client address using the peer address and the
configured trusted-proxy networks. Forwarded headers are only trusted when the
direct peer is in that trusted-proxy list. An event batch whose resolved client
IP matches an excluded range is accepted with HTTP 202 and `accepted: 0`;
its events are not inserted into ClickHouse.

The exclusion applies to new ingestion requests only. It does not retroactively
remove historical events already stored in ClickHouse, and imported historical
events have no original client IP to evaluate. The client IP itself is not
persisted as an event field.

Treat this setting as a data collection filter, not an access-control boundary:
use project API key scopes and the admin control-plane token for authorization.

## Hostname exclusions

The same endpoint can also block unwanted hostnames. Include
`excluded_hostnames` in the PUT body:

- Exact entries such as `staging.example.com` match that hostname only.
- Wildcards such as `*.preview.example.com` match subdomains, but not the
  apex hostname itself.
- Matching is case-insensitive; a trailing dot is removed.
- Hostnames must be DNS names or IP addresses, without a scheme, port, path or
  query string. A maximum of 100 entries is accepted.

`excluded_hostnames` is optional in the PUT body to preserve existing
settings. Send an empty array to clear the list. Events are filtered
individually by their reported hostname, so allowed events in the same batch
are still ingested. If every event in a batch is excluded, the API responds
with HTTP 202 and `accepted: 0`.
