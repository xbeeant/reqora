//! Docked multi-protocol panel: WebSocket, MQTT, TCP, SOAP, gRPC and MCP.
//! Every control issues a `ProtocolOp` and the workspace forwards to the
//! in-process service bridges; no fake sessions or degraded placeholders.

use gpui_kit::prelude::*;
use gpui_kit::{Div, div, px};
use serde_json::{Value, json};

use crate::state::Intent;
use crate::theme::palette;

use super::widgets::ScrollExt;
use super::Cx;
use gpui_kit::assets::IconName;
use super::widgets::{
    icon,
    area_box, button, chip, clickable, clickable_many, field, label, mono, pill, result_box, section_title,
};

fn tab(cx: &Cx<'_>, key: &str, text: &str, active: &str) -> Div {
    let p = palette(cx.mode);
    clickable(cx,
        div().px(px(10.)).py(px(5.)).rounded(px(5.))
            .border_1().border_color(if active == key { p.brand[3] } else { p.border })
            .bg(if active == key { p.brand[0] } else { p.surface_muted })
            .child(label(text.to_string(), 10., if active == key { p.brand[6] } else { p.ink_soft })),
        {
            let key = key.to_string();
            move || Intent::SetModalField("protocol.tab".into(), key.clone())
        })
}

fn draft_str(cx: &Cx<'_>, path: &str) -> String {
    let mut current = &cx.snap.draft;
    for part in path.split('.') {
        match current.get(part) {
            Some(next) => current = next,
            None => return String::new(),
        }
    }
    current.as_str().map(str::to_string).unwrap_or_default()
}

fn draft_val(cx: &Cx<'_>, path: &str) -> Value {
    let mut current = &cx.snap.draft;
    for part in path.split('.') {
        match current.get(part) {
            Some(next) => current = next,
            None => return Value::Null,
        }
    }
    current.clone()
}

fn modal_str(cx: &Cx<'_>, key: &str) -> String {
    cx.snap.modal_fields.get(key).cloned().unwrap_or_default()
}

pub fn protocol_dock(cx: &Cx<'_>) -> Div {
    if cx.snap.modal_fields.get("protocolOpen").map(String::as_str) != Some("1") {
        return div();
    }
    let p = palette(cx.mode);
    let current = cx.snap.modal_fields.get("protocol.tab").cloned()
        .unwrap_or_else(|| if cx.snap.protocol_tab.is_empty() { "ws".into() } else { cx.snap.protocol_tab.clone() });
    let mut tabs = div().flex().items_center().gap(px(5.));
    for (key, text) in [("ws", "WebSocket"), ("mqtt", "MQTT"), ("soap", "SOAP"), ("tcp", "TCP"), ("grpc", "gRPC"), ("mcp", "MCP")] {
        tabs = tabs.child(tab(cx, key, text, &current));
    }
    let header = div().flex().items_center().gap(px(8.)).px(px(12.)).py(px(6.))
        .border_b_1().border_color(p.border).bg(p.surface_muted)
        .child(label("协议面板", 11., p.ink_soft))
        .child(tabs)
        .child(div().ml_auto().flex().items_center().gap(px(6.))
            .child(label(format!("事件 {} 条", cx.snap.protocol_events.len()), 9.5, p.ink_faint))
            .child(button(cx, "proto-refresh", "刷新事件", || Intent::RefreshProtocols))
            .child(clickable(cx, div().px(px(6.)).child(icon(IconName::X, 12., p.ink_faint)), || Intent::ToggleProtocolDock)));
    let panel = match current.as_str() {
        "mqtt" => mqtt_panel(cx),
        "soap" => soap_panel(cx),
        "tcp" => tcp_panel(cx),
        "grpc" => grpc_panel(cx),
        "mcp" => mcp_panel(cx),
        _ => ws_panel(cx),
    };
    div().flex_shrink_0().border_t_1().border_color(p.border).bg(p.surface)
        .shadow(super::widgets::elevation(cx.mode))
        .child(header)
        .child(div().h(px(232.)).flex().min_h(px(0.))
            .child(div().flex_1().min_w(px(0.)).scroll_y().p(px(10.)).child(panel))
            .child(div().w(px(300.)).flex_shrink_0().border_l_1().border_color(p.border).p(px(8.))
                .flex().flex_col().gap(px(4.))
                .child(label("协议事件 / 结果", 10.5, p.ink_soft))
                .child(event_log(cx))
                .child(result_box(cx))))
}

