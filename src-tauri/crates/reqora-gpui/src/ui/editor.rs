//! Request editor: two-row request header (`.wb-req-bar` + `.wb-resolved`),
//! split send button with mode menu, eight configuration tabs and forms.

use gpui_kit::prelude::*;
use gpui_kit::component::input::Position;
use gpui_kit::{BoxShadow, Div, FontWeight, MouseButton, SharedString, div, hsla, px};
use serde_json::Value;

use crate::i18n::localize_text;
use crate::state::{EditorTab, Intent};
use crate::theme::palette;
use crate::variable_tools::{apply_completion, utf16_column};

use super::widgets::ScrollExt;
use gpui_kit::assets::IconName;
use super::widgets::{
    icon,
    area_box, button, chip, clickable, clickable_many, field, hint_card, icon_button,
    input_box, label, mini_badge, raw_label, raw_mono, section_title,
    status_pill, styled_input, table_cell_input, text, url_input, wb_button, wb_button_shape,
    wb_copy_button, BtnKind,
};
use super::Cx;

const BODY_TYPES: [(&str, &str); 7] = [
    ("none", "无"), ("json", "JSON"), ("raw", "Raw"), ("formUrlEncoded", "Form URL"),
    ("formData", "Form Data"), ("binary", "Binary"), ("graphql", "GraphQL"),
];
const AUTH_TYPES: [(&str, &str); 6] = [
    ("none", "无"), ("inherit", "继承集合"), ("bearer", "Bearer"), ("basic", "Basic"),
    ("apiKey", "API Key"), ("oauth2", "OAuth 2"),
];
// Web `ProtocolBar.tsx`: HTTP / WS / TCP / MQTT / SOAP (gRPC lives in the
// topbar gRPC debug entry, not the inline protocol segment).
const PROTOCOLS: [(&str, &str); 5] = [
    ("http", "HTTP"), ("ws", "WS"), ("tcp", "TCP"), ("mqtt", "MQTT"), ("soap", "SOAP"),
];
const HTTP_VERSIONS: [(&str, &str); 4] = [("auto", "自动"), ("http1", "HTTP/1.1"), ("http2", "HTTP/2"), ("http3", "HTTP/3")];

fn preview_text(text: &str, limit: usize) -> String {
    let mut out: String = text.chars().take(limit).collect();
    if text.chars().count() > limit {
        out.push('…');
    }
    out
}

/// Dropdown anchored below the URL input. Mirrors Web `VariableInput`:
/// header `{{query` + key hint, one row per suggestion with insert text,
/// source label, environment value preview (secrets stay hidden) and detail.
/// Mouse selection applies the completion without stealing input focus.
pub fn variable_menu(cx: &Cx<'_>, menu: &super::VarMenu) -> Div {
    let p = palette(cx.mode);
    let input = cx.inputs.get(&menu.input_id).cloned();
    let textarea = cx.textareas.get(&menu.input_id).cloned();
    let dispatch = cx.dispatch.clone();
    let input_id = menu.input_id.clone();
    let mut list = div().flex().flex_col();
    for (index, item) in menu.suggestions.iter().enumerate() {
        let active = index == menu.highlight;
        let insert = item.insert.clone();
        let trigger = menu.trigger.clone();
        let entity = input.clone();
        let area_entity = textarea.clone();
        let dispatch = dispatch.clone();
        let input_id = input_id.clone();
        let mut row = div().px(px(10.)).py(px(5.)).flex().items_center().gap(px(8.))
            .bg(if active { p.brand[0] } else { p.surface })
            .child(raw_mono(item.insert.clone(), 10.5, if active { p.brand[7] } else { p.ink }))
            .child(div().px(px(5.)).py(px(1.)).rounded(px(4.)).bg(p.surface_muted)
                .child(label(item.source.label(), 9., p.ink_soft)));
        if let Some(value) = &item.value
            && !value.is_empty()
        {
            row = row.child(raw_label(preview_text(value, 40), 9.5, p.ink_faint));
        }
        if let Some(detail) = &item.detail {
            row = row.child(raw_label(preview_text(detail, 64), 9.5, p.ink_faint));
        }
        row = row.on_mouse_down(MouseButton::Left, move |_, window, cx| {
            let next = if let Some(entity) = entity.clone() {
                let value = entity.read(cx).value().to_string();
                let (next, caret) = apply_completion(&value, &trigger, &insert);
                let column = utf16_column(&next, caret);
                entity.update(cx, |state, cx| {
                    state.set_value(next.clone(), window, cx);
                    state.set_cursor_position(Position::new(0, column), window, cx);
                });
                next
            } else if let Some(entity) = area_entity.clone() {
                let value = entity.read(cx).value().to_string();
                let (next, caret) = apply_completion(&value, &trigger, &insert);
                entity.update(cx, |state, cx| {
                    state.set_value(next.clone(), window, cx);
                    state.set_cursor_position(Position::new(0, caret as u32), window, cx);
                });
                next
            } else {
                return;
            };
            if let Some(dispatch) = &dispatch {
                let intent = if input_id == "url" {
                    Intent::SetUrl(next)
                } else {
                    super::input_binding_for(&input_id).intent(next)
                };
                dispatch(intent);
            }
            cx.stop_propagation();
        });
        list = list.child(row);
    }
    let header = div().px(px(10.)).py(px(6.)).flex().items_center().justify_between().gap(px(8.))
        .border_b_1().border_color(p.border).bg(p.surface_muted)
        .child(raw_mono(format!("{{{{{}", menu.query), 10., p.ink_soft))
        .child(label("上下方向键选择 · Enter/Tab 应用 · Esc 关闭", 9., p.ink_faint));
    div().absolute().top(px(40.)).left(px(0.)).w_full().min_w(px(320.)).max_w(px(520.))
        .rounded(px(8.)).border_1().border_color(p.border).bg(p.surface)
        .child(header)
        .child(div().max_h(px(280.)).scroll_y().child(list))
}

fn body_type(draft: &Value) -> String {
    match draft.get("body").and_then(|b| b.get("type")).and_then(Value::as_str).unwrap_or("none") {
        "form-urlencoded" => "formUrlEncoded".into(),
        "form-data" => "formData".into(),
        other => other.to_string(),
    }
}

fn auth_type(draft: &Value) -> String {
    draft.get("auth").and_then(|a| a.get("type")).and_then(Value::as_str).unwrap_or("none").to_string()
}

fn bool_setting(draft: &Value, settings: &Value, key: &str, fallback: bool) -> bool {
    draft.get(key).and_then(Value::as_bool)
        .or_else(|| settings.get(key).and_then(Value::as_bool))
        .unwrap_or(fallback)
}

fn toggle_row(
    cx: &Cx<'_>,
    title: &str,
    hint: &str,
    key: &str,
    value: bool,
) -> Div {
    let p = palette(cx.mode);
    let next = (!value).to_string();
    let key = key.to_string();
    clickable(cx,
        div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(6.)).rounded(px(6.))
            .border_1().border_color(p.border).bg(p.surface_muted)
            .child(div().w(px(26.)).h(px(15.)).rounded(px(8.))
                .bg(if value { p.brand[5] } else { p.ink_faint })
                .flex().items_center().px(px(2.))
                .child(div().w(px(11.)).h(px(11.)).rounded(px(6.)).bg(p.surface)
                    .when(!value, |el| el.ml(px(10.)))))
            .child(div().flex().flex_col()
                .child(label(title, 11., p.ink))
                .child(label(hint, 9.5, p.ink_faint))),
        move || Intent::SetDraftBool(key.clone(), next == "true"),
    )
}

