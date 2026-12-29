//! Pure request-documentation model mirroring the Web helpers used by
//! `ApiDocView` (`src/lib/docDefaults.ts`, `responseExamples.ts`,
//! `responseParams.ts`, `docs.ts`). Persisted shape lives in `draft.doc`.

use std::collections::HashSet;

use serde_json::{Map, Value, json};

pub const MAX_RESPONSE_PARAMS: usize = 200;
const MAX_TEXT: usize = 2000;
const MAX_NAME: usize = 300;
const MAX_TYPE: usize = 120;
const MAX_EXAMPLE: usize = 1000;
const MAX_EXAMPLE_CHARS: usize = 300;
const MAX_DEPTH: usize = 8;

pub const DOC_STATUSES: [&str; 4] = ["开发中", "联调中", "已完成", "已废弃"];

pub fn empty_doc() -> Value {
    json!({
        "summary": "",
        "description": "",
        "owner": "",
        "status": "开发中",
        "tags": [],
        "paramMeta": {},
        "responses": [],
        "updatedAt": 0,
    })
}

pub fn empty_param_meta() -> Value {
    json!({ "type": "string", "required": false, "description": "", "example": "" })
}

/// `draft.doc` normalized against `emptyDoc()` (never hides the doc view).
pub fn doc_of(draft: &Value) -> Value {
    let mut doc = empty_doc();
    if let Some(stored) = draft.get("doc").and_then(Value::as_object) {
        let Some(target) = doc.as_object_mut() else { return doc };
        for (key, value) in stored {
            if key == "paramMeta" {
                if value.is_object() {
                    target.insert(key.clone(), value.clone());
                }
            } else if key == "responses" {
                if value.is_array() {
                    target.insert(key.clone(), value.clone());
                }
            } else if !value.is_null() {
                target.insert(key.clone(), value.clone());
            }
        }
    }
    doc
}

pub fn param_meta_for(doc: &Value, key: &str, value: &str) -> Value {
    let mut meta = empty_param_meta();
    if let (Some(target), Some(stored)) = (
        meta.as_object_mut(),
        doc.get("paramMeta").and_then(Value::as_object).and_then(|map| map.get(key)).and_then(Value::as_object),
    ) {
        for (field, entry) in stored {
            target.insert(field.clone(), entry.clone());
        }
    }
    let example_empty = meta.get("example").and_then(Value::as_str).unwrap_or("").is_empty();
    if example_empty && !value.is_empty()
        && let Some(obj) = meta.as_object_mut()
    {
        obj.insert("example".into(), Value::String(value.to_string()));
    }
    meta
}

fn text_slice(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}

fn field_text(row: &Map<String, Value>, key: &str, max: usize) -> String {
    row.get(key).and_then(Value::as_str).map(|text| text_slice(text, max)).unwrap_or_default()
}

pub fn empty_response_param(location: &str, id: String) -> Value {
    json!({
        "id": id,
        "name": "",
        "location": if location == "header" { "header" } else { "body" },
        "type": "string",
        "required": false,
        "example": "",
        "description": "",
    })
}

/// Bounded normalization mirroring Web `normalizeResponseParams`.
pub fn normalize_response_params(raw: Option<&Value>) -> Vec<Value> {
    let mut out = Vec::new();
    let Some(entries) = raw.and_then(Value::as_array) else { return out; };
    for (index, entry) in entries.iter().take(MAX_RESPONSE_PARAMS).enumerate() {
        let Some(item) = entry.as_object() else { continue; };
        let id = item.get("id").and_then(Value::as_str).filter(|id| !id.is_empty())
            .map(|id| text_slice(id, 128))
            .unwrap_or_else(|| format!("rparam-{}", index + 1));
        let location = if item.get("location").and_then(Value::as_str) == Some("header") { "header" } else { "body" };
        let type_text = field_text(item, "type", MAX_TYPE);
        let type_text = if type_text.is_empty() { "string".to_string() } else { type_text };
        out.push(json!({
            "id": id,
            "name": field_text(item, "name", MAX_NAME),
            "location": location,
            "type": type_text,
            "required": item.get("required").and_then(Value::as_bool).unwrap_or(false),
            "example": field_text(item, "example", MAX_EXAMPLE),
            "description": field_text(item, "description", MAX_TEXT),
        }));
    }
    out
}

pub fn infer_response_type(value: &Value) -> String {
    match value {
        Value::Null => "any".into(),
        Value::Array(items) => {
            if let Some(first) = items.first() {
                format!("array<{}>", infer_response_type(first))
            } else {
                "array".into()
            }
        }
        Value::Number(number) => {
            if number.is_i64() || number.is_u64() { "integer".into() } else { "number".into() }
        }
        Value::Bool(_) => "boolean".into(),
        Value::Object(_) => "object".into(),
        Value::String(_) => "string".into(),
    }
}

