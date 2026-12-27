# 视觉像素级对齐 Web · 第 2 轮记录

基线：`49f1373`（仅大体同风格）。参照：`docs/visual-ref/web-*.png`（1360×860，旧）+ 本轮从
Web 源码重新提取的 tokens（`docs/visual-ref/tokens.md`）。
本轮验收意图：1536×975 同尺寸、同数据态下 Web 与 GPUI 截图并排 + 像素 diff。

## 轮次 0：差距盘点（对照 Architect 清单 P0/P1）

P0（全部未达标）：
1. 按钮仍是 gpui-component 默认尺寸（Medium 14px），未走 `.wb-btn` 12px/600/h34/radius7 + 主按钮 hover 加深与阴影。
2. 输入框未走 `.wb-url-input`（12px Menlo、h34、radius7、px11、focus brand-400 + 3px ring）。
3. 请求头是 5 行堆叠；Web 为 2 行（`.wb-req-bar` + 单个 `.wb-resolved`）。
4. 发送是单按钮 + 常驻“发送并下载/导入 cURL”，缺 split 主按钮 + 30px 下拉段 + 248px 菜单。
5. 侧栏区块头是“集合”+ 大按钮，缺 `.wb-section-head` 10px/700 计数 + 两个 24×24 图标按钮。
6. 响应空态带卡片边框/背景，Web `.wb-empty` 无卡片、全高居中、Inbox 32@50%。
7. 编辑器子标签仅 Params/Headers/Body/Auth/Scripts/Assertions/Settings，缺后置脚本拆分、缺计数 badge、缺 2px 下划线与 hover 仅文字变化。
8. 集合行常驻 “⋯/‹/＋/锁/铅笔/×” 等操作且无 hover 显隐；请求行常驻复选框与拖拽把手；双击不能重命名。
9. Params 表非卡片化（无表头背景/列宽/私密列策略/行 hover/提示卡），缺私密列切换与 `ToggleRowSecret`。

P1 主要差距：token 取值为近似（brand-600/ok/warn/json-bool 等）、rail gap、顶栏高度/品牌块/chip 尺寸、侧栏搜索图标与地脚、标签页激活仅上边框且 close 常显、详情子标签无图标/无分栏切换、响应子标签命名与 badge、设置中心是 11 个横向小标签而非 940×680 三栏带分组导航、模态内边距/标题字重/遮罩。

## 轮次 1：代码落地（本轮提交）

Tokens（`theme/mod.rs`）
- Light brand-600 `0 108 230`、brand-700 `0 87 197`、ok `5 135 90`、warn `180 108 8`、json-bool `194 98 14` 改成 Web 计算值；暗色保持原值并补充外层阴影层；WCAG 测试同步（Web 原值下 ok/warn/json-bool/brand-600-on-brand-50 在亮色为 4.0–4.5，已分组注释）。

控件层（`ui/widgets.rs`，所有 Reqora 按钮/输入统一包装，不再裸用 gpui-component 默认控件）
- `BtnKind` + `wb_button`/`wb_button_shape`（P0-1：h34、px14、gap6、radius7、12px/600；primary 阴影 0 2 2 brand-600/.22 + hover brand-700；ghost hover bg hover + ink；danger hover darken .88；支持左右半圆角与左侧分隔线）。
- `url_input`/`input_box`/`styled_input`/`table_cell_input`（P0-2：URL 12px Menlo h34；表单 h30 11px；表格内嵌无边框 h36 12px Menlo；focus ring 走 theme.ring）。
- `icon_button`（28×28/24×24 可选，radius7，hover bg hover，active brand-50 + brand-600/dark brand-300，tooltip 分支用 stateful id）。
- `mini_badge`、`text`/`raw_text`、`hint_card`、`empty_state`（P0-6 `.wb-empty` 无卡片、min-h150、Inbox 32@.5、12.5/600 + 12px 说明）、`wb_copy_button`、`clickable_tip_many`、`elevation`/`modal_shadow`。

