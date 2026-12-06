/**
 * Bruno `.bru` / OpenCollection import — the reverse of `exportFormats`' Bruno
 * renderer. Bruno stores one HTTP request per `.bru` file as a sequence of
 * named blocks (`meta {}`, `get {}`, `headers {}`, `body:json {}`, ...). The
 * importer is deliberately tolerant: unknown blocks are kept as warnings
 * instead of failing, and scripts are preserved verbatim (bru.* dialect is
 * documented as incompatible with Reqora's pm.* runtime).
 */
import type { AssertionSpec, HttpMethod, KeyValue, RequestDraft } from "../../types.ts";
import { uid } from "../id.ts";
import { emptyRequest } from "../defaults.ts";
import type { ImportResult } from "./shared.ts";

interface Block {
  header: string;
  lines: string[];
}

/** Split a `.bru` file into top-level blocks, tracking brace depth. */
export function parseBruBlocks(text: string): Block[] {
  const blocks: Block[] = [];
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  let current: Block | null = null;
  let depth = 0;
  for (const raw of lines) {
    const line = raw.trimEnd();
    if (!current) {
      if (/^[A-Za-z_][\w:.-]*\s*\{\s*$/.test(line.trim())) {
        current = { header: line.trim().replace(/\s*\{$/, ""), lines: [] };
        depth = 1;
      }
      continue;
    }
    const trimmed = line.trim();
    if (trimmed === "}") {
      depth -= 1;
      if (depth <= 0) {
        blocks.push(current);
        current = null;
        depth = 0;
      }
      continue;
    }
    if (/\{$/.test(trimmed)) depth += 1;
    current.lines.push(line.replace(/^\s{2}/, ""));
  }
  return blocks;
}

/** Parse a single `.bru` request file into a Reqora request draft. */
export function importBru(text: string): ImportResult {
  const warnings: string[] = [];
  const blocks = parseBruBlocks(text);
  if (blocks.length === 0) {
    return { collections: [], environments: [], warnings: ["不是有效的 Bruno .bru 文件：找不到任何块"] };
  }

  const meta = blocks.find((block) => block.header === "meta");
  const methodBlock = blocks.find((block) =>
    /^(get|post|put|patch|delete|head|options|trace|connect)$/i.test(block.header),
  );
  const name = meta?.lines.map((line) => /^name\s*:\s*(.*)$/i.exec(line.trim())?.[1]).find(Boolean)?.trim()
    || "Bruno 请求";
  const method = (methodBlock?.header ?? "GET").toUpperCase() as HttpMethod;

  let url = "";
  let bodyMode = "none";
  for (const line of methodBlock?.lines ?? []) {
    const match = /^(url|body|auth)\s*:\s*(.*)$/i.exec(line.trim());
    if (!match) continue;
    if (match[1].toLowerCase() === "url") url = match[2].trim();
    if (match[1].toLowerCase() === "body") bodyMode = match[2].trim().toLowerCase();
  }

  const toRows = (lines: string[]): KeyValue[] =>
    lines
      .map((line) => line.trim())
      .filter((line) => line && !line.startsWith("//"))
      .map((line) => {
        const enabled = !line.startsWith("~");
        const clean = enabled ? line : line.slice(1);
        const colon = clean.indexOf(":");
        if (colon < 0) return null;
        return {
          id: uid(),
          key: clean.slice(0, colon).trim(),
          value: clean.slice(colon + 1).trim(),
          enabled,
        };
      })
      .filter((row): row is KeyValue => row !== null && row.key.length > 0);

  const headers = toRows(blocks.find((block) => block.header === "headers")?.lines ?? []);
  const query = toRows(blocks.find((block) => block.header === "params")?.lines ?? []);

  const bodyBlock = blocks.find((block) => /^body:/i.test(block.header));
  const bodyText = bodyBlock?.lines.join("\n").trim() ?? "";
  const body =
    bodyMode === "json" || bodyBlock?.header.toLowerCase().startsWith("body:json")
      ? { type: "json" as const, content: bodyText }
      : { type: "none" as const };

  const preScript = blocks.find((block) => block.header === "script:pre-request")?.lines.join("\n").trim() ?? "";
  const postScript = blocks.find((block) => block.header === "tests")?.lines.join("\n").trim() ?? "";

  const assertions: AssertionSpec[] = [];
  for (const line of blocks.find((block) => block.header === "assert")?.lines ?? []) {
    const match = /^(.+?)\s*:\s*(eq|neq|gt|gte|lt|lte|contains|regex)\s+(.+)$/i.exec(line.trim());
    if (!match) continue;
    const [, path, op, value] = match;
    const source = path === "res.status" ? "status" : path.startsWith("res.headers.") ? "header" : "json";
    const rawOp = op.toLowerCase();
    const mapped = rawOp === "neq" ? "ne" : rawOp === "regex" ? "matches" : rawOp;
    assertions.push({
      id: uid(),
      enabled: true,
      name: path,
      source,
      path: source === "header" ? path.slice("res.headers.".length) : path,
      op: mapped as AssertionSpec["op"],
      value: value.trim(),
    });
  }

  const unknown = blocks
    .map((block) => block.header)
    .filter((header) =>
      !["meta", "headers", "params", "assert", "tests", "script:pre-request"].includes(header.toLowerCase())
      && !/^(get|post|put|patch|delete|head|options|trace|connect|body:)/i.test(header),
    );
  if (unknown.length) warnings.push(`Bruno 块未识别，已忽略：${unknown.join(", ")}`);
  if (/\bbru\./.test(`${preScript}\n${postScript}`)) {
    warnings.push("脚本含 Bruno 方言 bru.*；Reqora 运行时不兼容，原文保留供人工改写。");
  }

  const now = Date.now();
  const request: RequestDraft = {
    ...emptyRequest(),
    id: uid(),
    name,
    method,
    url,
    headers,
    query,
    body,
    preScript,
    postScript,
    assertions,
    updatedAt: now,
    contentUpdatedAt: now,
  };
  return {
    collections: [{ name: "Bruno 导入", items: [request] }],
    environments: [],
    warnings,
  };
}
