//! Bulk parameter editing — pure functions matching Web `lib/bulkParams.ts`.
//!
//! Three input formats (matching the dialog tabs):
//!   kv   — one `key:value` / `key=value` / `key<TAB>value` pair per line
//!   json — a JSON document, flattened into dotted / indexed paths
//!   desc — `key:value:description`, or three tab-separated columns

use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{Map, Value, json};

pub const MAX_BULK_ROWS: usize = 500;
const MAX_CELL_LENGTH: usize = 4096;
const MAX_JSON_DEPTH: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BulkFormat {
    Kv,
    Json,
    Desc,
}

impl BulkFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Kv => "kv",
            Self::Json => "json",
            Self::Desc => "desc",
        }
    }

    pub fn parse(text: &str) -> Self {
        match text {
            "json" => Self::Json,
            "desc" => Self::Desc,
            _ => Self::Kv,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseStyle {
    AsIs,
    Camel,
    Pascal,
    Snake,
}

impl CaseStyle {
    pub fn parse(text: &str) -> Self {
        match text {
            "camel" => Self::Camel,
            "pascal" => Self::Pascal,
            "snake" => Self::Snake,
            _ => Self::AsIs,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BulkMode {
    Append,
    Replace,
}

impl BulkMode {
    pub fn parse(text: &str) -> Self {
        match text {
            "append" => Self::Append,
            _ => Self::Replace,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BulkRow {
    pub key: String,
    pub value: String,
    pub description: String,
}

#[derive(Clone, Debug, Default)]
pub struct BulkParseResult {
    pub rows: Vec<BulkRow>,
    pub error: Option<String>,
    pub truncated: bool,
}

#[derive(Clone, Debug)]
pub struct BulkApplyResult {
    pub items: Vec<Value>,
    pub descriptions: BTreeMap<String, String>,
}

fn cap(text: &str) -> String {
    if text.chars().count() > MAX_CELL_LENGTH {
        text.chars().take(MAX_CELL_LENGTH).collect()
    } else {
        text.to_string()
    }
}

fn row(key: &str, value: &str, description: &str) -> BulkRow {
    BulkRow {
        key: cap(key.trim()),
        value: cap(value.trim()),
        description: cap(description.trim()),
    }
}

/// Split a line on `separator`, honouring quoted cells (`""` escapes a quote).
pub fn split_quoted_row(line: &str, separator: char) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut at_cell_start = true;
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if in_quotes {
            if ch == '"' {
                if chars.get(index + 1) == Some(&'"') {
                    current.push('"');
                    index += 1;
                } else {
                    in_quotes = false;
                }
            } else {
                current.push(ch);
            }
        } else if ch == separator {
            cells.push(std::mem::take(&mut current));
            at_cell_start = true;
        } else if at_cell_start && ch == '"' {
            in_quotes = true;
            at_cell_start = false;
        } else {
            current.push(ch);
            if !ch.is_whitespace() {
                at_cell_start = false;
            }
        }
        index += 1;
    }
    cells.push(current);
    cells
}

fn split_quoted(line: &str, separator: char) -> Vec<String> {
    split_quoted_row(line, separator).into_iter().map(|cell| cell.trim().to_string()).collect()
}

/// Trim a wrapping pair of quotes left over from a pasted JSON snippet.
fn unquote(cell: &str) -> String {
    if cell.chars().count() >= 2 && cell.starts_with('"') && cell.ends_with('"') {
        let inner = &cell[1..cell.len() - 1];
        inner.replace("\"\"", "\"")
    } else {
        cell.to_string()
    }
}

fn non_empty_lines(text: &str, separators: &[char]) -> Result<Vec<String>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut at_cell_start = true;
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if in_quotes {
            current.push(ch);
            if ch == '"' {
                if chars.get(index + 1) == Some(&'"') {
                    current.push('"');
                    index += 2;
                    continue;
                }
                in_quotes = false;
            }
        } else if ch == '\r' || ch == '\n' {
            if ch == '\r' && chars.get(index + 1) == Some(&'\n') {
                index += 1;
            }
            lines.push(std::mem::take(&mut current));
            at_cell_start = true;
        } else if separators.contains(&ch) {
            current.push(ch);
            at_cell_start = true;
        } else if at_cell_start && ch == '"' {
            in_quotes = true;
            at_cell_start = false;
            current.push(ch);
        } else {
            current.push(ch);
            if !ch.is_whitespace() {
                at_cell_start = false;
            }
        }
        index += 1;
    }
    lines.push(current);
    if in_quotes {
        return Err("Bulk 参数解析失败：引号未闭合".into());
    }
    Ok(lines
        .into_iter()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with("//"))
        .collect())
}

fn first_unquoted_separator(line: &str, separators: &[char]) -> Option<(usize, char)> {
    let chars: Vec<char> = line.chars().collect();
    let mut in_quotes = false;
    let mut at_cell_start = true;
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if in_quotes {
            if ch == '"' {
                if chars.get(index + 1) == Some(&'"') {
                    index += 2;
                    continue;
                }
                in_quotes = false;
            }
            index += 1;
            continue;
        }
        if separators.contains(&ch) {
            return Some((index, ch));
        }
        if at_cell_start && ch == '"' {
            in_quotes = true;
            at_cell_start = false;
            index += 1;
            continue;
        }
        if !ch.is_whitespace() {
            at_cell_start = false;
        }
        index += 1;
    }
    None
}

/// First KV delimiter outside a quoted cell. Whichever appears first wins.
fn first_key_value_separator(line: &str) -> Option<(usize, char)> {
    first_unquoted_separator(line, &[':', '=', '\t'])
}

fn bounded(mut rows: Vec<BulkRow>) -> (Vec<BulkRow>, bool) {
    if rows.len() > MAX_BULK_ROWS {
        rows.truncate(MAX_BULK_ROWS);
        (rows, true)
    } else {
        (rows, false)
    }
}

fn parse_key_value_text(text: &str) -> BulkParseResult {
    let mut rows = Vec::new();
    let lines = match non_empty_lines(text, &[':', '=', '\t']) {
        Ok(lines) => lines,
        Err(error) => return BulkParseResult { rows: Vec::new(), error: Some(error), truncated: false },
    };
    for line in lines {
        let chars: Vec<char> = line.chars().collect();
        let (key, value) = if let Some((index, _)) = first_key_value_separator(&line) {
            (
                chars[..index].iter().collect::<String>(),
                chars[index + 1..].iter().collect::<String>(),
            )
        } else {
            (line, String::new())
        };
        let key = unquote(key.trim());
        if key.trim().is_empty() {
            continue;
        }
        let value = unquote(value.trim());
        rows.push(row(&key, &value, ""));
    }
    let (rows, truncated) = bounded(rows);
    BulkParseResult { rows, error: None, truncated }
}

fn compact(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| value.to_string())
}

fn flatten_json(
    value: &Value,
    path: &str,
    depth: usize,
    rows: &mut Vec<BulkRow>,
    hit_limit: &mut bool,
) {
    if rows.len() >= MAX_BULK_ROWS {
        *hit_limit = true;
        return;
    }
    if depth > MAX_JSON_DEPTH {
        rows.push(row(if path.is_empty() { "value" } else { path }, &compact(value), ""));
        return;
    }
    match value {
        Value::Array(items) => {
            if items.is_empty() {
                rows.push(row(if path.is_empty() { "value" } else { path }, "[]", ""));
                return;
            }
            for (index, item) in items.iter().enumerate() {
                let child = if path.is_empty() {
                    format!("[{index}]")
                } else {
                    format!("{path}[{index}]")
                };
                flatten_json(item, &child, depth + 1, rows, hit_limit);
            }
        }
        Value::Object(map) => {
            if map.is_empty() {
                rows.push(row(if path.is_empty() { "value" } else { path }, "{}", ""));
                return;
            }
            for (key, child) in map {
                let child_path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                flatten_json(child, &child_path, depth + 1, rows, hit_limit);
            }
        }
        Value::Null => rows.push(row(if path.is_empty() { "value" } else { path }, "", "")),
        Value::Bool(flag) => rows.push(row(if path.is_empty() { "value" } else { path }, &flag.to_string(), "")),
        Value::Number(number) => rows.push(row(if path.is_empty() { "value" } else { path }, &number.to_string(), "")),
        Value::String(text) => rows.push(row(if path.is_empty() { "value" } else { path }, text, "")),
    }
}

fn parse_json_text(text: &str) -> BulkParseResult {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return BulkParseResult::default();
    }
    let parsed: Value = match serde_json::from_str(trimmed) {
        Ok(value) => value,
        Err(error) => {
            return BulkParseResult {
                rows: Vec::new(),
                error: Some(format!("JSON 解析失败：{error}")),
                truncated: false,
            };
        }
    };
    let mut rows = Vec::new();
    let mut hit_limit = false;
    flatten_json(&parsed, "", 0, &mut rows, &mut hit_limit);
    let (rows, truncated) = bounded(rows);
    BulkParseResult { rows, error: None, truncated: truncated || hit_limit }
}

