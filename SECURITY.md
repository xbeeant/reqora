# 安全政策

## 报告漏洞

请勿通过公开 issue 提交漏洞细节。使用 GitHub Security Advisory 的「Report a vulnerability」私聊维护者，或邮件联系 `xbeeant`（见 `package.json` 的 author / repository）。请附带复现步骤、影响版本与建议的缓解措施。

## 依赖漏洞门禁

`node scripts/supply-chain.mjs --ci` 是发布前的供应链门禁：

- npm audit（官方 registry）与 OSV 的结果按来源可靠性计入判定；工具不可用 / 网络失败**不**记为「0 漏洞」。
- 可靠来源发现 high/critical、关键工具均无可靠结果、SBOM 结构自检失败，都会使 CI 非零退出。
- bun audit（npmmirror 404 或 CI 未安装）与 cargo-audit（未安装）如实标为不可用 / 跳过，其覆盖范围由 npm audit + OSV 兜底。

## 风险接受例外

原则上漏洞必须修复。仅在**确实没有可用修复版本**，且当前用法下漏洞不可达时，才允许登记例外：

1. 在仓库根目录的 `supply-chain-exceptions.json` 增加一条记录。
2. 例外按 **advisory 编号 + 生态 + 严重性** 精确匹配，**不**按组件名批量放行；必须填写 `reason`（为何不可达、为何无法升级）与 `reviewAfter`（复审日期）。
3. 命中例外的发现**不会被隐藏**：`sbom/dependency-audit.md` 的 4.1 节逐条列出原始发现，4.2 节列出例外本身及命中数。
4. `reviewAfter` 过期后例外自动失效，`--ci` 以退出码 4 要求复审；配置文件损坏 / 缺字段以退出码 5 失败。修好上游后应删除例外，而不是续期。
5. 例外**不关闭门禁**：其它未登记的 high/critical 仍以退出码 1 失败。

### 当前登记的例外

| Advisory | 生态 | 状态 | 复审日期 |
| --- | --- | --- | --- |
| [GHSA-fc5q-39xc-vjpf](https://github.com/advisories/GHSA-fc5q-39xc-vjpf) / CVE-2026-112366 | npm | 已接受 | 2027-02-18 |

这是 `picomatch <= 4.0.7` 的 ReDoS，仅在攻击者能控制含重复 extglob（如 `+(*)`）的 glob 模式时触发。本项目只在**构建期**经 vite / tailwindcss / chokidar 间接引入，不进入运行时产物，也不把用户可控字符串传给 glob 匹配。上游明确标注 `Patched versions: None`，最新 `4.0.7` 仍在受影响范围；实测降级 vite 至 `6.2.7` / `6.4.4`、升级至 `7.x` 或升级 tailwindcss 至 `4.3.5` 都不能消除该 advisory，反而引入 vite 自身的 high 级漏洞（`<= 6.4.3`）。EPSS 0.335%（27 分位）。

缓解措施：保持构建期工具链与运行时产物隔离，不向 picomatch 传递用户可控 glob；订阅该 GHSA 与 [micromatch/picomatch#194](https://github.com/micromatch/picomatch/issues/194)，一旦发布修复版本立即升级并删除例外。

## 相关文档

- 供应链扫描的支持边界与复跑方式：`docs/SUPPLY_CHAIN.md`
- 逐工具留痕与全部发现：`sbom/dependency-audit.md`
