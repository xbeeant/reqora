---
title: MCP 与 AI
---

# MCP 与 AI

## 是什么

Reqora 内置 Model Context Protocol 服务，让 AI 客户端读取项目概览、检索接口和文档、读写用例与场景、执行请求/测试并分析失败。另有独立的 AI 生成面板，可基于配置的服务生成请求或测试草稿。

## MCP 在哪里

- GUI：协议面板中的 MCP 客户端（连接外部 MCP server 并调用工具）。
- 对外暴露当前项目的 MCP 配置：运行 `reqora mcp --config` 生成客户端片段（原 Web 的 Expose 配置面板未迁入 GPUI）。
- 终端运行 `reqora mcp` 或 `node bin/mcp.mjs`。

## 启动服务

```bash
reqora mcp --workspace "$HOME/.reqora/projects/default" --env test
reqora mcp --config
```

| 选项 | 默认 | 含义 |
| --- | --- | --- |
| `-w, --workspace` | 桌面端当前项目 | 项目目录、id 或名称 |
| `--allow-write` | 关闭 | 开放新建、修改和删除数据 |
| `--env <名称>` | 当前环境 | 服务默认环境 |
| `--max-body-bytes <n>` | 16384 | 响应体截断字节数 |
| `--reveal-secrets` | 关闭 | 返回真实鉴权/变量值 |
| `--config` | — | 打印客户端配置片段 |

环境变量 `REQORA_WORKSPACE` 和 `REQORA_MCP_ALLOW_WRITE=1` 分别对应工作区与写开关。

## 客户端接入

Claude Desktop、Claude Code、Cursor 和 VS Code 都使用 stdio MCP 配置。生成片段后合并到客户端配置，再让 AI 先调用项目概览工具了解结构。npm 环境也可使用：

```json
{
  "mcpServers": {
    "reqora": {
      "command": "npx",
      "args": ["-y", "reqora", "mcp"]
    }
  }
}
```

## AI 生成面板

设置中心「AI」页配置 Base URL、API Key 和模型。生成结果进入草稿区，应由人工检查后再保存；不要把私密值粘贴到提示词中。

## 安全边界

默认只读。写入必须显式 `--allow-write`，并建议在桌面端关闭同一项目时使用，避免并发编辑。鉴权值、敏感响应头和环境变量默认打码；日志只写元信息，不落 URL、请求体或 token。
