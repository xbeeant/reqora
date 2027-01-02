# 变更日志

本文件记录 Reqora（「驿」）的重要变更。格式遵循 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.0.0/) 风格（按版本倒序、以类别分组），版本号采用[语义化版本](https://semver.org/lang/zh-CN/)。

> 当前版本 **0.0.4**，在 `package.json`、`src-tauri/Cargo.toml`、`src-tauri/crates/reqora-gpui/Cargo.toml`、`server/build.gradle.kts` 及 `Cargo.lock` 中保持一致；首个发布版本为 [0.0.1]。发布说明见 [.github/RELEASE_BODY.md](.github/RELEASE_BODY.md)，下载与校验见发布页。

## [Unreleased]

### Added

- **HTTP Digest 认证**：Rust 请求引擎自动读取 401 `WWW-Authenticate` 挑战并重试，支持 RFC 7616 的 MD5、SHA-256、SHA-512-256（含 `-sess`）与 `qop=auth`；GPUI 鉴权编辑器、变量替换、Postman 导入导出、共享 TS OpenAPI 导入导出及 Node 降级诊断同步更新。
- **Cookie 管理器**：响应 Cookies 标签新增手动 Cookie 新增/覆盖/删除与安全属性展示；核心 CookieStore 统一校验 Domain、Path、Name、过期时间并阻止控制字符注入。
- **GPUI 原生桌面版（`reqora-gpui` 0.0.4）**：以 Rust + GPUI 实现原生单窗口工作台，与 Tauri 壳共用 `reqora-core` 发送链和本地存储，支持接口调试、用例/场景/套件、协议工具、文档、同步与设置中心；启动通过单实例锁避免多进程同时写同一工作区。
- GPUI 事件级测试（`tests/events.rs` 使用 `TestApp` 驱动指针/键盘事件）与无障碍/焦点管理支持。
- 前端 Biome 静态检查（`bun run lint`）与 i18n 门禁接入 CI；Rust workspace 启用 Clippy 基线。
- TS 与 Rust 模板解析共享 golden vectors 对称性测试，文档改为如实描述双实现边界（见 `docs/ARCHITECTURE.md`）。

### Changed

- **桌面端全面切换为 GPUI**：移除 React Web 工作台（组件、Zustand store、Vite 入口）、`/?doc=<token>` 公开网页版文档站与 Tauri WebView 打包链；`release.yml` 与 `scripts/release.mjs` 只发布 GPUI 原生安装包，版本号不再写回 `tauri.conf.json`。
- **桌面能力边界收口**：公开网页版 `/?doc=<token>` 链接不再可访问（后端 `/api/v1/doc-sites` 数据接口保留）；云端行级同步、组织/邀请 CRUD、场景定时运行、MCP Expose 配置面板与 Tauri 自动更新安装器暂不在 GPUI 提供，文档与发布说明已同步注明。
- GPUI 版 ⌘S 按 `active_tab.kind` 分派（case 写回用例、history/revision 只读），启动布局等待工作区加载完成，右键菜单收敛为单一状态源，自动保存改为 debounce + 脏路径检测，发布快照改为 Arc 共享，响应体行渲染改为虚拟窗口。
- 发布工作流在构建前重跑 contract / typecheck / lint / i18n / 单测 / 供应链门禁；发布时把产物、当前版本的 CHANGELOG 条目与自动生成的提交说明一并写入 GitHub Release。
- `src/lib/transfer.ts`、`src-tauri/src/storage.rs` 与四个巨型 React 组件按职责拆分，对外 API 不变。

## [0.0.4] - 2026-12-28

GPUI 原生桌面版（0.0.4）：在 Tauri 2 桌面壳之外新增基于 Rust + [GPUI](https://www.gpui.org) 的无 WebView 原生窗口 `src-tauri/crates/reqora-gpui`，与 Tauri 壳共享 cargo workspace、`reqora-core` 请求引擎与工作区数据格式。本版本按 [Web → GPUI 对照台账](docs/visual-ref/PARITY_LEDGER.md) 对齐入口、交互与文案，并补齐独立发布链路。

### Added

- **GPUI 原生桌面窗口**：直接运行单进程二进制，无需 Vite dev server 或 WebView；覆盖请求编辑与 8 个子标签、响应 11 个标签、用例 / 场景 / 套件 / 模型 / 文档 / 历史详情页、协议面板（WS / TCP / MQTT / SOAP / gRPC / MCP）与 Mock、设置中心 11 个内面板、环境变量管理、导入导出、原生 Git 同步与外部写入监听（2 秒 + 聚焦）。
- **交互与双语对齐**：Tree / Folder / Collection / Tab 右键菜单、顶栏项目与环境选择、侧栏就地搜索与 240–440px 可拖拽持久化分隔条、请求行复制 / 删除与文件夹行新建子文件夹 hover 入口、URL `{{` 变量补全下拉、全量 zh/en 词典（由 `scripts/generate-i18n.mjs` 从 Web `src/i18n/ns/**` 生成 `web_i18n.json`，GPUI 专有文案由 `gpui_i18n.json` 补齐）及顶栏语言切换。
- **GPUI 发布链路**：`scripts/build-gpui-release.mjs` 构建并封装 macOS `.app` / `.dmg` / `.zip`（系统自带 `hdiutil`，可选 `APPLE_SIGNING_IDENTITY` 签名）与 Windows / Linux `.zip`，可随包打入 MCP / skills / `reqora-send` 资源；`release.mjs --gpui` 与 `release.yml` 纳入版本一致性校验、macOS universal 合成与产物上传。

### Changed

- **GPUI 更新通道（当前状态）**：GPUI 版暂不提供自动更新安装器，也不复用 Tauri 的 Windows-only `update.json` 链路，仅保留现有 Ed25519 版本检查；升级需从 Releases 页面重新下载安装包。这是当前状态的有意取舍，后续如需自动更新另行设计。
- **诚实能力边界**：行级云端同步、后台定时轮询与部分仍需行内编辑的复杂表单未伪装为等价实现，继续以台账与错误提示标明边界；三端同一发送链与 `reqora.run.v1` 证据口径保持一致。
- **工程门禁**：Rust CI 增加 `cargo fmt --check`，供应链 CI 预装 `cargo-audit` 以避免审计被跳过，i18n 生成与一致性检查可重复执行。

### Fixed

- 修复 GPUI 滚动根因（`ScrollExt` 写入 `Interactivity::base_style.overflow` 并绑定 `ElementId`），补齐响应面板、原始报文、历史详情垂直滚动与长文本自动换行。
- 修复接口删除 / 复制 / 移动目录及右键菜单当前目录勾选与滚动、侧栏与详情区布局遮挡、窄侧栏截断、断词截断、重复标签与接口名 / 描述 / 文件夹名换行（`whitespace_normal` + `line_clamp(2)`）。
- 修复控制台标题 / 自动滚动 / tooltip 与英文模式下的原始 i18n key、URL 输入焦点与方法选择器点击命中、环境变量 KV 表格折叠与私密策略对齐、以及发布 `--gpui` 产物被清空的问题。

## [0.0.1] - 2026-11-15

Reqora 的首个可交付版本：一个本地优先、可自托管的多协议 API 工作台，把接口调试、用例回归、场景编排与协作同步收拢进同一个本地工作区。数据默认留在用户机器上，凭据进入本地保险库，不依赖任何外部服务即可完整使用。

作为首个版本，没有可供比较或回溯的既有状态，因此本版本包含的全部内容均为首次提供，统一归入 Added。

### Added

- **多协议工作台**：HTTP/HTTPS、gRPC、WebSocket、SSE、TCP、MQTT、SOAP 与 Mock 共用统一的请求 / 响应 / 断言模型；桌面端、命令行与 MCP 复用同一条发送链，行为一致。
- **用例与场景编排**：为接口沉淀测试用例，通过条件、循环、等待、变量提取与数据行编排多步链路，并打包成套件批量回归；统一执行历史记录每次运行的真实参数与结果。
- **同步与协作**：提供基于 Automerge CRDT 的变更日志与 Git-native 双向同步通道，串联 Git、协作服务端与工作区，并提供冲突裁决；协作服务端开箱可用，不部署也可单机使用。
- **AI 与工程能力**：内置 MCP 服务，向 AI 客户端开放接口检索、用例与场景读写、执行与失败诊断；MCP 写入冲突可见、可回滚，避免桌面端静默覆盖外部改动。同时提供本地保险库、AI 辅助生成与代码生成。
- **执行引擎降级透明**：环境缺少原生发送引擎时，Node 降级会输出能力差异清单，并在运行证据中如实标注实际使用的传输引擎，不伪装成两端等价。
- **接口文档**：支持接口文档编写与文档站分享，导出内容自动脱敏，不携带真实凭据。
- **可靠构建与发布**：版本一致性校验、签名更新清单与校验和文件随发布产物一同提供，产物可验证、可追溯；依赖选用已修复已知高危漏洞的版本。

---

完整变更见本文件，逐版本发布说明见 [.github/RELEASE_BODY.md](.github/RELEASE_BODY.md)。
