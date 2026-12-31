import assert from "node:assert/strict";
import test from "node:test";

import {
  codePointLength,
  sliceUtf16Safely,
  truncateCodePoints,
  truncateDisplayText,
  truncateUtf8Bytes,
  utf8ByteLength,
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

test("UTF-8 byte limits never split multi-byte scalar values", () => {
  const text = "a中😀z";
  assert.equal(utf8ByteLength(text), 9);
  assert.equal(truncateUtf8Bytes(text, 9), text);
  assert.equal(truncateUtf8Bytes(text, 8), "a中😀");
  assert.equal(truncateUtf8Bytes(text, 7), "a中");
  assert.equal(truncateUtf8Bytes(text, 4), "a中");
  assert.equal(truncateUtf8Bytes(text, 1), "a");
  assert.equal(truncateUtf8Bytes(text, 0), "");
  assert.doesNotMatch(truncateUtf8Bytes("😀😀", 7), /[\uD800-\uDFFF]/u);
});
