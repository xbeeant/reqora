---
title: 用例与场景
---

# 用例与场景

## 用例

用例是接口的一次固定输入、断言和提取定义，用来把调试结果沉淀成可重复验证的对象。

1. 选中请求，进入「用例」标签。
2. 新建正向或负向用例。
3. 固定 URL、Header、请求体、环境变量或数据行。
4. 添加状态码、字段、Header、耗时等断言。
5. 设置变量提取，供后续步骤使用。
6. 运行用例并查看报告。

## 场景

场景把请求和用例编排成多步链路。

1. 侧栏进入场景，新建场景。
2. 添加请求步骤或已有用例。
3. 配置条件、循环、等待、失败策略、变量提取和数据行。
4. 运行整条链路，检查每步状态、耗时与提取结果。
5. 需要定时回归时，在 CI 或系统 cron 中调用 `reqora run-scenario`（GPUI 暂不提供内置场景定时器）。

### 示例

```text
1. 登录                  提取 accessToken
2. 创建订单             Header 使用 {{accessToken}}
3. 查询订单             断言 status == PAID
4. 若状态不是 PAID       等待 2s 后重试，最多 3 次
```

## 数据驱动

场景和 CLI 可读取 CSV 数据集。第一行是变量名表头，之后每一轮执行注入一行数据；失败轮次会保留在报告和证据中。

## 边界

- 数据库步骤只能在桌面端执行。
- 前置脚本报错会阻断发送；`test()` 结果计入断言和 JUnit。
- 外部引擎与桌面引擎的能力差异会在运行证据中如实标注。

### 脚本内置白名单模块与 Postman `pm.*` 兼容

前置/后置脚本与 CLI `run` 共用同一份 `WORKER_HELPERS_SOURCE` 运行时，无需安装 npm 包即可使用以下内置模块：

| 模块 | 引入方式 | 说明 |
| --- | --- | --- |
| `lodash` 子集 | 直接使用 `_` / `lodash`，或 `const _ = require('lodash')` | `_.get` / `_.set` / `_.pick` / `_.omit` / `_.groupBy` / `_.sortBy` / `_.uniqBy` / `_.chunk` / `_.merge` / `_.cloneDeep` / `_.isEqual` 等纯函数，自动过滤 `__proto__` 污染键 |
| 哈希与 HMAC | `require('crypto')` 或全局 `crypto` / `CryptoJS` | 同步纯 JS MD5、SHA1、SHA256 与 HMAC；`crypto.createHash('sha256').update(s).digest('hex')`；另有异步 `await sha256(text)`、`await hmac(alg, key, text)` |
| `cheerio` / XML | `cheerio.load(html)` 或 `const $ = require('cheerio').load(html)` / `require('xml').parse(xml)` | 纯 JS HTML/XML 解析，支持标签、`.class`、`#id`、属性选择器、`>` 子选择器与 `.text()` / `.html()` / `.attr()` / `.each()` / `.find()` |
| Postman `pm.*` | 直接调用 `pm.*` | `pm.test`、`pm.expect(v).to.eql/equal/include/above/lengthOf...`、`pm.response.json()` / `pm.response.text()` / `pm.response.to.have.status(200)`、`pm.environment` / `pm.globals` / `pm.variables` |

安全边界：`require` 仅接受上述白名单模块；`fs`、`child_process`、`path` 或任意第三方 npm 包会被明确拒绝并抛出中文错误。
