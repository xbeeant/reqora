//! Bridge to the authoritative desktop services and request engine.
//!
//! The UI talks only in `Intent`s; this module delegates to `reqora_lib`'s
//! storage/history/protocol services and to `reqora_core::HttpService`, which
//! is the single sending chain shared by desktop, CLI and MCP. No second HTTP
//! implementation exists here.

use reqora_core::config::Config;
use reqora_core::error::{AppError, ErrorPayload};
use reqora_core::models::RequestSpec;
use reqora_core::service::cookies::{CookieStore, StoredCookie};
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
use tauri::ipc::{Channel, InvokeResponseBody};
use tokio::sync::Notify;

/// Lazy single instance of the desktop service stack. The store opens the
/// active local project's SQLite database on first use; vault encryption and
/// redaction rules are identical to the Tauri shell.
static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();

/// Long-lived multi-thread runtime that drives every async bridge: HTTP sends
/// (reqwest + timers), the mock accept loop, MCP stdio children and protocol
/// sessions. Created once and never dropped, so tasks spawned here survive
/// across calls. All workspace async work runs through [`block_on`] or
/// `tokio::spawn` inside this runtime's context.
static EXEC: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

pub fn exec() -> &'static tokio::runtime::Runtime {
    EXEC.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime")
    })
}

/// Drive a future to completion on the shared runtime from a plain thread.
/// Must not be called from inside an async context (use `tokio::spawn` there).
pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    exec().block_on(future)
}

struct Runtime {
    http: HttpService,
    store: RwLock<WorkspaceStore>,
    config: Config,
    data_dir: std::path::PathBuf,
    registry: ProjectRegistry,
    history: HistoryStore,
    mcp: reqora_lib::service::mcp::McpManager,
    grpc: Arc<reqora_lib::service::grpc::GrpcManager>,
    grpc_streams: Arc<reqora_lib::service::grpc::GrpcStreamManager>,
    grpc_events: Arc<Mutex<Vec<Value>>>,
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
        let mut cookies = CookieStore::default();
        if let Ok(saved) = store.load_cookies() {
            for cookie in saved {
                if let Ok(cookie) = serde_json::from_value::<StoredCookie>(cookie) {
                    let _ = cookies.restore(cookie);
                }
            }
        }
        let http = HttpService {
            config,
            cookies: Arc::new(Mutex::new(cookies)),
        };
        let mcp = reqora_lib::service::mcp::McpManager::default();
        let grpc = Arc::new(reqora_lib::service::grpc::GrpcManager::default());
        let grpc_streams = Arc::new(reqora_lib::service::grpc::GrpcStreamManager::new());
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
            grpc_streams,
            grpc_events: Arc::new(Mutex::new(Vec::new())),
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
    let message = ErrorPayload::new(&AppError::Storage(error.to_string()), "gpui").message;
    crate::redact::redact_free_text(&message)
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

/// Directory of the active project's SQLite database (`workspace.db`).
pub fn store_dir() -> Result<std::path::PathBuf, String> {
    let rt = runtime()?;
    let store = rt.store.read().map_err(|_| "工作区存储锁不可用".to_string())?;
    Ok(store.dir())
}

/// Switch the live store to a restored project directory after verification.
pub fn switch_store_dir(dir: std::path::PathBuf) -> Result<(), String> {
    let rt = runtime()?;
    let store = rt.store.write().map_err(|_| "工作区存储锁不可用".to_string())?;
    store.set_dir(dir).map_err(|error| error.to_string())
}

pub fn save_workspace(snapshot: &Value) -> Result<(), String> {
    let rt = runtime()?;
    let store = rt.store.read().map_err(|_| "工作区存储锁不可用".to_string())?;
    store.save(snapshot).map_err(|error| error.to_string())
}

/// Current on-disk workspace revision (`WorkspaceRev` JSON: rev, writer, updatedAt).
pub fn workspace_rev() -> Result<Value, String> {
    let rt = runtime()?;
    let store = rt.store.read().map_err(|_| "工作区存储锁不可用".to_string())?;
    let rev = store.workspace_rev().map_err(|error| error.to_string())?;
    serde_json::to_value(rev).map_err(|error| error.to_string())
}

/// Incremental entities changed since `from_rev` (Web `load_workspace_delta`).
pub fn workspace_delta(from_rev: i64) -> Result<Value, String> {
    let rt = runtime()?;
    let store = rt.store.read().map_err(|_| "工作区存储锁不可用".to_string())?;
    store.workspace_delta(from_rev).map_err(|error| error.to_string())
}

/// Optimistic-lock snapshot save (Web `save_workspace` expectedRev/force).
pub fn save_workspace_checked(
    snapshot: &Value,
    expected_rev: Option<i64>,
    force: bool,
) -> Result<reqora_lib::storage::SaveResult, String> {
    let rt = runtime()?;
    let store = rt.store.read().map_err(|_| "工作区存储锁不可用".to_string())?;
    store
        .save_checked(snapshot, expected_rev, force)
        .map_err(|error| error.to_string())
}

/// Snapshot the current on-disk workspace before a forced overwrite.
pub fn backup_workspace(reason: &str) -> Result<String, String> {
    let rt = runtime()?;
    let store = rt.store.read().map_err(|_| "工作区存储锁不可用".to_string())?;
    store
        .backup(reason)
        .map(|path| path.to_string_lossy().into_owned())
        .map_err(|error| error.to_string())
}

/// Git-native sync directory status through the shared `reqora_lib` service.
pub fn git_sync_status(dir: &str) -> Result<Value, String> {
    let status = reqora_lib::service::git_sync::status(dir)
        .map_err(|error| crate::redact::redact_free_text(&error.to_string()))?;
    serde_json::to_value(status).map_err(|error| error.to_string())
}

/// Run one whitelisted git action (init/pull/push/commit) in the sync dir.
pub fn git_sync_run(dir: &str, action: &str, message: Option<&str>) -> Result<Value, String> {
    let mut result = reqora_lib::service::git_sync::run(dir, action, message)
        .map_err(|error| crate::redact::redact_free_text(&error.to_string()))?;
    result.stdout = crate::redact::redact_free_text(&result.stdout);
    result.stderr = crate::redact::redact_free_text(&result.stderr);
    serde_json::to_value(result).map_err(|error| error.to_string())
}

/// Read the allow-listed `reqora.*.yaml` / MANIFEST files from the sync dir.
pub fn git_sync_read_files(dir: &str) -> Result<Value, String> {
    let files = reqora_lib::service::git_sync::read_files(dir)
        .map_err(|error| crate::redact::redact_free_text(&error.to_string()))?;
    serde_json::to_value(files).map_err(|error| error.to_string())
}

/// Atomically write only allow-listed sync files; returns the written names.
pub fn git_sync_write_files(dir: &str, files: &Value) -> Result<Value, String> {
    let map = files.as_object().ok_or_else(|| "同步文件参数必须是对象".to_string())?;
    let mut parsed = BTreeMap::new();
    for (name, value) in map {
        if !reqora_lib::service::git_sync::is_allowed_file(name) {
            return Err(format!("不允许的同步文件名：{name}"));
        }
        let text = value.as_str().ok_or_else(|| format!("同步文件内容必须是字符串：{name}"))?;
        parsed.insert(name.clone(), text.to_string());
    }
    let written = reqora_lib::service::git_sync::write_files(dir, &parsed)
        .map_err(|error| crate::redact::redact_free_text(&error.to_string()))?;
    serde_json::to_value(written).map_err(|error| error.to_string())
}

fn git_sync_state_path() -> Result<std::path::PathBuf, String> {
    let dir = app_data_dir().map_err(|error| format!("数据目录不可用: {error}"))?;
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    Ok(dir.join("git-sync-state.json"))
}

/// Load the local Git-sync baseline source (redacted rows/files per project).
pub fn git_sync_state_load(project_id: &str) -> Result<Value, String> {
    let path = git_sync_state_path()?;
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(json!({})),
        Err(error) => return Err(error.to_string()),
    };
    if text.len() > 16 * 1024 * 1024 {
        return Err("Git 同步状态文件过大，已拒绝加载".into());
    }
    let root: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({}));
    Ok(root.get("projects").and_then(|projects| projects.get(project_id)).cloned().unwrap_or_else(|| json!({})))
}

/// Persist one project's Git-sync baseline under a single atomic write.
pub fn git_sync_state_save(project_id: &str, state: &Value) -> Result<(), String> {
    let path = git_sync_state_path()?;
    let mut root: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    let Some(root_obj) = root.as_object_mut() else { return Err("同步状态格式错误".into()) };
    let projects = root_obj.entry("projects").or_insert_with(|| json!({}));
    if !projects.is_object() {
        *projects = json!({});
    }
    let Some(projects) = projects.as_object_mut() else { return Err("同步状态格式错误".into()) };
    projects.insert(project_id.to_string(), state.clone());
    let serialized = serde_json::to_vec(&root).map_err(|error| error.to_string())?;
    if serialized.len() > 16 * 1024 * 1024 {
        return Err("Git 同步状态过大，未写入".into());
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, &serialized).map_err(|error| error.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|error| error.to_string())
}

/// Backup and force-save under one store write lock so a concurrent save
/// cannot slip between the backup snapshot and the overwrite.
pub fn backup_and_force_save(
    snapshot: &Value,
    expected_rev: Option<i64>,
) -> Result<(reqora_lib::storage::SaveResult, String), String> {
    let rt = runtime()?;
    let store = rt.store.write().map_err(|_| "工作区存储锁不可用".to_string())?;
    let backup = store
        .backup("before-force-overwrite")
        .map_err(|error| error.to_string())?;
    let saved = store
        .save_checked(snapshot, expected_rev, true)
        .map_err(|error| error.to_string())?;
    Ok((saved, backup.to_string_lossy().into_owned()))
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

/// Move the shared data root (or restore the default `~/.reqora`) and point
/// the live workspace store at the copied active project, matching Web
/// `set_data_root`.
pub fn set_data_root(root: Option<String>) -> Result<Value, String> {
    let rt = runtime()?;
    let store = rt.store.write().map_err(|_| "工作区存储锁不可用".to_string())?;
    let path = rt
        .registry
        .set_data_root(root, |target| store.copy_to(target))
        .map_err(|error| safe_message(&error))?;
    store.set_dir(path).map_err(|error| safe_message(&error))?;
    Ok(projects_state())
}

/// Reset the active workspace back to the seeded default snapshot.
pub fn reset_workspace() -> Result<Value, String> {
    let rt = runtime()?;
    let store = rt.store.write().map_err(|_| "工作区存储锁不可用".to_string())?;
    store.reset().map_err(|error| safe_message(&error))
}

/// Open an http(s) URL with the OS default handler after strict scheme
/// validation (same boundary as Tauri `open_url`).
pub fn open_url(url: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(url.trim())
        .map_err(|_| "外部链接不是合法的 URL".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err("只允许打开 http(s) 外部链接".into());
    }
    open::that(parsed.as_str()).map_err(|error| format!("打开外部链接失败: {error}"))
}

fn switch_runtime_store(rt: &Runtime) -> Result<(), String> {
    let store = build_store(&rt.config, &rt.registry, &rt.data_dir)?;
    let mut guard = rt.store.write().map_err(|_| "工作区存储锁不可用".to_string())?;
    *guard = store;
    Ok(())
}

/// Coerce a draft variable value to the wire string map (`wireVariables`).
fn wire_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Draft-level variables map (`draft.variables`), coerced like `wireVariables`.
pub fn draft_variables(draft: &Value) -> BTreeMap<String, String> {
    draft
        .get("variables")
        .and_then(Value::as_object)
        .map(|map| map.iter().map(|(key, value)| (key.clone(), wire_string(value))).collect())
        .unwrap_or_default()
}

/// Project the wire `RequestDraft` into `reqora_core::models::RequestSpec`
/// exactly as `src/lib/wireSpec.ts::toWireSpec` does. This is the single
/// native wire builder; `{{...}}` placeholders stay intact for Rust's
/// single-pass template resolver.
pub fn spec_from_draft(draft: &Value, settings: &Value) -> Result<RequestSpec, String> {
    let variables = draft_variables(draft);
    spec_from_draft_with_variables(draft, settings, &variables)
}

/// Wire builder with an explicit variable map (active environment variables,
/// matching the desktop store's `variablesFrom(environment.variables)`).
/// SOAP selection matches Web `wireSpec.ts`: an explicit `soap` protocol, or
/// a `soap` config carrying real values. Older GPUI drafts persisted an empty
/// `soap` placeholder object on every HTTP request, so an all-empty placeholder
/// must not be mistaken for SOAP (which would force every method to POST).
fn draft_is_soap(draft: &Value) -> bool {
    if draft.get("protocol").and_then(Value::as_str) == Some("soap") {
        return true;
    }
    let Some(soap) = draft.get("soap").and_then(Value::as_object) else { return false; };
    soap.values().any(|value| match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::String(text) => !text.trim().is_empty(),
        Value::Number(_) => true,
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    })
}