编辑器（`ui/editor.rs`，P0-3/4/7/9）
- 请求头改为 2 行：`.wb-req-bar`（方法选择 104×34 或 WS 62×34 静态 chip、URL 输入、split 发送 `[▶发送][▾]` + 30px toggle + 248px 下拉菜单“发送 / 发送并下载”含 hint、保存 ghost、复制链接 ghost；WS/MQTT 隐藏 HTTP 发送）与 `.wb-resolved`（Braces、名称输入 144px、`→`、解析 URL mono 10.5、协议 segment xs HTTP/WS/TCP/MQTT/SOAP、SSE chip 轮换 auto/on/off、只读锁 chip、未解析变量警示、协议面板按钮、TLS 文本）。
- 子标签 8 项：Params / Headers / Body(条件显示 http|soap) / Auth / Pre-request Script / Tests · 后置脚本 / Assertions / Settings；计数 badge；11px/500，active 700 brand-600 + 2px 圆角下划线，hover 仅文字变 ink。
- `kv_table` 卡片：圆角边框 + 表头 bg surface-muted + 列 34/1fr/1fr/92/34 + 私密列（未声明=自动、共享、仅本机；`ToggleRowSecret`）+ 删除 + 底部“＋ 新增参数/请求头” + 批量编辑工具条（query）+ `.wb-hint` 提示卡。
- 新 `ToggleRowSecret` intent + `EditorTab::{PreScript, PostScript}` 映射（兼容旧 `scripts` 字符串）。

侧栏（`ui/sidebar.rs`，P0-5/8）
- rail：宽 44、gap 6、内组 gap 2、32×32 radius 8、图标 17、active 色按模式。
- 搜索框加 Search 14 图标 + 本地化占位 + ⌘K（focus 环，无 hover 背景）；地脚 bg surface-muted + 状态点 + `Reqora x · 已就绪` + 用例计数。
- 区块头：`接口 · N` 等计数 + 24×24 FolderPlus / Plus 图标按钮；各列表视图计数与图标按钮化。
- 集合行：`.wb-tree-group` 悬停背景、Chevron+Folder(brand-500)+名称+mini-badge，悬停才显示 24×24 操作（Plus 新建接口、FolderTree 新建文件夹、Lock 鉴权、Trash 删除）；双击重命名；保留拖拽/右键。
- 请求行：`.wb-tree-row` px 22/深度缩进、gap 7、方法 tag w42 Menlo 9.5/800、名称 11.5、active brand-700 600、文档状态 mini-badge；复选框仅在 hover/选中时显示；移除常显拖拽把手/省略号。
- 新增文件夹能力：`CollectionOp { op: "create-folder" }` 按路径补全前缀写入 `collection.folders`，侧栏渲染文件夹行（可折叠，路径隐藏规则）+ 归组请求。

顶栏 / 标签 / 详情 / 状态栏 / 响应（`ui/mod.rs`，P0-6、P1）
- 顶栏 h52 重排：品牌块 30×30 + 名称 13/700 + tagline、项目/视图面包屑 + 计数 mini-badge、搜索框（含 ⌘K）、环境/导入导出/控制台/主题/语言/AI/gRPC/MCP/回收站/设置；chip 28px。
- 标签条：h39 bg surface-muted、激活仅顶部 2px 蓝条（修复上一版把左右边框也染蓝的 bug）、方法 Menlo 重字重 + 名称、关闭按钮 16×16 仅 hover/active 显示、右键/拖拽保留、快捷提示 10px。
- 详情子标签：h38、14px 图标 + 12px/500、active 下边框 2px brand-500、用例数 badge；右侧两个 28×28 分栏切换（`SetSplitLayout`）。
- 状态栏：h26、`Reqora 版本 · 已就绪` + 视图组合 + 右侧快捷键提示 10px。
- 响应区：`.wb-resp-head` 38px、tab 改 `.wb-cfg-tab`（33px、11px/500→active 700，不再误染全边框），补 badge（SSE 帧、Headers、Cookies、Tests/Assertions、Script Logs、校验问题数）；头部补 PASS/FAIL tone、状态 pill、耗时、大小、截断；空态复用无卡片 `.wb-empty`。

