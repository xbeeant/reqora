//! httpbin-compatible built-in endpoints served by the local mock server when
//! no user rule matches. Deliberately dependency-free and side-effect-free:
//! the async server only writes the returned status/body. Supported routes:
//!
//! - `GET /status/{code}` — respond with the requested status (100–599)
//! - `GET /delay/{seconds}` / `/delay/{ms}ms` — handled by the caller, this
//!   module returns the requested delay in `BuiltinResponse.delay_ms`
//! - `ANY /headers` — echo request headers as JSON
//! - `ANY /ip` — echo the loopback address used by the local mock
//! - `ANY /user-agent` — echo the User-Agent header
//! - `ANY /anything/{path}` — echo method, path, query, headers and body

use serde_json::{json, Value};

pub struct BuiltinResponse {
    pub status: u16,
    pub content_type: &'static str,
    pub body: String,
    /// Optional delay requested by `/delay/...`; capped by the caller.
    pub delay_ms: u64,
}

fn echo(
    method: &str,
    path: &str,
    query: &[(String, String)],
    headers: &[(String, String)],
    body: &str,
) -> Value {
    let query_map: Value = query
        .iter()
        .map(|(key, value)| (key.clone(), Value::String(value.clone())))
        .collect::<serde_json::Map<_, _>>()
        .into();
    let header_map: Value = headers
        .iter()
        .map(|(key, value)| (key.clone(), Value::String(value.clone())))
        .collect::<serde_json::Map<_, _>>()
        .into();
    json!({
        "method": method,
        "path": path,
        "query": query_map,
        "headers": header_map,
        "body": body,
    })
}

/// Resolve a built-in endpoint. `None` means the caller should fall back to
/// its regular 404 MOCK_NOT_FOUND response.
pub fn resolve(
    method: &str,
    path: &str,
    query: &[(String, String)],
    headers: &[(String, String)],
    body: &str,
) -> Option<BuiltinResponse> {
    let respond = |status, value: Value| BuiltinResponse {
        status,
        content_type: "application/json",
        body: value.to_string(),
        delay_ms: 0,
    };

    if let Some(code) = path.strip_prefix("/status/") {
        if let Ok(status) = code.parse::<u16>()
            && (100..=599).contains(&status)
        {
            return Some(BuiltinResponse {
                status,
                content_type: "application/json",
                body: json!({ "status": status }).to_string(),
                delay_ms: 0,
            });
        }
        return Some(respond(400, json!({ "error": "status must be 100-599" })));
    }

    if let Some(spec) = path.strip_prefix("/delay/") {
        let millis = if let Some(raw) = spec.strip_suffix("ms") {
            raw.parse::<u64>().ok().map(|value| value.min(60_000))
        } else {
            spec.parse::<u64>().ok().map(|value| value.saturating_mul(1000).min(60_000))
        };
        return Some(match millis {
            Some(delay_ms) => BuiltinResponse {
                status: 200,
                content_type: "application/json",
                body: json!({ "delay": delay_ms }).to_string(),
                delay_ms,
            },
            None => respond(400, json!({ "error": "delay must be seconds or <n>ms" })),
        });
    }

    match path {
        "/headers" => {
            let map: serde_json::Map<_, _> = headers
                .iter()
                .map(|(key, value)| (key.clone(), Value::String(value.clone())))
                .collect();
            return Some(respond(200, Value::Object(map)));
        }
        "/ip" => {
            return Some(respond(200, json!({ "origin": "127.0.0.1" })));
        }
        "/user-agent" => {
            let agent = headers
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case("user-agent"))
                .map(|(_, value)| value.as_str())
                .unwrap_or("");
            return Some(respond(200, json!({ "user-agent": agent })));
        }
        _ => {}
    }

    if let Some(rest) = path.strip_prefix("/anything") {
        return Some(respond(200, echo(method, rest, query, headers, body)));
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_endpoint_parses_and_rejects_out_of_range() {
        let built = resolve("GET", "/status/418", &[], &[], "").unwrap();
        assert_eq!(built.status, 418);
        assert!(resolve("GET", "/status/999", &[], &[], "").unwrap().status == 400);
        assert!(resolve("GET", "/status/nope", &[], &[], "").unwrap().status == 400);
    }

    #[test]
    fn delay_accepts_seconds_and_millis() {
        assert_eq!(resolve("GET", "/delay/2", &[], &[], "").unwrap().delay_ms, 2000);
        assert_eq!(resolve("GET", "/delay/250ms", &[], &[], "").unwrap().delay_ms, 250);
        assert!(resolve("GET", "/delay/later", &[], &[], "").unwrap().status == 400);
    }

    #[test]
    fn echo_endpoints_return_request_context() {
        let headers = vec![("user-agent".into(), "reqora-test".into())];
        let query = vec![("q".into(), "hello".into())];
        let agent = resolve("GET", "/user-agent", &[], &headers, "").unwrap();
        assert!(agent.body.contains("reqora-test"));
        let anything = resolve("POST", "/anything/path", &query, &headers, "payload").unwrap();
        assert!(anything.body.contains("POST"));
        assert!(anything.body.contains("hello"));
        assert!(anything.body.contains("payload"));
        assert!(resolve("GET", "/headers", &[], &headers, "").unwrap().body.contains("user-agent"));
        assert!(resolve("GET", "/ip", &[], &[], "").unwrap().body.contains("127.0.0.1"));
    }

    #[test]
    fn unknown_paths_fall_back() {
        assert!(resolve("GET", "/users/1", &[], &[], "").is_none());
    }
}
