//! Structured API documentation view mirroring Web `ApiDocView.tsx`:
//! header (status/owner/save-as-case), editable description, derived
//! Query/Header/Body parameter tables with editable metadata, data-model
//! binding, per-example response definitions (params table + editable body)
//! and the jump-to-debug footer.

use gpui_kit::assets::IconName;
use gpui_kit::prelude::*;
use gpui_kit::{Div, div, px};
use serde_json::{Value, json};

use crate::i18n::Lang;
use crate::state::{DetailTab, Intent};
use crate::theme::palette;

use super::context_menu::ContextMenuTarget;
use super::doc_model::{
    self, DOC_STATUSES, ParamRow, body_type_badge, derive_param_sections, format_response_example_body,
};
use super::widgets::{self, BtnKind, ScrollExt, clickable, clickable_many, empty_state, icon, input_box, label, raw_label, raw_mono, raw_pill};
use super::{Cx, InputBinding, InputSpec};

fn t_zh(key: &str) -> String {
    crate::i18n::t_for(Lang::Zh, key)
}

fn tv(cx: &Cx<'_>, key: &str, vars: &[(&str, String)]) -> String {
    let refs: Vec<(&str, &str)> = vars.iter().map(|(name, value)| (*name, value.as_str())).collect();
    crate::i18n::tv_for(cx.lang(), key, &refs)
}

fn input_id(prefix: &str, key: &str, field: &str) -> String {
    format!("{prefix}-{key}-{field}")
}

fn leaf_prefix(name: &str, leaf: &str) -> String {
    if !leaf.is_empty() && name.ends_with(leaf) {
        name[..name.len() - leaf.len()].to_string()
    } else if let Some(index) = name.rfind('.') {
        name[..=index].to_string()
    } else {
        String::new()
    }
}

fn normalized_params(example: &Value) -> Vec<Value> {
    doc_model::normalize_response_params(example.get("params"))
}

fn doc_input(cx: &Cx<'_>, id: &str, placeholder: &str, width: f32) -> Div {
    div().w(px(width)).flex_shrink_0().child(input_box(cx, id, placeholder, 24.))
}

pub(crate) fn input_specs(snap: &crate::workspace::WorkspaceSnapshot) -> Vec<InputSpec> {
    let mut specs: Vec<InputSpec> = Vec::new();
    let mut push = |id: String, value: String, placeholder: String, multiline: bool, binding: InputBinding| {
        specs.push(InputSpec { id, value, placeholder, multiline, sync: true, binding });
    };
    let draft = &snap.draft;
    let doc = doc_model::doc_of(draft);
    push(
        "docs-owner".into(),
        doc.get("owner").and_then(Value::as_str).unwrap_or("").to_string(),
        t_zh("docs.owner"),
        false,
        InputBinding::ApiDocField { field: "owner".into() },
    );
    let description = doc.get("description").and_then(Value::as_str).unwrap_or("").to_string();
    push(
        "modal:docs.descDraft".into(),
        snap.modal_fields.get("docs.descDraft").cloned().unwrap_or(description),
        t_zh("docs.placeholder.markdown"),
        true,
        InputBinding::Modal("docs.descDraft".into()),
    );
    push(
        "modal:docs.bodyDraft".into(),
        snap.modal_fields.get("docs.bodyDraft").cloned().unwrap_or_default(),
        t_zh("docs.placeholder.exampleBody"),
        true,
        InputBinding::Modal("docs.bodyDraft".into()),
    );
    for section in derive_param_sections(draft, &doc) {
        for row in &section.rows {
            let meta = &row.meta;
            for (field, placeholder_key) in [
                ("example", "docs.col.example"),
                ("type", "docs.col.type"),
                ("description", "docs.placeholder.paramDesc"),
            ] {
                let value = meta.get(field).and_then(Value::as_str).unwrap_or("").to_string();
                push(
                    input_id("docs-meta", &row.key, field),
                    value,
                    t_zh(placeholder_key),
                    false,
                    InputBinding::ApiDocParamMeta { key: row.key.clone(), field: field.into() },
                );
            }
        }
    }
    if let Some(responses) = doc.get("responses").and_then(Value::as_array) {
        for example in responses {
            let example_id = example.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            if example_id.is_empty() { continue; }
            push(
                format!("docs-ex-{example_id}-name"),
                example.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
                t_zh("docs.aria.exampleName"),
                false,
                InputBinding::ApiDocExample { example_id: example_id.clone(), field: "name".into() },
            );
            push(
                format!("docs-ex-{example_id}-desc"),
                example.get("description").and_then(Value::as_str).unwrap_or("").to_string(),
                t_zh("docs.placeholder.exampleDesc"),
                false,
                InputBinding::ApiDocExample { example_id: example_id.clone(), field: "description".into() },
            );
            for param in normalized_params(example) {
                let param_id = param.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                if param_id.is_empty() { continue; }
                let full_name = param.get("name").and_then(Value::as_str).unwrap_or("");
                let leaf = full_name.rsplit('.').next().unwrap_or(full_name);
                let prefix = leaf_prefix(full_name, leaf);
                push(
                    format!("docs-rp-{example_id}-{param_id}-name"),
                    leaf.to_string(),
                    t_zh("docs.placeholder.fieldName"),
                    false,
                    InputBinding::ApiDocParam {
                        example_id: example_id.clone(), param_id: param_id.clone(),
                        field: format!("leaf:{prefix}"),
                    },
                );
                for (field, placeholder_key) in [
                    ("type", "docs.col.type"),
                    ("example", "docs.col.example"),
                    ("description", "docs.placeholder.desc"),
                ] {
                    push(
                        format!("docs-rp-{example_id}-{param_id}-{field}"),
                        param.get(field).and_then(Value::as_str).unwrap_or("").to_string(),
                        t_zh(placeholder_key),
                        false,
                        InputBinding::ApiDocParam {
                            example_id: example_id.clone(), param_id: param_id.clone(), field: field.into(),
                        },
                    );
                }
            }
        }
    }
    specs
}

