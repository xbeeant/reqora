//! GPUI OpenAPI specification designer.
//!
//! Renders the document tree (info / servers / security / paths / component
//! schemas), edits operations and component schemas directly against workspace
//! requests and data models, shows lint diagnostics, and exports 3.0.3 / 3.1.0.

use gpui_kit::Div;
use gpui_kit::assets::IconName;
use gpui_kit::div;
use gpui_kit::prelude::*;
use gpui_kit::px;
use serde_json::{Value, json};

use crate::openapi_designer::{self, LintSeverity};
use crate::state::Intent;
#[cfg(test)]
use crate::state::SideView;
use crate::theme::palette;

use super::Cx;
use super::widgets::{ScrollExt, button, clickable_many, label, modal_field, raw_label, wrap};

pub fn tree_nodes(snapshot: &Value) -> Vec<openapi_designer::TreeNode> {
    let version = snapshot
        .get("openapiSpec")
        .and_then(|s| s.get("version"))
        .and_then(Value::as_str)
        .unwrap_or("3.0.3");
    let doc = openapi_designer::build_openapi_document(snapshot, version);
    openapi_designer::enrich_tree(&doc, snapshot)
}

pub fn selected_node<'a>(
    cx: &'a Cx<'_>,
    nodes: &'a [openapi_designer::TreeNode],
) -> Option<&'a openapi_designer::TreeNode> {
    let selected = cx
        .snap
        .modal_fields
        .get("openapi.selected")
        .map(String::as_str)
        .unwrap_or("root");
    nodes
        .iter()
        .find(|n| n.key == selected)
        .or_else(|| nodes.iter().find(|n| n.kind == "operation"))
}

fn s_modal(cx: &Cx<'_>, key: &str) -> String {
    cx.snap.modal_fields.get(key).cloned().unwrap_or_default()
}

fn find_request<'a>(snapshot: &'a Value, path: &str, method: &str) -> Option<&'a Value> {
    snapshot
        .get("collections")
        .and_then(Value::as_array)?
        .iter()
        .find_map(|col| {
            col.get("items")
                .and_then(Value::as_array)?
                .iter()
                .find(|item| {
                    item.get("method")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .eq_ignore_ascii_case(method)
                        && path_only(item.get("url").and_then(Value::as_str).unwrap_or("")) == path
                })
        })
}

fn path_only(url: &str) -> String {
    if let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    {
        return rest
            .find('/')
            .map(|i| rest[i..].split('?').next().unwrap_or("/").to_string())
            .unwrap_or_else(|| "/".into());
    }
    url.strip_prefix("{{baseUrl}}")
        .unwrap_or(url)
        .split('?')
        .next()
        .unwrap_or("/")
        .to_string()
}

pub fn operation_select_intents(
    node: &openapi_designer::TreeNode,
    request: Option<&Value>,
) -> Vec<Intent> {
    let op = request
        .and_then(|r| r.get("openapiOperation"))
        .cloned()
        .unwrap_or(Value::Null);
    let summary = op
        .get("summary")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            request
                .and_then(|r| r.get("name").and_then(Value::as_str))
                .map(str::to_string)
        })
        .unwrap_or_default();
    let op_id = op
        .get("operationId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let desc = op
        .get("description")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            request
                .and_then(|r| r.get("description").and_then(Value::as_str))
                .map(str::to_string)
        })
        .unwrap_or_default();
    let folder = request
        .and_then(|r| r.get("folder").and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    vec![
        Intent::OpenApiOp(json!({ "op": "select", "key": node.key })),
        Intent::SetModalField("oas.path".into(), node.path.clone()),
        Intent::SetModalField("oas.method".into(), node.method.to_ascii_uppercase()),
        Intent::SetModalField("oas.summary".into(), summary),
        Intent::SetModalField("oas.operationId".into(), op_id),
        Intent::SetModalField("oas.description".into(), desc),
        Intent::SetModalField("oas.folder".into(), folder),
        Intent::SetModalField(
            "oas.requestId".into(),
            node.request_id.clone().unwrap_or_default(),
        ),
        Intent::SetModalField(
            "oas.operationExtra".into(),
            if op.is_null() {
                "{}".into()
            } else {
                op.to_string()
            },
        ),
    ]
}

pub fn schema_select_intents(name: &str, schema: &Value) -> Vec<Intent> {
    let pretty = serde_json::to_string_pretty(schema).unwrap_or_else(|_| "{}".into());
    vec![
        Intent::OpenApiOp(json!({ "op": "select", "key": format!("schema:{name}") })),
        Intent::SetModalField("oas.schemaName".into(), name.to_string()),
        Intent::SetModalField("oas.schemaOldName".into(), name.to_string()),
        Intent::SetModalField("oas.schemaText".into(), pretty),
    ]
}

