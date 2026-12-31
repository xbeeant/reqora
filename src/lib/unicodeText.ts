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

function utf8ScalarBytes(char: string): number {
  const code = char.codePointAt(0) ?? 0;
  if (code <= 0x7f) return 1;
  if (code <= 0x7ff) return 2;
  if (code <= 0xffff) return 3;
  return 4;
}

/** Count UTF-8 bytes without splitting a Unicode scalar value. */
export function utf8ByteLength(text: string): number {
  let bytes = 0;
  for (const char of text) bytes += utf8ScalarBytes(char);
  return bytes;
}

/** Bound text by UTF-8 bytes while keeping every Unicode scalar intact. */
export function truncateUtf8Bytes(text: string, max: number): string {
  if (max <= 0 || !text) return "";
  if (utf8ByteLength(text) <= max) return text;
  let bytes = 0;
  let end = 0;
  for (const char of text) {
    const size = utf8ScalarBytes(char);
    if (bytes + size > max) break;
    bytes += size;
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
