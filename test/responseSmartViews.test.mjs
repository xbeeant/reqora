/**
 * Integration wiring checks. These read sources as text — the desktop WebView
 * has no DOM test runner here, and the Rust build needs a real toolchain.
 */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const source = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

test("GPUI response viewer mounts timing, raw and SSE tabs", () => {
  const response = source("../src-tauri/crates/reqora-gpui/src/ui/response.rs");
  for (const tab of [
    "ResponseTab::Timing => timing_tab(cx, resp)",
    "ResponseTab::Raw => raw_tab(cx, resp)",
    "ResponseTab::Sse => sse_tab(cx, resp)",
  ]) {
    assert.ok(response.includes(tab), `missing ${tab}`);
  }
});

test("GPUI state defines the response tab set", () => {
  const state = source("../src-tauri/crates/reqora-gpui/src/state.rs");
  assert.match(state, /pub enum ResponseTab/);
});

test("frontend response type carries the new optional fields", () => {
  const types = source("../src/types.ts");
  assert.match(types, /export interface ResponseTimings/);
  assert.match(types, /timings\?: ResponseTimings/);
  assert.match(types, /rawRequest\?: string/);
  assert.match(types, /rawResponse\?: string/);
  assert.match(types, /tlsMerged: boolean/);
});

test("script sandbox exposes timings and raw messages to post-scripts", () => {
  const scripts = source("../src/lib/scripts.ts");
  assert.match(scripts, /timings: raw\.timings/);
  assert.match(scripts, /rawRequest: raw\.rawRequest/);
});

test("Rust side instruments DNS, connect and wire messages", () => {
  const http = source("../src-tauri/crates/reqora-core/src/service/http.rs");
  assert.match(http, /dns_resolver\(/);
  assert.match(http, /connector_layer\(/);
  assert.match(http, /wire_request\(/);
  assert.match(http, /wire_response\(/);
  assert.match(http, /ttfb_ms = started\.elapsed\(\)/);
  assert.match(http, /timings\.finish\(/);

  const timing = source("../src-tauri/crates/reqora-core/src/service/timing.rs");
  assert.match(timing, /impl Resolve for TimedResolver/);
  assert.match(timing, /impl<S, Req, R, E, F> Service<Req> for TimedConnector<S>/);
  assert.match(timing, /tls_merged/);

  const models = source("../src-tauri/crates/reqora-core/src/models.rs");
  assert.match(models, /pub timings: ResponseTimings/);
  assert.match(models, /pub raw_request: String/);
  assert.match(models, /pub raw_response: String/);

  const cargo = source("../src-tauri/Cargo.toml");
  assert.match(cargo, /tower-layer = "0\.3"/);
  assert.match(cargo, /tower-service = "0\.3"/);
});

test("SSE streams carry timings and verbatim wire bytes too", () => {
  const envelope = source("../src-tauri/crates/reqora-core/src/service/sse.rs");
  assert.match(envelope, /pub timings: ResponseTimings/);
  assert.match(envelope, /pub raw_request: String/);
  assert.match(envelope, /raw_response: String/);

  // stream_request 在 controller 分组后迁到 commands/http.rs
  const commands = source("../src-tauri/src/commands/http.rs");
  assert.match(commands, /raw_chunks\.extend_from_slice/);
  assert.match(commands, /timings: meta\.timings\.finish\(/);

  const sseLib = source("../src/lib/sse.ts");
  assert.match(sseLib, /extra\.timings/);
  assert.match(sseLib, /extra\.rawResponse/);


  const types = source("../src/types.ts");
  assert.match(types, /export interface SseDone \{[\s\S]*?timings\?: ResponseTimings/);
});

test("CSP allows data: image previews", () => {
  const config = source("../src-tauri/tauri.conf.json");
  assert.match(config, /img-src 'self' data:/);
});

test("GPUI theme carries built-in palette tokens", () => {
  const theme = source("../src-tauri/crates/reqora-gpui/src/theme/mod.rs");
  assert.match(theme, /pub struct Palette/);
});
