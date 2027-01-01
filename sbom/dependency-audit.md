# Reqora 依赖审计报告

- 生成时间：2027-01-01T15:46:57.288Z
- 运行模式：--ci
- 项目版本：0.0.4
- SBOM 文件：`sbom/reqora-0.0.4.cdx.json`（CycloneDX 1.6）
- 结构自检：通过（validateSbom 无错误）

> 本报告由 `scripts/supply-chain.mjs` 自动生成。所有审计工具的退出码、耗时、成功/失败原因均逐条留痕；网络失败与工具不可用一律不记为「0 漏洞」。

## 1. 环境

| 项 | 值 |
| --- | --- |
| 操作系统 | darwin 27.2.0 (arm64) |
| Node.js | v22.20.0 |
| npm | 10.9.3 |
| bun | 1.3.6 |
| cargo | cargo 1.100.1 (3acc79c0c 2026-11-05) |
| Java | ~/.jenv/shims/java: line 21: /opt/homebrew/Cellar/jenv/0.5.7/libexec/libexec/jenv: No such file or directory |
| Gradle Wrapper | 9.8.2 |
| cargo-audit | 未安装 |

## 2. 组件清单（依赖来源）

| 生态 | 来源 | 组件数 | 说明 |
| --- | --- | ---: | --- |
| npm | npm ls --all --json | 149 | npm ls 报告 3 条 problems（已记录，不视为失败）；已排除 105 个未安装/无版本的可选或平台特定依赖占位节点；npm ls 退出码 1（存在 problems），仍按安装树采集 |
| cargo | src-tauri/Cargo.lock | 1095 | 共 1099 个 [[package]]，其中 4 个本地工作区包已排除，纳入 1095 个第三方 crate |
| maven | server/build.gradle.kts（仅声明侧） | 5 | Gradle 离线解析树不可用（exitCode=null, spawnSync ./gradlew EACCES）；Maven 侧仅使用声明侧坐标，非完整传递依赖 |
| **合计** | — | **1249** | CycloneDX `components[]` 去重后数量 |

- npm 声明侧：`package.json` 共 7 个直接依赖（dependencies + devDependencies）。
- Maven 声明侧：`server/build.gradle.kts` 共 18 个坐标，Spring Boot 插件版本 4.1.2；声明侧共 18 个坐标；其中 10 个版本由 BOM 管理。
- **Maven 侧为「仅声明侧，非完整传递依赖」**：Gradle 离线解析树不可用，未采集 BOM 管理的传递依赖版本。
- Rust 本地工作区包（不作为第三方组件）：reqora@0.0.4、reqora-core@0.0.4、reqora-gpui@0.0.4、reqora-send@0.0.4。
- 项目本体 → 直接依赖的依赖关系：41 条 ref；`dependencies[]` 共 1250 条。

## 3. 审计工具执行结果（全部留痕）

| 工具 | 版本 | 状态 | 退出码 / HTTP 状态 | 耗时(ms) | advisory 数 | CRITICAL | HIGH | MODERATE | LOW | UNKNOWN | 命令 |
| --- | --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| npm audit | 10.9.3 | ok | 0 | 24993 | 0 | 0 | 0 | 0 | 0 | 0 | `npm install --package-lock-only --ignore-scripts --no-audit --registry=https://registry.npmjs.org ; npm audit --json --registry=https://registry.npmjs.org（均在临时目录 reqora-supply-chain-ZX4Vq9）` |
| bun audit | 1.3.6 | unavailable | 1 | 152 | 0 | 0 | 0 | 0 | 0 | 0 | `bun audit --json --omit=dev` |
| OSV | api.osv.dev/v1 (querybatch + vulns) | ok | HTTP 200 | 29809 | 26 | 0 | 0 | 13 | 0 | 13 | `POST https://api.osv.dev/v1/querybatch ; GET https://api.osv.dev/v1/vulns/*` |
| cargo audit | 未安装 | skipped | — | 0 | 0 | 0 | 0 | 0 | 0 | 0 | `cargo audit --json（未执行：未安装）` |

