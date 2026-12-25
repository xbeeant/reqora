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
use serde_json::Value;
use std::sync::{Arc, Mutex, OnceLock};

/// Lazy single instance of the desktop service stack. The store opens the
/// active local project's SQLite database on first use; vault encryption and
/// redaction rules are identical to the Tauri shell.
static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();

struct Runtime {
    http: HttpService,
    store: WorkspaceStore,
}

fn runtime() -> Result<&'static Runtime, String> {
    RUNTIME.get_or_init(|| {
        let config = Config::from_env().map_err(|error| format!("配置无效: {error}"))?;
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
        Ok(Runtime { http, store })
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
