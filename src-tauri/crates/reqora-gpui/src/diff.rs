//! Pure history/revision comparison helpers mirrored from Web
//! `src/lib/responseDiff.ts` and `src/lib/revisions.ts`.
//!
//! History records stay in the encrypted local database; only the decrypted
//! values the user explicitly compares are projected into bounded diff output.

use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_LINES: usize = 800;
pub const MAX_PATHS: usize = 2000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffKind {
    Context,
    Add,
    Remove,
}

impl DiffKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Context => "context",
            Self::Add => "add",
            Self::Remove => "remove",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub text: String,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffResult {
    pub lines: Vec<DiffLine>,
    pub added: usize,
    pub removed: usize,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonDiffEntry {
    pub path: String,
    pub kind: &'static str,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResponseComparison {
    pub status_before: Option<u64>,
    pub status_after: Option<u64>,
    pub status_changed: bool,
    pub time_delta_ms: i64,
    pub size_delta: i64,
    pub mode: &'static str,
    pub headers: DiffResult,
    pub body: DiffResult,
    pub fields: Vec<JsonDiffEntry>,
    pub truncated: bool,
}

impl ResponseComparison {
    /// Stable JSON projection for the workspace snapshot/renderer.
    pub fn to_value(&self) -> Value {
        let lines = |result: &DiffResult| -> Value {
            Value::Array(result.lines.iter().map(|line| {
                let mut row = Map::new();
                row.insert("kind".into(), Value::String(line.kind.as_str().into()));
                row.insert("text".into(), Value::String(line.text.clone()));
                if let Some(old) = line.old_line {
                    row.insert("oldLine".into(), Value::from(old));
                }
                if let Some(new) = line.new_line {
                    row.insert("newLine".into(), Value::from(new));
                }
                Value::Object(row)
            }).collect())
        };
        serde_json::json!({
            "statusBefore": self.status_before,
            "statusAfter": self.status_after,
            "statusChanged": self.status_changed,
            "timeDeltaMs": self.time_delta_ms,
            "sizeDelta": self.size_delta,
            "mode": self.mode,
            "headers": {
                "lines": lines(&self.headers),
                "added": self.headers.added,
                "removed": self.headers.removed,
                "truncated": self.headers.truncated,
            },
            "body": {
                "lines": lines(&self.body),
                "added": self.body.added,
                "removed": self.body.removed,
                "truncated": self.body.truncated,
            },
            "fields": self.fields.iter().map(|field| {
                let mut row = Map::new();
                row.insert("path".into(), Value::String(field.path.clone()));
                row.insert("kind".into(), Value::String(field.kind.into()));
                if let Some(before) = &field.before {
                    row.insert("before".into(), Value::String(before.clone()));
                }
                if let Some(after) = &field.after {
                    row.insert("after".into(), Value::String(after.clone()));
                }
                Value::Object(row)
            }).collect::<Vec<_>>(),
            "truncated": self.truncated,
        })
    }
}

fn to_lines(text: &str) -> Vec<String> {
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n").split('\n').map(str::to_string).collect()
    } else {
        text.split('\n').map(str::to_string).collect()
    }
}