pub fn spec_from_draft_with_variables(
    draft: &Value,
    settings: &Value,
    variables: &BTreeMap<String, String>,
) -> Result<RequestSpec, String> {
    let obj = draft.as_object().ok_or("请求草稿必须是 JSON 对象")?;
    let str_field = |value: &Value, key: &str| -> String {
        value.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
    };
    let draft_str = |key: &str| -> String { str_field(draft, key) };
    let settings_str = |key: &str| -> String { str_field(settings, key) };

    let is_soap = draft_is_soap(draft);
    let projected = if is_soap { Some(soap_projection(draft)) } else { None };

    // Path variables (`:id` / `{id}`) are resolved here like Web's
    // `applyPathVariables`; `{{...}}` stays for the Rust template pass.
    let path_vars: BTreeMap<String, String> = obj
        .get("pathVariables")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter(|row| row.get("enabled").and_then(Value::as_bool).unwrap_or(true))
                .filter_map(|row| {
                    let key = row.get("key").and_then(Value::as_str)?.trim();
                    if key.is_empty() {
                        return None;
                    }
                    Some((key.to_string(), row.get("value").and_then(Value::as_str).unwrap_or_default().to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    let url = apply_path_variables(&draft_str("url"), &path_vars);

    let auth_value = obj.get("auth").cloned().unwrap_or(Value::Null);
    let auth = match auth_value {
        Value::Null => reqora_core::models::AuthSpec::None,
        value if value.get("type").and_then(Value::as_str) == Some("inherit") => {
            // `inherit` is a frontend-only marker; collection auth is resolved
            // before the spec is built (`toWireAuth` guard).
            reqora_core::models::AuthSpec::None
        }
        value => serde_json::from_value(value).map_err(|error| format!("鉴权配置无效: {error}"))?,
    };
    let body = body_from_draft(obj.get("body"))?;

    let timeout = settings
        .get("timeoutSecs")
        .and_then(Value::as_u64)
        .map(|secs| secs.clamp(1, 300));
    let proxy_url = settings_str("proxyUrl")
        .trim()
        .to_string()
        .into_non_empty();
    let manage_cookies = settings.get("manageCookies").and_then(Value::as_bool).unwrap_or(true);
    let settings_version = settings_str("httpVersion");
    let draft_version = draft_str("httpVersion");
    let raw_version = if !draft_version.trim().is_empty() {
        draft_version.trim().to_string()
    } else if !settings_version.trim().is_empty() {
        settings_version.trim().to_string()
    } else {
        "auto".to_string()
    };
    let http_version = match raw_version.as_str() {
        "auto" => "auto",
        "http1" | "http1.1" => "http1",
        "http2" => "http2",
        "http3" => "http3",
        other => return Err(format!("不支持的 HTTP 版本: {other}")),
    };

    let method = if is_soap {
        "POST".to_string()
    } else {
        draft_str("method")
    };

    let (headers_rows, body) = match projected {
        Some(projected) => (projected.headers, projected.body),
        None => (obj.get("headers").and_then(Value::as_array).cloned().unwrap_or_default(), body),
    };

    Ok(RequestSpec {
        id: draft_str("id"),
        name: draft_str("name"),
        method,
        url,
        headers: key_values_from(&headers_rows),
        query: key_values_from(obj.get("query").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])),
        body,
        auth,
        variables: variables.clone(),
        timeout_secs: timeout,
        follow_redirects: settings.get("followRedirects").and_then(Value::as_bool),
        verify_tls: settings.get("verifyTls").and_then(Value::as_bool),
        proxy_url,
        use_cookies: Some(manage_cookies),
        http_version: Some(http_version.to_string()),
    })
}

trait NonEmptyString {
    fn into_non_empty(self) -> Option<String>;
}

impl NonEmptyString for String {
    fn into_non_empty(self) -> Option<String> {
        if self.is_empty() { None } else { Some(self) }
    }
}

fn key_values_from(rows: &[Value]) -> Vec<reqora_core::models::KeyValue> {
    rows.iter()
        .filter_map(Value::as_object)
        .map(|row| reqora_core::models::KeyValue {
            id: row.get("id").and_then(Value::as_str).unwrap_or_default().into(),
            key: row.get("key").and_then(Value::as_str).unwrap_or_default().into(),
            value: row.get("value").and_then(Value::as_str).unwrap_or_default().into(),
            enabled: row.get("enabled").and_then(Value::as_bool).unwrap_or(true),
        })
        .collect()
}

fn form_parts_from(rows: &[Value]) -> Vec<reqora_core::models::FormPart> {
    rows.iter()
        .filter_map(Value::as_object)
        .map(|row| reqora_core::models::FormPart {
            id: row.get("id").and_then(Value::as_str).unwrap_or_default().into(),
            key: row.get("key").and_then(Value::as_str).unwrap_or_default().into(),
            value: row.get("value").and_then(Value::as_str).unwrap_or_default().into(),
            enabled: row.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            file: row.get("file").and_then(Value::as_bool).unwrap_or(false)
                || row.get("type").and_then(Value::as_str) == Some("file"),
            file_name: row.get("fileName").and_then(Value::as_str).unwrap_or_default().into(),
            content_type: row.get("contentType").and_then(Value::as_str).unwrap_or_default().into(),
        })
        .collect()
}

/// Map the draft body shape (Web `BodySpec` names, plus legacy UI aliases)
/// onto `reqora_core::models::BodySpec`. Unknown types are explicit errors.
fn body_from_draft(value: Option<&Value>) -> Result<reqora_core::models::BodySpec, String> {
    use reqora_core::models::BodySpec;
    match value {
        None | Some(Value::Null) => Ok(BodySpec::None),
        Some(Value::Object(body)) => {
            let kind = body.get("type").and_then(Value::as_str).unwrap_or("none");
            let text = |key: &str| body.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
            let items = body.get("items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
            match kind {
                "none" => Ok(BodySpec::None),
                "json" => Ok(BodySpec::Json { content: text("content") }),
                "raw" => Ok(BodySpec::Raw { content: text("content"), content_type: text("contentType") }),
                "formUrlEncoded" | "form-urlencoded" => {
                    Ok(BodySpec::FormUrlEncoded { items: key_values_from(items) })
                }
                "formData" | "form-data" => Ok(BodySpec::FormData { items: form_parts_from(items) }),
                "binary" => Ok(BodySpec::Binary {
                    data: text("data"),
                    file_name: text("fileName"),
                    content_type: text("contentType"),
                }),
                "graphql" => Ok(BodySpec::GraphQL { query: text("query"), variables: text("variables") }),
                other => Err(format!("未知的请求体类型: {other}")),
            }
        }
        Some(_) => Err("请求体必须是 JSON 对象".into()),
    }
}

// ---- Path variables (`:name` / `{name}` in the URL path only) ------------

fn is_path_name_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte == b'$'
}

fn is_path_name_cont(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || byte == b'-'
}

fn apply_path_variables(url: &str, variables: &BTreeMap<String, String>) -> String {
    let bytes = url.as_bytes();
    let mut end = bytes.len();
    for marker in *b"?#" {
        if let Some(index) = bytes.iter().position(|byte| *byte == marker)
            && index < end {
                end = index;
            }
    }
    let mut start = 0;
    if let Some(scheme) = url.find("://") {
        let authority_start = scheme + 3;
        start = match url[authority_start..end.max(authority_start)].find('/') {
            Some(offset) if authority_start + offset < end => authority_start + offset,
            _ => end,
        };
    }
    if start >= end || !url.is_char_boundary(start) || !url.is_char_boundary(end) {
        return url.to_string();
    }
    // Mask `{{...}}` templates with NULs (same byte length) so single-brace
    // `{name}` placeholders stay visible while template braces do not.
    let mut masked = bytes.to_vec();
    let mut cursor = 0;
    while let Some(open) = url[cursor..].find("{{") {
        let open = cursor + open;
        let Some(close) = url[open + 2..].find("}}") else { break };
        let close = open + 2 + close;
        let inner = &url[open + 2..close];
        if !inner.is_empty() && !inner.contains('{') && !inner.contains('}') {
            for byte in masked.iter_mut().take(close + 2).skip(open) {
                *byte = 0;
            }
        }
        cursor = close + 2;
    }
    let mut matches: Vec<(usize, usize, String)> = Vec::new();
    let mut index = start;
    while index < end {
        match masked[index] {
            b':' => {
                if index + 1 < end && is_path_name_start(masked[index + 1]) {
                    let mut name_end = index + 1;
                    while name_end < end && is_path_name_cont(masked[name_end]) {
                        name_end += 1;
                    }
                    matches.push((index, name_end, url[index + 1..name_end].to_string()));
                    index = name_end;
                    continue;
                }
            }
            b'{' if index + 1 < end && is_path_name_start(masked[index + 1]) => {
                let mut name_end = index + 1;
                while name_end < end && is_path_name_cont(masked[name_end]) {
                    name_end += 1;
                }
                if name_end < end && masked[name_end] == b'}' {
                    matches.push((index, name_end + 1, url[index + 1..name_end].to_string()));
                    index = name_end + 1;
                    continue;
                }
            }
            _ => {}
        }
        index += 1;
    }
    if matches.is_empty() {
        return url.to_string();
    }
    let mut out = String::with_capacity(url.len());
    let mut cursor = 0;
    for (from, to, key) in matches {
        out.push_str(&url[cursor..from]);
        match variables.get(&key) {
            Some(value) if !value.is_empty() => out.push_str(value),
            _ => out.push_str(&url[from..to]),
        }
        cursor = to;
    }
    out.push_str(&url[cursor..]);
    out
}

// ---- SOAP projection (mirrors `src/lib/wireSpec.ts::soapProjection`) ------

struct SoapProjected {
    headers: Vec<Value>,
    body: reqora_core::models::BodySpec,
}

fn escape_xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

fn soap_namespace(version: &str) -> &'static str {
    if version == "1.2" { "http://www.w3.org/2003/05/soap-envelope" } else { "http://schemas.xmlsoap.org/soap/envelope/" }
}

fn build_wsse_header(username: &str, password: &str) -> String {
    format!(
        "<wsse:Security xmlns:wsse=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd\" xmlns:wsu=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd\"><wsse:UsernameToken><wsse:Username>{}</wsse:Username><wsse:Password Type=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-username-token-profile-1.0#PasswordText\">{}</wsse:Password></wsse:UsernameToken></wsse:Security>",
        escape_xml(username),
        escape_xml(password)
    )
}

fn build_soap_envelope(
    version: &str,
    operation: &str,
    namespace: &str,
    body_xml: Option<&str>,
    header_xml: Option<&str>,
) -> String {
    let env_ns = soap_namespace(version);
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str(&format!("<soap:Envelope xmlns:soap=\"{env_ns}\">\n"));
    if let Some(header) = header_xml.filter(|header| !header.trim().is_empty()) {
        out.push_str("  <soap:Header>\n");
        out.push_str(&format!("    {header}\n"));
        out.push_str("  </soap:Header>\n");
    }
    out.push_str("  <soap:Body>\n");
    if let Some(body) = body_xml.filter(|body| !body.trim().is_empty()) {
        let indented = body
            .split('\n')
            .map(|line| {
                let line = line.strip_suffix('\r').unwrap_or(line);
                format!("    {line}")
            })
            .collect::<Vec<_>>()
            .join("\n");
        out.push_str(&indented);
        out.push('\n');
    } else if !operation.is_empty() {
        let ns_attr = if namespace.is_empty() { String::new() } else { format!(" xmlns=\"{}\"", escape_xml(namespace)) };
        out.push_str(&format!("    <{operation}{ns_attr}/>\n"));
    }
    out.push_str("  </soap:Body>\n");
    out.push_str("</soap:Envelope>");
    out
}

fn soap_projection(draft: &Value) -> SoapProjected {
    let soap = draft.get("soap").and_then(Value::as_object);
    let soap_str = |key: &str| -> String {
        soap.and_then(|obj| obj.get(key)).and_then(Value::as_str).unwrap_or_default().to_string()
    };
    let version = if soap_str("version") == "1.2" { "1.2" } else { "1.1" };
    let raw_envelope = soap_str("envelope");
    let envelope = raw_envelope.trim().to_string();
    let ws_security = soap.and_then(|obj| obj.get("wsSecurity")).and_then(Value::as_bool).unwrap_or(false);
    let operation = soap_str("operation");
    let namespace = soap_str("namespace");
    let mut final_envelope = envelope.clone();
    if ws_security && !final_envelope.to_ascii_lowercase().contains("wsse:security") {
        let username = soap_str("username");
        let password = soap_str("password");
        let header_xml = build_wsse_header(&username, &password);
        if let Ok(body_re) = regex::Regex::new(r"(?i)<(?:\w+:)?Body\b[^>]*>([\s\S]*?)</(?:\w+:)?Body>") {
            let body_inner = body_re.captures(&envelope).map(|caps| caps[1].to_string());
            final_envelope = build_soap_envelope(version, &operation, &namespace, body_inner.as_deref(), Some(&header_xml));
        }
    }
    if final_envelope.is_empty() {
        final_envelope = build_soap_envelope(version, &operation, &namespace, None, None);
    }
    let mut headers: Vec<Value> = draft
        .get("headers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let action = soap_str("soapAction");
    let (header_key, header_value) = if version == "1.2" {
        ("Content-Type".to_string(), format!("application/soap+xml; charset=utf-8; action=\"{action}\""))
    } else {
        ("SOAPAction".to_string(), action)
    };
    let existing_index = headers.iter().position(|row| {
        row.get("key").and_then(Value::as_str)
            .is_some_and(|key| key.eq_ignore_ascii_case(&header_key))
    });
    match existing_index {
        Some(index) => {
            if let Some(row) = headers[index].as_object_mut() {
                let is_content_type = header_key == "Content-Type";
                let value_empty = row.get("value").and_then(Value::as_str).unwrap_or_default().trim().is_empty();
                if is_content_type || value_empty {
                    row.insert("value".into(), Value::String(header_value));
                }
                row.insert("enabled".into(), Value::Bool(true));
            }
        }
        None => headers.push(json!({ "key": header_key, "value": header_value, "enabled": true })),
    }
    let content_type = if version == "1.2" { "application/soap+xml; charset=utf-8" } else { "text/xml; charset=utf-8" };
    SoapProjected {
        headers,
        body: reqora_core::models::BodySpec::Raw {
            content: final_envelope,
            content_type: content_type.to_string(),
        },
    }
}

// ---------------------------------------------------------------------------
// Cancellation
// ---------------------------------------------------------------------------

/// One abort signal for a workspace-driven operation. Holding a scope-local
/// token avoids the stale-flag race where a `CancelSend` queued right after a
/// send was erased by the send starting later.
pub struct CancelToken {
    cancelled: AtomicBool,
    notify: Notify,
}

impl CancelToken {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { cancelled: AtomicBool::new(false), notify: Notify::new() })
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    async fn wait(&self) {
        let notified = self.notify.notified();
        if self.is_cancelled() {
            return;
        }
        notified.await;
    }
}

tokio::task_local! {
    static CURRENT_CANCEL: Arc<CancelToken>;
}

pub async fn with_cancel_scope<F: std::future::Future>(token: Arc<CancelToken>, future: F) -> F::Output {
    CURRENT_CANCEL.scope(token, future).await
}

fn send_cancel_token() -> Arc<CancelToken> {
    CURRENT_CANCEL
        .try_with(Arc::clone)
        .unwrap_or_else(|_| CancelToken::new())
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

pub(crate) fn wire_draft(spec: &crate::state::WireRequestSpec) -> Value {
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
    let method = spec.method.clone();
    let url = spec.url.clone();
    let token = send_cancel_token();
    if token.is_cancelled() {
        return error_response(&method, &url, "cancelled", "请求已取消");
    }
    let Ok(rt) = runtime() else {
        return error_response(&method, &url, "unavailable", "引擎运行时不可用");
    };
    tokio::select! {
        biased;
        _ = token.wait() => error_response(&method, &url, "cancelled", "请求已取消"),
        result = async {
            let outcome = rt.http.execute(spec, "gpui").await;
            if let Ok(mut store) = rt.http.cookies.lock() {
                store.retire_expired();
            }
            outcome
        } => match result {
            Ok(payload) => serde_json::to_value(payload).unwrap_or_else(|_| error_response(&method, &url, "serialize", "响应序列化失败")),
            Err(error) => error_response(&method, &url, error.code(), &ErrorPayload::new(&error, "gpui").message),
        },
    }
}

/// Web `shouldUseStream` (`src/lib/sse.ts`): `stream = "on"` forces streaming,
/// `"off"` forces buffered, and `"auto"` streams when the request advertises
/// `Accept: text/event-stream`, `"stream": true` in a JSON/raw body, or
/// `?stream=true` in the URL.
pub fn should_use_stream(draft: &Value) -> bool {
    match draft.get("stream").and_then(Value::as_str).unwrap_or("auto") {
        "on" => return true,
        "off" => return false,
        _ => {}
    }
    let accepts_event_stream = draft
        .get("headers")
        .and_then(Value::as_array)
        .is_some_and(|rows| {
            rows.iter().any(|row| {
                row.get("enabled").and_then(Value::as_bool).unwrap_or(true)
                    && row.get("key").or_else(|| row.get("name")).and_then(Value::as_str)
                        .is_some_and(|key| key.trim().eq_ignore_ascii_case("accept"))
                    && row.get("value").and_then(Value::as_str)
                        .is_some_and(|value| value.to_ascii_lowercase().contains("event-stream"))
            })
        });
    if accepts_event_stream {
        return true;
    }
    let body_type = draft.get("body").and_then(|body| body.get("type")).and_then(Value::as_str);
    let body_text = draft.get("body").and_then(|body| body.get("content")).and_then(Value::as_str).unwrap_or_default();
    if matches!(body_type, Some("json" | "raw")) && body_has_stream_true(body_text) {
        return true;
    }
    let url = draft.get("url").and_then(Value::as_str).unwrap_or_default().to_ascii_lowercase();
    url.split(['?', '&']).any(|part| part == "stream=true")
}

fn body_has_stream_true(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(pos) = rest.find("\"stream\"") {
        let after = rest[pos + "\"stream\"".len()..].trim_start();
        if let Some(after_colon) = after.strip_prefix(':')
            && after_colon.trim_start().starts_with("true")
        {
            return true;
        }
        rest = &rest[pos + "\"stream\"".len()..];
    }
    false
}

const STREAM_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_secs(1);
const STREAM_IDLE_TIMEOUT_SECS: u64 = 90;

fn meta_response_json(meta: &reqora_core::service::http::ResponseMeta) -> serde_json::Map<String, Value> {
    let mut map = serde_json::Map::new();
    map.insert("status".into(), json!(meta.status));
    map.insert("statusText".into(), json!(meta.status_text));
    map.insert("ok".into(), json!(meta.ok));
    map.insert("url".into(), json!(meta.url));
    map.insert("resolvedUrl".into(), json!(meta.resolved_url));
    map.insert("missingVariables".into(), json!(meta.missing_variables));
    map.insert("headers".into(), serde_json::to_value(&meta.headers).unwrap_or_else(|_| json!([])));
    map.insert("rawRequest".into(), json!(meta.raw_request));
    map.insert(
        "timings".into(),
        serde_json::to_value(meta.timings.finish(meta.ttfb_ms, meta.ttfb_ms, &meta.protocol, meta.https))
            .unwrap_or_else(|_| json!({})),
    );
    map
}

/// Open a streaming request and invoke `on_response` with a fresh response
/// snapshot each time headers or an SSE frame arrives, then return the final
/// response in the same shape as the buffered send.
pub async fn stream_spec_cancellable<F>(spec: RequestSpec, mut on_response: F) -> Value
where
    F: FnMut(Value),
{
    let method = spec.method.clone();
    let url = spec.url.clone();
    let token = send_cancel_token();
    if token.is_cancelled() {
        return error_response(&method, &url, "cancelled", "请求已取消");
    }
    let Ok(rt) = runtime() else {
        return error_response(&method, &url, "unavailable", "引擎运行时不可用");
    };
    let opened = tokio::select! {
        biased;
        _ = token.wait() => return error_response(&method, &url, "cancelled", "请求已取消"),
        result = rt.http.open_stream(spec) => result,
    };
    let opened = match opened {
        Ok(opened) => opened,
        Err(error) => {
            return error_response(&method, &url, error.code(), &ErrorPayload::new(&error, "gpui").message);
        }
    };
    let meta = opened.meta;
    let mut response = opened.response;

    if !meta.is_event_stream() && !reqora_core::service::sse::is_ndjson_content_type(&meta.content_type) {
        // Same contract as Tauri `stream_request`: a non-SSE answer falls back
        // to one buffered response on the already-open connection.
        let cap = rt.config.max_response_bytes.min(rt.config.inline_body_bytes) as u64;
        let mut bytes: Vec<u8> = Vec::new();
        let mut total: u64 = 0;
        loop {
            if token.is_cancelled() {
                return error_response(&method, &url, "cancelled", "请求已取消");
            }
            if total >= cap {
                break;
            }
            match tokio::select! {
                biased;
                _ = token.wait() => None,
                chunk = response.chunk() => chunk.ok().flatten(),
            } {
                Some(chunk) => {
                    total += chunk.len() as u64;
                    let room = cap.saturating_sub(bytes.len() as u64) as usize;
                    let take = room.min(chunk.len());
                    bytes.extend_from_slice(&chunk[..take]);
                    if total >= cap {
                        break;
                    }
                }
                None => {
                    if token.is_cancelled() {
                        return error_response(&method, &url, "cancelled", "请求已取消");
                    }
                    break;
                }
            }
        }
        return serde_json::to_value(rt.http.payload(&meta, &bytes, "gpui"))
            .unwrap_or_else(|_| error_response(&method, &url, "serialize", "响应序列化失败"));
    }

    let byte_limit = rt.config.max_response_bytes as u64;
    let ndjson = reqora_core::service::sse::is_ndjson_content_type(&meta.content_type);
    let mut parser = if ndjson {
        reqora_core::service::sse::SseParser::new_ndjson()
    } else {
        reqora_core::service::sse::SseParser::new()
    };
    let mut frames: Vec<Value> = Vec::new();
    let mut raw_chunks: Vec<u8> = Vec::new();
    let mut bytes: u64 = 0;
    let mut truncated = false;
    let mut cancelled = false;
    let mut idle_secs: u64 = 0;

    let base = meta_response_json(&meta);
    let build_response = |frames: &[Value],
                          raw_chunks: &[u8],
                          bytes: u64,
                          truncated: bool,
                          cancelled: bool,
                          streaming: bool,
                          finish_timings: bool| {
        let mut obj = base.clone();
        let elapsed_ms = meta.started.elapsed().as_millis() as u64;
        obj.insert("timeMs".into(), json!(elapsed_ms));
        obj.insert("size".into(), json!(bytes));
        obj.insert("body".into(), json!(String::from_utf8_lossy(raw_chunks)));
        obj.insert("bodyKind".into(), json!(if raw_chunks.is_empty() { "empty" } else { "text" }));
        obj.insert("sseFrames".into(), Value::Array(frames.to_vec()));
        obj.insert("sseStreaming".into(), json!(streaming));
        obj.insert("truncated".into(), json!(truncated));
        obj.insert("cancelled".into(), json!(cancelled));
        if finish_timings {
            obj.insert(
                "timings".into(),
                serde_json::to_value(meta.timings.finish(elapsed_ms, meta.ttfb_ms, &meta.protocol, meta.https))
                    .unwrap_or_else(|_| json!({})),
            );
        }
        obj.insert(
            "rawResponse".into(),
            json!(reqora_core::service::timing::wire_response(
                &meta.protocol,
                meta.status,
                &meta.status_text,
                &meta.headers,
                raw_chunks,
                false,
                truncated,
            )),
        );
        Value::Object(obj)
    };

    on_response(build_response(&frames, &raw_chunks, bytes, false, false, true, false));

    loop {
        if token.is_cancelled() {
            cancelled = true;
            break;
        }
        if bytes >= byte_limit || frames.len() as u64 >= reqora_core::service::sse::MAX_FRAMES {
            truncated = true;
            break;
        }
        let chunk_result = tokio::select! {
            biased;
            _ = token.wait() => {
                cancelled = true;
                break;
            }
            result = tokio::time::timeout(STREAM_POLL_INTERVAL, response.chunk()) => result,
        };
        match chunk_result {
            Err(_) => {
                idle_secs += STREAM_POLL_INTERVAL.as_secs();
                if idle_secs >= STREAM_IDLE_TIMEOUT_SECS {
                    truncated = true;
                    break;
                }
                continue;
            }
            Ok(Ok(Some(chunk))) => {
                idle_secs = 0;
                bytes += chunk.len() as u64;
                if (raw_chunks.len() as u64) < byte_limit {
                    raw_chunks.extend_from_slice(&chunk);
                }
                let arrived_at_ms = meta.started.elapsed().as_millis() as u64;
                let parsed = parser.push(&chunk, arrived_at_ms);
                let mut added = false;
                for frame in parsed {
                    if frames.len() as u64 >= reqora_core::service::sse::MAX_FRAMES {
                        truncated = true;
                        break;
                    }
                    frames.push(serde_json::to_value(frame).unwrap_or_else(|_| json!({})));
                    added = true;
                }
                if added {
                    on_response(build_response(&frames, &raw_chunks, bytes, false, false, true, false));
                }
                if truncated {
                    break;
                }
            }
            Ok(Ok(None)) => break,
            Ok(Err(_)) => break,
        }
    }

    if let Some(frame) = parser.finish(meta.started.elapsed().as_millis() as u64)
        && (frames.len() as u64) < reqora_core::service::sse::MAX_FRAMES
    {
        frames.push(serde_json::to_value(frame).unwrap_or_else(|_| json!({})));
    }
    truncated |= parser.truncated;
    let final_response = build_response(&frames, &raw_chunks, bytes, truncated, cancelled, false, true);
    on_response(final_response.clone());
    final_response
}

/// Send a wire spec with cancellation support. Used by the serial workspace.
pub async fn send_wire_cancellable(spec: &crate::state::WireRequestSpec, settings: &Value) -> Value {
    send_wire_cancellable_with_variables(spec, settings, &BTreeMap::new()).await
}

/// Send a wire spec with an explicit variable map (environment variables).
pub async fn send_wire_cancellable_with_variables(
    spec: &crate::state::WireRequestSpec,
    settings: &Value,
    variables: &BTreeMap<String, String>,
) -> Value {
    // A wire spec already carries its resolved transport options; map them
    // onto the settings view the single wire builder reads.
    let mut effective = settings.clone();
    let Some(obj) = effective.as_object_mut() else {
        return error_response(&spec.method, &spec.url, "invalid_input", "设置必须是 JSON 对象");
    };
    if let Some(value) = spec.timeout_secs { obj.insert("timeoutSecs".into(), json!(value)); }
    if let Some(value) = spec.follow_redirects { obj.insert("followRedirects".into(), json!(value)); }
    if let Some(value) = spec.verify_tls { obj.insert("verifyTls".into(), json!(value)); }
    if let Some(value) = &spec.proxy_url { obj.insert("proxyUrl".into(), json!(value)); }
    if let Some(value) = spec.use_cookies { obj.insert("manageCookies".into(), json!(value)); }
    let draft = wire_draft(spec);
    send_draft_cancellable_with_variables(&draft, &effective, variables).await
}

/// Send the active draft (protocol aware) with cancellation support.
pub async fn send_draft_cancellable(draft: &Value, settings: &Value) -> Value {
    let variables = draft_variables(draft);
    send_draft_cancellable_with_variables(draft, settings, &variables).await
}

/// Send the active draft with the workspace's resolved variable map.
pub async fn send_draft_cancellable_with_variables(
    draft: &Value,
    settings: &Value,
    variables: &BTreeMap<String, String>,
) -> Value {
    let method = draft.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
    let url = draft.get("url").and_then(Value::as_str).unwrap_or_default().to_string();
    let spec = match spec_from_draft_with_variables(draft, settings, variables) {
        Ok(spec) => spec,
        Err(error) => return error_response(&method, &url, "invalid_input", &error),
    };
    send_spec_cancellable(spec, settings).await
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
    benchmark_run_with_variables(draft, settings, &draft_variables(draft), total, concurrency).await
}

pub async fn benchmark_run_with_variables(
    draft: &Value,
    settings: &Value,
    variables: &BTreeMap<String, String>,
    total: usize,
    concurrency: usize,
) -> Result<Value, String> {
    let spec = spec_from_draft_with_variables(draft, settings, variables)?;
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
    rt.ws.connect(session_id.clone(), spec, &rt.config).await.map_err(|error| safe_message(&error))?;
    Ok(json!({ "ok": true, "sessionId": session_id }))
}

pub async fn ws_send(session_id: &str, message: &str) -> Result<Value, String> {
    let rt = runtime()?;
    let at = rt.ws.send_text(session_id, message.to_string()).await.map_err(|error| safe_message(&error))?;
    Ok(json!({ "ok": true, "atMs": at }))
}

pub async fn ws_close(session_id: &str) -> Result<Value, String> {
    let rt = runtime()?;
    rt.ws.close(session_id).await.map_err(|error| safe_message(&error))?;
    Ok(json!({ "ok": true }))
}

pub async fn mqtt_op(payload: &Value) -> Result<Value, String> {
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default();
    let session_id = payload.get("sessionId").and_then(Value::as_str).unwrap_or("mqtt-main").to_string();
    let rt = runtime()?;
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

const MCP_STDIO_ALLOWLIST: &[&str] = &[
    "node", "npx", "bun", "bunx", "deno", "uv", "uvx", "python", "python3", "docker",
];
const MCP_MAX_ARGS: usize = 64;
const MCP_MAX_ARG_LEN: usize = 4096;
const MCP_MAX_TOOL_ARGS_BYTES: usize = 64 * 1024;
const MCP_BLOCKED_INLINE_FLAGS: &[&str] = &[
    "-e", "--eval", "-p", "--print", "-c", "--command", "eval",
    "-r", "--require", "--import", "--loader", "--experimental-loader",
];

/// Validate an MCP server configuration at the boundary before any process
/// can be spawned: stdio commands must be bare names on the allowlist, args
/// must be bounded plain strings without inline-exec flags, and HTTP URLs
/// must be http(s).
fn validate_mcp_server(config: &Value) -> Result<reqora_lib::service::mcp::McpServerConfig, String> {
    let mut parsed: reqora_lib::service::mcp::McpServerConfig =
        serde_json::from_value(config.clone()).map_err(|error| format!("MCP 配置无效: {error}"))?;
    parsed.name = parsed.name.trim().to_string();
    if parsed.name.is_empty() {
        return Err("MCP 服务器名称不能为空".into());
    }
    parsed.command = parsed.command.trim().to_string();
    parsed.url = parsed.url.trim().to_string();
    match parsed.transport.as_str() {
        "stdio" => {
            let command = parsed.command.trim();
            if command.is_empty() {
                return Err("stdio 传输必须指定命令".into());
            }
            if command.chars().any(|ch| matches!(ch, '/' | '\\') || ch.is_whitespace() || ch.is_control()) {
                return Err(format!("MCP stdio 命令必须是白名单中的可执行名，不接受路径或空白: {command}"));
            }
            if !MCP_STDIO_ALLOWLIST.contains(&command) {
                return Err(format!("MCP stdio 命令不在白名单中: {command}"));
            }
            if parsed.args.len() > MCP_MAX_ARGS {
                return Err(format!("MCP stdio 参数最多 {MCP_MAX_ARGS} 个"));
            }
            for arg in &parsed.args {
                if arg.len() > MCP_MAX_ARG_LEN {
                    return Err("MCP stdio 参数过长".into());
                }
                if arg.chars().any(|ch| matches!(ch, '\0' | '\n' | '\r')) {
                    return Err("MCP stdio 参数包含非法控制字符".into());
                }
                if MCP_BLOCKED_INLINE_FLAGS.contains(&arg.as_str()) {
                    return Err(format!("MCP stdio 参数不允许内联执行标志: {arg}"));
                }
            }
        }
        "http" => {
            let url = parsed.url.trim();
            if url.is_empty() {
                return Err("HTTP 传输必须填写 URL".into());
            }
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return Err("MCP HTTP URL 必须以 http:// 或 https:// 开头".into());
            }
        }
        other => return Err(format!("不支持的传输类型：{other}")),
    }
    if parsed.env.len() > 64 {
        return Err("MCP 环境变量最多 64 项".into());
    }
    for (key, value) in &parsed.env {
        if key.trim().is_empty()
            || key.contains('=')
            || key.chars().any(|ch| matches!(ch, '\0' | '\n' | '\r'))
        {
            return Err("MCP 环境变量名无效".into());
        }
        if value.contains('\0') {
            return Err("MCP 环境变量值包含非法字符".into());
        }
    }
    if parsed.headers.len() > 64 {
        return Err("MCP 请求头最多 64 项".into());
    }
    for (key, value) in &parsed.headers {
        if key.trim().is_empty() || key.chars().any(|ch| matches!(ch, '\0' | '\n' | '\r' | ':')) {
            return Err("MCP 请求头名无效".into());
        }
        if value.chars().any(|ch| matches!(ch, '\0' | '\n' | '\r')) {
            return Err("MCP 请求头值包含非法换行".into());
        }
    }
    Ok(parsed)
}

fn validate_mcp_call_args(args: &Value) -> Result<(), String> {
    if !args.is_object() {
        return Err("MCP 工具参数必须是 JSON 对象".into());
    }
    let size = serde_json::to_vec(args)
        .map_err(|error| format!("MCP 工具参数无效: {error}"))?
        .len();
    if size > MCP_MAX_TOOL_ARGS_BYTES {
        return Err(format!("MCP 工具参数过大（最多 {MCP_MAX_TOOL_ARGS_BYTES} 字节）"));
    }
    Ok(())
}

/// Validate and return the canonical MCP server config JSON (no process is
/// spawned). Workspace persistence calls this before saving a server entry.
pub fn normalize_mcp_server(config: &Value) -> Result<Value, String> {
    let parsed = validate_mcp_server(config)?;
    serde_json::to_value(parsed).map_err(|error| error.to_string())
}

/// MCP connect/call using `reqora-lib::service::mcp` (stdio/http, no shell).
pub async fn mcp_connect(config: &Value) -> Result<Value, String> {
    let parsed = validate_mcp_server(config)?;
    let result = runtime()?.mcp.connect(&parsed).await?;
    serde_json::to_value(result).map_err(|error| error.to_string())
}

pub async fn mcp_call(name: &str, tool: &str, args: Value) -> Result<Value, String> {
    if name.trim().is_empty() {
        return Err("MCP 服务名不能为空".into());
    }
    if tool.trim().is_empty() {
        return Err("MCP 工具名不能为空".into());
    }
    validate_mcp_call_args(&args)?;
    let result = runtime()?.mcp.call(name, tool, args).await?;
    serde_json::to_value(result).map_err(|error| error.to_string())
}

pub async fn mcp_disconnect(name: &str) -> bool {
    match runtime() {
        Ok(rt) => rt.mcp.disconnect(name).await,
        Err(_) => false,
    }
}

const GRPC_MAX_FILES: usize = 64;
const GRPC_MAX_PROTO_BYTES: usize = 1024 * 1024;
const GRPC_MAX_HEADERS: usize = 64;
const GRPC_MAX_MESSAGE_BYTES: usize = 1024 * 1024;
const GRPC_MAX_EVENTS: usize = 400;

fn parse_grpc_headers(value: Option<&Value>) -> Result<BTreeMap<String, String>, String> {
    let mut headers = BTreeMap::new();
    match value {
        None | Some(Value::Null) => {}
        Some(Value::Object(map)) => {
            for (key, raw) in map {
                let Some(text) = raw.as_str() else {
                    return Err(format!("gRPC metadata 值必须是字符串: {key}"));
                };
                headers.insert(key.clone(), text.to_string());
            }
        }
        Some(Value::Array(rows)) => {
            for row in rows {
                let key = row.get("key").and_then(Value::as_str).unwrap_or_default().trim().to_string();
                let text = row.get("value").and_then(Value::as_str).unwrap_or_default().to_string();
                if key.is_empty() {
                    continue;
                }
                headers.insert(key, text);
            }
        }
        Some(_) => return Err("gRPC metadata 必须是对象或键值行数组".into()),
    }
    if headers.len() > GRPC_MAX_HEADERS {
        return Err(format!("gRPC metadata 最多 {GRPC_MAX_HEADERS} 项"));
    }
    for (key, value) in &headers {
        if key.is_empty()
            || key.chars().any(|ch| ch.is_ascii_control() || ch == ' ')
            || !key.is_ascii()
        {
            return Err(format!("gRPC metadata 键无效: {key}"));
        }
        if value.chars().any(|ch| matches!(ch, '\0' | '\n' | '\r')) {
            return Err("gRPC metadata 值包含非法换行".into());
        }
    }
    Ok(headers)
}

fn parse_ca_pem(value: Option<&Value>) -> Result<Option<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.trim().is_empty() => Ok(None),
        Some(Value::String(text)) => {
            if text.len() > 256 * 1024 {
                return Err("gRPC CA PEM 过大（最多 256 KiB）".into());
            }
            Ok(Some(text.clone()))
        }
        Some(_) => Err("gRPC caPem 必须是字符串".into()),
    }
}

