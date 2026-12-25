//! Native GPUI views. Every control emits an `Intent`; views render only the
//! published workspace snapshot and never perform IO or call `reqora-core`.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Div, ElementId, SharedString, Window, actions, div, px, rgb};
use gpui_kit::component::input::InputEvent;


use crate::state::{DetailTab, EditorTab, Intent, ResponseTab, SideView};
use crate::theme::{ThemeMode, method_color, palette};
use crate::workspace::WorkspaceSnapshot;

pub mod panels;

actions!(reqora_gpui, [SendRequest, SaveRequest, CancelSend, ToggleConsole, ToggleTheme]);


/// Local view-selection state owned by the root view; authoritative workspace
/// state lives in the serial `Workspace`.
/// Click/action payload routed through the root view, avoiding any global mutable UI state.
pub struct DispatchIntent(pub Intent);

pub struct Cx<'a> {
    pub snap: &'a WorkspaceSnapshot,
    pub mode: ThemeMode,
    pub view: SideView,
    pub detail_tab: DetailTab,
    pub editor_tab: EditorTab,
    pub response_tab: ResponseTab,
    pub show_console: bool,
    pub stacked: bool,
    pub dispatch: Option<std::sync::Arc<dyn Fn(Intent) + Send + Sync>>,
    pub url_input: &'a gpui_kit::Entity<InputState>,
}

fn label(text: impl Into<SharedString>, size: f32, color: gpui_kit::Rgba) -> Div {
    div().child(
        gpui_kit::component::label::Label::new(text)
            .text_size(px(size))
            .text_color(color),
    )
}

type ClickFn = std::sync::Arc<dyn Fn() + Send + Sync>;

fn on_intent(cx: &Cx<'_>, make: impl Fn() -> Intent + Send + Sync + 'static) -> Option<ClickFn> {
    cx.dispatch.as_ref().map(|d| {
        let d = std::sync::Arc::clone(d);
        std::sync::Arc::new(move || d(make())) as ClickFn
    })
}

fn apply_click(mut element: Div, handler: Option<ClickFn>) -> Div {
    if let Some(h) = handler {
        element.interactivity().on_click(
            move |_: &gpui_kit::ClickEvent, _: &mut gpui_kit::Window, _: &mut gpui_kit::App| h(),
        );
    }
    element
}

