# SBOM 摘要

- 生成时间：2026-12-06T09:41:51.210Z
- 文件：`sbom/reqora-0.0.1.cdx.json`
- 项目：reqora@0.0.1
- 格式：CycloneDX 1.6
- serialNumber：`urn:uuid:fee46d6f-5b41-4f75-92ef-50a4e00957af`
- metadata.timestamp：2026-12-06T09:41:51.191Z
- 运行模式：--ci --offline

## 组件统计

| 生态（group） | 组件数 | 含 license | 含 hash |
| --- | ---: | ---: | ---: |
| npm | 105 | 105 | 0 |
| cargo | 624 | 0 | 624 |
| maven | 92 | 0 | 0 |
| **合计** | **821** | **105** | **624** |

三个生态通过每个组件的 `group` 字段（npm / cargo / maven）与 `properties[reqora:ecosystem]` 区分；scope 统一为 required。

## 依赖关系与校验

- `metadata.component`（项目本体，type=application）→ 直接依赖 ref：60 条。
- `dependencies[]` 条目数：822（每个组件一条，含 npm 安装树父子关系）。
- `validateSbom()` 自检：通过 — 必填字段齐全、bom-ref 唯一、所有 dependencies 引用的 ref 均存在

## 依赖来源

- npm：npm ls --all --json（已排除 62 个未安装/无版本的可选或平台特定依赖占位节点）
- cargo：src-tauri/Cargo.lock
- maven：gradlew.bat -q dependencies --configuration runtimeClasspath --offline --no-daemon

## 审计工具

- npm audit：skipped，advisory=0（CRITICAL 0 / HIGH 0 / MODERATE 0 / LOW 0 / UNKNOWN 0）
- bun audit：skipped，advisory=0（CRITICAL 0 / HIGH 0 / MODERATE 0 / LOW 0 / UNKNOWN 0）
- OSV：skipped，advisory=0（CRITICAL 0 / HIGH 0 / MODERATE 0 / LOW 0 / UNKNOWN 0）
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