/// KeyValueTable card (`.wb-table`): rounded bordered card on surface, muted
/// header (启用 / Key / Value / 私密), h36 rows with mono cells, hover row,
/// trailing placeholder row (Web `placeholderRow.ts`) and optional bulk-edit
/// toolbar.
fn kv_table(
    cx: &Cx<'_>,
    target: &str,
    rows: &[Value],
    bulk_modal: Option<&'static str>,
) -> Div {
    let p = palette(cx.mode);
    let target_owned = target.to_string();
    let (key_ph, value_ph) = if target == "query" {
        ("参数名", "参数值（支持 {{变量}}）")
    } else {
        ("Header 名", "Header 值（支持 {{变量}}）")
    };
    let enabled_count = rows.iter().filter(|row| {
        row.get("enabled").and_then(Value::as_bool).unwrap_or(true)
            && !row.get("key").and_then(Value::as_str).unwrap_or("").trim().is_empty()
    }).count();
    let mut card = div().flex().flex_col().rounded(px(6.)).border_1().border_color(p.border)
        .bg(p.surface).overflow_hidden();
    if let Some(modal) = bulk_modal {
        let count_text = cx.t("request.kv.count").replace("{count}", &enabled_count.to_string());
        let bulk_el = div().h(px(24.)).px(px(8.)).flex().items_center().gap(px(4.)).rounded(px(7.))
            .border_1().border_color(p.border).bg(p.surface)
            .text_size(px(10.)).text_color(p.ink_soft)
            .child(icon(IconName::ListPlus, 12., p.ink_soft))
            .child(SharedString::from(localize_text("批量编辑")));
        card = card.child(
            div().flex().items_center().justify_end().gap(px(8.)).px(px(8.)).py(px(4.))
                .border_b_1().border_color(p.border).bg(p.surface_muted)
                .child(text(count_text, 11., p.ink_faint, FontWeight::NORMAL))
                .child(widgets_clickable(cx, bulk_el, modal)),
        );
    }
    let border_soft = p.border.alpha(0.7);
    let header = div().flex().items_center().border_b_1().border_color(p.border).bg(p.surface_muted)
        .text_size(px(11.)).line_height(px(16.)).text_color(p.ink_faint).font_weight(FontWeight::MEDIUM)
        .child(div().w(px(34.)).py(px(6.)).flex().justify_center()
            .child(SharedString::from(localize_text("启用"))))
        .child(div().flex_1().min_w(px(0.)).py(px(6.)).pl(px(8.)).border_l_1().border_color(border_soft)
            .child(SharedString::from("Key")))
        .child(div().flex_1().min_w(px(0.)).py(px(6.)).pl(px(8.)).border_l_1().border_color(border_soft)
            .child(SharedString::from("Value")))
        .child(div().w(px(92.)).py(px(6.)).flex().items_center().justify_center().gap(px(4.))
            .border_l_1().border_color(border_soft)
            .child(icon(IconName::LockKeyhole, 12., p.ink_faint))
            .child(SharedString::from(localize_text("私密"))))
        .child(div().w(px(34.)));
    card = card.child(header);
    for row in rows {
        let id = row.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let enabled = row.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let secret_value = row.get("secret").and_then(Value::as_bool);
        let is_secret = secret_value.unwrap_or(false);
        let key_id = super::row_input_id(target, &id, "key");
        let value_id = super::row_input_id(target, &id, "value");
        let t_toggle = target_owned.clone();
        let id_toggle = id.clone();
        let t_secret = target_owned.clone();
        let id_secret = id.clone();
        let t_del = target_owned.clone();
        let toggle = clickable(cx,
            div().w(px(34.)).h(px(36.)).flex().items_center().justify_center()
                .child(icon(if enabled { IconName::SquareCheck } else { IconName::Square }, 14.,
                    if enabled { p.brand[5] } else { p.ink_faint })),
            move || Intent::ToggleRowEnabled(t_toggle.clone(), id_toggle.clone(), (!enabled).to_string()));
        let policy_label = if is_secret {
            cx.t("request.kv.localOnly")
        } else if secret_value == Some(false) {
            cx.t("request.kv.policy.shared")
        } else {
            cx.t("request.kv.policy.auto")
        };
        let policy_color = if is_secret { p.warn } else if secret_value == Some(false) { p.ok } else { p.ink_faint };
        let secret_cell = div().w(px(92.)).h(px(36.)).flex().items_center().justify_center().gap(px(4.))
            .border_l_1().border_color(border_soft)
            .when(is_secret, |el| el.bg(p.warn_soft))
            .child(clickable(cx,
                icon(if is_secret { IconName::SquareCheck } else { IconName::Square }, 12.,
                    if is_secret { p.brand[5] } else { p.ink_faint }),
                move || Intent::ToggleRowSecret(t_secret.clone(), id_secret.clone())))
            .child(text(policy_label, 10., policy_color, FontWeight::MEDIUM));
        let delete = clickable(cx,
            div().w(px(34.)).h(px(36.)).flex().items_center().justify_center()
                .child(icon(IconName::Trash, 13., p.ink_faint)),
            move || Intent::DeleteRow(t_del.clone(), id.clone()));
        card = card.child(
            div().flex().items_center().border_b_1().border_color(border_soft)
                .when(!enabled, |el| el.opacity(0.55))
                .child(toggle)
                .child(div().flex_1().min_w(px(0.)).h(px(36.)).flex().items_center()
                    .border_l_1().border_color(border_soft)
                    .child(var_field(cx, &key_id, table_cell_input(cx, &key_id, key_ph))))
                .child(div().flex_1().min_w(px(0.)).h(px(36.)).flex().items_center()
                    .border_l_1().border_color(border_soft)
                    .child(var_field(cx, &value_id, table_cell_input(cx, &value_id, value_ph))))
                .child(secret_cell)
                .child(delete),
        );
    }
    let placeholder_id = crate::workspace::placeholder_row_id(rows);
    let ph_key_id = super::row_input_id(target, &placeholder_id, "key");
    let ph_value_id = super::row_input_id(target, &placeholder_id, "value");
    let ph_toggle_target = target_owned;
    let ph_toggle_id = placeholder_id;
    card = card.child(
        div().flex().items_center()
            .child(clickable(cx,
                div().w(px(34.)).h(px(36.)).flex().items_center().justify_center()
                    .child(icon(IconName::SquareCheck, 14., p.brand[5])),
                move || Intent::ToggleRowEnabled(ph_toggle_target.clone(), ph_toggle_id.clone(), "false".into())))
            .child(div().flex_1().min_w(px(0.)).h(px(36.)).flex().items_center()
                .border_l_1().border_color(border_soft)
                .child(var_field(cx, &ph_key_id, table_cell_input(cx, &ph_key_id, key_ph))))
            .child(div().flex_1().min_w(px(0.)).h(px(36.)).flex().items_center()
                .border_l_1().border_color(border_soft)
                .child(var_field(cx, &ph_value_id, table_cell_input(cx, &ph_value_id, value_ph))))
            .child(div().w(px(92.)).h(px(36.)).border_l_1().border_color(border_soft))
            .child(div().w(px(34.))),
    );
    card
}

fn widgets_clickable(cx: &Cx<'_>, element: Div, modal: &'static str) -> Div {
    clickable(cx, element, move || Intent::OpenModal(modal.into()))
}

/// Attach the shared `{{variable}}` dropdown to any variable-aware field.
/// The deferred overlay keeps it above sibling rows and tabs.
fn var_field(cx: &Cx<'_>, id: &str, element: Div) -> Div {
    let mut area = div().relative().flex_1().min_w(px(0.)).child(element);
    if let Some(menu) = cx.var_menu && menu.input_id == id {
        area = area.child(gpui_kit::deferred(super::widgets::var_menu_for(cx, menu)));
    }
    area
}

