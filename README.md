<p align="center">
  <img src="docs/site/public/reqora.svg" alt="Reqora" width="92" />
</p>

<h1 align="center">Reqora（驿）</h1>

<p align="center">
  <strong>本地优先的多协议 API 工作台（GPUI 原生桌面端 · CLI · MCP）。</strong><br />
  一个工作区，装下接口调试、用例回归、场景编排与多端协作 —— 数据始终留在你自己的机器上。
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License" /></a>
  <img src="https://img.shields.io/badge/version-0.0.1-green.svg" alt="Version" />
  <img src="https://img.shields.io/badge/node-%3E%3D22-brightgreen.svg" alt="Node.js" />
  <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-lightgrey.svg" alt="Platforms" />
</p>

---

## 为什么是 Reqora

写接口的人常年在几类工具之间来回切：调试用一个、文档用一个、回归脚本用另一个，协作还得把数据上传到别人的云。Reqora 想把这些收拢到**同一个本地工作区**：

- **本地优先**：每个项目一份 SQLite 工作区，离线可用；凭据进本机保险库，不外发。
- **多协议**：HTTP、gRPC、WebSocket、SSE、TCP、MQTT、SOAP、Mock 共用一套请求 / 响应 / 断言模型。
- **从调试到回归**：把一次调通的请求沉淀成用例，再串成场景与套件，命令行和 CI 都能重跑。
- **本地优先协作**：桌面端支持 Git-native 同步；可选 Spring Boot 后端提供 API 与协作后端（当前 GPUI 不做行级云端自动同步）。
- **给 AI 留了入口**：内置 MCP 服务，让 AI 读同一份数据、走同一条执行链。

「驿」是驿站 —— 请求从这里出发，响应回到这里。

## ✨ 核心特性

- **统一请求模型**：环境变量、集合鉴权、前置 / 后置脚本、断言、响应提取，一套语义贯穿所有协议。
- **灵活代理**：支持 HTTP(S) 与 SOCKS5 / SOCKS5H（`socks5://` 本地解析域名、`socks5h://` 远端解析域名），请求级可覆盖全局代理。
- **用例与场景**：为请求挂测试用例（正向 / 负向），用条件、循环、等待、变量提取编排多步链路，再打包成套件批量回归。
- **可复现证据**：每次运行产出确定性、可 diff 的 `reqora.run.v1` 证据，可导出 JUnit XML 与 JSON 报告，接入 CI 门禁。
- **同一发送链**：GPUI 桌面端、CLI、MCP 复用 `reqora-core` 请求引擎与共享纯逻辑；模板解析等少数纯计算在 TS 与 Rust 各有一份镜像实现，由共享 golden vectors 双向约束（见 `test/dualImplementation.test.mjs` 与 `docs/ARCHITECTURE.md`），不得各自漂移。
- **AI 原生**：26 个 MCP 工具覆盖检索、编写、执行与诊断；读取默认可用，写入需显式 `--allow-write`。
- **同步与协作**：Automerge CRDT 变更日志 + Git 双向同步通道，配合可选的自托管 Spring Boot 协作后端。
- **OAuth 2.0**：支持授权码 + PKCE S256、客户端凭证、密码、隐式与设备流（RFC 8628 Device Code，含轮询退避/超时/拒绝处理），支持本地回环回调自动换 token 或粘贴回调 URL。
- **隐私设计**：外发物统一脱敏；标记为「私密」的变量永不出本机；日志只记录元信息，不落 URL、请求体与 token。
- **保险库**：凭据字段级 AES-256-GCM 加密，主密钥优先托管给 OS 钥匙串（macOS Keychain / Linux Secret Service）。

## 🔌 支持的协议

| 协议 | 说明 |
| --- | --- |
| HTTP / HTTPS | 主力协议，含自定义 HTTP 方法（PROPFIND/MKCOL/REPORT 等合法 token）、22 种代码生成目标、环境变量、鉴权、Cookie、重定向、分段计时与流式响应；GraphQL 请求走此通道，GraphQL Subscription 可一键切到 WS (`graphql-transport-ws`) 或 SSE 订阅并实时合并数据 |
| gRPC | gRPC 调用面板 |
| WebSocket | 连接、收发消息时间线 |
| SSE | 流式事件读取 |
| TCP | 原始 TCP 收发 |
| MQTT | 发布 / 订阅、QoS、Broker 连接 |
| SOAP | SOAP 请求面板 |
| Mock | 本地 Mock 服务 |
| 数据库步骤 | 场景中的 DB 步骤（仅桌面端可执行） |

## 🚀 快速开始

### 安装预构建包

