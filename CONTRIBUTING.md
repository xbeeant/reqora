# 参与贡献

感谢你愿意改进 Reqora（「驿」）。本项目以 [MIT](LICENSE) 许可发布；提交贡献即表示你同意按该许可授权你的代码。

## 开始之前

- 先搜索已有 issue，避免重复；功能建议请先开 issue 讨论方案，再动手写大改动。
- **安全漏洞不要开公开 issue**，请按 [SECURITY.md](SECURITY.md) 走私有上报。
- 本项目采用「双轨制」命名：用户可见文案用 **Reqora**，内部技术标识一律保留 `reqora`（Java 包名、bundle identifier、`REQORA_*` 环境变量、DB 表前缀、Flyway 迁移文件、`package.json.name`、CLI 脚本路径），见 README 末尾说明。

## 环境要求

| 组件 | 版本 | 用途 |
| --- | --- | --- |
| Bun | 1.3+ | 脚本与依赖管理（锁文件为 `bun.lock`） |
| Node.js | 22+ | 运行测试与 CLI（`bun run test` 实际仍是 `node --test`） |
| Rust | 1.91+（edition 2024） | GPUI 桌面端与共享 Rust crate |
| JDK | 21 | 可选后端 `server/` |
| Gradle | 9.8.2 wrapper | 后端构建，**不使用 Maven** |
| MySQL | 8.4 | 可选后端冒烟测试 |

macOS 还需 Xcode Command Line Tools；Linux 构建 GPUI 桌面端需要 X11 / Wayland / xkbcommon / fontconfig 开发包（如 `libx11-dev`、`libxkbcommon-dev`、`libxkbcommon-x11-dev`、`libwayland-dev`、`libfontconfig-dev`）。

## 本地开发

```bash
bun install
cd src-tauri && cargo run -p reqora-gpui   # 运行 GPUI 原生桌面窗口（无 WebView / Vite）

# 回到仓库根目录：
bun run typecheck        # tsc --noEmit（共享 src/lib 等 TS 模块）
bun run test             # 由 scripts/run-tests.mjs 编排（含超时与 e2e 排除）
bun run build            # 保留的构建检查入口：tsc --noEmit（React SPA 与 Vite 构建已移除）
cd src-tauri && cargo test --workspace --lib

cd server && ./gradlew build     # 后端单元测试
node bin/reqora.mjs --help  # CLI 冒烟
```

注意：

- 桌面端只保留 GPUI 原生窗口（`src-tauri/crates/reqora-gpui`）；React 工作台、`vite.config.ts`、`bun run dev`、`tauri:dev` 以及 Tauri WebView 壳（`tauri.conf.json`、`src-tauri/src/main.rs`、`src-tauri/src/commands/`）均已移除。根 crate `src-tauri` 仅保留 `reqora_lib`（纯 `rlib`）供 GPUI 链接共享服务。
- HTTP/3 所需的 `--cfg reqwest_unstable` 已配置在仓库根 `.cargo/config.toml`，从根目录带 `--manifest-path` 或在 `src-tauri/` 内执行 cargo 都会生效。
- 依赖下载若需代理，Gradle wrapper 走 JVM 参数 `GRADLE_OPTS="-Dhttps.proxyHost=... -Dhttps.proxyPort=..."`，不读 shell 的 `HTTPS_PROXY`。
- 后端冒烟需要真实 MySQL 与 `server/.env`。用 `set -a; source server/.env; set +a` 注入环境变量，**不要在脚本里写明文口令**；本地 curl 加 `--noproxy '*'`（后端默认 18080）。

## 代码约定

