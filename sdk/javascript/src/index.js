const MAX_BATCH_SIZE = 100;
const SENSITIVE_QUERY_PARAMETER_NAMES = new Set([
  "access_token",
  "api_key",
  "auth",
  "authorization",
  "code",
  "email",
  "password",
  "phone",
  "refresh_token",
  "secret",
  "session",
  "session_id",
  "sid",
  "token",
]);
const MAX_BATCH_BYTES = 240 * 1024;
const MAX_QUEUE_SIZE = 1_000;
const SESSION_TIMEOUT_MS = 30 * 60 * 1_000;
const SCROLL_DEPTH_THRESHOLDS = [25, 50, 75, 100];
const DOWNLOAD_EXTENSION = /\.(?:pdf|zip|csv|tsv|doc|docx|xls|xlsx|ppt|pptx|txt|rtf|mp3|mp4|wav|ogg|mov|avi|epub|ics|dmg|exe|msi|apk|tar|gz|7z|rar)$/i;

function createId() {
  const cryptoApi = globalThis.crypto;
  if (typeof cryptoApi?.randomUUID !== "function") {
    throw new Error("Aster requires crypto.randomUUID(); use a secure context or provide modern browser support.");
  }
  return cryptoApi.randomUUID();
}

function utf8Length(value) {
  return new TextEncoder().encode(value).length;
}

function readPageContext() {
  const location = globalThis.location;
  const document = globalThis.document;
  let referrerSource = null;

  if (document?.referrer) {
    try {
      referrerSource = new URL(document.referrer).hostname || null;
    } catch {
      referrerSource = null;
    }
  }

  const width = globalThis.screen?.width;
  const search = new URLSearchParams(location?.search || "");
  return {
    hostname: location?.hostname || "unknown",
    pathname: location?.pathname || "/",
    referrer_source: referrerSource,
    page_title: document?.title || null,
    screen_width: Number.isInteger(width) && width >= 0 ? Math.min(width, 16_384) : null,
    utm_source: search.get("utm_source"),
    utm_medium: search.get("utm_medium"),
    utm_campaign: search.get("utm_campaign"),
    utm_content: search.get("utm_content"),
    utm_term: search.get("utm_term"),
  };
}

function validateProperties(properties) {
  if (
    properties === null ||
    typeof properties !== "object" ||
    Array.isArray(properties)
  ) {
    throw new TypeError("event properties must be a plain object");
  }
  if (Object.keys(properties).length > 64) {
    throw new RangeError("event properties cannot contain more than 64 fields");
  }
  const serialized = JSON.stringify(properties);
  if (utf8Length(serialized) > 8_192) {
    throw new RangeError("event properties exceed 8192 bytes");
  }
  return JSON.parse(serialized);
}

/**
 * Privacy-first browser client for the Aster event ingestion API.
 *
 * The default visitor and session identifiers are generated in memory and are
 * not persisted in cookies, localStorage or IndexedDB.
 */