pub fn request_editor(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let draft = &cx.snap.draft;
    let method = draft.get("method").and_then(Value::as_str).unwrap_or("GET");
    let protocol = draft.get("protocol").and_then(Value::as_str).unwrap_or("http");
    let frozen = super::active_tab_frozen(cx.snap);
    let sending = cx.snap.is_sending;
    let settings = cx.snap.snapshot.get("settings").cloned().unwrap_or_else(|| serde_json::json!({}));
    let timeout = settings.get("timeoutSecs").and_then(Value::as_u64).unwrap_or(30);
    let verify_tls = settings.get("verifyTls").and_then(Value::as_bool).unwrap_or(true);
    let hide_http_actions = matches!(protocol, "ws" | "mqtt");
    let show_body = protocol == "http" || protocol == "soap";
    let resolved = if cx.snap.resolved_url.is_empty() {
        draft.get("url").and_then(Value::as_str).unwrap_or("").to_string()
    } else {
        cx.snap.resolved_url.clone()
    };

    // ---- Row 1: `.wb-req-bar` (method · URL · send split · save · copy) ----
    let url_ph = match protocol {
        "ws" => cx.t("request.editor.url.placeholder.ws"),
        "tcp" => cx.t("request.editor.url.placeholder.tcp"),
        "mqtt" => cx.t("request.editor.url.placeholder.mqtt"),
        "soap" => cx.t("request.editor.url.placeholder.soap"),
        _ => cx.t("request.editor.url.placeholder.http"),
    };
    let send_wrap = {
        let mut wrap = div().relative().flex_shrink_0();
        if sending {
            wrap = wrap.child(wb_button(cx, "editor-cancel", BtnKind::Danger, None, "取消发送", || {
                Intent::CancelSend(String::new())
            }));
        } else {
            let mut group = div().flex().items_stretch().flex_shrink_0();
            if !hide_http_actions {
                group = group
                    .child(wb_button_shape(cx, "editor-send", BtnKind::Primary, Some(IconName::Play), "发送",
                        None, true, false, None, || Intent::SendCurrent))
                    .child(wb_button_shape(cx, "editor-send-toggle", BtnKind::Primary, Some(IconName::ChevronDown), "",
                        Some(30.), false, true, Some(gpui_kit::rgb(0xFFFFFF).alpha(0.3)), || Intent::ToggleSendMenu));
            }
            if !hide_http_actions && cx.snap.send_menu_open {
                let menu_item = |icon_name: IconName, title: &'static str, hint: &'static str, make: fn() -> Intent| -> Div {
                    let el = div().w_full().flex().items_start().gap(px(10.)).rounded(px(6.)).px(px(10.)).py(px(8.))
                        .child(div().pt(px(2.)).child(icon(icon_name, 14., p.brand[5])))
                        .child(div().flex().flex_col().items_start().min_w(px(0.))
                            .child(text(title, 12., p.ink, FontWeight::SEMIBOLD))
                            .child(div().text_size(px(10.5)).line_height(px(15.)).text_color(p.ink_faint)
                                .child(SharedString::from(localize_text(hint)))));
                    clickable(cx, el, make)
                };
                let backdrop = div().absolute().inset_0()
                    .on_mouse_down(MouseButton::Left, {
                        let dispatch = cx.dispatch.clone();
                        move |_, _, _| { if let Some(d) = &dispatch { d(Intent::CloseSendMenu); } }
                    });
                // Web anchors the 248px fixed menu with `left = toggle.right - 248`,
                // `top = toggle.bottom + 6` (req bar has 10px vertical padding).
                let menu = div().absolute().top(px(50.)).right(px(0.)).w(px(248.)).rounded(px(8.))
                    .border_1().border_color(p.border).bg(p.surface).p(px(4.))
                    .child(menu_item(IconName::Play, "request.editor.send", "request.editor.sendMenu.normalHint", || Intent::SendCurrent))
                    .child(menu_item(IconName::Download, "request.editor.sendAndDownload", "request.editor.sendAndDownload.hint", || Intent::SendCurrentDownload));
                // Deferred overlay layer: later siblings (resolved bar, cfg tabs,
                // body) would otherwise paint over the dropdown. Same mechanism
                // as the URL variable menu.
                wrap = wrap.child(gpui_kit::deferred(
                    div().absolute().inset_0().child(backdrop).child(super::widgets::modal_shadow(menu, cx.mode)),
                ));
            }
            wrap = wrap.child(group);
        }
        wrap
    };
    let bar = div().flex().items_center().gap(px(8.)).px(px(12.)).py(px(10.))
        .border_b_1().border_color(p.border)
        .child(if protocol == "ws" {
            div().w(px(62.)).h(px(34.)).flex_shrink_0().flex().items_center().justify_center().rounded(px(7.))
                .border_1().border_color(p.border).bg(p.surface_muted)
                .child(text("WS", 11., p.brand[6], FontWeight::BOLD))
        } else {
            clickable(cx,
                div().w(px(104.)).h(px(34.)).flex_shrink_0().flex().items_center().justify_between().px(px(8.))
                    .rounded(px(7.)).border_1().border_color(p.border).bg(p.surface_muted)
                    .child(text(method, 12., p.ink, FontWeight::BOLD))
                    .child(icon(IconName::ChevronDown, 12., p.ink_faint)),
                {
                    let current = method.to_string();
                    move || Intent::OpenContextMenu(
                        Box::new(crate::ui::context_menu::ContextMenuTarget::MethodPicker { current: current.clone() }),
                        328., 98.)
                })
        })
        .child({
            let mut url_area = div().relative().flex_1().min_w(px(0.)).child(url_input(cx, "url", &url_ph));
            if let Some(menu) = cx.var_menu && menu.input_id == "url" {
                url_area = url_area.child(gpui_kit::deferred(variable_menu(cx, menu)));
            }
            url_area
        })
        .when(sending, |el| el.child(super::widgets::send_pulse(&p)))
        .child(send_wrap)
        .child(wb_button(cx, "editor-save", BtnKind::Ghost, Some(IconName::Save),
            if frozen { "只读冻结" } else { "保存" }, || Intent::SaveRequest))
        .child(wb_copy_button(cx, "editor-copy-link", IconName::Share2, "复制链接", resolved.clone()));

    // ---- Row 2: `.wb-resolved` (name · resolved URL · protocol segment · SSE · TLS) ----
    let mut resolved_bar = div().flex().items_center().gap(px(8.)).px(px(12.)).py(px(5.))
        .border_b_1().border_color(p.border).bg(p.surface_muted)
        .child(icon(IconName::Braces, 12., p.ink_faint))
        .child(div().w(px(144.)).flex_shrink_0()
            .child(styled_input(cx, "draft.name", &cx.t("request.editor.name.placeholder.request"), 24., 11., false, 4., 6.)))
        .child(text("→", 10.5, p.ink_faint, FontWeight::NORMAL))
        .child(div().flex_1().min_w(px(0.)).overflow_hidden()
            .child(if resolved.is_empty() {
                text("—", 10.5, p.ink_faint, FontWeight::NORMAL)
            } else {
                raw_mono(resolved, 10.5, p.ink_soft)
            }));
    // `.wb-segment .wb-segment-xs`: HTTP / WS / TCP / MQTT / SOAP
    let mut seg = div().flex().items_center().gap(px(1.)).p(px(2.)).rounded(px(6.)).flex_shrink_0()
        .border_1().border_color(p.border).bg(p.surface_muted);
    for (key, text_label) in PROTOCOLS {
        let active = protocol == key;
        let cell = div().px(px(9.)).py(px(2.)).rounded(px(4.)).text_size(px(10.)).line_height(px(14.))
            .text_color(if active { p.brand[6] } else { p.ink_faint })
            .font_weight(FontWeight::SEMIBOLD)
            .when(active, |el| el.bg(p.surface)
                .shadow(vec![BoxShadow::new(px(0.), px(1.), hsla(0., 0., 0., 0.08)).blur_radius(px(2.))]))
            .child(SharedString::from(localize_text(text_label)));
        seg = seg.child(clickable(cx, cell, move || Intent::SetDraftField("protocol".into(), key.into())));
    }
    resolved_bar = resolved_bar.child(seg);
    if !matches!(protocol, "tcp" | "mqtt" | "soap") {
        let stream_mode = draft.get("stream").and_then(Value::as_str).unwrap_or("auto");
        let mode_label = match stream_mode {
            "on" => cx.t("request.editor.stream.on"),
            "off" => cx.t("request.editor.stream.off"),
            _ => cx.t("request.editor.stream.auto"),
        };
        let active = stream_mode != "auto";
        let sse = div().h(px(24.)).px(px(8.)).flex().items_center().gap(px(4.)).rounded(px(7.)).flex_shrink_0()
            .border_1().border_color(if active { p.brand[4] } else { p.border })
            .bg(if active { p.brand[0] } else { p.surface })
            .text_size(px(10.)).text_color(if active { p.brand[6] } else { p.ink_faint })
            .child(icon(IconName::Radio, 12., if active { p.brand[6] } else { p.ink_faint }))
            .child(SharedString::from(format!("SSE {mode_label}")));
        let next_mode = match stream_mode { "auto" => "on", "on" => "off", _ => "auto" };
        resolved_bar = resolved_bar.child(clickable(cx, sse, move || Intent::SetDraftField("stream".into(), next_mode.into())));
    }
    if frozen {
        resolved_bar = resolved_bar.child(
            div().h(px(24.)).px(px(8.)).flex().items_center().gap(px(4.)).rounded(px(7.)).flex_shrink_0()
                .border_1().border_color(p.border).bg(p.surface)
                .text_size(px(10.)).text_color(p.ink_faint)
                .child(icon(IconName::Lock, 12., p.ink_faint))
                .child(SharedString::from(localize_text("只读"))),
        );
    }
    if !cx.snap.missing_variables.is_empty() {
        let warn_text = cx.t("request.editor.warn.unresolved")
            .replace("{count}", &cx.snap.missing_variables.len().to_string());
        resolved_bar = resolved_bar.child(
            div().flex().items_center().gap(px(4.)).rounded(px(5.)).px(px(7.)).py(px(2.)).flex_shrink_0()
                .bg(p.warn_soft).child(text(warn_text, 10., p.warn, FontWeight::BOLD)),
        );
    }
    let dock_open = cx.snap.modal_fields.get("protocolOpen").map(String::as_str) == Some("1");
    resolved_bar = resolved_bar.child(icon_button(cx, "protocol-dock-toggle", IconName::Network, 24., 12., dock_open,
        Some(SharedString::from(localize_text("协议面板"))), || Intent::ToggleProtocolDock));
    resolved_bar = resolved_bar.child(text(
        format!("TLS {} · {}s", if verify_tls { cx.t("request.editor.tls.on") } else { cx.t("request.editor.tls.off") }, timeout),
        10., p.ink_faint, FontWeight::NORMAL));

    // ---- `.wb-cfg-tabs`: eight tabs with live count badges ----
    let query_rows = draft.get("query").and_then(Value::as_array).cloned().unwrap_or_default();
    let header_rows = draft.get("headers").and_then(Value::as_array).cloned().unwrap_or_default();
    let enabled_count = |rows: &[Value]| rows.iter().filter(|row| {
        row.get("enabled").and_then(Value::as_bool).unwrap_or(true)
            && !row.get("key").and_then(Value::as_str).unwrap_or("").trim().is_empty()
    }).count();
    let auth_kind = auth_type(draft);
    let body_kind = body_type(draft);
    let pre_nonempty = draft.get("preScript").and_then(Value::as_str).map(|v| !v.trim().is_empty()).unwrap_or(false);
    let post_nonempty = draft.get("postScript").and_then(Value::as_str).map(|v| !v.trim().is_empty()).unwrap_or(false);
    let assertion_count = draft.get("assertions").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
    let tab_badge = |tab: EditorTab| -> Option<usize> {
        match tab {
            EditorTab::Params => Some(enabled_count(&query_rows)).filter(|n| *n > 0),
            EditorTab::Headers => Some(enabled_count(&header_rows)).filter(|n| *n > 0),
            EditorTab::Body => (body_kind != "none").then_some(1),
            EditorTab::Auth => (auth_kind != "none").then_some(1),
            EditorTab::PreScript => pre_nonempty.then_some(1),
            EditorTab::PostScript => post_nonempty.then_some(1),
            EditorTab::Assertions => Some(assertion_count).filter(|n| *n > 0),
            EditorTab::Settings => None,
        }
    };
    let hover_ink = p.ink;
    let mut cfg = div().h(px(36.)).flex().items_stretch().gap(px(2.)).px(px(8.)).flex_shrink_0()
        .border_b_1().border_color(p.border).bg(p.surface);
    for tab in EditorTab::ALL {
        if tab == EditorTab::Body && !show_body {
            continue;
        }
        let active = cx.editor_tab == tab;
        let mut cell = div().relative().h(px(36.)).flex().flex_shrink_0().items_center().gap(px(5.)).px(px(10.))
            .text_size(px(11.)).line_height(px(15.))
            .text_color(if active { p.brand[6] } else { p.ink_faint })
            .font_weight(if active { FontWeight::BOLD } else { FontWeight::MEDIUM })
            .hover(move |style| style.text_color(hover_ink))
            .child(SharedString::from(localize_text(tab.label())));
        if let Some(count) = tab_badge(tab) {
            cell = cell.child(mini_badge(count.to_string(), &p));
        }
        if active {
            cell = cell.child(div().absolute().bottom(px(-1.)).left(px(8.)).right(px(8.)).h(px(2.))
                .rounded_tl(px(2.)).rounded_tr(px(2.)).bg(p.brand[5]));
        }
        cfg = cfg.child(super::widgets::apply_click(
            cell.tab_index(0),
            super::widgets::on_intent(cx, move || Intent::SetEditorTab(tab)),
        ));
    }

    let mut col = div().flex_1().min_w(px(0.)).min_h(px(0.)).flex().flex_col().bg(p.surface);
    col = col.child(bar);
    if frozen {
        let tab_id = cx.snap.active_tab.clone().unwrap_or_default();
        col = col.child(
            div().px(px(12.)).py(px(4.)).bg(p.warn_soft).border_b_1().border_color(p.border)
                .flex().items_center().gap(px(8.))
                .child(label("当前标签页为只读冻结状态，可复制到新请求或取消冻结后再编辑", 10., p.warn))
                .child(div().ml_auto().child(button(cx, "editor-unlock-tab", "取消冻结", move || {
                    Intent::UnlockTab(tab_id.clone())
                }))),
        );
    }
    col.child(resolved_bar).child(cfg).child(editor_tab_body(cx))
}

