---
title: 负载测试
---

# 负载测试

## 是什么

Reqora 提供有界负载测试，生成 `reqora.load.v1` 证据。它适合容量 smoke test 和接口性能对比，不是分布式生产压测平台。

## 在哪里

- GUI：请求详情进入「负载测试」标签。
- CLI：仓库入口 `node bin/loadtest.mjs`。

## GUI 用法

1. 选择目标请求或集合。
2. 设置总请求数、并发数、加压窗口和请求间等待。
3. 选择环境并执行。
4. 查看吞吐、百分位耗时、状态码分布与错误摘要。

## CLI 用法

```bash
node bin/loadtest.mjs --collection Smoke --env 测试 \
  --iterations 200 --concurrency 20 \
  --ramp-up-ms 10000 --think-ms 100 \
  --json load.json
```

| 参数 | 默认 | 上限 | 含义 |
| --- | ---: | ---: | --- |
| `--collection` | — | — | 对集合内全部接口生成负载计划 |
| `--request` | — | — | 单接口负载 |
| `--iterations` | 20 | 10000 | 总请求数 |
| `--concurrency` | 4 | 200 | 并发数 |
| `--ramp-up-ms` | 0 | 60000 | 线性加压窗口 |
| `--think-ms` | 0 | 60000 | 每个请求后的等待 |
| `--fail-on-status` | 400 | — | 状态码失败阈值 |
| `--json` | — | — | 输出证据文件 |
| `--emit-k6` | — | — | 输出脱敏 k6 脚本 |
| `--dry-run` | false | — | 只生成计划或脚本，不发送请求 |

## 边界

证据只包含聚合指标与脱敏错误摘要，不写响应体、请求体或明文凭据。GUI 与 CLI 复用同一发送链；无原生引擎时使用显式 Node 诊断模式。结果必须结合目标系统容量解释。
