# Reqora GPUI 重构规格与页面/操作对照

目标：以 Rust + GPUI 原生桌面 UI 替代 Tauri/WebView 壳，页面、操作、视觉与 Web 版完全一致并在原生渲染下进一步打磨；`src-tauri/crates/reqora-core` 保持唯一请求引擎，`src/lib/wireSpec.ts` / `docs/reqora-contract.v1.json` wire 契约不漂移，镜像语义双侧对称，脱敏/私密变量/保险库规则不变。

## 分层与边界（对齐 ARCHITECTURE.md）

```
src-tauri/crates/reqora-gpui/   (新增 GPUI 原生壳 crate)
  ├─ ui/         纯 GPUI 视图：只发 Intent / 选渲染快照，不直接调用引擎或 IO
  └─ theme/      Web CSS token 的 Rust 常量映射（light/dark）
src-tauri/src/   (现有桌面服务层，删除 Tauri 依赖)
  ├─ commands/   IPC 控制器 → 改造成 Intent 分发器（解析输入、日志、错误 shaping）
  ├─ service/*   桌面专有业务层（storage / vault / history / protocols / sync）
  └─ workspace.rs 串行队列 + generation：单一写者、陈旧结果丢弃、快照发布
src-tauri/crates/reqora-core/  唯一请求引擎（不改动）
```

- UI → `Intent` → workspace 串行队列（单写者 + 单调 generation）→ `service/*` + `reqora-core` → `AppSnapshot` → UI 订阅刷新。
- 请求发送严格按 `RequestDraft → wireSpec 等价的 Rust RequestSpec 构造 → reqora_core::HttpService`；`{{...}}` 占位符留给 Rust `template::resolve` 单次解析；不新增第二套 HTTP 发送链。
- 所有外发物沿用 `redact` / `privateValues`；保险库字段级 AES-256-GCM、主密钥 OS 钥匙串优先、0600 回退；外部命令严格白名单与参数校验。

## Web 页面 / 操作清单与 GPUI 映射

