//! OpenAPI document tree, spec-level editing, lint and round-trip projection.
//!
//! Workspace requests, collections and data models stay the runtime source of
//! truth. Non-request spec metadata (`info`, `servers`, `security` and
//! `securitySchemes`) is kept in `snapshot.openapiSpec`; operations and schemas
//! are projected from / edited back into `collections[].items` and `dataModels`.

use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};

pub const HTTP_METHODS: [&str; 8] = [
    "get", "put", "post", "delete", "options", "head", "patch", "trace",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LintSeverity {
    Error,
    Warning,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LintIssue {
    pub severity: LintSeverity,
    pub code: String,
    pub location: String,
    pub message: String,
}

impl LintIssue {
    fn error(code: &str, location: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            severity: LintSeverity::Error,
            code: code.into(),
            location: location.into(),
            message: message.into(),
        }
    }

    fn warning(code: &str, location: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            severity: LintSeverity::Warning,
            code: code.into(),
            location: location.into(),
            message: message.into(),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "severity": match self.severity {
                LintSeverity::Error => "error",
                LintSeverity::Warning => "warning",
            },
            "code": self.code,
            "location": self.location,
            "message": self.message,
        })
    }
}

fn s<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

fn arr<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

fn valid_method(method: &str) -> Option<String> {
    let lower = method.trim().to_ascii_lowercase();
    HTTP_METHODS.contains(&lower.as_str()).then_some(lower)
}

fn slug(text: &str) -> String {
    let out: String = text
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() { "api".into() } else { trimmed.to_string() }
}

fn split_url_parts(url: &str) -> (Option<String>, String) {
    if let Some(stripped) = url.strip_prefix("{{baseUrl}}") {
        let clean = stripped.split('?').next().unwrap_or(stripped);
        return (None, if clean.starts_with('/') { clean.to_string() } else { format!("/{clean}") });
    }
    if let Some(rest) = url.strip_prefix("https://") {
        return split_absolute("https://", rest);
    }
    if let Some(rest) = url.strip_prefix("http://") {
        return split_absolute("http://", rest);
    }
    let clean = url.split('?').next().unwrap_or(url);
    (None, if clean.starts_with('/') { clean.to_string() } else { format!("/{clean}") })
}

fn split_absolute(scheme: &str, rest: &str) -> (Option<String>, String) {
    let cut = rest.find('/').unwrap_or(rest.len());
    let host = &rest[..cut];
    let tail = rest[cut..].split('?').next().unwrap_or(&rest[cut..]);
    if host.is_empty() || host.contains('{') {
        (None, if tail.starts_with('/') { tail.to_string() } else { format!("/{tail}") })
    } else {
        (Some(format!("{scheme}{host}")), if tail.is_empty() { "/".into() } else { tail.to_string() })
    }
}

fn kv_text(row: &Value) -> String {
    match row.get("value").and_then(Value::as_str) {
        Some(text) => text.to_string(),
        None => row.get("value").map(Value::to_string).unwrap_or_default(),
    }
}

fn model_ref_for_schema(schema: &Value, models: &[Value]) -> Option<String> {
    if let Some(reference) = schema.get("$ref").and_then(Value::as_str)
        && let Some(name) = reference.strip_prefix("#/components/schemas/")
    {
        let name = decode_pointer(name);
        return Some(name);
    }
    schema.get("modelId").and_then(Value::as_str).and_then(|id| {
        models.iter().find(|model| s(model, "id") == id).map(|m| s(m, "name").to_string())
    })
}

fn schema_to_request_shape(schema: &Value, content_type: &str, models: &[Value]) -> Value {
    if let Some(model_name) = model_ref_for_schema(schema, models) {
        let model = models.iter().find(|model| s(model, "name") == model_name);
        let body = model
            .and_then(|m| s(m, "schemaText").parse::<Value>().ok().or_else(|| serde_json::from_str(s(m, "schemaText")).ok()))
            .map(|v| example_from_schema(&v).to_string())
            .unwrap_or_else(|| "{}".into());
        return json!({ "type": "json", "content": body });
    }
    if content_type.contains("form") {
        let mut rows = Vec::new();
        if let Some(props) = schema.get("properties").and_then(Value::as_object) {
            for (key, prop) in props {
                let value = prop.get("example").map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())).unwrap_or_default();
                rows.push(json!({ "id": format!("f-{}", slug(key)), "key": key, "value": value, "enabled": true }));
            }
        }
        return json!({
            "type": if content_type.contains("multipart") { "formData" } else { "formUrlEncoded" },
            "items": rows,
        });
    }
    let example = schema.get("example").cloned().unwrap_or_else(|| example_from_schema(schema));
    if content_type.contains("json") {
        json!({ "type": "json", "content": serde_json::to_string_pretty(&example).unwrap_or_else(|_| "{}".into()) })
    } else {
        let content = example.as_str().map(str::to_string).unwrap_or_else(|| example.to_string());
        json!({ "type": "raw", "content": content, "contentType": content_type })
    }
}

pub fn example_from_schema(schema: &Value) -> Value {
    if let Some(ex) = schema.get("example") {
        return ex.clone();
    }
    match schema.get("type").and_then(Value::as_str).unwrap_or("") {
        "object" => {
            let mut map = Map::new();
            if let Some(props) = schema.get("properties").and_then(Value::as_object) {
                for (key, child) in props {
                    map.insert(key.clone(), example_from_schema(child));
                }
            }
            Value::Object(map)
        }
        "array" => json!([example_from_schema(schema.get("items").unwrap_or(&Value::Null))]),
        "integer" | "number" => json!(0),
        "boolean" => json!(true),
        "string" => json!("string"),
        _ => if schema.get("properties").is_some() {
            let mut map = Map::new();
            if let Some(props) = schema.get("properties").and_then(Value::as_object) {
                for (key, child) in props {
                    map.insert(key.clone(), example_from_schema(child));
                }
            }
            Value::Object(map)
        } else { Value::Null },
    }
}

fn rewrite_model_refs(value: &Value, to_model_uri: bool) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(|v| rewrite_model_refs(v, to_model_uri)).collect()),
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, child) in map {
                if key == "$ref" && let Some(reference) = child.as_str() {
                    let next = if to_model_uri {
                        reference.strip_prefix("#/components/schemas/").map(|name| format!("model://{name}"))
                    } else {
                        reference.strip_prefix("model://").map(|name| format!("#/components/schemas/{name}"))
                    };
                    if let Some(next) = next {
                        out.insert(key.clone(), json!(next));
                        continue;
                    }
                }
                out.insert(key.clone(), rewrite_model_refs(child, to_model_uri));
            }
            Value::Object(out)
        }
        _ => value.clone(),
    }
}