fn grpc_file_refs(raw: &Value) -> Result<Vec<reqora_lib::service::grpc::GrpcFileRef>, String> {
    let items: Vec<&Value> = match raw {
        Value::Array(items) => items.iter().collect(),
        Value::String(_) | Value::Object(_) => vec![raw],
        Value::Null => Vec::new(),
        _ => return Err("files 必须是 .proto 路径数组".into()),
    };
    if items.is_empty() {
        return Err("请至少填写一个 .proto 文件路径".into());
    }
    if items.len() > GRPC_MAX_FILES {
        return Err(format!("一次最多编译 {GRPC_MAX_FILES} 个 .proto 文件"));
    }
    let mut refs = Vec::new();
    for item in items {
        let (path, name) = match item {
            Value::String(path) => (path.trim().to_string(), String::new()),
            Value::Object(_) => (
                item.get("path").and_then(Value::as_str).unwrap_or_default().trim().to_string(),
                item.get("name").and_then(Value::as_str).unwrap_or_default().trim().to_string(),
            ),
            _ => return Err("files 项必须是路径字符串或 {path,name} 对象".into()),
        };
        if path.is_empty() {
            return Err(".proto 文件路径不能为空".into());
        }
        if path.len() > 1024 || path.chars().any(|ch| ch.is_control()) {
            return Err("proto 文件路径无效".into());
        }
        if std::path::Path::new(&path).extension().and_then(|ext| ext.to_str()) != Some("proto") {
            return Err(format!("仅支持 .proto 文件: {path}"));
        }
        let canonical = std::fs::canonicalize(&path)
            .map_err(|error| format!("无法读取 proto 文件 {path}: {error}"))?;
        let metadata = std::fs::metadata(&canonical)
            .map_err(|error| format!("无法读取 proto 文件 {path}: {error}"))?;
        if !metadata.is_file() {
            return Err(format!("proto 路径不是文件: {path}"));
        }
        if metadata.len() as usize > GRPC_MAX_PROTO_BYTES {
            return Err(format!("proto 文件过大（最多 1 MiB）: {path}"));
        }
        let content = std::fs::read_to_string(&canonical)
            .map_err(|error| format!("无法读取 proto 文件 {path}: {error}"))?;
        let name = if name.is_empty() {
            canonical.file_name().and_then(|value| value.to_str()).unwrap_or("file.proto").to_string()
        } else {
            name
        };
        refs.push(reqora_lib::service::grpc::GrpcFileRef {
            name,
            path: canonical.display().to_string(),
            content,
        });
    }
    Ok(refs)
}

