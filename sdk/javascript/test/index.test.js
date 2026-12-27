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
