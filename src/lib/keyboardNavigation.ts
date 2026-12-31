function wrapIndex(index: number, total: number): number {
  return ((index % total) + total) % total;
}

export function nextListboxIndex(
  current: number,
  total: number,
  key: string,
): number | null {
  if (total <= 0) return null;
  if (current < 0) {
    if (key === "ArrowDown" || key === "Home") return 0;
    if (key === "ArrowUp" || key === "End") return total - 1;
    return null;
  }
  const bounded = Math.max(0, Math.min(current, total - 1));
  if (key === "ArrowDown") return wrapIndex(bounded + 1, total);
  if (key === "ArrowUp") return wrapIndex(bounded - 1, total);
  if (key === "Home") return 0;
  if (key === "End") return total - 1;
  return null;
}

export function nextTabIndex(
  current: number,
  total: number,
  key: string,
): number | null {
  if (total <= 0) return null;
  const bounded = Math.max(0, Math.min(current, total - 1));
  if (key === "ArrowRight") return wrapIndex(bounded + 1, total);
  if (key === "ArrowLeft") return wrapIndex(bounded - 1, total);
  if (key === "Home") return 0;
  if (key === "End") return total - 1;
  return null;
}
