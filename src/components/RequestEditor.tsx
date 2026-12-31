import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Braces,
  ChevronDown,
  Download,
  Lock,
  Play,
  Radio,
  Save,
  Share2,
  Square,
} from "lucide-react";
import {
  missingVariables,
  pathVariableKeys,
  resolveRequestUrl,
  variablesFrom,
} from "../lib/template";
import { collectVariableSuggestions } from "../lib/variables.ts";
import {
  applyBulkEdit,
  parseUrlQueryPaste,
  type BulkMode,
  type BulkRow,
  type CaseStyle,
} from "../lib/bulkParams.ts";
import { emptyDoc, emptyParamMeta } from "../lib/defaults.ts";
import { parseJsonc, prettyJsonc } from "../lib/jsonc.ts";
import { inspectJwt } from "../lib/jwt.ts";
import { truncateCodePoints } from "../lib/unicodeText.ts";
import { encodeShareUrl } from "../lib/shareUrl.ts";
import {
  defaultAuth,
  validateAuth,
  type AuthType,
} from "../lib/authProviders";
import { useWorkspace } from "../store/workspace";
import { isActiveTabSending } from "../store/workspace/helpers";
import { useT } from "../i18n";
import {
  HTTP_METHODS,
  type AssertionSpec,
  type AuthSpec,
  type BodySpec,
  type FormPart,
  type HttpMethod,
  type KeyValue,
  type ParamMeta,
  type StreamMode,
} from "../types";
import { AssertionEditor } from "./AssertionEditor";
import { BulkEditModal } from "./BulkEditModal";
import { KeyValueTable } from "./KeyValueTable";
import { ScriptEditor } from "./ScriptEditor";
import { VariableInput } from "./VariableInput";
import { Badge, Select, inputClass } from "./ui";
import { AwsSigV4Panel, MtlsPanel, OAuth2Panel } from "./requestEditor/authPanels";
import { BodyEditor } from "./requestEditor/BodyEditor";
import { SettingsPanel } from "./requestEditor/SettingsPanel";
import {
  BULK_TITLES,
  LABEL_CLASS,
  STREAM_MODES,
  enabledCount,
  type AwsSigV4Draft,
  type BulkTarget,
  type EditorTab,
  type MtlsDraft,
  type OAuth2Draft,
} from "./requestEditor/shared";