桌面版为 **GPUI 原生应用**（无 WebView）：macOS 提供 `.dmg`（universal，Apple Silicon 与 Intel 通用）/ `.zip`，Windows 提供 `.exe`（NSIS 安装包）/ 便携 `.zip`，Linux 提供 `.zip`。请到仓库的 **Releases** 页面按平台下载，发布说明见 [.github/RELEASE_BODY.md](.github/RELEASE_BODY.md)，校验方法与产物清单随发布一起提供（`SHA256SUMS.txt`）。

> **签名提示**：若维护者未配置 Apple 签名与公证 secrets，macOS DMG 是**未签名、未公证**的，首次打开可能需要在「系统设置 → 隐私与安全性」中允许，或执行 `xattr -d com.apple.quarantine /path/to/Reqora.dmg`；Windows 安装包可能出现 SmartScreen 提示。请先核对校验和再运行。

### 从源码构建与运行（GPUI）

环境要求：

| 组件 | 版本 | 用途 |
| --- | --- | --- |
| Bun | 1.3+ | 脚本与依赖锁文件（`bun.lock`） |
| Node.js | 22+ | 运行测试、CLI 与 MCP |
| Rust | 1.91+（edition 2024） | GPUI 桌面端与请求引擎 |
| JDK | 21 | 可选后端 `server/` |
| Gradle | 9.8.2 wrapper | 可选后端构建（不使用 Maven） |
| MySQL | 8.4 | 可选后端冒烟测试 |

