/**
 * Hoppscotch parity: 10 code-generation languages. Every generated snippet
 * must carry the method, URL, enabled headers and JSON body.
 */
import assert from "node:assert/strict";
import test from "node:test";

import { CODE_LANGUAGES, generateCode } from "../src/lib/codegen.ts";

const request = {
  id: "r1",
  name: "登录",
  method: "POST",
  url: "https://api.example.com/login?src=cli",
  headers: [{ id: "h1", key: "X-Trace", value: "t-1", enabled: true }],
  query: [],
  body: { type: "json", content: '{"user":"a"}' },
  auth: { type: "none" },
};

test("all 10 languages are exposed and generate non-empty snippets", () => {
  assert.equal(CODE_LANGUAGES.length, 10);
  const ids = CODE_LANGUAGES.map((item) => item.id);
  assert.deepEqual(ids, ["curl", "fetch", "axios", "node", "python", "go", "php", "ruby", "csharp", "java"]);
  for (const id of ids) {
    const code = generateCode(request, id);
    assert.ok(code.length > 20, `${id} generated empty snippet`);
    assert.ok(code.includes("api.example.com"), `${id} lost the URL`);
    assert.ok(code.includes("X-Trace"), `${id} lost the header`);
    assert.ok(code.includes("user"), `${id} lost the body`);
  }
});

test("axios uses method/url/data options", () => {
  const code = generateCode(request, "axios");
  assert.match(code, /axios\(/);
  assert.match(code, /method: 'post'/);
  assert.match(code, /data:/);
});

test("node uses http(s).request with body write", () => {
  const code = generateCode(request, "node");
  assert.match(code, /client\.request\(url/);
  assert.match(code, /req\.write\(/);
});

test("php uses curl_setopt", () => {
  const code = generateCode(request, "php");
  assert.match(code, /curl_init\(\)/);
  assert.match(code, /CURLOPT_POSTFIELDS/);
});

test("ruby maps methods to Net::HTTP classes", () => {
  const code = generateCode(request, "ruby");
  assert.match(code, /Net::HTTP::Post\.new/);
  assert.match(code, /req\.body = /);
  const get = generateCode({ ...request, method: "GET", body: { type: "none" } }, "ruby");
  assert.match(get, /Net::HTTP::Get\.new/, "GET should map to Get class");
});

test("csharp and java compile-shaped snippets", () => {
  const cs = generateCode(request, "csharp");
  assert.match(cs, /HttpRequestMessage/);
  assert.match(cs, /StringContent/);
  const java = generateCode(request, "java");
  assert.match(java, /OkHttpClient/);
  assert.match(java, /\.method\(/);
});
