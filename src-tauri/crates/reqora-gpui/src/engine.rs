//! Bridge to the authoritative desktop services and request engine.
//!
//! The UI talks only in `Intent`s; this module delegates to `reqora_lib`'s
//! storage/history/protocol services and to `reqora_core::HttpService`, which
//! is the single sending chain shared by desktop, CLI and MCP. No second HTTP
//! implementation exists here.

use reqora_core::config::Config;
use reqora_core::error::{AppError, ErrorPayload};
use reqora_core::models::RequestSpec;
use reqora_core::service::cookies::CookieStore;
use reqora_core::service::http::HttpService;
use reqora_lib::embedded::{MqttBridge, WsBridge};
use reqora_lib::paths::app_data_dir;
use reqora_lib::projects::ProjectRegistry;
use reqora_lib::service::history::{HistoryCursor, HistoryStore, ListQuery};
use reqora_lib::service::vault::Vault;
use reqora_lib::storage::WorkspaceStore;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use tokio::sync::Notify;

/// Lazy single instance of the desktop service stack. The store opens the
/// active local project's SQLite database on first use; vault encryption and
/// redaction rules are identical to the Tauri shell.
static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();

struct Runtime {
    http: HttpService,
    store: RwLock<WorkspaceStore>,
    config: Config,
    data_dir: std::path::PathBuf,
    registry: ProjectRegistry,
    history: HistoryStore,
    mcp: reqora_lib::service::mcp::McpManager,
    grpc: Arc<reqora_lib::service::grpc::GrpcManager>,
    mock: reqora_core::service::mock::MockHandle,
    ws: WsBridge,
    mqtt: MqttBridge,
}

fn build_store(
    config: &Config,
    registry: &ProjectRegistry,
    data_dir: &std::path::Path,
) -> Result<WorkspaceStore, String> {
    let project_dir = registry.project_dir().map_err(|error| error.to_string())?;
    let vault = Vault::open_or_create(&data_dir.join("vault.key"))
        .map_err(|error| format!("保险库不可用: {error}"))?;
    WorkspaceStore::new(config, project_dir, vault).map_err(|error| format!("工作区存储不可用: {error}"))
}

fn runtime() -> Result<&'static Runtime, String> {
    RUNTIME.get_or_init(|| {
        let config = Config::from_env().map_err(|error| format!("配置无效: {error}"))?;
        let runtime_config = config.clone();
        let data_dir = app_data_dir().map_err(|error| format!("数据目录不可用: {error}"))?;
        let registry = ProjectRegistry::new(data_dir.clone())
            .map_err(|error| format!("项目注册表不可用: {error}"))?;
        let store = build_store(&config, &registry, &data_dir)?;
        let vault = Vault::open_or_create(&data_dir.join("vault.key"))
            .map_err(|error| format!("保险库不可用: {error}"))?;
        let history = HistoryStore::new(&data_dir, vault)
            .map_err(|error| format!("历史库不可用: {error}"))?;
        let http = HttpService {
            config,
            cookies: Arc::new(Mutex::new(CookieStore::default())),
        };
        let mcp = reqora_lib::service::mcp::McpManager::default();
        let grpc = Arc::new(reqora_lib::service::grpc::GrpcManager::default());
        let mock = Arc::new(Mutex::new(reqora_core::service::mock::MockRuntime::default()));
        Ok(Runtime {
            http,
            store: RwLock::new(store),
            config: runtime_config,
            data_dir,
            registry,
            history,
            mcp,
            grpc,
            mock,
            ws: WsBridge::new(),
            mqtt: MqttBridge::new(),
        })
    })
    .as_ref()
    .map_err(Clone::clone)
}

/// Sanitized error text for UI surfaces: the shared `ErrorPayload` mapping
/// drops internal details before a message reaches a view.
fn safe_message(error: &AppError) -> String {
    ErrorPayload::new(error, "gpui").message
}

fn sanitize_error(error: impl std::fmt::Display) -> String {
    ErrorPayload::new(&AppError::Storage(error.to_string()), "gpui").message
}

/// Sanitize an arbitrary service error string for display.
pub fn sanitize_message(message: &str) -> String {
    sanitize_error(message)
}

