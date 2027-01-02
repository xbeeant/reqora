/**
 * Unified variable scopes for Reqora.
 *
 * Precedence (lowest → highest):
 *   global < folder (root → leaf) < collection < environment < data/iteration < local
 *
 * `data` is what the collection / scenario runner injects for a single run
 * (dataset row, extracted values, case overrides). `local` is the session /
 * request-local scope. Callers that already hold a merged environment map
 * (the CLI / MCP delivery pipeline) pass it as `data` and omit `environment`
 * so an inactive environment can never leak into an explicitly chosen one.
 */
import type {
  Collection,
  Environment,
  FolderConfig,
  KeyValue,
  RequestDraft,
  WorkspaceSnapshot,
} from "../types.ts";
import { caseOwnerRequestId } from "./auth.ts";
import { setOwn } from "./ownProperties.ts";

export type VariableScopeKind =
  | "global"
  | "folder"
  | "collection"
  | "environment"
  | "data"
  | "local";

/** Lowest → highest precedence. */
export const VARIABLE_SCOPE_PRECEDENCE: readonly VariableScopeKind[] = [
  "global",
  "folder",
  "collection",
  "environment",
  "data",
  "local",
];

export const VARIABLE_SCOPE_LABELS: Record<VariableScopeKind, string> = {
  global: "全局变量",
  folder: "文件夹变量",
  collection: "集合变量",
  environment: "环境变量",
  data: "数据 / 迭代变量",
  local: "本地 / 会话变量",
};

export interface ScopedVariableSource {
  key: string;
  value: string;
  scope: VariableScopeKind;
  secret?: boolean;
}

export interface ScopedVariableInput {
  snapshot: Pick<
    WorkspaceSnapshot,
    "globals" | "localVariables" | "collections" | "environments" | "activeEnvironmentId" | "cases"
  >;
  request?: Pick<RequestDraft, "id" | "folder"> | null;
  ownerRequestId?: string;
  /** Explicit environment; `undefined` uses the active one, `null` uses none. */
  environment?: Environment | null;
  /** Iteration / dataset / pre-merged runtime variables. */
  data?: Record<string, string>;
  /** Request-local overrides (script setVar, draft.variables). */
  local?: Record<string, string>;
}

export interface ScopedVariablesResult {
  variables: Record<string, string>;
  sources: ScopedVariableSource[];
  collection: Collection | null;
  folder: string;
  folderChain: string[];
}

export function normalizeFolderScopePath(path: string | undefined | null): string {
  return String(path ?? "")
    .split("/")
    .map((segment) => segment.trim())
    .filter(Boolean)
    .join("/");
}

/** Root → leaf folder paths for `"A/B/C"` → `["A", "A/B", "A/B/C"]`. */
export function folderPathChain(folder: string | undefined | null): string[] {
  const segments = normalizeFolderScopePath(folder).split("/").filter(Boolean);
  const chain: string[] = [];
  let current = "";
  for (const segment of segments) {
    current = current ? `${current}/${segment}` : segment;
    chain.push(current);
  }
  return chain;
}

export interface FolderConfigEntry {
  path: string;
  config: FolderConfig;
}

/** All folder configs that apply to `folder`, ordered root → leaf. */
export function folderConfigChain(
  collection: Collection | undefined | null,
  folder: string | undefined | null,
): FolderConfigEntry[] {
  const configs = collection?.folderConfigs;
  if (!configs) return [];
  const out: FolderConfigEntry[] = [];
  for (const path of folderPathChain(folder)) {
    const config = configs[path];
    if (config) out.push({ path, config });
  }
  return out;
}

/** Deepest folder config with any config present (for inheritance lookups). */
export function deepestFolderConfig(
  collection: Collection | undefined | null,
  folder: string | undefined | null,
): FolderConfig | undefined {
  const chain = folderConfigChain(collection, folder);
  return chain.length > 0 ? chain[chain.length - 1].config : undefined;
}

export interface RequestScopeLocation {
  collection: Collection | null;
  request: RequestDraft | null;
  folder: string;
}

/**
 * Find the owning collection/item/folder for a request. Case and scenario
 * copies carry a fresh request id, so `ownerRequestId` (or the case mapping)
 * maps the copy back to the original interface; its folder wins.
 */