设置中心与模态（`ui/settings.rs`、`ui/modals.rs`，P1）
- `settings_center`：940×680 圆角 12 三栏。header 56（品牌方块 28×28 + 标题 13/600 + 副标题 10 + 关闭 28×28）；左 nav 218 bg surface-muted（搜索框 h32 带 Search 图标、三组：协作与团队/请求与运行/工作区与系统、12px 项、active bg brand-50 + brand-700 + 左侧 2px brand-500 + 图标 brand-600、collab 默认徽标）；右侧面包屑 10.5 + 图标 16 + h2 15/600 + hint 11；内容 px24 py20；footer 56（已保存状态 + 取消 ghost + 完成 primary 带 Save）；打开设置时重置到 collab 并清空搜索，搜索按标题/提示实时过滤；分组/标题/提示使用 Web i18n key。
- 通用模态：遮罩 45%、panel 圆角 12 内边距 20 gap 10 max-h 620、标题 14/600、关闭 28×28 图标按钮、160ms 淡入与阴影已保留；`occlude()` 防穿透保留。
- 注册 `modal:collection.folder.id/name`、`modal:settings.search` 输入绑定。

## 轮次 2：验证与修正

- `cargo test -p reqora-gpui --offline -- --test-threads=1`：136 passed（新增 `create_folder_registers_path_prefixes_and_settings_opens_on_collab`；更新状态栏测试到 `已就绪` / `接口管理 · 接口视图` 等 Web 文案与详情标签 id 数）。
- `cargo clippy -p reqora-gpui --offline -- -D warnings`：通过（修掉冗余 clone、可折叠 if、`Some(1).filter`、参数过多等）。
- `npm run contract:check`：ok（生成契约未变化，未改契约/gpui 核心/测试夹具/Web 源码）。
- `node --test test/dualImplementation.test.mjs`：2/2 pass。
- 关键修复：`Group` 集合行不再与本行 `hover` 重复设置样式（GPUI 会 panic `hover style already set`）；`detail_tabs` 图标按钮走 stateful id 不再占用 per-frame click id 计数。

## 截图与像素 diff 状态（必须如实说明）

本轮**未能生成**新的 1536×975 Web/GPUI 截图与 diff 图：
- 主机处于锁屏状态：`screencapture -x` 得到全黑画面（1024×576 黑图），`orca computer get-app-state` 返回 `screen_locked`；此前可用的 GPUI 进程（pid 38961）已退出，Web 进程（pid 43883）窗口在锁屏下不可抓取。
- 无头渲染替代也受阻：`gpui-kit/driver` 需要离线缓存中不存在的 `env_logger`（`cargo check --features gpui-kit/driver` 失败：`no matching package named env_logger`）。
- 因此本轮交付以 **tokens 源码对照（tokens.md）+ 逐项代码落地 + 单测/contract/clippy 门禁** 为证据；像素并排/diff 图需在解锁后的桌面会话中重拍：启动 GPUI（`cargo run -p reqora-gpui`，1536×975）与 Web dev server，按 `main-light`、`main-dark`、`settings-light`、一个模态、一个侧页逐组截图并生成 diff。

待 Owner 解锁后复核的重点（按预期差异从大到小）：
1. 响应区空态/工具条与 Web 的最终留白；响应头 PASS/FAIL tone 文案是否与 Web 一致。
2. 文件夹行与请求行的缩进（Web 文件夹 22 + (depth-1)*12，子请求 22 + depth*12）。
3. `kv_table` 表头字号（Web 10px/700，GPUI 11px/500 以复用现有文字 helper）与列内 checkbox 视觉。
4. 顶栏右侧按钮数量较多时在 1536 宽下的间距与是否溢出。
5. 设置中心各内容面板（请求/上限/AI/脚本/数据库/项目/运行时/危险）仍是既有表单行样式，未逐一改成 Web `Section/InfoRow/MiniButton` 形态——属 P1 剩余项。

## 轮次 3：解锁后补拍并排/diff、默认值与 en 缺件收尾（2026-12-26）

环境：Web 为 Tauri 桌面构建（`src-tauri/target/debug/reqora`，窗口 1536×974 @192,30，内容起点 y=33）；
GPUI 同数据（`~/.reqora`，项目 OpenAI，6 请求，GET 未命名请求 1），窗口 1536×975 @192,30，内容起点 y=33。
截图 `screencapture -o -x -l<id>`；diff 先按内容区（y=33、h=941、w=1536）裁切对齐，再逐像素比较（阈值 8，放大 4×）。