export function RequestEditor() {
  const t = useT();
  const [showVariableValues, setShowVariableValues] = useState(false);
  const [bulkTarget, setBulkTarget] = useState<BulkTarget | null>(null);
  // Split-button menu for send modes. Fixed positioning (like the custom
  // Select) keeps it out of the URL bar's clipping/stacking context.
  const [sendMenu, setSendMenu] = useState<{ left: number; top: number } | null>(null);
  const [shareCopied, setShareCopied] = useState(false);
  const sendToggleRef = useRef<HTMLButtonElement>(null);

  const draft = useWorkspace((state) => state.draft);
  // 只订阅编辑器需要的域：接口编辑期间用例 / 环境以外的快照变化不再触发
  // 整个编辑器重渲染。
  const environments = useWorkspace((state) => state.snapshot.environments);
  const activeEnvironmentId = useWorkspace((state) => state.snapshot.activeEnvironmentId);
  const allCases = useWorkspace((state) => state.snapshot.cases);
  const settings = useWorkspace((state) => state.snapshot.settings);
  const scriptOutcome = useWorkspace((state) => state.scriptOutcome);
  const activeTab = useWorkspace((state) => state.activeTab);
  const setDraft = useWorkspace((state) => state.setDraft);
  const updateCase = useWorkspace((state) => state.updateCase);
  const updateDoc = useWorkspace((state) => state.updateDoc);
  const isSending = useWorkspace((state) => state.isSending);
  const tabSending = useWorkspace(isActiveTabSending);
  const send = useWorkspace((state) => state.send);
  const cancelSend = useWorkspace((state) => state.cancelSend);
  const saveRequest = useWorkspace((state) => state.saveRequest);
  const setEnvironmentModalOpen = useWorkspace((state) => state.setEnvironmentModalOpen);
  /** A frozen centre tab (run or revision) is read-only, but still sendable. */
  const readOnly = useWorkspace(
    (state) =>
      state.activeTab?.kind === "history" || state.activeTab?.kind === "revision",
  );
  const introspecting = useWorkspace(
    (state) => state.introspecting && state.introspectionOwnerId === state.draft.id,
  );
  const introspectionSchema = useWorkspace((state) =>
    state.introspectionOwnerId === state.draft.id ? state.introspectionSchema : null,
  );
  const introspectionError = useWorkspace((state) =>
    state.introspectionOwnerId === state.draft.id ? state.introspectionError : null,
  );
  const introspect = useWorkspace((state) => state.introspect);
  const clearIntrospection = useWorkspace((state) => state.clearIntrospection);

  const activeEnvironment = environments.find(
    (environment) => environment.id === activeEnvironmentId,
  );
  const isCaseTab = activeTab?.kind === "case";
  // 用例标签激活时，编辑器里的名称输入框代表这条用例（而不是接口）：
  // 显示/编辑用例名，走 updateCase；接口标签下仍编辑 draft.name。
  const activeCase =
    activeTab?.kind === "case"
      ? allCases.find((item) => item.id === activeTab.id) ?? null
      : null;
  const variables = useMemo(
    () => variablesFrom(activeEnvironment?.variables ?? []),
    [activeEnvironment],
  );
  const suggestions = useMemo(
    () =>
      collectVariableSuggestions({
        environmentVariables: activeEnvironment?.variables ?? [],
        url: draft.url,
      }),
    [activeEnvironment, draft.url],
  );
  const pathKeys = useMemo(() => pathVariableKeys(draft.url), [draft.url]);
  // One row per placeholder found in the URL; values live in the draft so
  // they survive saving / tab switching / project switching.
  const pathRows = useMemo<KeyValue[]>(() => {
    const stored = draft.pathVariables ?? [];
    return pathKeys.map((key) => {
      const found = stored.find((item) => item.key === key);
      return found ?? { id: `path:${key}`, key, value: "", enabled: true };
    });
  }, [pathKeys, draft.pathVariables]);
  const unfilledPathKeys = pathRows
    .filter((row) => !row.value.trim())
    .map((row) => row.key);
  const resolvedPreview = useMemo(
    () => resolveRequestUrl(draft.url, pathRows, variables),
    [draft.url, pathRows, variables],
  );
  const setPathValue = (key: string, value: string) => {
    const rows = draft.pathVariables ?? [];
    const kept = rows.filter((item) => item.key !== key);
    const previous = rows.find((item) => item.key === key);
    setDraft({
      pathVariables:
        value === ""
          ? kept
          : [
              ...kept,
              {
                id: `path:${key}`,
                key,
                value,
                enabled: true,
                // Rebuilding the row must not drop the upload-redaction override.
                ...(previous?.secret === undefined ? {} : { secret: previous.secret }),
              },
            ],
    });
  };
  const streamMode: StreamMode = draft.stream ?? "auto";
  const cycleStreamMode = () => {
    const index = STREAM_MODES.findIndex((item) => item.value === streamMode);
    setDraft({ stream: STREAM_MODES[(index + 1) % STREAM_MODES.length].value });
  };
  const unresolved = useMemo(
    () => missingVariables(JSON.stringify(draft), variables),
    [draft, variables],
  );
  const warningText = [
    unresolved.length
      ? t("request.editor.warn.unresolved", { count: unresolved.length })
      : "",
    unfilledPathKeys.length
      ? t("request.editor.warn.pathUnfilled", { count: unfilledPathKeys.length })
      : "",
  ]
    .filter(Boolean)
    .join(" · ");

  const protocol = draft.protocol ?? "http";
  // SOAP 走 HTTP 发送链，保留 Body 页；WS / TCP / MQTT 没有请求体。
  const showBody = protocol === "http" || protocol === "soap";
  // 进入无 Body 的协议时把子标签移开，离开时恢复 Body 编辑器。
  const [tab, setTab] = useState<EditorTab>("params");
  useEffect(() => {
    if (!showBody && tab === "body") setTab("params");
  }, [showBody, tab]);

  const body = draft.body;
  const auth = draft.auth;
  const isAdvancedAuth = ["oauth2", "awsSigV4", "mtls"].includes(auth.type);
  const authErrors = isAdvancedAuth ? validateAuth(auth) ?? [] : [];
  const setBody = (next: BodySpec) => setDraft({ body: next });
  const setAuth = (next: AuthSpec) => setDraft({ auth: next });
  const setAssertions = (items: AssertionSpec[]) => setDraft({ assertions: items });

  const rowsForBulk = (target: BulkTarget): KeyValue[] => {
    if (target === "query") return draft.query;
    if (target === "headers") return draft.headers;
    return draft.body.type === "formUrlEncoded" || draft.body.type === "formData"
      ? draft.body.items
      : [];
  };

  const applyBulk = ({
    rows,
    caseStyle,
    mode,
  }: {
    rows: BulkRow[];
    caseStyle: CaseStyle;
    mode: BulkMode;
  }) => {
    const target = bulkTarget;
    if (!target) return;
    const current = rowsForBulk(target);
    // File parts hold base64 bytes; they must never show up in the text editor
    // or be overwritten by a pasted key with the same name.
    const fileParts =
      target === "formData" ? (current as FormPart[]).filter((part) => part.file === true) : [];
    // `applyBulkEdit` reuses the id of rows with the same key, so the doc
    // metadata (`q:<id>` / `h:<id>` / `b:<id>`) keeps pointing at them.
    const { items, descriptions } = applyBulkEdit({
      existing: target === "formData" ? current.filter((item) => !(item as FormPart).file) : current,
      rows,
      caseStyle,
      mode,
    });

    if (target === "query") setDraft({ query: items });
    else if (target === "headers") setDraft({ headers: items });
    else if (target === "formUrlEncoded") setBody({ type: "formUrlEncoded", items });
    else {
      const parts: FormPart[] = [
        ...items.map((item) => ({ ...item, file: false, fileName: "", contentType: "" })),
        // Append keeps previously picked files; replace clears the whole form.
        ...(mode === "append" ? fileParts : []),
      ];
      setBody({ type: "formData", items: parts });
    }

    // The "带描述" column feeds the doc's parameter descriptions. Doc edits
    // are metadata and save immediately, without bumping request.updatedAt.
    const prefix = target === "query" ? "q" : target === "headers" ? "h" : "b";
    const base = draft.doc ?? emptyDoc();
    const paramMeta: Record<string, ParamMeta> = { ...base.paramMeta };
    let changed = false;
    for (const [id, description] of Object.entries(descriptions)) {
      const key = `${prefix}:${id}`;
      const current = paramMeta[key] ?? emptyParamMeta();
      if (current.description === description) continue;
      paramMeta[key] = { ...current, description };
      changed = true;
    }
    if (changed) updateDoc({ paramMeta });
    setBulkTarget(null);
  };

  const jsonError = useMemo(() => {
    if (body.type !== "json" || !body.content.trim()) return null;
    try {
      parseJsonc(body.content);
      return null;
    } catch (error) {
      return error instanceof Error ? error.message : "JSON 无效";
    }
  }, [body]);

  const formatJson = () => {
    if (body.type !== "json") return;
    try {
      setBody({ type: "json", content: prettyJsonc(body.content) });
    } catch {
      // jsonError already explains the problem; the raw body stays untouched.
    }
  };

  const tabs: { key: EditorTab; label: string; badge?: number }[] = [
    { key: "params", label: "Params", badge: enabledCount(draft.query) },
    { key: "headers", label: "Headers", badge: enabledCount(draft.headers) },
    ...(!showBody
      ? []
      : [
          { key: "body" as EditorTab, label: "Body", badge: body.type === "none" ? undefined : 1 },
        ]),
    { key: "auth", label: "Auth", badge: auth.type === "none" ? undefined : 1 },
    { key: "pre", label: "Pre-request Script", badge: draft.preScript?.trim() ? 1 : undefined },
    { key: "post", label: t("request.editor.tab.post"), badge: draft.postScript?.trim() ? 1 : undefined },
    { key: "assertions", label: "Assertions", badge: draft.assertions?.length },
    { key: "settings", label: "Settings" },
  ];

  // WebSocket / TCP requests are debugged from their dedicated panels; the URL
  // bar keeps the resolver + settings, but the HTTP send button is meaningless.
  const isWs = protocol === "ws";
  const isTcp = protocol === "tcp";
  const isMqtt = protocol === "mqtt";
  const isSoap = protocol === "soap";
  const handleUrlPaste = (text: string): boolean => {
    if (readOnly || isTcp || isMqtt) return false;
    const parsed = parseUrlQueryPaste(text, draft.query);
    if (!parsed) return false;
    setDraft({ url: parsed.url, query: parsed.query });
    return true;
  };
  // MQTT 由专属面板发布 / 订阅，没有「发送 / 历史 / 压测」这些 HTTP 动作。
  const hideHttpActions = isWs || isMqtt;

  const toggleSendMenu = () => {
    if (isSending) return;
    if (sendMenu) {
      setSendMenu(null);
      return;
    }
    const rect = sendToggleRef.current?.getBoundingClientRect();
    if (!rect) return;
    setSendMenu({ left: Math.max(8, rect.right - 248), top: rect.bottom + 6 });
  };

  return (
    <section className="wb-pane h-full">
      <div className="wb-req-bar">
        {isWs ? (
          <span
            className="inline-flex h-[34px] w-[62px] shrink-0 items-center justify-center rounded-[7px] border border-surface-border bg-surface-muted text-[11px] font-bold wb-method-ws"
            title={t("request.editor.title.ws")}
          >
            WS
          </span>
        ) : isTcp ? (
          <span
            className="inline-flex h-[34px] w-[62px] shrink-0 items-center justify-center rounded-[7px] border border-surface-border bg-surface-muted text-[11px] font-bold wb-method-ws"
            title={t("request.editor.title.tcp")}
          >
            TCP
          </span>
        ) : isMqtt ? (
          <span
            className="inline-flex h-[34px] w-[62px] shrink-0 items-center justify-center rounded-[7px] border border-surface-border bg-surface-muted text-[11px] font-bold wb-method-ws"
            title={t("request.editor.title.mqtt")}
          >
            MQTT
          </span>
        ) : (
          <Select
            className="wb-method-select !px-2"
            value={draft.method}
            disabled={readOnly}
            aria-label={t("request.editor.method.aria")}
            onChange={(event) => setDraft({ method: event.target.value as HttpMethod })}
          >
            {HTTP_METHODS.map((method) => (
              <option key={method} value={method}>
                <span className={`wb-method-${method.toLowerCase()}`}>{method}</span>
              </option>
            ))}
          </Select>
        )}
        <VariableInput
          className="wb-url-input"
          value={draft.url}
          onChange={(url) => setDraft({ url })}
          onPaste={handleUrlPaste}
          disabled={readOnly}
          suggestions={suggestions}
          placeholder={
            isWs
              ? t("request.editor.url.placeholder.ws")
              : isTcp
                ? t("request.editor.url.placeholder.tcp")
                : isMqtt
                  ? t("request.editor.url.placeholder.mqtt")
                  : isSoap
                    ? t("request.editor.url.placeholder.soap")
                    : t("request.editor.url.placeholder.http")
          }
          ariaLabel={
            isWs
              ? t("request.editor.url.aria.ws")
              : isTcp
                ? t("request.editor.url.aria.tcp")
                : isMqtt
                  ? t("request.editor.url.aria.mqtt")
                  : isSoap
                    ? t("request.editor.url.aria.soap")
                    : t("request.editor.url.aria.http")
          }
          spellCheck={false}
        />
        {!hideHttpActions && (
          <div className="wb-send-group">
            <button
              type="button"
              className={`wb-btn ${tabSending ? "wb-btn-danger" : "wb-btn-primary"}`}
              disabled={isSending && !tabSending}
              onClick={() => (tabSending ? cancelSend() : void send())}
            >
              {tabSending ? (
                <>
                  <Square className="h-3.5 w-3.5" />
                  {t("request.editor.cancel")}
                </>
              ) : (
                <>
                  <Play className="h-3.5 w-3.5" />
                  {t("request.editor.send")}
                </>
              )}
            </button>
            <button
              ref={sendToggleRef}
              type="button"
              className={`wb-btn wb-send-toggle ${tabSending ? "wb-btn-danger" : "wb-btn-primary"}`}
              disabled={isSending}
              aria-haspopup="menu"
              aria-expanded={sendMenu !== null}
              aria-label={t("request.editor.sendMenu.aria")}
              title={t("request.editor.sendMenu.title")}
              onClick={toggleSendMenu}
            >
              <ChevronDown className="h-3.5 w-3.5" />
            </button>
          </div>
        )}
        {!hideHttpActions && sendMenu && (
          <>
            <div className="fixed inset-0 z-40" onMouseDown={() => setSendMenu(null)} />
            <div
              role="menu"
              className="wb-send-menu fixed z-50"
              style={{ left: sendMenu.left, top: sendMenu.top, width: 248 }}
            >
              <button
                type="button"
                role="menuitem"
                className="wb-send-menu-item"
                onMouseDown={(event) => event.preventDefault()}
                onClick={() => {
                  setSendMenu(null);
                  void send();
                }}
              >
                <Play className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                <span className="flex min-w-0 flex-col items-start">
                  <span>{t("request.editor.send")}</span>
                  <span className="wb-send-menu-hint">{t("request.editor.sendMenu.normalHint")}</span>
                </span>
              </button>
              <button
                type="button"
                role="menuitem"
                className="wb-send-menu-item"
                onMouseDown={(event) => event.preventDefault()}
                onClick={() => {
                  setSendMenu(null);
                  void send({ download: true });
                }}
              >
                <Download className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                <span className="flex min-w-0 flex-col items-start">
                  <span>{t("request.editor.sendAndDownload")}</span>
                  <span className="wb-send-menu-hint">{t("request.editor.sendAndDownload.hint")}</span>
                </span>
              </button>
            </div>
          </>
        )}
        {/* On a case tab the dedicated "save case" button lives in the case
            bar; keep the interface save button out of sight to avoid two
            similarly labelled save actions. ⌘/Ctrl+S still saves the case. */}
        {!readOnly && !isCaseTab && (
          <button type="button" className="wb-btn wb-btn-ghost" onClick={saveRequest} title={t("request.editor.save.title")}>
            <Save className="h-3.5 w-3.5" />
            {t("request.editor.save")}
          </button>
        )}
        <button
          type="button"
          className="wb-btn wb-btn-ghost"
          title={t("request.editor.shareTitle")}
          onClick={() => {
            void navigator.clipboard.writeText(encodeShareUrl(draft)).then(() => {
              setShareCopied(true);
              window.setTimeout(() => setShareCopied(false), 1600);
            });
          }}
        >
          <Share2 className="h-3.5 w-3.5" />
          {shareCopied ? t("request.editor.shareCopied") : t("request.editor.share")}
        </button>
      </div>

      <div className="wb-resolved">
        <Braces className="h-3 w-3 shrink-0" />
        <input
          className="w-36 shrink-0 rounded border border-surface-border bg-surface px-1.5 py-0.5 text-[11px] font-semibold text-ink outline-none placeholder:text-ink-faint focus:border-brand-400"
          value={activeCase ? activeCase.name : draft.name}
          aria-label={activeCase ? t("request.editor.name.aria.case") : t("request.editor.name.aria.request")}
          title={
            activeCase
              ? t("request.editor.name.title.case")
              : t("request.editor.name.title.request")
          }
          readOnly={readOnly}
          placeholder={activeCase ? t("request.editor.name.placeholder.case") : t("request.editor.name.placeholder.request")}
          onChange={(event) =>
            activeCase
              ? updateCase(activeCase.id, { name: event.target.value })
              : setDraft({ name: event.target.value })
          }
        />
        <span className="text-ink-faint">→</span>
        <span className="min-w-0 flex-1 truncate font-mono text-[10.5px] text-ink-soft" title={resolvedPreview}>
          {resolvedPreview || "—"}
        </span>
        {/* Compact variant: never force !h-* on the segment or the labels clip. */}
        <div className="wb-segment wb-segment-xs" role="group" aria-label={t("request.editor.protocol.aria")}>
          <button
            type="button"
            className={draft.protocol === "http" ? "active" : ""}
            disabled={readOnly}
            title={t("request.editor.protocol.title.http")}
            onClick={() => setDraft({ protocol: "http" })}
          >
            HTTP
          </button>
          <button
            type="button"
            className={draft.protocol === "ws" ? "active" : ""}
            disabled={readOnly}
            title={t("request.editor.protocol.title.ws")}
            onClick={() => setDraft({ protocol: "ws" })}
          >
            WS
          </button>
          <button
            type="button"
            className={draft.protocol === "tcp" ? "active" : ""}
            disabled={readOnly}
            title={t("request.editor.protocol.title.tcp")}
            onClick={() => setDraft({ protocol: "tcp" })}
          >
            TCP
          </button>
          <button
            type="button"
            className={draft.protocol === "mqtt" ? "active" : ""}
            disabled={readOnly}
            title={t("request.editor.protocol.title.mqtt")}
            onClick={() => setDraft({ protocol: "mqtt" })}
          >
            MQTT
          </button>
          <button
            type="button"
            className={draft.protocol === "soap" ? "active" : ""}
            disabled={readOnly}
            title={t("request.editor.protocol.title.soap")}
            onClick={() => setDraft({ protocol: "soap" })}
          >
            SOAP
          </button>
        </div>
        {!isTcp && !isMqtt && !isSoap && (
          <button
            type="button"
            className={`wb-chip !h-6 !px-2 !text-[10px] ${
              streamMode !== "auto" ? "!border-brand-400 !text-brand-600" : ""
            }`}
            disabled={readOnly}
            title={t("request.editor.sse.title")}
            onClick={cycleStreamMode}
          >
            <Radio className="h-3 w-3" />
            SSE {t(STREAM_MODES.find((item) => item.value === streamMode)?.labelKey ?? "")}
          </button>
        )}
        {readOnly && (
          <span className="wb-chip !h-6 !px-2 !text-[10px]" title={t("request.editor.readonly.title")}>
            <Lock className="h-3 w-3" />
            {t("request.editor.readonly")}
          </span>
        )}
        {warningText && <Badge tone="warning">{warningText}</Badge>}
        <span className="hidden shrink-0 text-ink-faint xl:inline">
          TLS {settings.verifyTls ? t("request.editor.tls.on") : t("request.editor.tls.off")} · {settings.timeoutSecs}s
        </span>
      </div>

      <div className="wb-cfg-tabs scrollbar-thin">
        {tabs.map((item) => (
          <button
            key={item.key}
            type="button"
            className={`wb-cfg-tab ${tab === item.key ? "active" : ""}`}
            onClick={() => setTab(item.key)}
          >
            {item.label}
            {!!item.badge && <span className="wb-mini-badge">{item.badge}</span>}
          </button>
        ))}
      </div>

      {/* A disabled fieldset freezes every form control in the editor while
          keeping the sub-tab switcher above it usable for inspection. */}
      <fieldset disabled={readOnly} className="wb-cfg-fieldset">
      <div className="wb-cfg-body scrollbar-thin">
        {tab === "params" && (
          <div className="space-y-3">
            {pathKeys.length > 0 && !isTcp && (
              <div className="overflow-hidden rounded-md border border-surface-border bg-surface">
                <div className="flex flex-wrap items-center gap-2 border-b border-surface-border bg-surface-muted px-2.5 py-1.5 text-2xs text-ink-faint">
                  <span className="font-semibold text-ink-soft">{t("request.editor.path.title")}</span>
                  <span className="wb-mini-badge">{pathKeys.length}</span>
                  <span>
                    {t("request.editor.path.hint.pre")}{" "}
                    <code className="font-mono">:id</code>{" "}
                    {t("request.editor.path.hint.mid")}{" "}
                    <code className="font-mono">{"{id}"}</code>{" "}
                    {t("request.editor.path.hint.post")}{" "}
                    <code className="font-mono">{"{{变量}}"}</code>
                    {t("request.editor.path.hint.tail")}
                  </span>
                </div>
                {pathRows.map((row) => (
                  <div key={row.key} className="wb-path-row">
                    <div className="border-r border-surface-border px-2 py-1 font-mono text-xs font-semibold text-brand-600">
                      :{row.key}
                    </div>
                    <VariableInput
                      className="h-9 w-full border-0 bg-transparent px-2 font-mono text-xs text-ink outline-none placeholder:text-ink-faint focus:bg-brand-50/40"
                      value={row.value}
                      onChange={(value) => setPathValue(row.key, value)}
                      suggestions={suggestions}
                      placeholder={t("request.editor.path.valuePlaceholder")}
                      ariaLabel={t("request.editor.path.valueAria", { key: row.key })}
                    />
                  </div>
                ))}
                {unfilledPathKeys.length > 0 && (
                  <div className="border-t border-surface-border bg-amber-50/60 px-2.5 py-1.5 text-2xs text-amber-700">
                    {t("request.editor.path.unfilled", { count: unfilledPathKeys.length })}
                    <span className="font-mono">
                      {" "}
                      {unfilledPathKeys.map((key) => `:${key}`).join(" ")}
                    </span>
                  </div>
                )}
              </div>
            )}
            <KeyValueTable
              items={draft.query}
              onChange={(query) => setDraft({ query })}
              keyPlaceholder="request.editor.query.keyPlaceholder"
              valuePlaceholder="request.editor.query.valuePlaceholder"
              suggestions={suggestions}
              showSecret
              onBulkEdit={() => setBulkTarget("query")}
            />
            <p className="wb-hint">
              {t("request.editor.params.hint.1")}{" "}
              <code className="font-mono">{"{{"}</code>{" "}
              {t("request.editor.params.hint.2")}
              <code className="font-mono">{"{{VAR}}"}</code>{" "}
              {t("request.editor.params.hint.3")}
              <code className="font-mono">{'{{$uuid}}'}</code>{" "}
              {t("request.editor.params.hint.4")}
            </p>
          </div>
        )}

        {tab === "headers" && (
          <KeyValueTable
            items={draft.headers}
            onChange={(headers) => setDraft({ headers })}
              keyPlaceholder="request.editor.headers.keyPlaceholder"
              valuePlaceholder="request.editor.headers.valuePlaceholder"
              suggestions={suggestions}
              showSecret
              onBulkEdit={() => setBulkTarget("headers")}
            />
        )}

        {tab === "body" && (
          <BodyEditor
            t={t}
            body={body}
            setBody={setBody}
            suggestions={suggestions}
            jsonError={jsonError}
            formatJson={formatJson}
            introspecting={introspecting}
            introspectionSchema={introspectionSchema}
            introspectionError={introspectionError}
            introspect={introspect}
            clearIntrospection={clearIntrospection}
            onBulkEdit={setBulkTarget}
            inputClass={inputClass}
          />
        )}

        {tab === "auth" && (
          <div className="max-w-2xl space-y-3">
            <div className="max-w-xs">
              <label className={LABEL_CLASS}>{t("request.editor.auth.type.label")}</label>
              <Select
                value={auth.type}
                onChange={(event) => {
                  const type = event.target.value;
                  // 同类型不重置，避免丢失已填的凭据与已获取的令牌。
                  if (auth.type === type) return;
                  if (type === "inherit") setAuth({ type: "inherit" });
                  else if (type === "bearer") setAuth({ type: "bearer", token: "" });
                  else if (type === "basic") setAuth({ type: "basic", username: "", password: "" });
                  else if (type === "apiKey")
                    setAuth({ type: "apiKey", key: "", value: "", location: "header" });
                  else if (type === "none") setAuth({ type: "none" });
                  else setAuth(defaultAuth(type as AuthType));
                }}
              >
                <option value="none">{t("request.editor.auth.option.none")}</option>
                <option value="inherit">{t("request.editor.auth.option.inherit")}</option>
                <option value="bearer">Bearer Token</option>
                <option value="basic">Basic Auth</option>
                <option value="apiKey">API Key</option>
                <option value="oauth2">OAuth 2.0</option>
                <option value="awsSigV4">AWS SigV4</option>
                <option value="mtls">{t("request.editor.auth.option.mtls")}</option>
              </Select>
            </div>

            {auth.type === "bearer" && (
              <div>
                <label className={LABEL_CLASS}>{t("request.editor.auth.bearer.label")}</label>
                <VariableInput
                  className={`${inputClass} font-mono`}
                  value={auth.token}
                  suggestions={suggestions}
                  placeholder="{{token}}"
                  ariaLabel="Token"
                  onChange={(token) => setAuth({ type: "bearer", token })}
                />
                {auth.token.trim() && (() => {
                  const jwt = inspectJwt(auth.token);
                  const statusText = jwt.status === "valid"
                    ? t("request.editor.jwt.status.valid")
                    : jwt.status === "expired"
                      ? t("request.editor.jwt.status.expired")
                      : jwt.status === "notYetValid"
                        ? t("request.editor.jwt.status.notYetValid")
                        : jwt.status === "unknown"
                          ? t("request.editor.jwt.status.unknown")
                          : t("request.editor.jwt.status.invalid");
                  const reasonText = jwt.reason === "empty"
                    ? t("request.editor.jwt.reason.empty")
                    : jwt.reason === "template"
                      ? t("request.editor.jwt.reason.template")
                      : jwt.reason === "tooLong"
                        ? t("request.editor.jwt.reason.tooLong")
                        : jwt.reason === "shape"
                          ? t("request.editor.jwt.reason.shape")
                          : jwt.reason === "base64"
                            ? t("request.editor.jwt.reason.base64")
                            : t("request.editor.jwt.reason.json");
                  const timeText = (value: number | null) =>
                    value === null ? "—" : new Date(value).toISOString();
                  return (
                    <div className="wb-jwt-card">
                      <div className="flex flex-wrap items-center gap-2">
                        <Badge>{t("request.editor.jwt.title")}</Badge>
                        <span className={`wb-tone ${jwt.status === "expired" ? "wb-tone-danger" : jwt.status === "notYetValid" ? "wb-tone-warn" : jwt.ok ? "wb-tone-ok" : "wb-tone-muted"}`}>
                          {statusText}
                        </span>
                      </div>
                      {jwt.ok ? (
                        <>
                          <div className="wb-jwt-meta">
                            <span>{t("request.editor.jwt.exp")}: {timeText(jwt.expiresAt)}</span>
                            <span>{t("request.editor.jwt.iat")}: {timeText(jwt.issuedAt)}</span>
                            <span>{t("request.editor.jwt.nbf")}: {timeText(jwt.notBefore)}</span>
                          </div>
                          <pre className="wb-jwt-pre">
                            {truncateCodePoints(
                              JSON.stringify({ header: jwt.header, payload: jwt.payload }, null, 2),
                              4000,
                            )}
                          </pre>
                          {jwt.warnings.length > 0 && (
                            <div className="wb-auth-error">{jwt.warnings.join(" · ")}</div>
                          )}
                        </>
                      ) : (
                        <div className="wb-auth-error">{reasonText}</div>
                      )}
                    </div>
                  );
                })()}
              </div>
            )}

            {auth.type === "basic" && (
              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className={LABEL_CLASS}>{t("request.editor.auth.basic.username")}</label>
                  <VariableInput
                    className={inputClass}
                    value={auth.username}
                    suggestions={suggestions}
                    ariaLabel={t("request.editor.auth.basic.username")}
                    onChange={(username) =>
                      setAuth({ type: "basic", username, password: auth.password })
                    }
                  />
                </div>
                <div>
                  <label className={LABEL_CLASS}>{t("request.editor.auth.basic.password")}</label>
                  <VariableInput
                    className={inputClass}
                    type="password"
                    value={auth.password}
                    suggestions={suggestions}
                    ariaLabel={t("request.editor.auth.basic.password")}
                    onChange={(password) =>
                      setAuth({ type: "basic", username: auth.username, password })
                    }
                  />
                </div>
              </div>
            )}

            {auth.type === "apiKey" && (
              <div className="grid grid-cols-[1fr_1fr_140px] gap-3">
                <div>
                  <label className={LABEL_CLASS}>Key</label>
                  <VariableInput
                    className={`${inputClass} font-mono`}
                    value={auth.key}
                    suggestions={suggestions}
                    placeholder="X-Api-Key"
                    ariaLabel={t("request.editor.auth.apiKey.key.aria")}
                    onChange={(key) => setAuth({ ...auth, key })}
                  />
                </div>
                <div>
                  <label className={LABEL_CLASS}>Value</label>
                  <VariableInput
                    className={`${inputClass} font-mono`}
                    value={auth.value}
                    suggestions={suggestions}
                    ariaLabel={t("request.editor.auth.apiKey.value.aria")}
                    onChange={(value) => setAuth({ ...auth, value })}
                  />
                </div>
                <div>
                  <label className={LABEL_CLASS}>{t("request.editor.auth.apiKey.location")}</label>
                  <Select
                    value={auth.location}
                    onChange={(event) =>
                      setAuth({ ...auth, location: event.target.value as "header" | "query" })
                    }
                  >
                    <option value="header">Header</option>
                    <option value="query">Query</option>
                  </Select>
                </div>
              </div>
            )}

            {auth.type === "inherit" && (
              <p className="wb-hint">
                {t("request.editor.auth.inherit.hint")}
              </p>
            )}

            {auth.type === "oauth2" && (
              <OAuth2Panel
                value={auth as OAuth2Draft}
                onChange={(patch) => setAuth({ ...auth, ...patch } as AuthSpec)}
              />
            )}

            {auth.type === "awsSigV4" && (
              <AwsSigV4Panel
                value={auth as AwsSigV4Draft}
                onChange={(patch) => setAuth({ ...auth, ...patch } as AuthSpec)}
              />
            )}

            {auth.type === "mtls" && (
              <MtlsPanel
                value={auth as MtlsDraft}
                onChange={(patch) => setAuth({ ...auth, ...patch } as AuthSpec)}
              />
            )}

            {authErrors.length > 0 && (
              <div className="wb-auth-error">
                {authErrors.map((message, index) => (
                  <div key={index}>{message}</div>
                ))}
              </div>
            )}

            <p className="wb-hint">
              {t("request.editor.auth.help")}
            </p>
          </div>
        )}

        {tab === "pre" && (
          <div className="flex h-full min-h-[240px] flex-col gap-2">
            <p className="text-2xs text-ink-faint">
              {t("request.editor.pre.hint.1")}
              <code className="mx-1 font-mono">setVar()</code>{" "}
              {t("request.editor.pre.hint.2")}{" "}
              <code className="font-mono">{"{{VAR}}"}</code>{" "}
              {t("request.editor.pre.hint.3")}
            </p>
            <div className="min-h-0 flex-1">
              <ScriptEditor
                phase="pre"
                value={draft.preScript ?? ""}
                onChange={(preScript) => setDraft({ preScript })}
              />
            </div>
            {scriptOutcome?.preError && (
              <div className="wb-banner wb-banner-danger">
                <AlertTriangle className="h-3.5 w-3.5" />
                {t("request.editor.pre.error", { error: scriptOutcome.preError })}
              </div>
            )}
          </div>
        )}

        {tab === "post" && (
          <div className="flex h-full min-h-[240px] flex-col gap-2">
            <p className="text-2xs text-ink-faint">
              {t("request.editor.post.hint.1")}
              <code className="mx-1 font-mono">response</code>
              {t("request.editor.post.hint.2")}
              <code className="mx-1 font-mono">json("$.a.b[0]")</code>
              {t("request.editor.post.hint.2")}
              <code className="mx-1 font-mono">test()</code>{" "}
              {t("request.editor.post.hint.4")}
            </p>
            <div className="min-h-0 flex-1">
              <ScriptEditor
                phase="post"
                value={draft.postScript ?? ""}
                onChange={(postScript) => setDraft({ postScript })}
              />
            </div>
            {scriptOutcome?.error && (
              <div className="wb-banner wb-banner-danger">
                <AlertTriangle className="h-3.5 w-3.5" />
                {t("request.editor.post.error", { error: scriptOutcome.error })}
              </div>
            )}
          </div>
        )}

        {tab === "assertions" && (
          <AssertionEditor
            items={draft.assertions ?? []}
            onChange={setAssertions}
            results={scriptOutcome?.assertions}
            examples={draft.doc?.responses ?? []}
          />
        )}

        {tab === "settings" && (
          <SettingsPanel
            t={t}
            draft={draft}
            setDraft={setDraft}
            streamMode={streamMode}
            showVariableValues={showVariableValues}
            setShowVariableValues={setShowVariableValues}
            activeEnvironment={activeEnvironment}
            variables={variables}
            settings={settings}
            setEnvironmentModalOpen={setEnvironmentModalOpen}
            inputClass={inputClass}
          />
        )}
      </div>
      </fieldset>

      {bulkTarget && (
        <BulkEditModal
          open
          title={t(BULK_TITLES[bulkTarget])}
          items={
            bulkTarget === "formData"
              ? rowsForBulk(bulkTarget).filter((item) => !(item as FormPart).file)
              : rowsForBulk(bulkTarget)
          }
          onClose={() => setBulkTarget(null)}
          onApply={applyBulk}
        />
      )}
    </section>
  );
}