- 分层：桌面 GUI 状态与交互在 `src-tauri/crates/reqora-gpui/src/`（`workspace.rs` 处理 `Intent` 队列），共享业务规则在 `src-tauri/src/service/`，持久化在 `src-tauri/src/storage/`（SQLite 行存储，与后端 `ws_entity` 行模型同构）。`src/lib/cloudSync.ts` → `syncStateStore.ts` 与 `rowProtocol.ts` 作为共享行协议/`bench.mjs` 传递闭包保留；`syncStateStore.ts` 直接调用 `__TAURI_INTERNALS__.invoke`，`src/lib/api.ts` 仅在 `__TAURI_INTERNALS__.invoke` 存在时动态 `import("@tauri-apps/api/core")`，因此 Node/bench/CLI 加载链完全不解析该包，npm 依赖中也不声明 `@tauri-apps/api`。
- 所有进入桌面端与后端边界的输入都必须在 Rust 侧校验（方法白名单、scheme、header、body 与快照大小上限）。
- CLI 脚本在 `node:vm` 隔离上下文执行，不得为宿主环境引入任意原生模块访问。
- CLI 与桌面端复用 `src/lib/` 下的生产模块（模板替换、断言、变量提取、快照归一化），并且 CLI 的 `bin/cliScriptRuntime.mjs` 直接 import `src/lib/scripts.ts` 导出的 `WORKER_HELPERS_SOURCE` 在 `node:vm` 里执行脚本——**不要复制一份 helper 源码**。改动 helper 语义时桌面端与 CLI 会同时变化，请同步更新 `test/cliScripts.test.mjs`。
- `AuthSpec` 的 `inherit` 是 **GUI 层专用**标记：Rust 的 `AuthSpec` 是 internally-tagged serde 枚举，不能反序列化 `inherit`。发送前由 GPUI `workspace.rs::collection_auth_for_draft` 与 CLI/MCP `wireSpec.ts:toWireAuth()` 解析。用例与场景引用用例步骤保存的是带新 id 的请求副本（`cases.ts:newCaseFromRequest`），解析必须支持 `ApiCase.requestId` / `resolveStepOwnerRequestId(step, cases)` 回退；导出（`transfer.ts`）也要先解析再输出。跑 `test/authInheritance.test.mjs` 的架构护栏用例。
- 新增任何会进入工作区快照的字段时，同步检查 `src/lib/redact.ts` 的递归脱敏规则；`stripForUpload()` **必须保持深拷贝**，浅拷贝会把置空的凭据写回用户磁盘。私密变量（`KeyValue.secret`）在外发物中必须保持脱敏；`normalizeRequest()` 重建 KeyValue 数组、`setPathValue()` 编辑路径参数、`applyEnvMerge()` 合并环境时都要保留该标记（合并时随来源值迁移），回到「自动」时必须删除字段而不是写入 `undefined`（否则 `stableStringify` 会产生虚假同步差异）。
- 云端同步走统一行模型：快照拆行 / 重组 / 合并只用 `src/lib/workspaceRows.ts` 的 `snapshotToRows` / `rowsToSnapshot` / `mergeRows`，行 payload 字段名必须与后端 `WorkspaceRowDtos` 与桌面端 `storage.rs` 三方一致（改动任何一侧时跑 `test/workspaceRows.test.mjs` 与后端 `WorkspaceRowProtocolTest`）。不要在共享行协议模块里引入整快照直接覆盖写回路径。
- 导出文件是外发物：Markdown / OpenAPI 导出不得写入真实 token / 密码 / API Key 值。新增鉴权变体时同步更新 `transfer.ts` 的 `mdAuthLine()`（只写方案 + 占位符）与 `authToSecurity()`，并跑 `test/transfer.test.mjs` 的脱敏断言。
- 日志只记录 method / origin / 状态码 / 耗时 / 字节数 / 错误码；不要记录完整 URL、请求头、请求体、token 或密码。
- 单元测试：共享 TS 纯逻辑与 CLI/MCP 放 `test/*.test.mjs`（Node 原生 test runner，可直接加载 `.ts`），Rust 放 `#[cfg(test)]`，后端放 JUnit。新增行为请同时补测试。

## 不要做的事

- **绝对不要修改 `server/src/main/resources/db/migration/V*.sql` 中的任何字符（包括注释）**——Flyway 会校验 checksum，改动会导致任何已按旧版本初始化的数据库无法通过校验。
- 不要提交 `.env`、`server/.env`、私钥、证书、token 或真实客户数据。仓库已忽略 `.env*`（仅放行 `.env.example`）与常见签名材料后缀。
- 不要为后端引入 `pom.xml` 或 Maven 命令。
- 不要把云端整份载荷直接写回本地工作区：同步只走行级合并（`workspaceRows.ts`），上传前由 `stripForUpload` 负责剔除本机专属域与凭据。

## 提交与 PR

提交信息用 `type: 简述`，type 取 `feat` / `fix` / `docs` / `refactor` / `test` / `chore`。PR 请说明动机、改动范围与验证结果，并确认：

- [ ] `bun run typecheck`、`bun run test:all`、`bun run lint`、`bun run i18n:gpui:check`、`bun run contract:check` 通过
- [ ] `cargo test --workspace --lib`（在 `src-tauri/` 内）通过
- [ ] 涉及后端时 `./gradlew build` 与 `scripts/smoke.mjs` 通过
- [ ] 新增行为有对应测试
- [ ] 没有改动 Flyway 迁移文件，没有提交任何凭据
- [ ] 用户可见文案用 Reqora，内部标识保持 `reqora`

## 维护者发布前检查

- [ ] 版本号已同步：`package.json`、`src-tauri/Cargo.toml`、`reqora-core` / `reqora-send` / `reqora-gpui` 的 `Cargo.toml`（或运行 `bun run release` 自动写回），`CHANGELOG.md` 已更新，tag 与版本号一致
- [ ] 签名与公证 secrets 已配置；未配置时 release 工作流会产出**未签名** GPUI DMG / 安装包，需在发布说明里明确提示
- [ ] 只发布 GPUI 安装包（macOS dmg/zip、Windows NSIS setup.exe/zip、Linux zip）与 MCP / sidecar 资源；不再生成 Tauri bundle 或 Windows 自更新 `update.json`
- [ ] 如配置 GPUI 版本检查（Ed25519 清单），使用 `bun run update:sign` 生成签名信封并核对 `REQORA_UPDATE_MANIFEST_URL` 与内置公钥一致