fn format_example(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text_slice(text, MAX_EXAMPLE_CHARS),
        other => text_slice(&other.to_string(), MAX_EXAMPLE_CHARS),
    }
}

fn sensitive_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let leaf = lower.rsplit('.').next().unwrap_or(&lower);
    let leaf = leaf.trim_end_matches(|c: char| c == ']' || c.is_ascii_digit());
    let leaf = leaf.trim_end_matches('[').trim_end_matches(|c: char| c == ']' || c.is_ascii_digit());
    const KEYWORDS: [&str; 14] = [
        "token", "secret", "password", "passwd", "authorization", "credential",
        "cookie", "session", "private_key", "private-key", "privatekey",
        "apikey", "api_key", "api-key",
    ];
    KEYWORDS.iter().any(|keyword| leaf.contains(keyword))
}

fn infer_leaf_row(path: &str, type_name: &str, example: String) -> Value {
    json!({
        "id": "",
        "name": path,
        "location": "body",
        "type": type_name,
        "required": false,
        "example": if sensitive_name(path) { String::new() } else { text_slice(&example, MAX_EXAMPLE) },
        "description": "",
    })
}

fn is_container(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.first().is_some_and(is_container),
        Value::Object(map) => !map.is_empty(),
        _ => false,
    }
}

fn flatten_response(value: &Value, path: &str, depth: usize, rows: &mut Vec<Value>) {
    if rows.len() >= MAX_RESPONSE_PARAMS || depth > MAX_DEPTH {
        return;
    }
    match value {
        Value::Array(items) => {
            if items.is_empty() {
                rows.push(infer_leaf_row(path, "array", "[]".into()));
                return;
            }
            if is_container(&items[0]) {
                flatten_response(&items[0], &format!("{path}[0]"), depth + 1, rows);
            } else {
                rows.push(infer_leaf_row(path, &infer_response_type(value), format_example(value)));
            }
        }
        Value::Object(map) => {
            if map.is_empty() {
                rows.push(infer_leaf_row(path, "object", "{}".into()));
                return;
            }
            for (key, child) in map {
                if rows.len() >= MAX_RESPONSE_PARAMS {
                    return;
                }
                let next = if path.is_empty() { key.clone() } else { format!("{path}.{key}") };
                flatten_response(child, &next, depth + 1, rows);
            }
        }
        scalar => {
            let path = if path.is_empty() { "(根)" } else { path };
            rows.push(infer_leaf_row(path, &infer_response_type(scalar), format_example(scalar)));
        }
    }
}

/// Web `deriveResponseParams`.
pub fn derive_response_params(body: &str, content_type: &str) -> Vec<Value> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let lower_ct = content_type.to_ascii_lowercase();
    if !lower_ct.contains("json") && !trimmed.starts_with('{') && !trimmed.starts_with('[') {
        return Vec::new();
    }
    let Ok(parsed) = serde_json::from_str::<Value>(trimmed) else { return Vec::new(); };
    if !parsed.is_object() && !parsed.is_array() {
        return Vec::new();
    }
    let mut rows = Vec::new();
    flatten_response(&parsed, "", 0, &mut rows);
    rows
}

/// Web `mergeResponseParams`: keep existing rows (hand-written definitions
/// survive regeneration) and append newly derived fields.
pub fn merge_response_params(existing: &[Value], derived: &[Value]) -> Vec<Value> {
    let key_of = |row: &Value| format!(
        "{}:{}",
        row.get("location").and_then(Value::as_str).unwrap_or("body"),
        row.get("name").and_then(Value::as_str).unwrap_or(""),
    );
    let mut used: Vec<bool> = vec![false; existing.len()];
    let mut out: Vec<Value> = Vec::new();
    for row in derived {
        if out.len() >= MAX_RESPONSE_PARAMS {
            break;
        }
        let key = key_of(row);
        if let Some(index) = existing.iter().enumerate()
            .find(|(index, item)| !used[*index] && key_of(item) == key)
            .map(|(index, _)| index)
        {
            used[index] = true;
            out.push(existing[index].clone());
        } else {
            out.push(row.clone());
        }
    }
    for (index, row) in existing.iter().enumerate() {
        if out.len() >= MAX_RESPONSE_PARAMS {
            break;
        }
        if !used[index] {
            out.push(row.clone());
        }
    }
    out
}

