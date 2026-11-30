import { Component, useState, type ErrorInfo, type ReactNode } from "react";
import { AlertTriangle, RefreshCw, ScrollText } from "lucide-react";
import { logDiagnostic } from "../lib/diagnostics.ts";
import { t } from "../i18n/index.ts";
import { Button } from "./ui.tsx";
import { ErrorLogModal } from "./ErrorLogModal.tsx";

interface Props {
  children: ReactNode;
}

interface State {
  error: Error | null;
}

function CrashFallback({ error }: { error: Error }) {
  const [logOpen, setLogOpen] = useState(false);
  return (
    <div className="flex min-h-screen items-center justify-center bg-surface p-6 text-ink">
      <div className="w-full max-w-lg rounded-xl border border-surface-border bg-surface-muted p-6 shadow-lg">
        <div className="flex items-center gap-2 text-red-600">
          <AlertTriangle className="h-5 w-5 shrink-0" />
          <h1 className="text-base font-semibold">{t("shell.diagnostics.crashedTitle")}</h1>
        </div>
        <p className="mt-2 text-xs leading-relaxed text-ink-faint">
          {t("shell.diagnostics.crashedDescription")}
        </p>
        <pre className="mt-3 max-h-32 overflow-auto whitespace-pre-wrap break-words rounded-lg bg-surface-sunken p-3 font-mono text-[11px] text-ink-faint">
          {error.message}
        </pre>
        <div className="mt-4 flex flex-wrap gap-2">
          <Button size="sm" onClick={() => setLogOpen(true)}>
            <ScrollText className="h-3.5 w-3.5" />
            {t("shell.diagnostics.viewLog")}
          </Button>
          <Button size="sm" variant="secondary" onClick={() => window.location.reload()}>
            <RefreshCw className="h-3.5 w-3.5" />
            {t("shell.diagnostics.reload")}
          </Button>
        </div>
      </div>
      <ErrorLogModal open={logOpen} onClose={() => setLogOpen(false)} />
    </div>
  );
}

/**
 * React 渲染异常在安装包里原本只会导致白屏。这里兜住它、写进 errors.log，
 * 并给用户一个能直接打开日志 / 重载的恢复入口。
 */
export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo): void {
    logDiagnostic({
      level: "error",
      op: "react.render",
      message: error.message,
      stack: info.componentStack ? `${error.stack ?? ""}\n${info.componentStack}` : error.stack,
    });
  }

  render(): ReactNode {
    const { error } = this.state;
    return error ? <CrashFallback error={error} /> : this.props.children;
  }
}
