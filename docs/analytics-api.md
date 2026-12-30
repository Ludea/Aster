# Analytics query API

The analytics API returns project-scoped aggregates from ClickHouse. Every
endpoint requires a read-scoped project API key in the `Authorization: Bearer`
header. The key identifies the project; clients cannot choose another project
ID in the request.

## Plausible-style Stats API compatibility

Aster exposes an initial subset of the Plausible Stats API query contract at
`POST /api/v2/query`. Authentication remains project-scoped: provide an Aster
project read key in the bearer token. The required `site_id` is accepted as a
compatibility identifier; it does not select or override the project bound to
the bearer key.

Supported event metrics are `visitors`, `pageviews`, `events` and `visits`. Revenue goals also support `total_revenue` and `average_revenue`; these metrics require an `event:goal` dimension or filter. Revenue metrics only include configured revenue goals and respect each goal's event name, numeric revenue property, currency property and exact custom-property filters. A revenue metric is returned as `{value, currency, short, long}` when all matching conversions use one currency; if matching conversions contain multiple currencies, the metric is `null` and `meta.metric_warnings` explains why. No currency conversion is attempted.
Session metrics `bounce_rate`, `visit_duration` and `views_per_visit` are
also available. Request session metrics in a separate query; they can be
grouped only by visit dimensions (`visit:source`,
`visit:country`, `visit:device`, `visit:browser`, `visit:os`,
`visit:entry_page` and `visit:exit_page`). Entry and exit pages are selected
from the first and last pageview in each session, ordered by event timestamp
and event ID. These
metrics are calculated from deduplicated pageview rows per non-bot session:
bounce rate is the percentage of sessions with exactly one pageview,
visit duration is the average elapsed seconds between the first and last
pageview (zero for a one-pageview session), and views per visit is the average
number of pageviews per session.
Supported dimensions are `event:goal`, `event:page`, `event:name`, `visit:source`,
`visit:country`, `visit:device`, `visit:browser`, `visit:os` and
`event:props:<key>` for string-valued custom event properties. Property keys
must contain 1–128 UTF-8 bytes and must not contain control characters.
Property keys are passed as ClickHouse query parameters, not interpolated into
SQL. Custom properties can also be used in the supported filter operators. `event:goal` groups and filters events by the display name of configured project goals. A goal match uses its configured event name or pageview pathname and exact custom-property filters; revenue goals additionally require the configured revenue property. The goal dimension cannot be combined with session metrics.
The date range can be one of `day`, `7d`, `30d`, `90d`, `365d`, `month`,
or an inclusive pair of `YYYY-MM-DD` dates. The optional IANA `timezone`
defaults to UTC. Pagination accepts a `limit` from 1 to 100 and a one-based
`page` from 1 to 10,000. Filters support `is`, `is_not` and case-insensitive
`contains` on the listed dimensions. Each filter has the shape
`[operator, dimension, values]`, with 1–20 string values (maximum 200 bytes
each) and up to 8 clauses. Clauses are combined with AND; values within a
clause are combined with OR. For session metrics, filters first select matching
sessions, then metrics use all pageviews in those sessions within the date range.
Regex matching (`matches`) and custom
`order_by` are not yet supported.

Example:

```http
POST /api/v2/query
Authorization: Bearer ast_live_...
Content-Type: application/json

{
  "site_id": "www.example.com",
  "date_range": "30d",
  "metrics": ["visitors", "pageviews"],
  "dimensions": ["event:page", "event:props:plan"],
  "filters": [["is", "visit:country", ["FR", "BE"]], ["is", "event:props:plan", ["pro"]], ["contains", "event:page", ["/docs"]]],
  "pagination": { "limit": 20, "page": 1 }
}
```

The response follows the Stats API result shape, with each row containing
`dimensions` and `metrics` arrays in the order requested:

```json
{
  "results": [
    { "dimensions": ["/pricing"], "metrics": [940, 1520] }
  ]
}
```

This compatibility endpoint is deliberately explicit about its supported
subset; unsupported metrics, dimensions, filter operators, custom ordering and unknown request fields return HTTP 400.

## Date range

