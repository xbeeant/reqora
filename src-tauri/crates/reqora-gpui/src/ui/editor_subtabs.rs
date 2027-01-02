//! Editor sub-tabs and modals brought to parity with Web:
//! `ScriptEditor.tsx`, `AssertionEditor.tsx`, `SettingsPanel.tsx`,
//! `BodyEditor.tsx` (+ FormData/Binary/GraphQL), `BulkEditModal.tsx` and the
//! bearer JWT inspector card from `RequestEditor.tsx`.
//!
//! These views only consume the published snapshot and emit `Intent`s.

use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, Position, Textarea};
use gpui_kit::{BoxShadow, ClipboardItem, Div, ElementId, FontWeight, Rgba, SharedString, div, px};
use serde_json::{Value, json};

use crate::state::Intent;
use crate::theme::{Palette, palette};

use super::Cx;
use super::context_menu::ContextMenuTarget;
use super::widgets::{self, BtnKind, ScrollExt};

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

fn tone(
    text: impl Into<SharedString>,
    color: Rgba,
    bg: Rgba,
    icon_name: Option<IconName>,
) -> Div {
    let mut el = div()
        .px(px(7.))
        .py(px(2.))
        .rounded(px(5.))
        .bg(bg)
        .flex()
        .items_center()
        .gap(px(4.));
    if let Some(name) = icon_name {
        el = el.child(widgets::icon(name, 12., color));
    }
    el.child(widgets::raw_label(text, 10., color))
}

fn attach_picker(
    element: Div,
    dispatch: Option<Arc<dyn Fn(Intent) + Send + Sync>>,
    target: ContextMenuTarget,
) -> Div {
    widgets::apply_click_window(element, move |event, _window, _app| {
        crate::ui::context_menu::dispatch_open(&dispatch, target.clone(), event.position());
    })
}

/// Bordered form select rendered as a button that opens the shared picker.
fn picker_box(
    cx: &Cx<'_>,
    current: impl Into<gpui_kit::SharedString>,
    target: ContextMenuTarget,
    height: f32,
) -> Div {
    let el = widgets::select_box_trigger(cx, current, height, false);
    attach_picker(el, cx.dispatch.clone(), target)
}