/// `key:value:description` — the LAST column is always the description.
fn parse_with_description(text: &str) -> BulkParseResult {
    let mut rows = Vec::new();
    let lines = match non_empty_lines(text, &[':', '\t']) {
        Ok(lines) => lines,
        Err(error) => return BulkParseResult { rows: Vec::new(), error: Some(error), truncated: false },
    };
    for line in lines {
        let separator = first_unquoted_separator(&line, &[':', '\t'])
            .map(|(_, separator)| separator)
            .unwrap_or(':');
        let cells = split_quoted(&line, separator);
        let key = cells.first().cloned().unwrap_or_default();
        if key.trim().is_empty() {
            continue;
        }
        if cells.len() == 1 {
            rows.push(row(&key, "", ""));
        } else if cells.len() == 2 {
            rows.push(row(&key, &cells[1], ""));
        } else {
            let last = cells.last().cloned().unwrap_or_default();
            let middle = cells[1..cells.len() - 1].join(&separator.to_string());
            rows.push(row(&key, &middle, &last));
        }
    }
    let (rows, truncated) = bounded(rows);
    BulkParseResult { rows, error: None, truncated }
}

pub fn parse_bulk_text(text: &str, format: BulkFormat) -> BulkParseResult {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    match format {
        BulkFormat::Json => parse_json_text(text),
        BulkFormat::Desc => parse_with_description(text),
        BulkFormat::Kv => parse_key_value_text(text),
    }
}