/// Compile local `.proto` files into a descriptor pool for later invoke/stream calls.
pub async fn grpc_compile(payload: &Value) -> Result<Value, String> {
    let raw = payload.get("files").cloned().unwrap_or(Value::Null);
    let files = grpc_file_refs(&raw)?;
    let manager = runtime()?.grpc.clone();
    let schema = tokio::task::spawn_blocking(move || manager.compile(&files))
        .await
        .map_err(|error| format!("gRPC 编译任务失败：{error}"))??;
    serde_json::to_value(schema).map_err(|error| error.to_string())
}

/// gRPC server reflection with metadata and TLS options.
pub async fn grpc_reflect(payload: &Value) -> Result<Value, String> {
    let address = payload.get("address").and_then(Value::as_str).unwrap_or_default().trim();
    if address.is_empty() {
        return Err("gRPC 地址不能为空".into());
    }
    let headers = parse_grpc_headers(payload.get("headers"))?;
    let timeout_ms = payload.get("timeoutMs").and_then(Value::as_u64).or(Some(10_000));
    let verify_tls = payload.get("verifyTls").and_then(Value::as_bool);
    let ca_pem = parse_ca_pem(payload.get("caPem"))?;
    let tls = reqora_lib::service::tls::TlsOptions {
        verify_tls: verify_tls.unwrap_or(true),
        ca_pem,
    };
    let result = runtime()?.grpc.reflect(address, &headers, timeout_ms, &tls).await?;
    serde_json::to_value(result).map_err(|e| e.to_string())
}

pub async fn grpc_invoke(spec: &Value) -> Result<Value, String> {
    let mut normalized = spec.clone();
    if let Some(obj) = normalized.as_object_mut() {
        let headers = parse_grpc_headers(spec.get("headers"))?;
        obj.insert("headers".into(), json!(headers));
    }
    let parsed: reqora_lib::service::grpc::GrpcInvokeSpec =
        serde_json::from_value(normalized).map_err(|e| format!("gRPC 调用参数无效: {e}"))?;
    let result = runtime()?.grpc.invoke(parsed).await?;
    serde_json::to_value(result).map_err(|e| e.to_string())
}

fn push_grpc_event(events: &Arc<Mutex<Vec<Value>>>, value: Value) {
    if let Ok(mut guard) = events.lock() {
        if guard.len() >= GRPC_MAX_EVENTS {
            let drop_count = guard.len() + 1 - GRPC_MAX_EVENTS;
            guard.drain(..drop_count);
        }
        guard.push(value);
    }
}

/// Open a client/server/bidi streaming call. Timeline frames are buffered in
/// `drain_grpc_events` and folded into the workspace stream state.
pub async fn grpc_stream_start(payload: &Value) -> Result<Value, String> {
    let session_id = payload.get("sessionId").and_then(Value::as_str).unwrap_or("grpc-stream").trim().to_string();
    if session_id.is_empty() {
        return Err("gRPC 流式会话 ID 不能为空".into());
    }
    let mut normalized = payload.clone();
    if let Some(obj) = normalized.as_object_mut() {
        let headers = parse_grpc_headers(payload.get("headers"))?;
        obj.insert("headers".into(), json!(headers));
    }
    let parsed: reqora_lib::service::grpc::GrpcStreamSpec =
        serde_json::from_value(normalized).map_err(|e| format!("gRPC 流式参数无效: {e}"))?;
    let rt = runtime()?;
    let events = rt.grpc_events.clone();
    let channel: Channel<reqora_lib::service::grpc::GrpcStreamMessage> = Channel::new(move |body: InvokeResponseBody| {
        let text = match body {
            InvokeResponseBody::Json(text) => text,
            InvokeResponseBody::Raw(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        };
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            push_grpc_event(&events, value);
        }
        Ok(())
    });
    rt.grpc_streams.start(&rt.grpc, session_id.clone(), parsed, channel).await?;
    Ok(json!({ "ok": true, "sessionId": session_id }))
}

