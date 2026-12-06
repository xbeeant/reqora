/**
 * Human-reviewable collection document (reqora.collection-doc.v1).
 *
 * Deterministic, redacted, and diff-friendly: the SQLite/CRDT workspace stays
 * the source of truth, while this Markdown artifact makes collection changes
 * readable in a pull request. It is intentionally one-way (render/check),
 * never an importer.
 */
import { redactAuth, redactFreeText } from "./redact.ts";
import type { KeyValue, RequestDraft, WorkspaceSnapshot } from "../types.ts";

export const COLLECTION_DOC_SCHEMA = "reqora.collection-doc.v1";
export const COLLECTION_DOC_FILE = "reqora.COLLECTIONS.md";

const SENSITIVE_NAME = /(token|secret|password|passwd|credential|api[-_]?key|authorization|cookie|session)/i;

export interface CollectionDocRequest {
  id: string;
  name: string;
  method: string;
  url: string;
}

export interface CollectionDocCollection {
  id: string;
  name: string;
  requests: CollectionDocRequest[];
}

export interface ParsedCollectionDoc {
  schema: string;
  collections: CollectionDocCollection[];
}

function stableBy<T extends { id: string; name: string }>(a: T, b: T): number {
  if (a.name !== b.name) return a.name < b.name ? -1 : 1;
  return a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
}

function maskedValue(row: KeyValue): string {
  const value = String(row.value ?? "");
  if (row.secret === true || SENSITIVE_NAME.test(String(row.key ?? ""))) return "<redacted>";
  return redactFreeText(value);
}

function rowsBlock(rows: readonly KeyValue[] | undefined): string[] {
  const list = (rows ?? []).filter((row) => row?.key);
  if (list.length === 0) return ["  - （无）"];
  return [...list]
    .sort((a, b) => a.key.localeCompare(b.key))
    .map((row) => `  - \`${redactFreeText(row.key)}\`: \`${maskedValue(row)}\``);
}

function bodyBlock(request: RequestDraft): string[] {
  const body = request.body ?? { type: "none" };
  if (body.type === "none") return ["  - 请求体: none"];
  if (body.type === "json" || body.type === "raw") {
    const text = redactFreeText(body.content ?? "").trim();
    return [
      `  - 请求体: ${body.type}`,
      "  ```text",
      ...(text ? text.split("\n").map((line) => `  ${line}`) : ["  （空）"]),
      "  ```",
    ];
  }
  if (body.type === "graphql") {
    return [
      "  - 请求体: graphql",
      "  ```text",
      ...String(redactFreeText(body.query ?? "")).split("\n").map((line) => `  ${line}`),
      "  ```",
    ];
  }
  if (body.type === "formUrlEncoded" || body.type === "formData") {
    return ["  - 请求体: " + body.type, ...rowsBlock(body.items as KeyValue[])];
  }
  return [`  - 请求体: ${body.type}（内容不进入文本镜像）`];
}

function scriptBlock(label: string, code: string | undefined): string[] {
  const text = redactFreeText(code ?? "").trim();
  if (!text) return [`  - ${label}: （无）`];
  return [`  - ${label}:`, "  ```js", ...text.split("\n").map((line) => `  ${line}`), "  ```"];
}

