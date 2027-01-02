//! Import / export modal (#221-230): Import / Export tab segment, six import
//! format cards with the native file chooser + paste preview, destination
//! collection / folder placement controls, pending-preview card, the 11-family
//! export rail with 21 version cards, doc-site entry buttons and the export
//! footer (selected format, save-as name, encrypted password, Export button).
//!
//! All parsing / rendering lives in `crate::transfer`; this module renders
//! snapshot state from `modal_fields` and dispatches `Intent::TransferOp`.

use gpui_kit::assets::IconName;
use gpui_kit::prelude::*;
use gpui_kit::{Div, FontWeight, div, px};
use serde_json::Value;

use crate::state::Intent;
use crate::theme::palette;
use crate::transfer::{
    self, EXPORT_FORMAT_GROUPS, EXPORT_FORMATS, ExportFamily, ExportFormatSpec, ImportPreview,
    NEW_COLLECTION, NEW_FOLDER, ROOT_FOLDER, KEEP_FOLDER,
};

use super::Cx;
use super::widgets::ScrollExt;
use super::context_menu::ContextMenuTarget;
use super::widgets::{
    button, checkbox, clickable, hint_card, icon, label, modal_field, pill,
    primary_button, raw_mono, section_title,
};

const ACCEPT_LIST: &[&str] = &[
    "json", "yaml", "yml", "har", "txt", "sh", "curl", "http", "rest", "hurl", "bru", "zip",
];

fn mf(cx: &Cx<'_>, key: &str) -> String {
    cx.snap.modal_fields.get(key).cloned().unwrap_or_default()
}

fn mode(cx: &Cx<'_>) -> String {
    let value = mf(cx, "ie.mode");
    if value.is_empty() { "import".into() } else { value }
}

fn tab_segment(cx: &Cx<'_>, current: &str) -> Div {
    let p = palette(cx.mode);
    let items = [("import", cx.t("modals.importExport.tabImport")), ("export", cx.t("modals.importExport.tabExport"))];
    let mut row = div().flex().items_center().gap(px(4.)).p(px(3.)).rounded(px(8.))
        .bg(p.surface_muted).border_1().border_color(p.border);
    for (value, label_text) in items {
        let active = current == value;
        let owned = value.to_string();
        let cell = div().h(px(26.)).px(px(12.)).flex().items_center().rounded(px(6.))
            .bg(if active { p.surface } else { p.surface_muted })
            .border_1().border_color(if active { p.selection_border } else { p.surface_muted.alpha(0.) })
            .child(label(label_text, 11., if active { p.text_on_selection } else { p.ink_soft })
                .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }));
        row = row.child(clickable(cx, cell, move || {
            Intent::SetModalField("ie.mode".into(), owned.clone())
        }));
    }
    row
}

fn format_label_key(format: &str) -> &'static str {
    match format {
        "postman" => "modals.importExport.format.postman",
        "postman-env" => "modals.importExport.format.postmanEnv",
        "openapi" => "modals.importExport.format.openapi",
        "insomnia" => "modals.importExport.format.insomnia",
        "har" => "modals.importExport.format.har",
        "curl" => "modals.importExport.format.curl",
        "http" => "modals.importExport.format.http",
        "hurl" => "modals.importExport.format.hurl",
        "httpie" => "modals.importExport.format.httpie",
        "bruno" => "modals.importExport.format.bruno",
        "test-assets" => "modals.importExport.format.testAssets",
        "reqora-zip" => "modals.importExport.format.zipPack",
        _ => "modals.importExport.format.unknown",
    }
}

fn family_label(cx: &Cx<'_>, family: ExportFamily) -> String {
    match family {
        ExportFamily::Doc => cx.t("modals.importExport.family.doc"),
        ExportFamily::TestAssets => cx.t("modals.importExport.family.testAssets"),
        ExportFamily::Postman => format!(
            "{} / {}",
            cx.t("modals.importExport.format.postman"),
            cx.t("modals.importExport.format.postmanEnv"),
        ),
        ExportFamily::Openapi => cx.t("modals.importExport.format.openapi"),
        ExportFamily::Swagger => "Swagger 2.0".into(),
        ExportFamily::Insomnia => cx.t("modals.importExport.format.insomnia"),
        ExportFamily::Har => cx.t("modals.importExport.format.har"),
        ExportFamily::Curl => cx.t("modals.importExport.format.curl"),
        ExportFamily::Sdk => "SDK".into(),
        ExportFamily::Bruno => cx.t("modals.importExport.format.bruno"),
        ExportFamily::Opencollection => "OpenCollection".into(),
    }
}