pub fn protocol_inline(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let draft = &cx.snap.draft;
    let protocol = draft.get("protocol").and_then(Value::as_str).unwrap_or("http");
    match protocol {
        "ws" => {
            let url = draft_url(draft);
            let headers = draft.get("headers").cloned().unwrap_or_else(|| serde_json::json!([]));
            let message = body_text(draft);
            div().flex().items_center().gap(px(6.))
                .child(button(cx, "ws-connect", "建立会话", move || Intent::ProtocolOp(serde_json::json!({
                    "op": "ws-connect", "sessionId": "ws-main", "url": url.clone(), "headers": headers.clone(),
                }))))
                .child(button(cx, "ws-send", "发送文本", move || Intent::ProtocolOp(serde_json::json!({
                    "op": "ws-send", "sessionId": "ws-main", "message": message.clone(),
                }))))
                .child(button(cx, "ws-close", "关闭会话", || Intent::ProtocolOp(serde_json::json!({
                    "op": "ws-close", "sessionId": "ws-main",
                }))))
        }
        "mqtt" => {
            let mqtt = draft.get("mqtt").cloned().unwrap_or_else(|| serde_json::json!({}));
            let spec = mqtt.clone();
            let topic = mqtt.get("topic").cloned().unwrap_or(serde_json::json!(""));
            let qos = mqtt.get("qos").cloned().unwrap_or(serde_json::json!(0));
            let payload = mqtt.get("payload").cloned().unwrap_or(serde_json::json!(""));
            let retain = mqtt.get("retain").cloned().unwrap_or(serde_json::json!(false));
            let topic_sub = topic.clone();
            let qos_sub = qos.clone();
            let topic_pub = topic;
            let qos_pub = qos;
            div().flex().items_center().gap(px(6.))
                .child(button(cx, "mqtt-connect", "连接", move || Intent::ProtocolOp(serde_json::json!({
                    "op": "mqtt-connect", "sessionId": "mqtt-main", "spec": spec.clone(),
                }))))
                .child(button(cx, "mqtt-sub", "订阅", move || Intent::ProtocolOp(serde_json::json!({
                    "op": "mqtt-subscribe", "sessionId": "mqtt-main", "topic": topic_sub, "qos": qos_sub,
                }))))
                .child(button(cx, "mqtt-pub", "发布", move || Intent::ProtocolOp(serde_json::json!({
                    "op": "mqtt-publish", "sessionId": "mqtt-main", "topic": topic_pub,
                    "payload": payload.clone(), "qos": qos_pub, "retain": retain.clone(),
                }))))
                .child(button(cx, "mqtt-disconnect", "断开", || Intent::ProtocolOp(serde_json::json!({
                    "op": "mqtt-disconnect", "sessionId": "mqtt-main",
                }))))
        }
        "soap" => div().flex().items_center().gap(px(6.))
            .child(label("SOAP 1.1/1.2 信封 · 复用 reqora-core HTTP 发送链", 10., p.ink_faint)),
        "grpc" => {
            let grpc = draft.get("grpc").cloned().unwrap_or_else(|| serde_json::json!({}));
            let address = grpc.get("address").cloned().unwrap_or(serde_json::json!(""));
            let address_reflect = address.clone();
            let address_invoke = address;
            let service = grpc.get("service").cloned().unwrap_or(serde_json::json!(""));
            let method = grpc.get("method").cloned().unwrap_or(serde_json::json!(""));
            let message = grpc.get("message").cloned().unwrap_or(serde_json::json!("{}"));
            div().flex().items_center().gap(px(6.))
                .child(button(cx, "grpc-reflect-inline", "反射", move || Intent::ProtocolOp(serde_json::json!({
                    "op": "grpc-reflect", "address": address_reflect,
                }))))
                .child(button(cx, "grpc-invoke-inline", "调用", move || Intent::ProtocolOp(serde_json::json!({
                    "op": "grpc-invoke", "descriptorId": "", "address": address_invoke,
                    "service": service.clone(), "method": method.clone(),
                    "messageJson": message.clone(), "headers": {}, "timeoutMs": 60000,
                }))))
        }
        _ => div(),
    }
}