fn event_log(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut col = div().flex().flex_col().gap(px(2.));
    if cx.snap.protocol_events.is_empty() {
        col = col.child(label("暂无事件", 10., p.ink_faint));
    }
    for event in cx.snap.protocol_events.iter().rev().take(20) {
        let kind = event.get("kind").and_then(Value::as_str)
            .or_else(|| event.get("type").and_then(Value::as_str)).unwrap_or("event");
        let text = serde_json::to_string(event).unwrap_or_default();
        col = col.child(div().flex().items_center().gap(px(5.))
            .child(pill(kind, p.brand[6], p.brand[0]))
            .child(mono(text.chars().take(120).collect::<String>(), 9.5, p.code_ink)));
    }
    col
}

fn ws_panel(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let url = draft_str(cx, "url");
    let headers = draft_val(cx, "headers");
    let message = modal_str(cx, "proto.ws.message");
    let mut col = div().flex().flex_col().gap(px(6.));
    col = col.child(div().flex().items_center().gap(px(6.))
        .child(label("WebSocket 会话", 11., p.ink_soft))
        .child(mono(if url.is_empty() { "(使用上方 URL)".to_string() } else { url.clone() }, 10., p.code_ink))
        .child(div().ml_auto().flex().items_center().gap(px(5.))
            .child(button(cx, "proto-ws-connect", "连接", {
                let headers = headers;
                move || Intent::ProtocolOp(json!({
                    "op": "ws-connect", "sessionId": "ws-main",
                    "url": url.clone(), "headers": headers.clone(),
                }))
            }))
            .child(button(cx, "proto-ws-close", "关闭", || Intent::ProtocolOp(json!({
                "op": "ws-close", "sessionId": "ws-main",
            }))))));
    col = col.child(div().flex().items_center().gap(px(6.))
        .child(label("发送文本帧", 10., p.ink_soft))
        .child(div().flex_1().min_w(px(0.)).child(field(cx, "modal:proto.ws.message", "文本或 JSON 消息")))
        .child(button(cx, "proto-ws-send", "发送", move || {
            let text = message.clone();
            Intent::ProtocolOp(json!({
                "op": "ws-send", "sessionId": "ws-main", "message": text,
            }))
        })));
    col.child(label("连接事件与收到的帧会出现在右侧事件列表；会话断开或关闭窗口后自动回收。", 10., p.ink_faint))
}

fn mqtt_panel(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let spec = draft_val(cx, "mqtt");
    let topic = draft_str(cx, "mqtt.topic");
    let qos = draft_val(cx, "mqtt.qos").as_u64().unwrap_or(0);
    let payload = draft_str(cx, "mqtt.payload");
    let retain = draft_val(cx, "mqtt.retain").as_bool().unwrap_or(false);
    let use_tls = draft_val(cx, "mqtt.useTls").as_bool().unwrap_or(false);
    let verify_tls = draft_val(cx, "mqtt.verifyTls").as_bool().unwrap_or(true);
    let mut col = div().flex().flex_col().gap(px(6.));
    col = col.child(section_title("MQTT 连接参数（写入当前草稿，随请求保存）", &p))
        .child(div().flex().items_center().gap(px(6.)).flex_wrap()
            .child(div().w(px(190.)).child(field(cx, "draft.mqtt.host", "broker.example.com")))
            .child(div().w(px(72.)).child(field(cx, "draft.mqtt.port", "端口")))
            .child(div().w(px(130.)).child(field(cx, "draft.mqtt.clientId", "client-id")))
            .child(div().w(px(120.)).child(field(cx, "draft.mqtt.username", "用户名")))
            .child(div().w(px(120.)).child(field(cx, "draft.mqtt.password", "密码（不落日志）")))
            .child(chip(cx, "TLS", use_tls, move || Intent::SetDraftBool("mqtt.useTls".into(), !use_tls)))
            .child(chip(cx, "校验证书", verify_tls, move || Intent::SetDraftBool("mqtt.verifyTls".into(), !verify_tls))));
    col = col.child(div().flex().items_center().gap(px(6.)).flex_wrap()
        .child(button(cx, "proto-mqtt-connect", "连接", {
            let spec = spec;
            move || Intent::ProtocolOp(json!({
                "op": "mqtt-connect", "sessionId": "mqtt-main", "spec": spec,
            }))
        }))
        .child(button(cx, "proto-mqtt-disconnect", "断开", || Intent::ProtocolOp(json!({
            "op": "mqtt-disconnect", "sessionId": "mqtt-main",
        })))));
    col = col.child(div().flex().items_center().gap(px(6.))
        .child(div().w(px(180.)).child(field(cx, "draft.mqtt.topic", "主题 topic")))
        .child(div().w(px(60.)).child(field(cx, "draft.mqtt.qos", "QoS 0-2")))
        .child(chip(cx, "保留消息", retain, move || Intent::SetDraftBool("mqtt.retain".into(), !retain)))
        .child(button(cx, "proto-mqtt-subscribe", "订阅", {
            let topic = topic.clone();
            move || Intent::ProtocolOp(json!({
                "op": "mqtt-subscribe", "sessionId": "mqtt-main", "topic": topic.clone(), "qos": qos,
            }))
        }))
        .child(button(cx, "proto-mqtt-unsubscribe", "取消订阅", {
            let topic = topic.clone();
            move || Intent::ProtocolOp(json!({
                "op": "mqtt-unsubscribe", "sessionId": "mqtt-main", "topic": topic.clone(),
            }))
        })));
    let modal_payload = modal_str(cx, "proto.mqtt.payload");
    let publish_payload = if payload.is_empty() { modal_payload } else { payload };
    let publish_topic = topic;
    col = col.child(div().flex().items_center().gap(px(6.))
        .child(label("Payload", 10., p.ink_soft))
        .child(div().flex_1().min_w(px(0.)).child(field(cx, "modal:proto.mqtt.payload", "发布内容")))
        .child(button(cx, "proto-mqtt-publish", "发布", move || Intent::ProtocolOp(json!({
            "op": "mqtt-publish", "sessionId": "mqtt-main",
            "topic": publish_topic.clone(), "payload": publish_payload.clone(), "qos": qos, "retain": retain,
        })))));
    col.child(label("协议版本在草稿 mqtt.version 中保存；订阅收到的消息作为事件显示在右侧。", 10., p.ink_faint))
}

