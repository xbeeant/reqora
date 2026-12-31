import test from "node:test";
import assert from "node:assert/strict";
import {
  MAX_BULK_ROWS,
  applyBulkEdit,
  applyCaseStyle,
  itemsToBulkText,
  parseBulkText,
  parseUrlQueryPaste,
  serializeBulkRows,
} from "../src/lib/bulkParams.ts";

const kvRow = (id, key, value, extra = {}) => ({ id, key, value, enabled: true, ...extra });
const rowsOf = (text, format = "kv") => parseBulkText(text, format).rows;

test("kv: colon / equals / tab separators, blank lines and comments", () => {
  const text = [
    "a:b",
    "page = 2",
    "flag\ttrue",
    "",
    "   ",
    "# 这是一行注释",
    "// 也是注释",
    "bare_key",
  ].join("\r\n");
  assert.deepEqual(rowsOf(text), [
    { key: "a", value: "b", description: "" },
    { key: "page", value: "2", description: "" },
    { key: "flag", value: "true", description: "" },
    { key: "bare_key", value: "", description: "" },
  ]);
});

test("kv: colons inside values survive; quoted keys with colons work", () => {
  assert.deepEqual(rowsOf("callback: http://example.com:8080/hook"), [
    { key: "callback", value: "http://example.com:8080/hook", description: "" },
  ]);
  assert.deepEqual(rowsOf('"a:b": "x:y"'), [
    { key: "a:b", value: "x:y", description: "" },
  ]);
  assert.deepEqual(rowsOf("token=abc=def"), [
    { key: "token", value: "abc=def", description: "" },
  ]);
});

test("kv: separator choice preserves tabs and spaces in values", () => {
  assert.deepEqual(rowsOf("a=b\tc"), [
    { key: "a", value: "b\tc", description: "" },
  ]);
  assert.deepEqual(rowsOf("description: time: 12:00"), [
    { key: "description", value: "time: 12:00", description: "" },
  ]);
});

test("json: nested objects and arrays flatten to dotted / indexed paths", () => {
  const text = JSON.stringify({
    user: { id: 1, name: "Ada", active: true, extra: null },
    list: [{ id: 2 }, 3],
    empty: {},
  });
  assert.deepEqual(rowsOf(text, "json"), [
    { key: "user.id", value: "1", description: "" },
    { key: "user.name", value: "Ada", description: "" },
    { key: "user.active", value: "true", description: "" },
    { key: "user.extra", value: "", description: "" },
    { key: "list[0].id", value: "2", description: "" },
    { key: "list[1]", value: "3", description: "" },
    { key: "empty", value: "{}", description: "" },
  ]);
});

test("json: empty input is valid, malformed input reports a readable error", () => {
  assert.deepEqual(parseBulkText("  ", "json"), { rows: [], error: null, truncated: false });
  const bad = parseBulkText('{"a":', "json");
  assert.equal(bad.rows.length, 0);
  assert.match(bad.error, /^JSON 解析失败：/);
});

test("json: exact row limit only reports truncation when data is dropped", () => {
  const atLimit = parseBulkText(
    JSON.stringify(Array.from({ length: MAX_BULK_ROWS }, (_, index) => index)),
    "json",
  );
  assert.equal(atLimit.rows.length, MAX_BULK_ROWS);
  assert.equal(atLimit.truncated, false);

  const overLimit = parseBulkText(
    JSON.stringify(Array.from({ length: MAX_BULK_ROWS + 1 }, (_, index) => index)),
    "json",
  );
  assert.equal(overLimit.rows.length, MAX_BULK_ROWS);
  assert.equal(overLimit.truncated, true);
});

test("desc: last column is the description, colons in the value survive", () => {
  assert.deepEqual(
    rowsOf("page: 1: 页码\nurl: http://x:8080/a: 回调地址\nkeyword\tabc\t搜索词", "desc"),
    [
      { key: "page", value: "1", description: "页码" },
      { key: "url", value: "http://x:8080/a", description: "回调地址" },
      { key: "keyword", value: "abc", description: "搜索词" },
    ],
  );
  assert.deepEqual(rowsOf("bare: value", "desc"), [
    { key: "bare", value: "value", description: "" },
  ]);
});

test("parsing is bounded and reports truncation", () => {
  const text = Array.from({ length: MAX_BULK_ROWS + 3 }, (_, i) => `k${i}:v${i}`).join("\n");
  const result = parseBulkText(text, "kv");
  assert.equal(result.truncated, true);
  assert.equal(result.rows.length, MAX_BULK_ROWS);
  assert.equal(result.rows[0].key, "k0");
});