fn status_palette(cx: &Cx<'_>, status: &str) -> (gpui_kit::Rgba, gpui_kit::Rgba) {
    let p = palette(cx.mode);
    match status {
        "已完成" => (p.ok, p.ok_soft),
        "已废弃" => (p.danger, p.danger_soft),
        _ => (p.ink_soft, p.surface_muted),
    }
}

fn model_badge(cx: &Cx<'_>, models: &[Value], id: Option<&str>) -> Option<Div> {
    let id = id.filter(|value| !value.is_empty())?;
    let p = palette(cx.mode);
    match models.iter().find(|model| model.get("id").and_then(Value::as_str) == Some(id)) {
        Some(model) => {
            let name = model.get("name").and_then(Value::as_str).unwrap_or("");
            Some(raw_pill(tv(cx, "docs.model.bound", &[("name", name.to_string())]), p.ok, p.ok_soft))
        }
        None => Some(raw_pill(cx.t("docs.model.deleted"), p.danger, p.danger_soft)),
    }
}

fn select_button(cx: &Cx<'_>, id: String, text: String, key: &str, title: String, options: Vec<(String, String)>, current: String) -> Div {
    let p = palette(cx.mode);
    let key = key.to_string();
    div().child(widgets::clickable_tip(cx,
        div().h(px(24.)).px(px(7.)).flex().items_center().gap(px(4.)).rounded(px(6.))
            .border_1().border_color(p.border).bg(p.surface_muted)
            .child(raw_label(text, 11., p.ink))
            .child(icon(IconName::ChevronDown, 10., p.ink_faint)),
        id, title.clone(),
        move || Intent::OpenContextMenu(
            Box::new(ContextMenuTarget::ModalSelect {
                key: key.clone(), title: title.clone(), options: options.clone(), current: current.clone(),
            }),
            520., 160.,
        )))
}

fn required_checkbox(cx: &Cx<'_>, id: String, checked: bool, intent: Intent) -> Div {
    let p = palette(cx.mode);
    let intent = std::sync::Arc::new(intent);
    let _ = p;
    div().flex().items_center().justify_center().child(widgets::clickable_tip(cx,
        div().flex().items_center().justify_center().child(if checked {
            icon(IconName::SquareCheck, 13., palette(cx.mode).brand[6])
        } else {
            icon(IconName::Square, 13., palette(cx.mode).ink_faint)
        }),
        id, t_zh("docs.col.required"),
        move || (*intent).clone()))
}

