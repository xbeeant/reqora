/**
 * 自包含导入/导出转换库的共享工具：统一结果类型、基础小工具与 Postman 变量写法归一化。
 *
 * 本模块不依赖 transfer/ 下其它模块，所有 importer / exporter 都可安全引用，
 * 避免循环依赖。
 */
import type {
  Collection,
  DataModel,
  Environment,
  KeyValue,
  RequestDoc,
  RequestDraft,
} from "../../types.ts";
import { uid } from "../id.ts";
import { emptyDoc } from "../docDefaults.ts";
import { DYNAMIC_VARIABLES } from "../dynamic.ts";
import { setOwn } from "../ownProperties.ts";
import type { TestAssetsDocument } from "../testAssets.ts";

/** 统一的导入结果：集合/环境均不带 id（由调用方生成），warnings 为中文提示。 */
export interface ImportResult {
  collections: Omit<Collection, "id">[];
  environments: Omit<Environment, "id">[];
  warnings: string[];
  /** T2.1：原生测试资产导入时的只读附加载荷；既有导入器不填。 */
  testAssets?: TestAssetsDocument;
  /**
   * OpenAPI contract schemas become workspace data models. IDs are generated
   * here because response examples bind to them by `modelId`.
   */
  dataModels?: DataModel[];
}

// ------------------------------------------------------------ 小工具 ----

export function isBlank(v: unknown): boolean {
  return v === null || v === undefined || (typeof v === "string" && v.trim() === "");
}

export function asRecord(v: unknown): Record<string, unknown> | null {
  return v !== null && typeof v === "object" && !Array.isArray(v)
    ? (v as Record<string, unknown>)
    : null;
}

export function asArray(v: unknown): unknown[] {
  return Array.isArray(v) ? v : [];
}

export function asString(v: unknown): string {
  if (typeof v === "string") return v;
  if (typeof v === "number" || typeof v === "boolean") return String(v);
  return "";
}

/** Postman 的 description 可能是字符串，也可能是 { content } 对象。 */
export function postmanDescription(v: unknown): string {
  if (typeof v === "string") return v;
  const rec = asRecord(v);
  return rec && typeof rec.content === "string" ? rec.content : "";
}

export function row(key: string, value: string, enabled = true): KeyValue {
  return { id: uid(), key, value, enabled };
}

/** 组装一份完整的 RequestDraft（不产生占位空行，字段全部显式给出）。 */
export function newDraft(partial: Partial<RequestDraft> & { name: string }): RequestDraft {
  return {
    id: uid(),
    name: partial.name,
    description: partial.description ?? "",
    folder: partial.folder ?? "",
    method: partial.method ?? "GET",
    url: partial.url ?? "",
    headers: partial.headers ?? [],
    query: partial.query ?? [],
    body: partial.body ?? { type: "none" },
    auth: partial.auth ?? { type: "none" },
    doc: partial.doc,
    updatedAt: 0,
  };
}

/** 与 docDefaults.emptyDoc 同一份空文档模板，避免两处实现漂移。 */
export function baseDoc(): RequestDoc {
  return emptyDoc();
}

/** 安全地 decodeURIComponent，失败时原样返回。 */
export function decodeSafe(s: string): string {
  try {
    return decodeURIComponent(s.replace(/\+/g, " "));
  } catch {
    return s;
  }
}

/** 解析 a=1&b=2 形式的串（容错：无等号的片段视为空值）。 */
export function parseUrlEncodedPairs(s: string): KeyValue[] {
  const out: KeyValue[] = [];
  for (const part of s.split("&")) {
    if (part === "") continue;
    const idx = part.indexOf("=");
    if (idx === -1) out.push(row(decodeSafe(part), ""));
    else
      out.push(row(decodeSafe(part.slice(0, idx)), decodeSafe(part.slice(idx + 1))));
  }
  return out;
}

