/**
 * VS Code REST Client / JetBrains `.http` / `.rest` text import.
 *
 * Those files are plain request scripts: `@name = value` variables, `###`
 * separated requests, a method line, headers, an optional blank-line body and
 * optional `> {% ... %}` response handlers. Imported requests are ordinary
 * Reqora drafts; dialect-specific handler code is preserved as `postScript`
 * with a warning because it uses `client.*`, not Reqora's runtime helpers.
 */
import type { HttpMethod, KeyValue, RequestDraft } from "../../types.ts";
import { emptyRequest } from "../defaults.ts";
import { uid } from "../id.ts";
import type { ImportResult } from "./shared.ts";

const METHODS = "GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS|TRACE|CONNECT";
const REQUEST_LINE = new RegExp(`^(${METHODS})\\s+(\\S+)(?:\\s+HTTP/[\\d.]+)?\\s*$`, "i");
const VARIABLE_LINE = /^@([A-Za-z_][\w.-]*)\s*=\s*(.*)$/;
const HEADER_LINE = /^([^\s:]+)\s*:\s*(.*)$/;

interface Block {
  title: string;
  lines: string[];
}

function splitBlocks(lines: string[]): Block[] {
  const blocks: Block[] = [];
  let current: Block | null = null;
  for (const line of lines) {
    const separator = /^###\s*(.*)$/.exec(line);
    if (separator) {
      if (current) blocks.push(current);
      current = { title: separator[1].trim(), lines: [] };
      continue;
    }
    if (!current) {
      // Variable declarations and comments before the first `###` belong to
      // the file, not to a request. Ignoring them here keeps block parsing
      // deterministic even when a file has no separator at all.
      if (!VARIABLE_LINE.test(line.trim()) && !/^[#/]/.test(line.trim())) {
        current = { title: "", lines: [line] };
      }
      continue;
    }
    current.lines.push(line);
  }
  if (current) blocks.push(current);
  return blocks;
}

function parseBlock(block: Block, warnings: string[]): RequestDraft | null {
  const lines = block.lines;
  let index = 0;
  while (index < lines.length && !lines[index].trim()) index += 1;
  // Comments above the request line become the description.
  const description: string[] = [];
  while (index < lines.length && /^\s*(?:#|\/\/)/.test(lines[index])) {
    description.push(lines[index].trim().replace(/^(?:#|\/\/)\s*/, ""));
    index += 1;
  }
  const requestLine = REQUEST_LINE.exec(lines[index]?.trim() ?? "");
  if (!requestLine) {
    if (lines.some((line) => line.trim())) {
      warnings.push(`跳过无法识别的请求块：${block.title || lines[index]?.trim() || "空块"}`);
    }
    return null;
  }
  const method = requestLine[1].toUpperCase() as HttpMethod;
  const url = requestLine[2];
  index += 1;

  const headers: KeyValue[] = [];
  for (; index < lines.length && lines[index].trim() !== ""; index += 1) {
    const raw = lines[index].trim();
    if (/^(?:#|\/\/)/.test(raw)) continue;
    if (raw.startsWith(">")) break;
    const match = HEADER_LINE.exec(raw);
    if (!match) {
      warnings.push(`忽略无法识别的请求头：${raw}`);
      continue;
    }
    headers.push({ id: uid(), key: match[1], value: match[2], enabled: true });
  }
  if (index < lines.length && lines[index].trim() === "") index += 1;

  const bodyLines: string[] = [];
  const handlerLines: string[] = [];
  let inHandler = false;
  for (; index < lines.length; index += 1) {
    const raw = lines[index];
    const trimmed = raw.trim();
    if (/^>\s*\{%/.test(trimmed)) {
      inHandler = true;
      handlerLines.push(trimmed.replace(/^>\s*\{%\s*/, ""));
      if (trimmed.includes("%}")) inHandler = false;
      continue;
    }
    if (inHandler) {
      handlerLines.push(trimmed.replace(/%\}\s*$/, ""));
      if (trimmed.includes("%}")) inHandler = false;
      continue;
    }
    if (/^>\s*/.test(trimmed)) {
      handlerLines.push(trimmed.replace(/^>\s*/, ""));
      continue;
    }
    bodyLines.push(raw);
  }

  let bodyText = bodyLines.join("\n").trim();
  const fileBody = /^<\s+(\S+)/.exec(bodyText);
  if (fileBody) {
    warnings.push(`请求体引用了外部文件 ${fileBody[1]}，导入后需手动填写`);
    bodyText = "";
  }
  if (handlerLines.length > 0) {
    const joined = handlerLines.join("\n").replace(/%\}\s*$/, "").trim();
    if (joined) {
      warnings.push("响应处理器使用 REST Client 的 client.* 方言，Reqora 运行时不兼容；原文已保存为后置脚本供人工改写。");
    }
  }

  const contentType = headers.find((header) => header.key.toLowerCase() === "content-type")?.value ?? "";
  const body = bodyText
    ? contentType.toLowerCase().includes("json")
      ? { type: "json" as const, content: bodyText }
      : { type: "raw" as const, content: bodyText, contentType: contentType || "text/plain" }
    : { type: "none" as const };

  const now = Date.now();
  return {
    ...emptyRequest(),
    id: uid(),
    name: block.title || `${method} ${url}`,
    description: description.join("\n"),
    method,
    url,
    headers,
    body,
    postScript: handlerLines.join("\n").replace(/%\}\s*$/, "").trim(),
    updatedAt: now,
    contentUpdatedAt: now,
  };
}

/** Import a single `.http` / `.rest` document into one collection. */
export function importHttpFile(text: string): ImportResult {
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  const warnings: string[] = [];
  const rows: KeyValue[] = [];
  for (const line of lines) {
    const match = VARIABLE_LINE.exec(line.trim());
    if (!match) continue;
    rows.push({ id: uid(), key: match[1], value: match[2].trim(), enabled: true });
  }
  const blocks = splitBlocks(lines);
  const items = blocks
    .map((block) => parseBlock(block, warnings))
    .filter((request): request is RequestDraft => request !== null);

  if (items.length === 0) {
    return {
      collections: [],
      environments: [],
      warnings: [...warnings, "没有找到可识别的请求：需要形如 GET https://... 的请求行"],
    };
  }
  return {
    collections: [{ name: "HTTP 文件导入", items }],
    environments: rows.length
      ? [{
          name: "HTTP 文件变量",
          variables: rows,
          initialVariables: rows.map((row) => ({ ...row, id: uid() })),
        }]
      : [],
    warnings,
  };
}
