/**
 * Insomnia parity: collection-level pre/post scripts. Collection pre runs
 * before the request's own pre; collection post runs after the request's post.
 * Verified at the pure settings-merge boundary that the pipeline consumes.
 */
import assert from "node:assert/strict";
import test from "node:test";

import { collectionScriptsFor, withCollectionScripts } from "../src/lib/collectionScripts.ts";

const settings = {
  timeoutSecs: 30,
  globalPreScript: "vars.set('where', 'settings');",
  globalPostScript: "test('settings post', true);",
};

const request = { id: "req-1", name: "登录", method: "POST", url: "/login" };
const collection = {
  id: "col-1",
  name: "用户",
  items: [request],
  preScript: "vars.set('where', 'collection');",
  postScript: "test('collection post', true);",
};

test("collectionScriptsFor finds the owner collection", () => {
  const found = collectionScriptsFor(request, [collection]);
  assert.equal(found.collection?.id, "col-1");
  assert.match(found.pre, /collection/);
  assert.match(found.post, /collection post/);
});

test("collectionScriptsFor supports case-copy ownerRequestId", () => {
  const caseCopy = { ...request, id: "case-copy-1" };
  const found = collectionScriptsFor(caseCopy, [collection], "req-1");
  assert.equal(found.collection?.id, "col-1");
});

test("withCollectionScripts prepends collection pre and appends collection post", () => {
  const merged = withCollectionScripts(settings, request, [collection]);
  assert.match(merged.globalPreScript, /collection[\s\S]*settings/);
  assert.match(merged.globalPostScript, /settings post[\s\S]*collection post/);
  assert.equal(settings.globalPreScript, "vars.set('where', 'settings');", "must not mutate input");
});

test("no collection or no scripts returns the original settings object", () => {
  assert.equal(withCollectionScripts(settings, request, []), settings);
  assert.equal(withCollectionScripts(settings, request, [{ ...collection, preScript: "", postScript: "" }]), settings);
});

test("collection scripts fill in empty global slots", () => {
  const merged = withCollectionScripts({ ...settings, globalPreScript: "", globalPostScript: "" }, request, [collection]);
  assert.equal(merged.globalPreScript, collection.preScript);
  assert.equal(merged.globalPostScript, collection.postScript);
});

const folderCollection = {
  ...collection,
  folderConfigs: {
    "用户": { preScript: "pre('parent');", postScript: "post('parent');" },
    "用户/订单": { preScript: "pre('child');", postScript: "post('child');" },
  },
  items: [{ ...request, folder: "用户/订单" }],
};
const nestedRequest = folderCollection.items[0];

test("withCollectionScripts runs collection → folder (root → leaf) pre and reverse post", () => {
  const merged = withCollectionScripts(settings, nestedRequest, [folderCollection]);
  const pre = merged.globalPreScript;
  const post = merged.globalPostScript;
  assert.ok(pre.indexOf("collection") < pre.indexOf("pre('parent')"));
  assert.ok(pre.indexOf("pre('parent')") < pre.indexOf("pre('child')"));
  assert.ok(pre.indexOf("pre('child')") < pre.indexOf("settings"));
  assert.ok(post.indexOf("settings post") < post.indexOf("post('child')"));
  assert.ok(post.indexOf("post('child')") < post.indexOf("post('parent')"));
  assert.ok(post.indexOf("post('parent')") < post.indexOf("collection post"));
});

test("collectionScriptsFor reports contributing folder paths and inherits through case copies", () => {
  const found = collectionScriptsFor(nestedRequest, [folderCollection]);
  assert.deepEqual(found.folderPaths, ["用户", "用户/订单"]);
  assert.match(found.pre, /pre\('child'\)/);

  const copy = { ...nestedRequest, id: "case-copy-2", folder: "" };
  const viaOwner = collectionScriptsFor(copy, [folderCollection], nestedRequest.id);
  assert.match(viaOwner.pre, /pre\('child'\)/, "用例副本通过 ownerRequestId 继承原接口文件夹脚本");

  // Deeper folder without scripts still inherits the parent folder's scripts.
  const deep = { ...nestedRequest, folder: "用户/订单/明细" };
  const inherited = collectionScriptsFor(deep, [folderCollection]);
  assert.deepEqual(inherited.folderPaths, ["用户", "用户/订单"]);
});

test("no folder config means the original settings object is returned unchanged", () => {
  const plain = { ...collection, preScript: "", postScript: "", items: [{ ...request, folder: "不存在" }] };
  const merged = withCollectionScripts(settings, { ...request, folder: "不存在" }, [plain]);
  assert.equal(merged, settings, "无任何集合/文件夹脚本时原样返回 settings");
});
