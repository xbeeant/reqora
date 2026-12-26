# Reqora 视觉 Token 对照（Web → GPUI）

来源：Web 仓库 `/Users/amybee/Codes/xbeeant/reqora/src/index.css`（只读参照，未改动）。
GPUI 侧消费位置：`src-tauri/crates/reqora-gpui/src/theme/mod.rs`（`palette()`）与
`src-tauri/crates/reqora-gpui/src/ui/widgets.rs`（Reqora 包装控件）。

## 1. 颜色 Token（`index.css` 9–83 行，`:root` / `.dark`）

| Token | Light (RGB) | Dark (RGB) | Web CSS 行 | GPUI 字段 |
| --- | --- | --- | --- | --- |
| `--wb-brand-50` | 235 245 255 | 18 34 56 | 11 / 51 | `brand[0]` |
| `--wb-brand-100` | 214 234 255 | 24 44 78 | 12 / 52 | `brand[1]` |
| `--wb-brand-200` | 173 214 255 | 32 58 108 | 13 / 53 | `brand[2]` |
| `--wb-brand-300` | 122 190 255 | 46 88 148 | 14 / 54 | `brand[3]` |
| `--wb-brand-400` | 66 158 255 | 82 148 235 | 15 / 55 | `brand[4]` |
| `--wb-brand-500` | 0 132 255 | 112 168 250 | 16 / 56 | `brand[5]` |
| `--wb-brand-600` | 0 108 230 | 140 186 252 | 17 / 57 | `brand[6]` |
| `--wb-brand-700` | 0 87 197 | 170 205 254 | 18 / 58 | `brand[7]` |
| `--wb-brand-800` | 0 70 163 | 198 222 255 | 19 / 59 | `brand[8]` |
| `--wb-surface` | 255 255 255 | 21 27 40 | 22 / 61 | `surface` |
| `--wb-surface-muted` | 245 247 250 | 15 20 31 | 23 / 62 | `surface_muted` |
| `--wb-surface-sunken` | 238 242 249 | 28 35 51 | 24 / 63 | `surface_sunken` |
| `--wb-surface-border` | 224 230 240 | 40 49 68 | 25 / 64 | `border` |
| `--wb-ink` | 24 32 48 | 229 236 247 | 27 / 66 | `ink` |
| `--wb-ink-soft` | 88 100 120 | 156 168 189 | 28 / 67 | `ink_soft` |
| `--wb-ink-faint` | 145 156 175 | 105 118 140 | 29 / 68 | `ink_faint` |
| `--wb-hover` | 240 244 251 | 31 40 58 | 31 / 70 | `hover` |
| `--wb-code-bg` | 248 250 253 | 13 18 28 | 32 / 71 | `code_bg` |
| `--wb-code-ink` | 30 41 59 | 214 224 240 | 33 / 72 | `code_ink` |
| `--wb-json-key` | 79 70 229 | 165 173 252 | 34 / 73 | `json_key` |
| `--wb-json-string` | 4 120 87 | 110 214 170 | 35 / 74 | `json_string` |
| `--wb-json-number` | 124 58 237 | 192 150 250 | 36 / 75 | `json_number` |
| `--wb-json-bool` | 194 98 14 | 240 176 96 | 37 / 76 | `json_bool` |
| `--wb-ok` | 5 135 90 | 74 208 152 | 39 / 78 | `ok` |
| `--wb-ok-soft` | 233 250 242 | 18 48 40 | 40 / 79 | `ok_soft` |
| `--wb-warn` | 180 108 8 | 240 182 92 | 41 / 80 | `warn` |
| `--wb-warn-soft` | 255 249 230 | 52 41 20 | 42 / 81 | `warn_soft` |
| `--wb-danger` | 205 42 48 | 248 124 124 | 43 / 82 | `danger` |
| `--wb-danger-soft` | 254 241 241 | 56 27 30 | 44 / 83 | `danger_soft` |
| `--wb-scroll` | 199 208 222 | 62 74 96 | 48 / 84 | `scroll` |

方法色（`.wb-method-*`，`index.css` 405–426）：GET = `--wb-ok`，POST = `--wb-json-bool`，
PUT = 37 99 235 / 125 168 255，PATCH = `--wb-json-number`，DELETE = `--wb-danger`，
HEAD/OPTIONS = `--wb-ink-faint`；WS/TCP/MQTT = `--wb-brand-600`（`.wb-method-ws` 1115–1123）。
GPUI：`theme::method_color()`。

