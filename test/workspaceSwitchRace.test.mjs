// Round 13: workspace-bound async completions must not leak into the project
// that became active while they were in flight. Round 12 fenced request /
// case / scenario / suite / benchmark / introspection completions; these
// tests cover the remaining persistence, Git sync, external-change refresh
// and cloud sync paths.
import assert from "node:assert/strict";
import { createServer } from "node:http";
import test, { after, beforeEach } from "node:test";

function fakeStorage() {
  const map = new Map();
  return {
    getItem: (key) => (map.has(key) ? map.get(key) : null),
    setItem: (key, value) => {
      map.set(key, String(value));
    },
    removeItem: (key) => {
      map.delete(key);
    },
    clear: () => map.clear(),
    key: (index) => [...map.keys()][index] ?? null,
    get length() {
      return map.size;
    },
  };
}

const originalWindow = globalThis.window;
const originalLocalStorage = globalThis.localStorage;
let invokeHandler = async () => undefined;
let callbackId = 0;
const callbacks = new Map();

globalThis.localStorage = fakeStorage();
globalThis.window = {
  __TAURI_INTERNALS__: {
    invoke: (command, args) => invokeHandler(command, args),
    transformCallback: (callback) => {
      callbackId += 1;
      callbacks.set(callbackId, callback);
      return callbackId;
    },
    unregisterCallback: (id) => {
      callbacks.delete(id);
    },
  },
};

after(() => {
  globalThis.window = originalWindow;
  globalThis.localStorage = originalLocalStorage;
});

beforeEach(() => {
  globalThis.localStorage.clear();
  invokeHandler = async () => undefined;
  callbacks.clear();
});

function emitChannel(channel, message, index = 0) {
  const callback = callbacks.get(channel.id);
  assert.ok(callback, "channel callback was not registered");
  callback({ index, message });
}

function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

async function flush() {
  await Promise.resolve();
  await new Promise((resolve) => setTimeout(resolve, 0));
}

const { emptyRequest, emptySnapshot } = await import("../src/lib/defaults.ts");

function snapshotWithRequest(id) {
  const request = {
    ...emptyRequest(),
    id,
    name: id,
    url: `https://api.example.test/${id}`,
  };
  return {
    ...emptySnapshot(),
    collections: [{ id: "col-1", name: "Col", items: [request] }],
  };
}

function makeStateHarness() {
  let state;
  const runtime = { workspaceEpoch: 0, workspaceAbort: new AbortController() };
  const set = (patch) => {
    state =
      typeof patch === "function"
        ? { ...state, ...patch(state) }
        : { ...state, ...patch };
  };
  const get = () => state;
  return {
    ctx: { set, get, runtime },
    setState: (patch) => set(patch),
    getState: () => state,
    runtime,
  };
}

test("git sync completing after a project switch cannot write into the new project", async () => {
  const { createSyncModeSlice } = await import("../src/store/workspace/slices/syncMode.ts");
  const snapshotA = snapshotWithRequest("req-a");
  const snapshotB = snapshotWithRequest("req-b");
  const harness = makeStateHarness();
  let persistCalls = 0;
  const ctx = {
    ...harness.ctx,
    persistFull: () => {
      persistCalls += 1;
    },
  };
  const slice = createSyncModeSlice(ctx);
  harness.setState({
    ...slice,
    snapshot: snapshotA,
    projectsState: {
      activeProjectId: "project-a",
      projects: [{ id: "project-a", name: "A", active: true }],
    },
    syncMode: "git",
    gitSyncDir: "/tmp/git-a",
    gitAutoPull: false,
    gitBusy: false,
    gitConflicts: [],
    gitResolutions: {},
    gitNotice: null,
    gitError: null,
  });

  const read = deferred();
  const commands = [];
  invokeHandler = (command, args) => {
    commands.push([command, args]);
    if (command === "git_sync_read_files") return read.promise;
    if (command === "git_sync_write_files") return Promise.resolve([]);
    if (command === "git_sync_status") {
      return Promise.resolve({ available: false, repo: false, branch: null, remote: null });
    }
    return Promise.resolve(null);
  };

  const pending = slice.gitSyncNow({ pull: false });
  await flush();

  // The user switches to project B while Git IPC is still in flight. This is
  // what reinitialize() does: bump the epoch and replace the workspace state.
  harness.runtime.workspaceEpoch += 1;
  harness.setState({
    snapshot: snapshotB,
    projectsState: {
      activeProjectId: "project-b",
      projects: [{ id: "project-b", name: "B", active: true }],
    },
    gitSyncDir: "/tmp/git-b",
    gitBusy: false,
    gitConflicts: [],
    gitResolutions: {},
    gitNotice: null,
    gitError: null,
  });
  const persistBefore = persistCalls;

  // Empty directory: project A's planner just echoes its own snapshot.
  read.resolve({});
  await pending;
  await flush();

  assert.equal(harness.getState().snapshot, snapshotB);
  assert.equal(persistCalls, persistBefore);
  assert.equal(
    commands.some(([command]) => command === "git_sync_write_files"),
    false,
    "stale Git sync must not write files after the project switched",
  );
  const baseline = globalThis.localStorage.getItem("reqora.syncBaseline.project-b");
  assert.equal(baseline, null, "stale Git baseline must not land on project B");
});

test("changing sync mode in flight cannot overwrite the next project's mode", async () => {
  const { createSyncModeSlice } = await import("../src/store/workspace/slices/syncMode.ts");
  const harness = makeStateHarness();
  const slice = createSyncModeSlice({
    ...harness.ctx,
    persistFull: () => {},
  });
  harness.setState({
    ...slice,
    snapshot: snapshotWithRequest("req-a"),
    projectsState: {
      activeProjectId: "project-a",
      projects: [{ id: "project-a", name: "A", active: true }],
    },
    syncMode: "local",
    syncConverting: false,
    gitError: null,
    gitNotice: null,
  });

  const pending = slice.setSyncMode("git");
  // Switch synchronously before the config write settles.
  harness.runtime.workspaceEpoch += 1;
  harness.setState({
    projectsState: {
      activeProjectId: "project-b",
      projects: [{ id: "project-b", name: "B", active: true }],
    },
    syncMode: "local",
    gitError: null,
    gitNotice: null,
  });
  await pending;

  assert.equal(harness.getState().syncMode, "local");
  assert.equal(harness.getState().gitNotice, null);
});