pub fn new_operation_intents() -> Vec<Intent> {
    vec![
        Intent::SetModalField("oas.requestId".into(), String::new()),
        Intent::SetModalField("oas.path".into(), "/new-path".into()),
        Intent::SetModalField("oas.method".into(), "GET".into()),
        Intent::SetModalField("oas.summary".into(), "New operation".into()),
        Intent::SetModalField("oas.operationId".into(), "newOperation".into()),
        Intent::SetModalField("oas.folder".into(), String::new()),
        Intent::SetModalField("oas.description".into(), String::new()),
        Intent::SetModalField("oas.operationExtra".into(), "{}".into()),
        Intent::OpenApiOp(json!({ "op": "select", "key": "__new_operation" })),
    ]
}

pub fn save_operation_intent(fields: &std::collections::HashMap<String, String>) -> Intent {
    let get = |k: &str| fields.get(k).cloned().unwrap_or_default();
    let extra =
        serde_json::from_str::<Value>(&get("oas.operationExtra")).unwrap_or_else(|_| json!({}));
    let extra = if extra.is_object() { extra } else { json!({}) };
    Intent::OpenApiOp(json!({
        "op": "upsert-operation",
        "requestId": get("oas.requestId"),
        "path": get("oas.path"),
        "method": get("oas.method"),
        "summary": get("oas.summary"),
        "operationId": get("oas.operationId"),
        "description": get("oas.description"),
        "folder": get("oas.folder"),
        "operation": extra,
    }))
}

pub fn save_schema_intent(fields: &std::collections::HashMap<String, String>) -> Intent {
    let get = |k: &str| fields.get(k).cloned().unwrap_or_default();
    Intent::OpenApiOp(json!({
        "op": "upsert-schema",
        "name": get("oas.schemaName"),
        "oldName": get("oas.schemaOldName"),
        "schemaText": get("oas.schemaText"),
    }))
}

