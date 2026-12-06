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

function isWordChar(char: string | undefined): boolean {
  if (char === undefined) return false;
  const code = char.charCodeAt(0);
  return (
    (code >= 48 && code <= 57) ||
    (code >= 65 && code <= 90) ||
    (code >= 97 && code <= 122) ||
    code === 95 ||
    (code >= 0x4e00 && code <= 0x9fff)
  );
}

/**
 * Find occurrences of `query` in `text` (case-insensitive by default).
 * `wholeWord` uses Unicode-aware boundaries so Chinese text counts as a word.
 */
export function findTextMatches(text: string, query: string, options: FindOptions = {}): TextMatch[] {
  const needle = options.caseSensitive ? query : query.toLowerCase();
  if (!needle) return [];
  const haystack = options.caseSensitive ? text : lowerHaystack(text);
  const limit = Math.max(1, Math.min(options.limit ?? DEFAULT_LIMIT, 10_000));
  const matches: TextMatch[] = [];
  let from = 0;
  let scanned = 0;
  let line = 1;
  let lineStart = 0;
  while (matches.length < limit) {
    const start = haystack.indexOf(needle, from);
    if (start < 0) break;
    const end = start + needle.length;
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
      (!isWordChar(text[start - 1]) && !isWordChar(text[end]))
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
    from = start + 1;
  }
  return matches;
}
