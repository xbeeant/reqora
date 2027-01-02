/**
 * 导入格式检测与只读预览：按与正式导入相同的分派逻辑解析一次，但不写工作区。
 */
import type { ImportResult } from "./shared.ts";
import { asRecord, asString, isBlank, warnUnknownDynamicTokens } from "./shared.ts";
import { importPostman, importPostmanEnvironment } from "./postman.ts";
import { importOpenApi } from "./openapi.ts";
import { importCurl } from "./curl.ts";
import { importHar } from "./har.ts";
import { importInsomnia, insomniaInputError, isInsomniaV4, isInsomniaV5 } from "./insomnia.ts";
import { importTestAssets } from "./testAssets.ts";
import { importBru } from "./bruno.ts";
import { importHttpFile } from "./httpFile.ts";
import { importHurl } from "./hurl.ts";
import { importHttpie } from "./httpie.ts";

// -------------------------------------------------------- detectFormat ----

/**
 * 启发式判断内容格式：Postman 集合 / Postman 环境文件 / OpenAPI / HAR / 未知。
 * 优先 JSON.parse 后看 info.schema、openapi 字段、log.entries 与 values；再对纯文本做关键字匹配。
 */
export function detectFormat(
  content: string,
): "postman" | "postman-env" | "openapi" | "har" | "insomnia" | "test-assets" | "bruno" | "http" | "hurl" | "httpie" | "unknown" {
  const trimmed = content.trim();
  if (trimmed === "") return "unknown";
  try {
    const data: unknown = JSON.parse(trimmed);
    const rec = asRecord(data);
    if (rec) {
      if (asString(rec.schema) === "reqora.test.v1") return "test-assets";
      const schema = asString(asRecord(rec.info)?.schema);
      if (schema.toLowerCase().includes("postman")) return "postman";
      if (typeof rec.openapi === "string" || typeof rec.swagger === "string") return "openapi";
      if (asRecord(rec.log) !== null && Array.isArray(asRecord(rec.log)?.entries)) return "har";
      // 单独导出的 Postman 环境 / 全局变量文件：values[] 且每项都有 key。
      if (Array.isArray(rec.values) && rec.values.length > 0) {
        const looksLikeVars = rec.values.every((entry) => {
          const item = asRecord(entry);
          return item !== null && !isBlank(item.key);
        });
        if (
          looksLikeVars &&
          (typeof rec._postman_variable_scope === "string" ||
            (!asRecord(rec.info) && !asRecord(rec.log)))
        ) {
          return "postman-env";
        }
      }
      // Insomnia v5 / v4：放在 Postman / OpenAPI / HAR 之后，避免误伤。
      if (isInsomniaV5(rec) || isInsomniaV4(rec)) return "insomnia";
    }
  } catch {
    // 不是 JSON，继续文本启发式
  }
  // T2.1：原生测试资产 YAML，顶层 schema: reqora.test.v1。
  if (/^schema\s*:\s*["']?reqora\.test\.v1["']?\s*$/m.test(trimmed)) return "test-assets";
  const lower = trimmed.slice(0, 2000).toLowerCase();
  if (lower.includes("postman_collection") || /"info"\s*:\s*\{[^}]*"schema"\s*:\s*"[^"]*postman/.test(trimmed)) {
    return "postman";
  }
  if (/^openapi\s*:/m.test(trimmed) || /^swagger\s*:\s*["']?2/m.test(trimmed)) return "openapi";
  // Bruno .bru：至少一个 meta{} 块与方法块（get/post/...），放在通用启发式之前。
  if (/^meta\s*\{/m.test(trimmed) && /^(?:get|post|put|patch|delete|head|options)\s*\{/mi.test(trimmed)) return "bruno";
  // .http / .rest: `###` separators or `@var =` plus a bare method line.
  // Kept after JSON/Bruno checks so those formats always win.
  const httpRequestLine = /^(?:get|post|put|patch|delete|head|options|trace|connect)\s+\S+/mi.test(trimmed);
  if (httpRequestLine && (/^###/m.test(trimmed) || /^@[\w.-]+\s*=/m.test(trimmed))) return "http";
  // Hurl: `[Asserts]` / `[Captures]` blocks turn a text request into a test.
  if (httpRequestLine && /^\[(?:Asserts|Captures)\]$/mi.test(trimmed)) return "hurl";
  // HTTPie: `http[s] [METHOD] host [Header: value] [field=value] ...`
  if (/^https?\s+(?:[A-Z]+\s+)?\S+/im.test(trimmed) && !/^\s*curl\b/i.test(trimmed)) return "httpie";
  // Insomnia v5 的 YAML 导出 / v4 的 YAML 片段。
  if (/collection\.insomnia\.rest\/5/.test(lower) || /__export_format\s*:\s*4/.test(trimmed)) {
    return "insomnia";
  }
  return "unknown";
}

// ------------------------------------------------------- previewImport ----

/**
 * 导入格式标识：detectFormat 的全部返回值 + curl 兜底。新增分支会让 UI 侧
 * `Record<ImportFormat, string>` 标签表在 tsc 阶段报缺键，避免静默漏接。
 */
export type ImportFormat = ReturnType<typeof detectFormat> | "curl";

/** 只读解析后的摘要，供导入弹窗在用户确认之前展示。 */
export interface ImportPreview {
  format: ImportFormat;
  collectionNames: string[];
  requestCount: number;
  environmentNames: string[];
  /** OpenAPI components.schemas 导入后的可复用数据模型。 */
  modelNames: string[];
  /** 去重后的变量名，用来核对 {{变量}} 是否都能取到值。 */
  variableNames: string[];
  warnings: string[];
  /** 解析失败时的中文原因；非 null 时不应允许确认导入。 */
  error: string | null;
}

/**
 * 纯函数预览：按与 store.importContent 相同的分派逻辑解析一次，但**不写工作区**。
 * 未知格式按 cURL 尝试（与正式导入一致），解析失败通过 error 返回而非抛出。
 */
export function previewImport(content: string): ImportPreview {
  const detected = detectFormat(content);
  const format: ImportFormat = detected === "unknown" ? "curl" : detected;
  const empty: ImportPreview = {
    format,
    collectionNames: [],
    requestCount: 0,
    environmentNames: [],
    modelNames: [],
    variableNames: [],
    warnings: [],
    error: null,
  };
  // zip / 超大文件必须先给出明确中文原因，不能落到 cURL 解析里空转（上游反馈）。
  const inputError = insomniaInputError(content);
  if (inputError) return { ...empty, error: inputError };
  let result: ImportResult;
  try {
    if (format === "postman") result = importPostman(content);
    else if (format === "postman-env") {
      result = importPostmanEnvironment(content);
      // 环境文件的 values 里同样可能引用 Postman 专有动态变量，统一提示。
      warnUnknownDynamicTokens(content, result.warnings);
    }
    else if (format === "openapi") result = importOpenApi(content);
    else if (format === "har") result = importHar(content);
    else if (format === "insomnia") result = importInsomnia(content);
    else if (format === "test-assets") result = importTestAssets(content);
    else if (format === "bruno") result = importBru(content);
    else if (format === "http") result = importHttpFile(content);
    else if (format === "hurl") result = importHurl(content);
    else if (format === "httpie") result = importHttpie(content);
    else result = importCurl(content);
  } catch (error) {
    return { ...empty, error: error instanceof Error ? error.message : "导入失败" };
  }
  return {
    ...empty,
    collectionNames: result.collections.map((collection) => collection.name),
    requestCount: result.collections.reduce((sum, collection) => sum + collection.items.length, 0),
    environmentNames: result.environments.map((environment) => environment.name),
    modelNames: (result.dataModels ?? []).map((model) => model.name),
    variableNames: [
      ...new Set(
        [
          ...result.environments.flatMap((environment) => environment.variables),
          ...result.collections.flatMap((collection) => [
            ...(collection.variables ?? []),
            ...Object.values(collection.folderConfigs ?? {}).flatMap(
              (config) => config.variables ?? [],
            ),
          ]),
        ]
          .filter((variable) => variable.key.trim() !== "")
          .map((variable) => variable.key),
      ),
    ],
    warnings: result.warnings,
  };
}
