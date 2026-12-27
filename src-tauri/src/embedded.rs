//! Headless bridges for the GPUI desktop shell.
//!
//! The Tauri commands deliver WebSocket / MQTT frames through
//! `tauri::ipc::Channel` handles bound to a WebView. The native GPUI shell has
//! no WebView, so this module owns the same `reqora-lib` protocol services and
//! creates in-process channels that append every frame to a bounded event
//! buffer. The UI drains that buffer through the workspace queue.

use crate::service::{mqtt, ws};
use reqora_core::config::Config;
use reqora_core::error::AppError;
use reqora_core::models::RequestSpec;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tauri::ipc::{Channel, InvokeResponseBody};

/// Upper bound for buffered protocol frames per bridge. Old frames are
/// dropped first so a chatty topic cannot grow the desktop memory without
/// bound while the view is not polling.
const MAX_EVENTS: usize = 400;

fn push_event(events: &Arc<Mutex<Vec<Value>>>, value: Value) {
    if let Ok(mut guard) = events.lock() {
        if guard.len() >= MAX_EVENTS {
            let drop_count = guard.len() + 1 - MAX_EVENTS;
            guard.drain(..drop_count);
        }
        guard.push(value);
    }
}

pub struct WsBridge {
    sessions: ws::WsSessions,
    events: Arc<Mutex<Vec<Value>>>,
}

impl Default for WsBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl WsBridge {
    pub fn new() -> Self {
        Self {
            sessions: Arc::new(tokio::sync::Mutex::new(std::collections::HashMap::new())),
            events: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub async fn connect(
        &self,
        session_id: String,
        spec: RequestSpec,
        config: &Config,
    ) -> Result<(), AppError> {
        let channel: Channel<ws::WsClientMessage> = Channel::new({
            let events = self.events.clone();
            move |body: InvokeResponseBody| {
                let text = match body {
                    InvokeResponseBody::Json(text) => text,
                    InvokeResponseBody::Raw(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                };
                if let Ok(value) = serde_json::from_str::<Value>(&text) {
                    push_event(&events, value);
                }
                Ok(())
            }
        });
        ws::connect(&self.sessions, spec, session_id, channel, config).await
    }

    pub async fn send_text(&self, session_id: &str, message: String) -> Result<u64, AppError> {
        ws::send_text(&self.sessions, session_id, message).await
    }

    pub async fn close(&self, session_id: &str) -> Result<(), AppError> {
        ws::close(&self.sessions, session_id).await
    }

    pub fn drain(&self) -> Vec<Value> {
        self.events
            .lock()
            .map(|mut guard| guard.drain(..).collect())
            .unwrap_or_default()
    }
}

pub struct MqttBridge {
    sessions: mqtt::MqttSessions,
    events: Arc<Mutex<Vec<Value>>>,
}

impl Default for MqttBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl MqttBridge {
    pub fn new() -> Self {
        Self {
            sessions: mqtt::new_sessions(),
            events: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub async fn connect(
        &self,
        session_id: String,
        spec: mqtt::MqttConnectSpec,
    ) -> Result<(), AppError> {
        let channel: Channel<mqtt::MqttClientMessage> = Channel::new({
            let events = self.events.clone();
            move |body: InvokeResponseBody| {
                let text = match body {
                    InvokeResponseBody::Json(text) => text,
                    InvokeResponseBody::Raw(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                };
                if let Ok(value) = serde_json::from_str::<Value>(&text) {
                    push_event(&events, value);
                }
                Ok(())
            }
        });
        mqtt::connect(&self.sessions, spec, session_id, channel).await
    }

    pub async fn subscribe(
        &self,
        session_id: &str,
        topics: Vec<mqtt::MqttSubscription>,
    ) -> Result<(), AppError> {
        mqtt::subscribe(&self.sessions, session_id, topics).await
    }

    pub async fn unsubscribe(&self, session_id: &str, topics: Vec<String>) -> Result<(), AppError> {
        mqtt::unsubscribe(&self.sessions, session_id, topics).await
    }

    pub async fn publish(
        &self,
        session_id: &str,
        topic: String,
        payload: String,
        qos: u8,
        retain: bool,
    ) -> Result<(), AppError> {
        mqtt::publish(&self.sessions, session_id, topic, payload, qos, retain).await
    }

    pub async fn disconnect(&self, session_id: &str) -> Result<(), AppError> {
        mqtt::disconnect(&self.sessions, session_id).await
    }

    pub fn drain(&self) -> Vec<Value> {
        self.events
            .lock()
            .map(|mut guard| guard.drain(..).collect())
            .unwrap_or_default()
    }
}

/// Parse a WebSocket debug payload from the shared protocol panel.
pub fn ws_spec_from_payload(payload: &Value) -> RequestSpec {
    let url = payload
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let headers = payload
        .get("headers")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|row| {
                    let key = row.get("key").and_then(Value::as_str)?.trim();
                    if key.is_empty() {
                        return None;
                    }
                    Some(reqora_core::models::KeyValue {
                        id: row.get("id").and_then(Value::as_str).unwrap_or_default().into(),
                        key: key.into(),
                        value: row
                            .get("value")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .into(),
                        enabled: row.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    RequestSpec {
        id: payload
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("ws-gpui")
            .to_string(),
        name: payload
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("WebSocket")
            .to_string(),
        method: "GET".into(),
        url,
        headers,
        query: Vec::new(),
        body: reqora_core::models::BodySpec::None,
        auth: reqora_core::models::AuthSpec::None,
        variables: Default::default(),
        timeout_secs: payload.get("timeoutSecs").and_then(Value::as_u64).or(Some(30)),
        follow_redirects: None,
        verify_tls: payload.get("verifyTls").and_then(Value::as_bool),
        proxy_url: None,
        use_cookies: Some(false),
        http_version: None,
    }
}

pub fn mqtt_spec_from_payload(payload: &Value) -> Result<mqtt::MqttConnectSpec, String> {
    serde_json::from_value(payload.clone()).map_err(|error| format!("MQTT 参数无效: {error}"))
}

/// Normalize an outbound protocol payload for the UI log line (never includes
/// credentials; only the endpoint shape and a byte count).
pub fn protocol_summary(kind: &str, payload: &Value) -> Value {
    json!({
        "kind": kind,
        "at": crate::logging::now_millis(),
        "target": payload.get("host").and_then(Value::as_str)
            .or_else(|| payload.get("url").and_then(Value::as_str))
            .map(crate::logging::safe_target),
    })
}