/// Web `inheritResponseParams`: reuse descriptions / required marks already
/// written on earlier examples of the same request.
pub fn inherit_response_params(derived: Vec<Value>, previous: &[Vec<Value>]) -> Vec<Value> {
    if previous.is_empty() {
        return derived;
    }
    let key_of = |row: &Value| format!(
        "{}:{}",
        row.get("location").and_then(Value::as_str).unwrap_or("body"),
        row.get("name").and_then(Value::as_str).unwrap_or(""),
    );
    let mut inherited: Vec<(String, Value)> = Vec::new();
    for list in previous.iter().rev() {
        for row in list {
            let key = key_of(row);
            if !inherited.iter().any(|(existing, _)| existing == &key) {
                inherited.push((key, row.clone()));
            }
        }
    }
    if inherited.is_empty() {
        return derived;
    }
    derived.into_iter().map(|row| {
        let key = key_of(&row);
        let Some((_, prev)) = inherited.iter().find(|(existing, _)| existing == &key) else {
            return row;
        };
        let prev_desc = prev.get("description").and_then(Value::as_str).unwrap_or("").trim();
        let next_req = prev.get("required").and_then(Value::as_bool).unwrap_or(false)
            || row.get("required").and_then(Value::as_bool).unwrap_or(false);
        let mut merged = row;
        if let Some(obj) = merged.as_object_mut() {
            if !prev_desc.is_empty() {
                obj.insert("description".into(), Value::String(prev_desc.to_string()));
            }
            obj.insert("required".into(), Value::Bool(next_req));
        }
        merged
    }).collect()
}

/// Web `formatResponseExampleBody`.
pub fn format_response_example_body(body: &str) -> String {
    match serde_json::from_str::<Value>(body) {
        Ok(parsed) => serde_json::to_string_pretty(&parsed).unwrap_or_else(|_| body.to_string()),
        Err(_) => body.to_string(),
    }
}

fn canonical(value: &Value, depth: usize) -> String {
    if depth > 16 {
        return "null".into();
    }
    match value {
        Value::Null => "null".into(),
        Value::String(text) => serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into()),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(|item| canonical(item, depth + 1)).collect();
            format!("[{}]", inner.join(","))
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let inner: Vec<String> = keys.iter().map(|key| {
                format!("{}:{}", serde_json::to_string(key).unwrap_or_else(|_| "\"\"".into()),
                    canonical(&map[*key], depth + 1))
            }).collect();
            format!("{{{}}}", inner.join(","))
        }
    }
}

pub fn response_body_signature(status: u64, body: &str) -> String {
    let text = body.trim();
    if text.is_empty() {
        return format!("{status}|");
    }
    match serde_json::from_str::<Value>(text) {
        Ok(parsed) => format!("{status}|{}", canonical(&parsed, 0)),
        Err(_) => format!("{status}|{text}"),
    }
}

pub fn is_duplicate_response_example(examples: &[Value], status: u64, body: &str) -> bool {
    let signature = response_body_signature(status, body);
    examples.iter().any(|example| {
        let example_status = example.get("status").and_then(Value::as_u64).unwrap_or(0);
        let example_body = example.get("body").and_then(Value::as_str).unwrap_or("");
        response_body_signature(example_status, example_body) == signature
    })
}

pub enum BuiltExample {
    Duplicate,
    Added { doc: Value, example: Value },
}

/// Web `buildResponseExample`: dedupe → derive field rows + inherit notes →
/// assemble the updated `RequestDoc`.
pub fn build_response_example(
    response: &Value,
    base: &Value,
    name: &str,
    description: &str,
    now: u64,
    example_id: String,
) -> BuiltExample {
    let status = response.get("status").and_then(Value::as_u64).unwrap_or(0);
    let raw_body = response.get("body").and_then(Value::as_str).unwrap_or("");
    let truncated = response.get("truncated").and_then(Value::as_bool).unwrap_or(false);
    let existing: Vec<Value> = base.get("responses").and_then(Value::as_array).cloned().unwrap_or_default();
    if is_duplicate_response_example(&existing, status, raw_body) {
        return BuiltExample::Duplicate;
    }
    let content_type = response.get("headers").and_then(Value::as_array)
        .and_then(|headers| headers.iter().find_map(|header| {
            let header_name = header.get("name").and_then(Value::as_str).unwrap_or("");
            header_name.eq_ignore_ascii_case("content-type")
                .then(|| header.get("value").and_then(Value::as_str).unwrap_or("").to_string())
        }))
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "application/json".to_string());
    let stored_body = if truncated { raw_body.to_string() } else { format_response_example_body(raw_body) };
    let previous: Vec<Vec<Value>> = existing.iter().map(|item| {
        normalize_response_params(item.get("params"))
    }).collect();
    let derived = derive_response_params(raw_body, &content_type);
    let params = normalize_response_params(Some(&Value::Array(inherit_response_params(derived, &previous))));
    let example = json!({
        "id": example_id,
        "name": name,
        "status": status,
        "contentType": content_type,
        "body": stored_body,
        "description": description,
        "params": params,
    });
    let mut doc = base.clone();
    if !doc.is_object() {
        doc = empty_doc();
    }
    if let Some(obj) = doc.as_object_mut() {
        let mut responses = existing;
        responses.push(example.clone());
        obj.insert("responses".into(), Value::Array(responses));
        obj.insert("updatedAt".into(), Value::from(now));
    }
    BuiltExample::Added { doc, example }
}

