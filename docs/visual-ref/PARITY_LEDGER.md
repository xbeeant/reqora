# Web → GPUI 全量功能/交互对照台账（穷举，只读审计）

- **审计方式**：从 Web 源码 `src/App.tsx` + `src/components/**` + `src/i18n/ns/**` 的入口组件树与事件绑定逐项穷举，不做抽样；逐项对照 GPUI 当前工作树源码。
- **Web 基线**：`/Users/amybee/Codes/xbeeant/reqora`，HEAD `64bf5f0da36a0c77ef2763e2cf51e2ece840449b`（2026-12-28 07:36:24 +0800）。
- **GPUI 基线**：同一仓库 `src-tauri/crates/reqora-gpui`，HEAD `64bf5f0da36a0c77ef2763e2cf51e2ece840449b`，并包含本机 P1/P2/P3 修复工作树；复核时间 2026-12-28。GPUI 路径均相对 `src-tauri/crates/reqora-gpui/src/`，Web 路径均相对 `src/`。
- **修复后复核**：下表保留原始审计判定作为历史基线；已修复项的最新状态与验证方法见 [§0 修复后复核](#0-修复后复核2026-12-28)。
- **判定口径**：一致 = 入口、控件集合、交互行为与 Web 对齐；有差异 = 入口存在但形态/位置/行为不同；部分 = 具备主体但缺子项/子流程；缺失 = Web 有而 GPUI 无。
- **严重度口径**：P0 = Owner 点名项、主流程阻断或高频可见不一致；P1 = 功能可用性/重要子流程缺失；P2 = 细节、文案、低频项。

## 0. 修复后复核（2026-12-28）

以当前 HEAD `64bf5f0` + 本机修复工作树为准，下列条目相对原基线已更新；验证命令均在 `src-tauri/` 目录执行（`RUSTFLAGS="--cfg reqwest_unstable"`）。

| 原条目 | 问题 | 修复后状态 | 验证方法 |
|---|---|---|---|
| #4 | ⌘S 误写 collections | 一致：`Intent::SaveRequest` 按 `active_tab.kind` 分派（case 写回 `snapshot.cases[].request`、history/revision 只读、request 写回 collections），见 `workspace.rs::save_active_tab` | `cargo test -p reqora-gpui --lib` + `tests/events.rs` 的 `cmd_s_dispatch_save_request` |
| #12 | 状态栏同步信息未挂 | 一致：`statusbar` 已挂载 `status_sync_label(cx.snap)`（`ui/mod.rs`） | `ui/mod.rs` 单元测试 `status_sync_label` 系列 |
| #24 | 右键/下拉菜单无键盘激活 | 部分改善：`picker_action_count` / `picker_intents` 覆盖 TreeRequest/TreeFolder/Tab，`handle_picker_keystroke` 经 `SetContextMenuHighlight` 与 Enter 激活；下拉仍为 GPUI 菜单形态 | `ui::context_menu::tests` + `tests/events.rs::right_click_context_menu_is_single_sourced` |
| #50 | 拖拽缺透明度与插入线 | 部分改善：`snapshot.dragging` / `drag_hover` 暴露拖拽源与悬停目标，拖动行 `opacity(0.5)`、目标行顶部 2px 插入线；尚未区分鼠标上半区/下半区 before/after | `ui::sidebar::drag_row_opacity` / `drag_insertion_line` 单测 |
| S2 / S3 / S4 / S5 | 启动位移、下拉两次点击、日志时间/来源被覆盖、冻结标签改名 | 已修复：布局等待 `!snap.loading`；菜单状态收敛到 `WorkspaceSnapshot.context_menu`；`merge_console_logs` 合并时间/来源；`BeginTabRename`/`CommitTabRename` 检查 `tab.frozen` | `cargo test -p reqora-gpui --lib --test events` |
| P1-a / P1-b | 每次按键全量落盘/重渲染 | 已修复：350ms debounce + O(1) 脏路径检测；发布快照改为 `Arc<WorkspaceSnapshot>`，render 与订阅者 O(1) 共享 | `cargo test -p reqora-gpui --lib` + `cargo clippy -p reqora-gpui --all-targets -- -D warnings` |
| A1 / A3 / N2 / N3 / N5 | 无障碍、.UTF-16 光标、ElementId、panic、视口 clamp | 已修复：Dialog/Menu/Button role 与 aria_label、模态焦点陷阱；textarea 补全按 UTF-16 列；显式稳定 ElementId；生产 `.expect()` 改为默认恢复；右键菜单按真实视口 clamp | `tests/events.rs`、`ui::widgets::visual_widget_tests` |
| W3 / W4 / S6 | 响应体平铺、同步状态、单实例 | 已修复：响应体 200 行虚拟窗口（`response_line_window`）；状态栏同步读数；`.gpui-instance.lock` 单实例互斥 | `instance_lock::tests` + `cargo test -p reqora-gpui --lib` |
| D1–D4 / B1 / B3 / M1–M3 / N4 | 文档、CI、重复实现与死代码 | 已修复：README 去重、CHANGELOG 补 GPUI 记录、台账更新基线、i18n 生成脚本、fmt 门禁与事件测试、cargo-audit 预装、公共 `select_box`、`focused_input_id` 定位、统一字典、清理 `_keep` | `bun run i18n:gpui:check`、`rustfmt --check`、`node scripts/supply-chain.mjs --ci` |

## A. 全局快捷键、根级覆盖层与状态反馈

| # | 区域 | Web 入口/操作（附源码文件:行） | GPUI 现状（附文件:行） | 判定：一致 / 缺失 / 部分 / 有差异 | 具体差异 | 严重度 P0/P1/P2 | 修复建议 |
|---|---|---|---|---|---|---|---|
| 1 | 全局快捷键 | `⌘/Ctrl+Enter` 发送请求（`App.tsx:163`） | `cmd-enter` → `SendAction` → `Intent::SendCurrent`（`ui/mod.rs:1039,1394`） | 一致 | — | P2 | — |
| 2 | 全局快捷键 | `⌘/Ctrl+K` 打开 SearchModal（`App.tsx:166`） | `cmd-k` → `SearchAction` → `OpenModal("search")`（`ui/mod.rs:1042,1410`） | 一致 | — | P2 | — |
| 3 | 全局快捷键 | `⌘/Ctrl+\`` 开关 ConsolePanel（`App.tsx:169`） | ``cmd-` `` → `ConsoleAction`（`ui/mod.rs:1043,1406`） | 一致 | — | P2 | — |
| 4 | 全局快捷键 | `⌘/Ctrl+S` 保存用例或请求；历史/修订冻结标签不写回（`App.tsx:173-180`） | `cmd-s` → `SaveAction` → `Intent::SaveRequest`（`ui/mod.rs:1041,1398`） | 部分 | 未区分当前标签是否为 case/history/revision，冻结标签由后端保护但前端缺少显式分支 | P1 | 按 active tab kind 分派 `updateCase` / `saveRequest` / no-op |
| 5 | 全局快捷键 | `Esc` 关闭树右键菜单、内联重命名、弹窗（`Sidebar.tsx:163`, `RequestTabs.tsx:44`, `ConfirmDialog.tsx:32`） | `EscapeAction` 依次关闭 context_menu / tab rename / modal / cancel send（`ui/mod.rs:1047,1439-1452`） | 一致 | 覆盖顺序与 Web 一致，且多一层取消发送 | P2 | — |
| 6 | 根级覆盖 | 工作区加载冲突 Toast：Reload / Back up and overwrite / View error log（`App.tsx:370-387`） | `widgets::conflict_bar`：刷新（保留外部改动）/ 备份并覆盖（`ui/mod.rs:1460`, `ui/widgets.rs:1032-1037`）；错误日志入口在 About | 部分 | 缺“View error log”直达按钮 | P1 | 冲突条补直达 `error-log` 弹窗按钮 |
| 7 | 根级覆盖 | 保存失败 Toast：Retry Save / View error log / X（`App.tsx:389-401`） | `widgets::toast_bar` 仅 X 关闭（`ui/mod.rs:1471`, `ui/widgets.rs:1008`） | 部分 | 缺 Retry Save 与 View error log 两个动作 | P1 | Toast 支持可选动作按钮与日志直达 |
| 8 | 根级覆盖 | 启动加载遮罩：Retry / Dismiss（`App.tsx:351-356`） | `modals::load_overlay`（`ui/mod.rs:1470`） | 部分 | 需核对是否同时提供重试与忽略按钮 | P2 | 与 Web 双按钮对齐 |
| 9 | 根级覆盖 | UpdateChecker 更新可用 Toast（Download / Later / X）、检查失败 Retry / X、最新/手动提示 4000ms 自动消失、启动 3000ms 自动检查（`UpdateChecker.tsx:30-33,43-49,67-81,112-117`） | `update-checker` 弹窗（`ui/modals.rs:1525`）、`ui/modals.rs:1167` `update_checker_body` | 有差异 | GPUI 为手动弹窗形态，无自动检查定时器、无浮层 toast 三按钮流程 | P2 | 对齐自动检查与 toast 交互 |
| 10 | 根级菜单 | 原生应用菜单（Web 无；GPUI 桌面端附加） | Reqora/文件/请求/视图 4 组 13 项（`ui/mod.rs:1479-1507`） | 有差异 | GPUI 独有的桌面原生菜单；不属 Web 不一致项，但需纳入 QA 清单 | P2 | 保持并说明为桌面端增强 |
| 11 | 状态栏 | runtime 标签按钮 → AboutModal（`App.tsx:234-241`） | `ui/mod.rs:1019` 静态 `raw_text("Reqora {version} · {status}")`；About 仅 Rail `ui/sidebar.rs:61` | 有差异 | 运行时文本不可点击，缺 Web 的 About 直达入口 | P2 | 将版本文本改为 clickable → `OpenModal("about")` |
| 12 | 状态栏 | Git/云端同步状态读数 + tooltip（`App.tsx:243-280`） | `STATUS_SYNC_LABEL` / `status_sync_label` 已实现文本（`ui/mod.rs:917-1000`），但 `statusbar` 未挂载（`ui/mod.rs:1003-1024`） | 缺失 | 同步状态文本已计算却未渲染到状态栏，且无 tooltip | P1 | 在 statusbar 条件渲染同步读数并加 tooltip |
| 13 | 状态栏 | 右侧 3 个快捷键提示（`App.tsx:288-296`） | `ui/mod.rs:1017-1021` 3 个 10px 快捷键标签 | 一致 | — | P2 | — |
| 14 | 状态栏 | 状态圆点 + 发送中脉冲（`App.tsx:232`, `wb-status-dot`） | 7px 圆点 + halo + `send_pulse`（`ui/mod.rs:1010-1016`） | 一致 | — | P2 | — |

## B. 顶栏 TopBar / ProjectSwitcher / EnvironmentPicker

| # | 区域 | Web 入口/操作（附源码文件:行） | GPUI 现状（附文件:行） | 判定：一致 / 缺失 / 部分 / 有差异 | 具体差异 | 严重度 P0/P1/P2 | 修复建议 |
|---|---|---|---|---|---|---|---|
| 15 | 顶栏 | 项目切换器触发器（名称 + ChevronDown + refreshProjects）（`TopBar.tsx:63`, `ProjectSwitcher.tsx:64-76`） | `ui/mod.rs:561-565` 项目名 + ChevronDown → `project-switcher` | 部分 | 未触发 `refreshProjects`；切换弹窗内无刷新项目按钮 | P1 | 打开弹窗时刷新项目列表并加刷新按钮 |
| 16 | 顶栏 | ProjectSwitcher 项目行 → switchProject（`ProjectSwitcher.tsx:89-105`） | `ui/modals.rs:1126-1138` 项目行 + “切换”按钮 → `ProjectOp switch` | 有差异 | Web 点击整行即切换；GPUI 需点右侧“切换”按钮 | P2 | 整行可点击切换 |
| 17 | 顶栏 | ProjectSwitcher ＋ New Project 名称输入 / Create & Switch / Cancel（`ProjectSwitcher.tsx:116-142,146-154`） | `ui/modals.rs:1140-1152` 新项目名称 + 创建项目；另有重命名当前项目 | 部分 | 缺 Cancel 按钮；创建后是否自动切换需核对 | P2 | 补取消按钮并确认创建并切换 |
| 18 | 顶栏 | ProjectSwitcher “Pull project from space…”（cloudLoggedIn 时显示）→ CloudPullModal（`ProjectSwitcher.tsx:158-169,188`） | `ui/modals.rs:1120` 无云拉取下拉项；`cloud-pull` 弹窗见 `ui/modals.rs:1521` | 部分 | 弹壳存在但项目切换器无入口，且未反映 `cloudLoggedIn` 条件 | P1 | 按云登录态补入口与 CloudPullModal 挂接 |
| 19 | 顶栏 | ProjectSwitcher “Manage projects & data directory…” → SettingsCenter（`ProjectSwitcher.tsx:172-182`） | 无对应项（`ui/modals.rs:1120-1156`） | 缺失 | 无法从项目切换器直达设置中心项目/数据目录页 | P2 | 补“管理项目与数据目录”入口 → `OpenModal("settings")` + `SetSettingsTab("projects")` |
| 20 | 顶栏 | 搜索芯片 + ⌘K → SearchModal（`TopBar.tsx:69-78`） | `ui/mod.rs:569-577`, `ui/modals.rs:1476` | 一致 | — | P2 | — |
| 21 | 顶栏 | `Mock :port` 非交互芯片（`TopBar.tsx:81-86`） | 无对应顶栏芯片（`ui/mod.rs:537-597`） | 缺失 | 本地 Mock 端口无常驻可见提示 | P2 | Mock 运行时显示只读端口芯片 |
| 22 | 顶栏 | EnvironmentPicker 触发器（`EnvironmentPicker.tsx:179-195`） | `ui/mod.rs:580` `top_chip` 直接打开 `environment` 弹窗 | 有差异 | Web 为下拉选择器；GPUI 直接打开变量管理弹窗 | P0 | 实现顶栏环境下拉 |
| 23 | 顶栏 | EnvironmentPicker 菜单：No environment / 各环境（+变量数）/ New Environment / Manage environments & variables…（`EnvironmentPicker.tsx:49-62`） | 由 `environment_body`（`ui/modals.rs:139-235`）代偿：新建/重命名/选择/删除/变量表 | 部分 | 缺“无环境”快速项、菜单内每环境变量数、New Environment 与 Manage 的分层 | P0 | 下拉内提供一键切换无环境、变量数徽标、新建与管理入口 |
| 24 | 顶栏 | EnvironmentPicker 键盘导航 Enter/Space/Arrows/Home/End/Escape（`EnvironmentPicker.tsx:135-172`） | 无对应下拉键盘处理（`ui/mod.rs:1039-1048` 仅有全局快捷键） | 缺失 | 环境选择无键盘可达性 | P0 | 下拉实现 ARIA listbox 键盘导航 |
| 25 | 顶栏 | EnvironmentPicker 选项 hover/click → commit（`EnvironmentPicker.tsx:120-133,209-241`） | `ui/modals.rs:165-170` 点击环境行 → `EnvOp select` | 有差异 | 需进入两级弹窗才能切换环境 | P0 | 下拉单项点击即提交当前环境 |
| 26 | 顶栏 | Import → ImportExportModal（`TopBar.tsx:92-100`） | `ui/mod.rs:582` → `import-export` | 一致 | 入口一致，弹窗差异见 M 节 | P2 | — |
| 27 | 顶栏 | Export → ImportExportModal（`TopBar.tsx:101-109`） | `ui/mod.rs:583` → `import-export` | 一致 | 入口一致，弹窗差异见 M 节 | P2 | — |
| 28 | 顶栏 | 控制台 Monitor 开关（`TopBar.tsx:110-118`） | `ui/mod.rs:584-585` `ToggleConsole` | 一致 | — | P2 | — |
| 29 | 顶栏 | 主题 Sun/Moon（`TopBar.tsx:119-127`） | `ui/mod.rs:586-587` `ToggleTheme` | 一致 | — | P2 | — |
| 30 | 顶栏 | 语言 ZH/EN（`TopBar.tsx:128-137`） | `ui/mod.rs:588-591` 芯片 `UpdateSettings("lang")` | 一致 | — | P2 | — |
| 31 | 顶栏 | AI Generate 芯片 → AiGeneratePanel 抽屉（`TopBar.tsx:138-148`, `AiGeneratePanel.tsx:71-182`） | `ui/mod.rs:592` → `OpenModal("ai-generate")`；`ui/modals.rs:1096` | 有差异 | Web 是右侧抽屉面板（提示气泡 + 草稿卡片 + Import/Discard），GPUI 是模态弹窗 | P1 | 改为右侧抽屉或补齐草稿卡片操作 |
| 32 | 顶栏 | gRPC Network → GrpcModal（`TopBar.tsx:149-157`） | `ui/mod.rs:593` → `grpc` | 一致 | — | P2 | — |
| 33 | 顶栏 | MCP Plug → McpModal（`TopBar.tsx:158-166`） | `ui/mod.rs:594` → `mcp` | 一致 | — | P2 | — |
| 34 | 顶栏 | Trash2 + 数量徽标 → TrashModal（`TopBar.tsx:167-180`） | `ui/mod.rs:595` → `trash`；`ui/modals.rs:288` | 部分 | 缺回收站数量徽标 | P2 | 加 `mini_badge(trash.len())` |
| 35 | 顶栏 | Settings2 → SettingsCenter（`TopBar.tsx:181-189`） | `ui/mod.rs:596` → `settings` | 一致 | — | P2 | — |

## C. ActivityRail 与 Sidebar 外壳

| # | 区域 | Web 入口/操作（附源码文件:行） | GPUI 现状（附文件:行） | 判定：一致 / 缺失 / 部分 / 有差异 | 具体差异 | 严重度 P0/P1/P2 | 修复建议 |
|---|---|---|---|---|---|---|---|
| 36 | ActivityRail | 6 个视图图标 apis/cases/scenarios/models/docs/history（`ActivityRail.tsx:19-26,52-62`） | 7 个视图（多 Suites 套件），`ui/sidebar.rs:28-49` | 有差异 | GPUI 多 1 个测试套件视图（Web 套件归入场景页签），顶部图标列多一项 | P2 | 记录为桌面端扩展；如要求严格一致则把 Suites 收进场景视图 |
| 37 | ActivityRail | 底部主题按钮（`ActivityRail.tsx:67-75`） | `ui/sidebar.rs:60` `ToggleTheme` | 一致 | — | P2 | — |
| 38 | ActivityRail | 底部 About 按钮（`ActivityRail.tsx:76-84`） | `ui/sidebar.rs:61` `OpenModal("about")` | 一致 | — | P2 | — |
| 39 | ActivityRail | 底部 Settings 按钮（`ActivityRail.tsx:85-93`） | `ui/sidebar.rs:62` `OpenModal("settings")` | 一致 | — | P2 | — |
| 40 | Sidebar 外壳 | 搜索输入框（过滤树，历史防抖搜索）（`Sidebar.tsx:600,333`） | `ui/sidebar.rs:78-81` 搜索按钮 → 打开全局 SearchModal | 有差异 | Web 为就地过滤输入框；GPUI 为打开搜索弹窗 | P0 | 在 Sidebar 顶部提供就地过滤输入框（apis/cases/docs 等）并保留 ⌘K 全局搜索 |
| 41 | Sidebar 外壳 | 搜索清空 X（`Sidebar.tsx:607`） | 无（`ui/sidebar.rs:78-81`） | 缺失 | 随就地搜索输入框一并缺失 | P0 | 输入非空时显示清除按钮 |
| 42 | Sidebar 外壳 | 新建集合 FolderPlus（`Sidebar.tsx:624`） | `ui/sidebar.rs:154-155` `collection-create` | 一致 | — | P2 | — |
| 43 | Sidebar 外壳 | 新建请求 Plus（`Sidebar.tsx:627`） | `ui/sidebar.rs:156-162` `request-create` | 一致 | — | P2 | — |
| 44 | Sidebar 外壳 | 新建场景 Plus（`Sidebar.tsx:634`） | `ui/sidebar.rs:531-532` 在 scenarios_list 头部 | 有差异 | Web 在 apis 视图顶部即有新建场景入口；GPUI 仅在场景视图 | P2 | 按 Web 位置补入口或确认 IA 取舍 |
| 45 | Sidebar 外壳 | 新建套件 Layers（`Sidebar.tsx:641`） | `ui/sidebar.rs:533-534`（scenarios_list）/ `556-557`（suites_list） | 有差异 | Web 在 apis 顶部提供 Layers 新建套件；GPUI 位于场景/套件视图 | P2 | 同上 |
| 46 | Sidebar 外壳 | 历史清空按钮 → ConfirmDialog（`Sidebar.tsx:651,1335`） | `ui/sidebar.rs:634-635` `Intent::ClearHistory`；确认框 `confirm-danger-clear-history`（`ui/modals.rs:1534`） | 一致 | — | P2 | — |
| 47 | Sidebar 外壳 | apis 空态 Plus（`Sidebar.tsx:670`） | `ui/sidebar.rs:154-162` 头部按钮常驻；空态提示需核对 | 部分 | 空态内是否含直接新建按钮未对齐 | P2 | 空态补一键新建 |
| 48 | Sidebar 外壳 | scenarios 空态 Plus（`Sidebar.tsx:817`） | `ui/sidebar.rs:520` `empty_state("暂无场景", ...)` 无按钮 | 缺失 | 空态缺一键新建场景按钮 | P2 | 空态补 Plus |
| 49 | Sidebar 外壳 | 侧栏底部 runtimeLabel + 用例数徽标（`Sidebar.tsx:1360-1368`） | `ui/sidebar.rs:95-114` 静态版本/状态/用例数 | 一致 | — | P2 | — |

## D. APIs 树、行操作、拖拽与右键菜单

| # | 区域 | Web 入口/操作（附源码文件:行） | GPUI 现状（附文件:行） | 判定：一致 / 缺失 / 部分 / 有差异 | 具体差异 | 严重度 P0/P1/P2 | 修复建议 |
|---|---|---|---|---|---|---|---|
| 50 | APIs 树 | 集合根 drop zone + insertHint 行间插入线（`Sidebar.tsx:681-690`, `TreeRows.tsx:155-190`） | `ui/sidebar.rs:287-292` `BeginDrag`/`DropOn` 仅目标高亮，无行间 before/after 提示 | 部分 | 缺基于鼠标上下半区的行间插入顺序控制与视觉线 | P1 | 按 Web `insertHint` 计算 before/after 并绘制插入线 |
| 51 | APIs 树 | 集合头折叠/展开 + 数量徽标 + 鉴权锁图标（`Sidebar.tsx:693-722`） | `ui/sidebar.rs:190-220` 单击 `toggle-expand` + badge + 锁图标 | 一致 | — | P2 | — |
| 52 | APIs 树 | 集合头内联重命名（双击 `InlineRenameInput` → commitEditing）（`Sidebar.tsx:707,718`） | `ui/sidebar.rs:205-220` 双击打开 `collection-rename` 模态框 | 有差异 | Web 为树内内联输入；GPUI 为模态弹窗 | P1 | 改为树内 `InlineRenameInput` |
| 53 | APIs 树 | 集合头 hover 新建请求 Plus（`Sidebar.tsx:732`） | `ui/sidebar.rs:223-230` hover-only 24px Plus | 一致 | — | P2 | — |
| 54 | APIs 树 | 集合头 hover 新建子文件夹 FolderTree（`Sidebar.tsx:735`） | `ui/sidebar.rs:231-238` hover-only FolderTree | 一致 | — | P2 | — |
| 55 | APIs 树 | 集合头 hover 集合鉴权 Lock（`Sidebar.tsx:742`） | `ui/sidebar.rs:240-257` hover-only Lock → `collection-auth` | 一致 | — | P2 | — |
| 56 | APIs 树 | 集合头 hover 删除集合 Trash2（`Sidebar.tsx:745`） | `ui/sidebar.rs:258-266` hover-only Trash → `confirm-delete-collection` | 一致 | — | P2 | — |
| 57 | APIs 树 | NewFolderRow 内联命名（`TreeRows.tsx:92`, `Sidebar.tsx:755`） | `ui/modals.rs` `collection-folder-create` 模态输入 | 有差异 | Web 树内内联输入；GPUI 模态 | P1 | 改树内内联行 |
| 58 | APIs 树 | 文件夹行折叠、cookie 路径拼接缩进 `8+depth*14`（`TreeRows.tsx:263-270`） | `ui/sidebar.rs:340-366` `22+(depth-1)*12` 缩进 + 折叠 | 有差异 | 缩进步长与起点不同 | P2 | 对齐 8+depth*14 |
| 59 | APIs 树 | 文件夹行双击重命名（`TreeRows.tsx:314,317`） | 无双击文件夹重命名（仅右键菜单 `folder-rename` 模态） | 部分 | 缺双击直接触发 | P1 | 双击触发树内重命名 |
| 60 | APIs 树 | 文件夹行 hover 新建子文件夹 FolderPlus 16px（`TreeRows.tsx:325-337`） | 无文件夹行 hover 新建子文件夹按钮 | 缺失 | 仅集合头与右键菜单有入口 | P1 | 文件夹行补 hover 16px FolderPlus |
| 61 | APIs 树 | 请求行点击打开（`TreeRows.tsx:185`） | `ui/sidebar.rs:441-444` `SelectRequest` | 一致 | — | P2 | — |
| 62 | APIs 树 | 请求行双击/长按内联重命名（`TreeRows.tsx:191,201-202`, `Sidebar.tsx:1630`） | 无内联重命名，仅右键 `request-rename` 模态（`ui/context_menu.rs:229-234`） | 有差异 | 交互形态不同 | P1 | 请求行补内联重命名 |
| 63 | APIs 树 | 请求行 hover 复制 Copy（`TreeRows.tsx:213-222`） | 无请求行 hover 复制；右键菜单有“复制接口”（`ui/context_menu.rs:232`） | 部分 | hover 直达入口缺失 | P2 | 补 hover Copy 按钮 |
| 64 | APIs 树 | 请求行 hover 删除 Trash2（`TreeRows.tsx:225-235`） | 无请求行 hover 删除；右键菜单有“移入回收站”（`ui/context_menu.rs:233`） | 部分 | hover 直达入口缺失 | P2 | 补 hover Trash 按钮 |
| 65 | APIs 树 | 请求行用例数 `wb-mini-badge`（`TreeRows.tsx:208-211`） | `ui/sidebar.rs:421-428` 显示文档 status 徽标，无用例数徽标 | 有差异 | 徽标语义不同：Web 显示用例数，GPUI 显示 doc.status | P1 | 按 Web 显示用例计数徽标 |
| 66 | APIs 树 | 请求行多选 checkbox + 批量编辑入口（`Sidebar.tsx:171`） | `ui/sidebar.rs:171-173` 多选 checkbox + `bulk-edit` | 有差异 | Web 批量编辑支持方法与分组等；GPUI 弹窗仅批量改方法（`ui/modals.rs:1503`） | P1 | 对齐批量编辑字段集合 |
| 67 | APIs 树 | 文件夹/请求拖拽 `draggable`，`dropEffect=move`，`clearDrag`（`TreeRows.tsx:134,269-290`） | `BeginDrag` / `DropOn` 意图（`ui/sidebar.rs:287,453`） | 部分 | 缺少拖拽态透明度、行间位置和 `canDropIntoFolder` 防环校验可视反馈 | P1 | 补 drag 视觉与防环提示 |
| 68 | APIs 树 | 右键菜单：重命名（`Sidebar.tsx:1220`） | `ui/context_menu.rs:229` / `238` / `285` 分别对应 request/folder/collection | 有差异 | Web 就地内联重命名；GPUI 打开命名弹窗 | P1 | 右键重命名改为树内内联 |
| 69 | APIs 树 | 右键菜单：New subfolder（仅 folder）（`Sidebar.tsx:1233`） | `ui/context_menu.rs:240-244` | 有差异 | GPUI 弹窗命名而非内联行 | P1 | 对齐内联新建 |
| 70 | APIs 树 | 右键菜单：Delete folder（仅 folder）（`Sidebar.tsx:1242`） | `ui/context_menu.rs:242-244` → `confirm-delete-folder` | 一致 | — | P2 | — |
| 71 | APIs 树 | 右键菜单：根目录 / 每文件夹路径移动项 + 当前路径 ✓（`Sidebar.tsx:1264,1275`） | `ui/context_menu.rs:251-259` 根目录与每路径 + `folder_paths`（`343-368`） | 部分 | 未确认当前路径 ✓ 标记；Web 有“无其他文件夹”空提示 | P2 | 补当前位置 ✓ 与空提示 |
| 72 | APIs 树 | 右键菜单遮罩点击/右键关闭（`Sidebar.tsx:1207-1210`） | `ui/context_menu.rs:297-330` 遮罩左右键 + `CloseContextMenu` | 一致 | — | P2 | — |
| 73 | APIs 树 | 删除集合 / 删除文件夹 / 清空历史 3 个 ConfirmDialog（`Sidebar.tsx:1299,1315,1335`） | `confirm-delete-collection` / `confirm-delete-folder` / `confirm-danger-clear-history`（`ui/modals.rs:1532-1536`） | 一致 | — | P2 | — |
| 74 | APIs 树 | CollectionAuthModal 集合鉴权（`Sidebar.tsx:1348`, `CollectionAuthModal.tsx:48-148`） | `collection-auth` 弹窗（`ui/modals.rs:451-470`） | 部分 | Web 4 种 auth type + Key/Value/Location + Done；GPUI 需核对字段完整度 | P1 | 对齐 Web CollectionAuthModal 全字段 |

## E. 其他侧视图列表（用例/场景/套件/模型/文档/历史）

| # | 区域 | Web 入口/操作（附源码文件:行） | GPUI 现状（附文件:行） | 判定：一致 / 缺失 / 部分 / 有差异 | 具体差异 | 严重度 P0/P1/P2 | 修复建议 |
|---|---|---|---|---|---|---|---|
| 75 | 用例视图列表 | 用例行点击打开（`CasePanel.tsx:158`） | `ui/sidebar.rs:491-503` `cases_list` 行 → `CaseOp open` | 一致 | 但仅为简洁列表，见下方详情视图差异 | P2 | — |
| 76 | 用例视图列表 | 分组筛选按钮 全部 + 各分组 / 搜索框（`CasePanel.tsx:73-99`） | 无（`ui/sidebar.rs:477-513`） | 缺失 | GPUI 侧栏用例列表无分组筛选与搜索 | P0 | 补齐用例视图分组筛选与搜索 |
| 77 | 用例视图列表 | 批量运行 runnableIds（`CasePanel.tsx:105`） | `ui/side_pages.rs:455` 在套件视图提供“批量运行” | 部分 | 用例视图内缺批量运行按钮 | P0 | 用例视图顶部补批量运行 |
| 78 | 用例视图列表 | 快速新建 quickAdd / 按分组 addWith（`CasePanel.tsx:110,131`） | `ui/sidebar.rs:506-509` 仅一个“新建用例”按钮 | 部分 | 缺分组快捷新建 | P1 | 补 quickAdd 与分组菜单 |
| 79 | 用例视图列表 | 用例行内联编辑 expected / enabled（双击名称）（`CasePanel.tsx:177,211,226`） | 无行内编辑，需进 `case-edit` 弹窗（`ui/detail.rs:439`） | 有差异 | Web 表格内直接编辑；GPUI 弹窗编辑 | P0 | 用例视图改为 Web 同款表格含内联编辑 |
| 80 | 用例视图列表 | 行按钮 Sync case / Run / Open / Duplicate / Delete（`CasePanel.tsx:250-292`） | `ui/detail.rs:438-448` 运行/编辑/同步/删除，缺 Duplicate 与 Open 直达 | 部分 | 缺复制用例；详情面板与侧栏割裂 | P0 | 对齐 5 个行操作并提供用例详情表格 |
| 81 | 场景视图列表 | 场景行选择 + 步数（`Sidebar.tsx:835` / `ScenarioPanel.tsx`） | `ui/sidebar.rs:521-527` 行 → `ScenarioOp select` | 一致 | — | P2 | — |
| 82 | 场景视图列表 | 场景行 hover Play / Trash2（`Sidebar.tsx:835-920`） | 无行内 hover 运行/删除（`ui/sidebar.rs:521-527`） | 缺失 | 侧栏场景行无 hover 操作 | P1 | 补 hover 运行与删除 |
| 83 | 场景视图列表 | Suite 行 click + hover Play / Trash2（`Sidebar.tsx:835-920`） | `ui/sidebar.rs:546-552` 仅行点击选择，无 hover 操作 | 缺失 | 侧栏套件行无 hover 运行/删除 | P1 | 补 hover 运行与删除 |
| 84 | 场景视图列表 | Settings2 管理文档页 / Plus 新文档页（`Sidebar.tsx:944,951`） | `ui/sidebar.rs:603-606` `doc-manage` / `doc-new` | 一致 | — | P2 | — |
| 85 | 文档视图列表 | doc collection header / doc folder 折叠 / doc request 行 → setDetailTab("docs")（`Sidebar.tsx:999,1031,1061`） | `ui/sidebar.rs:593-599` 单一扁平 `docPages` 列表 → `DocOp select` | 有差异 | Web 按集合/文件夹/请求层级组织文档树；GPUI 为扁平 docPages 列表 | P1 | 按集合/文件夹层级重构文档视图 |
| 86 | 历史视图列表 | kind Select（all/api/case/scenario/benchmark）（`Sidebar.tsx:1102-1114`） | 无类型筛选（`ui/sidebar.rs:612-649`） | 缺失 | 历史列表缺 kind 下拉筛选 | P0 | 补 5 项 kind 筛选下拉 |
| 87 | 历史视图列表 | 历史行 → selectHistoryRun（`Sidebar.tsx:1129`） | `ui/sidebar.rs:619-628` → `HistoryOp get` | 一致 | — | P2 | — |
| 88 | 历史视图列表 | 刷新 retry loadHistory（`Sidebar.tsx:1172`） | `ui/sidebar.rs:632-633` `history-refresh` | 一致 | — | P2 | — |
| 89 | 历史视图列表 | 历史统计/“加载更多”（`HistoryRunList.tsx`） | `ui/sidebar.rs:639-647` `history-more` + 加密存储统计 | 一致 | GPUI 额外展示统计行 | P2 | — |
| 90 | 模型视图列表 | 模型行 + 新建模型（`ModelsPanel.tsx:264,279`） | `ui/sidebar.rs:569-581` `models_list` + `model-generate` | 一致 | — | P2 | — |
## F. RequestTabs 标签栏与请求编辑区

| # | 区域 | Web 入口/操作（附源码文件:行） | GPUI 现状（附文件:行） | 判定：一致 / 缺失 / 部分 / 有差异 | 具体差异 | 严重度 P0/P1/P2 | 修复建议 |
|---|---|---|---|---|---|---|---|
| 91 | 标签栏 | 单击激活 / 双击内联重命名（冻结标签禁用）（`RequestTabs.tsx:164-188,199-205`） | `ui/mod.rs:655-663` 单击 `SetActiveTab`、双击 `BeginTabRename`；`ui/mod.rs:644` 内联输入 | 部分 | 冻结标签（history/revision）未禁用双击重命名 | P1 | 在双击分支判断 `tab.kind` 冻结态 |
| 92 | 标签栏 | 内联重命名 Enter 提交 / Esc 取消 / 失焦提交（`RequestTabs.tsx:67-87`） | `ui/mod.rs:1255-1260` Enter/Blur `CommitTabRename`；`1439` Esc 取消 | 一致 | — | P2 | — |
| 93 | 标签栏 | 关闭 X（hover/active 显示）（`RequestTabs.tsx:224-236`） | `ui/mod.rs:665-678` active 或 group_hover 显示 16×16 关闭 | 一致 | — | P2 | — |
| 94 | 标签栏 | ＋ 新建请求（`RequestTabs.tsx:240-248`） | `ui/mod.rs:698-702` `tab-new` → `NewRequest` | 一致 | — | P2 | — |
| 95 | 标签栏 | 右键菜单：Close tab / Close other / Close left / Close right / Close all（`RequestTabs.tsx:265-295`） | `ui/context_menu.rs:266-280,159-171`, `ui/mod.rs:693-695` | 一致 | 5 项齐备且启用条件对齐 | P2 | — |
| 96 | 标签栏 | 右键菜单遮罩点击 / Escape 关闭（`RequestTabs.tsx:44-51,257-264`） | `ui/context_menu.rs:300-308`, `ui/mod.rs:1453` | 一致 | — | P2 | — |
| 97 | 标签栏 | 标签拖拽排序（`RequestTabs.tsx` drag handlers） | `ui/mod.rs:687-692` `BeginTabDrag` / `DropOnTab` | 部分 | 拖拽中视觉/插入指示需核对 | P2 | 补拖拽高亮 |
| 98 | 标签栏 | 右侧快捷键提示（`RequestTabs.tsx`） | `ui/mod.rs:703-707` 右侧提示标签 | 一致 | — | P2 | — |
| 99 | 请求行 | HTTP 方法 Select（GET/POST/PUT/PATCH/DELETE/HEAD/OPTIONS 7 项）（`RequestEditor.tsx:354`, `types.ts:1`） | `ui/editor.rs:348-354` `CycleMethod`（`ui/mod.rs:344` 循环 7 方法） | 有差异 | Web 为下拉 Select 直接选；GPUI 为点击循环切换 | P0 | 改为方法下拉菜单（7 项） |
| 100 | 请求行 | URL VariableInput + `{{` 自动补全 + handleUrlPaste 提取查询参数（`RequestEditor.tsx:368,308`） | `ui/editor.rs:356` `url_input`；`ui/mod.rs:1079-1127` `compute_var_menu` + `accept_var_completion` | 部分 | `{{` 补全仅绑定 `"url"` 输入框（`ui/mod.rs:1080`），Web VariableInput 在 Header/Body/Auth 等所有字段均支持 | P0 | 将变量补全绑定到所有 VariableInput 字段 |
| 101 | 请求行 | Send / Cancel（`RequestEditor.tsx:401`，ws/mqtt 隐藏） | `ui/editor.rs:304-312` `editor-cancel` / `editor-send` (`hide_http_actions`) | 一致 | — | P2 | — |
| 102 | 请求行 | Send 拆分菜单开关（`RequestEditor.tsx:418`） | `ui/editor.rs:313-314` `editor-send-toggle` | 一致 | — | P2 | — |
| 103 | 请求行 | 菜单项 Send（响应写历史并在响应区查看）（`RequestEditor.tsx:441`） | `ui/editor.rs:330` “发送” → `SendCurrent` | 一致 | — | P2 | — |
| 104 | 请求行 | 菜单项 Send and Download（`RequestEditor.tsx:457`） | `ui/editor.rs:331` “发送并下载” → `SendCurrentDownload` | 一致 | — | P2 | — |
| 105 | 请求行 | 菜单遮罩关闭（`RequestEditor.tsx:435`） | `ui/editor.rs:335` `modal_shadow(menu)` + 点击关闭 | 一致 | — | P2 | — |
| 106 | 请求行 | Save 按钮（readOnly/case 隐藏）（`RequestEditor.tsx:480`） | `ui/editor.rs:364-365` `editor-save` “保存”/“只读冻结” | 有差异 | GPUI 显示禁用文案“只读冻结”而非隐藏 | P2 | 冻结时隐藏或按 Web 保持禁用提示 |
| 107 | 请求行 | Share2 Copy link（`RequestEditor.tsx:485`） | `ui/editor.rs:366` `editor-copy-link` Share2 复制脱敏 URL | 一致 | — | P2 | — |
| 108 | 解析行 | 请求名称输入（`RequestEditor.tsx:503`） | `ui/editor.rs:373` `draft.name` | 一致 | — | P2 | — |
| 109 | 解析行 | 协议段 HTTP/WS/TCP/MQTT/SOAP（`RequestEditor.tsx:526,535,544,553,562`） | `ui/editor.rs:384-393` `PROTOCOLS` 5 项段控 | 一致 | — | P2 | — |
| 110 | 解析行 | SSE chip `cycleStreamMode`（auto/on/off；tcp/mqtt/soap 隐藏）（`RequestEditor.tsx:573`） | `ui/editor.rs:395-411` SSE 循环芯片，同样按协议隐藏 | 一致 | — | P2 | — |
| 111 | 解析行 | 未解析变量警告 + TLS 状态（`RequestEditor.tsx`） | `ui/editor.rs:412-434` 只读徽标 + 未解析变量徽标 + TLS/timeout 文本 + 协议面板开关 | 一致 | GPUI 额外提供协议面板开关 | P2 | — |
| 112 | 编辑子标签 | 8 个标签与 badge：Params/Heders(启用数)/Body/Auth/Pre-request Script/Tests 后置脚本/Assertions(数)/Settings（`RequestEditor.tsx:287-300,600`） | `ui/editor.rs:461-485` 8 标签 + `tab_badge`；Body 按协议隐藏 | 一致 | badge 口径需核对：GPUI 是否按“启用项计数”而非总行数 | P2 | 对齐 enabled 过滤计数 |
| 113 | Params | KeyValueTable query + Bulk edit（`RequestEditor.tsx:659`, `KeyValueTable.tsx:90`） | `ui/editor.rs:600` `kv_table("query", Some("bulk-query"))` | 一致 | — | P2 | — |
| 114 | Headers | KeyValueTable headers（`RequestEditor.tsx:681`） | `ui/editor.rs:605` `kv_table("headers", None)` | 有差异 | Web Headers 也有 Bulk edit；GPUI 传 `None` 禁用批量编辑 | P1 | Headers 传入 bulk modal 支持 |
| 115 | KV 行操作 | enabled checkbox / Key / Value VariableInput / secret checkbox / 隐私策略 Auto·Shared / 行删除 / 尾部占位新增行（`KeyValueTable.tsx:123-202,50`） | `ui/editor.rs:149-269` 同样的列、私密展示、删除与占位新增行 | 部分 | GPUI 私密列显示“仅本机/共享/自动”文本，但缺 Auto/Shared 切换控件本身 | P0 | 补每行隐私策略 Auto/Shared 切换 |
| 116 | KV 表 | 无右键菜单（Web 无） | 无右键菜单（`ui/editor.rs`） | 一致 | — | P2 | — |
| 117 | Body | 7 种 body 模式按钮（`BodyEditor.tsx:59`, `shared.ts:22-30`） | `ui/editor.rs:631-633` `BODY_TYPES` 7 项 | 一致 | — | P2 | — |
| 118 | Body | Format JSON chip（`BodyEditor.tsx:96`） | `ui/editor.rs:641` “JSON 模板” → `ApplyTemplate("json")` | 有差异 | Web 格式化现有 JSON；GPUI 插入模板，行为不同 | P1 | 区分“格式化”与“模板”两个动作 |
| 119 | Body | Raw Content-Type VariableInput（`BodyEditor.tsx:116`） | 无独立 Content-Type 输入（`ui/editor.rs:628-699`） | 缺失 | Raw 模式无法自定义 Content-Type | P1 | 补 `body.contentType` 输入 |
| 120 | Body | JSON/Raw body 变量输入（`BodyEditor.tsx:128`） | `ui/editor.rs:638` `area_box("body.content", 180)` | 部分 | 缺 `{{` 变量补全 | P0 | 补 Body 变量补全 |
| 121 | Body | formUrlEncoded KeyValueTable（`BodyEditor.tsx:148`） | `ui/editor.rs:651-671` 逐行 key/value + 新增/删除 | 有差异 | 缺 enabled checkbox、私密标记、批量编辑 | P1 | 复用 `kv_table` 渲染 formUrlEncoded |
| 122 | Body | FormDataEditor（`BodyEditor.tsx:159`） | `ui/editor.rs:651-671` 同 formUrlEncoded 简化行 | 部分 | 缺文件类型/文件上传字段 | P1 | 补 form-data 文件项类型 |
| 123 | Body | BinaryEditor（`BodyEditor.tsx:168`） | `ui/editor.rs:683` `body.binaryPath` 文本输入 | 部分 | 缺文件选择器 | P1 | 补本地文件选择按钮 |
| 124 | Body | GraphQL Fetch schema 按钮（`BodyEditor.tsx:179`） | 无（`ui/editor.rs:676-679` 仅 Query/Variables + 模板） | 缺失 | GraphQL schema 拉取能力缺失 | P1 | 补 Fetch schema 按钮与内省流程 |
| 125 | Body | GraphQL Query / Variables（`BodyEditor.tsx:195,253`） | `ui/editor.rs:676-678` `body.query` / `body.variables` | 一致 | — | P2 | — |
| 126 | Auth | 8 种 auth type Select：none/inherit/bearer/basic/apiKey/oauth2/awsSigV4/mtls（`RequestEditor.tsx:714-736`） | `ui/editor.rs:703-705` `AUTH_TYPES` 仅 6 项，缺 `awsSigV4`、`mtls` | 缺失 | 缺 AWS Signature V4 与 mTLS 两种鉴权及对应面板 | P0 | 补 `AUTH_TYPES` 两项与 `AwsSigV4Panel`/`MtlsPanel` 全字段 |
| 127 | Auth | Bearer Token + JWT inspector 卡片（`RequestEditor.tsx:743,776`） | `ui/editor.rs:710` Token 输入；无 JWT 解析卡片 | 部分 | 缺 JWT 解码/过期提示 | P1 | 补 JWT inspector |
| 128 | Auth | Basic Username/Password（`RequestEditor.tsx:810,822`） | `ui/editor.rs:713-714` 同 2 字段 | 一致 | — | P2 | — |
| 129 | Auth | apiKey Key/Value/Location（Header/Query）（`RequestEditor.tsx:840,851,861,867-868`） | `ui/editor.rs:717-718` 仅 Key/Value，缺 Location 选择 | 缺失 | API Key 位置无法在 Header/Query 间选择 | P0 | 补 `auth.location` 段控 |
| 130 | Auth | OAuth2Panel：Grant 4 / Client auth 2 / Auth URL/Token URL/Client ID/Secret/Scope/Audience/Redirect URI/Token prefix/Username/Password / PKCE / Get token / Exchange code / Authorization code（`requestEditor/authPanels.tsx:140-239`） | `ui/editor.rs:723-732` 3 Grant + Token URL/Client ID/Secret/Scope，其余字段与按钮全缺 | 缺失 | OAuth2 配置与取 token 流程大幅简化 | P0 | 按 `OAuth2Panel` 补齐字段、PKCE、client auth、Get token/授权码流程 |
| 131 | Auth | AwsSigV4Panel：Access Key/Secret/Session/Region/Service/Expires/Presigned URL/UNSIGNED-PAYLOAD（`requestEditor/authPanels.tsx:269-306`） | 无（`ui/editor.rs:29-32`） | 缺失 | 整面板缺失 | P0 | 补 AwsSigV4Panel |
| 132 | Auth | MtlsPanel：cert/key/CA 文件选择 + PEM ×3 + Passphrase + Min TLS + Server name + PKCS#12 Base64（`requestEditor/authPanels.tsx:342-389`） | 无（`ui/editor.rs:29-32`） | 缺失 | 整面板缺失 | P0 | 补 MtlsPanel |
| 133 | Pre-request Script | Tab 插 2 空格 / Clear script / Insert Sample / Script library 选择 / Save to script library / helpers 折叠搜索插入（`ScriptEditor.tsx:74-223`） | `ui/editor.rs:746-758` 仅 “插入脚本模板” → `code-template` + 纯文本域 | 缺失 | 脚本编辑器全部辅助交互缺失（library/sample/clear/Tab/helper） | P0 | 按 `ScriptEditor` 实现完整脚本编辑器 |
| 134 | Tests / 后置脚本 | 同上 `ScriptEditor` 全套控件（`ScriptEditor.tsx`） | `ui/editor.rs:759-771` 同 PreScript：仅模板按钮 + 文本域 | 缺失 | 同上 | P0 | 复用完整 ScriptEditor |
| 135 | Assertions | Add Assertion + 4 快捷芯片（Status 200 / 2xx / Latency<1s / Returns JSON）+ 响应示例 Select + Generate from response（`AssertionEditor.tsx:97-124`） | `ui/editor.rs:796-799` 3 快捷芯片 `status == 200` / `responseTime < 500` / `jsonpath $.id != null` | 部分 | 芯片集合与表达式语法不同；缺响应示例 Select 与 Generate from response | P0 | 对齐 4 快捷芯片与结构化断言字段 |
| 136 | Assertions | 每行 enabled / name / delete + Source 5 选（Status/JSON Body/Header/Raw Text/Latency）+ Path + Operator 9 选 + Value（`AssertionEditor.tsx:153-242`） | `ui/editor.rs:772-800` 仅 enabled + 单个 expression 文本框 + delete | 缺失 | 无结构化断言编辑器（source/path/operator/value/name） | P0 | 按 `AssertionEditor` 实现结构化断言行 |
| 137 | Settings（请求） | Description / Folder / HTTP version 段（Auto/1.1/2/3）/ SSE stream mode 段 / Eye 显示变量值 / Manage environments（`requestEditor/SettingsPanel.tsx:44-132`） | `ui/editor.rs:801-832` timeout / 跟随重定向 / 校验 TLS / Cookie / proxy / HTTP version；无 Description/Folder/SSE 段/显示变量值/环境管理；额外有 AI 与协议面板 | 部分 | 请求设置字段集合差异明显（两边各有独有项） | P0 | 以 Web 为基线补齐缺失 4 组控件，保留桌面额外项 |
| 138 | 变量补全下拉 | `{{` 触发 portalled listbox；ArrowDown/Up/Enter/Tab/Escape；option hover/mousedown 提交；点击外部/blur 关闭（`VariableInput.tsx:153,186,199-219,240,246,258-266`） | `ui/editor.rs:52-100` `variable_menu` + `ui/mod.rs:1079-1165` 键盘/提交/关闭；仅挂 URL 输入 | 部分 | 下拉交互本身对齐，但适用范围仅 URL，未覆盖所有 VariableInput | P0 | 扩展 `variable_menu` 至所有变量输入框 |
| 139 | BulkEditModal | Cancel / Copy / OK / 格式 3 项（Key-Value/Raw-JSON/With description）/ Clear / textarea / Naming style 5 选 / Apply mode 2 选（`BulkEditModal.tsx:154-296`） | `ui/modals.rs:1503` `bulk_query_body` 仅查询串粘贴；`bulk-edit` 弹窗仅批量改方法 | 缺失 | Web 三元批量编辑（KV/JSON/描述+命名风格+替换/追加）缺失 | P0 | 按 `BulkEditModal` 重建批量编辑弹窗 |
| 140 | CollectionAuthModal | Auth Type 4 选 / Token / Username / Password / API Key 名·值·位置 / Done（`CollectionAuthModal.tsx:48-148`） | `ui/modals.rs:451-470` `collection_auth_body` | 部分 | 需核对 auth type 4 项与 API Key 位置字段是否齐备 | P1 | 逐字段对齐 Web |

## G. ResponseViewer 与全部响应子标签

| # | 区域 | Web 入口/操作（附源码文件:行） | GPUI 现状（附文件:行） | 判定：一致 / 缺失 / 部分 / 有差异 | 具体差异 | 严重度 P0/P1/P2 | 修复建议 |
|---|---|---|---|---|---|---|---|
| 141 | Response 标签行 | 11 个标签 + badge：Body / SSE·Timeline(帧数, 流中脉冲) / Timing / Raw / Headers(数) / Cookies(set-cookie 数) / Tests / Script Logs(数) / Assertions(数) / Validate(数) / Code（`ResponseViewer.tsx:295-328,346`） | `state.rs:149-164` `ResponseTab::ALL` 11 项同序同文案 + `ui/response.rs:94-115` badge；`ui/mod.rs:722-748` 38px 标签行 | 一致 | 标签集合、顺序、badge 与激活下划线已对齐 | P2 | — |
| 142 | Response 标签行 | 横向滚轮滚动（`ResponseViewer.tsx:328`） | `.scroll_x()`（`ui/response.rs:106`） | 一致 | — | P2 | — |
| 143 | Response 头操作 | Save response body chip / timing-jump chip / 大小显示（`ResponseViewer.tsx:371-391`） | `ui/response.rs:197-215` 复制/下载 + `content type` + 大小；无 timing-jump | 部分 | 缺“跳到耗时标签”快捷入口 | P2 | 补 timing-jump 芯片 |
| 144 | Response 横幅 | 未解析变量 / 响应截断 / 下载成功+Dismiss / 下载失败+Dismiss / 发送错误+Retry（`ResponseViewer.tsx:396-476`） | `ui/response.rs:235-244` 仅未解析变量横幅；`ui/mod.rs:810-812` 错误 Banner + X，无 Retry | 部分 | 缺截断/下载结果/Dismiss/Retry 横幅 | P1 | 补齐 5 类横幅与动作 |
| 145 | Body 工具条 | Pretty/Raw/Tree 段（仅 JSON/XML）+ kind badge + size + Find 开关 + Copy（`ResponseViewer.tsx:791-826`） | `ui/response.rs:197-218` Pretty/Tree/Raw chips + Find 常驻输入 + 匹配计数 + 内容类型 + 复制 + 下载 | 有差异 | Find 常驻而非开关；额外下载按钮；按钮风格 chip vs segment；缺 XML 条件限制 | P2 | 按 Web 调整 Find 开关与分段样式 |
| 146 | Body Find 栏 | 输入 / 匹配状态 / `Aa` 区分大小写 / Prev / Next / `L{line}:{column}` 摘要 / 截断说明（`ResponseViewer.tsx:827-885`） | `ui/response.rs:219-224` 仅简单输入 + `{count} 处匹配` | 缺失 | 缺大小写开关、上下一个、行列定位与截断提示 | P1 | 实现 Web Find 栏全套 |
| 147 | Truncated JSON | View full text（`ResponseViewer.tsx:895`） | 无对应交互（`ui/response.rs:235-300`） | 缺失 | 截断响应无法查看完整文本 | P1 | 补 View full text 按钮 |
| 148 | XML Tree | XPath filter / clear / status / copy-path 结果（`ResponseViewer.tsx:905-957`） | `ui/response.rs` Tree 视图仅 JSON 树，未见 XPath 过滤 | 缺失 | XML 树与 XPath 过滤缺失 | P1 | 补 XML Tree + XPath |
| 149 | JSON Tree | JSONPath filter / clear / status / Matches only / Expand all / copy-path / JsonTree 节点（`ResponseViewer.tsx:964-1026`, `JsonTree.tsx:74-115`） | 树视图见 `ui/response.rs:300-430`，需核对过滤与展开控制完整度 | 部分 | 若缺 JSONPath 过滤、Matches only、Expand all、Copy path 则按此补齐 | P1 | 完整对齐 JSON Tree 工具栏与节点 Copy path |
| 150 | VirtualCodeView | 滚动窗口取段 + 虚拟高亮行（`VirtualCodeView.tsx:136-163`） | GPUI 静态文本视图，无虚拟化窗口 | 缺失 | 大响应无虚拟滚动，长文本性能/体验有差异 | P1 | 在 GPUI 实现窗口化响应渲染 |
| 151 | ImagePreviewPane | 图片响应预览（`ResponseViewer.tsx:777-782`, `ResponseParts.tsx:225-230`） | 未见图片预览分支（`ui/response.rs`） | 缺失 | 图片类型响应只按文本显示 | P1 | 补图片预览 + 缩放 + Copy base64 |
| 152 | SSE 子标签 | 状态栏 + 错误横幅 + 4 子标签 Auto merge / Timeline{count} / Raw events / Merge rules（`SseViewer.tsx:102-156`） | `ui/response.rs:430-456` `sse_tab` 无交互控件，仅文本展示 | 缺失 | SSE 4 子标签与合并规则配置完全缺失 | P0 | 按 `SseViewer` 实现 4 子标签与交互 |
| 153 | SSE Merged | reasoning 折叠 + Copy merged text（`SseViewer.tsx:163-212`） | 无 | 缺失 | — | P1 | 随 SSE 子标签补齐 |
| 154 | SSE Timeline | filter 输入 / 事件行展开 / Raw copy（`SseViewer.tsx:220-281`） | 无 | 缺失 | — | P1 | 随 SSE 子标签补齐 |
| 155 | SSE Raw events | Copy all（`SseViewer.tsx:293-296`） | 无 | 缺失 | — | P2 | 随 SSE 子标签补齐 |
| 156 | SSE Merge rules | 4-mode 段 + JSONPath path / 6 快捷 chips / reasoning path（`SseViewer.tsx:313-366`） | 无 | 缺失 | — | P1 | 随 SSE 子标签补齐 |
| 157 | Timing | 4 摘要卡 + waterfall tooltip + 计时表 + 图例（`ResponseParts.tsx:250-316`） | `ui/response.rs:458-497` `timing_tab` 静态阶段列表 | 部分 | 缺卡片、瀑布条、tooltip 与图例 | P1 | 按 `TimingView` 实现瀑布视图 |
| 158 | Raw | Request/Response 段 + Copy message（`ResponseParts.tsx:345-355`） | `ui/response.rs:499-524` `raw_tab` 两个复制按钮 | 部分 | 缺 Request/Response 分段切换 | P1 | 补分段切换 |
| 159 | Headers | 逐 header Copy（`ResponseViewer.tsx`） | `ui/response.rs:526-545` 逐 header 复制 | 一致 | — | P2 | — |
| 160 | Cookies | Refresh / Clear jar（`ResponseParts.tsx:131-143`） | `ui/response.rs:547-578` Clear jar + Refresh jar | 一致 | — | P2 | — |
| 161 | Tests | 脚本测试 + 断言结果（`ResponseViewer.tsx`） | `ui/response.rs:580-604` `tests_tab` 静态列表 | 一致 | — | P2 | — |
| 162 | Script Logs | 日志列表 / 数量 badge（`ResponseViewer.tsx`） | `ui/response.rs:606-624` 全部/仅本次响应 chips + Clear logs | 有差异 | GPUI 额外筛选与清空；无日志级别着色核对 | P2 | 对齐日志展示细节 |
| 163 | Assertions | 断言结果列表（`ResponseViewer.tsx`） | `ui/response.rs:626-650` `assertions_tab` 静态列表 | 一致 | — | P2 | — |
| 164 | Validate | 校验结果列表（`ResponseViewer.tsx`） | `ui/response.rs:652-677` `validate_tab` 静态列表 | 一致 | — | P2 | — |
| 165 | Code | 10 内置语言 + 自定义模板 Select / Manage templates → CodeTemplateModal / Reset to generated / Copy / 可编辑代码 textarea（`ResponseViewer.tsx:495-569`） | `ui/response.rs:771-786` `curl_tab` 仅 Copy cURL + Download script | 缺失 | 10 语言代码生成、模板管理、编辑预览全缺，仅 cURL | P0 | 按 Web Code tab 实现多语言生成与模板管理 |
| 166 | Response 右键菜单 | Web 无响应区右键菜单 | GPUI 无 | 一致 | — | P2 | — |
## H. 详情区（DetailTab 8 项）与侧视图内容

| # | 区域 | Web 入口/操作（附源码文件:行） | GPUI 现状（附文件:行） | 判定：一致 / 缺失 / 部分 / 有差异 | 具体差异 | 严重度 P0/P1/P2 | 修复建议 |
|---|---|---|---|---|---|---|---|
| 167 | 详情标签行 | 8 详情标签 + Cases caseCount 徽标，冻结时仅 4 个 READONLY_TABS（`RequestDetail.tsx:308-322`） | `ui/mod.rs:722-748` 8 标签 + Cases 徽标 + 14px 图标 + 左右/上下分栏 2 按钮 | 部分 | 冻结标签未过滤为 4 个只读页签 | P1 | 按 `READONLY_TABS` 过滤冻结标签 |
| 168 | 详情标签行 | 左右分栏 ◫ / 上下分栏 ⊟ 切换 + 可拖拽分隔条 25–75%（`RequestDetail.tsx:99-104,325-342`） | `ui/mod.rs:743-744,763-800` 2 按钮 + `h_resizable`/`v_resizable`，ratio clamp 0.2–0.8 | 有差异 | 拖拽范围 0.2–0.8 与 Web 25–75% 不同 | P2 | clamp 调整为 0.25–0.75 |
| 169 | 详情区 | case 内联重命名 + stale Sync case 芯片（`RequestDetail.tsx:155-172`） | `ui/detail.rs:376-479` 用例列表，无内联重命名与 stale 提示 | 部分 | 详情用例视图缺 stale 检测与内联重命名 | P0 | 对齐 Web 用例详情视图 |
| 170 | 详情区 | Save response example / Save case（`RequestDetail.tsx:190-204`） | 未见对应按钮（`ui/detail.rs:376-479`） | 缺失 | 无法把响应保存为用例示例 | P1 | 补两个保存动作 |
| 171 | 详情区 | 4 个 case 标签 debug/history/revisions/benchmark（`RequestDetail.tsx:219-230`） | `ui/detail.rs:376-479` 单列表，无 4 标签 | 缺失 | 用例详情缺子标签结构 | P0 | 按 Web 实现 4 子标签 |
| 172 | 用例详情视图 | 分组/搜索筛选 + 表格列（name/expected/enabled/lastRun）+ 行操作 5 项（`CasePanel.tsx:73-292`） | `ui/detail.rs:376-479` 简化卡片列表 + 运行/编辑/同步/删除，无筛选/内联编辑/复制 | 部分 | 与 Web `CasePanel` 表格形态与交互差距大（Owner 点名“用例视图”） | P0 | 以 `CasePanel.tsx` 为模板重写用例视图 |
| 173 | 场景详情视图 | StepRow 40+ 控件：启用/上移/下移/删除/编辑、循环 repeatOver/itemVar/indexVar、条件 conditionVar/op/value、DB 模式/maxRows/extracts/asserts、提取规则与断言（`ScenarioPanel.tsx:59-300` 等） | `ui/side_pages.rs:47-405` 场景页有运行、添加步骤、数据集、报告；步骤通过 `step-edit` 弹窗配置（`ui/modals.rs` `step_edit_body`） | 有差异 | Web 步骤行内直接配置全部字段；GPUI 集中在弹窗，且需核对循环/条件/DB/提取/断言字段齐备度 | P1 | 按 StepRow 字段清单核对 `step-edit` 弹窗并补行内控制 |
| 174 | 场景详情视图 | 定时运行 / 停止定时 / scheduleInterval（`ScenarioPanel.tsx:832-860`） | 未见定时调度按钮（`ui/side_pages.rs:47-405`） | 缺失 | 场景定时执行功能缺失 | P1 | 补定时运行控件与状态 |
| 175 | 场景详情视图 | 数据集 CSV 编辑 / 清除 / 注入变量（`ScenarioPanel.tsx:884-930`） | `ui/side_pages.rs:118-155` 添加/编辑/停用数据集 + `dataset-edit` 弹窗 | 一致 | — | P2 | — |
| 176 | 场景详情视图 | McpExposePanel / MCP 暴露配置（`McpExposePanel.tsx`） | `ui/protocols.rs:786` `mcp_panel` 仅客户端连接/工具调用 | 缺失 | 场景/服务暴露为 MCP 的能力缺失 | P2 | 按 Web 补 MCP 暴露面板 |
| 177 | 套件详情视图 | 套件名/描述/运行/添加成员/移除成员/成员打开/成员筛选（`SuitePanel.tsx:44-147`） | `ui/side_pages.rs:436-595` 套件页 + `suite-run`/`suite-create-page` | 部分 | 需核对成员添加/移除/打开直达按钮是否齐备 | P1 | 按 `SuitePanel` 补齐成员管理 |
| 178 | 模型详情视图 | 模型列表/绑定 request/response、Create/Save/Validate/Generate from example/Delete（`ModelsPanel.tsx:86-405`） | `ui/side_pages.rs:596-652` 模型页 + `model-create-page`/`model-export`；`model-generate`/`confirm-delete-model` 弹窗 | 部分 | 校验、示例生成与绑定请求/响应字段需逐项核对 | P1 | 对照 `ModelsPanel` 补齐 |
| 179 | 文档详情视图 | ApiDocView：参数 meta（type/required/description）、响应示例参数增删、DocStatus/Owner、保存为用例、编辑描述/取消/提交（`ApiDocView.tsx:264-540`） | `ui/side_pages.rs:657-703` + `ui/detail.rs:94-121` 简易 Markdown 文档页 + `code-template` | 缺失 | Web 结构化 API 文档编辑（参数元数据/响应示例/状态/负责人/存为用例）大幅缺失 | P0 | 按 `ApiDocView` 实现文档详情编辑 |
| 180 | 文档章节 | DocPagesModal：New Chapter / Load Built-in Skeleton / 章节侧栏 Move Up/Down/Delete / Edit·Preview / Title·Anchor slug·Group 3 按钮·Body markdown·Error Codes 行增删（`DocPagesModal.tsx:83-296`） | `docs-page` / `doc-create` / `docs-site` 弹窗（`ui/modals.rs:1520-1522`） | 部分 | 章节排序、内置骨架、错误码表、预览切换需逐项核对 | P1 | 按 `DocPagesModal` 补齐章节编辑能力 |
| 181 | 历史详情视图 | 6 子标签 Response/Request/Tests/Steps/Raw/Diff + baseline/target Select（`HistoryDetail.tsx:80,285,297,422-506`） | `ui/detail.rs:156-307` `history_diff_panel` + `history_page`：刷新/清空/重放/重放并发送/对比/删除；Diff 为专用对比面板 | 部分 | 缺 6 子标签切换；baseline/target 在 `history-compare` 弹窗而非详情内联 | P1 | 按 `HistoryDetail` 实现 6 子标签 |
| 182 | 修订详情视图 | 清空修订 / 打开修订标签 / 恢复修订（`RevisionList.tsx:59,81,113`） | `ui/detail.rs:308-375` 保存当前修订 + 比较/恢复/删除 | 部分 | 缺清空与打开独立修订冻结标签 | P1 | 补清空修订与修订标签打开 |
| 183 | 压测详情视图 | total / concurrency 输入 + 开始压测（`BenchmarkPanel.tsx:59-77`） | `ui/detail.rs:479-547` `bench-run` + 参数输入 | 一致 | — | P2 | — |
| 184 | Mock 详情视图 | Server/Preview 子标签、端口输入、Start/Stop/Refresh、复制 Mock URL、下载日志 JSON/CSV、示例选择、复制 body、规则列表（`MockPanel.tsx:101-363`） | `ui/detail.rs:548-752` `mock_page` + `mock-rule` 弹窗 + `mock-refresh`/`mock-stop` | 部分 | 需核对 Server/Preview、日志下载 JSON/CSV、示例选择 | P1 | 按 `MockPanel` 补齐 |

## I. 协议面板与独立协议弹窗

| # | 区域 | Web 入口/操作（附源码文件:行） | GPUI 现状（附文件:行） | 判定：一致 / 缺失 / 部分 / 有差异 | 具体差异 | 严重度 P0/P1/P2 | 修复建议 |
|---|---|---|---|---|---|---|---|
| 185 | 协议面板 | ProtocolBar：Back to edit / 协议段 / VariableInput URL + paste extraction（`ProtocolBar.tsx:64,75,87`） | `ui/editor.rs:275-434` 已整合进单条请求编辑行；`ui/protocols.rs:152` `protocol_dock` 为独立 Dock | 有差异 | Web 协议模式切换到独立 ProtocolBar；GPUI 保持编辑器并另加 Dock | P2 | 标注为架构差异，核对 Dock 内是否重复 URL 输入 |
| 186 | WS | WebSocket 连接/消息/会话控制（`WsPanel.tsx`） | `ui/protocols.rs:208-239` `ws_panel` + `ui/editor.rs:513-521` 内联 建立会话/发送文本/关闭会话 | 部分 | 需核对消息历史、自动重连与帧过滤 | P1 | 对照 `WsPanel` 逐项核对 |
| 187 | TCP | 地址/超时/换行/编码/连接/发送/hex dump（`TcpPanel.tsx`） | `ui/protocols.rs:318-452` `tcp_panel` + modal 输入 `proto.tcp.*` + `hex_dump`（`126`） | 一致 | — | P2 | — |
| 188 | MQTT | host/port/clientId/user/pass/topic/qos/连接/订阅/发布/断开（`MqttPanel.tsx`） | `ui/protocols.rs:240-297` + `ui/editor.rs:535-547` 内联 4 按钮 | 一致 | — | P2 | — |
| 189 | SOAP | SOAPAction / Envelope / 模板（`SoapPanel.tsx`） | `ui/editor.rs:549,695-697` SOAP 输入 + 模板 | 一致 | — | P2 | — |
| 190 | gRPC Modal | 反射/选 .proto/选服务方法/地址/验证 TLS/CA PEM/消息/流式开始·发送·关闭·取消/调用/Close（`GrpcModal.tsx:121-380`） | `ui/protocols.rs:486-745` `grpc_panel` + modal `grpc` | 部分 | 需核对流式时间线与 .proto 文件选择 | P1 | 对照 `GrpcModal` 逐项核对 |
| 191 | MCP Modal | Servers/Expose 2 视图；服务器增删改、连接/断开、展开工具列表与调用、stdio/HTTP 表单（`McpModal.tsx:205-491`） | `ui/protocols.rs:761-994` `mcp_form_fields` + `mcp_panel` | 部分 | Expose 视图与工具调用表单需核对 | P1 | 对照 `McpModal` 补齐 |
| 192 | 组织面板 | OrgPanel：新建组织、选择组织、退出组织、创建邀请、复制 token、接受邀请码（`OrgPanel.tsx:176-266`） | `ui/settings.rs` `org_panel` + `org` 弹窗（`ui/modals.rs:1524`） | 部分 | 需核对邀请/接受邀请交互 | P1 | 对照 `OrgPanel` 补齐 |

## J. 设置中心（SettingsCenter）与全部 11 个内面板

| # | 区域 | Web 入口/操作（附源码文件:行） | GPUI 现状（附文件:行） | 判定：一致 / 缺失 / 部分 / 有差异 | 具体差异 | 严重度 P0/P1/P2 | 修复建议 |
|---|---|---|---|---|---|---|---|
| 193 | 设置中心外壳 | 背景遮罩 / 标题 / 副标题 / Close X（`SettingsCenter.tsx:830-842`） | `ui/settings.rs:735-770` 940×680 外壳 + 56px 头部 + Close X + 遮罩 | 一致 | — | P2 | 已修 4a5333f（940×680 外壳 / 标题 / 副标题 / Close X / 遮罩） |
| 194 | 设置中心导航 | 左侧搜索 + 清空 + 11 项分组导航：协作与团队(Collaboration[Default]/组织与邀请/管理后台)、请求与运行时(请求设置/引擎与存储上限/AI 助手/脚本与钩子/数据库连接)、工作区与系统(数据目录与项目/运行时信息/危险区)（`SettingsCenter.tsx:850-890`） | `ui/settings.rs:24-36` 11 项 + `SETTINGS_GROUPS` 3 组（`692-710`）+ 导航搜索（`773-790`）+ Default 徽标 | 一致 | — | P2 | 已修 4a5333f（搜索框 + 清空 X + 3 组 11 项分组导航 + Default 徽标） |
| 195 | 设置中心主体 | 面包屑 / 标题 / hint / 面板内容（`SettingsCenter.tsx:900-914`） | `ui/settings.rs:791-...` 内容头 + 滚动面板 | 一致 | — | P2 | 已修 4a5333f（内容头面包屑 / 标题 / hint / 滚动主体） |
| 196 | 设置中心底部 | dirty 指示 / Cancel / Done(handleSave)（`SettingsCenter.tsx:915-926`） | `ui/settings.rs` 56px 底栏：✓ All changes saved / Cancel / Done | 一致 | draft 编辑态 + dirty 指示 + Cancel 回滚 + Done(save-draft) 提交已对齐 Web | P1 | 已修 4a5333f |
| 197 | 设置中心 | 嵌套确认/云弹窗：CloudProjectPicker / ConflictMergeModal / ConfirmDialog（`SettingsCenter.tsx:935-961`） | `ui/modals.rs` 独立 `cloud-pull` / `conflict-merge` / `confirm-danger-*` 弹窗 | 部分 | CloudProjectPicker 已内联进协作面板（空间列表 + Bind）；冲突解决内联到 Sync Status（Use local / Use Git / Apply resolutions）；确认操作复用 ConfirmDialog 模态 | P1 | 部分已修 4a5333f：内嵌选择器与内联冲突解决已实现，独立嵌套弹窗壳保留 |
| 198 | 设置·协作 collab | SyncModePanel 3 卡（local/server/git）+ Sync directory + Choose directory + Auto git pull + Sync now/Pull & sync/Commit/Push/Init + Server↔Git 转换 + status Refresh + 冲突 Use local/Use Git/Apply resolutions（`SyncModePanel.tsx:120-286`） | `ui/settings.rs:...` `sync_mode_panel` 3 卡 + 目录/Git 操作 + 转换 | 部分 | 3 卡（local/server/git）、Sync directory/Choose、Auto git pull、Sync now/Pull & sync/Commit/Push/Init、status Refresh、冲突 Use local/Use Git/Apply resolutions 已对齐；Git→Server convert 尚未实现 | P0 | 部分已修 4a5333f：convert 依赖 GPUI 未移植的行级云端同步，现诚实报错不改本地数据，其余全链路已对齐 |
| 199 | 设置·协作 collab | 状态卡 Connected/Not logged in 徽标 + 用户/超级管理员/空间/服务 URL（`SettingsCenter.tsx:410-550`） | `ui/settings.rs` collab 状态卡 | 部分 | 状态卡 Connected/Not logged in、用户/超级管理员/空间/服务 URL、真实 HTTP 登录/登出/状态刷新已实现；行级同步未实现 | P0 | 部分已修 4a5333f：真实登录/登出/状态已接通；行级云端同步为诚实边界 |
| 200 | 设置·协作 collab | Backend Service & Sync：warning + Backend URL + Auto Sync 5 选 + 登录态 Username/Password/Sign In、已登录 Sync Data(Space/Pick Space/Unbind Space/Sign Out) + banner（`SettingsCenter.tsx:410-550`） | `ui/settings.rs` collab 面板 | 部分 | Backend URL、Auto Sync 5 选、登录表单与已登录 Pick Space/Unbind Space/Sign Out 已实现；Sync Data 诚实报错 | P0 | 部分已修 4a5333f：除行级 Sync Data 外已对齐 |
| 201 | 设置·协作 collab | Sync Status：Last Sync / Current Space / 每冲突 Merge Fields·Use Local·Use Cloud / 无冲突行（`SettingsCenter.tsx:410-550`） | `ui/settings.rs` 同步状态区 + `conflict-merge` 弹窗 | 部分 | Last Sync / Current Space / Row Conflicts 与内联冲突行（Use local / Use Git / Apply resolutions）已对齐；逐冲突 Merge Fields 未单独提供 | P1 | 部分已修 4a5333f |
| 202 | 设置·组织 org | OrgPanel 全套组织与邀请管理（`OrgPanel.tsx`） | `ui/settings.rs` org 面板 | 部分 | org 面板仍为项目边界占位，未实现 OrgPanel 完整组织/邀请 CRUD | P1 | 未修（配合 #192 由 OrgPanel 范围处理；4a5333f 未覆盖） |
| 203 | 设置·管理 admin | Admin Console URL + Open Admin Console + 浏览器错误 banner + Sign-in Requirement（`SettingsCenter.tsx:555-576`） | `ui/settings.rs` admin 面板 | 一致 | Admin Console URL、Open Admin Console、浏览器错误 banner、Sign-in Requirement 已实现 | P1 | 已修 4a5333f |
| 204 | 设置·请求 request | Timeout / Script Timeout / HTTP Version 段 / Follow Redirects / Verify TLS / Manage Cookies / HTTP(S) Proxy（`SettingsCenter.tsx:578-617`） | `ui/settings.rs` request 面板（timeout/scriptTimeout/httpVersion/redirects/tls/proxy 等） | 一致 | Timeout / Script Timeout / HTTP Version 段 / Follow Redirects / Verify TLS / Manage Cookies / HTTP(S) Proxy 已对齐 | P1 | 已修 4a5333f |
| 205 | 设置·上限 limits | 5 个 NumberInput（Response body / Request body / Response preview / Response spool / Snapshot storage MiB）+ Restore Defaults（`SettingsCenter.tsx:619-641`） | `ui/settings.rs` limits 面板 + `SETTING_INPUT_KEYS`（`ui/mod.rs:319-323`） | 一致 | 5 项 MiB 输入 + 描述 + Restore Defaults 说明行已对齐 | P2 | 已修 4a5333f |
| 206 | 设置·AI ai | Base URL / API Key / Model Name（`SettingsCenter.tsx:643-660`） | `ui/settings.rs` ai 面板（`aiBaseUrl`/`aiApiKey`/`aiModel`） | 一致 | Base URL / API Key / Model Name 已对齐 | P2 | 已修 4a5333f |
| 207 | 设置·脚本 scripts | Global Pre-script / Global Post-script + Snippet Library（逐条 Delete、name、code、Add）（`SettingsCenter.tsx:662-701`） | `ui/settings.rs` scripts 面板 | 一致 | Global Pre/Post-script + Snippet Library 逐条 Delete/name/code/Add 已实现 | P1 | 已修 4a5333f |
| 208 | 设置·数据库 database | 每连接 Delete + 连接名 + DSN URL + Add（`SettingsCenter.tsx:703-729`） | `ui/settings.rs` database 面板 | 一致 | 连接列表逐条 Delete + 连接名/DSN URL/Add 已实现 | P1 | 已修 4a5333f |
| 209 | 设置·项目 projects | Data Directory（Current Project / Data Directory / Change Data Directory / Restore Default Data Directory / notice/error）+ Project List（Current 徽标/Switch/新名称/Create/Refresh）（`SettingsCenter.tsx:731-783`） | `ui/settings.rs` projects 面板 | 一致 | Current Project / Data Directory / Change / Restore / notice+error + Project List Current 徽标/Switch/新名称/Create/Refresh 已实现 | P1 | 已修 4a5333f |
| 210 | 设置·运行时 runtime | Status/Version / Log Level / Response body limit / Workspace Directory（`SettingsCenter.tsx:785-800`） | `ui/settings.rs` runtime 面板 | 一致 | Status / Version / Log Level / Response body limit / Workspace Directory 已对齐 | P1 | 已修 4a5333f |
| 211 | 设置·危险区 danger | Reset Workspace + ConfirmDialog（`SettingsCenter.tsx:802-817,951-961`） | `ui/settings.rs` danger 面板 + `confirm-danger-*` | 一致 | Reset Workspace + ConfirmDialog（confirm-danger-reset）已对齐 | P2 | 已修 4a5333f |
| 212 | 设置·表单原子 | Field/Section/Toggle/TextInput/NumberInput/SelectInput/SegmentInput/TextArea/InfoRow/Badge/ListRow/MiniButton（`settingsCenter/FormAtoms.tsx:9-160`） | `ui/widgets.rs` + `ui/settings.rs` 自建原子 | 部分 | Form/Section/Field/Toggle/TextInput/NumberInput/Select/Segment/TextArea/InfoRow/Badge/ListRow/MiniButton 已按 FormAtoms 风格实现；待 QA 截图复核 | P2 | 部分已修 4a5333f |
## K. 全部弹窗与模态流程（Owner 点名项逐项展开）

### K1. 环境变量管理 EnvironmentModal（Owner 点名）

| # | 区域 | Web 入口/操作（附源码文件:行） | GPUI 现状（附文件:行） | 判定：一致 / 缺失 / 部分 / 有差异 | 具体差异 | 严重度 P0/P1/P2 | 修复建议 |
|---|---|---|---|---|---|---|---|
| 213 | 环境变量 | Modal 标题/描述/Done（`EnvironmentModal.tsx:214-224`） | `ui/modals.rs:1478` `"environment"` + 通用 Close X；无 Done 底栏 | 有差异 | 缺 Done 按钮（靠 X 关闭） | P2 | 补 Done 底栏 |
| 214 | 环境变量 | 左侧 192px 环境列表：选择 / active ✓ / Duplicate / Delete / New Environment 底按钮（`EnvironmentModal.tsx:227-276`） | `ui/modals.rs:145-220` 单行横排表单 + 环境列表（选择 + 删除 + 新建名称输入 + 新建/重命名按钮），无左侧栏、无 Duplicate、无底栏新建按钮 | 有差异 | 布局与入口结构不同；缺 Duplicate 与每行统一 hover 图标 | P0 | 按 Web 双栏结构重建 EnvironmentModal |
| 215 | 环境变量 | 3 视图段：Variables / Global Headers / Baseline Drift + Target 名称（`EnvironmentModal.tsx:279-306`） | 无视图段，仅当前环境变量表（`ui/modals.rs:170-220`） | 缺失 | Global Headers、Compare & Merge、Baseline Drift 三个视图全缺 | P0 | 补齐 3 视图段与对应面板 |
| 216 | 环境变量 | 删除环境 ConfirmDialog（active 时附加提示）（`EnvironmentModal.tsx:308-323`） | `EnvOp delete` 直接删除（`ui/modals.rs:163-168`） | 缺失 | 无二次确认与 active 环境警告 | P0 | 补删除确认弹窗 |
| 217 | 环境变量 | Edit 模式：环境名输入 / Duplicate / Current·Set as current / Variables KV 表 showSecret / Global Headers KV 表 showSecret（`EnvironmentModal.tsx:342-425`） | `ui/modals.rs:145-220` 新建/重命名输入 + select + 变量值编辑/设为私密/取消私密/删除/添加变量/设为私密并添加 | 部分 | 有变量 CRUD 与私密标记；缺 Global Headers、Duplicate、Set as current、环境变量名就地编辑 | P0 | 按 Edit 模式补齐 |
| 218 | 环境变量 | Baseline Drift：Commit as baseline / Restore from baseline / drift 表（`EnvironmentModal.tsx:426-476`） | 无 | 缺失 | 基线漂移检测与恢复全缺 | P1 | 补 Baseline Drift 视图 |
| 219 | 环境变量 | Compare & Merge：source env Select / DiffTable Variables·Global Headers / Select All / 行 checkbox / status / Overwrite / Merge Selected（`EnvironmentModal.tsx:477-539`） | 无 | 缺失 | 环境对比合并全缺 | P1 | 补 Compare & Merge 视图 |
| 220 | 环境变量 | GPUI 额外：导出环境 / 导入环境 JSON（`ui/modals.rs:221-234`） | 有 | 有差异 | 桌面端扩展入口，Web 通过导入导出弹窗实现 | P2 | 保留并说明 |

### K2. 导入导出 ImportExportModal（Owner 点名）

| # | 区域 | Web 入口/操作（附源码文件:行） | GPUI 现状（附文件:行） | 判定：一致 / 缺失 / 部分 / 有差异 | 具体差异 | 严重度 P0/P1/P2 | 修复建议 |
|---|---|---|---|---|---|---|---|
| 221 | 导入导出 | Import/Export 模式段（`ImportExportModal.tsx:283-291`） | 无模式段，所有导入/导出按钮平铺在同一面板（`ui/modals.rs:236-260`） | 缺失 | 缺 Import / Export 双标签切换 | P0 | 按 Web 增加模式段 |
| 222 | 导入导出 | 导入 6 格式信息卡：Postman/OpenAPI/Insomnia/HAR/cURL/.http（`ImportExportModal.tsx:297-328`） | 无格式卡片；提示文案只提 Postman/OpenAPI/cURL | 缺失 | 缺 Insomnia/HAR/.http 的说明与支持入口 | P0 | 补 6 张格式卡与实际解析器 |
| 223 | 导入导出 | Choose File + 隐藏 file input（accept `.json,.yaml,.yml,.txt,.har,.http,.rest,.bru,.hurl`）（`ImportExportModal.tsx:331-342`） | 仅文本框粘贴 `import.text`（`ui/modals.rs:239`），无文件选择器 | 缺失 | 无法选择本地文件导入 | P0 | 补文件选择与多格式读取 |
| 224 | 导入导出 | Import into：Target collection Select + New collection 自动名 + Target folder Select + New folder path + Keep source grouping（`ImportExportModal.tsx:346-429`） | 无目标集合/文件夹/分组保留选项 | 缺失 | 导入目标与分组保留控制全缺 | P0 | 补齐导入目标与分组选项 |
| 225 | 导入导出 | 待导入预览：Cancel / metadata/warnings/errors / Confirm Import / Cancel / Choose Another File（`ImportExportModal.tsx:431-508`） | 直接点“导入 cURL/导入 JSON”执行，无预览与二次确认 | 缺失 | 缺解析预览、警告/错误展示与确认导入 | P0 | 增加待导入预览阶段 |
| 226 | 导入导出 | 粘贴区 + Preview cURL Parse + Preview Collection/OpenAPI Parse（`ImportExportModal.tsx:510-528`） | `ui/modals.rs:244-249` 粘贴后直接导入，无“预览解析” | 部分 | 缺只读预览解析动作 | P1 | 增加 Parse 预览按钮 |
| 227 | 导入导出 | 导出 11 个格式家族按钮：Postman/OpenAPI/Swagger/Insomnia/HAR/cURL/API Docs/SDK/Test Assets/Bruno/OpenCollection（`ImportExportModal.tsx:541-561`） | 仅“导出工作区 JSON” + “保存导出到 exports/”（`ui/modals.rs:247-249`） | 缺失 | 11 个导出家族全部缺失 | P0 | 按 Web 接出导出格式选择 |
| 228 | 导入导出 | 22 个版本卡片 `EXPORT_FORMATS`（Postman v2.1/v2.0/Environment；OpenAPI 3.0.3/3.1.0 JSON·YAML；Swagger 2.0 JSON·YAML；Insomnia v4/v5；HAR 1.2；cURL sh；API Docs Markdown/docsite/encrypted docsite；SDK TS/Python；Test Assets YAML；Bruno JSON；OpenCollection YAML）（`ImportExportModal.tsx:569-595`） | 无版本卡片 | 缺失 | 22 种具体导出变体全缺 | P0 | 按 `EXPORT_FORMATS` 补齐 |
| 229 | 导入导出 | Edit Shared Sections + Preview/Publish Web Page → DocShareModal（`ImportExportModal.tsx:599-614,632`） | `docs-site` 弹窗存在（`ui/modals.rs:1522`），但导入导出弹窗无直达入口 | 部分 | 需从导入导出串接共享章节与发布页 | P1 | 补 Edit Shared Sections 与 Publish 入口 |
| 230 | 导入导出 | 导出 footer：selected label/variant + saveAs fileName/version + password 输入（加密 docsite）+ Export 按钮（`ImportExportModal.tsx:257-279`） | 无选中规格摘要与密码输入 | 缺失 | 缺加密导出密码与规格确认 | P1 | 按 Web footer 补齐 |

### K3. 控制台 ConsolePanel（Owner 点名）

| # | 区域 | Web 入口/操作（附源码文件:行） | GPUI 现状（附文件:行） | 判定：一致 / 缺失 / 部分 / 有差异 | 具体差异 | 严重度 P0/P1/P2 | 修复建议 |
|---|---|---|---|---|---|---|---|
| 231 | 控制台 | 标题 + 数量徽标（`ConsolePanel.tsx:51-53`） | `ui/mod.rs:883-884` 标题 + badge，但标题传入原始 key `"response.console.title"`，经 `widgets::text` → `localize_text` 时不识别带点 key，界面显示原始 key 字符串而非“控制台/Console” | 有差异 | 英文/中文模式下均可能显示原始 i18n key，与 Web“控制台/Console”不符 | P0 | 改用 `widgets::text(cx.t("response.console.title"), ...)` |
| 232 | 控制台 | 8 个来源筛选按钮 all/http/ws/mock/import/mqtt/soap/grpc（`ConsolePanel.tsx:55-64`） | `CONSOLE_SOURCES` 8 项（`ui/mod.rs:822-830,888-898`） | 有差异 | Web `wb-console-filter` 按钮；GPUI chip 样式，文案本地化经 `label(label_key)` 正确 | P2 | 对齐按钮视觉样式 |
| 233 | 控制台 | Auto scroll checkbox（`ConsolePanel.tsx:66-74`） | `ui/mod.rs:900-906` 自动滚动点击芯片（`SquareCheck`/`Square`） | 有差异 | 用点击 div 代替原生 checkbox；文案 `"response.console.autoScroll"` 经 `label` → `localize_text` 未查字典，显示原始 key | P0 | 改为 `cx.t("response.console.autoScroll")` + checkbox 语义 |
| 234 | 控制台 | Clear console 24px Trash（`ConsolePanel.tsx:75-77`） | `ui/mod.rs:917` `console-clear` 24px Trash，tooltip 传 `"response.console.clear"` 原始 key | 有差异 | tooltip 显示原始 i18n key | P1 | 所有控制台 tooltip 改用 `cx.t(...)` |
| 235 | 控制台 | Collapse console 24px ChevronDown（`ConsolePanel.tsx:78-86`） | `ui/mod.rs:918` `console-collapse`，tooltip 原始 key | 有差异 | 同上 | P1 | 改用 `cx.t(...)` |
| 236 | 控制台 | Close X（`ConsolePanel.tsx:87-89`） | `ui/mod.rs:919` `console-close`，tooltip 原始 key | 有差异 | 同上 | P1 | 改用 `cx.t(...)` |
| 237 | 控制台 | 日志行 `HH:MM:SS` + 来源标签 + 内容，自动滚动到底部、最多 200 行渲染（`ConsolePanel.tsx:95-130`） | `ui/mod.rs:837-880` `date -r` 时间 + 来源 chip + Menlo 10.5 日志 + `.take(200)` | 部分 | `ConsoleAutoscroll` 状态存在但滚动视图未见自动滚到底部逻辑 | P1 | 在 autoscroll 开启时自动滚动到底部 |

### K4. 其余全部弹窗/抽屉

| # | 区域 | Web 入口/操作（附源码文件:行） | GPUI 现状（附文件:行） | 判定：一致 / 缺失 / 部分 / 有差异 | 具体差异 | 严重度 P0/P1/P2 | 修复建议 |
|---|---|---|---|---|---|---|---|
| 238 | 弹窗 | SearchModal：输入 + 前缀 `folder:/req:/col:/case:/doc:` + Escape/Arrows/Enter + 最多 40 命中跳转（`SearchModal.tsx:118-182`） | `search` 弹窗（`ui/modals.rs:1476`） | 部分 | 需核对前缀过滤与结果上限 | P1 | 对照 `parseSearchQuery` 逐项核对 |
| 239 | 弹窗 | AboutModal：Close / App Info·Updates·Release Notes 3 标签 / externalLink / Copy data directory / Check for updates / Download update / 可折叠 CHANGELOG（`AboutModal.tsx:132-308`） | `ui/modals.rs:262-286` `about_body`：版本、数据目录、检查更新、错误日志 | 部分 | 缺 3 标签、Copy data directory、Download update、Release Notes 折叠日志 | P1 | 按 Web 补齐 About 三标签 |
| 240 | 弹窗 | TrashModal：Empty all → ConfirmDialog / Done / per-entry Restore / Delete permanently（`TrashModal.tsx:63-111`） | `ui/modals.rs:288-310` `trash_body` + `confirm-danger-purge-trash` | 部分 | 需核对 Empty all 确认与每条 Restore/Delete 是否齐备 | P1 | 对照逐按钮核对 |
| 241 | 弹窗 | ConfirmDialog：Escape capture / backdrop / Cancel / Delete·confirm（`ConfirmDialog.tsx:32-72`） | `confirm` / `confirm-danger-*` / `confirm-delete-*` 系列 + `EscapeAction` + backdrop（`ui/modals.rs:1565`） | 一致 | — | P2 | — |
| 242 | 弹窗 | ErrorLogModal：Copy all / Refresh / Close / Copy path（`ErrorLogModal.tsx:98-122`） | `error-log` 弹窗（`ui/modals.rs:1513`） | 部分 | 需核对 3 个副本/刷新动作完整度 | P1 | 对照补齐 |
| 243 | 弹窗 | UpdateChecker toast 流程（见 #9） | `update-checker` 弹窗 | 部分 | 见 #9 | P2 | — |
| 244 | 弹窗 | ConflictMergeModal：Keep local/Follow cloud / 自定义值 textarea / All local·All cloud·Reset / merged JSON 预览 / Cancel·Apply（`ConflictMergeModal.tsx:85-314`） | `conflict-merge` 弹窗（`ui/modals.rs:1527`, `conflict_merge_body`） | 部分 | 需核对自定义值与逐字段三态合并 | P1 | 对照补齐 |
| 245 | 弹窗 | CloudProjectPicker：Cancel / Bind & Sync / Bind existing·Create new space / Refresh / space 行 / Space name·slug（`CloudProjectPicker.tsx:96-207`） | `cloud-pull` 弹窗（`ui/modals.rs:1521`, `cloud_pull_body`） | 部分 | 云端后端未接通，绑定/同步流程占位 | P1 | 按 Web 补全云端空间选择与绑定 |
| 246 | 弹窗 | CloudPullModal：Cancel / Create & Pull / Refresh / space 行 / Local project name（`CloudPullModal.tsx:71-148`） | `cloud-pull`（`ui/modals.rs`） | 部分 | 见 #18 | P1 | 与 ProjectSwitcher 挂接 |
| 247 | 弹窗 | SyncModePanel（设置中心内嵌）（见 #198） | `sync-mode` 弹窗 + `ui/settings.rs` collab | 部分 | 见 #198 | P2 | — |
| 248 | 弹窗 | AiGeneratePanel 抽屉：Hide / 提示气泡 / draft 卡片（MethodBadge/name/URL/headers/body）/ Import to Current Collection / Discard Draft / API Description textarea（Enter 提交, Shift+Enter 换行, Esc 隐藏）/ Generate（`AiGeneratePanel.tsx:71-182`） | `ai-generate` 模态弹窗（`ui/modals.rs:1096-1120`） | 部分 | 缺抽屉形态与草稿卡片 Import/Discard 流程 | P1 | 对齐抽屉与草稿导入 |
| 249 | 弹窗 | CodeTemplateModal：侧栏模板行（选择/语言 badge/hover Delete）/ New Template / Load Examples / 编辑器（Template Name/Language Tag/Description/Content/27 token-insert chips/未手动编辑标记/Reset to generated/Copy Preview/未识别变量警告/live preview）/ Delete ConfirmDialog（`CodeTemplateModal.tsx:117-317`） | `code-template` 弹窗（`ui/modals.rs:1511`, `code_template_body`） | 部分 | 27 token 插入、实时预览、Load Examples 需逐项核对 | P1 | 按 Web 补齐 |
| 250 | 弹窗 | DocShareModal：Done / Local Preview / Publish New Version / 统计 / needCloud warning / Web site base URL / 新生成链接卡（Copy/Open/Copy Token）/ Published Shares 表（Update Content/Copy Link·rotate/Revoke + ConfirmDialog）/ 隐私说明 / DocSiteViewer（`DocShareModal.tsx:178-338`） | `docs-site` 弹窗（`ui/modals.rs:1522`） | 部分 | 云端发布、分享表与令牌轮换需核对 | P1 | 按 Web 补齐 |
| 251 | 弹窗 | DocPagesModal（见 #180） | `docs-page` / `doc-create` | 部分 | 见 #180 | P1 | — |
| 252 | 弹窗 | BulkEditModal（见 #139） | `bulk-query` / `bulk-edit` | 缺失 | 见 #139 | P2 | — |
| 253 | 弹窗 | CollectionAuthModal（见 #140） | `collection-auth` | 部分 | 见 #140 | P1 | — |
| 254 | 弹窗 | 新建集合/文件夹/请求/用例/场景/步骤/提取/数据集/套件/模型/文档/修订/历史对比/Mock 规则/项目/回收站确认等 59 个弹窗壳（`ui/modals.rs:1470-1563`） | 全部注册；具体字段齐备度按上表逐项核对 | 部分 | 弹窗壳覆盖广，但多项为简化表单，按对应行逐项整改 | P1 | 以本台账各行为准逐弹窗对齐 |

## L. 全局交互：右键菜单、下拉/弹层、快捷键、拖拽、状态、主题与双语

| # | 区域 | Web 入口/操作（附源码文件:行） | GPUI 现状（附文件:行） | 判定：一致 / 缺失 / 部分 / 有差异 | 具体差异 | 严重度 P0/P1/P2 | 修复建议 |
|---|---|---|---|---|---|---|---|
| 255 | 右键菜单 | Web 全量 `onContextMenu` 站点共 4 处：RequestRow(`TreeRows.tsx:143`)、FolderNodeRow(`TreeRows.tsx:282`)、RequestTabs 标签(`RequestTabs.tsx:187`)、RequestTabs 遮罩(`RequestTabs.tsx:260`)；另 `Sidebar.tsx:1210` 遮罩关闭 | GPUI `ui/mod.rs:693` Tab、`ui/sidebar.rs:281` Collection、`367` Folder、`445` Request + `ui/context_menu.rs:297-330` 遮罩 | 有差异 | 4 站点全覆盖且新增 Collection 菜单；Web 无集合头右键与 KV/Response 右键 | P2 | 对照本台账 #68-71 与 #95 逐菜单项验收（Owner 点名“右键菜单”） |
| 256 | 下拉/弹层 | 全量 Web 下拉清单：ProjectSwitcher(`ProjectSwitcher.tsx:64`)、EnvironmentPicker(`EnvironmentPicker.tsx:179`)、RequestTabs 右键(`RequestTabs.tsx:187`)、树右键(`Sidebar.tsx:1207`)、HTTP method Select(`RequestEditor.tsx:354`)、Send split menu(`RequestEditor.tsx:418`)、Auth type Select(`RequestEditor.tsx:714`)、Body mode(`BodyEditor.tsx:59`)、VariableInput `{{` listbox(`VariableInput.tsx:246`)、AssertionEditor 4 Select(`AssertionEditor.tsx:197,214,124`)、ScriptEditor library Select(`ScriptEditor.tsx:122`)、BulkEditModal 2 Select(`BulkEditModal.tsx:281,296`)、SettingsPanel HTTP/SSE 段(`SettingsPanel.tsx:69,94`)、Response Code 模板 Select(`ResponseViewer.tsx:495`)、Console 来源筛选(`ConsolePanel.tsx:55`)、Sidebar history kind Select(`Sidebar.tsx:1102`)、ImportExport target/folder Select、EnvironmentModal 3 段与 source Select、SettingsCenter 导航搜索与 Auto Sync Select | GPUI 已实现：Tree/Folder/Collection/Tab 右键菜单(`ui/context_menu.rs`)、Send split menu(`ui/editor.rs:313-335`)、VariableInput `{{` 下拉(`ui/editor.rs:52-100`)、method cycle、protocol/SSE/HTTP version chips、SettingsCenter 11 导航 | 部分 | 缺失或变形的下拉：ProjectSwitcher 下拉、EnvironmentPicker 下拉、HTTP method Select、Auth type 8 选、Assertion 结构化 Select、Script library Select、BulkEdit 2 Select、Response Code 模板 Select、Sidebar history kind Select（Owner 点名“下拉”） | P0 | 按上述清单逐项补齐原生下拉组件并统一遮罩/Escape/键盘行为 |
| 257 | 快捷键 | `⌘/Ctrl+Enter` `⌘/Ctrl+K` `⌘/Ctrl+\`` `⌘/Ctrl+S`（`App.tsx:161-189`） | `ui/mod.rs:1039-1045` 全部绑定，另加 `cmd-w`/`cmd-t`/`cmd-,`/`escape` | 一致 | GPUI 额外桌面快捷键；⌘S 未区分冻结/case | P1 | 按 #4 补 case/frozen 分支 |
| 258 | 键盘可达性 | VariableInput listbox ArrowDown/Up/Enter/Tab/Escape（`VariableInput.tsx:199-219`）、EnvironmentPicker Enter/Space/Arrows/Home/End/Escape、SearchModal Arrows/Enter、ConfirmDialog Escape | VariableInput 补全键盘齐（`ui/mod.rs:1138-1165`）、Confirm/Escape 齐；EnvironmentPicker 无下拉 | 部分 | 环境选择与树内联编辑键盘可达性不足 | P0 | 补下拉与内联输入的键盘导航 |
| 259 | 拖拽 | Sidebar 集合/文件夹/请求拖拽 + insertHint before/after（`Sidebar.tsx:681-690`, `TreeRows.tsx:134,269-300`）、RequestTabs 标签拖拽排序、DebugSplit 分隔条拖动 25–75%（`RequestDetail.tsx:99-104`） | `ui/sidebar.rs:287,453` BeginDrag/DropOn、`ui/mod.rs:687,765` 标签拖拽 + `h_resizable`/`v_resizable` | 部分 | 树拖拽缺行间插入线与防环提示；分隔条比例 0.2–0.8 vs 0.25–0.75 | P1 | 按 #50、#67、#168 修正 |
| 260 | hover/active/focus | `wb-icon-btn` 集合头与树行 hover 显示、`wb-mini-badge`、`group-hover` opacity 过渡；active tab 2px 顶边 + BOLD；焦点环 | `ui/sidebar.rs:267-269` group_hover、`ui/mod.rs:640-678` active 顶边 2px + 10px/700、`widgets::focus_visible` | 有差异 | 请求行 hover Copy/Trash、文件夹行 hover FolderPlus、行间插入线等 hover 交互缺失 | P1 | 按 D 节逐行补齐 hover 控件 |
| 261 | 浅色/深色主题 | `src/index.css` `--wb-*` 双套 token + TopBar/Rail 主题切换 | `theme/mod.rs` 双套 palette（对齐 Web token）+ 双入口切换 | 一致 | — | P2 | — |
| 262 | 中文/英文双语 | `src/i18n/ns/*.ts` 全量 zh/en + 顶栏 ZH/EN 切换 | `i18n.rs` + `web_i18n.json`/`gpui_i18n.json` + 顶栏 ZH/EN | 部分 | 控制台标题/自动滚动/清空/收起/关闭等硬编码原始 key（见 #231-236），英文模式不翻译 | P0 | 全局扫描 `"[a-z]+\\.[a-z]+"` 字面量，统一改 `cx.t(...)` |

## M. 汇总

- **总数**：262 项（逐项来自 Web 源码入口/事件绑定，非抽样；编号 1–262 连续无缺）。
- **判定计数**：一致 82、有差异 45、部分 83、缺失 52（合计 262）。
- **严重度计数**：P0 52、P1 94、P2 116（合计 262）。
- **P0 清单**（一次性全量整改优先项）：
  1. #22-25 EnvironmentPicker 顶栏环境下拉与键盘导航（Owner 点名“下拉/环境变量管理”）
  2. #40-41 Sidebar 就地搜索过滤框与清空按钮
  3. #76-80、#172 用例视图分组/搜索/批量运行/行内编辑/表格与行操作（Owner 点名“用例视图”）
  4. #86 历史视图 kind 筛选
  5. #99 HTTP method Select 下拉（Owner 点名“下拉”）
  6. #100、#120、#138 `{{` 变量补全覆盖全部 VariableInput
  7. #115 每行隐私策略 Auto/Shared 切换
  8. #126、#129、#130-132 Auth 缺 awsSigV4/mtls、apiKey Location、OAuth2 全字段（Owner 点名“设置/鉴权”）
  9. #133-134 Pre/Post Script 编辑器全套辅助交互
  10. #135-136 结构化断言编辑器
  11. #137 请求 Settings 补齐 Web 4 组控件
  12. #139 BulkEditModal 重建
  13. #152-156 SSE 4 子标签与合并规则
  14. #165 Response Code 多语言生成与模板管理
  15. #179 ApiDocView 结构化文档编辑
  16. #198-200 设置中心 collab 云端登录/Sync Data/转换/冲突解决（Owner 点名“设置中心内面板”）
  17. #213-219 环境变量管理双栏与 3 视图（Owner 点名“环境变量管理”）
  18. #221-228 导入导出模式段/6 格式/文件选择/目标/预览/11 家族/22 版本（Owner 点名“导入导出”）
  19. #231、#233 控制台标题与自动滚动原始 i18n key（Owner 点名“控制台”）
  20. #255-256、#258、#262 右键菜单项与下拉清单逐项验收、键盘可达性、双语去原始 key（Owner 点名“右键菜单/下拉”）

- **Owner 点名 7 项逐项状态**：
  1. **设置中心内面板**（#193-212、#198-200）：外壳/11 分组导航/Default 徽标/多数面板主体已对齐；**未确认修好**——collab 云端登录 disabled（`ui/settings.rs:455`）、convertToServer disabled（`ui/settings.rs:360`）、dirty/Cancel 回滚、各内面板字段逐项核对仍缺。
  2. **用例视图**（#76-80、#171-172）：侧栏仅为简洁列表 + 详情卡片列表；**未确认修好**——分组筛选、搜索、批量运行、表格内联编辑、5 行操作、4 case 子标签、stale 提示均缺。
  3. **右键菜单**（#68-71、#95、#255）：**已基本修好**——`ui/context_menu.rs` 新增 4 目标菜单覆盖 Web 4 处 `onContextMenu` 并扩展 Collection 菜单；**残留**树内联重命名形态差异与当前路径 ✓/空提示。
  4. **下拉**（#15-18、#22-25、#99、#129、#130、#256）：**未确认修好**——Send split menu、变量补全、协议/HTTP 版本 chips 已对齐；但 EnvironmentPicker、ProjectSwitcher、HTTP method Select、Auth/Other Select 与 history kind Select 仍缺或变形。
  5. **环境变量管理**（#213-220）：**未确认修好**——变量 CRUD/私密标记已具备，但双栏布局、Duplicate、Set as current、Global Headers、Compare & Merge、Baseline Drift、删除确认均缺。
  6. **导入导出**（#221-230）：**未确认修好**——仅文本粘贴 + cURL/JSON 导入与工作区 JSON 导出；缺模式段、6 格式卡、文件选择、目标集合/文件夹、解析预览、11 家族/22 版本卡片。
  7. **控制台**（#231-237）：**部分修好**——8 来源筛选、计数徽标、自动滚动开关、清空/收起/关闭、Menlo 日志行已具备；**未确认修好**——标题/自动滚动/tooltip 传原始 i18n key（`#231`、`#233-236`），英文模式不翻译，且 autoscroll 未见自动滚到底部逻辑。
<!-- LEDGER-CONTINUE -->
