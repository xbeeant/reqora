import type {
  DragEvent as ReactDragEvent,
  MouseEvent as ReactMouseEvent,
} from "react";
import {
  ChevronDown,
  ChevronRight,
  Copy,
  FolderOpen,
  FolderPlus,
  Play,
  RefreshCw,
  Trash2,
} from "lucide-react";
import { isCaseStale } from "../../lib/cases.ts";
import { useT } from "../../i18n";
import type { WorkspaceState } from "../../store/workspace";
import type { ApiCase, RequestDraft } from "../../types";
import { InlineRenameInput } from "../ui";
import {
  caseResultClass,
  countFolder,
  dropKey,
  methodClass,
  type DragItem,
  type FolderNode,
  type InsertHint,
  type TreeMenuTarget,
} from "./treeUtils";

type Store = WorkspaceState;
type Translate = ReturnType<typeof useT>;

export interface TreeSharedProps {
  t: Translate;
  collapsed: Record<string, boolean>;
  setCollapsed: (updater: (current: Record<string, boolean>) => Record<string, boolean>) => void;
  editingId: string | null;
  editName: string;
  dragging: DragItem | null;
  insertHint: InsertHint | null;
  dropTarget: string | null;
  creatingFolder: { collectionId: string; parent: string } | null;
  canDropIntoFolder: (path: string) => boolean;
  setDragging: (item: DragItem | null) => void;
  setInsertHint: (hint: InsertHint | null) => void;
  setDropTarget: (target: string | null) => void;
  clearDrag: () => void;
  openTreeMenu: (event: ReactMouseEvent, menu: TreeMenuTarget) => void;
  performDrop: (
    event: ReactDragEvent<HTMLElement>,
    collectionId: string,
    folder: string,
    anchor?: { beforeId?: string; afterId?: string },
  ) => void;
  openRequest: (collectionId: string, request: RequestDraft) => void;
  commitEditing: (name?: string) => void;
  setEditingId: (id: string | null) => void;
  renameOnDoublePress: (event: ReactMouseEvent, key: string, name: string) => void;
  startEditing: (key: string, name: string) => void;
  startCreatingFolder: (collectionId: string, parent: string) => void;
  cancelCreatingFolder: () => void;
  duplicateRequest: (collectionId: string, requestId: string) => void;
  deleteRequest: (collectionId: string, requestId: string) => void;
  getCaseCount: (requestId: string) => number;
  activeRequestId: string | null;
  activeCaseId: string | null;
  requestById: Map<string, { request: RequestDraft; collectionId: string }>;
  runningCaseIds: string[];
  openTab: Store["openTab"];
  syncCase: Store["syncCase"];
  runCase: Store["runCase"];
  deleteCase: Store["deleteCase"];
}

export function NewFolderRow({
  depth,
  t,
  editName,
  commitEditing,
  cancelCreatingFolder,
}: {
  depth: number;
  t: Translate;
  editName: string;
  commitEditing: (name?: string) => void;
  cancelCreatingFolder: () => void;
}) {
  return (
    <div className="wb-tree-folder" style={{ paddingLeft: 8 + depth * 14 }}>
      <FolderOpen className="h-3 w-3" />
      <InlineRenameInput
        value={editName}
        onCommit={commitEditing}
        onCancel={cancelCreatingFolder}
        className="flex-1"
        ariaLabel={t("shell.newFolderName")}
      />
    </div>
  );
}

