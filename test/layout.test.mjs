import assert from "node:assert/strict";
import test from "node:test";

import {
  SPLIT_RATIO_DEFAULT,
  SPLIT_RATIO_MAX,
  SPLIT_RATIO_MIN,
  clampSplitRatio,
  stepSplitRatio,
} from "../src/lib/layout.ts";

test("split ratio clamps pointer coordinates to the usable range", () => {
  assert.equal(clampSplitRatio(-10), SPLIT_RATIO_MIN);
  assert.equal(clampSplitRatio(0.5), 0.5);
  assert.equal(clampSplitRatio(10), SPLIT_RATIO_MAX);
  assert.equal(clampSplitRatio(Number.NaN), SPLIT_RATIO_DEFAULT);
  assert.equal(clampSplitRatio(Number.POSITIVE_INFINITY), SPLIT_RATIO_DEFAULT);
});

test("keyboard nudges stop at both split limits", () => {
  assert.equal(stepSplitRatio(SPLIT_RATIO_MIN, -1), SPLIT_RATIO_MIN);
  assert.equal(stepSplitRatio(SPLIT_RATIO_MIN, 1), 0.3);
  assert.equal(stepSplitRatio(SPLIT_RATIO_MAX, 1), SPLIT_RATIO_MAX);
  assert.equal(stepSplitRatio(0.5, -1), 0.45);
  assert.equal(stepSplitRatio(Number.NaN, 1), SPLIT_RATIO_DEFAULT + 0.05);
});
