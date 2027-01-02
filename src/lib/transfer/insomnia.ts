/**
 * Insomnia 导入：v4（`__export_format: 4` / `resources[]`）与 v5
 * （`collection.insomnia.rest/5.0` / `collection[]`）。
 *
 * 上游 Yaak 在 Insomnia 导入上反复出过的问题，这里从一开始就规避：
 * - #290 / #291：v4、v5 的 `parameters` 都要导入；变量/标签转换必须覆盖 URL、
 *   header、query、body、form、auth、环境等**所有**字符串（递归一次完成）。
 * - #507：XML、`+json`、未知文本 body 不能静默丢弃，要保留原 Content-Type；
 *   v4 与 v5 共用同一份 body/header 映射，不做两份实现。
 * - #693 / #712：Nunjucks 标签不能原样当文本悄悄发出去；只做精确等价转换，
 *   其余保留并在 warnings 里显式列明。GraphQL envelope 拆成可发送的
 *   query/variables，variables 保留原始 JSON 类型，Content-Type 固定为
 *   application/json；v4 的 request 允许没有 authentication。
 * - feedback「大集合卡死」「zip 一直 loading」：单次线性解析、明确体积上限与
 *   zip 中文错误，不把大文件/压缩包丢给 cURL 解析器空转。
 */
import type {
  AuthSpec,
  BodySpec,
  Environment,
  FormPart,
  HttpMethod,
  KeyValue,
  RequestDraft,
} from "../../types.ts";
import { HTTP_METHODS } from "../../types.ts";
import { setOwn } from "../ownProperties.ts";
import type { ImportResult } from "./shared.ts";
import {
  asArray,
  asRecord,
  asString,
  newDraft,
  row,
} from "./shared.ts";
import { parseMinimalYaml } from "./yaml.ts";

const INSOMNIA_MAX_CHARS = 20 * 1024 * 1024;

/** 输入级问题：返回中文原因，调用方应直接拒绝而不是继续解析。 */
export function insomniaInputError(content: string): string | null {
  if (content.length > INSOMNIA_MAX_CHARS) {
    return `导入内容过大（约 ${Math.round(content.length / 1024 / 1024)} MB）；请在 Insomnia 中按 workspace 分批导出后分别导入`;
  }
  if (content.startsWith("PK\u0003\u0004") || content.trimStart().startsWith("PK\u0003\u0004")) {
    return "检测到 ZIP 压缩包；请解压后选择单个 workspace 的 .json / .yaml 导出文件（多 workspace 的 zip 暂不支持）";
  }
  return null;
}