Analytics reports accept optional `from` and `to` query parameters in
`YYYY-MM-DD` format. Dates are inclusive and interpreted in the requested IANA
`timezone` (for example, `Europe/Paris`). If `timezone` is omitted, the API
uses UTC. The dashboard reads the project's configured timezone from
`GET /api/v1/analytics/settings` and sends it with report requests.

The dashboard offers 7, 30, 90 and 365-day presets plus a custom inclusive date
range of 1 to 365 days.

- If omitted, the range defaults to the last 30 calendar days, including today.
- The maximum range is 365 calendar days.
- `from` must be on or before `to`.

## Timezone settings

```http
GET /api/v1/analytics/settings
Authorization: Bearer ast_live_...
```

The response contains the project's configured IANA timezone:

```json
{ "timezone": "Europe/Paris" }
```

Pass that value as `timezone` on analytics report requests to align calendar
boundaries, hourly buckets and cohort weeks with the project settings.

## Summary

```http
GET /api/v1/analytics/summary?from=2026-12-01&to=2026-12-27
Authorization: Bearer ast_live_...
```

Response:

```json
{
  "events": 18320,
  "pageviews": 12450,
  "visitors": 3810,
  "sessions": 4960,
  "views_per_visit": 2.51,
  "bounce_rate": 0.42,
  "visit_duration": 96
}
```

- `events`: all accepted events.
- `pageviews`: events whose `event_name` is `pageview`.
- `visitors`: approximate distinct `distinct_id` count among pageviews.
- `sessions`: sessions containing at least one pageview.
- `views_per_visit`: average pageviews per session.
- `bounce_rate`: fraction of sessions containing exactly one pageview (0–1).
- `visit_duration`: average elapsed seconds between the first and last pageview in each session. A one-pageview session has a duration of zero.

## Entry and exit page engagement

The `GET /api/v1/analytics/entry-pages` and `GET /api/v1/analytics/exit-pages` reports group sessions by their first or last pageview respectively. In addition to visits and visitors, each row includes:

- `bounce_rate`: fraction of sessions assigned to that entry or exit page that contain exactly one pageview (0–1).
- `visit_duration`: average elapsed seconds between the first and last pageview in those sessions. Single-pageview sessions have a duration of zero.

These metrics are computed once per session before grouping by page. A session is therefore attributed to exactly one entry page and one exit page; its bounce is not counted against every page it viewed.

## Weekly visitor retention cohorts

`GET /api/v1/analytics/retention-cohorts` groups visitors by the week of their
first pageview in the requested date range, then measures how many return in
each subsequent week. The first pageview is searched across the project's full
history, so an existing visitor is not incorrectly classified as new merely
because their earlier visit falls outside the report range.

The endpoint returns up to 13 weekly periods (the cohort week plus the next
12 weeks) for each cohort. Cohorts are ordered newest first; periods are
ordered from zero upward. Incomplete future periods are omitted. The same
device, browser, OS, source, campaign, pathname, country, region and city
filters apply to activity counts, while cohort membership and cohort size are
based on all first-time project visitors.

```http
GET /api/v1/analytics/retention-cohorts?from=2026-09-01&to=2026-12-27
Authorization: Bearer ast_live_...
```

Response:

```json
[
  { "cohort": "2026-09-07 00:00:00", "period": 0, "cohort_size": 120, "visitors": 120, "retention_rate": 100.0 },
  { "cohort": "2026-09-07 00:00:00", "period": 1, "cohort_size": 120, "visitors": 42, "retention_rate": 35.0 }
]
```

- `cohort`: start of the visitor's first-pageview week in the requested timezone.
- `period`: number of weeks since the cohort week (0–12).
- `cohort_size`: number of visitors first seen in that cohort.
- `visitors`: distinct cohort visitors active in that week.
- `retention_rate`: active visitors divided by cohort size, as a percentage.

## Daily time series

```http
GET /api/v1/analytics/timeseries?from=2026-12-01&to=2026-12-27
Authorization: Bearer ast_live_...
```

Returns an array ordered by UTC date:

```json
[
  { "date": "2026-12-01", "pageviews": 420, "visitors": 180 },
  { "date": "2026-12-02", "pageviews": 510, "visitors": 205 }
]
```

