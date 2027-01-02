/**
 * Unified variable scopes: global < folder (root → leaf) < collection <
 * environment < iteration/data < local. Verified at the pure resolver boundary
 * shared by the desktop UI, CLI and MCP delivery paths.
 */
import assert from "node:assert/strict";
import test from "node:test";

import {
  VARIABLE_SCOPE_PRECEDENCE,
  folderPathChain,
  locateRequestScope,
  resolveScopedVariables,
} from "../src/lib/variableScopes.ts";
import { collectVariableSuggestions } from "../src/lib/variables.ts";

const kv = (key, value, extra = {}) => ({ id: `id-${key}`, key, value, enabled: true, ...extra });

function snapshot(extra = {}) {
  return {
    globals: [kv("host", "global"), kv("shared", "global"), kv("onlyGlobal", "g")],
    localVariables: [kv("localOnly", "l")],
    collections: [
      {
        id: "col-1",
        name: "集合",
        variables: [kv("shared", "collection"), kv("host", "collection"), kv("colOnly", "c")],
        folderConfigs: {
          "父": { variables: [kv("host", "folder-parent"), kv("folderOnly", "fp")] },
          "父/子": { variables: [kv("host", "folder-child"), kv("childOnly", "fc")] },
        },
        items: [
          { id: "req-1", name: "请求", method: "GET", url: "", folder: "父/子" },
          { id: "req-root", name: "根请求", method: "GET", url: "", folder: "" },
        ],
      },
    ],
    environments: [
      {
        id: "env-1",
        name: "测试",
        variables: [kv("host", "environment"), kv("envOnly", "e")],
      },
      { id: "env-2", name: "生产", variables: [kv("host", "prod")] },
    ],
    activeEnvironmentId: "env-1",
    cases: [],
    ...extra,
  };
}

test("scope precedence matches Postman/Apifox: local > data > env > collection > folder > global", () => {
  assert.deepEqual(VARIABLE_SCOPE_PRECEDENCE, [
    "global",
    "folder",
    "collection",
    "environment",
    "data",
    "local",
  ]);
  const snap = snapshot();
  const request = snap.collections[0].items[0];

  // Lowest wins chain: each higher layer overrides the previous one.
  const base = resolveScopedVariables({ snapshot: snap, request, environment: null });
  assert.equal(base.variables.host, "collection");
  assert.equal(base.variables.folderOnly, "fp");
  assert.equal(base.variables.childOnly, "fc");
  assert.equal(base.variables.onlyGlobal, "g");

  const withEnv = resolveScopedVariables({ snapshot: snap, request });
  assert.equal(withEnv.variables.host, "environment");
  assert.equal(withEnv.variables.envOnly, "e");

  const withData = resolveScopedVariables({ snapshot: snap, request, data: { host: "data" } });
  assert.equal(withData.variables.host, "data");

  const withLocal = resolveScopedVariables({
    snapshot: snap,
    request,
    data: { host: "data" },
    local: { host: "request-local" },
  });
  assert.equal(withLocal.variables.host, "request-local");

  const sessionLocal = resolveScopedVariables({
    snapshot: { ...snap, localVariables: [...snap.localVariables, kv("host", "session")] },
    request,
    data: { host: "data" },
  });
  assert.equal(sessionLocal.variables.host, "session");
  assert.equal(sessionLocal.variables.localOnly, "l");
});

test("deeper folders override parent folders, collection still overrides folders", () => {
  const snap = snapshot();
  const request = snap.collections[0].items[0];
  const resolved = resolveScopedVariables({ snapshot: snap, request, environment: null });
  assert.equal(resolved.variables.host, "collection");
  assert.equal(
    resolved.sources.find((source) => source.key === "host")?.scope,
    "collection",
  );

  // Without a collection top-level value, the deepest folder wins over its parent.
  const collection = {
    ...snap.collections[0],
    variables: snap.collections[0].variables.filter((row) => row.key !== "host"),
  };
  const deep = resolveScopedVariables({
    snapshot: { ...snap, collections: [collection] },
    request,
    environment: null,
  });
  assert.equal(deep.variables.host, "folder-child");
  assert.equal(deep.sources.find((source) => source.key === "host")?.scope, "folder");
  assert.deepEqual(deep.folderChain, ["父", "父/子"]);
});

