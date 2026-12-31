import assert from "node:assert/strict";
import test from "node:test";

import { formatReportName } from "../src/lib/cliReport.ts";

test("CLI report shortening counts Unicode code points and never splits emoji", () => {
  const exact = `${"😀".repeat(32)}`;
  assert.equal(formatReportName(exact), exact);
  const long = `${"😀".repeat(33)}`;
  assert.equal(formatReportName(long), `${"😀".repeat(31)}…`);
  assert.equal(
    Array.from(formatReportName(long)).some((char) => {
      const code = char.codePointAt(0);
      return code >= 0xd800 && code <= 0xdfff;
    }),
    false,
  );
});
