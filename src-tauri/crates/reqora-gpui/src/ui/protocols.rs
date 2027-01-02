//! Docked multi-protocol panel: WebSocket, MQTT, TCP, SOAP, gRPC and MCP.
//! Every control issues a `ProtocolOp` and the workspace forwards to the
//! in-process service bridges; no fake sessions or degraded placeholders.

use gpui_kit::prelude::*;
use gpui_kit::{Div, div, px};
use serde_json::{Value, json};

use crate::state::Intent;
use crate::theme::palette;

use super::Cx;
use super::widgets::ScrollExt;
use super::widgets::{
    area_box, button, chip, clickable, clickable_many, danger_button, field, icon, label, pill,
    primary_button, raw_label, raw_mono, raw_pill, result_box, section_title,
};
use gpui_kit::assets::IconName;

fn tab(cx: &Cx<'_>, key: &str, text: &str, active: &str) -> Div {
    let p = palette(cx.mode);
    clickable(
        cx,
        div()
            .px(px(10.))
            .py(px(5.))
            .rounded(px(5.))
            .border_1()
            .border_color(if active == key { p.selection_border } else { p.border })
            .bg(if active == key {
                p.brand[0]
            } else {
                p.surface_muted
            })
            .child(label(
                text.to_string(),
                10.,
                if active == key {
                    p.brand[6]
                } else {
                    p.ink_soft
                },
            )),
        {
            let key = key.to_string();
            move || Intent::SetModalField("protocol.tab".into(), key.clone())
        },
    )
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

fn modal_bool(cx: &Cx<'_>, key: &str, default: bool) -> bool {
    cx.snap
        .modal_fields
        .get(key)
        .map(|value| value == "true" || value == "1")
        .unwrap_or(default)
}

fn modal_u64(cx: &Cx<'_>, key: &str, default: u64) -> u64 {
    cx.snap
        .modal_fields
        .get(key)
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(default)
}

/// Parse `Key: Value` / `Key=Value` lines into a JSON object (metadata/env).
fn kv_object(text: &str) -> Value {
    let mut map = serde_json::Map::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let eq = trimmed.find('=');
        let colon = trimmed.find(':');
        let split_at = match (eq, colon) {
            (Some(eq), Some(colon)) => eq.min(colon),
            (Some(eq), None) => eq,
            (None, Some(colon)) => colon,
            (None, None) => continue,
        };
        let key = trimmed[..split_at].trim();
        if key.is_empty() {
            continue;
        }
        map.insert(key.to_string(), json!(trimmed[split_at + 1..].trim()));
    }
    Value::Object(map)
}