fn draft_url(draft: &Value) -> String {
    draft.get("url").and_then(Value::as_str).unwrap_or_default().to_string()
}

fn body_text(draft: &Value) -> String {
    draft.get("body").and_then(|b| b.get("content")).and_then(Value::as_str)
        .or_else(|| draft.get("body").and_then(|b| b.get("query")).and_then(Value::as_str))
        .unwrap_or_default().to_string()
}

pub fn editor_tab_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let draft = &cx.snap.draft;
    let settings = cx.snap.snapshot.get("settings").cloned().unwrap_or(serde_json::json!({}));
    let mut col = div().flex_1().min_w(px(0.)).min_h(px(0.)).scroll_y()
        .flex().flex_col().p(px(12.)).gap(px(8.));
    match cx.editor_tab {
        EditorTab::Params => {
            let rows = draft.get("query").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut hint = String::new();
            hint.push_str(&cx.t("request.editor.params.hint.1"));
            hint.push_str(" {{ ");
            hint.push_str(&cx.t("request.editor.params.hint.2"));
            hint.push_str(" {{VAR}} ");
            hint.push_str(&cx.t("request.editor.params.hint.3"));
            hint.push_str(" {{$uuid}} ");
            hint.push_str(&cx.t("request.editor.params.hint.4"));
            col = col.child(kv_table(cx, "query", &rows, Some("bulk-query")))
                .child(hint_card(hint, &p));
        }
        EditorTab::Headers => {
            let rows = draft.get("headers").and_then(Value::as_array).cloned().unwrap_or_default();
            col = col.child(kv_table(cx, "headers", &rows, None));
            let vars = env_vars(cx);
            if !vars.is_empty() {
                let mut chips = div().flex().items_center().gap(px(5.)).flex_wrap()
                    .child(label("插入变量:", 10., p.ink_faint));
                for (key, _) in vars {
                    let k = key.clone();
                    chips = chips.child(chip(cx, format!("{{{{{key}}}}}"), false, move || Intent::InsertUrlVar(k.clone())));
                }
                col = col.child(chips);
            }
            col = col.child(div().flex().items_center().gap(px(5.)).flex_wrap()
                .child(text("常用 Header:", 10., p.ink_faint, FontWeight::NORMAL))
                .child(chip(cx, "Content-Type: application/json", false, || {
                    Intent::AddRowWithValues("headers".into(), "Content-Type".into(), "application/json".into())
                }))
                .child(chip(cx, "Accept: application/json", false, || {
                    Intent::AddRowWithValues("headers".into(), "Accept".into(), "application/json".into())
                }))
                .child(chip(cx, "Authorization: Bearer", false, || {
                    Intent::AddRowWithValues("headers".into(), "Authorization".into(), "Bearer {{token}}".into())
                })));
        }
        EditorTab::Body => {
            let kind = body_type(draft);
            let mut types = div().flex().items_center().gap(px(5.)).flex_wrap();
            for (key, text) in BODY_TYPES {
                types = types.child(chip(cx, text, kind == key, move || Intent::SetDraftField("body.type".into(), key.into())));
            }
            col = col.child(types);
            let body = draft.get("body").cloned().unwrap_or_else(|| serde_json::json!({ "type": "none" }));
            match kind.as_str() {
                "json" | "raw" => {
                    col = col.child(var_field(cx, "body.content", area_box(cx, "body.content", 180.)))
                        .child(div().flex().items_center().gap(px(8.))
                            .child(label(if kind == "json" { "application/json · 支持 {{变量}}；发送后响应按 JSON 树展示" } else { "原始文本 · 由 reqora-core 原样发送" }, 10., p.ink_faint))
                            .child(div().ml_auto().child(button(cx, "body-format-hint", "JSON 模板", || Intent::ApplyTemplate("json".into())))));
                }
                "formUrlEncoded" | "formData" => {
                    let items = body.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
                    let mut table = div().flex().flex_col().gap(px(4.));
                    table = table.child(
                        div().flex().items_center().gap(px(8.)).px(px(4.)).py(px(4.)).border_b_1().border_color(p.border)
                            .child(div().flex_1().child(label(if kind == "formData" { "字段名" } else { "键" }, 10., p.ink_faint)))
                            .child(div().flex_1().child(label(if kind == "formData" { "值 / 文件" } else { "值" }, 10., p.ink_faint)))
                            .child(div().w(px(26.))),
                    );
                    for row in &items {
                        let row_id = row.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                        let del_id = row_id.clone();
                        let key_id = super::row_input_id("body", &row_id, "key");
                        let val_id = super::row_input_id("body", &row_id, "value");
                        table = table.child(
                            div().flex().items_center().gap(px(8.)).px(px(2.)).py(px(2.))
                                .child(div().flex_1().min_w(px(0.)).child(var_field(cx, &key_id, field(cx, &key_id, "字段名"))))
                                .child(div().flex_1().min_w(px(0.)).child(var_field(cx, &val_id, field(cx, &val_id, "值"))))
                                .child(clickable(cx,
                                    div().w(px(26.)).flex().items_center().justify_center().child(icon(IconName::X, 13., p.ink_faint)),
                                    move || Intent::DeleteBodyItem(del_id.clone()))),
                        );
                    }
                    if items.is_empty() {
                        table = table.child(div().px(px(8.)).py(px(12.)).child(label("暂无字段", 11., p.ink_faint)));
                    }
                    let add_kind = kind.clone();
                    col = col.child(table).child(div().flex().items_center().gap(px(6.))
                        .child(button(cx, "body-add-item", "+ 新增字段", move || Intent::AddRow("body".into(), add_kind.clone())))
                        .child(label(if kind == "formData" { "multipart/form-data · 文件字段以本地路径/内容送入 core" } else { "application/x-www-form-urlencoded" }, 10., p.ink_faint)));
                }
                "graphql" => {
                    col = col.child(label("查询（Query / Mutation）", 10.5, p.ink_soft))
                        .child(area_box(cx, "body.query", 130.))
                        .child(label("变量 JSON", 10.5, p.ink_soft))
                        .child(area_box(cx, "body.variables", 80.))
                        .child(button(cx, "body-graphql-tpl", "GraphQL 模板", || Intent::ApplyTemplate("graphql".into())));
                }
                "binary" => {
                    col = col.child(label("本地文件路径（由 reqora-core 读取并 spool，不进入日志）", 10.5, p.ink_soft))
                        .child(field(cx, "body.binaryPath", "/path/to/file.bin"))
                        .child(label("二进制内容通过 reqora-core 的 body spool 上限保护", 10., p.ink_faint));
                }
                _ => {
                    col = col.child(div().px(px(8.)).py(px(16.))
                        .child(label("此请求无请求体。选择上方类型开始编辑。", 11., p.ink_faint)));
                }
            }
            if draft.get("protocol").and_then(Value::as_str) == Some("soap") {
                col = col.child(div().border_t_1().border_color(p.border).pt(px(8.)).flex().flex_col().gap(px(6.))
                    .child(label("SOAP 信封", 11., p.ink))
                    .child(label("SOAPAction", 10., p.ink_soft))
                    .child(field(cx, "soap.action", "urn:example:Action"))
                    .child(area_box(cx, "soap.envelope", 150.))
                    .child(button(cx, "soap-tpl", "SOAP 信封模板", || Intent::ApplyTemplate("soap".into()))));
            }
        }
        EditorTab::Auth => {
            let kind = auth_type(draft);
            let auth = draft.get("auth").cloned().unwrap_or_else(|| serde_json::json!({}));
            let auth_str = |key: &str| auth.get(key).and_then(Value::as_str).unwrap_or("").to_string();
            let auth_bool = |key: &str| auth.get(key).and_then(Value::as_bool).unwrap_or(false);
            let t = |key: &str| cx.t(key);
            let type_options = vec![
                ("none".to_string(), t("request.editor.auth.option.none")),
                ("inherit".to_string(), t("request.editor.auth.option.inherit")),
                ("bearer".to_string(), "Bearer Token".to_string()),
                ("basic".to_string(), "Basic Auth".to_string()),
                ("apiKey".to_string(), "API Key".to_string()),
                ("oauth2".to_string(), "OAuth 2.0".to_string()),
                ("awsSigV4".to_string(), "AWS SigV4".to_string()),
                ("mtls".to_string(), t("request.editor.auth.option.mtls")),
            ];
            let type_label = type_options.iter().find(|(value, _)| *value == kind)
                .map(|(_, label_text)| label_text.clone()).unwrap_or_else(|| "None".into());
            col = col.child(div().max_w(px(280.)).flex().flex_col().gap(px(4.))
                .child(label(t("request.editor.auth.type.label"), 10., p.ink_faint))
                .child(select_box(cx, type_label, crate::ui::context_menu::ContextMenuTarget::DraftSelect {
                    field: "auth.type".into(), title: t("request.editor.auth.type.label"),
                    options: type_options, current: kind.clone(),
                }, 360., 230.)));
            match kind.as_str() {
                "bearer" => {
                    col = col.child(auth_field(cx, &t("request.editor.auth.bearer.label"), "auth.token", "{{token}}"));
                }
                "basic" => {
                    col = col.child(div().flex().items_start().gap(px(12.))
                        .child(auth_field(cx, &t("request.editor.auth.basic.username"), "auth.username", "username"))
                        .child(auth_field(cx, &t("request.editor.auth.basic.password"), "auth.password", "password")));
                }
                "apiKey" => {
                    let location = auth_str("location");
                    let location = if location.is_empty() { "header".to_string() } else { location };
                    let loc_options = vec![("header".to_string(), "Header".to_string()), ("query".to_string(), "Query".to_string())];
                    let loc_label = if location == "query" { "Query" } else { "Header" };
                    col = col.child(div().flex().items_end().gap(px(12.))
                        .child(auth_field(cx, "Key", "auth.key", "X-Api-Key"))
                        .child(auth_field(cx, "Value", "auth.value", "{{apiKey}}"))
                        .child(div().w(px(140.)).flex().flex_col().gap(px(4.))
                            .child(label(t("request.editor.auth.apiKey.location"), 10., p.ink_faint))
                            .child(select_box(cx, loc_label, crate::ui::context_menu::ContextMenuTarget::DraftSelect {
                                field: "auth.location".into(), title: t("request.editor.auth.apiKey.location"),
                                options: loc_options, current: location,
                            }, 470., 250.))));
                }
                "inherit" => {
                    col = col.child(hint_card(t("request.editor.auth.inherit.hint"), &p));
                }
                "oauth2" => {
                    let grant = { let g = auth_str("grant"); if g.is_empty() { "authorizationCode".to_string() } else { g } };
                    let client_auth = { let c = auth_str("clientAuth"); if c.is_empty() { "body".to_string() } else { c } };
                    let grant_options = vec![
                        ("authorizationCode".to_string(), t("request.editor.oauth.grant.authorizationCode")),
                        ("clientCredentials".to_string(), t("request.editor.oauth.grant.clientCredentials")),
                        ("password".to_string(), t("request.editor.oauth.grant.password")),
                        ("implicit".to_string(), t("request.editor.oauth.grant.implicit")),
                    ];
                    let client_auth_options = vec![
                        ("body".to_string(), t("request.editor.oauth.clientAuth.body")),
                        ("basic".to_string(), t("request.editor.oauth.clientAuth.basic")),
                    ];
                    let grant_label = grant_options.iter().find(|(v, _)| *v == grant).map(|(_, l)| l.clone()).unwrap_or_default();
                    let client_auth_label = client_auth_options.iter().find(|(v, _)| *v == client_auth).map(|(_, l)| l.clone()).unwrap_or_default();
                    let is_auth_code = grant == "authorizationCode";
                    let is_password = grant == "password";
                    let mut grid = div().flex().flex_wrap().gap(px(10.))
                        .child(auth_select_box(cx, &t("request.editor.oauth.label.grant"), grant_label, "auth.grant",
                            t("request.editor.oauth.label.grant"), grant_options, grant.clone(), 360., 270.))
                        .child(auth_select_box(cx, &t("request.editor.oauth.label.clientAuth"), client_auth_label, "auth.clientAuth",
                            t("request.editor.oauth.label.clientAuth"), client_auth_options, client_auth, 470., 270.))
                        .child(auth_field(cx, &t("request.editor.oauth.label.authUrl"), "auth.authUrl", "https://idp.example.com/oauth2/authorize"))
                        .child(auth_field(cx, &t("request.editor.oauth.label.tokenUrl"), "auth.tokenUrl", "https://idp.example.com/oauth2/token"))
                        .child(auth_field(cx, "Client ID", "auth.clientId", "client-id"))
                        .child(auth_field(cx, "Client Secret", "auth.clientSecret", "{{clientSecret}}"))
                        .child(auth_field(cx, &t("request.editor.oauth.label.scope"), "auth.scope", "openid profile"))
                        .child(auth_field(cx, &t("request.editor.oauth.label.audience"), "auth.audience", "audience"))
                        .child(auth_field(cx, &t("request.editor.oauth.label.redirectUri"), "auth.redirectUri", "http://127.0.0.1/callback"))
                        .child(auth_field(cx, &t("request.editor.oauth.label.tokenPrefix"), "auth.tokenPrefix", "Bearer"));
                    if is_password {
                        grid = grid
                            .child(auth_field(cx, &t("request.editor.oauth.label.username"), "auth.username", "username"))
                            .child(auth_field(cx, &t("request.editor.oauth.label.password"), "auth.password", "password"));
                    }
                    col = col.child(grid);
                    let pkce = auth_bool("pkce");
                    col = col.child(clickable(cx,
                        div().flex().items_center().gap(px(6.))
                            .child(icon(if pkce { IconName::SquareCheck } else { IconName::Square }, 13.,
                                if pkce { p.brand[5] } else { p.ink_faint }))
                            .child(label(t("request.editor.oauth.pkce"), 11., p.ink_soft)),
                        move || Intent::SetDraftBool("auth.pkce".into(), !pkce)));
                    let token = auth_str("accessToken");
                    if !token.is_empty() {
                        let token_type = auth_str("tokenType");
                        let expires = auth_history_text(&auth);
                        let info = t("request.editor.oauth.tokenInfo")
                            .replace("{{type}}", &if token_type.is_empty() { String::new() } else {
                                t("request.editor.oauth.tokenTypeSuffix").replace("{{type}}", &token_type)
                            })
                            .replace("{{expires}}", &expires);
                        col = col.child(hint_card(format!("{}{}{}", info,
                            if auth_str("refreshToken").is_empty() { String::new() } else { t("request.editor.oauth.hasRefresh") },
                            t("request.editor.oauth.tokenLocalOnly")), &p));
                    }
                    let get_token_intent = if is_auth_code || grant == "implicit" {
                        Intent::OAuth2Op(serde_json::json!({ "op": "authorize" }))
                    } else {
                        Intent::OAuth2Op(serde_json::json!({ "op": "token" }))
                    };
                    let mut actions = div().flex().items_center().gap(px(8.))
                        .child(wb_button(cx, "oauth-get-token", BtnKind::Primary, None, &t("request.editor.oauth.getToken"), move || get_token_intent.clone()));
                    if is_auth_code {
                        actions = actions.child(button(cx, "oauth-exchange", &t("request.editor.oauth.exchange"), || {
                            Intent::OAuth2Op(serde_json::json!({ "op": "exchange" }))
                        }));
                    }
                    col = col.child(actions);
                    if is_auth_code {
                        col = col.child(auth_field(cx, &t("request.editor.oauth.label.code"), "auth.code", &t("request.editor.oauth.placeholder.code")));
                    }
                    if let Some(error) = cx.snap.modal_fields.get("oauth.error").filter(|e| !e.is_empty()) {
                        col = col.child(div().px(px(8.)).py(px(6.)).rounded(px(6.)).bg(p.danger_soft)
                            .child(raw_label(error.clone(), 10.5, p.danger)));
                    }
                    if let Some(hint) = cx.snap.modal_fields.get("oauth.hint").filter(|h| !h.is_empty()) {
                        col = col.child(hint_card(hint.clone(), &p));
                    }
                    if let Some(url) = cx.snap.modal_fields.get("oauth.authorizeUrl").filter(|u| !u.is_empty()) {
                        col = col.child(div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(6.))
                            .rounded(px(6.)).border_1().border_color(p.border).bg(p.surface_muted)
                            .child(raw_mono(url.clone(), 10., p.ink_soft)));
                    }
                    col = col.child(hint_card(t("request.editor.oauth.help"), &p));
                }
                "awsSigV4" => {
                    let sign_query = auth_bool("signQuery");
                    let unsigned_payload = auth_bool("unsignedPayload");
                    col = col.child(div().flex().flex_wrap().gap(px(10.))
                        .child(auth_field(cx, "Access Key ID", "auth.accessKeyId", "AKIA…"))
                        .child(auth_field(cx, "Secret Access Key", "auth.secretAccessKey", "secret"))
                        .child(auth_field(cx, &t("request.editor.aws.label.sessionToken"), "auth.sessionToken", "session token"))
                        .child(auth_field(cx, "Region", "auth.region", "us-east-1"))
                        .child(auth_field(cx, "Service", "auth.service", "execute-api / s3"))
                        .child(auth_field(cx, &t("request.editor.aws.label.expiresIn"), "auth.expiresIn", "3600")))
                        .child(div().flex().items_center().gap(px(16.))
                            .child(clickable(cx,
                                div().flex().items_center().gap(px(6.))
                                    .child(icon(if sign_query { IconName::SquareCheck } else { IconName::Square }, 13.,
                                        if sign_query { p.brand[5] } else { p.ink_faint }))
                                    .child(label(t("request.editor.aws.signQuery"), 11., p.ink_soft)),
                                move || Intent::SetDraftBool("auth.signQuery".into(), !sign_query)))
                            .child(clickable(cx,
                                div().flex().items_center().gap(px(6.))
                                    .child(icon(if unsigned_payload { IconName::SquareCheck } else { IconName::Square }, 13.,
                                        if unsigned_payload { p.brand[5] } else { p.ink_faint }))
                                    .child(label(t("request.editor.aws.unsignedPayload"), 11., p.ink_soft)),
                                move || Intent::SetDraftBool("auth.unsignedPayload".into(), !unsigned_payload))))
                        .child(hint_card(t("request.editor.aws.help"), &p));
                }
                "mtls" => {
                    let min_tls = { let m = auth_str("minTlsVersion"); if m.is_empty() { "1.2".to_string() } else { m } };
                    let tls_options = vec![("1.2".to_string(), "TLS 1.2".to_string()), ("1.3".to_string(), "TLS 1.3".to_string())];
                    let mut grid = div().flex().flex_col().gap(px(10.))
                        .child(pem_field(cx, &t("request.editor.mtls.label.certPem"), "auth.certPem", "-----BEGIN CERTIFICATE-----"))
                        .child(pem_field(cx, &t("request.editor.mtls.label.keyPem"), "auth.keyPem", "-----BEGIN PRIVATE KEY-----"))
                        .child(pem_field(cx, &t("request.editor.mtls.label.caPem"), "auth.caPem", "-----BEGIN CERTIFICATE-----"))
                        .child(div().flex().flex_wrap().gap(px(10.))
                            .child(auth_field(cx, &t("request.editor.mtls.label.passphrase"), "auth.passphrase", "passphrase"))
                            .child(auth_select_box(cx, &t("request.editor.mtls.label.minTls"), min_tls.clone(), "auth.minTlsVersion",
                                t("request.editor.mtls.label.minTls"), tls_options, min_tls, 360., 400.))
                            .child(auth_field(cx, &t("request.editor.mtls.label.serverName"), "auth.serverName", "example.com")))
                        .child(div().flex().flex_col().gap(px(4.))
                            .child(label(t("request.editor.mtls.label.p12"), 10., p.ink_faint))
                            .child(var_field(cx, "auth.p12Base64", area_box(cx, "auth.p12Base64", 70.))))
                        .child(hint_card(t("request.editor.mtls.help"), &p));
                    grid = grid.child(div().flex().items_center().gap(px(8.))
                        .child(label("PEM 仅保存在本机加密工作区，不上传、不写入日志", 10., p.ink_faint)));
                    col = col.child(grid);
                }
                _ => {
                    col = col.child(label("当前请求不使用鉴权。", 10.5, p.ink_faint));
                }
            }
            col = col.child(div().flex().items_center().gap(px(6.)).pt(px(6.))
                .child(label("快速模板:", 10., p.ink_faint))
                .child(chip(cx, "Bearer 鉴权", false, || Intent::ApplyTemplate("auth-bearer".into()))));
        }
        EditorTab::PreScript => {
            let mut hint = String::new();
            hint.push_str(&cx.t("request.editor.pre.hint.1"));
            hint.push_str(" setVar() ");
            hint.push_str(&cx.t("request.editor.pre.hint.2"));
            hint.push_str(" {{VAR}} ");
            hint.push_str(&cx.t("request.editor.pre.hint.3"));
            col = col.child(div().flex().items_center().gap(px(8.))
                    .child(text("前置脚本（发送前执行）", 11.5, p.ink_soft, FontWeight::SEMIBOLD))
                    .child(div().ml_auto().child(chip(cx, "插入脚本模板", false, || Intent::OpenModal("code-template".into())))))
                .child(area_box(cx, "draft.preScript", 150.))
                .child(hint_card(hint, &p));
        }
        EditorTab::PostScript => {
            let mut hint = String::new();
            hint.push_str(&cx.t("request.editor.post.hint.1"));
            hint.push_str(" test() ");
            hint.push_str(&cx.t("request.editor.post.hint.2"));
            hint.push_str(" assert() ");
            hint.push_str(&cx.t("request.editor.post.hint.4"));
            col = col.child(div().flex().items_center().gap(px(8.))
                    .child(text("后置脚本（收到响应后执行）", 11.5, p.ink_soft, FontWeight::SEMIBOLD))
                    .child(div().ml_auto().child(chip(cx, "插入脚本模板", false, || Intent::OpenModal("code-template".into())))))
                .child(area_box(cx, "draft.postScript", 150.))
                .child(hint_card(hint, &p));
        }
        EditorTab::Assertions => {
            let rows = draft.get("assertions").and_then(Value::as_array).cloned().unwrap_or_default();
            col = col.child(section_title(format!("断言 · {} 项（响应到达后自动评估）", rows.len()), &p));
            for row in &rows {
                let id = row.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                let enabled = row.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                let id_toggle = id.clone();
                let id_del = id.clone();
                col = col.child(
                    div().flex().items_center().gap(px(8.)).px(px(2.)).py(px(2.))
                        .child(clickable(cx,
                            div().w(px(32.)).flex().items_center().justify_center()
                                .child(icon(if enabled { IconName::SquareCheck } else { IconName::Square }, 12., if enabled { p.brand[5] } else { p.ink_faint })),
                            move || Intent::ToggleRowEnabled("assertions".into(), id_toggle.clone(), (!enabled).to_string())))
                        .child({ let aid = super::row_input_id("assertions", &id, "expression"); var_field(cx, &aid, field(cx, &aid, "status == 200")) })
                        .child(clickable(cx,
                            div().w(px(26.)).flex().items_center().justify_center().child(icon(IconName::X, 13., p.ink_faint)),
                            move || Intent::DeleteRow("assertions".into(), id_del.clone()))),
                );
            }
            if rows.is_empty() {
                col = col.child(div().px(px(8.)).py(px(12.)).child(label("暂无断言。支持 status == 200、body contains \"ok\"、jsonpath $.data.id == 1、responseTime < 500。", 10.5, p.ink_faint)));
            }
            col = col.child(div().flex().items_center().gap(px(6.)).flex_wrap()
                .child(button(cx, "assert-add", "+ 新增断言", || Intent::AddRow("assertions".into(), "row".into())))
                .child(button(cx, "assert-200", "status == 200", || Intent::AddRowWithValues("assertions".into(), "".into(), "status == 200".into())))
                .child(button(cx, "assert-time", "responseTime < 500", || Intent::AddRowWithValues("assertions".into(), "".into(), "responseTime < 500".into())))
                .child(button(cx, "assert-json", "jsonpath $.id != null", || Intent::AddRowWithValues("assertions".into(), "".into(), "jsonpath $.id != null".into()))));
        }
        EditorTab::Settings => {
            let timeout = draft.get("timeoutSecs").and_then(Value::as_u64)
                .or_else(|| settings.get("timeoutSecs").and_then(Value::as_u64)).unwrap_or(30);
            let follow = bool_setting(draft, &settings, "followRedirects", true);
            let tls = bool_setting(draft, &settings, "verifyTls", true);
            let cookies = bool_setting(draft, &settings, "useCookies", true);
            let version = draft.get("httpVersion").and_then(Value::as_str)
                .or_else(|| settings.get("httpVersion").and_then(Value::as_str)).unwrap_or("auto").to_string();
            col = col.child(section_title("请求级设置（覆盖全局设置，仅对本请求生效）", &p))
                .child(div().flex().items_center().gap(px(8.))
                    .child(div().w(px(112.)).child(label(format!("超时 ({timeout}s)"), 11., p.ink)))
                    .child(div().w(px(120.)).child(input_box(cx, "draft.timeoutSecs", "30", 30.)))
                    .child(button(cx, "timeout-dec", "-5s", || Intent::UpdateSettings("timeoutSecs".into(), "-5".into())))
                    .child(button(cx, "timeout-inc", "+5s", || Intent::UpdateSettings("timeoutSecs".into(), "5".into())))
                    .child(label("输入框为请求级覆盖；全局设置见设置中心", 10., p.ink_faint)))
                .child(toggle_row(cx, "跟随重定向", "关闭后 3xx 直接作为响应返回", "followRedirects", follow))
                .child(toggle_row(cx, "校验 TLS 证书", "仅调试自签证书时可关闭，默认保持开启", "verifyTls", tls))
                .child(toggle_row(cx, "使用 Cookie 罐", "由 reqora-core CookieStore 管理，请求间共享", "useCookies", cookies))
                .child(div().flex().items_center().gap(px(8.))
                    .child(div().w(px(112.)).child(label("代理 URL", 11., p.ink)))
                    .child(div().flex_1().min_w(px(0.)).child(input_box(cx, "draft.proxyUrl", "代理地址（留空不使用代理）", 30.))))
                .child(div().flex().items_center().gap(px(6.))
                    .child(div().w(px(112.)).child(label("HTTP 版本", 11., p.ink)))
                    .children(HTTP_VERSIONS.iter().map(|(key, text)| {
                        let key = *key;
                        chip(cx, *text, version == key, move || Intent::SetDraftField("httpVersion".into(), key.into()))
                    })))
                .child(div().flex().items_center().gap(px(6.)).pt(px(6.))
                    .child(button(cx, "req-settings-global", "打开全局设置中心", || Intent::OpenModal("settings".into())))
                    .child(button(cx, "req-settings-ai", "AI 生成请求", || Intent::OpenModal("ai-generate".into()))))
                .child(protocol_inline(cx));
        }
    }
    col
}

