import assert from "node:assert/strict";
import test from "node:test";

import { fetchProviders } from "../src/lib/identity.ts";

test("identity response errors preview Unicode characters without splitting emoji", async () => {
  const body = `${"a".repeat(119)}😀`;
  await assert.rejects(
    () => fetchProviders("https://identity.example.test", async () => ({ text: async () => body })),
    (error) => {
      assert.equal(error.message, `响应不是 JSON：${body}`);
      assert.equal(
        Array.from(error.message).some((char) => {
          const code = char.codePointAt(0);
          return code >= 0xd800 && code <= 0xdfff;
        }),
        false,
      );
      return true;
    },
  );
});