fn format_kv_object(value: &Value) -> String {
    let mut entries: Vec<(String, String)> = value
        .as_object()
        .map(|map| {
            map.iter()
                .map(|(key, value)| (key.clone(), value.as_str().unwrap_or_default().to_string()))
                .collect()
        })
        .unwrap_or_default();
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    entries
        .into_iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_lines(value: &Value) -> String {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// Hex dump 16 bytes per row like Web `hexDump` (32 hex chars per line).
pub fn hex_dump(hex: &str) -> String {
    let clean: String = hex
        .chars()
        .filter(|ch| ch.is_ascii_hexdigit())
        .collect::<String>();
    let pairs: Vec<String> = clean
        .as_bytes()
        .chunks(2)
        .filter(|chunk| chunk.len() == 2)
        .map(|chunk| String::from_utf8_lossy(chunk).to_ascii_lowercase())
        .collect();
    pairs
        .chunks(16)
        .map(|row| row.join(" "))
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_bytes(count: u64) -> String {
    if count < 1024 {
        format!("{count} B")
    } else {
        format!("{:.1} KB", count as f64 / 1024.0)
    }
}

pub fn protocol_dock(cx: &Cx<'_>) -> Div {
    if cx.snap.modal_fields.get("protocolOpen").map(String::as_str) != Some("1") {
        return div();
    }
    let p = palette(cx.mode);
    let current = cx
        .snap
        .modal_fields
        .get("protocol.tab")
        .cloned()
        .unwrap_or_else(|| {
            if cx.snap.protocol_tab.is_empty() {
                "ws".into()
            } else {
                cx.snap.protocol_tab.clone()
            }
        });
    let mut tabs = div().flex().items_center().gap(px(5.));
    for (key, text) in [
        ("ws", "WebSocket"),
        ("mqtt", "MQTT"),
        ("soap", "SOAP"),
        ("tcp", "TCP"),
        ("grpc", "gRPC"),
        ("mcp", "MCP"),
    ] {
        tabs = tabs.child(tab(cx, key, text, &current));
    }
    let header = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(12.))
        .py(px(6.))
        .border_b_1()
        .border_color(p.border)
        .bg(p.surface_muted)
        .child(label("协议面板", 11., p.ink_soft))
        .child(tabs)
        .child(
            div()
                .ml_auto()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(label(
                    format!("事件 {} 条", cx.snap.protocol_events.len()),
                    9.5,
                    p.ink_faint,
                ))
                .child(button(cx, "proto-refresh", "刷新事件", || {
                    Intent::RefreshProtocols
                }))
                .child(clickable(
                    cx,
                    div().px(px(6.)).child(icon(IconName::X, 12., p.ink_faint)),
                    || Intent::ToggleProtocolDock,
                )),
        );
    let panel = match current.as_str() {
        "mqtt" => mqtt_panel(cx),
        "soap" => soap_panel(cx),
        "tcp" => tcp_panel(cx),
        "grpc" => grpc_panel(cx),
        "mcp" => mcp_panel(cx),
        _ => ws_panel(cx),
    };
    div()
        .flex_shrink_0()
        .border_t_1()
        .border_color(p.border)
        .bg(p.surface)
        .shadow(super::widgets::elevation(cx.mode))
        .child(header)
        .child(
            div()
                .h(px(232.))
                .flex()
                .min_h(px(0.))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .scroll_y()
                        .p(px(10.))
                        .child(panel),
                )
                .child(
                    div()
                        .w(px(300.))
                        .flex_shrink_0()
                        .border_l_1()
                        .border_color(p.border)
                        .p(px(8.))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(label("协议事件 / 结果", 10.5, p.ink_soft))
                        .child(event_log(cx))
                        .child(result_box(cx)),
                ),
        )
}

fn event_log(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut col = div().flex().flex_col().gap(px(2.));
    if cx.snap.protocol_events.is_empty() {
        col = col.child(label("暂无事件", 10., p.ink_faint));
    }
    for event in cx.snap.protocol_events.iter().rev().take(20) {
        let kind = event
            .get("kind")
            .and_then(Value::as_str)
            .or_else(|| event.get("type").and_then(Value::as_str))
            .unwrap_or("event");
        let text = serde_json::to_string(event).unwrap_or_default();
        col = col.child(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .child(raw_pill(kind, p.brand[6], p.brand[0]))
                .child(raw_mono(
                    text.chars().take(120).collect::<String>(),
                    9.5,
                    p.code_ink,
                )),
        );
    }
    col
}

fn ws_panel(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let url = draft_str(cx, "url");
    let headers = draft_val(cx, "headers");
    let message = modal_str(cx, "proto.ws.message");
    let mut col = div().flex().flex_col().gap(px(6.));
    col = col.child(
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(label("WebSocket 会话", 11., p.ink_soft))
            .child(if url.is_empty() {
                label("(使用上方 URL)", 10., p.code_ink)
            } else {
                raw_mono(url.clone(), 10., p.code_ink)
            })
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(button(cx, "proto-ws-connect", "连接", {
                        let headers = headers;
                        move || {
                            Intent::ProtocolOp(json!({
                                "op": "ws-connect", "sessionId": "ws-main",
                                "url": url.clone(), "headers": headers.clone(),
                            }))
                        }
                    }))
                    .child(button(cx, "proto-ws-close", "关闭", || {
                        Intent::ProtocolOp(json!({
                            "op": "ws-close", "sessionId": "ws-main",
                        }))
                    })),
            ),
    );
    col = col.child(
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(label("发送文本帧", 10., p.ink_soft))
            .child(div().flex_1().min_w(px(0.)).child(field(
                cx,
                "modal:proto.ws.message",
                "文本或 JSON 消息",
            )))
            .child(button(cx, "proto-ws-send", "发送", move || {
                let text = message.clone();
                Intent::ProtocolOp(json!({
                    "op": "ws-send", "sessionId": "ws-main", "message": text,
                }))
            })),
    );
    col.child(label(
        "连接事件与收到的帧会出现在右侧事件列表；会话断开或关闭窗口后自动回收。",
        10.,
        p.ink_faint,
    ))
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
    col = col
        .child(section_title(
            "MQTT 连接参数（写入当前草稿，随请求保存）",
            &p,
        ))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .flex_wrap()
                .child(div().w(px(190.)).child(field(
                    cx,
                    "draft.mqtt.host",
                    "ws://broker.example.com:8083",
                )))
                .child(div().w(px(72.)).child(field(cx, "draft.mqtt.port", "端口")))
                .child(
                    div()
                        .w(px(100.))
                        .child(field(cx, "draft.mqtt.path", "WebSocket path")),
                )
                .child(
                    div()
                        .w(px(130.))
                        .child(field(cx, "draft.mqtt.clientId", "client-id")),
                )
                .child(
                    div()
                        .w(px(120.))
                        .child(field(cx, "draft.mqtt.username", "用户名")),
                )
                .child(div().w(px(120.)).child(field(
                    cx,
                    "draft.mqtt.password",
                    "密码（不落日志）",
                )))
                .child(chip(cx, "TLS", use_tls, move || {
                    Intent::SetDraftBool("mqtt.useTls".into(), !use_tls)
                }))
                .child(chip(cx, "校验证书", verify_tls, move || {
                    Intent::SetDraftBool("mqtt.verifyTls".into(), !verify_tls)
                })),
        );
    col = col.child(
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .flex_wrap()
            .child(button(cx, "proto-mqtt-connect", "连接", {
                let spec = spec;
                move || {
                    Intent::ProtocolOp(json!({
                        "op": "mqtt-connect", "sessionId": "mqtt-main", "spec": spec,
                    }))
                }
            }))
            .child(button(cx, "proto-mqtt-disconnect", "断开", || {
                Intent::ProtocolOp(json!({
                    "op": "mqtt-disconnect", "sessionId": "mqtt-main",
                }))
            })),
    );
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
    let publish_payload = if payload.is_empty() {
        modal_payload
    } else {
        payload
    };
    let publish_topic = topic;
    col = col.child(div().flex().items_center().gap(px(6.))
        .child(label("Payload", 10., p.ink_soft))
        .child(div().flex_1().min_w(px(0.)).child(field(cx, "modal:proto.mqtt.payload", "发布内容")))
        .child(button(cx, "proto-mqtt-publish", "发布", move || Intent::ProtocolOp(json!({
            "op": "mqtt-publish", "sessionId": "mqtt-main",
            "topic": publish_topic.clone(), "payload": publish_payload.clone(), "qos": qos, "retain": retain,
        })))));
    col.child(label(
        "协议版本在草稿 mqtt.version 中保存；订阅收到的消息作为事件显示在右侧。",
        10.,
        p.ink_faint,
    ))
}

fn soap_panel(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let draft = cx.snap.draft.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .h_full()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(label(
                    "SOAP 信封（复用 reqora-core HTTP 发送链）",
                    11.,
                    p.ink_soft,
                ))
                .child(div().ml_auto().child(button(
                    cx,
                    "proto-soap-send",
                    "发送信封",
                    move || {
                        Intent::ProtocolOp(json!({ "op": "soap-send", "draft": draft.clone() }))
                    },
                ))),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(div().w(px(90.)).child(label("SOAPAction", 10., p.ink_soft)))
                .child(
                    div()
                        .flex_1()
                        .child(field(cx, "soap.action", "urn:example:Action")),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(chip(cx, "SOAP 1.1 模板", false, || {
                    Intent::ApplyTemplate("soap".into())
                }))
                .child(label(
                    "响应与断言写入调试视图，同时记录加密历史",
                    10.,
                    p.ink_faint,
                )),
        )
        .child(
            div()
                .flex_1()
                .min_h(px(0.))
                .child(area_box(cx, "soap.envelope", 150.)),
        )
}

