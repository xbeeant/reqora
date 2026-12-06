/**
 * Documented response headers become real mock response headers, whose
 * example values may contain request-context / smart tokens (Rust renderer).
 * Node 22 strips TypeScript types, so tests import production modules.
 */
import assert from "node:assert/strict";
import test from "node:test";
import { emptyDoc, emptyRequest, emptySnapshot } from "../src/lib/defaults.ts";
import { buildMockRules } from "../src/lib/mock.ts";

const param = (id, name, location, example) => ({
  id,
  name,
  location,
  type: "string",
  required: false,
  example,
  description: "",
});

function snapshotWith(responses) {
  const snapshot = emptySnapshot();
  const request = {
    ...emptyRequest(),
    id: "r1",
    name: "用户列表",
    method: "GET",
    url: "https://api.example.test/users",
    doc: { ...emptyDoc(), responses },
  };
  snapshot.collections = [{ id: "c1", name: "用户", items: [request] }];
  return snapshot;
}

test("buildMockRules maps documented header params to mock headers", () => {
  const snapshot = snapshotWith([{
    id: "e1",
    name: "成功",
    status: 200,
    contentType: "application/json",
    body: '{"ok":true}',
    description: "",
    params: [
      param("p1", "X-Trace", "header", "{{request.header.X-Request-Id}}"),
      param("p2", "X-Id", "header", "@guid"),
      param("p3", "ok", "body", "true"),
      param("p4", "  ", "header", "ignored"),
    ],
  }]);
  const [rule] = buildMockRules(snapshot, {});
  assert.equal(rule.smart, true);
  assert.deepEqual(rule.headers, [
    { key: "X-Trace", value: "{{request.header.X-Request-Id}}" },
    { key: "X-Id", value: "@guid" },
  ]);
});

test("rules without documented headers keep an empty array", () => {
  const snapshot = snapshotWith([{
    id: "e2",
    name: "无头",
    status: 204,
    contentType: "application/json",
    body: "",
    description: "",
  }]);
  const [rule] = buildMockRules(snapshot, {});
  assert.deepEqual(rule.headers, []);

  const noDoc = emptySnapshot();
  noDoc.collections = [{
    id: "c2",
    name: "c",
    items: [{ ...emptyRequest(), id: "r2", url: "https://x.test/ping" }],
  }];
  assert.deepEqual(buildMockRules(noDoc, {})[0].headers, []);
});