test("an auto-save finishing after a project switch cannot rewind the new workspace revision", async () => {
  const { createContext } = await import("../src/store/workspace/context.ts");
  const snapshotA = snapshotWithRequest("req-a");
  const snapshotB = snapshotWithRequest("req-b");
  let state = {
    snapshot: snapshotA,
    workspaceRev: 5,
    workspaceConflict: null,
    saveError: null,
    projectsState: {
      activeProjectId: "project-a",
      projects: [{ id: "project-a", name: "A", active: true }],
    },
  };
  const set = (patch) => {
    state = { ...state, ...patch };
  };
  const get = () => state;
  const ctx = createContext(set, get);

  const save = deferred();
  invokeHandler = (command) => {
    if (command === "save_workspace") return save.promise;
    return Promise.resolve(null);
  };

  ctx.persistFull();
  clearTimeout(ctx.runtime.persistTimer);
  ctx.runtime.persistTimer = undefined;
  const pending = ctx.flushPending();
  await flush();

  // Project switch: epoch advances, state is replaced, and project B queues
  // its own edit while the old save is still in flight.
  ctx.runtime.workspaceEpoch += 1;
  ctx.runtime.pendingFullSave = false;
  set({
    snapshot: snapshotB,
    workspaceRev: 9,
    projectsState: {
      activeProjectId: "project-b",
      projects: [{ id: "project-b", name: "B", active: true }],
    },
  });
  ctx.runtime.pendingFullSave = true;

  save.resolve({ rev: 6, writer: "desktop", updatedAt: 1 });
  await pending;

  if (ctx.runtime.persistTimer) {
    clearTimeout(ctx.runtime.persistTimer);
    ctx.runtime.persistTimer = undefined;
  }
  assert.equal(state.workspaceRev, 9);
  assert.equal(ctx.runtime.pendingFullSave, true);
  assert.equal(state.snapshot, snapshotB);
});

test("an external-change refresh finishing after a project switch cannot replace the new snapshot", async () => {
  const { createContext } = await import("../src/store/workspace/context.ts");
  const { checkExternalChanges } = await import("../src/store/workspace/externalChanges.ts");
  const snapshotA = snapshotWithRequest("req-a");
  const snapshotB = snapshotWithRequest("req-b");
  const snapshotA2 = snapshotWithRequest("req-a2");
  let state = {
    snapshot: snapshotA,
    workspaceRev: 5,
    workspaceConflict: null,
    saveError: null,
    isLoading: false,
    projectsState: {
      activeProjectId: "project-a",
      projects: [{ id: "project-a", name: "A", active: true }],
    },
  };
  const set = (patch) => {
    state = { ...state, ...patch };
  };
  const get = () => state;
  const ctx = createContext(set, get);

  let revCalls = 0;
  const loadWorkspace = deferred();
  invokeHandler = (command) => {
    if (command === "load_workspace_rev") {
      revCalls += 1;
      if (revCalls === 1) {
        return Promise.resolve({ rev: 7, writer: "cli", updatedAt: 2 });
      }
      return Promise.resolve({ rev: 7, writer: "cli", updatedAt: 2 });
    }
    if (command === "load_workspace_delta") {
      return Promise.reject(new Error("delta unavailable"));
    }
    if (command === "load_workspace") return loadWorkspace.promise;
    return Promise.resolve(null);
  };

  const pending = checkExternalChanges("test");
  await flush();
  await flush();

  ctx.runtime.workspaceEpoch += 1;
  set({
    snapshot: snapshotB,
    workspaceRev: 9,
    projectsState: {
      activeProjectId: "project-b",
      projects: [{ id: "project-b", name: "B", active: true }],
    },
  });

  loadWorkspace.resolve(snapshotA2);
  await pending;

  assert.equal(state.snapshot, snapshotB);
  assert.equal(state.workspaceRev, 9);
});

