import test from "node:test";
import assert from "node:assert/strict";
import { globalShortcutFor } from "../src/lib/globalShortcuts.ts";

const event = (key, modifiers = {}) => ({
  key,
  metaKey: false,
  ctrlKey: false,
  ...modifiers,
});

test("global shortcuts require cmd or ctrl and map all supported keys", () => {
  assert.equal(globalShortcutFor(event("Enter"), false), null);
  assert.equal(globalShortcutFor(event("s"), false), null);
  assert.equal(globalShortcutFor(event("Enter", { metaKey: true }), false), "send");
  assert.equal(globalShortcutFor(event("Enter", { ctrlKey: true }), false), "send");
  assert.equal(globalShortcutFor(event("k", { metaKey: true }), false), "search");
  assert.equal(globalShortcutFor(event("S", { ctrlKey: true }), false), "save");
  assert.equal(globalShortcutFor(event("`", { metaKey: true }), false), "console");
  assert.equal(globalShortcutFor(event("x", { metaKey: true }), false), null);
});

test("an open modal prevents every global workspace shortcut", () => {
  for (const key of ["Enter", "k", "K", "`", "s", "S"]) {
    assert.equal(
      globalShortcutFor(event(key, { metaKey: true }), true),
      null,
      `${key} must not reach the workbench behind a modal`,
    );
    assert.equal(globalShortcutFor(event(key, { ctrlKey: true }), true), null);
  }
});
