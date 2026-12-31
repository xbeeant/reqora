import assert from "node:assert/strict";
import test from "node:test";

import { createProtocolsSlice } from "../src/store/workspace/slices/protocols.ts";
import { emptyRequest, emptySnapshot } from "../src/lib/defaults.ts";
import { api } from "../src/lib/api.ts";

function makeStore(patch = {}) {
  let state;
  const ctx = {
    set: (value) => {
      const patch = typeof value === "function" ? value(state) : value;
      state = { ...state, ...patch };
    },
    get: () => state,
    mutate: (fn) => {
      state = { ...state, snapshot: fn(state.snapshot) };
    },
    runtime: null,
  };
  const protocols = createProtocolsSlice(ctx);
  state = {
    ...protocols,
    snapshot: emptySnapshot(),
    draft: { ...emptyRequest(), id: "req-1" },
    activeTab: { kind: "request", id: "req-1" },
    wsSessions: {},
    mqttSessions: {},
    mqttBusy: false,
    pushConsole: () => {},
    ...patch,
  };
  return {
    getState: () => state,
    patch: (value) => {
      state = { ...state, ...value };
    },
    protocols,
  };
}

test("a late close from an abandoned WebSocket session cannot close its replacement", async () => {
  const store = makeStore({
    draft: {
      ...emptyRequest(),
      id: "req-ws",
      protocol: "ws",
      url: "ws://127.0.0.1:9001/stream",
    },
    activeTab: { kind: "request", id: "req-ws" },
  });
  const callbacks = [];
  const originalConnect = api.wsConnect;
  const originalClose = api.wsClose;
  api.wsConnect = (_spec, _options, _sessionId, callback) => {
    callbacks.push(callback);
    return new Promise(() => {});
  };
  api.wsClose = async () => {};
  try {
    void store.protocols.connectWs();
    await Promise.resolve();
    void store.protocols.connectWs();
    await Promise.resolve();
    await Promise.resolve();

    assert.equal(callbacks.length, 2);
    callbacks[1]({
      kind: "open",
      sessionId: "not-used-by-store",
      url: "ws://127.0.0.1:9001/stream",
      status: 101,
      headers: [],
    });
    callbacks[0]({ kind: "closed", code: 1000, reason: "old session" });

    const session = store.getState().wsSessions["req-ws"];
    assert.equal(session.status, "open");
    assert.equal(session.closeCode, undefined);
  } finally {
    api.wsConnect = originalConnect;
    api.wsClose = originalClose;
  }
});

test("a late event from an abandoned MQTT session cannot overwrite the replacement", async () => {
  const store = makeStore({
    draft: {
      ...emptyRequest(),
      id: "req-mqtt",
      protocol: "mqtt",
      url: "mqtt://127.0.0.1:1883",
    },
    activeTab: { kind: "request", id: "req-mqtt" },
  });
  const callbacks = [];
  const originalConnect = api.mqttConnect;
  const originalSubscribe = api.mqttSubscribe;
  api.mqttConnect = (_spec, _sessionId, callback) => {
    callbacks.push(callback);
    return new Promise(() => {});
  };
  api.mqttSubscribe = async () => {};
  try {
    void store.protocols.connectMqtt();
    await Promise.resolve();
    callbacks[0]({ kind: "error", code: "X", message: "first session failed" });
    await Promise.resolve();

    void store.protocols.connectMqtt();
    await Promise.resolve();
    assert.equal(callbacks.length, 2);
    callbacks[1]({ kind: "open", sessionId: "new", protocol: "MQTT 3.1.1", atMs: 1 });
    callbacks[0]({ kind: "closed", reason: "old session", atMs: 2 });

    const session = store.getState().mqttSessions["req-mqtt"];
    assert.equal(session.status, "open");
    assert.equal(store.getState().mqttBusy, true);
  } finally {
    api.mqttConnect = originalConnect;
    api.mqttSubscribe = originalSubscribe;
  }
});