test("cloud import finishing after a project switch cannot overwrite the new snapshot", async () => {
  const { createCloudSlice } = await import("../src/store/workspace/slices/cloud.ts");
  const { createCoreSlice } = await import("../src/store/workspace/slices/core.ts");
  const connection = await import("../src/lib/cloudConnection.ts");
  const { snapshotToRows } = await import("../src/lib/workspaceRows.ts");

  const snapshotA = snapshotWithRequest("req-a");
  const snapshotB = snapshotWithRequest("req-b");
  const remoteRows = snapshotToRows(snapshotA);

  let rowsRequest = deferred();
  let rowsRequested = false;
  const server = createServer((req, res) => {
    const respond = (status, body) => {
      res.writeHead(status, { "content-type": "application/json" });
      res.end(JSON.stringify(body));
    };
    const url = new URL(req.url, "http://127.0.0.1");
    if (url.pathname === "/api/v1/projects/1/workspace/head") {
      respond(200, { code: 0, data: { projectId: 1, version: 1, updatedAt: null } });
      return;
    }
    if (url.pathname === "/api/v1/projects/1/workspace/crdt/bootstrap") {
      respond(404, { code: 1004, message: "not found" });
      return;
    }
    if (url.pathname === "/api/v1/projects/1/workspace/rows") {
      if (req.method === "GET") {
        rowsRequested = true;
        const current = rowsRequest;
        current.promise.then((rows) => {
          respond(200, {
            code: 0,
            data: { projectId: 1, version: 2, full: true, ...rows },
          });
        });
        return;
      }
      respond(200, { code: 0, data: { projectId: 1, version: 2, accepted: [] } });
      return;
    }
    respond(404, { code: 1004, message: "not found" });
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = server.address().port;
  after(() => new Promise((resolve) => server.close(resolve)));

  connection.resetCloudConnection();
  connection.setCloudBaseUrl(`http://127.0.0.1:${port}`);
  connection.setCloudSession(
    { access: "test-access", refresh: "test-refresh" },
    {
      id: 1,
      username: "tester",
      email: "tester@example.com",
      displayName: "Tester",
      status: 1,
      superAdmin: false,
      roles: [],
      permissions: [],
    },
  );
  connection.setCloudProjectFor("project-a", { id: 1, name: "A", slug: "a" });

  let state;
  let persistCalls = 0;
  const runtime = { workspaceEpoch: 0, workspaceAbort: new AbortController() };
  const set = (patch) => {
    state =
      typeof patch === "function"
        ? { ...state, ...patch(state) }
        : { ...state, ...patch };
  };
  const get = () => state;
  const ctx = {
    set,
    get,
    runtime,
    persistFull: () => {
      persistCalls += 1;
    },
    cloudView: () => ({
      cloudBaseUrl: `http://127.0.0.1:${port}`,
      cloudUser: null,
      cloudLoggedIn: true,
      cloudProjectId: 1,
      cloudProjectName: "A",
      cloudLastImport: null,
      cloudLastImportError: null,
    }),
    cloudConflictsView: async () => ({
      cloudConflicts: [],
      cloudConflictRecord: null,
    }),
    hydrateCloud: () => {},
    flushBeforeSwitch: async () => {},
    clearPending: () => {},
  };
  const core = createCoreSlice(ctx);
  const cloud = createCloudSlice(ctx);
  state = {
    ...core,
    ...cloud,
    initialize: async () => {},
    snapshot: snapshotA,
    projectsState: {
      activeProjectId: "project-a",
      projects: [{ id: "project-a", name: "A", active: true }],
    },
    cloudBusy: false,
    cloudJustBound: null,
    cloudNotice: null,
    cloudError: null,
    cloudPickerOpen: false,
  };

  const pending = state.cloudImport();
  // Wait until the first row fetch is parked on the deferred response.
  for (let i = 0; i < 200 && !rowsRequested; i += 1) {
    await flush();
  }
  assert.equal(rowsRequested, true, "cloud import never reached the row fetch");

  // Project switch while the row response is pending.
  runtime.workspaceEpoch += 1;
  set({
    snapshot: snapshotB,
    projectsState: {
      activeProjectId: "project-b",
      projects: [{ id: "project-b", name: "B", active: true }],
    },
    cloudBusy: false,
    cloudConflicts: [],
    cloudConflictRecord: null,
    cloudNotice: null,
    cloudError: null,
  });
  const persistBefore = persistCalls;

  rowsRequest.resolve(remoteRows);
  await pending;
  await flush();

  assert.equal(state.snapshot, snapshotB);
  assert.equal(persistCalls, persistBefore);
  assert.equal(state.cloudNotice, null);
});

test("switching projects closes protocol sessions and drops their late events", async () => {
  const { createCoreSlice } = await import("../src/store/workspace/slices/core.ts");
  const { createProtocolsSlice } = await import("../src/store/workspace/slices/protocols.ts");
  const wsRequest = {
    ...emptyRequest(),
    id: "req-ws",
    name: "WS",
    url: "wss://api.example.test/socket",
    protocol: "ws",
  };
  const snapshot = snapshotWithRequest("req-a");
  snapshot.collections[0].items.push(wsRequest);

  let state;
  const runtime = { workspaceEpoch: 0, workspaceAbort: new AbortController() };
  const set = (patch) => {
    state =
      typeof patch === "function"
        ? { ...state, ...patch(state) }
        : { ...state, ...patch };
  };
  const get = () => state;
  const ctx = {
    set,
    get,
    runtime,
    clearPending: () => {},
    hydrateCloud: () => {},
    flushBeforeSwitch: async () => {},
  };
  const core = createCoreSlice(ctx);
  const protocols = createProtocolsSlice(ctx);
  state = {
    ...core,
    ...protocols,
    initialize: async () => {},
    snapshot,
    draft: wsRequest,
    activeTab: { kind: "request", id: wsRequest.id },
    tabs: [{ kind: "request", id: wsRequest.id }],
    projectsState: {
      activeProjectId: "project-a",
      projects: [{ id: "project-a", name: "A", active: true }],
    },
    introspecting: true,
    introspectionOwnerId: "req-a",
    introspectionError: "old project",
    introspectionSchema: { queryType: "QueryA", mutationType: null, types: [] },
    benchmarkReport: { total: 1 },
    benchmarkError: "old benchmark",
    historyRuns: [{ id: "run-a", projectId: "project-a" }],
    historyDetail: { id: "run-a", projectId: "project-a" },
    historySelectedId: "run-a",
    historyStats: { total: 1 },
    historyLoaded: true,
    historyCursor: { at: 1, id: "run-a" },
    historyHasMore: true,
    historyTabRecords: { "run-a": { id: "run-a" } },
    wsSessions: {},
    grpcBusy: "invoke",
    grpcResult: { responseJson: '{"project":"old"}', statusCode: "OK" },
    grpcError: "old grpc error",
    pushConsole: () => {},
  };

  let channel;
  const closed = [];
  invokeHandler = (command, args) => {
    if (command === "ws_connect") {
      channel = args.channel;
      return Promise.resolve(null);
    }
    if (command === "ws_close") {
      closed.push(args.sessionId);
      return Promise.resolve(null);
    }
    return Promise.resolve(null);
  };

  await protocols.connectWs();
  assert.ok(channel, "ws_connect did not receive a channel");
  emitChannel(channel, { kind: "open", url: "wss://api.example.test/socket", status: 101, headers: [] });
  const sessionId = state.wsSessions["req-ws"].sessionId;
  assert.equal(state.wsSessions["req-ws"].status, "open");

  state = {
    ...state,
    projectsState: {
      activeProjectId: "project-b",
      projects: [{ id: "project-b", name: "B", active: true }],
    },
    snapshot: snapshotWithRequest("req-b"),
  };
  await core.reinitialize();

  assert.deepEqual(closed, [sessionId]);
  assert.deepEqual(state.wsSessions, {});
  assert.equal(state.introspecting, false);
  assert.equal(state.introspectionOwnerId, null);
  assert.equal(state.introspectionSchema, null);
  assert.equal(state.introspectionError, null);
  assert.equal(state.benchmarkReport, null);
  assert.equal(state.benchmarkError, null);
  assert.deepEqual(state.historyRuns, []);
  assert.equal(state.historyDetail, null);
  assert.equal(state.historySelectedId, null);
  assert.equal(state.historyStats, null);
  assert.equal(state.historyLoaded, false);
  assert.equal(state.historyCursor, null);
  assert.equal(state.historyHasMore, false);
  assert.deepEqual(state.historyTabRecords, {});
  assert.equal(state.grpcBusy, null);
  assert.equal(state.grpcResult, null);
  assert.equal(state.grpcError, null);
  // A late frame from the old socket must not resurrect or paint anything.
  emitChannel(channel, { kind: "message", data: "late", atMs: 1 }, 1);
  assert.deepEqual(state.wsSessions, {});
});

test("a stale gRPC stream cannot close or error a newer stream session", async () => {
  const { createIntegrationsSlice } = await import(
    "../src/store/workspace/slices/integrations.ts"
  );
  let state;
  const runtime = { workspaceEpoch: 0, workspaceAbort: new AbortController() };
  const set = (patch) => {
    state =
      typeof patch === "function"
        ? { ...state, ...patch(state) }
        : { ...state, ...patch };
  };
  const get = () => state;
  const slice = createIntegrationsSlice({ set, get, runtime, mutate: () => {} });
  state = {
    ...slice,
    grpcSchema: { descriptorId: "d-1" },
    grpcMethodPath: "/pkg.Svc/Stream",
    grpcAddress: "127.0.0.1:50051",
    grpcMessage: "",
    grpcVerifyTls: true,
    grpcCaPem: "",
    grpcStream: null,
    grpcStreamBusy: false,
    grpcError: null,
  };

  const channels = [];
  const sessionIds = [];
  invokeHandler = (command, args) => {
    if (command === "grpc_stream_start") {
      channels.push(args.channel);
      sessionIds.push(args.sessionId);
      return Promise.resolve(null);
    }
    return Promise.resolve(null);
  };

  await slice.grpcStreamStart();
  await slice.grpcStreamStart();
  assert.equal(channels.length, 2);
  assert.notEqual(sessionIds[0], sessionIds[1]);
  assert.equal(state.grpcStream.sessionId, sessionIds[1]);
  assert.equal(state.grpcStream.status, "open");

  // The first session finishing late must not close the second session.
  emitChannel(channels[0], { kind: "done", status: "OK" });
  assert.equal(state.grpcStream.sessionId, sessionIds[1]);
  assert.equal(state.grpcStream.status, "open");

  emitChannel(channels[0], { kind: "error", message: "stale failure" }, 1);
  assert.equal(state.grpcStream.status, "open");
  assert.equal(state.grpcError, null);

  // The current session's own terminal event still applies.
  emitChannel(channels[1], { kind: "done", status: "OK" });
  assert.equal(state.grpcStream.status, "closed");
});

test("a history page or tab request from the previous project cannot land in the new project", async () => {
  const { createHistorySlice } = await import("../src/store/workspace/slices/history.ts");
  let state;
  const set = (patch) => {
    state =
      typeof patch === "function"
        ? { ...state, ...patch(state) }
        : { ...state, ...patch };
  };
  const get = () => state;
  const slice = createHistorySlice({ set, get });
  const requestA = { ...emptyRequest(), id: "hist-req-a", name: "A", url: "https://a.test" };
  state = {
    ...slice,
    snapshot: emptySnapshot(),
    draft: emptyRequest(),
    tabs: [],
    activeTab: null,
    detailTab: "debug",
    projectsState: {
      activeProjectId: "project-a",
      projects: [{ id: "project-a", name: "A", active: true }],
    },
    historyKind: "all",
    historySearch: "",
  };

  const list = deferred();
  const getRun = deferred();
  invokeHandler = (command) => {
    if (command === "history_list") return list.promise;
    if (command === "history_stats") return Promise.resolve({ total: 0, ok: 0, failed: 0 });
    if (command === "history_get") return getRun.promise;
    return Promise.resolve(null);
  };

  const listPending = slice.loadHistory();
  const tabPending = slice.openHistoryRunTab("run-a");
  await flush();

  // Switch to project B and replace the workspace while both reads are parked.
  const requestB = { ...emptyRequest(), id: "req-b", name: "B", url: "https://b.test" };
  const snapshotB = {
    ...emptySnapshot(),
    collections: [{ id: "col-b", name: "B", items: [requestB] }],
  };
  state = {
    ...state,
    snapshot: snapshotB,
    draft: requestB,
    tabs: [{ kind: "request", id: requestB.id }],
    activeTab: { kind: "request", id: requestB.id },
    projectsState: {
      activeProjectId: "project-b",
      projects: [{ id: "project-b", name: "B", active: true }],
    },
  };

  list.resolve({
    items: [{ id: "run-a", projectId: "project-a", kind: "request", name: "A run" }],
    nextCursor: null,
  });
  getRun.resolve({
    id: "run-a",
    projectId: "project-a",
    kind: "request",
    at: 1,
    name: "A run",
    request: requestA,
    response: null,
  });
  await listPending;
  await tabPending;

  assert.deepEqual(state.historyRuns, []);
  assert.equal(state.tabs.length, 1);
  assert.equal(state.activeTab.id, requestB.id);
  assert.equal(state.draft.id, requestB.id);
});

test("a history read from before a same-project data-root reload cannot repopulate the list", async () => {
  const { createHistorySlice } = await import("../src/store/workspace/slices/history.ts");
  let state;
  const runtime = { workspaceEpoch: 0, workspaceAbort: new AbortController() };
  const set = (patch) => {
    state =
      typeof patch === "function"
        ? { ...state, ...patch(state) }
        : { ...state, ...patch };
  };
  const get = () => state;
  const slice = createHistorySlice({ set, get, runtime });
  state = {
    ...slice,
    snapshot: emptySnapshot(),
    draft: emptyRequest(),
    tabs: [],
    activeTab: null,
    detailTab: "debug",
    projectsState: {
      activeProjectId: "project-a",
      projects: [{ id: "project-a", name: "A", active: true }],
    },
    historyKind: "all",
    historySearch: "",
  };

  const list = deferred();
  invokeHandler = (command) => {
    if (command === "history_list") return list.promise;
    if (command === "history_stats") return Promise.resolve({ total: 0, ok: 0, failed: 0 });
    return Promise.resolve(null);
  };

  const pending = slice.loadHistory();
  await flush();
  // setDataRoot/reinitialize keeps the same local project id but advances the
  // workspace epoch and clears all project-owned history state.
  runtime.workspaceEpoch += 1;
  set({
    historyRuns: [],
    historyDetail: null,
    historySelectedId: null,
    historyStats: null,
    historyLoaded: false,
    historyCursor: null,
    historyHasMore: false,
    historyLoading: true,
  });

  list.resolve({
    items: [{ id: "old-run", projectId: "project-a", kind: "request", name: "Old root" }],
    nextCursor: null,
  });
  await pending;

  assert.deepEqual(state.historyRuns, []);
  assert.equal(state.historyLoaded, false);
});

test("two overlapping project reloads cannot let the older load win", async () => {
  const { createContext } = await import("../src/store/workspace/context.ts");
  const { createCoreSlice } = await import("../src/store/workspace/slices/core.ts");
  const snapshotB = snapshotWithRequest("req-b");
  const snapshotC = snapshotWithRequest("req-c");

  let state = {
    snapshot: snapshotWithRequest("req-a"),
    draft: emptyRequest(),
    tabs: [],
    activeTab: null,
    projectsState: {
      activeProjectId: "project-a",
      projects: [{ id: "project-a", name: "A", active: true }],
    },
    isLoading: false,
    loadError: null,
    loadStage: "ready",
    loadTrace: [],
    workspaceRev: 1,
    workspaceConflict: null,
    saveError: null,
    cloudError: null,
    cloudNotice: null,
    sse: { frames: [], mergedText: "", reasoningText: "", active: false, streaming: false },
    response: null,
    scriptOutcome: null,
    sendError: null,
    isSending: false,
    sendingTab: null,
    abortController: null,
    runningCaseIds: [],
    runningScenarioId: null,
    runningSuiteId: null,
    benchmarkRunning: false,
    introspecting: false,
    consoleLogs: [],
    unsavedDrafts: {},
    activeCollectionId: null,
    schedule: null,
    wsSessions: {},
    mqttSessions: {},
    mqttBusy: false,
    grpcStream: null,
    grpcStreamBusy: false,
    tcpRunning: false,
    tcpResult: null,
    tcpError: null,
  };
  const set = (patch) => {
    state =
      typeof patch === "function"
        ? { ...state, ...patch(state) }
        : { ...state, ...patch };
  };
  const get = () => state;
  const ctx = createContext(set, get);
  const core = createCoreSlice(ctx);
  state = {
    ...state,
    ...core,
    runtime: ctx.runtime,
    refreshSyncMode: async () => {},
    stopScenarioSchedule: () => {},
  };

  const loads = [];
  let activeTarget = "project-b";
  invokeHandler = (command) => {
    if (command === "load_workspace") {
      const request = deferred();
      loads.push(request);
      return request.promise;
    }
    if (command === "runtime_info") {
      return Promise.resolve({ platform: "macos", version: "test" });
    }
    if (command === "list_projects") {
      return Promise.resolve({
        activeProjectId: activeTarget,
        projects: [
          { id: "project-b", name: "B", active: activeTarget === "project-b" },
          { id: "project-c", name: "C", active: activeTarget === "project-c" },
        ],
      });
    }
    if (command === "load_workspace_rev") {
      return Promise.resolve({ rev: 3, writer: "desktop", updatedAt: 1 });
    }
    return Promise.resolve(null);
  };

  state = {
    ...state,
    projectsState: {
      activeProjectId: "project-b",
      projects: [{ id: "project-b", name: "B", active: true }],
    },
  };
  const firstReload = core.reinitialize();
  for (let i = 0; i < 100 && loads.length < 1; i += 1) await flush();
  assert.equal(loads.length, 1, "first reload never requested the workspace");

  // The user switches again while the first reload is still loading.
  activeTarget = "project-c";
  state = {
    ...state,
    projectsState: {
      activeProjectId: "project-c",
      projects: [{ id: "project-c", name: "C", active: true }],
    },
  };
  const secondReload = core.reinitialize();
  for (let i = 0; i < 100 && loads.length < 2; i += 1) await flush();
  assert.equal(loads.length, 2, "second reload never requested the workspace");

  // The newer project resolves first; the older response arrives afterwards.
  loads[1].resolve(snapshotC);
  await secondReload;
  assert.equal(state.snapshot.collections[0].items[0].id, "req-c");

  loads[0].resolve(snapshotB);
  await firstReload;
  assert.equal(state.snapshot.collections[0].items[0].id, "req-c");
  assert.equal(state.isLoading, false);
  assert.equal(state.projectsState.activeProjectId, "project-c");
});

test("rapid project switches are serialised so the last click wins", async () => {
  const { createCoreSlice } = await import("../src/store/workspace/slices/core.ts");
  const runtime = { workspaceEpoch: 0, workspaceAbort: new AbortController() };
  let state;
  const set = (patch) => {
    state =
      typeof patch === "function"
        ? { ...state, ...patch(state) }
        : { ...state, ...patch };
  };
  const get = () => state;
  const ctx = {
    set,
    get,
    runtime,
    hydrateCloud: () => {},
    flushBeforeSwitch: async () => {},
    clearPending: () => {},
  };
  const core = createCoreSlice(ctx);
  state = {
    ...core,
    runtime,
    projectsState: {
      activeProjectId: "project-a",
      projects: [{ id: "project-a", name: "A", active: true }],
    },
    refreshSyncMode: async () => {},
    stopScenarioSchedule: () => {},
  };

  let backendActive = "project-a";
  const switches = [];
  const snapshots = {
    "project-b": snapshotWithRequest("req-b"),
    "project-c": snapshotWithRequest("req-c"),
  };
  const projectsFor = (id) => ({
    activeProjectId: id,
    projects: [
      { id: "project-b", name: "B", active: id === "project-b" },
      { id: "project-c", name: "C", active: id === "project-c" },
    ],
  });
  invokeHandler = (command, args) => {
    if (command === "switch_project") {
      const request = deferred();
      switches.push({ id: args.id, request });
      return request.promise;
    }
    if (command === "load_workspace") {
      return Promise.resolve(snapshots[backendActive] ?? emptySnapshot());
    }
    if (command === "list_projects") return Promise.resolve(projectsFor(backendActive));
    if (command === "runtime_info") {
      return Promise.resolve({ platform: "macos", version: "test" });
    }
    if (command === "load_workspace_rev") {
      return Promise.resolve({ rev: 1, writer: "desktop", updatedAt: 1 });
    }
    return Promise.resolve(null);
  };

  const pendingB = core.switchProject("project-b");
  const pendingC = core.switchProject("project-c");
  await flush();

  if (switches.length >= 2) {
    // Unserialised behaviour: the later IPC can complete first.
    backendActive = "project-c";
    switches[1].request.resolve(projectsFor("project-c"));
    await pendingC;
    backendActive = "project-b";
    switches[0].request.resolve(projectsFor("project-b"));
    await pendingB;
  } else {
    assert.equal(switches.length, 1, "only one switch IPC may be in flight");
    backendActive = "project-b";
    switches[0].request.resolve(projectsFor("project-b"));
    await pendingB;
    for (let i = 0; i < 100 && switches.length < 2; i += 1) await flush();
    assert.equal(switches.length, 2);
    backendActive = "project-c";
    switches[1].request.resolve(projectsFor("project-c"));
    await pendingC;
  }

  assert.equal(state.projectsState.activeProjectId, "project-c");
  assert.equal(state.snapshot.collections[0].items[0].id, "req-c");
});

test("initialize reads the revision before the snapshot so the baseline cannot hide an external write", async () => {
  const { createCoreSlice } = await import("../src/store/workspace/slices/core.ts");
  const snapshot = snapshotWithRequest("req-a");
  const revGate = deferred();
  const order = [];
  const runtime = {
    workspaceEpoch: 0,
    workspaceAbort: new AbortController(),
    initializationStarted: false,
  };
  let state;
  const set = (patch) => {
    state =
      typeof patch === "function"
        ? { ...state, ...patch(state) }
        : { ...state, ...patch };
  };
  const get = () => state;
  const core = createCoreSlice({
    set,
    get,
    runtime,
    hydrateCloud: () => {},
    flushBeforeSwitch: async () => {},
    clearPending: () => {},
  });
  state = {
    ...core,
    runtime,
    loadTrace: [],
    snapshot,
    draft: emptyRequest(),
    tabs: [],
    activeTab: null,
    workspaceRev: null,
    workspaceConflict: null,
    projectsState: { activeProjectId: "p", projects: [] },
    refreshSyncMode: async () => {},
  };

  invokeHandler = (command) => {
    if (command === "load_workspace_rev") {
      order.push("rev");
      return revGate.promise;
    }
    if (command === "load_workspace") {
      order.push("snapshot");
      return Promise.resolve(snapshot);
    }
    if (command === "runtime_info") {
      return Promise.resolve({ platform: "macos", version: "test" });
    }
    if (command === "list_projects") {
      return Promise.resolve({ activeProjectId: "p", projects: [] });
    }
    return Promise.resolve(null);
  };

  const pending = core.initialize();
  await flush();
  // The snapshot read must not even be requested until the baseline is known.
  assert.deepEqual(order, ["rev"]);

  revGate.resolve({ rev: 5, writer: "desktop", updatedAt: 1 });
  await pending;

  assert.deepEqual(order, ["rev", "snapshot"]);
  assert.equal(state.workspaceRev, 5);
  assert.equal(state.snapshot.collections[0].items[0].id, "req-a");
  assert.equal(state.isLoading, false);
});

test("external-change fallback reload reads the revision before the snapshot", async () => {
  const { createContext } = await import("../src/store/workspace/context.ts");
  const { checkExternalChanges } = await import("../src/store/workspace/externalChanges.ts");
  const initial = snapshotWithRequest("req-old");
  const refreshed = snapshotWithRequest("req-new");
  let state = {
    snapshot: initial,
    workspaceRev: 5,
    workspaceConflict: null,
    saveError: null,
    isLoading: false,
    projectsState: { activeProjectId: "p", projects: [] },
  };
  const set = (patch) => {
    state = { ...state, ...patch };
  };
  const get = () => state;
  createContext(set, get);

  let revCalls = 0;
  const order = [];
  invokeHandler = (command) => {
    if (command === "load_workspace_rev") {
      revCalls += 1;
      order.push(`rev${revCalls}`);
      if (revCalls === 1) {
        return Promise.resolve({ rev: 6, writer: "cli", updatedAt: 2 });
      }
      return Promise.resolve({ rev: 7, writer: "cli", updatedAt: 3 });
    }
    if (command === "load_workspace_delta") {
      return Promise.reject(new Error("delta unavailable"));
    }
    if (command === "load_workspace") {
      order.push("snapshot");
      return Promise.resolve(refreshed);
    }
    return Promise.resolve(null);
  };

  await checkExternalChanges("test");

  // The old implementation requested the snapshot and revision together, so
  // the revision could come back newer than the snapshot it guarded.
  assert.deepEqual(order, ["rev1", "rev2", "snapshot"]);
  assert.equal(state.workspaceRev, 7);
  assert.equal(state.snapshot.collections[0].items[0].id, "req-new");
});

test("flushBeforeSwitch uses the optimistic lock and skips unneeded full writes", async () => {
  const { createContext } = await import("../src/store/workspace/context.ts");
  const snapshot = snapshotWithRequest("req-a");
  let state = {
    snapshot,
    workspaceRev: 5,
    workspaceConflict: null,
    saveError: null,
    isLoading: false,
  };
  const set = (patch) => {
    state = { ...state, ...patch };
  };
  const get = () => state;
  const ctx = createContext(set, get);

  const saves = [];
  invokeHandler = (command, args) => {
    if (command === "save_workspace") {
      saves.push(args);
      return Promise.resolve({ rev: 6, writer: "desktop", updatedAt: 1 });
    }
    return Promise.resolve(null);
  };

  // Nothing queued: switching must not issue an unchecked full overwrite.
  await ctx.flushBeforeSwitch();
  assert.equal(saves.length, 0);

  ctx.persistFull();
  clearTimeout(ctx.runtime.persistTimer);
  ctx.runtime.persistTimer = undefined;
  ctx.runtime.pendingFullSave = true;

  await ctx.flushBeforeSwitch();
  assert.equal(saves.length, 1);
  assert.equal(saves[0].expectedRev, 5);
  assert.equal(state.workspaceRev, 6);
  assert.equal(ctx.runtime.pendingFullSave, false);

  // A CAS conflict leaves the external write intact and still drops the old
  // project's queue so it cannot leak into the project being switched to.
  ctx.runtime.pendingFullSave = true;
  invokeHandler = (command) => {
    if (command === "save_workspace") return Promise.reject(new Error("WORKSPACE_CONFLICT"));
    return Promise.resolve(null);
  };
  await assert.doesNotReject(() => ctx.flushBeforeSwitch());
  assert.equal(ctx.runtime.pendingFullSave, false);
});

test("resetWorkspace in flight must not seed the project that becomes active", async () => {
  const { createRequestRunSlice } = await import("../src/store/workspace/slices/requestRun.ts");
  const snapshotA = snapshotWithRequest("req-a");
  const snapshotB = snapshotWithRequest("req-b");
  const runtime = {
    workspaceEpoch: 0,
    workspaceAbort: new AbortController(),
    persistTimer: undefined,
  };
  let state;
  const set = (patch) => {
    state =
      typeof patch === "function"
        ? { ...state, ...patch(state) }
        : { ...state, ...patch };
  };
  const get = () => state;
  let cleared = 0;
  const slice = createRequestRunSlice({
    set,
    get,
    runtime,
    recordHistory: () => {},
    clearPending: () => {
      cleared += 1;
    },
  });
  state = {
    ...slice,
    snapshot: snapshotA,
    projectsState: {
      activeProjectId: "project-a",
      projects: [{ id: "project-a", name: "A", active: true }],
    },
    workspaceRev: 1,
    isLoading: false,
  };

  const reset = deferred();
  const commands = [];
  invokeHandler = (command) => {
    commands.push(command);
    if (command === "reset_workspace") return reset.promise;
    if (command === "save_workspace") return Promise.resolve({ rev: 5 });
    return Promise.resolve(null);
  };

  const pending = slice.resetWorkspace();
  await flush();

  // The user switches to project B while the destructive reset is still in
  // flight; reinitialize() bumps the epoch and replaces the snapshot.
  runtime.workspaceEpoch += 1;
  set({
    snapshot: snapshotB,
    projectsState: {
      activeProjectId: "project-b",
      projects: [{ id: "project-b", name: "B", active: true }],
    },
    workspaceRev: 9,
    isLoading: false,
  });
  const clearedBefore = cleared;

  reset.resolve(null);
  await pending;
  await flush();

  assert.equal(
    commands.includes("save_workspace"),
    false,
    "a stale reset must not save the seed snapshot into the newly active project",
  );
  assert.equal(state.snapshot, snapshotB);
  assert.equal(state.workspaceRev, 9);
  assert.equal(cleared, clearedBefore, "a stale reset must not drop the new project's queued edits");
});

test("retrySave completing after a project switch must not clear the new project's baseline", async () => {
  const { createRequestRunSlice } = await import("../src/store/workspace/slices/requestRun.ts");
  const snapshotA = snapshotWithRequest("req-a");
  const snapshotB = snapshotWithRequest("req-b");
  const runtime = {
    workspaceEpoch: 0,
    workspaceAbort: new AbortController(),
    persistTimer: undefined,
  };
  let state;
  const set = (patch) => {
    state =
      typeof patch === "function"
        ? { ...state, ...patch(state) }
        : { ...state, ...patch };
  };
  const get = () => state;
  let cleared = 0;
  const slice = createRequestRunSlice({
    set,
    get,
    runtime,
    recordHistory: () => {},
    clearPending: () => {
      cleared += 1;
    },
  });
  state = {
    ...slice,
    snapshot: snapshotA,
    workspaceRev: 3,
    saveError: "写数据失败",
  };

  const save = deferred();
  invokeHandler = (command) => {
    if (command === "save_workspace") return save.promise;
    return Promise.resolve(null);
  };

  const pending = slice.retrySave();
  await flush();

  runtime.workspaceEpoch += 1;
  set({
    snapshot: snapshotB,
    workspaceRev: 12,
    saveError: null,
    pendingEditsMarker: "project-b",
  });
  const clearedBefore = cleared;

  save.resolve({ rev: 4 });
  await pending;
  await flush();

  assert.equal(cleared, clearedBefore, "a stale retry must not drop project B's pending edits");
  assert.equal(state.workspaceRev, 12, "a stale retry must not roll back project B's revision baseline");
  assert.equal(state.snapshot, snapshotB);
  assert.equal(state.saveError, null);
});

test("force-overwriting a conflict after a project switch must not clear the new project's pending state", async () => {
  const { createCoreSlice } = await import("../src/store/workspace/slices/core.ts");
  const snapshotA = snapshotWithRequest("req-a");
  const snapshotB = snapshotWithRequest("req-b");
  const runtime = {
    workspaceEpoch: 0,
    workspaceAbort: new AbortController(),
    persistTimer: undefined,
  };
  let state;
  const set = (patch) => {
    state =
      typeof patch === "function"
        ? { ...state, ...patch(state) }
        : { ...state, ...patch };
  };
  const get = () => state;
  let cleared = 0;
  const core = createCoreSlice({
    set,
    get,
    runtime,
    hydrateCloud: () => {},
    flushBeforeSwitch: async () => {},
    clearPending: () => {
      cleared += 1;
    },
  });
  state = {
    ...core,
    snapshot: snapshotA,
    workspaceRev: 3,
    workspaceConflict: "external change",
    saveError: null,
    projectsState: {
      activeProjectId: "project-a",
      projects: [{ id: "project-a", name: "A", active: true }],
    },
  };

  const backup = deferred();
  const commands = [];
  invokeHandler = (command) => {
    commands.push(command);
    if (command === "backup_workspace") return backup.promise;
    if (command === "save_workspace") return Promise.resolve({ rev: 4 });
    return Promise.resolve(null);
  };

  const pending = core.resolveWorkspaceConflict("overwrite");
  await flush();

  runtime.workspaceEpoch += 1;
  set({
    snapshot: snapshotB,
    workspaceRev: 20,
    workspaceConflict: null,
    saveError: null,
    projectsState: {
      activeProjectId: "project-b",
      projects: [{ id: "project-b", name: "B", active: true }],
    },
  });
  const clearedBefore = cleared;

  backup.resolve("/tmp/backup");
  await pending;
  await flush();

  assert.equal(
    commands.includes("save_workspace"),
    false,
    "a stale conflict overwrite must not force-save project A's snapshot after switching",
  );
  assert.equal(cleared, clearedBefore, "a stale conflict overwrite must not drop project B's pending edits");
  assert.equal(state.workspaceRev, 20);
  assert.equal(state.workspaceConflict, null);
});

test("a TCP debug response from the previous project cannot paint into the new project", async () => {
  const { createProtocolsSlice } = await import("../src/store/workspace/slices/protocols.ts");
  const runtime = {
    workspaceEpoch: 0,
    workspaceAbort: new AbortController(),
    persistTimer: undefined,
  };
  let state;
  const set = (patch) => {
    state =
      typeof patch === "function"
        ? { ...state, ...patch(state) }
        : { ...state, ...patch };
  };
  const get = () => state;
  const slice = createProtocolsSlice({ set, get, runtime, mutate: () => {} });
  state = {
    ...slice,
    snapshot: snapshotWithRequest("req-a"),
    draft: { ...emptyRequest(), id: "req-a", protocol: "tcp", url: "tcp://127.0.0.1:9000" },
    tcpRunning: false,
    tcpResult: null,
    tcpError: null,
    tcpEncoding: "text",
    tcpNewline: "lf",
    tcpPayload: "",
    tcpReadTimeoutMs: 2000,
  };

  const reply = deferred();
  invokeHandler = (command) => {
    if (command === "tcp_debug") return reply.promise;
    return Promise.resolve(null);
  };

  const pending = slice.runTcpDebug();
  await flush();

  runtime.workspaceEpoch += 1;
  set({
    snapshot: snapshotWithRequest("req-b"),
    tcpRunning: false,
    tcpResult: null,
    tcpError: null,
  });

  reply.resolve({ ok: true, data: "from project A", timeMs: 5 });
  await pending;
  await flush();

  assert.equal(state.tcpResult, null, "stale TCP output must not appear in the new project");
  assert.equal(state.tcpRunning, false);
  assert.equal(state.tcpError, null);
});

test("clearing history in flight must not wipe the new project's loaded runs", async () => {
  const { createHistorySlice } = await import("../src/store/workspace/slices/history.ts");
  let state;
  const set = (patch) => {
    state =
      typeof patch === "function"
        ? { ...state, ...patch(state) }
        : { ...state, ...patch };
  };
  const get = () => state;
  const slice = createHistorySlice({ set, get });
  const oldRun = { id: "run-a", projectId: "project-a", kind: "request", name: "A" };
  const newRun = { id: "run-b", projectId: "project-b", kind: "request", name: "B" };
  state = {
    ...slice,
    snapshot: emptySnapshot(),
    draft: emptyRequest(),
    projectsState: {
      activeProjectId: "project-a",
      projects: [
        { id: "project-a", name: "A", active: true },
        { id: "project-b", name: "B", active: false },
      ],
    },
    historyRuns: [oldRun],
    historyKind: "all",
    historySearch: "",
  };

  const clear = deferred();
  invokeHandler = (command) => {
    if (command === "history_clear") return clear.promise;
    if (command === "history_stats") return Promise.resolve({ total: 1, ok: 1, failed: 0 });
    return Promise.resolve(null);
  };

  const pending = slice.clearHistoryRuns("project");
  await flush();

  set({
    projectsState: {
      activeProjectId: "project-b",
      projects: [
        { id: "project-a", name: "A", active: false },
        { id: "project-b", name: "B", active: true },
      ],
    },
    historyRuns: [newRun],
  });

  clear.resolve(1);
  await pending;
  await flush();

  assert.deepEqual(state.historyRuns, [newRun], "stale clear must not wipe project B's history list");
});

test("cloud space creation completing after a switch cannot rename the old or new project", async () => {
  const { createCloudSlice } = await import("../src/store/workspace/slices/cloud.ts");
  const connection = await import("../src/lib/cloudConnection.ts");
  const gate = deferred();
  let requested = false;
  const server = createServer((req, res) => {
    if (req.method === "POST" && req.url === "/api/v1/projects") {
      requested = true;
      gate.promise.then(() => {
        res.writeHead(200, { "content-type": "application/json" });
        res.end(
          JSON.stringify({
            code: 0,
            data: { id: 9, name: "Created", slug: "created" },
          }),
        );
      });
      return;
    }
    res.writeHead(404, { "content-type": "application/json" });
    res.end(JSON.stringify({ code: 1004, message: "not found" }));
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = server.address().port;

  try {
    connection.resetCloudConnection();
    connection.setCloudBaseUrl(`http://127.0.0.1:${port}`);
    connection.setCloudSession(
      { access: "test-access", refresh: "test-refresh" },
      null,
    );

    const harness = makeStateHarness();
    const renames = [];
    const slice = createCloudSlice({
      ...harness.ctx,
      persistFull: () => {},
      cloudView: () => ({}),
      cloudConflictsView: async () => ({
        cloudConflicts: [],
        cloudConflictRecord: null,
      }),
    });
    harness.setState({
      ...slice,
      snapshot: emptySnapshot(),
      projectsState: {
        activeProjectId: "project-a",
        projects: [{ id: "project-a", name: "A", active: true }],
      },
      cloudSpacesBusy: false,
      cloudSpacesError: null,
      renameProject: async (id, name) => {
        renames.push([id, name]);
      },
    });

    const pending = slice.cloudCreateAndBindSpace("Created", "created");
    for (let i = 0; i < 200 && !requested; i += 1) await flush();
    assert.equal(requested, true, "create request never reached the backend");

    harness.runtime.workspaceEpoch += 1;
    harness.setState({
      snapshot: emptySnapshot(),
      projectsState: {
        activeProjectId: "project-b",
        projects: [{ id: "project-b", name: "B", active: true }],
      },
      cloudSpacesBusy: false,
      cloudSpacesError: null,
    });

    gate.resolve();
    await pending;
    await flush();

    assert.deepEqual(renames, [], "stale creation must not rename project A or B");
    assert.equal(harness.getState().projectsState.activeProjectId, "project-b");
  } finally {
    await new Promise((resolve) => server.close(resolve));
    connection.resetCloudConnection();
  }
});