pub fn api_doc_view(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let active_kind = cx.snap.active_tab.as_deref()
        .and_then(|id| cx.snap.tabs.iter().find(|tab| tab.id == id))
        .map(|tab| tab.kind.as_str());
    if active_kind != Some("request") {
        return div().flex_1().min_h(px(0.)).flex().flex_col().p(px(16.))
            .child(empty_state(&cx.t("docs.empty.title"), &cx.t("docs.empty.desc"), cx.mode));
    }
    let draft = &cx.snap.draft;
    let doc = doc_model::doc_of(draft);
    let models: Vec<Value> = cx.snap.snapshot.get("dataModels").and_then(Value::as_array).cloned().unwrap_or_default();
    let name = draft.get("name").and_then(Value::as_str).unwrap_or("未命名请求").to_string();
    let method = draft.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
    let url = draft.get("url").and_then(Value::as_str).filter(|value| !value.is_empty())
        .map(str::to_string).unwrap_or_else(|| cx.t("docs.noUrl"));
    let status = doc.get("status").and_then(Value::as_str).unwrap_or("开发中").to_string();
    let description = doc.get("description").and_then(Value::as_str).unwrap_or("").to_string();
    let request_model = doc.get("requestModelId").and_then(Value::as_str).filter(|value| !value.is_empty()).map(str::to_string);
    let responses: Vec<Value> = doc.get("responses").and_then(Value::as_array).cloned().unwrap_or_default();

    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col().p(px(12.)).gap(px(10.)).scroll_y();

    // Header: name / method / URL on the left, status select / owner / save-as-case on the right.
    let (status_fg, status_bg) = status_palette(cx, &status);
    let status_options: Vec<(String, String)> = DOC_STATUSES.iter().map(|s| ((*s).to_string(), (*s).to_string())).collect();
    let status_select = select_button(
        cx, "docs-status".into(), status.clone(), "docs.status", cx.t("docs.aria.docStatus"),
        status_options, status.clone(),
    );
    let save_as_case = widgets::wb_button(cx, "docs-save-as-case", BtnKind::Primary, Some(IconName::Save),
        cx.t("docs.saveAsCase"),
        || Intent::ApiDocOp(json!({ "op": "save-as-case" })));
    let head = div().flex().items_start().gap(px(10.)).flex_wrap()
        .child(div().flex().min_w(px(0.)).flex_1().flex_col().gap(px(6.))
            .child(div().flex().items_center().gap(px(8.)).flex_wrap()
                .child(raw_label(name, 15., p.ink))
                .child(raw_pill(method.clone(), crate::theme::method_color(&method, cx.mode), p.surface_muted))
                .child(div().px(px(6.)).py(px(2.)).rounded(px(5.)).bg(p.surface_muted).max_w(px(420.))
                    .child(raw_mono(url, 11., p.ink_soft))))
            .when(doc.get("summary").and_then(Value::as_str).is_some_and(|s| !s.is_empty()), |el| el))
        .child(div().flex().items_center().gap(px(6.)).flex_wrap()
            .child(raw_pill(status, status_fg, status_bg))
            .child(status_select)
            .child(div().w(px(96.)).child(input_box(cx, "docs-owner", &cx.t("docs.owner"), 24.)))
            .child(save_as_case));
    col = col.child(head);
    if let Some(hint) = cx.snap.modal_fields.get("docs.hint").filter(|text| !text.is_empty()) {
        col = col.child(div().px(px(10.)).py(px(6.)).rounded(px(7.)).bg(p.ok_soft)
            .child(raw_label(hint.clone(), 10.5, p.ok)));
    }

    // Description section.
    let editing_desc = cx.snap.modal_fields.get("docs.editingDesc").map(String::as_str) == Some("1");
    let desc_draft = cx.snap.modal_fields.get("docs.descDraft").cloned().unwrap_or_else(|| description.clone());
    let mut desc_section = div().rounded(px(8.)).border_1().border_color(p.border).bg(p.surface).p(px(10.)).flex().flex_col().gap(px(8.))
        .child(div().flex().items_center().gap(px(6.))
            .child(icon(IconName::BookMarked, 13., p.brand[6]))
            .child(div().flex_1().child(label(cx.t("docs.section.desc"), 11., p.ink_faint)))
            .when(editing_desc, |el| el
                .child(widgets::wb_button(cx, "docs-desc-cancel", BtnKind::Ghost, None, cx.t("docs.cancel"),
                    || Intent::ResetModalField("docs.editingDesc".into())))
                .child(widgets::wb_button(cx, "docs-desc-save", BtnKind::Secondary, None, cx.t("docs.saveDesc"), {
                    let desc_draft = desc_draft.clone();
                    move || Intent::ApiDocOp(json!({
                        "op": "update",
                        "description": desc_draft.clone(),
                    }))
                })))
            .when(!editing_desc, |el| el.child(widgets::wb_button(cx, "docs-desc-edit", BtnKind::Ghost, None, cx.t("docs.editDesc"),
                || Intent::SetModalField("docs.editingDesc".into(), "1".into())))));
    if editing_desc {
        desc_section = desc_section.child(widgets::area_box(cx, "modal:docs.descDraft", 160.));
    } else if description.trim().is_empty() {
        desc_section = desc_section.child(label(cx.t("docs.emptyDesc"), 10.5, p.ink_faint));
    } else {
        desc_section = desc_section.child(div().flex().flex_col().gap(px(3.))
            .children(description.lines().map(|line| raw_label(line.to_string(), 11.5, p.ink))));
    }
    col = col.child(desc_section);

    // Derived Query / Header / Body sections.
    let body_badge = body_type_badge(draft);
    for section in derive_param_sections(draft, &doc) {
        let open_key = format!("docs.section.{}", section.location);
        let closed = cx.snap.modal_fields.get(&open_key).map(String::as_str) == Some("0");
        let open = !closed;
        let toggle_key = open_key;
        let toggle = clickable(cx,
            div().flex().items_center().gap(px(6.)).py(px(2.))
                .child(icon(if open { IconName::ChevronDown } else { IconName::ChevronRight }, 12., p.ink_faint))
                .child(raw_label(format!("{} · {}", section.label, section.rows.len()), 11., p.ink_faint))
                .when(section.location == "body" && body_badge.is_some(), |el| el.child(raw_pill(
                    body_badge.clone().unwrap_or_default(), p.ink_soft, p.surface_muted))),
            move || Intent::SetModalField(toggle_key.clone(), if open { "0".into() } else { "1".into() }));
        let mut section_col = div().rounded(px(8.)).border_1().border_color(p.border).bg(p.surface).p(px(10.)).flex().flex_col().gap(px(6.))
            .child(toggle);
        if open {
            if section.rows.is_empty() {
                section_col = section_col.child(label(tv(cx, "docs.noParams", &[("label", section.label.to_string())]), 10., p.ink_faint));
            } else {
                let table = if section.location == "body" {
                    render_body_table(cx, &section.rows)
                } else {
                    render_flat_param_table(cx, &section.rows)
                };
                section_col = section_col.child(table);
            }
        }
        col = col.child(section_col);
    }

    // Data model binding section.
    let mut model_section = div().rounded(px(8.)).border_1().border_color(p.border).bg(p.surface).p(px(10.)).flex().flex_col().gap(px(6.))
        .child(div().flex().items_center().gap(px(6.))
            .child(icon(IconName::Database, 13., p.brand[6]))
            .child(div().flex_1().child(label(cx.t("docs.section.modelBinding"), 11., p.ink_faint))));
    if models.is_empty() {
        model_section = model_section.child(label(cx.t("docs.models.empty"), 10., p.ink_faint));
    } else {
        let mut options: Vec<(String, String)> = vec![("".into(), cx.t("docs.noBinding"))];
        for model in &models {
            let id = model.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let model_name = model.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            options.push((id, model_name));
        }
        let current_name = request_model.as_ref().and_then(|id| models.iter()
            .find(|model| model.get("id").and_then(Value::as_str) == Some(id.as_str()))
            .and_then(|model| model.get("name").and_then(Value::as_str)))
            .unwrap_or(&cx.t("docs.noBinding")).to_string();
        let select = select_button(
            cx, "docs-request-model".into(), current_name, "docs.requestModel",
            cx.t("docs.aria.requestModel"), options, request_model.clone().unwrap_or_default(),
        );
        model_section = model_section.child(div().flex().items_center().gap(px(8.)).flex_wrap()
            .child(label(cx.t("docs.requestModel"), 10.5, p.ink_soft))
            .child(select)
            .when(model_badge(cx, &models, request_model.as_deref()).is_some(),
                |el| el.child(model_badge(cx, &models, request_model.as_deref()).unwrap()))
            .when(model_badge(cx, &models, request_model.as_deref()).is_none(),
                |el| el.child(label(cx.t("docs.unbound"), 10., p.ink_faint))));
        if let Some(model) = request_model.as_ref().and_then(|id| models.iter()
            .find(|model| model.get("id").and_then(Value::as_str) == Some(id.as_str())))
        {
            let model_name = model.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            let rows = doc_model::schema_field_rows(model.get("schemaText").and_then(Value::as_str).unwrap_or(""));
            if !rows.is_empty() {
                let mut table = div().rounded(px(6.)).border_1().border_color(p.border).flex().flex_col()
                    .child(div().px(px(8.)).py(px(4.)).bg(p.surface_muted).border_b_1().border_color(p.border)
                        .child(raw_label(tv(cx, "docs.modelFields", &[("name", model_name), ("count", rows.len().to_string())]), 9.5, p.ink_soft)))
                    .child(table_header(cx, &["docs.col.field", "docs.col.type", "docs.col.required", "docs.col.description"], &[0., 96., 56., 0.]));
                for row in rows {
                    table = table.child(div().flex().items_center().px(px(8.)).py(px(3.)).border_b_1().border_color(p.border)
                        .child(div().flex_1().min_w(px(0.)).child(raw_mono(row.name, 11., p.ink)))
                        .child(div().w(px(96.)).child(raw_mono(row.type_name, 10.5, p.ink_soft)))
                        .child(div().w(px(56.)).child(label(if row.required { cx.t("docs.yes") } else { cx.t("docs.no") }, 10., p.ink_soft)))
                        .child(div().flex_1().min_w(px(0.)).child(raw_label(if row.description.is_empty() { "—".into() } else { row.description }, 10., p.ink_soft))));
                }
                model_section = model_section.child(table);
            }
        }
        model_section = model_section.child(label(cx.t("docs.models.note"), 9.5, p.ink_faint));
    }
    col = col.child(model_section);

    // Responses section.
    let response_available = cx.snap.response.is_some();
    let save_example = if response_available {
        div().child(widgets::wb_button(cx, "docs-save-response", BtnKind::Ghost, Some(IconName::Save),
            cx.t("docs.saveResponse"), || Intent::ApiDocOp(json!({ "op": "save-example" }))))
    } else {
        div().opacity(0.5).child(widgets::wb_button(cx, "docs-save-response-disabled", BtnKind::Ghost, Some(IconName::Save),
            cx.t("docs.saveResponse"), || Intent::DismissToast))
    };
    let mut responses_section = div().rounded(px(8.)).border_1().border_color(p.border).bg(p.surface).p(px(10.)).flex().flex_col().gap(px(8.))
        .child(div().flex().items_center().gap(px(6.))
            .child(icon(IconName::Braces, 13., p.brand[6]))
            .child(div().flex_1().child(raw_label(tv(cx, "docs.section.responses", &[("count", responses.len().to_string())]), 11., p.ink_faint)))
            .child(save_example));
    if let Some(hint) = cx.snap.modal_fields.get("docs.paramHint").filter(|text| !text.is_empty()) {
        let text = if hint == "0" { cx.t("docs.respParams.noNew") }
            else { tv(cx, "docs.respParams.generated", &[("count", hint.clone())]) };
        responses_section = responses_section.child(div().px(px(8.)).py(px(4.)).rounded(px(6.)).bg(p.ok_soft).child(raw_label(text, 10., p.ok)));
    }
    if responses.is_empty() {
        responses_section = responses_section.child(label(cx.t("docs.responses.empty"), 10., p.ink_faint));
    }
    let open_example = cx.snap.modal_fields.get("docs.openExample").cloned().unwrap_or_default();
    let editing_body = cx.snap.modal_fields.get("docs.editingBody").cloned().unwrap_or_default();
    for example in &responses {
        let example_id = example.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let ex_name = example.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let ex_status = example.get("status").and_then(Value::as_u64).unwrap_or(0);
        let content_type = example.get("content_type").and_then(Value::as_str)
            .or_else(|| example.get("contentType").and_then(Value::as_str))
            .unwrap_or("").to_string();
        let ex_model = example.get("modelId").and_then(Value::as_str).filter(|value| !value.is_empty()).map(str::to_string);
        let body = example.get("body").and_then(Value::as_str).unwrap_or("").to_string();
        let formatted_body = format_response_example_body(&body);
        let open = open_example == example_id;

        let toggle_id = example_id.clone();
        let head_row = div().flex().items_center().gap(px(6.)).min_w(px(0.))
            .child(icon(if open { IconName::ChevronDown } else { IconName::ChevronRight }, 12., p.ink_faint))
            .child(raw_mono(ex_status.to_string(), 11., if ex_status < 400 { p.ok } else { p.danger }))
            .child(div().min_w(px(0.)).flex_1().truncate().child(raw_label(ex_name, 11.5, p.ink)))
            .child(label(content_type, 9.5, p.ink_faint));
        let head_toggle = clickable(cx, head_row, move || Intent::SetModalField(
            "docs.openExample".into(), if open { String::new() } else { toggle_id.clone() }));
        let copy_body = widgets::copy_clickable(formatted_body.clone(),
            div().w(px(22.)).h(px(22.)).flex().items_center().justify_center().rounded(px(6.))
                .child(icon(IconName::Copy, 12., p.ink_faint)), &p, "复制");
        let del_id = example_id.clone();
        let delete_btn = widgets::icon_button(cx, format!("docs-ex-delete-{example_id}"), IconName::Trash,
            22., 12., false, Some(cx.t("docs.deleteExample").into()),
            move || Intent::ApiDocOp(json!({ "op": "delete-example", "id": del_id.clone() })));
        let mut card = div().rounded(px(7.)).border_1().border_color(p.border).bg(p.surface_muted).p(px(8.))
            .flex().flex_col().gap(px(6.))
            .child(div().flex().items_center().gap(px(6.)).child(div().flex_1().min_w(px(0.)).child(head_toggle))
                .child(copy_body).child(delete_btn));
        if open {
            let name_input = doc_input(cx, &format!("docs-ex-{example_id}-name"), &t_zh("docs.aria.exampleName"), 156.);
            let desc_input = div().flex_1().min_w(px(180.)).child(input_box(cx, &format!("docs-ex-{example_id}-desc"), &t_zh("docs.placeholder.exampleDesc"), 24.));
            card = card.child(div().flex().items_center().gap(px(8.)).flex_wrap()
                .child(label(cx.t("docs.name"), 10., p.ink_soft)).child(name_input)
                .child(label(cx.t("docs.col.description"), 10., p.ink_soft)).child(desc_input));
            if !models.is_empty() {
                let mut options: Vec<(String, String)> = vec![("".into(), cx.t("docs.noBinding"))];
                for model in &models {
                    options.push((
                        model.get("id").and_then(Value::as_str).unwrap_or_default().to_string(),
                        model.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
                    ));
                }
                let current_name = ex_model.as_ref().and_then(|id| models.iter()
                    .find(|model| model.get("id").and_then(Value::as_str) == Some(id.as_str()))
                    .and_then(|model| model.get("name").and_then(Value::as_str)))
                    .unwrap_or(&cx.t("docs.noBinding")).to_string();
                let bind_select = select_button(
                    cx, format!("docs-ex-model-{example_id}"), current_name,
                    &format!("docs.exampleModel:{example_id}"), t_zh("docs.aria.bindModel"),
                    options, ex_model.clone().unwrap_or_default(),
                );
                card = card.child(div().flex().items_center().gap(px(8.)).flex_wrap()
                    .child(label(cx.t("docs.bindModel"), 10., p.ink_soft))
                    .child(bind_select)
                    .when(model_badge(cx, &models, ex_model.as_deref()).is_some(),
                        |el| el.child(model_badge(cx, &models, ex_model.as_deref()).unwrap()))
                    .child(label(cx.t("docs.bindModel.note"), 9.5, p.ink_faint)));
            }
            card = card.child(render_response_params(cx, &example_id, example));
            // Response body.
            let editing = editing_body == example_id;
            let body_scroll_id = format!("doc-response-body:{example_id}");
            let edit_body_btn = clickable_many(cx,
                div().h(px(24.)).px(px(7.)).flex().items_center().gap(px(4.)).rounded(px(6.)).border_1().border_color(p.border).bg(p.surface)
                    .child(icon(IconName::Pencil, 11., p.ink_soft))
                    .child(label(if editing { cx.t("docs.doneEdit") } else { cx.t("docs.editBody") }, 10., p.ink_soft)),
                {
                    let body_draft = cx.snap.modal_fields.get("docs.bodyDraft").cloned()
                        .unwrap_or_else(|| formatted_body.clone());
                    let body_formatted = formatted_body.clone();
                    move || if editing {
                        vec![
                            Intent::ApiDocOp(json!({ "op": "update-example", "id": example_id.clone(), "patch": { "body": body_draft.clone() } })),
                            Intent::ResetModalField("docs.editingBody".into()),
                            Intent::ResetModalField("docs.bodyDraft".into()),
                        ]
                    } else {
                        vec![
                            Intent::SetModalField("docs.bodyDraft".into(), body_formatted.clone()),
                            Intent::SetModalField("docs.editingBody".into(), example_id.clone()),
                        ]
                    }
                });
            card = card.child(div().flex().items_center().gap(px(6.))
                .child(div().flex_1().child(label(cx.t("docs.responseBody"), 10., p.ink_faint)))
                .child(edit_body_btn));
            if editing {
                card = card.child(widgets::area_box(cx, "modal:docs.bodyDraft", 150.));
            } else {
                card = card.child(div().max_h(px(240.)).scroll_y_id(body_scroll_id)
                    .rounded(px(6.)).border_1().border_color(p.border).bg(p.code_bg).p(px(8.))
                    .child(raw_mono(formatted_body, 11., p.code_ink)));
            }
        }
        responses_section = responses_section.child(card);
    }
    col = col.child(responses_section);

    col = col.child(div().flex().items_center().gap(px(8.)).pt(px(2.))
        .child(widgets::wb_button(cx, "docs-go-debug", BtnKind::Ghost, Some(IconName::Play), cx.t("docs.goDebug"),
            || Intent::SetDetailTab(DetailTab::Debug)))
        .child(label(cx.t("docs.foot.note"), 9.5, p.ink_faint)));
    col
}