test("cell truncation counts Unicode characters without splitting surrogate pairs", () => {
  const emoji = "😀";
  const atLimit = parseBulkText(`k:${emoji.repeat(4096)}`, "kv").rows[0].value;
  assert.equal(atLimit, emoji.repeat(4096));
  const overLimit = parseBulkText(`k:${emoji.repeat(4097)}`, "kv").rows[0].value;
  assert.equal(overLimit, emoji.repeat(4096));
});

test("case styles: camel / pascal / snake, non-ASCII keys untouched", () => {
  assert.equal(applyCaseStyle("user_name", "camel"), "userName");
  assert.equal(applyCaseStyle("user-name", "pascal"), "UserName");
  assert.equal(applyCaseStyle("UserID", "snake"), "user_id");
  assert.equal(applyCaseStyle("user_name", "as-is"), "user_name");
  assert.equal(applyCaseStyle("用户名", "camel"), "用户名");
  assert.equal(applyCaseStyle("!!!", "snake"), "!!!");
});

test("serialize: all three formats round-trip through their parser", () => {
  const rows = [
    { key: "page", value: "1", description: "页码" },
    { key: "url", value: "http://x:8080", description: "回调地址" },
  ];
  for (const format of ["kv", "json", "desc"]) {
    const text = serializeBulkRows(rows, format);
    const parsed = rowsOf(text, format);
    assert.equal(parsed.length, rows.length, `${format}: row count`);
    assert.equal(parsed[0].key, "page");
    assert.equal(parsed[1].value, "http://x:8080");
  }
  assert.equal(rowsOf(serializeBulkRows(rows, "desc"), "desc")[0].description, "页码");
  assert.equal(serializeBulkRows([], "json"), "{}");
});

test("serialize: 引号内的换行与分隔符可以完整往返", () => {
  const rows = [
    {
      key: "x=y\tz",
      value: "第一行\n第二行:含冒号\t含制表符",
      description: "说明\t含制表符",
    },
  ];
  for (const format of ["kv", "desc"]) {
    const text = serializeBulkRows(rows, format);
    const parsed = parseBulkText(text, format);
    assert.equal(parsed.error, null);
    assert.equal(parsed.rows.length, 1, `${format}: 多行单元格不应被拆成多行`);
    assert.equal(parsed.rows[0].key, rows[0].key);
    assert.equal(parsed.rows[0].value, rows[0].value);
    if (format === "desc") {
      assert.equal(parsed.rows[0].description, rows[0].description);
    }
  }
});

test("JSON bulk serialization and parsing preserve __proto__ as a key", () => {
  const text = serializeBulkRows(
    [
      { key: "__proto__", value: "kept", description: "" },
      { key: "normal", value: "ok", description: "" },
    ],
    "json",
  );
  const object = JSON.parse(text);
  assert.equal(Object.hasOwn(object, "__proto__"), true);
  assert.equal(Reflect.get(object, "__proto__"), "kept");
  assert.deepEqual(
    parseBulkText(text, "json").rows.map((row) => [row.key, row.value]),
    [
      ["__proto__", "kept"],
      ["normal", "ok"],
    ],
  );
});

test("unquoted mid-cell quotes stay literal and do not swallow following rows", () => {
  assert.deepEqual(rowsOf('a=foo"bar\nb=2'), [
    { key: "a", value: 'foo"bar', description: "" },
    { key: "b", value: "2", description: "" },
  ]);
  assert.deepEqual(rowsOf('note: a"b: 说明\nnext: ok: 下一条', "desc"), [
    { key: "note", value: 'a"b', description: "说明" },
    { key: "next", value: "ok", description: "下一条" },
  ]);
  assert.deepEqual(rowsOf('foo"bar=baz'), [
    { key: 'foo"bar', value: "baz", description: "" },
  ]);
});

test("unclosed quoted cells are rejected instead of swallowing following rows", () => {
  for (const format of ["kv", "desc"]) {
    const parsed = parseBulkText('a: "unterminated\nb: 2', format);
    assert.deepEqual(parsed.rows, []);
    assert.match(parsed.error ?? "", /引号未闭合/);
    assert.equal(parsed.truncated, false);
  }
});

