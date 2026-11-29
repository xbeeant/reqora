/**
 * HAR 1.2 导入：浏览器 DevTools / 抓包工具导出的通用格式。
 */
import type { KeyValue, RequestDraft } from "../../types.ts";
import { HTTP_METHODS } from "../../types.ts";
import type { ImportResult } from "./shared.ts";
import {
  asArray,
  asRecord,
  asString,
  newDraft,
  parseUrlEncodedPairs,
  row,
} from "./shared.ts";

/** 单次导入的 entry 上限：HAR 动辄数千条，防止一次灌爆集合树。 */
const MAX_HAR_ENTRIES = 200;

/**
 * 解析 HAR 1.2（HTTP Archive）——浏览器 DevTools / 抓包工具导出的通用格式。
 *
 * - 每个 entry 的 request 转成一个接口；响应侧不导入（响应示例走文档编辑器）；
 * - URL 的 query 拆到可编辑的参数表（Rust 发送时会重新拼接）；
 * - postData：application/json → JSON 体，x-www-form-urlencoded → 表单，
 *   multipart/form-data → form-data 文本字段，其余 → raw（保留 mimeType）；
 * - cookies 转成 Cookie 请求头（仅当请求头里没有显式 Cookie 时）；
 * - name 取「METHOD 路径」，重名自动追加序号。
 *
 * @throws 没有 log.entries 或不是合法 JSON 时抛出中文 Error。
 */
export function importHar(json: string): ImportResult {
  const warnings: string[] = [];
  let data: unknown;
  try {
    data = JSON.parse(json);
  } catch {
    throw new Error("HAR 内容不是合法 JSON");
  }
  const log = asRecord(asRecord(data)?.log);
  const entries = asArray(log?.entries);
  if (entries.length === 0) {
    throw new Error("HAR 中没有找到 log.entries 请求条目");
  }
  if (entries.length > MAX_HAR_ENTRIES) {
    warnings.push(`共 ${entries.length} 条请求，仅导入前 ${MAX_HAR_ENTRIES} 条`);
  }

  const items: RequestDraft[] = [];
  const nameCount = new Map<string, number>();
  let skipped = 0;

  for (const entry of entries.slice(0, MAX_HAR_ENTRIES)) {
    const request = asRecord(asRecord(entry)?.request);
    if (!request) {
      skipped += 1;
      continue;
    }
    const methodRaw = asString(request.method).toUpperCase();
    const method = (HTTP_METHODS as readonly string[]).includes(methodRaw)
      ? (methodRaw as RequestDraft["method"])
      : "GET";
    const rawUrl = asString(request.url);
    if (rawUrl === "") {
      skipped += 1;
      continue;
    }

    // Query 拆表：URL 只留 origin+path，参数进 query 行。
    let url = rawUrl;
    let query: KeyValue[] = [];
    try {
      const parsed = new URL(rawUrl);
      url = parsed.origin + parsed.pathname;
      query = [...parsed.searchParams.entries()].map(([key, value]) => row(key, value));
    } catch {
      // 相对路径或非法 URL：原样保留，query 不拆。
    }
    if (query.length === 0) {
      // HAR 的 queryString 与 URL 互补；上面拆不到时兜底读一遍。
      query = asArray(request.queryString)
        .map((item) => asRecord(item))
        .filter((item): item is Record<string, unknown> => item !== null)
        .filter((item) => asString(item.name) !== "")
        .map((item) => row(asString(item.name), asString(item.value)));
    }

    const headers = asArray(request.headers)
      .map((item) => asRecord(item))
      .filter((item): item is Record<string, unknown> => item !== null)
      .filter((item) => asString(item.name) !== "")
      .map((item) => row(asString(item.name), asString(item.value)));

    // Cookies → Cookie 头（显式头优先，不重复注入）。
    const hasCookieHeader = headers.some(
      (item) => item.key.toLowerCase() === "cookie",
    );
    if (!hasCookieHeader) {
      const cookiePairs = asArray(request.cookies)
        .map((item) => asRecord(item))
        .filter((item): item is Record<string, unknown> => item !== null)
        .filter((item) => asString(item.name) !== "")
        .map((item) => `${asString(item.name)}=${asString(item.value)}`);
      if (cookiePairs.length > 0) headers.push(row("Cookie", cookiePairs.join("; ")));
    }

    // postData → BodySpec。
    const postData = asRecord(request.postData);
    let body: RequestDraft["body"] = { type: "none" };
    if (postData) {
      const mimeType = asString(postData.mimeType).toLowerCase();
      const text = asString(postData.text);
      const params = asArray(postData.params)
        .map((item) => asRecord(item))
        .filter((item): item is Record<string, unknown> => item !== null)
        .filter((item) => asString(item.name) !== "");
      if (mimeType.includes("application/json")) {
        body = text !== "" ? { type: "json", content: text } : { type: "none" };
      } else if (mimeType.includes("x-www-form-urlencoded")) {
        body = {
          type: "formUrlEncoded",
          items:
            params.length > 0
              ? params.map((item) => row(asString(item.name), asString(item.value)))
              : parseUrlEncodedPairs(text),
        };
      } else if (mimeType.includes("multipart/form-data")) {
        if (params.some((item) => asRecord(item)?.fileName !== undefined && asRecord(item)?.fileName !== null)) {
          warnings.push("multipart 中含文件字段，已按文本导入（文件内容不随 HAR 保存）");
        }
        body = {
          type: "formData",
          items: params.map((item) => row(asString(item.name), asString(item.value))),
        };
      } else if (text !== "") {
        body = {
          type: "raw",
          content: text,
          contentType: mimeType || "text/plain",
        };
      }
    }

    // name：METHOD + 路径，重名追加序号。
    let pathname = rawUrl;
    try {
      pathname = new URL(rawUrl).pathname || "/";
    } catch {
      // 保持原串
    }
    const base = `${method} ${pathname}`;
    const seen = nameCount.get(base) ?? 0;
    nameCount.set(base, seen + 1);
    const name = seen === 0 ? base : `${base} (${seen + 1})`;

    items.push(newDraft({ name, method, url, headers, query, body }));
  }

  if (skipped > 0) {
    warnings.push(`${skipped} 条 entry 缺少 request 或 URL，已跳过`);
  }
  if (items.length === 0) {
    throw new Error("HAR 中没有可导入的请求");
  }
  return {
    collections: [{ name: "HAR 导入", items }],
    environments: [],
    warnings,
  };
}