/// TCP debug panel aligned with Web TcpPanel: encoding/newline/read timeout,
/// raw result stats, warnings, text render and 16-byte hex dump.
fn tcp_panel(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let configured = modal_str(cx, "proto.tcp.address");
    let address = if configured.trim().is_empty() {
        draft_str(cx, "url")
    } else {
        configured
    };
    let payload = modal_str(cx, "proto.tcp.payload");
    let encoding = {
        let value = modal_str(cx, "proto.tcp.encoding");
        if value.is_empty() {
            "text".to_string()
        } else {
            value
        }
    };
    let newline = {
        let raw = modal_str(cx, "proto.tcp.newline");
        match raw.as_str() {
            "" | "1" => "lf".to_string(),
            "0" => "none".to_string(),
            other => other.to_string(),
        }
    };
    let connect_timeout = modal_u64(cx, "proto.tcp.connectTimeoutMs", 10_000);
    let read_timeout = modal_u64(cx, "proto.tcp.readTimeoutMs", 2_000);
    let address_for_send = address.clone();
    let payload_for_send = payload;
    let encoding_for_send = encoding.clone();
    let newline_for_send = newline.clone();
    let result = cx
        .snap
        .protocol_result
        .as_ref()
        .filter(|value| value.get("kind").and_then(Value::as_str) == Some("tcp"))
        .cloned();
    let ok_result = result
        .as_ref()
        .filter(|value| value.get("ok").and_then(Value::as_bool) == Some(true))
        .and_then(|value| value.get("result"))
        .cloned();
    let mut col = div().flex().flex_col().gap(px(6.));
    col = col.child(
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .flex_wrap()
            .child(label("TCP", 11., p.ink_soft))
            .child(div().w(px(200.)).child(field(
                cx,
                "modal:proto.tcp.address",
                "host:port 或 tls://host:port",
            )))
            .child(raw_mono(
                if address.is_empty() {
                    "—".to_string()
                } else {
                    address
                },
                9.5,
                p.ink_faint,
            ))
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .when(result.is_some(), |row| {
                        row.child(button(cx, "proto-tcp-clear", "清除", || {
                            Intent::ProtocolOp(json!({ "op": "clear-result", "target": "tcp" }))
                        }))
                    })
                    .child(primary_button(cx, "proto-tcp-send", "发送", move || {
                        Intent::ProtocolOp(json!({
                            "op": "tcp",
                            "address": address_for_send.clone(),
                            "encoding": encoding_for_send.clone(),
                            "payload": payload_for_send.clone(),
                            "newline": newline_for_send.clone(),
                            "connectTimeoutMs": connect_timeout,
                            "readTimeoutMs": read_timeout,
                        }))
                    })),
            ),
    );
    col = col.child(
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .flex_wrap()
            .child(label("编码", 10., p.ink_soft))
            .child(chip(cx, "文本", encoding == "text", || {
                Intent::SetModalField("proto.tcp.encoding".into(), "text".into())
            }))
            .child(chip(cx, "Hex", encoding == "hex", || {
                Intent::SetModalField("proto.tcp.encoding".into(), "hex".into())
            }))
            .child(label("换行", 10., p.ink_soft))
            .child(chip(cx, "LF", newline == "lf", || {
                Intent::SetModalField("proto.tcp.newline".into(), "lf".into())
            }))
            .child(chip(cx, "CRLF", newline == "crlf", || {
                Intent::SetModalField("proto.tcp.newline".into(), "crlf".into())
            }))
            .child(chip(cx, "无", newline == "none", || {
                Intent::SetModalField("proto.tcp.newline".into(), "none".into())
            }))
            .child(label("连接超时 ms", 10., p.ink_soft))
            .child(
                div()
                    .w(px(78.))
                    .child(field(cx, "modal:proto.tcp.connectTimeoutMs", "10000")),
            )
            .child(label("静默窗口 ms", 10., p.ink_soft))
            .child(
                div()
                    .w(px(78.))
                    .child(field(cx, "modal:proto.tcp.readTimeoutMs", "2000")),
            ),
    );
    col = col.child(label(
        if encoding == "hex" {
            "载荷（hex，空格忽略，奇数半字节会告警）"
        } else {
            "载荷（文本，支持 {{变量}}）"
        },
        10.,
        p.ink_soft,
    ));
    col = col.child(area_box(cx, "modal:proto.tcp.payload", 70.));
    col = col.child(label(
        "仅连接目标地址做一次测试读写（连接、发送、静默/EOF、关闭）；不执行本地命令。",
        9.5,
        p.ink_faint,
    ));
    if let Some(error) = result
        .as_ref()
        .filter(|value| value.get("ok").and_then(Value::as_bool) == Some(false))
        .and_then(|value| value.get("error"))
        .and_then(Value::as_str)
    {
        col = col.child(
            div()
                .px(px(8.))
                .py(px(5.))
                .rounded(px(6.))
                .bg(p.danger_soft)
                .child(raw_label(error.to_string(), 10., p.danger)),
        );
    }
    if let Some(data) = ok_result {
        let sent = data.get("sentBytes").and_then(Value::as_u64).unwrap_or(0);
        let received = data
            .get("receivedBytes")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let elapsed = data.get("elapsedMs").and_then(Value::as_u64).unwrap_or(0);
        let truncated = data
            .get("truncated")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let closed = data
            .get("closedByServer")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let data_hex = data
            .get("dataHex")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let data_text = data
            .get("dataText")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let warnings: Vec<String> = data
            .get("warnings")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let mut summary = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .flex_wrap()
            .child(pill(
                format!("已发送 {}", format_bytes(sent)),
                p.brand[6],
                p.brand[0],
            ))
            .child(pill(
                format!("已接收 {}", format_bytes(received)),
                p.ok,
                p.ok_soft,
            ))
            .child(pill(format!("{elapsed} ms"), p.ink_soft, p.surface_muted));
        if closed {
            summary = summary.child(pill("服务端已关闭", p.warn, p.warn_soft));
        }
        if truncated {
            summary = summary.child(pill("接收已截断", p.danger, p.danger_soft));
        }
        col = col.child(summary);
        for warning in warnings {
            col = col.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(2.))
                    .child(label("注意：", 9.5, p.warn))
                    .child(raw_label(warning, 9.5, p.warn)),
            );
        }
        col = col.child(
            div()
                .flex()
                .gap(px(8.))
                .items_start()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(label("响应文本（有损 UTF-8）", 10., p.ink_soft))
                        .child(
                            div()
                                .max_h(px(110.))
                                .scroll_y()
                                .p(px(6.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(p.border)
                                .bg(p.code_bg)
                                .child(raw_mono(
                                    if data_text.is_empty() {
                                        "(空)".to_string()
                                    } else {
                                        data_text
                                    },
                                    10.,
                                    p.code_ink,
                                )),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(label("Hex Dump · 16 字节/行", 10., p.ink_soft))
                        .child(
                            div()
                                .max_h(px(110.))
                                .scroll_y()
                                .p(px(6.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(p.border)
                                .bg(p.code_bg)
                                .child(raw_mono(
                                    if data_hex.is_empty() {
                                        "(空)".to_string()
                                    } else {
                                        hex_dump(&data_hex)
                                    },
                                    10.,
                                    p.code_ink,
                                )),
                        ),
                ),
        );
    } else if result.is_none() {
        col = col.child(empty_state_hint(
            "尚无 TCP 调试结果",
            "填写地址与载荷后发送；结果按 hex 与文本同时展示",
            cx.mode,
        ));
    }
    col
}

fn empty_state_hint(title: &str, hint: &str, mode: crate::theme::ThemeMode) -> Div {
    let p = palette(mode);
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(3.))
        .py(px(12.))
        .rounded(px(6.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface_muted)
        .child(label(title.to_string(), 10.5, p.ink_soft))
        .child(label(hint.to_string(), 9.5, p.ink_faint))
}

fn grpc_flow_label(client_streaming: bool, server_streaming: bool) -> &'static str {
    match (client_streaming, server_streaming) {
        (true, true) => "双向流",
        (true, false) => "客户端流",
        (false, true) => "服务端流",
        (false, false) => "一元",
    }
}

fn grpc_method_selected<'a>(
    schema: Option<&'a Value>,
    service: &str,
    method: &str,
) -> Option<&'a Value> {
    schema?
        .get("services")?
        .as_array()?
        .iter()
        .find(|item| item.get("name").and_then(Value::as_str) == Some(service))?
        .get("methods")?
        .as_array()?
        .iter()
        .find(|item| item.get("name").and_then(Value::as_str) == Some(method))
}

