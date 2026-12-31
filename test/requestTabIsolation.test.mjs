import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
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

function createHarness() {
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
  return {
    slice,
    requestA,
    requestB,
    getState: () => state,
    setState: (patch) => {
      state = { ...state, ...patch };
    },
  };
}

async function flush() {
  await Promise.resolve();
  await new Promise((resolve) => setTimeout(resolve, 0));
}

test("a request completing after a tab switch cannot paint its response on another tab", async () => {
  const harness = createHarness();
  const { slice, requestA, requestB } = harness;

  const sendA = slice.send();
  await flush();
  assert.equal(harness.getState().isSending, true);

  harness.setState({
    activeTab: { kind: "request", id: requestB.id },
    draft: requestB,
    response: null,
  });
  pendingSend(response());
  await sendA;

  assert.equal(harness.getState().activeTab.id, requestB.id);
  assert.equal(harness.getState().response, null);
  assert.equal(harness.getState().isSending, false);
});

test("a different tab cannot cancel the origin tab's in-flight request", async () => {
  const harness = createHarness();
  const { slice, requestA, requestB } = harness;

  const sendA = slice.send();
  await flush();
  assert.equal(harness.getState().isSending, true);
  assert.equal(harness.getState().sendingTab?.id, requestA.id);

  harness.setState({
    activeTab: { kind: "request", id: requestB.id },
    draft: requestB,
    response: null,
  });
  slice.cancelSend();
  assert.equal(harness.getState().abortController?.signal.aborted, false);
  assert.equal(harness.getState().isSending, true);

  harness.setState({
    activeTab: { kind: "request", id: requestA.id },
    draft: requestA,
  });
  slice.cancelSend();
  assert.equal(harness.getState().abortController?.signal.aborted, true);

  pendingSend(response());
  await sendA;
  assert.equal(harness.getState().isSending, false);
  assert.equal(harness.getState().sendingTab, null);
});

test("request and response views scope the cancel affordance to the sending tab", () => {
  const source = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
  const editor = source("../src/components/RequestEditor.tsx");
  const viewer = source("../src/components/ResponseViewer.tsx");
  assert.match(editor, /useWorkspace\(isActiveTabSending\)/);
  assert.match(editor, /disabled=\{isSending && !tabSending\}/);
  assert.match(editor, /onClick=\{\(\) => \(tabSending \? cancelSend\(\) : void send\(\)\)\}/);
  assert.match(viewer, /useWorkspace\(isActiveTabSending\)/);
});
