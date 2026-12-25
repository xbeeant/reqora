//! Native GPUI views. Every control emits an `Intent`; views render only the
//! published workspace snapshot and never perform IO or call `reqora-core`.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Div, ElementId, SharedString, Window, actions, div, px, rgb};

use crate::state::{DetailTab, EditorTab, Intent, ResponseTab, SideView};
use crate::theme::{ThemeMode, method_color, palette};
use crate::workspace::WorkspaceSnapshot;

actions!(reqora_gpui, [
    SendRequest, SaveRequest, CancelSend, Search, ToggleConsole, ToggleTheme,
    NewTab, CloseActiveTab, ToggleSplitLayout,
]);

/// Local view-selection state owned by the root view; authoritative workspace
/// state lives in the serial `Workspace`.
pub struct UiState {
    pub view: SideView,
    pub detail_tab: DetailTab,
    pub editor_tab: EditorTab,
    pub response_tab: ResponseTab,
    pub show_console: bool,
    pub stacked: bool,
}

pub struct Cx<'a> {
    pub snap: &'a WorkspaceSnapshot,
    pub mode: ThemeMode,
    pub view: SideView,
    pub detail_tab: DetailTab,
    pub editor_tab: EditorTab,
    pub response_tab: ResponseTab,
    pub show_console: bool,
    pub stacked: bool,
}

fn label(text: impl Into<SharedString>, size: f32, color: gpui_kit::Rgba) -> Div {
    div().child(
        gpui_kit::component::label::Label::new(text)
            .text_size(px(size))
            .text_color(color),
    )
}