pub fn grpc_panel(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let address = modal_str(cx, "grpc.address");
    let files_text = modal_str(cx, "grpc.files");
    let service = modal_str(cx, "grpc.service");
    let method = modal_str(cx, "grpc.method");
    let message = modal_str(cx, "grpc.message");
    let stream_message = modal_str(cx, "grpc.streamMessage");
    let headers_text = modal_str(cx, "grpc.headers");
    let ca_pem = modal_str(cx, "grpc.caPem");
    let verify_tls = modal_bool(cx, "grpc.verifyTls", true);
    let timeout_ms = modal_u64(cx, "grpc.timeoutMs", 30_000);
    let schema = cx.snap.grpc_schema.clone();
    let descriptor_id = {
        let value = modal_str(cx, "grpc.descriptorId");
        if value.is_empty() {
            schema
                .as_ref()
                .and_then(|value| value.get("descriptorId"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        } else {
            value
        }
    };
    let selected_method = grpc_method_selected(schema.as_ref(), &service, &method).cloned();
    let client_streaming = selected_method
        .as_ref()
        .and_then(|item| item.get("clientStreaming"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let server_streaming = selected_method
        .as_ref()
        .and_then(|item| item.get("serverStreaming"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let streaming = client_streaming || server_streaming;
    let headers = kv_object(&headers_text);
    let ca_for_send = if ca_pem.trim().is_empty() {
        Value::Null
    } else {
        json!(ca_pem)
    };
    let mut col = div().flex().flex_col().gap(px(6.));
    col = col.child(div().flex().items_center().gap(px(6.)).flex_wrap()
        .child(label("gRPC", 11., p.ink_soft))
        .child(div().w(px(200.)).child(field(cx, "modal:grpc.address", "http://host:port 或 https://")))
        .child(chip(cx, "校验证书", verify_tls, move || {
            Intent::SetModalField("grpc.verifyTls".into(), if verify_tls { "0".into() } else { "1".into() })
        }))
        .child(label("超时 ms", 10., p.ink_soft))
        .child(div().w(px(76.)).child(field(cx, "modal:grpc.timeoutMs", "30000")))
        .child(div().ml_auto().flex().items_center().gap(px(5.))
            .child(button(cx, "proto-grpc-clear", "清除结果", || {
                Intent::ProtocolOp(json!({ "op": "clear-result", "target": "grpc" }))
            }))
            .child(button(cx, "proto-grpc-reflect", "反射列出方法", {
                let address = address.clone();
                let headers = headers.clone();
                let ca = ca_for_send.clone();
                move || Intent::ProtocolOp(json!({
                    "op": "grpc-reflect", "address": address.clone(),
                    "headers": headers, "timeoutMs": timeout_ms, "verifyTls": verify_tls, "caPem": ca,
                }))
            }))));
    col = col.child(
        div().flex().items_start().gap(px(8.)).child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .flex_wrap()
                        .child(div().w(px(140.)).child(field(
                            cx,
                            "modal:grpc.service",
                            "package.Service",
                        )))
                        .child(
                            div()
                                .w(px(140.))
                                .child(field(cx, "modal:grpc.method", "Method")),
                        )
                        .when(selected_method.is_some(), |row| {
                            row.child(pill(
                                grpc_flow_label(client_streaming, server_streaming),
                                if streaming { p.warn } else { p.brand[6] },
                                if streaming { p.warn_soft } else { p.brand[0] },
                            ))
                        }),
                )
                .child(label(
                    "Metadata（每行 Key: Value，随请求发送且不写入日志）",
                    10.,
                    p.ink_soft,
                ))
                .child(area_box(cx, "modal:grpc.headers", 30.))
                .child(label("CA PEM（可选，附加到系统根证书）", 10., p.ink_soft))
                .child(area_box(cx, "modal:grpc.caPem", 30.))
                .child(label("请求消息 JSON（proto3 JSON 映射）", 10., p.ink_soft))
                .child(area_box(cx, "modal:grpc.message", 64.)),
        ),
    );
    if streaming {
        col = col.child(div().flex().items_center().gap(px(6.)).flex_wrap()
            .child(button(cx, "proto-grpc-start", "开始流式", {
                let service = service.clone();
                let method = method.clone();
                move || {
                    let initial: Vec<String> = if message.trim().is_empty() {
                        Vec::new()
                    } else {
                        vec![message.clone()]
                    };
                    Intent::ProtocolOp(json!({
                        "op": "grpc-stream-start", "sessionId": "grpc-stream",
                        "descriptorId": descriptor_id.clone(), "address": address.clone(),
                        "service": service.clone(), "method": method.clone(),
                        "headers": headers, "timeoutMs": timeout_ms,
                        "initialMessages": initial, "verifyTls": verify_tls, "caPem": ca_for_send,
                    }))
                }
            }))
            .child(button(cx, "proto-grpc-half-close", "结束发送", || {
                Intent::ProtocolOp(json!({ "op": "grpc-stream-close", "sessionId": "grpc-stream" }))
            }))
            .child(danger_button(cx, "proto-grpc-cancel", "取消流", || {
                Intent::ProtocolOp(json!({ "op": "grpc-stream-cancel", "sessionId": "grpc-stream" }))
            })));
        col = col.child(div().flex().items_center().gap(px(6.))
            .child(div().flex_1().min_w(px(0.)).child(area_box(cx, "modal:grpc.streamMessage", 38.)))
            .child(button(cx, "proto-grpc-send-message", "发送消息", move || {
                Intent::ProtocolOp(json!({
                    "op": "grpc-stream-send", "sessionId": "grpc-stream",
                    "message": if stream_message.trim().is_empty() { "{}" } else { stream_message.as_str() },
                }))
            })));
    } else {
        col = col.child(div().flex().items_center().gap(px(6.))
            .child(button(cx, "proto-grpc-invoke", "调用", {
                let service = service.clone();
                let method = method.clone();
                move || Intent::ProtocolOp(json!({
                    "op": "grpc-invoke", "descriptorId": descriptor_id.clone(),
                    "address": address.clone(), "service": service.clone(), "method": method.clone(),
                    "messageJson": if message.trim().is_empty() { "{}" } else { message.as_str() },
                    "headers": headers, "timeoutMs": timeout_ms, "verifyTls": verify_tls, "caPem": ca_for_send,
                }))
            }))
            .child(label("一元调用返回状态/响应/耗时，结果见右侧；流式方法自动显示流式控制。", 9.5, p.ink_faint)));
    }
    col = col
        .child(label(
            "本地 .proto 文件（每行一个路径，编译后获得描述符供调用/流式使用）",
            10.,
            p.ink_soft,
        ))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .child(area_box(cx, "modal:grpc.files", 34.)),
                )
                .child(button(cx, "proto-grpc-compile", "编译 proto", {
                    move || {
                        let files: Vec<String> = files_text
                            .lines()
                            .map(str::trim)
                            .filter(|line| !line.is_empty())
                            .map(str::to_string)
                            .collect();
                        Intent::ProtocolOp(json!({ "op": "grpc-compile", "files": files }))
                    }
                })),
        );
    if let Some(schema) = schema {
        let descriptor = schema
            .get("descriptorId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let files = schema
            .get("files")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let services = schema
            .get("services")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        col = col.child(section_title(
            format!(
                "服务与方法 · {} 服务 · {} 文件 · 描述符 {}",
                services.len(),
                files.len(),
                descriptor.chars().take(12).collect::<String>()
            ),
            &p,
        ));
        if services.is_empty() {
            col = col.child(label("描述符中没有 service", 10., p.ink_faint));
        }
        let mut shown = 0usize;
        for svc in services {
            let svc_name = svc
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let methods = svc
                .get("methods")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut block = div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .p(px(6.))
                .rounded(px(6.))
                .bg(p.surface_muted)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(raw_mono(svc_name.clone(), 10., p.ink))
                        .child(label(format!("{} 个方法", methods.len()), 9.5, p.ink_faint)),
                );
            for item in methods {
                if shown >= 200 {
                    break;
                }
                shown += 1;
                let name = item
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let path = item
                    .get("path")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let input = item
                    .get("inputType")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let output = item
                    .get("outputType")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let client_streaming = item
                    .get("clientStreaming")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let server_streaming = item
                    .get("serverStreaming")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let active = service == svc_name && method == name;
                let pick_service = svc_name.clone();
                let pick_method = name;
                let pick_descriptor = descriptor.clone();
                block = block.child(clickable_many(
                    cx,
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .px(px(6.))
                        .py(px(3.))
                        .rounded(px(5.))
                        .border_1()
                        .border_color(if active { p.selection_border } else { p.border })
                        .bg(if active { p.selection_bg } else { p.surface })
                        .child(raw_mono(path, 9.5, p.code_ink))
                        .child(pill(
                            grpc_flow_label(client_streaming, server_streaming),
                            if client_streaming || server_streaming {
                                p.warn
                            } else {
                                p.ink_soft
                            },
                            if client_streaming || server_streaming {
                                p.warn_soft
                            } else {
                                p.surface_muted
                            },
                        ))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(3.))
                                .child(raw_label(input, 9., p.ink_faint))
                                .child(label("转", 9., p.ink_faint))
                                .child(raw_label(output, 9., p.ink_faint)),
                        ),
                    move || {
                        vec![
                            Intent::SetModalField("grpc.service".into(), pick_service.clone()),
                            Intent::SetModalField("grpc.method".into(), pick_method.clone()),
                            Intent::SetModalField(
                                "grpc.descriptorId".into(),
                                pick_descriptor.clone(),
                            ),
                        ]
                    },
                ));
            }
            col = col.child(block);
        }
    }
    col = col.child(grpc_stream_timeline(cx));
    col
}

