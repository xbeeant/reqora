//! Pure single-interface case model mirroring Web `src/lib/cases.ts`:
//! case creation from an interface request, manual sync merging (keep the
//! scenario's saved values while accepting new interface rows/fields), stale
//! detection, grouping and ordering.

use serde_json::{Value, json};

use crate::workspace::draft_from_request;

/// Web `CASE_GROUPS` order.
pub const CASE_GROUPS: [&str; 5] = ["正向", "负向", "边界值", "安全性", "其他"];

const CASE_ROW_VALUE_FIELDS: [&str; 6] = ["value", "enabled", "secret", "file", "fileName", "contentType"];

/// Interface content revision: `contentUpdatedAt ?? updatedAt ?? 0`.
pub fn request_content_stamp(request: &Value) -> u64 {
    request.get("contentUpdatedAt").and_then(Value::as_u64)
        .or_else(|| request.get("updatedAt").and_then(Value::as_u64))
        .unwrap_or(0)
}

/// Web `newCaseFromRequest`: copy the interface request with a fresh id,
/// strip the interface documentation, keep `updatedAt: 0` and stamp
/// `syncedAt` from the source interface.
pub fn new_case_from_request(
    request: &Value,
    name: &str,
    group: &str,
    id: String,
    request_copy_id: String,
    now: u64,
) -> Value {
    let mut req = draft_from_request(request);
    if let Some(obj) = req.as_object_mut() {
        obj.insert("id".into(), Value::String(request_copy_id));
        obj.remove("doc");
        obj.insert("updatedAt".into(), json!(0));
    }
    let synced_at = {
        let stamp = request_content_stamp(request);
        if stamp > 0 { stamp } else { now }
    };
    json!({
        "id": id,
        "requestId": request.get("id").and_then(Value::as_str).unwrap_or_default(),
        "name": name,
        "group": group,
        "description": "",
        "enabled": true,
        "request": req,
        "syncedAt": synced_at,
        "createdAt": now,
        "updatedAt": now,
    })
}

fn has_text(value: Option<&Value>) -> bool {
    value.and_then(Value::as_str).is_some_and(|text| !text.trim().is_empty())
}

fn rows_of<'a>(root: &'a Value, key: &str) -> Vec<&'a Value> {
    root.get(key).and_then(Value::as_array).map(|rows| rows.iter().collect()).unwrap_or_default()
}

/// Web `mergeCaseRows`: the interface owns the row shape/order; the case owns
/// the values already entered for a surviving row (match by stable id, then by
/// trimmed lower-case key).
pub fn merge_case_rows(incoming: &[Value], existing: &[Value]) -> Vec<Value> {
    let mut used = vec![false; existing.len()];
    let mut out = Vec::with_capacity(incoming.len());
    for row in incoming {
        let key = row.get("key").and_then(Value::as_str).unwrap_or("");
        if key.is_empty() {
            out.push(row.clone());
            continue;
        }
        let lower_key = key.trim().to_ascii_lowercase();
        let id = row.get("id").and_then(Value::as_str);
        let mut matched: Option<usize> = None;
        if let Some(id) = id {
            matched = existing.iter().enumerate().find(|(index, old)| {
                !used[*index] && old.get("id").and_then(Value::as_str) == Some(id)
            }).map(|(index, _)| index);
        }
        if matched.is_none() {
            matched = existing.iter().enumerate().find(|(index, old)| {
                !used[*index]
                    && old.get("key").and_then(Value::as_str)
                        .map(|old_key| old_key.trim().to_ascii_lowercase() == lower_key)
                        .unwrap_or(false)
            }).map(|(index, _)| index);
        }
        let Some(index) = matched else {
            out.push(row.clone());
            continue;
        };
        used[index] = true;
        let saved = &existing[index];
        let mut merged = row.clone();
        if let Some(saved_id) = saved.get("id").cloned()
            && let Some(obj) = merged.as_object_mut()
        {
            obj.insert("id".into(), saved_id);
        }
        if let Some(obj) = merged.as_object_mut() {
            for field in CASE_ROW_VALUE_FIELDS {
                if let Some(value) = saved.get(field) {
                    obj.insert(field.into(), value.clone());
                }
            }
        }
        out.push(merged);
    }
    out
}

fn is_object(value: &Value) -> bool {
    value.is_object()
}