Every date in the requested range is returned. Dates without events contain zero pageviews and zero visitors.

## Pagination

The top-list endpoints support offset pagination. This applies to top pages, top referrers,
and top events. Existing requests remain compatible: `limit` defaults to 10 and `offset`
defaults to 0.

- `limit`: number of rows to return, from 1 to 50.
- `offset`: number of rows to skip, from 0 to 10,000.

Both parameters are validated. Results use deterministic ordering by metric descending and
value ascending, so adjacent pages have a stable tie-breaker.

Example:

```http
GET /api/v1/analytics/top-pages?from=2026-12-01&to=2026-12-27&limit=20&offset=20
Authorization: Bearer <PROJECT_READ_KEY>
```

## Top pages

```http
GET /api/v1/analytics/top-pages?limit=10
Authorization: Bearer ast_live_...
```

Returns page paths ranked by pageviews:

```json
[
  { "value": "/pricing", "pageviews": 1520, "visitors": 940, "visits": 1010, "share": 56.3 },
  { "value": "/", "pageviews": 1180, "visitors": 820, "visits": 900, "share": 43.7 }
]
```

## Top referrers

```http
GET /api/v1/analytics/top-referrers?limit=10
Authorization: Bearer ast_live_...
```

Returns non-empty referrer hostnames ranked by pageviews. Both top-list
endpoints include pageviews, approximate unique visitors, distinct visits
(non-empty session IDs) and `share`: the row's percentage of all pageviews
in the complete filtered report, rounded to one decimal place. The share is
calculated before pagination, so loading additional rows does not change the
denominator. The real-time top pages and sources use the same share definition
over the preceding five-minute window.

## Top events

```http
GET /api/v1/analytics/top-events?from=2026-12-01&to=2026-12-27&limit=10
Authorization: Bearer ast_live_...
```

Returns event names ranked by total occurrences, with approximate unique
visitors for each event:

```json
[
  { "value": "pageview", "events": 12450, "visitors": 3810 },
  { "value": "signup", "events": 180, "visitors": 176 }
]
```

The endpoint uses the same inclusive date range, `limit` (1–50, default 10), and `offset`
(0–10,000, default 0) as the other top-list endpoints. It includes all event names, including
`pageview`.

## Goal conversions

Projects can define event, pageview and revenue goals through the admin
control plane. Goals can optionally include up to three custom-property filters.
A filter compares the exact JSON value sent with the event, so strings, numbers
and booleans are supported. Property filters apply to event, pageview and
revenue goals; the analytics endpoint reports counts separately for each goal,
even when multiple goals share the same event name:

```http
GET /api/v1/analytics/goals?from=2026-12-01&to=2026-12-27
Authorization: Bearer ast_live_...
```

Response:

```json
[
  {
    "id": "00000000-0000-0000-0000-000000000001",
    "name": "Signups",
    "event_name": "signup",
    "property_filters": { "plan": "pro", "billing_cycle": "annual" },
    "events": 42,
    "visitors": 176
  }
]
```

Goals with no matching events are still returned with zero counts. Goal metrics
use the same inclusive date range and active dashboard filters as the other
analytics endpoints. Create goals with `POST /api/v1/admin/projects/{project_id}/goals` using
the server-side `ASTER_ADMIN_TOKEN`. Never send that token to a browser.
Include a `property_filters` object in the request, for example:

```json
{
  "name": "Pro annual purchases",
  "goal_type": "revenue",
  "event_name": "Purchase",
  "revenue_property": "amount",
  "currency_property": "currency",
  "property_filters": {
    "plan": "pro",
    "billing_cycle": "annual"
  }
}
```

Property names must be 1–128 bytes. Values must be non-empty strings of at most
256 bytes, numbers or booleans. Null, arrays and objects are rejected.


## Raw event export

`GET /api/v1/analytics/raw-events` returns the underlying event records for the authenticated project. It uses the standard inclusive date range and report filters (device, browser, OS, source, campaign, pathname, country and region). The response includes event identifiers and timestamps, visitor/session identifiers, page/referrer fields, custom properties and UTM attribution. It does not expose internal ingestion timestamps, client IP addresses or raw user-agent strings.

