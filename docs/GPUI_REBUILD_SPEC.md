# Reqora GPUI 重构规格与页面/操作对照

目标：以 Rust + GPUI 原生桌面 UI 替代 Tauri/WebView 壳，页面、操作、视觉逐项对齐 Web 版并继续打磨；`src-tauri/crates/reqora-core` 保持唯一请求引擎，`src/lib/wireSpec.ts` / `docs/reqora-contract.v1.json` wire 契约不变，脱敏/私密变量/保险库规则不变。

## 实际分层与文件映射

```
src-tauri/crates/reqora-gpui/           GPUI 原生壳 crate
  ├─ src/main.rs                         GPUI 窗口入口（Config::from_env 先校验后启动）
  ├─ src/lib.rs                          模块导出
  ├─ src/state.rs                        Intent / SideView / DetailTab / EditorTab / ResponseTab / OpenTab
  ├─ src/engine.rs                       本机桥接：reqora-core 发送链、reqora-lib 协议/历史/压测/Mock/导入解析/保险库、reqora_lib::service::git_sync 状态/运行/文件读写、git-sync-state.json 持久化、workspace_rev/delta/checked save/backup 单锁覆盖
  ├─ src/workspace.rs                    单写者串行队列 + 单调 generation、Intent/SyncOp 归约、外部变更判定/增量合并/external_epoch 重基、Git 同步/冲突裁决、快照发布
  ├─ src/git_native.rs                   Git 同步核心：白名单 reqora.*.yaml/MANIFEST 解析渲染、脱敏/凭据还原、三向合并、冲突计划与按域裁决
  ├─ src/i18n.rs + web_i18n.json + gpui_i18n.json  Web useT 全量 2277 键 zh/en 词典 + 1317 条 GPUI 补充英文 + 模板替换；data_text/raw_* 用户数据隔离
  ├─ src/variable_tools.rs               URL `{{变量}}` 触发检测、环境/路径/动态变量目录、过滤与补全状态机
  ├─ src/diff.rs                         历史两两 diff 与修订指纹/分类比较
  ├─ src/scenario_tools.rs / mock_tools.rs / redact.rs / theme/mod.rs  场景条件、Mock 解析、脱敏、主题 token
  └─ src/ui/                             纯 GPUI 视图 + InputState 注册表，只发 Intent
       ├─ mod.rs                          顶栏、活动栏、标签栏、详情标签、分栏、控制台、状态栏、快捷键/actions、输入同步
       ├─ widgets.rs                      基础控件、矢量图标与 BrandMark、elevation/动画/滚动条主题、focus-visible/tooltip、toast、复制/下载、空态
       ├─ sidebar.rs                      7 视图侧栏：集合树/接口/用例/场景/套件/模型/文档/历史
       ├─ editor.rs                       请求编辑器 7 配置页 + ProtocolBar + 协议内联配置 + URL 变量补全下拉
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

## 测试与验证基线（本轮实测）

- `cargo test -p reqora-gpui --offline --config 'source.crates-io.replace-with="aliyun"' --lib -- --test-threads=1`：**132 passed，0 failed**。分布：`workspace::p0_tests` 29、`workspace::visual_p1_tests` 18、`engine::tests` 13、`ui::visual_view_tests` 9、`diff::tests` 7、`git_native::tests` 9、`workspace::tests` 8、`i18n::tests` 5、`scenario_tools::tests` 5、`mock_tools::tests` 4、`workspace::phase3_tests` 4、`redact::tests` 3、`theme::tests` 3、`ui::protocols::tests` 3、`variable_tools::tests` 3、`workspace::protocol_p1_tests` 3、`workspace::scenario_p1_tests` 3、`ui::tests` 2、`ui::widgets::visual_widget_tests` 1（本轮新增：`secret:false` 敏感键导出/二次同步保留 2 项、git 子进程超时 1 项、`git_busy` 预发布与失败恢复 1 项、`SyncWorkerDone` 合并/切目录丢弃 1 项）。`cargo test -p reqora --lib service::git_sync`：3 passed（服务层文件白名单与原子读写）。
- `cargo clippy -p reqora-gpui --all-targets --offline --config 'source.crates-io.replace-with="aliyun"' -- -D warnings`：0 error、0 crate warning；仅上游 `Cargo.toml` 的 `package.homepage` 冗余提示（L3 记录，不改 manifest）。
- `npm run contract:check`：`src/lib/wireContract.gen.ts`、`docs/reqora-contract.v1.json` 均 ok；`node --test test/dualImplementation.test.mjs`：2 passed（模板解析 + wireSpec golden vectors）。
- **截图限制（如实记录）**：当前离线依赖源缺少 `gpui_bench_metrics`，`gpui-kit` 的 `test-support` / `TestAppContext` 无法启用，因此没有像素截图或窗口驱动测试。已保留并扩展 view-construction/helper 纯 `#[test]` 口径：视图树在 light/dark、7 个视图、DetailTab/EditorTab/ResponseTab 全集、11 个设置标签与全部 modal 下构造；新增交互状态机/纯逻辑测试覆盖 URL 补全触发与按键选择、历史/修订 diff、gRPC/TCP/MCP/Mock 状态折叠、场景/套件报告字段、i18n 词典与模板、外部变更判定/增量合并/冲突保留编辑器草稿、英文快照视图构造与冲突条构造。它不能替代真实窗口像素验收。

