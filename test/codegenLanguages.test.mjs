/**
 * 22 code-generation targets. Every generated snippet must carry the method,
 * URL, enabled headers and JSON body; sensitive extension-auth secrets must
 * never leak into generated snippets.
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

const EXPECTED_IDS = [
  "curl", "curl-unix", "curl-windows", "fetch", "ts-fetch", "axios", "js-jquery", "js-xhr",
  "node", "python", "python-httpx", "go", "go-resty", "php", "php-guzzle", "ruby", "csharp",
  "java", "java-httpclient", "kotlin-okhttp", "swift-urlsession", "rust-reqwest",
];

test("all 22 languages are exposed and generate non-empty snippets", () => {
  assert.equal(CODE_LANGUAGES.length, 22);
  const ids = CODE_LANGUAGES.map((item) => item.id);
  assert.deepEqual(ids, EXPECTED_IDS);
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

test("新增目标框架关键调用与 cURL 变体格式", () => {
  const checks = {
    "curl-unix": /curl --request POST\n  --url 'https:\/\/api.example.com\/login\?src=cli' \\/,
    "curl-windows": /curl -X POST \^\r\n/,
    "ts-fetch": /const response: Response = await fetch\(/,
    "js-jquery": /\$\.ajax\(\{/,
    "js-xhr": /new XMLHttpRequest\(\)/,
    "python-httpx": /import httpx/,
    "go-resty": /github\.com\/go-resty\/resty\/v2/,
    "php-guzzle": /GuzzleHttp\\Client/,
    "java-httpclient": /java\.net\.http\.HttpClient/,
    "kotlin-okhttp": /val client = OkHttpClient\(\)/,
    "swift-urlsession": /URLSession\.shared\.dataTask/,
    "rust-reqwest": /reqwest::Method::POST/,
  };
  for (const [id, re] of Object.entries(checks)) {
    const code = generateCode(request, id);
    assert.match(code, re, `${id} key signature missing`);
  }
});

test("密钥脱敏：扩展鉴权与 secret 变量不泄露真实凭据，自定义方法 token 正确生成", () => {
  const secretReq = {
    ...request,
    method: "PROPFIND",
    auth: {
      type: "oauth2", grant: "deviceCode", clientId: "cid", clientSecret: "TOPSECRET_CS",
      accessToken: "TOPSECRET_AT", refreshToken: "TOPSECRET_RT",
    },
  };
  const ids = ["curl", "curl-unix", "curl-windows", "ts-fetch", "js-jquery", "python-httpx", "go-resty", "java-httpclient", "kotlin-okhttp", "swift-urlsession", "rust-reqwest", "php-guzzle"];
  for (const id of ids) {
    const code = generateCode(secretReq, id);
    for (const leak of ["TOPSECRET_CS", "TOPSECRET_AT", "TOPSECRET_RT"]) {
      assert.ok(!code.includes(leak), `${id} leaked ${leak}`);
    }
    assert.ok(code.includes("PROPFIND"), `${id} lost custom method`);
  }

  const sigv4 = generateCode({ ...secretReq, auth: { type: "awsSigV4", accessKeyId: "AKIA123", secretAccessKey: "SIGV4_SECRET_VAL", region: "us-east-1", service: "s3" } }, "rust-reqwest");
  assert.ok(!sigv4.includes("SIGV4_SECRET_VAL"));

  const ntlm = generateCode({ ...secretReq, auth: { type: "ntlm", username: "alice", password: "NTLM_SECRET_VAL", domain: "CORP" } }, "curl-unix");
  assert.ok(!ntlm.includes("NTLM_SECRET_VAL"));

  // Rust match branch sanity via go-rest handling: custom method in Rust reqwest uses from_bytes
  const customRust = generateCode({ ...request, method: "REPORT" }, "rust-reqwest");
  assert.ok(customRust.includes('reqwest::Method::from_bytes(b"REPORT"'));
});
