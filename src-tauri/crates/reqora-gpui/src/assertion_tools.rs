//! Structured assertions — pure logic matching Web `lib/scripts.ts`,
//! `lib/assertionFromExample.ts` and `components/AssertionEditor.tsx`.
//!
//! Declarative checks are plain data: no code execution, no network.

use std::collections::{BTreeMap, HashSet};

use serde_json::{Value, json};

use crate::jsonc::parse_jsonc;

pub const SOURCES: [(&str, &str, &str, bool); 5] = [
    ("status", "Status", "—", true),
    ("json", "JSON Body", "$.data.items[0].id", false),
    ("header", "Header", "content-type", false),
    ("text", "Raw Text", "—", true),
    ("latency", "Latency (ms)", "—", true),
];

pub const OPS: [(&str, &str, bool); 9] = [
    ("eq", "testing.op.eq", true),
    ("ne", "testing.op.ne", true),
    ("gt", "testing.op.gt", true),
    ("gte", "testing.op.gte", true),
    ("lt", "testing.op.lt", true),
    ("lte", "testing.op.lte", true),
    ("contains", "testing.op.contains", true),
    ("matches", "testing.op.matches", true),
    ("exists", "testing.op.exists", false),
];

pub struct QuickRule {
    pub label_key: &'static str,
    pub name: &'static str,
    pub source: &'static str,
    pub path: &'static str,
    pub op: &'static str,
    pub value: &'static str,
}

pub const QUICK_RULES: [QuickRule; 4] = [
    QuickRule {
        label_key: "testing.assert.quick.status200",
        name: "状态码 200",
        source: "status",
        path: "$",
        op: "eq",
        value: "200",
    },
    QuickRule {
        label_key: "testing.assert.quick.status2xx",
        name: "响应是 2xx",
        source: "status",
        path: "$",
        op: "lt",
        value: "400",
    },
    QuickRule {
        label_key: "testing.assert.quick.latency",
        name: "延迟低于 1000ms",
        source: "latency",
        path: "$",
        op: "lt",
        value: "1000",
    },
    QuickRule {
        label_key: "testing.assert.quick.json",
        name: "Content-Type 是 JSON",
        source: "header",
        path: "content-type",
        op: "contains",
        value: "json",
    },
];

pub fn source_path_label(source: &str) -> &'static str {
    SOURCES
        .iter()
        .find(|(value, _, _, _)| *value == source)
        .map(|(_, _, path_label, _)| *path_label)
        .unwrap_or("$")
}

pub fn source_has_no_path(source: &str) -> bool {
    SOURCES
        .iter()
        .find(|(value, _, _, _)| *value == source)
        .map(|(_, _, _, no_path)| *no_path)
        .unwrap_or(false)
}

pub fn op_needs_value(op: &str) -> bool {
    OPS.iter().find(|(value, _, _)| *value == op).map(|(_, _, needs)| *needs).unwrap_or(true)
}

pub fn default_assertion_row(id: &str) -> Value {
    json!({
        "id": id,
        "enabled": true,
        "name": "",
        "source": "status",
        "path": "$",
        "op": "eq",
        "value": "200",
    })
}

pub fn quick_rule_row(id: &str, rule: &QuickRule) -> Value {
    json!({
        "id": id,
        "enabled": true,
        "name": rule.name,
        "source": rule.source,
        "path": rule.path,
        "op": rule.op,
        "value": rule.value,
    })
}

