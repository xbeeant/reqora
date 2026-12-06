/**
 * 供应链产物离线校验（node:test）。
 *
 * 只读取已生成的 sbom/ 产物、脚本 --help 输出，并跑一次 --ci --offline
 * 离线门禁，不发起任何网络请求，因此在无网络环境（例如 CI 上传产物后的
 * 离线校验步骤）也能通过。
 *
 * 复跑：node --test test/supplyChain.test.mjs
 */
import assert from "node:assert/strict";
import test from "node:test";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import process from "node:process";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import {
  loadExceptions,
  matchException,
  findingAdvisoryIds,
  normalizeSeverity,
} from "../scripts/supply-chain.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
// 默认校验仓库内 sbom/ 产物；可用 REQORA_SBOM_DIR 指向另一次生成的产物目录做本地复核。
const SBOM_DIR = path.resolve(process.env.REQORA_SBOM_DIR || path.join(ROOT, "sbom"));
const SCRIPT = path.join(ROOT, "scripts", "supply-chain.mjs");
const AUDIT_MD = path.join(SBOM_DIR, "dependency-audit.md");
const SUMMARY_MD = path.join(SBOM_DIR, "sbom-summary.md");

function findSbomFile() {
  const files = fs.existsSync(SBOM_DIR)
    ? fs.readdirSync(SBOM_DIR).filter((f) => f.endsWith(".cdx.json")).sort()
    : [];
  assert.ok(files.length > 0, "sbom/ 下应存在 reqora-<version>.cdx.json");
  return path.join(SBOM_DIR, files[files.length - 1]);
}

function readSbom() {
  return JSON.parse(fs.readFileSync(findSbomFile(), "utf8"));
}

test("生成的 SBOM 结构合法（CycloneDX 1.6）", () => {
  const bom = readSbom();
  assert.equal(bom.bomFormat, "CycloneDX");
  assert.equal(bom.specVersion, "1.6");
  assert.match(String(bom.serialNumber || ""), /^urn:uuid:/);
  assert.equal(typeof bom.version, "number");
  assert.ok(bom.metadata, "缺少 metadata");
  assert.ok(bom.metadata.timestamp, "缺少 metadata.timestamp");
  assert.ok(bom.metadata.tools, "缺少 metadata.tools");
  assert.ok(bom.metadata.component, "缺少 metadata.component");
  assert.equal(bom.metadata.component.type, "application");
  assert.ok(bom.metadata.component["bom-ref"], "缺少项目本体 bom-ref");
  assert.ok(bom.metadata.component.purl, "缺少项目本体 purl");
});

test("组件数量非零且 bom-ref 唯一", () => {
  const bom = readSbom();
  assert.ok(Array.isArray(bom.components), "components 必须是数组");
  assert.ok(bom.components.length > 0, "components 数量必须非零");
  const refs = bom.components.map((c) => c["bom-ref"]);
  assert.equal(new Set(refs).size, refs.length, "组件 bom-ref 必须唯一");
  assert.ok(!refs.includes(bom.metadata.component["bom-ref"]), "项目本体 bom-ref 不能与组件冲突");
  for (const c of bom.components) {
    for (const k of ["type", "name", "version", "purl", "bom-ref", "scope", "group"]) {
      assert.ok(c[k], `组件 ${c["bom-ref"]} 缺少字段 ${k}`);
    }
    assert.ok(["npm", "cargo", "maven"].includes(c.group), `未知生态 group: ${c.group}`);
  }
});

test("dependencies 引用完整，且存在项目本体 → 直接依赖关系", () => {
  const bom = readSbom();
  assert.ok(Array.isArray(bom.dependencies), "dependencies 必须是数组");
  const allRefs = new Set([
    ...bom.components.map((c) => c["bom-ref"]),
    bom.metadata.component["bom-ref"],
  ]);
  for (const d of bom.dependencies) {
    assert.ok(allRefs.has(d.ref), `dependencies[].ref 不存在: ${d.ref}`);
    for (const dep of d.dependsOn || []) {
      assert.ok(allRefs.has(dep), `dependsOn 引用的 ref 不存在: ${dep}`);
    }
  }
  const rootDep = bom.dependencies.find((d) => d.ref === bom.metadata.component["bom-ref"]);
  assert.ok(rootDep, "缺少项目本体的 dependencies 条目");
  assert.ok(rootDep.dependsOn && rootDep.dependsOn.length > 0, "项目本体 → 直接依赖关系不能为空");
});