fn action_chip(
    cx: &Cx<'_>,
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> Button {
    let handler = on_intent(cx, make);
    let mut b = Button::new(id).label(text).secondary();
    if let Some(h) = handler {
        b = b.on_click(move |_, _, _| h());
    }
    b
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
        .child(apply_click(
            div().ml(px(8.)).h(px(28.)).px(px(9.))
                .flex().items_center().gap(px(6.))
                .rounded(px(7.)).border_1().border_color(p.border).bg(p.surface)
                .child(label("搜索", 11., p.ink_soft))
                .child(label("⌘K", 10., p.ink_faint)),
            on_intent(cx, || Intent::OpenModal("search".into())),
        ))
        .child(div().ml_auto().flex().items_center().gap(px(6.)))
        .child(action_chip(cx, "top-env", "默认环境", || Intent::OpenModal("environment".into())))
        .child(action_chip(cx, "top-import", "导入", || Intent::OpenModal("import-export".into())))
        .child(action_chip(cx, "top-export", "导出", || Intent::OpenModal("import-export".into())))
        .child(action_chip(cx, "top-console", "控制台", || Intent::ToggleConsole))
        .child(action_chip(cx, "top-ai", "AI 生成", || Intent::SetDetailTab(DetailTab::Edit)))
        .child(action_chip(cx, "top-settings", "设置", || Intent::OpenModal("settings".into())))
        .child(action_chip(cx, "top-theme", if cx.mode == ThemeMode::Dark { "☀" } else { "☾" }, || Intent::ToggleTheme))
        .child(action_chip(cx, "top-trash", "回收站", || Intent::OpenModal("trash".into())))
        .child(action_chip(cx, "top-mcp", "MCP", || Intent::OpenModal("mcp".into())))
        .child(action_chip(cx, "top-grpc", "gRPC", || Intent::OpenModal("grpc".into())))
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
        let cell = div().w(px(32.)).h(px(32.)).rounded(px(8.))
            .bg(if active { p.brand[0] } else { p.surface_muted })
            .flex().items_center().justify_center()
            .child(label(glyph, 12., if active { p.brand[5] } else { p.ink_faint }));
        col = col.child(apply_click(cell, on_intent(cx, move || Intent::SetView(item))));
    }
    let theme_btn = div().w(px(32.)).h(px(32.)).rounded(px(8.))
        .flex().items_center().justify_center()
        .child(label(if cx.mode == ThemeMode::Dark { "☀" } else { "☾" }, 14., p.ink_faint));
    let settings_btn = div().w(px(32.)).h(px(32.)).rounded(px(8.))
        .flex().items_center().justify_center()
        .child(label("⚙", 14., p.ink_faint));
    col.child(div().mt_auto())
        .child(apply_click(theme_btn, on_intent(cx, || Intent::ToggleTheme)))
        .child(apply_click(settings_btn, on_intent(cx, || Intent::OpenModal("settings".into()))))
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
                    let id = item.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                    let row = div().flex().items_center().gap(px(7.)).pl(px(22.)).pr(px(8.)).py(px(6.))
                        .rounded(px(6.))
                        .child(
                            div().w(px(46.)).flex().justify_center()
                                .child(label(method, 9.5, method_color(method, cx.mode))),
                        )
                        .child(label(name, 11.5, p.ink_soft));
                    tree = tree.child(apply_click(row, on_intent(cx, move || Intent::SelectRequest(id.clone()))));
                }
            }
        }
    } else {
        tree = tree.child(label("暂无集合", 11., p.ink_faint));
    }
    div()
        .w(px(272.)).flex_shrink_0().flex().flex_col()
        .border_r_1().border_color(p.border).bg(p.surface)
        .child(apply_click(
            div().mx(px(10.)).mt(px(10.)).mb(px(8.)).h(px(30.))
                .flex().items_center().gap(px(8.)).px(px(9.))
                .rounded(px(7.)).border_1().border_color(p.border).bg(p.surface_muted)
                .child(label("搜索接口 / 用例…", 11., p.ink_faint)),
            on_intent(cx, || Intent::OpenModal("search".into())),
        ))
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
        let id = tab.id.clone();
        let cell = div().max_w(px(220.)).flex().items_center().gap(px(7.))
            .px(px(12.)).border_r_1().border_color(p.border)
            .bg(if active { p.surface } else { p.surface_muted })
            .child(label(&tab.method, 9.5, method_color(&tab.method, cx.mode)))
            .child(label(&tab.name, 11.5, if active { p.ink } else { p.ink_faint }));
        row = row.child(apply_click(cell, on_intent(cx, move || Intent::SelectRequest(id.clone()))));
    }
    let plus = div().px(px(10.)).flex().items_center().child(label("+", 14., p.ink_faint));
    row.child(apply_click(plus, on_intent(cx, || Intent::NewRequest)))
}

/// 38px detail sub-tabs (文档/编辑/调试/运行历史/修订/压测/用例/Mock).
pub fn detail_tabs(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut row = div()
        .h(px(38.)).flex().items_center().gap(px(2.)).flex_shrink_0()
        .border_b_1().border_color(p.border).bg(p.surface);
    for tab in DetailTab::ALL {
        let active = cx.detail_tab == tab;
        let cell = div().h_full().flex().items_center().px(px(12.))
            .border_b(if active { px(2.) } else { px(0.) })
            .border_color(if active { p.brand[5] } else { p.border })
            .child(label(tab.label(), 12., if active { p.brand[5] } else { p.ink_faint }));
        row = row.child(apply_click(cell, on_intent(cx, move || Intent::SetDetailTab(tab))));
    }
    let split = div().ml_auto().pr(px(8.)).child(label(if cx.stacked { "⊟" } else { "◫" }, 11., p.ink_faint));
    row.child(apply_click(split, on_intent(cx, || Intent::ToggleSplitLayout)))
}

