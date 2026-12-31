/**
 * 操作诊断：把「慢操作」和「异常」写成与 IPC 错误同一份日志文件里的结构化行。
 *
 * 桌面安装包里没有可见的 stdout / WebView console，用户只会看到「卡住了」，
 * 却拿不到任何可分析的证据。这里统一收口三件事：
 *   1. 给关键 UI / 同步操作计时，超过阈值的写一条 warn；
 *   2. 捕获 throw / unhandledrejection，保留 message、stack 与操作上下文；
 *   3. 写日志永远 fire-and-forget，任何日志故障都不改变业务结果。
 *
 * 隐私：只记录操作名、计数、耗时和错误文本；URL / 请求体 / 凭据相关字段在
 * context 里直接丢弃，stack 与 message 里的 query string 也会抹掉。
 */
import { api } from "./api.ts";
import { truncateCodePoints } from "./unicodeText.ts";

export type DiagnosticLevel = "error" | "warn";

export type DiagnosticValue = string | number | boolean | null | undefined;

export interface DiagnosticContext {
  [key: string]: DiagnosticValue;
}

export interface DiagnosticEntry {
  level: DiagnosticLevel;
  op: string;
  message?: string;
  stack?: string;
  durationMs?: number;
  context?: DiagnosticContext;
}

export interface DiagnosticsConfig {
  /** 超过该耗时记 warn；默认 250ms，覆盖一次可感知的 UI 卡顿。 */
  slowThresholdMs?: number;
  /** 可注入的时钟，便于确定性地测试慢操作分支。 */
  now?: () => number;
  /** 可注入的日志出口（收到的是最终写入的一行 JSON）；默认写 errors.log。 */
  sink?: (line: string) => void;
}

const DEFAULT_SLOW_MS = 250;
const MAX_TEXT = 4096;
const MAX_CONTEXT_VALUE = 200;
const SENSITIVE_KEY = /(url|uri|body|token|secret|password|header|cookie|authoriz|credential|payload)/i;

let config: DiagnosticsConfig = {};

/** 仅供测试 / 特殊运行环境调整；业务代码使用默认值。 */
export function configureDiagnostics(next: DiagnosticsConfig): void {
  config = { ...config, ...next };
}

export function resetDiagnostics(): void {
  config = {};
}

function clock(): number {
  return config.now?.() ?? globalThis.performance?.now?.() ?? Date.now();
}

/** query string 常带 token；文件名只保留最后一段，避免泄漏本机目录。 */
function scrubText(raw: string): string {
  return truncateCodePoints(
    raw
      .replace(/[?&][^=\s/?&]+=[^\s&]*/g, "?")
      .replace(/(file:\/\/\/)[^\s)]+/g, (_, prefix: string) => `${prefix}<path>`),
    MAX_TEXT,
  );
}

function sanitizeContext(context?: DiagnosticContext): DiagnosticContext | undefined {
  if (!context) return undefined;
  const out: DiagnosticContext = {};
  for (const [key, value] of Object.entries(context)) {
    if (SENSITIVE_KEY.test(key)) continue;
    if (value === null || value === undefined) continue;
    if (typeof value === "string") {
      out[key] = truncateCodePoints(scrubText(value), MAX_CONTEXT_VALUE);
    }
    else if (typeof value === "number" && Number.isFinite(value)) out[key] = value;
    else if (typeof value === "boolean") out[key] = value;
  }
  return Object.keys(out).length > 0 ? out : undefined;
}

export function describeError(error: unknown): { message: string; stack?: string } {
  if (error instanceof Error) {
    return {
      message: scrubText(error.message || error.name),
      stack: error.stack ? scrubText(error.stack) : undefined,
    };
  }
  if (typeof error === "string") return { message: scrubText(error) };
  if (error && typeof error === "object" && "message" in error) {
    return { message: scrubText(String((error as { message: unknown }).message ?? "unknown")) };
  }
  return { message: "unknown error" };
}

