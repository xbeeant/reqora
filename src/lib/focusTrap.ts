export function trappedFocusTarget<T>(
  elements: readonly T[],
  active: T | null,
  backwards: boolean,
): T | null {
  if (elements.length === 0) return null;
  const current = active === null ? -1 : elements.indexOf(active);
  if (current < 0) return backwards ? elements[elements.length - 1] : elements[0];
  const delta = backwards ? -1 : 1;
  return elements[(current + delta + elements.length) % elements.length];
}