/// Request bar + resolved-URL bar + config tabs + form body.
pub fn request_editor(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let draft = &cx.snap.draft;
    let method = draft.get("method").and_then(|v| v.as_str()).unwrap_or("GET");
    let mut cfg = div()
        .h(px(36.)).flex().items_stretch().gap(px(2.)).px(px(8.)).flex_shrink_0()
        .border_b_1().border_color(p.border);
    for tab in EditorTab::ALL {
        let active = cx.editor_tab == tab;
        let cell = div().flex().items_center().px(px(10.))
            .border_b(if active { px(2.) } else { px(0.) })
            .border_color(if active { p.brand[5] } else { p.border })
            .child(label(tab.label(), 11., if active { p.brand[5] } else { p.ink_faint }));
        cfg = cfg.child(apply_click(cell, on_intent(cx, move || Intent::SetEditorTab(tab))));
    }
    let settings = cx.snap.snapshot.get("settings").cloned().unwrap_or(serde_json::Value::Null);
    let draft = cx.snap.draft.clone();
    let send_draft = draft.clone();
    let send_intent = on_intent(cx, move || {
        let spec = crate::engine::spec_from_draft(&send_draft, &settings)
            .unwrap_or_else(|_| reqora_core::models::RequestSpec {
                id: String::new(), name: String::new(), method: "GET".into(),
                url: String::new(), headers: Vec::new(), query: Vec::new(),
                body: reqora_core::models::BodySpec::None, auth: reqora_core::models::AuthSpec::None,
                variables: Default::default(), timeout_secs: None, follow_redirects: None,
                verify_tls: None, proxy_url: None, use_cookies: None, http_version: None,
            });
        let rows = |key: &str| -> Vec<serde_json::Value> {
            send_draft.get(key).and_then(serde_json::Value::as_array).cloned().unwrap_or_default()
        };
        Intent::SendRequest(Box::new(crate::state::WireRequestSpec {
            id: spec.id, name: spec.name, method: spec.method, url: spec.url,
            headers: rows("headers"), query: rows("query"),
            body: send_draft.get("body").cloned().unwrap_or(serde_json::Value::Null),
            auth: send_draft.get("auth").cloned().unwrap_or(serde_json::Value::Null),
            variables: spec.variables, timeout_secs: spec.timeout_secs,
            follow_redirects: spec.follow_redirects, verify_tls: spec.verify_tls,
            proxy_url: spec.proxy_url, use_cookies: spec.use_cookies,
            http_version: spec.http_version,
        }))
    });
    let send = if cx.snap.is_sending {
        let mut b = Button::new("editor-cancel").label("取消").danger();
        if let Some(h) = on_intent(cx, || Intent::CancelSend(String::new())) {
            b = b.on_click(move |_, _, _| h());
        }
        b
    } else {
        let mut b = Button::new("editor-send").label("发送").primary();
        if let Some(h) = send_intent { b = b.on_click(move |_, _, _| h()); }
        b
    };
    let snap = cx.snap.snapshot.clone();
    let mut save = Button::new("editor-save").label("保存").secondary();
    if let Some(h) = on_intent(cx, move || Intent::SaveSnapshot(Box::new(snap.clone()))) {
        save = save.on_click(move |_, _, _| h());
    }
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
                    div().flex_1().min_w(px(0.)).h(px(34.)).flex().items_center().gap(px(6.))
                        .px(px(11.)).rounded(px(7.))
                        .border_1().border_color(p.border).bg(p.surface_muted)
                        .child(Input::new(cx.url_input).id("request-url-input").h(px(30.)).flex_1()),
                )
                .child(send)
                .child(save),
        )
        .child(
            div().flex().items_center().gap(px(8.)).px(px(12.)).py(px(5.))
                .border_b_1().border_color(p.border).bg(p.surface)
                .child(label("{}", 11., p.ink_faint))
                .child(div().w(px(144.)).px(px(6.)).py(px(3.)).rounded(px(5.)).border_1().border_color(p.border)
                    .child(label(draft.get("name").and_then(serde_json::Value::as_str).unwrap_or(""), 11., p.ink)))
                .child(label("→", 11., p.ink_faint))
                .child(div().flex_1().child(label(draft.get("url").and_then(serde_json::Value::as_str).unwrap_or(""), 10.5, p.ink_soft)))
                .child(label("TLS 开 · 30s", 10., p.ink_faint)),
        )
        .child(cfg)
        .child(editor_tab_body(cx))
}

