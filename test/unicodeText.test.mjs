import assert from "node:assert/strict";
import test from "node:test";

import {
  codePointLength,
  sliceUtf16Safely,
  truncateCodePoints,
  truncateDisplayText,
} from "../src/lib/unicodeText.ts";

test("Unicode text limits count code points and never split surrogate pairs", () => {
  const exact = `${"a".repeat(3)}😀`;
  assert.equal(codePointLength(exact), 4);
  assert.equal(truncateCodePoints(exact, 4), exact);
  assert.equal(truncateCodePoints(`${exact}z`, 4), exact);
  assert.equal(truncateDisplayText(`${exact}z`, 4), `${exact}…`);
  assert.equal(truncateDisplayText(exact, 4), exact);
  assert.equal(
    Array.from(truncateDisplayText(`${exact}z`, 4)).some((char) => {
      const code = char.codePointAt(0);
      return code >= 0xd800 && code <= 0xdfff;
    }),
    false,
  );
});

test("UTF-16 range slices move endpoints outside surrogate pairs", () => {
  const text = `ab😀cd`;
  assert.equal(sliceUtf16Safely(text, 3, 6), "😀cd");
  assert.equal(sliceUtf16Safely(text, 0, 3), "ab");
  assert.equal(sliceUtf16Safely(text, 2, 4), "😀");
});
