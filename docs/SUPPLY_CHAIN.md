# 供应链审计与 SBOM

## 复跑

```bash
node scripts/supply-chain.mjs            # 联网：完整审计 + 生成 sbom/ 产物
node scripts/supply-chain.mjs --ci       # CI：未处置 high/critical 或审计不完整时非零退出
node scripts/supply-chain.mjs --offline  # 无网络：仅采集依赖与生成 SBOM，报告标注审计未执行
node scripts/supply-chain.mjs --out sbom/foo
node --test test/supplyChain.test.mjs    # 离线校验已生成产物
```

脚本零第三方依赖，只使用 Node 内置能力与 runner 上已有的 CLI。产物写入 `sbom/`：CycloneDX 1.6 SBOM、`dependency-audit.md`（逐工具留痕 + 全部发现）、`sbom-summary.md`（统计与复跑命令）。产物中的用户目录统一脱敏为 `~`。

## 覆盖范围

| 生态 | 组件来源 | 漏洞数据来源 |
| --- | --- | --- |
| npm | `npm ls --all --json`（CI 下回退 `bun.lock`） | npm audit（显式官方 registry）+ OSV |
| cargo | `src-tauri/Cargo.lock` | OSV（含 RustSec 条目） |
| maven | `gradle dependencies --offline`（失败则仅 `server/build.gradle.kts` 声明侧） | OSV |

### 边界

- 只覆盖 lockfile / 安装树中可见的**静态**组件；不含运行时动态下载、Tauri 打包链入的系统库、容器基础镜像内的系统包。
- `bun audit` 在本机因 `.npmrc` 指向 npmmirror 而其 bulk advisory 端点返回 404，在 CI 也可能是未安装；统一记为「工具不可用」，不记为 0 漏洞。
- `cargo-audit` 未安装且按约束不联网安装，记为「跳过」；Rust 侧由 OSV 覆盖。
- OSV 中多数 RustSec 条目不提供定性严重性或 CVSS 向量，标为 `UNKNOWN`，需人工复核；不计入 high/critical 判定，也不视为无风险。
- 无漏洞 ≠ 已认证：OSV 数据随时间变化，流程不含第三方签名认证 / SLA。仓库每周一 04:23 UTC 定时复跑。

## 风险接受例外

`--ci` 默认对可靠来源的 high/critical 失败。仅在无可用修复版本且当前用法不可达时可登记例外，规则见 `SECURITY.md`：按 advisory 编号 + 生态 + 严重性精确匹配，必须写明理由与复审日期，过期自动失效，命中项仍在报告中完整留痕。

当前例外：`GHSA-fc5q-39xc-vjpf`（picomatch ReDoS，仅构建期、无修复版本），复审日期 2027-02-18。

## Vite 版本覆盖

`vitepress@1.6.4` 声明依赖 `vite@^5.4.14`，上游暂无 1.x 新版（仅 `2.0.0-alpha`）。仓库通过 `package.json` 的 `"overrides": { "vite": "6.4.6" }` 将 Vite 统一钉在 `6.4.6`（同时满足 `GHSA-587h-7wmj-h5pm` 修复线 6.4.4 与 `GHSA-p4f5-76q4-ffq7` 修复线 6.4.6）。`scripts/supply-chain.mjs` 的 `auditNpm` 会把根 `overrides` 透传给临时审计目录，保证 npm audit 结果与实际安装树一致。