pub async fn grpc_stream_send(payload: &Value) -> Result<Value, String> {
    let session_id = payload.get("sessionId").and_then(Value::as_str).unwrap_or("grpc-stream");
    let message = match payload.get("message") {
        Some(Value::String(text)) => text.clone(),
        Some(other) if !other.is_null() => serde_json::to_string(other).map_err(|e| e.to_string())?,
        _ => payload.get("messageJson").and_then(Value::as_str).unwrap_or_default().to_string(),
    };
    if message.len() > GRPC_MAX_MESSAGE_BYTES {
        return Err("gRPC 流消息过大（最多 1 MiB）".into());
    }
    if message.trim().is_empty() {
        return Err("gRPC 流消息不能为空".into());
    }
    runtime()?.grpc_streams.send(session_id, &message).await?;
    Ok(json!({ "ok": true }))
}

pub async fn grpc_stream_close(session_id: &str) -> Result<Value, String> {
    runtime()?.grpc_streams.close(session_id).await?;
    Ok(json!({ "ok": true }))
}

pub async fn grpc_stream_cancel(session_id: &str) -> Result<Value, String> {
    runtime()?.grpc_streams.cancel(session_id).await?;
    Ok(json!({ "ok": true }))
}

pub fn drain_grpc_events() -> Vec<Value> {
    let Ok(rt) = runtime() else { return Vec::new() };
    match rt.grpc_events.lock() {
        Ok(mut guard) => std::mem::take(&mut *guard),
        Err(_) => Vec::new(),
    }
}

/// TCP debug using `reqora-lib::service::tcp`.
pub async fn tcp_debug(spec: &Value) -> Result<Value, String> {
    let mut normalized = spec.clone();
    if let Some(obj) = normalized.as_object_mut() {
        obj.remove("op");
        obj.remove("sessionId");
    }
    let parsed: reqora_lib::service::tcp::TcpDebugSpec =
        serde_json::from_value(normalized).map_err(|e| format!("TCP 参数无效: {e}"))?;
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
        "status": "ready",
        "logLevel": format!("{:?}", r.config.log_level),
        "dataDirectory": r.registry.project_dir().map(|p| p.display().to_string()).unwrap_or_default(),
        "workspacePath": r.registry.project_dir().map(|p| p.display().to_string()).unwrap_or_default(),
        "dataRoot": r.registry.info().map(|info| info.data_root).unwrap_or_default(),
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

fn serialize_cookies(store: &CookieStore) -> Result<Value, String> {
    let cookies = store.list();
    serde_json::to_value(&cookies).map_err(|error| format!("Cookie 序列化失败: {error}"))
}

pub fn cookie_clear() {
    if let Ok(rt) = runtime()
        && let Ok(mut store) = rt.http.cookies.lock() {
            store.clear_all();
            let read_result = rt.store.read().map(|guard| guard.save_cookies(&[]));
            match read_result {
                Err(_) => eprintln!("Cookie 清除失败: 工作区存储锁不可用"),
                Ok(Err(error)) => eprintln!("Cookie 清除失败: {error}"),
                Ok(Ok(())) => {}
            }
        }
}

pub fn cookie_set(payload: &Value) -> Result<Value, String> {
    let rt = runtime()?;
    let cookie = StoredCookie {
        domain: payload
            .get("domain")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        host_only: payload
            .get("hostOnly")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        path: payload
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("/")
            .to_string(),
        name: payload
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        value: payload
            .get("value")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        secure: payload
            .get("secure")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        expires_at_ms: payload.get("expiresAtMs").and_then(Value::as_u64),
    };
    let mut store = rt
        .http
        .cookies
        .lock()
        .map_err(|_| "Cookie 罐当前不可用".to_string())?;
    store
        .upsert(cookie)
        .map_err(|error| safe_message(&error))?;
    let value = serialize_cookies(&store)?;
    rt.store
        .read()
        .map_err(|_| "工作区存储锁不可用".to_string())?
        .save_cookies(value.as_array().cloned().unwrap_or_default().as_slice())
        .map_err(|error| format!("Cookie 持久化失败: {error}"))?;
    Ok(value)
}

pub fn cookie_remove(payload: &Value) -> Result<Value, String> {
    let rt = runtime()?;
    let domain = payload
        .get("domain")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let path = payload
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or("/");
    let name = payload
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if name.trim().is_empty() {
        return Err("删除 Cookie 需要名称".into());
    }
    let mut store = rt
        .http
        .cookies
        .lock()
        .map_err(|_| "Cookie 罐当前不可用".to_string())?;
    store.remove(domain, path, name);
    let value = serialize_cookies(&store)?;
    rt.store
        .read()
        .map_err(|_| "工作区存储锁不可用".to_string())?
        .save_cookies(value.as_array().cloned().unwrap_or_default().as_slice())
        .map_err(|error| format!("Cookie 持久化失败: {error}"))?;
    Ok(value)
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
/// Final egress gate: mirrors Web `exportFormats.ts` `egressText` so no caller
/// can write unredacted credentials to disk.
pub fn save_export(file_name: &str, content: &str) -> Result<String, String> {
    let dir = app_data_dir()?.join("exports");
    write_export_file(&dir, file_name, content)
}

/// Sandboxed, redacted export write. Kept separate from `app_data_dir` so the
/// egress gate (free-text redaction + filename sanitizing) is testable without
/// booting the runtime.
fn write_export_file(dir: &std::path::Path, file_name: &str, content: &str) -> Result<String, String> {
    let content = crate::redact::redact_free_text(content);
    let safe: String = file_name
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
        .collect();
    let safe = safe.trim_matches('.').to_string();
    if safe.is_empty() {
        return Err("导出文件名不合法".into());
    }
    std::fs::create_dir_all(dir).map_err(|error| format!("创建导出目录失败: {error}"))?;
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

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok();
                match hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                    Some(byte) => {
                        out.push(byte);
                        index += 3;
                    }
                    None => {
                        out.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_string())
}

fn curl_has_header(headers: &[Value], name: &str) -> bool {
    headers.iter().any(|row| {
        row.get("key").and_then(Value::as_str)
            .is_some_and(|key| key.eq_ignore_ascii_case(name))
    })
}

fn curl_header_value<'a>(headers: &'a [Value], name: &str) -> Option<&'a str> {
    headers.iter().find_map(|row| {
        let key = row.get("key").and_then(Value::as_str)?;
        key.eq_ignore_ascii_case(name).then(|| row.get("value").and_then(Value::as_str).unwrap_or_default())
    })
}

/// Parse a cURL command into a draft (no shell execution, no file access).
pub fn parse_curl(text: &str) -> Result<Value, String> {
    let trimmed = text.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !(lower == "curl" || lower.starts_with("curl ") || lower.starts_with("curl\t") || lower.starts_with("curl\n")) {
        return Err("仅支持以 curl 开头的命令文本".into());
    }
    let tokens = shell_words(trimmed);
    if tokens.first().map(|token| !token.eq_ignore_ascii_case("curl")).unwrap_or(true) {
        return Err("仅支持以 curl 开头的命令文本".into());
    }
    let mut method: Option<String> = None;
    let mut url = String::new();
    let mut headers: Vec<Value> = Vec::new();
    let mut data_parts: Vec<String> = Vec::new();
    let mut form_fields: Vec<Value> = Vec::new();
    let mut user: Option<(String, String)> = None;
    let mut json_mode = false;
    let mut get_mode = false;
    let mut head_mode = false;
    let mut insecure = false;
    let mut follow_redirects = false;
    let mut proxy_url: Option<String> = None;
    let mut timeout_secs: Option<u64> = None;
    let mut http_version: Option<String> = None;
    let mut index = 1;
    while index < tokens.len() {
        let raw = tokens[index].as_str();
        let (flag, inline): (&str, Option<&str>) = if raw.starts_with("--") {
            match raw.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (raw, None),
            }
        } else {
            (raw, None)
        };
        let next_value = |index: &mut usize| -> Result<String, String> {
            if let Some(value) = inline {
                return Ok(value.to_string());
            }
            *index += 1;
            tokens.get(*index).cloned().ok_or_else(|| format!("cURL 选项 {flag} 缺少参数"))
        };
        match flag {
            "-X" | "--request" => {
                let value = next_value(&mut index)?;
                let upper = value.trim().to_ascii_uppercase();
                if upper.is_empty() || !upper.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.')) {
                    return Err(format!("cURL 请求方法不合法: {value}"));
                }
                method = Some(upper);
            }
            "--url" => {
                let value = next_value(&mut index)?;
                if !url.is_empty() {
                    return Err("cURL 命令包含多个 URL".into());
                }
                url = value;
            }
            "-H" | "--header" => {
                let value = next_value(&mut index)?;
                let (key, header_value) = value.split_once(':')
                    .ok_or_else(|| format!("cURL 请求头缺少冒号分隔: {value}"))?;
                let key = key.trim();
                if key.is_empty() || key.contains(['\r', '\n']) || header_value.contains(['\r', '\n']) {
                    return Err("cURL 请求头包含非法字符".into());
                }
                headers.push(json!({
                    "id": format!("h{}", headers.len()), "key": key,
                    "value": header_value.trim(), "enabled": true,
                }));
            }
            "-d" | "--data" | "--data-raw" | "--data-binary" | "--data-ascii" | "--data-urlencode" => {
                let value = next_value(&mut index)?;
                if value.starts_with('@') {
                    return Err("cURL 导入不会读取本地文件（@file）".into());
                }
                data_parts.push(value);
            }
            "--json" => {
                let value = next_value(&mut index)?;
                if value.starts_with('@') {
                    return Err("cURL 导入不会读取本地文件（@file）".into());
                }
                json_mode = true;
                data_parts.push(value);
            }
            "-F" | "--form" | "--form-string" => {
                let value = next_value(&mut index)?;
                let (key, field_value) = value.split_once('=')
                    .ok_or_else(|| format!("cURL 表单字段缺少 '=': {value}"))?;
                let key = key.trim().trim_end_matches(";type").trim();
                if key.is_empty() {
                    return Err("cURL 表单字段名不能为空".into());
                }
                if flag != "--form-string" && field_value.starts_with('@') {
                    return Err("cURL 导入不会读取本地文件（-F @file）".into());
                }
                form_fields.push(json!({
                    "id": format!("f{}", form_fields.len()), "key": key,
                    "value": field_value, "type": "text", "enabled": true,
                }));
            }
            "-u" | "--user" => {
                let value = next_value(&mut index)?;
                let (username, password) = value.split_once(':').unwrap_or((value.as_str(), ""));
                user = Some((username.to_string(), password.to_string()));
            }
            "-A" | "--user-agent" => {
                let value = next_value(&mut index)?;
                if !curl_has_header(&headers, "User-Agent") {
                    headers.push(json!({ "id": format!("h{}", headers.len()), "key": "User-Agent", "value": value, "enabled": true }));
                }
            }
            "-e" | "--referer" => {
                let value = next_value(&mut index)?;
                if !curl_has_header(&headers, "Referer") {
                    headers.push(json!({ "id": format!("h{}", headers.len()), "key": "Referer", "value": value, "enabled": true }));
                }
            }
            "-b" | "--cookie" => {
                let value = next_value(&mut index)?;
                if !curl_has_header(&headers, "Cookie") {
                    headers.push(json!({ "id": format!("h{}", headers.len()), "key": "Cookie", "value": value, "enabled": true }));
                }
            }
            "-x" | "--proxy" => {
                proxy_url = Some(next_value(&mut index)?);
            }
            "-m" | "--max-time" | "--connect-timeout" => {
                let value = next_value(&mut index)?;
                if let Ok(secs) = value.trim().parse::<f64>() {
                    timeout_secs = Some(secs.ceil().clamp(1.0, 300.0) as u64);
                } else {
                    return Err(format!("cURL 超时时间不合法: {value}"));
                }
            }
            "-G" | "--get" => get_mode = true,
            "-I" | "--head" => head_mode = true,
            "-k" | "--insecure" => insecure = true,
            "-L" | "--location" => follow_redirects = true,
            "--http1.0" | "--http1.1" => http_version = Some("http1".into()),
            "--http2" | "--http2-prior-knowledge" => http_version = Some("http2".into()),
            "--http3" | "--http3-only" => http_version = Some("http3".into()),
            "-s" | "--silent" | "-S" | "--show-error" | "-v" | "--verbose"
            | "-i" | "--include" | "-f" | "--fail" | "--fail-with-body" | "--compressed"
            | "-g" | "--globoff" | "--no-progress-meter" | "--location-trusted" => {}
            "-c" | "--cookie-jar" | "-o" | "--output" | "-D" | "--dump-header" | "-w" | "--write-out"
            | "--interface" | "--cacert" | "--capath" | "--cert" | "--key" | "--resolve" | "--retry" => {
                let _ = next_value(&mut index)?;
            }
            other if other.starts_with('-') => {
                return Err(format!("不支持的 cURL 选项: {other}"));
            }
            other => {
                if url.is_empty() {
                    url = other.to_string();
                } else {
                    return Err("cURL 命令包含多个 URL".into());
                }
            }
        }
        index += 1;
    }
    if url.trim().is_empty() {
        return Err("cURL 命令缺少 URL".into());
    }
    let mut url = url.trim().to_string();
    let scheme = url.to_ascii_lowercase();
    if !(scheme.starts_with("http://") || scheme.starts_with("https://")) {
        return Err("cURL URL 必须使用 http 或 https 协议".into());
    }
    if !data_parts.is_empty() && !form_fields.is_empty() {
        return Err("cURL 命令不能同时使用 -d 与 -F".into());
    }
    if json_mode && !curl_has_header(&headers, "Content-Type") {
        headers.push(json!({ "id": format!("h{}", headers.len()), "key": "Content-Type", "value": "application/json", "enabled": true }));
    }
    if json_mode && !curl_has_header(&headers, "Accept") {
        headers.push(json!({ "id": format!("h{}", headers.len()), "key": "Accept", "value": "application/json", "enabled": true }));
    }
    if get_mode && !data_parts.is_empty() {
        let query = data_parts.join("&");
        let joiner = if url.contains('?') { '&' } else { '?' };
        url = format!("{url}{joiner}{query}");
        data_parts.clear();
    }
    let content_type = curl_header_value(&headers, "Content-Type").unwrap_or_default().to_string();
    let body = if !form_fields.is_empty() {
        json!({ "type": "formData", "items": form_fields })
    } else if !data_parts.is_empty() {
        let joined = data_parts.join("&");
        if json_mode || content_type.to_ascii_lowercase().contains("json") {
            json!({ "type": "json", "content": joined })
        } else if content_type.to_ascii_lowercase().contains("application/x-www-form-urlencoded") {
            let items: Vec<Value> = joined.split('&').enumerate().map(|(ix, pair)| {
                let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
                json!({
                    "id": format!("f-{ix}"), "key": percent_decode(key),
                    "value": percent_decode(value), "enabled": true,
                })
            }).collect();
            json!({ "type": "formUrlEncoded", "items": items })
        } else {
            let fallback = if content_type.is_empty() { "text/plain" } else { content_type.as_str() };
            json!({ "type": "raw", "content": joined, "contentType": fallback })
        }
    } else {
        json!({ "type": "none" })
    };
    let default_method = if head_mode { "HEAD" } else if !data_parts.is_empty() || !form_fields.is_empty() || json_mode { "POST" } else { "GET" };
    let method = method.unwrap_or_else(|| default_method.to_string());
    let auth = match user {
        Some((username, password)) => json!({ "type": "basic", "username": username, "password": password }),
        None => json!({ "type": "none" }),
    };
    let mut draft = json!({
        "id": "", "name": "导入的 cURL 请求", "method": method, "url": url,
        "headers": headers, "query": [], "body": body, "auth": auth,
    });
    if let Some(obj) = draft.as_object_mut() {
        if insecure { obj.insert("verifyTls".into(), json!(false)); }
        if follow_redirects { obj.insert("followRedirects".into(), json!(true)); }
        if let Some(proxy) = proxy_url { obj.insert("proxyUrl".into(), json!(proxy)); }
        if let Some(secs) = timeout_secs { obj.insert("timeoutSecs".into(), json!(secs)); }
        if let Some(version) = http_version { obj.insert("httpVersion".into(), json!(version)); }
    }
    Ok(draft)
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

