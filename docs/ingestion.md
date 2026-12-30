# Event ingestion

Aster accepts first-party event batches at `POST /api/v1/events`.

## Authentication

Provision an organization, project and ingest-scoped project API key through the trusted
server-side [control-plane API](control-plane.md). The API key secret is
returned once when created; Aster stores only its SHA-256 hash and key prefix.

Send the project key in the `Authorization` header:

```http
Authorization: Bearer ast_live_...
Content-Type: application/json
```

Project keys are intended for event ingestion and may be embedded in browser
applications. Never expose `ASTER_ADMIN_TOKEN` or use it as an ingestion key.
Keep administrator operations on a trusted server.

For browser applications, use the [JavaScript SDK](javascript-sdk.md), which
generates in-memory pseudonymous identifiers and batches events automatically.

## Historical imports

Trusted migration jobs can import events for a specific project with the
server-side administrator credential. This endpoint is not intended for
browsers or public SDKs:

```http
POST /api/v1/admin/projects/{project_id}/import-events
Authorization: Bearer $ASTER_ADMIN_TOKEN
Content-Type: application/json
```

The request uses the same `events` batch shape and validation rules as normal
ingestion (1–100 events per request). Every imported event must include an
RFC 3339 `occurred_at` timestamp; the timestamp is preserved rather than
replaced with the import time. Supply a stable `event_id` UUID when retrying
batches so ClickHouse's replacing table can collapse duplicate event rows.

The endpoint requires the path's project ID to identify an existing project
and assigns that ID to every row. It does not accept client-supplied GeoIP or
device fields. Because historical imports do not have
the original network connection or user-agent headers, imported rows use
unknown device classification and empty geographic/browser enrichment.
Import jobs should send batches sequentially and retain their source cursor
until Aster returns HTTP 202.

Never expose `ASTER_ADMIN_TOKEN` to a browser, SDK, or untrusted migration
client. Run imports from a trusted server-side process.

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
| `utm_source`, `utm_medium`, `utm_campaign`, `utm_content`, `utm_term` | no | each at most 256 bytes |
| `utm_source` | no | at most 256 bytes |
| `utm_medium` | no | at most 256 bytes |
| `utm_campaign` | no | at most 256 bytes |
| `utm_content` | no | at most 256 bytes |
| `utm_term` | no | at most 256 bytes |

Unknown event fields are rejected. In particular, clients cannot submit an IP address or override server-enriched geography/device fields. The API uses the socket peer address for optional server-side GeoIP enrichment and never persists the raw IP address. If the peer is inside a CIDR listed in `ASTER_TRUSTED_PROXIES`, it may use `CF-Connecting-IP`, `X-Real-IP` or the rightmost untrusted address in `X-Forwarded-For`; forwarded headers from untrusted peers are ignored. Configure `ASTER_GEOIP_DATABASE` with a MaxMind GeoLite2 City `.mmdb` file to populate country, region and city fields. Without a database, those fields remain empty.

The complete HTTP request body is limited to 256 KiB.

## Response

A successful write returns HTTP `202 Accepted`:

```json
{
  "accepted": 1,
  "event_ids": ["00000000-0000-4000-8000-000000000000"]
}
```

An event batch is acknowledged with HTTP 202 after its enriched records have been committed to the PostgreSQL ingestion queue. A background worker persists queued batches to ClickHouse; a process restart does not discard queued work. Invalid payloads return HTTP 400; missing or invalid credentials return HTTP 401.

## Local smoke test

After creating the project and API key:

```sh
curl -X POST http://localhost:8080/api/v1/events \
  -H "Authorization: Bearer $API_KEY" \
  -H "Content-Type: application/json" \
  --data '{"events":[{"event_name":"pageview","distinct_id":"visitor-1","hostname":"example.com","pathname":"/"}]}'
```