export function escapeRegExp(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

// ------------------------------------------------- Postman 变量归一化 ----

/**
 * Postman 的变量写法不止一种，导入时统一归一化为 Reqora 的 “{{name}}”：
 *
 * 1. 标准写法 “{{name}}” 原样保留；
 * 2. 部分集合 / 导出会写成 “::name”，归一化为 “{{name}}”（标识符约束 +
 *    lookbehind 用于避开 http:// 、IPv6 [::1] 与单冒号路径变量 :id）；
 * 3. Postman 专有动态变量 “{{$randomXxx}}” 大多已是 Reqora 内置变量，原样
 *    保留；仅语义不同的少数 token 走 POSTMAN_DYNAMIC_MAP 改写，没有等价实现
 *    的保留原样并在导入结果里给出 warning。
 * 4. 单冒号路径变量 “:id” 只在其名称出现在 Postman 的变量声明
 *    （url.variable 或集合 / 分组 variable）里时才转为 “{{id}}”，
 *    见 convertPostmanPathParams。
 */
const POSTMAN_COLON_VAR = /(?<!:)::([A-Za-z_$][A-Za-z0-9_.$-]*)/g;

const POSTMAN_DYNAMIC_TOKEN = /\{\{\s*\$([A-Za-z0-9_]+)\s*\}\}/g;

/**
 * Postman → Reqora 动态变量映射。Reqora 现已原生支持 Postman 的动态变量目录
 * （见 `src/lib/dynamicPostman.ts`），所以这里只改写语义确实不同的 token，
 * 其余一律保留原写法，导入后仍可直接使用。
 */
const POSTMAN_DYNAMIC_MAP: Record<string, string> = {
  // Postman 的 {{$timestamp}} 是毫秒级 Unix 时间戳，Reqora 的 $timestamp 是秒级。
  timestamp: "timestampMs",
};

/** Reqora 内置动态变量的名字集合（去掉参数括号部分），用于未知 token 警告。 */
const REQORA_DYNAMIC_NAMES = new Set(
  DYNAMIC_VARIABLES.map((item) => item.key.replace(/\(.*$/, "")),
);

export function normalizePostmanVar(s: string): string {
  return s
    .replace(POSTMAN_COLON_VAR, "{{$1}}")
    .replace(POSTMAN_DYNAMIC_TOKEN, (whole, name: string) => {
      const mapped = Object.prototype.hasOwnProperty.call(POSTMAN_DYNAMIC_MAP, name)
        ? POSTMAN_DYNAMIC_MAP[name]
        : undefined;
      return mapped ? `{{$${mapped}}}` : whole;
    });
}

/** 检查导入内容里是否有 Reqora 不认识的 “{{$token}}”，统一提示一次。 */
export function warnUnknownDynamicTokens(text: string, warnings: string[]): void {
  const unknown = new Set<string>();
  for (const match of text.matchAll(POSTMAN_DYNAMIC_TOKEN)) {
    if (
      !REQORA_DYNAMIC_NAMES.has(`$${match[1]}`) &&
      !Object.prototype.hasOwnProperty.call(POSTMAN_DYNAMIC_MAP, match[1])
    ) {
      unknown.add(`{{$${match[1]}}}`);
    }
  }
  if (unknown.size > 0) {
    warnings.push(
      `Postman 动态变量 ${[...unknown].join("、")} 在 Reqora 中没有等价实现，已原样保留；` +
        "可改为 Reqora 内置动态变量（如 {{$randomInt}}、{{$guid}}）或环境变量",
    );
  }
}

/** 递归把导入结果里所有字符串的 “::name” 统一成 “{{name}}”。 */
export function normalizeImportedStrings<T>(value: T): T {
  if (typeof value === "string") return normalizePostmanVar(value) as unknown as T;
  if (Array.isArray(value)) return value.map((item) => normalizeImportedStrings(item)) as unknown as T;
  if (value !== null && typeof value === "object") {
    const out: Record<string, unknown> = {};
    for (const [key, child] of Object.entries(value as Record<string, unknown>)) {
      setOwn(out, key, normalizeImportedStrings(child));
    }
    return out as unknown as T;
  }
  return value;
}
