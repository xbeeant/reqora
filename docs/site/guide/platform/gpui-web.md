---
title: GPUI 与 Web 端差异
---

# GPUI 与 Web 端差异

Reqora 有多个宿主形态：Tauri 桌面端、Rust + GPUI 原生桌面端，以及开发/预览用的 Web/Vite 入口。它们共用本地工作区模型和 `reqora-core` 发送链。

## 启动方式

| 端 | 命令 | 说明 |
| --- | --- | --- |
| Tauri 桌面 | `bun run tauri:dev` | 完整 GUI、桌面 IPC、保险库、桌面专属服务 |
| Web/Vite | `bun run dev` | 浏览器界面预览；不能假设所有桌面 IPC 可用 |
| GPUI 桌面 | `cargo build -p reqora-gpui` 后运行二进制 | 无 WebView 的原生单窗口 |

GPUI Release 打包使用 `node scripts/build-gpui-release.mjs`。

## 功能对比

| 能力 | Tauri / Web GUI | GPUI |
| --- | --- | --- |
| 请求编辑与调试 | 支持 | 支持 |
| 请求 8 个子标签 / 响应 11 个标签 | 支持 | 支持 |
| 用例、场景、套件、模型、文档、历史 | 支持 | 支持 |
| WS / TCP / MQTT / SOAP / gRPC / MCP 面板 | 支持 | 支持 |
| 设置中心 11 个内面板 | 支持 | 支持 |
| 环境管理、导入导出、Git 同步 | 支持 | 支持 |
| 数据库步骤 | 桌面端可执行 | 当前边界以错误提示为准 |
| 自动更新安装器 | Windows 更新链路 | 暂无，仅版本检查 |

GPUI 与 Web 界面按对照台账对齐入口、交互和中英文文案；复杂表单和后台轮询等能力可能仍有差异，运行时会以提示或错误如实说明。

## 快捷键

两端共享发送、保存、搜索和控制台等全局快捷键。平台菜单差异以实际界面为准。

## 选择建议

- 需要桌面专属能力和最完整 GUI：使用 Tauri 版。
- 需要原生窗口和更低 WebView 依赖：构建 GPUI 版。
- 快速验证前端界面或参与 Web 开发：使用 `bun run dev`。
