import { useMemo, useState, type ReactNode } from "react";
import {
  Check,
  Clock,
  Copy,
  Image as ImageIcon,
  Inbox,
  RefreshCw,
  Trash2,
} from "lucide-react";
import {
  formatDuration,
  timingRows,
  timingSegments,
  type ImagePreview,
} from "../../lib/smartView.ts";
import { useT } from "../../i18n";
import type { ResponseData, StoredCookie } from "../../types";

export function formatBytes(size: number): string {
  if (size < 1024) return `${size} B`;
  if (size < 1024 * 1024) return `${(size / 1024).toFixed(1)} KB`;
  return `${(size / (1024 * 1024)).toFixed(1)} MB`;
}

export function prettyJson(raw: string): string {
  try {
    return JSON.stringify(JSON.parse(raw), null, 2);
  } catch {
    return raw;
  }
}

/** Token-based highlighting. Never uses innerHTML — response bodies are untrusted. */
export function HighlightedCode({ text }: { text: string }) {
  const nodes = useMemo(() => {
    const parts: ReactNode[] = [];
    const pattern =
      /("(?:\\.|[^"\\])*")(\s*:)?|(-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?)|\b(true|false|null)\b/g;
    let lastIndex = 0;
    let key = 0;
    let match: RegExpExecArray | null;

    while ((match = pattern.exec(text)) !== null) {
      if (match.index > lastIndex) parts.push(text.slice(lastIndex, match.index));
      if (match[1]) {
        parts.push(
          <span key={key++} className={match[2] ? "wb-json-key" : "wb-json-string"}>
            {match[1]}
          </span>,
        );
        if (match[2]) parts.push(<span key={key++}>{match[2]}</span>);
      } else if (match[3]) {
        parts.push(
          <span key={key++} className="wb-json-number">
            {match[3]}
          </span>,
        );
      } else if (match[4]) {
        parts.push(
          <span key={key++} className="wb-json-bool">
            {match[4]}
          </span>,
        );
      }
      lastIndex = pattern.lastIndex;
    }
    parts.push(text.slice(lastIndex));
    return parts;
  }, [text]);

  return <>{nodes}</>;
}