fn table_header(cx: &Cx<'_>, keys: &[&str], widths: &[f32]) -> Div {
    let p = palette(cx.mode);
    let mut row = div().flex().items_center().px(px(8.)).py(px(4.)).bg(p.surface_muted);
    for (index, key) in keys.iter().enumerate() {
        let width = widths.get(index).copied().unwrap_or(0.);
        let cell = if width > 0. { div().w(px(width)) } else { div().flex_1().min_w(px(0.)) };
        row = row.child(cell.child(label(cx.t(key), 9., p.ink_faint)));
    }
    row
}

fn render_meta_cells(cx: &Cx<'_>, row: &ParamRow, accent_first: bool) -> Div {
    let p = palette(cx.mode);
    let meta = &row.meta;
    let example_value = meta.get("example").and_then(Value::as_str).unwrap_or("").to_string();
    let required = meta.get("required").and_then(Value::as_bool).unwrap_or(false);
    let key = row.key.clone();
    let required_id = format!("docs-meta-{key}-required");
    let required_intent = Intent::ApiDocOp(json!({
        "op": "update-param-meta", "key": key, "patch": { "required": !required },
    }));
    let mut first = div().flex().items_start().flex_wrap().gap(px(5.)).flex_1()
        .min_w(if accent_first { px(160.) } else { px(0.) });
    if accent_first {
        first = first.child(div().min_w(px(0.)).whitespace_normal().child(raw_mono(row.name.clone(), 11., p.ink)));
    }
    if !example_value.is_empty() || row.value.is_empty() {
        // No current value hint needed.
    } else {
        first = first.child(div().min_w(px(0.)).whitespace_normal().child(label(tv(cx, "docs.currentValue", &[("value", row.value.clone())]), 9., p.ink_faint)));
    }
    div().flex().items_center().gap(px(6.))
        .child(first)
        .child(doc_input(cx, &input_id("docs-meta", &key, "example"), &t_zh("docs.col.example"), 120.))
        .child(doc_input(cx, &input_id("docs-meta", &key, "type"), &t_zh("docs.col.type"), 76.))
        .child(div().w(px(28.)).flex().justify_center().child(required_checkbox(cx, required_id, required, required_intent)))
        .child(div().flex_1().min_w(px(0.)).child(input_box(cx, &input_id("docs-meta", &key, "description"), &t_zh("docs.placeholder.paramDesc"), 24.)))
}

