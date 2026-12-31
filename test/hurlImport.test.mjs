/**
 * Hurl `.hurl` import: assertions map to AssertionSpec, captures map to
 * post-script setVar() calls. Node 22 strips TS types, so tests import the
 * real production modules.
 */
import assert from "node:assert/strict";
import test from "node:test";
import { detectFormat, previewImport } from "../src/lib/transfer/detect.ts";
import { importHurl } from "../src/lib/transfer/hurl.ts";

const sample = `# 登录接口
POST https://api.test/login
Content-Type: application/json

{"user":"ada"}

HTTP/1.1 200
[Asserts]
jsonpath "$.token" exists
jsonpath "$.role" == "admin"
header "Content-Type" contains "application/json"
duration < 500
[Captures]
token: jsonpath "$.token"
sid: header "X-Sid"

GET https://api.test/users
[Asserts]
status == 200
`;

test("detectFormat recognises Hurl without stealing .http scripts", () => {
  assert.equal(detectFormat(sample), "hurl");
  assert.equal(detectFormat("### A\nGET https://a.test\nAccept: */*\n"), "http");
  assert.equal(detectFormat('curl -X GET https://a.test'), "unknown");
});

test("importHurl maps asserts to AssertionSpec entries", () => {
  const result = importHurl(sample);
  assert.equal(result.collections.length, 1);
  const [login, users] = result.collections[0].items;
  assert.equal(login.name, "登录接口");
  assert.equal(login.method, "POST");
  assert.equal(login.body.type, "json");
  assert.deepEqual(JSON.parse(login.body.content), { user: "ada" });
  assert.equal(login.assertions.length, 5);

  const byName = Object.fromEntries(login.assertions.map((item) => [item.name, item]));
  assert.deepEqual([byName.status.source, byName.status.op, byName.status.value], ["status", "eq", "200"]);
  assert.deepEqual([byName["$.token"].source, byName["$.token"].op], ["json", "exists"]);
  assert.deepEqual([byName["$.role"].source, byName["$.role"].op, byName["$.role"].value], ["json", "eq", "admin"]);
  assert.deepEqual([byName["Content-Type"].source, byName["Content-Type"].op], ["header", "contains"]);
  assert.deepEqual([byName.duration.source, byName.duration.op, byName.duration.value], ["latency", "lt", "500"]);
  assert.equal(users.assertions[0].source, "status");
});

test("captures become post-script calls using existing helpers", () => {
  const [login] = importHurl(sample).collections[0].items;
  assert.ok(login.postScript.includes('setVar("token", json("$.token"));'));
  assert.ok(login.postScript.includes('setVar("sid", header("X-Sid"));'));
});

test("unsupported constructs are warned and skipped", () => {
  const result = importHurl(`GET https://a.test
[Asserts]
xpath "//title" == "Hi"
cookie "sid" exists
[Captures]
raw: body
weird: cookie "sid"
`);
  const [request] = result.collections[0].items;
  assert.equal(request.assertions.length, 0);
  assert.ok(request.postScript.includes('setVar("raw", response.text);'));
  assert.ok(result.warnings.some((warning) => warning.includes("XPath")));
  assert.ok(result.warnings.some((warning) => warning.includes("cookie")));
});

test("section headings inside a fenced body remain body text", () => {
  const result = importHurl(`POST https://a.test/echo
\`\`\`text
[Asserts]
status == 500
\`\`\`
`);
  const [request] = result.collections[0].items;
  assert.equal(request.body.content, "[Asserts]\nstatus == 500");
  assert.equal(request.assertions.length, 0);
  assert.equal(result.warnings.length, 0);
});

test("previewImport reports the hurl format and request count", () => {
  const preview = previewImport(sample);
  assert.equal(preview.format, "hurl");
  assert.equal(preview.requestCount, 2);
  assert.equal(preview.error, null);
});