/// Web `responseExampleHint`.
pub fn response_example_hint(result: &str, variant: &str) -> String {
    match (result, variant) {
        ("added", "case") => "已新增一条返回示例，可在所属接口的「文档」标签查看与编辑（字段说明沿用了之前的示例）".into(),
        ("added", _) => "已新增一条返回示例，并按响应体生成响应参数表（字段说明沿用已有示例）".into(),
        ("duplicate", "case") => "这条响应与已有示例的数据完全一致，没有重复保存".into(),
        ("duplicate", _) => "当前响应与已有示例的数据完全一致，没有重复保存".into(),
        (_, "case") => "保存失败：没有可用的响应或找不到所属接口".into(),
        _ => "先发送一次请求再保存示例".into(),
    }
}

// ------------------------------------------------------ request doc tables

#[derive(Clone, Debug)]
pub struct BodyFieldRow {
    pub path: String,
    pub name: String,
    pub value: String,
    pub type_name: String,
}

pub fn flatten_json_fields(value: &Value, prefix: &str, out: &mut Vec<BodyFieldRow>) {
    match value {
        Value::Array(items) => {
            if items.is_empty() {
                out.push(BodyFieldRow { path: prefix.into(), name: prefix.into(), value: "[]".into(), type_name: "array".into() });
                return;
            }
            for (index, item) in items.iter().take(3).enumerate() {
                flatten_json_fields(item, &format!("{prefix}[{index}]"), out);
            }
            if items.len() > 3 {
                out.push(BodyFieldRow {
                    path: format!("{prefix}[…]"), name: format!("{prefix}[…]"),
                    value: format!("共 {} 项", items.len()), type_name: "array".into(),
                });
            }
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push(BodyFieldRow { path: prefix.into(), name: prefix.into(), value: "{}".into(), type_name: "object".into() });
                return;
            }
            for (key, child) in map {
                let next = if prefix.is_empty() { key.clone() } else { format!("{prefix}.{key}") };
                flatten_json_fields(child, &next, out);
            }
        }
        Value::Null => out.push(BodyFieldRow { path: prefix.into(), name: prefix.into(), value: "null".into(), type_name: "null".into() }),
        Value::Bool(flag) => out.push(BodyFieldRow { path: prefix.into(), name: prefix.into(), value: flag.to_string(), type_name: "boolean".into() }),
        Value::Number(number) => out.push(BodyFieldRow { path: prefix.into(), name: prefix.into(), value: number.to_string(), type_name: "number".into() }),
        Value::String(text) => out.push(BodyFieldRow { path: prefix.into(), name: prefix.into(), value: text.clone(), type_name: "string".into() }),
    }
}

pub fn body_field_rows(body: &Value) -> Vec<BodyFieldRow> {
    let kind = body.get("type").and_then(Value::as_str).unwrap_or("none");
    let content = body.get("content").and_then(Value::as_str).unwrap_or("");
    match kind {
        "none" => Vec::new(),
        "json" => {
            let mut out = Vec::new();
            match serde_json::from_str::<Value>(content) {
                Ok(parsed) => flatten_json_fields(&parsed, "", &mut out),
                Err(_) => out.push(BodyFieldRow { path: "body".into(), name: "body".into(), value: content.to_string(), type_name: "invalid json".into() }),
            }
            out
        }
        "raw" => {
            let content_type = body.get("contentType").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("text");
            vec![BodyFieldRow { path: "content".into(), name: "content".into(), value: content.to_string(), type_name: content_type.to_string() }]
        }
        "formUrlEncoded" | "formData" => body.get("items").and_then(Value::as_array).into_iter().flatten()
            .filter_map(|item| {
                let key = item.get("key").and_then(Value::as_str).unwrap_or("");
                if key.trim().is_empty() {
                    return None;
                }
                let id = item.get("id").and_then(Value::as_str).unwrap_or(key).to_string();
                let is_file = item.get("file").and_then(Value::as_bool).unwrap_or(false);
                let value = if is_file {
                    let file_name = item.get("fileName").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("binary");
                    format!("<file:{file_name}>")
                } else {
                    item.get("value").and_then(Value::as_str).unwrap_or("").to_string()
                };
                Some(BodyFieldRow {
                    path: id,
                    name: key.to_string(),
                    value,
                    type_name: if is_file { "file" } else { "string" }.into(),
                })
            })
            .collect(),
        "binary" => {
            let file_name = body.get("fileName").and_then(Value::as_str).unwrap_or("");
            let content_type = body.get("contentType").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("binary");
            vec![BodyFieldRow { path: "file".into(), name: "file".into(), value: format!("<file:{file_name}>"), type_name: content_type.to_string() }]
        }
        "graphql" => vec![
            BodyFieldRow {
                path: "query".into(), name: "query".into(),
                value: body.get("query").and_then(Value::as_str).unwrap_or("").to_string(),
                type_name: "graphql".into(),
            },
            BodyFieldRow {
                path: "variables".into(), name: "variables".into(),
                value: body.get("variables").and_then(Value::as_str).unwrap_or("").to_string(),
                type_name: "json".into(),
            },
        ],
        _ => Vec::new(),
    }
}

