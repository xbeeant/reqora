/**
 * cURL 命令导入：支持常见取值/布尔参数、引号与转义、短参数合写、多行续行。
 */
import type {
  AuthSpec,
  BodySpec,
  FormPart,
  HttpMethod,
  KeyValue,
} from "../../types.ts";
import { HTTP_METHODS } from "../../types.ts";
import type { ImportResult } from "./shared.ts";
import {
  baseDoc,
  newDraft,
  parseUrlEncodedPairs,
  row,
} from "./shared.ts";

const CURL_VALUE_FLAGS = new Set([
  "-X", "--request", "-H", "--header", "-d", "--data", "--data-raw", "--data-binary",
  "--data-ascii", "--data-urlencode", "-F", "--form", "--form-string", "-u", "--user",
  "--url", "-A", "--user-agent", "-e", "--referer", "-b", "--cookie", "-o", "--output",
  "-m", "--max-time", "--connect-timeout", "--proxy", "-x", "--cacert", "--cert", "--key",
  "--json",
]);

const CURL_BOOL_FLAGS = new Set([
  "-s", "-S", "-k", "-L", "-v", "-i", "-G", "-f", "-#", "-0", "-4", "-6", "-g", "--compressed",
  "--insecure", "--location", "--silent", "--verbose", "--include", "--head", "--fail",
  "--http1.1", "--http2", "--no-buffer", "--progress-bar", "--raw", "--tr-encoding", "--get",
]);

/**
 * 解析 cURL 命令文本。支持：
 * -X/--request、-H/--header、-d/--data/--data-raw/--data-binary/--data-urlencode、
 * -F/--form、-u/--user、--url、位置参数 URL；单双引号与转义、$'...' 基本支持、
 * 多行反斜杠续行、短参数合写与紧跟值（如 -XPOST、-H"..."）。
 *
 * method 缺省规则：有请求体视为 POST，否则 GET；-G 时把 -d 数据转为 query 并强制 GET。
 *
 * @throws 找不到 URL 或命令为空时抛出中文 Error。
 */
