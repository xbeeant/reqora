Reqora **GPUI 原生桌面版**预构建安装包（无 WebView，不再发布 Tauri / Web 安装包）。请按平台选择：

- macOS：`Reqora-GPUI-*.dmg` 或 `.zip`（universal，Apple Silicon 与 Intel 均可）
- Windows：`Reqora-GPUI-*-setup.exe`（NSIS 安装包）或便携 `.zip`
- Linux：`reqora-gpui-*.zip`

`SHA256SUMS.txt` 提供全部产物的校验和，下载后建议先核对。本页下方附有当前版本的 CHANGELOG 条目与自动生成的提交说明；完整变更见 [CHANGELOG.md](../CHANGELOG.md)，使用说明见 [README.md](../README.md)。

> **签名状态**：若维护者未配置 Apple 签名与公证 secrets，本页的 macOS DMG 是**未签名、未公证**的。首次打开可能需要在「系统设置 → 隐私与安全性」中允许，或执行 `xattr -d com.apple.quarantine /path/to/Reqora.app`。Windows 安装包未做代码签名，可能出现 SmartScreen 提示。请在确认校验和后再运行。
>
> GPUI 版不提供自动更新安装器；配置了 `REQORA_UPDATE_MANIFEST_URL` 的构建只会校验 Ed25519 签名清单并提示新版本，升级需从 Releases 页面手动下载。

当前与已下线 Web 工作台的能力差异：不提供公开网页版 `/?doc=<token>` 文档站（请导出本地 HTML 文档站）、云端行级同步、组织/邀请管理 GUI、场景定时调度和 MCP Expose 配置面板（可手动运行 `reqora mcp`）。详细边界见 README 与 CHANGELOG。

已知限制（详见 README 与 CHANGELOG）：鉴权不支持 Digest / NTLM / Hawk / OAuth 1.0；mTLS 的 PKCS#12 需先转 PEM；不支持 Socket.IO / Kafka 与独立流量代理 / 抓包；静态加密不防同一 OS 用户下的其他进程，Windows 暂无原生钥匙串集成，多用户机器请勿存放生产凭据。

遇到缺陷请按仓库的 issue 模板提交；**安全问题请走 SECURITY.md 的私有上报通道**，不要开公开 issue。
