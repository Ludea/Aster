import assert from "node:assert/strict";
import React from "react";
import test from "node:test";
import TestRenderer from "react-test-renderer";

const { act } = TestRenderer;
import {
  AsterProvider,
  useAster,
  usePageview,
  useTrack,
} from "../src/index.js";

test("provider shares a client and hooks track pageviews and events", async () => {
  const events = [];
  const client = {
    pageview(properties) {
      events.push({ eventName: "pageview", properties });
    },
    track(eventName, properties) {
      events.push({ eventName, properties });
      return "event-id";
    },
  };

  function Screen({ route }) {
    const currentClient = useAster();
    const track = useTrack();
    usePageview(route);
    React.useEffect(() => {
      track("button_click", { button: "start" });
    }, [track]);
    assert.equal(currentClient, client);
    return React.createElement("span", null, route);
  }

  let renderer;
  await act(async () => {
    renderer = TestRenderer.create(
      React.createElement(
        AsterProvider,
        { client },
        React.createElement(Screen, { route: "/home" }),
      ),
    );
  });

  assert.deepEqual(events, [
    { eventName: "pageview", properties: { route: "/home" } },
    { eventName: "button_click", properties: { button: "start" } },
  ]);

  await act(async () => {
    renderer.update(
      React.createElement(
        AsterProvider,
        { client },
        React.createElement(Screen, { route: "/settings" }),
      ),
    );
  });

  assert.deepEqual(events[2], {
    eventName: "pageview",
    properties: { route: "/settings" },
  });
  assert.equal(events.filter((event) => event.eventName === "button_click").length, 1);
  await act(async () => {
    renderer.unmount();
  });
});