/// Build an OpenAPI document from workspace state. `version` is `3.0.3` or `3.1.0`.
pub fn build_openapi_document(snapshot: &Value, version: &str) -> Value {
    let meta = snapshot.get("openapiSpec").cloned().unwrap_or_else(|| json!({}));
    let collections = arr(snapshot, "collections");
    let title = meta.get("info").and_then(|i| i.get("title")).and_then(Value::as_str).filter(|t| !t.is_empty())
        .unwrap_or_else(|| collections.first().map(|c| s(c, "name")).filter(|n| !n.is_empty()).unwrap_or("Reqora OpenAPI"));
    let mut info = meta.get("info").cloned().filter(Value::is_object).unwrap_or_else(|| json!({}));
    info["title"] = json!(title);
    if info.get("version").and_then(Value::as_str).unwrap_or("").is_empty() {
        info["version"] = json!("1.0.0");
    }
    let mut doc = Map::new();
    doc.insert("openapi".into(), json!(if version.starts_with("3.1") { "3.1.0" } else { "3.0.3" }));
    doc.insert("info".into(), info);

    let mut servers = meta.get("servers").and_then(Value::as_array).cloned().unwrap_or_default();
    if servers.is_empty() {
        let mut seen = Vec::new();
        for col in collections {
            for item in arr(col, "items") {
                if let Some(server) = split_url_parts(s(item, "url")).0
                    && !seen.contains(&server)
                {
                    seen.push(server);
                }
            }
        }
        if seen.is_empty() {
            for env in arr(snapshot, "environments") {
                for var in arr(env, "variables") {
                    if s(var, "key") == "baseUrl" {
                        let url = kv_text(var);
                        if !url.is_empty() && !seen.contains(&url) { seen.push(url); }
                    }
                }
            }
        }
        servers = seen.into_iter().map(|url| json!({ "url": url })).collect();
    }
    if !servers.is_empty() { doc.insert("servers".into(), Value::Array(servers)); }

    let mut paths = Map::new();
    let mut security_schemes = meta.get("securitySchemes").and_then(Value::as_object).cloned().unwrap_or_default();
    let models = arr(snapshot, "dataModels");
    for col in collections {
        for item in arr(col, "items") {
            let Some(method) = valid_method(s(item, "method")) else { continue };
            let (_, raw_path) = split_url_parts(s(item, "url"));
            let path = if raw_path.is_empty() { "/".into() } else { raw_path };
            let path_item = paths.entry(path.clone()).or_insert_with(|| json!({}));
            let mut op = item.get("openapiOperation").and_then(Value::as_object).cloned().unwrap_or_default();
            let name = s(item, "name");
            let summary = op.get("summary").and_then(Value::as_str).unwrap_or(name);
            if !summary.is_empty() { op.insert("summary".into(), json!(summary)); }
            if op.get("operationId").and_then(Value::as_str).unwrap_or("").is_empty() {
                op.insert("operationId".into(), json!(format!("{}_{}", method, slug(if name.is_empty() { &path } else { name }))));
            }
            if !op.contains_key("tags") {
                let folder = s(item, "folder");
                let tag = if folder.is_empty() { s(col, "name") } else { folder.split('/').next().unwrap_or(s(col, "name")) };
                op.insert("tags".into(), json!([tag]));
            }
            let mut params = op.remove("parameters").and_then(|v| v.as_array().cloned()).unwrap_or_default();
            let mut push_param = |name: &str, loc: &str, row: Option<&Value>| {
                if name.is_empty() { return; }
                if params.iter().any(|p| s(p, "name") == name && s(p, "in") == loc) { return; }
                let mut p = json!({ "name": name, "in": loc, "schema": { "type": "string" } });
                if loc == "path" { p["required"] = json!(true); }
                if let Some(row) = row {
                    let val = kv_text(row);
                    if !val.is_empty() { p["example"] = json!(val); }
                }
                params.push(p);
            };
            for q in arr(item, "query") {
                if q.get("enabled").and_then(Value::as_bool).unwrap_or(true) { push_param(s(q, "key"), "query", Some(q)); }
            }
            for h in arr(item, "headers") {
                let key = s(h, "key");
                if h.get("enabled").and_then(Value::as_bool).unwrap_or(true) && !key.eq_ignore_ascii_case("authorization") && !key.eq_ignore_ascii_case("content-type") {
                    push_param(key, "header", Some(h));
                }
            }
            for pv in arr(item, "pathVariables") {
                push_param(s(pv, "key"), "path", Some(pv));
            }
            let mut rest = path.as_str();
            while let Some(open) = rest.find('{') {
                let Some(close_rel) = rest[open..].find('}') else { break };
                let name = &rest[open + 1..open + close_rel];
                if !name.starts_with('{') { push_param(name, "path", None); }
                rest = &rest[open + close_rel + 1..];
            }
            if !params.is_empty() { op.insert("parameters".into(), Value::Array(params)); }

            let body = item.get("body").cloned().unwrap_or_else(|| json!({ "type": "none" }));
            match s(&body, "type") {
                "json" | "raw" => {
                    let mime = if s(&body, "type") == "json" { "application/json".to_string() } else {
                        let ct = s(&body, "contentType"); if ct.is_empty() { "text/plain".into() } else { ct.into() }
                    };
                    let content = s(&body, "content");
                    let value = serde_json::from_str::<Value>(content).unwrap_or_else(|_| json!(content));
                    let mut media = Map::new();
                    if let Some(existing) = item.get("openapiRequestBody").and_then(|b| b.get("content")).and_then(|c| c.get(&mime)).and_then(|m| m.get("schema")) {
                        media.insert("schema".into(), existing.clone());
                    } else if s(&body, "type") == "json" {
                        media.insert("schema".into(), infer_schema(&value));
                    } else {
                        media.insert("schema".into(), json!({ "type": "string" }));
                    }
                    if !content.is_empty() { media.insert("example".into(), value); }
                    op.insert("requestBody".into(), json!({ "content": { mime: Value::Object(media) } }));
                }
                "formUrlEncoded" | "formData" => {
                    let mime = if s(&body, "type") == "formData" { "multipart/form-data" } else { "application/x-www-form-urlencoded" };
                    let mut props = Map::new();
                    for r in arr(&body, "items") {
                        if s(r, "key").is_empty() { continue; }
                        let mut prop = json!({ "type": "string" });
                        if r.get("file").and_then(Value::as_bool) == Some(true) { prop["format"] = json!("binary"); }
                        else if !kv_text(r).is_empty() { prop["example"] = json!(kv_text(r)); }
                        props.insert(s(r, "key").to_string(), prop);
                    }
                    op.insert("requestBody".into(), json!({ "content": { mime: { "schema": { "type": "object", "properties": props } } } }));
                }
                _ => {}
            }

            let mut responses = item.get("openapiResponses").and_then(Value::as_object).cloned().unwrap_or_default();
            if let Some(doc_res) = item.get("doc").and_then(|d| d.get("responses")).and_then(Value::as_array) {
                for r in doc_res {
                    let status = r.get("status").map(|v| v.to_string()).unwrap_or_else(|| "200".into());
                    let desc = s(r, "description");
                    let mime = if s(r, "contentType").is_empty() { "application/json" } else { s(r, "contentType") };
                    let mut media = Map::new();
                    media.insert("example".into(), json!(s(r, "body")));
                    responses.entry(status).or_insert_with(|| {
                        let mut entry = Map::new();
                        entry.insert("description".into(), json!(if desc.is_empty() { s(r, "name") } else { desc }));
                        entry.insert("content".into(), Value::Object(Map::from_iter([(mime.to_string(), Value::Object(media.clone()))])));
                        Value::Object(entry)
                    });
                }
            }
            if responses.is_empty() { responses.insert("200".into(), json!({ "description": "OK" })); }
            op.insert("responses".into(), Value::Object(responses));

            if !op.contains_key("security") {
                let auth = item.get("auth").unwrap_or(&Value::Null);
                if let Some(sec) = item_security(auth, &mut security_schemes) {
                    op.insert("security".into(), sec);
                }
            }
            if let Some(obj) = path_item.as_object_mut() { obj.insert(method, Value::Object(op)); }
        }
    }
    doc.insert("paths".into(), Value::Object(paths));
    if let Some(sec) = meta.get("security") { doc.insert("security".into(), sec.clone()); }

    let mut schemas = Map::new();
    for model in models {
        let name = s(model, "name");
        if name.is_empty() { continue; }
        if let Ok(schema) = serde_json::from_str::<Value>(s(model, "schemaText")) {
            schemas.insert(name.to_string(), rewrite_model_refs(&schema, false));
        }
    }
    if let Some(extra) = meta.get("extraSchemas").and_then(Value::as_object) {
        for (k, v) in extra { schemas.entry(k.clone()).or_insert_with(|| v.clone()); }
    }
    let mut components = meta.get("components").and_then(Value::as_object).cloned().unwrap_or_default();
    components.remove("schemas");
    components.remove("securitySchemes");
    if !schemas.is_empty() { components.insert("schemas".into(), Value::Object(schemas)); }
    if !security_schemes.is_empty() { components.insert("securitySchemes".into(), Value::Object(security_schemes)); }
    if !components.is_empty() { doc.insert("components".into(), Value::Object(components)); }
    Value::Object(doc)
}