// ------------------------------------------------------------- naming ----

fn words(input: &str) -> Vec<String> {
    static RE1: OnceLock<Regex> = OnceLock::new();
    static RE2: OnceLock<Regex> = OnceLock::new();
    let re1 = RE1.get_or_init(|| Regex::new(r"([a-z0-9])([A-Z])").expect("regex"));
    let re2 = RE2.get_or_init(|| Regex::new(r"([A-Z]+)([A-Z][a-z])").expect("regex"));
    let pass1 = re1.replace_all(input, "$1 $2");
    let pass2 = re2.replace_all(&pass1, "$1 $2");
    pass2
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(|part| part.to_ascii_lowercase())
        .collect()
}

/// Rename parameter keys. Non-ASCII keys (e.g. Chinese names) are left alone.
pub fn apply_case_style(key: &str, style: CaseStyle) -> String {
    if style == CaseStyle::AsIs || key.trim().is_empty() || !key.is_ascii() {
        return key.to_string();
    }
    let parts = words(key);
    if parts.is_empty() {
        return key.to_string();
    }
    let pascal: String = parts
        .iter()
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect();
    match style {
        CaseStyle::Camel => {
            let mut chars = pascal.chars();
            match chars.next() {
                Some(first) => first.to_ascii_lowercase().to_string() + chars.as_str(),
                None => pascal,
            }
        }
        CaseStyle::Pascal => pascal,
        CaseStyle::Snake => parts.join("_"),
        CaseStyle::AsIs => key.to_string(),
    }
}

// -------------------------------------------------------- serialization ----