pub fn page(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let nodes = tree_nodes(&cx.snap.snapshot);
    let version = cx
        .snap
        .modal_fields
        .get("openapi.exportVersion")
        .map(String::as_str)
        .unwrap_or("3.0.3");
    let doc = openapi_designer::build_openapi_document(&cx.snap.snapshot, version);
    let issues = openapi_designer::lint_document(&doc);
    let error_count = issues
        .iter()
        .filter(|i| i.severity == LintSeverity::Error)
        .count();
    let warn_count = issues.len() - error_count;

    let actions = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(button(cx, "oas-version-30", "3.0.3", || {
            Intent::OpenApiOp(json!({ "op": "set-version", "version": "3.0.3" }))
        }))
        .child(button(cx, "oas-version-31", "3.1.0", || {
            Intent::OpenApiOp(json!({ "op": "set-version", "version": "3.1.0" }))
        }))
        .child(button(
            cx,
            "oas-export-btn",
            format!("导出 {version}"),
            || Intent::OpenApiOp(json!({ "op": "export" })),
        ))
        .child(clickable_many(
            cx,
            div()
                .px(px(8.))
                .py(px(5.))
                .rounded(px(5.))
                .bg(p.selection_bg)
                .child(label("+ 新接口", 10., p.brand[6])),
            new_operation_intents,
        ));

    let root = div()
        .flex_1()
        .min_w(px(0.))
        .min_h(px(0.))
        .flex()
        .flex_col()
        .bg(p.surface)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(16.))
                .py(px(11.))
                .border_b_1()
                .border_color(p.border)
                .child(label("OpenAPI 设计器", 14., p.ink))
                .child(label(
                    format!(
                        "{} 个问题（{} 错误 / {} 警告）",
                        issues.len(),
                        error_count,
                        warn_count
                    ),
                    10.5,
                    if error_count > 0 {
                        p.danger
                    } else {
                        p.ink_faint
                    },
                ))
                .child(div().ml_auto().child(actions)),
        );

    let mut body = div().flex_1().min_h(px(0.)).flex();
    let mut tree_col = div().w(px(240.)).flex_shrink_0().border_r_1().border_color(p.border).flex().flex_col()
        .child(div().px(px(10.)).py(px(8.)).flex().items_center().justify_between()
            .child(label("规范文档树", 11., p.ink_soft))
            .child(clickable_many(cx, div().px(px(6.)).py(px(2.)).child(label("+ Schema", 9.5, p.brand[6])), || {
                schema_select_intents("NewModel", &json!({ "type": "object", "properties": { "id": { "type": "string" } } }))
            })));
    let mut tree_rows = div().flex().flex_col().scroll_y().flex_1();
    let selected_key = selected_node(cx, &nodes)
        .map(|n| n.key.clone())
        .unwrap_or_default();
    for node in &nodes {
        let is_op = node.kind == "operation";
        let is_schema = node.kind == "schema";
        let selected = selected_key == node.key;
        let depth_indent = if is_op || is_schema {
            20.
        } else if node.kind == "path" {
            8.
        } else {
            0.
        };
        let intents = if is_op {
            operation_select_intents(
                node,
                find_request(&cx.snap.snapshot, &node.path, &node.method),
            )
        } else if is_schema {
            schema_select_intents(
                &node.schema_name,
                &openapi_designer::schema_value(&doc, &node.schema_name),
            )
        } else {
            let mut extra = Vec::new();
            if node.kind == "info" || node.kind == "root" {
                for (field, key) in [
                    ("title", "oas.infoTitle"),
                    ("version", "oas.infoVersion"),
                    ("description", "oas.infoDescription"),
                ] {
                    let value = doc
                        .get("info")
                        .and_then(|i| i.get(field))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    extra.push(Intent::SetModalField(key.into(), value));
                }
            }
            extra
                .into_iter()
                .chain([Intent::OpenApiOp(
                    json!({ "op": "select", "key": node.key }),
                )])
                .collect::<Vec<_>>()
        };
        tree_rows = tree_rows.child(clickable_many(
            cx,
            div()
                .relative()
                .pl(px(8. + depth_indent))
                .pr(px(8.))
                .py(px(5.))
                .rounded(px(5.))
                .min_h(px(28.))
                .flex()
                .items_center()
                .gap(px(6.))
                .bg(if selected { p.selection_bg } else { p.surface.alpha(0.) })
                .when(selected, |el| el.child(super::widgets::selection_bar(&p)))
                .child(if is_op {
                    label(node.label.clone(), 9.5, p.brand[6])
                } else {
                    label("", 9.5, p.ink_faint)
                })
                .child(raw_label(
                    if is_op {
                        if node.detail.is_empty() {
                            node.path.clone()
                        } else {
                            node.detail.clone()
                        }
                    } else {
                        node.label.clone()
                    },
                    10.5,
                    p.ink_soft,
                )),
            move || intents.clone(),
        ));
    }
    tree_col = tree_col.child(tree_rows);

    let selected = selected_node(cx, &nodes);
    let mut editor_col = div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .scroll_y()
        .p(px(14.))
        .gap(px(10.));
    let is_new_op = selected_key == "__new_operation";
    match selected {
        _ if is_new_op => {
            editor_col = extend_operation_form(editor_col, cx, None, "__new_operation");
        }
        Some(node) if node.kind == "operation" => {
            editor_col = extend_operation_form(editor_col, cx, Some(node), &node.key);
        }
        Some(node) if node.kind == "schema" => {
            editor_col = editor_col
                .child(label(
                    format!("Component Schema · {}", node.schema_name),
                    13.,
                    p.ink,
                ))
                .child(modal_field(
                    cx,
                    "oas.schemaName",
                    "Schema 名称（重命名会同步引用）",
                    "Pet",
                    None,
                ))
                .child(modal_field(
                    cx,
                    "oas.schemaText",
                    "JSON Schema",
                    "{\"type\":\"object\"}",
                    Some(260.),
                ))
                .child(clickable_many(
                    cx,
                    div()
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .bg(p.selection_bg)
                        .child(label("保存 Schema", 10.5, p.brand[6])),
                    move || vec![Intent::OpenApiOp(json!({ "op": "save-schema-form" }))],
                ));
        }
        _ => {
            let info_title = s_modal(cx, "oas.infoTitle");
            let info_version = s_modal(cx, "oas.infoVersion");
            let info_desc = s_modal(cx, "oas.infoDescription");
            let server_url = s_modal(cx, "oas.serverUrl");
            editor_col = editor_col
                .child(label("Document Info 与 Servers", 13., p.ink))
                .child(modal_field(cx, "oas.infoTitle", "info.title（必填）", "API 标题", None))
                .child(modal_field(cx, "oas.infoVersion", "info.version（必填）", "1.0.0", None))
                .child(modal_field(cx, "oas.infoDescription", "info.description", "接口规范说明", None))
                .child(clickable_many(cx, div().px(px(10.)).py(px(6.)).rounded(px(6.)).bg(p.selection_bg).child(label("保存 Info", 10.5, p.brand[6])), move || {
                    vec![
                        Intent::OpenApiOp(json!({ "op": "set-info", "field": "title", "value": info_title })),
                        Intent::OpenApiOp(json!({ "op": "set-info", "field": "version", "value": info_version })),
                        Intent::OpenApiOp(json!({ "op": "set-info", "field": "description", "value": info_desc })),
                    ]
                }))
                .child(modal_field(cx, "oas.serverUrl", "新增 Server URL", "https://api.example.com", None))
                .child(button(cx, "oas-add-server", "添加 Server", move || Intent::OpenApiOp(json!({ "op": "add-server", "url": server_url }))));
            for (i, server) in doc
                .get("servers")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .enumerate()
            {
                editor_col = editor_col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(wrap(
                            format!(
                                "Server {}: {}",
                                i + 1,
                                server.get("url").and_then(Value::as_str).unwrap_or("")
                            ),
                            10.5,
                            p.ink_soft,
                        ))
                        .child(button(
                            cx,
                            format!("oas-del-server-{i}"),
                            "移除",
                            move || Intent::OpenApiOp(json!({ "op": "remove-server", "index": i })),
                        )),
                );
            }
        }
    }

    editor_col = editor_col.child(label("Lint 诊断", 12., p.ink));
    if issues.is_empty() {
        editor_col = editor_col.child(label("未发现规范问题。", 10.5, p.ok));
    } else {
        for issue in &issues {
            let (tag, color) = match issue.severity {
                LintSeverity::Error => ("ERROR", p.danger),
                LintSeverity::Warning => ("WARN", p.warn),
            };
            editor_col = editor_col.child(wrap(
                format!(
                    "[{tag}] {} · {} — {}",
                    issue.code, issue.location, issue.message
                ),
                10.,
                color,
            ));
        }
    }
    if !cx.snap.export_text.is_empty() {
        editor_col = editor_col
            .child(label(
                "最近导出的 OpenAPI（已同步到工作区脱敏出口）",
                11.,
                p.ink_soft,
            ))
            .child(super::widgets::mono(
                cx.snap.export_text.clone(),
                10.,
                p.ink_soft,
            ));
    }
    body = body.child(tree_col).child(editor_col);
    root.child(body)
}