fn import_format_cards(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let cards: [(&str, &str, &str, &str); 6] = [
        ("postman", "modals.importExport.format.postman", "modals.importExport.card.postmanDesc", "json"),
        ("openapi", "modals.importExport.format.openapi", "modals.importExport.card.openapiDesc", "yaml"),
        ("insomnia", "modals.importExport.format.insomnia", "modals.importExport.card.insomniaDesc", "json"),
        ("har", "modals.importExport.format.har", "modals.importExport.card.harDesc", "har"),
        ("curl", "modals.importExport.format.curl", "modals.importExport.card.curlDesc", "txt"),
        ("http", "modals.importExport.format.http", "modals.importExport.card.httpDesc", "http"),
    ];
    let mut grid = div().flex().flex_wrap().gap(px(6.));
    for (value, label_key, desc_key, ext) in cards {
        let owned = value.to_string();
        let card = div().w(px(132.)).p(px(8.)).rounded(px(8.)).border_1().border_color(p.border)
            .bg(p.surface_muted)
            .flex().flex_col().gap(px(3.))
            .child(div().flex().items_center().gap(px(5.))
                .child(icon(IconName::Upload, 12., p.brand[6]))
                .child(label(cx.t(label_key), 10.5, p.ink).font_weight(FontWeight::SEMIBOLD)))
            .child(label(cx.t(desc_key), 9.5, p.ink_faint));
        grid = grid.child(clickable(cx, card, move || {
            let _ = ext;
            Intent::TransferOp(serde_json::json!({ "op": "pick-import-file", "format": owned.clone() }))
        }));
    }
    grid
}

fn pending_preview(cx: &Cx<'_>) -> Option<ImportPreview> {
    let raw = mf(cx, "import.preview");
    if raw.is_empty() {
        return None;
    }
    serde_json::from_str::<ImportPreview>(&raw).ok()
}

fn target_collections(cx: &Cx<'_>) -> (String, Vec<(String, String)>) {
    let mut options: Vec<(String, String)> = Vec::new();
    let collections = cx.snap.snapshot.get("collections").and_then(Value::as_array);
    let mut current = mf(cx, "import.targetCollection");
    if current.is_empty() {
        let active = cx.snap.snapshot.get("activeCollectionId").and_then(Value::as_str).map(str::to_string);
        if let Some(active) = active.filter(|id| collections.is_some_and(|cols| cols.iter().any(|col| col.get("id").and_then(Value::as_str) == Some(id.as_str())))) {
            current = active;
        } else if let Some(first) = collections.and_then(|cols| cols.first()).and_then(|col| col.get("id")).and_then(Value::as_str) {
            current = first.to_string();
        } else {
            current = NEW_COLLECTION.to_string();
        }
    }
    for collection in collections.into_iter().flatten() {
        options.push((
            collection.get("id").and_then(Value::as_str).unwrap_or_default().to_string(),
            collection.get("name").and_then(Value::as_str).unwrap_or(&crate::i18n::localize_text("集合")).to_string(),
        ));
    }
    options.push((NEW_COLLECTION.to_string(), cx.t("modals.importExport.newCollectionOption")));
    (current, options)
}

