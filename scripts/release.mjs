#!/usr/bin/env node
/**
 * Reqora 一键打包（GPUI 原生桌面版 + MCP 单文件发行版 + 可发布 zip）。
 *
 *   node scripts/release.mjs                    # 完整流程
 *   node scripts/release.mjs --fast             # 跳过 typecheck
 *   node scripts/release.mjs --skip-gpui        # 跳过 GPUI 构建（复用已有 release 二进制打包）
 *   node scripts/release.mjs --skip-engine      # 复用已有 dist-engine 产物
 *   node scripts/release.mjs --skip-tests       # 跳过全量测试
 *   node scripts/release.mjs --version 1.2.3    # 显式指定版本号（默认 patch 位 +1）
 *
 * 流程：
 *   1. 同步全部版本来源（Cargo.toml、package.json、build.gradle.kts 等，不再写 tauri.conf.json）
 *   2. typecheck（--fast 跳过）+ 全量测试（--skip-tests 跳过）
 *   3. node scripts/build-mcp.mjs --check → dist-mcp/mcp.mjs
 *   4. node scripts/build-engine.mjs --check → dist-engine/<platform>-<arch>/reqora-send
 *   5. node scripts/stage-bundle-assets.mjs --strict → src-tauri/bundle-assets/
 *   6. node scripts/build-gpui-release.mjs → dist-gpui/（--skip-gpui 传 --skip-build 复用二进制）
 *   7. 收集 GPUI 安装包 + reqora-mcp.mjs + reqora-send + skills/ 打 dist-release/reqora-<version>-release.zip
 *
 * GPUI 版不提供自动更新安装器，只通过 Ed25519 签名清单做版本检查；如需生成该清单，
 * 使用 `bun run update:sign`（scripts/sign-update-manifest.mjs）。
 */

import { spawnSync } from "node:child_process";
import {
  copyFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  readdirSync,
  rmSync,
  statSync,
} from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

import {
  applyVersion,
  readCurrentVersion,
  resolveReleaseVersion,
} from "./release-version.mjs";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const flag = (name) => {
  const index = args.indexOf(name);
  return index >= 0 ? args[index + 1] : undefined;
};
const has = (name) => args.includes(name);

if (has("--help")) {
  console.log(`用法：node scripts/release.mjs [选项]
  --fast                              跳过 typecheck
  --skip-tests                        跳过全量测试
  --skip-gpui                         跳过 GPUI cargo build（复用已有 release 二进制打包）
  --skip-engine                       跳过请求引擎 sidecar 构建（复用 dist-engine）
  --version <x.y.z>                   指定版本号；默认在当前版本上把 patch 位 +1
  --help                              显示本帮助`);
  process.exit(0);
}

const skipGpui = has("--skip-gpui");
const skipTests = has("--skip-tests");

const currentVersion = readCurrentVersion(root);
let target;
try {
  target = resolveReleaseVersion(currentVersion, flag("--version"));
} catch (error) {
  console.error(`[release] ✗ ${error.message}`);
  process.exit(1);
}
let version;
try {
  const applied = applyVersion(root, target.version, currentVersion);
  version = applied.to;
  if (applied.files.length) {
    const how = target.source === "explicit" ? "--version 指定" : "patch 位自增";
    console.log(
      `[release] 版本号：${applied.from} → ${applied.to}（${how}），已同步 ${applied.files.length} 处版本来源`,
    );
  } else {
    console.log(`[release] 版本号：${version}（与当前一致，未改动版本文件）`);
  }
} catch (error) {
  console.error(`[release] ✗ ${error.message}`);
  process.exit(1);
}

const run = (label, command, cmdArgs, options = {}) => {
  console.log(`\n[release] ▶ ${label}: ${command} ${cmdArgs.join(" ")}`.trimEnd());
  const result = spawnSync(command, cmdArgs, {
    cwd: root,
    stdio: "inherit",
    shell: process.platform === "win32",
    ...options,
  });
  if (result.status !== 0) {
    console.error(`[release] ✗ ${label} 失败（exit=${result.status}）`);
    process.exit(result.status ?? 1);
  }
};

const started = Date.now();
console.log(`[release] Reqora GPUI v${version} 一键打包开始`);

// ---- 1. 前置校验 ------------------------------------------------------------
if (!has("--fast")) run("typecheck", "bun", ["run", "typecheck"]);
if (!skipTests) run("全量测试", "node", ["scripts/run-tests.mjs", "all"]);