The endpoint is read-only and accepts the same project read key or read-only shared-dashboard token as other analytics reports. Results are ordered newest first, with event ID as a deterministic tie-breaker. Use `export_limit` (1–1000, default 500) and `export_offset` (0–100000, default 0) to page through results. The standard date-range limit of 365 days applies.

```http
GET /api/v1/analytics/raw-events?from=2026-12-01&to=2026-12-27&export_limit=500&export_offset=0
Authorization: Bearer ast_live_...
```

## Counting and errors

Unique visitor and session metrics use ClickHouse's `uniqCombined64`
aggregator and are approximate. Query results are scoped to the project
associated with the API key.

Invalid date ranges or limits return HTTP 400. Missing, invalid or revoked
project keys return HTTP 401. ClickHouse query failures return HTTP 500 and
are logged by the API without exposing database details to the client.

The dashboard accepts a read-scoped project API key through its `analyticsKey` prop.
Never use or expose `ASTER_ADMIN_TOKEN` in a browser.

## Period comparison in the dashboard

The dashboard compares each summary metric with either the immediately preceding period
of equal length or the same calendar dates one year earlier. Select **Previous period** or
**Previous year** in the comparison control; the choice also applies to conversion funnel
comparisons. Both ranges use inclusive UTC dates. Year-over-year comparisons clamp dates
that do not exist in the prior year (for example, February 29 becomes February 28).
Percentage changes are displayed alongside the current totals; when the comparison period
has no events, the dashboard displays “New” instead of dividing by zero.


The dashboard also provides **Export events**, which downloads the complete raw event rows matching the selected date range and active filters. It fetches in 1,000-row pages and is capped at 101,000 records per export; narrow the date range or filters to export larger datasets in multiple files.

The dashboard initially displays the first 10 rows for each top list. Its **Load more**
control requests the next 10 rows using the current date range and the number of rows
already displayed as the offset. Pagination stops when an endpoint returns fewer than
10 rows or the API offset limit is reached.


## UTM campaigns

`GET /api/v1/analytics/campaigns` returns rows grouped by the five standard UTM dimensions (`source`, `medium`, `campaign`, `content`, `term`) for the selected date range. Each row includes pageviews, approximate unique pageview visitors, unique sessions (`visits`) and total events. Visits count distinct non-empty session IDs on pageviews. Rows without any UTM value are excluded; the endpoint returns the top 50 groups by pageviews.


## Entry and exit pages

`GET /api/v1/analytics/entry-pages` and `GET /api/v1/analytics/exit-pages` group sessions by the first and last pageview path respectively. Each result includes the number of sessions (`visits`) and approximate unique visitors. Only sessions with a non-empty `session_id` and at least one pageview are included. Results are ordered by visits and limited to the top 50 paths.


## Visitor dimensions

`GET /api/v1/analytics/devices`, `/api/v1/analytics/browsers` and `/api/v1/analytics/operating-systems` return the top 50 pageview breakdowns by device category, browser family and operating-system family. Each row includes pageviews, approximate unique visitors and distinct visits (non-empty session IDs). The same visit metric is returned by acquisition channels and geographic breakdowns (countries, regions and cities). The backend derives device, browser and operating-system dimensions from the request `User-Agent` header and stores the family/version fields without retaining the raw header. Known crawler user agents are marked as bots and excluded from analytics reports.


## Real-time analytics

`GET /api/v1/analytics/realtime` returns activity from the preceding five minutes: approximate active visitors, pageviews, the most-viewed paths and top referrer sources. The endpoint uses server time, excludes known crawlers and refreshes independently of the selected historical date range. Its top pages and top sources include pageviews, approximate unique visitors and distinct visits. The dashboard polls it every 10 seconds.

## Report filters

Historical analytics endpoints accept optional exact-match filters: `device`, `browser`, `os`, `source`, `campaign`, `pathname`, `country` and `region`. Filters are combined with AND semantics and are applied consistently to summary, time series, top lists, campaigns, goals, session pages and visitor dimension reports. Each value is limited to 256 UTF-8 bytes. The dashboard exposes these filters and carries them into previous-period comparisons and paginated requests. The real-time endpoint remains an independent unfiltered five-minute view.

