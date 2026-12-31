/**
 * Local JWT inspection for the bearer-token editor.
 *
 * This only decodes the compact JWS/JWT representation. It never verifies the
 * signature, never talks to the network, and never exposes the token to logs.
 * All parsing is bounded so a pasted blob cannot freeze the editor.
 */

import { setOwn } from "./ownProperties.ts";

export type JwtStatus = "valid" | "expired" | "notYetValid" | "unknown" | "invalid";
export type JwtReason =
  | "empty"
  | "template"
  | "tooLong"
  | "shape"
  | "base64"
  | "json"
  | "signature";

export interface JwtInspection {
  ok: boolean;
  status: JwtStatus;
  reason?: JwtReason;
  header?: Record<string, unknown>;
  payload?: Record<string, unknown>;
  signatureBytes: number;
  /** Epoch milliseconds; null when the claim is absent or not numeric. */
  expiresAt: number | null;
  issuedAt: number | null;
  notBefore: number | null;
  warnings: string[];
}

const MAX_TOKEN_CHARS = 16_384;
const MAX_CLAIMS = 60;
const DEFAULT_SKEW_SECONDS = 60;

function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function decodeSegment(segment: string): string {
  const normalized = segment.replace(/-/g, "+").replace(/_/g, "/");
  const padded = normalized + "=".repeat((4 - (normalized.length % 4)) % 4);
  const binary = globalThis.atob(padded);
  const bytes = Uint8Array.from(binary, (char) => char.charCodeAt(0));
  return new TextDecoder().decode(bytes);
}

function numberClaim(value: unknown): number | null {
  if (typeof value !== "number" && typeof value !== "string") return null;
  const raw = typeof value === "string" ? Number(value) : value;
  if (!Number.isFinite(raw) || raw <= 0) return null;
  // JWT numeric dates are seconds since epoch; tolerate already-ms values.
  return raw < 1e12 ? raw * 1000 : raw;
}

function limitedRecord(value: unknown): Record<string, unknown> | null {
  if (!isRecord(value)) return null;
  const entries = Object.entries(value);
  const out: Record<string, unknown> = {};
  for (const [key, child] of entries.slice(0, MAX_CLAIMS)) setOwn(out, key, child);
  return out;
}

/**
 * Decode a literal JWT. `now` / `skewSeconds` are injectable for tests; the UI
 * uses the defaults with a one-minute clock-skew allowance.
 */
export function inspectJwt(
  token: string,
  now = Date.now(),
  skewSeconds = DEFAULT_SKEW_SECONDS,
): JwtInspection {
  const empty: JwtInspection = {
    ok: false,
    status: "unknown",
    signatureBytes: 0,
    expiresAt: null,
    issuedAt: null,
    notBefore: null,
    warnings: [],
  };
  const raw = (token ?? "").trim();
  if (!raw) return { ...empty, reason: "empty" };
  if (raw.includes("{{") || raw.includes("}}")) return { ...empty, reason: "template" };
  if (raw.length > MAX_TOKEN_CHARS) return { ...empty, reason: "tooLong" };

  const parts = raw.split(".");
  // `alg: none` compact tokens legitimately end with an empty signature, so
  // only the two JSON segments must be non-empty here.
  if (parts.length !== 3 || !parts[0] || !parts[1]) {
    return { ...empty, reason: "shape" };
  }
  const [headerPart, payloadPart, signaturePart] = parts as [string, string, string];
  if (signaturePart.length % 4 === 1) return { ...empty, reason: "base64" };
  let header: Record<string, unknown> | null = null;
  let payload: Record<string, unknown> | null = null;
  try {
    header = limitedRecord(JSON.parse(decodeSegment(headerPart)));
    payload = limitedRecord(JSON.parse(decodeSegment(payloadPart)));
  } catch {
    return { ...empty, reason: "json" };
  }
  if (!header || !payload) return { ...empty, reason: "json" };

  const warnings: string[] = [];
  const signatureBytes = Math.floor((signaturePart.length * 3) / 4);
  if (signatureBytes === 0) warnings.push("alg=none or empty signature");
  const expiresAt = numberClaim(payload.exp);
  const issuedAt = numberClaim(payload.iat);
  const notBefore = numberClaim(payload.nbf);
  const skewMs = Math.max(0, skewSeconds) * 1000;

  let status: JwtStatus = "unknown";
  if (notBefore !== null && now < notBefore - skewMs) status = "notYetValid";
  else if (issuedAt !== null && now < issuedAt - skewMs) status = "notYetValid";
  else if (expiresAt !== null) status = now > expiresAt + skewMs ? "expired" : "valid";

  return {
    ok: true,
    status,
    header,
    payload,
    signatureBytes,
    expiresAt,
    issuedAt,
    notBefore,
    warnings,
  };
}
