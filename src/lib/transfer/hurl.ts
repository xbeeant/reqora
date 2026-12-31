/**
 * Hurl (`.hurl`) import: a plain-text HTTP file whose `[Asserts]` and
 * `[Captures]` blocks are first-class. Assertions map to Reqora's
 * `AssertionSpec`; captures map to post-script lines using the existing
 * `json()` / `header()` / `setVar()` helpers, so request chaining keeps
 * working without a new runtime.
 */
import type { AssertionSpec, HttpMethod, RequestDraft } from "../../types.ts";
import { emptyRequest } from "../defaults.ts";
import { uid } from "../id.ts";
import type { ImportResult } from "./shared.ts";

const METHODS = "GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS|TRACE|CONNECT";
const REQUEST_LINE = new RegExp(`^(${METHODS})\\s+(\\S+)`, "i");
const STATUS_LINE = /^HTTP\/[\d.]+\s+(\d{3})/i;
const HEADER_LINE = /^([^\s:]+)\s*:\s*(.*)$/;

interface Entry {
  method: HttpMethod;
  url: string;
  comments: string[];
  headers: string[];
  body: string[];
  asserts: string[];
  captures: string[];
}

function splitEntries(lines: string[]): Entry[] {
  const entries: Entry[] = [];
  let current: Entry | null = null;
  let section: "headers" | "body" | "asserts" | "captures" = "headers";
  let pendingComments: string[] = [];
  let fence: string | null = null;
  for (const raw of lines) {
    const line = raw.trimEnd();
    const trimmed = line.trim();
    const request = REQUEST_LINE.exec(trimmed);
    if (request && !fence) {
      if (current) entries.push(current);
      current = {
        method: request[1].toUpperCase() as HttpMethod,
        url: request[2],
        comments: pendingComments,
        headers: [],
        body: [],
        asserts: [],
        captures: [],
      };
      pendingComments = [];
      section = "headers";
      continue;
    }
    if (!current) {
      if (/^#/.test(trimmed)) pendingComments.push(trimmed.replace(/^#\s*/, ""));
      continue;
    }
    if (fence) {
      if (/^```/.test(trimmed)) fence = null;
      else current.body.push(line);
      continue;
    }
    const fenceMatch = /^```(\w*)/.exec(trimmed);
    if (fenceMatch) {
      fence = fenceMatch[1] || "raw";
      section = "body";
      continue;
    }
    if (/^\[Asserts\]$/i.test(trimmed)) {
      section = "asserts";
      continue;
    }
    if (/^\[Captures\]$/i.test(trimmed)) {
      section = "captures";
      continue;
    }
    if (fence) {
      current.body.push(line);
      continue;
    }
    if (/^#/.test(trimmed)) {
      current.comments.push(trimmed.replace(/^#\s*/, ""));
      continue;
    }
    // Hurl declares the expected status right after the body, before
    // `[Asserts]`; it belongs to assertions, never to the request body.
    if (STATUS_LINE.test(trimmed)) {
      current.asserts.push(trimmed);
      continue;
    }
    if (trimmed === "") {
      if (section === "headers") section = "body";
      continue;
    }
    if (section === "asserts") current.asserts.push(trimmed);
    else if (section === "captures") current.captures.push(trimmed);
    else if (section === "headers") current.headers.push(trimmed);
    else current.body.push(trimmed);
  }
  if (current) entries.push(current);
  return entries;
}

function unquote(text: string): string {
  const value = text.trim();
  if (value.length >= 2 && (value[0] === '"' || value[0] === "'") && value[value.length - 1] === value[0]) {
    return value.slice(1, -1);
  }
  return value;
}

function opOf(text: string): AssertionSpec["op"] | null {
  const raw = text.trim().toLowerCase();
  if (["==", "=", "equals", "is"].includes(raw)) return "eq";
  if (["!=", "not equals", "not"].includes(raw)) return "ne";
  if (raw === ">") return "gt";
  if (raw === ">=") return "gte";
  if (raw === "<") return "lt";
  if (raw === "<=") return "lte";
  if (["contains", "includes"].includes(raw)) return "contains";
  if (["matches", "regex"].includes(raw)) return "matches";
  if (raw === "exists") return "exists";
  return null;
}

function parseAssert(line: string, warnings: string[]): AssertionSpec | null {
  const status = STATUS_LINE.exec(line);
  if (status || /^status\s*(?:==|=)\s*\d+/i.test(line)) {
    const value = status?.[1] ?? /\d+/.exec(line)?.[0] ?? "";
    return {
      id: uid(),
      enabled: true,
      name: "status",
      source: "status",
      path: "",
      op: "eq",
      value,
    };
  }
  const jsonpath = /^jsonpath\s+"([^"]+)"\s+(.+)$/i.exec(line);
  if (jsonpath) {
    const op = opOf(jsonpath[2].split(/\s+/)[0]);
    const rest = jsonpath[2].trim().replace(/^\S+\s*/, "");
    return {
      id: uid(),
      enabled: true,
      name: jsonpath[1],
      source: "json",
      path: jsonpath[1],
      op: op ?? "eq",
      value: op === "exists" ? "" : unquote(rest),
    };
  }
  const header = /^header\s+"([^"]+)"\s+(.+)$/i.exec(line);
  if (header) {
    const op = opOf(header[2].split(/\s+/)[0]);
    const rest = header[2].trim().replace(/^\S+\s*/, "");
    return {
      id: uid(),
      enabled: true,
      name: header[1],
      source: "header",
      path: header[1],
      op: op ?? "contains",
      value: op === "exists" ? "" : unquote(rest),
    };
  }
  const body = /^body\s+(.+)$/i.exec(line);
  if (body) {
    const op = opOf(body[1].split(/\s+/)[0]);
    return {
      id: uid(),
      enabled: true,
      name: "body",
      source: "text",
      path: "",
      op: op ?? "contains",
      value: unquote(body[1].trim().replace(/^\S+\s*/, "")),
    };
  }
  const duration = /^duration\s+(.+)$/i.exec(line);
  if (duration) {
    const op = opOf(duration[1].split(/\s+/)[0]);
    return {
      id: uid(),
      enabled: true,
      name: "duration",
      source: "latency",
      path: "",
      op: op ?? "lt",
      value: duration[1].trim().replace(/^\S+\s*/, ""),
    };
  }
  if (/^xpath\s+/i.test(line)) {
    warnings.push(`XPath 断言 ${line} 已跳过：Reqora 断言暂不支持 XML 路径。`);
    return null;
  }
  warnings.push(`无法识别的 Hurl 断言：${line}`);
  return null;
}

function parseCapture(line: string, warnings: string[]): string | null {
  const match = /^([\w.-]+)\s*:\s*(.+)$/.exec(line);
  if (!match) {
    warnings.push(`无法识别的 Hurl 捕获：${line}`);
    return null;
  }
  const [, name, expression] = match;
  if (/^jsonpath\s+"([^"]+)"$/i.test(expression)) {
    const path = /^jsonpath\s+"([^"]+)"$/i.exec(expression)?.[1];
    return `setVar(${JSON.stringify(name)}, json(${JSON.stringify(path)}));`;
  }
  if (/^header\s+"([^"]+)"$/i.test(expression)) {
    const key = /^header\s+"([^"]+)"$/i.exec(expression)?.[1];
    return `setVar(${JSON.stringify(name)}, header(${JSON.stringify(key)}));`;
  }
  if (/^body$/i.test(expression)) return `setVar(${JSON.stringify(name)}, response.text);`;
  warnings.push(`Hurl 捕获 ${expression} 无对应运行时 helper，已跳过。`);
  return null;
}

