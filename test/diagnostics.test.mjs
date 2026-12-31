// 卡死/异常可诊断性回归：真实 store 在大量接口下创建接口，并检查慢操作与
// 异常是否留下带耗时、计数、stack 的结构化日志。所有测试均为纯 Node，
// 通过注入 Tauri invoke 与日志 sink 驱动真实模块，不需要 GUI。

import assert from "node:assert/strict";
import { performance } from "node:perf_hooks";
import test from "node:test";

const calls = [];
// Tauri 的 invoke() 读的是 window.__TAURI_INTERNALS__；Node 下没有 window，
// 不设别名会让所有 IPC 静默失败，保存路径的断言就会空集通过。
globalThis.window = globalThis;
globalThis.__TAURI_INTERNALS__ = {
  invoke: async (command, args) => {
    calls.push({ command, args });
    return command === "append_error_log"
      ? "/tmp/errors.log"
      : { rev: 1 };
  },
};

const {
  configureDiagnostics,
  resetDiagnostics,
  measureSync,
  measureAsync,
  logDiagnostic,
  installGlobalErrorHandlers,
  describeError,
} = await import("../src/lib/diagnostics.ts");
const { diffAux } = await import("../src/store/workspace/rowProtocol.ts");
const { createCloudCrdtTransport } = await import("../src/lib/cloudCrdt.ts");

function collector(sink) {
  configureDiagnostics({ sink, slowThresholdMs: 0 });
  return sink;
}

test.afterEach(() => {
  resetDiagnostics();
});

// ------------------------------------------------------------ 同步 / 异步 ----

test("measureSync：慢操作写 warn，错误写 error + stack 并原样抛出", () => {
  const lines = [];
  collector((line) => lines.push(line));
  assert.equal(measureSync("workspace.probe", () => 42, { requests: 7 }), 42);
  const boom = new Error("boom?token=SECRET");
  assert.throws(
    () => measureSync("workspace.probe", () => { throw boom; }, { url: "http://x/y?token=SECRET" }),
    (error) => error === boom,
  );
  const rows = lines.map((line) => JSON.parse(line));
  assert.equal(rows[0].level, "warn");
  assert.equal(rows[0].op, "workspace.probe");
  assert.equal(rows[0].context.requests, 7);
  assert.equal(rows[1].level, "error");
  assert.match(rows[1].message, /boom\?/);
  assert.ok(!rows[1].message.includes("SECRET"), "query string 必须脱敏");
  assert.ok(rows[1].stack, "异常必须保留 stack");
  assert.equal(rows[1].context?.url, undefined, "敏感 context 键不得落盘");
});

test("measureAsync：拒绝与耗时同样留下诊断行", async () => {
  const lines = [];
  collector((line) => lines.push(line));
  await assert.rejects(
    () => measureAsync("autosync.probe", async () => { throw new Error("sync failed"); }),
    /sync failed/,
  );
  const rows = lines.map((line) => JSON.parse(line));
  assert.equal(rows.at(-1).op, "autosync.probe");
  assert.equal(rows.at(-1).level, "error");
  assert.equal(typeof rows.at(-1).durationMs, "number");
});

test("installGlobalErrorHandlers：window.onerror / unhandledrejection 都被记录", () => {
  const lines = [];
  collector((line) => lines.push(line));
  const target = new EventTarget();
  const dispose = installGlobalErrorHandlers(target);

  const errorEvent = new Event("error");
  Object.assign(errorEvent, {
    message: "render broke",
    error: new Error("render broke"),
    lineno: 12,
    colno: 3,
  });
  target.dispatchEvent(errorEvent);
  const rejection = new Event("unhandledrejection");
  Object.assign(rejection, { reason: new Error("rejected promise") });
  target.dispatchEvent(rejection);
  dispose();

  const rows = lines.map((line) => JSON.parse(line));
  assert.deepEqual(
    rows.map((row) => row.op).sort(),
    ["unhandledrejection", "window.error"],
  );
  assert.ok(rows.every((row) => row.level === "error" && row.stack));
  assert.equal(rows.find((row) => row.op === "window.error").context.line, 12);
});

test("describeError：非 Error 抛出值也得到可用消息", () => {
  assert.deepEqual(describeError("plain"), { message: "plain" });
  assert.deepEqual(describeError(null), { message: "unknown error" });
});