阴影（`--wb-shadow`，`index.css` 46 / 77）：
- Light `0 1px 2px rgb(16 24 40/.04), 0 8px 28px rgb(16 24 40/.08)`
- Dark `0 1px 2px rgb(0 0 0/.2), 0 10px 32px rgb(0 0 0/.3)`
- GPUI `widgets::elevation()` 用 `BoxShadow`（Rust 侧 blur ≈ CSS blur ÷ 2），暗色外层 `0 10px 16px rgb(0 0 0/.30)`。
- 模态 `widgets::modal_shadow()`：`0 14px 17px rgb(0 0 0/.18)`（暗色 .42）。

## 2. 字体与字号

| 场景 | Web 规则 | CSS 行 | GPUI |
| --- | --- | --- | --- |
| 顶栏品牌名 | 13px / 700 / 1.2 / -0.2px | TopBar.tsx | `topbar` `text("Reqora", 13, BOLD)` |
| 顶栏面包屑 / 视图 | 11px | TopBar.tsx | `topbar` 11px ink_faint |
| 顶栏 chip / 按钮 label | 11px，高 28，px 9，gap 6，radius 7 | `.wb-chip` 205–221 | `widgets::chip`、`top_chip` |
| 左侧栏搜索 | 11px | `.wb-sidebar-search input` 291–298 | `sidebar` 11px ink_faint |
| 区块头 | 10px / 700 / uppercase / 0.08em | `.wb-section-head` 334–344 | `raw_text(..., 10, BOLD)` |
| 集合行 | 11px / 600 ink-soft | `.wb-tree-group` 353–364 | `sidebar` 集合行 |
| 请求行 | 11.5px | `.wb-tree-row` 370–382 | `sidebar` `request_row` 11.5px，active 600 brand-700 |
| 方法标签 | 9.5px / 800 Menlo，宽 42 | `.wb-method` 405–412 | `raw_mono(...).font_weight(EXTRA_BOLD)` |
| 文件夹行 | 10.5–11.5px / 600 | `.wb-tree-folder` 394–403 | 文件夹行 |
| mini-badge | 高 15，min-w 15，9px / 700，radius 4 | `.wb-mini-badge` 428–440 | `widgets::mini_badge` |
| 标签页 | 11.5px，高 39，pl 12 pr 9 gap 7 | `.wb-tab` 705–735 | `tabs` |
| 详情子标签 | 12px / 500，高 38，px 12 gap 6 | `.wb-detail-tab` | `detail_tabs` |
| 编辑器子标签 | 11px / 500（active 700），高 36，px 10 gap 5 | `.wb-cfg-tab` 954–970 | `editor` `.wb-cfg-tabs` |
| 响应子标签 | 11px，高 33 | `.wb-resp-tabs .wb-cfg-tab` 3113 | `response_viewer` |
| 请求 URL 输入 | 12px Menlo，高 34，radius 7，px 11 | `.wb-url-input` 800–820 | `widgets::url_input` / `styled_input` |
| 表单/表格输入 | 11–12px，高 28–30 | FormAtoms `INPUT_CLS` | `widgets::styled_input` / `table_cell_input` |
| 按钮 | 12px / 600，高 34，px 14 gap 6 radius 7 | `.wb-btn` 836–861 | `widgets::wb_button` |
| 表头 | 10px/700 uppercase，padding 7 10 | `.wb-table` 1374–1403 | `editor::kv_table` header 11px（见偏差） |
| 状态栏 | 10px，高 26，px 12 gap 14 | `.wb-statusbar` 1922–1931 | `statusbar` |
| 设置左侧项 | 12px，py 7 pl 10 pr 8 gap 8 | SettingsCenter.tsx 850–900 | `settings_center` |
| 设置 h2 | 15px / 600 | SettingsCenter.tsx | `settings_center` |

## 3. 布局尺寸与圆角

