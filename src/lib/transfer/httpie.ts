/**
 * HTTPie command-line syntax import.
 *
 * HTTPie writes requests declaratively: `http POST host/path Header: value
 * field=value raw:=123 query==x`. This importer turns one or more such
 * commands (one per line) into ordinary Reqora drafts. It intentionally
 * supports the common subset only; unsupported flags are reported as
 * warnings instead of silently changing the request.
 */
import type { HttpMethod, KeyValue, RequestDraft } from "../../types.ts";
import { setOwn } from "../ownProperties.ts";

interface HttpieField extends KeyValue {
  /** `field:=value` carries a raw JSON value instead of a string. */
  raw?: boolean;
}
import { emptyRequest } from "../defaults.ts";
import { uid } from "../id.ts";
import { truncateCodePoints } from "../unicodeText.ts";
import type { ImportResult } from "./shared.ts";

const METHODS = "GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS|TRACE";

/** Split a command line on spaces while respecting quotes and escapes. */
export function tokenizeHttpie(line: string): string[] {
  const tokens: string[] = [];
  let current = "";
  let quote = "";
  let escaped = false;
  let started = false;
  for (const char of line.trim()) {
    if (escaped) {
      current += char;
      escaped = false;
      started = true;
      continue;
    }
    if (char === "\\" && quote !== "'") {
      escaped = true;
      started = true;
      continue;
    }
    if (quote) {
      if (char === quote) quote = "";
      else current += char;
      continue;
    }
    if (char === '"' || char === "'") {
      quote = char;
      started = true;
      continue;
    }
    if (/\s/.test(char)) {
      if (started) tokens.push(current);
      current = "";
      started = false;
      continue;
    }
    current += char;
    started = true;
  }
  if (started) tokens.push(current);
  return tokens;
}

function appendQuery(url: string, key: string, value: string): string {
  const separator = url.includes("?") ? "&" : "?";
  return `${url}${separator}${encodeURIComponent(key)}=${encodeURIComponent(value)}`;
}