/// Execute a SQL query/statement through the shared database service. The
/// URL password is validated and masked by the service before any error text
/// reaches the UI.
pub async fn db_query(spec: &Value) -> Result<Value, String> {
    let parsed: reqora_lib::service::db::DbQuerySpec = serde_json::from_value(spec.clone())
        .map_err(sanitize_error)?;
    let result = reqora_lib::service::db::db_query(parsed).await.map_err(sanitize_error)?;
    serde_json::to_value(result).map_err(sanitize_error)
}

pub fn load_workspace() -> Result<Value, String> {
    let rt = runtime()?;
    let store = rt.store.read().map_err(|_| "工作区存储锁不可用".to_string())?;
    store.load().map_err(|error| error.to_string())
}

pub fn save_workspace(snapshot: &Value) -> Result<(), String> {
    let rt = runtime()?;
    let store = rt.store.read().map_err(|_| "工作区存储锁不可用".to_string())?;
    store.save(snapshot).map_err(|error| error.to_string())
}

/// Active project id from the registry (`default` on a fresh install).
pub fn active_project_id() -> String {
    runtime()
        .ok()
        .and_then(|rt| rt.registry.info().ok())
        .map(|info| info.active_project_id)
        .unwrap_or_else(|| "default".into())
}

/// Project list + active project metadata for the project switcher.
pub fn projects_state() -> Value {
    match runtime().and_then(|rt| rt.registry.info().map_err(|error| error.to_string())) {
        Ok(info) => serde_json::to_value(info).unwrap_or_default(),
        Err(error) => json!({ "error": error }),
    }
}

/// Create a project (which becomes active), switch the live store to it and
/// return the refreshed projects state.
pub fn create_project(name: &str) -> Result<Value, String> {
    let rt = runtime()?;
    rt.registry.create_project(name.to_string()).map_err(|error| safe_message(&error))?;
    switch_runtime_store(rt)?;
    Ok(projects_state())
}

pub fn switch_project(id: &str) -> Result<Value, String> {
    let rt = runtime()?;
    rt.registry.switch_project(id.to_string()).map_err(|error| safe_message(&error))?;
    switch_runtime_store(rt)?;
    Ok(projects_state())
}

pub fn rename_project(id: &str, name: &str) -> Result<Value, String> {
    let rt = runtime()?;
    rt.registry.rename_project(id.to_string(), name.to_string()).map_err(|error| safe_message(&error))?;
    Ok(projects_state())
}

fn switch_runtime_store(rt: &Runtime) -> Result<(), String> {
    let store = build_store(&rt.config, &rt.registry, &rt.data_dir)?;
    let mut guard = rt.store.write().map_err(|_| "工作区存储锁不可用".to_string())?;
    *guard = store;
    Ok(())
}

/// Project the wire `RequestDraft` into `reqora_core::models::RequestSpec`
/// exactly as `src/lib/wireSpec.ts` does. `{{...}}` placeholders stay intact
/// for Rust's single-pass template resolver.
pub fn spec_from_draft(draft: &Value, settings: &Value) -> Result<RequestSpec, String> {
    let obj = draft.as_object().ok_or("draft must be an object")?;
    let str_field = |key: &str| -> String {
        obj.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
    };
    let rows = |key: &str| -> Vec<reqora_core::models::KeyValue> {
        obj.get(key).and_then(Value::as_array).map(|arr| arr.iter().map(|row| {
            reqora_core::models::KeyValue {
                id: row.get("id").and_then(Value::as_str).unwrap_or_default().into(),
                key: row.get("key").and_then(Value::as_str).unwrap_or_default().into(),
                value: row.get("value").and_then(Value::as_str).unwrap_or_default().into(),
                enabled: row.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            }
        }).collect()).unwrap_or_default()
    };
    let variables = draft.get("variables")
        .and_then(Value::as_object)
        .map(|map| map.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string())).collect())
        .unwrap_or_default();
    let body = match obj.get("body") {
        None | Some(Value::Null) => reqora_core::models::BodySpec::None,
        Some(value) => serde_json::from_value(value.clone())
            .map_err(|error| format!("invalid body: {error}"))?,
    };
    let auth = match obj.get("auth") {
        None | Some(Value::Null) => reqora_core::models::AuthSpec::None,
        Some(value) => serde_json::from_value(value.clone())
            .map_err(|error| format!("invalid auth: {error}"))?,
    };
    let num = |key: &str| -> Option<u64> {
        obj.get(key).and_then(Value::as_u64).or_else(|| settings.get(key).and_then(Value::as_u64))
    };
    let bool_field = |key: &str, fallback: bool| -> Option<bool> {
        obj.get(key).and_then(Value::as_bool)
            .or_else(|| settings.get(key).and_then(Value::as_bool))
            .or(Some(fallback))
    };
    Ok(RequestSpec {
        id: str_field("id"),
        name: str_field("name"),
        method: if str_field("method").is_empty() { "GET".into() } else { str_field("method") },
        url: str_field("url"),
        headers: rows("headers"),
        query: rows("query"),
        body,
        auth,
        variables,
        timeout_secs: num("timeoutSecs"),
        follow_redirects: bool_field("followRedirects", true),
        verify_tls: bool_field("verifyTls", true),
        proxy_url: obj.get("proxyUrl").and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .or_else(|| settings.get("proxyUrl").and_then(Value::as_str).filter(|v| !v.trim().is_empty()))
            .map(str::to_string),
        use_cookies: Some(obj.get("useCookies").and_then(Value::as_bool).unwrap_or(true)),
        http_version: obj.get("httpVersion").and_then(Value::as_str)
            .or_else(|| settings.get("httpVersion").and_then(Value::as_str))
            .map(str::to_string),
    })
}

