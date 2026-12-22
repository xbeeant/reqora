// Regression tests: unsaved editor edits must survive tab switches.
//   1. switching away from a request tab and back preserves unsaved draft edits
//   2. closing other tabs / closing the active tab preserves the unsaved draft
//   3. switching to a frozen history/revision tab and back preserves edits
//   4. explicit save clears the unsaved draft cache so future switches read the snapshot
import assert from "node:assert/strict";
import test from "node:test";

import { createCoreSlice } from "../src/store/workspace/slices/core.ts";
import { createDraftUiSlice } from "../src/store/workspace/slices/draftUi.ts";
import { createCollectionsSlice } from "../src/store/workspace/slices/collections.ts";
import { createHistorySlice } from "../src/store/workspace/slices/history.ts";
import { emptyRequest } from "../src/lib/defaults.ts";

const reqA = {
  ...emptyRequest(),
  id: "req-a",
  name: "接口 A",
  method: "GET",
  url: "https://api.example.test/a",
  headers: [],
  query: [],
};
const reqB = {
  ...emptyRequest(),
  id: "req-b",
  name: "接口 B",
  method: "POST",
  url: "https://api.example.test/b",
  headers: [],
  query: [],
};

function makeStore() {
  let state;
  const ctx = {
    set: (patch) => { state = { ...state, ...patch }; },
    get: () => state,
    mutate: (fn) => { state = { ...state, snapshot: fn(state.snapshot) }; },
    commit: (snapshot, patch = {}) => { state = { ...state, snapshot, ...patch }; return snapshot; },
    runtime: null,
    hydrateCloud: () => {},
    flushBeforeSwitch: async () => {},
  };
  const core = createCoreSlice(ctx);
  const draftUi = createDraftUiSlice(ctx);
  const collections = createCollectionsSlice(ctx);
  const history = createHistorySlice(ctx);
  state = {
    ...core,
    ...draftUi,
    ...collections,
    ...history,
    snapshot: { ...core.snapshot, collections: [{ id: "col-1", name: "集合", items: [reqA, reqB] }] },
    historyTabRecords: {},
  };
  return {
    getState: () => state,
    patch: (value) => { state = { ...state, ...value }; },
    core,
    draftUi,
    collections,
    history,
  };
}

test("switching tabs preserves unsaved edits on both tabs", () => {
  const store = makeStore();
  store.draftUi.openTab({ kind: "request", id: "req-a" });
  store.core.setDraft({ url: "https://edited.test/a" });

  store.draftUi.openTab({ kind: "request", id: "req-b" });
  assert.equal(store.getState().draft.url, reqB.url);
  store.core.setDraft({ url: "https://edited.test/b" });

  store.draftUi.openTab({ kind: "request", id: "req-a" });
  assert.equal(store.getState().draft.url, "https://edited.test/a");

  store.draftUi.openTab({ kind: "request", id: "req-b" });
  assert.equal(store.getState().draft.url, "https://edited.test/b");
});

test("closing tabs preserves unsaved edits of the tab that becomes active", () => {
  const store = makeStore();
  store.draftUi.openTab({ kind: "request", id: "req-a" });
  store.core.setDraft({ url: "https://edited.test/a" });
  store.draftUi.openTab({ kind: "request", id: "req-b" });
  store.core.setDraft({ url: "https://edited.test/b" });

  store.draftUi.closeTab({ kind: "request", id: "req-b" });
  assert.equal(store.getState().draft.url, "https://edited.test/a");

  store.draftUi.openTab({ kind: "request", id: "req-b" });
  assert.equal(store.getState().draft.url, "https://edited.test/b");
});

test("selectRequest preserves unsaved edits of the tab being left", () => {
  const store = makeStore();
  store.draftUi.openTab({ kind: "request", id: "req-a" });
  store.core.setDraft({ url: "https://edited.test/a" });
  store.collections.selectRequest("col-1", reqB);
  assert.equal(store.getState().draft.url, reqB.url);
  store.draftUi.openTab({ kind: "request", id: "req-a" });
  assert.equal(store.getState().draft.url, "https://edited.test/a");
});

test("switching through a frozen history tab still preserves unsaved edits", () => {
  const store = makeStore();
  store.patch({
    historyTabRecords: {
      "run-1": {
        name: "旧运行",
        method: "GET",
        url: reqA.url,
        request: reqA,
        response: { status: 200, statusText: "OK", headers: [], body: "ok" },
        outcome: null,
      },
    },
  });
  store.draftUi.openTab({ kind: "request", id: "req-a" });
  store.core.setDraft({ url: "https://edited.test/a" });
  store.draftUi.openTab({ kind: "history", id: "run-1" });
  assert.equal(store.getState().draft.url, reqA.url);
  store.draftUi.openTab({ kind: "request", id: "req-a" });
  assert.equal(store.getState().draft.url, "https://edited.test/a");
});

test("saving a request clears its unsaved cache", () => {
  const store = makeStore();
  store.draftUi.openTab({ kind: "request", id: "req-a" });
  store.core.setDraft({ url: "https://edited.test/a" });
  store.collections.saveRequest();
  assert.equal(store.getState().unsavedDrafts["request:req-a"], undefined);
  store.draftUi.openTab({ kind: "request", id: "req-b" });
  store.draftUi.openTab({ kind: "request", id: "req-a" });
  assert.equal(store.getState().draft.url, "https://edited.test/a");
  // Snapshot now holds the saved value too.
  assert.equal(
    store.getState().snapshot.collections[0].items.find((r) => r.id === "req-a").url,
    "https://edited.test/a",
  );
});

test("untouched tabs keep following snapshot updates", () => {
  const store = makeStore();
  store.draftUi.openTab({ kind: "request", id: "req-a" });
  store.draftUi.openTab({ kind: "request", id: "req-b" });
  store.patch({
    snapshot: {
      ...store.getState().snapshot,
      collections: [{
        id: "col-1",
        name: "集合",
        items: [reqA, { ...reqB, url: "https://updated.test/b" }],
      }],
    },
  });
  store.draftUi.openTab({ kind: "request", id: "req-a" });
  store.draftUi.openTab({ kind: "request", id: "req-b" });
  assert.equal(store.getState().draft.url, "https://updated.test/b");
});
