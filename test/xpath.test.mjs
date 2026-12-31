/**
 * Node 22 strips TypeScript types natively, so these tests import the real
 * production module — no bundler and no XPath dependency.
 */
import assert from "node:assert/strict";
import test from "node:test";
import {
  isXmlLike,
  nodePath,
  parseXml,
  queryXPath,
  serializeXml,
  textValue,
} from "../src/lib/xpath.ts";

const xml = `<?xml version="1.0" encoding="UTF-8"?>
<!-- fixture -->
<catalog name="Books">
  <book id="1" available="yes">
    <title>Sayings &amp; More</title>
    <price>8.95</price>
    <tags><tag>quote</tag><tag>ref</tag></tags>
  </book>
  <book id="2">
    <title>Sword</title>
    <price>12.99</price>
  </book>
</catalog>`;

const doc = parseXml(xml);
const paths = (expression) => queryXPath(doc, expression).matches.map((match) => match.path);
const values = (expression) => queryXPath(doc, expression).matches.map((match) => match.value);

test("absolute and relative paths, wildcard and descendant", () => {
  assert.deepEqual(paths("/catalog/book/title"), [
    "/catalog/book/title",
    "/catalog/book[2]/title",
  ]);
  assert.deepEqual(paths("catalog/book[2]"), ["/catalog/book[2]"]);
  assert.deepEqual(paths("//title"), [
    "/catalog/book/title",
    "/catalog/book[2]/title",
  ]);
  assert.equal(paths("/catalog/*").length, 2);
  assert.deepEqual(paths("/catalog/book/*/tag"), [
    "/catalog/book/tags/tag",
    "/catalog/book/tags/tag[2]",
  ]);
});

test("attribute axis filters by name and text() extracts text nodes", () => {
  assert.deepEqual(values("//book/@id"), ["1", "2"]);
  assert.deepEqual(paths("//book/@id"), ["/catalog/book/@id", "/catalog/book[2]/@id"]);
  assert.equal(queryXPath(doc, "//book/@*").matches.length, 3);
  assert.deepEqual(values("/catalog/book/title/text()"), ["Sayings & More", "Sword"]);
  assert.deepEqual(paths("//text()"), [
    "/catalog/book/title/text()",
    "/catalog/book/price/text()",
    "/catalog/book/tags/tag/text()",
    "/catalog/book/tags/tag[2]/text()",
    "/catalog/book[2]/title/text()",
    "/catalog/book[2]/price/text()",
  ]);
});

test("predicates: positional, last, existence, comparison, contains and and", () => {
  assert.deepEqual(values("/catalog/book[1]/title"), ["Sayings & More"]);
  assert.deepEqual(values("/catalog/book[last()]/title"), ["Sword"]);
  assert.deepEqual(values("//book[@available]/title"), ["Sayings & More"]);
  assert.deepEqual(values("//book[price > 10]/title"), ["Sword"]);
  assert.deepEqual(values("//book[@id='2']/title"), ["Sword"]);
  assert.deepEqual(values('//book[title="Sword"]/@id'), ["2"]);
  assert.deepEqual(values("//book[contains(title,'Sword')]/@id"), ["2"]);
  assert.deepEqual(values("//book[contains(@id,2)]/title"), ["Sword"]);
  assert.deepEqual(values("//book[@id='1' and price < 9]/title"), ["Sayings & More"]);
  assert.deepEqual(values("//book[not(@available)]/title"), ["Sword"]);
  assert.deepEqual(values("//tag[starts-with(.,'ref')]"), ["ref"]);
  assert.equal(values("//book[@missing]/title").length, 0);
});

test("descendant axis includes the context node and keeps pre-order", () => {
  const parsed = parseXml("<a id='1'><b/><c><b/></c></a>");
  assert.ok(parsed);
  const context = parsed.children[0];
  assert.deepEqual(
    queryXPath(context, "descendant::b").matches.map((match) => match.path),
    ["/a/b", "/a/c/b"],
  );
  assert.deepEqual(
    queryXPath(context, "descendant::a").matches.map((match) => match.path),
    ["/a"],
  );
});

test("self and parent axes", () => {
  assert.deepEqual(paths("/catalog/book[2]/title/.."), ["/catalog/book[2]"]);
  assert.deepEqual(paths("/catalog/book[2]/title/."), ["/catalog/book[2]/title"]);
  assert.deepEqual(paths("//tag/../.."), ["/catalog/book"]);
});

test("entities, CDATA, comments and declarations are decoded/ignored", () => {
  assert.equal(textValue(parseXml("<r>A &lt; B &amp; C &#65; &#x42;</r>")), "A < B & C A B");
  assert.equal(textValue(parseXml("<r>&#xD800;</r>")), "&#xD800;");
  const cdata = parseXml("<r><![CDATA[ raw <tag> & text ]]><v>ok</v></r>");
  assert.deepEqual(queryXPath(cdata, "//v").matches.map((match) => match.value), ["ok"]);
  assert.equal(cdata.children[0].children[0].value, "raw <tag> & text");
});

