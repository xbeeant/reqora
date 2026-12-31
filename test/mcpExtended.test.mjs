import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { closeEngine } from "../bin/engineClient.mjs";
import { createMcpServer, maskValue, truncate } from "../bin/mcpServer.mjs";
import { WorkspaceStore } from "../bin/workspaceStore.mjs";
import { MCP_TOOL_SUMMARY, MCP_WRITE_TOOL_NAMES } from "../src/lib/mcpToolCatalog.ts";

const SCHEMA = `
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE entity (
  id TEXT PRIMARY KEY, kind TEXT NOT NULL, parent_id TEXT,
  folder_path TEXT NOT NULL DEFAULT '', name TEXT NOT NULL,
  method TEXT, url TEXT, protocol TEXT, auth TEXT,
  position INTEGER NOT NULL DEFAULT 0, enabled INTEGER NOT NULL DEFAULT 1,
  case_group TEXT, sub_kind TEXT, updated_at INTEGER NOT NULL DEFAULT 0,
  deleted INTEGER NOT NULL DEFAULT 0, data TEXT NOT NULL DEFAULT '{}',
  rev INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE history (id TEXT PRIMARY KEY, at INTEGER NOT NULL, data TEXT NOT NULL);
CREATE TABLE trash (id TEXT PRIMARY KEY, deleted_at INTEGER NOT NULL, data TEXT NOT NULL);
CREATE TABLE request_revision (
  request_id TEXT NOT NULL, id TEXT NOT NULL, at INTEGER NOT NULL,
  data TEXT NOT NULL, PRIMARY KEY (request_id, id)
);
`;

async function makeServer() {
  const dir = mkdtempSync(join(tmpdir(), "reqora-mcp-ext-"));
  const { DatabaseSync } = await import("node:sqlite");
  const db = new DatabaseSync(join(dir, "workspace.db"));
  db.exec(SCHEMA);
  db.prepare("INSERT INTO meta (key, value) VALUES ('settings', ?)").run(JSON.stringify({ timeoutSecs: 5 }));
  db.prepare("INSERT INTO meta (key, value) VALUES ('seeded', '1')").run();
  const put = db.prepare(`INSERT INTO entity (id, kind, parent_id, folder_path, name, method, url, protocol, position, data) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`);
  put.run("col-1", "folder", null, "", "用户接口", null, null, null, 0, "{}");
  put.run("req-1", "request", "col-1", "auth", "登录", "POST", "https://example.com/login", "http", 0, JSON.stringify({ id: "req-1", name: "登录", method: "POST", url: "https://example.com/login", folder: "auth", headers: [], query: [] }));
  put.run("env-1", "environment", null, "", "本地", null, null, null, 0, JSON.stringify({ id: "env-1", name: "本地", variables: [{ id: "v1", key: "token", value: "supersecret", enabled: true, secret: true }] }));
  db.close();
  const store = new WorkspaceStore({ kind: "sqlite", dir, projectId: "test", projectName: "测试" }, { allowWrite: true });
  const server = createMcpServer({ store, allowWrite: true });
  return { store, server };
}

async function rpc(server, method, params) {
  const response = await server.handle({ jsonrpc: "2.0", id: 1, method, params });
  return response?.result;
}

async function call(server, name, args) {
  const result = await rpc(server, "tools/call", { name, arguments: args });
  assert.ok(result, `${name} 没有返回`);
  const text = result.content?.[0]?.text ?? "";
  if (result.isError) return { isError: true, error: text };
  return JSON.parse(text);
}

test("extended catalog counts match registered tools", async () => {
  const { server } = await makeServer();
  const { tools } = await rpc(server, "tools/list", {});
  assert.equal(tools.length, MCP_TOOL_SUMMARY.total);
  assert.equal(tools.filter((tool) => !tool.annotations.readOnlyHint).length, MCP_TOOL_SUMMARY.write);
  for (const name of MCP_WRITE_TOOL_NAMES) {
    assert.ok(tools.some((tool) => tool.name === name), `missing write tool ${name}`);
  }
});

test("list_collections exposes folders and requests", async () => {
  const { server } = await makeServer();
  const result = await call(server, "reqora_list_collections", {});
  assert.equal(result.items.length, 1);
  assert.equal(result.items[0].name, "用户接口");
  assert.ok(result.items[0].folders.includes("auth"));
  assert.equal(result.items[0].requests[0].method, "POST");
});