| 区域 | Web 规则 | 行 | GPUI |
| --- | --- | --- | --- |
| 顶栏 | 高 52，padding 0 12 0 14，gap 14 | `.wb-topbar` 161 | `topbar` |
| 左侧 rail | 宽 44，按钮 32×32 radius 8，gap 6/2，图标 17 | `.wb-rail` 1874–1920 | `sidebar::rail` |
| 侧栏 | 宽 272，border-r | `.wb-sidebar` 264–271 | `sidebar` |
| 侧栏搜索 | 高 30，margin 10 10 8，px 9，radius 7 | `.wb-sidebar-search` 273–284 | `sidebar` |
| 侧栏地脚 | border-top，padding 9 10 10，bg surface-muted | `.wb-sidebar-foot` 442–446 | `sidebar_footer` |
| 请求头 2 行 | `.wb-req-bar` padding 10 12 gap 8；`.wb-resolved` padding 5 12 gap 8 h≈30 | 791–799 | `editor::request_editor` |
| 发送组 | 主按钮 + 30px 下拉段，白 30% 分隔线；菜单 248px radius 8 阴影 | `.wb-send-group` 870+ | `editor` `send_wrap` |
| Params 表 | 圆角卡片 border + rounded-md；列 34/1fr/1fr/92/34；行高 36；末尾始终一行占位行（query「参数名 / 参数值（支持 {{变量}}）」，headers「Header 名 / Header 值（支持 {{变量}}）」，首次编辑原位转正，`placeholderRow.ts`） | 1374–1403 | `editor::kv_table` + `workspace::placeholder_row_id`（`__add_row__N`） |
| 响应空态 | 无卡片，min-h 150，padding 24，gap 8，Inbox 32 @50%，标题 12.5/600，说明 12 | `.wb-empty` 1638–1656 | `widgets::empty_state` |
| 响应头 | 高 38，gap 10，padding 0 10 0 8 | `.wb-resp-head` 1230–1239 | `response_viewer` |
| 状态栏 | 高 26，gap 14，px 12 | 1922–1931 | `statusbar` |
| 模态 | 圆角 12，遮罩 45% | modal 通用 | `modal_overlay` |
| 设置中心 | 940×680，header 56 px 20，左侧 218，footer 56，内容 px 24 py 20(16) | SettingsCenter.tsx 815–930 | `settings::settings_center` |

## 4. 交互状态

| 控件 | Hover / Active / Focus | CSS 行 | GPUI |
| --- | --- | --- | --- |
| `.wb-btn-primary` | brand-600 → hover brand-700，shadow 0 2 8 brand-600/.22 | 851–856 | `wb_button_shape`（`darken`/brand[7]） |
| `.wb-btn-ghost` | border + bg surface，hover bg hover + ink | 836–850 | `wb_button_shape` Ghost |
| `.wb-btn-danger` | bg danger，hover darken(.88) | 857 | `wb_button_shape` Danger |
| `.wb-chip` | hover bg hover | 219 | `widgets::chip` |
| `.wb-icon-btn` | 28×28 radius 7；hover bg hover + ink，active bg brand-50 + brand-600（dark brand-300） | 223–244 | `widgets::icon_button` |
| `.wb-rail-btn` | hover bg hover + ink-soft；active bg brand-50 + brand-600（dark brand-300） | 1897–1920 | `sidebar::rail` |
| `.wb-url-input:focus` | border brand-400，bg surface，ring 0 0 0 3 brand-500/.10 | 814–819 | `styled_input` + `apply_scrollbar_theme` ring/input |
| `.wb-tree-row` | hover bg hover；active bg brand-50 + brand-700 600 | 384–392 | `sidebar::request_row` |
| `.wb-tree-group` | hover bg hover | 366 | `clickable_double` |
| `.wb-tab` | hover bg hover；active bg surface；close 仅 hover/active 可见，hover surface-sunken + danger | 705–750 | `tabs` |
| `.wb-cfg-tab` | hover 仅文字 ink；active brand-600 700 + 2px brand-500 下划线 | 954–970 | `editor` / `response_viewer` |
| `.wb-detail-tab` | hover ink-soft；active brand-600 + border-b 2 brand-500 | detail tabs | `detail_tabs` |
| 模态/菜单 | 160ms 淡入；菜单阴影 0 14 34 /.18 | — | `entrance_animation` / `modal_shadow` |

## 4.1 启动默认值（与 Web 对齐）