/// Line-level LCS diff with equal prefix/suffix context trimming.
pub fn diff_text(before: &str, after: &str, max_lines: usize) -> DiffResult {
    let max_lines = max_lines.max(1);
    let left_all = to_lines(before);
    let right_all = to_lines(after);
    let truncated = left_all.len() > max_lines || right_all.len() > max_lines;
    let left = &left_all[..left_all.len().min(max_lines)];
    let right = &right_all[..right_all.len().min(max_lines)];
    let n = left.len();
    let m = right.len();

    let mut prefix = 0;
    while prefix < n && prefix < m && left[prefix] == right[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < n - prefix && suffix < m - prefix
        && left[n - 1 - suffix] == right[m - 1 - suffix]
    {
        suffix += 1;
    }
    let a = &left[prefix..n - suffix];
    let b = &right[prefix..m - suffix];
    let rows = a.len();
    let cols = b.len();
    let stride = cols + 1;
    let mut table = vec![0u16; (rows + 1) * (cols + 1)];
    for i in (0..rows).rev() {
        for j in (0..cols).rev() {
            table[i * stride + j] = if a[i] == b[j] {
                table[(i + 1) * stride + j + 1] + 1
            } else {
                table[(i + 1) * stride + j].max(table[i * stride + j + 1])
            };
        }
    }

    let mut lines = Vec::with_capacity(prefix + suffix + rows.max(cols));
    let mut added = 0;
    let mut removed = 0;
    for (index, text) in left.iter().take(prefix).enumerate() {
        lines.push(DiffLine {
            kind: DiffKind::Context,
            text: text.clone(),
            old_line: Some(index + 1),
            new_line: Some(index + 1),
        });
    }
    let (mut i, mut j) = (0, 0);
    while i < rows && j < cols {
        if a[i] == b[j] {
            lines.push(DiffLine {
                kind: DiffKind::Context,
                text: a[i].clone(),
                old_line: Some(prefix + i + 1),
                new_line: Some(prefix + j + 1),
            });
            i += 1;
            j += 1;
        } else if table[(i + 1) * stride + j] >= table[i * stride + j + 1] {
            lines.push(DiffLine {
                kind: DiffKind::Remove,
                text: a[i].clone(),
                old_line: Some(prefix + i + 1),
                new_line: None,
            });
            removed += 1;
            i += 1;
        } else {
            lines.push(DiffLine {
                kind: DiffKind::Add,
                text: b[j].clone(),
                old_line: None,
                new_line: Some(prefix + j + 1),
            });
            added += 1;
            j += 1;
        }
    }
    while i < rows {
        lines.push(DiffLine {
            kind: DiffKind::Remove,
            text: a[i].clone(),
            old_line: Some(prefix + i + 1),
            new_line: None,
        });
        removed += 1;
        i += 1;
    }
    while j < cols {
        lines.push(DiffLine {
            kind: DiffKind::Add,
            text: b[j].clone(),
            old_line: None,
            new_line: Some(prefix + j + 1),
        });
        added += 1;
        j += 1;
    }
    for index in 0..suffix {
        lines.push(DiffLine {
            kind: DiffKind::Context,
            text: left[n - suffix + index].clone(),
            old_line: Some(n - suffix + index + 1),
            new_line: Some(m - suffix + index + 1),
        });
    }
    DiffResult { lines, added, removed, truncated }
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => "null".into(),
        Value::Number(num) => num.to_string(),
        Value::Bool(flag) => flag.to_string(),
        other => serde_json::to_string(other).unwrap_or_else(|_| other.to_string()),
    }
}

fn flatten_into(value: &Value, prefix: &str, out: &mut BTreeMap<String, String>, depth: usize) {
    if out.len() >= MAX_PATHS || depth > 40 {
        return;
    }
    match value {
        Value::Object(map) => {
            if map.is_empty() {
                out.insert(prefix.to_string(), "{}".into());
                return;
            }
            for (key, child) in map {
                if out.len() >= MAX_PATHS {
                    break;
                }
                flatten_into(child, &format!("{prefix}.{key}"), out, depth + 1);
            }
        }
        Value::Array(items) => {
            if items.is_empty() {
                out.insert(prefix.to_string(), "[]".into());
                return;
            }
            for (index, child) in items.iter().enumerate() {
                if out.len() >= MAX_PATHS {
                    break;
                }
                flatten_into(child, &format!("{prefix}[{index}]"), out, depth + 1);
            }
        }
        other => {
            out.insert(prefix.to_string(), scalar_text(other));
        }
    }
}

pub fn flatten_json(value: &Value) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    flatten_into(value, "$", &mut out, 0);
    out
}

pub fn diff_json(before: &Value, after: &Value) -> (Vec<JsonDiffEntry>, bool) {
    let a = flatten_json(before);
    let b = flatten_json(after);
    let capped = a.len() >= MAX_PATHS || b.len() >= MAX_PATHS;
    let paths: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    let path_count = paths.len();
    let mut fields = Vec::new();
    for path in paths {
        if fields.len() >= MAX_PATHS {
            break;
        }
        match (a.get(path), b.get(path)) {
            (Some(old), Some(new)) if old != new => fields.push(JsonDiffEntry {
                path: path.clone(),
                kind: "changed",
                before: Some(old.clone()),
                after: Some(new.clone()),
            }),
            (Some(old), None) => fields.push(JsonDiffEntry {
                path: path.clone(),
                kind: "removed",
                before: Some(old.clone()),
                after: None,
            }),
            (None, Some(new)) => fields.push(JsonDiffEntry {
                path: path.clone(),
                kind: "added",
                before: None,
                after: Some(new.clone()),
            }),
            _ => {}
        }
    }
    (fields, capped || path_count > MAX_PATHS)
}