/** Import one HTTPie command per non-empty line. */
export function importHttpie(text: string): ImportResult {
  const warnings: string[] = [];
  const items: RequestDraft[] = [];
  for (const rawLine of text.replace(/\r\n?/g, "\n").split("\n")) {
    const line = rawLine.trim();
    if (!line || line.startsWith("#")) continue;
    const tokens = tokenizeHttpie(line);
    const scheme = (tokens[0] ?? "").toLowerCase();
    if (scheme !== "http" && scheme !== "https") {
      warnings.push(`跳过非 HTTPie 命令行：${truncateCodePoints(line, 60)}`);
      continue;
    }
    const headers: KeyValue[] = [];
    const fields: HttpieField[] = [];
    const query: KeyValue[] = [];
    let formMode = false;
    let jsonMode = false;

    // Flags may appear before the method and the host (`http --form POST ...`).
    const applyFlag = (token: string): boolean => {
      if (token === "--form" || token === "-f") {
        formMode = true;
        return true;
      }
      if (token === "--json" || token === "-j") {
        jsonMode = true;
        return true;
      }
      if (token === "-b" || token === "--ignore-stdin") {
        warnings.push(`HTTPie 标志 ${token} 无需参数，已忽略。`);
        return true;
      }
      if (token.startsWith("-")) {
        warnings.push(`不支持的 HTTPie 标志 ${token}，已忽略。`);
        return true;
      }
      return false;
    };
    let index = 1;
    const skipCredentialFlag = (): boolean => {
      const token = tokens[index];
      if (!token) return false;
      const exact = token === "--auth" || token === "-a";
      const attached =
        token.startsWith("--auth=") ||
        (token.startsWith("-a") && !token.startsWith("--") && token.length > 2);
      if (!exact && !attached) return false;
      const flagName = token.startsWith("--auth") ? "--auth" : "-a";
      warnings.push(`HTTPie 标志 ${flagName} 需要凭据，已跳过。`);
      index += exact && tokens[index + 1] !== undefined ? 2 : 1;
      return true;
    };
    while (index < tokens.length) {
      if (skipCredentialFlag()) continue;
      if (!applyFlag(tokens[index])) break;
      index += 1;
    }
    const explicitMethod = tokens[index] && new RegExp(`^(${METHODS})$`, "i").test(tokens[index])
      ? tokens[index].toUpperCase() as HttpMethod
      : null;
    const method: HttpMethod = explicitMethod ?? "GET";
    if (explicitMethod) index += 1;
    const host = tokens[index] ?? "";
    if (!host) {
      warnings.push(`跳过缺少地址的 HTTPie 命令：${truncateCodePoints(line, 60)}`);
      continue;
    }
    index += 1;
    let url = /^[a-z][a-z0-9+.-]*:\/\//i.test(host) ? host : `${scheme}://${host}`;
    while (index < tokens.length) {
      if (skipCredentialFlag()) continue;
      const token = tokens[index];
      index += 1;
      if (applyFlag(token)) continue;
      // `:=` must be tested before `Header: value` — otherwise `age:=30`
      // would be captured as a header named `age` with value `=30`.
      const raw = /^([^=:]+):=(.*)$/.exec(token);
      if (raw) {
        fields.push({ id: uid(), key: raw[1], value: raw[2], enabled: true, raw: true });
        continue;
      }
      const header = /^([^\s:=]+):(.*)$/.exec(token);
      if (header && !/^https?:$/i.test(header[1])) {
        headers.push({ id: uid(), key: header[1], value: header[2].trim(), enabled: true });
        continue;
      }
      const q = /^([^=:]+)==(.*)$/.exec(token);
      if (q) {
        query.push({ id: uid(), key: q[1], value: q[2], enabled: true });
        url = appendQuery(url, q[1], q[2]);
        continue;
      }
      const file = /^([^=:]+)=@(.*)$/.exec(token);
      if (file) {
        warnings.push(`文件字段 ${file[1]} 引用 ${file[2]}，导入后需手动填写。`);
        continue;
      }
      const data = /^([^=:]+)=(.*)$/.exec(token);
      if (data) {
        fields.push({ id: uid(), key: data[1], value: data[2], enabled: true });
        continue;
      }
      warnings.push(`无法识别的 HTTPie 参数：${token}`);
    }

    let body: RequestDraft["body"] = { type: "none" };
    if (fields.length > 0) {
      if (formMode) {
        body = { type: "formUrlEncoded", items: fields.map((field): KeyValue => ({ id: field.id, key: field.key, value: field.value, enabled: field.enabled })) };
      } else if (jsonMode || fields.some((field) => field.raw)) {
        const json: Record<string, unknown> = {};
        for (const field of fields) {
          if (!field.raw) {
            setOwn(json, field.key, field.value);
            continue;
          }
          try {
            setOwn(json, field.key, JSON.parse(field.value));
          } catch {
            warnings.push(`原始字段 ${field.key} 的值不是合法 JSON，已按字符串保留。`);
            setOwn(json, field.key, field.value);
          }
        }
        body = { type: "json", content: JSON.stringify(json, null, 2) };
      } else {
        const pairs = fields.map((field) => `${encodeURIComponent(field.key)}=${encodeURIComponent(field.value)}`).join("&");
        body = { type: "raw", content: pairs, contentType: "application/x-www-form-urlencoded" };
      }
    }
    const now = Date.now();
    items.push({
      ...emptyRequest(),
      id: uid(),
      name: `${method} ${url}`,
      method,
      url,
      headers,
      query,
      body,
      updatedAt: now,
      contentUpdatedAt: now,
    });
  }
  if (items.length === 0) {
    return { collections: [], environments: [], warnings: [...warnings, "没有找到可识别的 HTTPie 命令"] };
  }
  return { collections: [{ name: "HTTPie 导入", items }], environments: [], warnings };
}
