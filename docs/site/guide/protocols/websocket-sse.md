---
title: WebSocket 与 SSE
---

# WebSocket 与 SSE

## WebSocket

### 是什么与在哪里

WebSocket 用于建立长连接并按时间线收发消息。接口协议栏选择 `WS` 后，详情区切换为 WebSocket 面板。

### 怎么用

1. 输入 `ws://` 或 `wss://` 地址，可使用变量模板。
2. 建立连接。
3. 在消息输入区发送文本或数据。
4. 按时间线检查连接事件、发送帧和接收帧。
5. 结束后断开连接。

### 边界

协议切换只修改当前请求草稿的协议；其他编辑内容保留。具体消息格式、历史和断言能力以面板提示为准。

## SSE

### 是什么与在哪里

Server-Sent Events 是 HTTP 上的单向事件流。发起 HTTP 请求后，响应查看器会识别 SSE 并切换到事件视图。

### 怎么用

1. 使用 HTTP 请求指向 SSE 端点。
2. 发送请求并保持连接。
3. 在 SSE 视图中检查 `event`、`data`、`id`、重连间隔和原始事件。
4. 中断请求结束读取。

### 边界

SSE 复用 HTTP 鉴权、代理、超时和大小限制。仓库提供 `examples/sse-server.mjs`，可用于本地验证。

### GraphQL Subscription

在 GraphQL 编辑器中编写以 `subscription` 开头的操作后，可使用底部「GraphQL Subscription」面板一键通过 WebSocket（`graphql-transport-ws` 子协议）或 SSE 发起订阅：

- `WS` 通道自动将 `http(s)://` 地址转换为 `ws(s)://`，完成 `connection_init` / `connection_ack` 后发送 `subscribe`，遇到 `ping` 自动回 `pong`。
- `SSE` 通道向 HTTP 端点发送 `{ query, variables }` 并以 `Accept: text/event-stream` 接收事件流。
- 面板实时展示连接状态、累计消息数、深度合并后的最新 JSON 与最近时间线；点击「停止订阅」或收到服务端 `complete` 即结束。