fn collection_folder_paths(cx: &Cx<'_>, collection_id: &str) -> Vec<String> {
    let Some(collection) = cx.snap.snapshot.get("collections").and_then(Value::as_array)
        .and_then(|cols| cols.iter().find(|col| col.get("id").and_then(Value::as_str) == Some(collection_id)))
    else {
        return Vec::new();
    };
    let mut paths: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut add = |input: &str| {
        let segments: Vec<&str> = input.split('/').map(str::trim).filter(|seg| !seg.is_empty()).collect();
        let mut prefix = String::new();
        for segment in segments {
            prefix = if prefix.is_empty() { segment.to_string() } else { format!("{prefix}/{segment}") };
            if !matches!(prefix.as_str(), KEEP_FOLDER | ROOT_FOLDER | NEW_FOLDER) {
                paths.insert(prefix.clone());
            }
        }
    };
    if let Some(items) = collection.get("items").and_then(Value::as_array) {
        for item in items {
            add(item.get("folder").and_then(Value::as_str).unwrap_or(""));
        }
    }
    if let Some(folders) = collection.get("folders").and_then(Value::as_array) {
        for folder in folders {
            if let Some(text) = folder.as_str() {
                add(text);
            } else if let Some(text) = folder.get("name").and_then(Value::as_str) {
                add(text);
            }
        }
    }
    paths.into_iter().collect()
}

fn destination_label(cx: &Cx<'_>, target_id: &str, options: &[(String, String)], folder_choice: &str, new_folder: &str) -> String {
    let collection_label = if target_id == NEW_COLLECTION {
        let name = mf(cx, "import.newCollection");
        let name = if name.trim().is_empty() { cx.t("modals.importExport.autoName") } else { name.trim().to_string() };
        cx.t("modals.importExport.labelNewCollection").replace("{name}", &name)
    } else {
        let name = options.iter().find(|(id, _)| id == target_id).map(|(_, name)| name.clone()).unwrap_or_default();
        cx.t("modals.importExport.labelCollection").replace("{name}", &name)
    };
    if target_id == NEW_COLLECTION {
        return collection_label;
    }
    match folder_choice {
        KEEP_FOLDER => format!("{collection_label} · {}", cx.t("modals.importExport.folder.keep")),
        ROOT_FOLDER => format!("{collection_label} · {}", cx.t("modals.importExport.folder.root")),
        NEW_FOLDER => {
            let folder = new_folder.trim();
            let suffix = if mf(cx, "import.preserveSource") == "0" {
                cx.t("modals.importExport.folder.prefixFlat")
            } else {
                cx.t("modals.importExport.folder.prefix")
            };
            format!("{collection_label} · {}", suffix.replace("{folder}", folder))
        }
        other if !other.is_empty() => format!("{collection_label} · {other}"),
        _ => collection_label,
    }
}

