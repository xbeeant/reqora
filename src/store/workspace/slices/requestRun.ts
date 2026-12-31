import { ApiClientError } from "../../../lib/api.ts";
import { api } from "../../../lib/api.ts";
import { normalizeSnapshot, seedSnapshot } from "../../../lib/defaults.ts";
import { variablesFrom } from "../../../lib/template.ts";
import { resolveRequestDraft } from "../../../lib/resolveRequest.ts";
import { withCollectionScripts } from "../../../lib/collectionScripts.ts";
import { isActiveTabSending, messageOf } from "../helpers.ts";
import { clone } from "../helpers.ts";
import { withGlobalHeaders } from "../helpers.ts";
import { emptySseState } from "../helpers.ts";
import { executePipeline } from "../pipeline.ts";
import { buildSingleRunRecord } from "../../../lib/historyRecord.ts";
import { suggestDownloadFileName } from "../../../lib/downloadName.ts";
import { historyContextOf, templateOfRun } from "./history.ts";
import { t } from "../../../i18n/index.ts";
import type { RequestDraft, ResponseData } from "../../../types.ts";
import type { StoreContext } from "../context.ts";
import type { RequestRunSlice, SendRunOptions } from "../types.ts";

export const createRequestRunSlice = (ctx: StoreContext): RequestRunSlice => {
  const { set, get, runtime, recordHistory, clearPending } = ctx;
  // The native save dialog is not part of `isSending`, so guard re-entry here
  // instead of exposing another state flag to the whole store.
  let downloadPending = false;

  /** Copy the full spooled body into a user-chosen file (binary-safe). */
  const saveDownload = async (response: ResponseData, request: RequestDraft) => {
    const fileName = suggestDownloadFileName(response, request.name, request.url);
    try {
      if (!response.bodyRef) {
        throw new ApiClientError({
          code: "INVALID_INPUT",
          message: t("store.send.download.noBody"),
          requestId: "-",
          retryable: false,
        });
      }
      const saved = await api.saveResponseBody(response.bodyRef, fileName);
      set({ downloadResult: { fileName, path: saved.path, size: saved.size } });
      get().pushConsole({
        level: "info",
        source: "http",
        text: t("store.send.download.done", { path: saved.path }),
      });
    } catch (error) {
      if (error instanceof ApiClientError && error.code === "FILE_CANCELLED") {
        get().pushConsole({
          level: "warn",
          source: "http",
          text: t("store.send.download.cancelled"),
        });
        return;
      }
      const message = messageOf(error);
      set({ downloadError: message });
      get().pushConsole({
        level: "error",
        source: "http",
        text: t("store.send.download.failed", { message }),
      });
    }
  };

  /** Save the response already on screen — never re-sends the request. */
  const saveCurrentResponseBody = async (): Promise<void> => {
    const state = get();
    if (downloadPending) return;
    const response = state.response;
    if (!response || response.bodyKind === "empty") {
      set({ downloadResult: null, downloadError: t("store.send.saveCurrent.noResponse") });
      return;
    }
    const draft = state.draft;
    const fileName = suggestDownloadFileName(response, draft.name, draft.url);
    set({ downloadResult: null, downloadError: null });
    downloadPending = true;
    try {
      if (response.bodyRef) {
        const saved = await api.saveResponseBody(response.bodyRef, fileName);
        set({ downloadResult: { fileName, path: saved.path, size: saved.size } });
      } else if (typeof document !== "undefined") {
        // Small inlined responses have no spool id; a Blob URL keeps the
        // binary-safe path without asking Rust to re-materialise anything.
        const bytes = new TextEncoder().encode(response.body);
        const url = URL.createObjectURL(new Blob([bytes], { type: "application/octet-stream" }));
        const link = document.createElement("a");
        link.href = url;
        link.download = fileName;
        document.body.appendChild(link);
        link.click();
        link.remove();
        URL.revokeObjectURL(url);
        set({ downloadResult: { fileName, path: fileName, size: bytes.length } });
      } else {
        throw new ApiClientError({
          code: "INVALID_INPUT",
          message: t("store.send.download.noBody"),
          requestId: "-",
          retryable: false,
        });
      }
      get().pushConsole({
        level: "info",
        source: "http",
        text: t("store.send.download.done", { path: fileName }),
      });
    } catch (error) {
      if (error instanceof ApiClientError && error.code === "FILE_CANCELLED") {
        get().pushConsole({
          level: "warn",
          source: "http",
          text: t("store.send.download.cancelled"),
        });
        return;
      }
      const message = messageOf(error);
      set({ downloadError: message });
      get().pushConsole({
        level: "error",
        source: "http",
        text: t("store.send.download.failed", { message }),
      });
    } finally {
      downloadPending = false;
    }
  };

  return {
    downloadResult: null,
    downloadError: null,
    clearDownload: () => set({ downloadResult: null, downloadError: null }),
    saveCurrentResponseBody,

    send: async (options?: SendRunOptions) => {
      const download = options?.download === true;
      const state = get();
      if (state.isSending || downloadPending) return;
      // 编辑页没有响应区：发送时自动切到调试页，让响应立刻可见。
      // 仅接口标签生效；用例编辑器本身是分栏布局，不需要切换。
      if (state.activeTab?.kind === "request" && state.detailTab !== "debug") {
        set({ detailTab: "debug" });
      }
      if (!state.draft.url.trim()) {
        set({
          sendError: new ApiClientError({
            code: "INVALID_INPUT",
            message: t("store.send.urlRequired"),
            requestId: "-",
            retryable: false,
          }),
          downloadResult: null,
          downloadError: null,
        });
        return;
      }

      // A frozen history tab displays resolved values. Re-send from its
      // original template instead, so nothing is substituted twice.
      const frozenRecord =
        state.activeTab?.kind === "history"
          ? state.historyTabRecords?.[state.activeTab.id] ?? null
          : null;
      const sendSource =
        (frozenRecord ? templateOfRun(frozenRecord) : null) ?? clone(state.draft);
      const original = clone(sendSource);
      const environment = state.snapshot.environments.find(
        (item) => item.id === state.snapshot.activeEnvironmentId,
      );
      const controller = new AbortController();
      const startedAt = Date.now();
      const originTab = state.activeTab;
      const originEpoch = runtime.workspaceEpoch;
      const isOriginWorkspace = () => runtime.workspaceEpoch === originEpoch;
      const isOriginActive = () => {
        const activeTab = get().activeTab;
        if (!originTab) return !activeTab;
        return activeTab !== null && activeTab.kind === originTab.kind && activeTab.id === originTab.id;
      };
      set({
        isSending: true,
        sendingTab: originTab,
        sendError: null,
        scriptOutcome: null,
        sse: emptySseState(),
        response: null,
        abortController: controller,
        downloadResult: null,
        downloadError: null,
      });
      get().pushConsole({
        level: "info",
        source: "http",
        text: `→ ${original.method} ${original.url}`,
      });
      if (download) {
        get().pushConsole({
          level: "info",
          source: "http",
          text: t("store.send.download.mode"),
        });
      }

      const result = await executePipeline(
        withGlobalHeaders(clone(sendSource), get().snapshot),
        {
          variables: variablesFrom(environment?.variables ?? []),
          settings: withCollectionScripts(
            state.snapshot.settings,
            sendSource,
            state.snapshot.collections,
          ),
          signal: controller.signal,
          startedAt,
          onSse: (sse) => {
            if (isOriginWorkspace() && isOriginActive()) set({ sse });
          },
          forceBuffered: download,
          skipFullBodyMaterialization: download,
        },
      );

      // A project switch/reload may have completed while the transport was in
      // flight. Drop every stale side effect before touching the replacement
      // project's UI state or append-only history stores.
      if (!isOriginWorkspace()) return;
      set({ isSending: false, sendingTab: null, abortController: null });
      if (isOriginActive()) {
        set({
          response: result.response,
          scriptOutcome: result.outcome,
          sse: result.sse,
          sendError: result.error,
        });
      }
      if (result.aborted) {
        get().pushConsole({ level: "warn", source: "http", text: t("store.log.cancelled", { method: original.method, url: original.url }) });
        return;
      }
      if (download) {
        // 「发送并下载」通常用于文件下载，响应体可能非常大：既不能进工作区
        // 快照里的轻量历史，也不能进加密执行历史（后者会保存完整响应体）。
        get().pushConsole({
          level: "info",
          source: "http",
          text: t("store.send.download.noHistory"),
        });
        if (result.response) {
          downloadPending = true;
          try {
            await saveDownload(result.response, original);
          } finally {
            downloadPending = false;
          }
        }
        return;
      }
      // Freeze the request that actually reached the transport (global headers
      // and pre-script edits included) with the exact variable map used then.
      const outgoing =
        result.sentRequest ?? withGlobalHeaders(clone(sendSource), get().snapshot);
      const resolvedRequest = resolveRequestDraft(outgoing, result.sentVariables);
      if (result.error) {
        get().pushConsole({ level: "error", source: "http", text: `✕ ${original.method} ${original.url} · ${result.error.message}` });
        recordHistory(resolvedRequest, null, Date.now() - startedAt, result.error.message);
        get().appendHistory(buildSingleRunRecord({
          context: historyContextOf(get()),
          kind: "api",
          subjectId: original.id,
          subjectName: original.name,
          name: original.name,
          request: resolvedRequest,
          requestTemplate: original,
          response: null,
          outcome: result.outcome,
          error: result.error.message,
          startedAt,
          ok: false,
        }));
      } else if (result.response) {
        get().pushConsole({
          level: result.response.ok ? "info" : "warn",
          source: "http",
          text: `← ${result.response.status} ${original.method} ${original.url} · ${result.response.timeMs}ms · ${result.response.size}B`,
        });
        recordHistory(resolvedRequest, result.response.status, result.response.timeMs);
        get().appendHistory(buildSingleRunRecord({
          context: historyContextOf(get()),
          kind: "api",
          subjectId: original.id,
          subjectName: original.name,
          name: original.name,
          request: resolvedRequest,
          requestTemplate: original,
          response: result.response,
          outcome: result.outcome,
          error: null,
          startedAt,
          ok: result.response.ok,
        }));
      }
    },

    cancelSend: () => {
      // A tab switch must not turn the Cancel button into a remote control for
      // the request that is still in flight on the tab it came from.
      if (!isActiveTabSending(get())) return;
      get().abortController?.abort();
    },

    resetWorkspace: async () => {
      if (get().schedule && typeof get().stopScenarioSchedule === "function") {
        get().stopScenarioSchedule();
      }
      runtime.workspaceAbort?.abort();
      runtime.workspaceAbort = new AbortController();
      runtime.workspaceEpoch = (runtime.workspaceEpoch ?? 0) + 1;
      const originEpoch = runtime.workspaceEpoch;
      const isOriginWorkspace = () => runtime.workspaceEpoch === originEpoch;
      get().abortController?.abort();
      set({
        isLoading: true,
        isSending: false,
        sendingTab: null,
        abortController: null,
        runningCaseIds: [],
        runningScenarioId: null,
        runningSuiteId: null,
        benchmarkRunning: false,
        introspecting: false,
      });
      try {
        await api.resetWorkspace();
        // A project switch/reload while the reset IPC was in flight replaced
        // the active workspace; seeding now would overwrite the new project.
        if (!isOriginWorkspace()) return;
        // 与首次初始化同一条路径：seedSnapshot 只填首批字段，必须过
        // normalizeSnapshot 补齐 scriptLibrary / dbConnections / mcpServers
        // 等字段，否则选择器的 `?? []` 每次渲染返回新数组会触发无限重渲染。
        const seeded = normalizeSnapshot(seedSnapshot());
        const saved = await api.saveWorkspace(seeded);
        if (!isOriginWorkspace()) return;
        // 种子整份覆盖也推进了磁盘版本号：乐观锁基线必须跟上，否则下一次
        // 自动保存会拿旧 rev 误报冲突，外部变更监视也会一直失灵。
        const savedRev =
          typeof saved?.rev === "number" ? saved.rev : (get().workspaceRev ?? null);
        // 磁盘已被重置 + 种子整份覆盖，旧队列作废。
        clearPending();
        const firstCollection = seeded.collections[0];
        const firstRequest = firstCollection.items[0];
        set({
          snapshot: seeded,
          draft: clone(firstRequest),
          unsavedDrafts: {},
          activeTab: { kind: "request", id: firstRequest.id },
          tabs: [{ kind: "request", id: firstRequest.id }],
          activeCollectionId: firstCollection.id,
          response: null,
          sendError: null,
          loadError: null,
          saveError: null,
          workspaceRev: savedRev,
          workspaceConflict: null,
          isLoading: false,
        });
      } catch (error) {
        if (!isOriginWorkspace()) return;
        set({ isLoading: false, loadError: messageOf(error) });
      }
    },

    dismissLoadError: () => set({ loadError: null, loadStage: "ready" }),
    dismissSaveError: () => set({ saveError: null }),
    retrySave: async () => {
      if (runtime.persistTimer) {
        clearTimeout(runtime.persistTimer);
        runtime.persistTimer = undefined;
      }
      const originEpoch = runtime.workspaceEpoch;
      try {
        const saved = await api.saveWorkspace(get().snapshot);
        if (runtime.workspaceEpoch !== originEpoch) return;
        // 手动重试走整份保存，已覆盖全部 pending。
        clearPending();
        set({
          saveError: null,
          workspaceRev:
            typeof saved?.rev === "number" ? saved.rev : (get().workspaceRev ?? null),
        });
      } catch (error) {
        if (runtime.workspaceEpoch !== originEpoch) return;
        set({ saveError: t("store.save.failed", { message: messageOf(error) }) });
      }
    },

  };
};
