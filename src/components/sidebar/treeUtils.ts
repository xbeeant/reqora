import type { HistoryRunKind, HttpMethod, RequestDraft } from "../../types";

export const methodClass = (method: HttpMethod) => `wb-method-${method.toLowerCase()}`;

export const historyKindLabel = (kind: HistoryRunKind, t: (key: string) => string) =>
  kind === "api"
    ? t("shell.history.kindApi")
    : kind === "case"
      ? t("shell.history.kindCase")
      : kind === "benchmark"
        ? t("shell.history.kindBenchmark")
        : t("shell.history.kindScenario");

export interface FolderNode {
  name: string;
  path: string;
  folders: FolderNode[];
  requests: RequestDraft[];
}

export interface GroupedCollection {
  id: string;
  name: string;
  loose: RequestDraft[];
  folders: FolderNode[];
}

export type DragItem =
  | { kind: "request"; collectionId: string; requestId: string }
  | { kind: "folder"; collectionId: string; path: string };

export interface InsertHint {
  requestId: string;
  position: "before" | "after";
}

/**
 * Right-click menu for folder moves. Dragging is the primary gesture, but a
 * menu keeps moving possible when drag is unavailable (e.g. touch input) and
 * makes the destination folders discoverable.
 */
export type TreeMenuTarget =
  | {
      kind: "request";
      collectionId: string;
      requestId: string;
      folder: string;
    }
  | {
      kind: "folder";
      collectionId: string;
      path: string;
    };

export type TreeMenu = TreeMenuTarget & { x: number; y: number };

/** Unique drop-zone key so folders with the same path in two collections don't clash. */
export const dropKey = (collectionId: string, folder: string) => `${collectionId}::${folder}`;

// ------------------------------------------------- persisted fold state ----

const TREE_COLLAPSE_KEY = "reqora.treeCollapse.v1";

/** Local UI preference, scoped by project id; never part of workspace sync. */
export interface TreeCollapseState {
  /** Collection id or `dropKey(collectionId, folderPath)` -> collapsed. */
  api: Record<string, boolean>;
  /** Collapsed document-view collection ids. */
  docCollections: string[];
  /** Collapsed document-view folder paths. */
  docFolders: string[];
}

export const emptyTreeCollapse = (): TreeCollapseState => ({
  api: {},
  docCollections: [],
  docFolders: [],
});

function stringList(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  return [
    ...new Set(value.filter((item): item is string => typeof item === "string" && item.length > 0)),
  ];
}

export function normalizeTreeCollapse(value: unknown): TreeCollapseState {
  if (!value || typeof value !== "object" || Array.isArray(value)) return emptyTreeCollapse();
  const raw = value as Partial<TreeCollapseState>;
  const api: Record<string, boolean> = {};
  if (raw.api && typeof raw.api === "object" && !Array.isArray(raw.api)) {
    for (const [key, flag] of Object.entries(raw.api)) {
      if (typeof flag === "boolean") api[key] = flag;
    }
  }
  return {
    api,
    docCollections: stringList(raw.docCollections),
    docFolders: stringList(raw.docFolders),
  };
}

/** Toggle one path in a persisted string list without mutating the source. */
export function toggleCollapseList(items: readonly string[], key: string): string[] {
  return items.includes(key) ? items.filter((item) => item !== key) : [...items, key];
}

function treeStorage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

function readAllTreeCollapse(): Record<string, TreeCollapseState> {
  const store = treeStorage();
  if (!store) return {};
  try {
    const parsed: unknown = JSON.parse(store.getItem(TREE_COLLAPSE_KEY) ?? "{}");
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const out: Record<string, TreeCollapseState> = {};
    for (const [projectId, state] of Object.entries(parsed)) {
      out[projectId] = normalizeTreeCollapse(state);
    }
    return out;
  } catch {
    return {};
  }
}

/** Pure merge used by persistence and tests; other projects keep their state. */
export function mergeTreeCollapseState(
  all: unknown,
  projectId: string,
  state: TreeCollapseState,
): Record<string, TreeCollapseState> {
  const out: Record<string, TreeCollapseState> = {};
  if (all && typeof all === "object" && !Array.isArray(all)) {
    for (const [id, value] of Object.entries(all)) out[id] = normalizeTreeCollapse(value);
  }
  out[projectId] = normalizeTreeCollapse(state);
  return out;
}

export function readTreeCollapse(projectId: string | undefined): TreeCollapseState {
  if (!projectId) return emptyTreeCollapse();
  return readAllTreeCollapse()[projectId] ?? emptyTreeCollapse();
}

export function writeTreeCollapse(projectId: string | undefined, state: TreeCollapseState): void {
  if (!projectId) return;
  const store = treeStorage();
  if (!store) return;
  try {
    store.setItem(
      TREE_COLLAPSE_KEY,
      JSON.stringify(mergeTreeCollapseState(readAllTreeCollapse(), projectId, state)),
    );
  } catch {
    // Best-effort UI preference: quota / privacy mode must not break the tree.
  }
}

/** Builds a nested folder tree from "a/b/c" folder paths on requests. */
export function buildFolderTree(paths: Map<string, RequestDraft[]>): FolderNode[] {
  const root: FolderNode[] = [];
  const nodeByPath = new Map<string, FolderNode>();
  for (const [path, items] of [...paths.entries()].sort(([a], [b]) => a.localeCompare(b))) {
    const segments = path.split("/").map((segment) => segment.trim()).filter(Boolean);
    if (segments.length === 0) continue;
    let prefix = "";
    let list = root;
    for (const segment of segments) {
      prefix = prefix ? `${prefix}/${segment}` : segment;
      let node = nodeByPath.get(prefix);
      if (!node) {
        node = { name: segment, path: prefix, folders: [], requests: [] };
        nodeByPath.set(prefix, node);
        list.push(node);
      }
      list = node.folders;
    }
    // The deepest node for this exact path receives the requests.
    const target = nodeByPath.get(path);
    if (target) target.requests.push(...items);
  }
  return root;
}

export function countFolder(node: FolderNode): number {
  return (
    node.requests.length +
    node.folders.reduce((sum, child) => sum + countFolder(child), 0)
  );
}

export const caseResultClass = (ok: boolean | undefined, failed: boolean) =>
  failed ? "wb-case-fail" : ok ? "wb-case-pass" : "wb-case-idle";
