---
title: 鉴权
---

# 鉴权

## 是什么

鉴权定义请求发送前注入凭据的方式。集合可设置默认方案，请求可选择继承或覆盖；敏感值可保存在环境变量或本地保险库。

## 在哪里

- 请求详情区打开「鉴权」标签。
- 侧栏选中集合后打开集合鉴权。
- 需要安全保存凭据时，使用设置中的保险库能力。

## 支持的类型

| 类型 | 参数 | 说明 |
| --- | --- | --- |
| 继承集合 | — | 使用所属集合的默认方案 |
| Bearer | token、tokenPrefix | 默认前缀 `Bearer`，可调整 |
| Basic | username、password | 发送前按 Basic 规则编码 |
| Digest | username、password | 首次收到 401 后按 `WWW-Authenticate` 挑战重试；支持 MD5 / SHA-256 / SHA-512-256 与 `qop=auth` |
| API Key | key、value、location | 可放入 Header 或 Query |
| OAuth 2.0 | 客户端、令牌地址、作用域等 | 获取并注入访问令牌 |
| AWS SigV4 | 访问键、密钥、区域、服务 | 发送前计算签名 |
| mTLS | 客户端证书与私钥，或 .p12/.pfx | 支持 PEM 证书/私钥/CA，也支持直接导入 PKCS#12（p12Base64 + passphrase） |

## 推荐用法

```text
token: {{accessToken}}
username: {{username}}
password: {{password}}
```

把真实值放入环境变量；标记为「私密」的值不会离开本机。导出、文档站和 MCP 默认脱敏，不要把生产凭据写进集合说明。

响应区的「Cookies」标签展示本次 `Set-Cookie` 与共享 Cookie 罐，可手动新增、覆盖、删除或清空 Cookie。手动输入会按 Domain + Path + Name 去重；Secure 随请求协议匹配，Host-only Cookie 不会发送给子域。

## 边界

- 当前不支持 Hawk 和 OAuth 1.0；NTLM/NTLMv2 会在首个 401 响应后自动发送 Type 3 认证。
- Digest 不支持 `auth-int`、`userhash=true` 或未知算法；服务端需要提供标准 Digest 挑战。
- PKCS#12（.p12 / .pfx）可直接导入，发送时自动解密为 PKCS#8 私钥与 PEM 证书用于 mTLS；GPUI 中支持选文件、输入口令与一键校验。MAC 校验失败或口令错误会给出明确错误，不会泄露口令。
- Windows 暂无原生钥匙串集成；多用户机器不要保存生产凭据。

### OAuth 2.0 Device Flow 与回调增强

- **设备流（Device Code）**：选择 `deviceCode` 授权模式，填写 `tokenUrl`、设备授权端点（`deviceAuthorizationEndpoint`）和 `clientId`，点击「启动设备流授权」。应用展示 `user_code` 与验证链接（可一键打开浏览器），后台按服务端 `interval` 轮询 token，自动处理 `authorization_pending` 与 `slow_down` 退避，并支持取消、拒绝与过期提示。
- **浏览器回调增强**：授权码模式可点击「启动本地回调监听」（需 `redirectUri` 为本机回环地址如 `http://127.0.0.1:端口/callback`）自动接收浏览器回调并换 token；也可把完整回调 URL 或 `code=...&state=...` 粘进「授权码」输入框再点「用授权码换令牌」，应用会校验 `state` 防 CSRF，并支持从 `#access_token=...` 片段读取隐式令牌。