/** Import a `.hurl` file into one collection with assertions and captures. */
export function importHurl(text: string): ImportResult {
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  const warnings: string[] = [];
  const entries = splitEntries(lines);
  const items: RequestDraft[] = [];
  for (const entry of entries) {
    const headers = entry.headers
      .map((line) => HEADER_LINE.exec(line))
      .filter((match): match is RegExpExecArray => match !== null)
      .map((match) => ({ id: uid(), key: match[1], value: match[2], enabled: true }));
    const contentType = headers.find((header) => header.key.toLowerCase() === "content-type")?.value ?? "";
    const bodyText = entry.body.join("\n").trim();
    const body = bodyText
      ? contentType.toLowerCase().includes("json") || /^[{[]/.test(bodyText)
        ? { type: "json" as const, content: bodyText }
        : { type: "raw" as const, content: bodyText, contentType: contentType || "text/plain" }
      : { type: "none" as const };
    const asserts = entry.asserts
      .map((line) => parseAssert(line, warnings))
      .filter((assertion): assertion is AssertionSpec => assertion !== null);
    const scriptLines = entry.captures
      .map((line) => parseCapture(line, warnings))
      .filter((line): line is string => line !== null);
    const now = Date.now();
    items.push({
      ...emptyRequest(),
      id: uid(),
      name: entry.comments.find(Boolean) || `${entry.method} ${entry.url}`,
      description: entry.comments.join("\n"),
      method: entry.method,
      url: entry.url,
      headers,
      body,
      assertions: asserts,
      postScript: scriptLines.join("\n"),
      updatedAt: now,
      contentUpdatedAt: now,
    });
  }
  if (items.length === 0) {
    return { collections: [], environments: [], warnings: [...warnings, "没有找到可识别的 Hurl 请求行"] };
  }
  return { collections: [{ name: "Hurl 导入", items }], environments: [], warnings };
}
