/**
 * Response comparison for execution history — the "Compare Responses"
 * workflow from Insomnia/Restfox. Pure functions only: history records stay
 * in the encrypted local database and never enter the workspace snapshot.
 *
 * All algorithms are bounded. A 100k-line body is truncated to a window
 * rather than building a quadratic LCS table.
 */
import { parseJsonc } from "./jsonc.ts";
import type { ResponseData } from "../types.ts";

export type DiffKind = "context" | "add" | "remove";

export interface DiffLine {
  kind: DiffKind;
  text: string;
  oldLine?: number;
  newLine?: number;
}

export interface DiffResult {
  lines: DiffLine[];
  added: number;
  removed: number;
  truncated: boolean;
}

export interface JsonDiffEntry {
  path: string;
  kind: "added" | "removed" | "changed";
  before?: string;
  after?: string;
}

export interface ResponseComparison {
  statusBefore: number | null;
  statusAfter: number | null;
  statusChanged: boolean;
  timeDeltaMs: number;
  sizeDelta: number;
  mode: "json" | "text";
  headers: DiffResult;
  body: DiffResult;
  fields: JsonDiffEntry[];
  truncated: boolean;
}

const MAX_LINES = 800;
const MAX_PATHS = 2000;

function toLines(text: string): string[] {
  // Pretty JSON and most captured bodies are LF-only; skip the regex scan in
  // that common case while keeping CR/CRLF normalization identical.
  return text.includes("\r") ? text.replace(/\r\n?/g, "\n").split("\n") : text.split("\n");
}

/** Line-level LCS diff. Equal prefix/suffix lines are kept as context. */
export function diffText(before: string, after: string, maxLines = MAX_LINES): DiffResult {
  const leftLines = toLines(before);
  const rightLines = toLines(after);
  const truncated = leftLines.length > maxLines || rightLines.length > maxLines;
  const left = leftLines.slice(0, maxLines);
  const right = rightLines.slice(0, maxLines);
  const n = left.length;
  const m = right.length;

  // Real diffs usually change a handful of lines inside a mostly identical
  // payload. Strip the equal prefix/suffix first: the LCS table then scales
  // with the changed window, not with the whole 800-line body.
  let prefix = 0;
  while (prefix < n && prefix < m && left[prefix] === right[prefix]) prefix += 1;
  let suffix = 0;
  while (
    suffix < n - prefix &&
    suffix < m - prefix &&
    left[n - 1 - suffix] === right[m - 1 - suffix]
  ) {
    suffix += 1;
  }

  const a = left.slice(prefix, n - suffix);
  const b = right.slice(prefix, m - suffix);
  const rows = a.length;
  const cols = b.length;
  const table = new Uint16Array((rows + 1) * (cols + 1));
  const stride = cols + 1;
  const at = (i: number, j: number): number => table[i * stride + j];
  for (let i = rows - 1; i >= 0; i -= 1) {
    for (let j = cols - 1; j >= 0; j -= 1) {
      table[i * stride + j] = a[i] === b[j]
        ? at(i + 1, j + 1) + 1
        : Math.max(at(i + 1, j), at(i, j + 1));
    }
  }

  const lines: DiffLine[] = [];
  let added = 0;
  let removed = 0;
  for (let index = 0; index < prefix; index += 1) {
    lines.push({ kind: "context", text: left[index], oldLine: index + 1, newLine: index + 1 });
  }
  let i = 0;
  let j = 0;
  while (i < rows && j < cols) {
    if (a[i] === b[j]) {
      lines.push({
        kind: "context",
        text: a[i],
        oldLine: prefix + i + 1,
        newLine: prefix + j + 1,
      });
      i += 1;
      j += 1;
    } else if (at(i + 1, j) >= at(i, j + 1)) {
      lines.push({ kind: "remove", text: a[i], oldLine: prefix + i + 1 });
      removed += 1;
      i += 1;
    } else {
      lines.push({ kind: "add", text: b[j], newLine: prefix + j + 1 });
      added += 1;
      j += 1;
    }
  }
  while (i < rows) {
    lines.push({ kind: "remove", text: a[i], oldLine: prefix + i + 1 });
    removed += 1;
    i += 1;
  }
  while (j < cols) {
    lines.push({ kind: "add", text: b[j], newLine: prefix + j + 1 });
    added += 1;
    j += 1;
  }
  for (let index = 0; index < suffix; index += 1) {
    lines.push({
      kind: "context",
      text: left[n - suffix + index],
      oldLine: n - suffix + index + 1,
      newLine: m - suffix + index + 1,
    });
  }
  return { lines, added, removed, truncated };
}

