# JavaScript browser SDK

The browser SDK package source lives in `sdk/javascript`; it is not yet published to npm.
It sends batches to `POST /api/v1/events` using a project ingestion key.

## Provision a project

Use the trusted server-side control-plane API to create an organization, project
and ingest-scoped project API key. Follow [the control-plane guide](control-plane.md). Never
expose `ASTER_ADMIN_TOKEN` to a browser.

Configure the API's `ASTER_CORS_ORIGINS` with the exact origin serving the
browser application when the API is cross-origin.

## Install and initialize

Until the package is published to npm, install it from a checkout of the Aster
repository:

```sh
npm install ./sdk/javascript
```

After publication, install it with `npm install @aster-analytics/browser`.

```js
import { AsterClient } from "@aster-analytics/browser";

const analytics = new AsterClient({
  apiKey: "ast_live_...",
  endpoint: "https://analytics.example.com/api/v1/events",
});

analytics.pageview();
analytics.track("signup", { plan: "pro" });
```

For a same-origin API, `endpoint` can be omitted. For a single-page application,
call `pageview()` after each successful route change.

## Batching and lifecycle

- The default batch threshold is 10 events.
- The default periodic flush interval is 5 seconds.
- A batch contains at most 100 events and 240 KiB, staying below the API's 256 KiB body limit.
- The SDK flushes when the page becomes hidden or receives `pagehide`.
- Call `await analytics.flush()` to explicitly send queued events.
- Call `await analytics.destroy()` to stop timers and listeners and flush the
  remaining queue.

Failed batches are returned to the front of the in-memory queue. The SDK does
not persist queued events across reloads.

## Privacy defaults

React applications can use the [`@aster-analytics/react` adapter](react-sdk.md), which exposes the client through context and provides pageview and event hooks.

The SDK does not write cookies or browser storage. Its default `distinctId`
and `sessionId` are generated in memory and change when the SDK instance is
recreated. An application may pass its own pseudonymous identifiers, but should
do so only with an appropriate privacy and consent basis.

The SDK collects page hostname, path, title, referrer hostname and screen width.
It does not collect IP addresses, use fingerprinting, or read browser storage.

## Automatic event capture

For CSS-only custom event tracking, add classes such as `plausible-event-name=Sign+Up plausible-event-plan=pro` to a clickable element. A click emits the `Sign Up` event with `{ plan: "pro" }`; `+` is converted to a space. CMSs that replace `=` with `-` can use `plausible-event-name--Sign+Up` and `plausible-event-plan--pro`. Up to 30 properties are accepted per click.

The SDK automatically tracks visible time on each page, outbound HTTP(S) links, file downloads, form submissions and scroll depth (25%, 50%, 75% and 100%) after a pageview. Time on page is recorded when the page becomes hidden, when an SPA route changes, or when the client is destroyed; hidden time is excluded. It also tracks `mailto:` and `tel:` clicks as `Email Link: Click` and `Phone Link: Click`; contact targets are omitted by default to avoid collecting addresses or phone numbers. Set `captureContactLinkTargets: true` only if you have a clear privacy basis and need the raw target in reports.

Site search is opt-in: pass `searchParams: ["q"]` (or your site's search parameter names) to capture the matching query value as a `Site Search` event. Search terms are not captured by default because they may contain personal data. It records only form metadata, never input values, and strips query strings/fragments from captured HTTP(S) URLs.

For content measurement, add `data-content-name` to the small set of banners or blocks you want to measure. The SDK sends one `Content: Impression` event when at least 50% of a block is visible, and `Content: Click` when someone clicks inside it. Impressions are observed once per block per pageview; the block name is sent as the `content` property. Do not put personal data in this attribute.

Mark cloaked affiliate links with `data-aster-pretty-url` to record `Pretty URL: Click` without exposing query strings. On a not-found page template, call `analytics.notFound()` after initializing the client to record the `404` event. The API treats these as ordinary custom events, so configure matching goals if you want conversion reporting.

Use `autoCapture: false` to disable automatic listeners or add `data-aster-ignore` to an individual link/form. Pageviews remain explicit and should be sent on initial load and SPA route changes.

## URL query parameter capture

The SDK can also capture selected URL query parameters on pageviews. Configure
an explicit `queryParams` allowlist (up to 10 names); only listed parameters
are recorded under the pageview's `url_query` property, and values longer than
256 bytes are ignored. Authentication, token, password, email, phone and
session parameter names are rejected. This is separate from `searchParams`,
which emits a `Site Search` event.

