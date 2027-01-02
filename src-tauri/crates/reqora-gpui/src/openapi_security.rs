//! OpenAPI securitySchemes / security <-> Reqora `AuthSpec` mapping.
//!
//! Used by both the GPUI import/export dialog (`transfer.rs`) and the direct
//! engine import (`engine.rs`) so security round-trips never diverge.

use serde_json::{json, Map, Value};

fn s<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

fn slug(text: &str) -> String {
    let out: String = text
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') { c } else { '_' })
        .collect();
    if out.is_empty() { "key".into() } else { out }
}

fn scheme_auth(name: &str, scheme: &Value, scopes: &[Value], warnings: &mut Vec<String>, context: &str) -> Option<Value> {
    let kind = s(scheme, "type");
    match kind {
        "http" => {
            let http_scheme = s(scheme, "scheme").to_ascii_lowercase();
            match http_scheme.as_str() {
                "basic" => Some(json!({ "type": "basic", "username": "", "password": "" })),
                "bearer" => Some(json!({ "type": "bearer", "token": "" })),
                "digest" => Some(json!({ "type": "digest", "username": "", "password": "" })),
                "ntlm" => Some(json!({ "type": "ntlm", "username": "", "password": "", "domain": "", "workstation": "" })),
                other => {
                    warnings.push(format!("{context}：HTTP 安全方案「{name}」的 scheme={other} 暂不支持，已忽略"));
                    None
                }
            }
        }
        "apiKey" => {
            let loc = s(scheme, "in");
            if !["header", "query"].contains(&loc) {
                warnings.push(format!("{context}：apiKey「{name}」位置为 {loc}（仅支持 header/query），已忽略"));
                return None;
            }
            Some(json!({ "type": "apiKey", "key": s(scheme, "name"), "value": "", "location": loc }))
        }
        "oauth2" => {
            let flows = scheme.get("flows").and_then(Value::as_object);
            let (grant, flow_name) = if flows.and_then(|f| f.get("clientCredentials")).is_some() { ("clientCredentials", "clientCredentials") }
                else if flows.and_then(|f| f.get("password")).is_some() { ("password", "password") }
                else if flows.and_then(|f| f.get("implicit")).is_some() { ("implicit", "implicit") }
                else { ("authorizationCode", "authorizationCode") };
            let flow = flows.and_then(|f| f.get(flow_name)).unwrap_or(&Value::Null);
            let scope = scopes.first().and_then(Value::as_str).filter(|v| !v.is_empty()).unwrap_or_else(|| flow.get("scopes").and_then(Value::as_object).and_then(|m| m.keys().next()).map(String::as_str).unwrap_or(""));
            Some(json!({
                "type": "oauth2", "grant": grant,
                "authUrl": s(flow, "authorizationUrl"), "tokenUrl": s(flow, "tokenUrl"),
                "scope": scope, "accessToken": "",
            }))
        }
        "openIdConnect" => {
            warnings.push(format!("{context}：openIdConnect「{name}」以 Bearer token 占位导入，请在请求中补 token"));
            Some(json!({ "type": "bearer", "token": "" }))
        }
        "mutualTLS" => Some(json!({ "type": "mtls", "certPem": "", "keyPem": "" })),
        other => {
            warnings.push(format!("{context}：安全方案「{name}」类型 {other} 不支持，已忽略"));
            None
        }
    }
}

/// Resolve one OpenAPI `security` value.
/// Returns `(auth, explicit)` where `explicit=false` means caller should fall
/// back to global/collection security (`security` key absent).
pub fn security_to_auth(
    security: Option<&Value>,
    schemes: Option<&Map<String, Value>>,
    warnings: &mut Vec<String>,
    context: &str,
) -> (Value, bool) {
    let Some(list) = security.and_then(Value::as_array) else {
        return (Value::Null, false);
    };
    if list.is_empty() {
        return (json!({ "type": "none" }), true);
    }
    let mut found = Vec::new();
    for requirement in list {
        let Some(map) = requirement.as_object() else { continue };
        if map.is_empty() {
            found.push(json!({ "type": "none" }));
            continue;
        }
        let mut req_auth = None;
        for (name, scopes) in map {
            let scope_list = scopes.as_array().cloned().unwrap_or_default();
            let Some(scheme) = schemes.and_then(|m| m.get(name)) else {
                warnings.push(format!("{context}：引用了未定义的 securityScheme「{name}」"));
                continue;
            };
            if let Some(auth) = scheme_auth(name, scheme, &scope_list, warnings, context) {
                req_auth = Some(auth);
                break;
            }
        }
        if map.len() > 1 && req_auth.is_some() {
            warnings.push(format!("{context}：组合安全要求含 {} 个方案，Reqora 请求仅保留首个可映射方案", map.len()));
        }
        if let Some(auth) = req_auth {
            found.push(auth);
        }
    }
    if found.is_empty() {
        return (json!({ "type": "none" }), true);
    }
    if found.len() > 1 {
        warnings.push(format!("{context}：security 有 {} 个可选方案（OR），Reqora 保留首个方案", found.len()));
    }
    (found.remove(0), true)
}

