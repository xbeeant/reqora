import type { ApiCase, AuthSpec, BodySpec, CaseGroup, CaseRunResult, KeyValue, RequestDraft } from "../types";
import { CASE_GROUPS } from "../types.ts";
import { normalizeRequest } from "./defaults.ts";
import { uid } from "./id.ts";

/**
 * Cases are the Apifox-style "单接口用例": one interface, many named
 * scenarios. Each case keeps an editable snapshot of the interface request;
 * `syncedAt` vs `request.contentUpdatedAt` drives the "接口已变更" hint and the
 * explicit "从接口同步" action (Apifox's manual-sync model, made visible).
 * Renames / moves / doc edits only touch `updatedAt`, so they never mark a
 * case stale.
 */

export function newCaseFromRequest(request: RequestDraft, name = "新用例", group: CaseGroup = "正向"): ApiCase {
  const now = Date.now();
  return {
    id: uid(),
    requestId: request.id,
    name,
    group,
    description: "",
    enabled: true,
    request: normalizeRequest({
      ...request,
      id: uid(),
      // The case keeps scenario data, not the interface's documentation.
      doc: undefined,
      name: request.name,
      // Case staleness is judged against syncedAt; the copy has no timestamp of its own.
      updatedAt: 0,
    }),
    syncedAt: request.contentUpdatedAt ?? request.updatedAt ?? now,
    createdAt: now,
    updatedAt: now,
  };
}

const CASE_ROW_VALUE_FIELDS = ["value", "enabled", "secret", "file", "fileName", "contentType"] as const;

/** Match by stable id first, then by key; the interface owns rows, the case owns their values. */
function mergeCaseRows<T extends KeyValue>(incoming: readonly T[], existing: readonly T[]): T[] {
  const used = new Set<number>();
  return incoming.map((row) => {
    if (!row?.key) return structuredClone(row);
    const lowerKey = row.key.trim().toLowerCase();
    let match = existing.findIndex((old, at) => !used.has(at) && old?.id === row.id);
    if (match < 0) {
      match = existing.findIndex(
        (old, at) => !used.has(at) && old?.key.trim().toLowerCase() === lowerKey,
      );
    }
    if (match < 0) return structuredClone(row);
    used.add(match);
    const saved = existing[match];
    const merged = { ...row, id: saved.id } as T;
    for (const field of CASE_ROW_VALUE_FIELDS) {
      const value = (saved as unknown as Record<string, unknown>)[field];
      if (value !== undefined) (merged as unknown as Record<string, unknown>)[field] = value;
    }
    return merged;
  });
}

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** Keep values typed in the case while accepting new fields added to the interface body. */
function mergeJsonValue(template: unknown, saved: unknown): unknown {
  if (Array.isArray(template) && Array.isArray(saved)) {
    const merged = template.map((item, index) => mergeJsonValue(item, saved[index]));
    for (let index = template.length; index < saved.length; index += 1) merged.push(saved[index]);
    return merged;
  }
  if (isObject(template) && isObject(saved)) {
    const out = Object.create(null) as Record<string, unknown>;
    for (const [key, value] of Object.entries(template)) {
      out[key] = Object.prototype.hasOwnProperty.call(saved, key)
        ? mergeJsonValue(value, saved[key])
        : value;
    }
    for (const [key, value] of Object.entries(saved)) {
      if (!Object.prototype.hasOwnProperty.call(out, key)) out[key] = value;
    }
    return out;
  }
  return saved === undefined ? template : saved;
}

function mergeJsonContent(existing: string, incoming: string): string {
  const saved = (existing ?? "").trim();
  const next = (incoming ?? "").trim();
  if (!saved) return incoming;
  if (!next) return saved;
  try {
    const merged = mergeJsonValue(JSON.parse(next), JSON.parse(saved));
    return JSON.stringify(merged, null, 2);
  } catch {
    return saved;
  }
}

function mergeCaseBody(existing: BodySpec, incoming: BodySpec): BodySpec {
  if (incoming.type === "formUrlEncoded" && existing.type === "formUrlEncoded") {
    return { ...incoming, items: mergeCaseRows(incoming.items, existing.items) };
  }
  if (incoming.type === "formData" && existing.type === "formData") {
    return { ...incoming, items: mergeCaseRows(incoming.items, existing.items) };
  }
  if (incoming.type === "json" && existing.type === "json") {
    return { ...incoming, content: mergeJsonContent(existing.content, incoming.content) };
  }
  if (incoming.type === "raw" && existing.type === "raw") {
    return { ...incoming, content: existing.content?.trim() ? existing.content : incoming.content };
  }
  if (incoming.type === "graphql" && existing.type === "graphql") {
    return {
      ...incoming,
      query: existing.query?.trim() ? existing.query : incoming.query,
      variables: mergeJsonContent(existing.variables ?? "", incoming.variables ?? ""),
    };
  }
  if (incoming.type === "binary" && existing.type === "binary" && existing.data?.trim()) {
    return { ...incoming, data: existing.data };
  }
  return incoming;
}