状态含义：`ok` = 成功执行并取得可靠结果；`failed` = 执行但结果无效；`unavailable` = 工具/服务不可用；`skipped` = 按约束或 --offline 未执行。**后三者一律不提供「0 漏洞」结论。**

各工具说明：

- **npm audit**（ok，2027-01-01T15:46:02.327Z）：执行成功，未发现 advisory 细节：metadata.vulnerabilities={"info":0,"low":0,"moderate":0,"high":0,"critical":0,"total":0}
- **bun audit**（unavailable，2027-01-01T15:46:27.321Z）：工具不可用：exitCode=1；镜像 bulk advisory 端点不支持（404）；未获得任何 advisory，不记为 0 漏洞 细节：error: audit request failed (status 404)
- **OSV**（ok，2027-01-01T15:46:57.282Z）：全部 13 批查询成功，命中 23 个 advisory id，已取详情 23 个 细节：querybatch 13 批（每批 ≤100）：成功 13，失败 0（HTTP API 无进程退出码，列中记录 HTTP 状态）；命中组件 16 个、去重 id 23 个
- **cargo audit**（skipped，2027-01-01T15:46:57.282Z）：cargo-audit 未安装；按约束不联网安装，跳过。Rust 侧漏洞改由 OSV（RustSec）覆盖（CI 由 taiki-e/install-action@cargo-audit 预装） 细节：error: no such command: `audit`

### 3.1 工具不可用（如实记录，不计入通过也不计入漏洞）

- **bun audit**：`unavailable` — 工具不可用：exitCode=1；镜像 bulk advisory 端点不支持（404）；未获得任何 advisory，不记为 0 漏洞
- **cargo audit**：`skipped` — cargo-audit 未安装；按约束不联网安装，跳过。Rust 侧漏洞改由 OSV（RustSec）覆盖（CI 由 taiki-e/install-action@cargo-audit 预装）

已知情况：仓库 `.npmrc` 指向 npmmirror，`bun audit` 在本机请求该镜像的 bulk advisory 端点返回 404（CI 等环境也可能是 bun 未安装），两种情况都记为「工具不可用」；脚本不会篡改仓库配置绕过，npm 生态的审计由 npm audit（显式 `--registry` 指向官方源）+ OSV 覆盖。

## 4. 高危 / 严重漏洞清单

**无高危漏洞**：本次可靠来源（npm audit / OSV）未发现 high/critical 级别的 advisory。

另有 26 条中低危 / 严重性未知的发现。全部发现按严重性分桶：

| 严重性 | 条数 |
| --- | ---: |
| CRITICAL | 0 |
| HIGH | 0 |
| MODERATE | 13 |
| LOW | 0 |
| UNKNOWN | 13 |

### 4.1 全部发现明细（含严重性未知，便于人工复核）

> OSV 的 RustSec 条目多数不提供定性严重性或 CVSS 向量，这类发现统一标为 UNKNOWN 并在此逐条列出；UNKNOWN 不等于无风险，也不触发 --ci 失败。同一漏洞可能同时存在 GHSA 与 RUSTSEC 两个 id，此处按 OSV 返回的 id 原样保留，未做跨 id 去重。

