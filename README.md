# Aster

Aster is a privacy-focused analytics platform for web and native applications. It combines a Rust backend, a React dashboard and SDKs for application integrations, without mandatory cookies or cross-site tracking.

## Current status

The initial workspace and infrastructure foundation are being established:

- Rust workspace for API, configuration, core domain and storage.
- Axum HTTP API with health endpoints.
- React + TypeScript dashboard scaffold.
- PostgreSQL schema for organizations, projects, API keys and goals.
- ClickHouse and PostgreSQL development services.
- Multi-stage API container build and CI workflow.

Storage adapters, event ingestion, SDKs and analytics views are planned next; they are not implemented yet.

## Architecture

```text
dashboard/             React + TypeScript application
crates/aster-api/      HTTP API and application entry point
crates/aster-config/   Environment-based configuration
crates/aster-core/     Shared domain types
crates/aster-storage/  Storage contracts
migrations/            PostgreSQL schema
```

PostgreSQL owns control-plane data (organizations, projects, credentials and goals). ClickHouse is intended for high-volume events and analytical queries.

## Run locally

Requirements: stable Rust, Node.js 24+, npm and Docker Compose.

```sh
cp .env.example .env
docker compose up -d
cargo run -p aster-api
```

In another terminal:

```sh
cd dashboard
npm install
npm run dev
```

API health: http://localhost:8080/health  
Dashboard: http://localhost:5173

## Configuration

See `.env.example`. Settings use the `ASTER_` prefix. The default API bind address is `0.0.0.0:8080`.

## License

AGPL-3.0-only.
