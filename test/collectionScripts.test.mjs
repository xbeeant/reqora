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