fn string_field(row: &Value, key: &str) -> String {
    row.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn quote_trimmed(text: &str) -> String {
    text.trim().trim_matches(|ch| ch == '"' || ch == '\'').to_string()
}

struct ParsedLegacy {
    source: &'static str,
    path: String,
    op: &'static str,
    value: String,
}

/// Best-effort conversion of the legacy `expression` rows (templates/tests)
/// into structured fields for display and editing.
fn parse_legacy_expression(expr: &str) -> Option<ParsedLegacy> {
    let trimmed = expr.trim();
    if let Some(rest) = trimmed.strip_prefix("status ") {
        let (op, number) = rest
            .strip_prefix("== ")
            .map(|n| ("eq", n))
            .or_else(|| rest.strip_prefix("!= ").map(|n| ("ne", n)))
            .or_else(|| rest.strip_prefix(">= ").map(|n| ("gte", n)))
            .or_else(|| rest.strip_prefix("<= ").map(|n| ("lte", n)))
            .or_else(|| rest.strip_prefix("> ").map(|n| ("gt", n)))
            .or_else(|| rest.strip_prefix("< ").map(|n| ("lt", n)))?;
        if number.trim().parse::<f64>().is_ok() {
            return Some(ParsedLegacy {
                source: "status",
                path: "$".into(),
                op,
                value: number.trim().to_string(),
            });
        }
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix("responseTime ") {
        let n = rest.trim().strip_prefix("< ")?;
        return Some(ParsedLegacy {
            source: "latency",
            path: "$".into(),
            op: "lt",
            value: n.trim().to_string(),
        });
    }
    if let Some(rest) = trimmed.strip_prefix("body contains ") {
        return Some(ParsedLegacy {
            source: "text",
            path: "$".into(),
            op: "contains",
            value: quote_trimmed(rest),
        });
    }
    if let Some(rest) = trimmed.strip_prefix("jsonpath ") {
        let rest = rest.trim();
        let (path, op, value) = if let Some((p, r)) = rest.split_once(" == ") {
            (p, "eq", r)
        } else if let Some((p, r)) = rest.split_once(" != ") {
            (p, "ne", r)
        } else if let Some((p, r)) = rest.split_once(" contains ") {
            (p, "contains", r)
        } else {
            return None;
        };
        return Some(ParsedLegacy {
            source: "json",
            path: path.trim().to_string(),
            op,
            value: quote_trimmed(value),
        });
    }
    if trimmed.eq_ignore_ascii_case("ok") {
        return Some(ParsedLegacy {
            source: "status",
            path: "$".into(),
            op: "lt",
            value: "400".into(),
        });
    }
    None
}

/// Normalized view of one assertion row (fills structured defaults).
pub fn materialize_assertion(row: &Value) -> Value {
    let mut out = row.clone();
    if !out.is_object() {
        out = json!({});
    }
    let expression = string_field(&out, "expression");
    let has_source = out.get("source").and_then(Value::as_str).is_some();
    if !has_source
        && !expression.trim().is_empty()
        && let Some(parsed) = parse_legacy_expression(&expression)
        && let Some(obj) = out.as_object_mut()
    {
        obj.insert("source".into(), Value::String(parsed.source.into()));
        obj.insert("path".into(), Value::String(parsed.path));
        obj.insert("op".into(), Value::String(parsed.op.into()));
        obj.insert("value".into(), Value::String(parsed.value));
    }
    {
        let Some(obj) = out.as_object_mut() else { return out };
        obj.entry("enabled").or_insert(json!(true));
        obj.entry("name").or_insert(json!(""));
        if expression.trim().is_empty() || has_source {
            obj.entry("source").or_insert(json!("status"));
            obj.entry("path").or_insert(json!("$"));
            obj.entry("op").or_insert(json!("eq"));
            obj.entry("value").or_insert(json!(""));
        } else if obj.get("source").and_then(Value::as_str).map(str::trim).unwrap_or("").is_empty() {
            // Unparseable legacy expression: keep expression for evaluation.
            obj.remove("source");
            obj.remove("path");
            obj.remove("op");
            obj.remove("value");
        }
    }
    out
}

/// Structured rule name for display.
pub fn assertion_label(row: &Value) -> String {
    let name = string_field(row, "name");
    if !name.trim().is_empty() {
        return name;
    }
    let expression = string_field(row, "expression");
    if !expression.trim().is_empty() {
        return expression;
    }
    let source = string_field(row, "source");
    let source = if source.is_empty() { "status".into() } else { source };
    let op = string_field(row, "op");
    let op = if op.is_empty() { "eq".into() } else { op };
    let value = string_field(row, "value");
    format!("{source} {op} {value}")
}

pub fn assertion_key(row: &Value) -> String {
    format!(
        "{}|{}|{}|{}",
        string_field(row, "source"),
        string_field(row, "path"),
        string_field(row, "op"),
        string_field(row, "value")
    )
}

/// Merge generated rules, dropping duplicates against the existing list.
pub fn merge_assertions(existing: &[Value], generated: Vec<Value>) -> Vec<Value> {
    let mut seen: HashSet<String> = existing.iter().map(assertion_key).collect();
    let mut out = existing.to_vec();
    for item in generated {
        let key = assertion_key(&item);
        if seen.insert(key) {
            out.push(item);
        }
    }
    out
}

// ----------------------------------------------------------- evaluation ----

fn js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(flag) => flag.to_string(),
        Value::String(text) => text.clone(),
        Value::Number(number) => {
            if let Some(int) = number.as_i64() {
                int.to_string()
            } else if let Some(uint) = number.as_u64() {
                uint.to_string()
            } else {
                number.as_f64().map(|float| {
                    if float.fract() == 0.0 && float.is_finite() && float.abs() < 1e21 {
                        format!("{float:.0}")
                    } else {
                        float.to_string()
                    }
                }).unwrap_or_default()
            }
        }
        Value::Array(items) => items
            .iter()
            .map(|item| if item.is_null() { String::new() } else { js_string(item) })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}

fn js_number(value: Option<&Value>) -> Option<f64> {
    let value = value?;
    match value {
        Value::Null => Some(0.0),
        Value::Bool(flag) => Some(if *flag { 1.0 } else { 0.0 }),
        Value::Number(number) => number.as_f64(),
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Some(0.0)
            } else if let Some(hex) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
                u64::from_str_radix(hex, 16).ok().map(|n| n as f64)
            } else {
                trimmed.parse::<f64>().ok()
            }
        }
        Value::Array(items) => match items.len() {
            0 => Some(0.0),
            1 => js_number(items.first()),
            _ => None,
        },
        Value::Object(_) => None,
    }
}

