import assert from "node:assert/strict";
import test from "node:test";

import { matchesKind, matchesNeedle, parseSearchQuery } from "../src/lib/searchQuery.ts";

test("plain query has no type filter", () => {
  const parsed = parseSearchQuery("  Login API  ");
  assert.deepEqual(parsed, { needle: "login api", kind: null, typed: false });
});

test("folder prefix filters folders", () => {
  assert.deepEqual(parseSearchQuery("folder:auth"), {
    needle: "auth",
    kind: "folder",
    typed: true,
  });
  assert.deepEqual(parseSearchQuery("f:auth"), {
    needle: "auth",
    kind: "folder",
    typed: true,
  });
  assert.deepEqual(parseSearchQuery("FOLDER:"), {
    needle: "",
    kind: "folder",
    typed: true,
  });
});

test("request, collection, case and doc prefixes", () => {
  assert.deepEqual(parseSearchQuery("req:login"), {
    needle: "login",
    kind: "request",
    typed: true,
  });
  assert.deepEqual(parseSearchQuery("r:login"), {
    needle: "login",
    kind: "request",
    typed: true,
  });
  assert.deepEqual(parseSearchQuery("col:store"), {
    needle: "store",
    kind: "collection",
    typed: true,
  });
  assert.deepEqual(parseSearchQuery("case:happy"), {
    needle: "happy",
    kind: "case",
    typed: true,
  });
  assert.deepEqual(parseSearchQuery("doc:oauth"), {
    needle: "oauth",
    kind: "doc",
    typed: true,
  });
});

test("is: and type: aliases use an empty term", () => {
  assert.deepEqual(parseSearchQuery("is:folder"), {
    needle: "",
    kind: "folder",
    typed: true,
  });
  assert.deepEqual(parseSearchQuery("type:req"), {
    needle: "",
    kind: "request",
    typed: true,
  });
  assert.deepEqual(parseSearchQuery("is:unknown"), {
    needle: "is:unknown",
    kind: null,
    typed: false,
  });
});

test("unknown prefixes are treated as plain text", () => {
  assert.deepEqual(parseSearchQuery("http://localhost"), {
    needle: "http://localhost",
    kind: null,
    typed: false,
  });
});

test("matchesKind respects the selected type", () => {
  const folder = parseSearchQuery("folder:auth");
  assert.equal(matchesKind(folder, "folder"), true);
  assert.equal(matchesKind(folder, "collection"), true);
  assert.equal(matchesKind(folder, "request"), false);
  assert.equal(matchesKind(parseSearchQuery("login"), "request"), true);
});

test("matchesNeedle handles empty and case-insensitive terms", () => {
  const query = parseSearchQuery("req:LoGin");
  assert.equal(matchesNeedle(query, "User LOGIN endpoint"), true);
  assert.equal(matchesNeedle(query, "logout"), false);
  assert.equal(matchesNeedle(parseSearchQuery("req:"), "anything"), true);
});

test("prototype property names are not treated as typed prefixes", () => {
  for (const raw of ["constructor:foo", "__proto__:x", "is:constructor", "type:__proto__"]) {
    const parsed = parseSearchQuery(raw);
    assert.equal(parsed.kind, null, raw);
    assert.equal(parsed.typed, false, raw);
    assert.equal(parsed.needle, raw.toLowerCase(), raw);
  }
});

test("unknown is:/type: aliases stay case-insensitive free text", () => {
  const parsed = parseSearchQuery("is:FOO");
  assert.deepEqual(parsed, { needle: "is:foo", kind: null, typed: false });
  assert.equal(matchesNeedle(parsed, "the is:foo marker"), true);
});