fn render_flat_param_table(cx: &Cx<'_>, rows: &[ParamRow]) -> Div {
    let p = palette(cx.mode);
    let mut table = div().rounded(px(6.)).border_1().border_color(p.border).flex().flex_col().overflow_hidden()
        .child(table_header(cx, &["docs.col.paramName", "docs.col.example", "docs.col.type", "docs.col.required", "docs.col.description"], &[160., 120., 76., 28., 0.]));
    for row in rows {
        table = table.child(div().flex().items_center().gap(px(6.)).px(px(8.)).py(px(3.)).border_b_1().border_color(p.border)
            .child(render_meta_cells(cx, row, true)));
    }
    table
}

fn render_body_table(cx: &Cx<'_>, rows: &[ParamRow]) -> Div {
    let p = palette(cx.mode);
    let tree = doc_model::body_param_tree_rows(rows);
    let mut table = div().rounded(px(6.)).border_1().border_color(p.border).flex().flex_col().overflow_hidden()
        .child(table_header(cx, &["docs.col.paramName", "docs.col.example", "docs.col.type", "docs.col.required", "docs.col.description"], &[0., 120., 76., 28., 0.]));
    for node in tree {
        let indent = px(node.depth as f32 * 14.);
        match node.row_index {
            None => {
                table = table.child(div().flex().items_center().gap(px(6.)).px(px(8.)).py(px(3.)).border_b_1().border_color(p.border).bg(p.surface_muted)
                    .child(div().flex().items_center().flex_1().min_w(px(0.)).child(div().pl(indent).child(raw_mono(node.label.clone(), 11., p.ink))))
                    .child(div().w(px(120.)))
                    .child(div().w(px(76.)).child(raw_mono(node.container_type, 10.5, p.ink_soft)))
                    .child(div().w(px(28.)).flex().justify_center().child(label("—", 9., p.ink_faint)))
                    .child(div().flex_1()));
            }
            Some(index) => {
                let row = &rows[index];
                // Reuse meta cells but prefix with the tree indentation and leaf name.
                let meta_row = render_meta_cells(cx, row, false);
                table = table.child(div().flex().items_center().gap(px(6.)).px(px(8.)).py(px(3.)).border_b_1().border_color(p.border)
                    .child(div().pl(indent).w(px(160.)).flex_shrink_0().min_w(px(0.)).whitespace_normal().child(raw_mono(node.leaf_name, 11.5, p.ink)))
                    .child(meta_row));
            }
        }
    }
    table
}