test("MQTT WebSocket URLs fail fast instead of opening a raw TCP socket", async () => {
  const consoleEntries = [];
  const store = makeStore({
    draft: {
      ...emptyRequest(),
      id: "req-mqtt-ws",
      protocol: "mqtt",
      url: "ws://127.0.0.1:8083/mqtt",
    },
    activeTab: { kind: "request", id: "req-mqtt-ws" },
    pushConsole: (entry) => consoleEntries.push(entry),
  });
  const originalConnect = api.mqttConnect;
  let called = false;
  api.mqttConnect = () => {
    called = true;
    return new Promise(() => {});
  };
  try {
    await store.protocols.connectMqtt();
    assert.equal(called, false);
    assert.equal(store.getState().mqttBusy, false);
    assert.equal(consoleEntries.length, 1);
    assert.match(consoleEntries[0].text, /WebSocket|不支持|unsupported/i);
  } finally {
    api.mqttConnect = originalConnect;
  }
});

test("MQTT subscribed events preserve the requested subscription QoS", async () => {
  const draft = {
    ...emptyRequest(),
    id: "req-mqtt-qos",
    protocol: "mqtt",
    url: "mqtt://127.0.0.1:1883",
    mqtt: {
      url: "mqtt://127.0.0.1:1883",
      version: "5",
      keepAliveSecs: 60,
      cleanSession: true,
      topic: "",
      qos: 0,
      retain: false,
      subscriptions: [{ topic: "orders/#", qos: 2 }],
    },
  };
  const store = makeStore({
    draft,
    activeTab: { kind: "request", id: draft.id },
    mqttSubQos: 2,
  });
  let callback;
  const originalConnect = api.mqttConnect;
  const originalSubscribe = api.mqttSubscribe;
  api.mqttConnect = (_spec, _sessionId, next) => {
    callback = next;
    return new Promise(() => {});
  };
  api.mqttSubscribe = async () => {};
  try {
    void store.protocols.connectMqtt();
    await Promise.resolve();
    callback({ kind: "subscribed", topics: ["orders/#"], atMs: 1 });
    assert.deepEqual(store.getState().mqttSessions[draft.id].subscriptions, [
      { topic: "orders/#", qos: 2 },
    ]);
  } finally {
    api.mqttConnect = originalConnect;
    api.mqttSubscribe = originalSubscribe;
  }
});

test("manual MQTT unsubscribe removes the topic from both the draft and live session", async () => {
  const draft = {
    ...emptyRequest(),
    id: "req-mqtt-unsub",
    protocol: "mqtt",
    url: "mqtt://127.0.0.1:1883",
    mqtt: {
      url: "mqtt://127.0.0.1:1883",
      version: "5",
      keepAliveSecs: 60,
      cleanSession: true,
      topic: "",
      qos: 0,
      retain: false,
      subscriptions: [
        { topic: "orders/#", qos: 2 },
        { topic: "alerts/#", qos: 1 },
      ],
    },
  };
  const store = makeStore({
    draft,
    activeTab: { kind: "request", id: draft.id },
    mqttSessions: {
      [draft.id]: {
        sessionId: "live-session",
        status: "open",
        messages: [],
        subscriptions: [
          { topic: "orders/#", qos: 2 },
          { topic: "alerts/#", qos: 1 },
        ],
      },
    },
  });
  let setDraft;
  store.patch({
    setDraft: (patch) => {
      setDraft = patch;
      store.patch({ draft: { ...store.getState().draft, ...patch } });
    },
  });
  const originalUnsubscribe = api.mqttUnsubscribe;
  api.mqttUnsubscribe = async () => {};
  try {
    await store.protocols.unsubscribeMqtt("orders/#");

    assert.deepEqual(setDraft.mqtt.subscriptions, [{ topic: "alerts/#", qos: 1 }]);
    assert.deepEqual(
      store.getState().mqttSessions[draft.id].subscriptions,
      [{ topic: "alerts/#", qos: 1 }],
    );
  } finally {
    api.mqttUnsubscribe = originalUnsubscribe;
  }
});
