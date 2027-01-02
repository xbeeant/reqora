import assert from "node:assert/strict";
import nodeCrypto from "node:crypto";
import test from "node:test";

import { runCliScript } from "../bin/cliScriptRuntime.mjs";
import { WORKER_HELPERS_SOURCE } from "../src/lib/scripts.ts";

function makeRequest() {
  return {
    id: "r1",
    name: "登录接口",
    method: "POST",
    url: "https://api.example.test/login",
    headers: [{ id: "h1", key: "Content-Type", value: "application/json", enabled: true }],
    query: [],
    body: { type: "json", content: '{"user":"bob"}' },
    auth: { type: "none" },
  };
}

function makeHtmlResponse() {
  return {
    requestId: "cli",
    status: 201,
    statusText: "Created",
    ok: true,
    timeMs: 24,
    size: 120,
    url: "https://api.example.test/login",
    resolvedUrl: "https://api.example.test/login",
    headers: [{ name: "Content-Type", value: "application/json" }],
    body: '{"token":"t-123","items":[{"id":2,"tags":["a"]},{"id":1,"tags":[]}],"ok":true}',
    bodyKind: "json",
    truncated: false,
  };
}

test("script modules are shared via WORKER_HELPERS_SOURCE (no second copy in CLI)", () => {
  assert.ok(WORKER_HELPERS_SOURCE.includes("function require(name)"));
  assert.ok(WORKER_HELPERS_SOURCE.includes("var cheerio ="));
  assert.ok(WORKER_HELPERS_SOURCE.includes("var pm ="));
});

test("lodash subset supports get/set/groupBy/sortBy/uniqBy/chunk/merge and prototype safety", async () => {
  const result = await runCliScript({
    code: `
      const data = { users: [{ name: 'b', role: 'u', age: 3 }, { name: 'a', role: 'u', age: 1 }, { name: 'c', role: 'admin', age: 2 }], nested: { list: [10, 20] } };
      setVar('firstAge', _.get(data, 'nested.list[0]'));
      setVar('fallback', _.get(data, 'missing.deep', 'def'));
      _.set(data, 'nested.created.ok', true);
      const grouped = _.groupBy(data.users, 'role');
      setVar('adminNames', _.join ? '' : grouped.admin.map(function(u) { return u.name; }).join(','));
      setVar('sorted', _.sortBy(data.users, 'age').map(function(u) { return u.name; }).join(''));
      setVar('uniq', _.uniqBy(data.users, 'role').length);
      setVar('chunks', JSON.stringify(_.chunk([1,2,3,4,5], 2)));
      setVar('merged', JSON.stringify(_.merge({ a: { x: 1, y: 1 } }, { a: { y: 2 }, b: 3 })));
      const malicious = {};
      _.set(malicious, '__proto__.polluted', 'yes');
      log(typeof ({}).polluted, getVar('nestedPolluted') || 'clean');
    `,
    request: makeRequest(),
  });
  assert.equal(result.error, null);
  assert.equal(result.variables.firstAge, "10");
  assert.equal(result.variables.fallback, "def");
  assert.equal(result.variables.adminNames, "c");
  assert.equal(result.variables.sorted, "acb");
  assert.equal(result.variables.uniq, "2");
  assert.equal(result.variables.chunks, "[[1,2],[3,4],[5]]");
  assert.equal(result.variables.merged, '{"a":{"x":1,"y":2},"b":3}');
  assert.deepEqual(result.logs, ["undefined clean"]);
});

test("crypto / crypto-js / require('crypto') produce correct MD5, SHA1, SHA256 and HMAC vectors", async () => {
  const result = await runCliScript({
    code: `
      const c = require('crypto');
      log(c.createHash('md5').update('abc').digest('hex'));
      log(c.createHash('sha256').update('abc').digest('hex'));
      log(c.createHash('sha1').update('abc').digest('hex'));
      log(c.createHmac('sha256', 'key').update('text').digest('hex'));
      log(crypto.md5('中文'), crypto.sha1('中文').length, crypto.sha256('中文').length);
      const CryptoJS = require('crypto-js');
      log(CryptoJS.MD5('abc').toString(), CryptoJS.SHA256('abc').toString(), CryptoJS.HmacSHA256('text', 'key').toString());
      log(crypto.randomBytes(16).toString('hex').length);
    `,
    request: makeRequest(),
  });
  assert.equal(result.error, null);
  const expected = [
    nodeCrypto.createHash("md5").update("abc").digest("hex"),
    nodeCrypto.createHash("sha256").update("abc").digest("hex"),
    nodeCrypto.createHash("sha1").update("abc").digest("hex"),
    nodeCrypto.createHmac("sha256", "key").update("text").digest("hex"),
  ];
  assert.equal(result.logs[0], expected[0]);
  assert.equal(result.logs[1], expected[1]);
  assert.equal(result.logs[2], expected[2]);
  assert.equal(result.logs[3], expected[3]);
  const [zhMd5, zhSha1Len, zhSha256Len] = result.logs[4].split(" ");
  assert.equal(zhMd5, nodeCrypto.createHash("md5").update("中文").digest("hex"));
  assert.equal(Number(zhSha1Len), 40);
  assert.equal(Number(zhSha256Len), 64);
  assert.equal(result.logs[5], `${expected[0]} ${expected[1]} ${expected[3]}`);
  assert.equal(result.logs[6], "32");
});

