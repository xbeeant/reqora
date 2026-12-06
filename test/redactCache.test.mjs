import assert from "node:assert/strict";
import test from "node:test";

import { redactFreeText, redactSnapshot } from "../src/lib/redact.ts";

test("memoized redaction returns the same result as a cold call", () => {
  const samples = [
    "GET",
    "https://api.example.com/v1/users",
    "{{token}}",
    "token: sk-abcdefghijklmnopqrstuvwxyz",
    "mysql://root:pass@127.0.0.1:3306/app",
    "Bearer eyJhbGciOiJIUzI1NiJ9.abcdefghijklmnop.uvwxyz123456",
    "单击「Token」按钮刷新",
    "Authorization: Bearer abcdefghijklmnop1234",
  ];
  // First pass fills the cache, second pass exercises cache hits. Both must
  // be identical, and redaction must remain idempotent.
  const first = samples.map((text) => redactFreeText(text));
  const second = samples.map((text) => redactFreeText(text));
  assert.deepEqual(second, first);
  assert.deepEqual(second.map((text) => redactFreeText(text)), second);
});

test("memoization does not mutate the input snapshot", () => {
  const input = {
    variables: [
      { id: "1", key: "token", value: "secret-value", enabled: true },
      { id: "2", key: "name", value: "plain", enabled: true },
    ],
    description: "api_key: abcdefghijklmnop during login",
  };
  const before = JSON.stringify(input);
  redactSnapshot(input);
  redactSnapshot(input);
  assert.equal(JSON.stringify(input), before);
  const first = redactSnapshot(input);
  const second = redactSnapshot(input);
  assert.deepEqual(second, first);
});

test("large strings bypass the cache but stay correct", () => {
  const large = `token: sk-${"a".repeat(1500)}`;
  const first = redactFreeText(large);
  const second = redactFreeText(large);
  assert.equal(second, first);
  assert.match(first, /<redacted-key>|redacted/i);
});
