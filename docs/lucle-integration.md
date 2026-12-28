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

The remote accepts optional `apiBaseUrl` and `analyticsKey` props for a single site. For a multi-site host, pass a `sites` array; each entry has a stable `id`, display `name`, a read-scoped `analyticsKey`, and an optional per-site `apiBaseUrl`. The dashboard displays a site selector and reloads all reports using the selected site's credentials. The host must obtain these read-only credentials through its own authenticated server-side flow. Never expose `ASTER_ADMIN_TOKEN` in the browser or use one site's key for another site.

Example:

```tsx
<AsterDashboard
  sites={[
    {
      id: "marketing",
      name: "Marketing website",
      apiBaseUrl: "https://analytics.example.com",
      analyticsKey: marketingReadKey,
    },
    {
      id: "docs",
      name: "Documentation",
      apiBaseUrl: "https://analytics.example.com",
      analyticsKey: docsReadKey,
    },
  ]}
/>
```

When `sites` is omitted, the original single-site props and build-time environment variables continue to work. Share links remain project-scoped: the dashboard includes the selected site's stable ID in the URL so the host can resolve that site's API origin, and the selector is hidden in shared view. Copy `dashboard/.env.example` to `dashboard/.env.local` to configure the standalone remote.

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
  type DashboardSite = {
    id: string;
    name: string;
    apiBaseUrl?: string;
    analyticsKey: string;
  };
  const Dashboard: ComponentType<{
    apiBaseUrl?: string;
    analyticsKey?: string;
    sites?: DashboardSite[];
  }>;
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
      <AsterDashboard
        apiBaseUrl={import.meta.env.VITE_ASTER_API_BASE_URL}
        analyticsKey={import.meta.env.VITE_ASTER_ANALYTICS_READ_KEY}
      />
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

Set Lucle's `VITE_ASTER_API_BASE_URL` to the public Aster API origin, or leave it empty and route `/health` and `/api` through the same-origin reverse proxy. For direct cross-origin API calls, configure Aster's `ASTER_CORS_ORIGINS` with Lucle's exact origin (for example `https://lucle.example.com`). The API accepts only the configured origins and the `Authorization` and `Content-Type` headers. The remote uses the supplied `apiBaseUrl` prop first, then its own `VITE_ASTER_API_BASE_URL` build-time setting. Pass a read-scoped project API key through `analyticsKey` or `VITE_ASTER_ANALYTICS_READ_KEY` to load project analytics; do not pass the administrator token.