export function RequestRow({
  collectionId,
  request,
  indented,
  ...p
}: TreeSharedProps & {
  collectionId: string;
  request: RequestDraft;
  indented: boolean;
}) {
  const count = p.getCaseCount(request.id);
  const folder = request.folder?.trim() ?? "";
  const isEditing = p.editingId === `req:${request.id}`;
  const hint =
    p.dragging?.kind === "request" && p.insertHint?.requestId === request.id
      ? p.insertHint.position
      : null;
  const isDragging = p.dragging?.kind === "request" && p.dragging.requestId === request.id;
  // A folder dropped on a row moves into that row's folder (no precise
  // insertion point), so highlight the whole row instead of showing a line.
  const rowDropKey = `row:${collectionId}:${request.id}`;
  const isFolderDrop = p.dropTarget === rowDropKey;
  return (
    <div
      className={`wb-tree-row group ${p.activeRequestId === request.id ? "active" : ""} ${
        isDragging ? "opacity-40" : ""
      } ${isFolderDrop ? "wb-drop-target" : ""} ${
        hint === "before" ? "wb-drop-before" : hint === "after" ? "wb-drop-after" : ""
      }`}
      style={{ paddingLeft: indented ? 34 : 22 }}
      title={p.t("shell.reqRowHint", { method: request.method, url: request.url })}
      draggable={!isEditing}
      onDragStart={(event) => {
        event.dataTransfer.effectAllowed = "move";
        // Some webviews cancel a drag that never writes data; the payload is
        // irrelevant because `dragging` state drives the drop logic.
        event.dataTransfer.setData("text/plain", request.id);
        p.setDragging({ kind: "request", collectionId, requestId: request.id });
      }}
      onDragEnd={p.clearDrag}
      onContextMenu={(event) =>
        p.openTreeMenu(event, {
          kind: "request",
          collectionId,
          requestId: request.id,
          folder,
        })
      }
      onDragOver={(event) => {
        if (!p.dragging) return;
        event.preventDefault();
        event.stopPropagation();
        event.dataTransfer.dropEffect = "move";
        if (p.dragging.kind === "folder") {
          p.setInsertHint(null);
          p.setDropTarget(p.canDropIntoFolder(folder) ? rowDropKey : null);
          return;
        }
        const rect = event.currentTarget.getBoundingClientRect();
        p.setInsertHint({
          requestId: request.id,
          position: event.clientY < rect.top + rect.height / 2 ? "before" : "after",
        });
        p.setDropTarget(null);
      }}
      onDragLeave={(event) => {
        if (event.currentTarget === event.target && p.insertHint?.requestId === request.id) {
          p.setInsertHint(null);
        }
      }}
      onDrop={(event) => {
        // Recompute from the event so the exact drop point is used even if
        // the hint state has not been flushed yet.
        const rect = event.currentTarget.getBoundingClientRect();
        const position = event.clientY < rect.top + rect.height / 2 ? "before" : "after";
        p.performDrop(
          event,
          collectionId,
          folder,
          position === "before" ? { beforeId: request.id } : { afterId: request.id },
        );
      }}
      onClick={() => p.openRequest(collectionId, request)}
    >
      <span className={`wb-method !w-[42px] ${methodClass(request.method)}`}>
        {request.method}
      </span>
      {isEditing ? (
        <InlineRenameInput
          value={p.editName}
          onCommit={p.commitEditing}
          onCancel={() => p.setEditingId(null)}
          className="flex-1"
          ariaLabel={p.t("shell.renameApi")}
        />
      ) : (
        <span
          className="min-w-0 flex-1 truncate"
          onMouseDown={(event) => p.renameOnDoublePress(event, `req:${request.id}`, request.name)}
          onDoubleClick={(event) => {
            event.stopPropagation();
            p.startEditing(`req:${request.id}`, request.name);
          }}
        >
          {request.name}
        </span>
      )}
      {count > 0 && (
        <span className="wb-mini-badge" title={p.t("shell.caseCount", { count })}>{count}</span>
      )}
      <button
        type="button"
        className="wb-icon-btn !h-5 !w-5 opacity-0 group-hover:opacity-100"
        title={p.t("shell.duplicateApi")}
        aria-label={p.t("shell.duplicateApi")}
        onClick={(event) => {
          event.stopPropagation();
          p.duplicateRequest(collectionId, request.id);
        }}
      >
        <Copy className="h-3 w-3" />
      </button>
      <button
        type="button"
        className="wb-icon-btn !h-5 !w-5 opacity-0 group-hover:opacity-100"
        title={p.t("shell.deleteRequest")}
        aria-label={p.t("shell.deleteRequest")}
        onClick={(event) => {
          event.stopPropagation();
          p.deleteRequest(collectionId, request.id);
        }}
      >
        <Trash2 className="h-3 w-3" />
      </button>
    </div>
  );
}

