# Aster connector for Looker Studio

This directory contains a Google Apps Script Community Connector for Looker
Studio (formerly Data Studio). It reads from Aster's public analytics API and
supports:

- Overview metrics
- Daily time series
- Top pages and referrers
- UTM campaigns
- Countries and device types
- Goal conversions and revenue by currency

## Deploy the connector

1. Create a standalone project at [Google Apps Script](https://script.google.com/).
2. Copy `Code.js` into the project's script editor.
3. Enable **Show "appsscript.json" manifest file** in Project Settings and
   replace its contents with this directory's `appsscript.json`.
4. Save the project and deploy it as a Looker Studio Community Connector. For
   private deployments, share the connector with the Google accounts that need
   to use it.
5. In Looker Studio, add the Aster Analytics connector.
6. Enter your Aster API base URL (for example,
   `https://analytics.example.com`), choose a report and set the timezone.
7. When prompted for the API key, enter a project **read-scoped** Aster API key.

The connector uses Looker Studio's `KEY` authentication type. The key is stored
in Apps Script User Properties, separately for each connector user; it is not
a `getConfig()` field and is never placed in the report definition. Use a
read-scoped project key, never an ingest-only key or administrator token.

## Data and date ranges

Looker Studio's date range is sent to Aster as inclusive `from` and `to`
dates. The connector also passes the configured IANA timezone. Aster remains
responsible for project authorization and analytics filtering.

Top pages and referrers request up to 50 rows per refresh. The connector
converts Aster percentage values (0–100) to Looker Studio percentage fractions
(0–1). Goal revenue is returned as one row per goal and currency; when a goal
has no revenue, it still appears with an empty currency and zero amount.

The connector only calls fixed Aster analytics endpoints over HTTPS. It does
not accept arbitrary API paths or follow HTTP redirects with the bearer key.

## Local tests

Run the connector's tests with Node.js 24 or later:

```sh
node --check integrations/looker-studio/Code.js
node --test integrations/looker-studio/connector.test.cjs
```

These tests mock the Apps Script Data Studio, Properties and URL Fetch services;
they do not require a Google account or live Aster server.
