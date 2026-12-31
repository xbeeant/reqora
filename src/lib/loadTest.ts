/**
 * Bounded, deterministic-first load testing primitives.
 *
 * The CLI injects the same requester used by run-case / run-scenario, so a
 * load run exercises the production request pipeline. This module only plans,
 * schedules and summarizes; it never sends bytes itself and never records
 * response bodies, URLs with secrets, or credentials.
 */
import { redactFreeText } from "./redact.ts";
import type { RequestDraft, WorkspaceSnapshot } from "../types.ts";

export interface LoadTestOptions {
  iterations?: number;
  concurrency?: number;
  rampUpMs?: number;
  thinkMs?: number;
  failOnStatus?: number;
}

export interface EffectiveLoadOptions {
  iterations: number;
  concurrency: number;
  rampUpMs: number;
  thinkMs: number;
  failOnStatus: number;
}

export interface LoadTarget {
  id: string;
  name: string;
  method: string;
  /** Redacted — safe to commit with the load plan. */
  url: string;
  collectionId: string;
  folder: string;
}

export interface LoadPlan {
  schema: "reqora.load-plan.v1";
  targetMode: "collection" | "request";
  selector: string;
  options: EffectiveLoadOptions;
  targets: LoadTarget[];
  notes: string[];
}

export interface LoadSendResult {
  ok: boolean;
  status?: number | null;
  timeMs?: number;
  error?: string;
}

export interface LoadEvidence {
  schema: "reqora.load.v1";
  plan: LoadPlan;
  summary: {
    requests: number;
    ok: number;
    failed: number;
    elapsedMs: number;
    requestsPerSecond: number;
    minMs: number;
    avgMs: number;
    p50Ms: number;
    p95Ms: number;
    p99Ms: number;
    maxMs: number;
  };
  statusCounts: Record<string, number>;
  errors: { requestId: string; message: string }[];
  notes: string[];
}

const DEFAULT_OPTIONS: EffectiveLoadOptions = {
  iterations: 20,
  concurrency: 4,
  rampUpMs: 0,
  thinkMs: 0,
  failOnStatus: 400,
};

function clampInt(value: number | undefined, fallback: number, min: number, max: number): number {
  const parsed = Number(value);
  if (!Number.isFinite(parsed)) return fallback;
  return Math.max(min, Math.min(max, Math.floor(parsed)));
}

function findByNameOrId<T extends { id: string; name: string }>(
  items: readonly T[],
  ref: string,
): T | null {
  const trimmed = ref.trim();
  const exact = items.find((item) => item.id === trimmed || item.name === trimmed);
  if (exact) return exact;
  const matches = items.filter((item) => item.name.includes(trimmed));
  return matches.length === 1 ? matches[0] : null;
}

/** Resolve a collection name/id or a single request name/id into load targets. */
export function resolveLoadTargets(
  snapshot: WorkspaceSnapshot,
  selector: { collection?: string; request?: string },
): { targets: LoadTarget[]; requests: RequestDraft[]; mode: "collection" | "request"; notes: string[] } {
  const collections = snapshot.collections ?? [];
  const notes: string[] = [];
  if (selector.collection) {
    const collection = findByNameOrId(collections, selector.collection);
    if (!collection) throw new Error(`找不到集合「${selector.collection}」`);
    const requests = (collection.items ?? []).filter((item) => item?.id && item?.url);
    if (requests.length === 0) throw new Error(`集合「${collection.name}」没有可运行的接口`);
    return {
      targets: requests.map((item) => ({
        id: item.id,
        name: item.name,
        method: item.method,
        url: redactFreeText(item.url),
        collectionId: collection.id,
        folder: item.folder ?? "",
      })),
      requests,
      mode: "collection",
      notes,
    };
  }
  if (selector.request) {
    const request = findByNameOrId(
      collections.flatMap((collection) => collection.items ?? []),
      selector.request,
    );
    if (!request) throw new Error(`找不到接口「${selector.request}」`);
    const owner = collections.find((collection) =>
      (collection.items ?? []).some((item) => item.id === request.id),
    );
    notes.push("单接口负载：集合级鉴权按请求 owner 解析，行为与 run-case 一致。");
    return {
      targets: [{
        id: request.id,
        name: request.name,
        method: request.method,
        url: redactFreeText(request.url),
        collectionId: owner?.id ?? "",
        folder: request.folder ?? "",
      }],
      requests: [request],
      mode: "request",
      notes,
    };
  }
  throw new Error("必须用 --collection 或 --request 指定负载目标");
}