/// Web `containerFieldRows`: synthesize editable rows for array/object
/// container paths derived from leaf rows.
pub fn container_field_rows(fields: &[BodyFieldRow]) -> Vec<BodyFieldRow> {
    let mut containers: Vec<(String, &'static str)> = Vec::new();
    for field in fields {
        let parts: Vec<&str> = field.path.split('.').collect();
        let mut prefix = String::new();
        for (index, part) in parts.iter().enumerate() {
            let bracket = part.find('[');
            let base = match bracket {
                Some(pos) => &part[..pos],
                None => part,
            };
            if base.is_empty() {
                continue;
            }
            prefix = if prefix.is_empty() { base.to_string() } else { format!("{prefix}.{base}") };
            let has_index = bracket.is_some();
            let is_last = index + 1 == parts.len();
            if !has_index && is_last {
                continue;
            }
            let kind = if has_index { "array" } else { "object" };
            match containers.iter_mut().find(|(existing, _)| existing == &prefix) {
                Some(entry) => {
                    if kind == "array" {
                        entry.1 = "array";
                    }
                }
                None => containers.push((prefix.clone(), kind)),
            }
        }
    }
    containers.into_iter()
        .map(|(path, kind)| BodyFieldRow { path: path.clone(), name: path, value: String::new(), type_name: kind.into() })
        .collect()
}

#[derive(Clone, Debug)]
pub struct ParamRow {
    pub key: String,
    pub location: &'static str,
    pub name: String,
    pub value: String,
    pub type_name: String,
    pub meta: Value,
}

#[derive(Clone, Debug)]
pub struct ParamSection {
    pub location: &'static str,
    pub label: &'static str,
    pub rows: Vec<ParamRow>,
}

/// Web `deriveParamSections` (Query / Header / Body rows + doc metadata).
pub fn derive_param_sections(draft: &Value, doc: &Value) -> Vec<ParamSection> {
    let meta = |key: &str, value: &str| param_meta_for(doc, key, value);
    let query: Vec<ParamRow> = draft.get("query").and_then(Value::as_array).into_iter().flatten()
        .filter_map(|row| {
            let key = row.get("key").and_then(Value::as_str).unwrap_or("");
            if key.trim().is_empty() { return None; }
            let id = row.get("id").and_then(Value::as_str).unwrap_or(key);
            let value = row.get("value").and_then(Value::as_str).unwrap_or("");
            Some(ParamRow {
                key: format!("q:{id}"), location: "query", name: key.to_string(),
                value: value.to_string(), type_name: String::new(), meta: meta(&format!("q:{id}"), value),
            })
        }).collect();
    let headers: Vec<ParamRow> = draft.get("headers").and_then(Value::as_array).into_iter().flatten()
        .filter_map(|row| {
            let key = row.get("key").and_then(Value::as_str).unwrap_or("");
            if key.trim().is_empty() { return None; }
            let id = row.get("id").and_then(Value::as_str).unwrap_or(key);
            let value = row.get("value").and_then(Value::as_str).unwrap_or("");
            Some(ParamRow {
                key: format!("h:{id}"), location: "header", name: key.to_string(),
                value: value.to_string(), type_name: String::new(), meta: meta(&format!("h:{id}"), value),
            })
        }).collect();
    let body_spec = draft.get("body").cloned().unwrap_or(Value::Null);
    let is_json = body_spec.get("type").and_then(Value::as_str) == Some("json");
    let fields = body_field_rows(&body_spec);
    let mut all_fields = fields.clone();
    if is_json {
        all_fields.extend(container_field_rows(&fields));
    }
    let body: Vec<ParamRow> = all_fields.into_iter().map(|field| {
        let key = format!("b:{}", field.path);
        let mut meta_value = meta(&key, &field.value);
        if let Some(obj) = meta_value.as_object_mut() {
            obj.insert("type".into(), Value::String(field.type_name.clone()));
        }
        ParamRow {
            key, location: "body", name: field.name, value: field.value,
            type_name: field.type_name, meta: meta_value,
        }
    }).collect();
    vec![
        ParamSection { location: "query", label: "Query 参数", rows: query },
        ParamSection { location: "header", label: "Header 参数", rows: headers },
        ParamSection { location: "body", label: "Body 字段", rows: body },
    ]
}

/// `body.type` label shown as the Body section badge.
pub fn body_type_badge(draft: &Value) -> Option<String> {
    let body = draft.get("body")?;
    match body.get("type").and_then(Value::as_str).unwrap_or("none") {
        "none" => None,
        "json" => Some("application/json".into()),
        "raw" => Some(body.get("contentType").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).unwrap_or("Raw").to_string()),
        "formUrlEncoded" => Some("application/x-www-form-urlencoded".into()),
        "formData" => Some("multipart/form-data".into()),
        "binary" => Some(body.get("contentType").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).unwrap_or("binary").to_string()),
        "graphql" => Some("GraphQL".into()),
        _ => None,
    }
}