test("folder path chains are normalized and tolerate extra separators", () => {
  assert.deepEqual(folderPathChain(" 用户 / 订单 / 列表 "), ["用户", "用户/订单", "用户/订单/列表"]);
  assert.deepEqual(folderPathChain(""), []);
  assert.deepEqual(folderPathChain(undefined), []);
});

test("disabled and blank rows never contribute; a disabled override falls back", () => {
  const snap = snapshot();
  snap.globals = [kv("keep", "global")];
  snap.collections[0].variables = [
    kv("keep", "collection"),
    kv("disabled", "collection", { enabled: false }),
    kv("   ", "blank"),
  ];
  snap.environments[0].variables = [kv("keep", "env", { enabled: false })];
  const resolved = resolveScopedVariables({
    snapshot: snap,
    request: snap.collections[0].items[0],
  });
  assert.equal(resolved.variables.keep, "collection");
  assert.equal(resolved.variables.disabled, undefined);
  assert.equal(Object.hasOwn(resolved.variables, ""), false);
});

test("secret rows resolve for substitution but are flagged in source metadata", () => {
  const snap = snapshot();
  snap.globals = [kv("token", "s3cret", { secret: true })];
  const resolved = resolveScopedVariables({ snapshot: snap, request: null });
  assert.equal(resolved.variables.token, "s3cret");
  const source = resolved.sources.find((item) => item.key === "token");
  assert.equal(source?.secret, true);
  assert.equal(source?.scope, "global");
});

test("cases and scenario copies resolve scopes through the owner interface", () => {
  const snap = snapshot({
    localVariables: [kv("localOnly", "l")],
    cases: [
      {
        id: "case-1",
        requestId: "req-1",
        group: "回归",
        name: "用例",
        enabled: true,
        request: { id: "req-copy-1", name: "副本", method: "GET", url: "", folder: "" },
      },
    ],
  });
  const copy = { id: "req-copy-1", folder: "" };
  const located = locateRequestScope(snap, copy);
  assert.equal(located.collection?.id, "col-1");
  assert.equal(located.folder, "父/子");

  const resolved = resolveScopedVariables({ snapshot: snap, request: copy, environment: null });
  assert.equal(resolved.variables.childOnly, "fc");
  assert.equal(resolved.variables.colOnly, "c");
});

test("explicit environment overrides the active one and null disables environments", () => {
  const snap = snapshot();
  const request = snap.collections[0].items[0];
  const chosen = resolveScopedVariables({
    snapshot: snap,
    request,
    environment: snap.environments[1],
  });
  assert.equal(chosen.variables.host, "prod");

  const none = resolveScopedVariables({ snapshot: snap, request, environment: null });
  assert.equal(none.variables.host, "collection");
  assert.equal(none.variables.envOnly, undefined);
});

test("autocomplete uses resolved scopes, shows origin and hides secret values", () => {
  const snap = snapshot();
  snap.globals.push(kv("secretKey", "do-not-leak", { secret: true }));
  const request = snap.collections[0].items[0];
  const resolved = resolveScopedVariables({ snapshot: snap, request });
  const suggestions = collectVariableSuggestions({
    scoped: resolved.sources,
    url: "https://api.test/users/:id",
  });
  const host = suggestions.find((item) => item.key === "host");
  assert.equal(host?.source, "environment");
  assert.equal(host?.value, "environment");
  assert.match(host?.detail ?? "", /环境变量/);

  const secret = suggestions.find((item) => item.key === "secretKey");
  assert.equal(secret?.source, "global");
  assert.equal(secret?.value, undefined, "secret values must not be offered to the UI");
  assert.match(secret?.detail ?? "", /私密/);

  // Path variables and dynamic tokens still fill in after scoped variables.
  assert.ok(suggestions.some((item) => item.key === "id" && item.source === "path"));
  assert.ok(suggestions.some((item) => item.source === "dynamic"));
  // Higher-precedence scopes are listed first.
  assert.ok(
    suggestions.findIndex((item) => item.key === "localOnly") <
      suggestions.findIndex((item) => item.key === "onlyGlobal"),
  );
});
