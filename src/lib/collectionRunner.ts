/**
 * Blitz-style Collection Runner, as a transport-injected pure orchestrator.
 *
 * Runs every enabled request of a collection (or an explicit id list) in
 * order, with an optional delay between requests, environment-variable
 * overrides and a configurable failure policy. The desktop store and the
 * MCP/CLI entry points inject the same transport so the semantics never
 * drift — the same approach used by `scenarioRunner.ts`.
 */
import type { RequestDraft } from "../types.ts";

export interface CollectionRunRequest {
  request: RequestDraft;
  collectionId: string;
  folder?: string;
}

export interface CollectionRunOptions {
  /** Requests to run, in order. */
  requests: CollectionRunRequest[];
  /** Delay in milliseconds applied BEFORE each request except the first. */
  delayMs?: number;
  /** Stop on the first failure instead of continuing (default: continue). */
  stopOnFailure?: boolean;
  /** Variables merged over the active environment for every request. */
  variables?: Record<string, string>;
  /** Injectable for tests and for the MCP/CLI transports. */
  transport: (
    request: RequestDraft,
    variables: Record<string, string>,
  ) => Promise<CollectionStepResult>;
  sleep?: (ms: number) => Promise<void>;
}

export interface CollectionStepResult {
  ok: boolean;
  status?: number | null;
  timeMs?: number;
  error?: string;
}

export interface CollectionRunResult {
  steps: (CollectionStepResult & { requestId: string; name: string })[];
  passed: number;
  failed: number;
  skipped: number;
  ok: boolean;
  totalMs: number;
}

const DEFAULT_SLEEP = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

/** Run a collection with per-request delay and failure policy. */
export async function runCollection(options: CollectionRunOptions): Promise<CollectionRunResult> {
  const started = Date.now();
  const steps: CollectionRunResult["steps"] = [];
  const delay = Math.min(Math.max(Math.floor(options.delayMs ?? 0), 0), 60_000);
  const sleep = options.sleep ?? DEFAULT_SLEEP;
  let stopped = false;

  for (const [index, entry] of options.requests.entries()) {
    if (stopped) {
      steps.push({ requestId: entry.request.id, name: entry.request.name, ok: true, error: "跳过（前序失败）" });
      continue;
    }
    if (index > 0 && delay > 0) await sleep(delay);
    const variables = { ...(options.variables ?? {}) };
    let result: CollectionStepResult;
    try {
      result = await options.transport(entry.request, variables);
    } catch (error) {
      result = { ok: false, error: error instanceof Error ? error.message : String(error) };
    }
    steps.push({ requestId: entry.request.id, name: entry.request.name, ...result });
    if (!result.ok && options.stopOnFailure) stopped = true;
  }

  const skipped = steps.filter((step) => step.error === "跳过（前序失败）").length;
  const failed = steps.filter((step) => step.error !== "跳过（前序失败）" && !step.ok).length;
  const passed = steps.length - failed - skipped;
  return {
    steps,
    passed,
    failed,
    skipped,
    ok: failed === 0,
    totalMs: Date.now() - started,
  };
}

/** Build a flat run list from one collection, optionally scoped to a folder. */
export function requestsFromCollection(
  collection: { id: string; items: RequestDraft[] },
  folder?: string,
): CollectionRunRequest[] {
  const path = folder?.trim() ?? "";
  return (collection.items ?? [])
    .filter((item) => !path || (item.folder ?? "") === path || (item.folder ?? "").startsWith(`${path}/`))
    .map((item) => ({ request: item, collectionId: collection.id, folder: item.folder ?? "" }));
}