- Web 语言默认（`src/i18n/index.ts` `detectLang()`）：localStorage `reqora.lang` 为 `zh`/`en` 时用之，否则 `navigator.language` 以 `zh` 开头取 `zh`，其余 `en`。本机 `AppleLanguages = zh-Hans-CN` → **默认中文**。
- Web 主题默认（`src/App.tsx:146`）：`theme` 未设置（`undefined`）时不加 `.dark` → **默认 light**；只有显式 `theme === "dark"` 才暗色。
- GPUI 默认（`workspace.rs` `WorkspaceSnapshot::default()` / `i18n.rs`）：`theme: "light"`、`lang: "zh"`；加载已持久化设置时 `settings.language == "en"` 才切英文。两边冷启动默认一致（light + zh）；此前截图出现英文只是本机旧 workspace meta 被手动切过。
- 首屏选中：Web `core.ts` 加载/切换项目后默认选中第一个集合的首条请求（无 open tabs 时）；GPUI 新增 `select_first_request` 在 `LoadWorkspace` 与项目切换后执行同规则。
- 分栏比例：Web `DebugSplit` 默认 `0.52`（pane `calc(52% - 3px)`）；GPUI `SPLIT_DEFAULT_RATIO = 0.52`（NaN/缺失/损坏回退同值）。
- 协议段：Web `ProtocolBar.tsx` 为 HTTP / WS / TCP / MQTT / SOAP（标签 `WS`，无 gRPC）；GPUI `PROTOCOLS` 已同步，gRPC 走顶栏 gRPC 调试入口。

## 5. 已知偏差（保持诚实边界）

- Web rail 为 6 个视图；GPUI 保留 `Suites` 作为第 7 个视图（GPUI 现有测试套件入口，Web 放在场景视图内）。
- 分栏拖拽条：Web `.wb-splitter` 宽 6px（surface-muted + 两侧 border）；GPUI 用 `gpui-kit` `h_resizable` 自带 1px 分隔线，库未暴露分隔条宽度/样式定制。
- 响应子标签在 1536 宽：Web 字体度量使 11 项溢出并裁在「Assertio」；GPUI 同 padding/gap 但文字略窄，同宽下完整显示到「Assertions」（可横向滚动，行为一致）。
- 窗口标题栏：Web（Tauri）原生标题栏显示「Reqora」彩色交通灯；GPUI 窗口标题区空白/灰交通灯（GPUI 窗口装饰，非应用内容）。两者内容区起点均为 y=33。
- 详情子标签行（文档/编辑/调试/…）与若干文字基线存在 2–8px 级累积字宽差异（字体度量），无结构性错位。
- 设置中心内面板：外框（940×680、218 左导航、搜索、分组、当前项、footer「所有更改已保存 / 取消 / 完成」）与 Web 对齐；内部面板仍是 GPUI 既有简化表单（协作配置为「本机同步与协作」间隔/模式行），未逐面板复刻 Web 的 `Section/InfoRow` 卡片、同步方式三卡片、带数据转换、告警条与背景模糊遮罩。
- 用例视图：Web 点「用例」后仅侧栏切到用例列表空态，中间保留已打开请求的编辑/响应；GPUI 中间为主区「接口用例」页面（从当前请求建用例/批量运行/新建用例）。
- 响应空态/空 body 现全高居中（`.wb-empty` 语义）；发送下拉菜单改为 deferred 覆盖层，避免被后续兄弟节点（resolved bar / 子标签 / body）覆盖。
- 发送菜单右对齐以发送组右缘为基准，实测较 Web 偏移约 10px。
- 文件夹：Web 用 `collection.folders` 路径 + `item.folder`；GPUI 现支持新建（路径自动补全前缀）、渲染与折叠，但新建接口尚不能直接指定目标文件夹（接口右键移动逻辑未改）。
- 设置中心协作/组织/管理端标签只展示本机可达状态，不伪造远端操作。
- Web 响应头含“保存当前响应/耗时跳转”快捷键；GPUI 保留保存/下载于 body 工具条。
- `.wb-section-head` 的 `letter-spacing: 0.08em` 与 `text-transform: uppercase` 在 GPUI 文本节点上以原样本地化文案呈现（无 letter-spacing API）。
