---
title: HTTP 与 GraphQL
---

# HTTP 与 GraphQL

## 是什么

HTTP/HTTPS 是主力调试协议，提供方法、URL、Query、Header、Cookie、请求体、鉴权、重定向、代理、TLS、分段计时和响应处理。GraphQL 通过 HTTP 通道发送查询，可使用内省辅助了解 schema。

## 在哪里

1. 侧栏选中请求。
2. 详情区进入「编辑」或「调试」。
3. URL 前选择方法；协议栏保持 `HTTP`。除 7 个标准方法外，下拉还提供 PROPFIND / MKCOL / REPORT / TRACE 等扩展方法，点「自定义方法…」可输入任意合法 RFC 9110 token（1–32 位，仅字母、数字与 token 符号，空格和控制字符会被拒绝）。

## 怎么用

1. 填写 `{{baseUrl}}/users?page=1` 这类模板化地址；粘贴带 Query 的完整 URL 时，Reqora 会拆分 Query。
2. 维护参数表；参数可用批量编辑模式。
3. 选择 JSON、表单、文件或原始请求体。
4. 在「鉴权」页选择继承集合或请求级方案。
5. 点击发送，检查状态、响应头、响应体、Cookie、耗时与断言。

### 示例

```text
GET {{baseUrl}}/orders?limit=10
Authorization: Bearer {{accessToken}}
X-Trace-Id: {{$guid}}
```

## 设置与参数

设置中心「请求」页可调整全局超时、脚本超时、HTTP 版本（自动 / HTTP/1.1 / HTTP/2 / HTTP/3）、重定向、TLS 校验、Cookie 与代理。响应大小、请求大小、内联预览和落盘缓存在「引擎与存储上限」中配置。

## 边界

- GraphQL 没有独立协议通道，复用 HTTP 发送链。
- 下载响应会跳过历史；大响应按工作区上限落盘。
- MQTT 支持 TCP/TLS 与 `mqtt` WebSocket 子协议；鉴权边界见仓库 README。

## 代码生成

响应区「代码」标签内置 22 个免费代码生成目标：cURL、cURL (Unix)、cURL (Windows)、JavaScript fetch、TypeScript fetch、axios、jQuery、XMLHttpRequest、Node.js https、Python requests、Python httpx、Go net/http、Go Resty、PHP cURL、PHP Guzzle、Ruby Net::HTTP、C# HttpClient、Java OkHttp、Java HttpClient、Kotlin OkHttp、Swift URLSession、Rust reqwest，并支持自定义模板。

安全约定：OAuth 2.0 / SigV4 / mTLS / Digest / NTLM 等敏感鉴权不会在生成代码中写入真实密钥，只输出占位提示；标记为「私密（secret）」的变量在 GPUI 代码生成中保留 `{{变量名}}` 占位而不展开真实值。
