#!/usr/bin/env node
/**
 * Reqora GPUI 原生桌面版 release 打包工具。
 *
 * GPUI 版是独立二进制（src-tauri/crates/reqora-gpui），不走 Tauri bundler，
 * 因此用本脚本构建并封装为可分发的安装包 / 压缩包：
 *
 *   node scripts/build-gpui-release.mjs                 # 构建 + 按平台打包
 *   node scripts/build-gpui-release.mjs --skip-build    # 复用已构建的 release 二进制
 *   node scripts/build-gpui-release.mjs --out-dir <dir> # 指定产物目录（默认 dist-gpui）
 *   node scripts/build-gpui-release.mjs --target <triple> # 交叉编译目标（如 universal 两段构建）
 *   node scripts/build-gpui-release.mjs --bundle-assets <dir> # 指定内置资源目录（默认 src-tauri/bundle-assets）
 *   node scripts/build-gpui-release.mjs --help
 *
 * 当前平台产物：
 *   macOS   : Reqora-GPUI-<version>-<arch>.dmg / Reqora-GPUI-<version>-<arch>.zip
 *             两种都基于同一个 Reqora.app（含图标、Info.plist、二进制与内置资源）；
 *             dmg 由系统自带 hdiutil 生成，无需 create-dmg / appdmg。
 *   Windows : Reqora-GPUI-<version>-<arch>-setup.exe（NSIS 安装包，主产物，
 *             安装到 %LOCALAPPDATA%\Programs\Reqora GPUI，无需管理员权限）；
 *             另可加 --portable-zip 同时产出 Reqora-GPUI-<version>-<arch>.zip 便携包。
 *   Linux   : reqora-gpui-<version>-<arch>.zip（含 reqora-gpui 与内置资源）
 *
 * 内置资源：把 src-tauri/bundle-assets/（若已由 stage-bundle-assets.mjs 生成）
 * 一并装进 .app/Contents/Resources/、Windows 安装目录的 resources/ 或 zip 的
 * resources/ 目录，使 GPUI 版与 Tauri 版分发同一套 MCP / skills / sidecar 资源。
 *
 * Windows 安装包需要 NSIS 3（makensis）。查找顺序：MAKENSIS 环境变量 →
 * PATH → C:\Program Files (x86)\NSIS\makensis.exe；找不到会明确报错。
 *
 * 签名：仅当 macOS 存在有效 APPLE_SIGNING_IDENTITY 时才 codesign .app 并生成
 * 签名 DMG；否则产出未签名、未公证的 DMG（与 Tauri 版相同口径，需在发布说明中
 * 提示用户放行）。不提供自动更新清单：GPUI 版目前只做版本检查，没有自更新安装器，
 * 因此不复用 Tauri 的 Windows-only update.json。
 */

