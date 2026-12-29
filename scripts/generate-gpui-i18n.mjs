#!/usr/bin/env node
/**
 * Generate the GPUI crate's embedded Web dictionary from `src/i18n/ns/*.ts`.
 *
 *   node scripts/generate-gpui-i18n.mjs          # write web_i18n.json
 *   node scripts/generate-gpui-i18n.mjs --check  # verify it is up to date
 *
 * Both the GPUI and Web shells read their shared localized strings from this
 * single generated artifact; `gpui_i18n.json` holds only GPUI-specific phrase
 * overrides and is verified for symmetry here.
 */
import fs from "node:fs";
import path from "node:path";
import process from "node:process";

const ROOT = path.resolve(import.meta.dirname, "..");
const NS_DIR = path.join(ROOT, "src", "i18n", "ns");
const TARGET = path.join(ROOT, "src-tauri", "crates", "reqora-gpui", "src", "web_i18n.json");
const OVERRIDES = path.join(ROOT, "src-tauri", "crates", "reqora-gpui", "src", "gpui_i18n.json");
const check = process.argv.includes("--check");

/** Extract the object body of `export const <lang> = { ... }`. */
function dictBody(source, lang) {
  const start = new RegExp(
    `export\\s+const\\s+${lang}\\s*(?::\\s*[^=]+?)?=\\s*\\{`,
  ).exec(source);
  if (!start) return "";
  let depth = 0;
  let quote = null;
  let escaped = false;
  let body = "";
  for (let i = start.index + start[0].length - 1; i < source.length; i++) {
    const ch = source[i];
    if (quote) {
      body += ch;
      if (escaped) escaped = false;
      else if (ch === "\\") escaped = true;
      else if (ch === quote) quote = null;
      continue;
    }
    if (ch === '"' || ch === "'" || ch === "`") {
      quote = ch;
      body += ch;
      continue;
    }
    if (ch === "{") depth++;
    else if (ch === "}") {
      depth--;
      if (depth === 0) break;
    }
    body += ch;
  }
  return body;
}

function unescapeTsString(raw) {
  let out = "";
  for (let i = 1; i < raw.length - 1; i++) {
    const ch = raw[i];
    if (ch === "\\" && i + 1 < raw.length - 1) {
      const next = raw[++i];
      if (next === "n") out += "\n";
      else if (next === "t") out += "\t";
      else if (next === "r") out += "\r";
      else if (next === "u") {
        out += String.fromCharCode(parseInt(raw.slice(i + 1, i + 5), 16));
        i += 4;
      } else out += next;
    } else out += ch;
  }
  return out;
}

function dictEntries(body) {
  const out = {};
  for (const match of body.matchAll(
    /^\s*["']([^"']+)["']\s*:\s*("(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*')\s*,/gm,
  )) {
    out[match[1]] = unescapeTsString(match[2]);
  }
  return out;
}

const zh = {};
const en = {};
for (const file of fs.readdirSync(NS_DIR).filter((name) => name.endsWith(".ts")).sort()) {
  const source = fs.readFileSync(path.join(NS_DIR, file), "utf8");
  Object.assign(zh, dictEntries(dictBody(source, "zh")));
  Object.assign(en, dictEntries(dictBody(source, "en")));
}

const generated = JSON.stringify({ zh, en });
const zhKeys = Object.keys(zh).sort();
const enKeys = Object.keys(en).sort();
if (zhKeys.length !== enKeys.length || zhKeys.some((key, i) => key !== enKeys[i])) {
  console.error("src/i18n/ns zh/en dictionaries are asymmetric");
  process.exit(1);
}

const overrides = JSON.parse(fs.readFileSync(OVERRIDES, "utf8"));
const overrideZhKeys = Object.keys(overrides.keys?.zh ?? {}).sort();
const overrideEnKeys = Object.keys(overrides.keys?.en ?? {}).sort();
if (JSON.stringify(overrideZhKeys) !== JSON.stringify(overrideEnKeys)) {
  console.error("gpui_i18n.json keys.zh/keys.en are asymmetric");
  process.exit(1);
}

const current = fs.existsSync(TARGET) ? fs.readFileSync(TARGET, "utf8") : "";
if (check) {
  if (current !== generated) {
    console.error("web_i18n.json is stale; run: node scripts/generate-gpui-i18n.mjs");
    process.exit(1);
  }
  console.log(`GPUI i18n dictionary up to date (${zhKeys.length} keys)`);
} else {
  fs.writeFileSync(TARGET, generated);
  console.log(`Generated ${path.relative(ROOT, TARGET)} with ${zhKeys.length} keys`);
}
