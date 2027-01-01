# SBOM 摘要

- 生成时间：2027-01-01T15:49:21.982Z
- 文件：`sbom/reqora-0.0.4.cdx.json`
- 项目：reqora@0.0.4
- 格式：CycloneDX 1.6
- serialNumber：`urn:uuid:a7a1dd4d-c44f-4692-af0c-e8a02248cc7b`
- metadata.timestamp：2027-01-01T15:48:50.588Z
- 运行模式：--ci

## 组件统计

| 生态（group） | 组件数 | 含 license | 含 hash |
| --- | ---: | ---: | ---: |
| npm | 149 | 149 | 0 |
| cargo | 1095 | 0 | 1095 |
| maven | 5 | 0 | 0 |
| **合计** | **1249** | **149** | **1095** |

三个生态通过每个组件的 `group` 字段（npm / cargo / maven）与 `properties[reqora:ecosystem]` 区分；scope 统一为 required。

## 依赖关系与校验

- `metadata.component`（项目本体，type=application）→ 直接依赖 ref：41 条。
- `dependencies[]` 条目数：1250（每个组件一条，含 npm 安装树父子关系）。
- `validateSbom()` 自检：通过 — 必填字段齐全、bom-ref 唯一、所有 dependencies 引用的 ref 均存在

## 依赖来源

- npm：npm ls --all --json（npm ls 报告 4 条 problems（已记录，不视为失败）；已排除 105 个未安装/无版本的可选或平台特定依赖占位节点；npm ls 退出码 1（存在 problems），仍按安装树采集）
- cargo：src-tauri/Cargo.lock
- maven：server/build.gradle.kts（仅声明侧，非完整传递依赖）

## 审计工具

- npm audit：ok，advisory=0（CRITICAL 0 / HIGH 0 / MODERATE 0 / LOW 0 / UNKNOWN 0）
- bun audit：unavailable，advisory=0（CRITICAL 0 / HIGH 0 / MODERATE 0 / LOW 0 / UNKNOWN 0）
- OSV：ok，advisory=26（CRITICAL 0 / HIGH 0 / MODERATE 13 / LOW 0 / UNKNOWN 13）
- cargo audit：skipped，advisory=0（CRITICAL 0 / HIGH 0 / MODERATE 0 / LOW 0 / UNKNOWN 0）
- 风险接受例外：GHSA-fc5q-39xc-vjpf=有效（详见 dependency-audit.md 4.2 节）

## 复跑命令

```bash
node scripts/supply-chain.mjs
node scripts/supply-chain.mjs --offline
node scripts/supply-chain.mjs --ci
node scripts/supply-chain.mjs --out sbom/foo
node --test test/supplyChain.test.mjs
```

说明与边界见 `docs/SUPPLY_CHAIN.md`，逐工具留痕见 `sbom/dependency-audit.md`。