## Custom properties

`GET /api/v1/analytics/properties` lists the most-used custom event property keys. `GET /api/v1/analytics/property-values?property=plan` groups events by the raw JSON value of the selected property. Both endpoints accept the normal date range and report filters and return event counts with approximate unique visitors. The dashboard lets the user choose a property key and inspect its top values.

Revenue goals report matching event counts, approximate unique visitors and summed numeric revenue grouped by the configured currency property. Revenue totals with different currency codes are kept separate and are never combined.


## Countries

`GET /api/v1/analytics/countries` returns the top 50 countries by pageviews,
with approximate unique visitors. The response uses ISO 3166-1 alpha-2 country
codes in `value`. It accepts the standard date range and report filters.
Rows without a resolved country are omitted. Country data is populated only
when `ASTER_GEOIP_DATABASE` points to a readable MaxMind City database during
ingestion; historical events are not backfilled.


## Geographic reports

`GET /api/v1/analytics/regions` and `GET /api/v1/analytics/cities` return
pageview and approximate visitor counts grouped by region and city. Both endpoints
accept the standard date range and report filters, plus optional `country` and
`region` exact-match filters. Country values use ISO 3166-1 alpha-2 codes.
The dashboard displays global top regions and cities; API clients can narrow
these reports to a country or region.


## Time on page

`GET /api/v1/analytics/time-on-page` returns the time visitors spent on each
page, grouped by pathname. Each row includes total visible seconds, average
visible seconds per recorded page visit, approximate unique visitors and
distinct sessions. The browser SDK records visible time when a visitor leaves
a page, switches tabs, or navigates within a single-page application. Time
spent while the page is hidden is excluded. Values are available only for
events collected after this SDK feature is deployed.

The endpoint accepts the standard date range and report filters and returns
up to 50 paths ordered by total visible time:

```json
[
  {
    "value": "/pricing",
    "total_seconds": 18420,
    "average_seconds": 36.8,
    "visitors": 420,
    "visits": 500
  }
]
```

## Scroll depth

`GET /api/v1/analytics/scroll-depth` reports the number of visitors and
captured events reaching each scroll-depth threshold. The JavaScript SDK
automatically records 25%, 50%, 75% and 100% milestones when automatic capture
is enabled. The endpoint accepts the standard date range and report filters.
Only events collected after scroll-depth capture was enabled are included.


## Conversion funnels

`GET /api/v1/analytics/funnel?steps=pageview,signup,purchase&mode=sequential`
reports a funnel for two to eight steps. Each step can be an event name such as
`signup` or a configured goal reference in the form `goal:<uuid>`. Goal steps
use their event/pageview definition and any custom-property filters; revenue
goal steps also require the configured revenue property. The optional `mode` parameter
accepts:

- `sequential` (default): every step is required in order; other events may
  occur between steps.
- `flexible`: only the first and last steps are required. Intermediate steps
  remain visible as sequential progress counts but may be skipped before the
  final conversion.
- `strict`: every step must be the next event in the session, with no other
  event in between.

All modes require steps to occur in the same session, on the same UTC calendar
day and within 24 hours of the first step. Results include each step's session
count and conversion rate relative to the first step. Standard date and report
filters, including country and region, apply. The dashboard lets users select
the funnel type and define two to eight comma-separated event names or goal references.


## Dashboard CSV export

The dashboard's **Export CSV** action exports the currently loaded report data,
including the selected date range and active filters. It includes summary,
timeseries, pages, referrers, events, outbound links, file downloads, form
submissions, 404 pages, contact links, content performance, scroll depth,
campaigns, channels, site search, query parameters, goals, entry/exit pages,
devices, browsers, operating systems, countries, regions, cities, time on page
and custom properties. Paginated tables include only the rows currently loaded in the
dashboard.


## User journeys

`GET /api/v1/analytics/journeys?pathname=/pricing&direction=forward` shows
the page paths viewed immediately before or after a selected page in the same
session. Set `direction=backward` to explore preceding pages; the default is
`forward`. The optional `depth` parameter accepts 1–3 pages and defaults to 1.
Results include visits and approximate unique visitors, and accept the standard
date, device, browser, source, campaign, country and region filters.


