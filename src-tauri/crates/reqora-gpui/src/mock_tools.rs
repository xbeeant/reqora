//! Pure mock helpers mirrored from Web `lib/mockLog.ts`, `lib/mock.ts` and
//! the rule editor's condition/header text forms. No clock, no network, no
//! workspace mutation so every function is deterministic and unit-testable.

use serde_json::{Value, json};

pub const MOCK_CONDITION_SOURCES: [&str; 4] = ["query", "header", "body", "cookie"];
pub const MOCK_CONDITION_OPS: [&str; 4] = ["eq", "ne", "exists", "contains"];
pub const MOCK_SUPPORTED_METHODS: [&str; 7] =
    ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
pub const MOCK_MAX_CONDITIONS: usize = 64;
pub const MOCK_MAX_HEADERS: usize = 64;

/// Civil date + time from Unix milliseconds, formatted like JS
/// `Date.toISOString()` (`YYYY-MM-DDTHH:MM:SS.mmmZ`).
pub fn iso8601_utc(ms: u64) -> String {
    let millis = ms % 1000;
    let total_secs = ms / 1000;
    let secs = total_secs % 60;
    let mins = (total_secs / 60) % 60;
    let hours = (total_secs / 3600) % 24;
    let days = (total_secs / 86_400) as i64;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    format!("{year:04}-{month:02}-{day:02}T{hours:02}:{mins:02}:{secs:02}.{millis:03}Z")
}

fn csv_cell(value: &str) -> String {
    if value.contains(',') || value.contains('"') || value.contains('\r') || value.contains('\n') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

/// Serialize the access log without changing entry order. Mirrors
/// `serializeMockLog` shapes (pretty JSON, JSONL with trailing newline, CSV
/// with `at` ISO timestamps and RFC 4180 quoting).
pub fn serialize_mock_log(entries: &[Value], format: &str) -> String {
    match format {
        "jsonl" => {
            if entries.is_empty() {
                return String::new();
            }
            let mut out = String::new();
            for entry in entries {
                out.push_str(&serde_json::to_string(entry).unwrap_or_default());
                out.push('\n');
            }
            out
        }
        "csv" => {
            let mut out = String::from("at,method,path,matchedId,status,durationMs\n");
            for entry in entries {
                let at = entry.get("at").and_then(Value::as_u64).map(iso8601_utc).unwrap_or_default();
                let method = entry.get("method").and_then(Value::as_str).unwrap_or_default();
                let path = entry.get("path").and_then(Value::as_str).unwrap_or_default();
                let matched = entry.get("matchedId").and_then(Value::as_str).unwrap_or_default();
                let status = entry.get("status").and_then(Value::as_u64).unwrap_or(0);
                let duration = entry.get("durationMs").and_then(Value::as_u64).unwrap_or(0);
                let cells = [
                    csv_cell(&at),
                    csv_cell(method),
                    csv_cell(path),
                    csv_cell(matched),
                    status.to_string(),
                    duration.to_string(),
                ];
                out.push_str(&cells.join(","));
                out.push('\n');
            }
            out
        }
        _ => serde_json::to_string_pretty(entries).unwrap_or_else(|_| "[]".into()),
    }
}

/// URL a client should call for one mock rule on a running server.
pub fn mock_url_for(port: Option<u64>, rule: &Value) -> String {
    let path = rule.get("path").and_then(Value::as_str).unwrap_or("/");
    format!("http://127.0.0.1:{}{}", port.unwrap_or(0), path)
}

/// One request-matching condition in Web shape (`source/key/op/value`).
pub fn parse_condition_text(text: &str) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (source, key, rest) = if let Some((head, rest)) = trimmed.split_once(char::is_whitespace) {
            if let Some((source, key)) = head.split_once('.') {
                (source.to_string(), key.to_string(), rest.trim_start())
            } else {
                let rest = rest.trim_start();
                let (key, rest) = rest
                    .split_once(char::is_whitespace)
                    .map(|(key, tail)| (key.to_string(), tail.trim_start()))
                    .unwrap_or_else(|| (rest.to_string(), ""));
                (head.to_string(), key, rest)
            }
        } else {
            return Err(format!("第 {} 行条件缺少操作符: {trimmed}", index + 1));
        };
        if key.trim().is_empty() {
            return Err(format!("第 {} 行条件缺少键名", index + 1));
        }
        let (op, value) = rest
            .split_once(char::is_whitespace)
            .map(|(op, value)| (op.trim().to_ascii_lowercase(), value.trim().to_string()))
            .unwrap_or_else(|| (rest.trim().to_ascii_lowercase(), String::new()));
        validate_condition_parts(&source, &key, &op, &value, index + 1)?;
        out.push(json!({
            "source": source.trim().to_ascii_lowercase(),
            "key": key.trim(),
            "op": op,
            "value": value,
        }));
        if out.len() > MOCK_MAX_CONDITIONS {
            return Err(format!("Mock 规则条件最多 {MOCK_MAX_CONDITIONS} 项"));
        }
    }
    Ok(out)
}