export class AsterClient {
  constructor({
    apiKey,
    endpoint = "/api/v1/events",
    distinctId,
    sessionId,
    flushAt = 10,
    flushInterval = 5_000,
    fetcher = globalThis.fetch?.bind(globalThis),
    contextProvider = readPageContext,
    onError = () => {},
    autoCapture = true,
    searchParams = [],
    queryParams = [],
    captureContactLinkTargets = false,
  } = {}) {
    if (typeof apiKey !== "string" || apiKey.trim() === "") {
      throw new TypeError("apiKey is required");
    }
    if (typeof fetcher !== "function") {
      throw new TypeError("Aster requires a Fetch-compatible fetcher");
    }
    if (!Number.isInteger(flushAt) || flushAt < 1 || flushAt > MAX_BATCH_SIZE) {
      throw new RangeError("flushAt must be an integer between 1 and 100");
    }
    if (!Number.isFinite(flushInterval) || flushInterval < 0) {
      throw new RangeError("flushInterval must be a non-negative number");
    }
    if (typeof contextProvider !== "function") {
      throw new TypeError("contextProvider must be a function");
    }
    if (typeof captureContactLinkTargets !== "boolean") {
      throw new TypeError("captureContactLinkTargets must be a boolean");
    }
    if (typeof autoCapture !== "boolean") {
      throw new TypeError("autoCapture must be a boolean");
    }
    if (
      !Array.isArray(searchParams) ||
      searchParams.length > 10 ||
      searchParams.some(
        (parameter) =>
          typeof parameter !== "string" ||
          parameter.trim() === "" ||
          utf8Length(parameter) > 64,
      )
    ) {
      throw new TypeError("searchParams must contain at most 10 non-empty parameter names of 64 bytes or fewer");
    }
    if (
      !Array.isArray(queryParams) ||
      queryParams.length > 10 ||
      queryParams.some(
        (parameter) =>
          typeof parameter !== "string" ||
          parameter.trim() === "" ||
          utf8Length(parameter) > 64 ||
          SENSITIVE_QUERY_PARAMETER_NAMES.has(parameter.trim().toLowerCase()),
      )
    ) {
      throw new TypeError(
        "queryParams must contain at most 10 non-sensitive parameter names of 64 bytes or fewer",
      );
    }
    if (typeof onError !== "function") {
      throw new TypeError("onError must be a function");
    }

    const base = globalThis.location?.origin || "http://localhost";
    const parsedEndpoint = new URL(endpoint, base);
    if (parsedEndpoint.protocol !== "http:" && parsedEndpoint.protocol !== "https:") {
      throw new TypeError("endpoint must use HTTP or HTTPS");
    }

    this.apiKey = apiKey;
    this.endpoint = parsedEndpoint.toString();
    this.distinctId = distinctId || createId();
    this.sessionId = sessionId || createId();
    this.lastActivityAt = Date.now();
    this.flushAt = flushAt;
    this.flushInterval = flushInterval;
    this.fetcher = fetcher;
    this.contextProvider = contextProvider;
    this.campaignContext = {};
    this.onError = onError;
    this.autoCapture = autoCapture;
    this.searchParams = [...new Set(searchParams.map((parameter) => parameter.trim()))];
    this.queryParams = [...new Set(queryParams.map((parameter) => parameter.trim()))];
    this.captureContactLinkTargets = captureContactLinkTargets;
    this.contentObserver = null;
    this.contentImpressions = new WeakSet();
    this.pageviewActive = false;
    this.pageStartedAt = 0;
    this.activePageContext = null;
    this.hasPageview = false;
    this.scrollDepths = new Set();
    this.queue = [];
    this.inFlightCount = 0;
    this.flushPromise = null;
    this.destroyed = false;

    this.handlePageHide = () => {
      this.recordPageDuration();
      this.flush().catch((error) => this.reportError(error));
    };
    this.handleVisibilityChange = () => {
      if (globalThis.document?.visibilityState === "hidden") {
        this.handlePageHide();
      } else if (this.hasPageview && !this.pageviewActive) {
        this.pageviewActive = true;
        this.pageStartedAt = Date.now();
        this.activePageContext = this.contextProvider() || {};
      }
    };

    this.handleClick = (event) => {
      const target = event.target?.nodeType === 1 ? event.target : event.target?.parentElement;
      if (!target || target.closest?.("[data-aster-ignore]")) return;
      const taggedElement = target.closest?.(
        '[class*="plausible-event-name="], [class*="plausible-event-name--"]',
      );
      if (taggedElement) {
        const classValue =
          taggedElement.getAttribute?.("class") ||
          (typeof taggedElement.className === "string" ? taggedElement.className : "");
        const tokens = classValue.split(/\s+/).filter(Boolean);
        const nameToken = tokens.find((token) =>
          token.startsWith("plausible-event-name=") ||
          token.startsWith("plausible-event-name--"),
        );
        if (nameToken) {
          const delimiter = nameToken.includes("=") ? "=" : "--";
          const eventName = nameToken
            .slice(nameToken.indexOf(delimiter) + delimiter.length)
            .replace(/\+/g, " ")
            .trim();
          if (eventName && utf8Length(eventName) <= 100) {
            const properties = {};
            for (const token of tokens) {
              if (!token.startsWith("plausible-event-") || token === nameToken) continue;
              const equals = token.indexOf("=");
              const doubleDash = token.indexOf("--", "plausible-event-".length);
              const splitAt = equals >= 0 ? equals : doubleDash;
              if (splitAt < 0) continue;
              const key = token.slice("plausible-event-".length, splitAt);
              const value = token
                .slice(splitAt + (equals >= 0 ? 1 : 2))
                .replace(/\+/g, " ");
              if (!/^[a-zA-Z][a-zA-Z0-9_]{0,63}$/.test(key) || utf8Length(value) > 256) continue;
              if (Object.keys(properties).length >= 30) break;
              properties[key] = value;
            }
            const taggedAnchor = target.closest?.("a");
            const taggedHref = taggedAnchor?.href || taggedAnchor?.getAttribute?.("href");
            if (taggedHref) {
              try {
                const taggedUrl = new URL(taggedHref, globalThis.location?.href || "http://localhost");
                if (taggedUrl.protocol === "http:" || taggedUrl.protocol === "https:") {
                  properties.url = taggedUrl.origin + taggedUrl.pathname;
                }
              } catch {
                // Ignore malformed link targets and still record the custom event.
              }
            }
            this.capture(eventName, properties);
          }
        }
      }

      const contentBlock = target.closest?.("[data-content-name]");
      const contentName = contentBlock?.getAttribute?.("data-content-name")?.trim();
      if (contentName && utf8Length(contentName) <= 256) {
        this.capture("Content: Click", { content: contentName });
      }

      const anchor = target.closest?.("a");
      if (!anchor) return;

      const href = anchor.href || anchor.getAttribute?.("href");
      if (!href) return;
      const normalizedHref = String(href).trim();
      const scheme = normalizedHref.slice(0, normalizedHref.indexOf(":")).toLowerCase();
      if (scheme === "mailto" || scheme === "tel") {
        const eventName = scheme === "mailto" ? "Email Link: Click" : "Phone Link: Click";
        const properties = { link_type: scheme };
        if (this.captureContactLinkTargets) properties.url = normalizedHref.slice(scheme.length + 1);
        this.capture(eventName, properties);
        return;
      }

      let url;
      try {
        url = new URL(normalizedHref, globalThis.location?.href || "http://localhost");
      } catch {
        return;
      }
      if (url.protocol !== "http:" && url.protocol !== "https:") return;

      const safeUrl = url.origin + url.pathname;
      if (anchor.hasAttribute?.("data-aster-pretty-url")) {
        this.capture("Pretty URL: Click", { url: safeUrl });
        return;
      }

      const fileName = url.pathname.split("/").filter(Boolean).pop() || "";
      if (anchor.hasAttribute?.("download") || DOWNLOAD_EXTENSION.test(url.pathname)) {
        this.capture("File Download", {
          file_name: anchor.download || fileName,
          url: safeUrl,
        });
        return;
      }

      const currentOrigin = globalThis.location?.origin || "http://localhost";
      if (url.origin !== currentOrigin) {
        this.capture("Outbound Link: Click", {
          url: safeUrl,
          domain: url.hostname,
        });
      }
    };
    this.handleFormSubmit = (event) => {
      const target = event.target?.nodeType === 1 ? event.target : event.target?.parentElement;
      const form = target?.closest?.("form");
      if (!form || form.closest?.("[data-aster-ignore]")) return;

      let action;
      try {
        action = new URL(form.action || globalThis.location?.href || "http://localhost");
      } catch {
        action = new URL(globalThis.location?.href || "http://localhost");
      }
      this.capture("Form: Submission", {
        form_id: form.id || null,
        form_name: form.name || null,
        form_method: (form.method || "get").toUpperCase(),
        form_action: action.origin + action.pathname,
      });
    };
    this.handleScroll = () => {
      if (!this.pageviewActive || this.destroyed) return;
      const document = globalThis.document;
      const root = document?.documentElement;
      const viewport = globalThis.innerHeight || root?.clientHeight || 0;
      const scrollTop =
        globalThis.scrollY || document?.defaultView?.scrollY || root?.scrollTop || 0;
      const scrollableHeight = (root?.scrollHeight || 0) - viewport;
      const percent =
        scrollableHeight <= 0
          ? 100
          : Math.min(100, Math.floor((scrollTop / scrollableHeight) * 100));

      for (const threshold of SCROLL_DEPTH_THRESHOLDS) {
        if (percent >= threshold && !this.scrollDepths.has(threshold)) {
          this.scrollDepths.add(threshold);
          this.capture("Scroll Depth", { percent_scrolled: threshold });
        }
      }
    };

    globalThis.addEventListener?.("pagehide", this.handlePageHide);
    globalThis.document?.addEventListener?.(
      "visibilitychange",
      this.handleVisibilityChange,
    );
    if (autoCapture) {
      globalThis.document?.addEventListener?.("click", this.handleClick, true);
      globalThis.document?.addEventListener?.("submit", this.handleFormSubmit, true);
      globalThis.addEventListener?.("scroll", this.handleScroll, { passive: true });
    }

    if (flushInterval > 0) {
      this.flushTimer = globalThis.setInterval(() => {
        this.flush().catch((error) => this.reportError(error));
      }, flushInterval);
      this.flushTimer?.unref?.();
    }
  }

