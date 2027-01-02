/**
 * transfer.ts 纯逻辑测试：Postman / OpenAPI(JSON+YAML) / cURL 导入，
 * OpenAPI / Markdown 导出与格式检测。Node 22 原生剥离 TS 类型。
 */
import assert from "node:assert/strict";
import test from "node:test";
import { emptyDoc, normalizeRequest } from "../src/lib/defaults.ts";
import {
  detectFormat,
  exportMarkdown,
  exportOpenApi,
  importCurl,
  importOpenApi,
  importPostman,
  importPostmanEnvironment,
  previewImport,
} from "../src/lib/transfer.ts";
import { parseMinimalYaml } from "../src/lib/transfer/yaml.ts";
import { normalizeImportedStrings } from "../src/lib/transfer/shared.ts";
import { normalizeHttpMethod } from "../src/types.ts";

test("自定义 HTTP 方法：合法 RFC token 通过，非法字符/控制字符被拒绝", () => {
  assert.equal(normalizeHttpMethod("propfind"), "PROPFIND");
  assert.equal(normalizeHttpMethod(" M-SEARCH "), "M-SEARCH");
  assert.equal(normalizeHttpMethod("REPORT"), "REPORT");
  for (const bad of ["", "GET\r\nX-Bad: 1", "FOO BAR", "FOO/BAR", "方法", "X".repeat(33)]) {
    assert.equal(normalizeHttpMethod(bad), null, bad);
  }

  const postman = importPostman(JSON.stringify({
    info: { name: "dav" },
    item: [
      { name: "list", request: { method: "propfind", url: "https://example.com/dav" } },
      { name: "bad", request: { method: "BAD METHOD", url: "https://example.com/dav" } },
    ],
  }));
  assert.equal(postman.collections[0].items[0].method, "PROPFIND");
  assert.equal(postman.collections[0].items[1].method, "GET");
  assert.ok(postman.warnings.some((w) => w.includes("BAD METHOD")));

  const curl = importCurl("curl -X PROPFIND https://example.com/dav");
  assert.equal(curl.collections[0].items[0].method, "PROPFIND");
  assert.equal(normalizeRequest({ method: "mkcol" }).method, "MKCOL");
  assert.equal(normalizeRequest({ method: "GET\r\nInjected: 1" }).method, "GET");
});

function snapshot(collections, environments = []) {
  return {
    version: 1,
    seeded: false,
    collections,
    environments,
    activeEnvironmentId: null,
    history: [],
    cases: [],
    settings: { timeoutSecs: 30, followRedirects: true, verifyTls: true },
  };
}

// ------------------------------------------------------------ detectFormat ----