/**
 * 单条诊断写入。JSON.stringify 会转义换行，单条永远只占一行，与
 * `error_log.rs` 的逐行读取约定一致。
 */
export function logDiagnostic(entry: DiagnosticEntry): void {
  const context = sanitizeContext(entry.context);
  const line = JSON.stringify({
    at: Date.now(),
    source: "desktop-ui",
    level: entry.level,
    op: truncateCodePoints(scrubText(entry.op), 120),
    ...(entry.durationMs !== undefined && Number.isFinite(entry.durationMs)
      ? { durationMs: Math.round(entry.durationMs * 100) / 100 }
      : {}),
    // describeError 只覆盖异常路径；ErrorBoundary / import catch 会直接传原始
    // 文本，必须在唯一的落盘出口再做一次脱敏，否则 query token 会进 errors.log。
    ...(entry.message ? { message: scrubText(entry.message) } : {}),
    ...(entry.stack ? { stack: scrubText(entry.stack) } : {}),
    ...(context ? { context } : {}),
  });
  if (config.sink) {
    config.sink(line);
    return;
  }
  // 没有注册出口时才走 IPC；失败静默，日志本身不能制造新故障。网页版文档站
  // 没有 Tauri internals，invoke 可能同步抛错，因此 try / catch 都要兜住。
  try {
    void api.appendErrorLog(line).catch(() => {});
  } catch {
    // 诊断失败绝不能影响业务结果。
  }
}

/** 同步操作的耗时 / 异常收口：异常原样抛出，业务语义不变。 */
export function measureSync<T>(
  op: string,
  work: () => T,
  context?: DiagnosticContext,
  slowThresholdMs = config.slowThresholdMs ?? DEFAULT_SLOW_MS,
): T {
  const start = clock();
  let result: T;
  try {
    result = work();
  } catch (error) {
    const { message, stack } = describeError(error);
    logDiagnostic({ level: "error", op, durationMs: clock() - start, message, stack, context });
    throw error;
  }
  const durationMs = clock() - start;
  if (durationMs >= slowThresholdMs) {
    logDiagnostic({ level: "warn", op, durationMs, context });
  }
  return result;
}

/** 异步操作的耗时 / 异常收口：与 measureSync 同样的日志语义。 */
export async function measureAsync<T>(
  op: string,
  work: () => Promise<T>,
  context?: DiagnosticContext,
  slowThresholdMs = config.slowThresholdMs ?? DEFAULT_SLOW_MS,
): Promise<T> {
  const start = clock();
  try {
    const result = await work();
    const durationMs = clock() - start;
    if (durationMs >= slowThresholdMs) {
      logDiagnostic({ level: "warn", op, durationMs, context });
    }
    return result;
  } catch (error) {
    const { message, stack } = describeError(error);
    logDiagnostic({ level: "error", op, durationMs: clock() - start, message, stack, context });
    throw error;
  }
}

/**
 * 兜住 React 之外的异常：渲染错误由 ErrorBoundary 处理，这里是剩下的
 * window.onerror / unhandledrejection。返回 dispose 便于测试与热更新。
 */
export function installGlobalErrorHandlers(target: EventTarget = globalThis): () => void {
  const onError = (event: Event) => {
    const detail = event as ErrorEvent;
    const { message, stack } = describeError(detail.error ?? detail.message ?? "unknown error");
    logDiagnostic({
      level: "error",
      op: "window.error",
      message,
      stack,
      context: { line: detail.lineno ?? 0, column: detail.colno ?? 0 },
    });
  };
  const onRejection = (event: Event) => {
    const detail = event as PromiseRejectionEvent;
    const { message, stack } = describeError(detail.reason);
    logDiagnostic({ level: "error", op: "unhandledrejection", message, stack });
  };
  target.addEventListener("error", onError);
  target.addEventListener("unhandledrejection", onRejection);
  return () => {
    target.removeEventListener("error", onError);
    target.removeEventListener("unhandledrejection", onRejection);
  };
}