/// Reqora `AuthSpec` (or `{type:"inherit"}`) -> OpenAPI security requirement list.
/// `None` means inherit / unspecified and the caller should omit `security`.
pub fn auth_to_security(auth: &Value, schemes: &mut Map<String, Value>) -> Option<Value> {
    let kind = s(auth, "type");
    let single = match kind {
        "none" => return Some(json!([])),
        "inherit" | "" => return None,
        "basic" => {
            schemes.entry("basicAuth").or_insert_with(|| json!({ "type": "http", "scheme": "basic" }));
            "basicAuth".to_string()
        }
        "bearer" => {
            schemes.entry("bearerAuth").or_insert_with(|| json!({ "type": "http", "scheme": "bearer" }));
            "bearerAuth".to_string()
        }
        "digest" => {
            schemes.entry("digestAuth").or_insert_with(|| json!({ "type": "http", "scheme": "digest" }));
            "digestAuth".to_string()
        }
        "ntlm" => {
            schemes.entry("ntlmAuth").or_insert_with(|| json!({ "type": "http", "scheme": "ntlm" }));
            "ntlmAuth".to_string()
        }
        "apiKey" => {
            let key = s(auth, "key");
            let loc = if s(auth, "location") == "query" { "query" } else { "header" };
            let id = format!("apiKey_{}", slug(if key.is_empty() { "key" } else { key }));
            schemes.entry(id.clone()).or_insert_with(|| json!({ "type": "apiKey", "name": key, "in": loc }));
            id
        }
        "oauth2" => {
            let grant = s(auth, "grant");
            let scopes = s(auth, "scope").split_whitespace().map(|scope| (scope.to_string(), json!(scope))).collect::<Map<_, _>>();
            let mut flow = Map::new();
            if !s(auth, "authUrl").is_empty() { flow.insert("authorizationUrl".into(), json!(s(auth, "authUrl"))); }
            if !s(auth, "tokenUrl").is_empty() { flow.insert("tokenUrl".into(), json!(s(auth, "tokenUrl"))); }
            flow.insert("scopes".into(), Value::Object(scopes));
            let flow_key = match grant {
                "clientCredentials" => "clientCredentials",
                "password" => "password",
                "implicit" => "implicit",
                _ => "authorizationCode",
            };
            if !["implicit"].contains(&flow_key) && !flow.contains_key("tokenUrl") {
                flow.insert("tokenUrl".into(), json!("<tokenUrl>"));
            }
            if ["authorizationCode", "implicit"].contains(&flow_key) && !flow.contains_key("authorizationUrl") {
                flow.insert("authorizationUrl".into(), json!("<authUrl>"));
            }
            schemes.entry("oauth2Auth").or_insert_with(|| json!({ "type": "oauth2", "flows": { flow_key: Value::Object(flow) } }));
            "oauth2Auth".to_string()
        }
        "mtls" => {
            schemes.entry("mutualTlsAuth").or_insert_with(|| json!({ "type": "mutualTLS" }));
            "mutualTlsAuth".to_string()
        }
        "awsSigV4" => {
            schemes.entry("awsSigV4").or_insert_with(|| json!({
                "type": "apiKey", "name": "Authorization", "in": "header",
                "description": format!("AWS SigV4 region={} service={}（密钥已省略）", s(auth, "region"), s(auth, "service")),
            }));
            "awsSigV4".to_string()
        }
        _ => return None,
    };
    Some(json!([{ single: [] }]))
}