## Site search

`GET /api/v1/analytics/site-search` returns the most common captured search
terms, with search counts and approximate unique visitors. The browser SDK
captures this report only when the integrator explicitly configures
`searchParams` (for example, `searchParams: ["q"]`). Terms are not collected
by default because search queries can contain personal data. The endpoint
accepts the standard date range and report filters.


## AI assistant referrals

`GET /api/v1/analytics/ai-traffic` reports pageviews and approximate unique
visitors referred by recognized AI assistant domains, including ChatGPT,
Claude, Perplexity, Gemini, Copilot, Poe, and others. Subdomains are matched
against the configured domain suffixes. The endpoint accepts the standard
date range and report filters. This report relies on browser referrer data;
direct visits and referrers hidden by browsers or privacy tools are not
attributed.


## Shared dashboard links

A read-scoped project API key can create a share link with
`POST /api/v1/analytics/share-links`. The default lifetime is 30 days; set
`expires_in_days` from 1 to 365. The raw `ast_share_...` token is returned
only once. It is stored as a SHA-256 hash, can be listed and revoked through
the same endpoint family, and grants read-only access to that project until
expiry or revocation.

The optional `name` field labels a link in the management list (1–80
bytes; defaults to `Shared dashboard`). The dashboard lets users choose a
name and an expiration from 1, 7, 30, 90, 180 or 365 days before creating a
link. The token is carried in the `share` query parameter and is used only
for analytics reads; it cannot ingest events or create further share links.
Treat the URL as a bearer secret.


## Analytics annotations

`GET /api/v1/analytics/annotations` lists project annotations within the
selected date range. Create one with
`POST /api/v1/analytics/annotations` and a JSON body containing an ISO date
and a label (1–160 bytes). Delete an annotation with
`DELETE /api/v1/analytics/annotations/{annotation_id}`. Annotations are
project-scoped, stored in PostgreSQL and shown as markers on the daily
pageviews chart.


## Saved segments

`GET /api/v1/analytics/segments` lists project-scoped saved filter sets.
Create one with `POST /api/v1/analytics/segments`, update it with
`PUT /api/v1/analytics/segments/{segment_id}`, and delete it with
`DELETE /api/v1/analytics/segments/{segment_id}`. Each segment stores the
dashboard's device, browser, operating system, source, campaign, page, country
and region filters. Mutations require a read-scoped project API key.


## Additional automatically captured events

The browser SDK can emit the following custom events, which are available through
the top-events, goal-conversion and custom-property reports:

- `Email Link: Click` and `Phone Link: Click` for `mailto:` and `tel:` links.
  The link target is excluded by default; it is included only when the SDK's
  `captureContactLinkTargets` option is enabled.
- `Content: Impression` and `Content: Click` for selected blocks marked with
  `data-content-name`. The `content` property contains the configured block
  name. Impressions fire once per pageview after at least 50% visibility.
- `Pretty URL: Click` for links marked with `data-aster-pretty-url`.
- `404` when the not-found page calls the SDK's `notFound()` helper.

These events use the standard event ingestion pipeline and require no ClickHouse
schema migration. Configure matching project goals if you want them to appear
as named conversion goals. Avoid putting personal data in content names or
contact-link targets.


## CSS class event tracking

The browser SDK supports Plausible-compatible class names on clickable elements.
For example, `plausible-event-name=Sign+Up plausible-event-plan=pro` emits
the `Sign Up` event with a `plan=pro` property. A plus sign represents a
space. CMSs that replace equals signs with hyphens can use the double-dash
form, such as `plausible-event-name--Sign+Up`. Up to 30 custom properties
are captured per event. Matching goals can be configured through the control
plane; event and property reports are available from the analytics API.


## Acquisition channels

`GET /api/v1/analytics/channels` groups pageviews and approximate unique
visitors into acquisition channels using UTM medium and referrer host. The
classification includes Paid Search, Paid Social, Organic Search, Organic
Social, Email, Display, Affiliate, AI Assistants, Other Campaigns, Referral
and Direct / None. Explicit UTM mediums take precedence over referrer-based
classification. The endpoint accepts the standard date range and report
filters, including device, browser, source, campaign, pathname, country and
region. Channel rows are included in the dashboard and CSV export.


