/**
 * Zustand slice for the unified execution history.
 *
 * The data itself lives in Rust's separate encrypted SQLite file — this slice
 * only holds the decrypted list/detail currently visible in the WebView. It
 * never touches `snapshot`, so cloud sync, git mirror and export paths cannot
 * see it.
 */
import { api } from "../../../lib/api.ts";
import { normalizeRequest } from "../../../lib/defaults.ts";
import { t } from "../../../i18n/index.ts";
import {
  HISTORY_MAX_ROWS,
  HISTORY_PAGE_SIZE,
  matchesHistorySearch,
  mergeHistoryPage,
} from "../../../lib/historyPaging.ts";
import { clone, emptySseState, messageOf, sameTab } from "../helpers.ts";
import type { StoreContext } from "../context.ts";
import type { HistorySlice, WorkspaceState } from "../types.ts";
import type { HistoryContext } from "../../../lib/historyRecord.ts";
import type {
  HistoryCursor,
  HistoryListQuery,
  HistoryRunKind,
  HistoryRunRecord,
  HistoryRunSummary,
  OpenTab,
  RequestDraft,
} from "../../../types.ts";

/**
 * Scenario runs keep their request snapshots inside the steps; everything else
 * stores one at the root. Normalising also repairs records written before new
 * request fields existed, so the editor always receives a complete draft.
 */
export function requestOfRun(record: HistoryRunRecord): RequestDraft | null {
  const raw = record.request ?? record.steps?.find((step) => step.request)?.request ?? null;
  return raw ? normalizeRequest(raw) : null;
}

/**
 * A frozen tab displays resolved values. Re-sending must use the original
 * template: otherwise a `{{...}}` left inside a substituted value would be
 * resolved a second time, and dynamic tokens would be regenerated from an
 * already-concrete request. Older records have no template and fall back to
 * `request` (which was the template before this change).
 */
export function templateOfRun(record: HistoryRunRecord): RequestDraft | null {
  const raw =
    record.requestTemplate ??
    record.steps?.find((step) => step.requestTemplate)?.requestTemplate ??
    record.request ??
    record.steps?.find((step) => step.request)?.request ??
    null;
  return raw ? normalizeRequest(raw) : null;
}

/** The active local project is stored on every run so the list can be scoped. */
export function historyContextOf(
  state: Pick<WorkspaceState, "projectsState">,
): HistoryContext {
  const activeId = state.projectsState?.activeProjectId ?? "default";
  const name =
    state.projectsState?.projects.find((item) => item.id === activeId)?.name ?? "默认项目";
  return { projectId: activeId, projectName: name };
}