fn select_box(
    cx: &Cx<'_>,
    current_label: impl Into<String>,
    target: crate::ui::context_menu::ContextMenuTarget,
    x: f32,
    y: f32,
) -> Div {
    let p = palette(cx.mode);
    clickable(cx,
        div().h(px(30.)).px(px(9.)).flex().items_center().justify_between().gap(px(8.))
            .rounded(px(6.)).border_1().border_color(p.border).bg(p.surface_muted)
            .child(label(current_label.into(), 11., p.ink))
            .child(icon(IconName::ChevronDown, 12., p.ink_faint)),
        move || Intent::OpenContextMenu(Box::new(target.clone()), x, y))
}

#[allow(clippy::too_many_arguments)]
fn auth_select_box(
    cx: &Cx<'_>,
    title: &str,
    current_label: String,
    field: &str,
    picker_title: String,
    options: Vec<(String, String)>,
    current: String,
    x: f32,
    y: f32,
) -> Div {
    let p = palette(cx.mode);
    let field = field.to_string();
    div().w(px(220.)).flex().flex_col().gap(px(4.))
        .child(label(title, 10., p.ink_faint))
        .child(select_box(cx, current_label, crate::ui::context_menu::ContextMenuTarget::DraftSelect {
            field, title: picker_title, options, current,
        }, x, y))
}

