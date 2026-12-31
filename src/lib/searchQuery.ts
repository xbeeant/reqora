/**
 * Blitz-style typed search prefixes, shared by the sidebar and the global
 * search modal. Kept as a pure module so `node --test` can cover the parser
 * without mounting React or the Zustand store.
 *
 * Supported prefixes (case-insensitive):
 * - `folder:<q>` / `f:<q>` — match folder paths only
 * - `req:<q>` / `r:<q>` — match requests only
 * - `col:<q>` / `c:<q>` — match collections only
 * - `case:<q>` — match test cases only
 * - `doc:<q>` — match documentation only
 * - `is:folder` / `type:folder` etc. — type-only browse (empty needle)
 *
 * A bare `folder:` (or `is:folder`) with no term lists all folders.
 */

export type SearchKind = "request" | "case" | "doc" | "folder" | "collection";

const PREFIX_MAP: Record<string, SearchKind> = {
  folder: "folder",
  f: "folder",
  req: "request",
  r: "request",
  col: "collection",
  c: "collection",
  case: "case",
  doc: "doc",
};

const TYPE_ONLY_MAP: Record<string, SearchKind> = {
  folder: "folder",
  f: "folder",
  req: "request",
  r: "request",
  request: "request",
  col: "collection",
  c: "collection",
  collection: "collection",
  case: "case",
  doc: "doc",
};

export interface ParsedSearch {
  /** The lowercased free-text term, with the prefix stripped. */
  needle: string;
  /** The requested node type, or null for unrestricted search. */
  kind: SearchKind | null;
  /** True when the user typed a recognized prefix (even an empty one). */
  typed: boolean;
}

/** Parse a raw search box string into a typed query. */
export function parseSearchQuery(raw: string): ParsedSearch {
  const trimmed = (raw ?? "").trim();
  const lower = trimmed.toLowerCase();

  // `is:xxx` / `type:xxx` — type-only, no free text.
  const typeOnly = /^(?:is|type):(\S*)$/.exec(lower);
  if (typeOnly) {
    const kind = Object.prototype.hasOwnProperty.call(TYPE_ONLY_MAP, typeOnly[1])
      ? TYPE_ONLY_MAP[typeOnly[1]]
      : null;
    return kind ? { needle: "", kind, typed: true } : { needle: lower, kind: null, typed: false };
  }

  // `<prefix>:<term>` — split at the first colon.
  const colon = trimmed.indexOf(":");
  if (colon > 0) {
    const prefix = lower.slice(0, colon).trim();
    const kind = Object.prototype.hasOwnProperty.call(PREFIX_MAP, prefix)
      ? PREFIX_MAP[prefix]
      : null;
    if (kind) {
      return { needle: trimmed.slice(colon + 1).trim().toLowerCase(), kind, typed: true };
    }
  }

  return { needle: lower, kind: null, typed: false };
}

/**
 * Whether a result of `candidate` should be visible under this query.
 * `folder` candidates are matched by their path; every other candidate is
 * matched by its own free-text haystack.
 */
export function matchesKind(query: ParsedSearch, candidate: SearchKind): boolean {
  if (!query.kind) return true;
  if (query.kind === candidate) return true;
  // A folder query keeps folders visible; collection nodes stay visible so the
  // tree can still be navigated (they are not filtered away).
  if (query.kind === "folder" && candidate === "collection") return true;
  return false;
}

/** Match a free-text haystack against the parsed needle. */
export function matchesNeedle(query: ParsedSearch, haystack: string): boolean {
  return !query.needle || haystack.toLowerCase().includes(query.needle);
}
