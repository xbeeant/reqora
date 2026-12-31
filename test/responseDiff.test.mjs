/**
 * Response comparison (Compare Responses workflow). Node 22 strips TS types,
 * so these tests import the real production module.
 */
import assert from "node:assert/strict";
import test from "node:test";
import {
  compareResponses,
  diffJson,
  diffText,
  flattenJson,
} from "../src/lib/responseDiff.ts";

const response = (overrides = {}) => ({
  requestId: "r1",
  status: 200,
  statusText: "OK",
  ok: true,
  timeMs: 100,
  size: 10,
  url: "https://x.test/a",
  resolvedUrl: "https://x.test/a",
  missingVariables: [],
  headers: [{ name: "X-A", value: "1" }],
  body: "{}",
  bodyKind: "json",
  truncated: false,
  ...overrides,
});

test("diffText reports context, additions and removals with line numbers", () => {
  const result = diffText("a\nb\nc", "a\nx\nc");
  assert.deepEqual(result.lines.map((line) => [line.kind, line.text]), [
    ["context", "a"],
    ["remove", "b"],
    ["add", "x"],
    ["context", "c"],
  ]);
  assert.equal(result.added, 1);
  assert.equal(result.removed, 1);
  assert.equal(result.truncated, false);
  const identical = diffText("a\nb", "a\nb");
  assert.equal(identical.added + identical.removed, 0);
  assert.deepEqual(diffText("", "").lines, [{ kind: "context", text: "", oldLine: 1, newLine: 1 }]);
});

test("diffText keeps line numbers when equal prefix/suffix are trimmed", () => {
  const before = "h1\nh2\na\nb\nc\ntail1\ntail2";
  const after = "h1\nh2\na\nx\nc\ntail1\ntail2";
  const result = diffText(before, after);
  assert.deepEqual(result.lines, [
    { kind: "context", text: "h1", oldLine: 1, newLine: 1 },
    { kind: "context", text: "h2", oldLine: 2, newLine: 2 },
    { kind: "context", text: "a", oldLine: 3, newLine: 3 },
    { kind: "remove", text: "b", oldLine: 4 },
    { kind: "add", text: "x", newLine: 4 },
    { kind: "context", text: "c", oldLine: 5, newLine: 5 },
    { kind: "context", text: "tail1", oldLine: 6, newLine: 6 },
    { kind: "context", text: "tail2", oldLine: 7, newLine: 7 },
  ]);
  assert.equal(result.added, 1);
  assert.equal(result.removed, 1);
});

test("diffText is bounded for very large bodies", () => {
  const big = Array.from({ length: 900 }, (_, i) => `line-${i}`).join("\n");
  const result = diffText(big, big.replace("line-2", "changed"), 100);
  assert.equal(result.truncated, true);
  assert.ok(result.lines.length <= 200);
});

test("flattenJson covers nested objects, arrays and empty containers", () => {
  const flat = flattenJson({ a: 1, b: { c: "x" }, d: [1, { e: true }], f: [], g: {} });
  assert.equal(flat.get("$.a"), "1");
  assert.equal(flat.get("$.b.c"), "x");
  assert.equal(flat.get("$.d[1].e"), "true");
  assert.equal(flat.get("$.f"), "[]");
  assert.equal(flat.get("$.g"), "{}");
});

test("flattenJson escapes ambiguous object keys without colliding with structural paths", () => {
  const flat = flattenJson({
    "a.b": 1,
    a: { b: 2 },
    "0": "object-zero",
    list: ["array-zero"],
    quote: { "\"x\"": 3 },
  });
  assert.equal(flat.get('$["a.b"]'), "1");
  assert.equal(flat.get("$.a.b"), "2");
  assert.equal(flat.get('$["0"]'), "object-zero");
  assert.equal(flat.get("$.list[0]"), "array-zero");
  assert.equal(flat.get('$.quote["\\"x\\""]'), "3");
});

test("flattenJson keeps JSON.stringify semantics for scalars and stays bounded", () => {
  const flat = flattenJson({ n: 12, bad: NaN, ok: true, none: null });
  assert.equal(flat.get("$.n"), "12");
  assert.equal(flat.get("$.bad"), "null");
  assert.equal(flat.get("$.ok"), "true");
  assert.equal(flat.get("$.none"), "null");
  const huge = flattenJson(Array.from({ length: 5000 }, (_, index) => index));
  assert.ok(huge.size <= 2000);
});

