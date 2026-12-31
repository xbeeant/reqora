import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const workflow = readFileSync(
  new URL("../.github/workflows/ci.yml", import.meta.url),
  "utf8",
);
const packageJson = JSON.parse(
  readFileSync(new URL("../package.json", import.meta.url), "utf8"),
);

test("Rust CI runs tests for the root desktop crate as well as child crates", () => {
  assert.match(
    workflow,
    /run: cargo test --manifest-path src-tauri\/Cargo\.toml --workspace --lib/,
  );
  assert.equal(
    packageJson.scripts["cargo:test"],
    "cargo test --manifest-path src-tauri/Cargo.toml --workspace --lib",
  );
});