const INSOMNIA_BRACKET_VAR = /\{\{\s*_\s*\[\s*['"]([^'"]+)['"]\s*\]\s*\}\}/g;
const INSOMNIA_DOT_VAR = /\{\{\s*_\s*\.\s*([^{}]+?)\s*\}\}/g;
const INSOMNIA_PLAIN_VAR = /\{\{\s*(?!\$)([^{}]+?)\s*\}\}/g;
const INSOMNIA_UUID_TAG = /\{%\s*uuid\s*(?:['"]v4['"])?\s*%\}/gi;
const INSOMNIA_LEGACY_TIMESTAMP = /\{%\s*timestamp\s*%\}/gi;
const INSOMNIA_NOW_TAG = /\{%\s*now\s*(?:,\s*)?(?:['"]([^'"]+)['"])?\s*%\}/gi;
const INSOMNIA_ANY_TAG = /\{%\s*([A-Za-z0-9_]+)[^%]*?%\}/g;

/** 把 Insomnia 的 Nunjucks 变量/标签转成 Reqora 可执行或至少**可见**的写法。 */
function normalizeInsomniaText(input: string, unsupported: Set<string>): string {
  let out = input
    .replace(INSOMNIA_BRACKET_VAR, (_m, name: string) => `{{${name.trim()}}}`)
    .replace(INSOMNIA_DOT_VAR, (_m, name: string) => `{{${name.trim()}}}`)
    .replace(INSOMNIA_PLAIN_VAR, (_m, name: string) => `{{${name.trim()}}}`)
    .replace(INSOMNIA_UUID_TAG, "{{$guid}}")
    .replace(INSOMNIA_LEGACY_TIMESTAMP, "{{$timestampMs}}");
  // 只转换语义完全一致的 now 参数；custom 格式 token 与 Reqora 不兼容，保留并告警。
  out = out.replace(INSOMNIA_NOW_TAG, (whole, format: string | undefined) => {
    const kind = (format ?? "iso-8601").toLowerCase();
    if (kind === "unix" || kind === "seconds" || kind === "s") return "{{$timestamp}}";
    if (kind === "millis" || kind === "ms") return "{{$timestampMs}}";
    if (kind === "iso-8601") return "{{$isoDate}}";
    return whole;
  });
  // 其余标签一律保留原文并登记，绝不静默当成普通文本发送（#712 的核心教训）。
  return out.replace(INSOMNIA_ANY_TAG, (whole, tag: string) => {
    unsupported.add(tag.toLowerCase());
    return whole;
  });
}

/** #291：递归覆盖结果里的每一个字符串，而不是只处理 URL/body。 */
function normalizeInsomniaStrings<T>(value: T, unsupported: Set<string>): T {
  if (typeof value === "string") return normalizeInsomniaText(value, unsupported) as unknown as T;
  if (Array.isArray(value)) {
    return value.map((item) => normalizeInsomniaStrings(item, unsupported)) as unknown as T;
  }
  if (value !== null && typeof value === "object") {
    const out: Record<string, unknown> = {};
    for (const [key, child] of Object.entries(value as Record<string, unknown>)) {
      setOwn(out, key, normalizeInsomniaStrings(child, unsupported));
    }
    return out as unknown as T;
  }
  return value;
}

/** headers / parameters 共用：`disabled` 是 Insomnia 的禁用标记。 */
function insomniaRows(entries: unknown): KeyValue[] {
  const out: KeyValue[] = [];
  for (const entry of asArray(entries)) {
    const rec = asRecord(entry);
    if (!rec) continue;
    const key = asString(rec.name ?? rec.key);
    const value = asString(rec.value);
    if (key.trim() === "" && value.trim() === "") continue;
    out.push(row(key, value, rec.disabled !== true && rec.enabled !== false));
  }
  return out;
}

/** 表单行：文件名只作标记，导出的 JSON 不含文件内容，必须显式提示。 */
function insomniaFormParts(entries: unknown, warnings: string[]): FormPart[] {
  const parts: FormPart[] = [];
  for (const entry of asArray(entries)) {
    const rec = asRecord(entry);
    if (!rec) continue;
    const key = asString(rec.name ?? rec.key);
    if (key.trim() === "") continue;
    const fileName = asString(rec.fileName ?? rec.file);
    const base = row(key, asString(rec.value), rec.disabled !== true && rec.enabled !== false);
    parts.push({ ...base, file: fileName !== "", fileName } as FormPart);
    if (fileName !== "") {
      warnings.push(`表单字段「${key}」引用了本地文件「${fileName}」，导出不含其内容，导入后请重新选择文件`);
    }
  }
  return parts;
}

/** 扫描顶层成员，值保留原始文本（含模板标签），不做 JSON 解析。 */
function insomniaTopLevelMembers(text: string): Map<string, string> | null {
  const s = text.trim();
  if (!s.startsWith("{")) return null;
  const out = new Map<string, string>();
  let i = 1;
  while (i < s.length) {
    while (i < s.length && /[\s,]/.test(s[i])) i++;
    if (s[i] === "}") return out;
    if (s[i] !== '"') return null;
    const keyEnd = insomniaScanString(s, i);
    if (keyEnd === null) return null;
    let key: unknown;
    try {
      key = JSON.parse(s.slice(i, keyEnd));
    } catch {
      return null;
    }
    if (typeof key !== "string") return null;
    i = keyEnd;
    while (i < s.length && /\s/.test(s[i])) i++;
    if (s[i] !== ":") return null;
    i++;
    while (i < s.length && /\s/.test(s[i])) i++;
    const valueEnd = insomniaScanValue(s, i);
    if (valueEnd === null) return null;
    out.set(key, s.slice(i, valueEnd).trim());
    i = valueEnd;
  }
  return null;
}

function insomniaScanString(s: string, start: number): number | null {
  if (s[start] !== '"') return null;
  for (let i = start + 1; i < s.length; i++) {
    if (s[i] === "\\") i++;
    else if (s[i] === '"') return i + 1;
  }
  return null;
}

function insomniaScanValue(s: string, start: number): number | null {
  let depth = 0;
  for (let i = start; i < s.length; i++) {
    const c = s[i];
    if (c === '"') {
      const end = insomniaScanString(s, i);
      if (end === null) return null;
      i = end - 1;
      if (depth === 0) return i + 1;
    } else if (c === "{" || c === "[") {
      depth++;
    } else if (c === "}" || c === "]") {
      if (depth === 0) return i;
      depth--;
      if (depth === 0) return i + 1;
    } else if (depth === 0 && c === ",") {
      return i;
    }
  }
  return null;
}

/**
 * GraphQL envelope：合法 JSON 走结构化拆分，含模板标签的非法 JSON 走原始文本
 * 提取。**variables 绝不逐字段类型改写**（数字/布尔/数组保持原样），这是
 * 上游 #693 review 指出的 P1 问题。
 */
function insomniaGraphQLEnvelope(text: string, warnings: string[]): { query: string; variables: string } {
  try {
    const parsed = asRecord(JSON.parse(text));
    if (parsed && typeof parsed.query === "string") {
      if (typeof parsed.operationName === "string" && parsed.operationName.trim() !== "") {
        warnings.push(`GraphQL operationName「${parsed.operationName}」暂不支持，已省略`);
      }
      const variables = parsed.variables;
      return {
        query: parsed.query,
        variables:
          typeof variables === "string"
            ? variables
            : variables === null || variables === undefined
              ? ""
              : JSON.stringify(variables, null, 2),
      };
    }
  } catch {
    // envelope 里写了模板标签，不是合法 JSON：按原始文本恢复各成员。
  }
  const members = insomniaTopLevelMembers(text);
  if (members) {
    const rawQuery = members.get("query");
    if (rawQuery && rawQuery.startsWith('"')) {
      try {
        const query: unknown = JSON.parse(rawQuery);
        if (typeof query === "string") {
          if (members.has("operationName")) {
            warnings.push("含模板标签的 GraphQL envelope 中的 operationName 暂不支持，已省略");
          }
          const variables = members.get("variables") ?? "";
          return { query, variables: variables === "null" ? "" : variables };
        }
      } catch {
        // 落到整体保留
      }
    }
  }
  warnings.push("GraphQL 请求体含模板标签且无法拆分 envelope，已整体保留为 query，请手动检查 variables");
  return { query: text, variables: "" };
}

/** v4 / v5 共用的 body 映射（#507）：MIME 归类，未知文本一律保留为 raw。 */
function insomniaBody(raw: unknown, warnings: string[]): { body: BodySpec; contentType: string | null } {
  const rec = asRecord(raw);
  if (!rec) return { body: { type: "none" }, contentType: null };
  const mime = asString(rec.mimeType).trim();
  const normalized = mime.split(";")[0].trim().toLowerCase();
  const text = typeof rec.text === "string" ? rec.text : "";
  const params = rec.params;

  if (normalized === "application/octet-stream" || normalized === "") {
    const fileName = asString(rec.fileName ?? rec.name);
    if (fileName !== "") {
      warnings.push(`请求体引用本地文件「${fileName}」，导出不含其内容，导入后请重新选择文件`);
    }
    return {
      body: text ? { type: "raw", content: text, contentType: mime || "application/octet-stream" } : { type: "none" },
      contentType: mime || null,
    };
  }
  if (normalized === "application/x-www-form-urlencoded") {
    return { body: { type: "formUrlEncoded", items: insomniaFormParts(params, warnings) }, contentType: mime };
  }
  if (normalized === "multipart/form-data") {
    return { body: { type: "formData", items: insomniaFormParts(params, warnings) }, contentType: mime };
  }
  if (normalized === "application/graphql") {
    const envelope = insomniaGraphQLEnvelope(text, warnings);
    // Insomnia 用 application/graphql 作编辑器标记，实际发送的是 JSON envelope。
    return { body: { type: "graphql", query: envelope.query, variables: envelope.variables }, contentType: "application/json" };
  }
  if (normalized === "application/json" || normalized.endsWith("+json")) {
    return { body: { type: "json", content: text }, contentType: mime };
  }
  // text/xml、application/xml、*+xml 以及任何其它文本都保留（#507）。
  return { body: { type: "raw", content: text, contentType: mime }, contentType: mime };
}

/** 只映射精确等价的鉴权；其它类型显式告警，绝不假装已导入。 */
function insomniaAuth(raw: unknown, fallback: AuthSpec | null, warnings: string[]): AuthSpec {
  const rec = asRecord(raw);
  if (!rec) return fallback ?? { type: "none" };
  if (rec.disabled === true || rec.enabled === false) return fallback ?? { type: "none" };
  const type = asString(rec.type).toLowerCase();
  if (type === "" || type === "none") return fallback ?? { type: "none" };
  if (type === "bearer") return { type: "bearer", token: asString(rec.token) };
  if (type === "basic") return { type: "basic", username: asString(rec.username), password: asString(rec.password) };
  if (type === "digest") return { type: "digest", username: asString(rec.username), password: asString(rec.password) };
  if (type === "apikey" || type === "api_key" || type === "api-key") {
    const addTo = asString(rec.addTo ?? rec.location).toLowerCase();
    return {
      type: "apiKey",
      key: asString(rec.key),
      value: asString(rec.value),
      location: addTo === "query" ? "query" : "header",
    };
  }
  warnings.push(`鉴权类型「${type}」在 Reqora 中没有等价实现，已按无鉴权导入`);
  return { type: "none" };
}

interface InsomniaContext {
  warnings: string[];
  items: RequestDraft[];
}

function insomniaSortKey(rec: Record<string, unknown>): number {
  const meta = asRecord(rec.meta);
  const value = rec.metaSortKey ?? meta?.sortKey;
  return typeof value === "number" && Number.isFinite(value) ? value : 0;
}

/**
 * 拆 URL 自带的 query。这里**不做** decodeURIComponent：Insomnia 的 URL 里常写
 * `{% ... %}` 标签（内含 `%`），通用解析会把它当百分号编码而抛错/改写，
 * 属于上游 #712 那类「导入后静默变值」问题。保持原始文本，交给模板层处理。
 */
function insomniaUrlPairs(raw: string): KeyValue[] {
  const out: KeyValue[] = [];
  for (const part of raw.split("&")) {
    if (part === "") continue;
    const at = part.indexOf("=");
    out.push(row(at === -1 ? part : part.slice(0, at), at === -1 ? "" : part.slice(at + 1)));
  }
  return out;
}

/** 单个请求（v4 / v5 完全共用，避免两份实现漂移）。 */
function insomniaRequest(
  rec: Record<string, unknown>,
  folderPath: string,
  fallbackAuth: AuthSpec | null,
  ctx: InsomniaContext,
): RequestDraft {
  const meta = asRecord(rec.meta);
  const rawUrl = asString(rec.url);
  const qIdx = rawUrl.indexOf("?");
  const url = qIdx >= 0 ? rawUrl.slice(0, qIdx) : rawUrl;
  // #290：URL 自带的 query 与独立的 parameters 都要导入。
  const query: KeyValue[] = [
    ...(qIdx >= 0 ? insomniaUrlPairs(rawUrl.slice(qIdx + 1)) : []),
    ...insomniaRows(rec.parameters ?? rec.query),
  ];
  const headers = insomniaRows(rec.headers);
  const { body, contentType } = insomniaBody(rec.body, ctx.warnings);
  // #693 review P1：body 有 MIME 且请求没显式声明时补 Content-Type；
  // GraphQL 必须声明 application/json（发送的是 JSON envelope）。
  if (contentType && !headers.some((item) => item.key.toLowerCase() === "content-type")) {
    headers.unshift(row("Content-Type", contentType));
  }
  const methodRaw = (asString(rec.method) || "GET").toUpperCase();
  const method: HttpMethod = (HTTP_METHODS as readonly string[]).includes(methodRaw)
    ? (methodRaw as HttpMethod)
    : "GET";
  return newDraft({
    name: asString(rec.name) || asString(meta?.name) || "未命名请求",
    description: asString(rec.description) || asString(meta?.description) || "",
    folder: folderPath,
    method,
    url,
    headers,
    query,
    body,
    // #693：v4 的 request 可以完全没有 authentication，缺省回退到文件夹级鉴权。
    auth: insomniaAuth(rec.authentication ?? rec.auth, fallbackAuth, ctx.warnings),
  });
}

function insomniaEnvironments(entries: unknown[], defaultName: string): Omit<Environment, "id">[] {
  const out: Omit<Environment, "id">[] = [];
  for (const entry of entries) {
    const rec = asRecord(entry);
    if (!rec) continue;
    const meta = asRecord(rec.meta);
    const data = asRecord(rec.data ?? rec.environment ?? rec.variables);
    if (!data) continue;
    const privateEnv = rec.isPrivate === true || rec.private === true;
    const variables: KeyValue[] = [];
    for (const [key, value] of Object.entries(data)) {
      if (key.trim() === "") continue;
      const item = row(key, typeof value === "string" ? value : JSON.stringify(value), true);
      if (privateEnv) (item as KeyValue & { secret?: boolean }).secret = true;
      variables.push(item);
    }
    if (variables.length > 0) {
      out.push({ name: asString(rec.name) || asString(meta?.name) || defaultName, variables });
    }
  }
  return out;
}

export function isInsomniaV4(root: Record<string, unknown>): boolean {
  return (
    Array.isArray(root.resources) ||
    asString(root._type) === "export" ||
    asString(root.__export_format).startsWith("4")
  );
}

export function isInsomniaV5(root: Record<string, unknown>): boolean {
  const type = asString(root.type);
  return (
    type.startsWith("collection.insomnia.rest/5") ||
    (type.startsWith("collection.insomnia.rest") && Array.isArray(root.collection))
  );
}

/** v4：resources[] 扁平表，用 Map 建索引，parent 链带缓存与环保护。 */
function insomniaV4(root: Record<string, unknown>, ctx: InsomniaContext): ImportResult {
  const resources = asArray(root.resources)
    .map(asRecord)
    .filter((item): item is Record<string, unknown> => item !== null);
  const byId = new Map<string, Record<string, unknown>>();
  for (const item of resources) {
    const id = asString(item._id);
    if (id !== "") byId.set(id, item);
  }
  const workspace = resources.find((item) => asString(item._type) === "workspace");
  const name = asString(workspace?.name) || "导入的 Insomnia 集合";

  const pathCache = new Map<string, string>();
  const authCache = new Map<string, AuthSpec | null>();
  const pathOf = (id: string): string => {
    const cached = pathCache.get(id);
    if (cached !== undefined) return cached;
    const chain: string[] = [];
    const seen = new Set<string>();
    let cursor = id;
    while (cursor !== "" && byId.has(cursor) && !seen.has(cursor)) {
      seen.add(cursor);
      const node = byId.get(cursor)!;
      if (asString(node._type) === "request_group") {
        chain.unshift(asString(node.name) || "未命名分组");
      }
      cursor = asString(node.parentId);
    }
    const path = chain.join("/");
    pathCache.set(id, path);
    return path;
  };
  const authOf = (id: string): AuthSpec | null => {
    if (authCache.has(id)) return authCache.get(id)!;
    const seen = new Set<string>();
    let cursor = id;
    let found: AuthSpec | null = null;
    while (cursor !== "" && byId.has(cursor) && !seen.has(cursor)) {
      seen.add(cursor);
      const node = byId.get(cursor)!;
      const declared = asRecord(node.authentication);
      if (declared) {
        const parsed = insomniaAuth(declared, null, ctx.warnings);
        if (parsed.type !== "none") {
          found = parsed;
          break;
        }
      }
      cursor = asString(node.parentId);
    }
    authCache.set(id, found);
    return found;
  };

  const requests = resources
    .filter((item) => asString(item._type) === "request")
    .sort((a, b) => insomniaSortKey(a) - insomniaSortKey(b));
  for (const item of requests) {
    const parentId = asString(item.parentId);
    ctx.items.push(insomniaRequest(item, pathOf(parentId), authOf(parentId), ctx));
  }

  const environments = insomniaEnvironments(
    resources.filter((item) => asString(item._type) === "environment"),
    `${name} 变量`,
  );
  // v4 的文件夹级变量放在 request_group.environment 里，合并成一份环境。
  const folderVars: KeyValue[] = [];
  for (const item of resources) {
    if (asString(item._type) !== "request_group") continue;
    const data = asRecord(item.environment);
    if (!data) continue;
    for (const [key, value] of Object.entries(data)) {
      if (key.trim() === "") continue;
      const next = row(key, typeof value === "string" ? value : JSON.stringify(value), true);
      const at = folderVars.findIndex((existing) => existing.key === key);
      if (at >= 0) folderVars[at] = next;
      else folderVars.push(next);
    }
  }
  if (folderVars.length > 0) environments.push({ name: `${name} 文件夹变量`, variables: folderVars });
  return { collections: [{ name, items: ctx.items }], environments, warnings: ctx.warnings };
}

/** v5：层级 collection[]，folder 的鉴权与路径向下继承。 */
function insomniaV5(root: Record<string, unknown>, ctx: InsomniaContext): ImportResult {
  const meta = asRecord(root.meta);
  const name = asString(root.name) || asString(meta?.name) || "导入的 Insomnia 集合";
  const walk = (entries: unknown[], folderPath: string, fallbackAuth: AuthSpec | null): void => {
    const sorted = entries
      .map(asRecord)
      .filter((item): item is Record<string, unknown> => item !== null)
      .sort((a, b) => insomniaSortKey(a) - insomniaSortKey(b));
    for (const item of sorted) {
      const itemMeta = asRecord(item.meta);
      const itemName = asString(item.name) || asString(itemMeta?.name) || "未命名";
      const type = asString(item.type).toLowerCase();
      const declared = insomniaAuth(item.authentication ?? item.auth, fallbackAuth, ctx.warnings);
      const children = item.children ?? item.collection ?? item.items;
      if (type === "folder" || Array.isArray(children)) {
        walk(asArray(children), folderPath ? `${folderPath}/${itemName}` : itemName, declared);
        continue;
      }
      if (type === "request" || type === "http_request" || asString(item.url) !== "") {
        ctx.items.push(insomniaRequest(item, folderPath, fallbackAuth, ctx));
      } else {
        ctx.warnings.push(`暂不支持的 Insomnia 资源类型「${type || "未知"}」（${itemName}），已跳过`);
      }
    }
  };
  walk(asArray(root.collection ?? root.collections ?? root.items), "", null);
  const envEntries = [
    ...asArray(root.environments),
    ...(asRecord(root.environment) ? [root.environment] : []),
  ];
  const environments = insomniaEnvironments(envEntries, `${name} 变量`);
  return { collections: [{ name, items: ctx.items }], environments, warnings: ctx.warnings };
}

/**
 * 解析 Insomnia 导出（JSON 优先，YAML 尽力而为）。返回与其它 importer 相同的
 * ImportResult；所有字符串在返回前统一做一次模板转换（#291）。
 */
export function importInsomnia(content: string): ImportResult {
  const inputError = insomniaInputError(content);
  if (inputError) throw new Error(inputError);
  let parsed: unknown;
  try {
    parsed = JSON.parse(content.trim());
  } catch {
    try {
      parsed = parseMinimalYaml(content);
    } catch {
      throw new Error("无法解析 Insomnia 导出：内容不是合法 JSON / YAML，建议在 Insomnia 中导出为 JSON 后重试");
    }
  }
  const root = asRecord(parsed);
  if (!root) throw new Error("无法解析 Insomnia 导出：根节点不是对象");

  const ctx: InsomniaContext = { warnings: [], items: [] };
  let result: ImportResult;
  if (isInsomniaV5(root)) result = insomniaV5(root, ctx);
  else if (isInsomniaV4(root)) result = insomniaV4(root, ctx);
  else {
    throw new Error("无法识别 Insomnia 导出格式：既不是 v4（resources[]）也不是 v5（collection[]）；如为多 workspace 导出，请逐个 workspace 导出");
  }

  const unsupported = new Set<string>();
  const converted = normalizeInsomniaStrings(
    { collections: result.collections, environments: result.environments },
    unsupported,
  );
  const warnings = [...new Set(result.warnings)];
  if (unsupported.size > 0) {
    warnings.push(
      `以下 Insomnia 模板标签在 Reqora 中没有等价实现，已原样保留（发送请求前请手动替换）：` +
        [...unsupported].map((tag) => `{% ${tag} %}`).join("、"),
    );
  }
  if (result.collections.every((collection) => collection.items.length === 0)) {
    warnings.push("没有找到可导入的 HTTP 请求");
  }
  warnings.push(
    "重复导入：请在导入对话框选择已有集合作为目标，同一文件夹内方法+URL 相同的接口会被覆盖更新；若选择「新建集合」，每次都会创建一份新集合",
  );
  return {
    collections: converted.collections,
    environments: converted.environments,
    warnings,
  };
}
