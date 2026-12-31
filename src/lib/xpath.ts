/**
 * Tiny, dependency-free XML/HTML reader and XPath subset evaluator.
 *
 * Yaak lets you inspect a response with JSONPath *or* XPath; reqora already
 * had JSONPath, so this module fills the XML side of that workflow. It is
 * deliberately tolerant of real-world markup (declarations, comments,
 * CDATA, unclosed HTML void tags, mismatched end tags) instead of trying to
 * be a validating XML parser. Supported XPath syntax:
 *
 *   /a/b      child path            //a        descendant-or-self
 *   /a/@id    attributes            /a/text()  text nodes
 *   *         any element           . / ..     self / parent
 *   [2]       positional            [last()]   last sibling
 *   [@k]      attribute exists      [@k='v']   attribute comparison
 *   [contains(@k,'v')]              [text()='v'] / [.='v']
 *   predicates joined with `and`
 *
 * Everything is bounded (node count, result count, serialized size) so a
 * hostile response cannot freeze the renderer.
 */

import { codePointLength, truncateCodePoints } from "./unicodeText.ts";
import { setOwn } from "./ownProperties.ts";

export type XmlNodeType = "document" | "element" | "text" | "attribute";

export interface XmlNode {
  type: XmlNodeType;
  name: string;
  attributes: Record<string, string>;
  children: XmlNode[];
  parent: XmlNode | null;
  value: string;
}

export interface XPathMatch {
  /** XPath of the matched node, e.g. `/catalog/book[2]/@isbn`. */
  path: string;
  /** Element text, attribute value, or the text node itself. */
  value: string;
  kind: XmlNodeType;
}

export interface XPathQuery {
  ok: boolean;
  matches: XPathMatch[];
  error?: string;
  truncated?: boolean;
}

const MAX_NODES = 50_000;
const MAX_TEXT = 20_000;
const MAX_SERIALIZED = 200_000;

// Ordinals among same-name element siblings are assigned once at parse time.
// Without this, a `//text()` over 5000 items re-scans thousands of siblings
// for every matched path.
const ELEMENT_ORDINAL = new WeakMap<XmlNode, number>();
const SIBLING_COUNTS = new WeakMap<XmlNode, Map<string, number>>();

const VOID_TAGS = new Set([
  "area", "base", "br", "col", "embed", "hr", "img", "input",
  "link", "meta", "param", "source", "track", "wbr",
]);

const ATTRIBUTE_PATTERN = /([^\s=/>]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+)))?/g;

function decodeEntities(text: string): string {
  if (!text.includes("&")) return text;
  return text.replace(/&(#x[0-9a-f]+|#\d+|amp|lt|gt|quot|apos);/gi, (all, code: string) => {
    switch (code.toLowerCase()) {
      case "amp": return "&";
      case "lt": return "<";
      case "gt": return ">";
      case "quot": return '"';
      case "apos": return "'";
    }
    if (code[0] !== "#") return all;
    const hex = code[1] === "x" || code[1] === "X";
    const value = Number.parseInt(code.slice(hex ? 2 : 1), hex ? 16 : 10);
    return Number.isFinite(value) &&
      value > 0 &&
      value <= 0x10ffff &&
      !(value >= 0xd800 && value <= 0xdfff)
      ? String.fromCodePoint(value)
      : all;
  });
}