export function importCurl(command: string): ImportResult {
  const warnings: string[] = [];
  const text = command.trim();
  if (text === "") throw new Error("无法解析 cURL：命令为空");
  const tokens = tokenizeCurl(text);
  if (tokens.length === 0) throw new Error("无法解析 cURL：命令为空");

  let start = 0;
  if (/^curl(\.exe)?$/i.test(tokens[0])) start = 1;
  else if (/^curl/i.test(tokens[0]) && tokens[0].length > 4) start = 1;

  let url = "";
  let method = "";
  let user = "";
  let getWithQuery = false;
  const headers: KeyValue[] = [];
  const dataFlags: string[] = [];
  const formFlags: string[] = [];
  let jsonFlag = false;
  const sink: CurlFlagSink = {
    headers,
    dataFlags,
    formFlags,
    setMethod: (m) => { method = m; },
    setUser: (u) => { user = u; },
    setUrl: (u) => { url = u; },
    markJson: () => { jsonFlag = true; },
    markGet: () => { getWithQuery = true; },
  };

  let i = start;
  while (i < tokens.length) {
    const tok = tokens[i];
    if (tok === "--") {
      i++;
      continue;
    }
    if (CURL_VALUE_FLAGS.has(tok)) {
      const value = tokens[i + 1];
      if (value === undefined) {
        warnings.push(`参数 ${tok} 缺少取值，已忽略`);
        i++;
        continue;
      }
      applyCurlValueFlag(tok, value, sink, warnings);
      i += 2;
      continue;
    }
    if (CURL_BOOL_FLAGS.has(tok)) {
      // 布尔参数没有取值：-G/--get 需要把 -d 数据转为 query 并强制 GET
      if (tok === "-G" || tok === "--get") sink.markGet();
      i++;
      continue;
    }
    if (tok.startsWith("--")) {
      // 未知长参数：有下一个非 “-” 开头、且不像 URL 的 token 就当作它的值吞掉
      if (i + 1 < tokens.length && !tokens[i + 1].startsWith("-") && !/^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//.test(tokens[i + 1])) {
        warnings.push(`未识别的 cURL 参数 ${tok}，已连同其取值一起忽略`);
        i += 2;
      } else {
        warnings.push(`未识别的 cURL 参数 ${tok}，已忽略`);
        i++;
      }
      continue;
    }
    if (tok.startsWith("-") && tok.length > 1) {
      // 短参数（可能合写或紧跟值，如 -XPOST / -H"..."）
      const flag = "-" + tok[1];
      if (CURL_VALUE_FLAGS.has(flag)) {
        if (tok.length > 2) {
          applyCurlValueFlag(flag, tok.slice(2), sink, warnings);
        } else {
          const value = tokens[i + 1];
          if (value === undefined) {
            warnings.push(`参数 ${tok} 缺少取值，已忽略`);
            i++;
            continue;
          }
          applyCurlValueFlag(flag, value, sink, warnings);
          i++;
        }
        i++;
        continue;
      }
      for (const c of tok.slice(1)) {
        if (c === "G") sink.markGet();
        else if (!CURL_BOOL_FLAGS.has("-" + c)) warnings.push(`未识别的 cURL 参数 -${c}，已忽略`);
      }
      i++;
      continue;
    }
    // 位置参数：URL
    if (url === "") url = tok;
    else warnings.push(`忽略多余的裸参数 “${tok}”`);
    i++;
  }

  if (url === "") throw new Error("无法解析 cURL：命令中没有找到 URL");
  if (method === "") {
    method = getWithQuery || dataFlags.length === 0 && formFlags.length === 0 ? "GET" : "POST";
  }
  if (jsonFlag && !headers.some((h) => h.key.toLowerCase() === "content-type")) {
    headers.push(row("Content-Type", "application/json"));
  }
  if (!(HTTP_METHODS as readonly string[]).includes(method.trim().toUpperCase())) {
    warnings.push(`不支持的 HTTP 方法 “${method}”，已按 GET 导入`);
    method = "GET";
  }
  const resolvedMethod = method.trim().toUpperCase() as HttpMethod;

  // URL 上的 query 拆出来
  let urlPath = url;
  let query: KeyValue[] = [];
  const qIdx = url.indexOf("?");
  if (qIdx !== -1) {
    urlPath = url.slice(0, qIdx);
    query = parseUrlEncodedPairs(url.slice(qIdx + 1));
  }

  // -G：把 -d 数据并入 query
  if (getWithQuery) {
    for (const data of dataFlags) query.push(...parseUrlEncodedPairs(data));
    dataFlags.length = 0;
  }

  // 请求体
  let body: BodySpec = { type: "none" };
  if (formFlags.length > 0) {
    const items: FormPart[] = formFlags.map((f) => parseCurlFormPart(f, warnings));
    body = { type: "formData", items };
  } else if (dataFlags.length > 0) {
    const contentType = (headers.find((h) => h.key.toLowerCase() === "content-type")?.value ?? "").toLowerCase();
    const joined = dataFlags.join("&");
    if (contentType.includes("json")) {
      try {
        JSON.parse(joined);
        body = { type: "json", content: joined };
      } catch {
        body = { type: "raw", content: joined, contentType: headers.find((h) => h.key.toLowerCase() === "content-type")!.value };
      }
    } else if (
      contentType.includes("x-www-form-urlencoded") ||
      dataFlags.length > 1 ||
      dataFlags.every((d) => /^[^=]+=.*/.test(d) && !d.trimStart().startsWith("{") && !d.trimStart().startsWith("["))
    ) {
      const items = parseUrlEncodedPairs(joined);
      body = items.length > 0 ? { type: "formUrlEncoded", items } : { type: "raw", content: joined, contentType: "text/plain" };
    } else {
      try {
        JSON.parse(joined);
        body = { type: "json", content: joined };
      } catch {
        body = { type: "raw", content: joined, contentType: "text/plain" };
      }
    }
  }

  // -u/--user → basic auth
  let auth: AuthSpec = { type: "none" };
  if (user !== "") {
    const sep = user.indexOf(":");
    auth = { type: "basic", username: sep === -1 ? user : user.slice(0, sep), password: sep === -1 ? "" : user.slice(sep + 1) };
  }

  const doc = baseDoc();
  return {
    collections: [
      {
        name: "cURL 导入",
        items: [
          newDraft({
            name: `${resolvedMethod} ${urlPath}`,
            method: resolvedMethod,
            url: urlPath,
            headers,
            query,
            body,
            auth,
            doc,
          }),
        ],
      },
    ],
    environments: [],
    warnings,
  };
}

interface CurlFlagSink {
  headers: KeyValue[];
  dataFlags: string[];
  formFlags: string[];
  setMethod: (m: string) => void;
  setUser: (u: string) => void;
  setUrl: (u: string) => void;
  markJson: () => void;
  markGet: () => void;
}