/** Render a deterministic, redacted Markdown view of every collection. */
export function renderCollectionDoc(snapshot: WorkspaceSnapshot): string {
  const collections = [...(snapshot.collections ?? [])].sort(stableBy);
  const envNames = [
    ...new Set(
      (snapshot.environments ?? []).flatMap((environment) =>
        (environment.variables ?? [])
          .map((row) => String(row.key ?? "").trim())
          .filter(Boolean)),
    ),
  ].sort();
  const requestCount = collections.reduce((sum, collection) => sum + (collection.items?.length ?? 0), 0);
  const lines = [
    `# Reqora 集合 · ${COLLECTION_DOC_SCHEMA}`,
    "",
    "> 本文件由 Reqora 从工作区快照生成：确定性、脱敏、可直接进 PR 评审。",
    "> SQLite / CRDT 工作区仍是唯一真相源；本文件只写不读。",
    "",
    `- 集合数: ${collections.length}`,
    `- 接口数: ${requestCount}`,
    `- 环境变量名: ${envNames.length > 0 ? envNames.join(", ") : "（无）"}`,
  ];

  for (const collection of collections) {
    lines.push("", `## 集合: ${collection.name} [${collection.id}]`);
    lines.push(`- 集合鉴权: \`${JSON.stringify(redactAuth(collection.auth))}\``);
    lines.push(...scriptBlock("集合前置脚本", collection.preScript));
    lines.push(...scriptBlock("集合后置脚本", collection.postScript));
    const folders = [...new Set((collection.folders ?? []).map((folder) => String(folder)))].sort();
    lines.push(`- 显式文件夹: ${folders.length > 0 ? folders.map((folder) => `\`${folder}\``).join(", ") : "（无）"}`);

    const requests = [...(collection.items ?? [])].sort(stableBy);
    for (const request of requests) {
      lines.push("", `### 接口: ${request.name} [${request.id}]`);
      lines.push(`- 文件夹: ${request.folder ? `\`${redactFreeText(request.folder)}\`` : "（无）"}`);
      lines.push(`- 协议: ${request.protocol ?? "http"}`);
      lines.push(`- 方法: ${request.method}`);
      lines.push(`- URL: \`${redactFreeText(request.url)}\``);
      if (request.description) lines.push(`- 描述: ${redactFreeText(request.description)}`);
      lines.push("- 请求头:", ...rowsBlock(request.headers));
      lines.push("- 查询参数:", ...rowsBlock(request.query));
      lines.push("- 路径变量:", ...rowsBlock(request.pathVariables));
      lines.push(...bodyBlock(request));
      lines.push(`- 鉴权: \`${JSON.stringify(redactAuth(request.auth))}\``);
      const assertions = request.assertions ?? [];
      lines.push(
        `- 断言: ${
          assertions.length > 0
            ? assertions
              .filter((item) => item.enabled !== false)
              .map((item) => `${item.source}.${item.path || "*"} ${item.op} ${redactFreeText(String(item.value ?? ""))}`)
              .join("; ")
            : "（无）"
        }`,
      );
      lines.push(...scriptBlock("前置脚本", request.preScript));
      lines.push(...scriptBlock("后置脚本", request.postScript));
    }
  }
  return `${lines.join("\n")}\n`;
}

/** Extract the reviewable identity lines from a generated collection doc. */
export function parseCollectionDoc(text: string): ParsedCollectionDoc {
  const collections: CollectionDocCollection[] = [];
  let currentCollection: CollectionDocCollection | null = null;
  let currentRequest: CollectionDocRequest | null = null;
  const schemaMatch = /^# Reqora 集合 · (\S+)$/m.exec(text);
  for (const raw of text.split(/\r?\n/)) {
    const collectionMatch = /^## 集合: (.+?) \[([^\]]+)\]$/.exec(raw);
    if (collectionMatch) {
      currentCollection = { id: collectionMatch[2], name: collectionMatch[1], requests: [] };
      collections.push(currentCollection);
      currentRequest = null;
      continue;
    }
    const requestMatch = /^### 接口: (.+?) \[([^\]]+)\]$/.exec(raw);
    if (requestMatch && currentCollection) {
      currentRequest = { id: requestMatch[2], name: requestMatch[1], method: "", url: "" };
      currentCollection.requests.push(currentRequest);
      continue;
    }
    if (!currentRequest) continue;
    const methodMatch = /^- 方法: (.+)$/.exec(raw);
    if (methodMatch) currentRequest.method = methodMatch[1].trim();
    const urlMatch = /^- URL: `(.+)`$/.exec(raw);
    if (urlMatch) currentRequest.url = urlMatch[1];
  }
  return { schema: schemaMatch?.[1] ?? "", collections };
}

/** Strict byte comparison for CI drift detection. */
export function compareCollectionDoc(snapshot: WorkspaceSnapshot, text: string): {
  ok: boolean;
  expected: string;
  reason?: string;
} {
  const expected = renderCollectionDoc(snapshot);
  if (expected === text) return { ok: true, expected };
  return { ok: false, expected, reason: "集合文档与当前工作区不一致" };
}
