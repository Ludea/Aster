# Event ingestion

Aster accepts first-party event batches at `POST /api/v1/events`.

## Authentication

Each request must include a project API key:

```http
Authorization: Bearer ast_live_...
Content-Type: application/json
```

The API stores only a SHA-256 digest of the key. Generate a high-entropy key and its digest locally:

```sh
API_KEY="ast_live_$(openssl rand -hex 32)"
API_KEY_HASH="$(printf '%s' "$API_KEY" | sha256sum | cut -d' ' -f1)"
API_KEY_PREFIX="${API_KEY:0:16}"
```

Create an organization, project and key in PostgreSQL. This is currently a manual bootstrap step; the project-management API and CLI are not implemented yet:

```sql
INSERT INTO organizations (name, slug)
VALUES ('Example', 'example')
RETURNING id;

-- Use the organization UUID returned above:
INSERT INTO projects (organization_id, name, domain)
VALUES ('ORGANIZATION_UUID', 'Example website', 'example.com')
RETURNING id;

-- Use the project UUID returned above and the values generated in the shell:
INSERT INTO api_keys (project_id, key_prefix, key_hash)
VALUES ('PROJECT_UUID', 'API_KEY_PREFIX', 'API_KEY_HASH');
```

Replace the SQL placeholders with the generated values. Keep `API_KEY` secret; only its prefix and digest belong in PostgreSQL. Do not commit the key or put it in frontend source code.

## Request

A batch contains between 1 and 100 events:

```json
{
  "events": [
    {
      "event_name": "pageview",
      "distinct_id": "anonymous-visitor-id",
      "session_id": "anonymous-session-id",
      "hostname": "example.com",
      "pathname": "/pricing",
      "page_title": "Pricing",
      "screen_width": 1440,
      "properties": {
        "plan": "pro"
      }
    }
  ]
}
```

Fields:

| Field | Required | Constraints |
|---|---:|---|
| `event_name` | yes | 1–100 bytes |
| `distinct_id` | yes | 1–128 bytes; use a random pseudonymous identifier |
| `hostname` | yes | 1–253 bytes |
| `pathname` | yes | starts with `/`, at most 2048 bytes |
| `event_id` | no | UUID; useful for client-side retry deduplication |
| `occurred_at` | no | RFC 3339 timestamp; defaults to server time |
| `session_id` | no | at most 128 bytes |
| `referrer_source` | no | at most 253 bytes |
| `page_title` | no | at most 512 bytes |
| `screen_width` | no | at most 16384 |
| `properties` | no | JSON object, at most 64 fields and 8192 serialized bytes |

Unknown event fields are rejected. In particular, clients cannot submit an IP address or override server-enriched geography/device fields. The current ingestion implementation does not persist request IP addresses.

The complete HTTP request body is limited to 256 KiB.

## Response

A successful write returns HTTP `202 Accepted`:

```json
{
  "accepted": 1,
  "event_ids": ["00000000-0000-4000-8000-000000000000"]
}
```

An event is acknowledged only after ClickHouse confirms the insert. Invalid payloads return HTTP 400; missing or invalid credentials return HTTP 401.

## Local smoke test

After creating the project and API key:

```sh
curl -X POST http://localhost:8080/api/v1/events \
  -H "Authorization: Bearer $API_KEY" \
  -H "Content-Type: application/json" \
  --data '{"events":[{"event_name":"pageview","distinct_id":"visitor-1","hostname":"example.com","pathname":"/"}]}'
```

The current implementation writes rows directly to ClickHouse through its HTTP `JSONEachRow` interface. Durable queueing, retries, rate limiting, bot filtering, GeoIP/device enrichment and materialized aggregates are future ingestion-pipeline work.
