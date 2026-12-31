//! Pure scenario helpers aligned with Web `src/lib/scenario.ts`: repeat plan,
//! condition gate, DB-step extraction/assertions, variable substitution and
//! CSV datasets. All functions are deterministic so the runner and UI modal
//! share one implementation.

use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub const MAX_STEP_ITERATIONS: u64 = 100;
pub const MAX_DATASET_ROWS: usize = 200;
const MAX_CSV_CELL: usize = 4096;

pub const STEP_CONDITION_OPS: [&str; 8] =
    ["eq", "ne", "gt", "gte", "lt", "lte", "contains", "exists"];
pub const DB_ASSERT_OPS: [&str; 7] = ["eq", "ne", "gt", "gte", "lt", "lte", "contains"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepeatIteration {
    pub bindings: BTreeMap<String, String>,
    pub label: String,
}

fn numeric(value: &str) -> Option<f64> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    trimmed.parse::<f64>().ok().filter(|parsed| parsed.is_finite())
}

/// Compare values with Web numeric-aware semantics (`compareValues`).
pub fn compare_values(op: &str, actual: &str, expected: &str) -> bool {
    let actual_number = numeric(actual);
    let expected_number = numeric(expected);
    let numeric_pair = match (actual_number, expected_number) {
        (Some(left), Some(right)) => Some((left, right)),
        _ => None,
    };
    match op {
        "eq" => match numeric_pair {
            Some((left, right)) => left == right,
            None => actual == expected,
        },
        "ne" => match numeric_pair {
            Some((left, right)) => left != right,
            None => actual != expected,
        },
        "gt" => numeric_pair.is_some_and(|(left, right)| left > right),
        "gte" => numeric_pair.is_some_and(|(left, right)| left >= right),
        "lt" => numeric_pair.is_some_and(|(left, right)| left < right),
        "lte" => numeric_pair.is_some_and(|(left, right)| left <= right),
        "contains" => actual.contains(expected),
        _ => false,
    }
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// Compute the iteration plan for a step's `repeat` config.
pub fn compute_repeat_iterations(
    repeat: Option<&Value>,
    vars: &BTreeMap<String, String>,
) -> Result<Vec<RepeatIteration>, String> {
    let repeat = repeat.filter(|value| value.is_object());
    let over = repeat
        .and_then(|value| value.get("over"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    let has_count = repeat.is_some_and(|value| value.get("count").is_some_and(|count| !count.is_null()));
    if repeat.is_none() || (over.is_empty() && !has_count) {
        return Ok(vec![RepeatIteration { bindings: BTreeMap::new(), label: String::new() }]);
    }
    let index_var = repeat
        .and_then(|value| value.get("indexVar"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if !over.is_empty() {
        let raw = vars.get(over).ok_or_else(|| format!("循环遍历失败：场景变量 {over} 不存在"))?;
        let parsed: Value = serde_json::from_str(raw)
            .map_err(|_| format!("循环遍历失败：变量 {over} 不是合法 JSON 数组"))?;
        let Some(items) = parsed.as_array() else {
            return Err(format!("循环遍历失败：变量 {over} 的值不是数组"));
        };
        if items.len() as u64 > MAX_STEP_ITERATIONS {
            return Err(format!(
                "循环遍历失败：数组长度 {} 超过单步上限 {MAX_STEP_ITERATIONS}",
                items.len()
            ));
        }
        let item_var = repeat
            .and_then(|value| value.get("itemVar"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or("item");
        return Ok(items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let mut bindings = BTreeMap::new();
                bindings.insert(item_var.to_string(), scalar_text(item));
                if !index_var.is_empty() {
                    bindings.insert(index_var.to_string(), index.to_string());
                }
                RepeatIteration { bindings, label: format!("{over}[{index}]") }
            })
            .collect());
    }
    let count_value = repeat.and_then(|value| value.get("count")).cloned().unwrap_or(Value::Null);
    let Some(count) = count_value.as_u64() else {
        return Err(format!("循环次数无效：{count_value}"));
    };
    if count < 1 {
        return Err(format!("循环次数无效：{count}"));
    }
    if count > MAX_STEP_ITERATIONS {
        return Err(format!("循环次数 {count} 超过单步上限 {MAX_STEP_ITERATIONS}"));
    }
    let total = count as usize;
    Ok((0..total)
        .map(|index| {
            let mut bindings = BTreeMap::new();
            if !index_var.is_empty() {
                bindings.insert(index_var.to_string(), index.to_string());
            }
            let label = if total > 1 { format!("第 {}/{total} 次", index + 1) } else { String::new() };
            RepeatIteration { bindings, label }
        })
        .collect())
}

/// Evaluate a step's condition gate against the current variable table.
pub fn evaluate_step_condition(
    condition: Option<&Value>,
    vars: &BTreeMap<String, String>,
) -> (bool, Option<String>) {
    let Some(condition) = condition.filter(|value| value.is_object()) else {
        return (true, None);
    };
    let var = condition.get("varName").and_then(Value::as_str).unwrap_or_default();
    let op = condition.get("op").and_then(Value::as_str).unwrap_or("eq");
    let expected = condition.get("value").and_then(Value::as_str).unwrap_or_default();
    let actual = vars.get(var).cloned();
    if op == "exists" {
        return (actual.as_deref().is_some_and(|value| !value.is_empty()), actual);
    }
    let Some(actual) = actual else {
        return (false, None);
    };
    (compare_values(op, &actual, expected), Some(actual))
}

/// Substitute `{{name}}` placeholders; unknown variables stay intact.
pub fn substitute_variables(template: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find("}}") {
            let name = after[..end].trim();
            if let Some(value) = vars.get(name) {
                out.push_str(value);
            } else {
                out.push_str("{{");
                out.push_str(&after[..end]);
                out.push_str("}}");
            }
            rest = &after[end + 2..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DbStepEvaluation {
    pub extracted: BTreeMap<String, String>,
    pub passed: u64,
    pub failed: u64,
    pub error: Option<String>,
}

fn cell_at(result: &Value, row: usize, column: &str) -> Option<String> {
    if column.is_empty() {
        return None;
    }
    let value = result.get("rows")?.as_array()?.get(row)?.get(column)?;
    Some(scalar_text(value))
}

/// Evaluate DB-step extracts and asserts against `db_query` output.
pub fn evaluate_db_step(db: &Value, result: Option<&Value>, failure: Option<&str>) -> DbStepEvaluation {
    let mut evaluation = DbStepEvaluation::default();
    if let Some(error) = failure {
        evaluation.failed = 1;
        evaluation.error = Some(error.to_string());
        return evaluation;
    }
    let Some(result) = result else {
        evaluation.failed = 1;
        evaluation.error = Some("数据库步骤没有返回结果".into());
        return evaluation;
    };
    let row_count = result.get("rows").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
    for extract in db.get("extracts").and_then(Value::as_array).into_iter().flatten() {
        let var = extract.get("varName").and_then(Value::as_str).unwrap_or_default().trim();
        if var.is_empty() {
            continue;
        }
        let column = extract.get("column").and_then(Value::as_str).unwrap_or_default().trim();
        let row = extract.get("row").and_then(Value::as_u64).unwrap_or(0) as usize;
        let Some(value) = cell_at(result, row, column) else {
            evaluation.failed += 1;
            evaluation.error = Some(format!(
                "提取「{var}」失败：第 {row} 行不存在列 {}",
                if column.is_empty() { "(空)" } else { column }
            ));
            return evaluation;
        };
        evaluation.extracted.insert(var.to_string(), value);
    }
    for assertion in db.get("asserts").and_then(Value::as_array).into_iter().flatten() {
        let target = assertion.get("target").and_then(Value::as_str).unwrap_or("rows");
        let column = assertion.get("column").and_then(Value::as_str).unwrap_or_default().trim();
        let row = assertion.get("row").and_then(Value::as_u64).unwrap_or(0) as usize;
        let op = assertion.get("op").and_then(Value::as_str).unwrap_or("eq");
        let expected = assertion.get("value").and_then(Value::as_str).unwrap_or_default();
        let actual = if target == "rows" {
            Some(row_count.to_string())
        } else {
            cell_at(result, row, column)
        };
        let Some(actual) = actual else {
            evaluation.failed += 1;
            evaluation.error = Some(format!(
                "断言失败：第 {row} 行不存在列 {}",
                if column.is_empty() { "(空)" } else { column }
            ));
            continue;
        };
        if compare_values(op, &actual, expected) {
            evaluation.passed += 1;
        } else {
            evaluation.failed += 1;
            let label = if target == "rows" { "行数".to_string() } else { format!("第 {row} 行 {column}") };
            evaluation.error = Some(format!("断言失败：{label} {op} {expected}，实际 {actual}"));
        }
    }
    evaluation
}

/// Parse the modal repeat fields into a stored `repeat` object.
pub fn parse_repeat_fields(
    count: &str,
    over: &str,
    item_var: &str,
    index_var: &str,
) -> Result<Option<Value>, String> {
    let over = over.trim();
    let index_var = index_var.trim();
    if !over.is_empty() {
        if over.chars().any(char::is_control) {
            return Err("循环数组变量名包含非法控制字符".into());
        }
        let item_var = item_var.trim();
        let item_var = if item_var.is_empty() { "item" } else { item_var };
        if item_var.chars().any(char::is_control) {
            return Err("循环元素变量名包含非法控制字符".into());
        }
        if index_var.chars().any(char::is_control) {
            return Err("循环下标变量名包含非法控制字符".into());
        }
        return Ok(Some(json!({ "over": over, "itemVar": item_var, "indexVar": index_var })));
    }
    let count = count.trim();
    if count.is_empty() {
        return Ok(None);
    }
    let parsed = count
        .parse::<u64>()
        .map_err(|_| format!("循环次数无效：{count}"))?;
    if !(1..=MAX_STEP_ITERATIONS).contains(&parsed) {
        return Err(format!("循环次数必须在 1-{MAX_STEP_ITERATIONS} 之间"));
    }
    if index_var.chars().any(char::is_control) {
        return Err("循环下标变量名包含非法控制字符".into());
    }
    let mut object = Map::new();
    object.insert("count".into(), json!(parsed));
    if !index_var.is_empty() {
        object.insert("indexVar".into(), json!(index_var));
    }
    Ok(Some(Value::Object(object)))
}

/// Parse the modal condition fields into a stored `condition` object.
pub fn parse_condition_fields(var_name: &str, op: &str, value: &str) -> Result<Option<Value>, String> {
    let var_name = var_name.trim();
    if var_name.is_empty() {
        return Ok(None);
    }
    if var_name.chars().any(char::is_control) || value.chars().any(char::is_control) {
        return Err("步骤条件包含非法控制字符".into());
    }
    let op = if op.trim().is_empty() { "eq".to_string() } else { op.trim().to_ascii_lowercase() };
    if !STEP_CONDITION_OPS.contains(&op.as_str()) {
        return Err(format!("步骤条件操作符无效：{op}"));
    }
    Ok(Some(json!({ "varName": var_name, "op": op, "value": value.trim() })))
}

/// Parse DB extract rows from modal text lines `varName=column@row`.
pub fn parse_db_extracts_text(text: &str) -> Result<Vec<Value>, String> {
    let mut rows = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((var, target)) = trimmed.split_once('=') else {
            return Err(format!("第 {} 行 DB 提取缺少 =: {trimmed}", index + 1));
        };
        let var = var.trim();
        if var.is_empty() || var.chars().any(char::is_control) {
            return Err(format!("第 {} 行 DB 提取变量名无效", index + 1));
        }
        let (column, row) = match target.trim().split_once('@') {
            Some((column, row)) => {
                let row = row.trim();
                let parsed = if row.is_empty() { 0u64 } else {
                    row.parse::<u64>().map_err(|_| format!("第 {} 行 DB 提取行号无效: {row}", index + 1))?
                };
                (column.trim(), parsed)
            }
            None => (target.trim(), 0u64),
        };
        let column = column.trim();
        if column.is_empty() || column.chars().any(char::is_control) {
            return Err(format!("第 {} 行 DB 提取列名无效", index + 1));
        }
        rows.push(json!({ "varName": var, "column": column, "row": row }));
        if rows.len() > 64 {
            return Err("DB 提取最多 64 项".into());
        }
    }
    Ok(rows)
}

/// Render DB extracts back into the modal text form.
pub fn format_db_extracts_text(db: &Value) -> String {
    db.get("extracts")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .map(|row| {
                    let var = row.get("varName").and_then(Value::as_str).unwrap_or_default();
                    let column = row.get("column").and_then(Value::as_str).unwrap_or_default();
                    let row_index = row.get("row").and_then(Value::as_u64).unwrap_or(0);
                    format!("{var}={column}@{row_index}")
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// Parse DB asserts from modal text: `rows eq 1` or `cell.column@row eq value`.
pub fn parse_db_asserts_text(text: &str) -> Result<Vec<Value>, String> {
    let mut rows = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        let (target, column, row_index): (&str, &str, u64) = if parts[0] == "rows" {
            ("rows", "", 0)
        } else if let Some(spec) = parts[0].strip_prefix("cell.") {
            let (column, row_index) = match spec.split_once('@') {
                Some((column, row)) => {
                    let row = row.trim();
                    let row = if row.is_empty() {
                        0
                    } else {
                        row.parse::<u64>().map_err(|_| format!("第 {} 行 DB 断言行号无效: {row}", index + 1))?
                    };
                    (column.trim(), row)
                }
                None => (spec.trim(), 0),
            };
            if column.is_empty() || column.chars().any(char::is_control) {
                return Err(format!("第 {} 行 DB 断言列名无效", index + 1));
            }
            ("cell", column, row_index)
        } else {
            return Err(format!("第 {} 行 DB 断言格式无效: {trimmed}", index + 1));
        };
        if parts.len() < 2 {
            return Err(format!("第 {} 行 DB 断言缺少操作符: {trimmed}", index + 1));
        }
        let op = parts[1].to_ascii_lowercase();
        if !DB_ASSERT_OPS.contains(&op.as_str()) {
            return Err(format!("第 {} 行 DB 断言操作符无效: {op}", index + 1));
        }
        let value = if parts.len() > 2 { parts[2..].join(" ") } else { String::new() };
        if value.chars().any(char::is_control) || target.chars().any(char::is_control) {
            return Err(format!("第 {} 行 DB 断言包含非法控制字符", index + 1));
        }
        rows.push(json!({
            "target": target, "column": column, "row": row_index, "op": op, "value": value,
        }));
        if rows.len() > 64 {
            return Err("DB 断言最多 64 项".into());
        }
    }
    Ok(rows)
}

/// Render DB asserts back into the modal text form.
pub fn format_db_asserts_text(db: &Value) -> String {
    db.get("asserts")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .map(|row| {
                    let target = row.get("target").and_then(Value::as_str).unwrap_or("rows");
                    let column = row.get("column").and_then(Value::as_str).unwrap_or_default();
                    let row_index = row.get("row").and_then(Value::as_u64).unwrap_or(0);
                    let op = row.get("op").and_then(Value::as_str).unwrap_or("eq");
                    let value = row.get("value").and_then(Value::as_str).unwrap_or_default();
                    if target == "rows" {
                        format!("rows {op} {value}")
                    } else if row_index == 0 {
                        format!("cell.{column} {op} {value}")
                    } else {
                        format!("cell.{column}@{row_index} {op} {value}")
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn split_csv_line(line: &str) -> Vec<String> {
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut chars = line.chars().peekable();
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    current.push('"');
                } else {
                    quoted = false;
                }
            } else {
                current.push(ch);
            }
        } else if ch == '"' && current.is_empty() {
            quoted = true;
        } else if ch == ',' {
            cells.push(std::mem::take(&mut current));
        } else {
            current.push(ch);
        }
    }
    cells.push(current);
    cells
        .into_iter()
        .map(|cell| {
            if cell.chars().count() > MAX_CSV_CELL {
                cell.chars().take(MAX_CSV_CELL).collect()
            } else {
                cell
            }
        })
        .collect()
}

fn split_csv_records(text: &str) -> Result<Vec<String>, String> {
    let mut records = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut field_start = true;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if quoted {
            current.push(ch);
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    if let Some(escaped) = chars.next() {
                        current.push(escaped);
                    }
                } else {
                    quoted = false;
                }
            }
        } else if ch == '"' && field_start {
            quoted = true;
            field_start = false;
            current.push(ch);
        } else if ch == ',' {
            field_start = true;
            current.push(ch);
        } else if ch == '\n' || ch == '\r' {
            if ch == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            if !current.trim().is_empty() {
                records.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
            field_start = true;
        } else {
            field_start = false;
            current.push(ch);
        }
    }
    if quoted {
        return Err("CSV 引号未闭合".into());
    }
    if !current.trim().is_empty() {
        records.push(current);
    }
    Ok(records)
}

/// Parse CSV text into dataset columns + row objects (Web `parseCsvDataset`).
pub fn parse_csv_dataset(text: &str) -> (Vec<String>, Vec<Value>, Option<String>) {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let records = match split_csv_records(text) {
        Ok(records) => records,
        Err(error) => return (Vec::new(), Vec::new(), Some(error)),
    };
    if records.len() < 2 {
        return (Vec::new(), Vec::new(), Some("数据集至少需要表头 + 1 行数据".into()));
    }
    let columns: Vec<String> = split_csv_line(&records[0]).into_iter().map(|cell| cell.trim().to_string()).collect();
    if columns.iter().any(|column| column.is_empty()) {
        return (Vec::new(), Vec::new(), Some("表头存在空列名".into()));
    }
    if columns.iter().enumerate().any(|(index, column)| columns[..index].contains(column)) {
        return (Vec::new(), Vec::new(), Some("表头存在重复列名".into()));
    }
    let mut rows = Vec::new();
    let mut warning = None;
    for line in &records[1..] {
        let cells = split_csv_line(line);
        let mut row = Map::new();
        for (index, column) in columns.iter().enumerate() {
            row.insert(column.clone(), json!(cells.get(index).cloned().unwrap_or_default()));
        }
        rows.push(Value::Object(row));
    }
    if rows.len() > MAX_DATASET_ROWS {
        rows.truncate(MAX_DATASET_ROWS);
        warning = Some(format!("数据行数超过上限 {MAX_DATASET_ROWS}，已截断"));
    }
    (columns, rows, warning)
}

/// Render dataset rows back to CSV text for the editor modal.
pub fn dataset_to_csv(columns: &[String], rows: &[Value]) -> String {
    let escape = |value: &str| {
        if value.contains(',') || value.contains('"') || value.contains('\n') || value.contains('\r') {
            format!("\"{}\"", value.replace('"', "\"\""))
        } else {
            value.to_string()
        }
    };
    let mut lines = vec![columns.iter().map(|column| escape(column)).collect::<Vec<_>>().join(",")];
    for row in rows {
        lines.push(
            columns
                .iter()
                .map(|column| {
                    let cell = row.get(column).and_then(Value::as_str).unwrap_or_default();
                    escape(cell)
                })
                .collect::<Vec<_>>()
                .join(","),
        );
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeat_iterations_cover_count_over_and_errors() {
        assert_eq!(compute_repeat_iterations(None, &BTreeMap::new()).expect("default").len(), 1);
        let mut vars = BTreeMap::new();
        vars.insert("items".into(), "[1,{\"a\":2},\"x\"]".into());
        let over = compute_repeat_iterations(Some(&json!({"over": "items", "itemVar": "it", "indexVar": "idx"})), &vars)
            .expect("over plan");
        assert_eq!(over.len(), 3);
        assert_eq!(over[0].bindings.get("it").map(String::as_str), Some("1"));
        assert_eq!(over[0].bindings.get("idx").map(String::as_str), Some("0"));
        assert_eq!(over[1].bindings.get("it").map(String::as_str), Some("{\"a\":2}"));
        assert_eq!(over[2].label, "items[2]");

        let count = compute_repeat_iterations(Some(&json!({"count": 3, "indexVar": "i"})), &BTreeMap::new())
            .expect("count plan");
        assert_eq!(count.len(), 3);
        assert_eq!(count[2].bindings.get("i").map(String::as_str), Some("2"));
        assert_eq!(count[2].label, "第 3/3 次");

        assert!(compute_repeat_iterations(Some(&json!({"over": "missing"})), &vars).is_err());
        assert!(compute_repeat_iterations(Some(&json!({"over": "items"})), &BTreeMap::from([("items".into(), "{\"a\":1}".into())])).is_err());
        assert!(compute_repeat_iterations(Some(&json!({"count": 0})), &BTreeMap::new()).is_err());
        assert!(compute_repeat_iterations(Some(&json!({"count": 101})), &BTreeMap::new()).is_err());
    }

    #[test]
    fn csv_parser_drops_utf8_bom_from_the_first_header() {
        let (columns, rows, warning) =
            parse_csv_dataset("\u{feff}name,note\r\nrow,ok\r\n");
        assert_eq!(columns, vec!["name", "note"]);
        assert_eq!(rows, vec![json!({"name": "row", "note": "ok"})]);
        assert!(warning.is_none());
    }

    #[test]
    fn conditions_substitution_and_compare_follow_web_semantics() {
        assert!(compare_values("eq", "42", "42.0"));
        assert!(compare_values("gt", "10", "2"));
        assert!(!compare_values("gt", "a", "2"));
        assert!(compare_values("contains", "hello world", "lo w"));
        assert!(compare_values("ne", "a", "b"));

        let vars = BTreeMap::from([
            ("count".into(), "10".into()),
            ("empty".into(), "".into()),
            ("url".into(), "https://example.test".into()),
        ]);
        assert_eq!(evaluate_step_condition(Some(&json!({"varName": "count", "op": "gte", "value": "2"})), &vars), (true, Some("10".into())));
        assert_eq!(evaluate_step_condition(Some(&json!({"varName": "missing", "op": "exists"})), &vars), (false, None));
        assert_eq!(evaluate_step_condition(Some(&json!({"varName": "empty", "op": "exists"})), &vars), (false, Some(String::new())));
        assert_eq!(evaluate_step_condition(Some(&json!({"varName": "url", "op": "exists"})), &vars), (true, Some("https://example.test".into())));
        assert!(!evaluate_step_condition(Some(&json!({"varName": "count", "op": "lt", "value": "5"})), &vars).0);

        assert_eq!(
            substitute_variables("{{ url }}/users/{{count}}/{{missing}}", &vars),
            "https://example.test/users/10/{{missing}}"
        );
    }

    #[test]
    fn db_step_evaluation_extracts_and_asserts() {
        let result = json!({
            "rows": [
                { "id": 7, "name": "alice", "note": null },
                { "id": 8, "name": "bob" }
            ],
            "rowsAffected": 0,
        });
        let db = json!({
            "extracts": [{"varName": "userId", "column": "id", "row": 0}],
            "asserts": [
                {"target": "rows", "op": "eq", "value": "2"},
                {"target": "cell", "column": "name", "row": 1, "op": "contains", "value": "ob"},
                {"target": "cell", "column": "note", "row": 0, "op": "eq", "value": "null"}
            ],
        });
        let evaluation = evaluate_db_step(&db, Some(&result), None);
        assert_eq!(evaluation.extracted.get("userId").map(String::as_str), Some("7"));
        assert_eq!(evaluation.passed, 3);
        assert_eq!(evaluation.failed, 0);
        assert!(evaluation.error.is_none());

        let missing = json!({"extracts": [{"varName": "x", "column": "nope", "row": 0}]});
        let failed = evaluate_db_step(&missing, Some(&result), None);
        assert_eq!(failed.failed, 1);
        assert!(failed.error.as_deref().is_some_and(|error| error.contains("提取「x」失败")));

        let bad_assert = json!({"asserts": [{"target": "rows", "op": "gt", "value": "9"}]});
        let failed = evaluate_db_step(&bad_assert, Some(&result), None);
        assert_eq!(failed.failed, 1);
        assert!(failed.error.as_deref().is_some_and(|error| error.contains("行数 gt 9")));

        let failure = evaluate_db_step(&db, None, Some("连接失败"));
        assert_eq!(failure.failed, 1);
        assert_eq!(failure.error.as_deref(), Some("连接失败"));
    }

    #[test]
    fn modal_field_parsers_roundtrip_repeat_condition_and_db_rows() {
        let repeat = parse_repeat_fields("3", "", "", "idx").expect("count repeat");
        assert_eq!(repeat, Some(json!({"count": 3, "indexVar": "idx"})));
        let repeat = parse_repeat_fields("", "items", "", "").expect("over repeat");
        assert_eq!(repeat, Some(json!({"over": "items", "itemVar": "item", "indexVar": ""})));
        assert!(parse_repeat_fields("0", "", "", "").is_err());
        assert!(parse_repeat_fields("abc", "", "", "").is_err());

        assert_eq!(parse_condition_fields("", "eq", "x").expect("no condition"), None);
        assert_eq!(
            parse_condition_fields(" userId ", "EQ", " 42 ").expect("condition"),
            Some(json!({"varName": "userId", "op": "eq", "value": "42"}))
        );
        assert!(parse_condition_fields("userId", "bogus", "1").is_err());

        let extracts = parse_db_extracts_text("userId=id@0\nname=name").expect("extracts");
        assert_eq!(extracts[0], json!({"varName": "userId", "column": "id", "row": 0}));
        assert_eq!(extracts[1], json!({"varName": "name", "column": "name", "row": 0}));
        let db = json!({"extracts": extracts});
        assert_eq!(format_db_extracts_text(&db), "userId=id@0\nname=name@0");
        assert!(parse_db_extracts_text("missing-equals").is_err());
        assert!(parse_db_extracts_text("var=column@bad").is_err());

        let asserts = parse_db_asserts_text("rows eq 2\ncell.name@1 contains hello world").expect("asserts");
        assert_eq!(asserts[0]["target"], "rows");
        assert_eq!(asserts[1]["column"], "name");
        assert_eq!(asserts[1]["row"], 1);
        assert_eq!(asserts[1]["value"], "hello world");
        let db = json!({"asserts": asserts});
        assert_eq!(format_db_asserts_text(&db), "rows eq 2\ncell.name@1 contains hello world");
        assert!(parse_db_asserts_text("cell.name equals x").is_err());
        assert!(parse_db_asserts_text("rows").is_err());
    }

    #[test]
    fn csv_dataset_parses_quotes_limits_and_roundtrips() {
        let (columns, rows, warning) = parse_csv_dataset("userId,name\n101,\"Alice, A\"\n102,Bob\n");
        assert!(warning.is_none());
        assert_eq!(columns, vec!["userId", "name"]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["name"], "Alice, A");
        assert_eq!(rows[1]["userId"], "102");
        let csv = dataset_to_csv(&columns, &rows);
        assert_eq!(csv, "userId,name\n101,\"Alice, A\"\n102,Bob");
        let multiline_columns = vec!["name".to_string(), "note".to_string()];
        let multiline_rows = vec![
            json!({"name": "Alice", "note": "第一行\n第二行, \"引号\""}),
            json!({"name": "Bob", "note": ""}),
        ];
        let csv = dataset_to_csv(&multiline_columns, &multiline_rows);
        let (columns, rows, warning) = parse_csv_dataset(&csv);
        assert!(warning.is_none());
        assert_eq!(columns, multiline_columns);
        assert_eq!(rows[0]["note"], "第一行\n第二行, \"引号\"");
        assert_eq!(rows[1]["name"], "Bob");

        let carriage_columns = vec!["name".to_string(), "note".to_string()];
        let carriage_rows = vec![json!({"name": "Alice", "note": "bare\rCR\r\nand CRLF"})];
        let csv = dataset_to_csv(&carriage_columns, &carriage_rows);
        let (columns, rows, warning) = parse_csv_dataset(&csv);
        assert!(warning.is_none());
        assert_eq!(columns, carriage_columns);
        assert_eq!(rows[0]["note"], "bare\rCR\r\nand CRLF");

        let (_, _, error) = parse_csv_dataset("only-header");
        assert!(error.is_some());
        let (_, _, error) = parse_csv_dataset("a,,c\n1,2,3");
        assert_eq!(error.as_deref(), Some("表头存在空列名"));
        let (_, _, error) = parse_csv_dataset("a,b,a\n1,2,3");
        assert_eq!(error.as_deref(), Some("表头存在重复列名"));

        let (columns, rows, error) =
            parse_csv_dataset("name,note\nAlice,\"never closed\nnext,row\n");
        assert!(columns.is_empty());
        assert!(rows.is_empty());
        assert!(error.as_deref().is_some_and(|message| message.contains("引号未闭合")));

        let mut many = String::from("id\n");
        for index in 0..205 {
            many.push_str(&index.to_string());
            many.push('\n');
        }
        let (columns, rows, warning) = parse_csv_dataset(&many);
        assert_eq!(columns, vec!["id"]);
        assert_eq!(rows.len(), MAX_DATASET_ROWS);
        assert!(warning.as_deref().is_some_and(|text| text.contains("截断")));
    }
}
