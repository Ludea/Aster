interface ImportMetaEnv {
  readonly VITE_ASTER_API_BASE_URL?: string;
}

interface ImportMeta {
  readonly env: ImportMetaEnv;
}

declare module "*.css";
