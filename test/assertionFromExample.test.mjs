/**
 * Apifox-style assertion generation from documented response examples.
 * Node 22 strips TS types, so tests import the real production module.
 */
import assert from "node:assert/strict";
import test from "node:test";
import {
  assertionsFromExample,
  mergeAssertions,
} from "../src/lib/assertionFromExample.ts";

const example = (overrides = {}) => ({
  id: "e1",
  name: "成功",
  status: 200,
  contentType: "application/json; charset=utf-8",
  body: '{"code":0,"data":{"items":[{"id":1,"name":"Ada"}]}}',
  description: "",
  ...overrides,
});

const key = (item) => `${item.source}|${item.path}|${item.op}|${item.value}`;

test("generates status, header and scalar JSON equality rules", () => {
  const rules = assertionsFromExample(example());
  assert.deepEqual(rules.map((rule) => [rule.source, rule.path, rule.op, rule.value]), [
    ["status", "$", "eq", "200"],
    ["header", "content-type", "contains", "application/json"],
    ["json", "$.code", "eq", "0"],
    ["json", "$.data.items[0].id", "eq", "1"],
    ["json", "$.data.items[0].name", "eq", "Ada"],
    ["json", "$.data.items.length", "eq", "1"],
  ]);
  assert.ok(rules.every((rule) => rule.enabled && rule.id));
});

test("structureOnly turns scalar rules into exists checks", () => {
  const rules = assertionsFromExample(example(), { structureOnly: true });
  assert.equal(rules.filter((rule) => rule.source === "json").every((rule) => rule.op === "exists"), true);
  assert.equal(rules.some((rule) => rule.value === "Ada"), false);
});

test("handles non-JSON bodies, empty bodies and weird keys", () => {
  const text = assertionsFromExample(example({ contentType: "text/plain", body: "hello" }));
  assert.deepEqual(text.map((rule) => rule.source), ["status", "header", "text"]);
  assert.equal(text[2].value, "");
  const plain = assertionsFromExample(example({ contentType: "", body: "hello", status: 0 }));
  assert.deepEqual(plain.map((rule) => [rule.source, rule.op, rule.value]), [["text", "contains", ""]]);

  const quoted = assertionsFromExample(example({ body: '{"a-b":1,"arr":[]}' }));
  assert.ok(quoted.some((rule) => rule.path === '$["a-b"]'));
  assert.ok(quoted.some((rule) => rule.path === "$.arr.length" && rule.value === "0"));
});

test("field cap is enforced", () => {
  const body = JSON.stringify(Object.fromEntries(
    Array.from({ length: 100 }, (_, index) => [`f${index}`, index]),
  ));
  const rules = assertionsFromExample(example({ body }), { maxFields: 5 });
  assert.equal(rules.length, 7); // status + header + 5 fields
});

test("mergeAssertions de-duplicates by source/path/op/value", () => {
  const first = assertionsFromExample(example());
  const second = assertionsFromExample(example());
  assert.equal(mergeAssertions(first, second).length, first.length);
  const extra = { ...first[0], id: "other", value: "201" };
  assert.equal(mergeAssertions(first, [extra]).length, first.length + 1);
  assert.equal(new Set(mergeAssertions(first, second).map(key)).size, first.length);
});
