import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const data = new Map();
globalThis.localStorage = {
  get length() {
    return data.size;
  },
  clear: () => data.clear(),
  getItem: (key) => data.get(key) ?? null,
  key: (index) => [...data.keys()][index] ?? null,
  removeItem: (key) => data.delete(key),
  setItem: (key, value) => data.set(key, String(value)),
};

const {
  __testResetAppConfig,
  getCollab,
  getDocSiteBase,
  getLayout,
  getMcpExpose,
  getSideView,
  getSyncModes,
  peekDocSiteBase,
  peekLayout,
  peekMcpExpose,
  peekSideView,
  peekSyncMode,
  setDocSiteBase,
  setLayout,
  setMcpExpose,
  setSideView,
  setSyncModeFor,
} = await import("../src/lib/appConfig.ts");

const STORAGE_KEY = "reqora.appConfig.v1";
const source = (relative) =>
  readFileSync(new URL(relative, import.meta.url), "utf8");

function load(raw) {
  data.clear();
  data.set(STORAGE_KEY, typeof raw === "string" ? raw : JSON.stringify(raw));
  __testResetAppConfig();
}

test("corrupt JSON falls back to clean defaults", async () => {
  load("{not-json");
  assert.equal(await getCollab(), null);
  assert.deepEqual(await getMcpExpose(), {});
  assert.deepEqual(await getSyncModes(), {});
  assert.deepEqual(peekSyncMode("p1"), { mode: "server" });
});

test("partially wrong field types are removed instead of flowing into workspace state", async () => {
  load({
    version: 1,
    collab: {
      baseUrl: 42,
      user: "not-a-user",
      projects: {
        valid: { id: 7, name: "Seven", slug: "seven" },
        invalid: { id: -1, name: "Bad", slug: "bad" },
      },
      lastImport: { at: "yesterday" },
      lastImportError: false,
    },
    mcpExpose: {
      command: 12,
      args: ["--bad"],
      allowWrite: "yes",
      revealSecrets: true,
      environment: {},
      client: "vscode",
    },
    syncModes: {
      p1: { mode: "bogus", gitDir: 99, gitAutoPull: "yes" },
      p2: { mode: "git", gitDir: "/tmp/repo", gitAutoPull: false, convertedFrom: "weird" },
    },
  });

  assert.deepEqual(await getCollab(), {
    baseUrl: "",
    user: null,
    projects: { valid: { id: 7, name: "Seven", slug: "seven" } },
    lastImport: null,
    lastImportError: null,
  });
  assert.deepEqual(await getMcpExpose(), {
    revealSecrets: true,
    client: "vscode",
  });
  assert.deepEqual(await getSyncModes(), {
    p1: { mode: "server" },
    p2: { mode: "git", gitDir: "/tmp/repo", gitAutoPull: false },
  });
  assert.deepEqual(peekSyncMode("p1"), { mode: "server" });
});

test("legacy collaboration migration drops malformed user and import records", async () => {
  load({ version: 1 });
  data.set(
    "reqora.cloudConnection.v1",
    JSON.stringify({
      baseUrl: "https://collab.example.test",
      user: "not-a-user",
      projects: {
        valid: { id: 3, name: "Three", slug: "three" },
        invalid: { id: Number.NaN, name: "Bad", slug: "bad" },
      },
      lastImport: { at: "yesterday", version: 2, projectId: 3 },
      lastImportError: false,
    }),
  );
  __testResetAppConfig();

  assert.deepEqual(await getCollab(), {
    baseUrl: "https://collab.example.test",
    user: null,
    projects: { valid: { id: 3, name: "Three", slug: "three" } },
    lastImport: null,
    lastImportError: null,
  });
});

test("sanitized maps preserve dangerous JSON keys as ordinary data", async () => {
  load(
    JSON.stringify({
      version: 1,
      collab: {
        projects: JSON.parse(
          '{"__proto__":{"id":8,"name":"Eight","slug":"eight"},' +
            '"constructor":{"id":9,"name":"Nine","slug":"nine"}}',
        ),
      },
      syncModes: JSON.parse(
        '{"__proto__":{"mode":"git","gitDir":"/tmp/two"},' +
          '"constructor":{"mode":"local"}}',
      ),
    }),
  );

  const collab = await getCollab();
  assert.equal(Object.hasOwn(collab.projects, "__proto__"), true);
  assert.equal(Object.getOwnPropertyDescriptor(collab.projects, "__proto__").value.id, 8);
  assert.equal(Object.getPrototypeOf(collab.projects), Object.prototype);
  const modes = await getSyncModes();
  assert.equal(Object.hasOwn(modes, "__proto__"), true);
  assert.deepEqual(Object.getOwnPropertyDescriptor(modes, "__proto__").value, {
    mode: "git",
    gitDir: "/tmp/two",
  });
  assert.equal(Object.getPrototypeOf(modes), Object.prototype);
});

