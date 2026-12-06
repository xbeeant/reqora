import assert from "node:assert/strict";
import test from "node:test";

import { requestsFromCollection, runCollection } from "../src/lib/collectionRunner.ts";

const req = (id, overrides = {}) => ({
  id,
  name: `请求 ${id}`,
  method: "GET",
  url: `https://example.com/${id}`,
  headers: [],
  query: [],
  body: { kind: "none" },
  auth: { type: "none" },
  ...overrides,
});

const entry = (id, overrides = {}) => ({ request: req(id, overrides), collectionId: "col" });

test("runs all requests in order with variables", async () => {
  const seen = [];
  const result = await runCollection({
    requests: [entry("a"), entry("b")],
    variables: { base: "prod" },
    transport: async (request, variables) => {
      seen.push([request.id, variables.base]);
      return { ok: true, status: 200, timeMs: 5 };
    },
  });
  assert.deepEqual(seen, [["a", "prod"], ["b", "prod"]]);
  assert.equal(result.passed, 2);
  assert.equal(result.failed, 0);
  assert.equal(result.ok, true);
});

test("delay is applied between requests only", async () => {
  const sleeps = [];
  await runCollection({
    requests: [entry("a"), entry("b"), entry("c")],
    delayMs: 100,
    sleep: async (ms) => { sleeps.push(ms); },
    transport: async () => ({ ok: true }),
  });
  assert.deepEqual(sleeps, [100, 100]);
});

test("stopOnFailure skips remaining requests", async () => {
  const seen = [];
  const result = await runCollection({
    requests: [entry("a"), entry("b"), entry("c")],
    stopOnFailure: true,
    transport: async (request) => {
      seen.push(request.id);
      return { ok: request.id !== "b", error: request.id === "b" ? "boom" : undefined };
    },
  });
  assert.deepEqual(seen, ["a", "b"]);
  assert.equal(result.passed, 1);
  assert.equal(result.failed, 1);
  assert.equal(result.skipped, 1);
  assert.equal(result.ok, false);
});

test("continue on failure by default", async () => {
  const seen = [];
  const result = await runCollection({
    requests: [entry("a"), entry("b"), entry("c")],
    transport: async (request) => {
      seen.push(request.id);
      return { ok: request.id !== "b" };
    },
  });
  assert.deepEqual(seen, ["a", "b", "c"]);
  assert.equal(result.failed, 1);
  assert.equal(result.passed, 2);
});

test("transport exceptions become failed steps", async () => {
  const result = await runCollection({
    requests: [entry("a")],
    transport: async () => { throw new Error("network down"); },
  });
  assert.equal(result.failed, 1);
  assert.match(result.steps[0].error, /network down/);
});

test("requestsFromCollection scopes by folder", () => {
  const collection = {
    id: "col",
    items: [
      req("root"),
      req("auth", { folder: "auth" }),
      req("nested", { folder: "auth/oauth" }),
      req("other", { folder: "other" }),
    ],
  };
  assert.deepEqual(requestsFromCollection(collection).map((item) => item.request.id), [
    "root", "auth", "nested", "other",
  ]);
  assert.deepEqual(requestsFromCollection(collection, "auth").map((item) => item.request.id), [
    "auth", "nested",
  ]);
});
