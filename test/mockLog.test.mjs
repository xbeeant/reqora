/**
 * Mock access log export (Restfox / Mockoon style log sharing).
 * Node 22 strips TS types, so tests import the real production module.
 */
import assert from "node:assert/strict";
import test from "node:test";
import { serializeMockLog } from "../src/lib/mockLog.ts";

const entries = [
  {
    at: 1_700_000_000_000,
    method: "GET",
    path: "/users?id=1,2",
    matchedId: 'rule"1',
    status: 200,
    durationMs: 12,
  },
  {
    at: 1_700_000_000_100,
    method: "POST",
    path: "/users",
    matchedId: null,
    status: 404,
    durationMs: 3,
  },
];

test("serializeMockLog emits stable pretty JSON", () => {
  assert.equal(serializeMockLog(entries, "json"), JSON.stringify(entries, null, 2));
  assert.equal(serializeMockLog([], "json"), "[]");
});

test("serializeMockLog emits one JSON object per line", () => {
  const lines = serializeMockLog(entries, "jsonl").trimEnd().split("\n");
  assert.equal(lines.length, 2);
  assert.deepEqual(JSON.parse(lines[0]), entries[0]);
  assert.equal(serializeMockLog([], "jsonl"), "");
});

test("serializeMockLog escapes CSV commas, quotes and null matchedId", () => {
  const csv = serializeMockLog(entries, "csv");
  const lines = csv.trimEnd().split("\n");
  assert.equal(lines[0], "at,method,path,matchedId,status,durationMs");
  assert.ok(lines[1].includes('"/users?id=1,2"'));
  assert.ok(lines[1].includes('"rule""1"'));
  assert.ok(lines[2].includes(",404,3"));
  assert.ok(!lines[2].includes("null"));
});