test("diffJson classifies added, removed and changed paths", () => {
  const { fields, truncated } = diffJson(
    { a: 1, b: { c: 2 }, gone: "x" },
    { a: 3, b: { c: 2, d: 4 } },
  );
  const byPath = Object.fromEntries(fields.map((field) => [field.path, field]));
  assert.equal(byPath["$.a"].kind, "changed");
  assert.equal(byPath["$.a"].before, "1");
  assert.equal(byPath["$.a"].after, "3");
  assert.equal(byPath["$.gone"].kind, "removed");
  assert.equal(byPath["$.b.d"].kind, "added");
  assert.equal(byPath["$.b.d"].after, "4");
  assert.equal(truncated, false);
});

test("diffJson reports changes in keys that resemble nested JSON paths", () => {
  const { fields, truncated } = diffJson(
    { "a.b": 1, a: { b: 0 } },
    { "a.b": 2, a: { b: 0 } },
  );
  assert.deepEqual(fields, [{
    path: '$["a.b"]',
    kind: "changed",
    before: "1",
    after: "2",
  }]);
  assert.equal(truncated, false);
});

test("diffJson distinguishes an object numeric key from an array index", () => {
  const { fields } = diffJson({ items: { "0": 1 } }, { items: [1] });
  assert.deepEqual(
    fields.map(({ path, kind }) => [path, kind]),
    [["$.items[\"0\"]", "removed"], ["$.items[0]", "added"]],
  );
});

test("diffJson keeps sorted output when key order is stable", () => {
  const { fields } = diffJson({ z: 1, a: 2, m: 3 }, { z: 9, a: 8, m: 3 });
  assert.deepEqual(fields.map((field) => field.path), ["$.a", "$.z"]);
});

test("diffJson falls back to path union when key order changes", () => {
  const { fields, truncated } = diffJson({ a: 1, b: 2, c: 3 }, { c: 3, a: 9, b: 2 });
  assert.deepEqual(fields.map((field) => [field.path, field.kind]), [["$.a", "changed"]]);
  assert.equal(truncated, false);
});

test("diffJson marks a comparison truncated when depth or path limits hide data", () => {
  let before = { value: 1 };
  let after = { value: 2 };
  for (let index = 0; index < 45; index += 1) {
    before = { nested: before };
    after = { nested: after };
  }
  const deep = diffJson(before, after);
  assert.deepEqual(deep.fields, []);
  assert.equal(deep.truncated, true);

  const wideBefore = Object.fromEntries(
    Array.from({ length: 2100 }, (_, index) => [`k${index}`, index]),
  );
  const wideAfter = { ...wideBefore, k0: -1 };
  const wide = diffJson(wideBefore, wideAfter);
  assert.equal(wide.truncated, true);
});

test("compareResponses uses JSON structure mode and reports deltas", () => {
  const before = response({ body: '{"a":1,"b":[1,2]}', status: 200, timeMs: 100, size: 10 });
  const after = response({
    body: '{"a":2,"b":[1,2],"c":3}',
    status: 201,
    timeMs: 80,
    size: 14,
    headers: [{ name: "X-A", value: "2" }],
  });
  const result = compareResponses(before, after);
  assert.ok(result);
  assert.equal(result.mode, "json");
  assert.equal(result.statusChanged, true);
  assert.equal(result.timeDeltaMs, -20);
  assert.equal(result.sizeDelta, 4);
  assert.ok(result.fields.some((field) => field.path === "$.c" && field.kind === "added"));
  assert.equal(result.headers.added, 1);
  assert.equal(result.headers.removed, 1);
  assert.ok(result.body.lines.some((line) => line.kind === "add" && line.text.includes('"c": 3')));
});

test("compareResponses falls back to text mode and handles missing responses", () => {
  const before = response({ body: "<a>1</a>", bodyKind: "text" });
  const after = response({ body: "<a>2</a>", bodyKind: "text" });
  const result = compareResponses(before, after);
  assert.ok(result);
  assert.equal(result.mode, "text");
  assert.deepEqual(result.fields, []);
  assert.ok(result.body.added > 0 && result.body.removed > 0);
  assert.equal(compareResponses(null, after), null);
  assert.equal(compareResponses(before, null), null);
});

test("binary bodies are compared as labels, never decoded as text", () => {
  const before = response({ body: "@@@binary@@@", bodyKind: "binary", size: 100 });
  const after = response({ body: "@@@binary@@@", bodyKind: "binary", size: 140 });
  const result = compareResponses(before, after);
  assert.ok(result);
  assert.equal(result.mode, "text");
  assert.ok(result.body.lines.every((line) => line.text.includes("binary payload")));
  assert.equal(result.sizeDelta, 40);
});
