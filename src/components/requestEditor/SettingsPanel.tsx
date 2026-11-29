import { Eye, EyeOff } from "lucide-react";
import { useT } from "../../i18n";
import type { WorkspaceState } from "../../store/workspace";
import type { RequestDraft, StreamMode } from "../../types";
import { HTTP_VERSIONS, LABEL_CLASS, STREAM_MODES } from "./shared";

type Translate = ReturnType<typeof useT>;
type StoreState = WorkspaceState;
type Settings = StoreState["snapshot"]["settings"];
type Environment = StoreState["snapshot"]["environments"][number];

export interface SettingsPanelProps {
  t: Translate;
  draft: RequestDraft;
  setDraft: StoreState["setDraft"];
  streamMode: StreamMode;
  showVariableValues: boolean;
  setShowVariableValues: (next: boolean | ((current: boolean) => boolean)) => void;
  activeEnvironment: Environment | undefined;
  variables: Record<string, string>;
  settings: Settings;
  setEnvironmentModalOpen: StoreState["setEnvironmentModalOpen"];
  inputClass: string;
}

export function SettingsPanel({
  t,
  draft,
  setDraft,
  streamMode,
  showVariableValues,
  setShowVariableValues,
  activeEnvironment,
  variables,
  settings,
  setEnvironmentModalOpen,
  inputClass,
}: SettingsPanelProps) {
  return (
    <div className="max-w-3xl space-y-4">
      <div className="grid grid-cols-2 gap-3">
        <div>
          <label className={LABEL_CLASS}>{t("request.editor.settings.description.label")}</label>
          <input
            className={inputClass}
            value={draft.description ?? ""}
            placeholder={t("request.editor.settings.description.placeholder")}
            onChange={(event) => setDraft({ description: event.target.value })}
          />
        </div>
        <div>
          <label className={LABEL_CLASS}>{t("request.editor.settings.folder.label")}</label>
          <input
            className={inputClass}
            value={draft.folder ?? ""}
            placeholder={t("request.editor.settings.folder.placeholder")}
            onChange={(event) => setDraft({ folder: event.target.value })}
          />
        </div>
      </div>

      <div className="border-t border-surface-border pt-4">
        <div className="mb-1.5 flex items-center gap-2">
          <label className={`${LABEL_CLASS} !mb-0`}>{t("request.editor.settings.httpVersion.label")}</label>
          <span className="wb-tone wb-tone-muted">{t("request.editor.settings.perRequest.override")}</span>
        </div>
        <div className="wb-segment !flex-wrap">
          {HTTP_VERSIONS.map((version) => (
            <button
              key={version.value}
              type="button"
              className={(draft.httpVersion ?? "auto") === version.value ? "active" : ""}
              onClick={() => setDraft({ httpVersion: version.value })}
            >
              {version.labelKey ? t(version.labelKey) : version.label}
            </button>
          ))}
        </div>
        <p className="mt-2 text-[10.5px] leading-relaxed text-ink-faint">
          {t("request.editor.settings.httpVersion.hint")}
        </p>
        <div className="wb-hint mt-2">
          {t("request.editor.settings.http3.hint")}
        </div>
      </div>

      <div className="border-t border-surface-border pt-4">
        <div className="mb-1.5 flex items-center gap-2">
          <label className={`${LABEL_CLASS} !mb-0`}>{t("request.editor.settings.stream.label")}</label>
          <span className="wb-tone wb-tone-muted">{t("request.editor.settings.perRequest")}</span>
        </div>
        <div className="wb-segment !flex-wrap">
          {STREAM_MODES.map((mode) => (
            <button
              key={mode.value}
              type="button"
              className={streamMode === mode.value ? "active" : ""}
              onClick={() => setDraft({ stream: mode.value })}
            >
              {t(mode.labelKey)}
            </button>
          ))}
        </div>
        <p className="mt-2 text-[10.5px] leading-relaxed text-ink-faint">
          {t(STREAM_MODES.find((mode) => mode.value === streamMode)?.hintKey ?? "")}
        </p>
        <div className="wb-hint mt-2">
          {t("request.editor.settings.stream.hint.1")}
          <strong>{t("request.editor.settings.stream.hint.strong")}</strong>
          {t("request.editor.settings.stream.hint.2")}
          <code className="font-mono">node examples/sse-server.mjs</code>
          {t("request.editor.settings.stream.hint.3")}
        </div>
      </div>

      <div className="border-t border-surface-border pt-4">
        <div className="mb-1.5 flex items-center gap-2">
          <label className={`${LABEL_CLASS} !mb-0`}>
            {t("request.editor.settings.env.label", {
              name: activeEnvironment?.name ?? t("request.editor.settings.env.none"),
              count: Object.keys(variables).length,
            })}
          </label>
          <button
            type="button"
            className="wb-chip !h-6 !px-2 !text-[10px]"
            onClick={() => setShowVariableValues((current) => !current)}
          >
            {showVariableValues ? <EyeOff className="h-3 w-3" /> : <Eye className="h-3 w-3" />}
            {showVariableValues ? t("request.editor.settings.env.hide") : t("request.editor.settings.env.show")}
          </button>
          <button
            type="button"
            className="wb-chip !h-6 !px-2 !text-[10px]"
            onClick={() => setEnvironmentModalOpen(true)}
          >
            {t("request.editor.settings.env.manage")}
          </button>
        </div>
        <div className="overflow-hidden rounded-lg border border-surface-border">
          <table className="wb-table">
            <tbody>
              {Object.entries(variables).map(([key, value]) => (
                <tr key={key}>
                  <td className="!w-1/3 font-mono text-brand-600">{`{{${key}}}`}</td>
                  <td className="font-mono">
                    {showVariableValues ? value : "•".repeat(Math.min(12, Math.max(4, value.length)))}
                  </td>
                </tr>
              ))}
              {Object.keys(variables).length === 0 && (
                <tr>
                  <td colSpan={2} className="!py-4 text-center text-ink-faint">
                    {t("request.editor.settings.env.empty")}
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
      </div>

      <div className="wb-hint">
        {t("request.editor.settings.summary", {
          timeout: settings.timeoutSecs,
          redirects: settings.followRedirects
            ? t("request.editor.settings.on")
            : t("request.editor.settings.off"),
          tls: settings.verifyTls
            ? t("request.editor.settings.on")
            : t("request.editor.settings.off"),
          script: settings.scriptTimeoutMs ?? 2000,
        })}
      </div>
    </div>
  );
}