fn import_slug(name: &str) -> String {
    let slug: String = name.chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch.to_ascii_lowercase() } else { '-' })
        .collect();
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() { "collection".into() } else { slug.chars().take(40).collect() }
}

fn postman_auth(auth: Option<&Value>) -> Value {
    let Some(auth) = auth.and_then(Value::as_object) else { return json!({ "type": "none" }); };
    let kind = auth.get("type").and_then(Value::as_str).unwrap_or("none");
    let field = |name: &str| -> String {
        let value = auth.get(kind).and_then(Value::as_array)
            .and_then(|entries| entries.iter().find(|entry| entry.get("key").and_then(Value::as_str) == Some(name)))
            .and_then(|entry| entry.get("value")).cloned();
        value.map(|value| match value {
            Value::String(text) => text,
            Value::Null => String::new(),
            other => other.to_string(),
        }).unwrap_or_default()
    };
    match kind {
        "bearer" => json!({ "type": "bearer", "token": field("token") }),
        "basic" => json!({ "type": "basic", "username": field("username"), "password": field("password") }),
        "apikey" => json!({
            "type": "apiKey", "key": field("key"), "value": field("value"),
            "location": if field("in").eq_ignore_ascii_case("query") { "query" } else { "header" },
        }),
        "inherit" => json!({ "type": "inherit" }),
        _ => json!({ "type": "none" }),
    }
}

fn postman_body(req: &Value) -> Value {
    let Some(body) = req.get("body").and_then(Value::as_object) else { return json!({ "type": "none" }); };
    let disabled = |row: &Value| row.get("disabled").and_then(Value::as_bool).unwrap_or(false);
    match body.get("mode").and_then(Value::as_str).unwrap_or("none") {
        "raw" => {
            let content = body.get("raw").and_then(Value::as_str).unwrap_or_default().to_string();
            let language = body.get("options").and_then(|o| o.get("raw"))
                .and_then(|r| r.get("language")).and_then(Value::as_str).unwrap_or_default();
            if language.eq_ignore_ascii_case("json") {
                json!({ "type": "json", "content": content })
            } else {
                let content_type = match language.to_ascii_lowercase().as_str() {
                    "xml" => "application/xml",
                    "html" => "text/html",
                    "javascript" => "application/javascript",
                    "text" => "text/plain",
                    _ => "text/plain",
                };
                json!({ "type": "raw", "content": content, "contentType": content_type })
            }
        }
        "urlencoded" => {
            let items: Vec<Value> = body.get("urlencoded").and_then(Value::as_array).into_iter().flatten()
                .filter(|row| !disabled(row))
                .enumerate()
                .map(|(ix, row)| json!({
                    "id": format!("b-{ix}"),
                    "key": row.get("key").and_then(Value::as_str).unwrap_or_default(),
                    "value": row.get("value").and_then(Value::as_str).unwrap_or_default(),
                    "enabled": true,
                }))
                .collect();
            json!({ "type": "formUrlEncoded", "items": items })
        }
        "formdata" => {
            let items: Vec<Value> = body.get("formdata").and_then(Value::as_array).into_iter().flatten()
                .filter(|row| !disabled(row))
                .enumerate()
                .map(|(ix, row)| {
                    let is_file = row.get("type").and_then(Value::as_str) == Some("file");
                    let value = row.get("src").or_else(|| row.get("value")).and_then(Value::as_str).unwrap_or_default();
                    json!({
                        "id": format!("b-{ix}"),
                        "key": row.get("key").and_then(Value::as_str).unwrap_or_default(),
                        "value": value, "type": if is_file { "file" } else { "text" },
                        "fileName": if is_file { std::path::Path::new(value).file_name().and_then(|n| n.to_str()).unwrap_or_default() } else { "" },
                        "contentType": row.get("contentType").and_then(Value::as_str).unwrap_or_default(),
                        "enabled": true,
                    })
                })
                .collect();
            json!({ "type": "formData", "items": items })
        }
        "graphql" => {
            let graphql = body.get("graphql").and_then(Value::as_object);
            let query = graphql.and_then(|g| g.get("query")).and_then(Value::as_str).unwrap_or_default().to_string();
            let variables = match graphql.and_then(|g| g.get("variables")) {
                Some(Value::String(text)) => text.clone(),
                Some(Value::Null) | None => String::new(),
                Some(other) => serde_json::to_string(other).unwrap_or_default(),
            };
            json!({ "type": "graphql", "query": query, "variables": variables })
        }
        "file" => json!({ "type": "binary", "data": "", "fileName": "", "contentType": "" }),
        _ => json!({ "type": "none" }),
    }
}

fn postman_url(url: Option<&Value>) -> (String, Vec<Value>, Vec<Value>) {
    let Some(url) = url else { return (String::new(), Vec::new(), Vec::new()); };
    if let Some(text) = url.as_str() {
        return (text.to_string(), Vec::new(), Vec::new());
    }
    let Some(obj) = url.as_object() else { return (String::new(), Vec::new(), Vec::new()); };
    let query: Vec<Value> = obj.get("query").and_then(Value::as_array).into_iter().flatten()
        .filter(|row| !row.get("disabled").and_then(Value::as_bool).unwrap_or(false))
        .enumerate()
        .map(|(ix, row)| json!({
            "id": format!("q-{ix}"),
            "key": row.get("key").and_then(Value::as_str).unwrap_or_default(),
            "value": row.get("value").and_then(Value::as_str).unwrap_or_default(),
            "enabled": true,
        }))
        .collect();
    let path_variables: Vec<Value> = obj.get("variable").and_then(Value::as_array).into_iter().flatten()
        .enumerate()
        .map(|(ix, row)| json!({
            "id": format!("pv-{ix}"),
            "key": row.get("key").and_then(Value::as_str).unwrap_or_default(),
            "value": row.get("value").and_then(Value::as_str).unwrap_or_default(),
            "enabled": true,
        }))
        .collect();
    let raw = obj.get("raw").and_then(Value::as_str).unwrap_or_default().to_string();
    let base = if !raw.is_empty() {
        if !query.is_empty() {
            raw.split('?').next().unwrap_or_default().to_string()
        } else {
            raw
        }
    } else {
        let protocol = obj.get("protocol").and_then(Value::as_str).unwrap_or("https");
        let host = obj.get("host").and_then(Value::as_array)
            .map(|parts| parts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("."))
            .unwrap_or_default();
        let path = obj.get("path").and_then(Value::as_array)
            .map(|parts| parts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("/"))
            .unwrap_or_default();
        if host.is_empty() { String::new() } else { format!("{protocol}://{host}/{path}") }
    };
    (base, query, path_variables)
}

fn postman_headers(req: &Value) -> Vec<Value> {
    let mut rows = Vec::new();
    match req.get("header") {
        Some(Value::Array(entries)) => {
            for entry in entries {
                if entry.get("disabled").and_then(Value::as_bool).unwrap_or(false) { continue; }
                let Some(key) = entry.get("key").and_then(Value::as_str).map(str::trim).filter(|key| !key.is_empty()) else { continue; };
                rows.push(json!({
                    "id": format!("h{}", rows.len()), "key": key,
                    "value": entry.get("value").and_then(Value::as_str).unwrap_or_default(),
                    "enabled": true,
                }));
            }
        }
        Some(Value::String(text)) => {
            for line in text.lines() {
                if let Some((key, value)) = line.split_once(':') {
                    let key = key.trim();
                    if !key.is_empty() {
                        rows.push(json!({ "id": format!("h{}", rows.len()), "key": key, "value": value.trim(), "enabled": true }));
                    }
                }
            }
        }
        _ => {}
    }
    rows
}

fn push_postman_items(items: &[Value], slug: &str, out: &mut Vec<Value>, counter: &mut usize) {
    for item in items {
        if let Some(children) = item.get("item").and_then(Value::as_array) {
            push_postman_items(children, slug, out, counter);
            continue;
        }
        let Some(req) = item.get("request") else { continue };
        let (method, url_value, headers) = if let Some(url_text) = req.as_str() {
            ("GET".to_string(), Some(Value::String(url_text.to_string())), Vec::new())
        } else {
            (
                req.get("method").and_then(Value::as_str).unwrap_or("GET").to_ascii_uppercase(),
                req.get("url").cloned(),
                postman_headers(req),
            )
        };
        if method.is_empty() || !method.chars().all(|ch| ch.is_ascii_alphanumeric()) { continue; }
        let (url, query, path_variables) = postman_url(url_value.as_ref());
        if url.trim().is_empty() { continue; }
        let name = item.get("name").and_then(Value::as_str).unwrap_or("导入的请求").to_string();
        let id = format!("imported-{slug}-{}", *counter);
        *counter += 1;
        let mut entry = json!({
            "id": id, "name": name, "method": method, "url": url,
            "headers": headers, "query": query, "body": postman_body(req),
            "auth": postman_auth(req.get("auth")),
        });
        if !path_variables.is_empty() {
            entry["pathVariables"] = Value::Array(path_variables);
        }
        out.push(entry);
    }
}

fn resolve_local_ref<'a>(root: &'a Value, value: &'a Value) -> &'a Value {
    let Some(reference) = value.get("$ref").and_then(Value::as_str) else { return value; };
    let Some(pointer) = reference.strip_prefix("#/") else { return value; };
    let mut current = root;
    for part in pointer.split('/') {
        let key = part.replace("~1", "/").replace("~0", "~");
        let Some(next) = current.get(&key) else { return value; };
        current = next;
    }
    current
}

fn parameter_value(param: &Value) -> String {
    if let Some(example) = param.get("example") {
        return match example {
            Value::String(text) => text.clone(),
            Value::Null => String::new(),
            other => other.to_string(),
        };
    }
    let schema = param.get("schema");
    for pointer in ["example", "default"] {
        if let Some(value) = schema.and_then(|schema| schema.get(pointer)).or_else(|| param.get(pointer)) {
            return match value {
                Value::String(text) => text.clone(),
                Value::Null => String::new(),
                other => other.to_string(),
            };
        }
    }
    param.get("enum").and_then(Value::as_array).and_then(|items| items.first()).map(|value| match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }).unwrap_or_default()
}

fn openapi_body(media: &Value, content_type: &str) -> Value {
    let example = media.get("example")
        .or_else(|| media.get("examples").and_then(Value::as_object).and_then(|examples| examples.values().next()).and_then(|ex| ex.get("value")))
        .or_else(|| media.get("schema").and_then(|schema| schema.get("example")))
        .or_else(|| media.get("schema").and_then(|schema| schema.get("default")));
    let content = match example {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => serde_json::to_string(other).unwrap_or_default(),
    };
    let lower = content_type.to_ascii_lowercase();
    if lower.contains("json") {
        json!({ "type": "json", "content": content })
    } else if lower.contains("x-www-form-urlencoded") {
        let items: Vec<Value> = media.get("schema").and_then(|schema| schema.get("properties")).and_then(Value::as_object)
            .map(|props| props.iter().enumerate().map(|(ix, (key, schema))| json!({
                "id": format!("b-{ix}"), "key": key,
                "value": schema.get("example").or_else(|| schema.get("default")).map(|v| match v { Value::String(t) => t.clone(), other => other.to_string() }).unwrap_or_default(),
                "enabled": true,
            })).collect())
            .unwrap_or_default();
        json!({ "type": "formUrlEncoded", "items": items })
    } else if lower.contains("multipart/form-data") {
        let items: Vec<Value> = media.get("schema").and_then(|schema| schema.get("properties")).and_then(Value::as_object)
            .map(|props| props.iter().enumerate().map(|(ix, (key, schema))| json!({
                "id": format!("b-{ix}"), "key": key,
                "value": schema.get("example").or_else(|| schema.get("default")).map(|v| match v { Value::String(t) => t.clone(), other => other.to_string() }).unwrap_or_default(),
                "type": if schema.get("format").and_then(Value::as_str) == Some("binary") { "file" } else { "text" },
                "enabled": true,
            })).collect())
            .unwrap_or_default();
        json!({ "type": "formData", "items": items })
    } else {
        json!({ "type": "raw", "content": content, "contentType": content_type })
    }
}