// ---------------------------------------------------------------------------
// Cancellation
// ---------------------------------------------------------------------------

static CANCEL_FLAG: AtomicBool = AtomicBool::new(false);
static CANCEL_NOTIFY: OnceLock<Arc<Notify>> = OnceLock::new();

fn cancel_notify() -> &'static Arc<Notify> {
    CANCEL_NOTIFY.get_or_init(|| Arc::new(Notify::new()))
}

/// Abort the in-flight request owned by the serial workspace worker.
pub fn cancel_current() {
    CANCEL_FLAG.store(true, Ordering::SeqCst);
    cancel_notify().notify_waiters();
}

fn reset_cancel() {
    CANCEL_FLAG.store(false, Ordering::SeqCst);
}

async fn cancelled() {
    let notified = cancel_notify().notified();
    if CANCEL_FLAG.load(Ordering::SeqCst) {
        return;
    }
    notified.await;
}

/// Shape a failed send as a response object so the response viewer can render
/// errors, cancellation and missing variables without a second channel.
pub fn error_response(method: &str, url: &str, code: &str, message: &str) -> Value {
    json!({
        "status": 0,
        "statusText": "",
        "ok": false,
        "timeMs": 0,
        "size": 0,
        "body": "",
        "bodyKind": "empty",
        "headers": [],
        "url": url,
        "resolvedUrl": url,
        "method": method,
        "missingVariables": [],
        "errorCode": code,
        "errorMessage": message,
        "cancelled": code == "cancelled",
    })
}

fn wire_draft(spec: &crate::state::WireRequestSpec) -> Value {
    json!({
        "id": spec.id, "name": spec.name, "method": spec.method, "url": spec.url,
        "headers": spec.headers, "query": spec.query, "body": spec.body,
        "auth": spec.auth, "variables": spec.variables,
        "timeoutSecs": spec.timeout_secs, "followRedirects": spec.follow_redirects,
        "verifyTls": spec.verify_tls, "proxyUrl": spec.proxy_url,
        "useCookies": spec.use_cookies, "httpVersion": spec.http_version,
    })
}

async fn send_spec_cancellable(spec: RequestSpec, _settings: &Value) -> Value {
    reset_cancel();
    let method = spec.method.clone();
    let url = spec.url.clone();
    let Ok(rt) = runtime() else {
        return error_response(&method, &url, "unavailable", "引擎运行时不可用");
    };
    tokio::select! {
        result = rt.http.execute(spec, "gpui") => match result {
            Ok(payload) => serde_json::to_value(payload).unwrap_or_else(|_| error_response(&method, &url, "serialize", "响应序列化失败")),
            Err(error) => error_response(&method, &url, error.code(), &ErrorPayload::new(&error, "gpui").message),
        },
        _ = cancelled() => error_response(&method, &url, "cancelled", "请求已取消"),
    }
}

/// Send a wire spec with cancellation support. Used by the serial workspace.
pub async fn send_wire_cancellable(spec: &crate::state::WireRequestSpec, settings: &Value) -> Value {
    let draft = wire_draft(spec);
    send_draft_cancellable(&draft, settings).await
}