trait StrOr<'a> { fn if_empty(&'a self, fallback: &'a str) -> &'a str; }
impl<'a> StrOr<'a> for &'a str { fn if_empty(&'a self, fallback: &'a str) -> &'a str { if self.is_empty() { fallback } else { self } } }


fn item_security(auth: &Value, schemes: &mut Map<String, Value>) -> Option<Value> {
    let kind = s(auth, "type");
    let name: &str = match kind {
        "none" | "" => return Some(json!([])),
        "inherit" => return None,
        "basic" => { schemes.entry("basicAuth").or_insert_with(|| json!({ "type": "http", "scheme": "basic" })); "basicAuth".into() },
        "bearer" => { schemes.entry("bearerAuth").or_insert_with(|| json!({ "type": "http", "scheme": "bearer" })); "bearerAuth".into() },
        "digest" => { schemes.entry("digestAuth").or_insert_with(|| json!({ "type": "http", "scheme": "digest" })); "digestAuth".into() },
        "apiKey" => { schemes.entry("apiKeyAuth").or_insert_with(|| json!({ "type": "apiKey", "name": s(auth, "key"), "in": s(auth, "location") })); "apiKeyAuth".into() },
        _ => return None,
    };
    Some(json!([{ name: [] }]))
}

fn infer_schema(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut props = Map::new();
            for (k, v) in map { props.insert(k.clone(), infer_schema(v)); }
            json!({ "type": "object", "properties": props })
        }
        Value::Array(items) => json!({ "type": "array", "items": items.first().map(infer_schema).unwrap_or(json!({})) }),
        Value::String(_) => json!({ "type": "string" }),
        Value::Bool(_) => json!({ "type": "boolean" }),
        Value::Number(n) => if n.is_i64() || n.is_u64() { json!({ "type": "integer" }) } else { json!({ "type": "number" }) },
        _ => json!({ "nullable": true }),
    }
}

/// Spec-level document for `openapiSpec` persistence.
pub fn default_spec() -> Value {
    json!({
        "info": { "title": "Reqora OpenAPI", "version": "1.0.0", "description": "" },
        "servers": [],
        "security": [],
        "securitySchemes": {},
        "components": {},
        "extraSchemas": {},
    })
}

fn ensure_spec(snapshot: &mut Value) -> &mut Value {
    if snapshot.get("openapiSpec").and_then(Value::as_object).is_none() {
        snapshot["openapiSpec"] = default_spec();
    }
    if let Some(obj) = snapshot.get_mut("openapiSpec").and_then(Value::as_object_mut) {
        for (key, default) in [
            ("info", json!({ "title": "Reqora OpenAPI", "version": "1.0.0" })),
            ("servers", json!([])),
            ("security", json!([])),
            ("securitySchemes", json!({})),
            ("components", json!({})),
            ("extraSchemas", json!({})),
        ] {
            if !obj.contains_key(key) { obj.insert(key.into(), default); }
        }
    }
    &mut snapshot["openapiSpec"]
}

/// Tree nodes used by both the GPUI page and tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeNode {
    pub key: String,
    pub kind: String,
    pub label: String,
    pub detail: String,
    pub request_id: Option<String>,
    pub path: String,
    pub method: String,
    pub schema_name: String,
}