fn body_text(response: &Value) -> String {
    if response.get("bodyKind").and_then(Value::as_str) == Some("binary") {
        let size = response.get("size").and_then(Value::as_u64).unwrap_or(0);
        return format!("<binary payload · {size} bytes>");
    }
    response.get("body").and_then(Value::as_str).unwrap_or_default().to_string()
}

fn header_text(response: &Value) -> String {
    let mut rows: Vec<(String, String)> = response
        .get("headers")
        .and_then(Value::as_array)
        .map(|headers| headers.iter().filter_map(|header| {
            let name = header.get("name").and_then(Value::as_str).unwrap_or_default();
            let value = header.get("value").and_then(Value::as_str).unwrap_or_default();
            (!name.is_empty()).then(|| (name.to_string(), value.to_string()))
        }).collect())
        .unwrap_or_default();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    rows.into_iter().map(|(name, value)| format!("{name}: {value}")).collect::<Vec<_>>().join("\n")
}

/// Compare two decrypted history responses. `None` when either side is absent.
pub fn compare_responses(before: Option<&Value>, after: Option<&Value>) -> Option<ResponseComparison> {
    let before = before.filter(|value| value.is_object())?;
    let after = after.filter(|value| value.is_object())?;
    let before_text = body_text(before);
    let after_text = body_text(after);
    let binary = before.get("bodyKind").and_then(Value::as_str) == Some("binary")
        || after.get("bodyKind").and_then(Value::as_str) == Some("binary");
    let before_json = (!binary).then(|| serde_json::from_str::<Value>(&before_text).ok()).flatten();
    let after_json = (!binary).then(|| serde_json::from_str::<Value>(&after_text).ok()).flatten();
    let json_mode = before_json.as_ref().is_some_and(Value::is_object)
        && after_json.as_ref().is_some_and(Value::is_object);
    let (body_before, body_after) = if let (Some(before_json), Some(after_json)) = (before_json.as_ref(), after_json.as_ref()) {
        (
            serde_json::to_string_pretty(before_json).unwrap_or(before_text),
            serde_json::to_string_pretty(after_json).unwrap_or(after_text),
        )
    } else {
        (before_text, after_text)
    };
    let body = diff_text(&body_before, &body_after, MAX_LINES);
    let headers = diff_text(&header_text(before), &header_text(after), MAX_LINES);
    let (fields, fields_truncated) = if let (Some(before_json), Some(after_json)) = (before_json.as_ref(), after_json.as_ref()) {
        diff_json(before_json, after_json)
    } else {
        (Vec::new(), false)
    };
    let status_before = before.get("status").and_then(Value::as_u64);
    let status_after = after.get("status").and_then(Value::as_u64);
    let at = |value: &Value, key: &str| value.get(key).and_then(Value::as_i64).unwrap_or(0);
    Some(ResponseComparison {
        status_before,
        status_after,
        status_changed: status_before != status_after,
        time_delta_ms: at(after, "timeMs") - at(before, "timeMs"),
        size_delta: at(after, "size") - at(before, "size"),
        mode: if json_mode { "json" } else { "text" },
        truncated: body.truncated || headers.truncated || fields_truncated,
        body,
        headers,
        fields,
    })
}

// ---- Revision history helpers (`src/lib/revisions.ts`) -------------------

/// Content fingerprint: only fields that affect request behavior.
pub fn request_fingerprint(request: &Value) -> String {
    let field = |key: &str| request.get(key).cloned().unwrap_or(Value::Null);
    let protocol = request.get("protocol").and_then(Value::as_str).unwrap_or("http");
    let stream = request.get("stream").and_then(Value::as_str).unwrap_or("auto");
    let text = |key: &str| request.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    serde_json::json!({
        "protocol": protocol,
        "method": field("method"),
        "url": field("url"),
        "headers": field("headers"),
        "query": field("query"),
        "body": field("body"),
        "auth": field("auth"),
        "preScript": text("preScript"),
        "postScript": text("postScript"),
        "assertions": field("assertions"),
        "stream": stream,
    }).to_string()
}