function scalar(value: unknown): string {
  if (typeof value === "string") return value;
  if (value === null) return "null";
  // Most flattened leaves are scalars; skip JSON.stringify for the common
  // finite number / boolean cases while keeping its NaN/Infinity -> null rule.
  if (typeof value === "number") return Number.isFinite(value) ? String(value) : "null";
  if (typeof value === "boolean") return String(value);
  return JSON.stringify(value) ?? String(value);
}

interface FlattenResult {
  values: Map<string, string>;
  truncated: boolean;
}

function objectChildPath(parent: string, key: string): string {
  const first = key.charCodeAt(0);
  const identifierStart =
    (first >= 65 && first <= 90) ||
    (first >= 97 && first <= 122) ||
    first === 36 ||
    first === 95;
  let identifier = identifierStart;
  for (let index = 1; identifier && index < key.length; index += 1) {
    const code = key.charCodeAt(index);
    identifier =
      (code >= 65 && code <= 90) ||
      (code >= 97 && code <= 122) ||
      (code >= 48 && code <= 57) ||
      code === 36 ||
      code === 95;
  }
  return identifier ? `${parent}.${key}` : `${parent}[${JSON.stringify(key)}]`;
}

function flattenJsonBounded(
  value: unknown,
  prefix = "$",
  out: Map<string, string> = new Map(),
  depth = 0,
  result: FlattenResult = { values: out, truncated: false },
): FlattenResult {
  if (depth > 40) {
    result.truncated = true;
    return result;
  }
  if (out.size >= MAX_PATHS) {
    result.truncated = true;
    return result;
  }
  if (value === null || typeof value !== "object") {
    out.set(prefix, scalar(value));
    return result;
  }
  const record = value as Record<string, unknown>;
  if (Array.isArray(value)) {
    if (value.length === 0) out.set(prefix, "[]");
    let index = 0;
    for (; index < value.length && out.size < MAX_PATHS; index += 1) {
      flattenJsonBounded(value[index], `${prefix}[${index}]`, out, depth + 1, result);
    }
    if (index < value.length) result.truncated = true;
    return result;
  }
  // Object.keys avoids the [key, value] tuple array created by Object.entries.
  const keys = Object.keys(record);
  if (keys.length === 0) out.set(prefix, "{}");
  let index = 0;
  for (; index < keys.length && out.size < MAX_PATHS; index += 1) {
    const key = keys[index];
    flattenJsonBounded(record[key], objectChildPath(prefix, key), out, depth + 1, result);
  }
  if (index < keys.length) result.truncated = true;
  return result;
}

/** Flatten a JSON value to path → scalar pairs. */
export function flattenJson(
  value: unknown,
  prefix = "$",
  out: Map<string, string> = new Map(),
  depth = 0,
): Map<string, string> {
  return flattenJsonBounded(value, prefix, out, depth).values;
}

function hasSameKeyOrder(a: Map<string, string>, b: Map<string, string>): boolean {
  if (a.size !== b.size) return false;
  const left = a.keys();
  const right = b.keys();
  while (true) {
    const l = left.next();
    const r = right.next();
    if (l.done || r.done) return l.done === r.done;
    if (l.value !== r.value) return false;
  }
}

