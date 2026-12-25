/**
 * 双实现对称性契约（TS 侧）。
 *
 * `src/lib/template.ts` 与 `src-tauri/crates/reqora-core/src/service/template.rs`
 * 是同一套模板语义的两份实现：桌面端以后者为准，CLI / MCP 以前者为准。
 * 本测试与 Rust 侧的 `shared_golden_vectors` 共同读取
 * `test/fixtures/dual/template-vectors.json`，任一侧改了语义而另一侧没跟上，
 * 至少一侧会变红。新增模板行为时，先在 vector 文件登记期望。
 *
 * 复跑：node --test test/dualImplementation.test.mjs
 */
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import { missingVariables, substitute } from "../src/lib/template.ts";
import { toWireSpec } from "../src/lib/wireSpec.ts";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const VECTORS = path.join(ROOT, "test/fixtures/dual/template-vectors.json");
const WIRE_VECTORS = path.join(ROOT, "test/fixtures/dual/wire-spec-vectors.json");

function loadVectors() {
  const doc = JSON.parse(fs.readFileSync(VECTORS, "utf8"));
  assert.ok(Array.isArray(doc.cases) && doc.cases.length > 0, "vector 文件必须含 cases[]");
  return doc.cases;
}

test("模板解析与 Rust 实现共享 golden vectors", () => {
  for (const c of loadVectors()) {
    const disabled = new Set(c.disabled || []);
    const variables = Object.fromEntries(
      Object.entries(c.variables || {}).filter(([k]) => !disabled.has(k)),
    );
    assert.equal(
      substitute(c.input, variables),
      c.expected,
      `substitute：${c.name}`,
    );
    const missing = missingVariables(c.input, variables);
    assert.deepEqual(
      [...missing].sort(),
      [...c.missing].sort(),
      `missingVariables：${c.name}`,
    );
  }
});

test("wire spec 与 Rust 单构造器共享 golden vectors", () => {
  const doc = JSON.parse(fs.readFileSync(WIRE_VECTORS, "utf8"));
  assert.ok(Array.isArray(doc.cases) && doc.cases.length > 0, "wire vector 文件必须含 cases[]");
  for (const c of doc.cases) {
    const actual = JSON.parse(JSON.stringify(
      toWireSpec(c.draft, { variables: c.variables ?? {}, settings: c.settings ?? {} }),
    ));
    assert.deepEqual(
      actual,
      c.expected,
      `toWireSpec：${c.name}`,
    );
  }
});
