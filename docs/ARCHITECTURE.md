# 架构与实现边界

本文记录 Reqora 的三端边界，以及**确实存在的**双实现位置与约束。目的不是宣称"绝对唯一真相源"，而是把镜像实现摆在明面上，用可执行的契约防止漂移。

## 发送链（单一路径）

- `src-tauri/crates/reqora-core` 是桌面端与 sidecar 共用的请求引擎：变量解析、鉴权、代理、TLS、重定向、Cookie Jar、分段计时、响应解码。
- `reqora-send` sidecar 通过 NDJSON 调用同一 crate，不存在第二套发送逻辑。
- `src/lib/wireSpec.ts` 是共享 TS / CLI / MCP 的 `RequestSpec` 构造出口；GPUI 桌面端使用 `src-tauri/crates/reqora-gpui/src/engine.rs::spec_from_draft` 作为唯一 Rust 构造器，语义镜像 `wireSpec.ts`，双端共同断言 `test/fixtures/dual/wire-spec-vectors.json`（TS：`test/dualImplementation.test.mjs`，Rust：`wire_spec_golden_vectors_match_typescript`）。
- `src/lib/wireContract.gen.ts` 由 Rust 模型生成，`contract:check` 校验漂移。

## 镜像实现（双份语义，需对称约束）

以下逻辑因运行环境不同（浏览器/Node 无 Rust 运行时）确实存在 TS 与 Rust 两份实现。**这不是"不存在第二份语义"**：

| 语义 | TS 实现（CLI / MCP / 前端预览） | Rust 实现（桌面端权威路径） | 对称约束 |
| --- | --- | --- | --- |
| 模板变量解析 | `src/lib/template.ts` | `reqora-core/src/service/template.rs` | 共享 golden vectors，见 `test/dualImplementation.test.mjs` 与 `template.rs` 的 `shared_golden_vectors_match_typescript` |
| 动态变量 | `src/lib/dynamic.ts` | `reqora-core/src/service/dynamic.rs`（复用 mock 生成器） | token 集合由 `dynamicPostman.ts` 目录约束；随机值天然独立，不做逐值比对 |
| 请求预处理 | `src/lib/resolveRequest.ts` | `reqora-core/src/service/http.rs` | 行为镜像，改动需双侧评审 |
| Wire Spec 构造 | `src/lib/wireSpec.ts::toWireSpec` | `reqora-gpui/src/engine.rs::spec_from_draft`（GPUI 桌面端） | 共享 golden vectors `test/fixtures/dual/wire-spec-vectors.json`，TS 与 Rust 测试同时断言 |
| SigV4 签名 | `src/lib/authProviders.ts` | `reqora-core/src/service/auth.rs` | 行为镜像，改动需双侧评审 |

**规则**：修改上表任一实现时，必须同步检查对侧；能写成 golden vector 的优先写入 `test/fixtures/dual/`，让两侧测试同时读取同一份期望。只在注释里写 "mirrored / keep in sync" 不算约束。

## 分层边界

- `src-tauri/crates/reqora-gpui/`：GPUI 原生桌面端（唯一桌面 GUI，`workspace.rs` 串行处理 `Intent`），直接链接 `reqora_lib` 与 `reqora-core`，不走 Tauri WebView IPC。
- `src-tauri/src/lib.rs`（`reqora_lib`）：纯 `rlib` 共享库，导出 `service/`、`storage/`、`embedded.rs`、`projects.rs`、`paths.rs`、`logging.rs` 供 GPUI 链接；Tauri 窗口壳（`main.rs`、`commands/`、`tauri.conf.json`）已删除，仅保留 `tauri` 依赖的 `ipc::Channel` / `InvokeResponseBody` 类型。
- `src-tauri/crates/reqora-core`：纯 Rust 引擎，不依赖 Tauri。
- 浏览器端 IPC 封装 `src/lib/api.ts` 仅被 `syncStateStore.ts`（经 `cloudSync.ts` 进入 `rowProtocol.ts` 共享行协议闭包）引用，不再是桌面 UI 入口。

## 脱敏与隐私

- 外发物必须走 `src/lib/redact.ts` + `src/lib/privateValues.ts`。
- 标记为「私密」的变量值绝不离开本机。
- 保险库：字段级 AES-256-GCM，主密钥优先 OS 钥匙串，回退文件权限 0600。