test("get_environment masks private variables", async () => {
  const { server } = await makeServer();
  const result = await call(server, "reqora_get_environment", { ref: "本地", revealSecrets: true });
  assert.equal(result.name, "本地");
  assert.equal(result.variables[0].value, "***");
  assert.equal(result.variables[0].private, true);
});

test("preview_import parses curl without writing", async () => {
  const { server } = await makeServer();
  const result = await call(server, "reqora_preview_import", {
    content: "curl -X POST https://example.com/api -H 'Content-Type: application/json' -d '{\"a\":1}'",
  });
  assert.equal(result.format, "curl");
  assert.ok(result.requestCount >= 1);
});

test("generate_code produces curl for a saved request", async () => {
  const { server } = await makeServer();
  const result = await call(server, "reqora_generate_code", { ref: "登录", language: "curl" });
  assert.match(result.code, /curl -X POST/);
  assert.match(result.code, /example\.com\/login/);
});

test("run_collection executes saved requests without writing", async () => {
  const { server } = await makeServer();
  const originalFetch = globalThis.fetch;
  const originalEngine = process.env.REQORA_ENGINE;
  // 显式强制 Node fetch：本机构建过 reqora-send 时，auto 模式会走 Rust sidecar，
  // 绕过下面的 fetch mock 去请求真实 example.com，导致本用例偶发失败。
  // 进程级 engine 单例可能已在前序用例里创建，先关闭再按新偏好重建。
  closeEngine();
  process.env.REQORA_ENGINE = "node";
  globalThis.fetch = async () => ({
    ok: true,
    status: 200,
    headers: new Headers({ "content-type": "application/json" }),
    text: async () => "{}",
    arrayBuffer: async () => new ArrayBuffer(0),
  });
  try {
    const result = await call(server, "reqora_run_collection", { collection: "用户接口", delayMs: 0 });
    assert.equal(result.steps.length, 1);
    assert.equal(result.steps[0].requestId, "req-1");
    assert.equal(result.passed, 1);
  } finally {
    globalThis.fetch = originalFetch;
    if (originalEngine === undefined) delete process.env.REQORA_ENGINE;
    else process.env.REQORA_ENGINE = originalEngine;
    closeEngine();
  }
});

test("create_collection / add_environment / rename / delete round-trip", async () => {
  const { server, store } = await makeServer();
  const collection = await call(server, "reqora_create_collection", { name: "订单", folders: ["订单/列表"] });
  assert.equal(collection.collection.name, "订单");
  const env = await call(server, "reqora_add_environment", { name: "测试", variables: { api: "https://api" } });
  assert.equal(env.environment.name, "测试");
  const renamed = await call(server, "reqora_rename_entity", { id: env.environment.id, name: "测试环境" });
  assert.equal(renamed.kind, "environment");
  const deleted = await call(server, "reqora_delete_entity", { id: collection.collection.id });
  assert.equal(deleted.deleted, true);
  const snapshot = await store.readSnapshot();
  assert.ok(!snapshot.collections.some((item) => item.id === collection.collection.id));
  assert.ok(snapshot.environments.some((item) => item.name === "测试环境"));
});

test("write tools are rejected without allow-write", async () => {
  const dir = mkdtempSync(join(tmpdir(), "reqora-mcp-ro-"));
  const { DatabaseSync } = await import("node:sqlite");
  const db = new DatabaseSync(join(dir, "workspace.db"));
  db.exec(SCHEMA);
  db.close();
  const store = new WorkspaceStore({ kind: "sqlite", dir, projectId: "test", projectName: "测试" }, { allowWrite: false });
  const server = createMcpServer({ store, allowWrite: false });
  const result = await call(server, "reqora_create_collection", { name: "x" });
  assert.equal(result.isError, true);
});

test("MCP body limits and secret masks keep emoji intact", () => {
  const secret = "🔑🔐secret-😀";
  const masked = maskValue(secret, false);
  assert.equal(masked, "🔑🔐s***-😀");
  assert.equal(
    Array.from(masked).some((char) => {
      const code = char.codePointAt(0);
      return code >= 0xd800 && code <= 0xdfff;
    }),
    false,
  );

  const body = `${"a".repeat(3)}😀tail`;
  const clipped = truncate(body, 4);
  assert.deepEqual(clipped, { body: `${"a".repeat(3)}😀`, truncated: true });
  assert.deepEqual(truncate(`${"a".repeat(3)}😀`, 4), {
    body: `${"a".repeat(3)}😀`,
    truncated: false,
  });
});