test("dependency-audit.md 有明确结论且不含占位符", () => {
  assert.ok(fs.existsSync(AUDIT_MD), "缺少 sbom/dependency-audit.md");
  const md = fs.readFileSync(AUDIT_MD, "utf8");
  assert.ok(md.length > 200, "审计报告过短");
  assert.match(md, /工具不可用|无高危/, "报告需含「工具不可用」或「无高危」结论之一");
  const placeholder = /TODO|TBD|PLACEHOLDER|FIXME|待填写|待补充|\{\{[^}]*\}\}|<\s*(id|dir|version|name|value|insert|fill)\s*>/i;
  assert.ok(!placeholder.test(md), "审计报告不应含明显占位符");
});

test("sbom-summary.md 存在且含组件统计与复跑命令", () => {
  assert.ok(fs.existsSync(SUMMARY_MD), "缺少 sbom/sbom-summary.md");
  const md = fs.readFileSync(SUMMARY_MD, "utf8");
  assert.match(md, /组件统计/);
  assert.match(md, /node scripts\/supply-chain\.mjs/);
});

test("产物不暴露用户目录信息", () => {
  const home = os.homedir().replace(/[\\/]+$/, "");
  for (const file of [AUDIT_MD, SUMMARY_MD, findSbomFile()]) {
    const text = fs.readFileSync(file, "utf8");
    assert.ok(!text.includes(home), `${path.basename(file)} 暴露了当前用户目录 ${home}`);
    assert.ok(
      !/(?:\/Users|\/home)\/[^/\s"'`,;)]+/.test(text),
      `${path.basename(file)} 暴露了用户目录`,
    );
  }
});

test("scripts/supply-chain.mjs --help 子进程可正常退出", () => {
  const r = spawnSync(process.execPath, [SCRIPT, "--help"], {
    cwd: ROOT,
    encoding: "utf8",
    timeout: 30000,
  });
  assert.equal(r.error, undefined, `--help 启动失败: ${r.error?.message || ""}`);
  assert.equal(r.status, 0, `--help 应以 0 退出，实际 ${r.status}`);
  for (const flag of ["--ci", "--offline", "--out", "--help"]) {
    assert.ok(r.stdout.includes(flag), `--help 输出应包含 ${flag}`);
  }
  assert.ok(r.stdout.includes("风险接受例外"), "--help 应说明例外机制");
});

test("scripts/supply-chain.mjs --ci --offline 离线门禁可退出 0", { timeout: 90_000 }, () => {
  const out = fs.mkdtempSync(path.join(os.tmpdir(), "reqora-supply-chain-offline-"));
  try {
    const r = spawnSync(process.execPath, [SCRIPT, "--ci", "--offline", "--out", out], {
      cwd: ROOT,
      encoding: "utf8",
      timeout: 60000,
    });
    assert.equal(r.error, undefined, `--ci --offline 启动失败: ${r.error?.message || ""}`);
    assert.equal(r.status, 0, `--ci --offline 应通过离线门禁，实际 ${r.status}\n${r.stderr}`);
    assert.match(r.stdout, /通过（离线门禁）/, "离线模式应给出明确的离线门禁结论");
    assert.match(r.stdout, /联网审计未执行，本报告不构成漏洞结论/, "离线模式不得声称漏洞结论");
  } finally {
    fs.rmSync(out, { recursive: true, force: true });
  }
});

test("风险接受例外配置合法，且按 advisory / 生态 / 严重性精确匹配", () => {
  const state = loadExceptions();
  assert.deepEqual(state.errors, [], `例外配置无效：${state.errors.join("；")}`);
  assert.ok(state.exceptions.length > 0, "应至少登记一条例外");
  const ex = state.exceptions[0];
  assert.match(ex.advisory, /^(GHSA|CVE|RUSTSEC)-[a-z0-9-]+$/i, "advisory 编号格式不合法");
  assert.ok(ex.reason.length >= 10, "必须写明理由");
  assert.match(ex.reviewAfter, /^\d{4}-\d{2}-\d{2}$/, "必须有复审日期");
  assert.ok(ex.ecosystems.length > 0 && ex.severities.length > 0, "必须限定生态与严重性，禁止全局放行");

  const hit = { source: "npm audit", id: ex.advisory.toLowerCase(), component: "picomatch", severity: "HIGH" };
  assert.equal(matchException(hit, state.exceptions), ex, "同 advisory / 生态 / 严重性应命中");
  assert.equal(
    matchException({ ...hit, id: "GHSA-0000-0000-0000" }, state.exceptions),
    null,
    "其它 advisory 不能被放行",
  );
  assert.equal(
    matchException({ ...hit, source: "OSV", component: "pkg:cargo/picomatch@4.0.7" }, state.exceptions),
    null,
    "跨生态不能命中",
  );
  assert.equal(
    matchException({ ...hit, severity: "CRITICAL" }, state.exceptions),
    null,
    "严重性升级后不能再沿用旧例外",
  );
  const expired = { ...ex, expired: true };
  assert.equal(matchException(hit, [expired]), expired, "过期例外仍会命中，但由 --ci 判定为失效");

  const ids = findingAdvisoryIds({ id: "x", advisories: ["GHSA-fc5q-39xc-vjpf"] });
  assert.deepEqual([...ids].sort(), ["GHSA-FC5Q-39XC-VJPF", "X"], "advisory 匹配应大小写不敏感");
  assert.equal(normalizeSeverity("high"), "HIGH");
});

test("审计报告逐条留痕命中例外的发现，并单独列出例外", () => {
  const md = fs.readFileSync(AUDIT_MD, "utf8");
  assert.match(md, /### 4\.2 风险接受例外/, "报告应含例外清单");
  // 第 4 节的结论取决于本次审计工具的成功情况与发现数量，CI 与本地可能不同：
  //   - 有可靠高危且全部命中例外 → 「无未处置高危漏洞」
  //   - 可靠来源无高危 → 「无高危漏洞」
  //   - 关键工具不可用导致审计不完整 → 「未能完成完整审计」
  //   - 仍有未处置高危 → 「共发现 N 条未处置的 high/critical 级发现」
  // 因此这里校验「结论存在且与报告状态自洽」，而不是写死某一种结论。
  assert.match(
    md,
    /无未处置高危漏洞|无高危漏洞|未能完成完整审计|共发现 \*\*\d+\*\* 条未处置的 high\/critical 级发现/,
    "第 4 节应给出与本次审计状态一致的明确结论",
  );
  assert.ok(md.includes("GHSA-fc5q-39xc-vjpf"), "报告应含该 advisory 编号");
  // 例外清单本身（配置来源）应始终留痕，与它本次是否命中无关。
  assert.match(md, /\|\s*GHSA-fc5q-39xc-vjpf\s*\|.*\|\s*(有效|已过期（不再放行）)\s*\|/m, "4.2 节应列出例外条目");

  const detail = md.slice(md.indexOf("### 4.1"), md.indexOf("### 4.2"));
  const npmRows = detail.split(/\r?\n/).filter((l) => l.startsWith("| ") && l.includes("| npm audit |"));
  // npm audit 未取得可靠结果时 4.1 节可以没有它的发现；有则必须用 advisory 编号。
  for (const row of npmRows) {
    assert.match(row, /GHSA-[a-z0-9-]+|CVE-\d{4}-\d+/i, "npm audit 发现应使用 advisory 编号而非易变标题");
  }
  assert.match(fs.readFileSync(SUMMARY_MD, "utf8"), /风险接受例外/, "摘要应包含例外状态");
});
