# Reqora GPUI 重构规格与页面/操作对照

目标：以 Rust + GPUI 原生桌面 UI 替代 Tauri/WebView 壳，页面、操作、视觉逐项对齐 Web 版并继续打磨；`src-tauri/crates/reqora-core` 保持唯一请求引擎，`src/lib/wireSpec.ts` / `docs/reqora-contract.v1.json` wire 契约不变，脱敏/私密变量/保险库规则不变。

## 实际分层与文件映射

```
src-tauri/crates/reqora-gpui/           GPUI 原生壳 crate
  ├─ src/main.rs                         GPUI 窗口入口（Config::from_env 先校验后启动）
  ├─ src/lib.rs                          模块导出
  ├─ src/state.rs                        Intent / SideView / DetailTab / EditorTab / ResponseTab / OpenTab
  ├─ src/engine.rs                       本机桥接：reqora-core 发送链、reqora-lib 协议/历史/压测/Mock/导入解析/保险库
  ├─ src/workspace.rs                    单写者串行队列 + 单调 generation、Intent 归约、快照发布
  ├─ src/theme/mod.rs                    Web light/dark token 映射（Palette / method_color）
  └─ src/ui/                             纯 GPUI 视图 + InputState 注册表，只发 Intent
       ├─ mod.rs                          顶栏、活动栏、标签栏、详情标签、分栏、控制台、状态栏、快捷键/actions、输入同步
       ├─ widgets.rs                      基础控件、ScrollExt、toast、复制/下载、空态、滚动区
       ├─ sidebar.rs                      7 视图侧栏：集合树/接口/用例/场景/套件/模型/文档/历史
       ├─ editor.rs                       请求编辑器 7 配置页 + ProtocolBar + 协议内联配置
       ├─ response.rs                     响应查看器 11 子页 + Pretty/Tree/Raw + 查找/复制/下载
       ├─ detail.rs                       详情子页：文档/编辑/调试/历史/修订/压测/用例/Mock
       ├─ side_pages.rs                   场景/套件/模型/文档/用例运行/历史视图页
       ├─ protocols.rs                    WS/MQTT/SOAP/TCP/gRPC/MCP 面板与 protocol_dock
       ├─ settings.rs                     设置中心 11 个标签页
       └─ modals.rs                       全部弹窗、环境变量 CRUD/私密、导入导出、回收站、冲突合并、代码模板等
src-tauri/src/embedded.rs               无 WebView 的长连接内存桥（WS/MQTT 帧事件缓冲，供 GPUI 会话使用）
src-tauri/crates/reqora-core/           唯一请求引擎（本分支未改动）
```

- UI → `Intent` → workspace 串行队列 → `engine` / `reqora-core` / `reqora-lib` → `WorkspaceSnapshot` → UI 订阅刷新。
- 输入框由 `ui/mod.rs::collect_input_specs` 统一收集并动态注册为 `InputState`/`TextareaState`，绑定到 `SetUrl`/`SetDraftField`/`SetRowField`/`SetModalField`/`EnvOp`/`ModelOp`/`DocOp`/`UpdateSettings` 等 Intent；聚焦时不覆盖正在编辑的文本，但切换活动标签、草稿 ID、弹窗或侧栏视图时强制以 `set_value` 无事件回写全部输入框，并清理已注销的实体与订阅（防止旧草稿残留或回写覆盖新草稿）。
- 发送取消：`SenderHandle::send`/`Workspace::dispatch` 立即触发 `engine::cancel_current`，`tokio::select!` 中止在途 `reqora-core` HTTP 执行并返回 `cancelled`；`is_sending` 在重任务派发前发布，取消按钮即时可见。
- 外部进程边界：MCP stdio 仅允许 `node/npx/bun/bunx/deno/uv/uvx/python/python3/docker` 裸命令，拒绝路径、空白、内联执行参数（`-e`/`-c`/`-r` 等）与超限参数；MCP 工具参数必须是 ≤64KB 的 JSON 对象；HTTP 端点仅限 http(s)，不执行 shell。
- 每标签页独立草稿缓存 `tab_drafts`、`dirty` 标记、冻结只读标签（可取消冻结）、关闭未保存确认均位于 `state.rs` + `workspace.rs`。
- 旧 `ui/panels.rs` 已删除；无独立 `topbar.rs`/`rail.rs`/`tabs.rs`/`testing.rs`/`views.rs`/`shell.rs` 文件，对应视图在 `ui/mod.rs`、`ui/editor.rs`、`ui/response.rs`、`ui/protocols.rs`、`ui/detail.rs`、`ui/side_pages.rs`、`ui/modals.rs`、`ui/settings.rs`。