fn escape_cell(value: &str, delimiters: &[char]) -> String {
    let needs_quote = delimiters.iter().any(|delimiter| value.contains(*delimiter))
        || value.contains('"')
        || value.contains('\r')
        || value.contains('\n');
    if needs_quote {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

pub fn serialize_bulk_rows(rows: &[BulkRow], format: BulkFormat) -> String {
    if format == BulkFormat::Json {
        let mut object = Map::new();
        for item in rows {
            let key = item.key.trim();
            if !key.is_empty() {
                object.insert(key.to_string(), Value::String(item.value.clone()));
            }
        }
        return serde_json::to_string_pretty(&Value::Object(object)).unwrap_or_else(|_| "{}".into());
    }
    let value_delimiters: &[char] = if format == BulkFormat::Desc { &[':'] } else { &[] };
    rows.iter()
        .filter(|item| !item.key.trim().is_empty())
        .map(|item| {
            let key_delimiters: &[char] =
                if format == BulkFormat::Desc { &[':', '\t'] } else { &[':', '=', '\t'] };
            let key = escape_cell(item.key.trim(), key_delimiters);
            let value = escape_cell(&item.value, value_delimiters);
            if format == BulkFormat::Desc && !item.description.trim().is_empty() {
                format!(
                    "{key}: {value}: {}",
                    escape_cell(item.description.trim(), &[':'])
                )
            } else {
                format!("{key}: {value}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn value_text(item: &Value, key: &str) -> String {
    item.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// Seed the dialog with the parameters already in the table.
pub fn items_to_bulk_text(items: &[Value]) -> String {
    let rows: Vec<BulkRow> = items
        .iter()
        .filter(|item| !value_text(item, "key").trim().is_empty())
        .map(|item| BulkRow {
            key: value_text(item, "key"),
            value: value_text(item, "value"),
            description: String::new(),
        })
        .collect();
    serialize_bulk_rows(&rows, BulkFormat::Kv)
}

// -------------------------------------------------------------- applying ----

/// Turn parsed rows into request rows.
///
/// Existing rows with the same key keep their `id` (and `enabled` / `secret`
/// overrides); `replace` keeps only the pasted rows while `append` keeps
/// untouched existing rows too.
pub fn apply_bulk_edit(
    existing: &[Value],
    rows: &[BulkRow],
    case_style: CaseStyle,
    mode: BulkMode,
    mut new_id: impl FnMut() -> String,
) -> BulkApplyResult {
    let clean: Vec<Value> = existing
        .iter()
        .filter(|item| !value_text(item, "key").trim().is_empty())
        .cloned()
        .collect();
    let mut used_ids: HashSet<String> = HashSet::new();
    let mut built: Vec<Value> = Vec::new();
    let mut descriptions: BTreeMap<String, String> = BTreeMap::new();

    for entry in rows.iter().take(MAX_BULK_ROWS) {
        let source_key = entry.key.trim().to_string();
        if source_key.is_empty() {
            continue;
        }
        let key = apply_case_style(&source_key, case_style).trim().to_string();
        if key.is_empty() {
            continue;
        }
        let description = entry.description.trim().to_string();
        let lower_key = key.to_lowercase();
        let lower_source = source_key.to_lowercase();

        // A repeated key in the pasted text updates the row built above.
        if let Some(duplicate) = built.iter_mut().find(|item| {
            value_text(item, "key").trim().to_lowercase() == lower_key
        }) {
            duplicate["value"] = Value::String(entry.value.clone());
            if !description.is_empty()
                && let Some(id) = duplicate.get("id").and_then(Value::as_str)
            {
                descriptions.insert(id.to_string(), description);
            }
            continue;
        }

        let matched = clean.iter().position(|item| {
            let id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            if used_ids.contains(&id) {
                return false;
            }
            let existing_key = value_text(item, "key").trim().to_lowercase();
            existing_key == lower_source || existing_key == lower_key
        });
        let mut item = if let Some(position) = matched {
            let mut item = clean[position].clone();
            if let Some(id) = item.get("id").and_then(Value::as_str) {
                used_ids.insert(id.to_string());
            }
            item["key"] = Value::String(key);
            item["value"] = Value::String(entry.value.clone());
            item
        } else {
            json!({
                "id": new_id(),
                "key": key,
                "value": entry.value.clone(),
                "enabled": true,
            })
        };
        if !description.is_empty()
            && let Some(id) = item.get("id").and_then(Value::as_str)
        {
            descriptions.insert(id.to_string(), description);
        }
        if item.get("id").is_none() {
            item["id"] = Value::String(new_id());
        }
        built.push(item);
    }

    let items = match mode {
        BulkMode::Replace => built,
        BulkMode::Append => {
            let mut items: Vec<Value> = clean
                .into_iter()
                .filter(|item| {
                    let id = item.get("id").and_then(Value::as_str).unwrap_or_default();
                    !used_ids.contains(id)
                })
                .collect();
            items.extend(built);
            items
        }
    };
    BulkApplyResult { items, descriptions }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_rows_split_quotes_and_separators() {
        assert_eq!(split_quoted_row("a,b,\"c,d\"", ','), vec!["a", "b", "c,d"]);
        assert_eq!(split_quoted_row("\"say \"\"hi\"\"\",x", ','), vec!["say \"hi\"", "x"]);
        assert_eq!(split_quoted_row("a\"b,c", ','), vec!["a\"b", "c"]);
    }

    #[test]
    fn quoted_multiline_cells_round_trip_without_swallowing_rows() {
        let rows = vec![BulkRow {
            key: "x=y\tz".into(),
            value: "line 1\nline 2: colon\t tab".into(),
            description: "note\twith tab".into(),
        }];
        for format in [BulkFormat::Kv, BulkFormat::Desc] {
            let text = serialize_bulk_rows(&rows, format);
            let parsed = parse_bulk_text(&text, format);
            assert_eq!(parsed.rows.len(), 1);
            assert_eq!(parsed.rows[0].key, rows[0].key);
            assert_eq!(parsed.rows[0].value, rows[0].value);
            if format == BulkFormat::Desc {
                assert_eq!(parsed.rows[0].description, rows[0].description);
            }
        }

        let kv = parse_bulk_text("a=foo\"bar\nb=2", BulkFormat::Kv);
        assert_eq!(kv.rows.len(), 2);
        assert_eq!(kv.rows[0].value, "foo\"bar");
        assert_eq!(kv.rows[1].key, "b");
        let desc = parse_bulk_text("note: a\"b: note\nnext: ok: next", BulkFormat::Desc);
        assert_eq!(desc.rows[0].value, "a\"b");
        assert_eq!(desc.rows[1].value, "ok");
        let key_quote = parse_bulk_text("foo\"bar=baz", BulkFormat::Kv);
        assert_eq!(key_quote.rows[0].key, "foo\"bar");
        assert_eq!(key_quote.rows[0].value, "baz");
    }

    #[test]
    fn unclosed_quotes_and_utf8_bom_are_handled_consistently() {
        for format in [BulkFormat::Kv, BulkFormat::Desc] {
            let parsed = parse_bulk_text("a: \"unterminated\nb: 2", format);
            assert!(parsed.rows.is_empty());
            assert!(parsed.error.as_deref().is_some_and(|error| error.contains("引号未闭合")));
            assert!(!parsed.truncated);
        }

        let parsed = parse_bulk_text("\u{feff}page: 1\n", BulkFormat::Kv);
        assert!(parsed.error.is_none());
        assert_eq!(parsed.rows[0].key, "page");
        assert_eq!(parsed.rows[0].value, "1");
    }

    #[test]
    fn kv_parser_handles_colons_equals_tabs_quotes_and_comments() {
        let parsed = parse_bulk_text(
            "# comment\n// skip\npage: 1\nurl = https://a.test/x\ntab\tvalue\n\"q:k\": v\nbare\nblank:",
            BulkFormat::Kv,
        );
        assert!(parsed.error.is_none());
        let keys: Vec<&str> = parsed.rows.iter().map(|row| row.key.as_str()).collect();
        assert_eq!(keys, vec!["page", "url", "tab", "q:k", "bare", "blank"]);
        assert_eq!(parsed.rows[0].value, "1");
        assert_eq!(parsed.rows[1].value, "https://a.test/x");
        assert_eq!(parsed.rows[2].value, "value");
        assert_eq!(parsed.rows[3].value, "v");
        assert_eq!(parsed.rows[4].value, "");
    }

    #[test]
    fn json_parser_flattens_paths_and_reports_errors() {
        let parsed = parse_bulk_text(r#"{"a":1,"nested":{"b":[10,20]},"empty":{},"none":null}"#, BulkFormat::Json);
        assert!(parsed.error.is_none());
        let pairs: Vec<(String, String)> = parsed
            .rows
            .iter()
            .map(|row| (row.key.clone(), row.value.clone()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("a".into(), "1".into()),
                ("nested.b[0]".into(), "10".into()),
                ("nested.b[1]".into(), "20".into()),
                ("empty".into(), "{}".into()),
                ("none".into(), "".into()),
            ]
        );
        let bad = parse_bulk_text("{oops", BulkFormat::Json);
        assert!(bad.error.unwrap().starts_with("JSON 解析失败："));
    }

    #[test]
    fn desc_parser_keeps_last_column_as_description() {
        let parsed = parse_bulk_text("a: 1: note\nurl: https://x: site: extra\ncol\tval\tdesc", BulkFormat::Desc);
        assert_eq!(parsed.rows[0], BulkRow { key: "a".into(), value: "1".into(), description: "note".into() });
        assert_eq!(parsed.rows[1].value, "https://x:site");
        assert_eq!(parsed.rows[1].description, "extra");
        assert_eq!(parsed.rows[2], BulkRow { key: "col".into(), value: "val".into(), description: "desc".into() });
    }

    #[test]
    fn case_styles_and_non_ascii_pass_through() {
        assert_eq!(apply_case_style("user_name", CaseStyle::Camel), "userName");
        assert_eq!(apply_case_style("user_name", CaseStyle::Pascal), "UserName");
        assert_eq!(apply_case_style("userName", CaseStyle::Snake), "user_name");
        assert_eq!(apply_case_style("HTTPStatus", CaseStyle::Snake), "http_status");
        assert_eq!(apply_case_style("x-api-key", CaseStyle::Camel), "xApiKey");
        assert_eq!(apply_case_style("用户名", CaseStyle::Snake), "用户名");
        assert_eq!(apply_case_style("aB", CaseStyle::AsIs), "aB");
    }

    #[test]
    fn serialize_round_trips_and_escapes_cells() {
        let rows = vec![
            BulkRow { key: "a:b".into(), value: "x:y".into(), description: "".into() },
            BulkRow { key: "k".into(), value: "v".into(), description: "d:1".into() },
            BulkRow { key: "".into(), value: "skip".into(), description: "".into() },
        ];
        let kv = serialize_bulk_rows(&rows, BulkFormat::Kv);
        assert_eq!(kv, "\"a:b\": x:y\nk: v");
        let desc = serialize_bulk_rows(&rows, BulkFormat::Desc);
        assert_eq!(desc, "\"a:b\": \"x:y\"\nk: v: \"d:1\"");
        let reparsed = parse_bulk_text(&desc, BulkFormat::Desc);
        assert_eq!(reparsed.rows[0].key, "a:b");
        assert_eq!(reparsed.rows[0].value, "x:y");
        assert_eq!(reparsed.rows[1].description, "d:1");
        let json_text = serialize_bulk_rows(&rows[0..2], BulkFormat::Json);
        assert_eq!(json_text, "{\n  \"a:b\": \"x:y\",\n  \"k\": \"v\"\n}");
    }

    #[test]
    fn bulk_apply_reuses_ids_handles_duplicates_and_descriptions() {
        let existing = vec![
            json!({"id": "a", "key": "page", "value": "1", "enabled": false, "secret": true}),
            json!({"id": "b", "key": "keep", "value": "yes", "enabled": true}),
            json!({"id": "c", "key": "", "value": "ignored", "enabled": true}),
        ];
        let rows = vec![
            BulkRow { key: "Page".into(), value: "2".into(), description: "页码".into() },
            BulkRow { key: "newKey".into(), value: "x".into(), description: "".into() },
            BulkRow { key: "newKey".into(), value: "y".into(), description: "updated".into() },
        ];
        let mut counter = 0;
        let result = apply_bulk_edit(&existing, &rows, CaseStyle::Camel, BulkMode::Append, || {
            counter += 1;
            format!("gen-{counter}")
        });
        assert_eq!(result.items.len(), 3);
        assert_eq!(result.items[0]["id"], "b");
        assert_eq!(result.items[1]["id"], "a");
        assert_eq!(result.items[1]["key"], "page");
        assert_eq!(result.items[1]["value"], "2");
        assert_eq!(result.items[1]["enabled"], false);
        assert_eq!(result.items[1]["secret"], true);
        assert_eq!(result.items[2]["id"], "gen-1");
        assert_eq!(result.items[2]["key"], "newKey");
        assert_eq!(result.items[2]["value"], "y");
        assert_eq!(result.descriptions.get("a").map(String::as_str), Some("页码"));
        assert_eq!(result.descriptions.get("gen-1").map(String::as_str), Some("updated"));

        let replaced = apply_bulk_edit(&existing, &rows, CaseStyle::Camel, BulkMode::Replace, || "gen".into());
        assert_eq!(replaced.items.len(), 2);
        assert_eq!(replaced.items[0]["id"], "a");
        assert_eq!(replaced.items[1]["id"], "gen");
    }

    #[test]
    fn key_value_separator_preserves_tabs_and_spaces_in_values() {
        let tab = parse_bulk_text("a=b\tc", BulkFormat::Kv);
        assert_eq!(tab.rows.len(), 1);
        assert_eq!(tab.rows[0].key, "a");
        assert_eq!(tab.rows[0].value, "b\tc");

        let colon = parse_bulk_text("description: time: 12:00", BulkFormat::Kv);
        assert_eq!(colon.rows.len(), 1);
        assert_eq!(colon.rows[0].key, "description");
        assert_eq!(colon.rows[0].value, "time: 12:00");
    }

    #[test]
    fn items_to_bulk_text_filters_blank_keys_and_truncates_at_limit() {
        let items = vec![
            json!({"id": "1", "key": "a", "value": "1"}),
            json!({"id": "2", "key": " ", "value": "x"}),
        ];
        assert_eq!(items_to_bulk_text(&items), "a: 1");
        let many: Vec<BulkRow> = (0..MAX_BULK_ROWS + 5)
            .map(|index| BulkRow { key: format!("k{index}"), value: "v".into(), description: "".into() })
            .collect();
        let parsed = parse_bulk_text(
            &many.iter().map(|row| format!("{}: {}", row.key, row.value)).collect::<Vec<_>>().join("\n"),
            BulkFormat::Kv,
        );
        assert!(parsed.truncated);
        assert_eq!(parsed.rows.len(), MAX_BULK_ROWS);
    }

    #[test]
    fn json_flatten_marks_the_exact_row_limit_and_reports_truncation() {
        let exact = Value::Object(
            (0..MAX_BULK_ROWS)
                .map(|index| (format!("key{index:04}"), json!(index)))
                .collect(),
        );
        let parsed = parse_bulk_text(&exact.to_string(), BulkFormat::Json);
        assert_eq!(parsed.rows.len(), MAX_BULK_ROWS);
        assert!(!parsed.truncated, "exactly the limit must not show a false warning");

        let overflow = Value::Object(
            (0..MAX_BULK_ROWS + 1)
                .map(|index| (format!("key{index:04}"), json!(index)))
                .collect(),
        );
        let parsed = parse_bulk_text(&overflow.to_string(), BulkFormat::Json);
        assert_eq!(parsed.rows.len(), MAX_BULK_ROWS);
        assert!(parsed.truncated, "silently dropping the 501st JSON leaf must be visible");
    }
}
