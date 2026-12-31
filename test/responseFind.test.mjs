/**
 * "Find in response": bounded, linear text search with line/column tracking.
 * Node 22 strips TS types, so tests import the real production module.
 */
import assert from "node:assert/strict";
import test from "node:test";
import { findTextMatches } from "../src/lib/responseFind.ts";

const body = `HTTP/1.1 200 OK
{"user":{"name":"Alice"},"note":"ALICE said hi"}
{"user":{"name":"Bob"},"note":"alice said bye"}`;

test("finds case-insensitive hits with line and column", () => {
  const matches = findTextMatches(body, "alice");
  assert.deepEqual(matches.map((match) => [match.line, match.column]), [
    [2, 17],
    [2, 33],
    [3, 31],
  ]);
  assert.equal(matches.length, 3);
  assert.ok(matches[0].snippet.includes("Alice"));
});

test("case sensitive and whole word options", () => {
  assert.equal(findTextMatches(body, "alice", { caseSensitive: true }).length, 1);
  assert.equal(findTextMatches(body, "Alice", { caseSensitive: true }).length, 1);
  assert.equal(findTextMatches(body, "ALICE", { caseSensitive: true }).length, 1);
  assert.equal(findTextMatches("cat category scatter cat", "cat", { wholeWord: true }).length, 2);
  assert.equal(findTextMatches("cat category scatter cat", "cat").length, 4);
  assert.equal(findTextMatches("中文 中文词 中文", "中文", { wholeWord: true }).length, 2);
});

test("case-insensitive offsets remain aligned when Unicode lowercasing changes length", () => {
  const source = "İstanbul alice\nİ ALICE";
  const matches = findTextMatches(source, "alice");
  assert.deepEqual(matches.map((match) => [match.line, match.column, match.start, match.end]), [
    [1, 9, 9, 14],
    [2, 2, 17, 22],
  ]);
  assert.deepEqual(matches.map((match) => source.slice(match.start, match.end)), [
    "alice",
    "ALICE",
  ]);
});

test("whole-word boundaries understand non-ASCII letters and astral code points", () => {
  assert.equal(findTextMatches("écat cat", "cat", { wholeWord: true }).length, 1);
  assert.equal(findTextMatches("𐐀cat cat", "cat", { wholeWord: true }).length, 1);
  assert.equal(findTextMatches("cat😀", "cat", { wholeWord: true }).length, 1);
});

test("empty query, missing needle and offsets stay well-formed", () => {
  assert.deepEqual(findTextMatches(body, ""), []);
  assert.deepEqual(findTextMatches(body, "not-found"), []);
  const [match] = findTextMatches("a\nb\nc", "b");
  assert.equal(match.start, 2);
  assert.equal(match.end, 3);
  assert.equal(match.line, 2);
  assert.equal(match.column, 0);
  assert.equal(match.snippet, "b");
});

test("repeated searches over the same body keep identical results", () => {
  const first = findTextMatches(body, "alice");
  findTextMatches(body, "not-found");
  findTextMatches("unrelated body", "alice");
  assert.deepEqual(findTextMatches(body, "alice"), first);
});

test("result count is capped on huge bodies", () => {
  const huge = Array.from({ length: 2000 }, (_, i) => `line ${i} needle`).join("\n");
  const matches = findTextMatches(huge, "needle", { limit: 25 });
  assert.equal(matches.length, 25);
  assert.equal(matches[24].line, 25);
  const all = findTextMatches("x".repeat(100_000) + "needle", "needle", { limit: 2 });
  assert.equal(all.length, 1);
  assert.equal(all[0].line, 1);
});