fn preview_card(cx: &Cx<'_>, preview: &ImportPreview, target_id: &str, folder_choice: &str, new_folder: &str, destination: &str) -> Div {
    let p = palette(cx.mode);
    let pending_name = mf(cx, "import.pendingName");
    let pending_label = if pending_name.is_empty() { cx.t("modals.importExport.pasteLabel") } else { pending_name };
    let title = cx.t("modals.importExport.pendingTitle").replace("{name}", &pending_label);
    let mut col = div().flex().flex_col().gap(px(6.)).p(px(10.)).rounded(px(8.))
        .border_1().border_color(p.border).bg(p.surface_muted);
    col = col.child(div().flex().items_center().gap(px(6.))
        .child(icon(IconName::FileText, 14., p.brand[6]))
        .child(label(title, 11.5, p.ink).font_weight(FontWeight::SEMIBOLD))
        .child(pill(cx.t(format_label_key(&preview.format)), p.brand[6], p.brand[0])));
    col = col.child(label(cx.t("modals.importExport.formatPrefix") + &cx.t(format_label_key(&preview.format)), 10., p.ink_faint));
    let mut confirm_disabled = false;
    if let Some(error) = &preview.error {
        confirm_disabled = true;
        col = col.child(div().rounded(px(6.)).bg(p.danger_soft).px(px(8.)).py(px(5.))
            .child(label(cx.t("modals.importExport.parseError").replace("{error}", error), 10.5, p.danger)));
    } else {
        let mut counts = div().flex().items_center().gap(px(6.)).flex_wrap();
        counts = counts.child(pill(cx.t("modals.importExport.countCollections").replace("{count}", &preview.collection_names.len().to_string()), p.ink_soft, p.surface));
        counts = counts.child(pill(cx.t("modals.importExport.countRequests").replace("{count}", &preview.request_count.to_string()), p.brand[6], p.brand[0]));
        if !preview.environment_names.is_empty() {
            counts = counts.child(pill(cx.t("modals.importExport.countEnvironments").replace("{count}", &preview.environment_names.len().to_string()), p.ink_soft, p.surface));
        }
        if !preview.model_names.is_empty() {
            counts = counts.child(pill(cx.t("modals.importExport.countModels").replace("{count}", &preview.model_names.len().to_string()), p.ink_soft, p.surface));
        }
        col = col.child(counts);
        if !preview.collection_names.is_empty() {
            col = col.child(label(cx.t("modals.importExport.collectionsList").replace("{names}", &preview.collection_names.join("、")), 10., p.ink_soft));
        }
        if !preview.environment_names.is_empty() {
            col = col.child(label(format!("{}: {}", cx.t("modals.env.listHeader"), preview.environment_names.join("、")), 10., p.ink_soft));
        }
        if !preview.model_names.is_empty() {
            col = col.child(label(format!("{}: {}", cx.t("core.view.models"), preview.model_names.join("、")), 10., p.ink_soft));
        }
        if !preview.variable_names.is_empty() {
            col = col.child(label(cx.t("modals.importExport.variablesList").replace("{names}", &preview.variable_names.join("、")), 10., p.ink_soft));
        }
        let env_only = preview.format == "postman-env";
        let destination_text = if preview.format == "reqora-zip" {
            "ZIP / 多 workspace 包将按原包内集合名称分别新建集合并合并环境（保留包内文件夹结构）".to_string()
        } else if env_only {
            cx.t("modals.importExport.envOnlyHint")
        } else {
            cx.t("modals.importExport.importDestination").replace("{target}", destination)
        };
        col = col.child(div().rounded(px(6.)).border_1().border_color(p.border).bg(p.surface).px(px(8.)).py(px(5.))
            .child(label(destination_text, 10., p.ink_soft)));
        if !env_only && target_id != NEW_COLLECTION {
            col = col.child(label(cx.t("modals.importExport.overwriteHint"), 9.5, p.ink_faint));
        }
        if !preview.warnings.is_empty() {
            let mut warnings = div().flex().flex_col().gap(px(2.));
            for warning in preview.warnings.iter().take(4) {
                warnings = warnings.child(label(format!("• {warning}"), 10., p.warn));
            }
            if preview.warnings.len() > 4 {
                warnings = warnings.child(label(cx.t("modals.importExport.moreWarnings").replace("{count}", &(preview.warnings.len() - 4).to_string()), 10., p.warn));
            }
            col = col.child(warnings);
        }
        if preview.format != "reqora-zip" && target_id != NEW_COLLECTION && folder_choice == NEW_FOLDER && new_folder.trim().is_empty() {
            confirm_disabled = true;
            col = col.child(div().rounded(px(6.)).bg(p.warn_soft).px(px(8.)).py(px(5.))
                .child(label(cx.t("modals.importExport.folderMissing"), 10., p.warn)));
        }
        if preview.environment_names.is_empty() && preview.request_count == 0 && preview.collection_names.is_empty() {
            col = col.child(div().rounded(px(6.)).bg(p.danger_soft).px(px(8.)).py(px(5.))
                .child(label(cx.t("modals.importExport.importFailed"), 10., p.danger)));
        }
    }
    col = col.child(label(cx.t("modals.importExport.pendingHint"), 9.5, p.ink_faint));
    let mut actions = div().flex().items_center().gap(px(6.));
    actions = actions.child(button(cx, "ie-rechoose", cx.t("modals.importExport.rechooseFile"), || {
        Intent::TransferOp(serde_json::json!({ "op": "pick-import-file" }))
    }));
    actions = actions.child(button(cx, "ie-preview-cancel", cx.t("modals.importExport.cancel"), || {
        Intent::TransferOp(serde_json::json!({ "op": "cancel-import" }))
    }));
    if confirm_disabled {
        actions = actions.child(div().opacity(0.45)
            .child(primary_button(cx, "ie-import-disabled", cx.t("modals.importExport.confirmImport"), || {
                Intent::TransferOp(serde_json::json!({ "op": "noop" }))
            })));
    } else {
        actions = actions.child(primary_button(cx, "ie-import-confirm", cx.t("modals.importExport.confirmImport"), || {
            Intent::TransferOp(serde_json::json!({ "op": "confirm-import" }))
        }));
    }
    col.child(actions)
}