test("legacy UI and MCP preferences migrate into the unified document", async () => {
  load({ version: 1 });
  data.set("reqora.docSiteBase", "https://docs.example.test/?theme=dark");
  data.set("reqora.sideView", "history");
  data.set("reqora.layout", "stacked");
  data.set("reqora.mcp.expose.command", "bun");
  data.set("reqora.mcp.expose.args", "run mcp");
  data.set("reqora.mcp.expose.write", "1");
  data.set("reqora.mcp.expose.secrets", "1");
  data.set("reqora.mcp.expose.env", "staging");
  data.set("reqora.mcp.expose.client", "vscode");
  __testResetAppConfig();

  assert.equal(await getDocSiteBase(), "https://docs.example.test/?theme=dark");
  assert.equal(await getSideView(), "history");
  assert.equal(await getLayout(), "stacked");
  assert.deepEqual(await getMcpExpose(), {
    command: "bun",
    args: "run mcp",
    allowWrite: true,
    revealSecrets: true,
    environment: "staging",
    client: "vscode",
  });
  assert.equal(peekDocSiteBase(), "https://docs.example.test/?theme=dark");
  assert.equal(peekSideView(), "history");
  assert.equal(peekLayout(), "stacked");
  assert.equal(peekMcpExpose().client, "vscode");

  for (const key of [
    "reqora.docSiteBase",
    "reqora.sideView",
    "reqora.layout",
    "reqora.mcp.expose.command",
    "reqora.mcp.expose.args",
    "reqora.mcp.expose.write",
    "reqora.mcp.expose.secrets",
    "reqora.mcp.expose.env",
    "reqora.mcp.expose.client",
  ]) {
    assert.equal(data.has(key), false, `${key} should be removed after migration`);
  }
  const saved = JSON.parse(data.get(STORAGE_KEY));
  assert.equal(saved.sideView, "history");
  assert.equal(saved.layout, "stacked");
  assert.equal(saved.docSiteBase, "https://docs.example.test/?theme=dark");
  assert.equal(saved.mcpExpose.client, "vscode");
});

test("configuration writers persist only to the unified document", async () => {
  load({ version: 1 });
  await setDocSiteBase("https://docs.example.test");
  await setSideView("scenarios");
  await setLayout("stacked");
  await setMcpExpose({
    command: "bun",
    args: "run mcp",
    allowWrite: true,
    revealSecrets: false,
    environment: "",
    client: "cursor",
  });

  assert.equal(peekDocSiteBase(), "https://docs.example.test");
  assert.equal(peekSideView(), "scenarios");
  assert.equal(peekLayout(), "stacked");
  assert.equal(peekMcpExpose().client, "cursor");
  assert.equal(data.has("reqora.docSiteBase"), false);
  assert.equal(data.has("reqora.sideView"), false);
  assert.equal(data.has("reqora.layout"), false);
  assert.equal(data.has("reqora.mcp.expose.client"), false);
  assert.equal(JSON.parse(data.get(STORAGE_KEY)).sideView, "scenarios");
});

test("concurrent configuration sections serialize without lost updates", async () => {
  load({ version: 1 });
  await Promise.all([
    setDocSiteBase("https://docs.example.test"),
    setSideView("history"),
    setLayout("split"),
    setMcpExpose({ client: "vscode", allowWrite: true }),
    setSyncModeFor("p1", { mode: "git", gitDir: "/tmp/repo" }),
  ]);

  const saved = JSON.parse(data.get(STORAGE_KEY));
  assert.equal(saved.docSiteBase, "https://docs.example.test");
  assert.equal(saved.sideView, "history");
  assert.equal(saved.layout, "split");
  assert.deepEqual(saved.mcpExpose, { client: "vscode", allowWrite: true });
  assert.deepEqual(saved.syncModes.p1, { mode: "git", gitDir: "/tmp/repo" });
});