The API first commits each enriched batch to the PostgreSQL `event_ingestion_queue` table. A bounded worker pool claims due rows with `FOR UPDATE SKIP LOCKED`, writes them to ClickHouse through its HTTP `JSONEachRow` interface, and removes them only after ClickHouse confirms the insert. Each API replica starts one worker by default; set `ASTER_INGESTION_WORKER_CONCURRENCY` to a positive integer to increase local parallelism (values are capped at 64). Multiple API replicas can also run workers concurrently. A worker claim has a five-minute lease with a unique fencing token. Workers renew live leases every 60 seconds while ClickHouse inserts are running; an expired or superseded worker cannot renew, acknowledge, or retry a batch. If a worker stops, another replica can reclaim the batch after the lease expires. Transient ClickHouse failures are retried with exponential backoff (up to five minutes) for at most ten attempts. HTTP 408, 425 and 429 responses are treated as transient; network failures and ClickHouse 5xx responses are also retried. Other ClickHouse 4xx responses (for example schema, type or authorization rejections) are permanent and are moved directly to the dead-letter queue without spending the retry budget. Exhausted or permanently rejected batches remain in the queue with `status = 'failed'` and their last error for operator inspection; they are not silently discarded. PostgreSQL migrations are applied automatically at API startup.

The API uses a PostgreSQL idempotency ledger keyed by `(project_id, event_id)`. A repeated event ID is acknowledged but not queued again; partially overlapping batches queue only their new event IDs. Deduplication and queue admission commit in the same transaction, so queue-full and rate-limit rejections do not consume IDs. Each idempotency key is retained until 25 months after the later of ingestion time and the event's `occurred_at` timestamp. This keeps future-dated imported events deduplicated for at least as long as their ClickHouse rows can exist. Clients should supply a stable `event_id` UUID when retrying a request; the JavaScript SDK generates one when an event is first recorded and keeps it unchanged when retrying its in-memory batch.

The worker sends the durable PostgreSQL batch UUID as ClickHouse's `insert_deduplication_token`. The `events` table keeps a bounded 10,000-block non-replicated MergeTree deduplication log, so a retry after ClickHouse committed but the HTTP response was lost is ignored while that token remains in the log. This closes the normal lost-acknowledgement window without relying on background merges or `FINAL`. The deduplication log is finite: if more than 10,000 later blocks evict a token before its retry, ClickHouse may accept the batch again. The event table's `ReplacingMergeTree` key and stable event IDs remain a secondary convergence mechanism after merges; clients should still retain stable event IDs across retries. Queue admission is bounded across all API replicas. By default, the queue accepts at most 100,000 pending/processing batches globally and 10,000 per project. Set `ASTER_INGESTION_QUEUE_MAX_PENDING` and `ASTER_INGESTION_QUEUE_MAX_PENDING_PER_PROJECT` to positive integers to override these limits on every API replica. Admission checks and inserts are serialized by a PostgreSQL transaction-scoped advisory lock, so concurrent replicas cannot exceed the configured bounds. When either limit is reached, ingestion returns HTTP 503 with `Retry-After: 5`; clients should retry the unchanged batch with its stable event IDs.

Per-project ingestion is also rate-limited with a PostgreSQL-backed token bucket shared by all API replicas. Defaults are 10 accepted batches per second with a burst of 100 batches per project. Configure `ASTER_INGESTION_RATE_LIMIT_PER_SECOND` and `ASTER_INGESTION_RATE_LIMIT_BURST` consistently across replicas. A rate-limited request receives HTTP 429 and a `Retry-After` value in seconds. Queue-capacity rejection remains HTTP 503 with its own retry delay. Queue admission and token consumption share one PostgreSQL transaction, so a full queue does not consume rate-limit tokens.

Dead-letter replay, queue metrics, and project-level queue triage are available through the administrator endpoints below. Materialized analytics aggregates are not enabled yet. Do not add additive ClickHouse materialized views directly over `events`: delivery is at-least-once, and `ReplacingMergeTree` only collapses duplicate rows during background merges. Such views can permanently overcount retries. Until an idempotent/rebuildable rollup pipeline is implemented, analytics reports query the raw event table with ClickHouse `FINAL`, which applies `ReplacingMergeTree` deduplication at read time. This favors correct counts over the lower query cost of reading unmerged parts; operators should monitor report latency as event volume grows.

