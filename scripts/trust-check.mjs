#!/usr/bin/env node
// Reqora external-trust evidence harness (reqora.trust.v1).
// Runs a deterministic set of local, offline checks and emits a compact JSON
// report. No network, no timestamps by default, no response bodies/secrets.

import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import process from "node:process";

import { redactFreeText } from "../src/lib/redact.ts";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const NPM = process.platform === "win32" ? "npm.cmd" : "npm";

function parseArgs(argv) {
  const args = { out: null, full: false, timestamp: false, help: false };
  for (let i = 0; i < argv.length; i += 1) {
    const token = argv[i];
    if (token === "--out") args.out = resolve(argv[++i] ?? "");
    else if (token === "--full") args.full = true;
    else if (token === "--timestamp") args.timestamp = true;
    else if (token === "--help" || token === "-h") args.help = true;
  }
  return args;
}

function usage() {
  return `Reqora 外部可信度自检（reqora.trust.v1）

用法：
  node scripts/trust-check.mjs [--full] [--out <file>] [--timestamp]

  --full       追加全量单测、供应链离线门禁与 Rust lib 测试
  --out <file> 写入 JSON 证据（默认只打印）
  --timestamp  显式写入生成时间（默认不写，保证可复现）`;
}

function git(cmd) {
  const result = spawnSync("git", cmd, { cwd: ROOT, encoding: "utf8" });
  return result.status === 0 ? String(result.stdout).trim() : null;
}

// Longest first: on Windows tmpdir() lives under homedir(), so replacing the
// home path first would hide the temp prefix and leave a user directory behind.
const LOCAL_PATHS = [
  [tmpdir(), "<tmp>"],
  [homedir(), "<home>"],
].filter(([value]) => Boolean(value));

function sanitize(text) {
  let out = redactFreeText(text);
  for (const [path, label] of LOCAL_PATHS) out = out.split(path).join(label);
  return out;
}

function run(name, command, cmdArgs, { timeout = 180_000 } = {}) {
  const started = Date.now();
  const result = spawnSync(command, cmdArgs, {
    cwd: ROOT,
    encoding: "utf8",
    timeout,
    env: process.env,
    // Windows npm is a .cmd shim; Node requires shell:true to spawn it.
    shell: command === NPM && process.platform === "win32",
  });
  const output = sanitize(`${result.stdout ?? ""}${result.stderr ?? ""}`.trim());
  const lines = output.split(/\r?\n/).filter(Boolean);
  return {
    name,
    command: sanitize([command, ...cmdArgs].join(" ")),
    exitCode: result.status ?? -1,
    ok: result.status === 0 && !result.error,
    durationMs: Date.now() - started,
    summary: lines.slice(-12),
    error: result.error ? sanitize(String(result.error.message)) : null,
  };
}

function loadDryRun() {
  const dir = mkdtempSync(join(tmpdir(), "reqora-trust-"));
  try {
    const snapshotPath = join(dir, "snapshot.json");
    const k6Path = join(dir, "load.js");
    writeFileSync(snapshotPath, JSON.stringify({
      collections: [{
        id: "trust-col",
        name: "Trust",
        items: [{
          id: "trust-req",
          name: "Health",
          method: "GET",
          url: "http://127.0.0.1:1/health",
          headers: [],
          query: [],
          body: { type: "none" },
          auth: { type: "none" },
        }],
      }],
      environments: [],
    }), "utf8");
    return run("loadtest-dry-run", process.execPath, [
      join(ROOT, "bin/loadtest.mjs"),
      "--snapshot", snapshotPath,
      "--collection", "Trust",
      "--iterations", "2",
      "--concurrency", "1",
      "--dry-run",
      "--emit-k6", k6Path,
    ], { timeout: 30_000 });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

export function buildTrustReport({ full = false, timestamp = false } = {}) {
  const checks = [
    run("typecheck", NPM, ["run", "typecheck"]),
    run("i18n", NPM, ["run", "i18n:check"]),
    run("contract", NPM, ["run", "contract:check"]),
    run("bench", process.execPath, ["scripts/bench.mjs", "--json", "--check"]),
    run("loadtest-help", process.execPath, ["bin/loadtest.mjs", "--help"], { timeout: 30_000 }),
    run("collection-doc-help", process.execPath, ["bin/collection-doc.mjs", "--help"], { timeout: 30_000 }),
    loadDryRun(),
  ];
  if (full) {
    checks.push(
      run("unit-tests", NPM, ["test"], { timeout: 300_000 }),
      run("supply-chain-offline", NPM, ["run", "supply-chain", "--", "--ci", "--offline"], { timeout: 180_000 }),
      run("rust-lib-tests", NPM, ["run", "cargo:test"], { timeout: 600_000 }),
    );
  }
  const report = {
    schema: "reqora.trust.v1",
    ...(timestamp ? { generatedAt: new Date().toISOString() } : {}),
    environment: {
      platform: process.platform,
      arch: process.arch,
      node: process.version,
      commit: git(["rev-parse", "--short", "HEAD"]),
      profile: full ? "full" : "quick",
    },
    policy: {
      network: "none",
      evidence: "聚合命令输出摘要，不含响应体、请求体或明文凭据",
      desktopMetrics: "无 release/GUI 环境时 bench 标注 unavailable，不编造数值",
    },
    checks,
    ok: checks.every((check) => check.ok),
  };
  return report;
}

export async function main(argv = process.argv.slice(2)) {
  const args = parseArgs(argv);
  if (args.help) {
    console.log(usage());
    return 0;
  }
  const report = buildTrustReport(args);
  const text = `${JSON.stringify(report, null, 2)}\n`;
  if (args.out) writeFileSync(args.out, text, "utf8");
  else console.log(text);
  const failed = report.checks.filter((check) => !check.ok);
  if (failed.length > 0) {
    console.error(`trust-check 未通过：${failed.map((check) => check.name).join(", ")}`);
    return 1;
  }
  return 0;
}

const isMain =
  !!process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  process.exitCode = await main();
}