export function CookiesTable({
  response,
  jar,
  onRefreshJar,
  onClearJar,
}: {
  response: ResponseData;
  jar: StoredCookie[] | null;
  onRefreshJar: () => void;
  onClearJar: () => void;
}) {
  const t = useT();
  const cookies = response.headers
    .filter((header) => header.name.toLowerCase() === "set-cookie")
    .flatMap((header) => header.value.split(/,(?=\s*[^;,=]+\s*=)/))
    .map((raw) => {
      const [pair, ...attributes] = raw.trim().split(";");
      const index = pair.indexOf("=");
      return {
        name: index > 0 ? pair.slice(0, index).trim() : pair.trim(),
        value: index > 0 ? pair.slice(index + 1).trim() : "",
        attributes: attributes.map((item) => item.trim()).filter(Boolean).join(" · "),
      };
    });

  return (
    <div>
      <div className="border-b border-surface-border bg-surface-muted px-3 py-2 text-[10.5px] text-ink-faint">
        {t("response.cookies.setCookieTitle")}
      </div>
      {cookies.length === 0 ? (
        <div className="wb-empty !py-4"><p className="text-xs">{t("response.cookies.none")}</p></div>
      ) : (
        <table className="wb-table">
          <thead>
            <tr>
              <th className="!w-1/4">Name</th>
              <th className="!w-1/3">Value</th>
              <th>Attributes</th>
            </tr>
          </thead>
          <tbody>
            {cookies.map((cookie, index) => (
              <tr key={`${cookie.name}-${index}`}>
                <td className="font-mono text-ink">{cookie.name}</td>
                <td className="break-all font-mono">{cookie.value}</td>
                <td className="font-mono text-2xs">{cookie.attributes || "—"}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}

      <div className="flex items-center gap-2 border-y border-surface-border bg-surface-muted px-3 py-2 text-[10.5px] text-ink-faint">
        <span>{t("response.cookies.jarTitle")}</span>
        <span className="!ml-auto flex items-center gap-1">
          <button
            type="button"
            className="wb-chip !h-6 !px-2 !text-[10px]"
            onClick={onRefreshJar}
            title={t("response.common.refresh")}
          >
            <RefreshCw className="h-3 w-3" />
          </button>
          {jar && jar.length > 0 && (
            <button
              type="button"
              className="wb-chip !h-6 !px-2 !text-[10px] hover:!text-red-600"
              onClick={onClearJar}
            >
              <Trash2 className="h-3 w-3" /> {t("response.common.clear")}
            </button>
          )}
        </span>
      </div>
      {jar === null ? (
        <div className="wb-empty !py-4"><p className="text-xs">{t("response.common.loading")}</p></div>
      ) : jar.length === 0 ? (
        <div className="wb-empty !py-4">
          <p className="text-xs">{t("response.cookies.jarEmpty")}</p>
          <p className="mt-1 text-2xs text-ink-faint">
            {t("response.cookies.jarHint")}
          </p>
        </div>
      ) : (
        <table className="wb-table">
          <thead>
            <tr>
              <th className="!w-1/4">Domain</th>
              <th className="!w-1/5">Name</th>
              <th className="!w-1/3">Value</th>
              <th>Flags</th>
            </tr>
          </thead>
          <tbody>
            {jar.map((cookie, index) => (
              <tr key={`${cookie.domain}-${cookie.name}-${index}`}>
                <td className="font-mono text-ink">{cookie.domain}</td>
                <td className="break-all font-mono">{cookie.name}</td>
                <td className="break-all font-mono">{cookie.value}</td>
                <td className="text-2xs text-ink-faint">
                  {[
                    cookie.hostOnly ? "hostOnly" : `.${cookie.domain}`,
                    cookie.secure ? "Secure" : null,
                    cookie.expiresAtMs
                      ? new Date(cookie.expiresAtMs).toLocaleString()
                      : t("response.cookies.session"),
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}

/** Binary image bodies render directly from the base64 payload. */
export function ImagePreviewPane({
  response,
  preview,
  onCopy,
}: {
  response: ResponseData;
  preview: ImagePreview;
  onCopy: (text: string) => void;
}) {
  const [zoom, setZoom] = useState(1);
  const [copied, setCopied] = useState(false);
  const t = useT();
  const copyBase64 = async () => {
    onCopy(response.body);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };
  return (
    <div className="wb-image-pane">
      <div className="wb-image-bar">
        <ImageIcon className="h-3.5 w-3.5" />
        <span className="wb-tone wb-tone-info">{preview.mime}</span>
        {preview.sniffed && (
          <span className="text-[10px] text-ink-faint">{t("response.image.sniffed")}</span>
        )}
        <span className="text-[10px] text-ink-faint">{formatBytes(response.size)}</span>
        {response.truncated && (
          <span className="wb-tone wb-tone-warn">{t("response.image.truncated")}</span>
        )}
        <div className="wb-segment wb-segment-xs !ml-auto">
          <button type="button" onClick={() => setZoom((value) => Math.max(0.25, value - 0.25))}>−</button>
          <button type="button" onClick={() => setZoom(1)} title={t("response.image.resetZoom")}>{Math.round(zoom * 100)}%</button>
          <button type="button" onClick={() => setZoom((value) => Math.min(4, value + 0.25))}>+</button>
        </div>
        <button type="button" className="wb-chip !h-7 !px-2.5 !text-[10px]" onClick={() => void copyBase64()}>
          {copied ? <Check className="h-3 w-3" /> : <Copy className="h-3 w-3" />}
          {copied ? t("response.common.copied") : t("response.image.copyBase64")}
        </button>
      </div>
      <div className="wb-image-stage">
        <img
          src={preview.dataUrl}
          alt={t("response.image.alt")}
          style={{ transform: `scale(${zoom})` }}
        />
      </div>
    </div>
  );
}

/** Five-phase timing breakdown. Every value is a real Rust-side checkpoint. */
export function TimingView({ response }: { response: ResponseData }) {
  const t = useT();
  const timings = response.timings;
  if (!timings) {
    return (
      <div className="wb-empty">
        <Clock className="h-8 w-8 opacity-50" />
        <p className="wb-empty-title">{t("response.timing.none.title")}</p>
        <p className="max-w-sm text-xs leading-relaxed">
          {t("response.timing.none.desc", { total: formatDuration(response.timeMs) })}
        </p>
      </div>
    );
  }
  const rows = timingRows(timings);
  const segments = timingSegments(timings);
  const denominator = Math.max(timings.totalMs, 1);
  return (
    <div className="wb-timing">
      <div className="wb-timing-summary">
        <div><span>{t("response.timing.total")}</span><strong>{formatDuration(timings.totalMs)}</strong></div>
        <div><span>{t("response.timing.ttfb")}</span><strong>{formatDuration(timings.totalMs - timings.transferMs)}</strong></div>
        <div><span>{t("response.timing.protocol")}</span><strong>{timings.protocol}</strong></div>
        <div><span>{t("response.timing.connection")}</span><strong>{timings.reused ? t("response.timing.reused") : t("response.timing.new")}</strong></div>
      </div>
      <div className="wb-timeline" role="img" aria-label={t("response.timing.chartAria")}>
        {segments.map((segment) => (
          <div
            key={segment.key}
            className={`wb-timeline-seg phase-${segment.key}`}
            style={{ width: `${segment.width}%` }}
            title={`${segment.label} · ${formatDuration(segment.ms)}`}
          />
        ))}
      </div>
      <table className="wb-table wb-timing-table">
        <thead>
          <tr><th className="!w-28">{t("response.timing.col.phase")}</th><th className="!w-24">{t("response.timing.col.duration")}</th><th className="!w-1/4">{t("response.timing.col.percent")}</th><th>{t("response.timing.col.note")}</th></tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr key={row.key} className={row.merged ? "wb-timing-merged" : ""}>
              <td className="font-medium text-ink">{row.label}</td>
              <td className="font-mono">{row.merged ? "—" : formatDuration(row.ms)}</td>
              <td>
                <div className="wb-timing-track">
                  {!row.merged && (
                    <span
                      className={`wb-timing-bar phase-${row.key}`}
                      style={{ width: `${Math.min((row.ms / denominator) * 100, 100)}%` }}
                    />
                  )}
                </div>
              </td>
              <td className="!text-[10.5px]">{row.hint}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <div className="wb-timing-legend">
        {segments.map((segment) => (
          <span key={segment.key}>
            <i className={`phase-${segment.key}`} />{segment.label}
          </span>
        ))}
      </div>
      <p className="wb-timing-note">
        {t("response.timing.note")}
        {timings.reused ? " " + t("response.timing.reuseNote") : ""}
      </p>
    </div>
  );
}

/** Request / response in wire form, verbatim headers and body. */
export function RawView({
  response,
  side,
  onSide,
  onCopy,
}: {
  response: ResponseData;
  side: "request" | "response";
  onSide: (side: "request" | "response") => void;
  onCopy: (text: string) => void;
}) {
  const [copied, setCopied] = useState(false);
  const t = useT();
  const text = side === "request" ? response.rawRequest : response.rawResponse;
  const copyText = () => {
    onCopy(text ?? "");
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };
  return (
    <div className="wb-raw">
      <div className="wb-raw-bar">
        <div className="wb-segment wb-segment-xs">
          <button type="button" className={side === "request" ? "active" : ""} onClick={() => onSide("request")}>{t("response.raw.request")}</button>
          <button type="button" className={side === "response" ? "active" : ""} onClick={() => onSide("response")}>{t("response.raw.response")}</button>
        </div>
        <span className="text-[10px] text-ink-faint">
          {t("response.raw.note")}
        </span>
        <button
          type="button"
          className="wb-chip !ml-auto !h-7 !px-2.5 !text-[10px]"
          disabled={!text}
          onClick={copyText}
        >
          {copied ? <Check className="h-3 w-3" /> : <Copy className="h-3 w-3" />}
          {copied ? t("response.common.copied") : t("response.raw.copy")}
        </button>
      </div>
      {text === undefined ? (
        <div className="wb-empty">
          <Inbox className="h-8 w-8 opacity-50" />
          <p className="wb-empty-title">{t("response.raw.none.title")}</p>
          <p className="max-w-sm text-xs leading-relaxed">
            {t("response.raw.none.desc")}
          </p>
        </div>
      ) : (
        <pre className="wb-code-block !min-h-full">{text}</pre>
      )}
    </div>
  );
}