fn editor_tab_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let draft = &cx.snap.draft;
    let rows = |key: &str| -> Vec<serde_json::Value> {
        draft.get(key).and_then(serde_json::Value::as_array).cloned().unwrap_or_default()
    };
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col().p(px(12.)).gap(px(6.));
    let fields: (&str, &str) = match cx.editor_tab {
        EditorTab::Params => ("query", "参数名"),
        EditorTab::Headers => ("headers", "请求头"),
        _ => ("", ""),
    };
    if !fields.0.is_empty() {
        col = col.child(
            div().flex().gap(px(8.)).pb(px(4.)).border_b_1().border_color(p.border)
                .child(div().w(px(24.)).child(label("☑", 11., p.ink_faint)))
                .child(div().flex_1().child(label(fields.1, 11., p.ink_soft)))
                .child(div().flex_1().child(label("值", 11., p.ink_soft))),
        );
        let items = rows(fields.0);
        for item in &items {
            let k = item.get("key").and_then(serde_json::Value::as_str).unwrap_or("");
            let v = item.get("value").and_then(serde_json::Value::as_str).unwrap_or("");
            let enabled = item.get("enabled").and_then(serde_json::Value::as_bool).unwrap_or(true);
            col = col.child(
                div().flex().items_center().gap(px(8.)).py(px(5.))
                    .child(label(if enabled { "☑" } else { "☐" }, 11., if enabled { p.brand[5] } else { p.ink_faint }))
                    .child(div().flex_1().child(label(k, 11.5, p.ink)))
                    .child(div().flex_1().child(label(v, 11.5, p.ink_soft))),
            );
        }
        if items.is_empty() {
            col = col.child(label("暂无行，点击下方「新增行」添加", 11., p.ink_faint));
        }
        col = col.child(action_chip(cx, "editor-add-row", "新增行", || Intent::SetDraftField("__add_row".into(), fields.0.into())));
        return col;
    }
    match cx.editor_tab {
        EditorTab::Body => {
            let body_type = draft.get("body").and_then(|v| v.get("type")).and_then(serde_json::Value::as_str).unwrap_or("none");
            let content = draft.get("body").and_then(|v| v.get("content")).and_then(serde_json::Value::as_str).unwrap_or("");
            col = col.child(
                div().flex().gap(px(6.))
                    .child(action_chip(cx, "body-none", "none", || Intent::SetDraftField("body.type".into(), "none".into())))
                    .child(action_chip(cx, "body-json", "json", || Intent::SetDraftField("body.type".into(), "json".into())))
                    .child(action_chip(cx, "body-text", "text", || Intent::SetDraftField("body.type".into(), "text".into())))
                    .child(action_chip(cx, "body-form", "form", || Intent::SetDraftField("body.type".into(), "form".into())))
                    .child(label(body_type, 11., p.brand[5])),
            );
            col.child(div().flex_1().min_h(px(0.)).p(px(10.)).rounded(px(6.))
                .border_1().border_color(p.border).bg(p.code_bg)
                .child(label(if content.is_empty() { "请求体内容" } else { content }, 11.5, p.code_ink)))
        }
        EditorTab::Auth => {
            let auth_type = draft.get("auth").and_then(|v| v.get("type")).and_then(serde_json::Value::as_str).unwrap_or("none");
            col.child(label("鉴权方式", 11., p.ink_soft))
                .child(div().flex().gap(px(6.))
                    .child(action_chip(cx, "auth-none", "无", || Intent::SetDraftField("auth.type".into(), "none".into())))
                    .child(action_chip(cx, "auth-bearer", "Bearer", || Intent::SetDraftField("auth.type".into(), "bearer".into())))
                    .child(action_chip(cx, "auth-basic", "Basic", || Intent::SetDraftField("auth.type".into(), "basic".into())))
                    .child(label(auth_type, 11., p.brand[5])))
                .child(label("私密凭据由本机保险库加密保存，不进入日志", 10.5, p.ink_faint))
        }
        EditorTab::Scripts => col.child(label("前置 / 后置脚本：使用受限 JS 运行时执行", 11., p.ink_faint)),
        EditorTab::Assertions => col.child(label("断言：校验状态码、响应头与 JSON 字段", 11., p.ink_faint)),
        EditorTab::Settings => col.child(label("超时、重定向、TLS、代理与协议设置", 11., p.ink_faint)),
        _ => col,
    }
}

