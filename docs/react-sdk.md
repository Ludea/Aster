# React integration

The React package `@aster-analytics/react` provides context and hooks around
the [Aster browser SDK](javascript-sdk.md).

## Install

Until publication to npm, install both packages from the Aster repository:

```sh
npm install ./sdk/javascript ./sdk/react
```

After publication, install `@aster-analytics/browser` and
`@aster-analytics/react` from npm.

## Initialize once

Create the browser client outside the component tree and provide it through
`AsterProvider`:

```jsx
import { AsterClient } from "@aster-analytics/browser";
import { AsterProvider } from "@aster-analytics/react";

const analytics = new AsterClient({
  apiKey: "ast_live_...",
  endpoint: "https://analytics.example.com/api/v1/events",
});

export function Root() {
  return (
    <AsterProvider client={analytics}>
      <App />
    </AsterProvider>
  );
}
```

The application owns the client lifecycle. Call `await analytics.destroy()`
when it is no longer needed.

## Hooks

`usePageview(route)` sends a pageview when the component mounts and when the
route string changes. Pass a path without query parameters:

```jsx
function RouteAnalytics({ pathname }) {
  usePageview(pathname);
  return null;
}
```

`useTrack()` returns a stable callback for custom events:

```jsx
function CheckoutButton() {
  const track = useTrack();
  return (
    <button onClick={() => track("checkout_started", { plan: "pro" })}>
      Checkout
    </button>
  );
}
```

`useAster()` returns the client instance from the nearest provider.

The React adapter adds no cookies, browser storage or automatic user
identification. It inherits the browser SDK's in-memory identifiers and
batching behavior.
