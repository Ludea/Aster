# Integrating the Aster dashboard into Lucle

This integration is intentionally documented and maintained in the Aster repository. **It does not modify or commit anything to the Lucle repository.**

Lucle's current web app already uses Vite Plus, React 19.3 and React Router. Aster exposes a Vite Module Federation remote that Lucle can consume as a route.

## Aster remote

Start the Aster API, then run the remote:

```sh
cargo run -p aster-api
cd dashboard
vp install
vp dev
```

The development remote entry is `http://localhost:5174/remoteEntry.js`. The exposed module is `aster/Dashboard`.

For production, run `vp build` in `dashboard` and publish the complete `dashboard/dist` directory. Set `ASTER_DASHBOARD_BASE` to the public base path before building if the remote is served below a path prefix.

## Lucle host configuration

In Lucle's `web` workspace, install `@module-federation/vite` using its existing `vp` package manager. Add the following plugin to Lucle's existing `web/vite.config.ts` plugin list; preserve its other plugins and settings:

```ts
import { federation } from "@module-federation/vite";

federation({
  name: "lucle",
  remotes: {
    aster: {
      type: "module",
      name: "aster",
      entry:
        process.env.ASTER_REMOTE_ENTRY ??
        "http://localhost:5174/remoteEntry.js",
    },
  },
  shared: {
    react: { singleton: true, requiredVersion: "^19.3.0" },
    "react-dom": { singleton: true, requiredVersion: "^19.3.0" },
    "react/jsx-runtime": { singleton: true },
  },
})
```

The explicit `type: "module"` is important: Vite remotes use ESM. The Module Federation Vite plugin defaults object remotes without a type to the legacy `var` format.

Add a type declaration in Lucle, for example `web/src/types/aster.d.ts`:

```ts
declare module "aster/Dashboard" {
  import type { ComponentType } from "react";
  const Dashboard: ComponentType;
  export default Dashboard;
}
```

Add a lazy route to Lucle's existing React Router route tree:

```tsx
import { lazy, Suspense } from "react";

const AsterDashboard = lazy(() => import("aster/Dashboard"));

// Inside the authenticated /dashboard route's children:
{
  path: "analytics",
  element: (
    <Suspense fallback={<div>Loading analytics…</div>}>
      <AsterDashboard />
    </Suspense>
  ),
}
```

The page is then available at `/dashboard/analytics`. Add a navigation item to Lucle's existing sidebar if desired.

## Development

Start the Aster API and dashboard remote, then start Lucle with the remote URL:

```sh
ASTER_REMOTE_ENTRY=http://localhost:5174/remoteEntry.js vp dev
```

Run the command from Lucle's `web` directory. Both applications must share a compatible React version; Aster and Lucle currently target React 19.3.

## Production and API routing

Set `ASTER_REMOTE_ENTRY` to the deployed Aster `remoteEntry.js` URL before building Lucle. The remote must be served with CORS headers that permit Lucle's origin.

The dashboard currently calls the API using same-origin `/health` and `/api` paths. In production, route these paths to the Aster API through the reverse proxy serving Lucle, or introduce a configured API base URL before deploying the remote on a separate origin.