pub fn build_tree(doc: &Value) -> Vec<TreeNode> {
    let mut out = Vec::new();
    out.push(TreeNode { key: "root".into(), kind: "root".into(), label: s(&doc["info"], "title").to_string(), detail: s(&doc["info"], "version").into(), request_id: None, path: String::new(), method: String::new(), schema_name: String::new() });
    out.push(TreeNode { key: "info".into(), kind: "info".into(), label: "info".into(), detail: "元数据".into(), request_id: None, path: String::new(), method: String::new(), schema_name: String::new() });
    out.push(TreeNode { key: "servers".into(), kind: "servers".into(), label: "servers".into(), detail: format!("{}", doc.get("servers").and_then(Value::as_array).map(Vec::len).unwrap_or(0)), request_id: None, path: String::new(), method: String::new(), schema_name: String::new() });
    out.push(TreeNode { key: "security".into(), kind: "security".into(), label: "security".into(), detail: "全局鉴权".into(), request_id: None, path: String::new(), method: String::new(), schema_name: String::new() });
    if let Some(paths) = doc.get("paths").and_then(Value::as_object) {
        for (path, item) in paths {
            out.push(TreeNode { key: format!("path:{path}"), kind: "path".into(), label: path.clone(), detail: format!("{}", item.as_object().map(|m| m.keys().filter(|k| HTTP_METHODS.contains(&k.as_str())).count()).unwrap_or(0)), request_id: None, path: path.clone(), method: String::new(), schema_name: String::new() });
            for (method, op) in item.as_object().into_iter().flatten() {
                if !HTTP_METHODS.contains(&method.as_str()) { continue; }
                out.push(TreeNode {
                    key: format!("op:{path}:{method}"), kind: "operation".into(),
                    label: method.to_ascii_uppercase(), detail: s(op, "summary").if_empty(s(op, "operationId")).to_string(),
                    request_id: None, path: path.clone(), method: method.clone(), schema_name: String::new(),
                });
            }
        }
    }
    if let Some(schemas) = doc.get("components").and_then(|c| c.get("schemas")).and_then(Value::as_object) {
        for (name, _) in schemas {
            out.push(TreeNode { key: format!("schema:{name}"), kind: "schema".into(), label: name.clone(), detail: "schema".into(), request_id: None, path: String::new(), method: String::new(), schema_name: name.clone() });
        }
    }
    out
}

/// Required-field validation and OpenAPI lint.
pub fn lint_document(doc: &Value) -> Vec<LintIssue> {
    let mut issues = Vec::new();
    let version = s(doc, "openapi");
    if !(version.starts_with("3.0") || version.starts_with("3.1")) {
        issues.push(LintIssue::error("openapi.version", "#/openapi", "openapi 必须是 3.0.x 或 3.1.x"));
    }
    if doc.get("info").and_then(Value::as_object).is_none() {
        issues.push(LintIssue::error("info.required", "#/info", "info 对象必填"));
    } else {
        if s(&doc["info"], "title").trim().is_empty() { issues.push(LintIssue::error("info.title", "#/info/title", "info.title 必填且不能为空")); }
        if s(&doc["info"], "version").trim().is_empty() { issues.push(LintIssue::error("info.version", "#/info/version", "info.version 必填且不能为空")); }
    }
    if let Some(servers) = doc.get("servers").and_then(Value::as_array) {
        for (i, server) in servers.iter().enumerate() {
            if s(server, "url").trim().is_empty() { issues.push(LintIssue::error("server.url", format!("#/servers/{i}/url"), "server.url 必填")); }
        }
    }
    if doc.get("paths").and_then(Value::as_object).is_none_or(|m| m.is_empty()) {
        issues.push(LintIssue::warning("paths.empty", "#/paths", "文档尚未定义任何 paths"));
    }
    let mut op_ids: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let schemes = doc.get("components").and_then(|c| c.get("securitySchemes"));
    let check_security = |sec: Option<&Value>, loc: &str, issues: &mut Vec<LintIssue>| {
        for req in sec.and_then(Value::as_array).into_iter().flatten() {
            for name in req.as_object().into_iter().flat_map(|m| m.keys()) {
                if schemes.and_then(|s| s.get(name)).is_none() {
                    issues.push(LintIssue::error("security.unknownScheme", format!("{loc}/{name}"), format!("引用了不存在的 securityScheme「{name}」")));
                }
            }
        }
    };
    check_security(doc.get("security"), "#/security", &mut issues);
    for (path, item) in doc.get("paths").and_then(Value::as_object).into_iter().flatten() {
        if !path.starts_with('/') { issues.push(LintIssue::error("path.format", format!("#/paths/{path}"), "路径必须以 / 开头")); }
            for (method, op) in item.as_object().into_iter().flatten() {
            if !HTTP_METHODS.contains(&method.as_str()) { continue; }
            let loc = format!("#/paths/{path}/{method}");
            if s(op, "summary").trim().is_empty() { issues.push(LintIssue::warning("operation.noSummary", format!("{loc}/summary"), format!("{} {path} 缺少 summary", method.to_ascii_uppercase()))); }
            if let Some(id) = op.get("operationId").and_then(Value::as_str).filter(|v| !v.is_empty()) {
                op_ids.entry(id.to_string()).or_default().push(loc.clone());
            }
            let mut params: Vec<(&Value, String)> = Vec::new();
            for (source, source_label) in [(item.get("parameters"), "pathItem"), (op.get("parameters"), "operation")] {
                if let Some(list) = source.and_then(Value::as_array) {
                    for p in list {
                        params.push((p, format!("{loc}/{source_label}")));
                    }
                }
            }
            let mut seen_params = HashSet::new();
            for (param, where_) in &params {
                if s(param, "name").is_empty() { issues.push(LintIssue::error("param.name", where_, "参数缺少 name")); }
                let pin = s(param, "in");
                if !["query", "header", "path", "cookie"].contains(&pin) { issues.push(LintIssue::error("param.in", where_, format!("非法参数位置 in={pin}"))); }
                if pin == "path" && param.get("required").and_then(Value::as_bool) != Some(true) { issues.push(LintIssue::error("param.pathRequired", where_, format!("路径参数 {} 必须 required=true", s(param, "name")))); }
                if !seen_params.insert((pin.to_string(), s(param, "name").to_string())) { issues.push(LintIssue::warning("param.duplicate", where_, format!("重复参数 {pin}: {}", s(param, "name")))); }
                check_refs(param.get("schema"), doc, &format!("{where_}/schema"), &mut issues);
            }
            if let Some(rb) = op.get("requestBody") {
                if rb.get("content").and_then(Value::as_object).is_none_or(|m| m.is_empty()) { issues.push(LintIssue::error("requestBody.content", format!("{loc}/requestBody"), "requestBody.content 至少需要一个媒体类型")); }
                check_content_refs(rb.get("content"), doc, &format!("{loc}/requestBody/content"), &mut issues);
            }
            if op.get("responses").and_then(Value::as_object).is_none_or(|m| m.is_empty()) {
                issues.push(LintIssue::error("responses.required", format!("{loc}/responses"), "每个 operation 至少需要一个 response"));
            }
            for (code, resp) in op.get("responses").and_then(Value::as_object).into_iter().flatten() {
                if s(resp, "description").is_empty() { issues.push(LintIssue::error("response.description", format!("{loc}/responses/{code}"), "response.description 必填")); }
                check_content_refs(resp.get("content"), doc, &format!("{loc}/responses/{code}/content"), &mut issues);
            }
            check_security(op.get("security"), &format!("{loc}/security"), &mut issues);
        }
    }
    for (id, locs) in op_ids { if locs.len() > 1 { issues.push(LintIssue::error("operation.duplicateId", locs.join(", "), format!("operationId「{id}」重复（{} 处）", locs.len()))); } }
    for (name, schema) in doc.get("components").and_then(|c| c.get("schemas")).and_then(Value::as_object).into_iter().flatten() {
        check_refs(Some(schema), doc, &format!("#/components/schemas/{name}"), &mut issues);
    }
    issues
}

