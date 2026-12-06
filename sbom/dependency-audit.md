# Reqora 依赖审计报告

- 生成时间：2026-12-06T09:41:51.207Z
- 运行模式：--ci --offline
- 项目版本：0.0.1
- SBOM 文件：`sbom/reqora-0.0.1.cdx.json`（CycloneDX 1.6）
- 结构自检：通过（validateSbom 无错误）

> 本报告由 `scripts/supply-chain.mjs` 自动生成。所有审计工具的退出码、耗时、成功/失败原因均逐条留痕；网络失败与工具不可用一律不记为「0 漏洞」。

## 1. 环境

| 项 | 值 |
| --- | --- |
| 操作系统 | win32 10.0.22621 (x64) |
| Node.js | v22.23.4 |
| npm | 10.9.9 |
| bun | 1.4.4 |
| cargo | cargo 1.100.1 (3acc79c0c 2026-11-05) |
| Java | java version "21.0.4" 2024-07-16 LTS |
| Gradle Wrapper | 9.8.2 |
| cargo-audit | 未安装 |

## 2. 组件清单（依赖来源）

| 生态 | 来源 | 组件数 | 说明 |
| --- | --- | ---: | --- |
| npm | npm ls --all --json | 105 | 已排除 62 个未安装/无版本的可选或平台特定依赖占位节点 |
| cargo | src-tauri/Cargo.lock | 624 | 共 627 个 [[package]]，其中 3 个本地工作区包已排除，纳入 624 个第三方 crate |
| maven | gradlew.bat -q dependencies --configuration runtimeClasspath --offline --no-daemon | 92 | 从 runtimeClasspath 解析树提取 92 个去重的 group:artifact:version（含传递依赖，已排除 (c) 约束行） |
| **合计** | — | **821** | CycloneDX `components[]` 去重后数量 |

- npm 声明侧：`package.json` 共 18 个直接依赖（dependencies + devDependencies）。
- Maven 声明侧：`server/build.gradle.kts` 共 18 个坐标，Spring Boot 插件版本 4.1.2；声明侧共 18 个坐标；其中 10 个版本由 BOM 管理。
- Rust 本地工作区包（不作为第三方组件）：reqora@0.0.1、reqora-core@0.0.1、reqora-send@0.0.1。
- 项目本体 → 直接依赖的依赖关系：60 条 ref；`dependencies[]` 共 822 条。

## 3. 审计工具执行结果（全部留痕）

| 工具 | 版本 | 状态 | 退出码 / HTTP 状态 | 耗时(ms) | advisory 数 | CRITICAL | HIGH | MODERATE | LOW | UNKNOWN | 命令 |
| --- | --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| npm audit | 10.9.9 | skipped | — | 0 | 0 | 0 | 0 | 0 | 0 | 0 | `(临时目录) npm audit --json` |
| bun audit | 1.4.4 | skipped | — | 0 | 0 | 0 | 0 | 0 | 0 | 0 | `bun audit --json --omit=dev` |
| OSV | api.osv.dev/v1 (querybatch + vulns) | skipped | — | 0 | 0 | 0 | 0 | 0 | 0 | 0 | `POST https://api.osv.dev/v1/querybatch ; GET https://api.osv.dev/v1/vulns/*` |
| cargo audit | 未安装 | skipped | — | 0 | 0 | 0 | 0 | 0 | 0 | 0 | `cargo audit --json（未执行：未安装）` |

状态含义：`ok` = 成功执行并取得可靠结果；`failed` = 执行但结果无效；`unavailable` = 工具/服务不可用；`skipped` = 按约束或 --offline 未执行。**后三者一律不提供「0 漏洞」结论。**

各工具说明：

- **npm audit**（skipped，2026-12-06T09:41:51.192Z）：--offline：跳过联网步骤（临时 lock 生成与 audit 均未执行）
- **bun audit**（skipped，2026-12-06T09:41:51.193Z）：--offline：跳过联网步骤（未执行）
- **OSV**（skipped，2026-12-06T09:41:51.193Z）：--offline：跳过联网步骤，未查询 821 个 purl
- **cargo audit**（skipped，2026-12-06T09:41:51.193Z）：cargo-audit 未安装；按约束不联网安装，跳过。Rust 侧漏洞改由 OSV（RustSec）覆盖 细节：error: no such command: `audit`

### 3.1 工具不可用（如实记录，不计入通过也不计入漏洞）

- **npm audit**：`skipped` — --offline：跳过联网步骤（临时 lock 生成与 audit 均未执行）
- **bun audit**：`skipped` — --offline：跳过联网步骤（未执行）
- **OSV**：`skipped` — --offline：跳过联网步骤，未查询 821 个 purl
- **cargo audit**：`skipped` — cargo-audit 未安装；按约束不联网安装，跳过。Rust 侧漏洞改由 OSV（RustSec）覆盖

