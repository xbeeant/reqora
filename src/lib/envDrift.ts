/**
 * Blitz-style "Initial vs Current values" for one environment.
 *
 * `initialVariables` is the committed baseline (safe to share / Git-track);
 * `variables` is the local working copy, which may contain private tokens.
 * Drift = keys whose value, enabled state or private flag changed, plus keys
 * present on only one side. The baseline is stored as an optional field on
 * `Environment`, so older snapshots without it keep loading unchanged.
 */
import type { Environment, KeyValue } from "../types.ts";
import { uid } from "./id.ts";

export type DriftStatus = "changed" | "only-initial" | "only-current";

export interface DriftRow {
  key: string;
  status: DriftStatus;
  initialValue: string | null;
  currentValue: string | null;
  /** True when either side is marked private — never reveal the value. */
  secret: boolean;
}

type Indexed = { key: string; value: string; enabled: boolean; secret: boolean };

function index(rows: readonly KeyValue[] | undefined): Map<string, Indexed> {
  const out = new Map<string, Indexed>();
  for (const row of rows ?? []) {
    const key = row.key.trim();
    if (!key) continue;
    out.set(key, {
      key,
      value: row.value,
      enabled: row.enabled !== false,
      secret: row.secret === true,
    });
  }
  return out;
}

/** Compute value drift between the committed baseline and the working copy. */
export function diffEnvDrift(environment: Environment): DriftRow[] {
  // An absent baseline means the dual-track feature was never enabled for this
  // environment — do not report every current row as drift.
  if (environment.initialVariables === undefined) return [];
  const initial = index(environment.initialVariables);
  const current = index(environment.variables);
  const rows: DriftRow[] = [];

  for (const [key, before] of initial) {
    const after = current.get(key);
    if (!after) {
      rows.push({ key, status: "only-initial", initialValue: before.value, currentValue: null, secret: before.secret });
      continue;
    }
    const changed =
      before.value !== after.value ||
      before.enabled !== after.enabled ||
      before.secret !== after.secret;
    if (changed) {
      rows.push({ key, status: "changed", initialValue: before.value, currentValue: after.value, secret: before.secret || after.secret });
    }
  }
  for (const [key, after] of current) {
    if (!initial.has(key)) {
      rows.push({ key, status: "only-current", initialValue: null, currentValue: after.value, secret: after.secret });
    }
  }
  return rows;
}

/** Snapshot the current variables as the new initial baseline. */
export function commitEnvInitial(environment: Environment): KeyValue[] {
  return (environment.variables ?? []).map((row) => ({ ...row, id: uid() }));
}

/** Restore the working variables from the committed baseline. */
export function restoreEnvInitial(environment: Environment): KeyValue[] {
  return (environment.initialVariables ?? []).map((row) => ({ ...row, id: uid() }));
}