struct OpenApiImport<'a> {
    root: &'a Value,
    base: &'a str,
    path_params: &'a [Value],
    slug: &'a str,
    out: &'a mut Vec<Value>,
    counter: &'a mut usize,
}

fn push_openapi_operation(ctx: &mut OpenApiImport<'_>, path: &str, method: &str, operation: &Value) {
    let root = ctx.root;
    let base = ctx.base;
    let path_params = ctx.path_params;
    let mut headers = Vec::new();
    let mut query = Vec::new();
    let mut path_variables = Vec::new();
    let params: Vec<&Value> = path_params.iter().chain(
        operation.get("parameters").and_then(Value::as_array).into_iter().flatten()
    ).collect();
    for raw_param in &params {
        let param = resolve_local_ref(root, raw_param);
        let location = param.get("in").and_then(Value::as_str).unwrap_or_default();
        let key = param.get("name").and_then(Value::as_str).unwrap_or_default().trim();
        if key.is_empty() { continue; }
        let value = parameter_value(param);
        match location {
            "path" => path_variables.push(json!({ "id": format!("pv-{}", path_variables.len()), "key": key, "value": value, "enabled": true })),
            "query" => query.push(json!({ "id": format!("q-{}", query.len()), "key": key, "value": value, "enabled": true })),
            "header" => headers.push(json!({ "id": format!("h-{}", headers.len()), "key": key, "value": value, "enabled": true })),
            _ => {}
        }
    }
    let body = if let Some(request_body) = operation.get("requestBody") {
        let request_body = resolve_local_ref(root, request_body);
        let content = request_body.get("content").and_then(Value::as_object);
        match content.and_then(|map| map.iter().next()) {
            Some((content_type, media)) => openapi_body(media, content_type),
            None => json!({ "type": "none" }),
        }
    } else if let Some(swagger_body) = params.iter()
        .map(|raw| resolve_local_ref(root, raw))
        .find(|param| param.get("in").and_then(Value::as_str) == Some("body"))
    {
        let schema = swagger_body.get("schema");
        let example = schema.and_then(|schema| schema.get("example")).map(|v| match v {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        }).unwrap_or_default();
        if example.is_empty() { json!({ "type": "json", "content": "" }) } else { json!({ "type": "json", "content": example }) }
    } else {
        json!({ "type": "none" })
    };
    let url = format!("{}{}", base.trim_end_matches('/'), path);
    let name = operation.get("summary").and_then(Value::as_str)
        .or_else(|| operation.get("operationId").and_then(Value::as_str))
        .map(str::to_string)
        .unwrap_or_else(|| format!("{} {}", method.to_ascii_uppercase(), path));
    let id = format!("imported-{}-{}", ctx.slug, *ctx.counter);
    *ctx.counter += 1;
    let mut entry = json!({
        "id": id, "name": name, "method": method.to_ascii_uppercase(), "url": url,
        "headers": headers, "query": query, "body": body, "auth": { "type": "none" },
    });
    let schemes = root.get("components").and_then(|c| c.get("securitySchemes")).and_then(Value::as_object);
    let mut sec_warnings = Vec::new();
    let (auth, explicit) = crate::openapi_security::security_to_auth(
        operation.get("security").or_else(|| root.get("security")),
        schemes,
        &mut sec_warnings,
        &format!("{method} {path}"),
    );
    if explicit || operation.get("security").is_some() || root.get("security").is_some() {
        entry["auth"] = auth;
    }
    entry["openapiOperation"] = operation.clone();
    entry["openapiResponses"] = operation.get("responses").cloned().unwrap_or_else(|| json!({ "200": { "description": "OK" } }));
    if !path_variables.is_empty() { entry["pathVariables"] = Value::Array(path_variables); }
    if method.eq_ignore_ascii_case("get") || method.eq_ignore_ascii_case("head") {
        entry["body"] = json!({ "type": "none" });
    }
    ctx.out.push(entry);
}

/// Import a Postman collection or OpenAPI/Swagger JSON document into the
/// workspace snapshot. Invalid documents and unrecognized shapes fail loudly.
/// Parse a Postman collection or OpenAPI/Swagger document into the default
/// collection name and its normalized request rows. Shared by workspace import
/// and the import/export dialog preview so both use identical parsing.
pub(crate) fn parse_postman_or_openapi_root(root: &Value) -> Result<(String, Vec<Value>), String> {
    if !root.is_object() {
        return Err("导入 JSON 根节点必须是对象".into());
    }
    let name = root.get("info").and_then(|v| v.get("name")).and_then(Value::as_str)
        .or_else(|| root.get("info").and_then(|v| v.get("title")).and_then(Value::as_str))
        .unwrap_or("导入的集合").trim().to_string();
    let name = if name.is_empty() { "导入的集合".to_string() } else { name };
    let slug = import_slug(&name);
    let mut items = Vec::new();
    let mut counter = 0usize;
    if let Some(arr) = root.get("item").and_then(Value::as_array) {
        push_postman_items(arr, &slug, &mut items, &mut counter);
    } else if let Some(paths) = root.get("paths").and_then(Value::as_object)
        .filter(|_| root.get("openapi").is_some() || root.get("swagger").is_some())
    {
        let base = if let Some(server) = root.get("servers").and_then(Value::as_array)
            .and_then(|servers| servers.first())
            .and_then(|server| server.get("url")).and_then(Value::as_str)
        {
            server.to_string()
        } else if let Some(host) = root.get("host").and_then(Value::as_str).filter(|host| !host.trim().is_empty()) {
            let scheme = root.get("schemes").and_then(Value::as_array)
                .and_then(|schemes| schemes.first()).and_then(Value::as_str).unwrap_or("https");
            let base_path = root.get("basePath").and_then(Value::as_str).unwrap_or("");
            format!("{scheme}://{host}{base_path}")
        } else {
            String::new()
        };
        for (path, raw_item) in paths {
            let path_item = resolve_local_ref(root, raw_item);
            let path_level_params: Vec<Value> = path_item.get("parameters").and_then(Value::as_array).cloned().unwrap_or_default();
            let Some(map) = path_item.as_object() else { continue; };
            for (method, operation) in map {
                let lower = method.to_ascii_lowercase();
                if !["get", "put", "post", "delete", "options", "head", "patch", "trace"].contains(&lower.as_str()) {
                    continue;
                }
                let mut ctx = OpenApiImport {
                    root,
                    base: &base,
                    path_params: &path_level_params,
                    slug: &slug,
                    out: &mut items,
                    counter: &mut counter,
                };
                push_openapi_operation(&mut ctx, path, &lower, operation);
            }
        }
    }
    if items.is_empty() {
        return Err("未识别到 Postman/OpenAPI 请求条目".into());
    }
    Ok((name, items))
}