function applyCurlValueFlag(flag: string, value: string, sink: CurlFlagSink, warnings: string[]): void {
  switch (flag) {
    case "-X":
    case "--request":
      sink.setMethod(value.trim());
      break;
    case "-H":
    case "--header": {
      const sep = value.indexOf(":");
      if (sep === -1) {
        if (value.trimEnd().endsWith(";")) {
          sink.headers.push(row(value.trimEnd().slice(0, -1).trim(), ""));
        } else {
          warnings.push(`无法识别的请求头 “${value}”，已忽略`);
        }
        break;
      }
      sink.headers.push(row(value.slice(0, sep).trim(), value.slice(sep + 1).trim()));
      break;
    }
    case "-d":
    case "--data":
    case "--data-raw":
    case "--data-binary":
    case "--data-ascii":
      if (value.startsWith("@")) {
        warnings.push(`请求体引用了文件 ${value.slice(1)}，无法读取文件内容，已原样保留占位`);
      }
      sink.dataFlags.push(value);
      break;
    case "--data-urlencode":
      sink.dataFlags.push(value.includes("=") ? value : `=${value}`);
      break;
    case "--json":
      sink.markJson();
      sink.dataFlags.push(value);
      break;
    case "-F":
    case "--form":
    case "--form-string":
      sink.formFlags.push(value);
      break;
    case "-u":
    case "--user":
      sink.setUser(value);
      break;
    case "--url":
      sink.setUrl(value);
      break;
    default:
      // 其余取值型参数（-A、-m、--proxy 等）与请求语义无关，忽略并提示
      warnings.push(`参数 ${flag} 的取值不影响请求定义，已忽略`);
      break;
  }
}

/** 解析 -F 的 key=value / key=@file / key=<file。 */
function parseCurlFormPart(entry: string, warnings: string[]): FormPart {
  const sep = entry.indexOf("=");
  if (sep === -1) {
    warnings.push(`无法识别的 form 字段 “${entry}”，已忽略取值`);
    return row(entry, "");
  }
  const key = entry.slice(0, sep);
  const value = entry.slice(sep + 1);
  if (value.startsWith("@")) {
    const fileName = value.slice(1).split(/[\\/]/).pop() ?? "";
    warnings.push(`multipart 文件 “${key}” 引用了 ${value.slice(1)}，无法内嵌文件内容，仅保留文件名`);
    return { ...row(key, ""), file: true, fileName };
  }
  if (value.startsWith("<")) {
    warnings.push(`multipart 字段 “${key}” 引用了文件 ${value.slice(1)}，无法读取，已置为空值`);
    return row(key, "");
  }
  return row(key, value);
}

/** cURL 命令分词：支持单双引号、转义、$'...'、行 continuation。 */
function tokenizeCurl(input: string): string[] {
  const text = input.replace(/\\\r?\n/g, " ");
  const tokens: string[] = [];
  let token = "";
  let hasToken = false;
  const push = () => {
    if (hasToken) {
      tokens.push(token);
      token = "";
      hasToken = false;
    }
  };
  let i = 0;
  while (i < text.length) {
    const c = text[i];
    if (c === " " || c === "\t" || c === "\r" || c === "\n") {
      push();
      i++;
      continue;
    }
    hasToken = true;
    if (c === "'") {
      const end = text.indexOf("'", i + 1);
      if (end === -1) {
        token += text.slice(i + 1);
        i = text.length;
      } else {
        token += text.slice(i + 1, end);
        i = end + 1;
      }
      continue;
    }
    if (c === "$" && text[i + 1] === "'") {
      // $'...'：ANSI-C 引用，仅做基本转义支持
      i += 2;
      while (i < text.length && text[i] !== "'") {
        if (text[i] === "\\" && i + 1 < text.length) {
          const n = text[i + 1];
          token += n === "n" ? "\n" : n === "t" ? "\t" : n === "r" ? "\r" : n;
          i += 2;
        } else {
          token += text[i];
          i++;
        }
      }
      i++;
      continue;
    }
    if (c === '"') {
      i++;
      while (i < text.length && text[i] !== '"') {
        if (text[i] === "\\" && i + 1 < text.length) {
          const n = text[i + 1];
          if (n === '"' || n === "\\" || n === "$" || n === "`") {
            token += n;
            i += 2;
          } else if (n === "\n") {
            i += 2;
          } else {
            token += text[i];
            i++;
          }
        } else {
          token += text[i];
          i++;
        }
      }
      i++;
      continue;
    }
    if (c === "\\" && i + 1 < text.length) {
      token += text[i + 1];
      i += 2;
      continue;
    }
    token += c;
    i++;
  }
  push();
  return tokens;
}