// ------------------------------------------------------ schema & tree rows

#[derive(Clone, Debug)]
pub struct SchemaFieldRow {
    pub name: String,
    pub type_name: String,
    pub required: bool,
    pub description: String,
}

/// Web `schemaFieldRows(parseSchemaText(text).schema)`: top-level object
/// properties of a JSON Schema stored on a data model.
pub fn schema_field_rows(schema_text: &str) -> Vec<SchemaFieldRow> {
    let Ok(parsed) = serde_json::from_str::<Value>(schema_text.trim()) else {
        return Vec::new();
    };
    let Some(properties) = parsed.get("properties").and_then(Value::as_object) else {
        return Vec::new();
    };
    let required: HashSet<String> = parsed.get("required").and_then(Value::as_array)
        .into_iter().flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    properties.iter().map(|(name, child)| {
        let type_name = match child.get("type") {
            Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" | "),
            Some(Value::String(text)) => text.clone(),
            _ => "any".into(),
        };
        SchemaFieldRow {
            name: name.clone(),
            type_name,
            required: required.contains(name),
            description: child.get("description").and_then(Value::as_str).unwrap_or("").to_string(),
        }
    }).collect()
}

#[derive(Clone, Debug)]
pub struct ParamTreeRow {
    pub key: String,
    pub label: String,
    pub leaf_name: String,
    pub path: String,
    pub depth: usize,
    pub is_group: bool,
    pub container_type: String,
    /// Index into the flat input row slice; `None` = synthetic parent group.
    pub row_index: Option<usize>,
}

const MAX_TREE_DEPTH: usize = 12;

struct TreeNode {
    label: String,
    path: String,
    array: bool,
    item: Option<usize>,
    container_item: Option<usize>,
    children: Vec<TreeNode>,
}

/// `data.orders[0].total` → `[(data,false),(orders,true),(total,false)]`.
fn split_param_path(name: &str) -> Vec<(String, bool)> {
    let mut tokens: Vec<(String, bool)> = Vec::new();
    for chunk in name.split('.') {
        let text = chunk.trim();
        if text.is_empty() { continue; }
        let bracket = text.find('[');
        let base = bracket.map(|index| &text[..index]).unwrap_or(text);
        let has_index = bracket.is_some_and(|index| {
            let rest = &text[index..];
            rest.find(']').is_some_and(|end| end > 1)
        });
        if !base.is_empty() {
            tokens.push((base.to_string(), has_index));
        } else if has_index && let Some(last) = tokens.last_mut() {
            last.1 = true;
        }
    }
    tokens
}

fn insert_tree_item(roots: &mut Vec<TreeNode>, name: &str, index: usize, body_mode: bool) {
    let tokens = split_param_path(name);
    if tokens.is_empty() { return; }
    let capped = tokens.len().min(MAX_TREE_DEPTH);
    let mut level = roots;
    let mut path = String::new();
    for (position, (label, array)) in tokens.iter().take(MAX_TREE_DEPTH).enumerate() {
        path = if path.is_empty() { label.clone() } else { format!("{path}.{label}") };
        let existing = level.iter().position(|node| node.label == *label);
        let node_index = match existing {
            Some(index) => {
                if *array { level[index].array = true; }
                index
            }
            None => {
                level.push(TreeNode {
                    label: label.clone(), path: path.clone(), array: *array,
                    item: None, container_item: None, children: Vec::new(),
                });
                level.len() - 1
            }
        };
        if position + 1 == capped {
            if body_mode {
                if name == level[node_index].path {
                    level[node_index].container_item = Some(index);
                } else {
                    level[node_index].item = Some(index);
                }
            } else {
                level[node_index].item = Some(index);
            }
        }
        level = &mut level[node_index].children;
    }
}

fn walk_tree(nodes: &[TreeNode], depth: usize, body_mode: bool, out: &mut Vec<ParamTreeRow>) {
    for node in nodes {
        let children = node.children.len();
        let (is_group, container_type) = if body_mode {
            let group = node.array || children > 0;
            (group, if group { if node.array { "array" } else { "object" } } else { "" })
        } else {
            (children > 0, if children > 0 { if node.array { "array<object>" } else { "object" } } else { "" })
        };
        let key = if body_mode {
            format!("{}:{}", if node.array { "arr" } else { "obj" }, node.path)
        } else {
            format!("b:{}", node.path)
        };
        out.push(ParamTreeRow {
            key, label: node.label.clone(), leaf_name: node.label.clone(), path: node.path.clone(),
            depth, is_group, container_type: container_type.to_string(),
            row_index: if body_mode { node.container_item.or(node.item) } else { node.item },
        });
        walk_tree(&node.children, depth + 1, body_mode, out);
    }
}