test("migration never rolls unified values back to stale legacy keys", async () => {
  load({
    version: 1,
    docSiteBase: "https://new.example.test",
    sideView: "history",
    layout: "split",
    mcpExpose: { client: "cursor" },
  });
  data.set("reqora.docSiteBase", "https://old.example.test");
  data.set("reqora.sideView", "apis");
  data.set("reqora.layout", "stacked");
  data.set("reqora.mcp.expose.client", "vscode");
  __testResetAppConfig();

  assert.equal(await getDocSiteBase(), "https://new.example.test");
  assert.equal(await getSideView(), "history");
  assert.equal(await getLayout(), "split");
  assert.equal((await getMcpExpose()).client, "cursor");
  assert.equal(data.has("reqora.docSiteBase"), false, "legacy docSiteBase key must be cleaned up");
  assert.equal(data.has("reqora.sideView"), false, "legacy sideView key must be cleaned up");
  assert.equal(data.has("reqora.layout"), false, "legacy layout key must be cleaned up");
  assert.equal(data.has("reqora.mcp.expose.client"), false, "legacy mcpExpose keys must be cleaned up");
});

test("legacy mcpExpose keys fill only the fields missing from the unified config", async () => {
  load({ version: 1, mcpExpose: { client: "cursor" } });
  data.set("reqora.mcp.expose.command", "bun");
  data.set("reqora.mcp.expose.args", "run mcp");
  data.set("reqora.mcp.expose.write", "1");
  data.set("reqora.mcp.expose.client", "vscode");
  __testResetAppConfig();

  assert.deepEqual(await getMcpExpose(), {
    command: "bun",
    args: "run mcp",
    allowWrite: true,
    client: "cursor",
  });
  const saved = JSON.parse(data.get(STORAGE_KEY));
  assert.equal(saved.mcpExpose.command, "bun");
  assert.equal(data.has("reqora.mcp.expose.command"), false);
});

test("a storage that throws during startup falls back without blocking app boot", async () => {
  const originalGetItem = globalThis.localStorage.getItem;
  globalThis.localStorage.getItem = () => {
    throw new Error("storage denied");
  };
  try {
    data.clear();
    __testResetAppConfig();
    assert.equal(await getSideView(), null);
    assert.equal(peekLayout(), null);
    assert.deepEqual(await getMcpExpose(), {});
  } finally {
    globalThis.localStorage.getItem = originalGetItem;
  }
});

test("a failed migration write keeps the legacy keys so the next startup retries", async () => {
  data.clear();
  data.set("reqora.layout", "stacked");
  __testResetAppConfig();

  const originalSetItem = globalThis.localStorage.setItem;
  globalThis.localStorage.setItem = (key, value) => {
    if (key === STORAGE_KEY) throw new Error("quota exceeded");
    originalSetItem(key, value);
  };
  try {
    // Migration succeeds in memory, but the unified write fails.
    assert.equal(await getLayout(), "stacked");
    assert.equal(data.has(STORAGE_KEY), false);
    assert.equal(
      data.get("reqora.layout"),
      "stacked",
      "legacy key must survive a failed unified write",
    );
  } finally {
    globalThis.localStorage.setItem = originalSetItem;
  }

  // Restart after storage recovers: the kept legacy key is migrated and the
  // value is no longer lost.
  __testResetAppConfig();
  assert.equal(await getLayout(), "stacked");
  assert.equal(data.has("reqora.layout"), false);
  assert.equal(JSON.parse(data.get(STORAGE_KEY)).layout, "stacked");
});

test("UI configuration consumers use the unified document instead of legacy keys", () => {
  assert.doesNotMatch(source("../src/App.tsx"), /reqora\.sideView/);
  assert.doesNotMatch(source("../src/components/RequestDetail.tsx"), /reqora\.layout/);
  assert.doesNotMatch(source("../src/components/DocShareModal.tsx"), /reqora\.docSiteBase/);
  assert.doesNotMatch(
    source("../src/components/McpExposePanel.tsx"),
    /reqora\.mcp\.expose\./,
  );
  assert.match(
    source("../src/store/workspace/slices/core.ts"),
    /await ensureAppConfigLoaded\(\)/,
  );
});