/// Send the active draft (protocol aware) with cancellation support.
pub async fn send_draft_cancellable(draft: &Value, settings: &Value) -> Value {
    let method = draft.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
    let url = draft.get("url").and_then(Value::as_str).unwrap_or_default().to_string();
    let spec = match spec_from_draft(draft, settings) {
        Ok(spec) => spec,
        Err(error) => return error_response(&method, &url, "invalid_input", &error),
    };
    send_spec_cancellable(spec, settings).await
}

/// Backwards-compatible blocking helper (kept for callers outside the queue).
pub async fn send_request_async(spec: &crate::state::WireRequestSpec, settings: &Value) -> Option<Value> {
    Some(send_wire_cancellable(spec, settings).await)
}

pub fn send_request(spec: &crate::state::WireRequestSpec, settings: &Value) -> Option<Value> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all().build().ok()?;
    let _guard = rt.enter();
    smol::block_on(send_request_async(spec, settings))
}

// ---------------------------------------------------------------------------
// History (machine-local encrypted SQLite)
// ---------------------------------------------------------------------------

pub fn history_append(record: &Value) -> Result<Value, String> {
    runtime()?.history.append(record).map_err(|error| safe_message(&error))
}

pub fn history_page(
    scope: Option<&str>,
    project_id: Option<&str>,
    kind: Option<&str>,
    search: Option<&str>,
    limit: usize,
    cursor: Option<Value>,
) -> Result<Value, String> {
    let cursor = cursor.and_then(|value| {
        let at = value.get("at")?.as_i64()?;
        let id = value.get("id")?.as_str()?.to_string();
        (at > 0 && !id.is_empty()).then_some(HistoryCursor { at, id })
    });
    let query = ListQuery {
        scope: scope.unwrap_or("project").to_string(),
        project_id: project_id.map(str::to_string).or_else(|| Some(active_project_id())),
        kind: kind.map(str::to_string),
        search: search.map(str::to_string),
        limit,
        cursor,
    };
    runtime()?.history.page(&query).map(|page| page.to_value()).map_err(|error| safe_message(&error))
}

pub fn history_get(id: &str) -> Result<Value, String> {
    runtime()?.history.get(id).map_err(|error| safe_message(&error))
}

pub fn history_delete(id: &str) -> Result<(), String> {
    runtime()?.history.delete(id).map_err(|error| safe_message(&error))
}

pub fn history_clear() -> Result<u64, String> {
    let rt = runtime()?;
    rt.history.clear("project", Some(&active_project_id())).map_err(|error| safe_message(&error))
}

pub fn history_stats() -> Result<Value, String> {
    runtime()?.history.stats().map_err(|error| safe_message(&error))
}

// ---------------------------------------------------------------------------
// Benchmark (reqora-lib concurrent runner)
// ---------------------------------------------------------------------------

pub async fn benchmark_run(draft: &Value, settings: &Value, total: usize, concurrency: usize) -> Result<Value, String> {
    let spec = spec_from_draft(draft, settings)?;
    let rt = runtime()?;
    let report = reqora_lib::service::bench::run(&rt.http, &spec, total, concurrency).await;
    serde_json::to_value(report).map_err(|error| error.to_string())
}

// ---------------------------------------------------------------------------
// Mock server
// ---------------------------------------------------------------------------

pub fn mock_status() -> Value {
    runtime()
        .map(|rt| serde_json::to_value(reqora_core::service::mock::status(&rt.mock)).unwrap_or_default())
        .unwrap_or_default()
}

pub async fn mock_start(port: u16, rules: Vec<reqora_core::service::mock::MockRule>) -> Result<Value, String> {
    let rt = runtime()?;
    let result = reqora_core::service::mock::start(&rt.mock, port, rules)
        .await.map_err(|error| safe_message(&error))?;
    serde_json::to_value(result).map_err(|error| error.to_string())
}

pub async fn mock_stop() {
    if let Ok(rt) = runtime() {
        let handle = rt.mock.clone();
        reqora_core::service::mock::stop(&handle).await;
    }
}

// ---------------------------------------------------------------------------
// WebSocket / MQTT bridges (in-process channels, no WebView)
// ---------------------------------------------------------------------------

