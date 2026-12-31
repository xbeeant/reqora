/**
 * 极简 YAML 解析器：仅覆盖导入场景需要的常见子集（缩进映射、块列表、标量、
 * 字面量/折叠块、流式 {} []）。不支持锚点/别名/多文档/复杂键，遇到解析不了的
 * 结构直接抛带中文说明的 Error。
 *
 * 独立成模块供 OpenAPI / Insomnia / 测试资产导入器共用，无 transfer/ 内依赖。
 */

import { setOwn } from "../ownProperties.ts";

interface YLine {
  line: number; // 原始行号（1 起）
  indent: number;
  content: string;
}

export function parseMinimalYaml(text: string): unknown {
  if (text.startsWith("\uFEFF")) text = text.slice(1);
  const all: YLine[] = [];
  const rawLines = text.split(/\r?\n/);
  let blockParentIndent: number | null = null;
  for (let idx = 0; idx < rawLines.length; idx++) {
    const raw = rawLines[idx];
    const leading = raw.match(/^ */)?.[0].length ?? 0;
    const withoutIndent = raw.slice(leading);
    if (blockParentIndent !== null) {
      if (withoutIndent.trim() === "") {
        all.push({ line: idx + 1, indent: blockParentIndent + 1, content: "" });
        continue;
      }
      if (leading > blockParentIndent) {
        all.push({
          line: idx + 1,
          indent: leading,
          content: withoutIndent.replace(/\r$/, ""),
        });
        continue;
      }
      blockParentIndent = null;
    }
    if (/^ *\t/.test(raw)) {
      throw new Error(`YAML 解析失败：第 ${idx + 1} 行使用了 Tab 缩进，请改为空格缩进`);
    }
    if (/^\s*---\s*(#.*)?$/.test(raw)) {
      if (all.some((l) => l.content !== "")) break; // 第二个文档开始，忽略余下内容
      continue;
    }
    if (/^\s*\.\.\.\s*$/.test(raw)) break;
    const indent = leading;
    const content = withoutIndent.replace(/\r$/, "");
    if (content.trim() === "") continue;
    if (content.trimStart().startsWith("#")) continue;
    all.push({ line: idx + 1, indent, content });
    if (/:\s*[|>][+-]?\s*(?:#.*)?$/.test(content)) blockParentIndent = indent;
  }
  const first = all[0];
  if (!first) throw new Error("YAML 解析失败：没有可解析的内容");
  const [value, next] = parseYamlBlock(all, 0, first.indent);
  if (next < all.length) {
    throw new Error(`YAML 解析失败：第 ${all[next].line} 行附近结构无法识别（缩进或语法有误）`);
  }
  return value;
}

function isDashItem(content: string): boolean {
  return content === "-" || content.startsWith("- ");
}

function parseYamlBlock(items: YLine[], i: number, indent: number): [unknown, number] {
  const line = items[i];
  if (!line || line.indent < indent) return [null, i];
  return isDashItem(line.content) ? parseYamlSeq(items, i, indent) : parseYamlMap(items, i, indent);
}

function parseYamlSeq(items: YLine[], i: number, indent: number): [unknown[], number] {
  const out: unknown[] = [];
  while (i < items.length && items[i].indent === indent && isDashItem(items[i].content)) {
    const it = items[i];
    const restOffset = it.content.length - it.content.slice(1).trimStart().length; // “-”+空格数
    const rest = it.content.slice(restOffset);
    if (rest.trim() === "") {
      // “-” 后无内容：值为后续缩进的块
      if (i + 1 < items.length && items[i + 1].indent > indent) {
        const [v, ni] = parseYamlBlock(items, i + 1, items[i + 1].indent);
        out.push(v);
        i = ni;
      } else {
        out.push(null);
        i++;
      }
      continue;
    }
    const innerIndent = indent + restOffset;
    // 把 “- xxx” 重写为一个以 xxx 开头、缩进为 innerIndent 的行，再按块解析
    const rewritten = items.slice();
    rewritten[i] = { ...it, indent: innerIndent, content: rest };
    const [v, ni] = parseYamlBlock(rewritten, i, innerIndent);
    out.push(v);
    i = ni;
  }
  return [out, i];
}

/** 找到 key 后的 “:”（冒号后必须是结尾或空格），返回冒号下标；找不到返回 -1。 */
function findKeySeparator(s: string): number {
  if (s.startsWith("'") || s.startsWith('"')) {
    const quote = s[0];
    for (let i = 1; i < s.length; i++) {
      if (s[i] === "\\" && quote === '"') i++;
      else if (s[i] === quote) {
        let j = i + 1;
        while (j < s.length && s[j] === " ") j++;
        return s[j] === ":" ? j : -1;
      }
    }
    return -1;
  }
  for (let i = 0; i < s.length; i++) {
    if (s[i] === ":" && (i + 1 === s.length || s[i + 1] === " ")) return i;
  }
  return -1;
}

function parseYamlMap(items: YLine[], i: number, indent: number): [Record<string, unknown>, number] {
  const out: Record<string, unknown> = {};
  while (i < items.length) {
    const it = items[i];
    if (it.indent !== indent || isDashItem(it.content)) break;
    const sep = findKeySeparator(it.content);
    if (sep === -1) {
      throw new Error(`YAML 解析失败：第 ${it.line} 行无法识别（缺少 “key:” 形式的冒号）`);
    }
    const rawKey = it.content.slice(0, sep).trim();
    const key =
      (rawKey.startsWith("'") && rawKey.endsWith("'")) || (rawKey.startsWith('"') && rawKey.endsWith('"'))
        ? rawKey.slice(1, -1)
        : rawKey;
    const valueRaw = it.content.slice(sep + 1).trim();
    i++;
    if (valueRaw === "") {
      if (i < items.length && items[i].indent > indent) {
        const [v, ni] = parseYamlBlock(items, i, items[i].indent);
        setOwn(out, key, v);
        i = ni;
      } else {
        setOwn(out, key, null);
      }
    } else if (/^[|>][+-]?(?:\s+#.*)?$/.test(valueRaw)) {
      // 块标量：收集后续所有更深缩进的行
      const rawParts: YLine[] = [];
      while (i < items.length && items[i].indent > indent) {
        rawParts.push(items[i]);
        i++;
      }
      const baseIndent = rawParts
        .filter((line) => line.content !== "")
        .reduce((minimum, line) => Math.min(minimum, line.indent), Number.POSITIVE_INFINITY);
      const parts = rawParts.map((line) =>
        line.content === ""
          ? ""
          : `${" ".repeat(Math.max(0, line.indent - baseIndent))}${line.content}`,
      );
      if (valueRaw.startsWith(">")) {
        let folded = parts[0] ?? "";
        for (let index = 1; index < parts.length; index += 1) {
          const part = parts[index];
          if (part === "") folded += "\n";
          else if (parts[index - 1] === "") folded += part;
          else if (part.startsWith(" ") || parts[index - 1].startsWith(" ")) {
            folded += `\n${part}`;
          }
          else folded += ` ${part}`;
        }
        setOwn(
          out,
          key,
          valueRaw.startsWith(">-") ? folded.replace(/\n+$/, "") : folded,
        );
      } else {
        const literal = parts.join("\n");
        setOwn(
          out,
          key,
          valueRaw.startsWith("|-") ? literal.replace(/\n+$/, "") : literal,
        );
      }
    } else {
      setOwn(out, key, parseYamlScalar(valueRaw));
    }
  }
  return [out, i];
}

function indexOfComment(s: string): number {
  let quote: string | null = null;
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (quote) {
      if (c === "\\" && quote === '"') i++;
      else if (c === quote) quote = null;
    } else if (c === "'" || c === '"') {
      quote = c;
    } else if (c === "#" && (i === 0 || s[i - 1] === " ")) {
      return i;
    }
  }
  return -1;
}

function parseYamlScalar(input: string): unknown {
  let s = input.trim();
  if (s === "") return null;
  if (s !== "''" && s !== '""' && s[0] !== "'" && s[0] !== '"') {
    const cIdx = indexOfComment(s);
    if (cIdx !== -1) s = s.slice(0, cIdx).trim();
    if (s === "") return null;
  }
  if (s === "null" || s === "Null" || s === "~") return null;
  if (s === "true" || s === "True") return true;
  if (s === "false" || s === "False") return false;
  if (/^[+-]?\d+$/.test(s)) return parseInt(s, 10);
  if (/^[+-]?\d*\.\d+$/.test(s)) return parseFloat(s);
  if (s === "[]") return [];
  if (s === "{}") return {};
  if (s[0] === "[" || s[0] === "{") return parseYamlFlow(s);
  if (s.startsWith("'")) {
    // 单引号：'' 转义为 '
    let out = "";
    let closed = false;
    for (let i = 1; i < s.length; i++) {
      if (s[i] === "'") {
        if (s[i + 1] === "'") {
          out += "'";
          i++;
          continue;
        }
        closed = true;
        if (i !== s.length - 1) throw new Error("YAML 解析失败：单引号字符串格式有误");
        break;
      }
      out += s[i];
    }
    if (!closed) throw new Error("YAML 解析失败：引号未闭合");
    return out;
  }
  if (s.startsWith('"')) {
    let closed = false;
    for (let i = 1; i < s.length; i++) {
      if (s[i] === "\\") {
        i++;
      } else if (s[i] === '"') {
        closed = i === s.length - 1;
        break;
      }
    }
    if (!closed) throw new Error("YAML 解析失败：引号未闭合或双引号字符串格式有误");
    try {
      return JSON.parse(s);
    } catch {
      throw new Error("YAML 解析失败：双引号字符串转义无效");
    }
  }
  return s;
}

/** 流式集合解析：{a: 1, b: [x, y]} / [1, 2, {k: v}]。 */
function parseYamlFlow(input: string): unknown {
  let i = 0;
  const fail = (): Error => new Error(`YAML 解析失败：流式集合 “${input}” 语法有误`);
  const skipWs = () => {
    while (i < input.length && /\s/.test(input[i])) i++;
  };
  const parseKey = (): string => {
    skipWs();
    const c = input[i];
    if (c === "'" || c === '"') return parseQuoted(c);
    const start = i;
    while (i < input.length && !/[:},\]]/.test(input[i])) i++;
    return input.slice(start, i).trim();
  };
  const parseQuoted = (quote: string): string => {
    const start = i;
    i++;
    if (quote === '"') {
      while (i < input.length) {
        if (input[i] === "\\") {
          i += 2;
        } else if (input[i] === '"') {
          i++;
          const raw = input.slice(start, i);
          try {
            return JSON.parse(raw);
          } catch {
            throw fail();
          }
        } else {
          i++;
        }
      }
      throw fail();
    }
    let out = "";
    while (i < input.length) {
      if (input[i] === "'") {
        if (input[i + 1] === "'") {
          out += "'";
          i += 2;
          continue;
        }
        i++;
        return out;
      }
      out += input[i];
      i++;
    }
    throw fail();
  };
  const parseValue = (): unknown => {
    skipWs();
    if (i >= input.length) throw fail();
    const c = input[i];
    if (c === "{") {
      i++;
      const obj: Record<string, unknown> = {};
      skipWs();
      if (input[i] === "}") {
        i++;
        return obj;
      }
      for (;;) {
        const key = parseKey();
        skipWs();
        if (input[i] !== ":") throw fail();
        i++;
        setOwn(obj, key, parseValue());
        skipWs();
        if (input[i] === ",") {
          i++;
          skipWs();
          if (input[i] === "}") {
            i++;
            return obj;
          }
          continue;
        }
        if (input[i] === "}") {
          i++;
          return obj;
        }
        throw fail();
      }
    }
    if (c === "[") {
      i++;
      const arr: unknown[] = [];
      skipWs();
      if (input[i] === "]") {
        i++;
        return arr;
      }
      for (;;) {
        arr.push(parseValue());
        skipWs();
        if (input[i] === ",") {
          i++;
          skipWs();
          if (input[i] === "]") {
            i++;
            return arr;
          }
          continue;
        }
        if (input[i] === "]") {
          i++;
          return arr;
        }
        throw fail();
      }
    }
    if (c === "'" || c === '"') return parseQuoted(c);
    const start = i;
    while (i < input.length && !/[,}\]]/.test(input[i])) i++;
    return parseYamlScalar(input.slice(start, i));
  };
  const value = parseValue();
  skipWs();
  if (i < input.length) throw fail();
  return value;
}