fn check_content_refs(content: Option<&Value>, doc: &Value, loc: &str, issues: &mut Vec<LintIssue>) {
    for (mime, media) in content.and_then(Value::as_object).into_iter().flatten() {
        check_refs(media.get("schema"), doc, &format!("{loc}/{mime}"), issues);
    }
}

fn check_refs(value: Option<&Value>, doc: &Value, loc: &str, issues: &mut Vec<LintIssue>) {
    match value {
        Some(Value::Array(items)) => for item in items { check_refs(Some(item), doc, loc, issues); },
        Some(Value::Object(map)) => {
            if let Some(reference) = map.get("$ref").and_then(Value::as_str) {
                if reference.starts_with("#/") {
                    let mut cur = Some(doc);
                    for seg in reference.trim_start_matches("#/").split('/') {
                        let decoded = seg.replace("~1", "/").replace("~0", "~");
                        cur = cur.and_then(|v| v.get(&decoded));
                    }
                    if cur.is_none() { issues.push(LintIssue::error("ref.missing", loc, format!("$ref「{reference}」指向不存在的组件"))); }
                } else if reference.starts_with("model://") {
                    let name = reference.trim_start_matches("model://");
                    if doc.get("components").and_then(|c| c.get("schemas")).and_then(|s| s.get(name)).is_none() {
                        issues.push(LintIssue::error("ref.missing", loc, format!("$ref「{reference}」指向不存在的数据模型")));
                    }
                }
            }
            for (k, v) in map {
                if k == "properties" { for child in v.as_object().into_iter().flatten().map(|(_, val)| val) { check_refs(Some(child), doc, &format!("{loc}/properties"), issues); } }
                else if matches!(k.as_str(), "items" | "allOf" | "oneOf" | "anyOf" | "not" | "additionalProperties") { check_refs(Some(v), doc, &format!("{loc}/{k}"), issues); }
            }
        }
        _ => {}
    }
}

fn target_collection_mut(snapshot: &mut Value) -> Option<&mut Value> {
    snapshot.get_mut("collections").and_then(Value::as_array_mut)?.last_mut()
}

fn sync_item_from_operation(item: &mut Value, path: &str, method: &str, op: &Value, base_url: &str) {
    item["method"] = json!(method.to_ascii_uppercase());
    let prefix = if base_url.starts_with("http") { base_url.trim_end_matches('/') } else { "" };
    item["url"] = json!(format!("{prefix}{path}"));
    if !s(op, "summary").is_empty() { item["name"] = json!(s(op, "summary")); }
    if !s(op, "description").is_empty() { item["description"] = json!(s(op, "description")); }
    if let Some(folder) = op.get("tags").and_then(Value::as_array).and_then(|tags| tags.first()).and_then(Value::as_str) {
        item["folder"] = json!(folder);
    }
    item["openapiOperation"] = op.clone();
    if let Some(params) = op.get("parameters").and_then(Value::as_array) {
        let mut query = Vec::new();
        let mut headers = Vec::new();
        let mut pvars = Vec::new();
        for p in params {
            let name = s(p, "name");
            if name.is_empty() { continue; }
            let example = p.get("example").map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))
                .or_else(|| p.get("schema").and_then(|s| s.get("example")).map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())))
                .unwrap_or_default();
            match s(p, "in") {
                "query" => query.push(json!({ "id": format!("q-{}", slug(name)), "key": name, "value": example, "enabled": true })),
                "header" => headers.push(json!({ "id": format!("h-{}", slug(name)), "key": name, "value": example, "enabled": true })),
                "path" => pvars.push(json!({ "id": format!("p-{}", slug(name)), "key": name, "value": example })),
                _ => {}
            }
        }
        item["query"] = json!(query);
        item["headers"] = json!(headers);
        item["pathVariables"] = json!(pvars);
    }
    if let Some(content) = op.get("requestBody").and_then(|b| b.get("content")).and_then(Value::as_object)
        && let Some((mime, media)) = content.iter().next()
    {
        let schema = media.get("schema").cloned().unwrap_or(json!({}));
        let example = media.get("example").cloned().unwrap_or_else(|| example_from_schema(&schema));
        item["body"] = schema_to_request_shape(&json!({ "example": example, "type": schema.get("type").and_then(Value::as_str).unwrap_or("object"), "properties": schema.get("properties").cloned().unwrap_or(Value::Null) }), mime, &[]);
        item["openapiRequestBody"] = op["requestBody"].clone();
    }
    if let Some(sec) = op.get("security").and_then(Value::as_array) {
        if sec.is_empty() { item["auth"] = json!({ "type": "none" }); }
        if let Some(first) = sec.first().and_then(Value::as_object).and_then(|m| m.keys().next()).cloned() {
            // Best-effort mapping; full securityScheme mapping also runs in transfer.rs.
            let inferred = if first.to_ascii_lowercase().contains("basic") { "basic" }
                else if first.to_ascii_lowercase().contains("bearer") { "bearer" }
                else if first.to_ascii_lowercase().contains("digest") { "digest" } else { "apiKey" };
            item["auth"] = if inferred == "apiKey" { json!({ "type": "apiKey", "key": "X-API-Key", "value": "", "location": "header" }) } else { json!({ "type": inferred }) };
        }
    }
}

