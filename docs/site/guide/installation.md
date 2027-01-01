---
title: 安装与快速开始
---

# 安装与快速开始

## 安装桌面版

Reqora 桌面版为 GPUI 原生应用：macOS `.dmg` / `.zip`、Windows `.exe`（NSIS 安装包）/ 便携 `.zip`、Linux `.zip`。请到 [GitHub Releases](https://github.com/xbeeant/reqora/releases) 下载对应平台的产物，并核对随发布提供的 `SHA256SUMS.txt`。

macOS 产物若未签名公证，首次打开需要在「系统设置 → 隐私与安全性」中允许。Windows 可能出现 SmartScreen 提示；先校验哈希，再运行安装包。

## 从源码运行

```bash
bun install
cd src-tauri && cargo run -p reqora-gpui
```

| 依赖 | 用途 |
| --- | --- |
| Bun 1.3+ | 脚本与依赖锁文件 |
| Node.js 22+ | CLI、测试与 MCP |
| Rust 1.91+ | 桌面端与请求引擎 |

桌面端只提供 GPUI 原生窗口（`cargo build -p reqora-gpui` 构建，直接运行二进制）；原 React Web/Vite 入口与 Tauri WebView 壳已下线。打包安装包使用 `node scripts/build-gpui-release.mjs`。

## 第一次请求

1. 打开或新建项目。
2. 在侧栏新建集合，再新建请求。
3. 填写方法与地址，例如 `{{baseUrl}}/health`。
4. 在顶栏选择环境，点击发送。
5. 检查响应、计时和断言，然后保存请求。

## 快速回归

```bash
reqora list
reqora run-scenario "下单链路" --env 测试 --json report.json
```

命令行优先读取 `--workspace`，其次读取 `REQORA_WORKSPACE`，最后尝试桌面端当前项目。