fn flat_tree_row(index: usize, name: &str, location: &str, body_mode: bool) -> ParamTreeRow {
    ParamTreeRow {
        key: if body_mode { format!("{location}:{name}") } else { format!("h:{name}") },
        label: name.to_string(), leaf_name: name.to_string(), path: name.to_string(),
        depth: 0, is_group: false, container_type: String::new(), row_index: Some(index),
    }
}

/// Web `responseParamTreeRows`: flatten dotted response field paths into a
/// tree; header rows stay flat and are appended after the tree.
pub fn response_param_tree_rows(rows: &[Value]) -> Vec<ParamTreeRow> {
    let mut roots: Vec<TreeNode> = Vec::new();
    let mut headers: Vec<ParamTreeRow> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let name = row.get("name").and_then(Value::as_str).unwrap_or("").trim();
        if name.is_empty() { continue; }
        if row.get("location").and_then(Value::as_str) == Some("header") {
            headers.push(flat_tree_row(index, name, "header", false));
            continue;
        }
        insert_tree_item(&mut roots, name, index, false);
    }
    let mut out = Vec::new();
    walk_tree(&roots, 0, false, &mut out);
    out.extend(headers);
    out
}

/// Web `requestBodyFieldTreeRows`: request Body fields are collapsed into an
/// object/array hierarchy; Query/Header rows stay flat.
pub fn body_param_tree_rows(rows: &[ParamRow]) -> Vec<ParamTreeRow> {
    let mut roots: Vec<TreeNode> = Vec::new();
    let mut flat: Vec<ParamTreeRow> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let name = row.name.trim();
        if name.is_empty() { continue; }
        if row.location == "header" || row.location == "query" {
            flat.push(flat_tree_row(index, name, row.location, true));
            continue;
        }
        insert_tree_item(&mut roots, name, index, true);
    }
    let mut out = Vec::new();
    walk_tree(&roots, 0, true, &mut out);
    out.extend(flat);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doc_defaults_and_param_meta_merge() {
        let draft = json!({});
        assert_eq!(doc_of(&draft)["status"], "开发中");
        assert_eq!(doc_of(&draft)["responses"], json!([]));
        let draft = json!({ "doc": { "owner": "amy", "paramMeta": { "q:1": { "type": "integer", "description": "页数" } } } });
        let doc = doc_of(&draft);
        let meta = param_meta_for(&doc, "q:1", "10");
        assert_eq!(meta["type"], "integer");
        assert_eq!(meta["description"], "页数");
        assert_eq!(meta["example"], "10");
    }

    #[test]
    fn derive_params_and_inherit_notes() {
        let derived = derive_response_params("{\"data\":{\"list\":[{\"id\":1,\"token\":\"secret\"}]},\"ok\":true}", "application/json");
        let names: Vec<&str> = derived.iter().map(|row| row["name"].as_str().unwrap()).collect();
        assert_eq!(names, vec!["data.list[0].id", "data.list[0].token", "ok"]);
        assert_eq!(derived[0]["type"], "integer");
        assert_eq!(derived[1]["example"], "");
        assert_eq!(derived[2]["type"], "boolean");
        assert!(derive_response_params("not json", "text/plain").is_empty());

        let mut previous_with_notes = normalize_response_params(Some(&json!(derived)));
        previous_with_notes[0]["description"] = json!("主键");
        previous_with_notes[0]["required"] = json!(true);
        let next = derive_response_params("{\"data\":{\"list\":[{\"id\":2}]}}", "application/json");
        let merged = inherit_response_params(next, &[previous_with_notes]);
        assert_eq!(merged[0]["description"], "主键");
        assert_eq!(merged[0]["required"], true);
        assert_eq!(merged[0]["example"], "2");
    }

    #[test]
    fn build_response_example_dedupes_and_formats() {
        let base = empty_doc();
        let response = json!({
            "status": 200, "body": "{\"b\":1,\"a\":[1,2]}", "truncated": false,
            "headers": [{ "name": "Content-Type", "value": "application/json; charset=utf-8" }],
        });
        let BuiltExample::Added { doc, example } = build_response_example(&response, &base, "示例 200", "", 100, "ex-1".into()) else {
            panic!("expected added");
        };
        assert_eq!(example["status"], 200);
        assert_eq!(example["name"], "示例 200");
        assert_eq!(example["contentType"], "application/json; charset=utf-8");
        assert!(example["body"].as_str().unwrap().contains("\n  \"a\": ["));
        let params = normalize_response_params(example.get("params"));
        assert_eq!(params.len(), 2);
        assert!(params.iter().any(|row| row["type"] == "array<integer>"));
        let BuiltExample::Duplicate = build_response_example(&response, &doc, "dup", "", 101, "ex-2".into()) else {
            panic!("expected duplicate even with reordered keys");
        };
        let reordered = json!({ "status": 200, "body": "{\"a\":[1,2],\"b\":1}", "headers": [] });
        let BuiltExample::Duplicate = build_response_example(&reordered, &doc, "dup", "", 102, "ex-3".into()) else {
            panic!("reordered JSON must dedupe");
        };
        assert_eq!(response_example_hint("duplicate", "doc"), "当前响应与已有示例的数据完全一致，没有重复保存");
        assert!(response_example_hint("added", "case").contains("所属接口"));
    }

    #[test]
    fn merge_response_params_keeps_manual_rows() {
        let existing = normalize_response_params(Some(&json!([
            { "id": "p1", "name": "id", "location": "body", "type": "integer", "description": "主键" },
            { "id": "p2", "name": "X-Trace", "location": "header" },
        ])));
        let derived = derive_response_params("{\"id\":2,\"name\":\"x\"}", "application/json");
        let merged = normalize_response_params(Some(&Value::Array(merge_response_params(&existing, &derived))));
        let names: Vec<&str> = merged.iter().map(|row| row["name"].as_str().unwrap()).collect();
        assert_eq!(names, vec!["id", "name", "X-Trace"]);
        assert_eq!(merged[0]["description"], "主键");
    }

    #[test]
    fn derive_param_sections_matches_web_rows() {
        let draft = json!({
            "query": [{ "id": "q1", "key": "page", "value": "1" }],
            "headers": [{ "id": "h1", "key": "X-A", "value": "v" }],
            "body": { "type": "json", "content": "{\"list\":[{\"id\":1}],\"name\":\"a\"}" },
        });
        let doc = doc_of(&draft);
        let sections = derive_param_sections(&draft, &doc);
        assert_eq!(sections.len(), 3);
        assert_eq!(sections[0].rows[0].key, "q:q1");
        assert_eq!(sections[0].rows[0].meta["example"], "1");
        assert_eq!(sections[1].rows[0].name, "X-A");
        let body_names: Vec<&str> = sections[2].rows.iter().map(|row| row.name.as_str()).collect();
        assert!(body_names.contains(&"list[0].id"));
        assert!(body_names.contains(&"list"));
        assert_eq!(body_type_badge(&draft).as_deref(), Some("application/json"));
        assert_eq!(body_type_badge(&json!({ "body": { "type": "none" } })), None);
    }
}