## 测试与验证基线（本次提交前实测）

- `cargo test -p reqora-gpui`：54 passed，0 failed（`engine.rs` 10、`redact.rs` 3、`theme/mod.rs` 1、`ui/mod.rs` 2、`workspace.rs` 38）。
- `cargo clippy -p reqora-gpui --all-targets -- -D warnings`：0 error / 0 crate warning（仅上游 Cargo manifest 的 `redundant_homepage` 提示）。
- `npm run contract:check`：`src/lib/wireContract.gen.ts`、`docs/reqora-contract.v1.json` 均 ok；`node --test test/dualImplementation.test.mjs`：2 passed（模板解析 + wireSpec golden vectors）。
- 注：GPUI 视图层暂无自动化渲染测试，以上测试覆盖 workspace 归约、真实 loopback 发送/取消、MCP 与导入边界、输入注册表与主题映射；UI 通过编译与工作区行为测试共同验证。

## P0 验收项逐项状态

| # | 验收项 | 状态 | 实现位置与说明 |
| --- | --- | --- | --- |
| 1 | 请求编辑器可编辑 + 7 配置页 + SettingsPanel + URL 变量补全 + 批量查询 + 协议切换/ProtocolBar + 发送并下载 + cURL 导入当前编辑器 | 已实现 | `ui/editor.rs`、`ui/mod.rs`（input registry）、`ui/modals.rs`（`bulk-query`/`curl-current`）、`engine::parse_curl`、`Intent::SendCurrentDownload`。Params/Headers/Body（form-urlencoded/form-data 行 `body-key-*`/`body-val-*`、binary、GraphQL）/Auth/Scripts/Assertions（`assertion-*`）/Settings（超时/重定向/TLS/Cookie/代理/HTTP 版本）全为真实表单；请求名 `draft.name` 可编辑；行编辑与断言新增由 workspace 与输入注册表测试验证。 |
| 2 | 响应查看器 11 子页 | 已实现 | `ui/response.rs`：Body（Pretty/Raw/Tree JSON 语法高亮）、SSE、Timing、Raw、Headers、Cookies、Tests、Logs、Assertions、Validate、cURL；查找高亮/计数、复制、下载、状态码/耗时/大小/截断徽标。 |
| 3 | 详情子页（History/Revisions/Cases/Benchmark/Mock） | 已实现 | `ui/detail.rs` + `workspace.rs`：History 走本机加密历史库列表/详情/删除/重放/统计/截断；Revisions 保存/比较/恢复/删除；Cases 断言+提取+环境+运行/批量运行；Benchmark 真实并发执行与统计结果；Mock 规则增删改、启动/停止/状态/请求日志（规则解析进 `reqora_core::service::mock`）。 |
| 4 | 侧栏/侧页（Scenario/Suite/Case run/Models/History/Docs）+ 集合 CRUD/鉴权/拖放/右键 | 已实现 | `ui/sidebar.rs`、`ui/side_pages.rs`、`ui/modals.rs`、`workspace.rs`：集合创建/重命名/删除入回收站/展开折叠/拖拽重排/接口跨集合移动/多选批量编辑/集合鉴权预填；场景步骤与提取、套件批量运行报告、模型编辑/导出/示例生成、文档编辑/预览/站点生成、历史视图、用例运行。 |
| 5 | 协议面板与切换（WS/MQTT/SOAP/gRPC/TCP/MCP） | 已实现 | `ui/protocols.rs`（protocol_dock 可渲染）、`ui/editor.rs::protocol_inline`、`src-tauri/src/embedded.rs` + `engine.rs`：WS/MQTT 真实 `reqora-lib` 会话经 in-process 桥接推送帧事件；MQTT op 归一化；cookie-list/cookie-clear 真实调用；无 degraded 占位文案。 |
| 6 | 设置中心 11 标签 + 环境 CRUD/私密/导入导出 + ProjectSwitcher + AiGeneratePanel | 已实现 | `ui/settings.rs` 11 标签全部有真实字段/操作（request/limits/ai/scripts/database/projects/runtime/collab/org/admin/danger；历史库说明为只读事实展示，不伪装成可编辑项）；`ui/modals.rs` 环境创建/重命名/删除/变量增改删/私密切换/导入导出、项目创建/切换/重命名、AI 生成面板。无后端项（协作/组织）明确显示边界说明，不提供伪操作。 |
| 7 | 每标签页草稿、脏标、冻结、关闭确认 | 已实现 | `state.rs`（OpenTab、tab_drafts）、`workspace.rs`（`activate_tab`/`commit_draft`/冻结与 `UnlockTab`）、`ui/mod.rs`（标签脏标/冻结徽标/关闭确认 modal）。 |
| 8 | 占位弹窗真实化或接入真实服务 | 已实现（含边界说明） | `ui/modals.rs` + `workspace.rs`：Confirm/About/Trash（真实还原/永久删除/清空）/CodeTemplate（8 类真实写入模板，health 使用 `{{baseUrl}}` 变量不硬编码主机）/BulkEdit（使用真实选中 ID，空选提示）/ConflictMerge（真实本地/远端抉择）/DocPages/DocSite（真实生成只读 HTML 到 exports 并可复制）/ErrorLog（读取脱敏日志尾部）。Org/SyncMode/CloudPull/UpdateChecker 无对应后端服务，对话框只展示真实本机 runtime/项目数据并明确边界原因，不执行伪动作。 |