fn chip(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Button {
    Button::new(id).label(text).secondary()
}

/// Apifox-style 52px top toolbar: brand, project crumb, search, environment,
/// import/export, console, theme, language, AI, gRPC, MCP, trash and settings.
pub fn topbar(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut send = Button::new("top-send").label("发送").primary();
    let _ = &mut send;
    div()
        .h(px(52.)).flex().items_center().gap(px(14.))
        .px(px(14.)).border_b_1().border_color(p.border).bg(p.surface)
        .child(
            div().flex().items_center().gap(px(9.)).child(
                div().w(px(30.)).h(px(30.)).rounded(px(8.))
                    .bg(p.brand[5]).flex().items_center().justify_center()
                    .child(label("驿", 15., rgb(0xffffff))),
            )
            .child(
                div()
                    .child(label("Reqora", 13., p.ink))
                    .child(label("本地优先 · 多协议 API 工作台", 10., p.ink_faint)),
            ),
        )
        .child(
            div().pl(px(14.)).border_l_1().border_color(p.border)
                .flex().items_center().gap(px(8.))
                .child(label("默认项目", 11., p.ink_faint))
                .child(label("/", 11., p.ink_faint))
                .child(label(cx.view.label(), 11., p.ink_soft))
                .child(
                    div().px(px(6.)).py(px(2.)).rounded(px(5.)).bg(p.surface_muted)
                        .child(label(format!("{} 个接口", count_requests(cx)), 10., p.ink_faint)),
                ),
        )
        .child(
            div().ml(px(8.)).h(px(28.)).px(px(9.))
                .flex().items_center().gap(px(6.))
                .rounded(px(7.)).border_1().border_color(p.border).bg(p.surface)
                .child(label("搜索", 11., p.ink_soft))
                .child(label("⌘K", 10., p.ink_faint)),
        )
        .child(div().ml_auto().flex().items_center().gap(px(6.)))
        .child(chip("top-env", "默认环境"))
        .child(chip("top-import", "导入"))
        .child(chip("top-export", "导出"))
        .child(chip("top-console", "控制台"))
        .child(chip("top-ai", "AI 生成"))
        .child(chip("top-settings", "设置"))
}

fn count_requests(cx: &Cx<'_>) -> usize {
    cx.snap.snapshot.get("collections")
        .and_then(|v| v.as_array())
        .map(|cols| cols.iter().map(|c| c.get("items").and_then(|i| i.as_array()).map_or(0, Vec::len)).sum())
        .unwrap_or(0)
}

/// 44px narrow icon rail: six side views plus theme/about/settings at foot.
pub fn rail(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let views = [
        (SideView::Apis, "接"), (SideView::Cases, "用"), (SideView::Scenarios, "场"),
        (SideView::Models, "模"), (SideView::Docs, "文"), (SideView::History, "史"),
    ];
    let mut col = div()
        .w(px(44.)).flex().flex_col().items_center().gap(px(4.))
        .py(px(12.)).border_r_1().border_color(p.border).bg(p.surface_muted);
    for (item, glyph) in views {
        let active = cx.view == item;
        col = col.child(
            div().w(px(32.)).h(px(32.)).rounded(px(8.))
                .bg(if active { p.brand[0] } else { p.surface_muted })
                .flex().items_center().justify_center()
                .child(label(glyph, 12., if active { p.brand[5] } else { p.ink_faint })),
        );
    }
    col.child(div().mt_auto())
        .child(div().w(px(32.)).h(px(32.)).rounded(px(8.))
            .flex().items_center().justify_center()
            .child(label(if cx.mode == ThemeMode::Dark { "☀" } else { "☾" }, 14., p.ink_faint)))
        .child(div().w(px(32.)).h(px(32.)).rounded(px(8.))
            .flex().items_center().justify_center()
            .child(label("⚙", 14., p.ink_faint)))
}

/// 272px sidebar: search, collection tree, footer runtime indicator.
pub fn sidebar(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut tree = div().flex_1().min_h(px(0.)).px(px(6.)).py(px(6.));
    if let Some(collections) = cx.snap.snapshot.get("collections").and_then(|v| v.as_array()) {
        for collection in collections {
            let name = collection.get("name").and_then(|v| v.as_str()).unwrap_or("未命名集合");
            tree = tree.child(
                div().flex().items_center().gap(px(5.)).px(px(6.)).py(px(6.))
                    .rounded(px(6.))
                    .child(label("▾", 10., p.ink_faint))
                    .child(label(name, 11., p.ink_soft)),
            );
            if let Some(items) = collection.get("items").and_then(|v| v.as_array()) {
                for item in items {
                    let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("未命名请求");
                    let method = item.get("method").and_then(|v| v.as_str()).unwrap_or("GET");
                    tree = tree.child(
                        div().flex().items_center().gap(px(7.)).pl(px(22.)).pr(px(8.)).py(px(6.))
                            .rounded(px(6.))
                            .child(
                                div().w(px(46.)).flex().justify_center()
                                    .child(label(method, 9.5, method_color(method, cx.mode))),
                            )
                            .child(label(name, 11.5, p.ink_soft)),
                    );
                }
            }
        }
    } else {
        tree = tree.child(label("暂无集合", 11., p.ink_faint));
    }
    div()
        .w(px(272.)).flex_shrink_0().flex().flex_col()
        .border_r_1().border_color(p.border).bg(p.surface)
        .child(
            div().mx(px(10.)).mt(px(10.)).mb(px(8.)).h(px(30.))
                .flex().items_center().gap(px(8.)).px(px(9.))
                .rounded(px(7.)).border_1().border_color(p.border).bg(p.surface_muted)
                .child(label("搜索接口 / 用例…", 11., p.ink_faint)),
        )
        .child(
            div().mx(px(10.)).flex().border_b_1().border_color(p.border)
                .child(div().flex_1().py(px(8.)).flex().justify_center()
                    .child(label("接口", 11., p.brand[5])))
                .child(div().flex_1().py(px(8.)).flex().justify_center()
                    .child(label("用例", 11., p.ink_faint))),
        )
        .child(tree)
        .child(
            div().px(px(12.)).py(px(8.)).border_t_1().border_color(p.border)
                .flex().items_center().gap(px(8.))
                .child(div().w(px(7.)).h(px(7.)).rounded_full().bg(p.ok))
                .child(label("GPUI 原生引擎就绪", 10., p.ink_faint)),
        )
}

/// 39px centre tab bar.
pub fn tabs(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut row = div()
        .h(px(39.)).flex().items_stretch().flex_shrink_0()
        .border_b_1().border_color(p.border).bg(p.surface_muted);
    for tab in &cx.snap.tabs {
        let active = cx.snap.active_tab.as_deref() == Some(tab.id.as_str());
        row = row.child(
            div().max_w(px(220.)).flex().items_center().gap(px(7.))
                .px(px(12.)).border_r_1().border_color(p.border)
                .bg(if active { p.surface } else { p.surface_muted })
                .child(label(&tab.method, 9.5, method_color(&tab.method, cx.mode)))
                .child(label(&tab.name, 11.5, if active { p.ink } else { p.ink_faint })),
        );
    }
    row.child(div().px(px(10.)).flex().items_center().child(label("+", 14., p.ink_faint)))
}

/// 38px detail sub-tabs (文档/编辑/调试/运行历史/修订/压测/用例/Mock).
pub fn detail_tabs(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut row = div()
        .h(px(38.)).flex().items_center().gap(px(2.)).flex_shrink_0()
        .border_b_1().border_color(p.border).bg(p.surface);
    for tab in DetailTab::ALL {
        let active = cx.detail_tab == tab;
        row = row.child(
            div().h_full().flex().items_center().px(px(12.))
                .border_b(if active { px(2.) } else { px(0.) })
                .border_color(if active { p.brand[5] } else { p.border })
                .child(label(tab.label(), 12., if active { p.brand[5] } else { p.ink_faint })),
        );
    }
    row.child(div().ml_auto().pr(px(8.)).child(label(if cx.stacked { "⊟" } else { "◫" }, 11., p.ink_faint)))
}

/// Request bar + resolved-URL bar + config tabs + form body.
pub fn request_editor(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let draft = &cx.snap.draft;
    let method = draft.get("method").and_then(|v| v.as_str()).unwrap_or("GET");
    let url = draft.get("url").and_then(|v| v.as_str()).unwrap_or("");
    let name = draft.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let mut cfg = div()
        .h(px(36.)).flex().items_stretch().gap(px(2.)).px(px(8.)).flex_shrink_0()
        .border_b_1().border_color(p.border);
    for tab in EditorTab::ALL {
        let active = cx.editor_tab == tab;
        cfg = cfg.child(
            div().flex().items_center().px(px(10.))
                .border_b(if active { px(2.) } else { px(0.) })
                .border_color(if active { p.brand[5] } else { p.border })
                .child(label(tab.label(), 11., if active { p.brand[5] } else { p.ink_faint })),
        );
    }
    let send = if cx.snap.is_sending {
        Button::new("editor-cancel").label("取消").danger()
    } else {
        Button::new("editor-send").label("发送").primary()
    };
    div().flex_1().min_h(px(0.)).flex().flex_col().bg(p.surface)
        .child(
            div().flex().items_center().gap(px(8.)).px(px(12.)).py(px(10.))
                .border_b_1().border_color(p.border)
                .child(
                    div().w(px(104.)).h(px(34.)).flex().items_center().px(px(9.))
                        .rounded(px(7.)).border_1().border_color(p.border).bg(p.surface_muted)
                        .child(label(method, 12., method_color(method, cx.mode))),
                )
                .child(
                    div().flex_1().h(px(34.)).flex().items_center().px(px(11.))
                        .rounded(px(7.)).border_1().border_color(p.border).bg(p.surface_muted)
                        .child(label(if url.is_empty() { "https://example.com/api" } else { url }, 12., if url.is_empty() { p.ink_faint } else { p.ink })),
                )
                .child(send)
                .child(Button::new("editor-save").label("保存").secondary()),
        )
        .child(
            div().flex().items_center().gap(px(8.)).px(px(12.)).py(px(5.))
                .border_b_1().border_color(p.border).bg(p.surface)
                .child(label("{}", 11., p.ink_faint))
                .child(div().w(px(144.)).px(px(6.)).py(px(3.)).rounded(px(5.)).border_1().border_color(p.border)
                    .child(label(name, 11., p.ink)))
                .child(label("→", 11., p.ink_faint))
                .child(div().flex_1().child(label(url, 10.5, p.ink_soft)))
                .child(label("TLS 开 · 30s", 10., p.ink_faint)),
        )
        .child(cfg)
        .child(div().flex_1().min_h(px(0.)).p(px(12.)).child(label("请求参数 / 请求头 / 请求体 / 鉴权 / 脚本 / 断言", 11., p.ink_faint)))
}

/// 11 response sub-tabs, status badge and body pane.
pub fn response_viewer(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut tabs = div().flex_1().min_w(px(0.)).flex().items_center().gap(px(2.));
    for tab in ResponseTab::ALL {
        let active = cx.response_tab == tab;
        tabs = tabs.child(
            div().px(px(8.)).py(px(6.))
                .border_b(if active { px(2.) } else { px(0.) })
                .border_color(if active { p.brand[5] } else { p.border })
                .child(label(tab.label(), 10.5, if active { p.brand[5] } else { p.ink_faint })),
        );
    }
    let status = cx.snap.response.as_ref().and_then(|r| r.get("status")).and_then(|v| v.as_u64());
    let body = cx.snap.response.as_ref().and_then(|r| r.get("body")).and_then(|v| v.as_str()).unwrap_or("");
    div().flex_1().min_h(px(0.)).flex().flex_col().bg(p.surface)
        .child(
            div().h(px(38.)).flex().items_center().gap(px(8.)).px(px(8.))
                .border_b_1().border_color(p.border)
                .child(tabs)
                .child(status.map(|s| div().px(px(7.)).py(px(2.)).rounded(px(5.))
                    .bg(if (200..300).contains(&s) { p.ok_soft } else { p.danger_soft })
                    .child(label(format!("{s}"), 10.5, if (200..300).contains(&s) { p.ok } else { p.danger })))
                    .unwrap_or_else(|| div().child(label("未发送", 10., p.ink_faint)))),
        )
        .child(
            div().flex_1().min_h(px(0.)).p(px(14.)).bg(p.code_bg)
                .child(label(if body.is_empty() { "点击「发送」查看响应" } else { body }, 11.5, p.code_ink)),
        )
}

pub fn debug_split(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    if cx.stacked {
        div().flex_1().min_h(px(0.)).flex().flex_col()
            .child(request_editor(cx).h(px(320.)))
            .child(div().h(px(6.)).bg(p.surface_muted))
            .child(response_viewer(cx))
    } else {
        div().flex_1().min_h(px(0.)).flex()
            .child(request_editor(cx).w(px(520.)))
            .child(div().w(px(6.)).bg(p.surface_muted))
            .child(response_viewer(cx))
    }
}

pub fn main_pane(cx: &Cx<'_>) -> Div {
    div().flex_1().min_w(px(0.)).flex().flex_col()
        .child(tabs(cx))
        .child(
            cx.snap.error.as_ref().map(|err| {
                div().px(px(12.)).py(px(7.)).bg(palette(cx.mode).warn_soft)
                    .child(label(err, 11., palette(cx.mode).warn))
            }).unwrap_or_else(|| div()),
        )
        .child(detail_tabs(cx))
        .child(debug_split(cx))
}

pub fn console(cx: &Cx<'_>) -> Div {
    if !cx.show_console { return div(); }
    let p = palette(cx.mode);
    div().h(px(140.)).flex_shrink_0().border_t_1().border_color(p.border)
        .bg(p.surface_muted).p(px(10.))
        .child(label("控制台日志", 11., p.ink_soft))
}

pub fn statusbar(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    div().h(px(26.)).flex_shrink_0().flex().items_center().gap(px(14.)).px(px(12.))
        .border_t_1().border_color(p.border).bg(p.surface)
        .child(div().w(px(7.)).h(px(7.)).rounded_full().bg(p.ok))
        .child(label("Reqora GPUI", 10., p.ink_faint))
        .child(div().ml_auto().child(label("⌘↩ 发送 · ⌘K 搜索 · ⌘S 保存 · ⌘` 控制台", 10., p.ink_faint)))
}

/// Root workbench view. Holds local view state and the serial workspace;
/// `Intent` dispatch is exposed for action bindings and click handlers.
pub struct AppView {
    workspace: crate::workspace::Workspace,
    state: UiState,
}

impl AppView {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self {
            workspace: crate::workspace::Workspace::start(),
            state: UiState {
                view: SideView::Apis, detail_tab: DetailTab::Debug,
                editor_tab: EditorTab::Params, response_tab: ResponseTab::Body,
                show_console: false, stacked: false,
            },
        }
    }

    pub fn dispatch(&mut self, intent: Intent, cx: &mut Context<Self>) {
        self.workspace.dispatch(intent);
        cx.notify();
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let snap = self.workspace.snapshot();
        match crate::engine::Engine::spec_from_draft(&snap.draft, &snap.snapshot["settings"]) {
            Ok(spec) => self.dispatch(Intent::SendRequest(Box::new(crate::state::WireRequestSpec {
                id: spec.id, name: spec.name, method: spec.method, url: spec.url,
                headers: serde_json::to_value(&spec.headers).unwrap_or_default(),
                query: serde_json::to_value(&spec.query).unwrap_or_default(),
                body: serde_json::to_value(&spec.body).unwrap_or_default(),
                auth: serde_json::to_value(&spec.auth).unwrap_or_default(),
                variables: spec.variables, timeout_secs: spec.timeout_secs,
                follow_redirects: spec.follow_redirects, verify_tls: spec.verify_tls,
                proxy_url: spec.proxy_url, use_cookies: spec.use_cookies,
                http_version: spec.http_version,
            })), cx),
            Err(error) => eprintln!("invalid request draft: {error}"),
        }
    }
}

impl Render for AppView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let snap = self.workspace.snapshot();
        let mode = ThemeMode::from_mode_name(&snap.theme);
        let p = palette(mode);
        let render_cx = Cx {
            snap: &snap, mode,
            view: self.state.view, detail_tab: self.state.detail_tab,
            editor_tab: self.state.editor_tab, response_tab: self.state.response_tab,
            show_console: self.state.show_console, stacked: self.state.stacked,
        };
        div()
            .size_full().flex().flex_col().bg(p.surface).text_color(p.ink)
            .font_family("-apple-system")
            .child(topbar(&render_cx))
            .child(
                div().flex_1().min_h(px(0.)).flex()
                    .child(rail(&render_cx))
                    .child(sidebar(&render_cx))
                    .child(main_pane(&render_cx)),
            )
            .child(console(&render_cx))
            .child(statusbar(&render_cx))
    }
}
