//! Bridge to the authoritative request engine.
//!
//! A `RequestDraft` is projected into `reqora_core::models::RequestSpec` via
//! the same shape as `src/lib/wireSpec.ts` (the single TS construction site),
//! then handed to `reqora_core::service::http::HttpService` — the only sending
//! chain for desktop, CLI and MCP. No second HTTP implementation exists here.

use reqora_core::config::Config;
use reqora_core::models::{KeyValue, RequestSpec, Variables};
use reqora_core::service::cookies::CookieStore;
use reqora_core::service::http::HttpService;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub struct Engine {
    pub http: HttpService,
    config: Config,
}

impl Engine {
    pub fn new(config: Config) -> Self {
        Self {
            http: HttpService {
                config: config.clone(),
                cookies: Arc::new(Mutex::new(CookieStore::default())),
            },
            config,
        }
    }

    pub fn config(&self) -> &Config { &self.config }

    /// Convert the native UI draft into the wire `RequestSpec`. `{{...}}`
    /// placeholders remain untouched for Rust's single-pass template resolver.
    pub fn spec_from_draft(draft: &Value, settings: &Value) -> Result<RequestSpec, String> {
        let obj = draft.as_object().ok_or("draft must be an object")?;
        let str_field = |key: &str| -> String {
            obj.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
        };
        let _bool_field = |key: &str, default: bool| -> bool {
            obj.get(key).and_then(Value::as_bool).unwrap_or(default)
        };
        let rows = |key: &str| -> Vec<KeyValue> {
            obj.get(key).and_then(Value::as_array).map(|arr| arr.iter().map(|row| {
                KeyValue {
                    id: row.get("id").and_then(Value::as_str).unwrap_or_default().into(),
                    key: row.get("key").and_then(Value::as_str).unwrap_or_default().into(),
                    value: row.get("value").and_then(Value::as_str).unwrap_or_default().into(),
                    enabled: row.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                }
            }).collect()).unwrap_or_default()
        };
        let variables: Variables = draft.get("variables")
            .and_then(Value::as_object)
            .map(|map| map.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string())).collect())
            .unwrap_or_else(BTreeMap::new);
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
            use_cookies: Some(_bool_field("useCookies", true)),
            http_version: obj.get("httpVersion").and_then(Value::as_str)
                .or_else(|| settings.get("httpVersion").and_then(Value::as_str))
                .map(str::to_string),
        })
    }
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
        let spec = Engine::spec_from_draft(&draft, &json!({ "timeoutSecs": 30, "verifyTls": true })).unwrap();
        assert_eq!(spec.method, "POST");
        assert_eq!(spec.url, "https://example.test/{{path}}");
        assert_eq!(spec.headers.len(), 1);
        assert_eq!(spec.variables.get("path").map(String::as_str), Some("v1"));
        assert_eq!(spec.timeout_secs, Some(30));
        assert_eq!(spec.verify_tls, Some(true));
    }
}