| 区域 | Web 源 | GPUI 模块 | 操作清单 |
| --- | --- | --- | --- |
| 顶栏 | `TopBar.tsx`, `BrandMark`, `ProjectSwitcher`, `EnvironmentPicker` | `ui/topbar.rs` | 品牌/项目切换/环境选择/全局搜索(⌘K)/导入导出/控制台/主题/语言/AI 生成/gRPC/MCP/回收站/设置/Mock 运行徽标/请求计数 |
| 活动栏 | `ActivityRail.tsx` | `ui/rail.rs` | 6 视图切换（apis/cases/scenarios/models/docs/history）、主题、关于、设置 |
| 侧栏 | `Sidebar.tsx`, `sidebar/TreeRows.tsx` | `ui/sidebar.rs` | 集合树（展开/折叠/搜索/新建集合/文件夹/请求）、重命名、删除、拖放排序、右键菜单、集合鉴权、用例/场景/套件/文档/模型/历史分组、清空历史 |
| 请求标签 | `RequestTabs.tsx` | `ui/tabs.rs` | 新建标签、激活、关闭、拖拽重排、未保存草稿缓存与恢复、冻结标签（历史/修订） |
| 请求详情宿主 | `RequestDetail.tsx` | `ui/detail.rs` | 8 子页（文档/编辑/调试/运行历史/修订/压测/用例/Mock）、左右/上下分栏与拖拽分割、用例标签专用条、场景/套件标签宿主 |
| 请求编辑器 | `RequestEditor.tsx`, `requestEditor/*`, `KeyValueTable`, `VariableInput`, `BodyEditor`, `AssertionEditor`, `ScriptEditor` | `ui/editor.rs` | 方法/URL/发送、发送并下载、取消、保存、分享、协议切换、SSE 模式、参数/Path/Headers/Auth/body(JSON/raw/form-urlencoded/form-data/binary/GraphQL)/脚本/断言/设置、批量编辑、变量提示、未解析变量警告 |
| 响应查看器 | `ResponseViewer.tsx`, `responseViewer/*`, `JsonTree`, `VirtualCodeView`, `SseViewer` | `ui/response.rs` | 11 子页（Body/SSE/Timing/Raw/Headers/Cookies/Tests/Logs/Assertions/Validate/cURL）、Pretty/Raw/Tree、查找/JSONPath/XPath/展开、复制/下载、状态码/耗时/大小/测试徽标、缺失变量与截断提示 |
| 协议面板 | `WsPanel`, `TcpPanel`, `MqttPanel`, `SoapPanel`, `ProtocolBar` | `ui/protocols.rs` | WS 连接/发送/关闭、TCP 调试、MQTT 连接/订阅/发布、SOAP 信封与 WSSE、协议返回条 |
| 用例/场景/套件 | `CasePanel`, `ScenarioPanel`, `SuitePanel`, `AssertionEditor` | `ui/testing.rs` | 用例 CRUD/同步/运行/期望状态/响应示例、场景步骤编排与运行、套件批量运行与报告 |
| 文档/模型/历史 | `ApiDocView`, `DocPagesModal`, `DocShareModal`, `DocSiteViewer`, `ModelsPanel`, `HistoryDetail`, `HistoryRunList`, `RevisionList`, `BenchmarkPanel` | `ui/views.rs` | 接口文档编辑、公共文档页、文档站点预览/分享、数据模型、历史查询/筛选/详情/对比、修订回滚、压测 |
| 弹窗 | `EnvironmentModal`, `SettingsCenter`, `ImportExportModal`, `SearchModal`, `TrashModal`, `McpModal`, `GrpcModal`, `AboutModal`, `ErrorLogModal`, `ConfirmDialog`, `BulkEditModal`, `ConflictMergeModal`, `CodeTemplateModal`, `DocPagesModal`, `CloudPullModal`, `OrgPanel`, `SyncModePanel`, `UpdateChecker` | `ui/modals.rs` | 环境变量/私密标记、设置中心、导入导出、全局搜索、回收站还原、MCP/gRPC 配置与调用、关于/更新、冲突合并、批量编辑、代码模板、同步模式 |
| 控制台/状态栏/提示 | `ConsolePanel`, `App.tsx` footer/toast/loading | `ui/shell.rs` | ⌘` 控制台日志与筛选、状态栏运行时/同步状态/快捷键、加载阶段、保存冲突与错误 toast |

## 视觉 token 映射（`src/index.css` → `theme/tokens.rs`）

| CSS 变量 | Light RGB | Dark RGB | GPUI 用途 |
| --- | --- | --- | --- |
| `--wb-brand-50..900` | 235 245 255 → 0 55 130 | 18 34 56 → 225 238 255 | 主按钮、激活态、focus ring、方法色强调 |
| `--wb-surface` | 255 255 255 | 21 27 40 | 卡片/面板背景 |
| `--wb-surface-muted` | 245 247 250 | 15 20 31 | 应用底色、标签栏、输入框 |
| `--wb-surface-sunken` | 238 242 249 | 28 35 51 | 分割条、hover 下沉 |
| `--wb-surface-border` | 224 230 240 | 40 49 68 | 1px 边框 |
| `--wb-ink / soft / faint` | 24 32 48 / 88 100 120 / 145 156 175 | 229 236 247 / 156 168 189 / 105 118 140 | 三级文字层级 |
| `--wb-hover` | 240 244 251 | 31 40 58 | hover 背景 |
| `--wb-code-bg / ink` | 248 250 253 / 30 41 59 | 13 18 28 / 214 224 240 | 代码区 |
| `--wb-json-key/string/number/bool` | 79 70 229 / 4 120 87 / 124 58 237 / 194 98 14 | 165 173 252 / 110 214 170 / 192 150 250 / 240 176 96 | JSON 语法高亮 |
| `--wb-ok / warn / danger` | 5 135 90 / 180 108 8 / 205 42 48 | 74 208 152 / 240 182 92 / 248 124 124 | 状态徽标、错误提示 |

尺寸：顶栏 52px、活动栏 44px、侧栏 272px、标签栏 39px、详情标签 38px、状态栏 26px、按钮 34px/28px、圆角 7~9px、基础字号 13px、细节字号 10~12px、字族 `-apple-system / SF Mono`。原生打磨：统一 focus ring、hover 过渡、分栏拖拽手感、滚动条细节与暗色对比度。

## 阶段与验证

1. 盘点与设计（本文件） → `cargo check` 基线 + 契约检查 → commit。
2. 骨架与核心页面（GPUI 应用、主题、Intent/workspace/reqora-core 调用链、顶栏/活动栏/侧栏/标签/编辑器/响应）→ `cargo check/test` → commit。
3. 逐页补齐（协议、用例、场景、套件、文档、模型、历史、修订、压测、Mock、弹窗、控制台）→ `cargo check/test` → commit。
4. 视觉打磨与对照 → commit。
5. 全量验证：`cargo check/test/clippy`、`contract:check`、`npm test`、合规 grep、文档更新 → commit。

## 阶段 3/4/5 实施结果（2026-12-25）

### 已完成（分支 xbeeant/reqora-gpui，提交 34184ef → d997bcb）
- 全量视图状态迁移到 `WorkspaceSnapshot`：所有点击/输入只发 `Intent`，单写者串行队列与单调 generation 保证快照发布顺序；`AppView` 订阅快照刷新主线程。
- 发送链闭环：`WireRequestSpec` 完整携带 `headers`/`query`/`body`/`auth`/`variables`，`engine::send_request_async` 直接调用 `reqora-core::HttpService::execute`，不经任何第二实现；错误统一经 `ErrorPayload::new`。
- 工具栏/侧栏/标签/详情/模态框/控制台均可交互：顶部搜索、环境、导入导出、控制台、AI、设置、主题、回收站、MCP、gRPC；侧栏 6 视图；8 详情子页；11 响应子签；输入栏 `InputState` 编辑 URL 并写入 `draft.url`；请求配置页支持 query/headers 行、body 类型、鉴权方式。
- `TlsOptions` 可见性修复：根 crate 暴露 `pub mod` 后触发的 `private_interfaces` 警告已消除，workspace `clippy -D warnings` 仅剩上游 Cargo manifest 的 `redundant_homepage` 提示。

### 验证
- `cargo clippy --workspace --all-targets -- -D warnings`：0 errors（1 条 Cargo manifest 提示）
- `cargo test --workspace --lib`：141 + 133 + 7 = 281 passed
- `npm run contract:check`：ok；`npm test`：1142 passed
- `target/debug/reqora-gpui` 原生窗口启动无 panic

### 与 Web 版的已知差异（供 QA / 架构验收）
- 请求体、脚本、断言、环境变量与导入导出对话框目前为只读展示/类型选择，尚未实现完整表单编辑与文件解析；协议面板（WS/TCP/MQTT/SOAP/gRPC/MCP）及压测/Mock/Docs 站点分享页为占位视图。
- 密钥与私密变量仍由 `reqora-lib` 保险库/脱敏规则托管，GPUI 不新增任何凭据存储路径。

## 阶段 6 逐项完成度（2026-12-25，提交 b8b444c → 本阶段）

代码位置：`src-tauri/crates/reqora-gpui/src/{state.rs, engine.rs, workspace.rs, theme/mod.rs, ui/mod.rs, ui/panels.rs}`。
所有视图只发 `Intent`，单写者串行队列与单调 generation 不变；快照变化自动通过 `engine::save_workspace` 落盘；`reqora-core` 仍为唯一请求引擎。

### 1. 请求编辑器（已实现）
- 方法循环、URL 原生输入、发送/取消/保存、配置标签（请求参数/请求头/请求体/鉴权/脚本/断言/设置）。
- 查询参数与请求头：启用勾选、行删除、新增行；新增字段由 `__new_row_key` / `__new_row_value` 输入承载。
- 请求体：none/json/raw/form-urlencoded/form-data/binary/graphql 类型切换；json/raw/binary 直接输入 body.content；GraphQL 查询与变量、form 字段新增/编辑/删除走 `AddRow`/`SetRowField`/`DeleteBodyItem`。
- 鉴权：none/bearer/basic/apiKey/oauth2 类型切换 + 凭据输入；私密凭据沿用本机保险库规则，不写日志与导出。
- 脚本与断言：前置/后置脚本原生输入写入 `draft.preScript/postScript`；断言行新增、表达式编辑、删除。
- 环境变量：环境切换，当前环境的变量列表展示（私密值掩码 `••••••••`）、新增/更新/删除变量（`AddEnvVariable`/`DeleteEnvVariable`）。

### 2. 弹窗（已实现 / 降级）
- 全局搜索（关键字实时过滤集合/接口并选中打开）、设置中心（超时 +5s、TLS 校验开关、主题切换）、导入/导出（cURL 安全解析、Postman/OpenAPI JSON 导入、工作区 JSON 导出预览）、回收站（还原/永久删除）、批量编辑（按选中 ID 批量改方法）、冲突合并（本地/远端策略）、代码模板（Bearer/JSON/健康检查片段插入）、MCP（连接/工具调用/断开）、gRPC（反射/调用）、错误日志。
- 文档站点分享、云端拉取、组织设置、同步模式、更新检查、确认弹窗：当前为明确标注的离线只读/状态说明视图（见下方原因表）。

### 3. 协议面板与压测 / Mock / Docs（已实现 / 降级）
- TCP：`reqora-lib::service::tcp::debug` 真实发送并读取。
- gRPC：`reqora-lib::service::grpc::GrpcManager` 反射与 proto3 JSON 调用。
- MCP：`reqora-lib::service::mcp::McpManager` 连接、工具调用与断开（stdio 命令非空校验，无 shell 执行）。
- SOAP：复用 `reqora-core` HTTP 发送链（SOAPAction + XML 请求体），打开 SOAP 编辑器入口。
- Mock：`reqora_core::service::mock::{start, stop}` 真实启停，端口与规则由 UI 输入提供。
- WS / MQTT：明确降级为连接参数编辑视图；原因是缺少持久帧推送/订阅桌面事件通道，Rust 后端无对应长连接会话管理服务。
- 压测：明确降级为配置结果视图；原因是 `reqora-core` 尚无并发执行/统计聚合服务。
- Docs 站点分享：明确降级为入口与状态视图；原因是静态站点生成与分享发布由 Web 构建链提供，GPUI 未内置生成器。

### 4. 视觉打磨（已实现）
- 对齐 `src/index.css` light/dark token 全量映射（品牌 50..900、surface/ink/hover/code/状态色），暗色对比度逐项对齐。
- 统一 hover 背景（`hoverable`）、输入框/按钮 focus 边框、空态组件、统一行高/间距/圆角，搜索框补充 `⌘K` 快捷键提示。
- 侧栏标签可点击激活并带下划线；标签栏补充关闭按钮与 hover；请求行新增/删除 hover 态。
- 分栏拖拽：使用 `gpui_component::resizable::{h_resizable, v_resizable, resizable_panel}` 替代固定宽度占位，实现活动栏/侧栏/主区与请求编辑器/响应查看器的原生拖拽分割；横向/纵向布局切换保留。

### 页面 / 操作对照清单（供 QA 与 architect 验收）

| 页面/操作 | 状态 | 实现或降级原因 |
| --- | --- | --- |
| 顶栏：品牌/项目/环境/搜索/导入导出/控制台/主题/AI/设置/回收站/MCP/gRPC/协议面板 | 已实现 | `ui/mod.rs::topbar`，全部发出 Intent |
| 活动栏 6 视图 / 侧栏集合树 / 标签栏新建关闭切换 | 已实现 | `rail`/`sidebar`/`tabs`（树展开与右键菜单沿用只读层级展示） |
| 请求编辑器：方法/URL/发送/取消/保存 | 已实现 | `engine::send_request_async` → `reqora-core::HttpService::execute` |
| 请求编辑器：Params/Headers/Body/Auth/Scripts/Assertions/Settings | 已实现 | 全表单编辑并通过 `Intent` 写入 `draft` |
| 响应查看器 11 子页 / 状态徽标 | 部分实现 | 子页可切换与状态码展示；Pretty/Raw/Tree/JSONPath/查找/下载沿用响应体文本展示（Web 专属渲染组件未迁移） |
| 用例/场景/套件/文档页/模型/历史/修订 | 部分实现 | 侧栏与子页入口、列表/空态、清空历史可用；CRUD/编排/回滚仍需桌面持久服务扩展 |
| 全局搜索 / 设置中心 / 导入导出 / 回收站 / 批量编辑 / 冲突合并 / 代码模板 / MCP / gRPC / 错误日志 | 已实现 | `ui/panels.rs::modal_body`，见上节 |
| 协议：TCP / gRPC / MCP / SOAP | 已实现 | `reqora-lib::service::{tcp, grpc, mcp}` + `reqora-core` HTTP 链 |
| 协议：WS / MQTT | 降级 | 无 Rust 后端长连接会话管理与桌面帧推送事件通道；提供地址/参数输入与状态说明 |
| 压测 | 降级 | `reqora-core` 无并发压测执行/统计服务；提供配置与结果占位 |
| Mock | 已实现 | `reqora_core::service::mock::{start, stop}` |
| Docs 站点分享 / 云端拉取 / 组织 / 同步模式 / 更新检查 / 确认弹窗 | 降级 | 静态站点生成器、远端签名服务与组织权限由 Web/服务端托管；GPUI 提供明确标注的只读状态视图，不做安全降级或硬编码远端 |
| 视觉：token / hover / focus / 空态 / 暗色对比 / 分栏拖拽 | 已实现 | `theme::palette` + `hoverable` + `h_resizable`/`v_resizable` |

### 验证（阶段 6 阶段提交）
- `cargo clippy -p reqora-gpui --all-targets -- -D warnings`：0 errors（仅上游 manifest `redundant_homepage` 提示）
- `cargo test -p reqora-gpui`：11 passed，0 failed
- `npm run contract:check`：ok
- `target/debug/reqora-gpui` 原生窗口启动无 panic
