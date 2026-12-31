/**
 * Hoppscotch-style shareable request links, implemented fully locally:
 * the request draft is JSON → UTF-8 → base64url and appended as a fragment,
 * so the payload never reaches a server (URL fragments are not sent in HTTP).
 *
 * `reqora://` is used for the copyable deep link; `decodeShareUrl` also
 * accepts http(s) URLs carrying the same fragment, so a link pasted into a
 * browser address bar can be imported by the desktop app.
 */
import type { RequestDraft } from "../types.ts";
import { emptyRequest, normalizeRequest } from "./defaults.ts";
import { redactSnapshot } from "./redact.ts";

export const SHARE_PARAM = "req";
const SHARE_PREFIX = "reqora://share/#";

function toBase64Url(bytes: Uint8Array): string {
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/g, "");
}

function fromBase64Url(text: string): Uint8Array {
  const base64 = text.replace(/-/g, "+").replace(/_/g, "/");
  const padded = base64 + "=".repeat((4 - (base64.length % 4)) % 4);
  const binary = atob(padded);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

/** Encode a request as a local-only share link. */
export function encodeShareUrl(request: RequestDraft): string {
  const minimal = {
    method: request.method,
    url: request.url,
    name: request.name,
    headers: (request.headers ?? []).filter((row) => row.key.trim() && row.enabled !== false),
    query: (request.query ?? []).filter((row) => row.key.trim() && row.enabled !== false),
    body: request.body,
    auth: request.auth,
    preScript: request.preScript,
    postScript: request.postScript,
  };
  // Share links are an outbound artifact: run the same unified redaction gate
  // as exports/uploads so credentials never leave the machine in a link.
  const payload = redactSnapshot(minimal) as typeof minimal;
  const bytes = new TextEncoder().encode(JSON.stringify(payload));
  return `${SHARE_PREFIX}${SHARE_PARAM}=${toBase64Url(bytes)}`;
}

export interface DecodedShare {
  request: RequestDraft;
  warnings: string[];
}

/** Decode a share link; throws a readable error for malformed input. */
export function decodeShareUrl(link: string): DecodedShare {
  const trimmed = link.trim();
  const fragmentIndex = trimmed.indexOf("#");
  const fragment = fragmentIndex >= 0 ? trimmed.slice(fragmentIndex + 1) : trimmed.replace(/^reqora:\/\/share\/\?/, "");
  const params = new URLSearchParams(fragment);
  const payload = params.get(SHARE_PARAM);
  if (!payload) throw new Error("分享链接缺少请求载荷（req 参数）");
  let parsed: Record<string, unknown>;
  try {
    const json = new TextDecoder().decode(fromBase64Url(payload));
    const value: unknown = JSON.parse(json);
    if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error("bad payload");
    parsed = value as Record<string, unknown>;
  } catch {
    throw new Error("分享链接已损坏，无法解析请求");
  }
  const request = normalizeRequest({
    ...emptyRequest(),
    name: typeof parsed.name === "string" ? parsed.name : "分享的请求",
    method: (typeof parsed.method === "string" ? parsed.method : "GET") as RequestDraft["method"],
    url: typeof parsed.url === "string" ? parsed.url : "",
    headers: Array.isArray(parsed.headers) ? parsed.headers : [],
    query: Array.isArray(parsed.query) ? parsed.query : [],
    body: (parsed.body ?? { type: "none" }) as RequestDraft["body"],
    auth: (parsed.auth ?? { type: "none" }) as RequestDraft["auth"],
    preScript: typeof parsed.preScript === "string" ? parsed.preScript : "",
    postScript: typeof parsed.postScript === "string" ? parsed.postScript : "",
  });
  const warnings: string[] = [];
  // Warn only when the incoming payload still carries something our unified
  // redaction gate would strip (legacy links / hand-crafted links). A link
  // produced by `encodeShareUrl` is already redacted and stays quiet.
  if (JSON.stringify(redactSnapshot(parsed)) !== JSON.stringify(parsed)) {
    warnings.push("链接内容可能含凭据；分享前请确认已脱敏。");
  }
  return { request, warnings };
}