/** Build a committed-safe plan. URLs are redacted; response bodies are never stored. */
export function buildLoadPlan(
  snapshot: WorkspaceSnapshot,
  selector: { collection?: string; request?: string },
  options: LoadTestOptions = {},
): { plan: LoadPlan; requests: RequestDraft[] } {
  const resolved = resolveLoadTargets(snapshot, selector);
  const effective: EffectiveLoadOptions = {
    iterations: clampInt(options.iterations, DEFAULT_OPTIONS.iterations, 1, 10_000),
    concurrency: clampInt(options.concurrency, DEFAULT_OPTIONS.concurrency, 1, 200),
    rampUpMs: clampInt(options.rampUpMs, DEFAULT_OPTIONS.rampUpMs, 0, 60_000),
    thinkMs: clampInt(options.thinkMs, DEFAULT_OPTIONS.thinkMs, 0, 60_000),
    failOnStatus: clampInt(options.failOnStatus, DEFAULT_OPTIONS.failOnStatus, 100, 599),
  };
  const notes = [...resolved.notes];
  if (effective.concurrency > effective.iterations) {
    notes.push(`并发 ${effective.concurrency} 高于迭代数 ${effective.iterations}，实际有效并发降为 ${effective.iterations}。`);
    effective.concurrency = effective.iterations;
  }
  return {
    plan: {
      schema: "reqora.load-plan.v1",
      targetMode: resolved.mode,
      selector: selector.collection ?? selector.request ?? "",
      options: effective,
      targets: resolved.targets,
      notes,
    },
    requests: resolved.requests,
  };
}

function percentile(sorted: readonly number[], ratio: number): number {
  if (sorted.length === 0) return 0;
  const index = Math.max(0, Math.min(sorted.length - 1, Math.ceil(sorted.length * ratio) - 1));
  return sorted[index];
}

/** Execute a load plan with an injected sender. No timers are read unless omitted. */
export async function runLoadPlan(options: {
  plan: LoadPlan;
  requests: readonly RequestDraft[];
  send: (request: RequestDraft, index: number) => Promise<LoadSendResult>;
  now?: () => number;
  sleep?: (ms: number) => Promise<void>;
}): Promise<LoadEvidence> {
  const now = options.now ?? (() => Date.now());
  const sleep = options.sleep ?? ((ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms)));
  const { iterations, concurrency, rampUpMs, thinkMs, failOnStatus } = options.plan.options;
  const latencies: number[] = [];
  const statusCounts: Record<string, number> = {};
  const errors: { requestId: string; message: string }[] = [];
  let cursor = 0;
  let ok = 0;
  let failed = 0;
  const startedAt = now();

  const worker = async (workerIndex: number): Promise<void> => {
    if (rampUpMs > 0 && workerIndex > 0) {
      await sleep(Math.round((rampUpMs * workerIndex) / concurrency));
    }
    while (cursor < iterations) {
      const index = cursor;
      cursor += 1;
      const request = options.requests[index % options.requests.length];
      const before = now();
      let result: LoadSendResult;
      try {
        result = await options.send(request, index);
      } catch (error) {
        result = { ok: false, error: error instanceof Error ? error.message : String(error) };
      }
      const after = now();
      const latency = Number.isFinite(result.timeMs) ? Number(result.timeMs) : after - before;
      latencies.push(Math.max(0, latency));
      const status = result.status ?? null;
      const statusKey = status === null ? "ERR" : String(status);
      statusCounts[statusKey] = (statusCounts[statusKey] ?? 0) + 1;
      const accepted = result.ok && !result.error && (status === null || status < failOnStatus);
      if (accepted) ok += 1;
      else {
        failed += 1;
        if (errors.length < 20) {
          errors.push({
            requestId: request.id,
            message: redactFreeText(result.error ?? `HTTP ${statusKey}`),
          });
        }
      }
      if (thinkMs > 0) await sleep(thinkMs);
    }
  };

  await Promise.all(Array.from({ length: concurrency }, (_, index) => worker(index)));
  const elapsedMs = Math.max(0, now() - startedAt);
  const sorted = [...latencies].sort((a, b) => a - b);
  const sum = sorted.reduce((total, value) => total + value, 0);
  return {
    schema: "reqora.load.v1",
    plan: options.plan,
    summary: {
      requests: iterations,
      ok,
      failed,
      elapsedMs,
      requestsPerSecond: elapsedMs > 0 ? Number(((iterations / elapsedMs) * 1000).toFixed(2)) : 0,
      minMs: sorted[0] ?? 0,
      avgMs: sorted.length > 0 ? Number((sum / sorted.length).toFixed(2)) : 0,
      p50Ms: percentile(sorted, 0.5),
      p95Ms: percentile(sorted, 0.95),
      p99Ms: percentile(sorted, 0.99),
      maxMs: sorted[sorted.length - 1] ?? 0,
    },
    statusCounts,
    errors,
    notes: [
      ...options.plan.notes,
      "仅记录聚合指标与脱敏错误摘要，不保存响应体、请求体或明文凭据。",
      "本机 Node/k6 负载不等价于生产压测平台；请结合目标系统容量谨慎解释结果。",
    ],
  };
}

