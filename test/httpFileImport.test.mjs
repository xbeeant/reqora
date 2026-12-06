/**
 * VS Code REST Client / JetBrains `.http` text import (Yaak/Restfox-style
 * plain-text workflows). Node 22 strips TS types, so these tests import the
 * real production modules.
 */
import assert from "node:assert/strict";
import test from "node:test";
import { detectFormat, previewImport } from "../src/lib/transfer/detect.ts";
import { importHttpFile } from "../src/lib/transfer/httpFile.ts";

const sample = `@baseUrl = https://api.example.test
@token = Bearer abc123

### 列出用户
# 需要管理员权限
GET {{baseUrl}}/users?page=1 HTTP/1.1
Authorization: {{token}}
Accept: application/json

### 新建用户
POST {{baseUrl}}/users
Content-Type: application/json

{
  "name": "Ada",
  "url": "https://x//y"
}

> {% client.global.set("id", response.body.id); %}
`;

test("detectFormat recognises .http scripts without stealing other formats", () => {
  assert.equal(detectFormat(sample), "http");
  assert.equal(detectFormat("GET https://a.test\nAccept: */*"), "unknown");
  assert.equal(detectFormat('curl -X GET https://a.test -H "a: b"'), "unknown");
  assert.equal(detectFormat('{"info":{"schema":"https://schema.getpostman.com/"}}'), "postman");
  assert.equal(detectFormat("meta {\n  name: x\n}\nget {\n  url: https://a.test\n}\n"), "bruno");
});

test("importHttpFile parses variables, named requests, headers and JSON body", () => {
  const result = importHttpFile(sample);
  assert.equal(result.collections.length, 1);
  const [collection] = result.collections;
  assert.equal(collection.items.length, 2);
  assert.equal(collection.items[0].name, "列出用户");
  assert.equal(collection.items[0].description, "需要管理员权限");
  assert.equal(collection.items[0].method, "GET");
  assert.equal(collection.items[0].url, "{{baseUrl}}/users?page=1");
  assert.equal(collection.items[0].headers[0].value, "{{token}}");
  assert.equal(collection.items[0].body.type, "none");

  const created = collection.items[1];
  assert.equal(created.method, "POST");
  assert.equal(created.body.type, "json");
  assert.deepEqual(JSON.parse(created.body.content), { name: "Ada", url: "https://x//y" });
  assert.ok(created.postScript.includes("client.global.set"));
  assert.ok(result.warnings.some((warning) => warning.includes("client.*")));

  assert.equal(result.environments.length, 1);
  assert.deepEqual(
    result.environments[0].variables.map((variable) => [variable.key, variable.value]),
    [["baseUrl", "https://api.example.test"], ["token", "Bearer abc123"]],
  );
  assert.equal(result.environments[0].initialVariables.length, 2);
});

test("non-JSON bodies, file references and comments are handled", () => {
  const result = importHttpFile(`### XML
POST https://a.test/xml
Content-Type: application/xml

<root><v>1</v></root>

### Upload
POST https://a.test/upload

< ./payload.json
`);
  const [xml, upload] = result.collections[0].items;
  assert.equal(xml.body.type, "raw");
  assert.equal(xml.body.contentType, "application/xml");
  assert.equal(xml.body.content, "<root><v>1</v></root>");
  assert.equal(upload.body.type, "none");
  assert.ok(result.warnings.some((warning) => warning.includes("payload.json")));
});

test("malformed blocks are reported instead of imported as garbage", () => {
  const result = importHttpFile("### Broken\nthis is not a request\n");
  assert.equal(result.collections.length, 0);
  assert.ok(result.warnings.some((warning) => warning.includes("无法识别")));
});

test("previewImport reports the format and request count without writing", () => {
  const preview = previewImport(sample);
  assert.equal(preview.format, "http");
  assert.equal(preview.requestCount, 2);
  assert.deepEqual(preview.variableNames, ["baseUrl", "token"]);
  assert.equal(preview.error, null);
});
