import test from "node:test";
import assert from "node:assert/strict";
import { createSyncModeSlice } from "../src/store/workspace/slices/syncMode.ts";
import { api } from "../src/lib/api.ts";

function makeStore() {
  let state;
  const ctx = {
    set: (patch) => {
      const next = typeof patch === "function" ? patch(state) : patch;
      state = { ...state, ...next };
    },
    get: () => state,
    persist: () => {},
    persistFull: () => {},
    clearPending: () => {},
  };
  const slice = createSyncModeSlice(ctx);
  state = {
    ...slice,
    projectsState: { activeProjectId: "p-1" },
    snapshot: { settings: { autoSyncMinutes: 5 }, collections: [] },
    isLoading: false,
    syncConverting: false,
    syncMode: "git",
    gitSyncDir: "/tmp/repo",
    gitBusy: false,
    gitConflicts: [],
    gitResolutions: {},
    gitAutoPull: true,
  };
  return { slice, getState: () => state };
}

test("gitSyncNow：挂起的 git IPC 超时后释放 gitBusy", async () => {
  const originalStatus = api.gitSyncStatus;
  api.gitSyncStatus = () => new Promise(() => {}); // 永不 settle，模拟 Tauri IPC 挂起
  try {
    const store = makeStore();
    const pending = store.slice.gitSyncNow({ timeoutMs: 20 });
    await new Promise((resolve) => setTimeout(resolve, 120));
    assert.equal(
      store.getState().gitBusy,
      false,
      "git IPC 挂起时 finally 必须能跑到，否则自动同步永久跳过",
    );
    assert.match(store.getState().gitError ?? "", /timed out|超时/);
    void pending.catch(() => {});
  } finally {
    api.gitSyncStatus = originalStatus;
  }
});

test("gitSyncNow：超时释放锁后下一次同步可以重新开始", async () => {
  const originalStatus = api.gitSyncStatus;
  const originalReadFiles = api.gitSyncReadFiles;
  api.gitSyncStatus = () => new Promise(() => {});
  api.gitSyncReadFiles = async () => {
    throw new Error("second sync started");
  };
  try {
    const store = makeStore();
    const stuck = store.slice.gitSyncNow({ timeoutMs: 20 });
    await new Promise((resolve) => setTimeout(resolve, 120));
    assert.equal(store.getState().gitBusy, false);
    void stuck.catch(() => {});

    await store.slice.gitSyncNow({ timeoutMs: 20, pull: false });
    assert.equal(store.getState().gitError, "second sync started");
    assert.equal(
      store.getState().gitBusy,
      false,
      "新的同步完成后也必须释放锁",
    );
  } finally {
    api.gitSyncStatus = originalStatus;
    api.gitSyncReadFiles = originalReadFiles;
  }
});
