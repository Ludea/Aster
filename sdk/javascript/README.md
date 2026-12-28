# @aster-analytics/browser

A small, dependency-free browser SDK for Aster event ingestion.

## Install

```sh
npm install ./sdk/javascript
```

After the package is published to npm, the same dependency can be installed with
`npm install @aster-analytics/browser`.

## Usage

```js
import { AsterClient } from "@aster-analytics/browser";

const analytics = new AsterClient({
  apiKey: "ast_live_...",
  endpoint: "https://analytics.example.com/api/v1/events",
  flushAt: 10,
  flushInterval: 5_000,
  onError(error) {
    console.error("Aster event delivery failed", error);
  },
});

analytics.pageview();
analytics.track("signup", { plan: "pro" });

// For SPA route changes, call pageview() after navigation.
analytics.pageview({ route: "/dashboard" });

// Flush before a controlled shutdown if required.
await analytics.destroy();
```

If the API is served from the same origin, omit `endpoint` and the SDK uses
`/api/v1/events`.

## Privacy behavior

- No cookies, localStorage or IndexedDB are used.
- By default, visitor and session IDs are random and live only in memory for the
  lifetime of this SDK instance.
- Supply `distinctId` or `sessionId` only when your application has a justified,
  transparent reason to use stable pseudonymous identifiers.
- The SDK sends page hostname, path, title, referrer hostname and screen width.
  It does not collect IP addresses or fingerprint the browser.
- Events are batched in groups of up to 100 events and 240 KiB and sent with the project ingestion
  key in the Authorization header.

Project ingestion keys are intended for event submission only. Never put the
administrator token (`ASTER_ADMIN_TOKEN`) in browser code.


The browser SDK automatically reads `utm_source`, `utm_medium`, `utm_campaign`, `utm_content` and `utm_term` from the current page URL and attaches them to collected events. Custom `contextProvider` implementations can provide the same fields. The SDK does not persist visitor identifiers in cookies or local storage.


## Campaign attribution

The browser client automatically captures the standard `utm_source`, `utm_medium`, `utm_campaign`, `utm_content` and `utm_term` URL parameters. It retains observed values in memory for the lifetime of the client so subsequent SPA pageviews and custom events remain attributed to the landing campaign. You can provide these fields from a custom `contextProvider` in non-browser environments.


The SDK starts a new session after 30 minutes without tracked activity. Session IDs and campaign attribution remain in memory only; a new session clears the prior session's campaign context.

## Automatic event capture

For CSS-only custom event tracking, add classes such as `plausible-event-name=Sign+Up plausible-event-plan=pro` to a clickable element. A click emits the `Sign Up` event with `{ plan: "pro" }`; `+` is converted to a space. CMSs that replace `=` with `-` can use `plausible-event-name--Sign+Up` and `plausible-event-plan--pro`. Up to 30 properties are accepted per click.

Automatic capture is enabled by default and can be disabled with `autoCapture: false`.

- External HTTP(S) links emit `Outbound Link: Click`.
- Links with a `download` attribute or a recognized file extension emit `File Download`.
- Form submissions emit `Form: Submission` with form ID, name, method and action URL only. Field values are never read.
- After `pageview()`, scroll depth emits `Scroll Depth` once at 25%, 50%, 75% and 100% for that pageview.
- `mailto:` and `tel:` links emit `Email Link: Click` and `Phone Link: Click`. Link targets are excluded by default; `captureContactLinkTargets: true` opts into sending them.
- Elements marked with `data-content-name` emit `Content: Impression` when at least 50% visible and `Content: Click` when clicked. Each block emits at most one impression per pageview.
- Links marked with `data-aster-pretty-url` emit `Pretty URL: Click`.
- Call `analytics.notFound()` from a not-found page template to emit the `404` event.

Query strings and fragments are stripped from captured HTTP(S) URLs to avoid collecting tokens or personal data. Content names are sent as the `content` property; do not put personal data in `data-content-name`. Add `data-aster-ignore` to a link or form to exclude it from automatic capture. Pageviews remain explicit: call `pageview()` on initial load and after SPA navigation.


## URL query parameter capture

The SDK can also capture selected URL query parameters on pageviews. Configure
an explicit `queryParams` allowlist (up to 10 names); only listed parameters
are recorded under the pageview's `url_query` property, and values longer than
256 bytes are ignored. Authentication, token, password, email, phone and
session parameter names are rejected. This is separate from `searchParams`,
which emits a `Site Search` event.