The JavaScript SDK reads the five standard UTM query parameters from the page URL and attaches them to events automatically. Once observed, campaign dimensions are retained in the SDK client's in-memory session context for subsequent events in that client session. A custom `contextProvider` can also supply campaign dimensions. Campaign dimensions are available through the analytics campaigns report.

### Existing ClickHouse installations

Fresh installations receive the UTM columns from `clickhouse/init/001_events.sql`. If the `events` table already exists, apply `clickhouse/migrations/002_campaign_attribution.sql` once before deploying the updated API and SDK.


### Visitor and bot enrichment

Aster parses the HTTP `User-Agent` header during ingestion to derive device category, browser family/version and operating-system family/version. The raw header is not stored. Known crawler user agents are classified as bots and excluded from analytics reports. Existing ClickHouse installations must apply `clickhouse/migrations/003_visitor_dimensions.sql` before deploying this version. They must also apply `clickhouse/migrations/004_insert_deduplication.sql` once to enable the bounded insert-deduplication log required for safe retries after a lost ClickHouse acknowledgement.


### GeoIP configuration

```dotenv
ASTER_GEOIP_DATABASE=/var/lib/aster/GeoLite2-City.mmdb
ASTER_TRUSTED_PROXIES=10.0.0.0/8,192.168.0.0/16
```

Only list proxy networks that are under your control. Never trust all client
addresses or accept forwarded IP headers from arbitrary peers. Country reports
are available from `GET /api/v1/analytics/countries`; location enrichment is
performed at ingestion time and does not retroactively update existing events.


## Queue operations

The queue exposes administrator-only operational endpoints. Send the
`ASTER_ADMIN_TOKEN` in the bearer authorization header; never expose it
to a browser or SDK.

Read aggregate queue health:

```http
GET /api/v1/admin/ingestion/queue
Authorization: Bearer $ASTER_ADMIN_TOKEN
```

The response contains pending, processing, failed and retrying batch counts,
plus the age in seconds of the oldest pending batch. It also reports
`stale_processing_batches`, counting processing leases older than the worker's
five-minute lease window, and `oldest_processing_age_seconds`, the age of the
oldest active processing lease. These fields help distinguish a healthy queue
from workers that stopped renewing leases; expired leases can be reclaimed by
another worker. The project-level endpoint exposes the same fields per project.
Event payloads are never included in these metrics.

List dead-letter batches (metadata only), using offset pagination:

```http
GET /api/v1/admin/ingestion/failed?limit=100&offset=0
Authorization: Bearer $ASTER_ADMIN_TOKEN
```

- `limit`: number of rows (1–100, default 100).
- `offset`: number of rows to skip (0–100000, default 0).
- Results use stable `created_at, id` ordering so pages do not reorder when timestamps match.

The endpoint returns at most 100 rows per request. Event payloads are never
included. A failed batch is retained after exhausting its ten-attempt retry budget.
Operators can explicitly put one back into the pending queue:

```http
POST /api/v1/admin/ingestion/failed/{batch_id}/replay
Authorization: Bearer $ASTER_ADMIN_TOKEN
```

A successful replay returns HTTP 202. It resets the attempt counter and prior
error, clears any lease fields, and makes the batch immediately available.
Unknown IDs and batches that are no longer failed return HTTP 404. Replay is
deliberately an explicit administrator action; it does not automatically
replay terminal failures or expose stored event payloads.


For project-level triage, the administrator can retrieve one aggregate row
per project that currently has queued batches:

```http
GET /api/v1/admin/ingestion/projects
Authorization: Bearer $ASTER_ADMIN_TOKEN
```

Each row includes the project ID, pending/processing/failed/retrying counts,
and the age of its oldest pending batch. Projects with no queue rows are
omitted. This endpoint contains metadata only and uses the same administrator
credential as the global queue endpoint.
