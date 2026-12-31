/** Count Unicode scalar values without treating an astral character as two. */
export function codePointLength(text: string): number {
  let count = 0;
  for (const _char of text) count += 1;
  return count;
}

/** Bound text by Unicode scalar values while keeping surrogate pairs intact. */
export function truncateCodePoints(text: string, max: number): string {
  if (max <= 0 || !text) return "";
  if (text.length <= max) return text;
  let end = 0;
  let count = 0;
  for (const char of text) {
    if (count >= max) break;
    count += 1;
    end += char.length;
  }
  return text.slice(0, end);
}

/** Bound display text and append the caller's marker only when it changes. */
export function truncateDisplayText(text: string, max: number, marker = "…"): string {
  return codePointLength(text) > max ? `${truncateCodePoints(text, max)}${marker}` : text;
}

/** Slice by UTF-16 offsets while moving endpoints off surrogate-pair boundaries. */
export function sliceUtf16Safely(text: string, start: number, end = text.length): string {
  let from = Math.max(0, Math.min(start, text.length));
  let to = Math.max(from, Math.min(end, text.length));
  const isHigh = (code: number) => code >= 0xd800 && code <= 0xdbff;
  const isLow = (code: number) => code >= 0xdc00 && code <= 0xdfff;
  if (from > 0 && from < text.length && isHigh(text.charCodeAt(from - 1)) && isLow(text.charCodeAt(from))) {
    from -= 1;
  }
  if (to > 0 && to < text.length && isHigh(text.charCodeAt(to - 1)) && isLow(text.charCodeAt(to))) {
    to -= 1;
  }
  return text.slice(from, to);
}
