/**
 * HTTPie declarative command import. Node 22 strips TS types, so tests
 * import the real production modules.
 */
import assert from "node:assert/strict";
import test from "node:test";
import { detectFormat, previewImport } from "../src/lib/transfer/detect.ts";
import { importHttpie, tokenizeHttpie } from "../src/lib/transfer/httpie.ts";

test("tokenizeHttpie respects quotes and escapes", () => {
  assert.deepEqual(
    tokenizeHttpie(`http POST api.test 'X-Token: a b' name="Ada Lovelace"`),
    ["http", "POST", "api.test", "X-Token: a b", "name=Ada Lovelace"],
  );
});

test("imports headers, query, raw JSON fields and default GET", () => {
  const result = importHttpie(`http POST api.test/users X-Token:abc name=Ada age:=30 page==2`);
  const [request] = result.collections[0].items;
  assert.equal(request.method, "POST");
  assert.equal(request.url, "http://api.test/users?page=2");
  assert.deepEqual(request.headers.map((header) => [header.key, header.value]), [["X-Token", "abc"]]);
  assert.deepEqual(request.query.map((row) => [row.key, row.value]), [["page", "2"]]);
  assert.equal(request.body.type, "json");
  assert.deepEqual(JSON.parse(request.body.content), { name: "Ada", age: 30 });

  const get = importHttpie("https api.test/health").collections[0].items[0];
  assert.equal(get.method, "GET");
  assert.equal(get.url, "https://api.test/health");
});

test("form and plain field modes", () => {
  const form = importHttpie("http --form POST api.test a=1 b=two").collections[0].items[0];
  assert.equal(form.body.type, "formUrlEncoded");
  assert.deepEqual(form.body.items.map((row) => [row.key, row.value]), [["a", "1"], ["b", "two"]]);

  const encoded = importHttpie("http PUT api.test a=hello world").collections[0].items[0];
  assert.equal(encoded.body.type, "raw");
  assert.equal(encoded.body.contentType, "application/x-www-form-urlencoded");
});

test("JSON fields named __proto__ survive import without changing the object prototype", () => {
  const request = importHttpie(
    "http POST api.test __proto__=kept 'nested:={\"__proto__\":\"inner\"}'",
  ).collections[0].items[0];
  const body = JSON.parse(request.body.content);
  assert.equal(Object.hasOwn(body, "__proto__"), true);
  assert.equal(Reflect.get(body, "__proto__"), "kept");
  assert.equal(Object.getPrototypeOf(body), Object.prototype);
  assert.equal(Object.hasOwn(body.nested, "__proto__"), true);
  assert.equal(Reflect.get(body.nested, "__proto__"), "inner");
});

test("unsupported flags and file fields are warned", () => {
  const result = importHttpie("http POST api.test -a user:pass cv:=@resume.json --proxy x");
  const [request] = result.collections[0].items;
  assert.ok(result.warnings.some((warning) => warning.includes("-a")));
  assert.ok(result.warnings.some((warning) => warning.includes("--proxy")));
  assert.equal(request.body.type, "json");
});

test("auth credentials do not consume the method or URL in either position", () => {
  for (const command of [
    "http --auth alice:secret GET example.com/api",
    "http GET example.com/api --auth alice:secret",
    "http GET example.com/api",
    "http -aalice:secret example.com/api",
  ]) {
    const result = importHttpie(command);
    const request = result.collections[0].items[0];
    assert.equal(request.method, "GET");
    assert.equal(request.url, "http://example.com/api");
    assert.equal(request.query.length, 0);
    if (command.includes("auth") || command.includes("-a")) {
      assert.ok(result.warnings.some((warning) => warning.includes("凭据")));
    }
  }
});

test("warning previews truncate by Unicode characters without splitting emoji", () => {
  const line = `ftp://${"a".repeat(53)}😀z`;
  const result = importHttpie(line);
  const warning = result.warnings.find((item) => item.includes("跳过非 HTTPie"));
  assert.ok(warning.includes(`ftp://${"a".repeat(53)}😀`));
  assert.equal(
    Array.from(warning).some((char) => {
      const code = char.codePointAt(0);
      return code >= 0xd800 && code <= 0xdfff;
    }),
    false,
  );
});

test("detectFormat and previewImport recognise HTTPie", () => {
  const command = "http POST api.test/users X-Token:abc name=Ada";
  assert.equal(detectFormat(command), "httpie");
  assert.equal(detectFormat('curl -X POST https://api.test'), "unknown");
  assert.equal(detectFormat("GET https://api.test\nAccept: */*"), "unknown");
  const preview = previewImport(command);
  assert.equal(preview.format, "httpie");
  assert.equal(preview.requestCount, 1);
  assert.equal(preview.error, null);
});