pub async fn ws_connect(payload: &Value) -> Result<Value, String> {
    let spec = reqora_lib::embedded::ws_spec_from_payload(payload);
    if spec.url.trim().is_empty() {
        return Err("WebSocket 地址不能为空".into());
    }
    let session_id = payload.get("sessionId").and_then(Value::as_str).unwrap_or("ws-main").to_string();
    let rt = runtime()?;
    let tokio_rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let _guard = tokio_rt.enter();
    rt.ws.connect(session_id.clone(), spec, &rt.config).await.map_err(|error| safe_message(&error))?;
    Ok(json!({ "ok": true, "sessionId": session_id }))
}

pub async fn ws_send(session_id: &str, message: &str) -> Result<Value, String> {
    let rt = runtime()?;
    let tokio_rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let _guard = tokio_rt.enter();
    let at = rt.ws.send_text(session_id, message.to_string()).await.map_err(|error| safe_message(&error))?;
    Ok(json!({ "ok": true, "atMs": at }))
}

pub async fn ws_close(session_id: &str) -> Result<Value, String> {
    let rt = runtime()?;
    let tokio_rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let _guard = tokio_rt.enter();
    rt.ws.close(session_id).await.map_err(|error| safe_message(&error))?;
    Ok(json!({ "ok": true }))
}

pub async fn mqtt_op(payload: &Value) -> Result<Value, String> {
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default();
    let session_id = payload.get("sessionId").and_then(Value::as_str).unwrap_or("mqtt-main").to_string();
    let rt = runtime()?;
    let tokio_rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let _guard = tokio_rt.enter();
    match op {
        "connect" => {
            let spec = reqora_lib::embedded::mqtt_spec_from_payload(payload.get("spec").unwrap_or(payload))?;
            rt.mqtt.connect(session_id.clone(), spec).await.map_err(|error| safe_message(&error))?;
            Ok(json!({ "ok": true, "sessionId": session_id }))
        }
        "subscribe" => {
            let topic = payload.get("topic").and_then(Value::as_str).unwrap_or_default().to_string();
            let qos = payload.get("qos").and_then(Value::as_u64).unwrap_or(0).min(2) as u8;
            if topic.trim().is_empty() {
                return Err("订阅主题不能为空".into());
            }
            rt.mqtt.subscribe(&session_id, vec![reqora_lib::service::mqtt::MqttSubscription { topic, qos }])
                .await.map_err(|error| safe_message(&error))?;
            Ok(json!({ "ok": true }))
        }
        "unsubscribe" => {
            let topic = payload.get("topic").and_then(Value::as_str).unwrap_or_default().to_string();
            rt.mqtt.unsubscribe(&session_id, vec![topic]).await.map_err(|error| safe_message(&error))?;
            Ok(json!({ "ok": true }))
        }
        "publish" => {
            let topic = payload.get("topic").and_then(Value::as_str).unwrap_or_default().to_string();
            let message = payload.get("payload").and_then(Value::as_str).unwrap_or_default().to_string();
            let qos = payload.get("qos").and_then(Value::as_u64).unwrap_or(0).min(2) as u8;
            let retain = payload.get("retain").and_then(Value::as_bool).unwrap_or(false);
            rt.mqtt.publish(&session_id, topic, message, qos, retain).await.map_err(|error| safe_message(&error))?;
            Ok(json!({ "ok": true }))
        }
        "disconnect" => {
            rt.mqtt.disconnect(&session_id).await.map_err(|error| safe_message(&error))?;
            Ok(json!({ "ok": true }))
        }
        _ => Err(format!("未知 MQTT 操作: {op}")),
    }
}

/// Drain every buffered WS/MQTT frame from both bridges.
pub fn drain_protocol_events() -> Vec<Value> {
    let Ok(rt) = runtime() else { return Vec::new() };
    let mut out = rt.ws.drain();
    out.extend(rt.mqtt.drain());
    out
}

// ---------------------------------------------------------------------------
// MCP / gRPC / TCP
// ---------------------------------------------------------------------------

/// MCP connect/call using `reqora-lib::service::mcp` (stdio/http, no shell).
pub async fn mcp_connect(config: &Value) -> Result<Value, String> {
    let parsed: reqora_lib::service::mcp::McpServerConfig =
        serde_json::from_value(config.clone()).map_err(|e| format!("MCP 配置无效: {e}"))?;
    if parsed.transport == "stdio" && parsed.command.trim().is_empty() {
        return Err("stdio 传输必须指定命令".into());
    }
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let _guard = rt.enter();
    let result = runtime()?.mcp.connect(&parsed).await?;
    serde_json::to_value(result).map_err(|e| e.to_string())
}