test("tolerant HTML parsing keeps siblings after void tags and mismatched ends", () => {
  const html = "<html><body><div class='a'>One<br>Two</div><input value='x'><p>Hi</p></body></html>";
  const parsed = parseXml(html);
  assert.ok(parsed);
  assert.deepEqual(queryXPath(parsed, "//p").matches.map((match) => match.value), ["Hi"]);
  assert.equal(parsed.children[0].children[0].children.length, 3);
  assert.deepEqual(queryXPath(parsed, "//div/@class").matches[0].value, "a");
  const broken = parseXml("<a><b>1</c><d>2</d>");
  assert.deepEqual(queryXPath(broken, "//d").matches.map((match) => match.value), ["2"]);
});

test("nodePath numbers only same-name siblings", () => {
  const parsed = parseXml("<r><a/><b/><a/><a/></r>");
  assert.deepEqual(parsed.children[0].children.map(nodePath), [
    "/r/a",
    "/r/b",
    "/r/a[2]",
    "/r/a[3]",
  ]);
});

test("textValue stays bounded and linear on large subtrees", () => {
  const parsed = parseXml(`<r>${"<v>x</v>".repeat(20_000)}</r>`);
  assert.ok(parsed);
  const value = textValue(parsed.children[0]);
  assert.ok(value.length <= 20_000);
  assert.equal(value.length, 20_000);
  assert.ok(value.startsWith("x x"));
  assert.match(value, /^[x ]+$/);
});

test("textValue counts emoji as Unicode characters instead of UTF-16 units", () => {
  const atLimit = `${"a".repeat(19_999)}😀`;
  assert.equal(textValue(parseXml(`<r>${atLimit}</r>`)), atLimit);

  const many = parseXml(`<r>${"<v>😀</v>".repeat(10_001)}</r>`);
  const value = textValue(many.children[0]);
  assert.equal(Array.from(value).length, 20_000);
  assert.equal(Array.from(value).filter((char) => char === "😀").length, 10_000);
});

test("serializeXml indents, escapes and stays bounded", () => {
  const output = serializeXml(parseXml('<r a="&quot;&amp;"><v>x</v><v>y</v></r>'));
  assert.equal(output, '<r a="&quot;&amp;">\n  <v>x</v>\n  <v>y</v>\n</r>\n');
  const big = `<r>${"<v>x</v>".repeat(5000)}</r>`;
  assert.ok(serializeXml(parseXml(big), 500).length <= 500);
});

test("serializeXml truncates by Unicode characters without splitting emoji", () => {
  const output = serializeXml(parseXml(`<r>${"😀".repeat(500)}</r>`), 102);
  assert.equal(Array.from(output).length, 102);
  assert.equal(
    Array.from(output).some((char) => {
      const code = char.codePointAt(0);
      return code >= 0xd800 && code <= 0xdfff;
    }),
    false,
  );
});

test("invalid input, empty expression and result cap", () => {
  assert.equal(queryXPath(null, "//a").ok, false);
  assert.equal(queryXPath(doc, "").matches.length, 0);
  assert.equal(queryXPath(doc, "//").ok, false);
  assert.equal(queryXPath(doc, "///book").ok, false);
  const capped = queryXPath(doc, "//text()", 2);
  assert.equal(capped.matches.length, 2);
  assert.equal(capped.truncated, true);
  assert.equal(parseXml("plain text"), null);
});

test("isXmlLike distinguishes markup from prose", () => {
  assert.equal(isXmlLike('<?xml version="1.0"?><r/>'), true);
  assert.equal(isXmlLike("<!-- c --><r/>"), true);
  assert.equal(isXmlLike("<html><body></body></html>"), true);
  assert.equal(isXmlLike('{"a":1}'), false);
  assert.equal(isXmlLike("1 < 2 and 3 > 2"), false);
  assert.equal(isXmlLike("  \n<r/>"), true);
});

test("attribute predicates do not resolve through Object.prototype", () => {
  const small = parseXml("<root><a>x</a></root>");
  assert.deepEqual(queryXPath(small, "//a[@constructor]").matches, []);
  assert.deepEqual(queryXPath(small, "//a[@toString='x']").matches, []);
});

test("an attribute literally named __proto__ is preserved", () => {
  const small = parseXml('<root><a __proto__="kept" id="1">x</a></root>');
  assert.equal(Object.hasOwn(small.children[0].children[0].attributes, "__proto__"), true);
  assert.deepEqual(
    queryXPath(small, "//a[@__proto__='kept']").matches.map((item) => item.path),
    ["/root/a"],
  );
  assert.ok(serializeXml(small).includes('__proto__="kept"'));
});