fn auth_field(cx: &Cx<'_>, title: &str, id: &str, placeholder: &str) -> Div {
    let p = palette(cx.mode);
    div().w(px(220.)).flex().flex_col().gap(px(4.))
        .child(label(title, 10., p.ink_faint))
        .child(var_field(cx, id, field(cx, id, placeholder)))
}

fn pem_field(cx: &Cx<'_>, title: &str, id: &str, placeholder: &str) -> Div {
    let p = palette(cx.mode);
    let _ = placeholder;
    div().flex().flex_col().gap(px(4.))
        .child(label(title, 10., p.ink_faint))
        .child(var_field(cx, id, area_box(cx, id, 72.)))
}

fn auth_history_text(auth: &Value) -> String {
    let raw = auth.get("expiresAt");
    let Some(value) = raw else { return "未知".into() };
    let text = match value {
        Value::Number(number) => number.as_i64().map(|n| {
            let ms = if n < 1_000_000_000_000 { n * 1000 } else { n };
            format!("{ms}")
        }).unwrap_or_default(),
        Value::String(text) => text.clone(),
        _ => String::new(),
    };
    if text.is_empty() { "未知".into() } else { text }
}

fn wrap_field(cx: &Cx<'_>, title: &str, id: &str, placeholder: &str) -> Div {
    let p = palette(cx.mode);
    div().flex().items_center().gap(px(8.))
        .child(div().w(px(112.)).child(label(title, 10.5, p.ink_soft)))
        .child(div().flex_1().min_w(px(0.)).child(var_field(cx, id, field(cx, id, placeholder))))
}

