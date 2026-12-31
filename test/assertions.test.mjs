import test from "node:test";
import assert from "node:assert/strict";

import { evaluateAssertions } from "../src/lib/scripts.ts";

const response = (headers = []) => ({
  requestId: "r",
  status: 200,
  statusText: "OK",
  ok: true,
  timeMs: 5,
  size: 2,
  url: "https://example.test/",
  resolvedUrl: "https://example.test/",
  headers,
  body: '{"ok":true}',
  bodyKind: "json",
  truncated: false,
});

const rule = (overrides) => ({
  id: "a1",
  name: "",
  enabled: true,
  source: "header",
  path: "x-trace",
  op: "exists",
  value: "",
  ...overrides,
});

test("header assertions compare against the response headers", () => {
  const headers = [{ name: "X-Trace", value: "abc" }];
  assert.equal(evaluateAssertions([rule({})], response(headers))[0].ok, true);
  assert.equal(
    evaluateAssertions([rule({ op: "eq", value: "abc" })], response(headers))[0].ok,
    true,
  );
  assert.equal(
    evaluateAssertions([rule({ path: "x-missing" })], response(headers))[0].ok,
    false,
  );
});

test("missing headers never resolve through Object.prototype", () => {
  const result = evaluateAssertions(
    [
      rule({ path: "constructor", op: "exists" }),
      rule({ path: "__proto__", op: "exists" }),
    ],
    response([]),
  );
  assert.deepEqual(result.map((item) => item.ok), [false, false]);
});