export function locateRequestScope(
  snapshot: Pick<WorkspaceSnapshot, "collections" | "cases">,
  request: Pick<RequestDraft, "id" | "folder"> | null | undefined,
  ownerRequestId?: string,
): RequestScopeLocation {
  const collections = snapshot.collections ?? [];
  const ids = [
    request?.id,
    ownerRequestId,
    request ? caseOwnerRequestId(request, snapshot.cases) : undefined,
  ].filter((id): id is string => typeof id === "string" && id.length > 0);

  for (const id of ids) {
    for (const collection of collections) {
      const item = (collection.items ?? []).find((candidate) => candidate.id === id);
      if (item) {
        return {
          collection,
          request: item,
          folder: normalizeFolderScopePath(item.folder ?? request?.folder),
        };
      }
    }
  }

  const folder = normalizeFolderScopePath(request?.folder);
  if (folder) {
    // Inline scenario requests may not exist in the item list anymore; if
    // exactly one collection knows this folder, use it for collection scope.
    const owners = collections.filter(
      (collection) =>
        (collection.folders ?? []).includes(folder) ||
        (collection.items ?? []).some((item) =>
          normalizeFolderScopePath(item.folder) === folder ||
          normalizeFolderScopePath(item.folder).startsWith(`${folder}/`),
        ),
    );
    if (owners.length === 1) {
      return { collection: owners[0], request: null, folder };
    }
  }
  return { collection: null, request: null, folder };
}

function applyRows(
  target: Record<string, string>,
  origins: Map<string, ScopedVariableSource>,
  rows: KeyValue[] | undefined,
  scope: VariableScopeKind,
): void {
  for (const row of rows ?? []) {
    if (row.enabled === false) continue;
    const key = String(row.key ?? "").trim();
    if (!key) continue;
    const value = String(row.value ?? "");
    setOwn(target, key, value);
    origins.set(key, {
      key,
      value,
      scope,
      ...(row.secret === true ? { secret: true } : {}),
    });
  }
}

function applyRecord(
  target: Record<string, string>,
  origins: Map<string, ScopedVariableSource>,
  values: Record<string, string> | undefined,
  scope: VariableScopeKind,
): void {
  for (const [key, value] of Object.entries(values ?? {})) {
    const trimmed = key.trim();
    if (!trimmed) continue;
    setOwn(target, trimmed, String(value ?? ""));
    origins.set(trimmed, { key: trimmed, value: String(value ?? ""), scope });
  }
}

function activeEnvironment(snapshot: ScopedVariableInput["snapshot"]): Environment | null {
  const id = snapshot.activeEnvironmentId;
  if (!id) return null;
  return (snapshot.environments ?? []).find((environment) => environment.id === id) ?? null;
}

/**
 * Merge every scope for one request and report which scope supplied each key.
 * Accepts partial input so tests and UI previews do not need a full snapshot.
 */
export function resolveScopedVariables(input: ScopedVariableInput): ScopedVariablesResult {
  const { snapshot, request } = input;
  const location = locateRequestScope(snapshot, request, input.ownerRequestId);
  const folderChain = folderPathChain(location.folder);
  const variables: Record<string, string> = {};
  const origins = new Map<string, ScopedVariableSource>();

  // 1. global
  applyRows(variables, origins, snapshot.globals, "global");

  // 2. folder chain, root → leaf (deeper folder overrides parent)
  if (location.collection) {
    for (const entry of folderConfigChain(location.collection, location.folder)) {
      applyRows(variables, origins, entry.config.variables, "folder");
    }
  }

  // 3. collection
  applyRows(variables, origins, location.collection?.variables, "collection");

  // 4. environment (explicit null = no environment)
  const environment =
    input.environment === undefined ? activeEnvironment(snapshot) : input.environment;
  applyRows(variables, origins, environment?.variables, "environment");

  // 5. iteration / dataset / merged runtime variables
  applyRecord(variables, origins, input.data, "data");

  // 6. local / session
  applyRows(variables, origins, snapshot.localVariables, "local");
  applyRecord(variables, origins, input.local, "local");

  const rank = new Map(VARIABLE_SCOPE_PRECEDENCE.map((scope, index) => [scope, index]));
  const sources = [...origins.values()].sort((left, right) => {
    const byScope = (rank.get(right.scope) ?? 0) - (rank.get(left.scope) ?? 0);
    return byScope !== 0 ? byScope : left.key.localeCompare(right.key);
  });

  return {
    variables,
    sources,
    collection: location.collection,
    folder: location.folder,
    folderChain,
  };
}