fn grpc_stream_timeline(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let Some(stream) = cx.snap.grpc_stream.clone() else {
        return label(
            "流式会话时间线：选择流式方法后「开始流式」，消息与状态显示在此处。",
            9.5,
            p.ink_faint,
        );
    };
    let status = stream
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("none")
        .to_string();
    let (status_fg, status_bg) = match status.as_str() {
        "open" => (p.ok, p.ok_soft),
        "error" => (p.danger, p.danger_soft),
        "closed" => (p.ink_soft, p.surface_muted),
        _ => (p.warn, p.warn_soft),
    };
    let session_id = stream
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let method_path = stream
        .get("methodPath")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(3.))
        .p(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(p.border)
        .bg(p.code_bg)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .flex_wrap()
                .child(label("流式时间线", 10., p.ink_soft))
                .child(raw_pill(status, status_fg, status_bg))
                .child(raw_mono(session_id, 9.5, p.ink_faint))
                .when(!method_path.is_empty(), |row| {
                    row.child(raw_mono(method_path, 9.5, p.code_ink))
                })
                .when(
                    stream.get("clientStreaming").and_then(Value::as_bool) == Some(true),
                    |row| row.child(pill("client-stream", p.warn, p.warn_soft)),
                )
                .when(
                    stream.get("serverStreaming").and_then(Value::as_bool) == Some(true),
                    |row| row.child(pill("server-stream", p.warn, p.warn_soft)),
                )
                .when(
                    stream.get("halfClosed").and_then(Value::as_bool) == Some(true),
                    |row| row.child(pill("已半关闭", p.ink_soft, p.surface_muted)),
                ),
        );
    if let Some(error) = stream.get("error").and_then(Value::as_str) {
        col = col.child(
            div()
                .flex()
                .items_start()
                .gap(px(2.))
                .child(label("错误：", 9.5, p.danger))
                .child(raw_label(error, 9.5, p.danger)),
        );
    }
    if let Some(code) = stream.get("statusCode").and_then(Value::as_i64) {
        let message = stream
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or_default();
        col = col.child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(label("结束状态", 9.5, p.ink_soft))
                .child(raw_label(format!("{code} · {message}"), 9.5, p.ink_soft)),
        );
    }
    let messages = stream
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if messages.is_empty() {
        col = col.child(label(
            "暂无流消息；发送或等待服务端推送后点击「刷新事件」更新。",
            9.5,
            p.ink_faint,
        ));
    }
    for message in messages.iter().rev().take(30).rev() {
        let direction = message
            .get("direction")
            .and_then(Value::as_str)
            .unwrap_or("in");
        let at = message.get("atMs").and_then(Value::as_u64).unwrap_or(0);
        let json_text =
            serde_json::to_string(message.get("json").unwrap_or(&Value::Null)).unwrap_or_default();
        col = col.child(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .child(icon(
                    if direction == "out" {
                        IconName::ArrowRight
                    } else {
                        IconName::ArrowLeft
                    },
                    11.,
                    if direction == "out" { p.brand[6] } else { p.ok },
                ))
                .child(pill(
                    if direction == "out" { "out" } else { "in" },
                    if direction == "out" { p.brand[6] } else { p.ok },
                    if direction == "out" {
                        p.brand[0]
                    } else {
                        p.ok_soft
                    },
                ))
                .child(label(format!("{at}ms"), 9., p.ink_faint))
                .child(raw_mono(
                    json_text.chars().take(220).collect::<String>(),
                    9.5,
                    p.code_ink,
                )),
        );
    }
    col
}