fn number_from_text(text: &str) -> Option<f64> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        Some(0.0)
    } else {
        trimmed.parse::<f64>().ok()
    }
}

pub fn select_path(root: &Value, path: &str) -> Option<Value> {
    if path.is_empty() || path == "$" {
        return Some(root.clone());
    }
    let stripped = path.strip_prefix("$.").or_else(|| path.strip_prefix('$')).unwrap_or(path);
    // Convert `[0]` into `.0` like Web `replace(/\[(\d+)\]/g, ".$1")`.
    let mut normalized = String::with_capacity(stripped.len());
    let chars: Vec<char> = stripped.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '[' {
            let mut end = index + 1;
            while end < chars.len() && chars[end].is_ascii_digit() {
                end += 1;
            }
            if end > index + 1 && chars.get(end) == Some(&']') {
                normalized.push('.');
                for digit in &chars[index + 1..end] {
                    normalized.push(*digit);
                }
                index = end + 1;
                continue;
            }
        }
        normalized.push(chars[index]);
        index += 1;
    }
    let parts: Vec<&str> = normalized.split('.').filter(|part| !part.is_empty()).collect();
    let mut value = root.clone();
    for part in parts {
        value = match value {
            Value::Null => return None,
            Value::Object(map) => map.get(part)?.clone(),
            Value::Array(items) => {
                if part == "length" {
                    Value::Number((items.len() as u64).into())
                } else {
                    let index = part.parse::<usize>().ok()?;
                    items.get(index)?.clone()
                }
            }
            Value::String(text) => {
                if part == "length" {
                    Value::Number((text.chars().count() as u64).into())
                } else {
                    let index = part.parse::<usize>().ok()?;
                    Value::String(text.chars().nth(index)?.to_string())
                }
            }
            _ => return None,
        };
    }
    Some(value)
}

fn compare(actual: Option<&Value>, op: &str, expected: &str) -> bool {
    let text = match actual {
        None | Some(Value::Null) => String::new(),
        Some(value) => js_string(value),
    };
    let numeric = js_number(actual);
    let target = number_from_text(expected);
    match op {
        "eq" => text == expected || numeric.is_some_and(|n| n.is_finite() && target.is_some_and(|t| n == t)),
        "ne" => text != expected && !numeric.is_some_and(|n| n.is_finite() && target.is_some_and(|t| n == t)),
        "gt" | "gte" | "lt" | "lte" => {
            let Some(n) = numeric.filter(|n| n.is_finite()) else { return false };
            let t = target.unwrap_or(f64::NAN);
            match op {
                "gt" => n > t,
                "gte" => n >= t,
                "lt" => n < t,
                _ => n <= t,
            }
        }
        "contains" => text.contains(expected),
        "matches" => regex::Regex::new(expected).map(|re| re.is_match(&text)).unwrap_or(false),
        "exists" => !matches!(actual, None | Some(Value::Null)),
        _ => false,
    }
}