pub async fn mcp_call(name: &str, tool: &str, args: Value) -> Result<Value, String> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let _guard = rt.enter();
    let result = runtime()?.mcp.call(name, tool, args).await?;
    serde_json::to_value(result).map_err(|e| e.to_string())
}

pub async fn mcp_disconnect(name: &str) -> bool {
    let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return false };
    let _guard = rt.enter();
    runtime().map(|r| smol::block_on(r.mcp.disconnect(name))).unwrap_or(false)
}

/// gRPC reflect / invoke using `reqora-lib::service::grpc`.
pub async fn grpc_reflect(address: &str, headers: &BTreeMap<String, String>, timeout_ms: Option<u64>) -> Result<Value, String> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let _guard = rt.enter();
    let tls = reqora_lib::service::tls::TlsOptions::default();
    let result = runtime()?.grpc.reflect(address, headers, timeout_ms, &tls).await?;
    serde_json::to_value(result).map_err(|e| e.to_string())
}

pub async fn grpc_invoke(spec: &Value) -> Result<Value, String> {
    let parsed: reqora_lib::service::grpc::GrpcInvokeSpec =
        serde_json::from_value(spec.clone()).map_err(|e| format!("gRPC 调用参数无效: {e}"))?;
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let _guard = rt.enter();
    let result = runtime()?.grpc.invoke(parsed).await?;
    serde_json::to_value(result).map_err(|e| e.to_string())
}

