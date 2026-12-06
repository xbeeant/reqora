import assert from "node:assert/strict";
import test from "node:test";

import { decodeShareUrl, encodeShareUrl } from "../src/lib/shareUrl.ts";

const request = {
  id: "r1",
  name: "登录接口",
  method: "POST",
  url: "https://api.example.com/login?src=cli",
  headers: [{ id: "h1", key: "X-Trace", value: "t-1", enabled: true }],
  query: [{ id: "q1", key: "page", value: "1", enabled: true }],
  body: { type: "json", content: '{"user":"a"}' },
  auth: { type: "none" },
};

test("encode/decode round-trip preserves the request", () => {
  const link = encodeShareUrl(request);
  assert.match(link, /^reqora:\/\/share\/#req=/);
  const { request: decoded, warnings } = decodeShareUrl(link);
  assert.equal(decoded.method, "POST");
  assert.equal(decoded.url, request.url);
  assert.equal(decoded.headers[0].value, "t-1");
  assert.equal(decoded.query[0].value, "1");
  assert.equal(decoded.body.content, '{"user":"a"}');
  assert.deepEqual(warnings, []);
});

test("fragment is not sent to servers and payload is url-safe", () => {
  const link = encodeShareUrl({ ...request, url: "https://api.example.com/路径?q=中文值" });
  assert.match(link, /^[\x20-\x7E]+$/, "link must contain only ASCII URL-safe characters");
  const decoded = decodeShareUrl(link).request;
  assert.equal(decoded.url, "https://api.example.com/路径?q=中文值");
});

test("http(s) URLs with the same fragment are accepted", () => {
  const link = encodeShareUrl(request);
  const payload = link.split("#")[1];
  const decoded = decodeShareUrl(`https://reqora.example/share#${payload}`);
  assert.equal(decoded.request.name, "登录接口");
});

test("malformed links give readable errors", () => {
  assert.throws(() => decodeShareUrl("https://example.com/"), /缺少请求载荷/);
  assert.throws(() => decodeShareUrl("reqora://share/#req=!!!not-base64!!!"), /无法解析请求|缺少请求载荷/);
});

test("credential-shaped payloads raise a warning", () => {
  const link = encodeShareUrl({
    ...request,
    headers: [{ id: "h1", key: "Authorization", value: "Bearer secret-token", enabled: true }],
  });
  assert.ok(decodeShareUrl(link).warnings.length > 0);
});