  observeContentBlocks() {
    this.contentObserver?.disconnect();
    this.contentObserver = null;
    this.contentImpressions = new WeakSet();
    const document = globalThis.document;
    const Observer = globalThis.IntersectionObserver;
    if (!this.autoCapture || typeof Observer !== "function" || !document?.querySelectorAll) return;

    const blocks = document.querySelectorAll("[data-content-name]");
    if (!blocks.length) return;
    this.contentObserver = new Observer((entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting || entry.intersectionRatio < 0.5) continue;
        const block = entry.target;
        if (this.contentImpressions.has(block)) continue;
        this.contentImpressions.add(block);
        const name = block.getAttribute?.("data-content-name")?.trim();
        if (name && utf8Length(name) <= 256) {
          this.capture("Content: Impression", { content: name });
        }
        this.contentObserver?.unobserve(block);
      }
    }, { threshold: 0.5 });
    for (const block of blocks) this.contentObserver.observe(block);
  }

  track(eventName, properties = {}, contextOverride = null) {
    if (this.destroyed) {
      throw new Error("Aster client has been destroyed");
    }
    if (typeof eventName !== "string" || eventName.trim() === "" || utf8Length(eventName) > 100) {
      throw new TypeError("eventName must contain between 1 and 100 UTF-8 bytes");
    }
    if (this.queue.length + this.inFlightCount >= MAX_QUEUE_SIZE) {
      throw new RangeError("Aster event queue is full");
    }

    const now = Date.now();
    if (now - this.lastActivityAt >= SESSION_TIMEOUT_MS) {
      this.sessionId = createId();
      this.campaignContext = {};
    }
    this.lastActivityAt = now;

    const context = contextOverride || this.contextProvider() || {};
    for (const key of ["utm_source", "utm_medium", "utm_campaign", "utm_content", "utm_term"]) {
      if (typeof context[key] === "string" && context[key].trim() !== "") {
        this.campaignContext[key] = context[key];
      }
    }
    const event = {
      event_id: createId(),
      event_name: eventName.trim(),
      occurred_at: new Date().toISOString(),
      distinct_id: this.distinctId,
      session_id: this.sessionId,
      hostname: context.hostname || "unknown",
      pathname: context.pathname || "/",
      referrer_source: context.referrer_source || null,
      page_title: context.page_title || null,
      screen_width: context.screen_width ?? null,
      properties: validateProperties(properties),
      utm_source: this.campaignContext.utm_source || null,
      utm_medium: this.campaignContext.utm_medium || null,
      utm_campaign: this.campaignContext.utm_campaign || null,
      utm_content: this.campaignContext.utm_content || null,
      utm_term: this.campaignContext.utm_term || null,
    };

    this.queue.push(event);
    if (this.queue.length >= this.flushAt) {
      this.flush().catch((error) => this.reportError(error));
    }
    return event.event_id;
  }

  capture(eventName, properties = {}) {
    try {
      return this.track(eventName, properties);
    } catch (error) {
      this.reportError(error);
      return null;
    }
  }

  recordPageDuration() {
    if (!this.pageviewActive || !this.activePageContext) return;
    const durationSeconds = Math.min(
      86_400,
      Math.floor((Date.now() - this.pageStartedAt) / 1_000),
    );
    const pageContext = this.activePageContext;
    this.pageviewActive = false;
    this.activePageContext = null;
    if (durationSeconds < 1) return;
    try {
      this.track("Time on Page", { duration_seconds: durationSeconds }, pageContext);
    } catch (error) {
      this.reportError(error);
    }
  }

  pageview(properties = {}) {
    this.recordPageDuration();
    this.pageviewActive = true;
    this.pageStartedAt = Date.now();
    this.activePageContext = this.contextProvider() || {};
    this.hasPageview = true;
    this.scrollDepths.clear();
    let pageProperties = properties;
    if (this.queryParams.length > 0) {
      const search = new URLSearchParams(globalThis.location?.search || "");
      const urlQuery = {};
      for (const parameter of this.queryParams) {
        const value = search.get(parameter);
        if (typeof value !== "string" || value.length === 0 || utf8Length(value) > 256) {
          continue;
        }
        urlQuery[parameter] = value;
      }
      if (Object.keys(urlQuery).length > 0) {
        pageProperties = { ...properties, url_query: urlQuery };
      }
    }
    const eventId = this.track("pageview", pageProperties, this.activePageContext);
    if (this.autoCapture) this.observeContentBlocks();
    if (this.autoCapture && this.searchParams.length > 0) {
      const search = new URLSearchParams(globalThis.location?.search || "");
      for (const parameter of this.searchParams) {
        const value = search.get(parameter)?.trim();
        if (!value || utf8Length(value) > 256) continue;
        this.capture("Site Search", {
          search_query: value,
          search_parameter: parameter,
        });
        break;
      }
    }
    return eventId;
  }

  notFound(properties = {}) {
    return this.track("404", properties);
  }

  async flush() {
    if (this.flushPromise) {
      return this.flushPromise;
    }
    if (this.queue.length === 0) {
      return;
    }

    this.flushPromise = (async () => {
      while (this.queue.length > 0) {
        const batch = [];
        let body = "";
        while (this.queue.length > 0 && batch.length < MAX_BATCH_SIZE) {
          const candidate = [...batch, this.queue[0]];
          const candidateBody = JSON.stringify({ events: candidate });
          if (utf8Length(candidateBody) > MAX_BATCH_BYTES) {
            if (batch.length === 0) {
              throw new RangeError("a single event exceeds the Aster request size budget");
            }
            break;
          }
          batch.push(this.queue.shift());
          body = candidateBody;
        }
        this.inFlightCount += batch.length;

        try {
          const response = await this.fetcher(this.endpoint, {
            method: "POST",
            headers: {
              Authorization: `Bearer ${this.apiKey}`,
              "Content-Type": "application/json",
            },
            body,
            keepalive: utf8Length(body) <= 60 * 1024,
          });

          if (!response.ok) {
            const responseBody = await response.text().catch(() => "");
            throw new Error(
              `Aster ingestion failed with HTTP ${response.status}${responseBody ? `: ${responseBody}` : ""}`,
            );
          }
          this.inFlightCount -= batch.length;
        } catch (error) {
          this.inFlightCount -= batch.length;
          this.queue.unshift(...batch);
          throw error;
        }
      }
    })().finally(() => {
      this.flushPromise = null;
    });

    return this.flushPromise;
  }

  async destroy({ flush = true } = {}) {
    if (this.destroyed) {
      return;
    }
    this.recordPageDuration();
    this.destroyed = true;
    if (this.flushTimer !== undefined) {
      globalThis.clearInterval(this.flushTimer);
    }
    globalThis.removeEventListener?.("pagehide", this.handlePageHide);
    globalThis.document?.removeEventListener?.(
      "visibilitychange",
      this.handleVisibilityChange,
    );
    this.contentObserver?.disconnect();
    this.contentObserver = null;
    if (this.autoCapture) {
      globalThis.document?.removeEventListener?.("click", this.handleClick, true);
      globalThis.document?.removeEventListener?.("submit", this.handleFormSubmit, true);
      globalThis.removeEventListener?.("scroll", this.handleScroll);
    }
    if (flush) {
      await this.flush();
    }
  }

  reportError(error) {
    try {
      this.onError(error);
    } catch {
      // User error handlers must not break event collection.
    }
  }
}

export function createAsterClient(options) {
  return new AsterClient(options);
}

export default AsterClient;