test("cheerio and XML parser support CSS subset selectors, text/html/attr, and entities", async () => {
  const result = await runCliScript({
    code: `
      const $ = cheerio.load('<div id="root" class="box"><ul class="items"><li class="item active" data-id="1">A &amp; B</li><li class="item" data-id="2">Two</li></ul><span title="t">hi</span></div>');
      log($('.item').length, $('.active').text(), $('li[data-id="2"]').text(), $('#root > ul').length);
      log($('span[title]').attr('title'), $('ul').html().includes('data-id="1"'));
      const out = [];
      $('.item').each(function (i) { out.push($(this) ? i + ':' + this.attrs['data-id'] : i); });
      log(out.join(','));
      const xml = require('xml').parse('<root><item code="x1">hello</item><item code="x2">world</item></root>');
      log(xml('item[code="x2"]').text(), parseXml('<a><b>42</b></a>')('b').text());
    `,
    request: makeRequest(),
  });
  assert.equal(result.error, null);
  assert.deepEqual(result.logs, [
    "2 A & B Two 1",
    "t true",
    "0:1,1:2",
    "world 42",
  ]);
});

test("Postman pm.* compatibility covers pm.test, pm.expect, pm.response, and scopes", async () => {
  const result = await runCliScript({
    code: `
      pm.test('状态码为 201 且 token 存在', function () {
        pm.expect(pm.response.code).to.eql(201);
        pm.expect(pm.response.responseTime).to.be.above(1);
        pm.expect(pm.response.json().token).to.equal('t-123');
        pm.expect(pm.response.text()).to.include('items');
        pm.expect(pm.response.to.have.status(201)).to.be.ok();
      });
      pm.environment.set('PM_ENV', 'env-val');
      pm.globals.set('PM_GLOB', 'glob-val');
      pm.collectionVariables.set('PM_COL', 'col-val');
      pm.variables.set('PM_VAR', 'var-val');
      log(pm.environment.get('PM_ENV'), pm.globals.get('PM_GLOB'), pm.collectionVariables.get('PM_COL'), pm.variables.get('PM_VAR'));
      log(pm.request.method, String(pm.request.url), pm.info.requestName);
      pm.test('故意失败以验证 message', function () { pm.expect(1).to.equal(2); });
    `,
    request: makeRequest(),
    response: makeHtmlResponse(),
  });
  assert.equal(result.error, null);
  const byName = Object.fromEntries(result.tests.map((t) => [t.name, t]));
  assert.equal(byName["状态码为 201 且 token 存在"].ok, true, byName["状态码为 201 且 token 存在"].message);
  assert.equal(byName["故意失败以验证 message"].ok, false);
  assert.match(byName["故意失败以验证 message"].message, /2/);
  assert.deepEqual(result.logs, [
    "env-val glob-val col-val var-val",
    "POST https://api.example.test/login 登录接口",
  ]);
});

test("require whitelist rejects fs / child_process / path / external modules", async () => {
  for (const modName of ["fs", "node:fs", "child_process", "path", "http", "axios", "./local-file"]) {
    const result = await runCliScript({
      code: `require(${JSON.stringify(modName)});`,
      request: makeRequest(),
    });
    assert.ok(result.error, `require(${modName}) should fail`);
    assert.match(result.error, /白名单/);
  }
  // Requiring inside pm.test fails only that test, without crashing the script.
  const soft = await runCliScript({
    code: `pm.test('no fs', function () { require('fs'); }); log('after');`,
    request: makeRequest(),
  });
  assert.equal(soft.error, null);
  assert.equal(soft.tests[0].ok, false);
  assert.match(soft.tests[0].message, /白名单/);
  assert.deepEqual(soft.logs, ["after"]);
});