/// Web `mergeJsonValue`.
pub fn merge_json_value(template: &Value, saved: &Value) -> Value {
    match (template, saved) {
        (Value::Array(incoming), Value::Array(old)) => {
            let mut merged = Vec::with_capacity(incoming.len().max(old.len()));
            for (index, item) in incoming.iter().enumerate() {
                match old.get(index) {
                    Some(saved_item) => merged.push(merge_json_value(item, saved_item)),
                    None => merged.push(item.clone()),
                }
            }
            for item in old.iter().skip(incoming.len()) {
                merged.push(item.clone());
            }
            Value::Array(merged)
        }
        (incoming, old) if is_object(incoming) && is_object(old) => {
            let (Some(incoming_obj), Some(old_obj)) = (incoming.as_object(), old.as_object()) else {
                return old.clone();
            };
            let mut out = serde_json::Map::new();
            for (key, value) in incoming_obj {
                match old_obj.get(key) {
                    Some(saved_value) => {
                        out.insert(key.clone(), merge_json_value(value, saved_value));
                    }
                    None => {
                        out.insert(key.clone(), value.clone());
                    }
                }
            }
            for (key, value) in old_obj {
                if !out.contains_key(key) {
                    out.insert(key.clone(), value.clone());
                }
            }
            Value::Object(out)
        }
        _ => saved.clone(),
    }
}

/// Web `mergeJsonContent`.
pub fn merge_json_content(existing: &str, incoming: &str) -> String {
    let saved = existing.trim();
    let next = incoming.trim();
    if saved.is_empty() {
        return incoming.to_string();
    }
    if next.is_empty() {
        return saved.to_string();
    }
    match (serde_json::from_str::<Value>(next), serde_json::from_str::<Value>(saved)) {
        (Ok(incoming_value), Ok(saved_value)) => {
            serde_json::to_string_pretty(&merge_json_value(&incoming_value, &saved_value))
                .unwrap_or_else(|_| saved.to_string())
        }
        _ => saved.to_string(),
    }
}

fn body_type(body: &Value) -> &str {
    body.get("type").and_then(Value::as_str).unwrap_or("none")
}

/// Web `mergeCaseBody`.
pub fn merge_case_body(existing: &Value, incoming: &Value) -> Value {
    let (old_type, new_type) = (body_type(existing), body_type(incoming));
    let mut merged = incoming.clone();
    if old_type != new_type {
        return merged;
    }
    match new_type {
        "formUrlEncoded" | "formData" => {
            let old_rows: Vec<Value> = rows_of(existing, "items").into_iter().cloned().collect();
            let new_rows: Vec<Value> = rows_of(incoming, "items").into_iter().cloned().collect();
            merged["items"] = Value::Array(merge_case_rows(&new_rows, &old_rows));
        }
        "json" => {
            let old = existing.get("content").and_then(Value::as_str).unwrap_or("");
            let new = incoming.get("content").and_then(Value::as_str).unwrap_or("");
            merged["content"] = json!(merge_json_content(old, new));
        }
        "raw" => {
            if has_text(existing.get("content")) {
                merged["content"] = existing.get("content").cloned().unwrap_or(Value::Null);
            }
        }
        "graphql" => {
            if has_text(existing.get("query")) {
                merged["query"] = existing.get("query").cloned().unwrap_or(Value::Null);
            }
            let old_vars = existing.get("variables").and_then(Value::as_str).unwrap_or("");
            let new_vars = incoming.get("variables").and_then(Value::as_str).unwrap_or("");
            merged["variables"] = json!(merge_json_content(old_vars, new_vars));
        }
        "binary" if has_text(existing.get("data")) => {
            merged["data"] = existing.get("data").cloned().unwrap_or(Value::Null);
        }
        _ => {}
    }
    merged
}

/// Web `mergeCaseAuth`: same auth type keeps the case's saved credentials.
pub fn merge_case_auth(existing: Option<&Value>, incoming: Option<&Value>) -> Value {
    let next = incoming.cloned().unwrap_or_else(|| json!({ "type": "none" }));
    let Some(existing) = existing else { return next; };
    let existing_type = existing.get("type").and_then(Value::as_str).unwrap_or("none");
    let next_type = next.get("type").and_then(Value::as_str).unwrap_or("none");
    if existing_type == next_type { existing.clone() } else { next }
}