/** Structural JSON diff: added / removed / changed paths. */
export function diffJson(before: unknown, after: unknown): { fields: JsonDiffEntry[]; truncated: boolean } {
  const left = flattenJsonBounded(before);
  const right = flattenJsonBounded(after);
  const a = left.values;
  const b = right.values;
  const capped = left.truncated || right.truncated;

  // Captured responses normally keep the same key order, so only changed
  // leaves need sorting instead of the whole flattened path union.
  if (hasSameKeyOrder(a, b)) {
    const fields: JsonDiffEntry[] = [];
    for (const [path, beforeValue] of a) {
      const afterValue = b.get(path);
      if (afterValue !== beforeValue) {
        fields.push({ path, kind: "changed", before: beforeValue, after: afterValue });
      }
    }
    fields.sort((x, y) => (x.path < y.path ? -1 : x.path > y.path ? 1 : 0));
    if (fields.length > MAX_PATHS) fields.length = MAX_PATHS;
    return { fields, truncated: capped };
  }

  const pathSet = new Set(a.keys());
  for (const path of b.keys()) pathSet.add(path);
  const paths = [...pathSet].sort();
  const fields: JsonDiffEntry[] = [];
  for (const path of paths) {
    if (fields.length >= MAX_PATHS) break;
    const inA = a.has(path);
    const inB = b.has(path);
    if (inA && inB) {
      if (a.get(path) !== b.get(path)) {
        fields.push({ path, kind: "changed", before: a.get(path), after: b.get(path) });
      }
    } else if (inA) {
      fields.push({ path, kind: "removed", before: a.get(path) });
    } else {
      fields.push({ path, kind: "added", after: b.get(path) });
    }
  }
  return { fields, truncated: capped || paths.length > MAX_PATHS };
}

function bodyText(response: ResponseData): string {
  if (!response.body) return "";
  if (response.bodyKind === "binary") return `<binary payload · ${response.size} bytes>`;
  return response.body;
}

function headerText(response: ResponseData): string {
  return [...response.headers]
    .sort((a, b) => a.name.localeCompare(b.name))
    .map((header) => `${header.name}: ${header.value}`)
    .join("\n");
}

/** Compare two history responses: metadata, headers, body and (for JSON) fields. */
export function compareResponses(
  before: ResponseData | null,
  after: ResponseData | null,
): ResponseComparison | null {
  if (!before || !after) return null;
  let beforeJson: unknown;
  let afterJson: unknown;
  try {
    beforeJson = parseJsonc(bodyText(before));
    afterJson = parseJsonc(bodyText(after));
  } catch {
    beforeJson = undefined;
    afterJson = undefined;
  }
  const jsonMode =
    beforeJson !== undefined && afterJson !== undefined &&
    typeof beforeJson === "object" && beforeJson !== null &&
    typeof afterJson === "object" && afterJson !== null &&
    before.bodyKind !== "binary" && after.bodyKind !== "binary";
  const bodyBefore = jsonMode ? JSON.stringify(beforeJson, null, 2) : bodyText(before);
  const bodyAfter = jsonMode ? JSON.stringify(afterJson, null, 2) : bodyText(after);
  const body = diffText(bodyBefore, bodyAfter);
  const headers = diffText(headerText(before), headerText(after));
  const fields = jsonMode ? diffJson(beforeJson, afterJson) : { fields: [] as JsonDiffEntry[], truncated: false };
  return {
    statusBefore: before.status,
    statusAfter: after.status,
    statusChanged: before.status !== after.status,
    timeDeltaMs: after.timeMs - before.timeMs,
    sizeDelta: after.size - before.size,
    mode: jsonMode ? "json" : "text",
    body,
    headers,
    fields: fields.fields,
    truncated: body.truncated || headers.truncated || fields.truncated,
  };
}