桌面版为 Rust + [GPUI](https://www.gpui.org) 原生窗口（`src-tauri/crates/reqora-gpui`），无 WebView，无需 Vite dev server。React Web 工作台、Tauri 窗口打包和公开网页版 `/?doc=<token>` 已下线，桌面只发布 GPUI。

```bash
bun install
cd src-tauri
cargo run -p reqora-gpui                  # 直接运行原生窗口（HTTP/3 rustflags 已在根 .cargo/config.toml 配置）
cargo build -p reqora-gpui --release      # release 二进制：target/release/reqora-gpui

# 回到仓库根目录跑门禁：
bun run typecheck                         # tsc --noEmit（共享 TS 模块）
bun run test                              # node --test 单测
bun run build                             # 保留的构建脚本入口：等价于 tsc --noEmit（不再构建 Web SPA）
cargo test --manifest-path src-tauri/Cargo.toml --workspace --lib
```

Release 打包（产物默认落在 `dist-gpui/`）：

```bash
node scripts/build-gpui-release.mjs       # 构建 + 打包（或 bun run gpui:package）
node scripts/build-gpui-release.mjs --skip-build   # 复用已编译二进制打包
node scripts/release.mjs                 # 一键发布：GPUI 安装包 + MCP 单文件 + reqora-send + skills 打 zip
```

平台产物：

- macOS：`.dmg` 与 `.zip`（`.app` 由系统自带 `hdiutil` 生成；有 `APPLE_SIGNING_IDENTITY` 时 codesign，否则为未签名未公证包）。
- Windows：`Reqora-GPUI-<version>-x64-setup.exe`（NSIS 3 `makensis` 生成；查找顺序 `MAKENSIS` → `PATH` → 默认安装目录）与便携 `.zip`。
- Linux：`.zip`。

若先执行 `node scripts/stage-bundle-assets.mjs --strict`，MCP / skills / `reqora-send` sidecar 会一并打进安装包的资源目录。

常用门禁命令：

```bash
cd src-tauri
cargo test -p reqora-gpui -- --test-threads=1
cargo clippy -p reqora-gpui --all-targets -- -D warnings
cd ..
bun run contract:check
bun run i18n:gpui:check
node --test test/dualImplementation.test.mjs
```

仓库根 `bun run cargo:test` / `bun run cargo:clippy` 分别等价于整个 workspace 的 `cargo test --workspace --lib` 与 `cargo clippy --workspace --all-targets -- -D warnings`（CI 口径）。

## 🧭 桌面 · CLI · MCP

**桌面端（GPUI）** —— 原生 GUI：请求编辑、集合与环境、ZIP / 多 workspace 打包导入导出、一键整库加密备份与按份数轮转、用例 / 场景 / 套件、本地 HTML 文档导出、Git 同步与设置中心。数据落在应用数据目录，每项目一个 `workspace.db`。

**命令行（CLI）** —— 把回归搬进终端与 CI：

```bash
reqora list                                  # 列出接口、场景、用例、套件、环境
reqora run-scenario "下单链路" --env 测试      # 运行场景（条件/循环/等待/提取全支持）
reqora run-case "创建成功" --junit report.xml # 运行用例并输出 JUnit XML
reqora run-suite "回归套件" --json report.json
reqora run-collection ./collection.json       # 直接运行导入的 Postman / OpenAPI 文件
reqora export --all --out ./reqora-export    # 导出全部格式 + 测试资产 + 运行证据
reqora --help
```

工作区优先级为 `--workspace` → `$REQORA_WORKSPACE` → 桌面端当前项目；脚本与桌面端共用同一份 helper 源码（内置白名单 `lodash`/`crypto`/`crypto-js`/`cheerio`/XML 模块与 `pm.*` 核心兼容 API），在 `node:vm` 中执行；导出包默认确定性输出，在没有安装 Reqora 的机器上也能阅读。

**MCP 服务** —— 让 AI 直接操作本机工作台：

```bash
reqora mcp --config         # 打印 Claude Desktop / Claude Code / Cursor / VS Code 配置片段
reqora mcp --allow-write    # 启动服务；加 --allow-write 才开放写入工具
```

26 个工具覆盖项目概览、检索接口与文档、读写用例 / 场景、运行请求 / 用例 / 场景 / 套件、读取证据与失败归因。鉴权值、敏感响应头与环境变量默认打码；读取工具默认可用，改写项目数据需要 `--allow-write`，建议在桌面端未打开该项目时使用。详见 [skills/reqora-mcp/SKILL.md](skills/reqora-mcp/SKILL.md)。

## 🏗️ 架构

- **桌面端**：Rust + GPUI 原生窗口（`src-tauri/crates/reqora-gpui`），无 WebView；通过 `workspace.rs` 的 `Intent` 队列驱动状态与 Rust 服务。
- **共享 Rust crate**：`src-tauri/src/service/`、`storage/`、`embedded.rs` 等由 `reqora_lib`（纯 `rlib`）提供给 GPUI 链接；Tauri WebView 壳（`src/main.rs`、`commands/`、`tauri.conf.json`）已全部移除，`tauri` 依赖仅保留传输无关的 `ipc::Channel` 流类型供流式桥与 GPUI 使用。
- **请求引擎**：`src-tauri/crates/reqora-core` 是纯 Rust 引擎（变量、鉴权、代理、TLS、重定向、Cookie、计时、解码），桌面直接链接，进程外经 `reqora-send` sidecar（NDJSON）调用 —— 它是唯一的发送真相源。
- **CLI / MCP 共享 TS**：`src/lib/` 下的纯逻辑模块（发送契约、模板、脱敏、代码生成、导入导出、`rowProtocol` 行模型）继续供 `bin/` 与测试使用；npm 包仍发布 `src/`。
- **后端**：可选 Spring Boot 4 + MyBatis-Plus + Flyway + MySQL，提供协作 API、管理后台 `/admin/` 与文档 payload JSON 接口；不再托管 Web SPA。

架构与工程约定详见 [skills/reqora-standards/SKILL.md](skills/reqora-standards/SKILL.md)。

## 🔐 隐私与安全

- 导出、本地 HTML 文档站 payload 与 MCP 返回值统一走脱敏出口（`src/lib/redact.ts` / Rust `redact.rs`）；导出的 Markdown / OpenAPI 只写鉴权方案与占位符，不写真实 token。
- 标记为「私密」的变量值绝不离开本机；大响应体分块落盘，仅小体积预览进入 UI 事件流。
- 保险库对凭据形态字段做 AES-256-GCM；主密钥优先用 OS 钥匙串，回退 `~/.reqora/vault.key`（0600）。**更换或删除主密钥前请先导出工作区。**
- 输入在 Rust 边界校验；桌面为原生 GPUI 窗口，不运行 WebView 页面。
- 日志只记录 method / origin / 状态码 / 耗时 / 字节数 / 错误码。安全漏洞请走私有上报通道，不要开公开 issue。

## 📁 项目结构

```text
reqora/
├── src/                  # 共享 TS 模块（npm 包与 CLI/MCP 运行时引用）
│   ├── lib/              # 纯逻辑：发送契约、脚本、脱敏、行模型、代码生成
│   ├── store/workspace/  # rowProtocol.ts 与 externalMerge.ts（行协议闭包保留）
│   └── i18n/ns/          # GPUI 词典生成源（i18n:gpui:check 读取）
├── src-tauri/            # Rust workspace
│   ├── src/service/      # 共享桌面服务（ws / tcp / grpc / mcp / ai / vault / db …）
│   ├── src/storage/      # SQLite 行存储（供 GPUI 链接）
│   └── crates/
│       ├── reqora-core/  # 纯 Rust 请求引擎
│       ├── reqora-send/  # NDJSON sidecar
│       └── reqora-gpui/  # GPUI 原生桌面壳（唯一桌面 GUI）
├── docs/site/            # VitePress 产品文档站（发布到 GitHub Pages）
├── server/               # 可选 Spring Boot 后端（协作 API 与 /admin/ 控制台）
├── bin/                  # CLI 与工具入口（reqora.mjs / evidence.mjs …）
├── scripts/              # 构建、GPUI 发布、签名与检查脚本
├── skills/               # MCP 使用手册与架构标准
├── test/                 # 单元测试（node --test）
├── examples/             # 示例（如 SSE server）
└── .github/              # CI / GPUI 发布 / 供应链工作流
```

## 🧪 测试

三套运行器，CI 另有证据门禁：

```bash
bun run test              # 共享 TS / CLI / 契约单测：由 scripts/run-tests.mjs 编排（含超时与 e2e 排除）
bun run lint              # Biome 静态检查（格式不震荡，warn 债务可见）
cd src-tauri && cargo test --workspace --lib
cd server && ./gradlew build                  # JUnit（可选后端）
node bin/evidence.mjs --gate                  # reqora.run.v1 证据门禁
bun run supply-chain                          # 依赖供应链检查
```

## ⚠️ 已知限制

- **Web 与 Tauri 壳已移除**：不再有 React Web 工作台、Vite dev server、Tauri 桌面安装包或公开网页版 `/?doc=<token>` 文档站（已发出的公开 `/?doc=` 链接不再可访问）。后端 `/api/v1/doc-sites/**` JSON 接口保留；GPUI 文档分享使用本地 HTML 导出。
- **GPUI 功能差异（相对原 Web 工作台）**：暂不提供云端行级同步（Sync Data / CRDT 自动同步 / Git→Server 转换）、组织与邀请 CRUD GUI（可用后端 API 与 `/admin/` 控制台）、场景定时调度（`scheduleInterval`）与 MCP Expose 配置面板（改用 `reqora mcp --config` / `reqora mcp --allow-write` 手动配置 AI 客户端）。
- **更新方式**：不支持自动下载安装更新，只支持 Ed25519 版本检查（`REQORA_UPDATE_MANIFEST_URL`）；升级需从 Releases 下载新版本。

- OpenAPI：侧栏「OpenAPI」打开可视化规范设计器（文档树、info/servers/operation/schema 编辑、必填与 lint 校验、3.0.3/3.1.0 导出）；GPUI 导入导出支持 securitySchemes 与全局/operation security 覆盖。
- 鉴权暂不支持 Hawk / OAuth 1.0；Digest 与 NTLM/NTLMv2 支持自动 401 挑战重试；mTLS 支持直接导入 .p12/.pfx 与口令（自动解密为 PKCS#8 + PEM），也可填写 PEM 证书/私钥/CA。
- Cookie 管理器的新增、覆盖、删除、清空与自动捕获会跨重启持久化；Cookie 值经项目保险库 AES-GCM 加密后存入 SQLite。
- 不支持 Socket.IO、Kafka，也不提供独立的流量代理 / 抓包能力。
- MQTT 支持 `mqtt://` / `mqtts://` TCP/TLS 与 `ws://` / `wss://` WebSocket 子协议；可填写完整 URL 或主机加 WebSocket path。
- 数据库步骤无法在进程外执行，需在桌面端运行。
- 静态加密不防同一 OS 用户下的其他进程；Windows 暂无原生钥匙串集成，多用户机器请勿存放生产凭据。
- 0.0.1 为首个可交付版本，发布产物可能未签名，详见发布说明。

## 📚 文档

- [变更日志](CHANGELOG.md) · [发布说明](.github/RELEASE_BODY.md)
- [Postman / Apifox 免费能力差距矩阵](docs/COMPETITOR_GAP.md)
- [贡献指南](CONTRIBUTING.md) · [行为准则](CODE_OF_CONDUCT.md) · [NOTICE](NOTICE)
- [MCP 使用手册](skills/reqora-mcp/SKILL.md) · [架构与工程标准](skills/reqora-standards/SKILL.md)
- 可选后端：[README](server/README.md) · [API 文档](server/docs/API.md) · [管理后台](server/docs/ADMIN.md)

## 🤝 贡献

欢迎参与。功能建议请先开 issue 讨论方案，安全漏洞走私有上报；提交前请跑通类型检查、测试与共享模块检查（`bun run build`），并遵守 [CONTRIBUTING.md](CONTRIBUTING.md) 中的分层、脱敏与测试约定。本项目以 MIT 发布，参与贡献即表示同意按该许可授权你的代码。

## 📄 许可

本项目基于 [MIT License](LICENSE) 发布，详见 [NOTICE](NOTICE)。

---

### 命名约定

本项目采用「双轨制」命名：**用户可见文案用 `Reqora`（中文「驿」）**，内部技术标识一律保留小写 `reqora` —— 包括 Java 包名、bundle identifier（`com.xbeeant.reqora`）、`REQORA_*` 环境变量、数据库表前缀、Flyway 迁移文件、`package.json` 的 `name` 以及 CLI 脚本路径。