/// Web `syncCaseFromRequest`: refresh the interface definition while keeping
/// the scenario values entered in the case.
pub fn sync_case_from_request(case_item: &Value, request: &Value, now: u64) -> Value {
    let incoming = draft_from_request(request);
    let saved = draft_from_request(case_item.get("request").unwrap_or(&Value::Null));
    let mut merged = incoming.clone();
    if let Some(obj) = merged.as_object_mut() {
        if let Some(id) = saved.get("id").cloned() {
            obj.insert("id".into(), id);
        }
        obj.remove("doc");
        obj.insert("updatedAt".into(), json!(0));
    }
    let headers = merge_case_rows(&rows_of(&incoming, "headers").into_iter().cloned().collect::<Vec<_>>(),
        &rows_of(&saved, "headers").into_iter().cloned().collect::<Vec<_>>());
    let query = merge_case_rows(&rows_of(&incoming, "query").into_iter().cloned().collect::<Vec<_>>(),
        &rows_of(&saved, "query").into_iter().cloned().collect::<Vec<_>>());
    merged["headers"] = Value::Array(headers);
    merged["query"] = Value::Array(query);
    if incoming.get("pathVariables").is_some() || saved.get("pathVariables").is_some() {
        let path_vars = merge_case_rows(
            &rows_of(&incoming, "pathVariables").into_iter().cloned().collect::<Vec<_>>(),
            &rows_of(&saved, "pathVariables").into_iter().cloned().collect::<Vec<_>>(),
        );
        merged["pathVariables"] = Value::Array(path_vars);
    }
    let incoming_body = incoming.get("body").cloned().unwrap_or_else(|| json!({ "type": "none" }));
    let saved_body = saved.get("body").cloned().unwrap_or_else(|| json!({ "type": "none" }));
    merged["body"] = merge_case_body(&saved_body, &incoming_body);
    merged["auth"] = merge_case_auth(saved.get("auth"), incoming.get("auth"));
    if has_text(saved.get("preScript")) {
        merged["preScript"] = saved["preScript"].clone();
    }
    if has_text(saved.get("postScript")) {
        merged["postScript"] = saved["postScript"].clone();
    }
    if saved.get("assertions").and_then(Value::as_array).is_some_and(|rows| !rows.is_empty()) {
        merged["assertions"] = saved["assertions"].clone();
    }
    let saved_stream = saved.get("stream").and_then(Value::as_str).unwrap_or("auto");
    if !saved_stream.is_empty() && saved_stream != "auto" {
        merged["stream"] = saved["stream"].clone();
    }
    let stamp = request_content_stamp(request);
    let mut result = case_item.clone();
    if let Some(obj) = result.as_object_mut() {
        obj.insert("request".into(), merged);
        obj.insert("syncedAt".into(), json!(if stamp > 0 { stamp } else { now }));
        obj.insert("updatedAt".into(), json!(now));
    }
    result
}

/// Web `isCaseStale`: the interface content changed after the last sync.
pub fn is_case_stale(case_item: &Value, request: Option<&Value>) -> bool {
    let Some(request) = request else { return false; };
    let updated_at = request_content_stamp(request);
    updated_at > 0 && updated_at > case_item.get("syncedAt").and_then(Value::as_u64).unwrap_or(0)
}

fn group_order(group: &str) -> usize {
    CASE_GROUPS.iter().position(|item| *item == group).unwrap_or(99)
}

/// Web `sortCases`: group order then `createdAt`.
pub fn sort_cases(cases: &mut [Value]) {
    cases.sort_by_key(|case| {
        let group = case.get("group").and_then(Value::as_str).unwrap_or("");
        let created = case.get("createdAt").and_then(Value::as_u64).unwrap_or(0);
        (group_order(group), created)
    });
}

