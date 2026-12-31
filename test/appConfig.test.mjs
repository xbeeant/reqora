import assert from "node:assert/strict";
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

const { __testResetAppConfig, getCollab, getMcpExpose, getSyncModes, peekSyncMode } =
  await import("../src/lib/appConfig.ts");

const STORAGE_KEY = "reqora.appConfig.v1";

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