fn message_banner(cx: &Cx<'_>) -> Option<Div> {
    let message = mf(cx, "import.message");
    if message.is_empty() {
        return None;
    }
    let p = palette(cx.mode);
    let ok = mf(cx, "import.messageKind") != "error";
    Some(div().rounded(px(7.)).px(px(10.)).py(px(7.))
        .bg(if ok { p.ok_soft } else { p.danger_soft })
        .child(label(message, 10.5, if ok { p.ok } else { p.danger })))
}

fn import_view(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let (target_id, collection_options) = target_collections(cx);
    let target_name = collection_options.iter().find(|(id, _)| *id == target_id)
        .map(|(_, name)| name.clone()).unwrap_or_else(|| cx.t("modals.importExport.newCollectionOption"));
    let collection_picker = super::widgets::select_box(
        cx,
        target_name,
        ContextMenuTarget::ModalSelect {
            key: "import.targetCollection".into(),
            title: cx.t("modals.importExport.ariaTargetCollection"),
            options: collection_options.clone(),
            current: target_id.clone(),
        },
        380.,
        180.,
    );

    let mut folder_options: Vec<(String, String)> = vec![
        (KEEP_FOLDER.to_string(), cx.t("modals.importExport.folder.keepOption")),
        (ROOT_FOLDER.to_string(), cx.t("modals.importExport.folder.rootOption")),
    ];
    if target_id != NEW_COLLECTION {
        for path in collection_folder_paths(cx, &target_id) {
            folder_options.push((path.clone(), path));
        }
        folder_options.push((NEW_FOLDER.to_string(), cx.t("modals.importExport.folder.newOption")));
    }
    let folder_choice = {
        let value = mf(cx, "import.folderChoice");
        if value.is_empty() || !folder_options.iter().any(|(id, _)| *id == value) {
            KEEP_FOLDER.to_string()
        } else {
            value
        }
    };
    let folder_label = folder_options.iter().find(|(id, _)| *id == folder_choice)
        .map(|(_, label)| label.clone()).unwrap_or_else(|| cx.t("modals.importExport.folder.keepOption"));
    let folder_picker = super::widgets::select_box(
        cx,
        folder_label,
        ContextMenuTarget::ModalSelect {
            key: "import.folderChoice".into(),
            title: cx.t("modals.importExport.ariaTargetFolder"),
            options: folder_options,
            current: folder_choice.clone(),
        },
        380.,
        220.,
    );

    let paste_text = mf(cx, "import.text");
    let mut col = div().flex().flex_col().gap(px(8.)).min_h(px(0.));
    col = col.child(div().flex().items_center().gap(px(8.)).flex_wrap()
        .child(button(cx, "ie-choose-file", if pending_preview(cx).is_some() { cx.t("modals.importExport.rechooseFile") } else { cx.t("modals.importExport.chooseFile") }, || {
            Intent::TransferOp(serde_json::json!({ "op": "pick-import-file" }))
        }))
        .child(button(cx, "ie-choose-zip-multi", "ZIP / 多文件 / 多 workspace 导入", || {
            Intent::TransferOp(serde_json::json!({ "op": "pick-import-file", "multi": true }))
        }))
        .child(label(format!("accept: {}", ACCEPT_LIST.iter().map(|ext| format!(".{ext}")).collect::<Vec<_>>().join(" ")), 9.5, p.ink_faint)));
    col = col.child(import_format_cards(cx));
    let destination = destination_label(cx, &target_id, &collection_options, &folder_choice, &mf(cx, "import.newFolder"));
    if let Some(preview) = pending_preview(cx) {
        let new_folder = mf(cx, "import.newFolder");
        col = col.child(preview_card(cx, &preview, &target_id, &folder_choice, &new_folder, &destination));
    }
    col = col.child(div().flex().items_center().gap(px(8.)).flex_wrap()
        .child(div().w(px(78.)).child(label(cx.t("modals.importExport.importTo"), 10.5, p.ink_soft)))
        .child(div().w(px(220.)).child(collection_picker))
        .child(div().w(px(78.)).child(label(cx.t("modals.importExport.targetFolder"), 10.5, p.ink_soft)))
        .child(div().w(px(260.)).child(folder_picker)));
    if target_id == NEW_COLLECTION {
        col = col.child(div().w(px(320.)).child(modal_field(
            cx, "import.newCollection", &cx.t("modals.importExport.newCollectionNameAria"), &cx.t("modals.importExport.newCollectionNamePlaceholder"), None,
        )));
    }
    if target_id != NEW_COLLECTION && folder_choice == NEW_FOLDER {
        col = col.child(div().w(px(300.)).child(modal_field(
            cx, "import.newFolder", &cx.t("modals.importExport.newFolderAria"), &cx.t("modals.importExport.newFolderPlaceholder"), None,
        )));
    }
    let folder_prefix = target_id != NEW_COLLECTION && folder_choice != KEEP_FOLDER && folder_choice != ROOT_FOLDER;
    if folder_prefix {
        let preserve = mf(cx, "import.preserveSource") != "0";
        col = col.child(clickable(cx,
            div().flex().items_center().gap(px(6.))
                .child(checkbox(preserve, &p))
                .child(label(cx.t("modals.importExport.preserveSource"), 10.5, p.ink_soft)),
            move || Intent::SetModalField("import.preserveSource".into(), if preserve { "0" } else { "1" }.into())));
    }
    let folder_missing = target_id != NEW_COLLECTION && folder_choice == NEW_FOLDER && mf(cx, "import.newFolder").trim().is_empty();
    if folder_missing {
        col = col.child(label(cx.t("modals.importExport.folderMissing"), 10., p.danger));
    }
    col = col.child(label(cx.t("modals.importExport.importDestination").replace("{target}", &destination), 10.5, p.ink_soft));
    col = col.child(div().child(modal_field(cx, "import.text", &cx.t("modals.importExport.pasteLabel"), &cx.t("modals.importExport.pasteLabel"), Some(84.))));
    let paste_empty = paste_text.trim().is_empty();
    let preview_curl = button(cx, "ie-preview-curl", cx.t("modals.importExport.previewCurl"), move || {
        Intent::TransferOp(serde_json::json!({ "op": "preview-paste", "hint": "curl" }))
    });
    let preview_doc = button(cx, "ie-preview-doc", cx.t("modals.importExport.previewCollection"), || {
        Intent::TransferOp(serde_json::json!({ "op": "preview-paste", "hint": "collection" }))
    });
    col = col.child(div().flex().items_center().gap(px(6.)).flex_wrap()
        .when(paste_empty, |el| el.opacity(0.45))
        .child(preview_curl)
        .child(preview_doc));
    if let Some(banner) = message_banner(cx) {
        col = col.child(banner);
    }
    col = col.child(hint_card(format!("{}\n{}", cx.t("modals.importExport.hint1"), cx.t("modals.importExport.hint2")), &p));
    col
}

