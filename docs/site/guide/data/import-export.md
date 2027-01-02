---
title: 导入导出
---

# 导入导出

## 是什么

导入导出用于迁移集合、环境、测试资产、文档和 SDK。导入先生成只读预览，点击确认后才写入工作区。

## 在哪里

打开「导入 / 导出」模态框；左侧切换「导入」或「导出」。

## 支持导入

| 格式 | 说明 |
| --- | --- |
| Postman Collection v2.x | 兼容 v2.1 / v2.0，可带入集合变量 |
| Postman 环境文件 | 单独导入 `*.postman_environment.json` |
| OpenAPI 3.x | JSON 与常见 YAML 子集；Swagger 2 仅尽力解析；支持 securitySchemes 映射到 Basic/Bearer/Digest/API Key/OAuth2/mTLS 与全局/operation security 覆盖（operation 优先于全局，空数组 `security: []` 表示无鉴权），导出从请求/集合/文件夹继承后的鉴权生成 `securitySchemes` 与 `operation.security` |
| HAR 1.2 | 从归档还原请求 |
| Insomnia v4 / v5 | JSON 或 YAML |
| cURL | 粘贴单条或多条命令 |
| HTTP 文件 | `.http` / `.rest` |
| HTTPie | 命令文本 |
| Hurl | 请求、捕获与断言文本 |
| Bruno `.bru` | 集合文本 |
| Reqora 测试资产 | 用例、场景、套件与环境 |

导入时选择新集合或已有集合，并可控制保留源文件夹、放根目录或添加前缀。警告列表说明无法一一映射的能力。

## 支持导出

| 族 | 产物 |
| --- | --- |
| Postman | v2.1、v2.0、环境文件 |
| OpenAPI | 3.0.3 / 3.1.0，JSON 或 YAML |
| Swagger | 2.0，JSON 或 YAML |
| Insomnia | v4 / v5 |
| HAR | 1.2 |
| cURL | Shell 命令集 |
| 文档 | Markdown、HTML 文档站、加密 HTML 文档站 |
| SDK | TypeScript、Python |
| 测试资产 | `test-assets-v1` |
| Bruno / OpenCollection | 集合清单，仅 HTTP 能力可迁移 |

CLI 一键导出：

```bash
reqora export --all --out ./reqora-export --password '分享口令'
```

产物包含 `exports/`、`assets/`、`evidence/` 和 `MANIFEST.json`；默认按稳定顺序输出并写入 SHA-256。

## OpenAPI 可视化设计器

侧栏左侧导航点击「OpenAPI」（大括号图标）进入规范设计器：

- 左侧文档树展示 `info`、`servers`、`security`、paths 下的 operation 以及 `components.schemas`。
- 点击接口节点可编辑 Path、HTTP 方法、summary、operationId、Tag、描述与高级 Operation JSON（`parameters`、`requestBody`、`responses`、`security`），保存直接更新工作区请求与接口文档；支持新增和删除接口。
- 点击 Schema 节点可新增、编辑、重命名或删除组件模型，修改直接写入现有「数据模型」，不另起第二套数据源；重命名会同步更新模型内的 `model://` 引用。
- Info 节点可修改 `info.title/version/description` 与 `servers`；规范级元数据随工作区保存在项目数据库。
- 右下方实时显示 lint 诊断（必填字段、重复 operationId、缺失 summary、路径参数 required、悬空 `$ref`、未知 securityScheme 等）；顶部切换 3.0.3 / 3.1.0 后点击「导出」生成经统一脱敏的 OpenAPI JSON，可通过导入重新回写工作区。

## 脱敏

所有导出经过统一脱敏出口。环境值通常置为占位符；鉴权只保留方案，不导出真实 token。加密文档站使用口令派生密钥，请把口令通过安全渠道单独发送。

## 边界

- Postman 脚本以注释降级，导入后需人工核对。
- 非 HTTP 协议在 Bruno / OpenCollection 中无法表达。
- 加密文档站因含随机 salt / IV，不属于确定性导出。
