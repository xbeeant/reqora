//! GraphQL Subscription end-to-end support (WS `graphql-transport-ws` and SSE).
//!
//! Pure state machine + payload builders are deterministic and unit-tested;
//! `run_ws_subscription` and `run_sse_subscription` drive live streams on the
//! desktop tokio runtime and report progress via a callback.

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub const WS_SUBPROTOCOL: &str = "graphql-transport-ws";
pub const MAX_TIMELINE_ITEMS: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Ws,
    Sse,
}

impl Transport {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ws => "ws",
            Self::Sse => "sse",
        }
    }
}

/// Strip `#` line comments and leading whitespace to check for a `subscription` operation.
pub fn is_subscription_operation(query: &str) -> bool {
    let mut stripped = String::new();
    for line in query.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') {
            continue;
        }
        stripped.push_str(line);
        stripped.push('\n');
    }
    let s = stripped.trim_start();
    let Some(rest) = s.strip_prefix("subscription") else { return false };
    rest.starts_with(|c: char| !c.is_ascii_alphanumeric() && c != '_')
}

pub fn http_to_ws_url(url: &str) -> String {
    let trimmed = url.trim();
    if let Some(rest) = trimmed.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        trimmed.to_string()
    }
}

pub fn ws_to_http_url(url: &str) -> String {
    let trimmed = url.trim();
    if let Some(rest) = trimmed.strip_prefix("wss://") {
        format!("https://{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("ws://") {
        format!("http://{rest}")
    } else {
        trimmed.to_string()
    }
}

pub fn ws_init_message() -> String {
    json!({ "type": "connection_init", "payload": {} }).to_string()
}

pub fn ws_subscribe_message(id: &str, query: &str, variables_json: &str) -> Result<String, String> {
    let variables: Value = if variables_json.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(variables_json.trim()).map_err(|_| "GraphQL variables 不是合法 JSON".to_string())?
    };
    if !variables.is_object() {
        return Err("GraphQL variables 必须是 JSON 对象".into());
    }
    Ok(json!({
        "id": id,
        "type": "subscribe",
        "payload": { "query": query, "variables": variables },
    }).to_string())
}

pub fn ws_stop_message(id: &str) -> String {
    json!({ "id": id, "type": "complete" }).to_string()
}

pub fn sse_body(query: &str, variables_json: &str) -> Result<String, String> {
    ws_subscribe_message("sse", query, variables_json)
        .map(|s| {
            let v: Value = serde_json::from_str(&s).unwrap_or_default();
            v.get("payload").cloned().unwrap_or_default().to_string()
        })
}