// -------------------------------------------------------------- 真实创建路径 ----

test("3000 个接口时新建接口：同步完成、无异常，并留下带计数的诊断行", async () => {
  const { useWorkspace } = await import("../src/store/workspace.ts");
  const { emptyRequest } = await import("../src/lib/defaults.ts");
  const lines = [];
  collector((line) => lines.push(line));

  const requests = Array.from({ length: 3000 }, (_, index) => {
    const request = emptyRequest();
    request.name = `接口 ${index}`;
    request.updatedAt = 1000;
    request.doc = { ...request.doc, summary: "x".repeat(5000) };
    return request;
  });
  const base = useWorkspace.getState().snapshot;
  useWorkspace.setState({
    snapshot: {
      ...base,
      collections: [{ id: "c1", name: "集合", items: requests }],
      revisions: Object.fromEntries(
        Array.from({ length: 3000 }, (_, i) => [`r${i}`, [{ id: `v${i}`, at: 1, request: emptyRequest() }]]),
      ),
    },
    activeCollectionId: "c1",
    workspaceRev: 1,
    workspaceConflict: null,
    saveError: null,
  });

  const before = calls.length;
  const started = performance.now();
  useWorkspace.getState().newRequest("c1");
  const elapsed = performance.now() - started;
  assert.ok(elapsed < 500, `新建接口耗时 ${elapsed.toFixed(1)}ms，疑似 UI 卡死回归`);
  assert.equal(useWorkspace.getState().saveError, null);
  assert.equal(useWorkspace.getState().snapshot.collections[0].items.length, 3001);

  const rows = lines.map((line) => JSON.parse(line));
  const creation = rows.find((row) => row.op === "workspace.newRequest");
  const commit = rows.find((row) => row.op === "workspace.commit");
  assert.ok(creation && commit, "创建与提交都必须留下诊断行");
  assert.equal(creation.context.collections, 1);
  assert.equal(commit.context.requests, 3001);
  assert.equal(commit.context.revisions, 3000);
  assert.ok(!rows.some((row) => row.level === "error"), "正常路径不应记录 error");
  assert.equal(calls.length, before, "点击处理里不应同步等待 IPC");

  // 等 400ms 防抖保存跑完，避免定时器泄漏到别的用例。
  await new Promise((resolve) => setTimeout(resolve, 450));
  const saves = calls.slice(before).filter((call) => call.command === "save_workspace_rows");
  assert.ok(saves.length > 0, "防抖保存必须真的走到 IPC，不能空集通过");
  assert.ok(calls.slice(before).every((call) => call.command === "save_workspace_rows"));
});

// ------------------------------------------------------------- 辅助表快路径 ----

test("diffAux：辅助域引用不变时跳过全量修订扫描", () => {
  const request = { id: "r1" };
  const previous = { history: [], trash: [], revisions: { r1: [request] } };
  const unchanged = { ...previous, collections: [] };
  const empty = diffAux(previous, unchanged);
  assert.deepEqual(empty, {
    history: [], historyDeletes: [], trash: [], trashDeletes: [],
    revisions: [], revisionDeletes: [],
  });

  const changed = diffAux(previous, {
    ...previous,
    revisions: { r1: [request, { id: "r2" }] },
  });
  assert.deepEqual(changed.revisions.map((row) => row.id), ["r2"]);
});

// --------------------------------------------------------------- 同步超时 ----

test("云同步请求带超时：挂起的 fetch 不会让同步永久 busy", async () => {
  const transport = createCloudCrdtTransport(42, {
    baseUrl: "http://example.test",
    retries: 0,
    timeoutMs: 20,
    fetchFn: (_url, init) =>
      new Promise((_resolve, reject) => {
        init.signal?.addEventListener("abort", () => reject(new DOMException("aborted", "AbortError")));
      }),
  });
  const started = performance.now();
  await assert.rejects(() => transport.bootstrap(), /timed out after 20ms/);
  assert.ok(performance.now() - started < 1000, "超时必须在 1s 内生效");
});

test("诊断行是单行 JSON，message 里的换行不会伪造日志行", () => {
  const lines = [];
  collector((line) => lines.push(line));
  logDiagnostic({ level: "error", op: "workspace.probe", message: "第一行\n第二行" });
  assert.equal(lines.length, 1);
  assert.ok(!lines[0].includes("\n"));
  assert.equal(JSON.parse(lines[0]).message, "第一行\n第二行");
});

