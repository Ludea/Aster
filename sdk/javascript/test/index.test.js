import assert from "node:assert/strict";
import test from "node:test";
import { AsterClient } from "../src/index.js";

const context = () => ({
  hostname: "www.example.com",
  pathname: "/pricing",
  referrer_source: "search.example",
  page_title: "Pricing",
  screen_width: 1440,
  utm_source: "newsletter",
  utm_medium: "email",
  utm_campaign: "winter-launch",
  utm_content: "hero",
  utm_term: "analytics",
});

function createClient(overrides = {}) {
  const requests = [];
  const client = new AsterClient({
    apiKey: "ast_live_test_key",
    endpoint: "https://analytics.example.test/api/v1/events",
    flushAt: 100,
    flushInterval: 0,
    contextProvider: context,
    fetcher: async (url, init) => {
      requests.push({ url, init });
      return { ok: true, status: 202, text: async () => "" };
    },
    ...overrides,
  });
  return { client, requests };
}

test("captures configured site search parameters only when explicitly enabled", async () => {
  const originalLocation = globalThis.location;
  Object.defineProperty(globalThis, "location", {
    configurable: true,
    value: { search: "?q=privacy%20analytics&email=private@example.test" },
  });

  try {
    const defaultClient = createClient();
    defaultClient.client.pageview();
    await defaultClient.client.flush();
    const defaultEvents = JSON.parse(defaultClient.requests[0].init.body).events;
    assert.equal(defaultEvents.length, 1);
    assert.equal(defaultEvents[0].event_name, "pageview");
    await defaultClient.client.destroy({ flush: false });

    const { client, requests } = createClient({ searchParams: ["q"] });
    client.pageview();
    await client.flush();
    const events = JSON.parse(requests[0].init.body).events;
    assert.equal(events.length, 2);
    assert.equal(events[1].event_name, "Site Search");
    assert.deepEqual(events[1].properties, {
      search_query: "privacy analytics",
      search_parameter: "q",
    });
    await client.destroy({ flush: false });

    const disabled = createClient({ searchParams: ["q"], autoCapture: false });
    disabled.client.pageview();
    await disabled.client.flush();
    assert.equal(JSON.parse(disabled.requests[0].init.body).events.length, 1);
    await disabled.client.destroy({ flush: false });
  } finally {
    if (originalLocation === undefined) delete globalThis.location;
    else Object.defineProperty(globalThis, "location", { configurable: true, value: originalLocation });
  }
});

test("validates configured site search parameter names", async () => {
  assert.throws(() => createClient({ searchParams: "q" }), /searchParams/);
  assert.throws(() => createClient({ searchParams: [""] }), /searchParams/);
  assert.throws(() => createClient({ searchParams: ["q".repeat(65)] }), /searchParams/);
  const { client } = createClient({ searchParams: ["q", "q", "query"] });
  assert.deepEqual(client.searchParams, ["q", "query"]);
  await client.destroy({ flush: false });
});

test("sends authenticated event batches using the ingestion schema", async () => {
  const { client, requests } = createClient();
  const eventId = client.pageview({ plan: "pro" });

  await client.flush();

  assert.equal(requests.length, 1);
  assert.equal(requests[0].url, "https://analytics.example.test/api/v1/events");
  assert.equal(requests[0].init.method, "POST");
  assert.equal(requests[0].init.headers.Authorization, "Bearer ast_live_test_key");
  assert.equal(requests[0].init.headers["Content-Type"], "application/json");

  const payload = JSON.parse(requests[0].init.body);
  assert.equal(payload.events.length, 1);
  assert.equal(payload.events[0].event_id, eventId);
  assert.equal(payload.events[0].event_name, "pageview");
  assert.equal(payload.events[0].distinct_id, client.distinctId);
  assert.equal(payload.events[0].session_id, client.sessionId);
  assert.equal(payload.events[0].hostname, "www.example.com");
  assert.equal(payload.events[0].pathname, "/pricing");
  assert.deepEqual(payload.events[0].properties, { plan: "pro" });
  assert.equal(payload.events[0].utm_source, "newsletter");
  assert.equal(payload.events[0].utm_medium, "email");
  assert.equal(payload.events[0].utm_campaign, "winter-launch");
  assert.equal(payload.events[0].utm_content, "hero");
  assert.equal(payload.events[0].utm_term, "analytics");
  await client.destroy({ flush: false });
});

test("splits queues into API batches of at most 100 events", async () => {
  const { client, requests } = createClient();
  for (let index = 0; index < 101; index += 1) {
    client.track("custom", { index });
  }

  await client.flush();

  assert.deepEqual(
    requests.map(({ init }) => JSON.parse(init.body).events.length),
    [100, 1],
  );
  await client.destroy({ flush: false });
});

