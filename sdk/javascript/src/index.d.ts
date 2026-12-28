export type EventProperties = Record<string, unknown>;

export interface PageContext {
  hostname?: string;
  pathname?: string;
  referrer_source?: string | null;
  page_title?: string | null;
  screen_width?: number | null;
  utm_source?: string | null;
  utm_medium?: string | null;
  utm_campaign?: string | null;
  utm_content?: string | null;
  utm_term?: string | null;
}

export interface AsterOptions {
  /** Project ingestion key. This key is intended for client-side event ingestion. */
  apiKey: string;
  /** Full ingestion URL or a path relative to the current origin. */
  endpoint?: string;
  /** Optional application-provided pseudonymous visitor identifier. */
  distinctId?: string;
  /** Optional application-provided session identifier. */
  sessionId?: string;
  /** Flush when this many events are queued. Defaults to 10. */
  flushAt?: number;
  /** Periodic flush interval in milliseconds. Set to 0 to disable. */
  flushInterval?: number;
  /** Fetch-compatible transport, useful for testing or custom runtimes. */
  fetcher?: typeof fetch;
  /** Supplies page context. Defaults to browser location/document/screen data. */
  contextProvider?: () => PageContext;
  /** Automatically captures outbound links, file downloads, form submissions, scroll depth and configured site searches. Defaults to true. */
  autoCapture?: boolean;
  /** URL query parameter names to capture as Site Search events. Opt-in; search terms may contain personal data. */
  searchParams?: string[];
  /** Explicit allowlist of non-sensitive URL query parameter names to attach to pageviews. Up to 10 names; values are limited to 256 bytes. */
  queryParams?: string[];
  /** Include mail addresses and phone numbers in contact-link event properties. Disabled by default to avoid collecting personal data. */
  captureContactLinkTargets?: boolean;
  /** Receives errors from automatic background flushes. */
  onError?: (error: unknown) => void;
}

export declare class AsterClient {
  constructor(options: AsterOptions);
  readonly distinctId: string;
  readonly sessionId: string;
  track(eventName: string, properties?: EventProperties): string;
  pageview(properties?: EventProperties): string;
  /** Record a visit to a not-found page using the `404` event name. */
  notFound(properties?: EventProperties): string;
  flush(): Promise<void>;
  destroy(options?: { flush?: boolean }): Promise<void>;
}

export declare function createAsterClient(options: AsterOptions): AsterClient;
export default AsterClient;