| # | 来源 | ID | 组件 | 严重性 | 摘要 | 处置建议 |
| ---: | --- | --- | --- | --- | --- | --- |
| 1 | OSV | RUSTSEC-2026-0543 | `pkg:cargo/chrono@0.4.45` | UNKNOWN | chrono is unmaintained | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 2 | OSV | GHSA-8wcq-xq25-7fhm | `pkg:cargo/cookie@0.18.2` | MODERATE | cookie: Private cookie nonces can repeat in processes that fork | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 3 | OSV | RUSTSEC-2026-0594 | `pkg:cargo/cookie@0.18.2` | MODERATE | Private cookie nonces can repeat in processes that fork | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 4 | OSV | GHSA-wrw7-89jp-8q8g | `pkg:cargo/glib@0.18.5` | MODERATE | Unsoundness in `Iterator` and `DoubleEndedIterator` impls for `glib::VariantStrIter` | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 5 | OSV | RUSTSEC-2024-0429 | `pkg:cargo/glib@0.18.5` | UNKNOWN | Unsoundness in `Iterator` and `DoubleEndedIterator` impls for `glib::VariantStrIter` | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 6 | OSV | RUSTSEC-2026-0459 | `pkg:cargo/libsqlite3-sys@0.30.1` | UNKNOWN | `libsqlite3-sys` via C SQLite CVE-2026-119375 | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 7 | OSV | RUSTSEC-2024-0436 | `pkg:cargo/paste@1.0.15` | UNKNOWN | paste - no longer maintained | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 8 | OSV | RUSTSEC-2024-0370 | `pkg:cargo/proc-macro-error@1.0.4` | UNKNOWN | proc-macro-error is unmaintained | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 9 | OSV | GHSA-c38w-74pg-36hr | `pkg:cargo/rsa@0.9.10` | MODERATE | Marvin Attack: potential key recovery through timing sidechannels | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 10 | OSV | RUSTSEC-2023-0071 | `pkg:cargo/rsa@0.9.10` | MODERATE | Marvin Attack: potential key recovery through timing sidechannels | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 11 | OSV | RUSTSEC-2026-0649 | `pkg:cargo/serde_json@1.0.154` | UNKNOWN | Deserializing RawValue from Map skips JSON validation | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 12 | OSV | RUSTSEC-2026-0650 | `pkg:cargo/serde_json@1.0.154` | UNKNOWN | Parsing Value from untrusted input can overflow stack | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 13 | OSV | RUSTSEC-2026-0659 | `pkg:cargo/serde_json@1.0.154` | UNKNOWN | Deserialization of `bool` in a map key can produce non-UTF-8 error message | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 14 | OSV | RUSTSEC-2026-0192 | `pkg:cargo/ttf-parser@0.25.1` | UNKNOWN | `ttf-parser` is unmaintained | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 15 | OSV | RUSTSEC-2026-0592 | `pkg:cargo/url@2.5.8` | UNKNOWN | Stack overflow in `Url::origin()` on nested `blob:` URLs | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 16 | OSV | RUSTSEC-2026-0724 | `pkg:cargo/zbus@5.19.0` | MODERATE | A message with an unknown header field can cut a program off from D-Bus | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 17 | OSV | RUSTSEC-2026-0740 | `pkg:cargo/zbus@5.19.0` | MODERATE | One message can cut a program off from D-Bus or use up its memory | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 18 | OSV | RUSTSEC-2026-0752 | `pkg:cargo/zbus@5.19.0` | MODERATE | A deadlock can stop a D-Bus service from answering calls | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 19 | OSV | RUSTSEC-2026-0724 | `pkg:cargo/zbus@6.3.0` | MODERATE | A message with an unknown header field can cut a program off from D-Bus | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 20 | OSV | RUSTSEC-2026-0740 | `pkg:cargo/zbus@6.3.0` | MODERATE | One message can cut a program off from D-Bus or use up its memory | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 21 | OSV | RUSTSEC-2026-0752 | `pkg:cargo/zbus@6.3.0` | MODERATE | A deadlock can stop a D-Bus service from answering calls | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 22 | OSV | RUSTSEC-2026-0371 | `pkg:cargo/zbus_names@4.3.5` | UNKNOWN | `zbus_names` is unmaintained | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 23 | OSV | RUSTSEC-2026-0751 | `pkg:cargo/zgvariant@2.0.0` | MODERATE | Untrusted data can use up memory, overflow the stack or cause a panic | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 24 | OSV | RUSTSEC-2026-0370 | `pkg:cargo/zvariant@5.15.1` | UNKNOWN | `zvariant` is unmaintained | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 25 | OSV | RUSTSEC-2026-0741 | `pkg:cargo/zvariant@5.15.1` | MODERATE | Untrusted data can use up memory or cause a panic | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |
| 26 | OSV | RUSTSEC-2026-0372 | `pkg:cargo/zvariant_derive@5.15.1` | UNKNOWN | `zvariant_derive` is unmaintained | 升级到该 advisory 的 patched 版本；无修复版本时评估缓解措施或替换组件 |