test("keeps every request below the API body limit", async () => {
  const { client, requests } = createClient();
  for (let index = 0; index < 40; index += 1) {
    client.track("large-properties", { payload: "x".repeat(7_000), index });
  }

  await client.flush();

  assert.ok(requests.length > 1);
  assert.ok(
    requests.every(({ init }) => new TextEncoder().encode(init.body).length <= 240 * 1024),
  );
  assert.equal(
    requests.reduce((count, { init }) => count + JSON.parse(init.body).events.length, 0),
    40,
  );
  await client.destroy({ flush: false });
});

test("requeues a batch when the transport fails", async () => {
  let attempt = 0;
  const { client, requests } = createClient({
    fetcher: async (url, init) => {
      requests.push({ url, init });
      attempt += 1;
      if (attempt === 1) {
        throw new Error("network unavailable");
      }
      return { ok: true, status: 202, text: async () => "" };
    },
  });
  client.track("signup");

  await assert.rejects(client.flush(), /network unavailable/);
  assert.equal(client.queue.length, 1);

  await client.flush();
  assert.equal(client.queue.length, 0);
  assert.equal(requests.length, 2);
  assert.equal(requests[0].init.body, requests[1].init.body);
  await client.destroy({ flush: false });
});

test("rejects malformed event properties before queueing", async () => {
  const { client } = createClient();
  assert.throws(() => client.track("invalid", []), /plain object/);
  assert.throws(() => client.track("invalid", null), /plain object/);
  await client.destroy({ flush: false });
});

test("does not accept events after destroy", async () => {
  const { client } = createClient();
  await client.destroy({ flush: false });
  assert.throws(() => client.track("pageview"), /destroyed/);
});

test("retains UTM campaign attribution for subsequent events in the same client session", async () => {
  let landing = true;
  const { client, requests } = createClient({
    contextProvider: () => ({
      ...context(),
      utm_source: landing ? "newsletter" : null,
      utm_medium: landing ? "email" : null,
      utm_campaign: landing ? "winter-launch" : null,
    }),
  });
  client.pageview();
  landing = false;
  client.pageview();
  await client.flush();

  const events = requests.flatMap(({ init }) => JSON.parse(init.body).events);
  assert.equal(events.length, 2);
  assert.equal(events[1].utm_source, "newsletter");
  assert.equal(events[1].utm_medium, "email");
  assert.equal(events[1].utm_campaign, "winter-launch");
  await client.destroy({ flush: false });
});

test("starts a new session after thirty minutes of inactivity", async () => {
  const originalNow = Date.now;
  let now = 1_000;
  Date.now = () => now;
  try {
    const { client } = createClient();
    const firstSessionId = client.sessionId;
    client.track("pageview");
    now += 30 * 60 * 1_000;
    client.track("pageview");
    assert.notEqual(client.sessionId, firstSessionId);
    await client.destroy({ flush: false });
  } finally {
    Date.now = originalNow;
  }
});

test("automatically tracks outbound links and file downloads without query strings", async () => {
  const originalDocument = globalThis.document;
  const originalAddEventListener = globalThis.addEventListener;
  const originalRemoveEventListener = globalThis.removeEventListener;
  const listeners = {};
  globalThis.document = {
    addEventListener: (name, handler) => {
      listeners[name] = handler;
    },
    removeEventListener: () => {},
  };
  globalThis.addEventListener = (name, handler) => {
    listeners[name] = handler;
  };
  globalThis.removeEventListener = () => {};

  try {
    const { client } = createClient();
    const file = {
      href: "https://cdn.example.test/reports/annual.pdf?token=private",
      download: "",
      hasAttribute: () => false,
    };
    const outbound = {
      href: "https://external.example.test/guide?email=private",
      download: "",
      hasAttribute: () => false,
    };
    const targetFor = (anchor) => ({
      nodeType: 1,
      closest: (selector) =>
        selector === "[data-aster-ignore]" ? null : selector === "a" ? anchor : null,
    });

    listeners.click({ target: targetFor(file) });
    listeners.click({ target: targetFor(outbound) });

    const events = client.queue;
    assert.equal(events[0].event_name, "File Download");
    assert.equal(events[0].properties.file_name, "annual.pdf");
    assert.equal(events[0].properties.url, "https://cdn.example.test/reports/annual.pdf");
    assert.equal(events[1].event_name, "Outbound Link: Click");
    assert.equal(events[1].properties.domain, "external.example.test");
    assert.equal(events[1].properties.url, "https://external.example.test/guide");
    assert.ok(events.every((event) => !JSON.stringify(event).includes("private")));
    await client.destroy({ flush: false });
  } finally {
    if (originalDocument === undefined) delete globalThis.document;
    else globalThis.document = originalDocument;
    if (originalAddEventListener === undefined) delete globalThis.addEventListener;
    else globalThis.addEventListener = originalAddEventListener;
    if (originalRemoveEventListener === undefined) delete globalThis.removeEventListener;
    else globalThis.removeEventListener = originalRemoveEventListener;
  }
});

