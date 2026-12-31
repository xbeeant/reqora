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
const { createCoreSlice } = await import("../src/store/workspace/slices/core.ts");
const { createCasesSlice } = await import("../src/store/workspace/slices/cases.ts");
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

test("a request completing after a project switch cannot write into the new workspace", async () => {
  let state;
  const recorded = [];
  const appended = [];
  const runtime = { workspaceEpoch: 0 };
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
    runtime,
    recordHistory: (...args) => recorded.push(args),
    clearPending: () => {},
    hydrateCloud: () => {},
    flushBeforeSwitch: async () => {},
  };
  const core = createCoreSlice(ctx);
  const slice = createRequestRunSlice(ctx);
  state = {
    ...core,
    ...slice,
    snapshot: emptySnapshot(),
    draft: requestA,
    activeTab: { kind: "request", id: requestA.id },
    tabs: [{ kind: "request", id: requestA.id }],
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
    projectsState: {
      activeProjectId: "project-a",
      projects: [{ id: "project-a", name: "A" }],
    },
    pushConsole: () => {},
    appendHistory: (record) => appended.push(record),
    initialize: async () => {},
  };

  const sendA = slice.send();
  await flush();
  state = {
    ...state,
    projectsState: {
      activeProjectId: "project-b",
      projects: [
        { id: "project-a", name: "A" },
        { id: "project-b", name: "B" },
      ],
    },
  };
  await core.reinitialize();
  state = {
    ...state,
    draft: requestB,
    activeTab: { kind: "request", id: requestB.id },
    tabs: [{ kind: "request", id: requestB.id }],
  };

  pendingSend(response());
  await sendA;

  assert.equal(runtime.workspaceEpoch, 1);
  assert.equal(state.isSending, false);
  assert.equal(state.response, null);
  assert.deepEqual(recorded, []);
  assert.deepEqual(appended, []);
});

test("a case run completing after a project switch cannot mutate the new workspace", async () => {
  let state;
  const appended = [];
  const runtime = {
    workspaceEpoch: 0,
    workspaceAbort: new AbortController(),
  };
  const caseRequest = {
    ...emptyRequest(),
    id: "case-request-a",
    name: "Case A",
    url: "https://api.example.test/a",
  };
  const caseItem = {
    id: "case-a",
    requestId: caseRequest.id,
    name: "Case A",
    group: "正向",
    description: "",
    enabled: true,
    request: caseRequest,
    expectedStatus: 200,
    createdAt: 1,
    updatedAt: 1,
  };
  const snapshot = emptySnapshot();
  snapshot.cases = [caseItem];
  const ctx = {
    set: (patch) => {
      state = { ...state, ...patch };
    },
    get: () => state,
    mutate: (update) => {
      state = { ...state, snapshot: update(state.snapshot) };
    },
    commit: () => {},
    writeDoc: () => {},
    patchDoc: () => {},
    recordHistory: () => {},
    clearPending: () => {},
    hydrateCloud: () => {},
    flushBeforeSwitch: async () => {},
    runtime,
  };
  const core = createCoreSlice(ctx);
  const cases = createCasesSlice(ctx);
  state = {
    ...core,
    ...cases,
    snapshot,
    activeTab: null,
    tabs: [],
    runningCaseIds: [],
    appendHistory: (record) => appended.push(record),
    initialize: async () => {},
  };

  const running = cases.runCase(caseItem.id);
  await flush();
  await core.reinitialize();
  pendingSend(response());
  await running;

  assert.deepEqual(appended, []);
  assert.equal(state.snapshot.cases.find((item) => item.id === caseItem.id)?.lastRun, undefined);
  assert.deepEqual(state.runningCaseIds, []);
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