import { spawnSync } from "node:child_process";
import {
  copyFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

// macOS .icns 图标直接从已提交的 Tauri 图标转换，无需 imageMagick / iconutil 之外的依赖。
const require = createRequire(import.meta.url);
const pngToIcns = (pngPath, icnsPath) => {
  const { execFileSync } = require("node:child_process");
  const iconDir = path.join(path.dirname(icnsPath), ".iconset");
  rmSync(iconDir, { recursive: true, force: true });
  mkdirSync(iconDir, { recursive: true });
  const sizes = [
    [16, "icon_16x16.png"], [32, "icon_16x16@2x.png"],
    [32, "icon_32x32.png"], [64, "icon_32x32@2x.png"],
    [128, "icon_128x128.png"], [256, "icon_128x128@2x.png"],
    [256, "icon_256x256.png"], [512, "icon_256x256@2x.png"],
    [512, "icon_512x512.png"], [1024, "icon_512x512@2x.png"],
  ];
  const sips = "/usr/bin/sips";
  for (const [size, name] of sizes) {
    execFileSync(sips, ["-z", String(size), String(size), pngPath, "--out", path.join(iconDir, name)], {
      stdio: "pipe",
    });
  }
  execFileSync("/usr/bin/iconutil", ["-c", "icns", iconDir, "-o", icnsPath], { stdio: "pipe" });
  rmSync(iconDir, { recursive: true, force: true });
};

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const srcTa = path.join(root, "src-tauri");
const args = process.argv.slice(2);

const flag = (name) => {
  const index = args.indexOf(name);
  return index >= 0 ? args[index + 1] : undefined;
};
const has = (name) => args.includes(name);

if (has("--help")) {
  console.log(`用法：node scripts/build-gpui-release.mjs [选项]
  --skip-build             跳过 cargo build --release -p reqora-gpui
  --out-dir <dir>          产物目录，默认 dist-gpui
  --target <triple>        cargo --target（默认宿主机架构）
  --arch <arch>            产物命名中的架构（macOS 默认从 --target 或进程推导）
  --dmg-volname <name>     DMG 卷名，默认 Reqora-GPUI
  --portable-zip           Windows 额外产出便携 zip（默认只产出 NSIS setup.exe）
  --bundle-assets <dir>    内置资源目录，默认 src-tauri/bundle-assets
  --help                   显示本帮助`);
  process.exit(0);
}

const run = (label, command, cmdArgs, options = {}) => {
  console.log(`\n[gpui-release] ▶ ${label}: ${command} ${cmdArgs.join(" ")}`.trimEnd());
  const result = spawnSync(command, cmdArgs, {
    cwd: root,
    stdio: "inherit",
    ...options,
  });
  if (result.status !== 0) {
    console.error(`[gpui-release] ✗ ${label} 失败（exit=${result.status}）`);
    process.exit(result.status ?? 1);
  }
};

// Windows 安装包需要 NSIS 3 的 makensis。查找顺序：MAKENSIS 环境变量 → PATH
// → 默认安装目录；缺失时明确报错而不是静默产出不可安装的 exe。
const findMakensis = () => {
  const candidates = [];
  const envPath = process.env.MAKENSIS?.trim();
  if (envPath) candidates.push(envPath);
  if (process.platform === "win32") {
    const where = spawnSync("where", ["makensis"], { encoding: "utf8" });
    for (const line of (where.stdout ?? "").split(/\r?\n/)) {
      const found = line.trim();
      if (found) candidates.push(found);
    }
    candidates.push("C:\\Program Files (x86)\\NSIS\\makensis.exe");
    candidates.push("C:\\Program Files\\NSIS\\makensis.exe");
  } else {
    const which = spawnSync("which", ["makensis"], { encoding: "utf8" });
    const found = (which.stdout ?? "").trim();
    if (found) candidates.push(found);
  }
  for (const candidate of candidates) {
    try {
      if (existsSync(candidate) && statSync(candidate).isFile()) return candidate;
    } catch {
      // 忽略不可读的候选项
    }
  }
  console.error(
    "[gpui-release] ✗ 找不到 makensis（NSIS 3）。请先安装 NSIS，或用 MAKENSIS 环境变量指定 makensis.exe 的完整路径。",
  );
  process.exit(1);
};

const version = JSON.parse(readFileSync(path.join(root, "package.json"), "utf8")).version;
const outDir = path.resolve(root, flag("--out-dir") ?? "dist-gpui");
const target = flag("--target");
const targetDir = target ? path.join(srcTa, "target", target, "release") : path.join(srcTa, "target", "release");
const targetArg = target ? ["--target", target] : [];

const hostArch = { arm64: "aarch64", x64: "x86_64" }[process.arch] ?? process.arch;
const arch =
  flag("--arch") ??
  (target ? (target.startsWith("aarch64-") ? "aarch64" : target.startsWith("x86_64-") ? "x86_64" : "universal") : hostArch);

const binaryName = process.platform === "win32" ? "reqora-gpui.exe" : "reqora-gpui";
const binaryPath = path.join(targetDir, binaryName);

if (!has("--skip-build")) {
  run("GPUI release 构建", "cargo", ["build", "--release", "-p", "reqora-gpui", ...targetArg], {
    cwd: srcTa,
  });
}
if (!existsSync(binaryPath)) {
  console.error(`[gpui-release] ✗ 找不到 release 二进制：${binaryPath}`);
  process.exit(1);
}

const bundleAssets = path.resolve(root, flag("--bundle-assets") ?? path.join(srcTa, "bundle-assets"));
const hasBundleAssets = existsSync(path.join(bundleAssets, "manifest.json"));

rmSync(outDir, { recursive: true, force: true, maxRetries: 20, retryDelay: 50 });
mkdirSync(outDir, { recursive: true });

const size = (file) => `${(statSync(file).size / 1024 / 1024).toFixed(2)} MiB`;
const artifacts = [];

if (process.platform === "darwin") {
  const appName = "Reqora.app";
  const staging = path.join(outDir, ".stage");
  const appDir = path.join(staging, appName);
  const contents = path.join(appDir, "Contents");
  const macosDir = path.join(contents, "MacOS");
  const resourcesDir = path.join(contents, "Resources");
  mkdirSync(macosDir, { recursive: true });
  mkdirSync(resourcesDir, { recursive: true });

  copyFileSync(binaryPath, path.join(macosDir, binaryName));
  const iconSrc = path.join(srcTa, "icons", "icon.icns");
  const iconDest = path.join(resourcesDir, "Reqora.icns");
  const icon512 = path.join(srcTa, "icons", "512x512.png");
  if (existsSync(iconSrc)) {
    copyFileSync(iconSrc, iconDest);
  } else if (existsSync(icon512)) {
    pngToIcns(icon512, iconDest);
  }

  const plist = `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Reqora</string>
  <key>CFBundleDisplayName</key><string>Reqora</string>
  <key>CFBundleExecutable</key><string>${binaryName}</string>
  <key>CFBundleIdentifier</key><string>com.xbeeant.reqora.gpui</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${version}</string>
  <key>CFBundleVersion</key><string>${version}</string>
  <key>CFBundleIconFile</key><string>${existsSync(iconDest) ? "Reqora.icns" : ""}</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
`;
  writeFileSync(path.join(contents, "Info.plist"), plist);
  if (hasBundleAssets) {
    cpSync(bundleAssets, path.join(resourcesDir, "bundle-assets"), { recursive: true });
  }

  // 与 Tauri 版一致：只有配置了完整 Apple 签名身份时才 codesign，
  // 否则产出未签名 / 未公证的安装包（发布说明中已注明放行方式）。
  const identity = process.env.APPLE_SIGNING_IDENTITY?.trim();
  if (identity) {
    run("codesign .app", "codesign", ["--force", "--deep", "--sign", identity, appDir]);
  } else {
    console.log("[gpui-release] ⚠ 未配置 APPLE_SIGNING_IDENTITY：.app 与 DMG 将未签名、未公证。");
  }

  const zipName = `Reqora-GPUI-${version}-${arch}.zip`;
  const zipPath = path.join(outDir, zipName);
  run("打包 .app zip", "zip", ["-qry", zipPath, appName], { cwd: staging });
  artifacts.push(zipPath);

  const dmgName = `Reqora-GPUI-${version}-${arch}.dmg`;
  const dmgPath = path.join(outDir, dmgName);
  const volname = flag("--dmg-volname") ?? "Reqora-GPUI";
  run("生成 DMG", "hdiutil", [
    "create", "-ov", "-volname", volname,
    "-srcfolder", staging, "-format", "UDZO", dmgPath,
  ]);
  artifacts.push(dmgPath);

  rmSync(staging, { recursive: true, force: true });
} else if (process.platform === "win32") {
  // Windows 主产物是 NSIS 安装包（setup.exe）；便携 zip 通过 --portable-zip 可选产出。
  // 架构名沿用 Windows 习惯：x86_64 → x64，避免与 --arch x64 传入时不一致。
  const winArch = arch === "x86_64" ? "x64" : arch;
  const staging = path.join(outDir, `.stage-${version}-${winArch}`);
  mkdirSync(staging, { recursive: true });
  const stagedExe = path.join(staging, "Reqora-GPUI.exe");
  copyFileSync(binaryPath, stagedExe);
  if (hasBundleAssets) {
    cpSync(bundleAssets, path.join(staging, "resources"), { recursive: true });
  }

  const setupName = `Reqora-GPUI-${version}-${winArch}-setup.exe`;
  const setupPath = path.join(outDir, setupName);
  const makensis = findMakensis();
  const nsiArgs = [
    `/DVERSION=${version}`,
    `/DSRCDIR=${staging}`,
    `/DOUTFILE=${setupPath}`,
    `/DICONFILE=${path.join(srcTa, "icons", "icon.ico")}`,
  ];
  if (hasBundleAssets) nsiArgs.push("/DWITH_RESOURCES=1");
  nsiArgs.push(path.join(root, "scripts", "gpui-windows.nsi"));
  run("生成 Windows 安装包 (NSIS)", makensis, nsiArgs);
  artifacts.push(setupPath);

  if (has("--portable-zip")) {
    const zipName = `Reqora-GPUI-${version}-${winArch}.zip`;
    const zipPath = path.join(outDir, zipName);
    const zipInputs = [stagedExe];
    if (hasBundleAssets) zipInputs.push(path.join(staging, "resources"));
    const psPaths = zipInputs
      .map((file) => `'${file.replaceAll("'", "''")}'`)
      .join(",");
    const psCommand = `Compress-Archive -Path ${psPaths} -DestinationPath '${zipPath.replaceAll("'", "''")}' -Force`;
    run("打包 Windows 便携 zip", "powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", psCommand]);
    artifacts.push(zipPath);
  }
  rmSync(staging, { recursive: true, force: true });
} else {
  const staging = path.join(outDir, `.stage-${version}`);
  mkdirSync(staging, { recursive: true });
  const stagedBin = path.join(staging, "reqora-gpui");
  copyFileSync(binaryPath, stagedBin);
  if (hasBundleAssets) {
    cpSync(bundleAssets, path.join(staging, "resources"), { recursive: true });
  }
  const zipName = `reqora-gpui-${version}-${arch}.zip`;
  const zipPath = path.join(outDir, zipName);
  const zipInputs = ["reqora-gpui"];
  if (hasBundleAssets) zipInputs.push("resources");
  run("打包 Linux zip", "zip", ["-qry", zipPath, ...zipInputs], { cwd: staging });
  artifacts.push(zipPath);
  rmSync(staging, { recursive: true, force: true });
}

console.log(`
[gpui-release] 完成 ✓（v${version}）
${artifacts.map((file) => `  - ${file}  (${size(file)})`).join("\n")}
${hasBundleAssets ? `  内置资源 : ${bundleAssets}` : "  内置资源 : 未找到 src-tauri/bundle-assets/manifest.json（仅二进制）"}
  签名     : ${process.platform === "darwin" && process.env.APPLE_SIGNING_IDENTITY?.trim() ? "已 codesign（未公证，除非另行 xcrun notarytool）" : "未签名、未公证"}
`);