fn soap_panel(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let draft = cx.snap.draft.clone();
    div().flex().flex_col().gap(px(6.)).h_full()
        .child(div().flex().items_center().gap(px(6.))
            .child(label("SOAP 信封（复用 reqora-core HTTP 发送链）", 11., p.ink_soft))
            .child(div().ml_auto().child(button(cx, "proto-soap-send", "发送信封", move || {
                Intent::ProtocolOp(json!({ "op": "soap-send", "draft": draft.clone() }))
            }))))
        .child(div().flex().items_center().gap(px(6.))
            .child(div().w(px(90.)).child(label("SOAPAction", 10., p.ink_soft)))
            .child(div().flex_1().child(field(cx, "soap.action", "urn:example:Action"))))
        .child(div().flex().items_center().gap(px(6.))
            .child(chip(cx, "SOAP 1.1 模板", false, || Intent::ApplyTemplate("soap".into())))
            .child(label("响应与断言写入调试视图，同时记录加密历史", 10., p.ink_faint)))
        .child(div().flex_1().min_h(px(0.)).child(area_box(cx, "soap.envelope", 150.)))
}

fn tcp_panel(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let address = modal_str(cx, "proto.tcp.address");
    let payload = modal_str(cx, "proto.tcp.payload");
    let newline = modal_str(cx, "proto.tcp.newline") != "0";
    let newline_for_send = newline;
    let timeout = modal_str(cx, "proto.tcp.timeoutMs").parse::<u64>().unwrap_or(5000);
    let address_for_send = address;
    let payload_for_send = payload;
    div().flex().flex_col().gap(px(6.))
        .child(div().flex().items_center().gap(px(6.))
            .child(label("TCP 调试", 11., p.ink_soft))
            .child(div().w(px(210.)).child(field(cx, "modal:proto.tcp.address", "host:port")))
            .child(div().w(px(90.)).child(field(cx, "modal:proto.tcp.timeoutMs", "5000")))
            .child(chip(cx, "追加换行", newline, move || {
                Intent::SetModalField("proto.tcp.newline".into(), if newline { "0".into() } else { "1".into() })
            }))
            .child(div().ml_auto().child(button(cx, "proto-tcp-send", "发送", move || {
                let mut p = json!({
                    "op": "tcp", "address": address_for_send.clone(), "payload": payload_for_send.clone(), "timeoutMs": timeout,
                });
                if newline_for_send { p["newline"] = json!(true); }
                Intent::ProtocolOp(p)
            }))))
        .child(label("载荷（文本）", 10., p.ink_soft))
        .child(div().flex_1().min_h(px(0.)).child(area_box(cx, "modal:proto.tcp.payload", 120.)))
        .child(label("仅连接目标地址做测试读写，结果写入右侧；不执行任何本地命令。", 10., p.ink_faint))
}

