import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const gpuiManifest = readFileSync(
  join(root, "src-tauri/crates/reqora-gpui/Cargo.toml"),
  "utf8",
);

test("Tauri WebView 桌面壳与配置已移除", () => {
  for (const relative of [
    "src-tauri/tauri.conf.json",
    "src-tauri/src/main.rs",
    "src-tauri/src/commands",
    "src-tauri/capabilities",
  ]) {
    assert.equal(existsSync(join(root, relative)), false, `${relative} 应已删除`);
  }
  const rootLib = readFileSync(join(root, "src-tauri/src/lib.rs"), "utf8");
  assert.doesNotMatch(rootLib, /tauri::Builder|generate_handler!|pub fn run\(/);
});

test("GPUI 原生桌面 crate 存在且共享 reqora-core 引擎与 reqora_lib", () => {
  assert.match(gpuiManifest, /name = "reqora-gpui"/);
  assert.match(gpuiManifest, /reqora-core = \{ path = "\.\.\/reqora-core" \}/);
  assert.match(gpuiManifest, /reqora = \{ path = "\.\.\/\.\." \}/);
});