/// Web `countByGroup` for the five canonical groups.
pub fn count_by_group(cases: &[Value]) -> Vec<(&'static str, usize)> {
    CASE_GROUPS.iter().map(|group| {
        let count = cases.iter().filter(|case| case.get("group").and_then(Value::as_str) == Some(*group)).count();
        (*group, count)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn interface() -> Value {
        json!({
            "id": "req-1", "name": "Create user", "method": "POST",
            "url": "https://{{host}}/users",
            "query": [
                { "id": "q1", "key": "page", "value": "1" },
                { "id": "q2", "key": "size", "value": "10" }
            ],
            "headers": [
                { "id": "h1", "key": "X-Trace", "value": "iface" },
                { "id": "h2", "key": "X-New", "value": "new" }
            ],
            "body": { "type": "json", "content": "{\"name\":\"iface\",\"age\":1}" },
            "auth": { "type": "bearer", "token": "iface-token" },
            "preScript": "console.log('iface')",
            "postScript": "",
            "doc": { "summary": "doc" },
            "updatedAt": 1000, "contentUpdatedAt": 2000,
        })
    }

    #[test]
    fn new_case_copies_request_with_fresh_id_and_no_doc() {
        let case = new_case_from_request(&interface(), "My case", "负向", "case-1".into(), "req-copy".into(), 5000);
        assert_eq!(case["requestId"], "req-1");
        assert_eq!(case["request"]["id"], "req-copy");
        assert!(case["request"].get("doc").is_none());
        assert_eq!(case["request"]["updatedAt"], 0);
        assert_eq!(case["syncedAt"], 2000);
        assert_eq!(case["enabled"], true);
        assert_eq!(case["group"], "负向");
    }

    #[test]
    fn sync_keeps_case_values_and_adds_new_interface_fields() {
        let case = new_case_from_request(&interface(), "My case", "正向", "case-1".into(), "req-copy".into(), 5000);
        let mut case = case;
        case["request"]["headers"][0]["value"] = json!("case-trace");
        case["request"]["query"][0]["value"] = json!("9");
        case["request"]["body"]["content"] = json!("{\n  \"name\": \"case\",\n  \"extra\": true\n}");
        case["request"]["auth"]["token"] = json!("case-token");
        case["request"]["preScript"] = json!("console.log('case')");
        let mut updated = interface();
        updated["headers"] = json!([
            { "id": "h2", "key": "X-New", "value": "new" },
            { "id": "h1", "key": "X-Trace", "value": "iface-v2" },
            { "id": "h3", "key": "X-Added", "value": "added" }
        ]);
        updated["body"]["content"] = json!("{\"name\":\"iface\",\"age\":1,\"city\":\"x\"}");
        updated["query"] = json!([{ "id": "q1", "key": "page", "value": "1" }]);
        updated["preScript"] = json!("console.log('iface v2')");
        updated["contentUpdatedAt"] = json!(3000);
        let synced = sync_case_from_request(&case, &updated, 9000);
        assert_eq!(synced["syncedAt"], 3000);
        assert_eq!(synced["updatedAt"], 9000);
        let req = &synced["request"];
        assert_eq!(req["id"], "req-copy");
        let headers = req["headers"].as_array().unwrap();
        assert_eq!(headers.len(), 3);
        assert_eq!(headers[0]["key"], "X-New");
        assert_eq!(headers[1]["value"], "case-trace");
        assert_eq!(headers[2]["key"], "X-Added");
        assert_eq!(req["query"].as_array().unwrap().len(), 1);
        assert_eq!(req["query"][0]["value"], "9");
        let body: Value = serde_json::from_str(req["body"]["content"].as_str().unwrap()).unwrap();
        assert_eq!(body["name"], "case");
        assert_eq!(body["city"], "x");
        assert_eq!(body["extra"], true);
        assert_eq!(req["auth"]["token"], "case-token");
        assert_eq!(req["preScript"], "console.log('case')");
        assert!(!is_case_stale(&synced, Some(&updated)));
        assert!(is_case_stale(&case, Some(&updated)));
    }

    #[test]
    fn merge_rows_prefers_id_then_lowercase_key() {
        let incoming = vec![
            json!({ "id": "a", "key": "Content-Type", "value": "iface" }),
            json!({ "id": "b", "key": "X-Fresh", "value": "1" }),
        ];
        let existing = vec![
            json!({ "id": "old-b", "key": "x-fresh", "value": "case", "enabled": false }),
        ];
        let merged = merge_case_rows(&incoming, &existing);
        assert_eq!(merged[0]["id"], "a");
        assert_eq!(merged[1]["id"], "old-b");
        assert_eq!(merged[1]["value"], "case");
        assert_eq!(merged[1]["enabled"], false);
    }

    #[test]
    fn groups_sort_and_count() {
        let mut cases = vec![
            json!({ "id": "1", "group": "其他", "createdAt": 1 }),
            json!({ "id": "2", "group": "正向", "createdAt": 2 }),
            json!({ "id": "3", "group": "负向", "createdAt": 1 }),
            json!({ "id": "4", "group": "正向", "createdAt": 1 }),
        ];
        sort_cases(&mut cases);
        let ids: Vec<&str> = cases.iter().map(|c| c["id"].as_str().unwrap()).collect();
        assert_eq!(ids, vec!["4", "2", "3", "1"]);
        let counts = count_by_group(&cases);
        assert_eq!(counts[0], ("正向", 2));
        assert_eq!(counts[1], ("负向", 1));
        assert_eq!(counts[4], ("其他", 1));
    }
}