// ---- 2. MCP 单文件打包 ------------------------------------------------------
run("MCP 单文件打包", "node", ["scripts/build-mcp.mjs", "--check"]);

// ---- 3. 请求引擎 sidecar ----------------------------------------------------
const engineExe = process.platform === "win32" ? "reqora-send.exe" : "reqora-send";
const engineSrc = path.join(root, "dist-engine", `${process.platform}-${process.arch}`, engineExe);
if (!has("--skip-engine")) {
  run("请求引擎 sidecar 构建", "node", ["scripts/build-engine.mjs", "--check"]);
} else if (!existsSync(engineSrc)) {
  console.error("[release] ✗ --skip-engine 需要 dist-engine/ 已有产物");
  process.exit(1);
}

// ---- 4. 内置资源 + GPUI 桌面安装包 ------------------------------------------
run("打包内置资源", "node", ["scripts/stage-bundle-assets.mjs", "--strict"]);

const gpuiOutDir = path.join(root, "dist-gpui");
const gpuiArgs = ["scripts/build-gpui-release.mjs", "--out-dir", "dist-gpui"];
if (skipGpui) gpuiArgs.push("--skip-build");
if (process.platform === "win32") gpuiArgs.push("--portable-zip");
run("GPUI 原生桌面版打包", "node", gpuiArgs);

if (!existsSync(gpuiOutDir) || readdirSync(gpuiOutDir).filter((n) => !n.startsWith(".")).length === 0) {
  console.error(`[release] ✗ 未生成 GPUI 安装包目录 ${gpuiOutDir}`);
  process.exit(1);
}

// ---- 5. 发布 zip（GPUI 安装包 + MCP + sidecar + skills）--------------------
const outDir = path.join(root, "dist-release", version);
rmSync(outDir, { recursive: true, force: true, maxRetries: 20, retryDelay: 50 });
mkdirSync(outDir, { recursive: true });

const mcpFile = path.join(root, "dist-mcp", "mcp.mjs");
if (existsSync(mcpFile)) copyFileSync(mcpFile, path.join(outDir, "reqora-mcp.mjs"));
if (existsSync(engineSrc)) copyFileSync(engineSrc, path.join(outDir, engineExe));
const skillsOut = path.join(outDir, "skills");
if (existsSync(path.join(root, "skills"))) {
  cpSync(path.join(root, "skills"), skillsOut, { recursive: true });
}

const zipName = `reqora-${version}-release.zip`;
const zipPath = path.join(root, "dist-release", zipName);
const gpuiFiles = [];
for (const name of readdirSync(gpuiOutDir)) {
  if (name.startsWith(".")) continue;
  const full = path.join(gpuiOutDir, name);
  copyFileSync(full, path.join(outDir, name));
  gpuiFiles.push(name);
}
const zipInputs = gpuiFiles.map((name) => path.join(outDir, name));
if (existsSync(path.join(outDir, "reqora-mcp.mjs"))) zipInputs.push(path.join(outDir, "reqora-mcp.mjs"));
if (existsSync(path.join(outDir, engineExe))) zipInputs.push(path.join(outDir, engineExe));
if (existsSync(skillsOut)) zipInputs.push(skillsOut);

mkdirSync(path.dirname(zipPath), { recursive: true });
if (process.platform === "win32") {
  const psCommand = `Compress-Archive -Path '${zipInputs.map((p) => p.replaceAll("'", "''")).join("','")}' -DestinationPath '${zipPath}' -Force`;
  run("发布 zip", "powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", psCommand]);
} else {
  const rel = zipInputs.map((p) => path.relative(outDir, p));
  run("发布 zip", "zip", ["-r", zipPath, ...rel], { cwd: outDir });
}

const sizeOf = (file) => `${(statSync(file).size / 1024 / 1024).toFixed(2)} MiB`;
console.log(`
[release] 完成 ✓（耗时 ${((Date.now() - started) / 1000).toFixed(0)}s）
  GPUI 安装包目录 : ${gpuiOutDir}
${gpuiFiles.map((name) => `    - ${name}  (${sizeOf(path.join(gpuiOutDir, name))})`).join("\n")}
  发布 zip       : ${zipPath}  (${sizeOf(zipPath)})
  MCP 单文件     : ${path.join(root, "dist-mcp", "mcp.mjs")}
  Skills         : ${skillsOut}
`);