/// 11 response sub-tabs, status badge and body pane.
pub fn response_viewer(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut tabs = div().flex_1().min_w(px(0.)).flex().items_center().gap(px(2.));
    for tab in ResponseTab::ALL {
        let active = cx.response_tab == tab;
        let cell = div().px(px(8.)).py(px(6.))
            .border_b(if active { px(2.) } else { px(0.) })
            .border_color(if active { p.brand[5] } else { p.border })
            .child(label(tab.label(), 10.5, if active { p.brand[5] } else { p.ink_faint }));
        tabs = tabs.child(apply_click(cell, on_intent(cx, move || Intent::SetResponseTab(tab))));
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

fn debug_split_or_detail(cx: &Cx<'_>) -> Div {
    match cx.detail_tab {
        DetailTab::Debug | DetailTab::Edit => debug_split(cx),
        _ => div(),
    }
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
        .child(debug_split_or_detail(cx))
        .child(panels::detail_content(cx))
}

pub fn console(cx: &Cx<'_>) -> Div {
    if !cx.show_console { return div(); }
    let p = palette(cx.mode);
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col().gap(px(3.));
    for line in cx.snap.logs.iter().rev().take(20) {
        col = col.child(label(line.as_str(), 10.5, p.ink_soft));
    }
    if cx.snap.logs.is_empty() {
        col = col.child(label("发送请求后将在此显示日志", 10.5, p.ink_faint));
    }
    div().h(px(140.)).flex_shrink_0().flex().flex_col()
        .border_t_1().border_color(p.border).bg(p.surface_muted).p(px(10.))
        .child(label("控制台日志", 11., p.ink_soft))
        .child(col)
}

pub fn statusbar(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    div().h(px(26.)).flex_shrink_0().flex().items_center().gap(px(14.)).px(px(12.))
        .border_t_1().border_color(p.border).bg(p.surface)
        .child(div().w(px(7.)).h(px(7.)).rounded_full().bg(p.ok))
        .child(label("Reqora GPUI", 10., p.ink_faint))
        .child(div().ml_auto().child(label("⌘↩ 发送 · ⌘K 搜索 · ⌘S 保存 · ⌘` 控制台", 10., p.ink_faint)))
}

/// Root workbench view. All state lives in the serial workspace snapshot;
/// `Intent` dispatch is exposed for action bindings and click handlers.
pub struct AppView {
    workspace: crate::workspace::Workspace,
    refresh_subscribed: std::sync::atomic::AtomicBool,
    url_input: gpui_kit::Entity<InputState>,
    _url_subscription: gpui_kit::Subscription,
}

impl AppView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let workspace = crate::workspace::Workspace::start();
        workspace.dispatch(Intent::LoadWorkspace);
        let url_input = cx.new(|cx| InputState::new(window, cx).placeholder("https://example.com/api"));
        let sender = workspace.sender();
        let _url_subscription = cx.subscribe(&url_input, move |_this, input, event: &InputEvent, _cx| {
            if matches!(event, InputEvent::PressEnter { .. }) || matches!(event, InputEvent::Change) {
                let _ = sender.send(Intent::SetUrl(input.read(_cx).value().to_string()));
            }
        });
        Self {
            workspace,
            refresh_subscribed: std::sync::atomic::AtomicBool::new(false),
            url_input,
            _url_subscription,
        }
    }

    pub fn dispatch(&mut self, intent: Intent, cx: &mut Context<Self>) {
        self.workspace.dispatch(intent);
        cx.notify();
    }
}