## P0 验收项逐项状态

| # | 验收项 | 状态 | 实现位置与说明 |
| --- | --- | --- | --- |
| 1 | 请求编辑器可编辑 + 7 配置页 + SettingsPanel + URL 变量补全 + 批量查询 + 协议切换/ProtocolBar + 发送并下载 + cURL 导入当前编辑器 | 已实现 | `ui/editor.rs`、`ui/mod.rs`（input registry）、`variable_tools.rs`（`{{` 补全下拉与键盘选择）、`ui/modals.rs`（`bulk-query`/`curl-current`）、`engine::parse_curl`、`Intent::SendCurrentDownload`。Params/Headers/Body（form-urlencoded/form-data 行 `body-key-*`/`body-val-*`、binary、GraphQL）/Auth/Scripts/Assertions（`assertion-*`）/Settings（超时/重定向/TLS/Cookie/代理/HTTP 版本）全为真实表单；请求名 `draft.name` 可编辑；行编辑与断言新增由 workspace 与输入注册表测试验证。 |
| 2 | 响应查看器 11 子页 | 已实现 | `ui/response.rs`：Body（Pretty/Raw/Tree JSON 语法高亮）、SSE、Timing、Raw、Headers、Cookies、Tests、Logs、Assertions、Validate、cURL；查找高亮/计数、复制、下载、状态码/耗时/大小/截断徽标。 |
| 3 | 详情子页（History/Revisions/Cases/Benchmark/Mock） | 已实现 | `ui/detail.rs` + `workspace.rs`：History 走本机加密历史库列表/详情/删除/重放/统计/截断；Revisions 保存/比较/恢复/删除；Cases 断言+提取+环境+运行/批量运行；Benchmark 真实并发执行与统计结果；Mock 规则增删改、启动/停止/状态/请求日志（规则解析进 `reqora_core::service::mock`）。 |
| 4 | 侧栏/侧页（Scenario/Suite/Case run/Models/History/Docs）+ 集合 CRUD/鉴权/拖放/右键 | 已实现 | `ui/sidebar.rs`、`ui/side_pages.rs`、`ui/modals.rs`、`workspace.rs`：集合创建/重命名/删除入回收站/展开折叠/拖拽重排/接口跨集合移动/多选批量编辑/集合鉴权预填；场景步骤与提取、套件批量运行报告、模型编辑/导出/示例生成、文档编辑/预览/站点生成、历史视图、用例运行。 |
| 5 | 协议面板与切换（WS/MQTT/SOAP/gRPC/TCP/MCP） | 已实现 | `ui/protocols.rs`（protocol_dock 可渲染）、`ui/editor.rs::protocol_inline`、`src-tauri/src/embedded.rs` + `engine.rs`：WS/MQTT 真实 `reqora-lib` 会话经 in-process 桥接推送帧事件；MQTT op 归一化；cookie-list/cookie-clear 真实调用；无 degraded 占位文案。 |
| 6 | 设置中心 11 标签 + 环境 CRUD/私密/导入导出 + ProjectSwitcher + AiGeneratePanel | 已实现 | `ui/settings.rs` 11 标签全部有真实字段/操作（request/limits/ai/scripts/database/projects/runtime/collab/org/admin/danger；历史库说明为只读事实展示，不伪装成可编辑项）；`ui/modals.rs` 环境创建/重命名/删除/变量增改删/私密切换/导入导出、项目创建/切换/重命名、AI 生成面板。无后端项（协作/组织）明确显示边界说明，不提供伪操作。 |
| 7 | 每标签页草稿、脏标、冻结、关闭确认 | 已实现 | `state.rs`（OpenTab、tab_drafts）、`workspace.rs`（`activate_tab`/`commit_draft`/冻结与 `UnlockTab`）、`ui/mod.rs`（标签脏标/冻结徽标/关闭确认 modal）。 |
| 8 | 占位弹窗真实化或接入真实服务 | 已实现（含诚实边界） | `ui/modals.rs` + `workspace.rs` + `git_native.rs` + `engine.rs`：Confirm/About/Trash/CodeTemplate/BulkEdit/ConflictMerge/DocPages/DocSite/ErrorLog 均为真实操作；**SyncModePanel 已接入真实 Git 通道**（`Intent::SyncOp` → `reqora_lib::service::git_sync::{status,run,read_files,write_files}`）：local/git 切换、目录选择、自动 pull、refresh/sync/init/pull/commit/push、冲突列表与逐项/批量裁决、convert-to-git，状态持久化于 `git-sync-state.json`；云端通道因依赖远端服务与签名配置只显示边界说明，不提供伪操作。Org/CloudPull 仍只展示真实本机数据与边界原因；UpdateChecker 仍接入 `engine::check_update`（Ed25519 验签）。 |