## 合规与红线

- `reqora-core` 未改动，发送链唯一；wire 契约检查 ok。
- 私密变量掩码展示、导出不含私密值，环境导入/导出与保险库规则沿用 `reqora-lib`。
- 表单占位符不含硬编码内网域名、密钥、固定主机端口或 API key；Mock 端口由用户输入且校验 1-65535。
- 外部命令仅 MCP stdio 白名单裸命令（node/npx/bun/bunx/deno/uv/uvx/python/python3/docker），禁止路径、空白与内联执行参数，参数需要 JSON 校验与长度上限，不执行 shell。
- 变更仅在本独立 worktree 分支 `xbeeant/reqora-gpui` 提交；未触碰主工作树、未推送、未开 PR。

## P1（下一阶段，尚未完成）

- 全局快捷键与菜单栏已完成：⌘Enter/⌘S/⌘K/⌘`/⌘W/⌘T/⌘,、Esc 关闭弹窗或取消发送；原生菜单栏（Reqora/文件/请求/视图）与 action 对应；focus context 覆盖活动标签、草稿 ID、弹窗、侧栏、设置/详情/编辑器子页；CancelSend 通过任务本地取消令牌中止在途发送。剩余核验：快捷键冲突与长按行为。
- 视觉精修：统一矢量图标体系替换 Unicode 字形、阴影/层级/过渡、自定义滚动条、focus-visible、tooltip、暗色对比度审计。
- 控制台过滤（全部/警告/错误）、自动滚动切换与清空已完成。剩余：分栏拖拽 clamp/比例记忆、标签双击重命名/拖拽重排、加载遮罩与重试、保存失败/冲突 toast、状态栏同步/类型、详情表单 i18n（zh/en）、gRPC 反射列表/流式/metadata、MCP 工具/资源/Prompt 浏览、TCP 会话面板、Mock 管理增强、自动同步/外部变更监听（本地服务存在时接入，否则文档化边界）。