fn extend_operation_form(
    el: Div,
    cx: &Cx<'_>,
    node: Option<&openapi_designer::TreeNode>,
    key: &str,
) -> Div {
    let p = palette(cx.mode);
    let el = el
        .child(label(
            if node.is_some() {
                format!(
                    "Operation · {} {}",
                    node.map(|n| n.method.to_ascii_uppercase())
                        .unwrap_or_default(),
                    node.map(|n| n.path.as_str()).unwrap_or("")
                )
            } else {
                "新建 Operation".into()
            },
            13.,
            p.ink,
        ))
        .child(modal_field(
            cx,
            "oas.path",
            "Path（必填，以 / 开头）",
            "/pets/{id}",
            None,
        ))
        .child(modal_field(cx, "oas.method", "HTTP 方法", "GET", None))
        .child(modal_field(
            cx,
            "oas.summary",
            "Summary（空会触发 lint 警告）",
            "获取宠物",
            None,
        ))
        .child(modal_field(
            cx,
            "oas.operationId",
            "operationId（不可重复）",
            "getPet",
            None,
        ))
        .child(modal_field(cx, "oas.folder", "Tag / 分组", "pets", None))
        .child(modal_field(cx, "oas.description", "描述", "接口说明", None))
        .child(modal_field(
            cx,
            "oas.operationExtra",
            "高级 Operation JSON（parameters/requestBody/responses/security 等）",
            "{}",
            Some(110.),
        ));
    let _ = key;
    el
}

pub fn icon_for_view() -> IconName {
    IconName::Braces
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeMode;
    use crate::workspace::WorkspaceSnapshot;
    use gpui_kit::component::input::InputState;
    use std::collections::HashMap;

    #[test]
    fn openapi_page_renders_tree_and_lint_without_panicking() {
        let mut snap = WorkspaceSnapshot {
            loading: false,
            view: "openapi".into(),
            ..Default::default()
        };
        snap.snapshot = json!({
            "version": 1, "collections": [{ "id": "c1", "name": "Demo", "items": [
                { "id": "r1", "name": "List", "method": "GET", "url": "https://api.test/pets", "headers": [], "query": [], "auth": { "type": "none" } }
            ] }], "environments": [], "dataModels": []
        });
        let inputs: HashMap<String, gpui_kit::Entity<InputState>> = HashMap::new();
        let textareas = HashMap::new();
        let cx = Cx {
            snap: &snap,
            mode: ThemeMode::Light,
            view: SideView::OpenApi,
            detail_tab: crate::state::DetailTab::Edit,
            editor_tab: crate::state::EditorTab::Params,
            response_tab: crate::state::ResponseTab::Body,
            show_console: false,
            stacked: false,
            dispatch: None,
            inputs: &inputs,
            textareas: &textareas,
            var_menu: None,
            context_menu: None,
            window_width: 1280.,
            window_height: 800.,
            split_h: None,
            split_v: None,
        };
        let _ = page(&cx);
        assert!(
            tree_nodes(&snap.snapshot)
                .iter()
                .any(|n| n.kind == "operation")
        );
    }
}
