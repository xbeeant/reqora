import assert from "node:assert/strict";
import test from "node:test";

import { normalizeRequest, normalizeSnapshot } from "../src/lib/defaults.ts";
import { variablesFrom } from "../src/lib/template.ts";

test("normalizeSnapshot replaces wrong container types with empty collections", () => {
  const snapshot = normalizeSnapshot({
    version: 1,
    collections: { broken: true },
    environments: "broken",
    history: 42,
    cases: null,
    scenarios: { steps: [] },
    trash: "broken",
    mcpServers: false,
    dataModels: {},
    suites: "broken",
    scriptLibrary: {},
    codeTemplates: null,
    dbConnections: "broken",
  });

  for (const key of [
    "collections",
    "environments",
    "history",
    "cases",
    "scenarios",
    "trash",
    "mcpServers",
    "dataModels",
    "suites",
    "scriptLibrary",
    "codeTemplates",
    "dbConnections",
  ]) {
    assert.ok(Array.isArray(snapshot[key]), `${key} must be normalized to an array`);
  }
});

test("normalizeSnapshot drops corrupt records instead of crashing on their fields", () => {
  const snapshot = normalizeSnapshot({
    version: 1,
    collections: [
      null,
      { id: "c1", name: "ok", items: [null, { id: "r1", name: "保留", method: "GET", url: "/ok" }] },
      "bad",
    ],
    environments: [null, { id: "e1", name: "env", variables: "bad", headers: {} }],
    history: [null, { id: "h1", at: 1, request: null }],
    cases: [null, { id: "case1", name: "bad row", group: "其他", request: null }],
    scenarios: [
      null,
      {
        id: "s1",
        name: "scenario",
        steps: [null, { id: "step1", name: "step" }],
      },
    ],
    trash: [null, { id: "bad-trash", payload: "bad" }],
    mcpServers: [null, { name: "mcp" }],
    dataModels: [null, { id: "dm1" }],
    suites: [null, { id: "suite1", items: { not: "an array" } }],
    scriptLibrary: [null, { id: "snippet1" }],
    codeTemplates: [null, { id: "template1" }],
    dbConnections: [null, { id: "db1", name: "db", url: "postgres://local" }],
  });

  assert.deepEqual(snapshot.collections.map((item) => item.id), ["c1"]);
  assert.deepEqual(snapshot.collections[0].items.map((item) => item.id), ["r1"]);
  assert.deepEqual(snapshot.environments.map((item) => item.id), ["e1"]);
  assert.deepEqual(snapshot.environments[0].variables, []);
  assert.deepEqual(snapshot.environments[0].headers, []);
  assert.deepEqual(snapshot.history.map((item) => item.id), ["h1"]);
  assert.equal(snapshot.history[0].request.method, "GET");
  assert.deepEqual(snapshot.cases.map((item) => item.id), ["case1"]);
  assert.equal(snapshot.cases[0].request.method, "GET");
  assert.deepEqual(snapshot.scenarios.map((item) => item.id), ["s1"]);
  assert.deepEqual(snapshot.scenarios[0].steps.map((item) => item.id), ["step1"]);
  assert.deepEqual(snapshot.trash, []);
  assert.deepEqual(snapshot.mcpServers.map((item) => item.name), ["mcp"]);
  assert.deepEqual(snapshot.dataModels.map((item) => item.id), ["dm1"]);
  assert.deepEqual(snapshot.suites.map((item) => item.id), ["suite1"]);
  assert.deepEqual(snapshot.suites[0].items, []);
  assert.deepEqual(snapshot.scriptLibrary.map((item) => item.id), ["snippet1"]);
  assert.deepEqual(snapshot.codeTemplates.map((item) => item.id), ["template1"]);
  assert.deepEqual(snapshot.dbConnections.map((item) => item.id), ["db1"]);
});

