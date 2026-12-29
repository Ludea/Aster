# Aster

Aster is a privacy-focused analytics platform for web and native applications. It combines a Rust backend, a React dashboard and SDKs for application integrations, without mandatory cookies or cross-site tracking.

## Current status

- Rust API with authenticated batch event ingestion and UTM campaign attribution.
- Campaign analytics reports with source, medium, campaign, content and term dimensions.
- Acquisition channel and URL query parameter reports, including paid/organic search and social, email, display, affiliate, AI referrals, campaigns, referral and direct traffic.
- AI assistant referral traffic reports.
- Project timeline annotations and saved traffic segments.
- Visitor breakdowns by device, browser and operating system, with crawler filtering.
- Optional MaxMind GeoIP enrichment and country visitor reports, with forwarded IP headers accepted only from configured trusted proxies.
- Real-time visitor and page activity for the preceding five minutes.
- Opt-in site search tracking and search-term reports.
- Automatic contact-link, outbound-link, file-download, form-submission, content impression/click, pretty URL and explicit 404 event tracking.
- Dedicated outbound-link, file-download, form-submission, email-link and phone-link reports with unique visitor counts, plus new-versus-returning visitor cohorts.
- Top-page and referrer reports show each row's share of all filtered pageviews, calculated before pagination and also available in real-time lists.
- Content performance reports combining automatic impressions, clicks and click-through rates.
- Scroll-depth reports for 25%, 50%, 75% and 100% milestones captured by the browser SDK.
- Time-on-page reports with total and average visible duration by pathname.
- Custom event property reports with key and value breakdowns.
- Manage event, pageview and revenue conversion goals with custom-property filters; reuse them in named, saved funnels.
- Page-to-page user journey exploration within sessions.
- Dashboard summary and funnel comparisons against the previous period or the same dates in the previous year.
- Google Search Console integration with OAuth-backed query, page, country and device reports for clicks, impressions, CTR and average position.
- Authenticated historical event imports and paginated raw-event exports for project data portability.
- Configurable traffic spike/drop alerts and weekly/monthly scheduled reports delivered independently through Slack and email.
- Read-only Model Context Protocol server exposing analytics reports to AI assistants through authenticated Streamable HTTP.
- Google Looker Studio Community Connector for overview, time series, pages, referrers, campaigns, countries, devices and goals.
- Per-project internal traffic exclusions for IPv4/IPv6 addresses, CIDR ranges and unwanted hostnames, applied at ingestion.
- PostgreSQL organization, project, credential and domain-verification control plane; ClickHouse event storage.
- WASI Preview 3 backend build targeting `wasm32-wasip3`, using the cooperative-threading sysroot for Tokio.
- React dashboard exposed as a Module Federation remote for Lucle.
- Vite Plus (`vp`) is the dashboard's development, check and production build toolchain.
- Dependabot monitors Cargo, npm, Docker and GitHub Actions dependencies.

The enrichment and aggregation pipeline remain under development.

## Architecture

```text
dashboard/             React + TypeScript Module Federation remote
crates/aster-api/      HTTP API and event ingestion
crates/aster-config/   Environment-based configuration
crates/aster-core/     Shared domain types
crates/aster-storage/  PostgreSQL and ClickHouse adapters
migrations/            PostgreSQL schema
clickhouse/init/       ClickHouse event schema
scripts/               Build tooling
docs/                  Runtime and integration documentation
```

PostgreSQL owns control-plane data (organizations, projects, credentials and goals). ClickHouse owns event data and analytical queries.

## Run locally

Requirements: stable Rust, Node.js 24+, Vite Plus (`vp`) and Docker Compose.

```sh
cp .env.example .env
docker compose up -d postgres clickhouse
cargo run -p aster-api
```

In another terminal:

```sh
cd dashboard
vp install
vp dev
```

API health: http://localhost:8080/health  
Dashboard remote: http://localhost:5174/remoteEntry.js

## WASI Preview 3

Build the backend component with `./scripts/build-wasip3.sh`. See [the WASIp3 build and runtime guide](docs/wasip3.md). CI publishes the resulting component as an `aster-api-wasip3` artifact.

## Lucle integration

The dashboard exposes `aster/Dashboard` for Lucle to load dynamically at `/dashboard/analytics`. The integration instructions and host-side snippets are maintained here; no changes are committed to the Lucle repository. See [the Lucle integration guide](docs/lucle-integration.md).

## Authentication

Human dashboard sign-in uses provider-neutral OpenID Connect with Kanidm as the identity provider; see the [Kanidm OIDC setup](docs/kanidm-oidc.md). Google OAuth credentials, when configured, are used only for the optional Google Search Console reporting integration and are not an authentication or login provider.

## Control plane

The API supports organization and project provisioning, one-time project API keys, key revocation and DNS TXT domain verification. Configure `ASTER_ADMIN_TOKEN` and follow [the control-plane guide](docs/control-plane.md). Keep the administrator token on trusted server-side systems only.

## JavaScript SDK

The dependency-free browser SDK is available in `sdk/javascript`. See [the SDK guide](docs/javascript-sdk.md) for installation, batching and privacy defaults.

## React integration

The React adapter is available in `sdk/react`, with `AsterProvider`, `usePageview`, `useTrack` and `useAster`. See [the React integration guide](docs/react-sdk.md).

## Privacy and traffic filtering

Configure per-project internal IP/CIDR exclusions with the [internal traffic settings API](docs/internal-traffic.md). Excluded event batches are acknowledged but not stored.

## External reporting

A Google Looker Studio Community Connector is available in [`integrations/looker-studio`](integrations/looker-studio/README.md). It uses per-user project read keys and the Aster analytics API.

## AI assistant integration

Aster exposes authenticated read-only analytics tools over MCP. See [the MCP integration guide](docs/mcp.md) for client setup and protocol details.

## Analytics API

The authenticated analytics endpoints provide project summaries, daily pageview/visitor series, top pages, top referrers, content performance and 404-page reports. See [the analytics API guide](docs/analytics-api.md).

## Event ingestion

The batch endpoint is `POST /api/v1/events`. It requires a project API key in the `Authorization: Bearer` header. See [the ingestion guide](docs/ingestion.md) for payload limits and local key setup.

## Configuration

See `.env.example`. Settings use the `ASTER_` prefix. The default API bind address is `0.0.0.0:8080`.

## License

AGPL-3.0-only.