#[cfg(test)]
mod tree_tests {
    use super::*;

    #[test]
    fn schema_field_rows_parses_properties() {
        let rows = schema_field_rows(r#"{"type":"object","required":["id"],"properties":{"id":{"type":"integer","description":"主键"},"tag":{"type":["string","null"]}}}"#);
        assert_eq!(rows.len(), 2);
        let id = rows.iter().find(|row| row.name == "id").unwrap();
        assert_eq!(id.type_name, "integer");
        assert!(id.required);
        assert_eq!(id.description, "主键");
        let tag = rows.iter().find(|row| row.name == "tag").unwrap();
        assert_eq!(tag.type_name, "string | null");
        assert!(!tag.required);
        assert!(schema_field_rows("not json").is_empty());
    }

    #[test]
    fn response_tree_groups_nested_paths_and_keeps_headers() {
        let rows = vec![
            json!({ "name": "data.list[0].id", "location": "body" }),
            json!({ "name": "data.list[0].name", "location": "body" }),
            json!({ "name": "X-Trace", "location": "header" }),
        ];
        let tree = response_param_tree_rows(&rows);
        let labels: Vec<&str> = tree.iter().map(|row| row.label.as_str()).collect();
        assert_eq!(labels, vec!["data", "list", "id", "name", "X-Trace"]);
        assert!(tree[0].is_group);
        assert_eq!(tree[0].container_type, "object");
        assert_eq!(tree[1].container_type, "array<object>");
        assert_eq!(tree[2].row_index, Some(0));
        assert_eq!(tree[4].row_index, Some(2));
        assert_eq!(tree[4].depth, 0);
    }

    #[test]
    fn body_tree_prefers_container_rows() {
        let rows = vec![
            ParamRow { key: "b:list".into(), location: "body", name: "list".into(), value: "x".into(), type_name: "array".into(), meta: json!({}) },
            ParamRow { key: "b:list[0].id".into(), location: "body", name: "list[0].id".into(), value: "1".into(), type_name: "integer".into(), meta: json!({}) },
            ParamRow { key: "q:q1".into(), location: "query", name: "page".into(), value: "1".into(), type_name: String::new(), meta: json!({}) },
        ];
        let tree = body_param_tree_rows(&rows);
        let list = &tree[0];
        assert_eq!(list.label, "list");
        assert!(list.is_group);
        assert_eq!(list.container_type, "array");
        assert_eq!(list.row_index, Some(0));
        assert_eq!(tree[1].label, "id");
        assert_eq!(tree[1].row_index, Some(1));
        assert_eq!(tree[2].label, "page");
        assert_eq!(tree[2].path, "page");
    }
}
