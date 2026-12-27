interface ImportMetaEnv {
  readonly VITE_ASTER_API_BASE_URL?: string;
  readonly VITE_ASTER_ANALYTICS_READ_KEY?: string;
}

interface ImportMeta {
  readonly env: ImportMetaEnv;
}

declare module "*.css";
