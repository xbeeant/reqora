import assert from "node:assert/strict";
import test from "node:test";

import { commitEnvInitial, diffEnvDrift, restoreEnvInitial } from "../src/lib/envDrift.ts";

const row = (key, value, enabled = true, secret = false) => ({
  id: `id-${key}`,
  key,
  value,
  enabled,
  ...(secret ? { secret: true } : {}),
});

test("no baseline yields no drift", () => {
  const env = { id: "e", name: "local", variables: [row("token", "abc")] };
  assert.deepEqual(diffEnvDrift(env), []);
});

test("detects changed values and privacy", () => {
  const env = {
    id: "e",
    name: "local",
    initialVariables: [row("baseUrl", "https://dev"), row("token", "", true, false)],
    variables: [row("baseUrl", "https://prod"), row("token", "secret-value", true, true)],
  };
  const drift = diffEnvDrift(env);
  assert.equal(drift.length, 2);
  const url = drift.find((item) => item.key === "baseUrl");
  assert.equal(url.status, "changed");
  assert.equal(url.initialValue, "https://dev");
  assert.equal(url.currentValue, "https://prod");
  const token = drift.find((item) => item.key === "token");
  assert.equal(token.secret, true);
});

test("toggling only the private flag still counts as drift", () => {
  const env = {
    id: "e",
    name: "local",
    initialVariables: [row("token", "same", true, false)],
    variables: [row("token", "same", true, true)],
  };
  const drift = diffEnvDrift(env);
  assert.equal(drift.length, 1);
  assert.equal(drift[0].key, "token");
  assert.equal(drift[0].status, "changed");
  assert.equal(drift[0].secret, true);
});

test("detects keys only on one side", () => {
  const env = {
    id: "e",
    name: "local",
    initialVariables: [row("removed", "1")],
    variables: [row("added", "2")],
  };
  const drift = diffEnvDrift(env);
  assert.deepEqual(drift.map((item) => [item.key, item.status]), [
    ["removed", "only-initial"],
    ["added", "only-current"],
  ]);
});

test("commit and restore create independent copies", () => {
  const env = {
    id: "e",
    name: "local",
    initialVariables: [row("old", "x")],
    variables: [row("new", "y")],
  };
  const committed = commitEnvInitial(env);
  assert.deepEqual(committed.map((item) => item.key), ["new"]);
  committed[0].value = "mutated";
  assert.equal(env.variables[0].value, "y");
  const restored = restoreEnvInitial(env);
  assert.deepEqual(restored.map((item) => item.key), ["old"]);
});