/// Lowercased header lookup table from either an object map or `[{name,value}]`.
pub fn header_map(headers: Option<&Value>) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    match headers {
        Some(Value::Object(entries)) => {
            for (key, value) in entries {
                let text = value.as_str().map(str::to_string).unwrap_or_else(|| js_string(value));
                map.insert(key.to_lowercase(), text);
            }
        }
        Some(Value::Array(rows)) => {
            for row in rows {
                let name = row.get("name").or_else(|| row.get("key")).and_then(Value::as_str).unwrap_or_default();
                let value = row.get("value").and_then(Value::as_str).unwrap_or_default();
                map.insert(name.to_lowercase(), value.to_string());
            }
        }
        _ => {}
    }
    map
}

#[derive(Clone, Debug)]
pub struct AssertionOutcome {
    pub name: String,
    pub ok: bool,
    pub message: String,
    pub actual: String,
    pub source: String,
    pub path: String,
    pub op: String,
    pub expected: String,
}

/// Evaluate one structured row against a response.
pub fn evaluate_row(
    row: &Value,
    status: u16,
    time_ms: u64,
    body: &str,
    headers: &BTreeMap<String, String>,
    body_kind: Option<&str>,
) -> AssertionOutcome {
    let source = string_field(row, "source");
    let source = if source.is_empty() { "status".into() } else { source };
    let path_raw = string_field(row, "path");
    let op = string_field(row, "op");
    let op = if op.is_empty() { "eq".into() } else { op };
    let expected = string_field(row, "value");

    let raw_body = match body_kind {
        Some(kind) if kind != "json" => Some(Value::String(body.to_string())),
        _ => None,
    };
    let parsed_body: Value = match raw_body {
        Some(value) => value,
        None => match serde_json::from_str::<Value>(body) {
            Ok(value) => value,
            Err(_) => Value::String(body.to_string()),
        },
    };

    let actual: Option<Value> = match source.as_str() {
        "status" => Some(json!(status)),
        "header" => headers.get(&path_raw.to_lowercase()).map(|value| Value::String(value.clone())),
        "latency" => Some(json!(time_ms)),
        "text" => Some(Value::String(body.to_string())),
        _ => select_path(&parsed_body, if path_raw.is_empty() { "$" } else { &path_raw }),
    };
    let ok = compare(actual.as_ref(), &op, &expected);
    let actual_text = match &actual {
        None => "undefined".to_string(),
        Some(value) => js_string(value),
    };
    let name = string_field(row, "name");
    let name = if name.trim().is_empty() {
        format!("{source} {op} {expected}")
    } else {
        name
    };
    let message = if ok {
        String::new()
    } else {
        format!("期望 {op} {expected}，实际 {actual_text}")
    };
    AssertionOutcome {
        name,
        ok,
        message,
        actual: actual_text,
        source,
        path: if path_raw.is_empty() { "$".into() } else { path_raw },
        op,
        expected,
    }
}

// -------------------------------------------------- generate from example ----

const DEFAULT_MAX_FIELDS: usize = 40;
const MAX_DEPTH: usize = 12;

fn scalar_text(value: &Value) -> Option<String> {
    match value {
        Value::Null => Some("null".into()),
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(js_string(&Value::Number(number.clone()))),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

fn is_identifier(key: &str) -> bool {
    let mut chars = key.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' || first == '$' => {}
        _ => return false,
    }
    chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '$')
}

fn collect_paths(value: &Value, prefix: &str, depth: usize, out: &mut Vec<(String, Value)>) {
    if depth > MAX_DEPTH || out.len() >= DEFAULT_MAX_FIELDS * 2 {
        return;
    }
    match value {
        Value::Array(items) => {
            if items.is_empty() {
                out.push((format!("{prefix}.length"), json!(0)));
                return;
            }
            collect_paths(&items[0], &format!("{prefix}[0]"), depth + 1, out);
            out.push((format!("{prefix}.length"), json!(items.len())));
        }
        Value::Object(map) => {
            for (key, child) in map {
                let path = if is_identifier(key) {
                    format!("{prefix}.{key}")
                } else {
                    format!("{prefix}[\"{key}\"]")
                };
                if scalar_text(child).is_some() {
                    out.push((path, child.clone()));
                } else {
                    collect_paths(child, &path, depth + 1, out);
                }
            }
        }
        other => out.push((prefix.to_string(), other.clone())),
    }
}