fn env_vars(cx: &Cx<'_>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Some(envs) = cx.snap.snapshot.get("environments").and_then(Value::as_array) else { return out };
    let active_id = cx.snap.snapshot.get("activeEnvironmentId").and_then(Value::as_str);
    let env = envs.iter().find(|e| e.get("id").and_then(Value::as_str) == active_id).or_else(|| envs.first());
    if let Some(env) = env {
        for var in env.get("variables").and_then(Value::as_array).into_iter().flatten() {
            let key = var.get("key").and_then(Value::as_str).unwrap_or_default().to_string();
            if !key.is_empty() {
                out.push((key, var.get("value").and_then(Value::as_str).unwrap_or_default().to_string()));
            }
        }
    }
    out
}

/// Response status helper reused by detail pages.
pub fn response_status(cx: &Cx<'_>) -> Div {
    match cx.snap.response.as_ref() {
        Some(response) => {
            let status = response.get("status").and_then(Value::as_u64).unwrap_or(0);
            if status == 0 {
                super::widgets::pill(
                    response.get("errorCode").and_then(Value::as_str).unwrap_or("error"),
                    palette(cx.mode).danger,
                    palette(cx.mode).danger_soft,
                )
            } else {
                status_pill(status, cx.mode)
            }
        }
        None => div(),
    }
}

pub fn clickable_row(cx: &Cx<'_>, text: impl Into<gpui_kit::SharedString>, make: impl Fn() -> Intent + Send + Sync + 'static) -> Div {
    let p = palette(cx.mode);
    clickable(cx,
        div().px(px(8.)).py(px(5.)).rounded(px(6.)).child(label(text, 11., p.ink)),
        make)
}

#[allow(dead_code)]
fn _keep_imports(cx: &Cx<'_>) -> Div {
    let _ = clickable_many(cx, div(), std::vec::Vec::new);
    let _ = input_box(cx, "", "", 30.);
    let _ = area_box(cx, "", 80.);
    div()
}