test("detectFormat 识别 postman / openapi / 未知", () => {
  assert.equal(detectFormat('{"info":{"schema":".../v2.1.0/collection.json","name":"x"}}'), "unknown");
  const postman = JSON.stringify({
    info: { name: "x", schema: "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
  });
  assert.equal(detectFormat(postman), "postman");
  assert.equal(detectFormat('{"openapi":"3.0.0","info":{},"paths":{}}'), "openapi");
  assert.equal(detectFormat("openapi: 3.0.0\ninfo:\n  title: x"), "openapi");
  assert.equal(detectFormat("curl -X POST http://x.io"), "unknown");
  assert.equal(detectFormat("   "), "unknown");
});

test("Digest 认证在 Postman 与 OpenAPI 之间无损映射", () => {
  const postman = JSON.stringify({
    info: {
      name: "Digest API",
      schema: "https://schema.getpostman.com/json/collection/v2.1.0/collection.json",
    },
    item: [{
      name: "Protected",
      request: {
        method: "GET",
        url: "https://api.example.test/protected",
        auth: {
          type: "digest",
          digest: [
            { key: "username", value: "alice" },
            { key: "password", value: "{{password}}" },
          ],
        },
      },
    }],
  });
  const imported = importPostman(postman);
  assert.deepEqual(imported.collections[0].items[0].auth, {
    type: "digest",
    username: "alice",
    password: "{{password}}",
  });

  const exported = JSON.parse(exportOpenApi(snapshot(imported.collections)));
  assert.deepEqual(exported.components.securitySchemes.digestAuth, {
    type: "http",
    scheme: "digest",
  });

  const openapi = JSON.stringify({
    openapi: "3.1.0",
    info: { title: "Digest", version: "1" },
    components: {
      securitySchemes: { digest: { type: "http", scheme: "digest" } },
    },
    security: [{ digest: [] }],
    paths: {
      "/protected": {
        get: { responses: { 200: { description: "ok" } } },
      },
    },
  });
  const fromOpenApi = importOpenApi(openapi);
  assert.deepEqual(fromOpenApi.collections[0].items[0].auth, {
    type: "digest",
    username: "",
    password: "",
  });
});

// ------------------------------------------------------------ importPostman ----

const POSTMAN = JSON.stringify({
  info: {
    name: "Demo API",
    schema: "https://schema.getpostman.com/json/collection/v2.1.0/collection.json",
  },
  auth: { type: "basic", basic: [{ key: "username", value: "u" }, { key: "password", value: "p" }] },
  item: [
    {
      name: "用户",
      item: [
        {
          name: "登录",
          item: [
            {
              name: "登录接口",
              request: {
                method: "POST",
                url: {
                  raw: "https://api.example.com/login?page=1",
                  query: [{ key: "page", value: "1" }],
                },
                header: [{ key: "Content-Type", value: "application/json" }],
                body: { mode: "raw", raw: '{"user":"amy"}', options: { raw: { language: "json" } } },
                auth: { type: "bearer", bearer: [{ key: "token", value: "t-1" }] },
                description: "登录说明",
              },
            },
          ],
        },
      ],
    },
    {
      name: "表单提交",
      request: {
        method: "POST",
        url: "https://api.example.com/form",
        body: {
          mode: "urlencoded",
          urlencoded: [{ key: "a", value: "1" }, { key: "b", value: "2", disabled: true }],
        },
      },
    },
    {
      name: "上传头像",
      request: {
        method: "POST",
        url: "https://api.example.com/avatar",
        body: {
          mode: "formdata",
          formdata: [{ key: "file", type: "file", src: "/tmp/a.png" }, { key: "note", value: "hi" }],
        },
      },
    },
  ],
});

test("importPostman 解析嵌套 folder、json body 与请求级 auth", () => {
  const r = importPostman(POSTMAN);
  assert.equal(r.collections.length, 1);
  assert.equal(r.collections[0].name, "Demo API");
  assert.equal(r.collections[0].items.length, 3);

  const login = r.collections[0].items[0];
  assert.equal(login.folder, "用户/登录");
  assert.equal(login.method, "POST");
  assert.equal(login.url, "https://api.example.com/login");
  assert.deepEqual(login.query.map((q) => [q.key, q.value, q.enabled]), [["page", "1", true]]);
  assert.equal(login.body.type, "json");
  assert.equal(login.body.content, '{"user":"amy"}');
  assert.equal(login.auth.type, "bearer");
  assert.equal(login.auth.token, "t-1");
  assert.equal(login.doc.description, "登录说明");

  const form = r.collections[0].items[1];
  assert.equal(form.folder, "");
  assert.equal(form.body.type, "formUrlEncoded");
  assert.equal(form.body.items[1].enabled, false);
  // 集合级 auth 进入集合作用域，未声明 auth 的请求保留 inherit 以便继承
  assert.deepEqual(r.collections[0].auth, { type: "basic", username: "u", password: "p" });
  assert.deepEqual(form.auth, { type: "inherit" });
});

test("importPostman 处理 multipart 文件部分并给出 warning", () => {
  const r = importPostman(POSTMAN);
  const upload = r.collections[0].items[2];
  assert.equal(upload.body.type, "formData");
  const filePart = upload.body.items[0];
  assert.equal(filePart.file, true);
  assert.equal(filePart.fileName, "a.png");
  assert.ok(r.warnings.some((w) => w.includes("file") && w.includes("a.png")));
});

test("importPostman 拒绝非 JSON 输入", () => {
  assert.throws(() => importPostman("{oops"), /不是合法 JSON/);
});

test("importPostman 保留集合/文件夹 auth 与 event 脚本，并让请求继承文件夹配置", () => {
  const r = importPostman(
    JSON.stringify({
      info: { name: "继承", schema: "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
      auth: { type: "bearer", bearer: [{ key: "token", value: "collection-token" }] },
      event: [
        {
          listen: "prerequest",
          script: { type: "text/javascript", exec: ["// collection pre", "vars.set('a', 1);"] },
        },
        { listen: "test", script: { type: "text/javascript", exec: "// collection post" } },
      ],
      item: [
        {
          name: "管理",
          auth: { type: "basic", basic: [{ key: "username", value: "admin" }, { key: "password", value: "p" }] },
          event: [
            { listen: "prerequest", script: { type: "text/javascript", exec: ["// folder pre"] } },
          ],
          item: [
            { name: "子文件夹", item: [{ name: "接口", request: { method: "GET", url: "https://api.test/x" } }] },
          ],
        },
      ],
    }),
  );
  const collection = r.collections[0];
  assert.deepEqual(collection.auth, { type: "bearer", token: "collection-token" });
  assert.equal(collection.preScript, "// collection pre\nvars.set('a', 1);");
  assert.equal(collection.postScript, "// collection post");
  assert.deepEqual(collection.folderConfigs["管理"].auth, {
    type: "basic",
    username: "admin",
    password: "p",
  });
  assert.equal(collection.folderConfigs["管理"].preScript, "// folder pre");
  assert.equal(collection.items[0].folder, "管理/子文件夹");
  assert.deepEqual(collection.items[0].auth, { type: "inherit" }, "无请求级 auth 的接口保留继承");
});

// ------------------------------------------------------------ importOpenApi ----

const OPENAPI_JSON = JSON.stringify({
  openapi: "3.0.0",
  info: { title: "Pet" },
  servers: [{ url: "https://pet.example.com/v1" }],
  components: { securitySchemes: { s: { type: "http", scheme: "basic" } } },
  security: [{ s: [] }],
  paths: {
    "/pets": {
      get: {
        summary: "列表",
        tags: ["宠物"],
        parameters: [
          {
            name: "page",
            in: "query",
            required: true,
            description: "页码",
            schema: { type: "integer", example: 2 },
          },
          { name: "sess", in: "cookie", schema: { type: "string" } },
        ],
        responses: {
          "200": { description: "ok", content: { "application/json": { example: { pets: [] } } } },
        },
      },
      post: {
        summary: "创建",
        security: [],
        requestBody: {
          content: {
            "application/json": {
              schema: { type: "object", properties: { name: { type: "string" } }, required: ["name"] },
            },
          },
        },
      },
    },
    "/pets/{id}": {
      get: {
        summary: "详情",
        parameters: [{ name: "id", in: "path", required: true, schema: { type: "string" } }],
      },
    },
  },
});

test("importOpenApi(JSON)：servers 生成 baseUrl、paramMeta、示例响应与 security", () => {
  const r = importOpenApi(OPENAPI_JSON);
  assert.equal(r.collections[0].name, "Pet");
  assert.equal(r.environments[0].variables[0].key, "baseUrl");
  assert.equal(r.environments[0].variables[0].value, "https://pet.example.com/v1");

  const list = r.collections[0].items[0];
  assert.equal(list.method, "GET");
  assert.equal(list.url, "{{baseUrl}}/pets");
  assert.equal(list.folder, "宠物");
  assert.equal(list.auth.type, "basic");
  const page = list.query[0];
  const meta = list.doc.paramMeta[`q:${page.id}`];
  assert.equal(meta.required, true);
  assert.equal(meta.description, "页码");
  assert.equal(meta.example, "2");
  assert.equal(meta.type, "integer");
  assert.ok(r.warnings.some((w) => w.includes("sess") && w.includes("cookie")));
  assert.equal(list.doc.responses[0].status, 200);
  assert.ok(list.doc.responses[0].body.includes("pets"));

  const create = r.collections[0].items[1];
  assert.equal(create.auth.type, "none", "operation 级 security:[] 覆盖根级");
  assert.equal(create.body.type, "json");
  assert.deepEqual(JSON.parse(create.body.content), { name: "" }, "按 required 合成空示例");

  const detail = r.collections[0].items[2];
  assert.equal(detail.url, "{{baseUrl}}/pets/{id}", "path 参数保留原样");
  assert.deepEqual(
    detail.pathVariables?.map(({ key, value }) => ({ key, value })),
    [{ key: "id", value: "" }],
  );
  assert.ok(!r.warnings.some((w) => w.includes("id") && w.includes("path")));
});

test("importOpenApi 将 path 参数导入为 pathVariables 并保留示例值", () => {
  const spec = JSON.stringify({
    openapi: "3.0.0",
    info: { title: "Path API" },
    paths: {
      "/users/{userId}/posts/{postId}": {
        get: {
          parameters: [
            { name: "userId", in: "path", required: true, schema: { type: "integer" }, example: 7 },
            { name: "postId", in: "path", required: true, schema: { type: "string", example: "p-1" } },
            { name: "page", in: "query", schema: { type: "integer" } },
          ],
        },
      },
    },
  });
  const r = importOpenApi(spec);
  const req = r.collections[0].items[0];
  assert.deepEqual(
    req.pathVariables?.map(({ key, value }) => ({ key, value })),
    [
      { key: "userId", value: "7" },
      { key: "postId", value: "p-1" },
    ],
  );
  assert.ok(!r.warnings.some((w) => w.includes("位于 path")));
});

test("importOpenApi(YAML 子集)：缩进映射、列表与流式集合", () => {
  const yaml = `# 注释行应被忽略
openapi: 3.0.0
info:
  title: YAML API
servers:
  - url: https://yaml.example.com
paths:
  /ping:
    get:
      summary: ping
      parameters:
        - name: q
          in: query
          description: 查询词
          schema:
            type: string
            example: hello
  /data:
    post:
      summary: 提交
      requestBody:
        content:
          application/json:
            example: { "a": 1, "b": [true, null, "x"] }
`;
  const r = importOpenApi(yaml);
  assert.equal(r.collections[0].name, "YAML API");
  assert.equal(r.environments[0].variables[0].value, "https://yaml.example.com");
  const ping = r.collections[0].items[0];
  assert.equal(ping.method, "GET");
  assert.equal(ping.url, "{{baseUrl}}/ping");
  const q = ping.query[0];
  assert.equal(q.key, "q");
  assert.equal(ping.doc.paramMeta[`q:${q.id}`].example, "hello");
  const submit = r.collections[0].items[1];
  assert.deepEqual(JSON.parse(submit.body.content), { a: 1, b: [true, null, "x"] });
});

test("OpenAPI schema import preserves properties named __proto__", () => {
  const document = {
    openapi: "3.0.3",
    info: { title: "Proto", version: "1" },
    paths: {},
    components: {
      schemas: JSON.parse(
        '{"__proto__":{"type":"object","properties":{"__proto__":{"type":"string"}}}}',
      ),
    },
  };
  const result = importOpenApi(JSON.stringify(document));
  const model = result.dataModels.find((item) => item.name === "__proto__");
  assert.ok(model);
  const schema = JSON.parse(model.schemaText);
  assert.equal(Object.hasOwn(schema.properties, "__proto__"), true);
  assert.equal(Reflect.get(schema.properties, "__proto__").type, "string");
  assert.equal(Object.getPrototypeOf(schema.properties), Object.prototype);
});

test("YAML 块标量保留 Markdown 标题、空行、Tab 与后续映射", () => {
  const parsed = parseMinimalYaml(
    "description: |\n  # Heading\n\n  second\tline\nnext: 1\n",
  );
  assert.deepEqual(parsed, {
    description: "# Heading\n\nsecond\tline",
    next: 1,
  });
});

test("YAML 块标量遵守 strip chomping，且保留既有 clip 行为", () => {
  assert.deepEqual(
    parseMinimalYaml("a: |-\n  one\n  two\nb: >-\n  x\n  y\n"),
    { a: "one\ntwo", b: "x y" },
  );
  assert.deepEqual(
    parseMinimalYaml("a: |\n  one\n\n\nb: 1\n"),
    { a: "one\n\n", b: 1 },
  );
  assert.deepEqual(
    parseMinimalYaml("a: | # comment\n  one"),
    { a: "one" },
  );
});

test("YAML rejects unterminated quoted scalars", () => {
  assert.throws(() => parseMinimalYaml('a: "unterminated\n'), /引号未闭合/);
  assert.throws(() => parseMinimalYaml("a: 'unterminated\n"), /引号未闭合/);
});

test("YAML quoted scalars accept legal trailing comments without stripping hash content", () => {
  assert.deepEqual(
    parseMinimalYaml(
      'double: "value # kept" # trailing\nsingle: \'value # kept\' # trailing\nnext: 1\n',
    ),
    { double: "value # kept", single: "value # kept", next: 1 },
  );
});

test("YAML 折叠块保留段落换行，流式字符串转义和尾逗号正确往返", () => {
  assert.deepEqual(
    parseMinimalYaml(
      "message: >\n  first line\n  continued\n\n  second paragraph\n    indented\n  final\n",
    ),
    { message: "first line continued\nsecond paragraph\n  indented\nfinal\n" },
  );
  assert.deepEqual(
    parseMinimalYaml(
      "values: [\"line\\nbreak\", 'it''s', 2,]\nmap: {a: 1, \"quoted: key\": \"value\",}\n",
    ),
    {
      values: ["line\nbreak", "it's", 2],
      map: { a: 1, "quoted: key": "value" },
    },
  );
});

test("YAML mapping and flow parsing preserve __proto__ without changing the prototype", () => {
  const block = parseMinimalYaml("__proto__:\n  polluted: true\nnormal: ok\n");
  assert.equal(Object.hasOwn(block, "__proto__"), true);
  assert.equal(Object.getPrototypeOf(block), Object.prototype);
  assert.equal(Object.hasOwn(Reflect.get(block, "__proto__"), "polluted"), true);
  assert.equal(({}).polluted, undefined);

  const flow = parseMinimalYaml("__proto__: {polluted: true}\n");
  assert.equal(Object.hasOwn(flow, "__proto__"), true);
  assert.equal(Object.getPrototypeOf(flow), Object.prototype);
  assert.equal(Reflect.get(flow, "__proto__").polluted, true);

  const normalized = normalizeImportedStrings(
    JSON.parse('{"__proto__":{"name":"::name"},"normal":"::id"}'),
  );
  assert.equal(Object.hasOwn(normalized, "__proto__"), true);
  assert.equal(Object.getPrototypeOf(normalized), Object.prototype);
  assert.deepEqual(Reflect.get(normalized, "__proto__"), { name: "{{name}}" });
  assert.equal(normalized.normal, "{{id}}");
});

test("importOpenApi 对解析不了的输入抛出带说明的错误", () => {
  assert.throws(() => importOpenApi("{oops"), /合法 JSON/);
  assert.throws(
    () => importOpenApi("openapi: 3.0\npaths:\n  bad line without colon\n"),
    /建议先把文档转换为 JSON/,
  );
  assert.throws(() => importOpenApi(""), /内容为空/);
});

// ------------------------------------------------------------ importCurl ----

test("importCurl 解析多行续行、引号转义与 JSON body", () => {
  const cmd = [
    "curl -X POST 'https://api.example.com/users?page=1' \\",
    "  -H 'Content-Type: application/json' \\",
    '  -H "Authorization: Bearer abc" \\',
    "  --data-raw '{\"name\":\"amy\",\"age\":18}'",
  ].join("\n");
  const r = importCurl(cmd);
  assert.equal(r.warnings.length, 0);
  const req = r.collections[0].items[0];
  assert.equal(req.method, "POST");
  assert.equal(req.url, "https://api.example.com/users");
  assert.deepEqual(req.query.map((q) => [q.key, q.value]), [["page", "1"]]);
  assert.equal(req.body.type, "json");
  assert.equal(JSON.parse(req.body.content).name, "amy");
  assert.deepEqual(req.headers.map((h) => h.key), ["Content-Type", "Authorization"]);
  assert.equal(req.headers[1].value, "Bearer abc");
});

test("importCurl 解析 --location 开头的 OpenAI 风格多行 JSON body", () => {
  const cmd = [
    "curl --location 'https://api.openai.com/v1/chat/completions' \\",
    "--header 'Authorization: Bearer <token>' \\",
    "--header 'Content-Type: application/json' \\",
    "--data '{",
    '"model": "gpt-5",',
    '"messages": [',
    "{",
    '"role": "developer",',
    '"content": "You are a helpful assistant."',
    "},",
    "{",
    '"role": "user",',
    '"content": "Hello!"',
    "}",
    "]",
    "}'",
  ].join("\n");
  const r = importCurl(cmd);
  assert.deepEqual(r.warnings, []);
  const req = r.collections[0].items[0];
  assert.equal(req.method, "POST");
  assert.equal(req.url, "https://api.openai.com/v1/chat/completions");
  assert.deepEqual(req.headers.map((h) => [h.key, h.value]), [
    ["Authorization", "Bearer <token>"],
    ["Content-Type", "application/json"],
  ]);
  assert.equal(req.body.type, "json");
  const body = JSON.parse(req.body.content);
  assert.equal(body.model, "gpt-5");
  assert.deepEqual(body.messages.map((m) => m.role), ["developer", "user"]);
});

test("importCurl 不把布尔长参数或未知长参数后的 URL 当成取值吞掉", () => {
  const withBool = importCurl("curl --location --compressed https://api.example.com/v1/items");
  assert.deepEqual(withBool.warnings, []);
  assert.equal(withBool.collections[0].items[0].url, "https://api.example.com/v1/items");

  const withUnknown = importCurl("curl --retry 3 https://api.example.com/v1/items");
  assert.equal(withUnknown.collections[0].items[0].url, "https://api.example.com/v1/items");
  assert.ok(withUnknown.warnings.some((w) => w.includes("--retry")));

  const withGet = importCurl("curl --get 'http://x.io/search' -d 'kw=白 泡'");
  const getReq = withGet.collections[0].items[0];
  assert.equal(getReq.method, "GET");
  assert.deepEqual(getReq.query.map((q) => [q.key, q.value]), [["kw", "白 泡"]]);
});

test("importCurl 缺省 method、form 数据与 basic auth", () => {
  const post = importCurl("curl -u amy:secret -d 'a=1' -d 'b=2' http://x.io/search");
  const postReq = post.collections[0].items[0];
  assert.equal(postReq.method, "POST");
  assert.equal(postReq.body.type, "formUrlEncoded");
  assert.deepEqual(postReq.body.items.map((kv) => [kv.key, kv.value]), [["a", "1"], ["b", "2"]]);
  assert.deepEqual(postReq.auth, { type: "basic", username: "amy", password: "secret" });

  const get = importCurl("curl http://x.io");
  assert.equal(get.collections[0].items[0].method, "GET");
  assert.equal(get.collections[0].items[0].body.type, "none");

  const g = importCurl("curl -G 'http://x.io/search' --data-urlencode 'kw=白 泡'");
  const gReq = g.collections[0].items[0];
  assert.equal(gReq.method, "GET");
  assert.deepEqual(gReq.query.map((q) => [q.key, q.value]), [["kw", "白 泡"]]);
});

test("importCurl multipart、-X 覆盖、紧跟值与 $'' 引用", () => {
  const cmd = [
    "curl -XPUT --form 'file=@/tmp/a.png' --form 'note=hello' \\",
    "  $'http://x.io/up load' -k -s",
  ].join("\n");
  const r = importCurl(cmd);
  const req = r.collections[0].items[0];
  assert.equal(req.method, "PUT");
  assert.equal(req.url, "http://x.io/up load");
  assert.equal(req.body.type, "formData");
  const filePart = req.body.items[0];
  assert.equal(filePart.file, true);
  assert.equal(filePart.fileName, "a.png");
  assert.equal(req.body.items[1].value, "hello");
  assert.ok(r.warnings.some((w) => w.includes("a.png")));
});

test("importCurl 缺少 URL 时报错", () => {
  assert.throws(() => importCurl("curl -H 'X: 1'"), /没有找到 URL/);
  assert.throws(() => importCurl(""), /命令为空/);
});

// ------------------------------------------------------------ exportOpenApi ----

function exportFixture() {
  const doc = {
    ...emptyDoc(),
    summary: "创建",
    description: "创建用户说明",
    paramMeta: {
      "q:q1": { type: "integer", required: true, description: "页码", example: "" },
      "h:h1": { type: "string", required: false, description: "自定义标记", example: "" },
    },
    responses: [
      {
        id: "e1",
        name: "成功",
        status: 200,
        contentType: "application/json",
        body: '{"ok":true}',
        description: "",
      },
    ],
  };
  const item = normalizeRequest({
    id: "r1",
    name: "创建用户",
    method: "POST",
    url: "{{baseUrl}}/users",
    description: "",
    headers: [
      { id: "h1", key: "X-Flag", value: "1", enabled: true },
      { id: "h2", key: "Content-Type", value: "application/json", enabled: true },
    ],
    query: [{ id: "q1", key: "page", value: "2", enabled: true }],
    body: { type: "json", content: '{"name":"amy"}' },
    auth: { type: "basic", username: "u", password: "p" },
    doc,
  });
  const getItem = normalizeRequest({
    id: "r2",
    name: "查询用户",
    method: "GET",
    url: "{{baseUrl}}/users/{id}",
    query: [{ id: "q2", key: "full", value: "", enabled: true }],
  });
  return snapshot(
    [{ id: "c1", name: "集合A", items: [item, getItem] }],
    [
      {
        id: "env1",
        name: "测试环境",
        variables: [{ id: "v1", key: "baseUrl", value: "http://api.test", enabled: true }],
      },
    ],
  );
}

test("exportOpenApi 生成 paths、paramMeta 描述、securitySchemes 与响应示例", () => {
  const out = exportOpenApi(exportFixture());
  const oas = JSON.parse(out);
  assert.equal(oas.openapi, "3.0.3");
  assert.deepEqual(oas.servers, [{ url: "http://api.test" }]);

  const post = oas.paths["/users"].post;
  assert.equal(post.summary, "创建");
  assert.equal(post.description, "创建用户说明");
  assert.deepEqual(post.tags, ["集合A"]);
  assert.deepEqual(post.requestBody.content["application/json"].schema.example, { name: "amy" });

  const page = post.parameters.find((p) => p.name === "page");
  assert.equal(page.in, "query");
  assert.equal(page.required, true);
  assert.equal(page.description, "页码");
  assert.equal(page.schema.type, "integer");
  const flag = post.parameters.find((p) => p.name === "X-Flag");
  assert.equal(flag.description, "自定义标记");
  assert.ok(!post.parameters.some((p) => p.name.toLowerCase() === "content-type"), "Content-Type 头不进 parameters");

  assert.deepEqual(post.security, [{ basicAuth: [] }]);
  assert.equal(oas.components.securitySchemes.basicAuth.scheme, "basic");

  const get = oas.paths["/users/{id}"].get;
  const idParam = get.parameters.find((p) => p.in === "path");
  assert.equal(idParam.name, "id");
  assert.equal(idParam.required, true);

  assert.equal(post.responses["200"].description, "成功");
  assert.deepEqual(post.responses["200"].content["application/json"].example, { ok: true });
});

test("exportOpenApi → importOpenApi 往返保持方法/路径/文档", () => {
  const exported = exportOpenApi(exportFixture());
  const r = importOpenApi(exported);
  const create = r.collections[0].items.find((x) => x.url.endsWith("/users"));
  assert.equal(create.method, "POST");
  assert.equal(create.url, "{{baseUrl}}/users");
  assert.equal(create.doc.summary, "创建");
  assert.equal(create.auth.type, "basic");
  assert.equal(create.doc.responses[0].status, 200);
});

test("exportOpenApi 写入 pathVariables 的示例值并可回读", () => {
  const detail = normalizeRequest({
    id: "r-path",
    name: "详情",
    method: "GET",
    url: "{{baseUrl}}/users/{id}",
    pathVariables: [{ id: "pv1", key: "id", value: "42", enabled: true }],
  });
  const snap = snapshot(
    [{ id: "c1", name: "用户", items: [detail] }],
    [{
      id: "e1",
      name: "默认",
      variables: [{ id: "v1", key: "baseUrl", value: "https://api.test", enabled: true }],
    }],
  );
  const exported = JSON.parse(exportOpenApi(snap));
  const params = exported.paths["/users/{id}"].get.parameters;
  const pathParam = params.find((p) => p.in === "path" && p.name === "id");
  assert.deepEqual(pathParam, {
    name: "id",
    in: "path",
    required: true,
    schema: { type: "string" },
    example: "42",
  });
  const round = importOpenApi(JSON.stringify(exported));
  assert.deepEqual(
    round.collections[0].items[0].pathVariables?.map(({ key, value }) => ({ key, value })),
    [{ key: "id", value: "42" }],
  );
});

// ------------------------------------------------------------ exportMarkdown ----

test("exportMarkdown 输出接口章节、参数表与响应示例", () => {
  const md = exportMarkdown(exportFixture());
  assert.ok(md.includes("# 集合A"));
  assert.ok(md.includes("## POST {{baseUrl}}/users 创建用户"));
  assert.ok(md.includes("**创建**"));
  assert.ok(md.includes("**Query 参数**"));
  assert.ok(md.includes("| page | query | integer | 是 | 页码 | 2 |"));
  assert.ok(md.includes("**请求体**（JSON）"));
  assert.ok(md.includes('"name": "amy"') || md.includes('{"name":"amy"}'));
  assert.ok(md.includes("**响应示例**"));
  assert.ok(md.includes("### 成功（200）"));
  assert.ok(md.includes('"ok": true') || md.includes('{"ok":true}'));
});

test("exportMarkdown 渲染鉴权行、multipart 文件与空工作区", () => {
  const bearer = normalizeRequest({
    id: "r3",
    name: "Bearer 示例",
    method: "GET",
    url: "{{baseUrl}}/me",
    auth: { type: "bearer", token: "" },
    body: {
      type: "formData",
      items: [
        { id: "f1", key: "file", value: "", enabled: true, file: true, fileName: "a.png" },
      ],
    },
  });
  const md = exportMarkdown(snapshot([{ id: "c1", name: "C", items: [bearer] }]));
  assert.ok(md.includes("- 鉴权：Bearer"));
  assert.ok(md.includes("（文件 a.png）"));

  const empty = exportMarkdown(snapshot([]));
  assert.ok(empty.includes("空工作区"));
});

test("导出解析集合级 inherit 鉴权，且不改写工作区", () => {
  const item = normalizeRequest({
    id: "r9",
    name: "继承示例",
    method: "GET",
    url: "{{baseUrl}}/me",
    auth: { type: "inherit" },
  });
  const snap = snapshot([
    {
      id: "c9",
      name: "C",
      auth: { type: "bearer", token: "live-token-should-not-leak" },
      items: [item],
    },
  ]);
  const oas = JSON.parse(exportOpenApi(snap));
  assert.deepEqual(oas.paths["/me"].get.security, [{ bearerAuth: [] }]);
  assert.equal(oas.components.securitySchemes.bearerAuth.scheme, "bearer");
  const md = exportMarkdown(snap);
  assert.ok(md.includes("- 鉴权：Bearer"), "Markdown 也应描述解析后的集合鉴权");
  assert.ok(!md.includes("live-token-should-not-leak"));
  assert.deepEqual(snap.collections[0].items[0].auth, { type: "inherit" });
});

test("Markdown 导出绝不写入明文 token / 密码 / API Key", () => {
  const auths = [
    { type: "bearer", token: "live-bearer-SECRET-991" },
    { type: "basic", username: "amy", password: "live-basic-SECRET-991" },
    { type: "apiKey", key: "X-Api-Key", value: "live-header-SECRET-991", location: "header" },
    { type: "apiKey", key: "access_token", value: "live-query-SECRET-991", location: "query" },
  ];
  const items = auths.map((auth, index) =>
    normalizeRequest({
      id: `rx${index}`,
      name: `接口${index}`,
      method: "GET",
      url: `{{baseUrl}}/p${index}`,
      auth,
    }),
  );
  const md = exportMarkdown(snapshot([{ id: "cx", name: "C", items }]));
  for (const secret of [
    "live-bearer-SECRET-991",
    "live-basic-SECRET-991",
    "live-header-SECRET-991",
    "live-query-SECRET-991",
  ]) {
    assert.ok(!md.includes(secret), `${secret} 不应出现在导出文档`);
  }
  assert.ok(md.includes("{{token}}"));
  assert.ok(md.includes("{{password}}"));
  assert.ok(md.includes("{{apiKey}}"));
  assert.ok(md.includes("X-Api-Key"), "非机密的 key 名仍需保留，文档才可用");
});

// -------------------------------------------------------- 空集合边界 ----

test("空 Postman 集合与无 paths 的 OpenAPI 记 warning 而不抛错", () => {
  const p = importPostman(
    JSON.stringify({ info: { name: "空", schema: "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" }, item: [] }),
  );
  assert.equal(p.collections[0].items.length, 0);
  assert.ok(p.warnings.some((w) => w.includes("没有")));
  const o = importOpenApi(JSON.stringify({ openapi: "3.0.0", info: { title: "空" } }));
  assert.equal(o.collections[0].items.length, 0);
  assert.ok(o.warnings.length > 0);
});

// ------------------------------------------- Postman 变量与环境文件 ----

const POSTMAN_WITH_VARS = JSON.stringify({
  info: {
    name: "Var API",
    schema: "https://schema.getpostman.com/json/collection/v2.1.0/collection.json",
  },
  variable: [
    { key: "baseUrl", value: "https://api.example.com" },
    { key: "token", value: "t-secret", type: "string" },
    { key: "off", value: "disabled", disabled: true },
  ],
  item: [
    {
      name: "分组",
      variable: [{ key: "tenant", value: "acme" }],
      item: [
        {
          name: "列表",
          request: {
            method: "GET",
            url: "::baseUrl/users/:id?token=::token&x=1",
            header: [{ key: "X-Tenant", value: "::tenant" }],
            body: { mode: "raw", raw: '{"note":"::tenant"}', options: { raw: { language: "json" } } },
          },
        },
      ],
    },
  ],
});

test("importPostman 把集合/分组 variable 映射到集合与文件夹作用域，并把 ::name 归一化为 {{name}}", () => {
  const r = importPostman(POSTMAN_WITH_VARS);
  assert.equal(r.collections.length, 1);
  assert.equal(r.environments.length, 0, "集合变量不再汇总成环境");
  assert.deepEqual(
    r.collections[0].variables.map((v) => [v.key, v.value, v.enabled]),
    [
      ["baseUrl", "https://api.example.com", true],
      ["token", "t-secret", true],
      ["off", "disabled", false],
    ],
  );
  assert.deepEqual(
    r.collections[0].folderConfigs["分组"].variables.map((v) => [v.key, v.value, v.enabled]),
    [["tenant", "acme", true]],
    "分组变量进入 folderConfigs，而不是顶层集合变量",
  );

  const item = r.collections[0].items[0];
  assert.equal(item.url, "{{baseUrl}}/users/:id", "单冒号路径变量 :id 必须保留");
  assert.deepEqual(item.query.map((q) => [q.key, q.value]), [["token", "{{token}}"], ["x", "1"]]);
  assert.equal(item.headers[0].value, "{{tenant}}");
  assert.equal(item.body.content, '{"note":"{{tenant}}"}');
});

test("::name 归一化不误伤 http://、IPv6 与标准 {{变量}}", () => {
  const raw = JSON.stringify({
    info: { name: "n", schema: "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
    item: [
      {
        name: "mixed",
        request: {
          method: "GET",
          url: "https://api.example.com:8080/v1/{{id}}",
          header: [{ key: "X-Host", value: "[::1]" }],
        },
      },
    ],
  });
  const item = importPostman(raw).collections[0].items[0];
  assert.equal(item.url, "https://api.example.com:8080/v1/{{id}}");
  assert.equal(item.headers[0].value, "[::1]");
});

const POSTMAN_ENV = JSON.stringify({
  id: "e-1",
  name: "Local",
  values: [
    { key: "baseUrl", value: "http://127.0.0.1:8000", type: "default", enabled: true },
    { key: "apiKey", value: "", type: "secret", enabled: true },
  ],
  _postman_variable_scope: "environment",
});

test("detectFormat 识别 Postman 环境文件且不误伤集合 / OpenAPI / HAR", () => {
  assert.equal(detectFormat(POSTMAN_ENV), "postman-env");
  assert.equal(detectFormat(POSTMAN), "postman");
  assert.equal(detectFormat(JSON.stringify({ openapi: "3.0.0", info: {} })), "openapi");
  assert.equal(detectFormat(JSON.stringify({ log: { entries: [] } })), "har");
});

test("importPostmanEnvironment 只生成环境并提示 secret 空值", () => {
  const r = importPostmanEnvironment(POSTMAN_ENV);
  assert.equal(r.collections.length, 0);
  assert.equal(r.environments.length, 1);
  assert.equal(r.environments[0].name, "Local");
  assert.deepEqual(
    r.environments[0].variables.map((v) => [v.key, v.value]),
    [["baseUrl", "http://127.0.0.1:8000"], ["apiKey", ""]],
  );
  assert.ok(r.warnings.some((w) => w.includes("secret")));
});

test("importPostmanEnvironment 拒绝非法 JSON / 空 values", () => {
  assert.throws(() => importPostmanEnvironment("{oops"), /不是合法 JSON/);
  assert.throws(() => importPostmanEnvironment(JSON.stringify({ name: "x", values: [] })), /没有 values/);
});

// ------------------------------------------------------- previewImport ----

test("previewImport 只读解析 Postman 集合，给出集合/接口/环境/变量摘要", () => {
  const p = previewImport(POSTMAN_WITH_VARS);
  assert.equal(p.error, null);
  assert.equal(p.format, "postman");
  assert.deepEqual(p.collectionNames, ["Var API"]);
  assert.equal(p.requestCount, 1);
  assert.deepEqual(p.environmentNames, [], "集合/分组变量不再生成环境");
  assert.deepEqual(p.variableNames, ["baseUrl", "token", "off", "tenant"]);
});

test("previewImport 解析环境文件不产生集合，失败时返回 error 而非抛出", () => {
  const p = previewImport(POSTMAN_ENV);
  assert.equal(p.format, "postman-env");
  assert.equal(p.collectionNames.length, 0);
  assert.equal(p.requestCount, 0);
  assert.deepEqual(p.variableNames, ["baseUrl", "apiKey"]);

  // 缺少 URL 的 cURL 片段必定解析失败，但预览必须返回 error 而不是抛异常。
  const bad = previewImport("curl -X POST -H 'Content-Type: application/json'");
  assert.equal(bad.format, "curl");
  assert.ok(bad.error, "解析失败应通过 error 返回");
  assert.match(bad.error, /URL/);
  assert.equal(bad.requestCount, 0);
});