fn export_view(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut family = EXPORT_FORMAT_GROUPS.iter().copied()
        .find(|family| family.id() == mf(cx, "export.family"))
        .unwrap_or(ExportFamily::Postman);
    if let Some(spec) = transfer::export_format_spec(&mf(cx, "export.format")) {
        family = spec.family;
    }
    let formats = transfer::formats_of_family(family);
    let selected_id = {
        let current = mf(cx, "export.format");
        if formats.iter().any(|spec| spec.id == current) {
            current
        } else {
            formats.first().map(|spec| spec.id.to_string()).unwrap_or_else(|| "postman-v21".into())
        }
    };

    let mut rail = div().w(px(176.)).flex_shrink_0().flex().flex_col().gap(px(3.))
        .child(label(cx.t("modals.importExport.ariaFamilies"), 9.5, p.ink_faint).font_weight(FontWeight::SEMIBOLD));
    for family_item in EXPORT_FORMAT_GROUPS.iter().copied() {
        let active = family_item == family;
        let owned = family_item.id().to_string();
        let row = div().px(px(8.)).py(px(6.)).rounded(px(6.))
            .border_1().border_color(if active { p.selection_border } else { p.surface_muted.alpha(0.) })
            .bg(if active { p.selection_bg } else { p.surface.alpha(0.) })
            .child(label(family_label(cx, family_item), 10.5, if active { p.text_on_selection } else { p.ink_soft })
                .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }));
        rail = rail.child(clickable(cx, row, move || {
            Intent::SetModalField("export.family".into(), owned.clone())
        }));
    }

    let mut cards = div().flex().flex_wrap().gap(px(8.));
    for spec in &formats {
        let selected = spec.id == selected_id;
        let family_id = spec.family.id().to_string();
        let format_id = spec.id.to_string();
        let card = div().w(px(226.)).p(px(10.)).rounded(px(8.))
            .border_1().border_color(if selected { p.selection_border } else { p.border })
            .bg(if selected { p.selection_bg } else { p.surface_muted })
            .flex().flex_col().gap(px(4.))
            .child(div().flex().items_center().gap(px(6.))
                .child(icon(if selected { IconName::CircleCheck } else { IconName::Circle }, 13.,
                    if selected { p.brand[6] } else { p.ink_faint }))
                .child(label(spec.label, 11.5, if selected { p.text_on_selection } else { p.ink }).font_weight(FontWeight::SEMIBOLD))
                .when(spec.encrypted, |el| el.child(icon(IconName::LockKeyhole, 12., p.warn))))
            .child(label(spec.variant, 10., p.ink_soft).font_weight(FontWeight::MEDIUM))
            .child(label(spec.description, 9.5, p.ink_faint))
            .child(raw_mono(spec.file_name, 9.5, p.ink_faint));
        cards = cards.child(clickable(cx, card, move || {
            // Selecting a card also keeps the family rail in sync.
            Intent::SetModalField("export.format".into(), format_id.clone())
        }).id(format!("ie-format-{}", spec.id)));
        let _ = family_id;
    }

    let versions = cx.t("modals.importExport.familyVersions").replace("{count}", &formats.len().to_string());
    let mut col = div().flex().flex_col().gap(px(8.)).flex_1().min_w(px(0.)).min_h(px(0.)).scroll_y();
    col = col.child(div().flex().items_center().gap(px(8.))
        .child(section_title(cx.t("modals.importExport.exportFormats"), &p))
        .child(label(versions, 10., p.ink_faint)));
    col = col.child(cards);
    col = col.child(hint_card(cx.t("modals.importExport.exportHint"), &p));
    col = col.child(div().rounded(px(8.)).border_1().border_color(p.border).bg(p.surface_muted).p(px(10.))
        .flex().flex_col().gap(px(6.))
        .child(label("ZIP / 多 workspace 打包导出", 11., p.ink).font_weight(FontWeight::SEMIBOLD))
        .child(label("将全部集合按各自 Postman v2.1 文件、环境文件及 reqora-pack.json 清单打包为单个 ZIP，自动脱敏密钥，导入时按目录结构还原。", 10., p.ink_faint))
        .child(button(cx, "ie-export-zip-pack", "导出 ZIP 工作区包 (.zip)", || {
            Intent::TransferOp(serde_json::json!({ "op": "export-zip-pack", "includeEnvironments": true }))
        })));
    col = col.child(hint_card(cx.t("modals.importExport.exportScopeHint"), &p));
    col = col.child(div().rounded(px(8.)).border_1().border_color(p.border).bg(p.surface_muted).p(px(10.))
        .flex().flex_col().gap(px(6.))
        .child(label(cx.t("modals.importExport.docEntry.title"), 11., p.ink).font_weight(FontWeight::SEMIBOLD))
        .child(label(cx.t("modals.importExport.docEntry.desc"), 10., p.ink_faint))
        .child(div().flex().items_center().gap(px(6.))
            .child(button(cx, "ie-doc-sections", cx.t("modals.importExport.docEntry.editSections"), || {
                Intent::OpenModal("docs-page".into())
            }))
            .child(button(cx, "ie-doc-publish", cx.t("modals.importExport.docEntry.previewPublish"), || {
                Intent::OpenModal("docs-site".into())
            }))));

    div().flex().gap(px(12.)).flex_1().min_h(px(0.))
        .child(rail)
        .child(div().w(px(1.)).bg(p.border))
        .child(col)
}

