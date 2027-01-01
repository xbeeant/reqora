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
| API Key | key、value、location | 可放入 Header 或 Query |
| OAuth 2.0 | 客户端、令牌地址、作用域等 | 获取并注入访问令牌 |
| AWS SigV4 | 访问键、密钥、区域、服务 | 发送前计算签名 |
| mTLS | 客户端证书与私钥 | 证书需使用 PEM |

## 推荐用法

```text
token: {{accessToken}}
username: {{username}}
password: {{password}}
```

把真实值放入环境变量；标记为「私密」的值不会离开本机。导出、文档站和 MCP 默认脱敏，不要把生产凭据写进集合说明。

## 边界

- 当前不支持 Digest、NTLM、Hawk 和 OAuth 1.0。
- PKCS#12 证书要先转换为 PEM。
- Windows 暂无原生钥匙串集成；多用户机器不要保存生产凭据。
