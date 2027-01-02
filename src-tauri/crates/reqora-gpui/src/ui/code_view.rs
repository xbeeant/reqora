//! Response "代码" tab mirroring Web `ResponseViewer` code panel:
//! 22 built-in language generators + custom templates, manual edit copy with
//! reset, unknown-template-variable warning, copy and template management.

use gpui_kit::prelude::*;
use gpui_kit::{Div, TestSupportExt, div, px};
use serde_json::Value;

use crate::i18n::{Lang, t_for};
use crate::state::Intent;
use crate::theme::palette;
use crate::workspace::WorkspaceSnapshot;

use super::codegen::{self, CODE_LANGUAGES};
use super::context_menu::ContextMenuTarget;
use super::widgets::{
    apply_click_app, area_box, button, clickable, clickable_tip, label, pill, raw_mono,
};
use super::{Cx, InputBinding, InputSpec};

fn zh(key: &str) -> String {
    t_for(Lang::Zh, key)
}

fn templates(snap: &WorkspaceSnapshot) -> Vec<Value> {
    snap.snapshot.get("codeTemplates").and_then(Value::as_array).cloned().unwrap_or_default()
}

fn template_text(template: &Value, key: &str) -> String {
    template.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// Resolve the selected target (`builtin:<lang>` or `tpl:<id>`) against the
/// available templates; a deleted template falls back to cURL like Web.
fn resolve_target(snap: &WorkspaceSnapshot, target: &str) -> (String, Option<Value>) {
    if let Some(id) = target.strip_prefix("tpl:") {
        if let Some(template) = templates(snap).into_iter().find(|item| template_text(item, "id") == id) {
            return (target.to_string(), Some(template));
        }
        return ("builtin:curl".into(), None);
    }
    if let Some(lang) = target.strip_prefix("builtin:")
        && codegen::is_language(lang)
    {
        return (target.to_string(), None);
    }
    ("builtin:curl".into(), None)
}

fn generated(snap: &WorkspaceSnapshot) -> (String, Vec<String>, String, Option<Value>) {
    let raw_target = snap.modal_fields.get("response.code.target").cloned().unwrap_or_else(|| "builtin:curl".into());
    let (target, template) = resolve_target(snap, &raw_target);
    let draft = crate::workspace::collection_auth_for_draft(snap, &snap.draft);
    let variables = crate::workspace::codegen_variables(snap);
    let resolved_url = snap.response.as_ref()
        .and_then(|response| response.get("resolvedUrl")).and_then(Value::as_str)
        .filter(|url| !url.is_empty());
    if let Some(template) = &template {
        let context = codegen::template_context(&draft, &variables, resolved_url);
        let rendered = codegen::render_code_template(&template_text(template, "content"), &context);
        (rendered.code, rendered.unknown_tokens, target, Some(template.clone()))
    } else {
        let lang = target.strip_prefix("builtin:").unwrap_or("curl");
        (codegen::generate_code(&draft, lang, &variables, resolved_url), Vec::new(), target, None)
    }
}

pub(crate) fn input_specs(snap: &WorkspaceSnapshot) -> Vec<InputSpec> {
    // The editable code copy starts from the generated output; `None` means
    // the user has not typed yet so the live generated code is shown.
    let (generated_code, _, _, _) = generated(snap);
    let edit = snap.modal_fields.get("response.code.edit").cloned();
    vec![InputSpec {
        id: "modal:response.code.edit".into(),
        value: edit.unwrap_or(generated_code),
        placeholder: zh("response.code.empty"),
        multiline: true,
        sync: true,
        binding: InputBinding::Modal("response.code.edit".into()),
    }]
}

fn target_label(cx: &Cx<'_>, target: &str, template: Option<&Value>) -> String {
    if let Some(template) = template {
        return template_text(template, "name");
    }
    let lang = target.strip_prefix("builtin:").unwrap_or("curl");
    let label_text = CODE_LANGUAGES.iter().find(|(id, _)| *id == lang).map(|(_, label)| *label).unwrap_or("cURL");
    cx.t("response.code.builtin").replace("{label}", label_text)
}

pub fn code_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let (generated_code, unknown_tokens, target, template) = generated(cx.snap);
    let edit = cx.snap.modal_fields.get("response.code.edit").cloned();
    let dirty = edit.as_deref().is_some_and(|value| value != generated_code);
    let code_preview = edit.unwrap_or(generated_code);

    let mut options: Vec<(String, String)> = CODE_LANGUAGES.iter().map(|(id, label_text)| {
        (format!("builtin:{id}"), cx.t("response.code.builtin").replace("{label}", label_text))
    }).collect();
    for item in templates(cx.snap) {
        let id = template_text(&item, "id");
        options.push((format!("tpl:{id}"), template_text(&item, "name")));
    }
    let current_label = target_label(cx, &target, template.as_ref());
    let target_for_menu = target;
    let select = clickable(cx,
        div().h(px(28.)).min_w(px(160.)).max_w(px(260.)).px(px(10.)).flex_shrink_0().flex().items_center().gap(px(6.))
            .rounded(px(7.)).border_1().border_color(p.border).bg(p.surface)
            .child(div().flex_1().min_w(px(0.)).child(label(current_label, 11., p.ink_soft)))
            .child(super::widgets::icon(gpui_kit::assets::IconName::ChevronDown, 12., p.ink_faint)),
        move || Intent::OpenContextMenu(
            Box::new(ContextMenuTarget::ModalSelect {
                key: "response.code.target".into(),
                title: String::new(),
                options: options.clone(),
                current: target_for_menu.clone(),
            }),
            620., 150.,
        ));

    let safe_code = crate::redact::redact_free_text(&code_preview);
    let copy = apply_click_app(
        div().h(px(28.)).px(px(10.)).flex_shrink_0().flex().items_center().gap(px(6.))
            .id("code-copy")
            .test_support()
            .rounded(px(7.)).border_1().border_color(p.border).bg(p.surface)
            .hover(move |style| style.bg(p.hover))
            .child(label(cx.t("response.common.copy"), 10., p.ink_soft)),
        move |app| {
            app.write_to_clipboard(gpui_kit::ClipboardItem::new_string(safe_code.clone()));
        },
    );

    let manage_templates = clickable_tip(cx,
        div().h(px(28.)).px(px(10.)).flex_shrink_0().flex().items_center().gap(px(6.))
            .rounded(px(7.)).border_1().border_color(p.border).bg(p.surface)
            .text_size(px(10.)).line_height(px(14.)).text_color(p.ink_soft)
            .child(label(cx.t("response.code.manage"), 10., p.ink_soft)),
        "code-manage-templates",
        cx.t("response.code.manageTitle"),
        || Intent::OpenModal("code-template".into()));

    let select = div().id("code-target-select").test_support().child(select);
    let manage_templates_wrap = div().id("code-manage-templates-wrap").test_support().child(manage_templates);

    let mut toolbar = div().flex().flex_wrap().items_center().gap(px(6.)).px(px(12.)).py(px(8.))
        .border_b_1().border_color(p.border).bg(p.surface_muted)
        .child(pill(cx.t("response.code.badge"), p.brand[6], p.brand[0]))
        .child(select)
        .child(manage_templates_wrap)
        .child(label(cx.t("response.code.warn"), 10., p.ink_faint));
    if dirty {
        toolbar = toolbar.child(button(cx, "code-reset", cx.t("response.code.reset"), || {
            Intent::ResetModalField("response.code.edit".into())
        }));
    }
    toolbar = toolbar.child(div().ml_auto().child(copy));

    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col().child(toolbar);
    if !unknown_tokens.is_empty() {
        col = col.child(div().flex().items_start().flex_wrap().gap(px(6.)).px(px(12.)).py(px(5.))
            .bg(p.warn_soft).border_b_1().border_color(p.border).min_w(px(0.))
            .child(label(cx.t("response.code.unknownVars"), 10.5, p.warn))
            .child(div().min_w(px(0.)).whitespace_normal().child(raw_mono(unknown_tokens.join("、"), 10.5, p.warn))));
    }
    if let Some(template) = &template {
        let mut banner = template_text(template, "name");
        let description = template_text(template, "description");
        if !description.is_empty() {
            banner.push_str(&format!(" · {description}"));
        }
        col = col.child(div().px(px(12.)).py(px(5.)).bg(p.surface_muted)
            .border_b_1().border_color(p.border).min_w(px(0.)).whitespace_normal()
            .child(label(banner, 10., p.ink_faint)));
    }
    let height = (cx.window_height * 0.42).max(180.);
    col = col.child(div().flex_1().min_h(px(0.)).p(px(8.)).bg(p.code_bg)
        .child(area_box(cx, "modal:response.code.edit", height)));
    col
}
