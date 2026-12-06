/**
 * Human-reviewable collection document: deterministic, redacted, one-way.
 * Node 22 strips TS types, so tests import the real production module.
 */
import assert from "node:assert/strict";
import test from "node:test";
import {
  COLLECTION_DOC_SCHEMA,
  compareCollectionDoc,
  parseCollectionDoc,
  renderCollectionDoc,
} from "../src/lib/collectionDoc.ts";

const snapshot = {
  collections: [
    {
      id: "col-2",
      name: "Zeta",
      items: [
        {
          id: "req-2",
          name: "Health",
          method: "GET",
          url: "https://api.test/health",
          headers: [],
          query: [],
          body: { type: "none" },
          auth: { type: "none" },
          assertions: [{ enabled: true, source: "status", path: "", op: "eq", value: "200" }],
        },
      ],
    },
    {
      id: "col-1",
      name: "Alpha",
      items: [
        {
          id: "req-1",
          name: "Login",
          method: "POST",
          url: "https://api.test/login?token=supersecret123",
          headers: [{ id: "h1", key: "Authorization", value: "Bearer supersecret123", enabled: true }],
          query: [{ id: "q1", key: "page", value: "1", enabled: true }],
          body: { type: "json", content: '{"password":"supersecret123"}' },
          auth: { type: "bearer", token: "supersecret123" },
          preScript: 'const token = "supersecret123";',
        },
      ],
    },
  ],
  environments: [
    {
      id: "env-1",
      name: "Prod",
      variables: [
        { id: "v1", key: "TOKEN", value: "supersecret123", enabled: true, secret: true },
        { id: "v2", key: "BASE_URL", value: "https://api.test", enabled: true },
      ],
    },
  ],
};

test("renderCollectionDoc is deterministic and sorted", () => {
  const first = renderCollectionDoc(snapshot);
  assert.equal(first, renderCollectionDoc(snapshot));
  assert.ok(first.indexOf("## 集合: Alpha") < first.indexOf("## 集合: Zeta"));
  assert.match(first, new RegExp(`^# Reqora 集合 · ${COLLECTION_DOC_SCHEMA}$`, "m"));
});

test("renderCollectionDoc never leaks secrets", () => {
  const doc = renderCollectionDoc(snapshot);
  assert.ok(!doc.includes("supersecret123"));
  assert.ok(doc.includes("<redacted>"));
  assert.ok(doc.includes("BASE_URL"));
  assert.ok(!doc.includes("TOKEN: supersecret"));
});

test("parseCollectionDoc extracts reviewable identities", () => {
  const parsed = parseCollectionDoc(renderCollectionDoc(snapshot));
  assert.equal(parsed.schema, COLLECTION_DOC_SCHEMA);
  assert.deepEqual(parsed.collections.map((item) => item.id), ["col-1", "col-2"]);
  assert.deepEqual(parsed.collections[0].requests.map((item) => [item.id, item.method]), [["req-1", "POST"]]);
  assert.ok(parsed.collections[0].requests[0].url.includes("<redacted>"));
});

test("compareCollectionDoc detects drift", () => {
  const doc = renderCollectionDoc(snapshot);
  assert.equal(compareCollectionDoc(snapshot, doc).ok, true);
  const drifted = doc.replace("- 方法: POST", "- 方法: PUT");
  assert.equal(compareCollectionDoc(snapshot, drifted).ok, false);
});