function mergeCaseAuth(existing: AuthSpec | undefined, incoming: AuthSpec | undefined): AuthSpec {
  const next = incoming ?? { type: "none" };
  if (!existing || existing.type !== next.type) return next;
  return existing;
}

const hasText = (value: string | undefined): boolean => !!value?.trim();

/**
 * Refresh the interface definition in a case while keeping the values entered
 * for the scenario. New interface rows/fields are added; rows removed from the
 * interface disappear, but every surviving row keeps the case's own value.
 */
export function syncCaseFromRequest(caseItem: ApiCase, request: RequestDraft): ApiCase {
  const now = Date.now();
  const incoming = structuredClone(normalizeRequest(request));
  const saved = structuredClone(normalizeRequest(caseItem.request));
  const merged = normalizeRequest({
    ...incoming,
    id: saved.id,
    doc: undefined,
    headers: mergeCaseRows(incoming.headers, saved.headers),
    query: mergeCaseRows(incoming.query, saved.query),
    pathVariables: mergeCaseRows(incoming.pathVariables ?? [], saved.pathVariables ?? []),
    body: mergeCaseBody(saved.body, incoming.body),
    auth: mergeCaseAuth(saved.auth, incoming.auth),
    preScript: hasText(saved.preScript) ? saved.preScript : incoming.preScript,
    postScript: hasText(saved.postScript) ? saved.postScript : incoming.postScript,
    assertions: saved.assertions?.length ? saved.assertions : incoming.assertions,
    stream: saved.stream && saved.stream !== "auto" ? saved.stream : incoming.stream,
    updatedAt: 0,
  });
  return {
    ...caseItem,
    request: merged,
    syncedAt: request.contentUpdatedAt ?? request.updatedAt ?? now,
    updatedAt: now,
  };
}

export function isCaseStale(caseItem: ApiCase, request: RequestDraft | undefined): boolean {
  if (!request) return false;
  const updatedAt = request.contentUpdatedAt ?? request.updatedAt ?? 0;
  return updatedAt > 0 && updatedAt > (caseItem.syncedAt || 0);
}

export function countByGroup(cases: ApiCase[]): Record<CaseGroup, number> {
  const counts = Object.fromEntries(CASE_GROUPS.map((group) => [group, 0])) as Record<CaseGroup, number>;
  for (const item of cases) counts[item.group] += 1;
  return counts;
}

export function sortCases(cases: ApiCase[]): ApiCase[] {
  const order = new Map(CASE_GROUPS.map((group, index) => [group, index]));
  return [...cases].sort(
    (left, right) =>
      (order.get(left.group) ?? 99) - (order.get(right.group) ?? 99) ||
      left.createdAt - right.createdAt,
  );
}

/** Result of one case run, derived from the shared response/outcome slots. */
export function summarizeRun(
  response: { status: number; timeMs: number; ok: boolean } | null,
  outcome: { tests: { ok: boolean }[]; error: string | null; preError: string | null } | null,
  expectedStatus: number | undefined,
  error?: string,
): CaseRunResult {
  const passed = outcome?.tests.filter((test) => test.ok).length ?? 0;
  const failed = (outcome?.tests.length ?? 0) - passed;
  const statusOk = response ? (expectedStatus === undefined ? response.ok : response.status === expectedStatus) : false;
  return {
    at: Date.now(),
    status: response?.status ?? null,
    ok: statusOk && failed === 0 && !outcome?.error && !outcome?.preError && !error,
    timeMs: response?.timeMs ?? 0,
    passed,
    failed,
    error: error ?? outcome?.error ?? outcome?.preError ?? undefined,
  };
}

/** 每个用例保留的执行历史上限（最新在前，封顶截断）。 */
const CASE_RUN_HISTORY_CAP = 50;

/** 追加一条执行记录到用例历史：最新在前，超过上限截断尾部。 */
export function pushCaseRun(
  history: CaseRunResult[] | undefined,
  summary: CaseRunResult,
): CaseRunResult[] {
  return [summary, ...(history ?? [])].slice(0, CASE_RUN_HISTORY_CAP);
}
