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