test("automatically tracks form metadata without collecting field values", async () => {
  const originalDocument = globalThis.document;
  const originalAddEventListener = globalThis.addEventListener;
  const originalRemoveEventListener = globalThis.removeEventListener;
  const listeners = {};
  globalThis.document = {
    addEventListener: (name, handler) => {
      listeners[name] = handler;
    },
    removeEventListener: () => {},
  };
  globalThis.addEventListener = (name, handler) => {
    listeners[name] = handler;
  };
  globalThis.removeEventListener = () => {};

  try {
    const { client } = createClient();
    const form = {
      nodeType: 1,
      id: "signup",
      name: "newsletter",
      method: "post",
      action: "https://www.example.com/signup?email=private",
      closest: (selector) => (selector === "form" ? form : null),
    };

    listeners.submit({ target: form });

    assert.equal(client.queue[0].event_name, "Form: Submission");
    assert.deepEqual(client.queue[0].properties, {
      form_id: "signup",
      form_name: "newsletter",
      form_method: "POST",
      form_action: "https://www.example.com/signup",
    });
    assert.ok(!JSON.stringify(client.queue[0]).includes("private"));
    await client.destroy({ flush: false });
  } finally {
    if (originalDocument === undefined) delete globalThis.document;
    else globalThis.document = originalDocument;
    if (originalAddEventListener === undefined) delete globalThis.addEventListener;
    else globalThis.addEventListener = originalAddEventListener;
    if (originalRemoveEventListener === undefined) delete globalThis.removeEventListener;
    else globalThis.removeEventListener = originalRemoveEventListener;
  }
});

test("tracks scroll depth thresholds once per pageview", async () => {
  const originalDocument = globalThis.document;
  const originalAddEventListener = globalThis.addEventListener;
  const originalRemoveEventListener = globalThis.removeEventListener;
  const listeners = {};
  const fakeDocument = {
    documentElement: { scrollHeight: 1_000, clientHeight: 500, scrollTop: 0 },
    defaultView: { scrollY: 0 },
    addEventListener: (name, handler) => {
      listeners[name] = handler;
    },
    removeEventListener: () => {},
  };
  globalThis.document = fakeDocument;
  globalThis.addEventListener = (name, handler) => {
    listeners[name] = handler;
  };
  globalThis.removeEventListener = () => {};

  try {
    const { client } = createClient();
    client.pageview();
    for (const scrollY of [150, 300, 400, 500]) {
      fakeDocument.defaultView.scrollY = scrollY;
      listeners.scroll();
    }

    assert.deepEqual(
      client.queue
        .filter((event) => event.event_name === "Scroll Depth")
        .map((event) => event.properties.percent_scrolled),
      [25, 50, 75, 100],
    );

    client.pageview();
    fakeDocument.defaultView.scrollY = 150;
    listeners.scroll();
    assert.equal(
      client.queue.filter((event) => event.event_name === "Scroll Depth").length,
      5,
    );
    await client.destroy({ flush: false });
  } finally {
    if (originalDocument === undefined) delete globalThis.document;
    else globalThis.document = originalDocument;
    if (originalAddEventListener === undefined) delete globalThis.addEventListener;
    else globalThis.addEventListener = originalAddEventListener;
    if (originalRemoveEventListener === undefined) delete globalThis.removeEventListener;
    else globalThis.removeEventListener = originalRemoveEventListener;
  }
});

test("can disable automatic event capture", async () => {
  const originalDocument = globalThis.document;
  const listeners = {};
  globalThis.document = {
    addEventListener: (name, handler) => {
      listeners[name] = handler;
    },
    removeEventListener: () => {},
  };

  try {
    const { client } = createClient({ autoCapture: false });
    assert.equal(listeners.click, undefined);
    assert.equal(listeners.submit, undefined);
    assert.equal(client.autoCapture, false);
    await client.destroy({ flush: false });
  } finally {
    if (originalDocument === undefined) delete globalThis.document;
    else globalThis.document = originalDocument;
  }
});