fn mcp_server_summary(server: &Value) -> String {
    let transport = server
        .get("transport")
        .and_then(Value::as_str)
        .unwrap_or("stdio");
    if transport == "http" {
        server
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    } else {
        let command = server
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let args = server
            .get("args")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        if args.is_empty() {
            command.to_string()
        } else {
            format!("{command} {args}")
        }
    }
}

fn mcp_form_fields(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let transport = {
        let value = modal_str(cx, "mcp.transport");
        if value.is_empty() {
            "stdio".to_string()
        } else {
            value
        }
    };
    div()
        .flex()
        .flex_col()
        .gap(px(5.))
        .p(px(7.))
        .rounded(px(6.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface_muted)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .flex_wrap()
                .child(
                    div()
                        .w(px(120.))
                        .child(field(cx, "modal:mcp.name", "服务器名称")),
                )
                .child(chip(cx, "stdio", transport == "stdio", || {
                    Intent::SetModalField("mcp.transport".into(), "stdio".into())
                }))
                .child(chip(cx, "http", transport == "http", || {
                    Intent::SetModalField("mcp.transport".into(), "http".into())
                }))
                .child(label(
                    "stdio 命令须在白名单（node/npx/python/uv/docker…），不接受路径或内联执行标志",
                    9.,
                    p.ink_faint,
                )),
        )
        .when(transport == "stdio", |col| {
            col.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .w(px(130.))
                            .child(field(cx, "modal:mcp.command", "npx")),
                    )
                    .child(label("参数每行一个", 9.5, p.ink_soft)),
            )
            .child(area_box(cx, "modal:mcp.argsText", 38.))
            .child(label("环境变量（每行 K=V）", 9.5, p.ink_soft))
            .child(area_box(cx, "modal:mcp.envText", 30.))
        })
        .when(transport == "http", |col| {
            col.child(field(cx, "modal:mcp.url", "https://example.com/mcp"))
                .child(label("请求头（每行 K=V）", 9.5, p.ink_soft))
                .child(area_box(cx, "modal:mcp.headersText", 38.))
        })
}

