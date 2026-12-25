//! Bridge to the authoritative desktop services and request engine.
//!
//! The UI talks only in `Intent`s; this module delegates to `reqora-desktop`'s
//! storage/history/protocol services and to `reqora_core::HttpService`, which
//! is the single sending chain shared by desktop, CLI and MCP. No second HTTP
//! implementation exists here.

use reqora_core::config::Config;
use reqora_core::error::ErrorPayload;
use reqora_core::models::RequestSpec;
use reqora_core::service::cookies::CookieStore;
use reqora_core::service::http::HttpService;
use reqora_lib::paths::app_data_dir;
use reqora_lib::projects::ProjectRegistry;
use reqora_lib::service::vault::Vault;
use reqora_lib::storage::WorkspaceStore;
use std::collections::BTreeMap;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, OnceLock};

/// Lazy single instance of the desktop service stack. The store opens the
/// active local project's SQLite database on first use; vault encryption and
/// redaction rules are identical to the Tauri shell.
static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();

struct Runtime {
    http: HttpService,
    store: WorkspaceStore,
    config: Config,
    mcp: reqora_lib::service::mcp::McpManager,
    grpc: Arc<reqora_lib::service::grpc::GrpcManager>,
    mock: reqora_core::service::mock::MockHandle,
}

fn runtime() -> Result<&'static Runtime, String> {
    RUNTIME.get_or_init(|| {
        let config = Config::from_env().map_err(|error| format!("配置无效: {error}"))?;
        let runtime_config = config.clone();
        let data_dir = app_data_dir().map_err(|error| format!("数据目录不可用: {error}"))?;
        let registry = ProjectRegistry::new(data_dir.clone())
            .map_err(|error| format!("项目注册表不可用: {error}"))?;
        let project_dir = registry.project_dir()
            .map_err(|error| format!("项目目录不可用: {error}"))?;
        let vault = Vault::open_or_create(&data_dir.join("vault.key"))
            .map_err(|error| format!("保险库不可用: {error}"))?;
        let store = WorkspaceStore::new(&config, project_dir, vault)
            .map_err(|error| format!("工作区存储不可用: {error}"))?;
        let http = HttpService {
            config,
            cookies: Arc::new(Mutex::new(CookieStore::default())),
        };
        let mcp = reqora_lib::service::mcp::McpManager::default();
        let grpc = Arc::new(reqora_lib::service::grpc::GrpcManager::default());
        let mock = Arc::new(Mutex::new(reqora_core::service::mock::MockRuntime::default()));
        Ok(Runtime { http, store, config: runtime_config, mcp, grpc, mock })
    }).as_ref().map_err(Clone::clone)
}

pub fn load_workspace() -> Result<Value, String> {
    runtime()?.store.load().map_err(|error| error.to_string())
}

pub fn save_workspace(snapshot: &Value) -> Result<(), String> {
    runtime()?.store.save(snapshot).map_err(|error| error.to_string())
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
    let body = serde_json::from_value(obj.get("body").cloned().unwrap_or(Value::Null))
        .map_err(|error| format!("invalid body: {error}"))?;
    let auth = serde_json::from_value(obj.get("auth").cloned().unwrap_or(Value::Null))
        .map_err(|error| format!("invalid auth: {error}"))?;
    let num = |key: &str| -> Option<u64> {
        settings.get(key).and_then(Value::as_u64).or_else(|| obj.get(key).and_then(Value::as_u64))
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
        follow_redirects: settings.get("followRedirects").and_then(Value::as_bool),
        verify_tls: settings.get("verifyTls").and_then(Value::as_bool),
        proxy_url: settings.get("proxyUrl").and_then(Value::as_str).map(str::to_string),
        use_cookies: Some(obj.get("useCookies").and_then(Value::as_bool).unwrap_or(true)),
        http_version: obj.get("httpVersion").and_then(Value::as_str)
            .or_else(|| settings.get("httpVersion").and_then(Value::as_str))
            .map(str::to_string),
    })
}

/// Send through `reqora-core::HttpService` on a Tokio runtime, mapping errors
/// through the shared `ErrorPayload` so UI errors carry no internal details.
pub async fn send_request_async(spec: &crate::state::WireRequestSpec, settings: &Value) -> Option<Value> {
    let draft = serde_json::json!({
        "id": spec.id, "name": spec.name, "method": spec.method, "url": spec.url,
        "headers": spec.headers, "query": spec.query, "body": spec.body,
        "auth": spec.auth, "variables": spec.variables,
        "timeoutSecs": spec.timeout_secs, "followRedirects": spec.follow_redirects,
        "verifyTls": spec.verify_tls, "proxyUrl": spec.proxy_url,
        "useCookies": spec.use_cookies, "httpVersion": spec.http_version,
    });
    let spec = spec_from_draft(&draft, settings).ok()?;
    let result = runtime().ok()?.http.execute(spec, "gpui").await;
    match result {
        Ok(payload) => serde_json::to_value(payload).ok(),
        Err(error) => Some(serde_json::to_value(ErrorPayload::new(&error, "gpui")).unwrap_or_default()),
    }
}

pub fn send_request(spec: &crate::state::WireRequestSpec, settings: &Value) -> Option<Value> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all().build().ok()?;
    let _guard = rt.enter();
    smol::block_on(send_request_async(spec, settings))
}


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

/// Local mock server using `reqora-core::service::mock` (loopback only).
pub async fn mock_start(port: u16, rules: Vec<reqora_core::service::mock::MockRule>) -> Result<Value, String> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let _guard = rt.enter();
    let handle = runtime()?.mock.clone();
    let result = reqora_core::service::mock::start(&handle, port, rules).await.map_err(|e| e.to_string())?;
    serde_json::to_value(result).map_err(|e| e.to_string())
}

pub async fn mock_stop() {
    let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
    let _guard = rt.enter();
    if let Ok(runtime) = runtime() {
        let handle = runtime.mock.clone();
        reqora_core::service::mock::stop(&handle).await;
    }
}

/// Runtime configuration snapshot from `reqora-core::config::Config`.
pub fn runtime_config() -> Value {
    runtime().map(|r| serde_json::json!({
        "requestTimeoutSecs": r.config.request_timeout_secs,
        "maxResponseBytes": r.config.max_response_bytes,
        "maxWorkspaceBytes": r.config.max_workspace_bytes,
        "logLevel": format!("{:?}", r.config.log_level),
    })).unwrap_or_default()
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

fn shell_words(input: &str) -> Vec<String> {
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
}
