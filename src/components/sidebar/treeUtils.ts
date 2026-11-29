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
