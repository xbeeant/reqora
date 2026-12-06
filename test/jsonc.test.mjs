/**
 * JSONC authoring support (Yaak-style JSON comments), including the send path.
 * Node 22 strips TypeScript types natively, so tests import production modules.
 */
import assert from "node:assert/strict";
import test from "node:test";
import { parseJsonc, prettyJsonc, stripJsonComments } from "../src/lib/jsonc.ts";
import { resolveRequestDraft } from "../src/lib/resolveRequest.ts";
import { emptyRequest } from "../src/lib/defaults.ts";

test("stripJsonComments removes line and block comments outside strings", () => {
  const source = `{
    // leading comment
    "url": "https://api.example.test/a//b", /* inline */ "n": 2,
    /* multi
       line */
    "text": "a /* not a comment */ b"
  }`;
  const stripped = stripJsonComments(source);
  assert.equal(stripped.includes("leading comment"), false);
  assert.equal(stripped.includes("multi"), false);
  assert.equal(stripped.includes("https://api.example.test/a//b"), true);
  assert.equal(stripped.includes("a /* not a comment */ b"), true);
  assert.deepEqual(parseJsonc(stripped), {
    url: "https://api.example.test/a//b",
    n: 2,
    text: "a /* not a comment */ b",
  });
});

test("stripJsonComments preserves line numbers and escaped quotes", () => {
  const source = '{\n// note\n"a": "say \\"hi\\" // ok",\n"b": 1\n}';
  const stripped = stripJsonComments(source);
  assert.equal(stripped.split("\n").length, source.split("\n").length);
  assert.deepEqual(JSON.parse(stripped), { a: 'say "hi" // ok', b: 1 });
});

test("plain JSON stays byte-identical and unterminated blocks are harmless", () => {
  const plain = '{"a":1,"b":[2,3]}';
  assert.equal(stripJsonComments(plain), plain);
  const unterminated = stripJsonComments('{"a":1} /* open');
  assert.equal(unterminated.length, '{"a":1} /* open'.length);
  assert.equal(unterminated.slice(0, 7), '{"a":1}');
  assert.equal(unterminated.slice(7).trim(), "");
});

test("parseJsonc and prettyJsonc fall back only when needed", () => {
  assert.deepEqual(parseJsonc('{"a":1 // c\n}'), { a: 1 });
  assert.throws(() => parseJsonc('{"a":}'));
  assert.equal(prettyJsonc('{"a":1 // c\n}'), '{\n  "a": 1\n}');
  assert.equal(prettyJsonc("not json"), "not json");
});

test("resolveRequestDraft strips JSONC comments before the wire snapshot", () => {
  const input = {
    ...emptyRequest(),
    id: "r1",
    name: "jsonc",
    method: "POST",
    body: {
      type: "json",
      content: '{\n // auth token\n "token": "{{token}}", "url": "https://x//y"\n}',
    },
  };
  const out = resolveRequestDraft(input, { token: "abc" });
  assert.equal(out.body.content.includes("auth token"), false);
  assert.ok(out.body.content.includes('"token": "abc"'));
  assert.ok(out.body.content.includes("https://x//y"));
  assert.deepEqual(JSON.parse(out.body.content), { token: "abc", url: "https://x//y" });

  const raw = resolveRequestDraft(
    { ...input, body: { type: "raw", content: "// kept", contentType: "text/plain" } },
    {},
  );
  assert.equal(raw.body.content, "// kept");
});
