#!/usr/bin/env node
// Reqora bounded load test CLI. Reuses the same requester as run-case / MCP.
// No response bodies, request bodies or plaintext credentials are written.

import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

import { buildLoadPlan, emitK6Script, runLoadPlan } from "../src/lib/loadTest.ts";
import { createRequester } from "./requester.mjs";
import { WorkspaceStore } from "./workspaceStore.mjs";

export function parseLoadArgs(argv) {
  const args = {
    collection: undefined,
    request: undefined,
    env: undefined,
    workspace: undefined,
    snapshot: undefined,
    iterations: undefined,
    concurrency: undefined,
    rampUpMs: undefined,
    thinkMs: undefined,
    failOnStatus: undefined,
    json: undefined,
    emitK6: undefined,
    dryRun: false,
    help: false,
  };
  for (let index = 0; index < argv.length; index += 1) {
    const token = argv[index];
    if (token === "--collection") args.collection = argv[++index];
    else if (token === "--request") args.request = argv[++index];
    else if (token === "--env") args.env = argv[++index];
    else if (token === "--workspace" || token === "-w") args.workspace = argv[++index];
    else if (token === "--snapshot") args.snapshot = resolve(argv[++index] ?? "");
    else if (token === "--iterations") args.iterations = argv[++index];
    else if (token === "--concurrency") args.concurrency = argv[++index];
    else if (token === "--ramp-up-ms") args.rampUpMs = argv[++index];
    else if (token === "--think-ms") args.thinkMs = argv[++index];
    else if (token === "--fail-on-status") args.failOnStatus = argv[++index];
    else if (token === "--json") args.json = resolve(argv[++index] ?? "");
    else if (token === "--emit-k6") args.emitK6 = resolve(argv[++index] ?? "");
    else if (token === "--dry-run") args.dryRun = true;
    else if (token === "--help" || token === "-h") args.help = true;
  }
  return args;
}

export function usage() {
  return `Reqora 有界负载测试（reqora.load.v1）

用法：
  node bin/loadtest.mjs --collection <名称|ID> [选项]
  node bin/loadtest.mjs --request <名称|ID> [选项]
  node bin/loadtest.mjs --collection Smoke --dry-run --emit-k6 ./load.js

选项：
  --collection <名称|ID>  按集合内所有接口生成负载计划
  --request <名称|ID>     单接口负载
  --env <名称>            环境变量（默认当前激活环境）
  --iterations N          总请求数（默认 20，上限 10000）
  --concurrency N         并发数（默认 4，上限 200）
  --ramp-up-ms N          线性加压窗口（默认 0，上限 60000）
  --think-ms N            每请求后等待（默认 0，上限 60000）
  --fail-on-status N      状态码阈值（默认 400）
  --json <path>           输出 reqora.load.v1 证据
  --emit-k6 <path>        输出脱敏 k6 脚本（需在受控环境补齐变量）
  --dry-run               只生成计划/脚本，不发送任何请求
  --workspace <路径>      项目数据目录 / 项目 id / 项目名
  --snapshot <file>       直接读取裸 JSON 快照（CI / 测试）

说明：
  - 发送链与 run-case / MCP 完全复用；无引擎时沿用显式 node-fetch 诊断模式。
  - 证据只含聚合指标与脱敏错误摘要，不写响应体、请求体或明文凭据。
  - 本机负载不是生产压测平台；结果请结合目标系统容量解释。`;
}

async function loadSnapshot(args) {
  if (args.snapshot) {
    if (!existsSync(args.snapshot)) throw new Error(`找不到快照文件 ${args.snapshot}`);
    return JSON.parse(readFileSync(args.snapshot, "utf8"));
  }
  const store = WorkspaceStore.open(args.workspace);
  try {
    return await store.readSnapshot();
  } finally {
    store.close();
  }
}

function writeText(path, text) {
  if (!path) return;
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text, "utf8");
  console.log(`已写入 ${path}`);
}

export async function main(argv = process.argv.slice(2)) {
  const args = parseLoadArgs(argv);
  if (args.help) {
    console.log(usage());
    return 0;
  }
  if (!args.collection && !args.request) {
    console.error("必须用 --collection 或 --request 指定负载目标。");
    return 2;
  }

  let plan;
  let requests;
  try {
    const snapshot = await loadSnapshot(args);
    ({ plan, requests } = buildLoadPlan(snapshot, {
      collection: args.collection,
      request: args.request,
    }, {
      iterations: args.iterations,
      concurrency: args.concurrency,
      rampUpMs: args.rampUpMs,
      thinkMs: args.thinkMs,
      failOnStatus: args.failOnStatus,
    }));
  } catch (error) {
    console.error(`无法生成负载计划：${error instanceof Error ? error.message : String(error)}`);
    return 2;
  }

  console.log(
    `负载计划：${plan.targetMode} ${plan.selector} · ${requests.length} 个目标 · ` +
      `${plan.options.iterations} 次请求 / 并发 ${plan.options.concurrency}`,
  );
  for (const target of plan.targets) console.log(`  ${target.method.padEnd(6)} ${target.name} — ${target.url}`);

  if (args.emitK6) writeText(args.emitK6, emitK6Script(plan));
  if (args.dryRun) {
    console.log("dry-run：未发送任何请求。");
    return 0;
  }

  const snapshot = await loadSnapshot(args);
  const requester = createRequester(snapshot);
  const selected = requester.pickEnvironment(args.env);
  if (args.env && !selected) {
    console.error(`找不到环境「${args.env}」。`);
    return 2;
  }
  const { variables } = requester.baseVariables(args.env);

  const evidence = await runLoadPlan({
    plan,
    requests,
    send: async (request) => {
      const result = await requester.send(request, variables, request.id);
      return {
        ok: !result.error && !result.preError,
        status: result.response?.status ?? null,
        timeMs: result.timeMs,
        error: result.error ?? result.preError ?? undefined,
      };
    },
  });

  const summary = evidence.summary;
  console.log(
    `\n结果：${summary.ok} 成功 / ${summary.failed} 失败 · ${summary.requests} 次请求 · ` +
      `${summary.requestsPerSecond} req/s · p50 ${summary.p50Ms}ms / p95 ${summary.p95Ms}ms / p99 ${summary.p99Ms}ms`,
  );
  for (const [status, count] of Object.entries(evidence.statusCounts).sort()) {
    console.log(`  ${status}: ${count}`);
  }
  for (const error of evidence.errors.slice(0, 5)) {
    console.log(`  ! ${error.requestId}: ${error.message}`);
  }
  if (args.json) writeText(args.json, `${JSON.stringify(evidence, null, 2)}\n`);
  return summary.failed > 0 ? 1 : 0;
}

const isMain =
  !!process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  process.exitCode = await main();
}
