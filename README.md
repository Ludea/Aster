# Aster

Aster is a privacy-focused analytics platform for web and native applications. It combines a Rust backend, a React dashboard and SDKs for application integrations, without mandatory cookies or cross-site tracking.

## Current status

The initial backend foundation is in place:

- Rust workspace for API, configuration, core domain and storage.
- Axum HTTP API with health endpoints and authenticated batch event ingestion.
- PostgreSQL API-key authentication and ClickHouse JSONEachRow event writes.
- React + TypeScript dashboard scaffold.
- PostgreSQL schema for organizations, projects, API keys and goals.
- ClickHouse event table with a 25-month retention policy.
- Docker Compose, multi-stage API container build and GitHub Actions CI.

The dashboard analytics views, project-management API, SDKs, enrichment and aggregation pipeline are still planned.

## Architecture

```text
dashboard/             React + TypeScript application
crates/aster-api/      HTTP API and event ingestion
crates/aster-config/   Environment-based configuration
crates/aster-core/     Shared domain types
crates/aster-storage/  PostgreSQL and ClickHouse adapters
migrations/            PostgreSQL schema
clickhouse/init/       ClickHouse event schema
```

PostgreSQL owns control-plane data (organizations, projects, credentials and goals). ClickHouse owns event data and analytical queries.

## Run locally

Requirements: stable Rust, Node.js 24+, npm and Docker Compose.

Start the complete stack (PostgreSQL, ClickHouse and the API):

```sh
cp .env.example .env
docker compose up -d --build
```

Start the dashboard in another terminal:

```sh
cd dashboard
npm install
npm run dev
```

To run the API directly with Cargo instead of its container, start only the databases:

```sh
docker compose up -d postgres clickhouse
cargo run -p aster-api
```

API health: http://localhost:8080/health  
Dashboard: http://localhost:5173

The database initialization scripts run only when their Docker volumes are first created. If you change an initial schema during local development, recreate the volumes with care before restarting the stack.

## Event ingestion

The batch endpoint is `POST /api/v1/events`. It requires a project API key in the `Authorization: Bearer` header. See [the ingestion guide](docs/ingestion.md) for payload limits and local key setup.

## Configuration

See `.env.example`. Settings use the `ASTER_` prefix. The default API bind address is `0.0.0.0:8080`.

## License

AGPL-3.0-only.
