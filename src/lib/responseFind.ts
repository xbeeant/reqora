/**
 * Plain-text "Find in response" engine. Bounded and linear: line numbers are
 * tracked in one forward pass, and scanning stops at `limit` hits.
 */

export interface FindOptions {
  caseSensitive?: boolean;
  wholeWord?: boolean;
  limit?: number;
}

export interface TextMatch {
  /** 1-based line number in the response body. */
  line: number;
  /** 0-based column within that line. */
  column: number;
  /** Absolute character offset in the body. */
  start: number;
  end: number;
  /** One-line snippet with the hit in the middle. */
  snippet: string;
}

const DEFAULT_LIMIT = 2000;
const SNIPPET_RADIUS = 48;
const HAYSTACK_CACHE_LIMIT = 4;
const HAYSTACK_CACHE_MAX_CHARS = 2_000_000;

// Typing in the find bar repeats the search over the same, often large,
// response with a different query. Reuse the lowercased haystack for the most
// recent bodies without keeping unbounded copies of response text.
const HAYSTACK_CACHE = new Map<string, string>();

function lowerHaystack(text: string): string {
  const cached = HAYSTACK_CACHE.get(text);
  if (cached !== undefined) {
    HAYSTACK_CACHE.delete(text);
    HAYSTACK_CACHE.set(text, cached);
    return cached;
  }
  const lower = text.toLowerCase();
  if (text.length <= HAYSTACK_CACHE_MAX_CHARS) {
    if (HAYSTACK_CACHE.size >= HAYSTACK_CACHE_LIMIT) {
      const oldest = HAYSTACK_CACHE.keys().next().value;
      if (oldest !== undefined) HAYSTACK_CACHE.delete(oldest);
    }
    HAYSTACK_CACHE.set(text, lower);
  }
  return lower;
}

const WORD_CHAR = /^[\p{L}\p{N}_]$/u;

function isWordCharBefore(text: string, index: number): boolean {
  if (index <= 0) return false;
  const low = text.charCodeAt(index - 1);
  const start =
    low >= 0xdc00 &&
    low <= 0xdfff &&
    index >= 2 &&
    text.charCodeAt(index - 2) >= 0xd800 &&
    text.charCodeAt(index - 2) <= 0xdbff
      ? index - 2
      : index - 1;
  const code = text.codePointAt(start);
  return code !== undefined && WORD_CHAR.test(String.fromCodePoint(code));
}

function isWordCharAt(text: string, index: number): boolean {
  if (index < 0 || index >= text.length) return false;
  const code = text.codePointAt(index);
  return code !== undefined && WORD_CHAR.test(String.fromCodePoint(code));
}

interface LoweredHaystack {
  text: string;
  starts: Uint32Array | null;
  ends: Uint32Array | null;
}

function loweredWithOffsets(text: string): LoweredHaystack {
  const lower = lowerHaystack(text);
  if (lower.length === text.length) {
    return { text: lower, starts: null, ends: null };
  }

  const starts = new Uint32Array(lower.length);
  const ends = new Uint32Array(lower.length);
  let loweredOffset = 0;
  let sourceOffset = 0;
  for (const char of text) {
    const sourceEnd = sourceOffset + char.length;
    const foldedLength = char.toLowerCase().length;
    for (let index = 0; index < foldedLength; index += 1) {
      if (loweredOffset + index >= lower.length) break;
      starts[loweredOffset + index] = sourceOffset;
      ends[loweredOffset + index] = sourceEnd;
    }
    loweredOffset += foldedLength;
    sourceOffset = sourceEnd;
  }
  return { text: lower, starts, ends };
}

/**
 * Find occurrences of `query` in `text` (case-insensitive by default).
 * `wholeWord` uses Unicode-aware boundaries so Chinese text counts as a word.
 */
export function findTextMatches(text: string, query: string, options: FindOptions = {}): TextMatch[] {
  const needle = options.caseSensitive ? query : query.toLowerCase();
  if (!needle) return [];
  const lowered = options.caseSensitive
    ? { text, starts: null, ends: null }
    : loweredWithOffsets(text);
  const haystack = lowered.text;
  const limit = Math.max(1, Math.min(options.limit ?? DEFAULT_LIMIT, 10_000));
  const matches: TextMatch[] = [];
  let from = 0;
  let scanned = 0;
  let line = 1;
  let lineStart = 0;
  while (matches.length < limit) {
    const loweredStart = haystack.indexOf(needle, from);
    if (loweredStart < 0) break;
    const loweredEnd = loweredStart + needle.length;
    const start = lowered.starts?.[loweredStart] ?? loweredStart;
    const end = lowered.ends?.[loweredEnd - 1] ?? loweredEnd;
    // Advance the line cursor only once, never re-scan from the beginning.
    for (let i = scanned; i < start; i += 1) {
      if (text[i] === "\n") {
        line += 1;
        lineStart = i + 1;
      }
    }
    scanned = start;
    if (
      options.wholeWord !== true ||
      (!isWordCharBefore(text, start) && !isWordCharAt(text, end))
    ) {
      const nextNewline = text.indexOf("\n", end);
      const lineEnd = nextNewline < 0 ? text.length : nextNewline;
      matches.push({
        line,
        column: start - lineStart,
        start,
        end,
        snippet: text.slice(
          Math.max(lineStart, start - SNIPPET_RADIUS),
          Math.min(lineEnd, end + SNIPPET_RADIUS),
        ),
      });
    }
    from = loweredStart + 1;
  }
  return matches;
}