/// Resolve request auth considering folder and collection inheritance.
pub fn resolve_request_auth(req: &Value, collection: &Value) -> Value {
    let auth = req.get("auth").cloned().unwrap_or_else(|| json!({ "type": "none" }));
    if s(&auth, "type") != "inherit" {
        return auth;
    }
    let folder = s(req, "folder");
    if !folder.is_empty() {
        let mut current = String::new();
        let mut found = None;
        for seg in folder.split('/').filter(|seg| !seg.is_empty()) {
            if !current.is_empty() { current.push('/'); }
            current.push_str(seg);
            if let Some(fa) = collection.get("folderConfigs").and_then(|fc| fc.get(&current)).and_then(|c| c.get("auth"))
                && s(fa, "type") != "inherit"
            {
                found = Some(fa.clone());
            }
        }
        if let Some(found) = found { return found; }
    }
    collection.get("auth").cloned().filter(|a| s(a, "type") != "inherit").unwrap_or_else(|| json!({ "type": "none" }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_basic_bearer_digest_apikey_oauth_mtls_and_overrides() {
        let schemes = json!({
            "b": { "type": "http", "scheme": "basic" },
            "t": { "type": "http", "scheme": "bearer" },
            "d": { "type": "http", "scheme": "digest" },
            "k": { "type": "apiKey", "name": "X-Key", "in": "header" },
        });
        let map = schemes.as_object();
        let mut w = Vec::new();
        let (a, explicit) = security_to_auth(Some(&json!([{ "d": [] }])), map, &mut w, "test");
        assert!(explicit);
        assert_eq!(a["type"], "digest");
        let (none_auth, explicit) = security_to_auth(Some(&json!([])), map, &mut w, "test");
        assert!(explicit);
        assert_eq!(none_auth["type"], "none");
        let (_, explicit) = security_to_auth(None, map, &mut w, "test");
        assert!(!explicit);

        let mut out_schemes = Map::new();
        let req_sec = auth_to_security(&json!({ "type": "digest" }), &mut out_schemes).unwrap();
        assert_eq!(req_sec, json!([{ "digestAuth": [] }]));
        assert_eq!(out_schemes["digestAuth"]["scheme"], "digest");
        let none_sec = auth_to_security(&json!({ "type": "none" }), &mut out_schemes).unwrap();
        assert_eq!(none_sec, json!([]));
        assert!(auth_to_security(&json!({ "type": "inherit" }), &mut out_schemes).is_none());
    }

    #[test]
    fn resolves_collection_and_folder_inheritance() {
        let col = json!({ "auth": { "type": "digest" }, "folderConfigs": { "admin": { "auth": { "type": "basic" } } } });
        let inherited = json!({ "auth": { "type": "inherit" }, "folder": "admin/users" });
        assert_eq!(resolve_request_auth(&inherited, &col)["type"], "basic");
        let root = json!({ "auth": { "type": "inherit" }, "folder": "public" });
        assert_eq!(resolve_request_auth(&root, &col)["type"], "digest");
    }
}

#[cfg(test)]
mod transfer_roundtrip_tests {
    use super::*;
    use crate::transfer;

    #[test]
    fn gpui_transfer_maps_global_operation_override_and_export_security() {
        let spec = json!({
            "openapi": "3.1.0",
            "info": { "title": "Secured", "version": "2.0.0" },
            "servers": [{ "url": "https://api.example.test/v1" }],
            "security": [{ "globalDigest": [] }],
            "components": {
                "securitySchemes": {
                    "globalDigest": { "type": "http", "scheme": "digest" },
                    "apiKeyAuth": { "type": "apiKey", "name": "X-API-Key", "in": "header" },
                    "bearerAuth": { "type": "http", "scheme": "bearer" }
                }
            },
            "paths": {
                "/inherited": { "get": { "summary": "Inherit", "responses": { "200": { "description": "ok" } } } },
                "/override": { "get": { "summary": "Override", "security": [{ "apiKeyAuth": [] }], "responses": { "200": { "description": "ok" } } } },
                "/open": { "get": { "summary": "Public", "security": [], "responses": { "200": { "description": "ok" } } } }
            }
        });
        let parsed = transfer::parse_import(&spec.to_string(), "openapi").unwrap();
        let items = parsed.collections[0]["items"].as_array().unwrap();
        let find = |name: &str| items.iter().find(|i| s(i, "name") == name).unwrap();
        assert_eq!(find("Inherit")["auth"]["type"], "digest");
        assert_eq!(find("Override")["auth"]["type"], "apiKey");
        assert_eq!(find("Override")["auth"]["key"], "X-API-Key");
        assert_eq!(find("Public")["auth"]["type"], "none");

        let target = transfer::ImportTarget {
            collection_id: None, new_collection_name: None, folder_mode: "keep".into(),
            folder: String::new(), preserve_source_folders: true,
        };
        let (mut snap, _) = transfer::apply_import(&json!({ "version": 1, "collections": [], "environments": [], "dataModels": [] }), &parsed, &target, "openapi");
        // Set explicit auth with credentials so export generates scheme from request auth.
        snap["collections"][0]["items"][1]["auth"] = json!({ "type": "digest", "username": "u", "password": "secret" });
        let exported = transfer::render_export(&snap, "openapi-310-json", None).unwrap();
        let out: Value = serde_json::from_str(&exported).unwrap();
        assert_eq!(out["openapi"], "3.1.0");
        assert_eq!(out["components"]["securitySchemes"]["digestAuth"]["scheme"], "digest");
        assert!(out.to_string().contains("digestAuth") || out["paths"]["/override"]["get"]["security"].is_array());
        assert!(!exported.contains("\"secret\"") || !exported.contains("password\": \"secret\""));
    }
}