fn render_response_params(cx: &Cx<'_>, example_id: &str, example: &Value) -> Div {
    let p = palette(cx.mode);
    let params = normalized_params(example);
    let count = params.len();
    let generate_id = example_id.to_string();
    let generate = widgets::wb_button(cx, format!("docs-gen-{example_id}"), BtnKind::Ghost, Some(IconName::RefreshCw),
        cx.t("docs.respParams.generate"),
        move || Intent::ApiDocOp(json!({ "op": "generate-params", "exampleId": generate_id.clone() })));
    let add_id = example_id.to_string();
    let add = widgets::wb_button(cx, format!("docs-add-param-{example_id}"), BtnKind::Ghost, Some(IconName::Plus),
        cx.t("docs.respParams.add"),
        move || Intent::ApiDocOp(json!({ "op": "add-param", "exampleId": add_id.clone(), "location": "body" })));
    let mut block = div().rounded(px(6.)).border_1().border_color(p.border).bg(p.surface).p(px(8.)).flex().flex_col().gap(px(6.))
        .child(div().flex().items_center().gap(px(6.))
            .child(div().flex_1().child(raw_label(tv(cx, "docs.respParams.count", &[("count", count.to_string())]), 9.5, p.ink_faint)))
            .child(generate).child(add));
    if count == 0 {
        block = block.child(label(cx.t("docs.respParams.empty"), 10., p.ink_faint));
    } else {
        let tree = doc_model::response_param_tree_rows(&params);
        let mut table = div().rounded(px(5.)).border_1().border_color(p.border).flex().flex_col().overflow_hidden()
            .child(table_header(cx, &["docs.col.location", "docs.col.paramName", "docs.col.type", "docs.col.required", "docs.col.example", "docs.col.description", ""], &[60., 0., 76., 28., 96., 0., 24.]));
        for node in tree {
            let indent = px(node.depth as f32 * 14.);
            match node.row_index {
                None => {
                    table = table.child(div().flex().items_center().gap(px(6.)).px(px(8.)).py(px(3.)).border_b_1().border_color(p.border).bg(p.surface_muted)
                        .child(div().w(px(60.)).child(label("Body", 9., p.ink_faint)))
                        .child(div().flex_1().min_w(px(0.)).child(raw_mono(node.label.clone(), 11., p.ink)))
                        .child(div().w(px(76.)).child(raw_mono(node.container_type, 10.5, p.ink_soft)))
                        .child(div().w(px(28.)))
                        .child(div().w(px(96.)))
                        .child(div().flex_1())
                        .child(div().w(px(24.))));
                }
                Some(index) => {
                    let row = &params[index];
                    let param_id = row.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                    let full_name = row.get("name").and_then(Value::as_str).unwrap_or("");
                    let leaf = node.leaf_name;
                    let prefix = leaf_prefix(full_name, &leaf);
                    let location = row.get("location").and_then(Value::as_str).unwrap_or("body").to_string();
                    let next_location = if location == "header" { "body" } else { "header" };
                    let loc_toggle = clickable(cx,
                        div().h(px(22.)).px(px(5.)).flex().items_center().gap(px(3.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface_muted)
                            .child(label(if location == "header" { "Header" } else { "Body" }, 10., p.ink_soft))
                            .child(icon(IconName::ChevronDown, 9., p.ink_faint)),
                        {
                            let example_id = example_id.to_string();
                            let param_id = param_id.clone();
                            move || Intent::ApiDocOp(json!({
                                "op": "update-param", "exampleId": example_id.clone(),
                                "paramId": param_id.clone(), "patch": { "location": next_location },
                            }))
                        });
                    let required = row.get("required").and_then(Value::as_bool).unwrap_or(false);
                    let required_intent = Intent::ApiDocOp(json!({
                        "op": "update-param", "exampleId": example_id, "paramId": param_id,
                        "patch": { "required": !required },
                    }));
                    let delete_intent = Intent::ApiDocOp(json!({
                        "op": "delete-param", "exampleId": example_id, "paramId": param_id,
                    }));
                    let delete_btn = widgets::icon_button(cx, format!("docs-del-param-{example_id}-{param_id}"),
                        IconName::Trash, 22., 12., false, Some(cx.t("docs.btnDeleteField").into()),
                        move || delete_intent.clone());
                    let _ = prefix;
                    table = table.child(div().flex().items_center().gap(px(6.)).px(px(8.)).py(px(3.)).border_b_1().border_color(p.border)
                        .child(div().w(px(60.)).flex_shrink_0().child(loc_toggle))
                        .child(div().flex().items_center().flex_1().min_w(px(0.))
                            .child(div().pl(indent).w(px(96.)).flex_shrink_0()
                                .child(input_box(cx, &format!("docs-rp-{example_id}-{param_id}-name"), &t_zh("docs.placeholder.fieldName"), 24.))))
                        .child(div().w(px(76.)).flex_shrink_0().child(input_box(cx, &format!("docs-rp-{example_id}-{param_id}-type"), "string", 24.)))
                        .child(div().w(px(28.)).flex_shrink_0().flex().justify_center()
                            .child(required_checkbox(cx, format!("docs-rp-{example_id}-{param_id}-req"), required, required_intent)))
                        .child(div().w(px(96.)).flex_shrink_0().child(input_box(cx, &format!("docs-rp-{example_id}-{param_id}-example"), &t_zh("docs.col.example"), 24.)))
                        .child(div().flex_1().min_w(px(0.)).child(input_box(cx, &format!("docs-rp-{example_id}-{param_id}-description"), &t_zh("docs.placeholder.desc"), 24.)))
                        .child(div().w(px(24.)).flex_shrink_0().child(delete_btn)));
                }
            }
        }
        block = block.child(table);
    }
    block.child(label(cx.t("docs.respParams.note"), 9.5, p.ink_faint))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{DetailTab, EditorTab, OpenTab, ResponseTab, SideView};
    use crate::theme::ThemeMode;
    use std::collections::HashMap;

    fn fixture() -> crate::workspace::WorkspaceSnapshot {
        let mut snap = crate::workspace::WorkspaceSnapshot {
            loading: false,
            ..Default::default()
        };
        snap.snapshot = json!({
            "collections": [{ "id": "c1", "name": "C", "items": [{
                "id": "req-1", "name": "Create user", "method": "POST",
                "url": "https://api.test/users",
                "query": [{ "id": "q1", "key": "page", "value": "1" }],
                "headers": [{ "id": "h1", "key": "X-A", "value": "1" }],
                "body": { "type": "json", "content": "{\"list\":[{\"id\":1}],\"name\":\"a\"}" },
                "updatedAt": 1000, "contentUpdatedAt": 2000,
                "doc": {
                    "status": "联调中", "owner": "amy", "description": "desc line",
                    "requestModelId": "m1",
                    "responses": [{
                        "id": "ex-1", "status": 200, "name": "示例 200",
                        "contentType": "application/json", "body": "{\"id\":1,\"name\":\"ok\"}",
                        "modelId": "m1",
                        "params": [{
                            "id": "p1", "name": "data.list[0].id", "location": "body",
                            "type": "integer", "required": true, "example": "1", "description": "主键",
                        }],
                    }],
                },
            }]}],
            "dataModels": [{ "id": "m1", "name": "User", "schemaText": "{\"type\":\"object\",\"properties\":{\"id\":{\"type\":\"integer\"}}}" }],
            "cases": [], "history": [], "revisions": [], "trash": [], "settings": {},
        });
        snap.draft = json!({
            "id": "req-1", "name": "Create user", "method": "POST",
            "url": "https://api.test/users",
            "query": [{ "id": "q1", "key": "page", "value": "1" }],
            "headers": [{ "id": "h1", "key": "X-A", "value": "1" }],
            "body": { "type": "json", "content": "{\"list\":[{\"id\":1}],\"name\":\"a\"}" },
            "updatedAt": 1000, "contentUpdatedAt": 2000,
            "doc": {
                "status": "联调中", "owner": "amy", "description": "desc line",
                "requestModelId": "m1",
                "responses": [{
                    "id": "ex-1", "status": 200, "name": "示例 200",
                    "contentType": "application/json", "body": "{\"id\":1,\"name\":\"ok\"}",
                    "modelId": "m1",
                    "params": [{
                        "id": "p1", "name": "data.list[0].id", "location": "body",
                        "type": "integer", "required": true, "example": "1", "description": "主键",
                    }],
                }],
            },
        });
        snap.tabs = vec![OpenTab {
            id: "req-1".into(), kind: "request".into(), name: "Create user".into(),
            method: "POST".into(), dirty: false, frozen: false,
        }];
        snap.active_tab = Some("req-1".into());
        snap.response = Some(json!({ "status": 200, "body": "{\"id\":1,\"name\":\"ok\"}", "timeMs": 10 }));
        snap
    }

    #[test]
    fn api_doc_view_constructs_expanded_and_editing_states() {
        let mut snap = fixture();
        let inputs = HashMap::new();
        let textareas = HashMap::new();
        for (open_example, editing_body, editing_desc) in [
            ("", "", ""),
            ("ex-1", "ex-1", "1"),
        ] {
            snap.modal_fields.insert("docs.openExample".into(), open_example.into());
            snap.modal_fields.insert("docs.editingBody".into(), editing_body.into());
            if editing_desc.is_empty() {
                snap.modal_fields.remove("docs.editingDesc");
            } else {
                snap.modal_fields.insert("docs.editingDesc".into(), editing_desc.into());
            }
            let cx = Cx {
                snap: &snap, mode: ThemeMode::Light, view: SideView::Apis,
                detail_tab: DetailTab::Docs, editor_tab: EditorTab::Params,
                response_tab: ResponseTab::Body,
                show_console: false, stacked: false, dispatch: None,
                inputs: &inputs, textareas: &textareas, var_menu: None, context_menu: None,
                window_width: 1280., window_height: 820., split_h: None, split_v: None,
            };
            let _ = api_doc_view(&cx);
            let specs = input_specs(&snap);
            assert!(specs.iter().any(|spec| spec.id == "docs-owner"));
            assert!(specs.iter().any(|spec| spec.id == "modal:docs.descDraft"));
            assert!(specs.iter().any(|spec| spec.id.starts_with("docs-meta-")));
            assert!(specs.iter().any(|spec| spec.id == "docs-ex-ex-1-name"));
            assert!(specs.iter().any(|spec| spec.id == "docs-rp-ex-1-p1-leaf".replace("leaf", "name")));
            assert!(specs.iter().any(|spec| spec.id == "docs-rp-ex-1-p1-type"));
        }
    }

    #[test]
    fn api_doc_view_requires_an_open_request_tab() {
        let mut snap = fixture();
        snap.active_tab = Some("missing".into());
        let inputs = HashMap::new();
        let textareas = HashMap::new();
        let cx = Cx {
            snap: &snap, mode: ThemeMode::Light, view: SideView::Apis,
            detail_tab: DetailTab::Docs, editor_tab: EditorTab::Params,
            response_tab: ResponseTab::Body,
            show_console: false, stacked: false, dispatch: None,
            inputs: &inputs, textareas: &textareas, var_menu: None, context_menu: None,
            window_width: 1280., window_height: 820., split_h: None, split_v: None,
        };
        let _ = api_doc_view(&cx);
    }
}
