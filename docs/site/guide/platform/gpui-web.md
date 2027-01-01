---
title: 桌面平台与能力边界
---

# 桌面平台与能力边界

Reqora 桌面端现在只发布 **GPUI 原生桌面端**（`src-tauri/crates/reqora-gpui`）。原 Tauri WebView 壳、React Web 工作台（`bun run dev` / Vite）与公开网页版 `/?doc=<token>` 文档站已一并下线。

## 启动方式

| 形态 | 命令 | 说明 |
| --- | --- | --- |
| GPUI 桌面 | `cd src-tauri && cargo run -p reqora-gpui` | 原生单窗口，无 WebView，数据落在本地 SQLite |
| CLI | `reqora --help` 或 `node bin/reqora.mjs` | 终端 / CI 运行集合、场景、套件与导出 |
| MCP | `reqora mcp` | 供 AI 客户端通过 stdio 调用工具 |

Release 打包使用 `node scripts/build-gpui-release.mjs`（或 `node scripts/release.mjs` 一键打包）。

## 当前支持的核心能力

- 请求编辑与调试：HTTP / GraphQL 及 8 个请求子标签、响应 11 个标签。
- WS / TCP / MQTT / SOAP / gRPC / MCP 客户端面板。
- 用例、场景、套件、数据模型、结构化接口文档与历史记录。
- 环境管理、多格式导入导出、本地 HTML 文档站导出、Git 同步。
- 设置中心 11 个面板、保险库与 AI 辅助生成。

## 与原 Web 工作台的差异（暂未在 GPUI 提供）

| 能力 | GPUI 现状与替代方式 |
| --- | --- |
| 公开网页版文档站 `/?doc=<token>` | 已下线（已发出的链接失效）；改用本地 HTML 文档站导出，后端 `/api/v1/doc-sites` JSON 接口仍保留 |
| 云端行级同步 / CRDT 自动同步 / Git→Server 转换 | 暂不提供 GUI；可使用 Git-native 同步（桌面 Git 面板或 `bin/git-sync.mjs`） |
| 组织创建 / 邀请码 / 成员管理 GUI | 暂不提供完整 Org GUI；使用后端 API 或 `/admin/` 管理控制台 |
| 场景定时调度（`scheduleInterval`） | 暂不提供桌面定时器；可用 CI / cron 调 `reqora run-scenario` 代替 |
| MCP Expose 配置面板 | 暂无专门面板；运行 `reqora mcp --config` 生成配置，写权限用 `reqora mcp --allow-write` |
| 自动下载安装更新器 | 不提供；只做 Ed25519 签名清单版本检查，升级去 Releases 手动下载 |

## 快捷键

桌面端支持发送（`Cmd/Ctrl+Enter`）、保存（`Cmd/Ctrl+S`）、全局搜索（`Cmd/Ctrl+K`）和控制台等快捷键，以 GPUI 当前界面为准。