fn example_rule(
    new_id: &mut impl FnMut() -> String,
    name: &str,
    source: &str,
    path: &str,
    op: &str,
    value: &str,
) -> Value {
    json!({
        "id": new_id(),
        "enabled": true,
        "name": name,
        "source": source,
        "path": path,
        "op": op,
        "value": value,
    })
}

/// Derive assertions from one documented response example.
pub fn assertions_from_example(
    status: i64,
    content_type: &str,
    body: &str,
    max_fields: Option<usize>,
    structure_only: bool,
    mut new_id: impl FnMut() -> String,
) -> Vec<Value> {
    let mut out = Vec::new();
    let max_fields = max_fields.unwrap_or(DEFAULT_MAX_FIELDS).max(1);
    if status > 0 {
        out.push(example_rule(
            &mut new_id,
            &format!("状态码 {status}"),
            "status",
            "$",
            "eq",
            &status.to_string(),
        ));
    }
    let content_type = content_type.trim();
    if !content_type.is_empty() {
        let family = content_type.split(';').next().unwrap_or("").trim().to_lowercase();
        out.push(example_rule(
            &mut new_id,
            &format!("Content-Type 含 {family}"),
            "header",
            "content-type",
            "contains",
            &family,
        ));
    }
    let trimmed_body = body.trim();
    if trimmed_body.is_empty() {
        return out;
    }
    let looks_json = content_type.to_lowercase().contains("json")
        || trimmed_body.starts_with('{')
        || trimmed_body.starts_with('[');
    if !looks_json {
        out.push(example_rule(&mut new_id, "响应体非空", "text", "$", "contains", ""));
        return out;
    }
    let parsed = match parse_jsonc(body) {
        Ok(value) => value,
        Err(_) => {
            out.push(example_rule(&mut new_id, "响应体非空", "text", "$", "contains", ""));
            return out;
        }
    };
    if parsed.is_null() || !parsed.is_object() && !parsed.is_array() {
        if !structure_only
            && let Some(value) = scalar_text(&parsed)
        {
            out.push(example_rule(&mut new_id, "根值", "json", "$", "eq", &value));
        }
        return out;
    }

    let mut paths = Vec::new();
    collect_paths(&parsed, "$", 0, &mut paths);
    let mut seen = HashSet::new();
    for (path, value) in paths {
        if out.len() >= max_fields + 2 {
            break;
        }
        if !seen.insert(path.clone()) {
            continue;
        }
        match scalar_text(&value) {
            Some(text) if !structure_only => {
                out.push(example_rule(
                    &mut new_id,
                    &format!("{path} = {text}"),
                    "json",
                    &path,
                    "eq",
                    &text,
                ));
            }
            _ => {
                out.push(example_rule(
                    &mut new_id,
                    &format!("{path} 存在"),
                    "json",
                    &path,
                    "exists",
                    "",
                ));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(key, value)| (key.to_lowercase(), value.to_string())).collect()
    }

    #[test]
    fn structured_rows_evaluate_all_sources_and_operators() {
        let body = r#"{"data":{"items":[{"id":7}]},"name":"demo"}"#;
        let h = headers(&[("Content-Type", "application/json")]);
        let cases = [
            (json!({"source":"status","path":"$","op":"eq","value":"200"}), true),
            (json!({"source":"status","path":"$","op":"lt","value":"400"}), true),
            (json!({"source":"json","path":"$.data.items[0].id","op":"eq","value":"7"}), true),
            (json!({"source":"json","path":"$.data.items[0].id","op":"gt","value":"7"}), false),
            (json!({"source":"json","path":"$.name","op":"contains","value":"em"}), true),
            (json!({"source":"json","path":"$.name","op":"matches","value":"^d"}), true),
            (json!({"source":"json","path":"$.missing","op":"exists","value":""}), false),
            (json!({"source":"json","path":"$.data","op":"exists","value":""}), true),
            (json!({"source":"header","path":"Content-Type","op":"contains","value":"json"}), true),
            (json!({"source":"latency","path":"$","op":"lte","value":"12"}), true),
            (json!({"source":"text","path":"$","op":"contains","value":"\"id\":7"}), true),
        ];
        for (row, expected) in cases {
            let outcome = evaluate_row(&row, 200, 12, body, &h, Some("json"));
            assert_eq!(outcome.ok, expected, "row {row} -> {}", outcome.message);
        }
        let failed = evaluate_row(
            &json!({"source":"status","path":"$","op":"eq","value":"201"}),
            200,
            12,
            body,
            &h,
            Some("json"),
        );
        assert_eq!(failed.message, "期望 eq 201，实际 200");
        assert_eq!(failed.actual, "200");
    }

    #[test]
    fn named_or_auto_generated_names_and_missing_actual() {
        let outcome = evaluate_row(
            &json!({"name":"自定义","source":"json","path":"$.x","op":"eq","value":"1"}),
            200,
            1,
            "{}",
            &BTreeMap::new(),
            Some("json"),
        );
        assert_eq!(outcome.name, "自定义");
        assert_eq!(outcome.actual, "undefined");
        let auto = evaluate_row(
            &json!({"source":"header","path":"x-missing","op":"contains","value":"a"}),
            200,
            1,
            "{}",
            &BTreeMap::new(),
            Some("json"),
        );
        assert_eq!(auto.name, "header contains a");
    }

    #[test]
    fn legacy_expressions_materialize_for_display() {
        let row = materialize_assertion(&json!({"id":"a1","expression":"status == 200","enabled":true}));
        assert_eq!(row["source"], "status");
        assert_eq!(row["op"], "eq");
        assert_eq!(row["value"], "200");
        assert_eq!(row["name"], "");
        let jsonpath = materialize_assertion(&json!({"id":"a2","expression":"jsonpath $.data.id == 7"}));
        assert_eq!(jsonpath["source"], "json");
        assert_eq!(jsonpath["path"], "$.data.id");
        assert_eq!(jsonpath["value"], "7");
        let unknown = materialize_assertion(&json!({"id":"a3","expression":"something weird"}));
        assert!(unknown.get("source").is_none());
        assert_eq!(assertion_label(&unknown), "something weird");
    }

    #[test]
    fn generates_rules_from_example_and_merges_without_duplicates() {
        let mut counter = 0;
        let mut id = || {
            counter += 1;
            format!("gen-{counter}")
        };
        let generated = assertions_from_example(
            200,
            "application/json; charset=utf-8",
            r#"{"data":{"items":[{"id":7}],"empty":[]},"ok":true}"#,
            None,
            false,
            &mut id,
        );
        let names: Vec<&str> = generated.iter().map(|row| row["name"].as_str().unwrap()).collect();
        assert_eq!(names[0], "状态码 200");
        assert_eq!(names[1], "Content-Type 含 application/json");
        assert!(names.contains(&"$.data.items[0].id = 7"));
        assert!(names.contains(&"$.data.items.length = 1"));
        assert!(names.contains(&"$.data.empty.length = 0"));
        assert!(names.contains(&"$.ok = true"));

        let merged = merge_assertions(&generated, generated.clone());
        assert_eq!(merged.len(), generated.len());

        let text = assertions_from_example(0, "", "hello", None, false, &mut id);
        assert_eq!(text.len(), 1);
        assert_eq!(text[0]["source"], "text");
        assert_eq!(text[0]["name"], "响应体非空");

        let structure = assertions_from_example(0, "", r#"{"a":1}"#, None, true, &mut id);
        assert_eq!(structure.len(), 1);
        assert_eq!(structure[0]["op"], "exists");
        assert_eq!(structure[0]["name"], "$.a 存在");

        let scalar = assertions_from_example(0, "application/json", "42", None, false, &mut id);
        assert_eq!(scalar.len(), 2);
        assert_eq!(scalar[1]["name"], "根值");
        assert_eq!(scalar[1]["value"], "42");
    }

    #[test]
    fn materialize_assertion_handles_non_object_and_legacy_expression_input() {
        for invalid in [Value::Null, json!(42), json!("status eq 200"), json!([])] {
            let materialized = materialize_assertion(&invalid);
            assert_eq!(materialized["enabled"], true);
            assert_eq!(materialized["source"], "status");
            assert_eq!(materialized["op"], "eq");
        }
        let legacy = materialize_assertion(&json!({ "expression": "status == 201" }));
        assert_eq!(legacy["source"], "status");
        assert_eq!(legacy["value"], "201");
        let unparseable = materialize_assertion(&json!({ "expression": "status eq 201" }));
        assert!(unparseable.get("source").is_none());
        assert_eq!(unparseable["expression"], "status eq 201");
    }
}