/// Recursively merge GraphQL subscription `data` payloads: later fields override
/// earlier ones while unrelated sibling keys are preserved.
pub fn deep_merge(target: &mut Value, patch: &Value) {
    match (target, patch) {
        (Value::Object(dst), Value::Object(src)) => {
            for (k, v) in src {
                match dst.get_mut(k) {
                    Some(existing) => deep_merge(existing, v),
                    None => {
                        dst.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (dst, src) => *dst = src.clone(),
    }
}

#[derive(Default)]
pub struct SubscriptionReducer {
    pub transport: String,
    pub status: String,
    pub message_count: u64,
    pub started_ms: u64,
    pub merged: Value,
    pub timeline: Vec<Value>,
    pub error: Option<String>,
    pub subscribed: bool,
}

impl SubscriptionReducer {
    pub fn new(transport: Transport, now_ms: u64) -> Self {
        Self {
            transport: transport.as_str().to_string(),
            status: "connecting".into(),
            message_count: 0,
            started_ms: now_ms,
            merged: Value::Null,
            timeline: Vec::new(),
            error: None,
            subscribed: false,
        }
    }

    pub fn push_timeline(&mut self, at_ms: u64, kind: &str, data: Option<Value>, summary: String) {
        self.timeline.push(json!({
            "seq": self.timeline.len() + 1,
            "atMs": at_ms.saturating_sub(self.started_ms),
            "kind": kind,
            "summary": summary,
            "data": data.unwrap_or(Value::Null),
        }));
        if self.timeline.len() > MAX_TIMELINE_ITEMS {
            let drop = self.timeline.len() - MAX_TIMELINE_ITEMS;
            self.timeline.drain(..drop);
        }
    }

    /// Returns outbound WS frame to send in response (ack -> subscribe, ping -> pong).
    pub fn handle_ws_frame(&mut self, raw: &str, now_ms: u64, sub_id: &str, subscribe_msg: &str) -> Option<String> {
        let _ = sub_id;
        let trimmed = raw.trim();
        if trimmed.starts_with("base64:") {
            self.push_timeline(now_ms, "binary", None, "收到二进制 WS 帧".into());
            return None;
        }
        let Ok(frame) = serde_json::from_str::<Value>(trimmed) else {
            self.push_timeline(now_ms, "text", Some(Value::String(raw.to_string())), raw.chars().take(300).collect());
            return None;
        };
        let frame_type = frame.get("type").and_then(Value::as_str).unwrap_or("").to_string();
        match frame_type.as_str() {
            "connection_ack" => {
                self.subscribed = true;
                self.status = "subscribed".into();
                self.push_timeline(now_ms, "ack", None, "连接已确认，发送 subscribe".into());
                return Some(subscribe_msg.to_string());
            }
            "next" | "data" => {
                let payload = frame.get("payload").cloned().unwrap_or(Value::Null);
                if let Some(errors) = payload.get("errors").and_then(Value::as_array)
                    && !errors.is_empty()
                {
                    let msg = errors[0].get("message").and_then(Value::as_str).unwrap_or("GraphQL error").to_string();
                    self.push_timeline(now_ms, "graphql-error", Some(payload), msg);
                    return None;
                }
                if let Some(data) = payload.get("data") {
                    if self.merged.is_null() { self.merged = json!({}); }
                    deep_merge(&mut self.merged, data);
                    self.message_count += 1;
                    self.status = "subscribed".into();
                    self.push_timeline(now_ms, "next", Some(data.clone()), format!("第 {} 条订阅数据", self.message_count));
                } else {
                    self.push_timeline(now_ms, "next", Some(payload), "收到订阅帧".into());
                }
            }
            "error" => {
                let payload = frame.get("payload").cloned().unwrap_or(Value::Null);
                let msg = payload.to_string();
                self.error = Some(format!("GraphQL 订阅错误：{msg}"));
                self.push_timeline(now_ms, "error", Some(payload), "GraphQL 错误帧".into());
            }
            "complete" => {
                self.status = "stopped".into();
                self.push_timeline(now_ms, "complete", None, format!("服务端结束订阅（共 {} 条数据）", self.message_count));
            }
            "ping" => {
                self.push_timeline(now_ms, "ping", None, "心跳 ping".into());
                return Some(json!({ "type": "pong" }).to_string());
            }
            "pong" => {
                self.push_timeline(now_ms, "pong", None, "心跳 pong".into());
            }
            _ => {
                self.push_timeline(now_ms, "frame", Some(frame), format!("协议帧 {frame_type}"));
            }
        }
        None
    }

    pub fn handle_sse_data(&mut self, data: &str, now_ms: u64) {
        let Ok(frame) = serde_json::from_str::<Value>(data.trim()) else {
            self.push_timeline(now_ms, "text", Some(Value::String(data.to_string())), data.chars().take(300).collect());
            return;
        };
        if let Some(payload) = frame.get("payload") {
            self.handle_ws_frame(&json!({"type":"next","payload":payload}).to_string(), now_ms, "sse", "");
            return;
        }
        if let Some(errors) = frame.get("errors").and_then(Value::as_array) && !errors.is_empty() {
            let msg = errors[0].get("message").and_then(Value::as_str).unwrap_or("GraphQL error").to_string();
            self.push_timeline(now_ms, "graphql-error", Some(frame), msg);
            return;
        }
        if let Some(data_obj) = frame.get("data") {
            if self.merged.is_null() { self.merged = json!({}); }
            deep_merge(&mut self.merged, data_obj);
            self.message_count += 1;
            self.status = "subscribed".into();
            self.push_timeline(now_ms, "next", Some(data_obj.clone()), format!("第 {} 条 SSE 订阅数据", self.message_count));
        } else {
            self.push_timeline(now_ms, "sse", Some(frame), "SSE 消息".into());
        }
    }

    pub fn stop(&mut self, now_ms: u64, reason: &str) {
        if self.status != "error" {
            self.status = "stopped".into();
        }
        self.push_timeline(now_ms, "stopped", None, reason.to_string());
    }

    pub fn snapshot_json(&self) -> Value {
        json!({
            "transport": self.transport,
            "status": self.status,
            "messageCount": self.message_count,
            "merged": self.merged,
            "timeline": self.timeline.iter().rev().take(50).cloned().collect::<Vec<_>>(),
            "error": self.error,
        })
    }
}


#[derive(Debug, Clone, PartialEq)]
pub struct SubscriptionViewModel {
    pub visible: bool,
    pub transport: String,
    pub status: String,
    pub status_label: String,
    pub message_count: u64,
    pub merged_pretty: String,
    pub error: String,
    pub timeline: Vec<(String, String, String)>,
}

pub fn subscription_view_model(raw: Option<&str>) -> SubscriptionViewModel {
    let Some(text) = raw else {
        return SubscriptionViewModel {
            visible: false, transport: String::new(), status: String::new(),
            status_label: String::new(), message_count: 0, merged_pretty: String::new(),
            error: String::new(), timeline: Vec::new(),
        };
    };
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        return SubscriptionViewModel {
            visible: false, transport: String::new(), status: String::new(),
            status_label: String::new(), message_count: 0, merged_pretty: String::new(),
            error: String::new(), timeline: Vec::new(),
        };
    };
    let status = v.get("status").and_then(Value::as_str).unwrap_or("connecting").to_string();
    let status_label = match status.as_str() {
        "connecting" | "initializing" => "连接中",
        "subscribed" => "订阅中",
        "stopped" => "已停止",
        "error" => "错误",
        other => other,
    }.to_string();
    let merged = v.get("merged").cloned().unwrap_or(Value::Null);
    let merged_pretty = if merged.is_null() { String::new() } else { serde_json::to_string_pretty(&merged).unwrap_or_else(|_| merged.to_string()) };
    let mut timeline = Vec::new();
    if let Some(items) = v.get("timeline").and_then(Value::as_array) {
        for item in items.iter().take(12) {
            let at = item.get("atMs").and_then(Value::as_u64).unwrap_or(0);
            let kind = item.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
            let summary = item.get("summary").and_then(Value::as_str).unwrap_or("").to_string();
            timeline.push((format!("+{at}ms"), kind, summary));
        }
    }
    SubscriptionViewModel {
        visible: true,
        transport: v.get("transport").and_then(Value::as_str).unwrap_or("ws").to_string(),
        status,
        status_label,
        message_count: v.get("messageCount").and_then(Value::as_u64).unwrap_or(0),
        merged_pretty,
        error: v.get("error").and_then(Value::as_str).unwrap_or("").to_string(),
        timeline,
    }
}

pub fn headers_array_to_pairs(rows: &Value) -> Vec<(String, String)> {
    rows.as_array().into_iter().flatten().filter_map(|row| {
        if row.get("enabled").and_then(Value::as_bool) == Some(false) { return None; }
        let key = row.get("key").and_then(Value::as_str)?.trim();
        if key.is_empty() { return None; }
        let value = row.get("value").and_then(Value::as_str).unwrap_or("").to_string();
        Some((key.to_string(), value))
    }).collect()
}

pub fn subscription_inputs(draft: &Value, vars: &BTreeMap<String, String>) -> Result<(String, String, String), String> {
    let body = draft.get("body").cloned().unwrap_or(Value::Null);
    let query = body.get("query").and_then(Value::as_str).unwrap_or("").to_string();
    if query.trim().is_empty() {
        return Err("GraphQL query 为空，无法订阅".into());
    }
    if !is_subscription_operation(&query) {
        return Err("当前 GraphQL 文档不是 subscription 操作（请以 subscription { ... } 开头）".into());
    }
    let variables = body.get("variables").and_then(Value::as_str).unwrap_or("{}").to_string();
    let mut url = draft.get("url").and_then(Value::as_str).unwrap_or("").trim().to_string();
    for (k, v) in vars {
        url = url.replace(&format!("{{{{{k}}}}}"), v);
    }
    if url.is_empty() {
        return Err("GraphQL 订阅 URL 为空".into());
    }
    Ok((url, query, variables))
}

pub type ProgressFn = dyn Fn(Value) + Send + Sync;

pub async fn run_ws_subscription(
    ws_url: String,
    headers: Vec<(String, String)>,
    query: String,
    variables: String,
    cancel: Arc<AtomicBool>,
    on_progress: Arc<ProgressFn>,
) -> Result<(), String> {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::tungstenite::http::HeaderValue;
    use tokio_tungstenite::tungstenite::Message;

    let sub_id = "gql-sub-1";
    let subscribe_msg = ws_subscribe_message(sub_id, &query, &variables)?;
    let now = reqora_core::time::now_millis;
    let mut reducer = SubscriptionReducer::new(Transport::Ws, now());

    let connect_fut = async {
        let mut req = ws_url.as_str().into_client_request().map_err(|e| format!("WS 地址不合法：{e}"))?;
        {
            let h = req.headers_mut();
            h.insert("Sec-WebSocket-Protocol", HeaderValue::from_static(WS_SUBPROTOCOL));
            for (k, v) in &headers {
                if k.eq_ignore_ascii_case("Sec-WebSocket-Protocol") || k.eq_ignore_ascii_case("Sec-WebSocket-Key")
                    || k.eq_ignore_ascii_case("Sec-WebSocket-Version") || k.eq_ignore_ascii_case("Connection") || k.eq_ignore_ascii_case("Upgrade")
                { continue; }
                if let (Ok(name), Ok(val)) = (
                    tokio_tungstenite::tungstenite::http::header::HeaderName::from_bytes(k.as_bytes()),
                    HeaderValue::from_str(v),
                ) {
                    h.insert(name, val);
                }
            }
        }
        tokio_tungstenite::connect_async(req).await.map_err(|e| format!("GraphQL WebSocket 握手失败：{e}"))
    };
    let (ws_stream, _) = tokio::time::timeout(std::time::Duration::from_secs(15), connect_fut)
        .await.map_err(|_| "GraphQL WebSocket 连接超时".to_string())??;
    let (mut sink, mut stream) = ws_stream.split();
    sink.send(Message::Text(ws_init_message())).await.map_err(|e| format!("发送 connection_init 失败：{e}"))?;
    reducer.status = "initializing".into();
    on_progress(reducer.snapshot_json());

    let mut tick = tokio::time::interval(std::time::Duration::from_millis(200));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = tick.tick() => {
                if cancel.load(Ordering::SeqCst) {
                    let _ = sink.send(Message::Text(ws_stop_message(sub_id))).await;
                    let _ = sink.send(Message::Close(None)).await;
                    reducer.stop(now(), "用户停止订阅");
                    on_progress(reducer.snapshot_json());
                    return Ok(());
                }
            }
            frame = stream.next() => {
                match frame {
                    Some(Ok(Message::Text(text))) => {
                        if let Some(reply) = reducer.handle_ws_frame(&text, now(), sub_id, &subscribe_msg) {
                            let _ = sink.send(Message::Text(reply)).await;
                        }
                        let done = matches!(serde_json::from_str::<Value>(text.trim()).ok().and_then(|v| v.get("type").and_then(Value::as_str).map(String::from)).as_deref(), Some("complete" | "error")) || reducer.status == "stopped";
                        on_progress(reducer.snapshot_json());
                        if done { break; }
                    }
                    Some(Ok(Message::Ping(data))) => {
                        let _ = sink.send(Message::Pong(data)).await;
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        reducer.stop(now(), "WebSocket 连接已关闭");
                        on_progress(reducer.snapshot_json());
                        break;
                    }
                    Some(Err(e)) => {
                        reducer.status = "error".into();
                        reducer.error = Some(format!("WebSocket 读取错误：{e}"));
                        on_progress(reducer.snapshot_json());
                        return Err(reducer.error.clone().unwrap_or_default());
                    }
                    _ => {}
                }
            }
        }
    }
    let _ = sink.close().await;
    Ok(())
}

pub async fn run_sse_subscription(
    http_url: String,
    query: String,
    variables: String,
    verify_tls: bool,
    cancel: Arc<AtomicBool>,
    on_progress: Arc<ProgressFn>,
) -> Result<(), String> {
    use reqora_core::service::sse::SseParser;
    let body = sse_body(&query, &variables)?;
    let now = reqora_core::time::now_millis;
    let mut reducer = SubscriptionReducer::new(Transport::Sse, now());
    let client = reqwest::Client::builder()
        .danger_accept_invalid_certs(!verify_tls)
        .build()
        .map_err(|e| format!("SSE 客户端创建失败：{e}"))?;
    let resp = client.post(&http_url)
        .header("Content-Type", "application/json")
        .header("Accept", "text/event-stream")
        .body(body)
        .send().await.map_err(|e| format!("GraphQL SSE 订阅请求失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("GraphQL SSE 订阅返回 HTTP {}", resp.status().as_u16()));
    }
    reducer.status = "subscribed".into();
    reducer.subscribed = true;
    on_progress(reducer.snapshot_json());
    let mut parser = SseParser::new();
    let start = std::time::Instant::now();
    let mut response = resp;
    loop {
        if cancel.load(Ordering::SeqCst) {
            reducer.stop(now(), "用户停止 SSE 订阅");
            on_progress(reducer.snapshot_json());
            return Ok(());
        }
        let chunk = tokio::time::timeout(std::time::Duration::from_millis(250), response.chunk()).await;
        match chunk {
            Ok(Ok(Some(bytes))) => {
                for frame in parser.push(&bytes, start.elapsed().as_millis() as u64) {
                    if frame.event == "complete" {
                        reducer.stop(now(), "SSE complete 事件");
                        on_progress(reducer.snapshot_json());
                        return Ok(());
                    }
                    reducer.handle_sse_data(&frame.data, now());
                }
                on_progress(reducer.snapshot_json());
            }
            Ok(Ok(None)) => {
                reducer.stop(now(), "SSE 流已结束");
                on_progress(reducer.snapshot_json());
                return Ok(());
            }
            Ok(Err(e)) => {
                reducer.status = "error".into();
                reducer.error = Some(format!("SSE 读取失败：{e}"));
                on_progress(reducer.snapshot_json());
                return Err(e.to_string());
            }
            Err(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_subscription_and_converts_urls() {
        assert!(is_subscription_operation("subscription OnMsg { newMessage { id text } }"));
        assert!(is_subscription_operation("# comment\n\n  subscription($id: ID!) { ... }"));
        assert!(!is_subscription_operation("query { user { id } }"));
        assert!(!is_subscription_operation("subscriptions { id }"));
        assert_eq!(http_to_ws_url("https://api.test/graphql"), "wss://api.test/graphql");
        assert_eq!(http_to_ws_url("http://localhost:4000/gql"), "ws://localhost:4000/gql");
        assert_eq!(ws_to_http_url("wss://api.test/graphql"), "https://api.test/graphql");
    }

    #[test]
    fn reducer_merges_payloads_and_tracks_timeline_and_complete() {
        let mut r = SubscriptionReducer::new(Transport::Ws, 1000);
        let subscribe = ws_subscribe_message("gql-sub-1", "subscription { onTick { a b } }", "{}").unwrap();
        assert_eq!(r.status, "connecting");
        let reply = r.handle_ws_frame(r#"{"type":"connection_ack"}"#, 1010, "gql-sub-1", &subscribe);
        assert_eq!(reply.as_deref(), Some(subscribe.as_str()));
        assert_eq!(r.status, "subscribed");

        r.handle_ws_frame(r#"{"type":"next","payload":{"data":{"onTick":{"a":1}}}}"#, 1020, "gql-sub-1", &subscribe);
        r.handle_ws_frame(r#"{"type":"next","payload":{"data":{"onTick":{"b":"x"}}}}"#, 1030, "gql-sub-1", &subscribe);
        assert_eq!(r.merged, json!({ "onTick": { "a": 1, "b": "x" } }));
        assert_eq!(r.message_count, 2);
        assert_eq!(r.timeline.len(), 3);

        r.handle_ws_frame(r#"{"type":"ping"}"#, 1040, "gql-sub-1", &subscribe);
        r.handle_ws_frame(r#"{"type":"complete"}"#, 1050, "gql-sub-1", &subscribe);
        assert_eq!(r.status, "stopped");
    }

    #[test]
    fn sse_frames_merge_and_subscription_input_validates() {
        let mut r = SubscriptionReducer::new(Transport::Sse, 10);
        r.handle_sse_data(r#"{"data":{"counter":1}}"#, 20);
        r.handle_sse_data(r#"{"payload":{"data":{"label":"ok"}}}"#, 30);
        assert_eq!(r.merged, json!({ "counter": 1, "label": "ok" }));
        assert_eq!(r.message_count, 2);

        let bad = json!({ "body": { "type": "graphql", "query": "query { me }" }, "url": "http://x" });
        assert!(subscription_inputs(&bad, &BTreeMap::new()).is_err());
        let good = json!({ "body": { "type": "graphql", "query": "subscription { tick }", "variables": "{}" }, "url": "https://{{host}}/gql" });
        let (url, _, _) = subscription_inputs(&good, &BTreeMap::from([("host".to_string(), "api.test".to_string())])).unwrap();
        assert_eq!(url, "https://api.test/gql");
    }

    #[tokio::test]
    #[allow(clippy::result_large_err)]
    async fn ws_subscription_runs_end_to_end_against_local_graphql_ws_server() {
        use futures_util::{SinkExt, StreamExt};
        use tokio::net::TcpListener;
        use tokio_tungstenite::tungstenite::Message;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_hdr_async(stream, |req: &tokio_tungstenite::tungstenite::handshake::server::Request, mut resp: tokio_tungstenite::tungstenite::handshake::server::Response| {
                let proto = req.headers().get("Sec-WebSocket-Protocol").cloned();
                assert!(proto.is_some());
                resp.headers_mut().insert("Sec-WebSocket-Protocol", proto.unwrap());
                Ok(resp)
            }).await.unwrap();
            let init = ws.next().await.unwrap().unwrap();
            assert!(init.to_text().unwrap().contains("connection_init"));
            ws.send(Message::Text(r#"{"type":"connection_ack"}"#.into())).await.unwrap();
            let sub = ws.next().await.unwrap().unwrap();
            let sub_text = sub.to_text().unwrap();
            assert!(sub_text.contains(r#""type":"subscribe""#));
            assert!(sub_text.contains("subscription"));
            ws.send(Message::Text(r#"{"type":"next","payload":{"data":{"tick":{"count":1}}}}"#.into())).await.unwrap();
            ws.send(Message::Text(r#"{"type":"next","payload":{"data":{"tick":{"label":"hi"}}}}"#.into())).await.unwrap();
            ws.send(Message::Text(r#"{"type":"complete"}"#.into())).await.unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        });

        let snapshots: Arc<std::sync::Mutex<Vec<Value>>> = Arc::default();
        let snaps_clone = snapshots.clone();
        let cb: Arc<ProgressFn> = Arc::new(move |v| {
            snaps_clone.lock().unwrap().push(v);
        });
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            run_ws_subscription(
                format!("ws://{addr}/graphql"),
                vec![("Authorization".into(), "Bearer t".into())],
                "subscription { tick { count label } }".into(),
                "{}".into(),
                Arc::new(AtomicBool::new(false)),
                cb,
            ),
        ).await.expect("ws subscription timed out").expect("ws subscription failed");
        server.await.unwrap();

        let list = snapshots.lock().unwrap();
        let last = list.last().unwrap();
        assert_eq!(last["status"], "stopped");
        assert_eq!(last["messageCount"], 2);
        assert_eq!(last["merged"], json!({ "tick": { "count": 1, "label": "hi" } }));
        assert!(last["timeline"].as_array().unwrap().len() >= 4);
    }

    #[tokio::test]
    async fn sse_subscription_merges_frames_and_stops_on_cancel() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 2048];
            let mut read = 0;
            loop {
                let n = stream.read(&mut buf[read..]).await.unwrap();
                if n == 0 { break; }
                read += n;
                if buf[..read].windows(4).any(|w| w == b"\r\n\r\n") { break; }
            }
            assert!(String::from_utf8_lossy(&buf[..read]).contains("text/event-stream"));
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n").await.unwrap();
            stream.write_all(b"data: {\"data\":{\"counter\":1}}\n\n").await.unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(80)).await;
            stream.write_all(b"data: {\"data\":{\"label\":\"next\"}}\n\n").await.unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        });

        let snapshots: Arc<std::sync::Mutex<Vec<Value>>> = Arc::default();
        let snaps_clone = snapshots.clone();
        let cb: Arc<ProgressFn> = Arc::new(move |v| {
            snaps_clone.lock().unwrap().push(v);
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_clone = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            cancel_clone.store(true, Ordering::SeqCst);
        });
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            run_sse_subscription(
                format!("http://{addr}/graphql/sse"),
                "subscription { counter }".into(),
                "{}".into(),
                true,
                cancel,
                cb,
            ),
        ).await.expect("sse subscription timed out").expect("sse subscription failed");
        server.await.unwrap();

        let list = snapshots.lock().unwrap();
        let last = list.last().unwrap();
        assert_eq!(last["status"], "stopped");
        assert_eq!(last["messageCount"], 2);
        assert_eq!(last["merged"], json!({ "counter": 1, "label": "next" }));
    }
}