/// Apply an `Intent::OpenApiOp` payload to workspace state.
pub fn apply_op(state: &mut crate::workspace::WorkspaceSnapshot, payload: &Value) {
    let op_name = s(payload, "op");
    if matches!(op_name, "save-form" | "save-schema-form") {
        let mut form = payload.clone();
        for (target, key) in [
            ("requestId", "oas.requestId"), ("path", "oas.path"), ("method", "oas.method"),
            ("summary", "oas.summary"), ("operationId", "oas.operationId"),
            ("description", "oas.description"), ("folder", "oas.folder"),
        ] {
            let value = state.modal_fields.get(key).cloned().unwrap_or_default();
            form[target] = json!(value);
        }
        let extra = state.modal_fields.get("oas.operationExtra").and_then(|t| serde_json::from_str::<Value>(t).ok()).unwrap_or_else(|| json!({}));
        form["operation"] = extra;
        if op_name == "save-form" { upsert_operation(state, &form); }
        else {
            form["name"] = json!(state.modal_fields.get("oas.schemaName").cloned().unwrap_or_default());
            form["oldName"] = json!(state.modal_fields.get("oas.schemaOldName").cloned().unwrap_or_default());
            form["schemaText"] = json!(state.modal_fields.get("oas.schemaText").cloned().unwrap_or_default());
            apply_op(state, &json!({
                "op": "upsert-schema",
                "name": state.modal_fields.get("oas.schemaName").cloned().unwrap_or_default(),
                "oldName": state.modal_fields.get("oas.schemaOldName").cloned().unwrap_or_default(),
                "schemaText": state.modal_fields.get("oas.schemaText").cloned().unwrap_or_default(),
            }));
        }
        return;
    }
    match op_name {
        "select" => {
            let key = payload.get("key").and_then(Value::as_str).unwrap_or("root").to_string();
            state.modal_fields.insert("openapi.selected".into(), key.clone());
            if key.starts_with("req:") || key.starts_with("op:") {
                state.selected_model = None;
            } else if let Some(name) = key.strip_prefix("schema:") {
                state.selected_model = state.snapshot.get("dataModels").and_then(Value::as_array).and_then(|models| models.iter().find(|m| s(m, "name") == name).and_then(|m| m.get("id").and_then(Value::as_str)).map(str::to_string));
            }
        }
        "set-version" => {
            let version = payload.get("version").and_then(Value::as_str).unwrap_or("3.0.3");
            let next = if version.starts_with("3.1") { "3.1.0" } else { "3.0.3" };
            state.modal_fields.insert("openapi.exportVersion".into(), next.into());
        }
        "export" => {
            let version = state.modal_fields.get("openapi.exportVersion").map(String::as_str).unwrap_or("3.0.3");
            let doc = build_openapi_document(&state.snapshot, version);
            state.export_text = crate::redact::redact_free_text(&serde_json::to_string_pretty(&doc).unwrap_or_default());
        }
        "import-json" => {
            let raw = payload.get("text").and_then(Value::as_str).unwrap_or("");
            match serde_json::from_str::<Value>(raw) {
                Ok(doc) => apply_import_document(state, &doc),
                Err(e) => state.error = Some(format!("OpenAPI JSON 解析失败: {e}")),
            }
        }
        "set-info" => {
            let field = s(payload, "field");
            if !["title", "version", "description"].contains(&field) { state.error = Some("不支持的 info 字段".into()); return; }
            let value = payload.get("value").and_then(Value::as_str).unwrap_or("").to_string();
            let spec = ensure_spec(&mut state.snapshot);
            spec["info"][field] = json!(value);
            if field == "title" && !value.trim().is_empty() {
                if let Some(col) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut).and_then(|c| c.last_mut()) {
                    col["name"] = json!(value.trim());
                }
            }
        }
        "add-server" => {
            let url = payload.get("url").and_then(Value::as_str).unwrap_or("").trim().to_string();
            if url.is_empty() || !(url.starts_with("http://") || url.starts_with("https://") || url.starts_with("/")) {
                state.error = Some("服务器 URL 必须是 http(s):// 地址或以 / 开头的相对路径".into()); return;
            }
            let servers = ensure_spec(&mut state.snapshot)["servers"].as_array_mut().unwrap();
            servers.push(json!({ "url": url }));
        }
        "remove-server" => {
            let index = payload.get("index").and_then(Value::as_u64).unwrap_or(u64::MAX) as usize;
            if let Some(servers) = ensure_spec(&mut state.snapshot)["servers"].as_array_mut() { if index < servers.len() { servers.remove(index); } }
        }
        "upsert-operation" | "create-operation" | "update-operation" => {
            upsert_operation(state, payload);
        }
        "delete-operation" => {
            let id = s(payload, "requestId").to_string();
            if !id.is_empty() {
                for col in state.snapshot.get_mut("collections").and_then(Value::as_array_mut).into_iter().flatten() {
                    if let Some(items) = col.get_mut("items").and_then(Value::as_array_mut) { items.retain(|i| s(i, "id") != id); }
                }
                state.modal_fields.remove("openapi.selected");
            } else {
                let path = s(payload, "path"); let method = s(payload, "method").to_ascii_lowercase();
                for col in state.snapshot.get_mut("collections").and_then(Value::as_array_mut).into_iter().flatten() {
                    if let Some(items) = col.get_mut("items").and_then(Value::as_array_mut) {
                        items.retain(|i| !(valid_method(s(i, "method")).as_deref() == Some(method.as_str()) && split_url_parts(s(i, "url")).1 == path));
                    }
                }
            }
            state.modal_fields.remove("openapi.selected");
        }
        "upsert-schema" => {
            let name = s(payload, "name").trim().to_string();
            if !valid_component_name(&name) { state.error = Some("Schema 名称不能为空且只能包含字母、数字、下划线、短横线或点".into()); return; }
            let text = payload.get("schemaText").and_then(Value::as_str).unwrap_or("");
            let schema: Value = match serde_json::from_str::<Value>(text) { Ok(v) if v.is_object() => v, _ => { state.error = Some("Schema 必须是合法 JSON 对象".into()); return; } };
            let old_name = s(payload, "oldName");
            let mut renamed = false;
            if !old_name.is_empty() && old_name != name {
                if state.snapshot.get("dataModels").and_then(Value::as_array).into_iter().flatten().any(|m| s(m, "name") == name) {
                    state.error = Some(format!("Schema「{name}」已存在，不能重命名为同名组件")); return;
                }
                rename_schema_references(&mut state.snapshot, old_name, &name);
                renamed = true;
            }
            let models = state.snapshot.get_mut("dataModels").and_then(Value::as_array_mut);
            let _ = renamed;
            if let Some(models) = models {
                let existing = models.iter_mut().find(|m| s(m, "name") == name || (!old_name.is_empty() && s(m, "name") == old_name));
                if let Some(m) = existing {
                    m["name"] = json!(name);
                    m["schemaText"] = json!(serde_json::to_string_pretty(&rewrite_model_refs(&schema, true)).unwrap_or_default());
                    m["description"] = json!(s(&schema, "description"));
                    state.selected_model = m.get("id").and_then(Value::as_str).map(str::to_string);
                } else {
                    let id = format!("model-oa-{}", slug(&name));
                    models.push(json!({ "id": id, "name": name, "description": s(&schema, "description"), "schemaText": serde_json::to_string_pretty(&rewrite_model_refs(&schema, true)).unwrap_or_default(), "updatedAt": 0 }));
                    state.selected_model = Some(id);
                }
            }
        }
        "delete-schema" => {
            let name = s(payload, "name");
            if name.is_empty() { return; }
            if let Some(models) = state.snapshot.get_mut("dataModels").and_then(Value::as_array_mut) { models.retain(|m| s(m, "name") != name); }
            ensure_spec(&mut state.snapshot)["extraSchemas"].as_object_mut().map(|m| m.remove(name));
            if state.modal_fields.get("openapi.selected").map(String::as_str) == Some(&format!("schema:{name}")) {
                state.modal_fields.remove("openapi.selected");
            }
        }
        _ => {}
    }
}

fn valid_component_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

