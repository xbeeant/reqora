//! Request editor: protocol bar, method/URL/send controls, resolved URL bar,
//! and all seven configuration tabs with real editable forms.

use gpui_kit::prelude::*;
use gpui_kit::component::input::Position;
use gpui_kit::{Div, MouseButton, div, px};
use serde_json::Value;

use crate::state::{EditorTab, Intent};
use crate::theme::{method_color, palette};
use crate::variable_tools::{apply_completion, utf16_column};

use super::widgets::ScrollExt;
use gpui_kit::assets::IconName;
use super::widgets::{
    icon,
    area_box, button, chip, clickable, clickable_many, danger_button, field, input_box, label,
    primary_button, raw_label, raw_mono, section_title, status_pill,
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
const PROTOCOLS: [(&str, &str); 5] = [
    ("http", "HTTP"), ("ws", "WebSocket"), ("mqtt", "MQTT"), ("soap", "SOAP"), ("grpc", "gRPC"),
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
pub(super) fn variable_menu(cx: &Cx<'_>, menu: &super::VarMenu) -> Div {
    let p = palette(cx.mode);
    let input = cx.inputs.get("url").cloned();
    let dispatch = cx.dispatch.clone();
    let mut list = div().flex().flex_col();
    for (index, item) in menu.suggestions.iter().enumerate() {
        let active = index == menu.highlight;
        let insert = item.insert.clone();
        let trigger = menu.trigger.clone();
        let entity = input.clone();
        let dispatch = dispatch.clone();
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
            let Some(entity) = entity.clone() else { return };
            let value = entity.read(cx).value().to_string();
            let (next, caret) = apply_completion(&value, &trigger, &insert);
            let column = utf16_column(&next, caret);
            entity.update(cx, |state, cx| {
                state.set_value(next.clone(), window, cx);
                state.set_cursor_position(Position::new(0, column), window, cx);
            });
            if let Some(dispatch) = &dispatch {
                dispatch(Intent::SetUrl(next));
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

fn row_table(cx: &Cx<'_>, target: &str, rows: &[Value], title: &str, value_label: &str) -> Div {
    let p = palette(cx.mode);
    let target_owned = target.to_string();
    let mut col = div().flex().flex_col().gap(px(4.));
    col = col.child(
        div().flex().items_center().gap(px(8.)).px(px(4.)).py(px(4.)).border_b_1().border_color(p.border)
            .child(div().w(px(38.)).child(label("启用", 10., p.ink_faint)))
            .child(div().flex_1().child(label(title, 10., p.ink_faint)))
            .child(div().flex_1().child(label(value_label, 10., p.ink_faint)))
            .child(div().w(px(26.))),
    );
    for row in rows {
        let id = row.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let enabled = row.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let key_id = super::row_input_id(target, &id, "key");
        let value_id = super::row_input_id(target, &id, "value");
        let t_toggle = target_owned.clone();
        let id_toggle = id.clone();
        let t_del = target_owned.clone();
        let id_del = id;
        let toggle = clickable(cx,
            div().w(px(38.)).flex().items_center().justify_center()
                .child(icon(if enabled { IconName::SquareCheck } else { IconName::Square }, 12., if enabled { p.brand[5] } else { p.ink_faint })),
            move || Intent::ToggleRowEnabled(t_toggle.clone(), id_toggle.clone(), (!enabled).to_string()));
        let delete = clickable(cx,
            div().w(px(26.)).flex().items_center().justify_center().child(icon(IconName::X, 13., p.ink_faint)),
            move || Intent::DeleteRow(t_del.clone(), id_del.clone()));
        col = col.child(
            div().flex().items_center().gap(px(8.)).px(px(2.)).py(px(2.))
                .when(!enabled, |el| el.opacity(0.55))
                .child(toggle)
                .child(div().flex_1().min_w(px(0.)).child(field(cx, &key_id, "键")))
                .child(div().flex_1().min_w(px(0.)).child(field(cx, &value_id, "值")))
                .child(delete),
        );
    }
    if rows.is_empty() {
        col = col.child(div().px(px(8.)).py(px(12.)).child(label("暂无条目，点击下方按钮新增或批量粘贴", 11., p.ink_faint)));
    }
    col
}

pub fn request_editor(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let draft = &cx.snap.draft;
    let method = draft.get("method").and_then(Value::as_str).unwrap_or("GET");
    let protocol = draft.get("protocol").and_then(Value::as_str).unwrap_or("http");
    let frozen = super::active_tab_frozen(cx.snap);

    let mut cfg = div().h(px(36.)).flex().items_stretch().flex_shrink_0()
        .border_b_1().border_color(p.border).bg(p.surface);
    for tab in EditorTab::ALL {
        let active = cx.editor_tab == tab;
        let cell = div().h_full().flex().items_center().gap(px(5.)).px(px(10.))
            .border_b_2().border_color(if active { p.brand[5] } else { gpui_kit::rgba(0x00000000) })
            .child(label(tab.label(), 11., if active { p.brand[6] } else { p.ink_faint }));
        cfg = cfg.child(clickable(cx, cell, move || Intent::SetEditorTab(tab)));
    }
    cfg = cfg.child(div().ml_auto().flex().items_center().gap(px(6.)).pr(px(8.))
        .child(label(format!("TLS · {}s", cx.snap.snapshot.get("settings").and_then(Value::as_object).and_then(|s| s.get("timeoutSecs")).and_then(Value::as_u64).unwrap_or(30)), 10., p.ink_faint)));

    let send_id = if cx.snap.is_sending { "editor-cancel" } else { "editor-send" };
    let send_button = if cx.snap.is_sending {
        danger_button(cx, send_id, "取消发送", || Intent::CancelSend(String::new()))
    } else {
        primary_button(cx, send_id, "发送", || Intent::SendCurrent)
    };
    let download_button = button(cx, "editor-send-download", "发送并下载", || Intent::SendCurrentDownload);
    let save_button = button(cx, "editor-save", if frozen { "只读冻结" } else { "保存" }, || Intent::SaveRequest);
    let curl_button = button(cx, "editor-import-curl", "导入 cURL", || Intent::OpenModal("curl-current".into()));

    // Resolved URL bar: environment switcher, resolved preview, missing vars.
    let envs = cx.snap.snapshot.get("environments").and_then(Value::as_array).cloned().unwrap_or_default();
    let active_env = cx.snap.snapshot.get("activeEnvironmentId").and_then(Value::as_str).unwrap_or_default().to_string();
    let mut env_bar = div().flex().items_center().gap(px(5.)).flex_wrap();
    if envs.is_empty() {
        env_bar = env_bar.child(clickable(cx,
            div().px(px(7.)).py(px(2.)).rounded(px(5.)).bg(p.warn_soft).border_1().border_color(p.warn)
                .child(label("未配置环境 · 点击管理", 9.5, p.warn)),
            || Intent::OpenModal("environment".into())));
    } else {
        for env in &envs {
            let id = env.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let name = env.get("name").and_then(Value::as_str).unwrap_or("环境").to_string();
            let active = active_env == id;
            env_bar = env_bar.child(clickable(cx,
                div().px(px(7.)).py(px(2.)).rounded(px(5.))
                    .border_1().border_color(if active { p.brand[3] } else { p.border })
                    .bg(if active { p.brand[0] } else { p.surface_muted })
                    .child(raw_label(name, 9.5, if active { p.brand[6] } else { p.ink_soft })),
                move || Intent::ChangeEnvironment(id.clone())));
        }
    }
    let resolved = if cx.snap.resolved_url.is_empty() {
        draft.get("url").and_then(Value::as_str).unwrap_or("").to_string()
    } else {
        cx.snap.resolved_url.clone()
    };
    let mut resolved_bar = div().flex().items_center().gap(px(8.)).px(px(12.)).py(px(5.))
        .border_b_1().border_color(p.border).bg(p.surface_muted)
        .child(label("URL", 9.5, p.ink_faint))
        .child(div().flex_1().min_w(px(0.)).child(if resolved.is_empty() { label("输入请求 URL 后在此预览变量替换结果", 10., p.ink_soft) } else { raw_mono(resolved.as_str(), 10., p.ink_soft) }))
        .child(env_bar);
    if !cx.snap.missing_variables.is_empty() {
        resolved_bar = resolved_bar.child(
            div().px(px(7.)).py(px(2.)).rounded(px(5.)).bg(p.warn_soft).border_1().border_color(p.warn)
                .child(div().flex().items_center().gap(px(3.)).child(label("缺少变量:", 9.5, p.warn)).child(raw_label(cx.snap.missing_variables.join(", "), 9.5, p.warn))),
        );
    }
    resolved_bar = resolved_bar.child(clickable(cx,
        div().px(px(7.)).py(px(2.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface)
            .child(label("管理环境", 9.5, p.ink_soft)),
        || Intent::OpenModal("environment".into())));

    // Protocol switcher bar (http / ws / mqtt / soap / grpc).
    let mut proto_bar = div().flex().items_center().gap(px(6.)).px(px(12.)).py(px(5.))
        .border_b_1().border_color(p.border).bg(p.surface);
    for (key, text) in PROTOCOLS {
        proto_bar = proto_bar.child(chip(cx, text, protocol == key, move || Intent::SetDraftField("protocol".into(), key.into())));
    }
    proto_bar = proto_bar.child(div().ml_auto().flex().items_center().gap(px(6.))
        .child(label(match protocol {
            "ws" => "WebSocket 会话 · 连接/发送/关闭",
            "mqtt" => "MQTT 3.1.1/5 · 连接/订阅/发布",
            "soap" => "SOAP · XML 信封 + SOAPAction",
            "grpc" => "gRPC · 反射/调用",
            _ => "HTTP · 唯一发送链 reqora-core",
        }, 9.5, p.ink_faint))
        .child(clickable(cx,
            div().px(px(7.)).py(px(3.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface_muted)
                .child(label("协议面板", 9.5, p.ink_soft)),
            || Intent::ToggleProtocolDock)));

    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col().bg(p.surface);
    col = col.child(
        div().flex().items_center().gap(px(8.)).px(px(12.)).py(px(9.))
            .border_b_1().border_color(p.border)
            .child(clickable(cx,
                div().w(px(104.)).h(px(34.)).flex().items_center().justify_center()
                    .rounded(px(7.)).border_1().border_color(p.border).bg(p.surface_muted)
                    .child(label(method, 12., method_color(method, cx.mode)).child(icon(IconName::ChevronDown, 9., p.ink_faint))),
                || Intent::CycleMethod))
            .child({
                let mut url_area = div().relative().flex_1().min_w(px(0.))
                    .child(input_box(cx, "url", "输入请求 URL（支持 {{变量}} 补全）", 34.));
                if let Some(menu) = cx.var_menu {
                    url_area = url_area.child(gpui_kit::deferred(variable_menu(cx, menu)));
                }
                url_area
            })
            .when(cx.snap.is_sending, |el| el.child(super::widgets::send_pulse(&p)))
            .child(send_button)
            .child(download_button)
            .child(save_button)
            .child(curl_button),
    );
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
    let name_bar = div().flex().items_center().gap(px(6.)).px(px(12.)).py(px(5.))
        .border_b_1().border_color(p.border).bg(p.surface)
        .child(label("名称", 9.5, p.ink_faint))
        .child(div().w(px(240.)).child(field(cx, "draft.name", "请求名称")));
    col = col.child(resolved_bar).child(proto_bar).child(name_bar).child(cfg).child(editor_tab_body(cx));
    col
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
    let mut col = div().flex_1().min_h(px(0.)).scroll_y()
        .flex().flex_col().p(px(12.)).gap(px(8.));
    match cx.editor_tab {
        EditorTab::Params => {
            let rows = draft.get("query").and_then(Value::as_array).cloned().unwrap_or_default();
            col = col.child(section_title(format!("查询参数 · {} 项", rows.len()), &p))
                .child(row_table(cx, "query", &rows, "键", "值"))
                .child(div().flex().items_center().gap(px(6.))
                    .child(button(cx, "query-add", "+ 新增参数", || Intent::AddRow("query".into(), "row".into())))
                    .child(button(cx, "query-bulk", "批量粘贴", || Intent::OpenModal("bulk-query".into())))
                    .child(label("支持 a=1&b=2、完整 URL 或每行一组，粘贴后自动拆分", 10., p.ink_faint)));
        }
        EditorTab::Headers => {
            let rows = draft.get("headers").and_then(Value::as_array).cloned().unwrap_or_default();
            col = col.child(section_title(format!("请求头 · {} 项", rows.len()), &p))
                .child(row_table(cx, "headers", &rows, "Header", "Value"))
                .child(div().flex().items_center().gap(px(6.)).flex_wrap()
                    .child(button(cx, "headers-add", "+ 新增请求头", || Intent::AddRow("headers".into(), "row".into())))
                    .child(button(cx, "hdr-json", "Content-Type: application/json", || {
                        Intent::AddRowWithValues("headers".into(), "Content-Type".into(), "application/json".into())
                    }))
                    .child(button(cx, "hdr-accept", "Accept: application/json", || {
                        Intent::AddRowWithValues("headers".into(), "Accept".into(), "application/json".into())
                    }))
                    .child(button(cx, "hdr-auth", "Authorization: Bearer", || {
                        Intent::AddRowWithValues("headers".into(), "Authorization".into(), "Bearer {{token}}".into())
                    })));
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
                    col = col.child(area_box(cx, "body.content", 180.))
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
                                .child(div().flex_1().min_w(px(0.)).child(field(cx, &key_id, "字段名")))
                                .child(div().flex_1().min_w(px(0.)).child(field(cx, &val_id, "值")))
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
            let mut types = div().flex().items_center().gap(px(5.)).flex_wrap();
            for (key, text) in AUTH_TYPES {
                types = types.child(chip(cx, text, kind == key, move || Intent::SetDraftField("auth.type".into(), key.into())));
            }
            col = col.child(types);
            let auth = draft.get("auth").cloned().unwrap_or_else(|| serde_json::json!({}));
            match kind.as_str() {
                "bearer" => {
                    col = col.child(wrap_field(cx, "Token", "auth.token", "{{token}}"));
                }
                "basic" => {
                    col = col.child(wrap_field(cx, "用户名", "auth.username", "username"))
                        .child(wrap_field(cx, "密码", "auth.password", "password"));
                }
                "apiKey" => {
                    col = col.child(wrap_field(cx, "Header / Query 名", "auth.key", "X-API-Key"))
                        .child(wrap_field(cx, "值", "auth.value", "{{apiKey}}"));
                }
                "oauth2" => {
                    let mode = auth.get("grantType").and_then(Value::as_str).unwrap_or("clientCredentials");
                    let mut grants = div().flex().items_center().gap(px(5.));
                    for (key, text) in [("clientCredentials", "Client Credentials"), ("password", "Password"), ("authorizationCode", "Authorization Code")] {
                        grants = grants.child(chip(cx, text, mode == key, move || {
                            Intent::SetDraftField("auth.grantType".into(), key.into())
                        }));
                    }
                    col = col.child(grants)
                        .child(wrap_field(cx, "Token URL", "auth.tokenUrl", "https://{{host}}/oauth/token"))
                        .child(wrap_field(cx, "Client ID", "auth.clientId", "client-id"))
                        .child(wrap_field(cx, "Client Secret", "auth.clientSecret", "{{clientSecret}}"))
                        .child(wrap_field(cx, "Scope", "auth.scope", "read write"))
                        .child(label("凭据只保存在本机保险库；发送时由 reqora-core 换取令牌，日志不记录密钥", 10., p.ink_faint));
                }
                "inherit" => {
                    col = col.child(label("继承所属集合的鉴权配置；集合未配置时按无鉴权发送", 10.5, p.ink_soft));
                }
                _ => {
                    col = col.child(label("当前请求不使用鉴权。", 10.5, p.ink_faint));
                }
            }
            col = col.child(div().flex().items_center().gap(px(6.)).pt(px(6.))
                .child(label("快速模板:", 10., p.ink_faint))
                .child(chip(cx, "Bearer 鉴权", false, || Intent::ApplyTemplate("auth-bearer".into()))));
        }
        EditorTab::Scripts => {
            col = col.child(div().flex().items_center().gap(px(6.))
                    .child(label("前置脚本（发送前执行）", 11., p.ink_soft))
                    .child(div().ml_auto().child(chip(cx, "插入脚本模板", false, || Intent::OpenModal("code-template".into())))))
                .child(area_box(cx, "draft.preScript", 130.))
                .child(label("后置脚本（收到响应后执行）", 11., p.ink_soft))
                .child(area_box(cx, "draft.postScript", 130.))
                .child(label("脚本在 reqora-core 受限运行时执行；敏感变量不会进入运行日志", 10., p.ink_faint));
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
                        .child(div().flex_1().min_w(px(0.)).child(field(cx, &super::row_input_id("assertions", &id, "expression"), "status == 200")))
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

fn wrap_field(cx: &Cx<'_>, title: &str, id: &str, placeholder: &str) -> Div {
    let p = palette(cx.mode);
    div().flex().items_center().gap(px(8.))
        .child(div().w(px(112.)).child(label(title, 10.5, p.ink_soft)))
        .child(div().flex_1().min_w(px(0.)).child(field(cx, id, placeholder)))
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
