# 变更日志

本文件记录 Reqora（「驿」）的重要变更。格式遵循 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.0.0/) 风格（按版本倒序、以类别分组），版本号采用[语义化版本](https://semver.org/lang/zh-CN/)。

> **首个发布版本 0.0.1**，与 `package.json`、`src-tauri/tauri.conf.json`、`src-tauri/Cargo.toml`、`server/build.gradle.kts` 四处保持一致。发布说明见 [.github/RELEASE_BODY.md](.github/RELEASE_BODY.md)，下载与校验见发布页。

## [Unreleased]

### Added

- 前端 Biome 静态检查（`bun run lint`）与 i18n 门禁接入 CI；Rust workspace 启用 Clippy 基线。
- TS 与 Rust 模板解析共享 golden vectors 对称性测试，文档改为如实描述双实现边界（见 `docs/ARCHITECTURE.md`）。

### Changed

- 发布工作流在构建前重跑 contract / typecheck / lint / i18n / 单测 / 供应链门禁；发布时把产物、当前版本的 CHANGELOG 条目与自动生成的提交说明一并写入 GitHub Release。
- `src/lib/transfer.ts`、`src-tauri/src/storage.rs` 与四个巨型 React 组件按职责拆分，对外 API 不变。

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