## Saved funnels

`GET /api/v1/analytics/funnels` lists project-scoped saved funnel definitions.
Create one with `POST /api/v1/analytics/funnels`, update it with
`PUT /api/v1/analytics/funnels/{funnel_id}`, and delete it with
`DELETE /api/v1/analytics/funnels/{funnel_id}`. Mutations require a
read-scoped project API key. A definition contains a name, two to eight event
names or `goal:<uuid>` references, and a mode (`sequential`, `flexible`
or `strict`). Goal references must belong to the same project.

Example request:

```json
{
  "name": "Checkout conversion",
  "steps": ["pageview", "goal:00000000-0000-0000-0000-000000000001"],
  "mode": "strict"
}
```

The dashboard can load, save, update and delete funnel definitions. Shared
read-only dashboards cannot mutate saved funnels.


## New and returning visitors

`GET /api/v1/analytics/new-returning-visitors` classifies visitors with a pageview in the selected period as new or returning. A visitor is returning when their earliest retained pageview for the project predates the selected range; otherwise they are new. The report returns visitor counts and each group's share of the period's visitors, and accepts the standard date range and dashboard filters. Classification uses all retained project history rather than only the selected date range, so data retention limits can affect the distinction.

## URL query parameters

`GET /api/v1/analytics/query-params` reports pageview query parameter
key/value pairs captured by the JavaScript SDK. The SDK records only explicitly
allowlisted names configured through `queryParams`; up to 10 names are
accepted, values are capped at 256 bytes, and common authentication or personal
data parameter names (tokens, passwords, email, phone and session identifiers)
are rejected. The endpoint accepts the standard date and dashboard filters,
including pathname, device, campaign, country and region. Results are included
in the dashboard and CSV export.


## Project timezone

`GET /api/v1/analytics/settings` returns the project's IANA timezone. Every
analytics date range, daily bucket and same-day funnel boundary uses this
timezone rather than UTC. The dashboard loads this setting automatically.

Set or change the timezone through the admin control plane with
`PUT /api/v1/admin/projects/{project_id}/timezone`:

```json
{ "timezone": "Europe/Paris" }
```

Project creation accepts the same optional `timezone` field and defaults to
`UTC`. Values must be valid IANA timezone names (for example
`America/Los_Angeles`, `Europe/Paris` or `Asia/Tokyo`).


## Goal management

The dashboard can manage project goals through these project-scoped endpoints:

- `GET /api/v1/analytics/goal-definitions` lists configured goals.
- `POST /api/v1/analytics/goal-definitions` creates a goal.
- `PUT /api/v1/analytics/goal-definitions/{goal_id}` updates a goal.
- `DELETE /api/v1/analytics/goal-definitions/{goal_id}` deletes a goal.

Mutations require a project read API key and are restricted to the authenticated
project. Requests use the same event, pageview, revenue and custom-property
validation as the admin control-plane endpoint. The dashboard exposes the
goal editor, including custom-property filters, and refreshes goal reports after
changes. Shared read-only dashboards cannot manage goals.


## Funnel period comparison

`GET /api/v1/analytics/funnel/compare` evaluates one funnel against two
independently selected date ranges. It accepts the same funnel and dashboard
filters as `GET /api/v1/analytics/funnel`, plus `compare_from` and
`compare_to` (ISO dates). Both ranges are required and inclusive in the
project timezone. The response contains `current` and `comparison` arrays;
each array uses the existing per-step session counts and conversion rates.
This endpoint is read-only and uses the same project-key or shared-dashboard
authentication as the regular funnel report.

Example:

```http
GET /api/v1/analytics/funnel/compare?from=2026-12-01&to=2026-12-14&compare_from=2026-11-17&compare_to=2026-11-30&steps=pageview,signup&mode=sequential
```


## Outbound links and file downloads

