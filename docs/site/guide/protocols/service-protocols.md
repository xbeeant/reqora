---
title: gRPC、TCP、MQTT 与 SOAP
---

# gRPC、TCP、MQTT 与 SOAP

Reqora 的统一请求模型覆盖多个非 HTTP 协议。入口分散在顶栏工具、接口协议栏和对应专属面板；跨协议的公共能力包括环境变量、响应记录和本地安全边界。

## gRPC

| 项目 | 说明 |
| --- | --- |
| 是什么 | 通过 `.proto` 或服务器反射选择方法并调用 |
| 在哪里 | 顶栏 gRPC 工具打开独立模态框 |
| 怎么用 | 加载 proto 文件、选择方法、填地址和消息、可选配置 TLS 校验与 CA 证书，然后调用 |
| 结果 | 查看响应、流式消息、错误状态与耗时 |

gRPC 支持普通调用与流式响应；未加载 schema 时无法选择方法。

## TCP

1. 接口协议栏选择 `TCP`。
2. 填主机与端口，选择编码和换行策略。
3. 输入 payload，可选设置读取超时。
4. 发送并在结果区查看响应。

TCP 用于原始字节收发，没有独立 HTTP 语义。

## MQTT

1. 选择 `MQTT` 协议或进入 MQTT 面板。
2. 填 `mqtt://`、`mqtts://`、`ws://` 或 `wss://` Broker 地址；WebSocket 可用主机 + path 形式，默认 path 是 `mqtt`。
3. 配置主题与 QoS。
4. 先订阅需要的主题，再发布消息。
5. 在会话时间线中确认发布与接收。

WebSocket 传输强制使用 `mqtt` 子协议；TCP/TLS 行为保持不变。服务端拒绝该子协议时会返回明确错误。

## SOAP

1. 选择 `SOAP` 协议。
2. 填服务地址。
3. 维护 SOAP Action、Header 与 XML Envelope。
4. 发送后检查 XML、状态码与 SOAP Fault。

## 通用注意事项

- 所有协议共用请求引擎；历史、证据和脱敏以工作区实际记录为准。
- 非 HTTP 格式在迁移到 Bruno 或 OpenCollection 等只支持 HTTP 的工具时无法带走。
- 场景中的数据库步骤只能在桌面端执行。