impl Render for AppView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snap = self.workspace.snapshot();
        let mode = ThemeMode::from_mode_name(&snap.theme);
        let sender = self.workspace.sender();
        let dispatch = Some(std::sync::Arc::new(move |intent: Intent| {
            let _ = sender.send(intent);
        }) as std::sync::Arc<dyn Fn(Intent) + Send + Sync>);
        // Subscribe to published snapshots on a background thread and coalesce
        // notifications onto the GPUI main thread so every dispatched intent
        // repaints the native view.
        if self.refresh_subscribed.compare_exchange(false, true, std::sync::atomic::Ordering::Relaxed, std::sync::atomic::Ordering::Relaxed).is_ok() {
            let rx = self.workspace.subscribe();
            cx.spawn(async move |this, cx| {
                while rx.recv().is_ok() {
                    let _ = this.update(cx, |_, cx| cx.notify());
                }
            }).detach();
        }
        let p = palette(mode);
        let render_cx = Cx {
            snap: &snap, mode,
            view: SideView::from(snap.view.as_str()),
            detail_tab: DetailTab::from(snap.detail_tab.as_str()),
            editor_tab: EditorTab::from(snap.editor_tab.as_str()),
            response_tab: ResponseTab::from(snap.response_tab.as_str()),
            show_console: snap.show_console,
            stacked: snap.stacked,
            dispatch,
            url_input: &self.url_input,
        };
        div()
            .size_full().flex().flex_col().bg(p.surface).text_color(p.ink)
            .font_family("-apple-system")
            .child(topbar(&render_cx))
            .child(
                div().flex_1().min_h(px(0.)).flex()
                    .child(rail(&render_cx))
                    .child(div().flex_1().min_w(px(0.)).flex()
                        .child(sidebar(&render_cx))
                        .child(panels::sidebar_content(&render_cx)))
                    .child(main_pane(&render_cx)),
            )
            .child(console(&render_cx))
            .child(statusbar(&render_cx))
            .child(panels::modal_overlay(&render_cx))
    }
}

pub fn editor_tab_body_for_modal(modal: panels::Modal, cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    match modal {
        panels::Modal::Search => {
            let q = &cx.snap.search_query;
            div().flex().flex_col().gap(px(8.))
                .child(div().h(px(32.)).px(px(10.)).flex().items_center()
                    .rounded(px(6.)).border_1().border_color(p.border).bg(p.surface_muted)
                    .child(label(if q.is_empty() { "输入关键字…" } else { q.as_str() }, 11.5, if q.is_empty() { p.ink_faint } else { p.ink })))
                .child(label("按集合 / 接口 / 用例检索工作区实体", 10.5, p.ink_faint))
        }
        panels::Modal::Environment => {
            let envs = cx.snap.snapshot.get("environments").and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
            let mut col = div().flex().flex_col().gap(px(4.));
            for env in &envs {
                let name = env.get("name").and_then(serde_json::Value::as_str).unwrap_or("环境");
                col = col.child(div().px(px(8.)).py(px(6.)).rounded(px(6.)).bg(p.surface_muted)
                    .child(label(name, 11.5, p.ink)));
            }
            if envs.is_empty() { col = col.child(label("暂无环境，变量可在请求中通过 {{key}} 引用", 10.5, p.ink_faint)); }
            col
        }
        panels::Modal::Settings => {
            let settings = &cx.snap.snapshot["settings"];
            let timeout = settings.get("timeoutSecs").and_then(serde_json::Value::as_u64).unwrap_or(30);
            let verify = settings.get("verifyTls").and_then(serde_json::Value::as_bool).unwrap_or(true);
            div().flex().flex_col().gap(px(6.))
                .child(label(format!("请求超时: {timeout}s"), 11.5, p.ink))
                .child(label(format!("TLS 校验: {}", if verify { "开启" } else { "关闭" }), 11.5, p.ink))
                .child(label("主题与存储由本机配置与 SQLite 管理", 10.5, p.ink_faint))
        }
        panels::Modal::ImportExport => div().flex().gap(px(8.))
            .child(action_chip(cx, "import-openapi", "OpenAPI", || Intent::OpenModal("import-export".into())))
            .child(action_chip(cx, "import-postman", "Postman", || Intent::OpenModal("import-export".into())))
            .child(action_chip(cx, "import-curl", "cURL", || Intent::OpenModal("import-export".into()))),
        panels::Modal::ErrorLog => {
            let mut col = div().flex().flex_col().gap(px(4.));
            for line in cx.snap.logs.iter().rev().take(8) {
                col = col.child(label(line.as_str(), 10.5, p.ink_soft));
            }
            if cx.snap.logs.is_empty() { col = col.child(label("暂无日志", 10.5, p.ink_faint)); }
            col
        }
        _ => div().child(label("原生对话框", 10.5, p.ink_faint)),
    }
}