test("normalizeSnapshot treats a non-object root as an empty workspace", () => {
  for (const corrupt of [null, [], "bad", 7]) {
    const snapshot = normalizeSnapshot(corrupt);
    assert.deepEqual(snapshot.collections, []);
    assert.deepEqual(snapshot.environments, []);
    assert.deepEqual(snapshot.settings.sseMerge !== undefined, true);
  }
});

test("normalize recovery repairs malformed nested key/value rows", () => {
  const request = normalizeRequest({
    auth: [],
    assertions: [
      null,
      "bad",
      { id: "bad-fields", source: "unknown", op: "wat", value: 7 },
    ],
    headers: [null, { key: 5, value: 7 }, { key: "X-Ok", value: "yes" }],
    query: [null, "bad", { key: "page", value: 2 }],
    body: {
      type: "formData",
      items: [null, { key: "file", value: "chosen" }],
    },
  });
  assert.deepEqual(
    request.headers.map((row) => [row.key, row.value]),
    [
      ["", ""],
      ["X-Ok", "yes"],
    ],
  );
  assert.deepEqual(request.query.map((row) => [row.key, row.value]), [["page", ""]]);
  assert.deepEqual(request.body.items.map((row) => [row.key, row.value]), [["file", "chosen"]]);
  assert.deepEqual(request.auth, { type: "none" });
  assert.deepEqual(request.assertions, [
    {
      id: "bad-fields",
      enabled: true,
      name: "",
      source: "status",
      path: "$",
      op: "eq",
      value: "",
    },
  ]);

  const snapshot = normalizeSnapshot({
    version: 1,
    environments: [
      {
        id: "env",
        name: "env",
        variables: [null, { key: 5, value: 7 }, { key: "base", value: "https://a" }],
        headers: [null, { key: "X-Env", value: "yes" }],
        initialVariables: [null, { key: "seed", value: "1" }],
      },
    ],
  });
  const environment = snapshot.environments[0];
  assert.doesNotThrow(() => variablesFrom(environment.variables));
  assert.deepEqual(variablesFrom(environment.variables), { base: "https://a" });
  assert.deepEqual(environment.headers.map((row) => [row.key, row.value]), [["X-Env", "yes"]]);
  assert.deepEqual(
    environment.initialVariables.map((row) => [row.key, row.value]),
    [["seed", "1"]],
  );
});

test("normalizeSnapshot repairs scalar and folder types that tree helpers assume", async () => {
  const { createFolderInTree } = await import("../src/lib/collectionTree.ts");
  const snapshot = normalizeSnapshot({
    version: 1,
    collections: [
      {
        id: "c",
        name: "x",
        folders: 42,
        items: [
          {
            id: "r",
            name: 4,
            folder: 9,
            method: 7,
            url: {},
            description: [],
            preScript: 1,
            postScript: {},
            httpVersion: 2,
          },
        ],
      },
    ],
  });

  const collection = snapshot.collections[0];
  assert.deepEqual(collection.folders, []);
  const item = collection.items[0];
  assert.equal(item.id, "r");
  assert.equal(item.name, "未命名请求");
  assert.equal(item.folder, "");
  assert.equal(item.method, "GET");
  assert.equal(item.url, "");
  assert.equal(item.description, "");
  assert.equal(item.preScript, "");
  assert.equal(item.postScript, "");
  assert.equal(item.httpVersion, "auto");

  // These paths used to throw on the malformed scalar/container values.
  assert.doesNotThrow(() => createFolderInTree(snapshot.collections, "c", "a/b"));
  assert.doesNotThrow(() => item.folder.trim());
});

test("normalizeSnapshot canonicalises explicit folder paths", () => {
  const snapshot = normalizeSnapshot({
    version: 1,
    collections: [
      {
        id: "c",
        name: "x",
        folders: [" a / b ", "a/b", "", 7, "c//d", "c/d"],
      },
    ],
  });
  assert.deepEqual(snapshot.collections[0].folders, ["a/b", "c/d"]);
});