test("logDiagnostic：直接传入的 message / stack 也必须脱敏", () => {
  const lines = [];
  collector((line) => lines.push(line));
  logDiagnostic({
    level: "error",
    op: "react.render",
    message: "load http://example.test/api?token=SUPERSECRET123 failed",
    stack:
      "Error: load http://example.test/api?token=SUPERSECRET123\n" +
      "    at Foo (http://example.test/app.js?key=ANOTHERSECRET:1:2)",
  });
  const line = lines[0];
  assert.ok(!line.includes("SUPERSECRET123"), "message 里的 query token 必须脱敏");
  assert.ok(!line.includes("ANOTHERSECRET"), "stack 里的 query token 必须脱敏");
});

test("logDiagnostic：各文本上限按 Unicode 字符计数，不拆 emoji 代理对", () => {
  const lines = [];
  collector((line) => lines.push(line));
  const op = `${".".repeat(119)}😀x`;
  const contextValue = `${".".repeat(199)}😀x`;
  const message = `${".".repeat(4095)}😀`;
  logDiagnostic({
    level: "error",
    op,
    message,
    context: { detail: contextValue },
  });
  const row = JSON.parse(lines[0]);
  for (const value of [row.op, row.message, row.context.detail]) {
    assert.equal(
      Array.from(value).some((char) => {
        const code = char.codePointAt(0);
        return code >= 0xd800 && code <= 0xdfff;
      }),
      false,
      "落盘文本不能包含孤立代理项",
    );
  }
  assert.equal(row.op, `${".".repeat(119)}😀`);
  assert.equal(row.context.detail, `${".".repeat(199)}😀`);
  assert.equal(row.message, message);
});

test("recordIpcError：原始后端错误里的 query token 也必须脱敏", async () => {
  const { api } = await import("../src/lib/api.ts");
  const hadWindow = "window" in globalThis;
  const originalWindow = globalThis.window;
  const original = globalThis.__TAURI_INTERNALS__.invoke;
  globalThis.window = globalThis;
  const entries = [];
  globalThis.__TAURI_INTERNALS__.invoke = async (command, args) => {
    if (command === "append_error_log") {
      entries.push(args.entry);
      return "/tmp/errors.log";
    }
    throw new Error("sql failed at http://example.test/api?token=IPCSECRET123");
  };
  try {
    await assert.rejects(() => api.saveWorkspaceRows({ rows: {} }, { expectedRev: 1 }));
  } finally {
    globalThis.__TAURI_INTERNALS__.invoke = original;
    if (hadWindow) globalThis.window = originalWindow;
    else delete globalThis.window;
  }
  assert.ok(entries.length > 0, "必须留下一条 IPC 错误日志");
  assert.ok(!entries.join("\n").includes("IPCSECRET123"), "raw / stack 里的 token 必须脱敏");
});

test("recordIpcError：4096 字诊断上限按 Unicode 字符计数，不拆 emoji", async () => {
  const { api } = await import("../src/lib/api.ts");
  const hadWindow = "window" in globalThis;
  const originalWindow = globalThis.window;
  const original = globalThis.__TAURI_INTERNALS__.invoke;
  const cause = new Error(`${"x".repeat(4095)}😀`);
  const entries = [];
  globalThis.window = globalThis;
  globalThis.__TAURI_INTERNALS__.invoke = async (command, args) => {
    if (command === "append_error_log") {
      entries.push(args.entry);
      return "/tmp/errors.log";
    }
    throw cause;
  };
  try {
    await assert.rejects(() => api.saveWorkspaceRows({ rows: {} }, { expectedRev: 1 }));
  } finally {
    globalThis.__TAURI_INTERNALS__.invoke = original;
    if (hadWindow) globalThis.window = originalWindow;
    else delete globalThis.window;
  }
  const entry = JSON.parse(entries.at(-1));
  assert.equal(entry.raw, cause.message);
  assert.equal(
    Array.from(entries.at(-1)).some((char) => {
      const code = char.codePointAt(0);
      return code >= 0xd800 && code <= 0xdfff;
    }),
    false,
  );
});