/// TCP debug using `reqora-lib::service::tcp`.
pub async fn tcp_debug(spec: &Value) -> Result<Value, String> {
    let parsed: reqora_lib::service::tcp::TcpDebugSpec =
        serde_json::from_value(spec.clone()).map_err(|e| format!("TCP 参数无效: {e}"))?;
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let _guard = rt.enter();
    let result = reqora_lib::service::tcp::debug(&parsed).await?;
    serde_json::to_value(result).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Settings, AI, updates, exports, runtime info
// ---------------------------------------------------------------------------

/// Runtime configuration snapshot from `reqora-core::config::Config`.
pub fn runtime_config() -> Value {
    runtime().map(|r| serde_json::json!({
        "requestTimeoutSecs": r.config.request_timeout_secs,
        "maxResponseBytes": r.config.max_response_bytes,
        "maxRequestBodyBytes": r.config.max_request_body_bytes,
        "maxWorkspaceBytes": r.config.max_workspace_bytes,
        "inlineBodyBytes": r.config.inline_body_bytes,
        "maxBodySpoolBytes": r.config.max_body_spool_bytes,
        "logLevel": format!("{:?}", r.config.log_level),
        "dataDirectory": r.registry.project_dir().map(|p| p.display().to_string()).unwrap_or_default(),
        "version": env!("CARGO_PKG_VERSION"),
        "updateManifestConfigured": r.config.update_manifest_url.is_some(),
        "updateVerifyTls": r.config.update_verify_tls,
    })).unwrap_or_default()
}

pub fn cookie_list() -> Value {
    runtime()
        .map(|rt| {
            let list = rt.http.cookies.lock().map(|store| store.list()).unwrap_or_default();
            serde_json::to_value(list).unwrap_or_default()
        })
        .unwrap_or_default()
}

pub fn cookie_clear() {
    if let Ok(rt) = runtime()
        && let Ok(mut store) = rt.http.cookies.lock() {
            store.clear_all();
        }
}

/// OpenAI-compatible chat completion through `reqora-lib::service::ai`.
pub async fn ai_chat(settings: &Value, system: &str, user: &str) -> Result<String, String> {
    let cfg = reqora_lib::service::ai::AiSettings {
        base_url: settings.get("aiBaseUrl").and_then(Value::as_str).unwrap_or_default().to_string(),
        api_key: settings.get("aiApiKey").and_then(Value::as_str).unwrap_or_default().to_string(),
        model: settings.get("aiModel").and_then(Value::as_str).unwrap_or_default().to_string(),
    };
    reqora_lib::service::ai::chat_completion(&cfg, system, user)
        .await
        .map_err(|error| safe_message(&error))
}

/// Ed25519-verified update check through `reqora-core::service::update`.
pub async fn check_update() -> Result<Value, String> {
    let rt = runtime()?;
    let result = match &rt.config.update_manifest_url {
        Some(url) => reqora_core::service::update::check_update(
            url,
            &rt.config.update_public_key,
            rt.config.update_verify_tls,
        ).await,
        None => Ok(reqora_core::service::update::UpdateCheckResult {
            current_version: reqora_core::service::update::CURRENT_VERSION.to_string(),
            latest_version: reqora_core::service::update::CURRENT_VERSION.to_string(),
            has_update: false,
            download_url: None,
            notes: None,
            pub_date: None,
            signature_verified: false,
        }),
    };
    result.map(|value| serde_json::to_value(value).unwrap_or_default()).map_err(|error| safe_message(&AppError::Network(error)))
}

/// Persist text into `<app-data>/exports/` and return the written path.
pub fn save_export(file_name: &str, content: &str) -> Result<String, String> {
    let safe: String = file_name
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
        .collect();
    let safe = safe.trim_matches('.').to_string();
    if safe.is_empty() {
        return Err("导出文件名不合法".into());
    }
    let dir = app_data_dir()?.join("exports");
    std::fs::create_dir_all(&dir).map_err(|error| format!("创建导出目录失败: {error}"))?;
    let path = dir.join(&safe);
    std::fs::write(&path, content).map_err(|error| format!("写入导出文件失败: {error}"))?;
    Ok(path.display().to_string())
}

/// Tail the local diagnostic error log (already redacted at write time).
pub fn error_log_tail(limit: usize) -> Vec<String> {
    reqora_lib::error_log::tail(limit).unwrap_or_default()
}

/// Append one line to the local diagnostic error log.
pub fn error_log_append(entry: &str) -> Result<String, String> {
    reqora_lib::error_log::append(entry)
        .map(|path| path.display().to_string())
        .map_err(sanitize_error)
}

/// Parse a cURL command into a WireRequestSpec (no shell execution).
pub fn parse_curl(text: &str) -> Result<Value, String> {
    let trimmed = text.trim();
    if !trimmed.to_ascii_lowercase().starts_with("curl ") {
        return Err("仅支持以 curl 开头的命令文本".into());
    }
    let mut method = "GET".to_string();
    let mut url = String::new();
    let mut headers = Vec::new();
    let mut body = String::new();
    let tokens = shell_words(trimmed);
    let mut i = 1;
    while i < tokens.len() {
        let token = tokens[i].as_str();
        match token {
            "-X" | "--request" => {
                i += 1;
                if let Some(m) = tokens.get(i) { method = m.to_ascii_uppercase(); }
            }
            "-H" | "--header" => {
                i += 1;
                if let Some((k, v)) = tokens.get(i).and_then(|h| h.split_once(':')) {
                    headers.push(json!({ "id": format!("h{}", headers.len()), "key": k.trim(), "value": v.trim(), "enabled": true }));
                }
            }
            "-d" | "--data" | "--data-raw" => {
                i += 1;
                if let Some(d) = tokens.get(i) { body.push_str(d); }
            }
            _ if token.starts_with('-') => {}
            _ if url.is_empty() => url = token.to_string(),
            _ => {}
        }
        i += 1;
    }
    if url.is_empty() { return Err("cURL 命令缺少 URL".into()); }
    Ok(json!({
        "id": "", "name": "导入的 cURL 请求", "method": method, "url": url,
        "headers": headers, "query": [],
        "body": if body.is_empty() { json!({ "type": "none" }) } else { json!({ "type": "raw", "content": body, "contentType": "text/plain" }) },
        "auth": { "type": "none" }
    }))
}

pub(crate) fn shell_words(input: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for ch in input.chars() {
        match (quote, ch) {
            (None, '\'') | (None, '"') => quote = Some(ch),
            (Some(q), c) if q == c => quote = None,
            (None, c) if c.is_whitespace() => {
                if !current.is_empty() { words.push(std::mem::take(&mut current)); }
            }
            (_, c) => current.push(c),
        }
    }
    if !current.is_empty() { words.push(current); }
    words
}

/// Import a Postman/OpenAPI JSON collection into the workspace snapshot.
pub fn import_collection_json(text: &str, snapshot: &Value) -> Result<Value, String> {
    let root: Value = serde_json::from_str(text).map_err(|e| format!("JSON 解析失败: {e}"))?;
    let name = root.get("info").and_then(|v| v.get("name")).and_then(Value::as_str)
        .or_else(|| root.get("info").and_then(|v| v.get("title")).and_then(Value::as_str))
        .unwrap_or("导入的集合").to_string();
    let mut items = Vec::new();
    if let Some(arr) = root.get("item").and_then(Value::as_array) {
        for (ix, item) in arr.iter().enumerate() {
            let req = item.get("request");
            let method = req.and_then(|r| r.get("method")).and_then(Value::as_str).unwrap_or("GET").to_string();
            let url = req.and_then(|r| r.get("url")).and_then(Value::as_str)
                .or_else(|| req.and_then(|r| r.get("url")).and_then(|u| u.get("raw")).and_then(Value::as_str))
                .unwrap_or("").to_string();
            let headers = req.and_then(|r| r.get("header")).and_then(Value::as_array).cloned().unwrap_or_default();
            let item_name = item.get("name").and_then(Value::as_str).unwrap_or("导入的请求").to_string();
            items.push(json!({
                "id": format!("imported-{}-{}", name, ix), "name": item_name,
                "method": method, "url": url, "headers": headers, "query": [],
                "body": { "type": "none" }, "auth": { "type": "none" }
            }));
        }
    } else if let Some(paths) = root.get("paths").and_then(Value::as_object)
        .filter(|_| root.get("openapi").is_some() || root.get("swagger").is_some()) {
            for (path, methods) in paths {
                if let Some(map) = methods.as_object() {
                    for (method, op) in map {
                        items.push(json!({
                            "id": format!("imported-{}-{}-{}", name, method, path),
                            "name": op.get("summary").and_then(Value::as_str).unwrap_or(path),
                            "method": method.to_ascii_uppercase(), "url": path,
                            "headers": [], "query": [], "body": { "type": "none" }, "auth": { "type": "none" }
                        }));
                    }
                }
            }
    }
    if items.is_empty() { return Err("未识别到 Postman/OpenAPI 请求条目".into()); }
    let mut next = snapshot.clone();
    let cols = next.as_object_mut().map(|o| o.entry("collections").or_insert_with(|| json!([]))).expect("object");
    if let Some(arr) = cols.as_array_mut() {
        arr.push(json!({ "id": format!("col-{}", name), "name": name, "items": items }));
    }
    Ok(next)
}

#[cfg(test)]
fn safe_export_name(name: &str) -> String {
    name.chars().filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-')).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn draft_projects_to_wire_request_spec() {
        let draft = json!({
            "id": "r1", "name": "Echo", "method": "POST",
            "url": "https://example.test/{{path}}",
            "headers": [{ "id": "h1", "key": "X-Test", "value": "{{$uuid}}", "enabled": true }],
            "query": [{ "id": "q1", "key": "a", "value": "1", "enabled": true }],
            "body": { "type": "json", "content": "{\"ok\":true}" },
            "auth": { "type": "none" },
            "variables": { "path": "v1" }
        });
        let spec = spec_from_draft(&draft, &json!({ "timeoutSecs": 30, "verifyTls": true })).unwrap();
        assert_eq!(spec.method, "POST");
        assert_eq!(spec.url, "https://example.test/{{path}}");
        assert_eq!(spec.headers.len(), 1);
        assert_eq!(spec.variables.get("path").map(String::as_str), Some("v1"));
        assert_eq!(spec.timeout_secs, Some(30));
        assert_eq!(spec.verify_tls, Some(true));
    }

    #[test]
    fn empty_draft_body_and_auth_default_to_none() {
        let draft = json!({ "method": "GET", "url": "https://example.test" });
        let spec = spec_from_draft(&draft, &json!({})).unwrap();
        assert!(matches!(spec.body, reqora_core::models::BodySpec::None));
        assert!(matches!(spec.auth, reqora_core::models::AuthSpec::None));
    }

    #[test]
    fn curl_parser_handles_headers_and_body_without_execution() {
        let spec = parse_curl("curl -X POST -H 'X-Test: 1' -d '{\"a\":1}' https://example.test/api").unwrap();
        assert_eq!(spec["method"], "POST");
        assert_eq!(spec["url"], "https://example.test/api");
        assert_eq!(spec["headers"][0]["key"], "X-Test");
        assert_eq!(spec["body"]["content"], "{\"a\":1}");
        assert!(parse_curl("rm -rf /").is_err());
    }

    #[test]
    fn export_file_name_is_sandboxed() {
        let safe = super::safe_export_name("../secret.txt");
        assert!(!safe.contains('/'));
        assert_eq!(safe, "..secret.txt");
    }
}