export const createHistorySlice = (ctx: StoreContext): HistorySlice => {
  const { set, get, runtime } = ctx;
  const isOriginContext = (projectId: string, epoch: number | undefined) =>
    historyContextOf(get()).projectId === projectId &&
    runtime?.workspaceEpoch === epoch;
  /**
   * Every reload (new project / kind / search term) invalidates in-flight
   * page requests. Without this, a slow older page could land after the list
   * was reset and mix records from another project into it.
   */
  let epoch = 0;
  let openTabEpoch = 0;
  let detailEpoch = 0;

  /**
   * History always follows the project selected in the top bar. There is no
   * "all projects" toggle in the UI, so the scope is fixed here rather than
   * read from mutable view state.
   */
  const queryOf = (cursor: HistoryCursor | null): HistoryListQuery => {
    const state = get();
    return {
      scope: "project",
      projectId: historyContextOf(state).projectId,
      kind: state.historyKind,
      search: state.historySearch || null,
      limit: HISTORY_PAGE_SIZE,
      cursor,
    };
  };

  const refreshStats = async (
    originProject?: string,
    originEpoch?: number,
  ) => {
    try {
      const stats = await api.historyStats();
      if (
        originProject !== undefined &&
        !isOriginContext(originProject, originEpoch)
      ) {
        return;
      }
      set({ historyStats: stats });
    } catch {
      // Statistics are cosmetic; a failure must not break the list.
    }
  };

  const loadHistory: HistorySlice["loadHistory"] = async () => {
    const mine = ++epoch;
    const originProject = historyContextOf(get()).projectId;
    const originEpoch = runtime?.workspaceEpoch;
    set({ historyLoading: true, historyLoadingMore: false, historyError: null });
    try {
      const [page, stats] = await Promise.all([
        api.historyList(queryOf(null)),
        api.historyStats(),
      ]);
      if (epoch !== mine || !isOriginContext(originProject, originEpoch)) return;
      // Switching the top-bar project reloads the list. A detail pane still
      // showing a run from the previous project must not linger behind it.
      const selectedId = get().historySelectedId;
      const keepSelection =
        selectedId && page.items.some((run) => run.id === selectedId);
      set({
        historyRuns: page.items,
        historyCursor: page.nextCursor,
        historyHasMore: page.nextCursor !== null,
        historyStats: stats,
        historyLoaded: true,
        historyLoading: false,
        ...(selectedId && !keepSelection
          ? { historySelectedId: null, historyDetail: null }
          : {}),
      });
    } catch (error) {
      if (epoch !== mine || !isOriginContext(originProject, originEpoch)) return;
      set({
        historyLoading: false,
        historyLoadingMore: false,
        historyCursor: null,
        historyHasMore: false,
        historyError: messageOf(error),
      });
    }
  };

  const loadMoreHistory: HistorySlice["loadMoreHistory"] = async () => {
    const state = get();
    if (
      !state.historyLoaded ||
      !state.historyHasMore ||
      state.historyLoading ||
      state.historyLoadingMore ||
      !state.historyCursor
    ) {
      return;
    }
    const mine = epoch;
    const originProject = historyContextOf(state).projectId;
    const originEpoch = runtime?.workspaceEpoch;
    set({ historyLoadingMore: true, historyError: null });
    try {
      let cursor: HistoryCursor | null = state.historyCursor;
      let staged: HistoryRunSummary[] = [];
      // A search page can legitimately contain zero matches (Rust skips rows
      // whose encrypted summary does not match). Walk a few empty windows in
      // one gesture so the footer keeps advancing without another scroll.
      for (let attempt = 0; attempt < 8 && cursor; attempt++) {
        const page = await api.historyList({
          scope: "project",
          projectId: originProject,
          kind: state.historyKind,
          search: state.historySearch || null,
          limit: HISTORY_PAGE_SIZE,
          cursor,
        });
        if (epoch !== mine || !isOriginContext(originProject, originEpoch)) return;
        const merged = mergeHistoryPage(staged, page);
        staged = merged.items;
        cursor = merged.cursor;
        if (staged.length > 0 || !cursor) break;
      }
      set((current) => {
        const merged = mergeHistoryPage(current.historyRuns, {
          items: staged,
          nextCursor: cursor,
        });
        return {
          historyRuns: merged.items,
          historyCursor: merged.cursor,
          historyHasMore: merged.hasMore,
          historyLoadingMore: false,
        };
      });
    } catch (error) {
      if (epoch !== mine || !isOriginContext(originProject, originEpoch)) return;
      set({ historyLoadingMore: false, historyError: messageOf(error) });
    }
  };

  return {
    historyRuns: [],
    historyDetail: null,
    historySelectedId: null,
    historyLoading: false,
    historyError: null,
    historyStats: null,
    historyKind: "all",
    historyLoaded: false,
    historySearch: "",
    historyCursor: null,
    historyHasMore: false,
    historyLoadingMore: false,
    historyTabRecords: {},

    /**
     * History rows open as frozen interface tabs: the recorded request fills
     * the editor (read-only) and the recorded response fills the viewer, but
     * Send / Load test still operate on that draft. The record is cached in
     * memory so switching tabs never needs another decrypt round-trip.
     */
    openHistoryRunTab: async (id) => {
      const state = get();
      const mine = ++openTabEpoch;
      const originProject = historyContextOf(state).projectId;
      const originEpoch = runtime?.workspaceEpoch;
      let record = state.historyTabRecords[id] ?? null;
      if (!record) {
        set({ historyLoading: true, historyError: null });
        try {
          record = await api.historyGet(id);
        } catch (error) {
          if (mine !== openTabEpoch) return;
          if (!isOriginContext(originProject, originEpoch)) return;
          set({ historyLoading: false, historyError: messageOf(error) });
          return;
        }
        if (mine !== openTabEpoch) return;
        if (!isOriginContext(originProject, originEpoch)) return;
      }
      const request = record ? requestOfRun(record) : null;
      if (!record || !request) {
        if (!isOriginContext(originProject, originEpoch)) return;
        set({ historyLoading: false, historyError: t("request.history.noRequest") });
        return;
      }
      const tab: OpenTab = { kind: "history", id };
      const current = get();
      const tabs = current.tabs.some((item) => sameTab(item, tab))
        ? current.tabs
        : [...current.tabs, tab];
      set({
        historyTabRecords: { ...current.historyTabRecords, [id]: record },
        historyLoading: false,
        historyError: null,
        tabs,
        activeTab: tab,
        draft: clone(request),
        response: record.response ? clone(record.response) : null,
        scriptOutcome: record.outcome ? clone(record.outcome) : null,
        sse: emptySseState(),
        sendError: null,
        detailTab: "debug",
      });
    },

    loadHistory,
    loadMoreHistory,
    refreshHistory: async () => {
      await get().loadHistory();
    },

    selectHistoryRun: async (id) => {
      const mine = ++detailEpoch;
      if (!id) {
        set({
          historySelectedId: null,
          historyDetail: null,
          historyLoading: false,
          historyError: null,
        });
        return;
      }
      // Clear the previous detail immediately: a benchmark tab must not briefly
      // render the last run's response while the next record is being decrypted.
      const originProject = historyContextOf(get()).projectId;
      const originEpoch = runtime?.workspaceEpoch;
      set({ historySelectedId: id, historyDetail: null, historyLoading: true, historyError: null });
      try {
        const detail = await api.historyGet(id);
        // Ignore a slower response for a row the user has since deselected.
        if (mine !== detailEpoch || get().historySelectedId !== id) return;
        if (!isOriginContext(originProject, originEpoch)) {
          set({ historySelectedId: null, historyDetail: null, historyLoading: false });
          return;
        }
        set({ historyDetail: detail, historyLoading: false });
      } catch (error) {
        if (mine !== detailEpoch) return;
        if (!isOriginContext(originProject, originEpoch)) {
          set({ historyLoading: false });
          return;
        }
        set({ historyLoading: false, historyError: messageOf(error) });
      }
    },

    /**
     * Fire-and-forget: a failed write must never fail or delay the request /
     * case / scenario run that produced the record.
     */
    appendHistory: (record: HistoryRunRecord) => {
      const originProject = record.projectId;
      const originEpoch = runtime?.workspaceEpoch;
      void api
        .historyAppend(record)
        .then((summary) => {
          if (!isOriginContext(originProject, originEpoch)) return;
          const state = get();
          const context = historyContextOf(state);
          const visible =
            summary.projectId === context.projectId &&
            (state.historyKind === "all" || summary.kind === state.historyKind) &&
            matchesHistorySearch(summary, state.historySearch);
          if (visible) {
            set({
              historyRuns: [
                summary,
                ...state.historyRuns.filter((entry) => entry.id !== summary.id),
              ].slice(0, HISTORY_MAX_ROWS),
              historyLoaded: true,
            });
          }
          void refreshStats(originProject, originEpoch);
        })
        .catch((error: unknown) => {
          if (isOriginContext(originProject, originEpoch)) {
            set({ historyError: messageOf(error) });
          }
        });
    },

    deleteHistoryRun: async (id) => {
      const originProject = historyContextOf(get()).projectId;
      const originEpoch = runtime?.workspaceEpoch;
      try {
        await api.historyDelete(id);
        if (!isOriginContext(originProject, originEpoch)) return;
        set((state) => ({
          historyRuns: state.historyRuns.filter((entry) => entry.id !== id),
          historySelectedId: state.historySelectedId === id ? null : state.historySelectedId,
          historyDetail: state.historySelectedId === id ? null : state.historyDetail,
          historyError: null,
        }));
        void refreshStats(originProject, originEpoch);
      } catch (error) {
        if (!isOriginContext(originProject, originEpoch)) return;
        set({ historyError: messageOf(error) });
      }
    },

    clearHistoryRuns: async (scope) => {
      const context = historyContextOf(get());
      const originProject = context.projectId;
      const originEpoch = runtime?.workspaceEpoch;
      try {
        await api.historyClear(scope, context.projectId);
        // Clear targeted the project that was active when the user asked;
        // a switch while it ran must not wipe the new project's loaded list.
        if (!isOriginContext(originProject, originEpoch)) return;
        set({
          historyRuns: [],
          historyDetail: null,
          historySelectedId: null,
          historyCursor: null,
          historyHasMore: false,
          historyLoadingMore: false,
          historyError: null,
        });
        void refreshStats(originProject, originEpoch);
      } catch (error) {
        if (!isOriginContext(originProject, originEpoch)) return;
        set({ historyError: messageOf(error) });
      }
    },

    setHistoryKind: (kind: HistoryRunKind | "all") => {
      if (get().historyKind === kind) return;
      set({ historyKind: kind });
      void get().loadHistory();
    },

    setHistorySearch: (needle: string) => {
      const next = needle.trim();
      if (get().historySearch === next) return;
      set({ historySearch: next });
      void get().loadHistory();
    },
  };
};