/// Import a Postman collection or OpenAPI/Swagger JSON document into the
/// workspace snapshot. Invalid documents and unrecognized shapes fail loudly.
pub fn import_collection_json(text: &str, snapshot: &Value) -> Result<Value, String> {
    let root: Value = serde_json::from_str(text).map_err(|error| format!("JSON 解析失败: {error}"))?;
    let (name, items) = parse_postman_or_openapi_root(&root)?;
    let slug = import_slug(&name);
    let mut next = snapshot.clone();
    let existing: Vec<String> = next.get("collections").and_then(Value::as_array)
        .map(|cols| cols.iter().filter_map(|col| col.get("id").and_then(Value::as_str).map(str::to_string)).collect())
        .unwrap_or_default();
    let mut collection_id = format!("col-{slug}");
    let mut suffix = 1usize;
    while existing.contains(&collection_id) {
        collection_id = format!("col-{slug}-{suffix}");
        suffix += 1;
    }
    let Some(cols) = next.as_object_mut().map(|obj| obj.entry("collections").or_insert_with(|| json!([]))) else {
        return Err("工作区快照格式无效，无法导入集合".into());
    };
    if !cols.is_array() {
        *cols = json!([]);
    }
    if let Some(arr) = cols.as_array_mut() {
        arr.push(json!({ "id": collection_id, "name": name, "items": items }));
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
    fn http_methods_survive_legacy_empty_soap_placeholder_but_real_soap_still_posts() {
        // Drafts written by the current GPUI default carry an empty SOAP
        // placeholder alongside HTTP requests; PUT must stay PUT.
        let legacy_http = json!({
            "id": "r1", "name": "update", "method": "PUT", "url": "https://example.test/item",
            "protocol": "http", "soap": { "soapAction": "", "envelope": "" }
        });
        let spec = spec_from_draft(&legacy_http, &json!({})).unwrap();
        assert_eq!(spec.method, "PUT");

        let post = json!({
            "id": "r2", "name": "create", "method": "POST", "url": "https://example.test/item",
            "protocol": "http"
        });
        assert_eq!(spec_from_draft(&post, &json!({})).unwrap().method, "POST");

        // Protocol `soap` always sends POST, even when the method field is GET.
        let protocol_soap = json!({
            "id": "r3", "name": "soap", "method": "GET", "url": "https://example.test/ws",
            "protocol": "soap", "soap": { "soapAction": "", "envelope": "" }
        });
        assert_eq!(spec_from_draft(&protocol_soap, &json!({})).unwrap().method, "POST");

        // A real SOAP config on an HTTP-protocol draft is still SOAP.
        let soap_config = json!({
            "id": "r4", "name": "soap", "method": "GET", "url": "https://example.test/ws",
            "protocol": "http", "soap": { "version": "1.2", "operation": "Ping", "soapAction": "urn:ping" }
        });
        assert_eq!(spec_from_draft(&soap_config, &json!({})).unwrap().method, "POST");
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

    fn key_value_json(row: &reqora_core::models::KeyValue) -> Value {
        json!({ "id": &row.id, "key": &row.key, "value": &row.value, "enabled": row.enabled })
    }

    fn form_part_json(row: &reqora_core::models::FormPart) -> Value {
        let mut obj = json!({ "id": &row.id, "key": &row.key, "value": &row.value, "enabled": row.enabled });
        if row.file { obj["file"] = json!(true); }
        if !row.file_name.is_empty() { obj["fileName"] = json!(&row.file_name); }
        if !row.content_type.is_empty() { obj["contentType"] = json!(&row.content_type); }
        obj
    }

    fn spec_to_wire_json(spec: &RequestSpec) -> Value {
        use reqora_core::models::BodySpec;
        let body = match &spec.body {
            BodySpec::None => json!({ "type": "none" }),
            BodySpec::Json { content } => json!({ "type": "json", "content": content }),
            BodySpec::Raw { content, content_type } => {
                json!({ "type": "raw", "content": content, "contentType": content_type })
            }
            BodySpec::FormUrlEncoded { items } => {
                json!({ "type": "formUrlEncoded", "items": items.iter().map(key_value_json).collect::<Vec<_>>() })
            }
            BodySpec::FormData { items } => {
                json!({ "type": "formData", "items": items.iter().map(form_part_json).collect::<Vec<_>>() })
            }
            BodySpec::Binary { data, file_name, content_type } => {
                json!({ "type": "binary", "data": data, "fileName": file_name, "contentType": content_type })
            }
            BodySpec::GraphQL { query, variables } => {
                json!({ "type": "graphql", "query": query, "variables": variables })
            }
        };
        let mut obj = json!({
            "id": spec.id, "name": spec.name, "method": spec.method, "url": spec.url,
            "headers": spec.headers.iter().map(key_value_json).collect::<Vec<_>>(),
            "query": spec.query.iter().map(key_value_json).collect::<Vec<_>>(),
            "body": body,
            "auth": serde_json::to_value(&spec.auth).unwrap_or(Value::Null),
            "variables": spec.variables,
        });
        if let Some(value) = spec.timeout_secs { obj["timeoutSecs"] = json!(value); }
        if let Some(value) = spec.follow_redirects { obj["followRedirects"] = json!(value); }
        if let Some(value) = spec.verify_tls { obj["verifyTls"] = json!(value); }
        if let Some(value) = &spec.proxy_url { obj["proxyUrl"] = json!(value); }
        if let Some(value) = spec.use_cookies { obj["useCookies"] = json!(value); }
        if let Some(value) = &spec.http_version { obj["httpVersion"] = json!(value); }
        obj
    }

    #[test]
    fn wire_spec_golden_vectors_match_typescript() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../test/fixtures/dual/wire-spec-vectors.json");
        let text = std::fs::read_to_string(path).expect("read wire-spec golden vectors");
        let doc: Value = serde_json::from_str(&text).expect("parse wire-spec golden vectors");
        let cases = doc.get("cases").and_then(Value::as_array).expect("cases[]");
        assert!(!cases.is_empty());
        for case in cases {
            let name = case.get("name").and_then(Value::as_str).unwrap_or("case");
            let draft = case.get("draft").expect("draft");
            let settings = case.get("settings").cloned().unwrap_or_else(|| json!({}));
            let variables: BTreeMap<String, String> = case.get("variables").and_then(Value::as_object)
                .map(|map| map.iter().map(|(key, value)| (key.clone(), wire_string(value))).collect())
                .unwrap_or_default();
            let expected = case.get("expected").expect("expected");
            let spec = spec_from_draft_with_variables(draft, &settings, &variables)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            let actual = spec_to_wire_json(&spec);
            assert_eq!(&actual, expected, "wire spec mismatch: {name}");
        }
    }

    #[test]
    fn wire_builder_rejects_unknown_body_and_auth_types() {
        let base = json!({ "id": "r1", "name": "x", "method": "GET", "url": "https://example.test" });
        let bad_body = json!({ "id": "r1", "method": "GET", "url": "https://example.test", "body": { "type": "yaml", "content": "a: 1" } });
        assert!(spec_from_draft(&bad_body, &json!({})).unwrap_err().contains("未知的请求体类型"));
        let bad_auth = json!({ "id": "r1", "method": "GET", "url": "https://example.test", "auth": { "type": "magic" } });
        assert!(spec_from_draft(&bad_auth, &json!({})).unwrap_err().contains("鉴权配置无效"));
        let legacy = json!({
            "id": "r1", "method": "POST", "url": "https://example.test",
            "body": { "type": "form-data", "items": [{ "id": "b1", "key": "f", "value": "v", "file": true, "fileName": "a.txt" }] },
        });
        let spec = spec_from_draft(&legacy, &json!({})).unwrap();
        assert!(matches!(spec.body, reqora_core::models::BodySpec::FormData { .. }));
        assert_eq!(spec.follow_redirects, None);
        assert_eq!(spec.http_version.as_deref(), Some("auto"));
        assert_eq!(spec.use_cookies, Some(true));
        assert!(spec_from_draft(&base, &json!({})).is_ok());
    }

    #[test]
    fn curl_parser_validates_options_and_maps_fields() {
        let draft = parse_curl("curl --url https://example.test/login -G -d 'q=a b' -d 'x=1' -u alice:s3cret -k -L").unwrap();
        assert_eq!(draft["method"], "GET");
        assert_eq!(draft["url"], "https://example.test/login?q=a b&x=1");
        assert_eq!(draft["auth"]["type"], "basic");
        assert_eq!(draft["auth"]["username"], "alice");
        assert_eq!(draft["auth"]["password"], "s3cret");
        assert_eq!(draft["verifyTls"], false);
        assert_eq!(draft["followRedirects"], true);
        assert!(parse_curl("curl https://example.test -H 'Broken'").unwrap_err().contains("冒号"));
        assert!(parse_curl("curl https://example.test --unknown-flag").unwrap_err().contains("不支持"));
        assert!(parse_curl("curl ftp://example.test/file").unwrap_err().contains("http"));
        assert!(parse_curl("curl https://example.test -d @/etc/passwd").unwrap_err().contains("不会读取本地文件"));
        assert!(parse_curl("curl -X 'GET@' https://example.test").unwrap_err().contains("请求方法不合法"));
        let form = parse_curl("curl https://example.test/upload -F 'name=value' -F 'file=content'").unwrap();
        assert_eq!(form["method"], "POST");
        assert_eq!(form["body"]["type"], "formData");
        assert_eq!(form["body"]["items"].as_array().map(Vec::len), Some(2));
        let json = parse_curl("curl https://example.test/api --json '{\"a\":1}'").unwrap();
        assert_eq!(json["body"]["type"], "json");
        assert!(json["headers"].as_array().unwrap().iter().any(|row| row["key"] == "Content-Type" && row["value"] == "application/json"));
        let urlencoded = parse_curl("curl https://example.test/form -H 'Content-Type: application/x-www-form-urlencoded' --data 'a=hello+world&b=%2F'").unwrap();
        assert_eq!(urlencoded["body"]["type"], "formUrlEncoded");
        assert_eq!(urlencoded["body"]["items"][0]["value"], "hello world");
        assert_eq!(urlencoded["body"]["items"][1]["value"], "/");
        assert_eq!(urlencoded["method"], "POST");
    }

    #[test]
    fn collection_import_handles_nested_postman_and_openapi_defects() {
        let snapshot = json!({ "collections": [] });
        let postman = json!({
            "info": { "name": "My API" },
            "item": [{
                "name": "Users",
                "item": [{
                    "name": "Create user",
                    "request": {
                        "method": "POST",
                        "header": [
                            { "key": "Content-Type", "value": "application/json" },
                            { "key": "X-Off", "value": "1", "disabled": true },
                        ],
                        "url": {
                            "raw": "https://api.example.test/users?role=admin",
                            "query": [
                                { "key": "role", "value": "admin" },
                                { "key": "off", "value": "x", "disabled": true },
                            ],
                            "variable": [{ "key": "tenant", "value": "acme" }],
                        },
                        "body": { "mode": "raw", "raw": "{\"name\":\"a\"}", "options": { "raw": { "language": "json" } } },
                        "auth": { "type": "bearer", "bearer": [{ "key": "token", "value": "t0k" }] },
                    },
                }],
            }],
        });
        let next = import_collection_json(&postman.to_string(), &snapshot).unwrap();
        let col = &next["collections"][0];
        assert_eq!(col["name"], "My API");
        let item = &col["items"][0];
        assert_eq!(item["name"], "Create user");
        assert_eq!(item["url"], "https://api.example.test/users");
        assert_eq!(item["query"].as_array().map(Vec::len), Some(1));
        assert_eq!(item["headers"].as_array().map(Vec::len), Some(1));
        assert_eq!(item["body"]["type"], "json");
        assert_eq!(item["body"]["content"], "{\"name\":\"a\"}");
        assert_eq!(item["auth"]["type"], "bearer");
        assert_eq!(item["auth"]["token"], "t0k");
        assert_eq!(item["pathVariables"][0]["key"], "tenant");

        let openapi = json!({
            "openapi": "3.1.0",
            "info": { "title": "Orders" },
            "servers": [{ "url": "https://orders.example.test/v1" }],
            "paths": {
                "/orders/{orderId}": {
                    "parameters": [{ "name": "orderId", "in": "path", "required": true, "schema": { "type": "string", "example": "o-1" } }],
                    "get": {
                        "summary": "Get order",
                        "parameters": [{ "name": "expand", "in": "query", "schema": { "type": "string", "default": "items" } }],
                    },
                    "post": {
                        "operationId": "createOrder",
                        "requestBody": { "content": { "application/json": { "schema": { "type": "object", "example": { "x": 1 } } } } },
                    },
                },
            },
        });
        let next = import_collection_json(&openapi.to_string(), &snapshot).unwrap();
        let col = &next["collections"][0];
        assert_eq!(col["name"], "Orders");
        assert_eq!(col["items"].as_array().map(Vec::len), Some(2));
        let get = col["items"].as_array().unwrap().iter().find(|item| item["method"] == "GET").unwrap();
        assert_eq!(get["url"], "https://orders.example.test/v1/orders/{orderId}");
        assert_eq!(get["pathVariables"][0]["value"], "o-1");
        assert_eq!(get["query"][0]["value"], "items");
        let post = col["items"].as_array().unwrap().iter().find(|item| item["method"] == "POST").unwrap();
        assert_eq!(post["body"]["type"], "json");
        assert_eq!(post["body"]["content"], "{\"x\":1}");
        assert!(import_collection_json("not json", &snapshot).is_err());
        assert!(import_collection_json("{}", &snapshot).is_err());
    }

    #[test]
    fn mcp_stdio_allowlist_and_argument_validation_fail_closed() {
        let allowed = validate_mcp_server(&json!({
            "name": "local", "transport": "stdio", "command": "npx",
            "args": ["-y", "@modelcontextprotocol/server-filesystem", "/tmp"],
        })).expect("allowlisted command");
        assert_eq!(allowed.command, "npx");
        assert!(validate_mcp_server(&json!({
            "name": "node-server", "transport": "stdio", "command": "node", "args": ["server.js"],
        })).is_ok());

        for bad in [
            json!({"name": "a", "transport": "stdio", "command": ""}),
            json!({"name": "a", "transport": "stdio", "command": "sh"}),
            json!({"name": "a", "transport": "stdio", "command": "/usr/bin/node"}),
            json!({"name": "a", "transport": "stdio", "command": "node --eval"}),
            json!({"name": "a", "transport": "stdio", "command": "node", "args": ["-e", "1"]}),
            json!({"name": "a", "transport": "stdio", "command": "python3", "args": ["-c", "1"]}),
            json!({"name": "a", "transport": "stdio", "command": "node", "args": ["bad\narg"]}),
            json!({"name": "a", "transport": "stdio", "command": "node", "env": {"A=B": "1"}}),
            json!({"name": "a", "transport": "http", "url": "ftp://example.test/mcp"}),
            json!({"name": "a", "transport": "http", "url": ""}),
            json!({"name": "a", "transport": "carrier-pigeon"}),
            json!({"name": "a", "transport": "http", "url": "https://example.test/mcp", "headers": {"X-Test": "bad\r\nvalue"}}),
        ] {
            assert!(validate_mcp_server(&bad).is_err(), "must reject {bad}");
        }
        assert!(validate_mcp_server(&json!({
            "name": "remote", "transport": "http", "url": "https://example.test/mcp",
            "headers": {"Authorization": "Bearer token"},
        })).is_ok());

        assert!(validate_mcp_call_args(&json!({"text": "hi"})).is_ok());
        assert!(validate_mcp_call_args(&json!(["array"])).is_err());
        assert!(validate_mcp_call_args(&Value::Null).is_err());
        let oversized = json!({ "text": "x".repeat(MCP_MAX_TOOL_ARGS_BYTES + 1) });
        assert!(validate_mcp_call_args(&oversized).is_err());
    }

    #[test]
    fn normalize_mcp_server_and_grpc_input_validators_cover_boundaries() {
        let http = normalize_mcp_server(&json!({
            "name": " remote ", "transport": "http", "url": " https://example.test/mcp ",
            "headers": {"X-Test": "ok"},
        })).expect("remote config");
        assert_eq!(http["name"], "remote");
        assert_eq!(http["url"], "https://example.test/mcp");
        assert_eq!(http["headers"]["X-Test"], "ok");

        let stdio = normalize_mcp_server(&json!({
            "name": "local", "transport": "stdio", "command": " npx ",
            "args": ["-y", "server-pkg"], "env": {"A": "1"},
        })).expect("stdio config");
        assert_eq!(stdio["command"], "npx");
        assert_eq!(stdio["args"], json!(["-y", "server-pkg"]));
        assert_eq!(stdio["env"]["A"], "1");

        assert!(normalize_mcp_server(&json!({"name": "  ", "transport": "stdio", "command": "npx"})).is_err());
        assert!(normalize_mcp_server(&json!({"name": "x", "transport": "http", "url": "   "})).is_err());
        assert!(normalize_mcp_server(&json!({"name": "x", "transport": "stdio", "command": "npx", "args": ["-e", "1"]})).is_err());

        let headers = parse_grpc_headers(Some(&json!([
            {"key": "x-token", "value": "abc"}, {"key": "  ", "value": "skipped"},
        ]))).expect("header rows");
        assert_eq!(headers.get("x-token").map(String::as_str), Some("abc"));
        assert_eq!(headers.len(), 1);
        assert!(parse_grpc_headers(Some(&json!({"bad key": "x"}))).is_err());
        assert!(parse_grpc_headers(Some(&json!({"x": "line\r\n"}))).is_err());
        assert!(parse_grpc_headers(Some(&json!({"x": 1}))).is_err());
        assert!(parse_grpc_headers(Some(&json!("not-object"))).is_err());
        assert!(parse_grpc_headers(Some(&Value::Null)).expect("null headers").is_empty());

        assert_eq!(parse_ca_pem(Some(&json!("   "))).expect("blank CA"), None);
        assert!(parse_ca_pem(Some(&json!("a".repeat(256 * 1024 + 1)))).is_err());
        assert!(parse_ca_pem(Some(&json!(7))).is_err());
        assert!(parse_ca_pem(None).expect("missing CA").is_none());

        assert!(grpc_file_refs(&json!([])).is_err());
        assert!(grpc_file_refs(&json!(["notes.txt"])).is_err());
        let too_many = Value::Array((0..65).map(|index| json!(format!("f{index}.proto"))).collect());
        assert!(grpc_file_refs(&too_many).unwrap_err().contains("64"));
    }

    #[test]
    fn websocket_bridge_rejects_invalid_url_before_connecting() {
        let session = format!("ws-invalid-{}", std::process::id());
        let result = block_on(ws_connect(&json!({ "url": "http://127.0.0.1:1/ws", "sessionId": session })));
        assert!(result.is_err(), "non-ws scheme must be rejected");
        assert!(result.unwrap_err().contains("仅支持 ws:// 或 wss://"));
        assert!(block_on(ws_send(&session, "hello")).is_err(), "no session must be registered");
    }

    #[test]
    fn export_write_gate_redacts_credentials_and_sanitizes_name() {
        let dir = std::env::temp_dir().join(format!("reqora-gpui-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let written = super::write_export_file(
            &dir,
            "../secret-export.json",
            "Authorization: Bearer abcdefghijklmnop ?token=abc123&page=2 password=supersecret",
        ).expect("export write");
        let written_path = std::path::Path::new(&written);
        assert_eq!(written_path.parent(), Some(dir.as_path()), "traversal stripped, path stays inside dir: {written}");
        assert!(!written.contains(".."), "no parent-directory traversal: {written}");
        let body = std::fs::read_to_string(&written).expect("export body");
        assert!(!body.contains("abcdefghijklmnop"), "bearer token redacted: {body}");
        assert!(!body.contains("abc123"), "query token redacted: {body}");
        assert!(!body.contains("supersecret"), "password assignment redacted: {body}");
        assert!(body.contains("page=2"), "non-secret params preserved: {body}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn malformed_snapshot_does_not_panic_on_import_or_git_sync_save() {
        let postman = json!({
            "info": { "name": "Demo" },
            "item": [{ "name": "Get", "request": { "method": "GET", "url": "https://api.test/x" } }]
        });
        let err = import_collection_json(&postman.to_string(), &json!(42)).unwrap_err();
        assert!(err.contains("快照"), "unexpected error: {err}");
    }

    #[test]
    fn sanitize_error_redacts_free_text_credentials() {
        let message = super::sanitize_error("send failed: https://api.test/x?token=abc123 Authorization: Bearer abcdefghijklmnop");
        assert!(!message.contains("abc123"), "query token redacted: {message}");
        assert!(!message.contains("abcdefghijklmnop"), "authorization redacted: {message}");
    }

}