### 4.2 风险接受例外（已登记，过期自动失效）

登记文件：`supply-chain-exceptions.json`（按 advisory 编号 + 生态 + 严重性精确匹配）。

| Advisory | 别名 | 生态 | 严重性 | 状态 | 命中发现 | 登记日期 | 复审日期 | 理由 | 缓解措施 |
| --- | --- | --- | --- | --- | ---: | --- | --- | --- | --- |
| GHSA-fc5q-39xc-vjpf | CVE-2026-112366 | npm | HIGH | 有效 | 0 | 2026-11-18 | 2027-02-18 | picomatch <= 4.0.7 的 ReDoS 只影响由攻击者控制、且包含重复 extglob（如 +(*) / +(*a)）的 glob 模式。本项目仅在构建期经 vite / tailwindcss / chokidar 间接引入 picomatch：它不进入运行时产物，应用也没有把用户可控字符串传入 glob 匹配的调用路径。上游 GHSA 明确标注 Patched versions: None，最新版 4.0.7 仍在受影响范围内；实测降级 vite 至 6.2.7 / 6.4.4 或升至 7.x、tailwindcss 升至 4.3.5 均无法消除该 advisory，反而引入 vite 自身的 high 级漏洞（<= 6.4.3）。EPSS 0.335%（27 分位）。因此作为构建期、当前不可达的有限风险登记接受，而非关闭供应链门禁。 | 不向 picomatch 传递任何用户可控的 glob 模式；保持构建期工具链与运行时产物隔离；订阅 GHSA-fc5q-39xc-vjpf / micromatch/picomatch#194，一旦发布修复版本立即升级并删除本例外。 |

## 5. 处置建议

1. 保持当前依赖版本，按第 7 节的定时/推送流程持续复跑（OSV 数据库随时间更新，今天无漏洞不代表明天无漏洞）。
2. 对「工具不可用」的条目在具备条件时补齐（例如安装 cargo-audit、在能访问官方源的机器上复跑 npm audit）。
3. 依赖升级后重新生成 SBOM，确保 bom-ref 与实际版本一致。
4. 上表中 13 条严重性为 UNKNOWN 的发现（OSV/RustSec 未提供定性严重性或 CVSS 向量）需安排人工复核，确认受影响版本与当前用法下是否可被触发；UNKNOWN 既不计入 high/critical，也不视为无风险。

## 6. 哪些没查到 / 为什么

- **bun audit**：本机为镜像 404（其他环境可能是 bun 未安装），记为工具不可用；其本应覆盖的 npm 生态已由 npm audit + OSV 覆盖。
- **cargo audit**：未安装且按约束不联网安装，状态 skipped；Rust 侧由 OSV（含 RustSec 条目）覆盖。CI 由 `taiki-e/install-action@cargo-audit` 预装该工具。
- **RustSec 条目的严重性**：OSV 中 13 条 RustSec advisory 未提供定性严重性与 CVSS 向量，脚本如实标为 UNKNOWN 并在 4.1 节逐条列出，未凭空判定级别；这部分风险需人工复核。
- **Maven 传递依赖**：Gradle 离线解析树不可用，SBOM 中 Maven 组件为「仅声明侧，非完整传递依赖」，未解析到的传递依赖不会被 OSV 查询。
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