pub fn body(cx: &Cx<'_>) -> Div {
    let current = mode(cx);
    let content = if current == "export" { export_view(cx) } else { import_view(cx) };
    div().flex().flex_col().gap(px(8.)).h(px(452.)).min_h(px(0.))
        .child(tab_segment(cx, &current))
        .child(content)
}

fn selected_export_spec(cx: &Cx<'_>) -> &'static ExportFormatSpec {
    let mut family = EXPORT_FORMAT_GROUPS.iter().copied()
        .find(|family| family.id() == mf(cx, "export.family"))
        .unwrap_or(ExportFamily::Postman);
    let current = mf(cx, "export.format");
    if let Some(spec) = transfer::export_format_spec(&current) {
        if spec.family == family {
            return spec;
        }
        // A card click updates only `export.format`; follow it when the rail
        // has not been touched since.
        family = spec.family;
    }
    let formats = transfer::formats_of_family(family);
    formats.first().copied().unwrap_or(&EXPORT_FORMATS[0])
}

/// Export footer: selected label / save-as line, password input for the
/// encrypted docs site, Export primary button. Import mode has no footer.
pub fn footer(cx: &Cx<'_>) -> Option<Div> {
    if mode(cx) != "export" {
        return None;
    }
    let p = palette(cx.mode);
    let spec = selected_export_spec(cx);
    let password = mf(cx, "export.password");
    let needs_password = spec.encrypted;
    let blocked = needs_password && password.trim().is_empty();
    let mut right = div().flex().items_center().gap(px(8.));
    if needs_password {
        right = right.child(div().w(px(190.)).child(modal_field(
            cx, "export.password", &cx.t("modals.importExport.passwordAria"), &cx.t("modals.importExport.passwordPlaceholder"), None,
        )));
    }
    if blocked {
        right = right.child(div().opacity(0.45)
            .child(primary_button(cx, "ie-export-disabled", cx.t("modals.importExport.export"), || {
                Intent::TransferOp(serde_json::json!({ "op": "noop" }))
            })));
    } else {
        right = right.child(primary_button(cx, "ie-export-run", cx.t("modals.importExport.export"), || {
            Intent::TransferOp(serde_json::json!({ "op": "export-run" }))
        }));
    }
    let error = mf(cx, "export.error");
    let mut col = div().flex().flex_col().gap(px(4.)).pt(px(2.));
    col = col.child(div().flex().items_center().gap(px(10.))
        .child(div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(2.))
            .child(label(cx.t("modals.importExport.selected")
                .replace("{label}", spec.label).replace("{variant}", spec.variant), 10.5, p.ink_soft))
            .child(label(cx.t("modals.importExport.saveAs")
                .replace("{fileName}", spec.file_name).replace("{version}", spec.version), 9.5, p.ink_faint)))
        .child(right));
    if !error.is_empty() {
        col = col.child(label(error, 10., p.danger));
    }
    Some(col)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accept_list_covers_all_documented_import_extensions() {
        for ext in ["json", "yaml", "yml", "har", "http", "rest", "hurl", "bru"] {
            assert!(ACCEPT_LIST.contains(&ext), "{ext}");
        }
    }

    #[test]
    fn format_label_keys_exist_in_dictionary() {
        for key in ["postman", "postman-env", "openapi", "insomnia", "har", "curl", "http", "hurl", "httpie", "bruno", "test-assets", "zip-pack", "unknown"] {
            let i18n_key = format!("modals.importExport.format.{}", key.replace("postman-env", "postmanEnv").replace("test-assets", "testAssets").replace("zip-pack", "zipPack"));
            assert!(crate::i18n::has_key(&i18n_key), "{i18n_key}");
            assert!(crate::i18n::has_key(format_label_key(key)), "{key}");
        }
    }
}