### 本轮截图与 diff

| 状态 | 原图 | 并排 | 像素 diff |
| --- | --- | --- | --- |
| main-light（中文/light/接口管理） | `web-main-light.png`、`gpui-main-light.png` | `web-vs-gpui-main-light.png` | `diff-main-light.png`：changed 86,850/1,445,376 = **6.01%**，mean_abs 2.55 |
| settings-light（设置弹窗打开） | `web-settings-light.png`、`gpui-settings-light.png` | `web-vs-gpui-settings-light.png` | `diff-settings-light.png`：changed 895,839/1,445,376 = **61.98%**，mean_abs 9.51 |
| 侧页：用例视图 | `web-cases-light.png`、`gpui-cases-light.png` | `web-vs-gpui-cases-light.png` | `diff-cases-light.png`：changed 209,001/1,445,376 = **14.46%**，mean_abs 3.54 |

- main 的 6.01% 主要是字体度量造成的文字像素差（中文/英文anti-aliasing、2–8px 累积字宽）+ 分栏线 6px vs 1px + 标题栏差异；结构（顶栏 52、标签条 39、详情标签 38、请求两行、编辑子标签 36、参数卡片、响应头 38、状态栏 26）逐行对齐，请求行/响应空态在同一基线。
- settings 61.98% 来自内面板内容差异（Web 是卡片式同步方式/带数据转换等完整面板，GPUI 为简化表单行）；外框、左导航分组与选中态、footer「所有更改已保存/取消/完成」位置对齐；Web 遮罩带 backdrop blur，GPUI 仅 45% 暗化。
- 用例侧页 14.46% 来自用例视图布局差异（见下）。

### 本轮代码修正

- **en 缺发送等按钮的根因（Owner 真机反馈）**：不是 i18n 词条缺失，而是编辑列根节点（`request_editor` 与 `editor_tab_body`）在 ResizablePanel（flex row）内缺 `min_w(0)`，英文长 URL 占位/文本把最小内容宽度撑出面板，`flex_shrink_0` 的发送/保存/复制链接被挤出可视区域。给两处根节点补 `min_w(px(0.))`；响应子标签行 `h(38)` + `scroll_x()` 避免与右侧信息重叠。新增 `editor_action_group_and_chrome_are_identical_in_zh_and_en`：zh/en 下分别渲染 editor/topbar/sidebar/response，断言 `widget_id_count()` 完全相等且各操作组下限（editor≥12、topbar≥1、sidebar≥4、response≥10），并断言关键英文文案（Send / Send and Download / Save / Copy link / Cancel send / Read-only frozen / Ready / Close / Parameter name / Parameter value / Create folder 等）已本地化且无中文残留。
- 英文词条补齐（`gpui_i18n.json`）：`关闭→Close`（修掉此前误落 `off`）、`已就绪→Ready`、`参数名→Parameter name`、`常用 Header:→Common headers:`、`创建文件夹` 等；状态栏/侧栏地脚状态文案改走 `localize_text`。移除不再使用的「＋ 新增参数/请求头」GPUI 覆盖项（表中改为占位行）。
- **启动默认值**：Web `detectLang()`（本机 zh-Hans-CN → zh）与主题默认（无 theme → light）核对；GPUI 默认 light + zh 一致（已记录 tokens.md §4.1）。新增 `select_first_request`：加载工作区/切项目后自动选中首个集合首条请求（同 Web `core.ts`）；`SPLIT_DEFAULT_RATIO = 0.52`（NaN/缺失回退同值）。
- **kv_table（P0-9 收尾）**：去掉「＋ 新增参数/请求头」尾行，改为 Web `placeholderRow.ts` 的尾部占位行：始终存在 checkbox(checked) + key/value 输入（query「参数名 / 参数值（支持 {{变量}}）」，headers「Header 名 / Header 值（支持 {{变量}}）」）；首次编辑/取消勾选时原位转正并保留 id（`row_id` 以 `__add_row__` 前缀且不在行内时，`SetRowField`/`ToggleRowEnabled` 以同 id 追加行），占位 id 由 `placeholder_row_id` 取最小未占用 `__add_row__N`，焦点输入不丢。已有行空值也显示 Web 占位符。新增 `editing_the_kv_placeholder_row_promotes_it_in_place` 与输入 spec 断言。
- **响应空态**：`response_tab_body` 无响应分支与 `body_tab` 空 body 分支父容器补 `flex().flex_col()`，使 `.wb-empty` 全高垂直居中（Web 同样居中，未发送时响应头右侧无额外文案）。
- **协议段**：`PROTOCOLS` 改为 HTTP / WS / TCP / MQTT / SOAP（标签 `WS`，去掉 gRPC；gRPC 保留顶栏入口），与 Web `ProtocolBar.tsx` 一致；TLS 文本「TLS 开 · 30s」对齐。
- **发送下拉菜单**：此前菜单被子节点覆盖只剩 2px 条；改为 `gpui_kit::deferred(modal_shadow(...))`（与 URL 变量菜单同机制）后完整显示（发送 / 发送并下载 + 说明）。

