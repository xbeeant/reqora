import assert from "node:assert/strict";
import test from "node:test";

import { importBru, parseBruBlocks } from "../src/lib/transfer/bruno.ts";
import { detectFormat, previewImport } from "../src/lib/transfer/detect.ts";

const BRU = `meta {
  name: 登录
  type: http
  seq: 1
}

post {
  url: {{baseUrl}}/auth/login
  body: json
  auth: none
}

headers {
  Content-Type: application/json
  ~X-Disabled: hidden
}

params {
  source: web
}

body:json {
  {"user": "admin", "password": "{{password}}"}
}

assert {
  res.status: eq 200
  res.headers.content-type: contains application/json
}

script:pre-request {
  bru.setVar("ts", Date.now());
}

tests {
  bru.test("has token", function() {});
}
`;

test("parseBruBlocks splits nested blocks safely", () => {
  const blocks = parseBruBlocks(BRU);
  assert.deepEqual(blocks.map((block) => block.header), [
    "meta", "post", "headers", "params", "body:json", "assert", "script:pre-request", "tests",
  ]);
  assert.match(blocks.find((block) => block.header === "meta").lines.join("\n"), /name: 登录/);
});

test("importBru maps method, url, headers, body and assertions", () => {
  const result = importBru(BRU);
  assert.equal(result.collections.length, 1);
  assert.equal(result.collections[0].items.length, 1);
  const request = result.collections[0].items[0];
  assert.equal(request.name, "登录");
  assert.equal(request.method, "POST");
  assert.equal(request.url, "{{baseUrl}}/auth/login");
  assert.deepEqual(request.headers.map((row) => [row.key, row.value, row.enabled]), [
    ["Content-Type", "application/json", true],
    ["X-Disabled", "hidden", false],
  ]);
  assert.equal(request.query[0].key, "source");
  assert.equal(request.body.type, "json");
  assert.match(request.body.content, /"user": "admin"/);
  assert.equal(request.assertions.length, 2);
  assert.deepEqual(request.assertions.map((item) => item.source), ["status", "header"]);
  assert.match(request.preScript, /bru\.setVar/);
  assert.match(request.postScript, /bru\.test/);
  assert.ok(result.warnings.some((warning) => warning.includes("bru.*")));
});

test("detectFormat and previewImport recognize Bruno files", () => {
  assert.equal(detectFormat(BRU), "bruno");
  const preview = previewImport(BRU);
  assert.equal(preview.format, "bruno");
  assert.equal(preview.requestCount, 1);
  assert.equal(preview.error, null);
  assert.deepEqual(preview.collectionNames, ["Bruno 导入"]);
});

test("invalid text is rejected", () => {
  const result = importBru("just plain text");
  assert.equal(result.collections.length, 0);
  assert.match(result.warnings[0], /不是有效的 Bruno/);
});
