#!/usr/bin/env node
// Reqora human-reviewable collection document CLI (one-way, redacted, deterministic).
// SQLite/CRDT remains the source of truth; this command never imports the doc.

import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

import {
  COLLECTION_DOC_FILE,
  compareCollectionDoc,
  renderCollectionDoc,
} from "../src/lib/collectionDoc.ts";
import { writeFileAtomic } from "./atomicWrite.mjs";
import { WorkspaceStore } from "./workspaceStore.mjs";

export function parseDocArgs(argv) {
  const args = {
    out: resolve(process.cwd(), COLLECTION_DOC_FILE),
    check: false,
    help: false,
    workspace: undefined,
    snapshot: undefined,
  };
  for (let index = 0; index < argv.length; index += 1) {
    const token = argv[index];
    if (token === "--out") args.out = resolve(argv[++index] ?? "");
    else if (token === "--workspace" || token === "-w") args.workspace = argv[++index];
    else if (token === "--snapshot") args.snapshot = resolve(argv[++index] ?? "");
    else if (token === "--check") args.check = true;
    else if (token === "--help" || token === "-h") args.help = true;
  }
  return args;
}

export function usage() {
  return `Reqora 集合文本可评审文档（reqora.collection-doc.v1）

用法：
  node bin/collection-doc.mjs --out <file> [--workspace <路径>|--snapshot <file>]
  node bin/collection-doc.mjs --out <file> --check
  node bin/collection-doc.mjs --help

选项：
  --out <file>          输出文件（默认 ./${COLLECTION_DOC_FILE}）
  --workspace <路径>    项目数据目录 / 项目 id / 项目名
  --snapshot <file>     直接读取裸 JSON 快照（CI / 测试）
  --check               只比对差异，不写盘（CI 用）

说明：
  - 确定性：集合/接口/表行全部稳定排序，不含时间戳与随机值。
  - 脱敏：URL 查询、凭据、私密变量、脚本与请求体均走统一脱敏。
  - 只写不读：不实现 importer，SQLite/CRDT 工作区仍是唯一真相源。`;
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

export async function main(argv = process.argv.slice(2)) {
  const args = parseDocArgs(argv);
  if (args.help) {
    console.log(usage());
    return 0;
  }
  let snapshot;
  try {
    snapshot = await loadSnapshot(args);
  } catch (error) {
    console.error(`无法加载工作区：${error instanceof Error ? error.message : String(error)}`);
    return 2;
  }
  const text = renderCollectionDoc(snapshot);

  if (args.check) {
    const current = existsSync(args.out) ? readFileSync(args.out, "utf8") : "";
    const compared = compareCollectionDoc(snapshot, current);
    if (compared.ok) {
      console.log(`✓ 集合文档与工作区一致：${args.out}`);
      return 0;
    }
    console.error(`✗ ${compared.reason}：${args.out}`);
    return 1;
  }

  writeFileAtomic(args.out, text);
  console.log(`✓ 已写入集合文档：${args.out}`);
  return 0;
}

const isMain =
  !!process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  process.exitCode = await main();
}