### 复测（orca computer 真实点击 + 门禁）

- GPUI 点击：设置图标打开设置 → 点「取消」关闭；rail 第 2 项进入用例页；rail 第 1 项回接口管理；编辑器子标签「Headers」切换成功（表头 Header 名/Header 值 + 常用 Header chips）；发送下拉 toggle 展开菜单并再次点击收起；顶栏项目菜单打开「项目切换」对话框并点 X 关闭；顶栏语言 chip zh→en→zh（en 下 Send / Save / Copy link 均可见，文案全英文；切回中文恢复）。Web 同坐标点击打开/关闭设置、切换用例视图并回接口管理均生效。
- `cargo test -p reqora-gpui --offline -- --test-threads=1`：139 passed（3 suites）。
- `cargo clippy -p reqora-gpui --offline -- -D warnings`：0 errors（仅 cargo 自身 `package.homepage` redundant 提示 1 条，非 lint）。
- `npm run contract:check`：ok（`wireContract.gen.ts`、`reqora-contract.v1.json` 未变）。
- `node --test test/dualImplementation.test.mjs`：2/2 pass。

### 残余差异（没做到 / 为什么）

1. **设置中心内面板内容**：Web 各面板为卡片式 Section/InfoRow（协作配置含同步方式三卡、带数据转换、告警条等），GPUI 仍是简化表单行；逐面板复刻属于功能补齐，不是本轮视觉收尾可安全完成的改动。遮罩 backdrop blur 在 GPUI 未实现。
2. **用例视图布局**：Web「用例」仅切换侧栏（中间保留已打开请求的编辑/响应）；GPUI 中间是独立「接口用例」页面（含从当前请求建用例/批量运行/新建用例）。这是 GPUI 既有功能形态，未为像素一致而回退功能。
3. **分栏条宽度**：Web 6px 带边框，GPUI `gpui-kit` resizable 固定 1px 分隔线，库未暴露样式。
4. **rail 视图数**：Web 6 项，GPUI 7 项（多 Suites）；P1 已知项，未删功能。
5. **响应子标签溢出行为**：Web 在 1536 裁在「Assertio」，GPUI 同 padding/gap 因文字略窄完整显示「Assertions」；两者都可横向滚动。
6. **窗口标题栏**：Web 原生标题「Reqora」+ 彩色交通灯；GPUI 标题区空白/灰灯（窗口装饰差异）。
7. **字体度量差**：中文/英文抗锯齿、Menlo vs 系统等宽、详情子标签 2–8px 累积字宽差、品牌图标/若干徽章 1–2px 位移；无结构性错位。
8. **发送菜单右缘**：较 Web 偏右约 10px（以发送组右缘定位）。
9. **范围说明**：本轮未改 Web 源码 / `reqora-core` / 契约 / 测试夹具；GPUI 改动集中在 `ui/editor.rs`、`ui/response.rs`、`ui/mod.rs`、`ui/sidebar.rs`、`ui/widgets.rs`、`workspace.rs`、`gpui_i18n.json`。