fn enabled_rows(request: &Value, key: &str) -> Vec<String> {
    request.get(key).and_then(Value::as_array).map(|rows| {
        rows.iter().filter_map(|row| {
            let enabled = row.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            let name = row.get("key").and_then(Value::as_str).unwrap_or("").trim();
            if !enabled || name.is_empty() {
                return None;
            }
            Some(format!("{name}: {}", row.get("value").and_then(Value::as_str).unwrap_or("")))
        }).collect()
    }).unwrap_or_default()
}

fn body_kind_label(request: &Value) -> String {
    let kind = request.pointer("/body/type").and_then(Value::as_str).unwrap_or("none");
    match kind {
        "none" => "无",
        "json" => "JSON",
        "raw" => "Raw",
        "formUrlEncoded" | "form-urlencoded" => "表单",
        "formData" | "form-data" => "form-data",
        "binary" => "二进制",
        "graphql" => "GraphQL",
        other => other,
    }.to_string()
}

/// Human-readable changes of `current` relative to a historical snapshot.
pub fn revision_diff(current: &Value, previous: &Value) -> Vec<String> {
    let mut changes = Vec::new();
    let field = |value: &Value, key: &str| value.get(key).cloned().unwrap_or(Value::Null);
    let protocol = |value: &Value| value.get("protocol").and_then(Value::as_str).unwrap_or("http").to_string();
    if protocol(current) != protocol(previous) {
        changes.push(format!("协议 {} -> {}", protocol(previous), protocol(current)));
    }
    let method = |value: &Value| value.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
    if method(current) != method(previous) {
        changes.push(format!("方法 {} -> {}", method(previous), method(current)));
    }
    let url = |value: &Value| value.get("url").and_then(Value::as_str).unwrap_or("").to_string();
    if url(current) != url(previous) {
        changes.push("URL 已修改".into());
    }
    for (key, label) in [("headers", "请求头"), ("query", "Query 参数")] {
        let a = enabled_rows(previous, key);
        let b = enabled_rows(current, key);
        if a != b {
            changes.push(format!("{label} {} -> {} 条", a.len(), b.len()));
        }
    }
    if field(current, "body") != field(previous, "body") {
        changes.push(format!("请求体已修改（{} -> {}）", body_kind_label(previous), body_kind_label(current)));
    }
    if field(current, "auth") != field(previous, "auth") {
        changes.push("鉴权配置已修改".into());
    }
    let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    if text(current, "preScript") != text(previous, "preScript") {
        changes.push("前置脚本已修改".into());
    }
    if text(current, "postScript") != text(previous, "postScript") {
        changes.push("后置脚本已修改".into());
    }
    let assertions = |value: &Value| value.get("assertions").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
    if field(current, "assertions") != field(previous, "assertions") {
        changes.push(format!("断言 {} -> {} 条", assertions(previous), assertions(current)));
    }
    let stream = |value: &Value| value.get("stream").and_then(Value::as_str).unwrap_or("auto").to_string();
    if stream(current) != stream(previous) {
        changes.push("流式模式已修改".into());
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn text_diff_reports_added_and_removed_lines_with_context() {
        let result = diff_text("a\nb\nc", "a\nB\nc\nd", MAX_LINES);
        assert!(!result.truncated);
        assert_eq!(result.added, 2);
        assert_eq!(result.removed, 1);
        let kinds: Vec<&str> = result.lines.iter().map(|line| line.kind.as_str()).collect();
        assert_eq!(kinds, vec!["context", "remove", "add", "context", "add"]);
        assert_eq!(result.lines[1].text, "b");
        assert_eq!(result.lines[1].old_line, Some(2));
        assert_eq!(result.lines[2].text, "B");
        assert_eq!(result.lines[2].new_line, Some(2));
        assert_eq!(result.lines[4].new_line, Some(4));
    }

    #[test]
    fn text_diff_normalizes_crlf_and_truncates_at_limit() {
        let result = diff_text("a\r\nb\r\nc\rd", "a\nb\nc\nd", 2);
        assert!(result.truncated);
        assert_eq!(result.added, 0);
        assert_eq!(result.removed, 0);
        let equal = diff_text("x\r\ny", "x\ny", MAX_LINES);
        assert_eq!(equal.added, 0);
        assert_eq!(equal.removed, 0);
    }

    #[test]
    fn json_flat_diff_marks_added_removed_and_changed_paths() {
        let (fields, truncated) = diff_json(
            &json!({"user": {"id": 1, "name": "a"}, "tags": ["x"]}),
            &json!({"user": {"id": 2, "name": "a", "email": "e"}, "tags": []}),
        );
        assert!(!truncated);
        let paths: Vec<(&str, &str)> = fields.iter().map(|f| (f.path.as_str(), f.kind)).collect();
        assert_eq!(paths, vec![
            ("$.tags", "added"),
            ("$.tags[0]", "removed"),
            ("$.user.email", "added"),
            ("$.user.id", "changed"),
        ]);
        let id = fields.iter().find(|f| f.path == "$.user.id").unwrap();
        assert_eq!(id.before.as_deref(), Some("1"));
        assert_eq!(id.after.as_deref(), Some("2"));
    }

    #[test]
    fn response_comparison_projects_metadata_headers_and_json_fields() {
        let before = json!({
            "status": 200, "timeMs": 20, "size": 12,
            "headers": [{"name": "X-B", "value": "2"}, {"name": "X-A", "value": "1"}],
            "body": "{\"a\":1}",
        });
        let after = json!({
            "status": 500, "timeMs": 35, "size": 20,
            "headers": [{"name": "X-A", "value": "9"}],
            "body": "{\"a\":2,\"b\":true}",
        });
        let cmp = compare_responses(Some(&before), Some(&after)).unwrap();
        assert_eq!(cmp.status_before, Some(200));
        assert_eq!(cmp.status_after, Some(500));
        assert!(cmp.status_changed);
        assert_eq!(cmp.time_delta_ms, 15);
        assert_eq!(cmp.size_delta, 8);
        assert_eq!(cmp.mode, "json");
        assert!(!cmp.fields.is_empty());
        assert!(cmp.body.added > 0 || cmp.body.removed > 0);
        assert!(cmp.headers.added > 0 || cmp.headers.removed > 0);
        let value = cmp.to_value();
        assert_eq!(value["fields"][0]["path"], "$.a");
        assert!(compare_responses(None, Some(&after)).is_none());
    }

    #[test]
    fn response_comparison_handles_binary_and_non_json_bodies() {
        let before = json!({"status": 200, "bodyKind": "binary", "size": 4, "body": ""});
        let after = json!({"status": 200, "bodyKind": "binary", "size": 5, "body": ""});
        let cmp = compare_responses(Some(&before), Some(&after)).unwrap();
        assert_eq!(cmp.mode, "text");
        assert!(cmp.body.lines.iter().any(|line| line.text.contains("<binary payload")));
        assert!(cmp.fields.is_empty());
    }

    #[test]
    fn revision_diff_matches_web_summary_categories() {
        let old = json!({
            "protocol": "http", "method": "GET", "url": "https://a/1",
            "headers": [{"key": "X", "value": "1", "enabled": true}],
            "query": [], "body": {"type": "none"}, "auth": {"type": "none"},
            "preScript": "", "postScript": "", "assertions": [], "stream": "auto",
        });
        let new = json!({
            "protocol": "ws", "method": "POST", "url": "https://a/2",
            "headers": [{"key": "X", "value": "2", "enabled": true}],
            "query": [{"key": "q", "value": "1", "enabled": true}],
            "body": {"type": "json", "content": "{}"}, "auth": {"type": "bearer", "token": "t"},
            "preScript": "a", "postScript": "b", "assertions": [{"expression": "status == 200"}], "stream": "sse",
        });
        let changes = revision_diff(&new, &old);
        for expected in ["协议 http -> ws", "方法 GET -> POST", "URL 已修改", "请求头 1 -> 1 条",
            "Query 参数 0 -> 1 条", "请求体已修改（无 -> JSON）", "鉴权配置已修改", "前置脚本已修改",
            "后置脚本已修改", "断言 0 -> 1 条", "流式模式已修改"] {
            assert!(changes.iter().any(|row| row == expected), "missing {expected} in {changes:?}");
        }
        assert!(revision_diff(&new, &new).is_empty());
    }

    #[test]
    fn revision_fingerprint_ignores_documentation_only_fields() {
        let a = json!({"method": "GET", "url": "https://a", "name": "old", "description": "x"});
        let b = json!({"method": "GET", "url": "https://a", "name": "new"});
        assert_eq!(request_fingerprint(&a), request_fingerprint(&b));
        let c = json!({"method": "GET", "url": "https://b"});
        assert_ne!(request_fingerprint(&a), request_fingerprint(&c));
    }
}
