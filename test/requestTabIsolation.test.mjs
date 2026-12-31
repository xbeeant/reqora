import assert from "node:assert/strict";
import test, { after } from "node:test";

let pendingSend;
const originalWindow = globalThis.window;
globalThis.window = {
  __TAURI_INTERNALS__: {
    invoke: (cmd) => {
      if (cmd !== "send_request") throw new Error(`unexpected command: ${cmd}`);
      return new Promise((resolve) => {
        pendingSend = resolve;
      });
    },
  },
};
after(() => {
  globalThis.window = originalWindow;
});

const { createRequestRunSlice } = await import("../src/store/workspace/slices/requestRun.ts");
const { emptyRequest, emptySnapshot } = await import("../src/lib/defaults.ts");

function response() {
  return {
    requestId: "tab-a",
    status: 200,
    statusText: "OK",
    ok: true,
    timeMs: 5,
    size: 2,
    url: "https://api.example.test/a",
    resolvedUrl: "https://api.example.test/a",
    missingVariables: [],
    headers: [{ name: "content-type", value: "text/plain" }],
    body: "ok",
    bodyKind: "text",
    truncated: false,
    bodyRef: null,
    inlineBytes: 2,
    totalLines: 1,
  };
}

test("a request completing after a tab switch cannot paint its response on another tab", async () => {
  let state;
  const requestA = {
    ...emptyRequest(),
    id: "tab-a",
    name: "A",
    url: "https://api.example.test/a",
  };
  const requestB = {
    ...emptyRequest(),
    id: "tab-b",
    name: "B",
    url: "https://api.example.test/b",
  };
  const ctx = {
    set: (patch) => {
      state = { ...state, ...patch };
    },
    get: () => state,
    runtime: {},
    recordHistory: () => {},
    clearPending: () => {},
  };
  const slice = createRequestRunSlice(ctx);
  state = {
    ...slice,
    snapshot: emptySnapshot(),
    draft: requestA,
    tabs: [
      { kind: "request", id: requestA.id },
      { kind: "request", id: requestB.id },
    ],
    activeTab: { kind: "request", id: requestA.id },
    detailTab: "debug",
    isSending: false,
    abortController: null,
    response: null,
    scriptOutcome: null,
    sse: { frames: [], mergedText: "", reasoningText: "", active: false, streaming: false },
    sendError: null,
    downloadResult: null,
    downloadError: null,
    historyTabRecords: {},
    pushConsole: () => {},
    appendHistory: () => {},
  };

  const sendA = slice.send();
  await Promise.resolve();
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(state.isSending, true);

  state = {
    ...state,
    activeTab: { kind: "request", id: requestB.id },
    draft: requestB,
    response: null,
  };
  pendingSend(response());
  await sendA;

  assert.equal(state.activeTab.id, requestB.id);
  assert.equal(state.response, null);
  assert.equal(state.isSending, false);
});
