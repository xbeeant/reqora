import assert from "node:assert/strict";
import test from "node:test";

import { createSyncStateStore } from "../src/lib/syncStateStore.ts";

function mockStorage() {
  const data = new Map();
  globalThis.localStorage = {
    getItem: (key) => data.get(key) ?? null,
    setItem: (key, value) => data.set(key, String(value)),
    removeItem: (key) => data.delete(key),
    clear: () => data.clear(),
    key: (index) => [...data.keys()][index] ?? null,
    get length() {
      return data.size;
    },
  };
  return data;
}

function mockDesktop() {
  const db = new Map();
  let failClear = false;
  globalThis.window = globalThis;
  globalThis.__TAURI_INTERNALS__ = {
    invoke: async (command, args = {}) => {
      if (command === "load_sync_baseline") return db.get(args.projectKey) ?? null;
      if (command === "save_sync_baseline") {
        db.set(args.projectKey, structuredClone(args.payload));
        return null;
      }
      if (command === "clear_sync_baseline") {
        if (failClear) throw new Error("database busy");
        db.delete(args.projectKey);
        return null;
      }
      if (command === "clear_all_sync_baselines") {
        if (failClear) throw new Error("database busy");
        db.clear();
        return null;
      }
      throw new Error(`unexpected command ${command}`);
    },
  };
  return {
    db,
    setFailClear(value) {
      failClear = value;
    },
  };
}

function cleanup() {
  delete globalThis.__TAURI_INTERNALS__;
  delete globalThis.window;
  delete globalThis.localStorage;
}

test("a failed clear does not revive a record saved in the same millisecond", async (t) => {
  const originalNow = Date.now;
  t.after(() => {
    Date.now = originalNow;
    cleanup();
  });

  mockStorage();
  const desktop = mockDesktop();
  Date.now = () => 1_000;
  const options = {
    legacyPrefix: "reqora.testState.",
    tombPrefix: "reqora.testState.cleared.",
  };
  const first = createSyncStateStore(options);

  await first.save("p1", { stale: true });
  desktop.setFailClear(true);
  await first.remove("p1");

  const restarted = createSyncStateStore(options);
  assert.equal(await restarted.load("p1"), null);

  desktop.setFailClear(false);
  await restarted.save("p1", { fresh: true });
  const fresh = await restarted.load("p1");
  assert.equal(fresh.fresh, true);
  assert.ok(fresh.savedAt > Number(globalThis.localStorage.getItem("reqora.testState.cleared.p1")));
});

test("a failed clearAll does not revive stale records after a restart", async () => {
  const originalNow = Date.now;
  try {
    mockStorage();
    const desktop = mockDesktop();
    Date.now = () => 1_000;
    const options = {
      legacyPrefix: "reqora.testState.",
      tombPrefix: "reqora.testState.cleared.",
    };
    const first = createSyncStateStore(options);

    await first.save("p1", { stale: true });
    await first.save("p2", { stale: true });
    desktop.setFailClear(true);
    await first.clearAll();

    // A restart loses the in-memory `invalidatedAll` flag; the persisted
    // global tombstone must still hide every record the failed clear left.
    const restarted = createSyncStateStore(options);
    assert.equal(await restarted.load("p1"), null);
    assert.equal(await restarted.load("p2"), null);

    desktop.setFailClear(false);
    await restarted.save("p1", { fresh: true });
    const fresh = await restarted.load("p1");
    assert.equal(fresh.fresh, true);
  } finally {
    Date.now = originalNow;
    cleanup();
  }
});
