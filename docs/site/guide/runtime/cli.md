---
title: CLI
---

# CLI

## 是什么

CLI 把接口清单、测试执行和全量导出搬进终端和 CI。它与桌面端读取同一工作区数据模型，并复用请求执行链。

## 运行方式

已安装包时使用 `reqora`；源码仓库可直接运行：

```bash
node bin/reqora.mjs --help
bun run cli -- list
```

## 核心命令

```bash
reqora list
reqora run-scenario <名称|ID>
reqora run-case <名称|ID>
reqora run-suite <名称|ID>
reqora export --all
reqora mcp --config
```

## 公共选项

| 选项 | 含义 |
| --- | --- |
| `-w, --workspace <路径>` | 项目数据目录、项目 id 或项目名 |
| `--env <名称>` | 默认环境；省略时使用当前激活环境 |
| `--junit <路径>` | 输出 JUnit XML |
| `--json <路径>` | 输出 JSON 报告 |
| `--data <csv>` | 场景数据驱动，第一行为变量表头 |
| `--script-timeout <ms>` | 覆盖脚本超时；未配置时默认 2000 |

工作区优先级是 `--workspace` → `REQORA_WORKSPACE` → 桌面端当前项目。

## 导出

```bash
reqora export --all --out ./reqora-export --junit junit.xml
```

常用附加参数：

| 参数 | 含义 |
| --- | --- |
| `--out <dir>` | 导出目录，默认 `./reqora-export` |
| `--no-evidence` | 不复制运行证据 |
| `--no-timestamp` | 显式声明不写生成时间戳 |
| `--password <口令>` | 额外导出加密文档站 |

导出包含全部格式、测试资产、环境变量名清单、运行证据和 `MANIFEST.json`。

## CI 示例

```yaml
- name: API regression
  run: |
    reqora run-suite "回归套件" \
      --workspace "$REQORA_WORKSPACE" \
      --env test \
      --junit junit.xml \
      --json report.json
- uses: actions/upload-artifact@v7
  if: always()
  with:
    name: api-report
    path: |
      junit.xml
      report.json
```

## 边界

CLI 不是交互式调试器；需要 GUI 专属协议面板、数据库步骤或本地桌面服务时，请在桌面端执行。未知选项不会使命令崩溃，但会被忽略，建议用 `--help` 校验参数。