fn rename_schema_references(snapshot: &mut Value, old: &str, new: &str) {
    fn walk(value: &mut Value, old: &str, new: &str) {
        match value {
            Value::Array(items) => for v in items { walk(v, old, new); },
            Value::Object(map) => {
                if let Some(Value::String(r)) = map.get_mut("$ref") {
                    if *r == format!("model://{old}") || *r == format!("#/components/schemas/{old}") { *r = format!("model://{new}"); }
                }
                for v in map.values_mut() { walk(v, old, new); }
            }
            _ => {}
        }
    }
    walk(snapshot, old, new);
}

fn request_id_non_empty(payload: &Value) -> Option<&str> {
    payload.get("requestId").and_then(Value::as_str).filter(|id| !id.is_empty())
}

fn upsert_operation(state: &mut crate::workspace::WorkspaceSnapshot, payload: &Value) {
    let method = match valid_method(s(payload, "method")) {
        Some(m) => m,
        None => { state.error = Some("不支持的 HTTP 方法".into()); return; }
    };
    let mut path = s(payload, "path").trim().to_string();
    if !path.starts_with('/') { path = format!("/{path}"); }
    if path == "/" || !path.starts_with('/') { state.error = Some("Path 不能为空且必须以 / 开头".into()); return; }
    let summary = s(payload, "summary").trim().to_string();
    let operation_id = s(payload, "operationId").trim().to_string();
    let operation_id = if operation_id.is_empty() {
        payload.get("operation").and_then(|o| o.get("operationId")).and_then(Value::as_str).unwrap_or("").trim().to_string()
    } else { operation_id };
    if !operation_id.is_empty() {
        let duplicate = state.snapshot.get("collections").and_then(Value::as_array).into_iter().flatten()
            .flat_map(|c| arr(c, "items").iter())
            .filter(|item| Some(s(item, "id")) != request_id_non_empty(payload))
            .any(|item| item.get("openapiOperation").and_then(|o| o.get("operationId")).and_then(Value::as_str) == Some(operation_id.as_str()));
        if duplicate { state.error = Some(format!("operationId「{operation_id}」已存在，不能重复")); return; }
    }
    let request_id = s(payload, "requestId");
    let op = payload.get("operation").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut op = Value::Object(op);
    op["summary"] = json!(summary);
    if operation_id.is_empty() {
        op.as_object_mut().map(|m| m.remove("operationId"));
    } else {
        op["operationId"] = json!(operation_id);
    }
    if !s(payload, "description").is_empty() { op["description"] = json!(s(payload, "description")); }
    if let Some(folder) = payload.get("folder").and_then(Value::as_str).filter(|f| !f.is_empty()) { op["tags"] = json!([folder]); }
    if !op.get("responses").and_then(Value::as_object).is_some_and(|m| !m.is_empty()) {
        op["responses"] = json!({ "200": { "description": "OK" } });
    }
    let base_url = payload.get("serverUrl").and_then(Value::as_str).unwrap_or("");
    let new_id = if request_id.is_empty() { format!("req-oa-{}-{}", slug(&path), state.generation.max(1)) } else { request_id.to_string() };

    // Check method+path uniqueness excluding the edited request.
    let clash = state.snapshot.get("collections").and_then(Value::as_array).into_iter().flatten()
        .flat_map(|c| arr(c, "items").iter())
        .any(|item| s(item, "id") != new_id && valid_method(s(item, "method")).as_deref() == Some(method.as_str()) && split_url_parts(s(item, "url")).1 == path);
    if clash { state.error = Some(format!("{method} {path} 已存在")); return; }

    let mut item = state.snapshot.get("collections").and_then(Value::as_array).into_iter().flatten()
        .flat_map(|c| arr(c, "items").iter()).find(|i| s(i, "id") == new_id).cloned()
        .unwrap_or_else(|| json!({ "id": new_id, "name": if summary.is_empty() { method.to_uppercase() } else { summary.clone() }, "method": method, "url": format!("{base_url}{path}"), "headers": [], "query": [], "pathVariables": [], "body": { "type": "none" }, "auth": { "type": "none" } }));
    sync_item_from_operation(&mut item, &path, &method, &op, base_url);
    if item.get("name").and_then(Value::as_str).unwrap_or("").is_empty() { item["name"] = json!(if summary.is_empty() { format!("{} {}", method.to_uppercase(), path) } else { summary.clone() }); }

    if !request_id.is_empty() {
        for col in state.snapshot.get_mut("collections").and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(items) = col.get_mut("items").and_then(Value::as_array_mut) { items.retain(|i| s(i, "id") != request_id); }
        }
    }
    if let Some(col) = target_collection_mut(&mut state.snapshot) {
        col.get_mut("items").and_then(Value::as_array_mut).map(|items| items.push(item));
    } else {
        state.snapshot["collections"] = json!([{ "id": "col-openapi", "name": "OpenAPI", "items": [item], "folders": [] }]);
    }
    state.modal_fields.insert("openapi.selected".into(), format!("op:{path}:{method}"));
}

/// Import a spec document directly into the current workspace through the
/// shared transfer parser, then attach non-request metadata and exact schemas.
pub fn apply_import_document(state: &mut crate::workspace::WorkspaceSnapshot, doc: &Value) {
    if doc.get("openapi").is_none() { state.error = Some("文档缺少 openapi 版本字段".into()); return; }
    let issues = lint_document(doc);
    if issues.iter().any(|i| i.severity == LintSeverity::Error) {
        state.error = Some(format!("OpenAPI 校验未通过：{}（共 {} 个问题）", issues[0].message, issues.len()));
        return;
    }
    let text = serde_json::to_string(doc).unwrap_or_default();
    match crate::transfer::parse_import(&text, "openapi") {
        Ok(parsed) => {
            let target = crate::transfer::ImportTarget {
                collection_id: None,
                new_collection_name: doc.get("info").and_then(|i| i.get("title")).and_then(Value::as_str).map(str::to_string),
                folder_mode: "keep".into(),
                folder: String::new(),
                preserve_source_folders: true,
            };
            let (mut next, _) = crate::transfer::apply_import(&state.snapshot, &parsed, &target, "openapi");
            let spec = ensure_spec(&mut next);
            spec["info"] = doc.get("info").cloned().unwrap_or(json!({}));
            spec["servers"] = doc.get("servers").cloned().unwrap_or(json!([]));
            spec["security"] = doc.get("security").cloned().unwrap_or(json!([]));
            if let Some(schemes) = doc.get("components").and_then(|c| c.get("securitySchemes")) {
                spec["securitySchemes"] = schemes.clone();
            }
            state.snapshot = next;
            state.modal_fields.insert("openapi.selected".into(), "root".into());
        }
        Err(error) => state.error = Some(format!("OpenAPI 导入失败：{error}")),
    }
}

