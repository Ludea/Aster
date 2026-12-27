import { federation } from "@module-federation/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite-plus";

export default defineConfig({
  base: process.env.ASTER_DASHBOARD_BASE ?? "/",
  plugins: [
    federation({
      name: "aster",
      filename: "remoteEntry.js",
      manifest: true,
      dts: false,
      exposes: {
        "./Dashboard": "./src/App.tsx",
      },
      shared: {
        react: { singleton: true, requiredVersion: "^19.3.0" },
        "react-dom": { singleton: true, requiredVersion: "^19.3.0" },
        "react/jsx-runtime": { singleton: true },
        "react-dom/client": { singleton: true },
      },
    }),
    react(),
  ],
  lint: {
    options: {
      typeAware: true,
      typeCheck: true,
    },
  },
  server: {
    host: "0.0.0.0",
    port: 5174,
    strictPort: true,
    origin: "http://localhost:5174",
    cors: true,
    proxy: {
      "/health": "http://localhost:8080",
      "/api": "http://localhost:8080",
    },
  },
  preview: {
    host: "0.0.0.0",
    port: 4174,
    strictPort: true,
    cors: true,
  },
  build: {
    target: "chrome89",
  },
});
