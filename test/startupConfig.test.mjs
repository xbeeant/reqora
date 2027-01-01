import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const tauriConf = JSON.parse(
  readFileSync(join(root, "src-tauri/tauri.conf.json"), "utf8"),
);
const gpuiManifest = readFileSync(
  join(root, "src-tauri/crates/reqora-gpui/Cargo.toml"),
  "utf8",
);

function scriptSrc(csp) {
  const directive = csp
    .split(";")
    .map((part) => part.trim())
    .find((part) => part.startsWith("script-src "));
  assert.ok(directive, "CSP 必须显式声明 script-src");
  return directive;
}

test("遗留 Tauri 配置 CSP 仍不放开完整 unsafe-eval", () => {
  for (const key of ["csp", "devCsp"]) {
    const src = scriptSrc(tauriConf.app.security[key]);
    assert.doesNotMatch(src, /(^|\s)'unsafe-eval'(\s|$)/, `${key} 不应放开完整的 unsafe-eval`);
  }
});

test("GPUI 原生桌面 crate 存在且共享 reqora-core 引擎", () => {
  assert.match(gpuiManifest, /name = "reqora-gpui"/);
  assert.match(gpuiManifest, /reqora-core = \{ path = "\.\.\/reqora-core" \}/);
});