已知情况：仓库 `.npmrc` 指向 npmmirror，`bun audit` 在本机请求该镜像的 bulk advisory 端点返回 404（CI 等环境也可能是 bun 未安装），两种情况都记为「工具不可用」；脚本不会篡改仓库配置绕过，npm 生态的审计由 npm audit（显式 `--registry` 指向官方源）+ OSV 覆盖。

## 4. 高危 / 严重漏洞清单

**未能完成完整审计**：部分联网审计工具不可用，故不给出「无高危漏洞」结论，也不把未覆盖部分记为「0 漏洞」。请在网络可用时复跑（见第 7 节）。

### 4.2 风险接受例外（已登记，过期自动失效）

登记文件：`supply-chain-exceptions.json`（按 advisory 编号 + 生态 + 严重性精确匹配）。

| Advisory | 别名 | 生态 | 严重性 | 状态 | 命中发现 | 登记日期 | 复审日期 | 理由 | 缓解措施 |
| --- | --- | --- | --- | --- | ---: | --- | --- | --- | --- |
| GHSA-fc5q-39xc-vjpf | CVE-2026-112366 | npm | HIGH | 有效 | 0 | 2026-11-18 | 2027-02-18 | picomatch <= 4.0.7 的 ReDoS 只影响由攻击者控制、且包含重复 extglob（如 +(*) / +(*a)）的 glob 模式。本项目仅在构建期经 vite / tailwindcss / chokidar 间接引入 picomatch：它不进入运行时产物，应用也没有把用户可控字符串传入 glob 匹配的调用路径。上游 GHSA 明确标注 Patched versions: None，最新版 4.0.7 仍在受影响范围内；实测降级 vite 至 6.2.7 / 6.4.4 或升至 7.x、tailwindcss 升至 4.3.5 均无法消除该 advisory，反而引入 vite 自身的 high 级漏洞（<= 6.4.3）。EPSS 0.335%（27 分位）。因此作为构建期、当前不可达的有限风险登记接受，而非关闭供应链门禁。 | 不向 picomatch 传递任何用户可控的 glob 模式；保持构建期工具链与运行时产物隔离；订阅 GHSA-fc5q-39xc-vjpf / micromatch/picomatch#194，一旦发布修复版本立即升级并删除本例外。 |

## 5. 处置建议

1. 保持当前依赖版本，按第 7 节的定时/推送流程持续复跑（OSV 数据库随时间更新，今天无漏洞不代表明天无漏洞）。
2. 对「工具不可用」的条目在具备条件时补齐（例如安装 cargo-audit、在能访问官方源的机器上复跑 npm audit）。
3. 依赖升级后重新生成 SBOM，确保 bom-ref 与实际版本一致。
4. 上表中 0 条严重性为 UNKNOWN 的发现（OSV/RustSec 未提供定性严重性或 CVSS 向量）需安排人工复核，确认受影响版本与当前用法下是否可被触发；UNKNOWN 既不计入 high/critical，也不视为无风险。

## 6. 哪些没查到 / 为什么

- **bun audit**：本机为镜像 404（其他环境可能是 bun 未安装），记为工具不可用；其本应覆盖的 npm 生态已由 npm audit + OSV 覆盖。
- **cargo audit**：未安装且按约束不联网安装，状态 skipped；Rust 侧由 OSV（含 RustSec 条目）覆盖。
- **RustSec 条目的严重性**：OSV 中 0 条 RustSec advisory 未提供定性严重性与 CVSS 向量，脚本如实标为 UNKNOWN 并在 4.1 节逐条列出，未凭空判定级别；这部分风险需人工复核。
- **npm audit / OSV / bun audit**：`--offline` 模式下全部未执行（依赖清单采集仍照常完成），**审计未执行**，本报告不构成漏洞结论。
- **OSV**：--offline：跳过联网步骤，未查询 821 个 purl。受影响组件本次未做漏洞查询，请联网复跑。
- **风险接受例外**：命中例外的漏洞仍由 npm audit / OSV 报告，并在 4.1 / 4.2 节完整留痕；仅不计入 `--ci` 的「未处置 high/critical」判定。例外过期或配置无效会立即恢复失败。登记规则见 `SECURITY.md`，支持边界见 `docs/SUPPLY_CHAIN.md`。
- **动态/运行时依赖**：仅覆盖 lockfile 与安装树中可见的静态组件；不含运行时动态下载、Tauri 打包时链入的操作系统库、以及容器基础镜像内的系统包。详见 `docs/SUPPLY_CHAIN.md` 的支持边界。
- **无漏洞 ≠ 已认证**：OSV 结果随时间变化，且本流程不含第三方签名认证 / 无 SLA。

## 7. 复跑命令

```bash
node scripts/supply-chain.mjs                 # 联网：完整审计 + SBOM
node scripts/supply-chain.mjs --offline       # 无网络：仅采集 + SBOM，报告标注审计未执行
node scripts/supply-chain.mjs --ci            # CI：发现可靠 high/critical 或审计不完整时非零退出
node scripts/supply-chain.mjs --out sbom/foo  # 自定义输出目录
node --test test/supplyChain.test.mjs         # 离线校验已生成产物
```