function encodeEntities(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function makeNode(type: XmlNodeType, name: string, value = ""): XmlNode {
  return { type, name, attributes: {}, children: [], parent: null, value };
}

/** True when the body starts with something that looks like markup. */
export function isXmlLike(text: string): boolean {
  return /^\s*(?:<\?xml|<!--|<!DOCTYPE|<[A-Za-z][\w.:-]*(?:\s|\/?>))/i.test(text);
}

/**
 * Parse markup into a tolerant tree. Returns `null` when no element was
 * found, so callers can fall back to the plain text view.
 */
export function parseXml(input: string, maxNodes = MAX_NODES): XmlNode | null {
  const text = input.replace(/^\uFEFF/, "");
  const doc = makeNode("document", "#document");
  const stack: XmlNode[] = [doc];
  let count = 0;

  const add = (node: XmlNode, parent: XmlNode): boolean => {
    if (count >= maxNodes) return false;
    count += 1;
    node.parent = parent;
    parent.children.push(node);
    if (node.type === "element") {
      const name = node.name.toLowerCase();
      let counts = SIBLING_COUNTS.get(parent);
      if (!counts) {
        counts = new Map();
        SIBLING_COUNTS.set(parent, counts);
      }
      const ordinal = (counts.get(name) ?? 0) + 1;
      counts.set(name, ordinal);
      ELEMENT_ORDINAL.set(node, ordinal);
    }
    return true;
  };
  const addText = (raw: string, decoded = true): void => {
    if (!raw) return;
    const value = (decoded ? decodeEntities(raw) : raw).trim();
    if (value) add(makeNode("text", "#text", value), stack[stack.length - 1]);
  };

  let i = 0;
  while (i < text.length) {
    const lt = text.indexOf("<", i);
    if (lt < 0) {
      addText(text.slice(i));
      break;
    }
    if (lt > i) addText(text.slice(i, lt));

    if (text.startsWith("<!--", lt)) {
      const end = text.indexOf("-->", lt + 4);
      i = end < 0 ? text.length : end + 3;
      continue;
    }
    if (text.startsWith("<![CDATA[", lt)) {
      const end = text.indexOf("]]>", lt + 9);
      if (end < 0) {
        addText(text.slice(lt + 9), false);
        i = text.length;
      } else {
        addText(text.slice(lt + 9, end), false);
        i = end + 3;
      }
      continue;
    }
    if (text.startsWith("<?", lt)) {
      const end = text.indexOf("?>", lt + 2);
      i = end < 0 ? text.length : end + 2;
      continue;
    }
    if (text.startsWith("<!", lt)) {
      const end = text.indexOf(">", lt + 2);
      i = end < 0 ? text.length : end + 1;
      continue;
    }

    let j = lt + 1;
    let quote = "";
    for (; j < text.length; j += 1) {
      const ch = text[j];
      if (quote) {
        if (ch === quote) quote = "";
      } else if (ch === '"' || ch === "'") {
        quote = ch;
      } else if (ch === ">") {
        break;
      }
    }
    if (j >= text.length) {
      addText(text.slice(lt));
      break;
    }
    const raw = text.slice(lt + 1, j).trim();
    i = j + 1;

    if (raw.startsWith("/")) {
      const name = raw.slice(1).trim().toLowerCase();
      for (let k = stack.length - 1; k > 0; k -= 1) {
        if (stack[k].name.toLowerCase() === name) {
          stack.length = k;
          break;
        }
      }
      continue;
    }

    const selfClosing = raw.endsWith("/");
    const body = selfClosing ? raw.slice(0, -1).trim() : raw;
    const nameMatch = /^([^\s/>]+)/.exec(body);
    if (!nameMatch) continue;
    const element = makeNode("element", nameMatch[1]);
    ATTRIBUTE_PATTERN.lastIndex = 0;
    for (const match of body.slice(nameMatch[0].length).matchAll(ATTRIBUTE_PATTERN)) {
      setOwn(
        element.attributes,
        match[1].toLowerCase(),
        decodeEntities(match[2] ?? match[3] ?? match[4] ?? ""),
      );
    }
    if (!add(element, stack[stack.length - 1])) break;
    if (!selfClosing && !VOID_TAGS.has(element.name.toLowerCase())) stack.push(element);
  }

  return doc.children.some((child) => child.type === "element") ? doc : null;
}

/** Collapsed descendant text of a node. */
export function textValue(node: XmlNode): string {
  const parts: string[] = [];
  // Track the joined length incrementally: the old `parts.join(" ")` check at
  // every node made large subtrees quadratic (20k children took seconds).
  let joinedLength = 0;
  const visit = (current: XmlNode): void => {
    if (joinedLength >= MAX_TEXT) return;
    if (current.type === "text" || current.type === "attribute") {
      parts.push(current.value);
      joinedLength += codePointLength(current.value) + (parts.length > 1 ? 1 : 0);
    }
    for (const child of current.children) visit(child);
  };
  visit(node);
  return truncateCodePoints(parts.join(" ").replace(/\s+/g, " ").trim(), MAX_TEXT);
}

/** Stable XPath for a node, numbered among same-name siblings. */
export function nodePath(node: XmlNode): string {
  const parts: string[] = [];
  let current: XmlNode | null = node;
  while (current && current.type !== "document") {
    if (current.type === "attribute") {
      parts.unshift(`@${current.name}`);
      current = current.parent;
      continue;
    }
    if (current.type === "text") {
      parts.unshift("text()");
      current = current.parent;
      continue;
    }
    const parent = current.parent;
    const cachedIndex = ELEMENT_ORDINAL.get(current);
    let index = cachedIndex ?? 1;
    if (cachedIndex === undefined && parent) {
      for (const sibling of parent.children) {
        if (sibling === current) break;
        if (sibling.type === "element" && sibling.name.toLowerCase() === current.name.toLowerCase()) index += 1;
      }
    }
    parts.unshift(`${current.name}${index > 1 ? `[${index}]` : ""}`);
    current = parent;
  }
  return `/${parts.join("/")}`;
}

/** Indented XML/HTML for the tree view. Bounded to `maxChars`. */
export function serializeXml(doc: XmlNode | null, maxChars = MAX_SERIALIZED): string {
  if (!doc) return "";
  const parts: string[] = [];
  let length = 0;
  const emit = (text: string): void => {
    if (length >= maxChars) return;
    parts.push(text);
    length += codePointLength(text);
  };
  const visit = (node: XmlNode, depth: number): void => {
    if (length >= maxChars) return;
    const pad = "  ".repeat(Math.min(depth, 20));
    if (node.type === "text") {
      emit(`${pad}${node.value}`);
      return;
    }
    if (node.type !== "element") {
      for (const child of node.children) visit(child, depth);
      return;
    }
    const attrs = Object.entries(node.attributes)
      .map(([key, value]) => ` ${key}="${encodeEntities(value)}"`)
      .join("");
    const children = node.children.filter((child) => child.type !== "text" || child.value.trim());
    if (children.length === 0) {
      emit(`${pad}<${node.name}${attrs}/>`);
      return;
    }
    emit(`${pad}<${node.name}${attrs}>`);
    if (children.every((child) => child.type === "text")) {
      emit(children.map((child) => child.value.trim()).join(" "));
    } else {
      emit("\n");
      for (const child of children) {
        visit(child, depth + 1);
        emit("\n");
      }
      emit(pad);
    }
    emit(`</${node.name}>`);
  };
  for (const child of doc.children) {
    visit(child, 0);
    emit("\n");
  }
  return truncateCodePoints(parts.join(""), maxChars);
}

// ----------------------------------------------------------- expression ----

interface Step {
  axis: "child" | "attribute" | "descendant" | "self" | "parent";
  name: string;
  predicates: string[];
  descendant: boolean;
}

/** Split on `/` and `//`, ignoring separators inside predicates or quotes. */
function splitSteps(expression: string): { raw: string; descendant: boolean }[] {
  const steps: { raw: string; descendant: boolean }[] = [];
  let buffer = "";
  let quote = "";
  let brackets = 0;
  let parens = 0;
  let descendant = false;
  for (let i = 0; i < expression.length; i += 1) {
    const ch = expression[i];
    if (quote) {
      buffer += ch;
      if (ch === quote) quote = "";
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
      buffer += ch;
      continue;
    }
    if (ch === "[") brackets += 1;
    else if (ch === "]") brackets -= 1;
    else if (ch === "(") parens += 1;
    else if (ch === ")") parens -= 1;
    if (ch === "/" && brackets === 0 && parens === 0) {
      if (buffer.trim()) steps.push({ raw: buffer.trim(), descendant });
      buffer = "";
      descendant = expression[i + 1] === "/";
      if (descendant) i += 1;
      continue;
    }
    buffer += ch;
  }
  if (buffer.trim()) steps.push({ raw: buffer.trim(), descendant });
  return steps;
}

/** Split `[a][b]` into `a`, `b`, respecting nested brackets and quotes. */
function splitPredicates(text: string): string[] {
  const out: string[] = [];
  let quote = "";
  let depth = 0;
  let start = -1;
  for (let i = 0; i < text.length; i += 1) {
    const ch = text[i];
    if (quote) {
      if (ch === quote) quote = "";
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
      continue;
    }
    if (ch === "[") {
      if (depth === 0) start = i + 1;
      depth += 1;
    } else if (ch === "]") {
      depth -= 1;
      if (depth === 0 && start >= 0) out.push(text.slice(start, i));
    }
  }
  return out;
}

function parseStep(raw: string, descendant: boolean): Step {
  let rest = raw.trim();
  let axis: Step["axis"] = "child";
  if (rest.startsWith("@")) {
    axis = "attribute";
    rest = rest.slice(1);
  } else {
    const match = /^(child|attribute|descendant|self|parent)::/.exec(rest);
    if (match) {
      axis = match[1] as Step["axis"];
      rest = rest.slice(match[0].length);
    }
  }
  if (rest === ".") return { axis: "self", name: "", predicates: [], descendant: false };
  if (rest === "..") return { axis: "parent", name: "", predicates: [], descendant: false };
  const bracket = rest.indexOf("[");
  const name = (bracket >= 0 ? rest.slice(0, bracket) : rest).trim().toLowerCase();
  return {
    axis,
    name,
    predicates: bracket >= 0 ? splitPredicates(rest.slice(bracket)) : [],
    descendant,
  };
}

function matchesName(node: XmlNode, step: Step): boolean {
  if (step.name === "*" || step.name === "node()") return true;
  if (step.name === "text()") return node.type === "text";
  if (step.axis === "attribute") return node.name.toLowerCase() === step.name;
  return node.type === "element" && node.name.toLowerCase() === step.name;
}

function candidates(node: XmlNode, step: Step): XmlNode[] {
  if (step.axis === "self") return [node];
  if (step.axis === "parent") return node.parent ? [node.parent] : [];
  if (step.axis === "attribute") {
    if (node.type !== "element") return [];
    const attributes = Object.keys(node.attributes).map((key) => {
      const attr = makeNode("attribute", key, node.attributes[key]);
      attr.parent = node;
      return attr;
    });
    return step.name === "*" || step.name === "node()"
      ? attributes
      : attributes.filter((attr) => attr.name.toLowerCase() === step.name);
  }
  // Descendant queries are the common case (`//item[...]`). Collect only the
  // nodes whose name can match instead of materializing every descendant and
  // then filtering it away; visit order stays node-first, then pre-order.
  if (step.descendant || step.axis === "descendant") {
    const out: XmlNode[] = [];
    const visit = (current: XmlNode): void => {
      if (matchesName(current, step)) out.push(current);
      for (const child of current.children) visit(child);
    };
    visit(node);
    return out;
  }
  return node.children.filter((candidate) => matchesName(candidate, step));
}

function unquote(text: string): string {
  const value = text.trim();
  if (value.length >= 2 && (value[0] === '"' || value[0] === "'") && value[value.length - 1] === value[0]) {
    return decodeEntities(value.slice(1, -1));
  }
  return decodeEntities(value);
}

function operand(expression: string, node: XmlNode): string | null {
  const text = expression.trim();
  if (text === "." || text.toLowerCase() === "text()") return textValue(node);
  if (text.startsWith("@")) {
    const key = text.slice(1).toLowerCase();
    if (node.type === "attribute") return node.name.toLowerCase() === key ? node.value : null;
    return Object.prototype.hasOwnProperty.call(node.attributes, key)
      ? node.attributes[key]
      : null;
  }
  if (/^(['"]).*\1$/.test(text)) return unquote(text);
  const child = node.children.find(
    (item) => item.type === "element" && item.name.toLowerCase() === text.toLowerCase(),
  );
  return child ? textValue(child) : null;
}

/** Split top-level `and` without touching `and` inside quotes/functions. */
function splitAnd(predicate: string): string[] {
  const parts: string[] = [];
  let quote = "";
  let depth = 0;
  let start = 0;
  const lower = predicate.toLowerCase();
  for (let i = 0; i < lower.length; i += 1) {
    const ch = predicate[i];
    if (quote) {
      if (ch === quote) quote = "";
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
      continue;
    }
    if (ch === "(" || ch === "[") depth += 1;
    else if (ch === ")" || ch === "]") depth -= 1;
    if (depth === 0 && lower.startsWith(" and ", i)) {
      parts.push(predicate.slice(start, i));
      i += 4;
      start = i + 1;
    }
  }
  parts.push(predicate.slice(start));
  return parts;
}

function compare(left: string, operator: string, right: string): boolean {
  const a = Number(left);
  const b = Number(right);
  const numeric = operator !== "=" && operator !== "!=" && Number.isFinite(a) && Number.isFinite(b);
  const x = numeric ? a : left;
  const y = numeric ? b : right;
  switch (operator) {
    case "=": return left === right;
    case "!=": return left !== right;
    case ">": return x > y;
    case ">=": return x >= y;
    case "<": return x < y;
    case "<=": return x <= y;
    default: return false;
  }
}

function evalClause(clause: string, context: XmlNode[], index: number): boolean {
  const text = clause.trim();
  const node = context[index];
  if (!node) return false;
  if (/^\d+$/.test(text)) return index + 1 === Number(text);
  if (/^last\(\)$/i.test(text)) return index === context.length - 1;
  let match = /^contains\(\s*(.+?)\s*,\s*(.+?)\s*\)$/i.exec(text);
  if (match) return (operand(match[1], node) ?? "").includes(unquote(match[2]));
  match = /^starts-with\(\s*(.+?)\s*,\s*(.+?)\s*\)$/i.exec(text);
  if (match) return (operand(match[1], node) ?? "").startsWith(unquote(match[2]));
  match = /^not\(\s*(.+?)\s*\)$/i.exec(text);
  if (match) return !evalClause(match[1], context, index);
  match = /^(.+?)\s*(!=|>=|<=|=|>|<)\s*(['"])(.*?)\3$/.exec(text);
  if (!match) match = /^(.+?)\s*(!=|>=|<=|=|>|<)\s*([^\s[\]]+)$/.exec(text);
  if (match) {
    const left = operand(match[1], node);
    return left !== null && compare(left, match[2], unquote(match[4] ?? match[3]));
  }
  return operand(text, node) !== null;
}

function evalPredicate(predicate: string, context: XmlNode[], index: number): boolean {
  return splitAnd(predicate).every((clause) => evalClause(clause, context, index));
}

/**
 * Evaluate an XPath subset against a parsed document. Results are capped so
 * a `//*` on a huge response cannot allocate without bound.
 */
export function queryXPath(
  doc: XmlNode | null,
  expression: string,
  limit = 2000,
): XPathQuery {
  if (!doc) return { ok: false, matches: [], error: "没有可解析的 XML 文档" };
  const trimmed = expression.trim();
  if (!trimmed) return { ok: true, matches: [] };
  if (/\/{3,}|\/$/.test(trimmed)) return { ok: false, matches: [], error: "XPath 表达式无效" };
  try {
    const steps = splitSteps(trimmed);
    if (steps.length === 0) return { ok: false, matches: [], error: "XPath 表达式无效" };
    let nodes: XmlNode[] = [doc];
    for (const item of steps) {
      const step = parseStep(item.raw, item.descendant);
      const next: XmlNode[] = [];
      const seen = new Set<XmlNode>();
      for (const node of nodes) {
        const pool = candidates(node, step);
        for (let index = 0; index < pool.length; index += 1) {
          if (!step.predicates.every((predicate) => evalPredicate(predicate, pool, index))) continue;
          const candidate = pool[index];
          if (!seen.has(candidate)) {
            seen.add(candidate);
            next.push(candidate);
          }
        }
      }
      nodes = next;
    }
    const matches: XPathMatch[] = [];
    let truncated = false;
    for (const node of nodes) {
      if (matches.length >= limit) {
        truncated = true;
        break;
      }
      matches.push({
        path: nodePath(node),
        value: textValue(node),
        kind: node.type,
      });
    }
    return { ok: true, matches, truncated };
  } catch (error) {
    return { ok: false, matches: [], error: error instanceof Error ? error.message : String(error) };
  }
}