- `GET /api/v1/analytics/outbound-links` lists external link targets captured by the browser SDK's automatic `Outbound Link: Click` events.
- `GET /api/v1/analytics/file-downloads` lists file URLs captured by the SDK's automatic `File Download` events.

Both endpoints accept the standard analytics date range, dimensions and pagination parameters, and return `value`, `events` and unique `visitors`. Link and download targets are taken from the SDK's sanitized URL property (origin and pathname only); query strings and fragments are not exposed.


## Form submissions

`GET /api/v1/analytics/form-submissions` groups automatic browser SDK `Form: Submission` events by form name, form ID, or form action (in that order). It accepts the standard analytics date range, dimensions and pagination parameters, and returns `value`, `events` and approximate unique `visitors`. The SDK records form metadata only; it does not collect submitted field values.

## Email and phone link clicks

`GET /api/v1/analytics/contact-links` groups automatic `Email Link: Click` and `Phone Link: Click` events by link type and target. It returns `value`, `events` and approximate unique `visitors`, and accepts the standard analytics date range and report filters. The SDK excludes targets by default; when `captureContactLinkTargets` is enabled, the target may contain an email address or phone number and is therefore sensitive. Rows without a collected target are grouped under `(target not collected)`.

## 404 pages

`GET /api/v1/analytics/not-found-pages` groups explicit browser SDK `404` events by pathname and returns the event count and approximate unique visitors. The not-found page must call the SDK's `notFound()` helper; Aster does not infer HTTP status codes from ordinary pageviews. The endpoint accepts the standard analytics date range and report filters.

## Content performance

`GET /api/v1/analytics/content-performance` combines the browser SDK's automatic `Content: Impression` and `Content: Click` events. It groups by the `data-content-name` attribute and returns `content`, `impressions`, `clicks`, approximate unique `visitors`, and `ctr` (clicks divided by impressions, as a percentage). It accepts the standard analytics date range, dimensions and pagination parameters. Only the explicitly assigned content name is collected; the SDK does not read or transmit the content block's text.


## Timeseries granularity

`GET /api/v1/analytics/timeseries` accepts `granularity=day` (the default) or `granularity=hour`. Hourly mode returns every actual hour in the selected date range, including zero-value buckets. Hour timestamps are ISO 8601 strings with an explicit UTC offset, so repeated hours during the autumn clock change remain distinct and nonexistent spring-forward hours are omitted. Hourly ranges are limited to 31 calendar days; longer ranges return HTTP 400. The dashboard exposes this choice alongside the pageview chart.


## Google Search Console

`GET /api/v1/analytics/search-console` queries the Search Console property
assigned to the authenticated project. It requires a read-scoped project API
key (or a valid read-only share link) and a configured Google OAuth refresh
token on the Aster deployment.

Parameters:

- `from`, `to`: inclusive ISO dates. Defaults to the preceding 28 complete
  days (ending three days ago), and the range cannot exceed 16 months.
- `dimension`: `query` (default), `page`, `country`, `device`, `date`,
  or `searchAppearance`.
- `limit`: 1–25,000 rows (default 100).
- `start_row`: zero-based pagination offset (default 0).

The response contains the property URL, selected date range and dimension,
and Google Search Console rows with keys, clicks, impressions, CTR and average
position. Search Console returns top rows rather than a complete event-level
dataset; totals can therefore differ from other Aster reports. Data is queried
live and follows Google's freshness and quota limits.


## City filtering

Analytics reports accept an optional `city` filter containing the exact city name stored by GeoIP enrichment. It can be combined with country and region filters and is preserved in saved segments. The dashboard exposes the filter alongside the other geographic dimensions.


## CSV exports

Every authenticated analytics `GET /api/v1/analytics/*` report also supports
`format=csv`. For example:

```http
GET /api/v1/analytics/top-pages?from=2026-12-01&to=2026-12-28&format=csv
Authorization: Bearer <project-read-key>
```

The export is generated from the same handler response as JSON, so the selected
date range, report filters, pagination, project scope and share-link permissions
are unchanged. Successful exports return `text/csv; charset=utf-8` with an
`aster-analytics.csv` attachment filename. Object-valued fields are retained
as compact JSON cells; missing columns in heterogeneous row arrays are empty.