pub fn grpc_panel(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let address = modal_str(cx, "grpc.address");
    let service = modal_str(cx, "grpc.service");
    let method = modal_str(cx, "grpc.method");
    let message = modal_str(cx, "grpc.message");
    let address_for_invoke = address.clone();
    let service_for_invoke = service;
    let method_for_invoke = method;
    div().flex().flex_col().gap(px(6.))
        .child(div().flex().items_center().gap(px(6.))
            .child(label("gRPC", 11., p.ink_soft))
            .child(div().w(px(210.)).child(field(cx, "modal:grpc.address", "http://host:port")))
            .child(button(cx, "proto-grpc-reflect", "反射列出方法", move || {
                Intent::ProtocolOp(json!({
                    "op": "grpc-reflect", "address": address.clone(), "timeoutMs": 10000,
                }))
            })))
        .child(div().flex().items_center().gap(px(6.))
            .child(div().w(px(150.)).child(field(cx, "modal:grpc.service", "package.Service")))
            .child(div().w(px(150.)).child(field(cx, "modal:grpc.method", "Method")))
            .child(div().ml_auto().child(button(cx, "proto-grpc-invoke", "调用", move || {
                let message_json: Value = serde_json::from_str(&message).unwrap_or_else(|_| json!({}));
                Intent::ProtocolOp(json!({
                    "op": "grpc-invoke", "address": address_for_invoke.clone(), "service": service_for_invoke.clone(),
                    "method": method_for_invoke.clone(), "messageJson": message_json, "headers": {}, "timeoutMs": 30000,
                }))
            }))))
        .child(label("请求消息 JSON", 10., p.ink_soft))
        .child(div().flex_1().min_h(px(0.)).child(area_box(cx, "modal:grpc.message", 100.)))
}

pub fn mcp_panel(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let name = modal_str(cx, "mcp.name");
    let name = if name.is_empty() { "local".to_string() } else { name };
    let tool = modal_str(cx, "mcp.tool");
    let args = modal_str(cx, "mcp.args");
    let url = modal_str(cx, "mcp.url");
    let command = modal_str(cx, "mcp.command");
    let transport = if !url.trim().is_empty() { "http" } else { "stdio" };
    let name_for_connect = name.clone();
    let name_for_disconnect = name.clone();
    let name_for_call = name;
    div().flex().flex_col().gap(px(6.))
        .child(div().flex().items_center().gap(px(6.)).flex_wrap()
            .child(label("MCP", 11., p.ink_soft))
            .child(div().w(px(100.)).child(field(cx, "modal:mcp.name", "local")))
            .child(div().w(px(170.)).child(field(cx, "modal:mcp.url", "http(s):// MCP 端点")))
            .child(div().w(px(170.)).child(field(cx, "modal:mcp.command", "stdio 命令（白名单）")))
            .child(div().ml_auto().flex().items_center().gap(px(5.))
                .child(button(cx, "proto-mcp-connect", "连接", move || Intent::ProtocolOp(json!({
                    "op": "mcp-connect", "name": name_for_connect.clone(), "transport": transport,
                    "url": url.clone(), "command": command.clone(), "args": [],
                }))))
                .child(button(cx, "proto-mcp-disconnect", "断开", move || Intent::ProtocolOp(json!({ "op": "mcp-disconnect", "name": name_for_disconnect.clone() }))))))
        .child(div().flex().items_center().gap(px(6.))
            .child(div().w(px(170.)).child(field(cx, "modal:mcp.tool", "工具名")))
            .child(div().ml_auto().child(button(cx, "proto-mcp-call", "调用工具", move || {
                Intent::ProtocolOp(json!({
                    "op": "mcp-call", "name": name_for_call.clone(), "tool": tool.clone(),
                    "argumentsText": args.clone(),
                }))
            }))))
        .child(label("工具参数 JSON", 10., p.ink_soft))
        .child(div().flex_1().min_h(px(0.)).child(area_box(cx, "modal:mcp.args", 90.)))
}

#[allow(dead_code)]
fn _keep(cx: &Cx<'_>) -> Div {
    let _ = clickable_many(cx, div(), std::vec::Vec::new);
    let _ = field(cx, "", "");
    div()
}