/// Borderless select embedded inside a form-data table cell.
fn cell_picker(cx: &Cx<'_>, current: impl Into<String>, target: ContextMenuTarget, p: &Palette) -> Div {
    let current: String = current.into();
    let el = div()
        .h(px(36.))
        .w_full()
        .px(px(4.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(2.))
        .child(widgets::raw_label(current, 11., p.ink))
        .child(widgets::icon(IconName::ChevronDown, 10., p.ink_faint));
    attach_picker(el, cx.dispatch.clone(), target)
}

fn button_enabled(
    cx: &Cx<'_>,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    primary: bool,
    enabled: bool,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> gpui_kit::AnyElement {
    if enabled {
        widgets::wb_button(
            cx,
            id,
            if primary { BtnKind::Primary } else { BtnKind::Ghost },
            None,
            label,
            make,
        )
        .into_any_element()
    } else {
        let p = palette(cx.mode);
        let raw: SharedString = label.into();
        let aria: SharedString = raw.clone();
        let (bg, fg) = if primary {
            (p.brand[5], gpui_kit::rgb(0xFFFFFF))
        } else {
            (p.surface, p.ink_faint)
        };
        let mut el = div()
            .h(px(34.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .px(px(14.))
            .rounded(px(7.))
            .bg(bg)
            .opacity(0.5)
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD);
        if !primary {
            el = el.border_1().border_color(p.border);
        }
        el.child(widgets::raw_label(raw, 12., fg))
            .id(id)
            .role(gpui_kit::Role::Button)
            .aria_label(aria)
            .into_any_element()
    }
}

fn chip_button(
    cx: &Cx<'_>,
    icon_name: Option<IconName>,
    label: impl Into<SharedString>,
    height: f32,
    enabled: bool,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> Div {
    let p = palette(cx.mode);
    let raw: SharedString = label.into();
    let mut el = div()
        .h(px(height))
        .px(px(8.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(4.))
        .rounded(px(7.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .text_size(px(10.))
        .text_color(p.ink_soft);
    if let Some(name) = icon_name {
        el = el.child(widgets::icon(name, 12., p.ink_soft));
    }
    el = el.child(widgets::raw_label(raw, 10., p.ink_soft));
    if enabled {
        widgets::clickable(cx, el, make)
    } else {
        el.opacity(0.5)
    }
}

/// Render multi-line monospace text as stacked rows so line breaks are always
/// visible (used for disabled/fallback code areas and JWT/JSON previews).
fn multiline_mono(text: &str, size: f32, color: Rgba, line_height: f32) -> Div {
    let mut col = div().flex().flex_col();
    for line in text.split('\n') {
        if line.is_empty() {
            col = col.child(div().h(px(line_height)));
        } else {
            col = col.child(div().h(px(line_height)).child(widgets::raw_mono(line, size, color)));
        }
    }
    col
}

/// Styled textarea bound to a registered `TextareaState` when present.
fn textarea_element(cx: &Cx<'_>, id: &str, height: f32, aria: &str) -> Option<Div> {
    let p = palette(cx.mode);
    cx.textareas.get(id).map(|state| {
        div().flex_1().min_w(px(0.)).h(px(height)).child(
            Textarea::new(state)
                .h(px(height))
                .w_full()
                .text_size(px(11.5))
                .line_height(px(19.))
                .font_family("Menlo")
                .text_color(p.code_ink)
                .bg(p.code_bg.alpha(0.))
                .bordered(false)
                .appearance(false)
                .aria_label(SharedString::from(aria.to_string())),
        )
    })
}

fn code_area(cx: &Cx<'_>, id: &str, height: f32, placeholder: &str, aria: &str) -> Div {
    let p = palette(cx.mode);
    let content = textarea_element(cx, id, height, aria).unwrap_or_else(|| {
        div()
            .flex_1()
            .min_w(px(0.))
            .h(px(height))
            .p(px(10.))
            .child(multiline_mono(placeholder, 11.5, p.ink_faint, 19.))
    });
    let area = div()
        .flex()
        .h(px(height))
        .w_full()
        .rounded(px(8.))
        .border_1()
        .border_color(p.border)
        .bg(p.code_bg)
        .overflow_hidden()
        .child(content);
    if cx.var_menu.is_some_and(|menu| menu.input_id == id) {
        super::editor::var_field(cx, id, area)
    } else {
        area
    }
}

fn segment_control(
    cx: &Cx<'_>,
    items: &[(&'static str, String)],
    active: &str,
    make: fn(&'static str) -> Intent,
) -> Div {
    let p = palette(cx.mode);
    let mut seg = div()
        .flex()
        .items_center()
        .gap(px(1.))
        .p(px(2.))
        .rounded(px(6.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface_muted);
    for (key, label_text) in items {
        let key_ref = *key;
        let active_cell = *key == active;
        let fg = if active_cell { p.brand[6] } else { p.ink_faint };
        let cell = div()
            .px(px(9.))
            .py(px(3.))
            .rounded(px(4.))
            .text_size(px(10.))
            .line_height(px(14.))
            .text_color(fg)
            .font_weight(FontWeight::SEMIBOLD)
            .when(active_cell, |el| {
                el.bg(p.surface).shadow(vec![BoxShadow::new(
                    px(0.),
                    px(1.),
                    gpui_kit::hsla(0., 0., 0., 0.08),
                )
                .blur_radius(px(2.))])
            })
            .child(widgets::raw_label(label_text.clone(), 10., fg));
        seg = seg.child(widgets::clickable(cx, cell, move || make(key_ref)));
    }
    seg
}

// ---------------------------------------------------------------------------
// ScriptEditor.tsx (#133 / #134)
// ---------------------------------------------------------------------------

const SCRIPT_HELPERS: [(&str, &str); 24] = [
    ("getVar(name)", "读取环境变量"),
    ("setVar(name, value)", "写变量，pre 中会影响 {{VAR}}"),
    ("unsetVar(name)", "删除变量"),
    ("getHeader(name)", "读取请求头"),
    ("setHeader(name, value)", "注入 / 覆盖请求头"),
    ("unsetHeader(name)", "删除请求头"),
    ("getQuery(name)", "读取查询参数"),
    ("setQuery(name, value)", "注入 / 覆盖查询参数"),
    ("setUrl(url)", "改写请求 URL"),
    ("setBody(value)", "改写请求体（对象自动转 JSON）"),
    ("log(...values)", "写入 Script Logs"),
    ("test(name, fn)", "命名测试，结果进 Tests 页"),
    ("assert(cond, msg)", "断言，失败使 test 标红"),
    ("response", "后置专用：status / body / headers / text"),
    ("json(path)", "后置专用：$.data.items[0].id"),
    ("header(name)", "后置专用：读响应头"),
    ("uuid()", "生成 UUID"),
    ("now()", "毫秒时间戳"),
    ("timestamp()", "ISO 时间"),
    ("randomHex(n)", "随机十六进制串"),
    ("base64(text)", "Base64 编码"),
    ("base64url(text)", "URL 安全 Base64"),
    ("await sha256(text)", "SHA-256（异步）"),
    ("await hmac(alg, key, text)", "HMAC 签名（异步）"),
];

fn sample_script(phase: &str) -> &'static str {
    if phase == "post" {
        "// 后置脚本：请求完成后执行，可读 response\nlog(\"status = \" + response.status);\n\ntest(\"状态码 2xx\", function () {\n  assert(response.ok, \"服务器返回 \" + response.status);\n});\n\ntest(\"返回体含 data 字段\", function () {\n  assert(json(\"$.json.hello\") !== undefined, \"缺少 data\");\n});"
    } else {
        "// 前置脚本：在请求交给 Rust 发出之前执行\nsetHeader(\"X-Trace-Id\", uuid());\nsetVar(\"sentAt\", String(now()));\nlog(\"prepared at \" + getVar(\"sentAt\"));"
    }
}

fn insert_script_text(
    entity: &Option<gpui_kit::Entity<gpui_kit::component::input::TextareaState>>,
    dispatch: &Option<Arc<dyn Fn(Intent) + Send + Sync>>,
    field: &'static str,
    insert: &str,
    window: &mut gpui_kit::Window,
    app: &mut gpui_kit::App,
) {
    let (value, raw_cursor) = match entity {
        Some(handle) => {
            let state = handle.read(app);
            (state.value().to_string(), state.cursor())
        }
        None => (String::new(), 0),
    };
    let mut cursor = raw_cursor.min(value.len());
    while cursor > 0 && !value.is_char_boundary(cursor) {
        cursor -= 1;
    }
    let next = crate::codec_tools::insert_at_offset(&value, cursor, insert);
    let caret = (cursor + insert.len()).min(next.len());
    let line = next[..caret].matches('\n').count() as u32;
    let line_start = next[..caret].rfind('\n').map(|index| index + 1).unwrap_or(0);
    let column = next[line_start..caret].chars().count() as u32;
    if let Some(handle) = entity {
        handle.update(app, |state, cx| {
            state.set_value(next.clone(), window, cx);
            state.set_cursor_position(Position::new(line, column), window, cx);
        });
    }
    if let Some(dispatch) = dispatch {
        dispatch(Intent::SetDraftField(field.to_string(), next));
    }
}

fn insert_handler(
    entity: Option<gpui_kit::Entity<gpui_kit::component::input::TextareaState>>,
    dispatch: Option<Arc<dyn Fn(Intent) + Send + Sync>>,
    field: &'static str,
    insert: String,
) -> impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static {
    move |_event, window, app| {
        insert_script_text(&entity, &dispatch, field, &insert, window, app);
    }
}

fn clear_handler(
    entity: Option<gpui_kit::Entity<gpui_kit::component::input::TextareaState>>,
    dispatch: Option<Arc<dyn Fn(Intent) + Send + Sync>>,
    field: &'static str,
) -> impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static {
    move |_event, window, app| {
        if let Some(handle) = &entity {
            handle.update(app, |state, cx| {
                state.set_value(String::new(), window, cx);
                state.set_cursor_position(Position::new(0, 0), window, cx);
            });
        }
        if let Some(dispatch) = &dispatch {
            dispatch(Intent::SetDraftField(field.to_string(), String::new()));
        }
    }
}

pub fn script_editor(cx: &Cx<'_>, phase: &str) -> Div {
    let p = palette(cx.mode);
    let is_post = phase == "post";
    let field = if is_post { "postScript" } else { "preScript" };
    let area_id = if is_post { "draft.postScript" } else { "draft.preScript" };
    let value = cx.snap.draft.get(field).and_then(Value::as_str).unwrap_or("").to_string();
    let lines = value.matches('\n').count() + 1;
    let entity = cx.textareas.get(area_id).cloned();
    let dispatch = cx.dispatch.clone();
    let collapse_key = format!("script.{phase}.helpersCollapsed");
    let collapsed = cx.snap.modal_fields.get(&collapse_key).map(String::as_str) == Some("1");

    // ---- bar: pre-request.js / tests.js · line badge · sandbox · actions ----
    let sandbox_tip = cx.t("testing.script.sandbox.title");
    let sandbox = div().ml_auto().flex().items_center().child(
        div()
            .id(format!("script-sandbox-{phase}"))
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(SharedString::from(sandbox_tip.clone()))
                    .build(window, cx)
            })
            .child(widgets::raw_label(cx.t("testing.script.sandbox"), 10.5, p.ink_faint)),
    );
    let mut bar = div()
        .h(px(32.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(8.))
        .border_b_1()
        .border_color(p.border)
        .bg(p.surface_muted)
        .px(px(10.))
        .text_size(px(10.5))
        .text_color(p.ink_faint)
        .overflow_hidden()
        .child(widgets::icon(IconName::Code, 14., p.ink_faint))
        .child(widgets::raw_mono(if is_post { "tests.js" } else { "pre-request.js" }, 10.5, p.ink_faint))
        .child(widgets::mini_badge(
            cx.t("testing.script.lines").replace("{count}", &lines.to_string()),
            &p,
        ))
        .child(sandbox);

    if !value.trim().is_empty() {
        let clear_el = div()
            .w(px(24.))
            .h(px(24.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(7.))
            .child(widgets::icon(IconName::RotateCcw, 12., p.ink_faint));
        bar = bar.child(widgets::clickable_tip_window(
            cx,
            clear_el,
            format!("script-clear-{phase}"),
            cx.t("testing.script.clear"),
            clear_handler(entity.clone(), dispatch.clone(), field),
        ));
    } else {
        let sample_el = div()
            .h(px(24.))
            .px(px(8.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded(px(7.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(widgets::icon(IconName::Plus, 12., p.ink_soft))
            .child(widgets::raw_label(cx.t("testing.script.insertSample"), 10., p.ink_soft));
        bar = bar.child(widgets::clickable_tip_window(
            cx,
            sample_el,
            format!("script-sample-{phase}"),
            cx.t("testing.script.insertSample"),
            insert_handler(entity.clone(), dispatch.clone(), field, sample_script(phase).to_string()),
        ));
    }

    let has_library = cx
        .snap
        .snapshot
        .get("scriptLibrary")
        .and_then(Value::as_array)
        .map(|items| !items.is_empty())
        .unwrap_or(false);
    if has_library {
        let library_el = div()
            .h(px(24.))
            .max_w(px(144.))
            .px(px(4.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(2.))
            .rounded(px(4.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface.alpha(0.))
            .overflow_hidden()
            .child(widgets::raw_label(cx.t("testing.script.library"), 10., p.ink_soft))
            .child(widgets::icon(IconName::ChevronDown, 10., p.ink_soft));
        let phase_owned = phase.to_string();
        let library_entity = entity.clone();
        let library_dispatch = dispatch.clone();
        let library_handler = move |event: &gpui_kit::ClickEvent,
                                    _window: &mut gpui_kit::Window,
                                    app: &mut gpui_kit::App| {
            let caret = library_entity.as_ref().map(|handle| {
                let state = handle.read(app);
                let value = state.value().to_string();
                let mut cursor = state.cursor().min(value.len());
                while cursor > 0 && !value.is_char_boundary(cursor) {
                    cursor -= 1;
                }
                cursor
            });
            crate::ui::context_menu::dispatch_open(
                &library_dispatch,
                ContextMenuTarget::ScriptLibraryPicker {
                    phase: phase_owned.clone(),
                    caret,
                },
                event.position(),
            );
        };
        bar = bar.child(widgets::clickable_tip_window(
            cx,
            library_el,
            format!("script-library-{phase}"),
            cx.t("testing.script.library.title"),
            library_handler,
        ));
    }

    if !value.trim().is_empty() {
        let phase_save = phase.to_string();
        bar = bar.child(widgets::icon_button(
            cx,
            format!("script-save-{phase}"),
            IconName::BookMarked,
            24.,
            12.,
            false,
            Some(SharedString::from(cx.t("testing.script.save.title"))),
            move || {
                Intent::EditorOp(json!({
                    "op": "script-save-open",
                    "phase": phase_save.clone(),
                }))
            },
        ));
    } else {
        bar = bar.child(
            div()
                .w(px(24.))
                .h(px(24.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .opacity(0.4)
                .child(widgets::icon(IconName::BookMarked, 12., p.ink_faint)),
        );
    }

    // ---- editor: gutter + textarea ----
    let mut gutter = div()
        .w(px(38.))
        .h(px(300.))
        .flex_shrink_0()
        .border_r_1()
        .border_color(p.border)
        .bg(p.surface_muted)
        .py(px(10.))
        .pr(px(8.))
        .flex()
        .flex_col()
        .items_end()
        .overflow_hidden();
    for line in 1..=lines {
        gutter = gutter.child(
            div()
                .h(px(19.))
                .child(widgets::raw_mono(line.to_string(), 11., p.ink_faint)),
        );
    }
    let aria_key = if is_post { "testing.script.aria.post" } else { "testing.script.aria.pre" };
    let placeholder_key = if is_post {
        "testing.script.placeholder.post"
    } else {
        "testing.script.placeholder.pre"
    };
    let aria = cx.t(aria_key);
    let fallback_placeholder = cx.t(placeholder_key);
    let content = textarea_element(cx, area_id, 300., &aria).unwrap_or_else(|| {
        div()
            .flex_1()
            .min_w(px(0.))
            .h(px(300.))
            .p(px(10.))
            .child(multiline_mono(&fallback_placeholder, 11.5, p.ink_faint, 19.))
    });
    let editor = div()
        .flex()
        .flex_1()
        .min_h(px(0.))
        .overflow_hidden()
        .child(gutter)
        .child(content);
    let main = div()
        .h(px(332.))
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .rounded(px(8.))
        .border_1()
        .border_color(p.border)
        .bg(p.code_bg)
        .overflow_hidden()
        .child(bar)
        .child(editor);

    let mut layout = div().flex().gap(px(10.)).min_h(px(260.)).child(main);

    if collapsed {
        let reopen_el = div()
            .h(px(28.))
            .px(px(8.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded(px(7.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(widgets::icon(IconName::BookOpen, 12., p.ink_soft))
            .child(widgets::raw_label("Helper", 10., p.ink_soft));
        layout = layout.child(widgets::clickable(cx, reopen_el, move || {
            Intent::SetModalField(collapse_key.clone(), "0".into())
        }));
    } else {
        let collapse_el = div().ml_auto().child(widgets::icon_button(
            cx,
            format!("script-helpers-collapse-{phase}"),
            IconName::X,
            20.,
            12.,
            false,
            Some(SharedString::from(cx.t("testing.script.helpers.collapse"))),
            move || Intent::SetModalField(collapse_key.clone(), "1".into()),
        ));
        let head = div()
            .px(px(11.))
            .py(px(9.))
            .border_b_1()
            .border_color(p.border)
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(10.5))
            .font_weight(FontWeight::BOLD)
            .text_color(p.ink_soft)
            .child(widgets::icon(IconName::BookOpen, 14., p.ink_soft))
            .child(widgets::raw_label(cx.t("testing.script.helpers"), 10.5, p.ink_soft))
            .child(collapse_el);

        let filter_key = format!("script.{phase}.filter");
        let filter_text = cx.snap.modal_fields.get(&filter_key).cloned().unwrap_or_default();
        let filter_norm = filter_text.trim().to_lowercase();
        let filter = div()
            .p(px(8.))
            .border_b_1()
            .border_color(p.border)
            .child(widgets::input_box(
                cx,
                &format!("modal:{filter_key}"),
                &cx.t("testing.script.search.placeholder"),
                28.,
            ));

        let mut list = div()
            .flex_1()
            .min_h(px(0.))
            .scroll_y()
            .p(px(5.))
            .flex()
            .flex_col();
        let mut shown = 0usize;
        for (index, (signature, description)) in SCRIPT_HELPERS.iter().enumerate() {
            let haystack = format!("{signature} {description}").to_lowercase();
            if !filter_norm.is_empty() && !haystack.contains(&filter_norm) {
                continue;
            }
            shown += 1;
            let row = div()
                .w_full()
                .px(px(7.))
                .py(px(5.))
                .rounded(px(5.))
                .flex()
                .flex_col()
                .items_start()
                .child(widgets::raw_mono(*signature, 10.5, p.brand[6]))
                .child(widgets::raw_label(*description, 10., p.ink_faint));
            let tip = cx
                .t("testing.script.insertHelper.title")
                .replace("{signature}", signature);
            list = list.child(widgets::clickable_tip_window(
                cx,
                row,
                format!("script-helper-{phase}-{index}"),
                tip,
                insert_handler(entity.clone(), dispatch.clone(), field, (*signature).to_string()),
            ));
        }
        if shown == 0 {
            list = list.child(
                div()
                    .px(px(8.))
                    .py(px(12.))
                    .child(widgets::raw_label(cx.t("testing.script.noMatch"), 10., p.ink_faint)),
            );
        }
        let side = div()
            .w(px(196.))
            .h(px(332.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .rounded(px(8.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .overflow_hidden()
            .child(head)
            .child(filter)
            .child(list);
        layout = layout.child(side);
    }
    layout
}

/// Save-to-script-library prompt body (`testing.script.prompt.title`).
pub fn script_save_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let phase = cx.snap.modal_fields.get("script.save.phase").map(String::as_str).unwrap_or("pre");
    let is_post = phase == "post";
    let field = if is_post { "postScript" } else { "preScript" };
    let snippet_key = if is_post {
        "testing.script.snippet.post"
    } else {
        "testing.script.snippet.pre"
    };
    let name = cx.snap.modal_fields.get("script.saveName").cloned().unwrap_or_default();
    let code = cx.snap.draft.get(field).and_then(Value::as_str).unwrap_or("").to_string();
    let default_name = cx.t(snippet_key);
    let enabled = !name.trim().is_empty() && !code.trim().is_empty();
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(widgets::raw_label(
            cx.t("testing.script.prompt.title"),
            10.5,
            p.ink_soft,
        ))
        .child(widgets::input_box(cx, "modal:script.saveName", &default_name, 30.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(8.))
                .child(widgets::button(cx, "script-save-cancel", cx.t("request.editor.cancel"), || {
                    Intent::CloseModal
                }))
                .child(button_enabled(
                    cx,
                    "script-save-submit",
                    cx.t("request.editor.save"),
                    true,
                    enabled,
                    || Intent::EditorOp(json!({ "op": "script-save" })),
                )),
        )
}

// ---------------------------------------------------------------------------
// AssertionEditor.tsx (#135 / #136)
// ---------------------------------------------------------------------------

fn rule_input(cx: &Cx<'_>, id: &str, placeholder: &str, mono: bool, aria: &str) -> Div {
    let p = palette(cx.mode);
    if let Some(state) = cx.inputs.get(id) {
        let mut input = Input::new(state)
            .id(format!("in-{id}"))
            .h(px(32.))
            .w_full()
            .px(px(8.))
            .text_size(px(11.))
            .text_color(p.ink)
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .rounded(px(6.))
            .aria_label(SharedString::from(aria.to_string()));
        if mono {
            input = input.font_family("Menlo");
        }
        div().w_full().min_w(px(0.)).child(input)
    } else {
        let mut el = div()
            .h(px(32.))
            .w_full()
            .px(px(8.))
            .flex()
            .items_center()
            .rounded(px(6.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface);
        el = el.child(if mono {
            widgets::raw_mono(placeholder, 11., p.ink_faint)
        } else {
            widgets::raw_label(placeholder, 11., p.ink_faint)
        });
        el
    }
}

fn disabled_rule_box(value: &str, placeholder: &str, mono: bool, p: &Palette) -> Div {
    let shown = if value.trim().is_empty() {
        placeholder.to_string()
    } else {
        value.to_string()
    };
    let el = div()
        .h(px(32.))
        .w_full()
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(px(6.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .opacity(0.4);
    el.child(if mono {
        widgets::raw_mono(shown, 11., p.ink)
    } else {
        widgets::raw_label(shown, 11., p.ink)
    })
}

fn bare_name_input(cx: &Cx<'_>, id: &str, placeholder: &str) -> Div {
    let p = palette(cx.mode);
    if let Some(state) = cx.inputs.get(id) {
        div().flex_1().min_w(px(0.)).child(
            Input::new(state)
                .id(format!("in-{id}"))
                .h(px(28.))
                .px(px(4.))
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.ink)
                .bg(p.ink.alpha(0.))
                .border_1()
                .border_color(p.ink.alpha(0.))
                .rounded(px(4.))
                .aria_label(SharedString::from(cx.t("testing.assert.name.aria"))),
        )
    } else {
        div()
            .flex_1()
            .min_w(px(0.))
            .px(px(4.))
            .child(widgets::raw_label(placeholder, 11.5, p.ink_faint))
    }
}

fn rule_field(label_text: String, child: Div, p: &Palette) -> Div {
    div()
        .flex_1()
        .min_w(px(118.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(widgets::raw_text(label_text, 10., p.ink_soft, FontWeight::SEMIBOLD))
        .child(child)
}

fn assertion_result<'a>(row: &Value, id: &str, results: &'a [Value]) -> Option<&'a Value> {
    if !id.is_empty()
        && let Some(found) = results
            .iter()
            .find(|result| result.get("id").and_then(Value::as_str) == Some(id))
    {
        return Some(found);
    }
    let label = crate::assertion_tools::assertion_label(row);
    let name = row.get("name").and_then(Value::as_str).unwrap_or("");
    results.iter().find(|result| {
        if result.get("source").and_then(Value::as_str) == Some("expect") {
            return false;
        }
        if result
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty())
        {
            return false;
        }
        let result_name = result.get("name").and_then(Value::as_str).unwrap_or("");
        (!name.trim().is_empty() && result_name == name) || result_name == label
    })
}

fn display_value(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

pub fn assertion_editor(cx: &Cx<'_>, results: &[Value]) -> Div {
    let p = palette(cx.mode);
    let draft = &cx.snap.draft;
    let rows = draft.get("assertions").and_then(Value::as_array).cloned().unwrap_or_default();
    let examples = draft
        .get("doc")
        .and_then(|doc| doc.get("responses"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut col = div().flex().flex_col().gap(px(12.));
    let mut toolbar = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .child(widgets::wb_button(
            cx,
            "assert-add",
            BtnKind::Ghost,
            Some(IconName::Plus),
            cx.t("testing.assert.add"),
            || Intent::EditorOp(json!({ "op": "assertion-add" })),
        ))
        .child(widgets::raw_label(cx.t("testing.assert.quickAdd"), 10., p.ink_faint));
    for rule in crate::assertion_tools::QUICK_RULES.iter() {
        let label_key = rule.label_key.to_string();
        toolbar = toolbar.child(widgets::chip(cx, cx.t(rule.label_key), false, move || {
            Intent::EditorOp(json!({
                "op": "assertion-add-quick",
                "label": label_key.clone(),
            }))
        }));
    }
    if !examples.is_empty() {
        let selected = cx
            .snap
            .modal_fields
            .get("assertion.example")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0)
            .min(examples.len() - 1);
        let options: Vec<(String, String)> = examples
            .iter()
            .enumerate()
            .map(|(index, example)| {
                let name = example
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("Example {}", index + 1));
                (index.to_string(), name)
            })
            .collect();
        let current_label = options[selected].1.clone();
        let picker = picker_box(
            cx,
            current_label,
            ContextMenuTarget::ModalSelect {
                key: "assertion.example".into(),
                title: cx.t("testing.assert.exampleAria"),
                options,
                current: selected.to_string(),
            },
            28.,
        );
        toolbar = toolbar
            .child(div().w(px(180.)).flex_shrink_0().child(picker))
            .child(chip_button(
                cx,
                Some(IconName::Sparkles),
                cx.t("testing.assert.fromExample"),
                28.,
                true,
                || Intent::EditorOp(json!({ "op": "assertion-generate-example" })),
            ));
    }
    col = col.child(toolbar);

    if rows.is_empty() {
        let text = format!(
            "{} Assertions {} Tests {}",
            cx.t("testing.assert.empty.pre"),
            cx.t("testing.assert.empty.mid"),
            cx.t("testing.assert.empty.post"),
        );
        col = col.child(
            div()
                .rounded(px(7.))
                .bg(p.surface_muted)
                .px(px(11.))
                .py(px(9.))
                .text_center()
                .child(widgets::raw_label(text, 10.5, p.ink_faint)),
        );
    } else {
        let source_options: Vec<(String, String)> = crate::assertion_tools::SOURCES
            .iter()
            .map(|(value, label_text, _, _)| (value.to_string(), label_text.to_string()))
            .collect();
        let op_options: Vec<(String, String)> = crate::assertion_tools::OPS
            .iter()
            .map(|(value, key, _)| (value.to_string(), cx.t(key)))
            .collect();
        let mut list = div().flex().flex_col().gap(px(8.));
        for (index, row) in rows.iter().enumerate() {
            let id = row.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let materialized = crate::assertion_tools::materialize_assertion(row);
            let enabled = materialized.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            let source = materialized.get("source").and_then(Value::as_str).unwrap_or("status").to_string();
            let path = materialized.get("path").and_then(Value::as_str).unwrap_or("$").to_string();
            let op = materialized.get("op").and_then(Value::as_str).unwrap_or("eq").to_string();
            let value = materialized.get("value").and_then(Value::as_str).unwrap_or("").to_string();
            let needs_value = crate::assertion_tools::op_needs_value(&op);
            let no_path = crate::assertion_tools::source_has_no_path(&source);
            let result = assertion_result(&materialized, &id, results);

            let toggle_id = id.clone();
            let delete_id = id.clone();
            let mut top = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(widgets::clickable(
                    cx,
                    div()
                        .w(px(14.))
                        .h(px(14.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(widgets::checkbox(enabled, &p)),
                    move || {
                        Intent::ToggleRowEnabled(
                            "assertions".into(),
                            toggle_id.clone(),
                            (!enabled).to_string(),
                        )
                    },
                ))
                .child(widgets::mini_badge(format!("#{}", index + 1), &p));
            let name_id = super::row_input_id("assertions", &id, "name");
            let name_placeholder = super::placeholder_for(&name_id);
            top = top.child(bare_name_input(cx, &name_id, &name_placeholder));
            top = top.child(if !enabled {
                tone(cx.t("testing.skipped"), p.ink_faint, p.surface_muted, None)
            } else if let Some(outcome) = result {
                if outcome.get("ok").and_then(Value::as_bool).unwrap_or(false) {
                    tone("PASS", p.ok, p.ok_soft, Some(IconName::CircleCheck))
                } else {
                    tone("FAIL", p.danger, p.danger_soft, Some(IconName::CircleX))
                }
            } else {
                widgets::raw_label(cx.t("testing.notRun"), 10., p.ink_faint)
            });
            top = top.child(widgets::icon_button(
                cx,
                format!("assert-del-{id}"),
                IconName::Trash,
                24.,
                14.,
                false,
                Some(SharedString::from(cx.t("testing.db.assert.delete"))),
                move || Intent::DeleteRow("assertions".into(), delete_id.clone()),
            ));

            let source_label = crate::assertion_tools::SOURCES
                .iter()
                .find(|(value, _, _, _)| *value == source)
                .map(|(_, label_text, _, _)| *label_text)
                .unwrap_or("Status")
                .to_string();
            let source_picker = picker_box(
                cx,
                source_label,
                ContextMenuTarget::RowSelect {
                    target: "assertions".into(),
                    row_id: id.clone(),
                    field: "source".into(),
                    title: cx.t("testing.assert.source.aria"),
                    options: source_options.clone(),
                    current: source.clone(),
                },
                32.,
            );
            let source_path = crate::assertion_tools::source_path_label(&source);
            let path_cell = if no_path {
                disabled_rule_box(&path, source_path, true, &p)
            } else {
                let path_id = super::row_input_id("assertions", &id, "path");
                rule_input(cx, &path_id, source_path, true, &cx.t("testing.assert.path.aria"))
            };
            let op_label = crate::assertion_tools::OPS
                .iter()
                .find(|(value, _, _)| *value == op)
                .map(|(_, key, _)| cx.t(key))
                .unwrap_or_else(|| op.clone());
            let op_picker = picker_box(
                cx,
                op_label,
                ContextMenuTarget::RowSelect {
                    target: "assertions".into(),
                    row_id: id.clone(),
                    field: "op".into(),
                    title: cx.t("testing.assert.op.aria"),
                    options: op_options.clone(),
                    current: op,
                },
                32.,
            );
            let value_cell = if !needs_value {
                disabled_rule_box(&value, &cx.t("testing.assert.value.none"), true, &p)
            } else {
                let value_id = super::row_input_id("assertions", &id, "value");
                let placeholder = cx.t("testing.assert.value.placeholder");
                rule_input(cx, &value_id, &placeholder, true, &placeholder)
            };
            let grid = div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .mt(px(9.))
                .child(rule_field(cx.t("testing.label.source"), source_picker, &p))
                .child(rule_field(cx.t("testing.label.path"), path_cell, &p))
                .child(rule_field(cx.t("testing.label.op"), op_picker, &p))
                .child(rule_field(cx.t("testing.label.value"), value_cell, &p));

            let mut card = div()
                .flex()
                .flex_col()
                .rounded(px(9.))
                .border_1()
                .border_color(p.border)
                .px(px(11.))
                .py(px(10.))
                .bg(p.surface)
                .when(!enabled, |el| el.opacity(0.55))
                .child(top)
                .child(grid);
            if let Some(outcome) = result
                && !outcome.get("ok").and_then(Value::as_bool).unwrap_or(false)
            {
                let actual = display_value(outcome.get("actual"));
                let text = if actual.is_empty() {
                    outcome.get("message").and_then(Value::as_str).unwrap_or("").to_string()
                } else {
                    cx.t("testing.assert.actual").replace("{value}", &actual)
                };
                if !text.is_empty() {
                    card = card.child(div().mt(px(8.)).child(widgets::raw_label(text, 10.5, p.danger)));
                }
            }
            list = list.child(card);
        }
        col = col.child(list);
    }

    let hint = format!(
        "{} $.a.b[0].c {} FAIL {}",
        cx.t("testing.assert.hint.pre"),
        cx.t("testing.assert.hint.mid"),
        cx.t("testing.assert.hint.post"),
    );
    col = col.child(widgets::hint_card(hint, &p)).child(graphql_subscription_card(cx));
    col
}

fn graphql_subscription_card(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let vm = crate::graphql_subscription::subscription_view_model(
        cx.snap.modal_fields.get("graphql.sub").map(String::as_str),
    );
    let running = matches!(vm.status.as_str(), "connecting" | "initializing" | "subscribed");
    let mut header = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .child(widgets::raw_label("GraphQL Subscription", 11., p.ink))
        .child(chip_button(cx, Some(IconName::Play), "WS 订阅", 24., !running, || {
            Intent::ProtocolOp(json!({ "op": "graphql-sub-start", "transport": "ws" }))
        }))
        .child(chip_button(cx, Some(IconName::Play), "SSE 订阅", 24., !running, || {
            Intent::ProtocolOp(json!({ "op": "graphql-sub-start", "transport": "sse" }))
        }))
        .child(chip_button(cx, Some(IconName::Square), "停止订阅", 24., running || vm.visible, || {
            Intent::ProtocolOp(json!({ "op": "graphql-sub-stop" }))
        }));
    if vm.visible {
        header = header.child(widgets::raw_pill(format!("{} · {}", vm.transport.to_uppercase(), vm.status_label), p.brand[6], p.brand[0]));
    }
    let mut card = div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .p(px(10.))
        .child(header);
    if vm.visible {
        card = card.child(widgets::raw_mono(format!("已合并 {} 条消息", vm.message_count), 10., p.ink_faint));
        if !vm.error.is_empty() {
            card = card.child(widgets::raw_label(vm.error.clone(), 10.5, p.danger));
        }
        if !vm.merged_pretty.is_empty() {
            card = card.child(widgets::raw_mono(vm.merged_pretty.clone(), 10.5, p.ink));
        }
        for (at, kind, summary) in &vm.timeline {
            card = card.child(widgets::raw_mono(format!("{at} [{kind}] {summary}"), 10., p.ink_soft));
        }
    } else {
        card = card.child(widgets::raw_label(
            "将当前 subscription 查询一键通过 WebSocket (graphql-transport-ws) 或 SSE 发起订阅，实时合并增量数据。",
            10.,
            p.ink_faint,
        ));
    }
    card
}

// ---------------------------------------------------------------------------
// SettingsPanel.tsx (#137)
// ---------------------------------------------------------------------------

/// Web `variablesFrom`: walk enabled variables of the active environment in
/// insertion order, later duplicates overwrite earlier values, and keep the
/// `secret` flag so callers can never reveal private values.
fn active_environment_variables(snapshot: &Value, none_label: &str) -> (String, Vec<(String, String, bool)>) {
    let envs = snapshot
        .get("environments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let active_id = snapshot.get("activeEnvironmentId").and_then(Value::as_str).unwrap_or("");
    let active_env = envs
        .iter()
        .find(|env| env.get("id").and_then(Value::as_str) == Some(active_id));
    let env_name = active_env
        .and_then(|env| env.get("name"))
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| none_label.to_string());
    let mut vars: Vec<(String, String, bool)> = Vec::new();
    if let Some(env) = active_env {
        for var in env.get("variables").and_then(Value::as_array).into_iter().flatten() {
            let enabled = var.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            let key = var.get("key").and_then(Value::as_str).unwrap_or("").trim().to_string();
            if !enabled || key.is_empty() {
                continue;
            }
            let value = var.get("value").and_then(Value::as_str).unwrap_or("").to_string();
            let secret = var.get("secret").and_then(Value::as_bool).unwrap_or(false);
            if let Some(existing) = vars.iter_mut().find(|(entry, _, _)| entry == &key) {
                existing.1 = value;
                existing.2 = secret;
            } else {
                vars.push((key, value, secret));
            }
        }
    }
    (env_name, vars)
}

/// Masked display for an environment variable. Secret variables stay masked
/// even when the operator toggled "show values" on.
fn displayed_variable_value(value: &str, secret: bool, show_values: bool) -> String {
    if secret || !show_values {
        "•".repeat(value.chars().count().clamp(4, 12))
    } else {
        value.to_string()
    }
}

pub fn settings_panel(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let draft = &cx.snap.draft;
    let settings = cx.snap.snapshot.get("settings").cloned().unwrap_or_else(|| json!({}));
    let mut col = div().max_w(px(768.)).flex().flex_col().gap(px(16.));

    // 1) description + folder
    let description = div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(widgets::raw_label(
            cx.t("request.editor.settings.description.label"),
            10.5,
            p.ink_soft,
        ))
        .child(widgets::input_box(
            cx,
            "draft.description",
            &cx.t("request.editor.settings.description.placeholder"),
            30.,
        ));
    let folder = div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(widgets::raw_label(
            cx.t("request.editor.settings.folder.label"),
            10.5,
            p.ink_soft,
        ))
        .child(widgets::input_box(
            cx,
            "draft.folder",
            &cx.t("request.editor.settings.folder.placeholder"),
            30.,
        ));
    col = col.child(div().flex().gap(px(12.)).child(description).child(folder));

    // 2) HTTP version
    let version = draft
        .get("httpVersion")
        .and_then(Value::as_str)
        .unwrap_or("auto")
        .to_string();
    let version_items = [
        ("auto", cx.t("request.editor.httpVersion.auto")),
        ("http1", "HTTP/1.1".to_string()),
        ("http2", "HTTP/2".to_string()),
        ("http3", "HTTP/3".to_string()),
    ];
    col = col.child(
        div()
            .border_t_1()
            .border_color(p.border)
            .pt(px(16.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(widgets::raw_label(
                        cx.t("request.editor.settings.httpVersion.label"),
                        10.5,
                        p.ink_soft,
                    ))
                    .child(tone(
                        cx.t("request.editor.settings.perRequest.override"),
                        p.ink_faint,
                        p.surface_sunken,
                        None,
                    )),
            )
            .child(segment_control(
                cx,
                &version_items,
                &version,
                |key| Intent::SetDraftField("httpVersion".into(), key.into()),
            ))
            .child(widgets::raw_label(
                cx.t("request.editor.settings.httpVersion.hint"),
                10.5,
                p.ink_faint,
            ))
            .child(widgets::hint_card(
                cx.t("request.editor.settings.http3.hint"),
                &p,
            )),
    );

    // 3) SSE streaming mode
    let stream = draft.get("stream").and_then(Value::as_str).unwrap_or("auto").to_string();
    let stream_items = [
        ("auto", cx.t("request.editor.stream.auto")),
        ("on", cx.t("request.editor.stream.on")),
        ("off", cx.t("request.editor.stream.off")),
    ];
    let stream_hint_key = match stream.as_str() {
        "on" => "request.editor.stream.on.hint",
        "off" => "request.editor.stream.off.hint",
        _ => "request.editor.stream.auto.hint",
    };
    let stream_hint = format!(
        "{}{}{}node examples/sse-server.mjs{}",
        cx.t("request.editor.settings.stream.hint.1"),
        cx.t("request.editor.settings.stream.hint.strong"),
        cx.t("request.editor.settings.stream.hint.2"),
        cx.t("request.editor.settings.stream.hint.3"),
    );
    col = col.child(
        div()
            .border_t_1()
            .border_color(p.border)
            .pt(px(16.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(widgets::raw_label(
                        cx.t("request.editor.settings.stream.label"),
                        10.5,
                        p.ink_soft,
                    ))
                    .child(tone(
                        cx.t("request.editor.settings.perRequest"),
                        p.ink_faint,
                        p.surface_sunken,
                        None,
                    )),
            )
            .child(segment_control(cx, &stream_items, &stream, |key| {
                Intent::SetDraftField("stream".into(), key.into())
            }))
            .child(widgets::raw_label(cx.t(stream_hint_key), 10.5, p.ink_faint))
            .child(widgets::hint_card(stream_hint, &p)),
    );

    // 4) active environment variables
    let (env_name, vars) = active_environment_variables(&cx.snap.snapshot, &cx.t("request.editor.settings.env.none"));
    let show_values = cx
        .snap
        .modal_fields
        .get("settings.env.show")
        .map(String::as_str)
        == Some("1");
    let env_label = cx
        .t("request.editor.settings.env.label")
        .replace("{name}", &env_name)
        .replace("{count}", &vars.len().to_string());
    let toggle_label = if show_values {
        cx.t("request.editor.settings.env.hide")
    } else {
        cx.t("request.editor.settings.env.show")
    };
    let toggle_icon = if show_values { IconName::EyeOff } else { IconName::Eye };
    let env_header = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .child(widgets::raw_label(env_label, 10.5, p.ink_soft))
        .child(chip_button(cx, Some(toggle_icon), toggle_label, 24., true, move || {
            Intent::SetModalField(
                "settings.env.show".into(),
                if show_values { "0".into() } else { "1".into() },
            )
        }))
        .child(chip_button(
            cx,
            None,
            cx.t("request.editor.settings.env.manage"),
            24.,
            true,
            || Intent::OpenModal("environment".into()),
        ));

    let mut table = div()
        .rounded(px(8.))
        .border_1()
        .border_color(p.border)
        .overflow_hidden()
        .flex()
        .flex_col();
    if vars.is_empty() {
        table = table.child(
            div()
                .px(px(8.))
                .py(px(16.))
                .flex()
                .justify_center()
                .child(widgets::raw_label(
                    cx.t("request.editor.settings.env.empty"),
                    10.5,
                    p.ink_faint,
                )),
        );
    } else {
        let total = vars.len();
        for (index, (key, value, secret)) in vars.iter().enumerate() {
            let shown = displayed_variable_value(value, *secret, show_values);
            let row = div()
                .flex()
                .items_center()
                .when(index + 1 < total, |el| el.border_b_1().border_color(p.border))
                .child(
                    div()
                        .w(px(240.))
                        .flex_shrink_0()
                        .px(px(10.))
                        .py(px(6.))
                        .child(widgets::raw_mono(format!("{{{{{key}}}}}"), 11., p.brand[6])),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .px(px(10.))
                        .py(px(6.))
                        .child(widgets::raw_mono(shown, 11., p.ink)),
                );
            table = table.child(row);
        }
    }
    col = col.child(
        div()
            .border_t_1()
            .border_color(p.border)
            .pt(px(16.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(env_header)
            .child(table),
    );

    // 5) summary hint
    let timeout = settings.get("timeoutSecs").and_then(Value::as_u64).unwrap_or(30);
    let redirects = settings.get("followRedirects").and_then(Value::as_bool).unwrap_or(true);
    let verify_tls = settings.get("verifyTls").and_then(Value::as_bool).unwrap_or(true);
    let script_timeout = settings.get("scriptTimeoutMs").and_then(Value::as_u64).unwrap_or(2000);
    let on = cx.t("request.editor.settings.on");
    let off = cx.t("request.editor.settings.off");
    let summary = cx
        .t("request.editor.settings.summary")
        .replace("{timeout}", &timeout.to_string())
        .replace("{redirects}", if redirects { &on } else { &off })
        .replace("{tls}", if verify_tls { &on } else { &off })
        .replace("{script}", &script_timeout.to_string());
    col.child(widgets::hint_card(summary, &p))
}

// ---------------------------------------------------------------------------
// BodyEditor.tsx (#117-125)
// ---------------------------------------------------------------------------

fn form_data_editor(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let draft = &cx.snap.draft;
    let items = draft
        .get("body")
        .and_then(|body| body.get("items"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let placeholder_id = crate::workspace::placeholder_row_id(&items);
    let key_ph = cx.t("request.editor.body.form.keyPlaceholder");
    let value_ph = cx.t("request.editor.body.form.valuePlaceholder");
    let border_soft = p.border.alpha(0.7);
    let count = items
        .iter()
        .filter(|item| {
            !item.get("key").and_then(Value::as_str).unwrap_or("").trim().is_empty()
        })
        .count();
    let toolbar = div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(8.))
        .px(px(8.))
        .py(px(4.))
        .border_b_1()
        .border_color(p.border)
        .bg(p.surface_muted)
        .child(widgets::raw_text(
            cx.t("request.kv.count").replace("{count}", &count.to_string()),
            10.,
            p.ink_faint,
            FontWeight::NORMAL,
        ))
        .child(chip_button(
            cx,
            Some(IconName::ListPlus),
            cx.t("request.kv.bulk"),
            24.,
            true,
            || Intent::EditorOp(json!({ "op": "bulk-open", "target": "formData" })),
        ));
    let header = div()
        .flex()
        .items_center()
        .border_b_1()
        .border_color(p.border)
        .bg(p.surface_muted)
        .text_size(px(10.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.ink_faint)
        .child(
            div()
                .w(px(34.))
                .py(px(6.))
                .flex()
                .justify_center()
                .child(widgets::raw_label(cx.t("request.kv.col.enabled"), 10., p.ink_faint)),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .py(px(6.))
                .pl(px(8.))
                .border_l_1()
                .border_color(border_soft)
                .child(widgets::raw_text("Key", 10., p.ink_faint, FontWeight::MEDIUM)),
        )
        .child(
            div()
                .w(px(72.))
                .py(px(6.))
                .pl(px(8.))
                .border_l_1()
                .border_color(border_soft)
                .child(widgets::raw_label(cx.t("request.form.col.type"), 10., p.ink_faint)),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .py(px(6.))
                .pl(px(8.))
                .border_l_1()
                .border_color(border_soft)
                .child(widgets::raw_label(cx.t("request.form.col.value"), 10., p.ink_faint)),
        )
        .child(div().w(px(34.)));

    let mut rows = items;
    rows.push(json!({
        "id": placeholder_id,
        "key": "",
        "value": "",
        "enabled": true,
        "file": false,
        "fileName": "",
        "contentType": "",
        "type": "text",
    }));
    let total = rows.len();
    let mut body_rows = div().flex().flex_col();
    for (index, row) in rows.iter().enumerate() {
        let id = row.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let enabled = row.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let is_placeholder = id == placeholder_id;
        let is_file = row.get("file").and_then(Value::as_bool).unwrap_or(false)
            || row.get("type").and_then(Value::as_str) == Some("file");
        let file_name = row.get("fileName").and_then(Value::as_str).unwrap_or("").to_string();
        let value = row.get("value").and_then(Value::as_str).unwrap_or("").to_string();
        let toggle_id = id.clone();
        let key_id = super::row_input_id("body", &id, "key");
        let val_id = super::row_input_id("body", &id, "value");
        let type_label = if is_file {
            cx.t("request.form.type.file")
        } else {
            cx.t("request.form.type.text")
        };
        let type_picker = cell_picker(
            cx,
            type_label,
            ContextMenuTarget::RowSelect {
                target: "body".into(),
                row_id: id.clone(),
                field: "type".into(),
                title: cx.t("request.form.type.aria"),
                options: vec![
                    ("text".to_string(), cx.t("request.form.type.text")),
                    ("file".to_string(), cx.t("request.form.type.file")),
                ],
                current: if is_file { "file".into() } else { "text".into() },
            },
            &p,
        );
        let value_cell = if is_file {
            let mut cell = div()
                .flex_1()
                .min_w(px(0.))
                .h(px(36.))
                .flex()
                .items_center()
                .gap(px(4.))
                .px(px(8.))
                .border_l_1()
                .border_color(border_soft);
            if !file_name.is_empty() {
                cell = cell
                    .child(widgets::icon(IconName::Paperclip, 12., p.ink_soft))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .child(widgets::raw_label(file_name.clone(), 10.5, p.ink_soft)),
                    );
                if !value.is_empty() {
                    cell = cell.child(widgets::raw_label(
                        format_bytes((value.len() * 3 / 4) as f64),
                        10.,
                        p.ink_faint,
                    ));
                }
            } else {
                let row_for_pick = id.clone();
                let pick_el = div()
                    .h(px(26.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface)
                    .child(widgets::icon(IconName::Upload, 12., p.ink_soft))
                    .child(widgets::raw_label(cx.t("request.form.pickFile"), 10., p.ink_soft));
                cell = cell.child(widgets::clickable(cx, pick_el, move || {
                    Intent::EditorOp(json!({
                        "op": "pick-form-file",
                        "row_id": row_for_pick.clone(),
                    }))
                }));
            }
            cell
        } else {
            div()
                .flex_1()
                .min_w(px(0.))
                .h(px(36.))
                .flex()
                .items_center()
                .border_l_1()
                .border_color(border_soft)
                .child(super::editor::var_field(
                    cx,
                    &val_id,
                    widgets::table_cell_input(cx, &val_id, &value_ph),
                ))
        };
        let action_cell = if is_file && !file_name.is_empty() {
            div().w(px(34.)).h(px(36.)).flex().items_center().justify_center().child(
                widgets::clickable(
                    cx,
                    div().px(px(4.)).py(px(2.)).child(widgets::raw_label(
                        cx.t("request.form.remove"),
                        10.,
                        p.ink_faint,
                    )),
                    move || {
                        Intent::SetRowField("body".into(), id.clone(), "type".into(), "text".into())
                    },
                ),
            )
        } else if !is_placeholder {
            div().w(px(34.)).h(px(36.)).flex().items_center().justify_center().child(
                widgets::icon_button(
                    cx,
                    format!("body-del-{id}"),
                    IconName::Trash,
                    24.,
                    13.,
                    false,
                    Some(SharedString::from(cx.t("request.kv.delete"))),
                    move || Intent::DeleteBodyItem(id.clone()),
                ),
            )
        } else {
            div().w(px(34.)).h(px(36.))
        };
        let row_el = div()
            .flex()
            .items_center()
            .when(index + 1 < total, |el| el.border_b_1().border_color(border_soft))
            .child(
                div()
                    .w(px(34.))
                    .h(px(36.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(widgets::clickable(
                        cx,
                        div()
                            .w(px(14.))
                            .h(px(14.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(widgets::checkbox(enabled, &p)),
                        move || {
                            Intent::ToggleRowEnabled(
                                "body".into(),
                                toggle_id.clone(),
                                (!enabled).to_string(),
                            )
                        },
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .h(px(36.))
                    .flex()
                    .items_center()
                    .border_l_1()
                    .border_color(border_soft)
                    .child(super::editor::var_field(
                        cx,
                        &key_id,
                        widgets::table_cell_input(cx, &key_id, &key_ph),
                    )),
            )
            .child(
                div()
                    .w(px(72.))
                    .h(px(36.))
                    .flex()
                    .items_center()
                    .border_l_1()
                    .border_color(border_soft)
                    .child(type_picker),
            )
            .child(value_cell)
            .child(action_cell);
        body_rows = body_rows.child(row_el);
    }

    let card = div()
        .rounded(px(6.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(toolbar)
        .child(header)
        .child(body_rows);
    let hint = format!(
        "{} {{VAR}} {} multipart/form-data{}",
        cx.t("request.form.hint.1"),
        cx.t("request.form.hint.2"),
        cx.t("request.form.hint.3"),
    );
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(card)
        .child(widgets::hint_card(hint, &p))
}

fn binary_editor(cx: &Cx<'_>, body: &Value) -> Div {
    let p = palette(cx.mode);
    let data = body.get("data").and_then(Value::as_str).unwrap_or("").to_string();
    let file_name = body.get("fileName").and_then(Value::as_str).unwrap_or("").to_string();
    let has_file = !data.is_empty();
    let first = if has_file {
        let bytes = format_bytes((data.len() * 3 / 4) as f64);
        let file_card = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .px(px(12.))
            .py(px(8.))
            .child(widgets::icon(IconName::Paperclip, 14., p.brand[5]))
            .child(widgets::raw_mono(file_name, 12., p.ink))
            .child(widgets::raw_label(bytes, 10., p.ink_faint))
            .child(widgets::clickable(
                cx,
                div()
                    .ml(px(4.))
                    .px(px(2.))
                    .child(widgets::icon(IconName::X, 14., p.ink_faint)),
                || Intent::EditorOp(json!({ "op": "remove-binary-file" })),
            ));
        div().flex().flex_wrap().items_center().gap(px(12.)).child(file_card)
    } else {
        div().flex().flex_wrap().items_center().gap(px(12.)).child(widgets::wb_button(
            cx,
            "body-binary-pick",
            BtnKind::Ghost,
            Some(IconName::FileUp),
            cx.t("response.binary.pick"),
            || Intent::EditorOp(json!({ "op": "pick-binary-file" })),
        ))
    };
    let content_type = div()
        .max_w(px(384.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(widgets::raw_label("Content-Type", 10.5, p.ink_soft))
        .child(super::editor::var_field(
            cx,
            "body.contentType",
            widgets::styled_input(cx, "body.contentType", "application/octet-stream", 30., 11., true, 6., 8.),
        ));
    let hint = format!(
        "{} application/octet-stream{}",
        cx.t("response.binary.hint"),
        cx.t("response.binary.hintEnd"),
    );
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(first)
        .child(content_type)
        .child(widgets::hint_card(hint, &p))
}

fn graphql_editor(cx: &Cx<'_>, _body: &Value) -> Div {
    let p = palette(cx.mode);
    let introspecting = cx
        .snap
        .modal_fields
        .get("graphql.introspecting")
        .map(String::as_str)
        == Some("1");
    let schema_text = cx.snap.modal_fields.get("graphql.schema").cloned().unwrap_or_default();
    let schema_present = !schema_text.is_empty();
    let error_text = cx.snap.modal_fields.get("graphql.error").cloned().unwrap_or_default();
    let action_label = if introspecting {
        cx.t("request.editor.graphql.introspecting")
    } else if schema_present {
        cx.t("request.editor.graphql.collapse")
    } else {
        cx.t("request.editor.graphql.fetch")
    };
    let action = chip_button(
        cx,
        Some(IconName::WandSparkles),
        action_label,
        24.,
        !introspecting,
        move || {
            Intent::EditorOp(json!({
                "op": if schema_present { "graphql-clear" } else { "graphql-introspect" },
            }))
        },
    );
    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .child(widgets::raw_label("Query", 10.5, p.ink_soft))
        .child(action);
    let query_area = code_area(
        cx,
        "body.query",
        176.,
        "query {\n  user(id: 1) {\n    name\n  }\n}",
        &cx.t("request.editor.graphql.query.aria"),
    );
    let mut col = div().flex().flex_col().gap(px(12.)).child(header).child(query_area);
    if !error_text.is_empty() {
        col = col.child(widgets::raw_label(error_text, 11., p.danger));
    }
    if schema_present
        && let Ok(schema) = serde_json::from_str::<crate::graphql_tools::GqlSchema>(&schema_text)
    {
        let mut outline = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(2.))
            .mb(px(6.))
            .child(widgets::label("Schema 大纲", 10., p.ink_faint))
            .child(widgets::raw_mono(format!(" · Query: {}", schema.query_type), 10., p.ink_faint));
        if let Some(mutation) = &schema.mutation_type {
            outline = outline.child(widgets::raw_mono(
                format!(" · Mutation: {mutation}"),
                10.,
                p.ink_faint,
            ));
        }
        let mut card = div()
            .max_h(px(240.))
            .scroll_y()
            .rounded(px(6.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .p(px(10.))
            .flex()
            .flex_col()
            .child(outline);
        for schema_type in &schema.types {
            let mut type_block = div()
                .mb(px(8.))
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(widgets::raw_mono(schema_type.name.clone(), 12., p.ink))
                        .child(widgets::raw_label(schema_type.kind.clone(), 10., p.ink_faint)),
                );
            let mut fields = div()
                .ml(px(12.))
                .border_l_1()
                .border_color(p.border)
                .pl(px(10.))
                .flex()
                .flex_col();
            for field in &schema_type.fields {
                let mut field_row = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .child(widgets::raw_mono(field.name.clone(), 10., p.ink_soft));
                if !field.args.is_empty() {
                    let args = field
                        .args
                        .iter()
                        .map(|arg| format!("{}: {}", arg.name, arg.arg_type))
                        .collect::<Vec<_>>()
                        .join(", ");
                    field_row = field_row.child(widgets::raw_mono(format!("({args})"), 10., p.ink_faint));
                }
                field_row = field_row.child(widgets::raw_mono(
                    format!(": {}", field.field_type),
                    10.,
                    p.brand[6],
                ));
                fields = fields.child(field_row);
            }
            type_block = type_block.child(fields);
            card = card.child(type_block);
        }
        col = col.child(card);
    }
    col = col
        .child(widgets::raw_label(
            cx.t("request.editor.graphql.variables.label"),
            10.5,
            p.ink_soft,
        ))
        .child(code_area(
            cx,
            "body.variables",
            112.,
            "{\n  \"id\": 1\n}",
            &cx.t("request.editor.graphql.variables.aria"),
        ));
    let hint = format!(
        "{} application/json {} {{ query, variables }}{} {{{{VAR}}}} {}",
        cx.t("request.editor.graphql.hint.1"),
        cx.t("request.editor.graphql.hint.2"),
        cx.t("request.editor.graphql.hint.3"),
        cx.t("request.editor.graphql.hint.4"),
    );
    col.child(widgets::hint_card(hint, &p))
}

pub fn body_editor(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let draft = &cx.snap.draft;
    let kind = super::editor::body_type(draft);
    let body = draft.get("body").cloned().unwrap_or_else(|| json!({ "type": "none" }));
    let type_items = [
        ("none", "none".to_string()),
        ("json", "JSON".to_string()),
        ("raw", "Raw".to_string()),
        ("formUrlEncoded", "x-www-form-urlencoded".to_string()),
        ("formData", "form-data".to_string()),
        ("binary", "Binary".to_string()),
        ("graphql", "GraphQL".to_string()),
    ];
    let segment = div().flex().child(segment_control(cx, &type_items, &kind, |key| {
        Intent::EditorOp(json!({ "op": "set-body-type", "kind": key }))
    }));
    let mut col = div().flex().flex_col().gap(px(12.)).child(segment);

    match kind.as_str() {
        "json" | "raw" => {
            let content = body.get("content").and_then(Value::as_str).unwrap_or("").to_string();
            let json_error = if kind == "json" && !content.trim().is_empty() {
                crate::jsonc::parse_jsonc(&content).err()
            } else {
                None
            };
            let content_type = if kind == "json" {
                "application/json; charset=utf-8".to_string()
            } else {
                let raw_type = body.get("contentType").and_then(Value::as_str).unwrap_or("").to_string();
                if raw_type.is_empty() { "text/plain".to_string() } else { raw_type }
            };
            let mut meta = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(widgets::raw_mono(content_type, 10., p.ink_faint));
            if kind == "json" {
                let enabled = json_error.is_none() && !content.trim().is_empty();
                meta = meta.child(chip_button(
                    cx,
                    Some(IconName::WandSparkles),
                    cx.t("request.editor.body.formatJson"),
                    24.,
                    enabled,
                    || Intent::EditorOp(json!({ "op": "format-json" })),
                ));
            }
            if json_error.is_some() {
                meta = meta.child(tone(
                    cx.t("request.editor.body.jsonHint"),
                    p.warn,
                    p.warn_soft,
                    Some(IconName::Braces),
                ));
            }
            col = col.child(meta);
            if kind == "raw" {
                col = col.child(
                    div()
                        .max_w(px(384.))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(widgets::raw_label("Content-Type", 10.5, p.ink_soft))
                        .child(super::editor::var_field(
                            cx,
                            "body.contentType",
                            widgets::styled_input(cx, "body.contentType", "text/plain", 30., 11., true, 6., 8.),
                        )),
                );
            }
            let placeholder = if kind == "json" {
                "{\n  \"key\": \"value\"\n}".to_string()
            } else {
                cx.t("request.editor.body.rawPlaceholder")
            };
            col = col.child(code_area(
                cx,
                "body.content",
                240.,
                &placeholder,
                &cx.t("request.editor.body.aria"),
            ));
            if let Some(error) = json_error {
                col = col.child(widgets::raw_label(error, 10., p.warn));
            }
        }
        "formUrlEncoded" => {
            let items = body.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
            col = col.child(super::editor::kv_table(
                cx,
                "body",
                &items,
                Some("formUrlEncoded"),
                false,
            ));
        }
        "formData" => {
            col = col.child(form_data_editor(cx));
        }
        "binary" => {
            col = col.child(binary_editor(cx, &body));
        }
        "graphql" => {
            col = col.child(graphql_editor(cx, &body));
        }
        _ => {
            col = col.child(
                div()
                    .rounded(px(7.))
                    .bg(p.surface_muted)
                    .px(px(11.))
                    .py(px(32.))
                    .text_center()
                    .child(widgets::raw_label(
                        cx.t("request.editor.body.none"),
                        10.5,
                        p.ink_faint,
                    )),
            );
        }
    }
    col
}

// ---------------------------------------------------------------------------
// BulkEditModal.tsx (#139)
// ---------------------------------------------------------------------------

pub fn bulk_edit_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let text = cx.snap.modal_fields.get("bulk.text").cloned().unwrap_or_default();
    let format = crate::bulk_tools::BulkFormat::parse(
        cx.snap.modal_fields.get("bulk.format").map(String::as_str).unwrap_or("kv"),
    );
    let case_style = crate::bulk_tools::CaseStyle::parse(
        cx.snap.modal_fields.get("bulk.caseStyle").map(String::as_str).unwrap_or("as-is"),
    );
    let mode = crate::bulk_tools::BulkMode::parse(
        cx.snap.modal_fields.get("bulk.mode").map(String::as_str).unwrap_or("replace"),
    );
    let case_style_raw = cx.snap.modal_fields.get("bulk.caseStyle").cloned().unwrap_or_else(|| "as-is".into());
    let mode_raw = cx.snap.modal_fields.get("bulk.mode").cloned().unwrap_or_else(|| "replace".into());
    let parsed = crate::bulk_tools::parse_bulk_text(&text, format);
    let preview: Vec<crate::bulk_tools::BulkRow> = parsed
        .rows
        .iter()
        .map(|row| crate::bulk_tools::BulkRow {
            key: crate::bulk_tools::apply_case_style(&row.key, case_style),
            value: row.value.clone(),
            description: row.description.clone(),
        })
        .collect();
    let (input_key, hint_key) = match format {
        crate::bulk_tools::BulkFormat::Kv => ("request.bulk.format.kv.input", "request.bulk.format.kv.hint"),
        crate::bulk_tools::BulkFormat::Json => ("request.bulk.format.json.input", "request.bulk.format.json.hint"),
        crate::bulk_tools::BulkFormat::Desc => ("request.bulk.format.desc.input", "request.bulk.format.desc.hint"),
    };

    // ---- format tabs ----
    let mut tabs = div()
        .flex()
        .items_center()
        .gap(px(4.))
        .border_b_1()
        .border_color(p.border)
        .mb(px(4.));
    for (tab_format, label_key) in [
        (crate::bulk_tools::BulkFormat::Kv, "request.bulk.format.kv.label"),
        (crate::bulk_tools::BulkFormat::Json, "request.bulk.format.json.label"),
        (crate::bulk_tools::BulkFormat::Desc, "request.bulk.format.desc.label"),
    ] {
        let active = tab_format == format;
        let next_key = tab_format.as_str().to_string();
        let next_text = if tab_format != format && parsed.error.is_none() && !parsed.rows.is_empty() {
            Some(crate::bulk_tools::serialize_bulk_rows(&parsed.rows, tab_format))
        } else {
            None
        };
        let fg = if active { p.brand[6] } else { p.ink_soft };
        let cell = div()
            .h(px(34.))
            .px(px(12.))
            .flex()
            .items_center()
            .border_b_2()
            .border_color(if active { p.selection_bar } else { p.ink.alpha(0.) })
            .text_size(px(12.))
            .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
            .text_color(fg)
            .child(widgets::raw_label(cx.t(label_key), 12., fg));
        tabs = tabs.child(widgets::clickable_many(cx, cell, move || {
            let mut intents = Vec::new();
            if let Some(converted) = &next_text {
                intents.push(Intent::SetModalField("bulk.text".into(), converted.clone()));
            }
            intents.push(Intent::SetModalField("bulk.format".into(), next_key.clone()));
            intents
        }));
    }

    // ---- left: input ----
    let lines = text.matches('\n').count() + 1;
    let mut gutter = div()
        .w(px(38.))
        .h(px(232.))
        .flex_shrink_0()
        .border_r_1()
        .border_color(p.border)
        .bg(p.surface_muted)
        .py(px(10.))
        .pr(px(8.))
        .flex()
        .flex_col()
        .items_end()
        .overflow_hidden();
    for line in 1..=lines {
        gutter = gutter.child(
            div()
                .h(px(19.))
                .child(widgets::raw_mono(line.to_string(), 11., p.ink_faint)),
        );
    }
    let placeholder_text = match format {
        crate::bulk_tools::BulkFormat::Json => "{\n  \"page\": 1,\n  \"keyword\": \"abc\"\n}".to_string(),
        crate::bulk_tools::BulkFormat::Desc => cx.t("request.bulk.placeholder.desc"),
        crate::bulk_tools::BulkFormat::Kv => "page: 1\nkeyword: abc".to_string(),
    };
    let input_aria = cx.t(input_key);
    let editor_content = textarea_element(cx, "modal:bulk.text", 232., &input_aria).unwrap_or_else(|| {
        div()
            .flex_1()
            .min_w(px(0.))
            .h(px(232.))
            .p(px(10.))
            .child(multiline_mono(&placeholder_text, 11.5, p.ink_faint, 19.))
    });
    let editor = div()
        .flex()
        .h(px(240.))
        .w_full()
        .rounded(px(8.))
        .border_1()
        .border_color(p.border)
        .bg(p.code_bg)
        .overflow_hidden()
        .py(px(4.))
        .child(gutter)
        .child(editor_content);
    let hint_tip = cx.t(hint_key);
    let help = div()
        .id("bulk-format-help")
        .flex()
        .items_center()
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(SharedString::from(hint_tip.clone()))
                .build(window, cx)
        })
        .child(widgets::icon(IconName::CircleQuestionMark, 14., p.ink_faint));
    let input_header = div()
        .mb(px(6.))
        .flex()
        .items_center()
        .gap(px(6.))
        .child(widgets::raw_label(cx.t(input_key), 10.5, p.ink_soft))
        .child(help)
        .child(div().ml_auto().child(widgets::clickable(
            cx,
            div()
                .px(px(2.))
                .py(px(2.))
                .child(widgets::raw_label(cx.t("request.bulk.clear"), 10., p.ink_faint)),
            || Intent::SetModalField("bulk.text".into(), String::new()),
        )));
    let mut left = div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .child(input_header)
        .child(editor)
        .child(div().mt(px(8.)).child(widgets::hint_card(cx.t(hint_key), &p)));
    if let Some(error) = &parsed.error {
        left = left.child(
            div()
                .mt(px(4.))
                .child(widgets::raw_label(error.clone(), 10., p.danger)),
        );
    }
    if parsed.truncated {
        let warning = cx
            .t("request.bulk.truncated")
            .replace("{max}", &crate::bulk_tools::MAX_BULK_ROWS.to_string());
        left = left.child(
            div()
                .mt(px(4.))
                .child(widgets::raw_label(warning, 10., p.warn)),
        );
    }

    // ---- right: preview ----
    let preview_header = div()
        .mb(px(6.))
        .flex()
        .items_center()
        .justify_between()
        .child(widgets::raw_label(cx.t("request.bulk.preview"), 10., p.ink_faint))
        .child(widgets::raw_label(cx.t("request.bulk.preview.cased"), 10., p.ink_faint));
    let preview_box = if preview.is_empty() {
        let empty_text = if parsed.error.is_some() {
            cx.t("request.bulk.preview.unparsable")
        } else {
            cx.t("request.bulk.preview.empty")
        };
        div()
            .h(px(240.))
            .w_full()
            .rounded(px(8.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .flex()
            .items_center()
            .justify_center()
            .px(px(12.))
            .child(widgets::raw_label(empty_text, 10., p.ink_faint))
    } else {
        let border_soft = p.border.alpha(0.7);
        let head = div()
            .flex()
            .items_center()
            .border_b_1()
            .border_color(p.border)
            .bg(p.surface_muted)
            .text_size(px(10.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.ink_faint)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .px(px(8.))
                    .py(px(6.))
                    .child(widgets::raw_label(cx.t("request.bulk.col.key"), 10., p.ink_faint)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .px(px(8.))
                    .py(px(6.))
                    .child(widgets::raw_label(cx.t("request.bulk.col.value"), 10., p.ink_faint)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .px(px(8.))
                    .py(px(6.))
                    .child(widgets::raw_label(cx.t("request.bulk.col.desc"), 10., p.ink_faint)),
            );
        let mut rows = div().flex_1().min_h(px(0.)).scroll_y().flex().flex_col();
        for row in preview.iter().take(100) {
            let value_empty = row.value.is_empty();
            let value_text = if value_empty {
                cx.t("request.bulk.emptyValue")
            } else {
                row.value.clone()
            };
            let desc_empty = row.description.is_empty();
            let desc_text = if desc_empty { "—".to_string() } else { row.description.clone() };
            let row_el = div()
                .flex()
                .border_b_1()
                .border_color(border_soft)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .px(px(8.))
                        .py(px(5.))
                        .overflow_hidden()
                        .child(div().max_w(px(160.)).child(widgets::raw_mono(row.key.clone(), 10.5, p.brand[6]))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .px(px(8.))
                        .py(px(5.))
                        .overflow_hidden()
                        .child(div().max_w(px(160.)).child(widgets::raw_mono(
                            value_text,
                            10.5,
                            if value_empty { p.ink_faint } else { p.ink },
                        ))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .px(px(8.))
                        .py(px(5.))
                        .overflow_hidden()
                        .child(div().max_w(px(160.)).child(widgets::raw_label(
                            desc_text,
                            10.5,
                            if desc_empty { p.ink_faint } else { p.ink },
                        ))),
                );
            rows = rows.child(row_el);
        }
        let mut box_el = div()
            .h(px(240.))
            .w_full()
            .rounded(px(8.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(head)
            .child(rows);
        if preview.len() > 100 {
            let more = cx
                .t("request.bulk.preview.truncated")
                .replace("{count}", &preview.len().to_string());
            box_el = box_el.child(
                div()
                    .px(px(12.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(p.border)
                    .child(widgets::raw_label(more, 10., p.ink_faint)),
            );
        }
        box_el
    };
    let right = div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .child(preview_header)
        .child(preview_box);

    // ---- controls row ----
    let case_options: Vec<(String, String)> = [
        ("as-is", "request.bulk.case.asIs"),
        ("camel", "request.bulk.case.camel"),
        ("pascal", "request.bulk.case.pascal"),
        ("snake", "request.bulk.case.snake"),
    ]
    .iter()
    .map(|(value, key)| (value.to_string(), cx.t(key)))
    .collect();
    let case_label = case_options
        .iter()
        .find(|(value, _)| value == &case_style_raw)
        .map(|(_, label)| label.clone())
        .unwrap_or_else(|| case_options[0].1.clone());
    let case_picker = picker_box(
        cx,
        case_label,
        ContextMenuTarget::ModalSelect {
            key: "bulk.caseStyle".into(),
            title: cx.t("request.bulk.caseStyle.label"),
            options: case_options,
            current: case_style_raw,
        },
        32.,
    );
    let mode_options: Vec<(String, String)> = [
        ("replace", "request.bulk.mode.replace"),
        ("append", "request.bulk.mode.append"),
    ]
    .iter()
    .map(|(value, key)| (value.to_string(), cx.t(key)))
    .collect();
    let mode_label = mode_options
        .iter()
        .find(|(value, _)| value == &mode_raw)
        .map(|(_, label)| label.clone())
        .unwrap_or_else(|| mode_options[0].1.clone());
    let mode_picker = picker_box(
        cx,
        mode_label,
        ContextMenuTarget::ModalSelect {
            key: "bulk.mode".into(),
            title: cx.t("request.bulk.mode.label"),
            options: mode_options,
            current: mode_raw,
        },
        32.,
    );
    let controls = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(12.))
        .pt(px(4.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(widgets::raw_label(cx.t("request.bulk.caseStyle.label"), 10., p.ink_soft))
                .child(div().w(px(160.)).child(case_picker)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(widgets::raw_label(cx.t("request.bulk.mode.label"), 10., p.ink_soft))
                .child(div().w(px(160.)).child(mode_picker)),
        )
        .child(widgets::raw_label(cx.t("request.bulk.note"), 10., p.ink_faint));

    // ---- footer ----
    let status_text = if parsed.error.is_some() {
        cx.t("request.bulk.footer.error")
    } else if parsed.truncated {
        cx.t("request.bulk.footer.countTruncated")
            .replace("{count}", &preview.len().to_string())
            .replace("{max}", &crate::bulk_tools::MAX_BULK_ROWS.to_string())
    } else {
        cx.t("request.bulk.footer.count")
            .replace("{count}", &preview.len().to_string())
    };
    let copied = cx.snap.modal_fields.contains_key("bulk.copied");
    let payload = if parsed.error.is_some() || parsed.rows.is_empty() {
        text.clone()
    } else {
        crate::bulk_tools::serialize_bulk_rows(&parsed.rows, format)
    };
    let safe_payload = crate::redact::redact_free_text(&payload);
    let copy_dispatch = cx.dispatch.clone();
    let copy_label = if copied {
        cx.t("request.bulk.copied")
    } else {
        cx.t("request.bulk.copy")
    };
    let copy_el = div()
        .h(px(34.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .px(px(14.))
        .rounded(px(7.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.ink_soft)
        .child(widgets::icon(
            if copied { IconName::Check } else { IconName::Copy },
            14.,
            p.ink_soft,
        ))
        .child(widgets::raw_label(copy_label, 12., p.ink_soft));
    let copy_el = if text.trim().is_empty() {
        copy_el.opacity(0.5)
    } else {
        widgets::apply_click_app(copy_el, move |app| {
            app.write_to_clipboard(ClipboardItem::new_string(safe_payload.clone()));
            if let Some(dispatch) = &copy_dispatch {
                dispatch(Intent::SetModalField("bulk.copied".into(), "1".into()));
            }
        })
    };
    let can_apply = parsed.error.is_none()
        && (!preview.is_empty() || mode == crate::bulk_tools::BulkMode::Replace);
    let footer = div()
        .border_t_1()
        .border_color(p.border)
        .pt(px(10.))
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().flex_1().min_w(px(0.)).child(widgets::raw_label(status_text, 10., p.ink_faint)))
        .child(widgets::button(cx, "bulk-cancel", cx.t("request.editor.cancel"), || {
            Intent::CloseModal
        }))
        .child(copy_el)
        .child(button_enabled(
            cx,
            "bulk-apply",
            cx.t("request.bulk.ok"),
            true,
            can_apply,
            || Intent::EditorOp(json!({ "op": "bulk-apply" })),
        ));

    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(tabs)
        .child(div().flex().gap(px(16.)).child(left).child(right))
        .child(controls)
        .child(footer)
}

// ---------------------------------------------------------------------------
// JWT inspector card (RequestEditor.tsx bearer auth)
// ---------------------------------------------------------------------------

pub fn jwt_card(cx: &Cx<'_>, token: &str) -> Div {
    let p = palette(cx.mode);
    if token.trim().is_empty() {
        return div();
    }
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0);
    let jwt = crate::jwt_tools::inspect_jwt(token, now_ms, crate::jwt_tools::DEFAULT_SKEW_SECONDS);
    let status_text = match jwt.status.as_str() {
        "valid" => cx.t("request.editor.jwt.status.valid"),
        "expired" => cx.t("request.editor.jwt.status.expired"),
        "notYetValid" => cx.t("request.editor.jwt.status.notYetValid"),
        "unknown" => cx.t("request.editor.jwt.status.unknown"),
        _ => cx.t("request.editor.jwt.status.invalid"),
    };
    let (status_color, status_bg) = match jwt.status.as_str() {
        "expired" => (p.danger, p.danger_soft),
        "notYetValid" => (p.warn, p.warn_soft),
        _ if jwt.ok => (p.ok, p.ok_soft),
        _ => (p.ink_faint, p.surface_sunken),
    };
    let mut card = div()
        .flex()
        .flex_col()
        .gap(px(7.))
        .mt(px(9.))
        .rounded(px(8.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface_muted)
        .px(px(10.))
        .py(px(9.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(widgets::raw_pill(
                    cx.t("request.editor.jwt.title"),
                    p.ink_soft,
                    p.surface_sunken,
                ))
                .child(tone(status_text, status_color, status_bg, None)),
        );
    if jwt.ok {
        let time_text = |value: Option<i64>| match value {
            Some(ms) => crate::jwt_tools::iso_from_ms(ms),
            None => "—".to_string(),
        };
        card = card.child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(14.))
                .child(widgets::raw_label(
                    format!("{}: {}", cx.t("request.editor.jwt.exp"), time_text(jwt.expires_at)),
                    10.,
                    p.ink_faint,
                ))
                .child(widgets::raw_label(
                    format!("{}: {}", cx.t("request.editor.jwt.iat"), time_text(jwt.issued_at)),
                    10.,
                    p.ink_faint,
                ))
                .child(widgets::raw_label(
                    format!("{}: {}", cx.t("request.editor.jwt.nbf"), time_text(jwt.not_before)),
                    10.,
                    p.ink_faint,
                )),
        );
        let pretty = serde_json::to_string_pretty(&json!({
            "header": jwt.header,
            "payload": jwt.payload,
        }))
        .unwrap_or_default();
        let clipped: String = pretty.chars().take(4000).collect();
        card = card.child(
            div()
                .max_h(px(190.))
                .scroll_y()
                .rounded(px(6.))
                .bg(p.surface)
                .px(px(10.))
                .py(px(8.))
                .child(multiline_mono(&clipped, 10.5, p.ink_soft, 16.)),
        );
        if !jwt.warnings.is_empty() {
            card = card.child(
                div()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(p.danger.alpha(0.4))
                    .bg(p.danger_soft)
                    .px(px(10.))
                    .py(px(7.))
                    .child(widgets::raw_label(jwt.warnings.join(" · "), 10.5, p.danger)),
            );
        }
    } else {
        let reason_key = match jwt.reason.as_deref() {
            Some("empty") => "request.editor.jwt.reason.empty",
            Some("template") => "request.editor.jwt.reason.template",
            Some("tooLong") => "request.editor.jwt.reason.tooLong",
            Some("shape") => "request.editor.jwt.reason.shape",
            Some("base64") => "request.editor.jwt.reason.base64",
            _ => "request.editor.jwt.reason.json",
        };
        card = card.child(
            div()
                .rounded(px(7.))
                .border_1()
                .border_color(p.danger.alpha(0.4))
                .bg(p.danger_soft)
                .px(px(10.))
                .py(px(7.))
                .child(widgets::raw_label(cx.t(reason_key), 10.5, p.danger)),
        );
    }
    card
}

/// JS `formatBytes` parity for file-part size hints.
pub fn format_bytes(bytes: f64) -> String {
    if bytes < 1024.0 {
        return format!("{bytes} B");
    }
    let units = ["KB", "MB", "GB"];
    let mut value = bytes / 1024.0;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", units[unit])
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_bytes_matches_web_file_helper() {
        assert_eq!(format_bytes(0.), "0 B");
        assert_eq!(format_bytes(512.), "512 B");
        assert_eq!(format_bytes(1023.), "1023 B");
        assert_eq!(format_bytes(1024.), "1.0 KB");
        assert_eq!(format_bytes(1536.), "1.5 KB");
        assert_eq!(format_bytes(1024. * 1024.), "1.0 MB");
        assert_eq!(format_bytes(1024. * 1024. * 1024. * 2.), "2.0 GB");
    }

    #[test]
    fn structured_assertion_results_match_by_id_then_label() {
        let row = json!({"id": "a1", "name": "", "source": "status", "path": "$", "op": "eq", "value": "200"});
        let by_id = vec![json!({"id": "a1", "ok": true, "name": "other"})];
        assert_eq!(assertion_result(&row, "a1", &by_id).unwrap()["ok"], true);
        let label = crate::assertion_tools::assertion_label(&row);
        assert!(!label.is_empty());
        let by_label = vec![
            json!({"name": "期望状态码 201", "ok": true, "source": "expect"}),
            json!({"name": label, "ok": false, "source": "assertion"}),
        ];
        assert_eq!(assertion_result(&row, "a1", &by_label).unwrap()["ok"], false);
        // Expect-status results never satisfy a configured assertion.
        let only_expect = vec![json!({"name": "期望状态码 201", "ok": true, "source": "expect"})];
        assert!(assertion_result(&row, "a1", &only_expect).is_none());
    }

    #[test]
    fn settings_variables_skip_disabled_and_keep_secrets_masked() {
        let snapshot = json!({
            "activeEnvironmentId": "e2",
            "environments": [
                { "id": "e1", "name": "Dev", "variables": [{ "key": "BASE", "value": "https://dev" }] },
                { "id": "e2", "name": "Prod", "variables": [
                    { "key": " BASE ", "value": "https://prod", "enabled": true },
                    { "key": "TOKEN", "value": "supersecret", "enabled": true, "secret": true },
                    { "key": "OFF", "value": "hidden", "enabled": false },
                    { "key": "", "value": "blank" },
                    { "key": "BASE", "value": "https://prod-2", "enabled": true },
                    { "key": "PUBLIC", "value": "visible", "enabled": true, "secret": false },
                ] },
            ],
        });
        let (name, vars) = active_environment_variables(&snapshot, "未选择环境");
        assert_eq!(name, "Prod");
        assert_eq!(vars.len(), 3);
        assert_eq!(vars[0], ("BASE".into(), "https://prod-2".into(), false));
        assert_eq!(vars[1], ("TOKEN".into(), "supersecret".into(), true));
        assert_eq!(vars[2], ("PUBLIC".into(), "visible".into(), false));
        assert_eq!(displayed_variable_value("supersecret", true, true), "•••••••••••");
        assert_eq!(displayed_variable_value("supersecret", true, false), "•••••••••••");
        assert_eq!(displayed_variable_value("short", false, false), "•••••");
        assert_eq!(displayed_variable_value("visible", false, true), "visible");
        let (none_name, none_vars) = active_environment_variables(&json!({ "environments": [] }), "未选择环境");
        assert_eq!(none_name, "未选择环境");
        assert!(none_vars.is_empty());
    }
}
