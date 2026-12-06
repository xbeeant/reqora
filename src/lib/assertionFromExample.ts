/**
 * Apifox-style "generate assertions from a documented response example".
 *
 * The generated rules are ordinary `AssertionSpec` values: a status check,
 * a content-type header check, and bounded JSON path checks derived from the
 * example body. Scalars become `eq` checks (they pin the contract); objects
 * and arrays become `exists` checks (they pin structure without freezing
 * left-side values). Nothing is written back to the document — the caller
 * decides whether to merge the rules into the request's assertion list.
 */
import type { AssertionSpec, ResponseExample } from "../types.ts";
import { uid } from "./id.ts";
import { parseJsonc } from "./jsonc.ts";

export interface GenerateOptions {
  /** Cap on generated JSON field checks. Default 40. */
  maxFields?: number;
  /** Skip scalar value equality in favour of `exists`. Default false. */
  structureOnly?: boolean;
}

const DEFAULT_MAX_FIELDS = 40;
const MAX_DEPTH = 12;

function scalar(value: unknown): string | null {
  if (value === null) return "null";
  if (typeof value === "string" || typeof value === "number" || typeof value === "boolean") {
    return String(value);
  }
  return null;
}

function collectPaths(value: unknown, prefix = "$", depth = 0, out: { path: string; value: unknown }[] = []): void {
  if (depth > MAX_DEPTH || out.length >= DEFAULT_MAX_FIELDS * 2) return;
  if (Array.isArray(value)) {
    if (value.length === 0) {
      out.push({ path: `${prefix}.length`, value: 0 });
      return;
    }
    // Only the first element defines the shape; asserting every array item
    // would blow up the rule list on realistic list endpoints.
    collectPaths(value[0], `${prefix}[0]`, depth + 1, out);
    out.push({ path: `${prefix}.length`, value: value.length });
    return;
  }
  if (value !== null && typeof value === "object") {
    for (const [key, child] of Object.entries(value as Record<string, unknown>)) {
      const path = /^[A-Za-z_$][\w$]*$/.test(key) ? `${prefix}.${key}` : `${prefix}["${key}"]`;
      if (scalar(child) !== null) out.push({ path, value: child });
      else collectPaths(child, path, depth + 1, out);
    }
    return;
  }
  out.push({ path: prefix, value });
}

function rule(name: string, source: AssertionSpec["source"], path: string, op: AssertionSpec["op"], value: string): AssertionSpec {
  return { id: uid(), enabled: true, name, source, path, op, value };
}

/**
 * Derive assertions from one documented example. Returns an empty array when
 * the example carries no usable status/body information.
 */
export function assertionsFromExample(example: ResponseExample, options: GenerateOptions = {}): AssertionSpec[] {
  const out: AssertionSpec[] = [];
  const maxFields = Math.max(1, options.maxFields ?? DEFAULT_MAX_FIELDS);
  if (example.status > 0) {
    out.push(rule(`状态码 ${example.status}`, "status", "$", "eq", String(example.status)));
  }
  const contentType = example.contentType.trim();
  if (contentType) {
    const family = contentType.split(";")[0].trim().toLowerCase();
    out.push(rule(`Content-Type 含 ${family}`, "header", "content-type", "contains", family));
  }
  if (!example.body.trim()) return out;

  // Non-JSON examples are checked as raw text, not fed into JSON.parse.
  const looksJson = /json/i.test(contentType) || /^[{[]/.test(example.body.trim());
  if (!looksJson) {
    out.push(rule("响应体非空", "text", "$", "contains", ""));
    return out;
  }
  let parsed: unknown;
  try {
    parsed = parseJsonc(example.body);
  } catch {
    out.push(rule("响应体非空", "text", "$", "contains", ""));
    return out;
  }
  if (parsed === null || typeof parsed !== "object") {
    if (!options.structureOnly) {
      const value = scalar(parsed);
      if (value !== null) out.push(rule("根值", "json", "$", "eq", value));
    }
    return out;
  }

  const paths: { path: string; value: unknown }[] = [];
  collectPaths(parsed, "$", 0, paths);
  const seen = new Set<string>();
  for (const entry of paths) {
    if (out.length >= maxFields + 2) break;
    if (seen.has(entry.path)) continue;
    seen.add(entry.path);
    const value = scalar(entry.value);
    if (value !== null && !options.structureOnly) {
      out.push(rule(`${entry.path} = ${value}`, "json", entry.path, "eq", value));
    } else {
      out.push(rule(`${entry.path} 存在`, "json", entry.path, "exists", ""));
    }
  }
  return out;
}

/** Merge generated rules, dropping duplicates against the existing list. */
export function mergeAssertions(
  existing: AssertionSpec[],
  generated: AssertionSpec[],
): AssertionSpec[] {
  const key = (item: AssertionSpec): string =>
    `${item.source}|${item.path}|${item.op}|${item.value}`;
  const seen = new Set(existing.map(key));
  const additions = generated.filter((item) => {
    const id = key(item);
    if (seen.has(id)) return false;
    seen.add(id);
    return true;
  });
  return [...existing, ...additions];
}