/** Recursive nested folder tree (Apifox 风格多级目录) with drop targets. */
export function FolderNodeRow({
  collectionId,
  node,
  depth,
  ...p
}: TreeSharedProps & {
  collectionId: string;
  node: FolderNode;
  depth: number;
}) {
  const collapsedFlag = p.collapsed[node.path] ?? false;
  const key = dropKey(collectionId, node.path);
  const isDropTarget = p.dropTarget === key && p.canDropIntoFolder(node.path);
  const total = countFolder(node);
  const isEditing = p.editingId === `folder:${collectionId}|${node.path}`;
  const isDragging =
    p.dragging?.kind === "folder" &&
    p.dragging.collectionId === collectionId &&
    p.dragging.path === node.path;
  return (
    <div>
      <div
        className={`wb-tree-folder group cursor-pointer ${isDropTarget ? "wb-drop-target" : ""} ${
          isDragging ? "opacity-40" : ""
        }`}
        style={{ paddingLeft: 8 + depth * 14 }}
        draggable={!isEditing}
        title={p.t("shell.folderRowHint")}
        onClick={() => {
          // Do not collapse while the name is being edited on this row.
          if (isEditing) return;
          p.setCollapsed((current) => ({ ...current, [node.path]: !current[node.path] }));
        }}
        onDragStart={(event) => {
          event.stopPropagation();
          event.dataTransfer.effectAllowed = "move";
          event.dataTransfer.setData("text/plain", node.path);
          p.setDragging({ kind: "folder", collectionId, path: node.path });
        }}
        onDragEnd={p.clearDrag}
        onContextMenu={(event) =>
          p.openTreeMenu(event, { kind: "folder", collectionId, path: node.path })
        }
        onDragOver={(event) => {
          if (!p.dragging) return;
          // Always claim the event: dropping a folder on itself must not
          // bubble to the collection root and look like "promote to root".
          event.stopPropagation();
          if (!p.canDropIntoFolder(node.path)) return;
          event.preventDefault();
          event.dataTransfer.dropEffect = "move";
          p.setDropTarget(key);
          p.setInsertHint(null);
        }}
        onDragLeave={(event) => {
          if (event.currentTarget === event.target && p.dropTarget === key) p.setDropTarget(null);
        }}
        onDrop={(event) => p.performDrop(event, collectionId, node.path)}
      >
        {collapsedFlag ? <ChevronRight className="h-3 w-3" /> : <ChevronDown className="h-3 w-3" />}
        <FolderOpen className="h-3 w-3" />
        {isEditing ? (
          <InlineRenameInput
            value={p.editName}
            onCommit={p.commitEditing}
            onCancel={() => p.setEditingId(null)}
            className="flex-1"
            ariaLabel={p.t("shell.renameFolder")}
          />
        ) : (
          <span
            className="flex-1 truncate"
            onMouseDown={(event) =>
              p.renameOnDoublePress(event, `folder:${collectionId}|${node.path}`, node.name)
            }
            onDoubleClick={(event) => {
              event.stopPropagation();
              p.startEditing(`folder:${collectionId}|${node.path}`, node.name);
            }}
          >
            {node.name}
          </span>
        )}
        <button
          type="button"
          className="wb-icon-btn !h-4 !w-4 opacity-0 group-hover:opacity-100"
          title={p.t("shell.newSubfolder")}
          aria-label={p.t("shell.newSubfolder")}
          onClick={(event) => {
            event.stopPropagation();
            p.startCreatingFolder(collectionId, node.path);
          }}
        >
          <FolderPlus className="h-3 w-3" />
        </button>
        <span className="wb-mini-badge">{total}</span>
      </div>
      {!collapsedFlag && (
        <>
          {p.creatingFolder?.collectionId === collectionId &&
            p.creatingFolder.parent === node.path &&
            <NewFolderRow
              depth={depth + 1}
              t={p.t}
              editName={p.editName}
              commitEditing={p.commitEditing}
              cancelCreatingFolder={p.cancelCreatingFolder}
            />}
          {node.folders.map((child) => (
            <FolderNodeRow key={child.path} {...p} collectionId={collectionId} node={child} depth={depth + 1} />
          ))}
          {node.requests.map((request) => (
            <RequestRow key={request.id} {...p} collectionId={collectionId} request={request} indented />
          ))}
        </>
      )}
    </div>
  );
}

export function CaseRow({
  caseItem,
  ...p
}: TreeSharedProps & { caseItem: ApiCase }) {
  const stale = isCaseStale(caseItem, p.requestById.get(caseItem.requestId)?.request);
  const running = p.runningCaseIds.includes(caseItem.id);
  const run = caseItem.lastRun;
  return (
    <div
      className={`wb-tree-row group ${p.activeCaseId === caseItem.id ? "active" : ""}`}
      style={{ paddingLeft: 34 }}
      title={caseItem.description || caseItem.name}
      onClick={() => p.openTab({ kind: "case", id: caseItem.id })}
    >
      <span className="wb-mini-badge !text-[9px]">{caseItem.group}</span>
      <span className="min-w-0 flex-1 truncate">{caseItem.name}</span>
      {stale && (
        <button
          type="button"
          className="wb-icon-btn !h-5 !w-5"
          title={p.t("shell.caseStaleHint")}
          aria-label={p.t("shell.syncFromApi")}
          onClick={(event) => {
            event.stopPropagation();
            p.syncCase(caseItem.id);
          }}
        >
          <RefreshCw className="h-3 w-3 text-amber-500" />
        </button>
      )}
      <button
        type="button"
        className={`wb-icon-btn !h-5 !w-5 opacity-0 group-hover:opacity-100 ${running ? "!opacity-100" : ""}`}
        title={p.t("shell.runCase")}
        aria-label={p.t("shell.runCase")}
        onClick={(event) => {
          event.stopPropagation();
          void p.runCase(caseItem.id);
        }}
      >
        <Play className={`h-3 w-3 ${running ? "animate-pulse text-brand-500" : ""}`} />
      </button>
      <button
        type="button"
        className="wb-icon-btn !h-5 !w-5 opacity-0 group-hover:opacity-100"
        title={p.t("shell.deleteCase")}
        aria-label={p.t("shell.deleteCase")}
        onClick={(event) => {
          event.stopPropagation();
          p.deleteCase(caseItem.id);
        }}
      >
        <Trash2 className="h-3 w-3" />
      </button>
      {run && (
        <span className={caseResultClass(run.ok, run.failed > 0)} title={p.t("shell.caseStatus", { status: run.status ?? "ERR", timeMs: run.timeMs })}>
          {run.ok ? p.t("shell.pass") : run.failed > 0 ? p.t("shell.failedCount", { count: run.failed }) : run.status ?? "ERR"}
        </span>
      )}
    </div>
  );
}