pub fn mcp_panel(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let servers = cx
        .snap
        .snapshot
        .get("mcpServers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let editing_open = cx.snap.modal_fields.contains_key("mcp.editing");
    let editing = modal_str(cx, "mcp.editing");
    let expanded = modal_str(cx, "mcp.expanded");
    let call_server = {
        let value = modal_str(cx, "mcp.callServer");
        if value.is_empty() {
            modal_str(cx, "mcp.name")
        } else {
            value
        }
    };
    let tool = modal_str(cx, "mcp.tool");
    let args = modal_str(cx, "mcp.args");
    let mut col = div().flex().flex_col().gap(px(6.));
    col = col.child(
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(label("MCP 服务器", 11., p.ink_soft))
            .child(label(
                format!(
                    "{} 个已保存 · {} 个已连接",
                    servers.len(),
                    cx.snap.mcp_catalog.len()
                ),
                9.5,
                p.ink_faint,
            ))
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(button(cx, "proto-mcp-new", "新增服务器", || {
                        Intent::SetModalField("mcp.editing".into(), "".into())
                    }))
                    .child(button(cx, "proto-mcp-refresh", "刷新事件", || {
                        Intent::RefreshProtocols
                    })),
            ),
    );
    if editing_open {
        let form_name = modal_str(cx, "mcp.name");
        let form_transport = {
            let value = modal_str(cx, "mcp.transport");
            if value.is_empty() {
                "stdio".to_string()
            } else {
                value
            }
        };
        let form_command = modal_str(cx, "mcp.command");
        let form_args_raw = modal_str(cx, "mcp.argsText");
        let form_env = modal_str(cx, "mcp.envText");
        let form_url = modal_str(cx, "mcp.url");
        let form_headers = modal_str(cx, "mcp.headersText");
        let save_payload = json!({
            "op": "mcp-save", "editing": editing,
            "name": form_name, "transport": form_transport,
            "command": form_command, "args": form_args_raw,
            "env": form_env, "url": form_url, "headers": form_headers,
        });
        let connect_payload = json!({
            "op": "mcp-connect", "save": true,
            "name": form_name, "transport": form_transport,
            "command": form_command, "args": form_args_raw,
            "env": form_env, "url": form_url, "headers": form_headers,
        });
        col = col.child(
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(label(
                    if editing.is_empty() {
                        "新增 MCP 服务器"
                    } else {
                        "编辑 MCP 服务器"
                    },
                    10.,
                    p.ink_soft,
                ))
                .child(mcp_form_fields(cx))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(primary_button(
                            cx,
                            "proto-mcp-save",
                            "保存配置",
                            move || Intent::ProtocolOp(save_payload.clone()),
                        ))
                        .child(button(
                            cx,
                            "proto-mcp-form-connect",
                            "保存并连接",
                            move || Intent::ProtocolOp(connect_payload.clone()),
                        ))
                        .child(button(cx, "proto-mcp-cancel-form", "取消", || {
                            Intent::ProtocolOp(json!({ "op": "mcp-form-cancel" }))
                        })),
                ),
        );
    }
    if servers.is_empty() {
        col = col.child(empty_state_hint(
            "暂无 MCP 服务器",
            "新增 stdio 或 HTTP 服务器并保存配置，再连接浏览工具/资源/Prompt",
            cx.mode,
        ));
    }
    for server in &servers {
        let name = server
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let transport = server
            .get("transport")
            .and_then(Value::as_str)
            .unwrap_or("stdio")
            .to_string();
        let summary = mcp_server_summary(server);
        let connected = cx.snap.mcp_catalog.contains_key(&name);
        let name_connect = name.clone();
        let name_disconnect = name.clone();
        let name_delete = name.clone();
        let toggle_name = if expanded == name {
            String::new()
        } else {
            name.clone()
        };
        let edit_name = name.clone();
        let edit_server = server.clone();
        col = col.child(div().flex().items_center().gap(px(6.)).flex_wrap()
            .px(px(7.)).py(px(5.)).rounded(px(6.)).bg(p.surface_muted)
            .child(raw_label(name.clone(), 10.5, p.ink))
            .child(raw_pill(transport.to_uppercase(), p.brand[6], p.brand[0]))
            .when(connected, |row| row.child(pill("已连接", p.ok, p.ok_soft)))
            .child(raw_mono(summary.chars().take(60).collect::<String>(), 9., p.ink_faint))
            .child(div().ml_auto().flex().items_center().gap(px(4.))
                .child(if connected {
                    button(cx, format!("proto-mcp-disconnect-{name}"), "断开", move || {
                        Intent::ProtocolOp(json!({ "op": "mcp-disconnect", "name": name_disconnect.clone() }))
                    })
                } else {
                    button(cx, format!("proto-mcp-connect-{name}"), "连接", move || {
                        Intent::ProtocolOp(json!({ "op": "mcp-connect", "name": name_connect.clone() }))
                    })
                })
                .when(connected, |row| row.child(button(cx, "proto-mcp-browse", "浏览", move || {
                    Intent::SetModalField("mcp.expanded".into(), toggle_name.clone())
                })))
                .child(clickable_many(cx,
                    div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface_muted)
                        .child(label("编辑", 10., p.ink_soft)),
                    move || {
                        let args_text = format_lines(edit_server.get("args").unwrap_or(&Value::Null));
                        let env_text = format_kv_object(edit_server.get("env").unwrap_or(&Value::Null));
                        let headers_text = format_kv_object(edit_server.get("headers").unwrap_or(&Value::Null));
                        let transport = edit_server.get("transport").and_then(Value::as_str).unwrap_or("stdio").to_string();
                        let command = edit_server.get("command").and_then(Value::as_str).unwrap_or_default().to_string();
                        let url = edit_server.get("url").and_then(Value::as_str).unwrap_or_default().to_string();
                        vec![
                            Intent::SetModalField("mcp.editing".into(), edit_name.clone()),
                            Intent::SetModalField("mcp.name".into(), edit_name.clone()),
                            Intent::SetModalField("mcp.transport".into(), transport),
                            Intent::SetModalField("mcp.command".into(), command),
                            Intent::SetModalField("mcp.argsText".into(), args_text),
                            Intent::SetModalField("mcp.envText".into(), env_text),
                            Intent::SetModalField("mcp.url".into(), url),
                            Intent::SetModalField("mcp.headersText".into(), headers_text),
                        ]
                    }))
                .child(danger_button(cx, "proto-mcp-delete", "删除", move || {
                    Intent::ProtocolOp(json!({ "op": "mcp-delete", "name": name_delete.clone() }))
                }))));
        if connected && (expanded == name || expanded.is_empty()) {
            let catalog = cx
                .snap
                .mcp_catalog
                .get(&name)
                .cloned()
                .unwrap_or(Value::Null);
            let server_info = catalog
                .get("serverInfo")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_string();
            let tools = catalog
                .get("tools")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let resources = catalog
                .get("resources")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let prompts = catalog
                .get("prompts")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut block = div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .p(px(7.))
                .rounded(px(6.))
                .bg(p.code_bg)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(raw_pill(
                            format!("serverInfo: {server_info}"),
                            p.ink_soft,
                            p.surface_muted,
                        ))
                        .child(label(
                            format!(
                                "工具 {} · 资源 {} · Prompt {}",
                                tools.len(),
                                resources.len(),
                                prompts.len()
                            ),
                            9.5,
                            p.ink_faint,
                        ))
                        .child(div().ml_auto().child(label(
                            "点击工具名可填入下方调用参数",
                            9.,
                            p.ink_faint,
                        ))),
                );
            if tools.is_empty() && resources.is_empty() && prompts.is_empty() {
                block = block.child(label("该服务器未声明工具、资源或 Prompt", 9.5, p.ink_faint));
            }
            for tool_item in &tools {
                let tool_name = tool_item
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let desc = tool_item
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let schema_text =
                    serde_json::to_string(tool_item.get("inputSchema").unwrap_or(&Value::Null))
                        .unwrap_or_default();
                let pick_server = name.clone();
                let pick_tool = tool_name.clone();
                block = block.child(clickable_many(
                    cx,
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .px(px(5.))
                        .py(px(2.))
                        .rounded(px(4.))
                        .bg(p.surface)
                        .child(pill("工具", p.brand[6], p.brand[0]))
                        .child(raw_mono(tool_name, 9.5, p.code_ink))
                        .when(!desc.is_empty(), |row| {
                            row.child(raw_label(
                                desc.chars().take(60).collect::<String>(),
                                9.,
                                p.ink_faint,
                            ))
                        })
                        .child(raw_mono(
                            schema_text.chars().take(140).collect::<String>(),
                            8.5,
                            p.ink_faint,
                        )),
                    move || {
                        vec![
                            Intent::SetModalField("mcp.callServer".into(), pick_server.clone()),
                            Intent::SetModalField("mcp.tool".into(), pick_tool.clone()),
                            Intent::SetModalField("mcp.args".into(), "{}".into()),
                        ]
                    },
                ));
            }
            for resource in &resources {
                let uri = resource
                    .get("uri")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let res_name = resource
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let mime = resource
                    .get("mimeType")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let desc = resource
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                block = block.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .px(px(5.))
                        .py(px(2.))
                        .rounded(px(4.))
                        .bg(p.surface)
                        .child(pill("资源", p.ok, p.ok_soft))
                        .child(raw_mono(uri.to_string(), 9.5, p.code_ink))
                        .child(raw_label(res_name.to_string(), 9., p.ink_soft))
                        .when(!mime.is_empty(), |row| {
                            row.child(raw_label(mime.to_string(), 8.5, p.ink_faint))
                        })
                        .when(!desc.is_empty(), |row| {
                            row.child(raw_label(
                                desc.chars().take(60).collect::<String>(),
                                9.,
                                p.ink_faint,
                            ))
                        }),
                );
            }
            for prompt in &prompts {
                let prompt_name = prompt
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let desc = prompt
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let arguments = prompt
                    .get("arguments")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|arg| {
                                let name = arg.get("name").and_then(Value::as_str)?;
                                let required = arg
                                    .get("required")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false);
                                Some(if required {
                                    format!("{name}*")
                                } else {
                                    name.to_string()
                                })
                            })
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default();
                block = block.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .px(px(5.))
                        .py(px(2.))
                        .rounded(px(4.))
                        .bg(p.surface)
                        .child(pill("Prompt", p.warn, p.warn_soft))
                        .child(raw_mono(prompt_name.to_string(), 9.5, p.code_ink))
                        .when(!arguments.is_empty(), |row| {
                            row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(3.))
                                    .child(label("参数:", 9., p.ink_soft))
                                    .child(raw_label(arguments, 9., p.ink_soft)),
                            )
                        })
                        .when(!desc.is_empty(), |row| {
                            row.child(raw_label(
                                desc.chars().take(60).collect::<String>(),
                                9.,
                                p.ink_faint,
                            ))
                        }),
                );
            }
            col = col.child(block);
        }
    }
    col = col.child(
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .flex_wrap()
            .child(label("调用工具", 10.5, p.ink_soft))
            .child(
                div()
                    .w(px(110.))
                    .child(field(cx, "modal:mcp.callServer", "服务器")),
            )
            .child(
                div()
                    .w(px(150.))
                    .child(field(cx, "modal:mcp.tool", "工具名")),
            )
            .child(div().ml_auto().child(primary_button(
                cx,
                "proto-mcp-call",
                "调用工具",
                move || {
                    Intent::ProtocolOp(json!({
                        "op": "mcp-call", "name": call_server.clone(), "tool": tool.clone(),
                        "argumentsText": args.clone(),
                    }))
                },
            ))),
    );
    col = col
        .child(label("工具参数 JSON（对象）", 9.5, p.ink_soft))
        .child(area_box(cx, "modal:mcp.args", 60.))
        .child(label(
            "stdio 命令白名单与参数校验在边界执行；私密值不进入日志与导出。",
            9.,
            p.ink_faint,
        ));
    col
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_dump_formats_sixteen_bytes_per_row() {
        assert_eq!(hex_dump("48656c6c6f"), "48 65 6c 6c 6f");
        let hex: String = (0u8..17).map(|byte| format!("{byte:02x}")).collect();
        let dump = hex_dump(&hex);
        assert_eq!(dump.lines().count(), 2);
        assert_eq!(dump.lines().next().unwrap().split(' ').count(), 16);
        assert_eq!(dump.lines().nth(1).unwrap(), "10");
        assert_eq!(hex_dump(""), "");
        assert_eq!(hex_dump("zz"), "");
    }

    #[test]
    fn grpc_flow_labels_cover_all_modes() {
        assert_eq!(grpc_flow_label(false, false), "一元");
        assert_eq!(grpc_flow_label(false, true), "服务端流");
        assert_eq!(grpc_flow_label(true, false), "客户端流");
        assert_eq!(grpc_flow_label(true, true), "双向流");
        let schema = json!({"services":[{"name":"p.S","methods":[
            {"name":"Unary","clientStreaming":false,"serverStreaming":false},
            {"name":"Bi","clientStreaming":true,"serverStreaming":true}
        ]}]});
        assert_eq!(
            grpc_method_selected(Some(&schema), "p.S", "Bi").unwrap()["serverStreaming"],
            json!(true)
        );
        assert!(grpc_method_selected(Some(&schema), "p.S", "Missing").is_none());
        assert!(grpc_method_selected(None, "p.S", "Bi").is_none());
    }

    #[test]
    fn kv_helpers_roundtrip_metadata_and_env() {
        let object = kv_object("Authorization: Bearer abc\nX-Test = 1\nbroken\n: empty\n");
        assert_eq!(object["Authorization"], json!("Bearer abc"));
        assert_eq!(object["X-Test"], json!("1"));
        assert_eq!(object.as_object().unwrap().len(), 2);
        let text = format_kv_object(&json!({"b":"2","a":"1"}));
        assert_eq!(text, "a=1\nb=2");
        assert_eq!(format_lines(&json!(["a", "b"])), "a\nb");
        assert!(format_bytes(10) == "10 B");
        assert!(format_bytes(2048) == "2.0 KB");
    }
}