fn validate_condition_parts(source: &str, key: &str, op: &str, value: &str, line: usize) -> Result<(), String> {
    let source = source.trim().to_ascii_lowercase();
    if !MOCK_CONDITION_SOURCES.contains(&source.as_str()) {
        return Err(format!("第 {line} 行条件来源无效: {source}（支持 query/header/body/cookie）"));
    }
    let op = op.trim().to_ascii_lowercase();
    if !MOCK_CONDITION_OPS.contains(&op.as_str()) {
        return Err(format!("第 {line} 行条件操作符无效: {op}（支持 eq/ne/exists/contains）"));
    }
    if key.trim().is_empty() {
        return Err(format!("第 {line} 行条件缺少键名"));
    }
    if key.trim().chars().any(|ch| ch.is_control()) || value.chars().any(|ch| ch.is_control()) {
        return Err(format!("第 {line} 行条件包含非法控制字符"));
    }
    Ok(())
}

/// Render conditions in the compact one-line-per-condition editor form.
pub fn format_conditions_text(rule: &Value) -> String {
    let Some(conditions) = rule.get("conditions").and_then(Value::as_array) else {
        return String::new();
    };
    conditions
        .iter()
        .map(|condition| {
            let source = condition.get("source").and_then(Value::as_str).unwrap_or("query");
            let key = condition.get("key").and_then(Value::as_str).unwrap_or_default();
            let op = condition.get("op").and_then(Value::as_str).unwrap_or("eq");
            let value = condition.get("value").and_then(Value::as_str).unwrap_or_default();
            if value.is_empty() {
                format!("{source}.{key} {op}")
            } else {
                format!("{source}.{key} {op} {value}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn parse_headers_text(text: &str) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (key, value) = trimmed
            .split_once(':')
            .or_else(|| trimmed.split_once('='))
            .ok_or_else(|| format!("第 {} 行响应头缺少冒号: {trimmed}", index + 1))?;
        let key = key.trim();
        let value = value.trim();
        if key.is_empty() {
            return Err(format!("第 {} 行响应头缺少名称", index + 1));
        }
        if key.chars().any(|ch| ch.is_control()) || value.chars().any(|ch| ch.is_control()) {
            return Err(format!("第 {} 行响应头包含非法控制字符", index + 1));
        }
        out.push(json!({ "key": key, "value": value }));
        if out.len() > MOCK_MAX_HEADERS {
            return Err(format!("Mock 规则响应头最多 {MOCK_MAX_HEADERS} 项"));
        }
    }
    Ok(out)
}

pub fn format_headers_text(rule: &Value) -> String {
    let Some(headers) = rule.get("headers").and_then(Value::as_array) else {
        return String::new();
    };
    headers
        .iter()
        .map(|header| {
            let key = header.get("key").and_then(Value::as_str).unwrap_or_default();
            let value = header.get("value").and_then(Value::as_str).unwrap_or_default();
            format!("{key}: {value}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Validate array-form conditions (programmatic callers / imported rules).
pub fn validate_conditions_array(items: &[Value]) -> Result<Vec<Value>, String> {
    if items.len() > MOCK_MAX_CONDITIONS {
        return Err(format!("Mock 规则条件最多 {MOCK_MAX_CONDITIONS} 项"));
    }
    let mut out = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let source = item.get("source").and_then(Value::as_str).unwrap_or("query");
        let key = item.get("key").and_then(Value::as_str).unwrap_or_default();
        let op = item.get("op").and_then(Value::as_str).unwrap_or("eq");
        let value = item.get("value").and_then(Value::as_str).unwrap_or_default();
        validate_condition_parts(source, key, op, value, index + 1)?;
        out.push(json!({
            "source": source.trim().to_ascii_lowercase(),
            "key": key.trim(),
            "op": op.trim().to_ascii_lowercase(),
            "value": value,
        }));
    }
    Ok(out)
}

pub fn validate_headers_array(items: &[Value]) -> Result<Vec<Value>, String> {
    if items.len() > MOCK_MAX_HEADERS {
        return Err(format!("Mock 规则响应头最多 {MOCK_MAX_HEADERS} 项"));
    }
    let mut out = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let key = item.get("key").and_then(Value::as_str).unwrap_or_default().trim();
        let value = item.get("value").and_then(Value::as_str).unwrap_or_default().trim();
        if key.is_empty() {
            return Err(format!("第 {} 行响应头缺少名称", index + 1));
        }
        if key.chars().any(|ch| ch.is_control()) || value.chars().any(|ch| ch.is_control()) {
            return Err(format!("第 {} 行响应头包含非法控制字符", index + 1));
        }
        out.push(json!({ "key": key, "value": value }));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Zero-config mock preview from JSON Schema / documented response examples
// ---------------------------------------------------------------------------

fn schema_example(schema: &Value) -> Option<Value> {
    if let Some(example) = schema.get("example") {
        return Some(example.clone());
    }
    if let Some(default) = schema.get("default") {
        return Some(default.clone());
    }
    if let Some(list) = schema.get("enum").and_then(Value::as_array)
        && let Some(first) = list.first()
    {
        return Some(first.clone());
    }
    if let Some(list) = schema.get("examples").and_then(Value::as_array)
        && let Some(first) = list.first()
    {
        return Some(first.clone());
    }
    None
}

/// Generate representative JSON from a JSON Schema subset (object properties,
/// arrays, primitives, enum/example/default, local `$ref`). Deterministic so
/// the preview is stable between renders and tests.
pub fn generate_from_schema(root: &Value) -> Value {
    let mut depth = 0;
    generate_at(root, root, &mut depth)
}

fn generate_at(root: &Value, schema: &Value, depth: &mut usize) -> Value {
    if *depth > 6 {
        return Value::Null;
    }
    if let Some(example) = schema_example(schema) {
        return example;
    }
    if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        let mut any_of = schema.clone();
        if let Some(target) = resolve_ref(root, reference) {
            // Merge sibling keywords over the referenced schema.
            if let Some(target_obj) = target.as_object() {
                let mut merged = target_obj.clone();
                if let Some(own) = schema.as_object() {
                    for (key, value) in own {
                        if key != "$ref" {
                            merged.insert(key.clone(), value.clone());
                        }
                    }
                }
                any_of = Value::Object(merged);
            }
        }
        *depth += 1;
        let out = generate_at(root, &any_of, depth);
        *depth -= 1;
        return out;
    }
    if let Some(options) = schema.get("oneOf").or_else(|| schema.get("anyOf")).and_then(Value::as_array)
        && let Some(first) = options.first()
    {
        *depth += 1;
        let out = generate_at(root, first, depth);
        *depth -= 1;
        return out;
    }
    let kind = schema
        .get("type")
        .and_then(Value::as_str)
        .or_else(|| {
            schema.get("properties").and_then(Value::as_object).map(|_| "object")
        })
        .or_else(|| schema.get("items").map(|_| "array"))
        .unwrap_or("object");
    match kind {
        "object" => {
            let mut object = serde_json::Map::new();
            if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
                *depth += 1;
                for (name, child) in properties {
                    object.insert(name.clone(), generate_at(root, child, depth));
                }
                *depth -= 1;
            }
            Value::Object(object)
        }
        "array" => {
            *depth += 1;
            let item = schema
                .get("items")
                .map(|items| generate_at(root, items, depth))
                .unwrap_or_else(|| json!("string"));
            *depth -= 1;
            Value::Array(vec![item])
        }
        "integer" => {
            let min = schema.get("minimum").and_then(Value::as_f64).unwrap_or(1.0);
            json!(min.ceil() as i64)
        }
        "number" => {
            let min = schema.get("minimum").and_then(Value::as_f64).unwrap_or(1.0);
            json!(min)
        }
        "boolean" => json!(true),
        "null" => Value::Null,
        _ => {
            let format = schema.get("format").and_then(Value::as_str).unwrap_or_default();
            match format {
                "email" => json!("user@example.com"),
                "uri" | "url" => json!("https://example.com"),
                "uuid" => json!("00000000-0000-4000-8000-000000000000"),
                "date" => json!("2024-01-01"),
                "date-time" => json!("2024-01-01T00:00:00Z"),
                "ipv4" => json!("127.0.0.1"),
                _ => json!("string"),
            }
        }
    }
}

fn resolve_ref<'a>(root: &'a Value, reference: &str) -> Option<&'a Value> {
    let pointer = reference.strip_prefix('#')?;
    if pointer.is_empty() {
        return Some(root);
    }
    let pointer = pointer.strip_prefix('/').unwrap_or(pointer);
    // JSON Pointer unescape for `~1` and `~0`.
    let unescaped = pointer.replace("~1", "/").replace("~0", "~");
    let mut current = root;
    for segment in unescaped.split('/') {
        current = current.get(segment)?;
    }
    Some(current)
}

/// Best mock preview body for the current draft/doc/model selection:
/// selected data model schema → documented response example (with bound
/// model) → fallback message from the draft name.
pub fn preview_body(draft: &Value, models: &[Value], model_id: &str) -> (String, String) {
    if !model_id.is_empty()
        && let Some(model) = models
            .iter()
            .find(|model| model.get("id").and_then(Value::as_str) == Some(model_id))
    {
        let schema_text = model.get("schemaText").and_then(Value::as_str).unwrap_or("{}");
        let name = model.get("name").and_then(Value::as_str).unwrap_or("模型");
        if let Ok(schema) = serde_json::from_str::<Value>(schema_text) {
            let generated = generate_from_schema(&schema);
            return (
                serde_json::to_string_pretty(&generated).unwrap_or_else(|_| "{}".into()),
                format!("由数据模型「{name}」Schema 生成"),
            );
        }
    }
    let responses = draft
        .get("doc")
        .and_then(|doc| doc.get("responses"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for response in &responses {
        let body = response.get("body").and_then(Value::as_str).unwrap_or("");
        if body.trim().is_empty() {
            continue;
        }
        if let Some(bound) = response.get("modelId").and_then(Value::as_str)
            && let Some(model) = models
                .iter()
                .find(|model| model.get("id").and_then(Value::as_str) == Some(bound))
            && let Ok(schema) = serde_json::from_str::<Value>(
                model.get("schemaText").and_then(Value::as_str).unwrap_or("{}"),
            )
        {
            let generated = generate_from_schema(&schema);
            return (
                serde_json::to_string_pretty(&generated).unwrap_or_else(|_| "{}".into()),
                format!("由绑定模型「{}」Schema 生成", model.get("name").and_then(Value::as_str).unwrap_or("模型")),
            );
        }
        return (body.to_string(), "来自当前接口文档的响应示例".into());
    }
    let name = draft.get("name").and_then(Value::as_str).unwrap_or("接口");
    (
        serde_json::to_string_pretty(&json!({ "message": format!("Mock: {name}"), "ok": true }))
            .unwrap_or_else(|_| "{}".into()),
        "当前接口无文档示例或数据模型，使用占位响应".into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_access_log_json_jsonl_and_csv() {
        let entries = vec![
            json!({"at": 0, "method": "GET", "path": "/a", "matchedId": "r1", "status": 200, "durationMs": 3}),
            json!({"at": 1_700_000_000_000u64, "method": "POST", "path": "/b,\"c\"", "matchedId": null, "status": 404, "durationMs": 0}),
        ];
        let json_text = serialize_mock_log(&entries, "json");
        assert!(json_text.contains("\n  {\n"));
        let jsonl = serialize_mock_log(&entries, "jsonl");
        assert_eq!(jsonl.lines().count(), 2);
        assert!(jsonl.ends_with('\n'));
        let csv = serialize_mock_log(&entries, "csv");
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines[0], "at,method,path,matchedId,status,durationMs");
        assert!(lines[1].starts_with("1970-01-01T00:00:00.000Z,GET,/a,r1,200,3"));
        assert!(lines[2].contains("\"/b,\"\"c\"\"\""));
        assert_eq!(iso8601_utc(1_700_000_000_000), "2023-11-14T22:13:20.000Z");
        assert_eq!(serialize_mock_log(&[], "jsonl"), "");
    }

    #[test]
    fn parses_and_formats_conditions_and_headers() {
        let conditions = parse_condition_text("query.userId eq 42\nheader X-Test contains hi there\ncookie.session exists")
            .expect("conditions parse");
        assert_eq!(conditions[0], json!({"source":"query","key":"userId","op":"eq","value":"42"}));
        assert_eq!(conditions[1], json!({"source":"header","key":"X-Test","op":"contains","value":"hi there"}));
        assert_eq!(conditions[2]["op"], "exists");
        let rule = json!({"conditions": conditions});
        let text = format_conditions_text(&rule);
        assert!(text.contains("query.userId eq 42"));
        assert_eq!(parse_condition_text(&text).unwrap().len(), 3);
        assert!(parse_condition_text("path.x eq 1").is_err());
        assert!(parse_condition_text("query.userId nope 1").is_err());
        assert!(parse_condition_text("query.userId eq 1\n\t").is_ok());

        let headers = parse_headers_text("X-Trace: abc\nSet-Cookie: a=b; Path=/\n").unwrap();
        assert_eq!(headers[0], json!({"key":"X-Trace","value":"abc"}));
        assert_eq!(headers[1]["value"], "a=b; Path=/");
        assert!(parse_headers_text("NoColon").is_err());
        assert_eq!(format_headers_text(&json!({"headers": headers})), "X-Trace: abc\nSet-Cookie: a=b; Path=/");
    }

    #[test]
    fn generates_preview_from_schema_and_doc_example() {
        let schema = json!({
            "type": "object",
            "properties": {
                "id": {"type": "integer", "minimum": 7},
                "name": {"type": "string"},
                "email": {"type": "string", "format": "email"},
                "tags": {"type": "array", "items": {"type": "string"}},
                "owner": {"$ref": "#/$defs/owner"}
            },
            "$defs": {"owner": {"type": "object", "properties": {"id": {"type": "integer"}}}}
        });
        let generated = generate_from_schema(&schema);
        assert_eq!(generated["id"], 7);
        assert_eq!(generated["email"], "user@example.com");
        assert_eq!(generated["tags"], json!(["string"]));
        assert_eq!(generated["owner"]["id"], 1);

        let models = [json!({"id":"m1","name":"用户","schemaText":schema.to_string()})];
        let (body, hint) = preview_body(&json!({"name":"x"}), &models, "m1");
        assert!(hint.contains("用户"));
        assert!(body.contains("\"id\": 7"));
        let draft = json!({"name":"接口A","doc":{"responses":[{"body":"{\"ok\":true}"}]}});
        let (body, hint) = preview_body(&draft, &[], "");
        assert_eq!(body, "{\"ok\":true}");
        assert!(hint.contains("响应示例"));
        let (body, _) = preview_body(&json!({"name":"接口B"}), &[], "");
        assert!(body.contains("Mock: 接口B"));
    }

    #[test]
    fn mock_url_uses_port_and_rule_path() {
        let rule = json!({"path": "/users/1"});
        assert_eq!(mock_url_for(Some(4523), &rule), "http://127.0.0.1:4523/users/1");
        assert_eq!(mock_url_for(None, &rule), "http://127.0.0.1:0/users/1");
    }
}
