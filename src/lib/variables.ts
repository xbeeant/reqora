import type { KeyValue } from "../types.ts";
import { DYNAMIC_VARIABLES } from "./dynamic.ts";
import { pathVariableKeys, variablesFrom } from "./template.ts";
import type { ScopedVariableSource, VariableScopeKind } from "./variableScopes.ts";
import { VARIABLE_SCOPE_LABELS } from "./variableScopes.ts";

export type VariableSource = VariableScopeKind | "path" | "dynamic";

export interface VariableSuggestion {
  /** Matched / displayed name, without the `{{ }}` wrapper. */
  key: string;
  /** Exact text inserted at the caret (defaults to `{{key}}`). */
  insert: string;
  source: VariableSource;
  /** Preview of an environment variable's current value. */
  value?: string;
  /** One-line explanation shown next to the suggestion. */
  detail?: string;
}

export const VARIABLE_SOURCE_LABELS: Record<VariableSource, string> = {
  ...VARIABLE_SCOPE_LABELS,
  path: "路径参数",
  dynamic: "动态变量",
};

/**
 * Everything the `{{` autocomplete can offer for the current request:
 * scoped variables (local → data → environment → collection → folder →
 * global), path variables discovered in the URL, and the built-in dynamic
 * tokens. Order matters — scoped variables first, then path parameters, then
 * the (long) dynamic list.
 */
export function collectVariableSuggestions(input: {
  environmentVariables?: KeyValue[];
  url?: string;
  /** Optional pre-resolved scopes (see `resolveScopedVariables`). */
  scoped?: ScopedVariableSource[];
}): VariableSuggestion[] {
  const out: VariableSuggestion[] = [];
  const taken = new Set<string>();

  if (input.scoped?.length) {
    for (const source of input.scoped) {
      if (taken.has(source.key)) continue;
      taken.add(source.key);
      out.push({
        key: source.key,
        insert: `{{${source.key}}}`,
        source: source.scope,
        ...(source.secret ? {} : { value: source.value }),
        detail: source.secret
          ? `${VARIABLE_SCOPE_LABELS[source.scope]} · 私密，值已隐藏`
          : VARIABLE_SCOPE_LABELS[source.scope],
      });
    }
  } else {
    const variables = variablesFrom(input.environmentVariables ?? []);
    for (const [key, value] of Object.entries(variables)) {
      taken.add(key);
      out.push({ key, insert: `{{${key}}}`, source: "environment", value });
    }
  }

  for (const key of pathVariableKeys(input.url ?? "")) {
    if (taken.has(key)) continue;
    taken.add(key);
    out.push({
      key,
      // Path parameters are referenced as `:key` in the URL, not `{{key}}`.
      insert: `:${key}`,
      source: "path",
      detail: "URL 路径参数，值在 Params → 路径参数 中填写",
    });
  }

  for (const item of DYNAMIC_VARIABLES) {
    if (taken.has(item.key)) continue;
    taken.add(item.key);
    out.push({
      key: item.key,
      insert: `{{${item.key}}}`,
      source: "dynamic",
      detail: item.group ? `${item.group} · ${item.description}` : item.description,
    });
  }

  return out;
}

/** Prefix matches first, then substring matches; capped for a compact menu. */
export function filterVariableSuggestions(
  suggestions: readonly VariableSuggestion[],
  query: string,
  limit = 12,
): VariableSuggestion[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return suggestions.slice(0, limit) as VariableSuggestion[];
  const starts: VariableSuggestion[] = [];
  const includes: VariableSuggestion[] = [];
  for (const item of suggestions) {
    const key = item.key.toLowerCase();
    if (key.startsWith(needle)) starts.push(item);
    else if (key.includes(needle)) includes.push(item);
  }
  return [...starts, ...includes].slice(0, limit);
}