/** Generate a k6 script from the redacted plan for execution in a controlled environment. */
export function emitK6Script(plan: LoadPlan): string {
  const targets = plan.targets.map((target) => ({
    name: target.name,
    method: target.method,
    url: target.url,
  }));
  const { iterations, concurrency, rampUpMs, thinkMs, failOnStatus } = plan.options;
  // One k6 worker per planned concurrent worker, each with its own fixed slice
  // of the total iterations and a ramp-up start time that mirrors runLoadPlan.
  const workers = Math.max(1, Math.min(concurrency, iterations));
  const baseIterations = Math.floor(iterations / workers);
  const remainder = iterations % workers;
  const scenarios: Record<
    string,
    { executor: "per-vu-iterations"; vus: number; iterations: number; startTime: string }
  > = {};
  const targetOffsets: Record<string, number> = {};
  let targetOffset = 0;
  for (let index = 0; index < workers; index += 1) {
    const workerIterations = baseIterations + (index < remainder ? 1 : 0);
    if (workerIterations <= 0) continue;
    const startMs = rampUpMs > 0 ? Math.round((rampUpMs * index) / concurrency) : 0;
    const workerName = `worker_${index + 1}`;
    scenarios[workerName] = {
      executor: "per-vu-iterations",
      vus: 1,
      iterations: workerIterations,
      startTime: `${startMs}ms`,
    };
    // Each scenario owns its own k6 iterationInTest counter, so carry the
    // global round-robin position explicitly across scenario boundaries.
    targetOffsets[workerName] = targetOffset;
    targetOffset += workerIterations;
  }
  return [
    "// Generated by Reqora reqora.load.v1 — URLs are redacted.",
    "// Fill in variables/secrets in your controlled k6 environment before running.",
    "import http from 'k6/http';",
    "import { check, sleep } from 'k6';",
    "",
    `export const options = ${JSON.stringify({
      scenarios,
      // k6 treats a failed check as data, not a non-zero exit, unless a
      // threshold consumes it. Match the local runner's failOnStatus gate.
      thresholds: { checks: ["rate==1"] },
    }, null, 2)};`,
    "",
    `const THINK_MS = ${thinkMs};`,
    `const FAIL_ON_STATUS = ${failOnStatus};`,
    "",
    `const TARGETS = ${JSON.stringify(targets, null, 2)};`,
    `const TARGET_OFFSETS = ${JSON.stringify(targetOffsets)};`,
    "",
    "export default function () {",
    "  const target = TARGETS[((TARGET_OFFSETS[exec.scenario.name] ?? 0) + exec.scenario.iterationInTest) % TARGETS.length];",
    "  const res = http.request(target.method, target.url);",
    // k6 reports status 0 when the request never produced a response (DNS,
    // connection refused, timeout); those must not satisfy the status check.
    "  check(res, { [`status < ${FAIL_ON_STATUS}`]: (r) => r.status > 0 && r.status < FAIL_ON_STATUS });",
    "  if (THINK_MS > 0) sleep(THINK_MS / 1000);",
    "}",
    "",
  ].join("\n");
}
