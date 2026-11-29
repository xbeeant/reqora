import type { BodySpec, KeyValue, StreamMode } from "../../types";

export type EditorTab =
  | "params"
  | "headers"
  | "body"
  | "auth"
  | "pre"
  | "post"
  | "assertions"
  | "settings";

export type BulkTarget = "query" | "headers" | "formUrlEncoded" | "formData";

export const BULK_TITLES: Record<BulkTarget, string> = {
  query: "request.editor.bulk.query",
  headers: "request.editor.bulk.headers",
  formUrlEncoded: "request.editor.bulk.formUrlEncoded",
  formData: "request.editor.bulk.formData",
};

export const BODY_TYPES: { value: BodySpec["type"]; label: string }[] = [
  { value: "none", label: "none" },
  { value: "json", label: "JSON" },
  { value: "raw", label: "Raw" },
  { value: "formUrlEncoded", label: "x-www-form-urlencoded" },
  { value: "formData", label: "form-data" },
  { value: "binary", label: "Binary" },
  { value: "graphql", label: "GraphQL" },
];

export const LABEL_CLASS = "wb-label";

export const enabledCount = (items: KeyValue[]) =>
  items.filter((item) => item.enabled && item.key.trim()).length;

export const STREAM_MODES: { value: StreamMode; labelKey: string; hintKey: string }[] = [
  {
    value: "auto",
    labelKey: "request.editor.stream.auto",
    hintKey: "request.editor.stream.auto.hint",
  },
  {
    value: "on",
    labelKey: "request.editor.stream.on",
    hintKey: "request.editor.stream.on.hint",
  },
  {
    value: "off",
    labelKey: "request.editor.stream.off",
    hintKey: "request.editor.stream.off.hint",
  },
];

export const HTTP_VERSIONS: { value: "auto" | "http1" | "http2" | "http3"; labelKey?: string; label?: string }[] = [
  { value: "auto", labelKey: "request.editor.httpVersion.auto" },
  { value: "http1", label: "HTTP/1.1" },
  { value: "http2", label: "HTTP/2" },
  { value: "http3", label: "HTTP/3" },
];

export const OAUTH_GRANTS: { value: string; labelKey: string }[] = [
  { value: "authorizationCode", labelKey: "request.editor.oauth.grant.authorizationCode" },
  { value: "clientCredentials", labelKey: "request.editor.oauth.grant.clientCredentials" },
  { value: "password", labelKey: "request.editor.oauth.grant.password" },
  { value: "implicit", labelKey: "request.editor.oauth.grant.implicit" },
];

export const OAUTH_CLIENT_AUTH: { value: string; labelKey: string }[] = [
  { value: "body", labelKey: "request.editor.oauth.clientAuth.body" },
  { value: "basic", labelKey: "request.editor.oauth.clientAuth.basic" },
];

export const MIN_TLS_VERSIONS: { value: string; label: string }[] = [
  { value: "1.2", label: "TLS 1.2" },
  { value: "1.3", label: "TLS 1.3" },
];

// 这三类鉴权的字段与 types.ts 中的 AuthSpec 变体一一对应。用宽松的本地
// 接口描述，避免与具体类型签名强耦合；写回时统一断言。
export interface OAuth2Draft {
  type: "oauth2";
  grant: string;
  clientAuth: string;
  authUrl: string;
  tokenUrl: string;
  clientId: string;
  clientSecret: string;
  scope: string;
  audience: string;
  redirectUri: string;
  tokenPrefix: string;
  username: string;
  password: string;
  code: string;
  codeVerifier: string;
  state: string;
  pkce: boolean;
  accessToken: string;
  refreshToken: string;
  tokenType: string;
  expiresAt: number | string | null;
  [key: string]: unknown;
}

export interface AwsSigV4Draft {
  type: "awsSigV4";
  accessKeyId: string;
  secretAccessKey: string;
  sessionToken: string;
  region: string;
  service: string;
  expiresIn: number;
  signQuery: boolean;
  unsignedPayload: boolean;
  [key: string]: unknown;
}

export interface MtlsDraft {
  type: "mtls";
  certPem: string;
  keyPem: string;
  caPem: string;
  passphrase: string;
  minTlsVersion: string;
  serverName: string;
  p12Base64: string;
  [key: string]: unknown;
}

export type FieldChange<T> = (patch: Partial<T>) => void;
