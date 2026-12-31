import assert from "node:assert/strict";
import test from "node:test";

import { nextListboxIndex, nextTabIndex } from "../src/lib/keyboardNavigation.ts";

test("listbox keyboard navigation reaches every option and wraps", () => {
  assert.equal(nextListboxIndex(0, 4, "ArrowDown"), 1);
  assert.equal(nextListboxIndex(3, 4, "ArrowDown"), 0);
  assert.equal(nextListboxIndex(0, 4, "ArrowUp"), 3);
  assert.equal(nextListboxIndex(2, 4, "Home"), 0);
  assert.equal(nextListboxIndex(1, 4, "End"), 3);
  assert.equal(nextListboxIndex(-1, 4, "ArrowDown"), 0);
  assert.equal(nextListboxIndex(-1, 4, "ArrowUp"), 3);
  assert.equal(nextListboxIndex(1, 4, "Enter"), null);
  assert.equal(nextListboxIndex(0, 0, "ArrowDown"), null);
});

test("tab-strip keyboard navigation wraps without skipping endpoints", () => {
  assert.equal(nextTabIndex(0, 3, "ArrowRight"), 1);
  assert.equal(nextTabIndex(2, 3, "ArrowRight"), 0);
  assert.equal(nextTabIndex(0, 3, "ArrowLeft"), 2);
  assert.equal(nextTabIndex(1, 3, "Home"), 0);
  assert.equal(nextTabIndex(1, 3, "End"), 2);
  assert.equal(nextTabIndex(1, 3, "Enter"), null);
  assert.equal(nextTabIndex(0, 0, "ArrowRight"), null);
});
