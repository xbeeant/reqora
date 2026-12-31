export const SPLIT_RATIO_DEFAULT = 0.52;
export const SPLIT_RATIO_MIN = 0.25;
export const SPLIT_RATIO_MAX = 0.75;
const SPLIT_RATIO_STEP = 0.05;

export function clampSplitRatio(value: number): number {
  if (!Number.isFinite(value)) return SPLIT_RATIO_DEFAULT;
  return Math.min(SPLIT_RATIO_MAX, Math.max(SPLIT_RATIO_MIN, value));
}

export function stepSplitRatio(current: number, direction: -1 | 1): number {
  return clampSplitRatio(clampSplitRatio(current) + direction * SPLIT_RATIO_STEP);
}
