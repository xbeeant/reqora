import test from "node:test";
import assert from "node:assert/strict";
import { trappedFocusTarget } from "../src/lib/focusTrap.ts";

const items = ["first", "middle", "last"];

test("focus trap wraps forward and backward", () => {
  assert.equal(trappedFocusTarget(items, "first", false), "middle");
  assert.equal(trappedFocusTarget(items, "last", false), "first");
  assert.equal(trappedFocusTarget(items, "first", true), "last");
  assert.equal(trappedFocusTarget(items, "middle", true), "first");
});

test("focus trap recovers from missing focus and empty dialogs", () => {
  assert.equal(trappedFocusTarget(items, null, false), "first");
  assert.equal(trappedFocusTarget(items, null, true), "last");
  assert.equal(trappedFocusTarget(items, "outside", false), "first");
  assert.equal(trappedFocusTarget(items, "outside", true), "last");
  assert.equal(trappedFocusTarget([], null, false), null);
  assert.equal(trappedFocusTarget([], null, true), null);
});
