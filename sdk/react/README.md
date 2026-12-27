# @aster-analytics/react

React bindings for the dependency-free Aster browser SDK.

## Install from the Aster repository

Until the packages are published to npm, install both packages from a checkout
of the Aster repository:

```sh
npm install ./sdk/javascript ./sdk/react
```

## Usage

Create the browser client outside the React component tree, provide it once,
then use the hooks in child components:

```jsx
import { AsterClient } from "@aster-analytics/browser";
import { AsterProvider, usePageview, useTrack } from "@aster-analytics/react";

const analytics = new AsterClient({
  apiKey: "ast_live_...",
  endpoint: "https://analytics.example.com/api/v1/events",
});

function PricingPage() {
  usePageview("/pricing");
  const track = useTrack();

  return (
    <button onClick={() => track("checkout_started", { plan: "pro" })}>
      Start checkout
    </button>
  );
}

export function App() {
  return (
    <AsterProvider client={analytics}>
      <PricingPage />
    </AsterProvider>
  );
}
```

Call `usePageview(route)` after route changes. The hook depends only on the
route value, so ordinary component rerenders do not create extra pageviews.

The application owns the client lifecycle. Call `await analytics.destroy()`
when the application shuts down or the client is no longer needed.

## Privacy

The React package does not add storage or tracking behavior of its own. It uses
the browser SDK's in-memory identifiers, batching and privacy defaults. Never
pass the administrator token to a browser client.