/// Attach a request id to tree rows whose method+path matches a workspace item.
pub fn enrich_tree(doc: &Value, snapshot: &Value) -> Vec<TreeNode> {
    let mut nodes = build_tree(doc);
    for node in &mut nodes {
        if node.kind != "operation" { continue; }
        for col in arr(snapshot, "collections") {
            for item in arr(col, "items") {
                if valid_method(s(item, "method")).as_deref() == Some(node.method.as_str()) && split_url_parts(s(item, "url")).1 == node.path {
                    node.request_id = item.get("id").and_then(Value::as_str).map(str::to_string);
                }
            }
        }
    }
    nodes
}

pub fn operation_value(doc: &Value, path: &str, method: &str) -> Value {
    doc.get("paths").and_then(|p| p.get(path)).and_then(|i| i.get(method)).cloned().unwrap_or(Value::Null)
}

pub fn schema_value(doc: &Value, name: &str) -> Value {
    doc.get("components").and_then(|c| c.get("schemas")).and_then(|s| s.get(name)).cloned().unwrap_or(Value::Null)
}

pub fn decode_pointer(value: &str) -> String { value.replace("~1", "/").replace("~0", "~") }

pub fn export_for_render(snapshot: &Value, version: &str) -> String {
    let safe = crate::redact::redact_snapshot(snapshot);
    serde_json::to_string_pretty(&build_openapi_document(&safe, version)).unwrap_or_else(|_| "{}".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Intent;

    fn state_with_doc() -> crate::workspace::WorkspaceSnapshot {
        let mut state = crate::workspace::WorkspaceSnapshot::default();
        state.snapshot = json!({
            "version": 1, "collections": [{ "id": "c1", "name": "Pets", "items": [
                { "id": "r1", "name": "List pets", "method": "GET", "url": "https://api.test/pets", "headers": [], "query": [{ "id": "q1", "key": "limit", "value": "10", "enabled": true }], "auth": { "type": "bearer", "token": "t" } },
            ] }], "environments": [], "dataModels": [{ "id": "m1", "name": "Pet", "schemaText": "{\"type\":\"object\",\"required\":[\"id\"],\"properties\":{\"id\":{\"type\":\"string\"}}}" }]
        });
        state
    }

    #[test]
    fn document_tree_and_lint_cover_operations_schemas_and_refs() {
        let state = state_with_doc();
        let doc = build_openapi_document(&state.snapshot, "3.0.3");
        let tree = build_tree(&doc);
        assert!(tree.iter().any(|n| n.kind == "operation" && n.method == "get"));
        assert!(tree.iter().any(|n| n.kind == "schema" && n.schema_name == "Pet"));
        assert!(!lint_document(&doc).iter().any(|i| i.severity == LintSeverity::Error));

        let mut bad = doc.clone();
        bad["paths"]["/pets"]["get"]["operationId"] = json!("dup");
        bad["paths"]["/pets"]["post"] = json!({ "operationId": "dup", "summary": "", "responses": { "200": { "description": "ok", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Missing" } } } } } });
        bad["paths"]["/pets"]["post"]["parameters"] = json!([{ "name": "id", "in": "path", "required": false }]);
        bad["components"]["securitySchemes"] = json!({ "bearerAuth": { "type": "http", "scheme": "bearer" } });
        bad["security"] = json!([{ "missingAuth": [] }]);
        let codes: Vec<String> = lint_document(&bad).into_iter().map(|i| i.code).collect();
        for expected in ["operation.duplicateId", "operation.noSummary", "ref.missing", "param.pathRequired", "security.unknownScheme"] {
            assert!(codes.iter().any(|c| c == expected), "missing {expected} in {codes:?}");
        }
    }

    #[test]
    fn crud_and_openapi_export_round_trip_stays_on_workspace_requests() {
        smol::block_on(async {
            let mut state = state_with_doc();
            state = crate::workspace::apply(1, state, Intent::OpenApiOp(json!({
                "op": "upsert-operation", "method": "POST", "path": "/pets", "summary": "Create pet", "operationId": "createPet",
                "description": "Creates a pet", "folder": "pets", "serverUrl": "https://api.test",
                "operation": { "requestBody": { "required": true, "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Pet" } } } } }
            }))).await;
            assert!(state.error.is_none(), "{:?}", state.error);
            let items = state.snapshot["collections"][0]["items"].as_array().unwrap();
            assert_eq!(items.len(), 2);
            let created_id = items.last().unwrap()["id"].as_str().unwrap().to_string();

            state = crate::workspace::apply(2, state, Intent::OpenApiOp(json!({
                "op": "upsert-operation", "requestId": created_id, "method": "POST", "path": "/pets/{id}", "summary": "Update pet", "operationId": "updatePet"
            }))).await;
            assert!(state.error.is_none(), "{:?}", state.error);
            assert_eq!(state.snapshot["collections"][0]["items"].as_array().unwrap().len(), 2);

            state = crate::workspace::apply(3, state, Intent::OpenApiOp(json!({
                "op": "upsert-schema", "name": "Pet", "schemaText": "{\"type\":\"object\",\"properties\":{\"name\":{\"type\":\"string\"}}}"
            }))).await;
            assert!(state.error.is_none(), "{:?}", state.error);
            let exported = export_for_render(&state.snapshot, "3.1.0");
            let parsed: Value = serde_json::from_str(&exported).unwrap();
            assert_eq!(parsed["openapi"], "3.1.0");
            assert_eq!(parsed["info"]["title"], "Pets");
            assert!(parsed["paths"]["/pets/{id}"]["post"].is_object());
            assert_eq!(parsed["components"]["schemas"]["Pet"]["properties"]["name"]["type"], "string");

            state = crate::workspace::apply(4, state, Intent::OpenApiOp(json!({
                "op": "delete-operation", "requestId": created_id
            }))).await;
            assert_eq!(state.snapshot["collections"][0]["items"].as_array().unwrap().len(), 1);
        });
    }

    #[test]
    fn validation_blocks_bad_methods_and_duplicate_operation_ids() {
        smol::block_on(async {
            let mut state = state_with_doc();
            state = crate::workspace::apply(1, state, Intent::OpenApiOp(json!({
                "op": "upsert-operation", "method": "BREW", "path": "/x"
            }))).await;
            assert!(state.error.is_some());
            state = crate::workspace::apply(2, state, Intent::OpenApiOp(json!({
                "op": "upsert-operation", "requestId": "r1", "method": "GET", "path": "/pets", "summary": "List", "operation": { "operationId": "listPets" }
            }))).await;
            assert!(state.error.is_none(), "{:?}", state.error);
            state = crate::workspace::apply(3, state, Intent::OpenApiOp(json!({
                "op": "upsert-operation", "method": "GET", "path": "/third", "operation": { "operationId": "listPets" }
            }))).await;
            assert!(state.error.is_some());
        });
    }
}