test("itemsToBulkText drops blank rows and preserves values with colons", () => {
  const items = [
    kvRow("r1", "page", "1"),
    kvRow("r2", "", "orphan value"),
    kvRow("r3", "callback", "http://x:8080"),
  ];
  assert.equal(itemsToBulkText(items), "page: 1\ncallback: http://x:8080");
  assert.deepEqual(rowsOf(itemsToBulkText(items)).map((row) => row.value), [
    "1",
    "http://x:8080",
  ]);
});

test("applyBulkEdit replace: keeps row id / enabled / secret for matching keys", () => {
  const existing = [
    kvRow("r1", "page", "1", { enabled: false, secret: true }),
    kvRow("r2", "old", "x"),
    kvRow("r3", "", "trailing blank"),
  ];
  const { items, descriptions } = applyBulkEdit({
    existing,
    rows: [
      { key: "page", value: "2", description: "页码" },
      { key: "keyword", value: "abc", description: "" },
    ],
    caseStyle: "as-is",
    mode: "replace",
  });
  assert.equal(items.length, 2);
  assert.equal(items[0].id, "r1");
  assert.equal(items[0].enabled, false);
  assert.equal(items[0].secret, true);
  assert.equal(items[0].value, "2");
  assert.notEqual(items[1].id, "__placeholder__");
  assert.equal(items[1].enabled, true);
  assert.deepEqual(descriptions, { r1: "页码" });
});

test("applyBulkEdit append: untouched rows stay, blank rows are cleaned", () => {
  const existing = [kvRow("r1", "page", "1"), kvRow("r2", "", "")];
  const { items } = applyBulkEdit({
    existing,
    rows: [{ key: "keyword", value: "abc", description: "" }],
    caseStyle: "as-is",
    mode: "append",
  });
  assert.deepEqual(items.map((row) => row.key), ["page", "keyword"]);
});

test("applyBulkEdit: case rename still reuses the original row id", () => {
  const existing = [kvRow("r1", "user_name", "Ada")];
  const { items, descriptions } = applyBulkEdit({
    existing,
    rows: [{ key: "user_name", value: "Grace", description: "用户名" }],
    caseStyle: "camel",
    mode: "replace",
  });
  assert.equal(items[0].id, "r1");
  assert.equal(items[0].key, "userName");
  assert.equal(items[0].value, "Grace");
  assert.deepEqual(descriptions, { r1: "用户名" });
});

test("applyBulkEdit: duplicate keys collapse, empty keys are ignored, ids are unique", () => {
  const { items, descriptions } = applyBulkEdit({
    existing: [],
    rows: [
      { key: "page", value: "1", description: "第一版" },
      { key: "page", value: "2", description: "页码" },
      { key: "", value: "ignored", description: "" },
    ],
    caseStyle: "as-is",
    mode: "replace",
  });
  assert.equal(items.length, 1);
  assert.equal(items[0].value, "2");
  assert.deepEqual(descriptions, { [items[0].id]: "页码" });
  assert.equal(new Set(items.map((row) => row.id)).size, items.length);
});

test("parseUrlQueryPaste: appends parsed query without clearing existing rows", () => {
  const existing = [
    kvRow("p", "page", "1", { enabled: false, secret: true }),
    kvRow("blank", "", ""),
  ];
  const parsed = parseUrlQueryPaste(
    " https://api.example.com/users?page=9&token=a%20b+c&ids[]=1&ids[]=2&flag&page=10#section ",
    existing,
  );
  assert.ok(parsed);
  assert.equal(parsed.url, "https://api.example.com/users");
  assert.equal(parsed.count, 4);
  assert.deepEqual(
    parsed.query.find((row) => row.key === "page"),
    kvRow("p", "page", "10", { enabled: false, secret: true }),
  );
  assert.equal(parsed.query.find((row) => row.key === "token")?.value, "a b c");
  assert.equal(parsed.query.find((row) => row.key === "ids[]")?.value, "2");
  assert.equal(parsed.query.find((row) => row.key === "flag")?.value, "");
  assert.equal(parsed.query.some((row) => row.key === ""), false);
});

test("parseUrlQueryPaste: keeps template expressions and skips non-query text", () => {
  const parsed = parseUrlQueryPaste("{{baseUrl}}/users?filter={{a?b}}#top", []);
  assert.equal(parsed?.url, "{{baseUrl}}/users");
  assert.equal(parsed?.query[0].value, "{{a?b}}");
  assert.equal(parseUrlQueryPaste("page=1&size=2", []), null);
  assert.equal(parseUrlQueryPaste("https://example.com/#top?a=1", []), null);
});