## 合规与红线

- `reqora-core` 未改动，发送链唯一；wire 契约检查 ok。
- 私密变量掩码展示、导出不含私密值，环境导入/导出与保险库规则沿用 `reqora-lib`；cURL 导出/复制、响应下载、导出写盘、日志与 toast/错误消息出口均过 `redact_free_text`。
- 表单占位符不含硬编码内网域名、密钥、固定主机端口或 API key；Mock 端口由用户输入且校验 1-65535。
- 外部命令仅 MCP stdio 白名单裸命令（node/npx/bun/bunx/deno/uv/uvx/python/python3/docker），禁止路径、空白与内联执行参数，参数需要 JSON 校验与长度上限，不执行 shell。
- 变更仅在本独立 worktree 分支 `xbeeant/reqora-gpui` 提交；未触碰主工作树、未推送、未开 PR。

## 视觉与 P1 状态（逐项闭环）

### 视觉 P0（已完成）

- 矢量图标体系：`ui/widgets.rs::icon` 使用 `gpui-kit` Lucide `IconName` 矢量图标；`BrandMark` 按 Web `BrandMark.tsx` SVG 路径复刻。
- 质感：两层 elevation/shadow、toast/协议坞/弹窗/遮罩/发送脉冲/160ms 入场动画、自定义滚动条主题、focus-visible 焦点环与 tooltip、空态卡与模态 backdrop 均已接入。
- 暗色对比：主题 token 与 Web CSS ramp 一致，修复 `theme::c()` RGB 打包缺陷，light/dark 表面、语义色、方法色通过 WCAG AA/提示文字 ≥3:1 测试。
- 全局快捷键/菜单/导航/标题栏/状态栏/焦点上下文已接入；⌘Enter/⌘S/⌘K/⌘`/⌘W/⌘T/⌘,、Esc、原生菜单和 action 可用。

### P1 逐项状态（1-8 全完成）

| # | P1 项 | 状态 | 实现与验证 |
| --- | --- | --- | --- |
| 1 | 协议细节 | 已实现 | gRPC 反射列表/方法/流式调用/metadata+timeline；TCP 独立会话面板与 hex/编码控制；MCP 工具/资源/Prompt 浏览；Mock 规则编辑/条件/匹配/响应/访问日志增强（提交 `6dfd4d7`）。 |
| 2 | 历史与修订粒度 | 已实现 | 历史两两 diff（JSON 路径/响应头/文本比较、二进制安全）与修订树形展示/对比/恢复，复用 `diff.rs` 与 Web HistoryDetail/RevisionList 语义（提交 `c747a2d`）。 |
| 3 | 场景/套件报告字段 | 已实现 | 步骤、提取、条件、重复、DB 步骤、CSV 数据集与运行报告字段对齐 Web ScenarioPanel/SuitePanel；套件首批失败/清空报告覆盖（提交 `c66152b`）。 |
| 4 | URL 变量补全下拉 | 已实现 | `variable_tools.rs` + `ui/editor.rs`/`ui/mod.rs`：`{{` 触发、环境/路径/动态目录过滤、上下/Enter/Tab/Esc 状态机、UTF-16 光标回填、敏感值不展示；3 个状态机测试 + 视图构造测试（提交 `21f0c3a`）。 |
| 5 | 全量 zh/en i18n + 语言切换 | 已实现 | `i18n.rs` 加载 Web useT 全量 2277 键（zh/en 对称）+ 1317 条 GPUI 补充英文，支持 `{}`/`{name}`/`{:spec}` 模板（保留 `{{变量}}`）；顶栏语言按钮、原生菜单、设置中心「界面语言」真实切换并持久化 `settings.language`；`localize_text` 覆盖现有 UI 文案，用户数据/响应/名称走 `data_text` 与 `raw_label`/`raw_mono`/`raw_wrap`/`raw_pill` 不经词典翻译；补英文全视图冒烟测试（提交 `e54089e`、`f2323f2`）。 |
| 6 | 外部变更监听/自动同步 | 已实现（本机边界） | 使用现有 `WorkspaceStore::workspace_rev` / `workspace_delta` / `save_checked` / `backup`：窗口聚焦 `observe_window_activation` + 2 秒轮询；`decide_external_change` 对齐 Web（none/advance-baseline/reload/conflict）；无本地未保存编辑时优先 `merge_external_delta` 增量合并，结构漂移/aux 变更回退整份重载并保留 tabs/draft；冲突条与冲突弹窗支持「刷新（保留外部改动）」/「备份并覆盖」，强制覆盖前先备份；自动保存使用 expectedRev CAS 防覆盖（提交 `2ba3234`、`f2323f2`）。 |
| 7 | 视图层测试补强 | 已实现（纯测试口径） | 总计 132 tests；新增 Git 同步核心/通道与安全修复、`secret:false` 导出/二次同步、git 超时/busy 恢复、i18n 5、URL 补全 3、diff 7、协议/场景/Mock/外部监听与英文视图等测试；保留 view-construction/helper 不依赖 GPU 的口径；离线缺少 `gpui_bench_metrics` 无法启用 `test-support` 截图，已在测试基线如实注明。 |
| 8 | QA 低项 L3 | 已记录 | 上游 `Cargo.toml` 的 `package.homepage` 冗余警告按用户要求不改；测试口径统一到 `cargo test` 132 passed + clippy + contract:check + dualImplementation 2 passed，并在本文件记录真实数量与限制。 |

### Architect P0/P1 与 QA 终验闭环（本轮）

| 项 | 状态 | 实现与验证 |
| --- | --- | --- |
| Architect P0：SyncModePanel Git 通道 | 已实现 | `engine.rs` 封装 `reqora_lib::service::git_sync::{status,run,read_files,write_files}`，经 `Intent::SyncOp` 进入 workspace 串行队列/受管 runtime（不创建一次性 runtime）；`ui/modals.rs::sync_mode_body` 提供 local/git 通道切换、目录选择（`rfd` 仅选目录）、auto-pull、refresh/sync/init/pull/commit/push、冲突逐项/批量裁决、convert-git，状态与基线/冲突持久化在 `git-sync-state.json`。同步先 CAS 保存快照再写白名单文件；未裁决冲突不写快照/文件并置 `lastSyncAt=0`；pull 不可用为非致命警告；无 CRDT 自动合并。 |
| Architect P0：状态栏动态同步 + 文案纠偏 | 已实现 | `ui/mod.rs::status_sync_label` 在 local 显示 `同步 本机模式`，在 git 模式显示分支/脏标/变更文件数/冲突/耗时/脱敏错误/目录 basename；`ui/modals.rs` 与设置中心不再声称「reqora-lib 无 Git 后端」，云端通道仍诚实说明依赖远端服务与签名配置。 |
| Architect P1：Unicode 箭头/图标 | 已实现 | `ui/detail.rs`、`ui/modals.rs`、`ui/protocols.rs`、`ui/side_pages.rs` 的 `→/↳/↑/↓` 改为 Lucide `ArrowRight`/`ArrowLeft`/`CornerDownRight`/`ArrowUp`/`ArrowDown` 图标或位置化文案；`ui/sidebar.rs` 的 `🔐/钥/✎` 改为 `KeyRound`/`Lock`/`Pencil`；日志/差异文案箭头改 ASCII `->`，保留键盘快捷键 `⌘` 字符仅作文本提示。 |
| Architect P1：i18n 完整性兜底 | 已实现 | `gpui_i18n.json` 扩至 1317 条 GPUI 补充英文（含同步面板、状态栏报错、HTTP 版本、协议/场景/数据渲染文案及本轮新增 UI 标签）；4 条 `detail.rs` Markdown 生成模板以完整原文键入词典；测试夹具内中文字符串按数据/断言原文豁免，不作为界面文案翻译。 |
| QA H1：加载失败忽略后误覆盖 | 已实现 | `WorkspaceSnapshot::loaded` 标记加载成功；`LoadWorkspace` 失败与 `DismissLoadError` 保持只读（保留错误/禁用持久化），`SaveSnapshot`/`ResolveConflict`/Git 同步等写入入口未 loaded 时拒绝并 toast；新增 `workspace::visual_p1_tests` 只读持久化回归测试。 |
| QA M1：用户数据被 i18n 翻译 | 已实现 | 新增 `i18n::data_text` 与 `widgets::raw_label/raw_mono/raw_wrap/raw_pill`；响应体/JSON 树/SSE/Raw/头/Cookie、请求与历史/修订/场景/套件/模型/文档/Markdown 预览、协议事件/工具/资源/日志、错误与动态名称均走 raw 路径，只有静态 UI copy 走 `label/mono/wrap`；`i18n::ui_copy_translates_but_user_data_text_never_does` 验证 `登录/成功/取消` 文案可译而用户数据不译。 |
| QA M2：HTTP 版本非契约值 | 已实现 | 设置中心 chips 改为契约值 `auto/http1/http2/http3`；`update_settings` 对 `set:httpVersion` 做白名单校验，非法值写入验证错误且不持久化；旧 `http1.1/http1.0` 仅做显示归一；新增 `http_version_setting_rejects_non_contract_values` 测试。 |
| QA L1：外部重载误判重型任务改动 | 已实现 | `WorkspaceSnapshot::external_epoch` 推进外部重载基线；`merge_worker_result` 在 epoch 变化时走 `merge_json_rebase`（按实体 id 递归重基，外部同实体优先），避免重型任务与外部增量并发时吞掉用户/外部字段；新增并发重载回归测试。 |
| QA L2：项目切换失败残留旧快照/rev | 已实现 | 抽取 `reset_after_project_load_failure`：清除 `loaded`、旧快照/活动标签/草稿/选择、`workspace_rev`/`disk_base`/冲突/同步状态并脱敏错误；新增项目切换失败重置测试。 |
| QA L3：冲突备份+覆盖双锁 | 已实现 | `engine::backup_and_force_save` 在同一 store 写锁内依次 `backup` 与 `save_checked(..., force=true)`，toast 返回并脱敏备份路径；冲突覆盖操作改走该单锁事务。 |
| QA L4：协议失败错误未脱敏 | 已实现 | 协议结果/超时/状态错误在赋值到 `state.error` 处统一 `redact_free_text`；响应查看器与测试断言不泄露密钥/私密值。 |

### mooring-qa 复核中问题修复（中-1 / 中-2）

| 项 | 状态 | 实现与验证 |
| --- | --- | --- |
| 中-1：`secret:false` 敏感键变量值丢失 | 已实现 | `git_native.rs::canonicalize` 按三态语义处理 `secret`：`is_secret = secret == Some(true) \|\| (secret != Some(false) && is_sensitive_name(key))`；显式 `secret:false` 的 `value` 原样共享（不经 `redact_free_text`、不置空），与 `restore_object` 的 `force_share` 及 `redact::walk` 对称；`secret:true` 与无 flag 的敏感键保持脱敏/置空。测试覆盖 `secret:false` + 敏感键（`token`）首次导出含原值、首次/二次同步后本机值保留且无文件抖动，以及 `secret:true`/无 flag 敏感键在 Git 行中仍为空、还原时从本机回填。 |
| 中-1：Web 同源差异（本轮不改 Web） | 已记录 | Web 参考 `src/lib/gitMirror.ts:231-251` 存在同源 `secret:false` 敏感键误判；按任务要求本轮不改 Web 源码，保持 Web 零改动（`node --test test/dualImplementation.test.mjs` 仍 2 passed），差异记录于此，待 Web 侧单独修复。 |
| 中-2：Git 子进程无超时 | 已实现 | `src-tauri/src/service/git_sync.rs` 新增 `DEFAULT_GIT_TIMEOUT = 30s` 与 `git_with_timeout`：子进程独立进程组（`process_group(0)`），独立线程抽干 stdout/stderr，截止时间先于轮询检查；超时通过 `kill(-pid, SIGKILL)` 终止 git 及其 ssh/https 辅助进程并返回 `TimedOut`（`git <子命令> 超时（N 秒），已终止子进程`），经 `engine::git_sync_run` 与 workspace 既有出口 `redact_free_text` 脱敏；`run_with_timeout` 供测试注入极短超时，`run`/`status`/`inside_repo` 默认走 30s。测试 `git_subprocess_timeout_kills_child_and_reports_error` 用 `Duration::ZERO` 验证超时错误与快速返回。 |
| 中-2：同步阻塞串行 worker 且 `git_busy` 不可见 | 已实现 | `Intent::SyncOp` 纳入 `is_heavy`；`sync_op_is_blocking`（`sync`/`apply-resolutions`/`run-action`）在 `run_worker` 出队时先发布 `git_busy=true` 快照给订阅者，再 `tokio::spawn` 到共享 runtime 执行，完成后经 `Intent::SyncWorkerDone(base, result)` 回队；`merge_sync_worker_result` 清除 busy、三路合并 git 状态/基线/冲突/裁决/错误/提示、快照与 `workspace_rev`/`disk_base`/`conflict`（若同步期间切换目录则丢弃旧目录结果），保留响应/协议等易失字段不被陈旧克隆覆盖；本地同步操作（set-mode/set-dir/auto-pull/refresh-status/resolve/convert-git/clear-conflicts）仍内联，`git_busy` 期间重复阻塞同步直接 no-op。测试覆盖订阅流中先见 `git_busy=true`、失败后 `git_busy=false` 且错误落地；`SyncWorkerDone` 合并与切目录场景。 |
| 中-2：`pick-dir` 阻塞对话框 | 已实现 | `Intent::SyncOp("pick-dir")` 在 `apply` 内改用 `rfd::AsyncFileDialog::pick_folder().await`（不再在 worker 线程调用阻塞 `rfd::FileDialog`），删除 `engine::pick_directory`；`git_busy` 期间忽略选择目录。对话框打开期间异步挂起，不阻塞 OS 主线程或 tokio runtime 线程；串行 worker 会等待用户选定/取消后继续后续 Intent（模态选择语义，记录为有意行为）。 |

### 实现提交列表（独立 worktree 分支 `xbeeant/reqora-gpui`，未推送、未建 PR）

- `c747a2d` feat: add history response diff and revision tree comparison
- `6dfd4d7` feat: complete gRPC, TCP, MCP and mock management panels
- `c66152b` feat: align scenario and suite reports with Web runner
- `21f0c3a` feat: add URL variable completion dropdown
- `e54089e` feat: add full zh/en i18n and language switch
- `2ba3234` feat: watch external workspace writes on focus and poll
- `f2323f2` fix: clarify sync boundaries and cover conflict banner smoke
- `0db129c` feat: add native Git sync core for GPUI
- `1f666f5` feat: wire Git sync channel and harden workspace safety
- `8d2aca1` refactor: keep raw user data untranslated and use Lucide arrows
- `16594cf` fix: remove obsolete Git no-backend copy and test new hint
- `60bd7cd` docs: update GPUI rebuild spec for Git sync and QA closure
- `6244eae` fix: keep explicit shared env values and harden Git sync
- 本次文档更新：`docs: record secret:false semantics and Git sync hardening in spec`

### 诚实边界与合规

- `reqora-core` 未改动，发送链唯一；wire 契约检查 ok。
- 私密变量掩码、导出脱敏、日志/toast/错误出口脱敏沿用既有限制，不新增绕过。
- 外部命令仅 MCP stdio 白名单裸命令，禁止路径/空白/内联参数；不执行 shell。
- 云端协作 / Org / CloudPull 与设置中心 collab/org/admin：仍依赖远端服务与签名配置，本机无对应后端，因此只展示真实本机运行时/项目数据和边界说明，不提供伪操作；`autoSyncMinutes` 仅保存配置，不伪造云端自动同步。
- Git 同步为本机真实通道：仅操作白名单 `reqora.*.yaml` 与 `reqora.MANIFEST.md`，凭据按脱敏/还原规则保持本地（三态 `secret`：`true` 置空、`false` 显式共享原值、无 flag 敏感键按名称推断脱敏），冲突未裁决不写入快照或文件；不做 CRDT 自动合并。外部写入监听（2 秒轮询 + 聚焦）与 Git 同步相互独立，均经 CAS/备份保护，不静默覆盖用户编辑。
- Git 同步阻塞动作已 offload 出串行 worker，`git_busy` 先在阻塞前发布并在 `SyncWorkerDone` 清除；每个 git 子进程 30 秒超时并终止进程组；错误/输出经 `redact_free_text` 脱敏。Web 参考 `src/lib/gitMirror.ts:231-251` 的同源 `secret:false` 问题本轮未改 Web 源码，已记录于上表。
- 仅在本独立 worktree 分支提交，未触碰主工作树、未推送、未开 PR。
