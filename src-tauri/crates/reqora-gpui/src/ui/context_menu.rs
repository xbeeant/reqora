//! Pointer-anchored right-click context menus, mirroring the Web
//! `onContextMenu` inventory (`Sidebar.tsx` tree menu, `RequestTabs.tsx` tab
//! menu). Menus are rendered in a deferred overlay at window coordinates so
//! sibling panes cannot paint over them, stay within window bounds, and close
//! on outside click or Escape.
//!
//! Web has no `onContextMenu` on KV table rows or the response viewer, so
//! those areas intentionally do not invent divergent menus.

use gpui_kit::assets::IconName;
use gpui_kit::prelude::*;
use gpui_kit::StatefulInteractiveElement;
use gpui_kit::TestSupportExt as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{AnyElement, Div, FontWeight, MouseButton, Role, div, px};
use serde_json::{Value, json};

use crate::state::Intent;
use crate::theme::palette;

use super::widgets::on_intents;
use super::Cx;

/// Menu kind, position (window coordinates) and captured payload.
#[derive(Clone, Debug)]
pub enum ContextMenuTarget {
    /// Web `TreeRows.tsx` + `Sidebar.tsx` tree menu for a request row.
    TreeRequest {
        collection_id: String,
        request_id: String,
        request_name: String,
        folder: String,
        folders: Vec<String>,
    },
    /// Web `TreeRows.tsx` + `Sidebar.tsx` tree menu for a folder row.
    TreeFolder {
        collection_id: String,
        path: String,
        folders: Vec<String>,
    },
    /// Web `RequestTabs.tsx` tab menu.
    Tab { tab_id: String, index: usize, total: usize },
    /// Web `EnvironmentPicker` topbar / sidebar dropdown.
    EnvPicker { width: f32, estimated_height: f32 },
    /// Web `ProjectSwitcher` topbar dropdown.
    ProjectPicker { width: f32 },
    /// HTTP method dropdown: standard verbs, common extension verbs and custom entry.
    MethodPicker { current: String },
    /// Web `Sidebar` history kind `<select>`.
    HistoryKindPicker { current: String },
    /// Generic request-editor `<select>` bound to a draft field.
    DraftSelect { field: String, title: String, options: Vec<(String, String)>, current: String },
    /// Generic modal `<select>` bound to a modal field.
    ModalSelect { key: String, title: String, options: Vec<(String, String)>, current: String },
    /// Structured row `<select>` (assertion source/op, form-data field type)
    /// bound to `SetRowField(target, row_id, field, value)`.
    RowSelect {
        target: String,
        row_id: String,
        field: String,
        title: String,
        options: Vec<(String, String)>,
        current: String,
    },
    /// Script editor library dropdown: inserts the chosen snippet at the caret.
    ScriptLibraryPicker {
        phase: String,
        caret: Option<usize>,
    },
}

#[derive(Clone, Debug)]
pub struct ContextMenu {
    pub target: ContextMenuTarget,
    pub x: f32,
    pub y: f32,
    /// Keyboard highlight over actionable rows (Web listbox active option).
    pub highlight: Option<usize>,
}

impl ContextMenu {
    /// Keep the popup inside the window (Web clamps with 8px margins).
    pub fn clamp(&mut self, width: f32, height: f32) {
        let (menu_w, menu_h) = match &self.target {
            ContextMenuTarget::Tab { .. } => (190., 190.),
            ContextMenuTarget::EnvPicker { width, estimated_height, .. } => (*width, *estimated_height),
            ContextMenuTarget::ProjectPicker { width, .. } => (*width, 320.),
            ContextMenuTarget::MethodPicker { .. } => (150., 360.),
            ContextMenuTarget::HistoryKindPicker { .. } => (140., 200.),
            ContextMenuTarget::DraftSelect { options, .. }
            | ContextMenuTarget::ModalSelect { options, .. }
            | ContextMenuTarget::RowSelect { options, .. } => {
                (190., 40. + options.len() as f32 * 28.)
            }
            _ => (210., 320.),
        };
        self.x = self.x.clamp(8., (width - menu_w - 8.).max(8.));
        self.y = self.y.clamp(8., (height - menu_h - 8.).max(8.));
    }
}

/// Build the exact list of Intents a context menu item dispatches. Exposed for
/// tests so behavior is verified without a live GPUI window.
pub fn menu_item_intents(target: &ContextMenuTarget, item: &str) -> Vec<Intent> {
    match (target, item) {
        (ContextMenuTarget::TreeRequest { request_id, request_name, .. }, "rename") => vec![
            Intent::OpenModal("request-rename".into()),
            Intent::SetModalField("request.ctx.id".into(), request_id.clone()),
            Intent::SetModalField("request.ctx.name".into(), request_name.clone()),
        ],
        (ContextMenuTarget::TreeRequest { request_id, .. }, "duplicate") => vec![
            Intent::CollectionOp(json!({ "op": "duplicate-request", "id": request_id })),
        ],
        (ContextMenuTarget::TreeRequest { request_id, .. }, "delete") => vec![
            Intent::CollectionOp(json!({ "op": "delete-request", "id": request_id })),
        ],
        (ContextMenuTarget::TreeRequest { collection_id, request_id, folder, .. }, target_folder) => {
            let current = folder.as_str();
            let next = if target_folder == "root" { "" } else { target_folder };
            if next == current {
                vec![]
            } else {
                vec![Intent::CollectionOp(json!({
                    "op": "move-request-folder",
                    "collectionId": collection_id,
                    "requestId": request_id,
                    "folder": next,
                }))]
            }
        }
        (ContextMenuTarget::TreeFolder { collection_id, path, .. }, "rename") => {
            let leaf = path.rsplit('/').next().unwrap_or(path).to_string();
            vec![
                Intent::SetModalField("folder.ctx.collectionId".into(), collection_id.clone()),
                Intent::SetModalField("folder.ctx.path".into(), path.clone()),
                Intent::SetModalField("folder.rename.name".into(), leaf),
                Intent::OpenModal("folder-rename".into()),
            ]
        }
        (ContextMenuTarget::TreeFolder { collection_id, path, .. }, "new-subfolder") => vec![
            Intent::SetModalField("collection.folder.id".into(), collection_id.clone()),
            Intent::SetModalField("collection.folder.parent".into(), path.clone()),
            Intent::SetModalField("collection.folder.name".into(), "".into()),
            Intent::OpenModal("collection-folder-create".into()),
        ],
        (ContextMenuTarget::TreeFolder { collection_id, path, .. }, "configure") => vec![
            Intent::SetModalField("folder.ctx.collectionId".into(), collection_id.clone()),
            Intent::SetModalField("folder.ctx.path".into(), path.clone()),
            Intent::OpenModal("folder-config".into()),
        ],
        (ContextMenuTarget::TreeFolder { collection_id, path, .. }, "delete") => vec![
            Intent::SetModalField("folder.ctx.collectionId".into(), collection_id.clone()),
            Intent::SetModalField("folder.ctx.path".into(), path.clone()),
            Intent::OpenModal("confirm-delete-folder".into()),
        ],
        (ContextMenuTarget::TreeFolder { collection_id, path, .. }, target_folder) => {
            let next = if target_folder == "root" { "" } else { target_folder };
            let parent = path.rsplit_once('/').map(|(parent, _)| parent).unwrap_or("");
            if next == parent || next == path.as_str() || next.starts_with(&format!("{path}/")) {
                vec![]
            } else {
                vec![Intent::CollectionOp(json!({
                    "op": "move-folder",
                    "collectionId": collection_id,
                    "from": path,
                    "to": next,
                }))]
            }
        }
        (ContextMenuTarget::Tab { tab_id, index, total }, item) => match item {
            "close" => vec![Intent::CloseTab(tab_id.clone())],
            "close-others" => {
                let mut list = vec![Intent::CloseOtherTabs(tab_id.clone())];
                if *total <= 1 { list.clear(); }
                list
            }
            "close-left" => {
                if *index > 0 { vec![Intent::CloseTabsWhere("left".into(), *index)] } else { vec![] }
            }
            "close-right" => {
                if *index + 1 < *total { vec![Intent::CloseTabsWhere("right".into(), *index)] } else { vec![] }
            }
            "close-all" => vec![Intent::CloseAllTabs],
            _ => vec![],
        },
        (ContextMenuTarget::EnvPicker { .. }, _)
        | (ContextMenuTarget::ProjectPicker { .. }, _)
        | (ContextMenuTarget::MethodPicker { .. }, _)
        | (ContextMenuTarget::HistoryKindPicker { .. }, _)
        | (ContextMenuTarget::DraftSelect { .. }, _)
        | (ContextMenuTarget::ModalSelect { .. }, _)
        | (ContextMenuTarget::RowSelect { .. }, _)
        | (ContextMenuTarget::ScriptLibraryPicker { .. }, _) => {
            // Picker rows dispatch their Intents directly in `*_picker_items`.
            vec![]
        }
    }
}

/// Click handler for a menu row: dismiss the overlay in the same event turn
/// as the row action so a mouse selection commits even though the panel is
/// unmounted on the next render. Keyboard Enter already dispatches the same
/// `CloseContextMenu` + action pair.
fn close_then_intents(intents: &[Intent]) -> Vec<Intent> {
    let mut all = Vec::with_capacity(intents.len() + 1);
    all.push(Intent::CloseContextMenu);
    all.extend(intents.iter().cloned());
    all
}

fn item_click(cx: &Cx<'_>, intents: Vec<Intent>) -> Option<super::widgets::ClickFn> {
    on_intents(cx, move || close_then_intents(&intents))
}

fn item(
    cx: &Cx<'_>,
    label: impl Into<String>,
    icon_name: Option<IconName>,
    enabled: bool,
    intents: Vec<Intent>,
) -> Div {
    item_with_check(cx, label, icon_name, enabled, false, intents)
}

/// Web `Sidebar.tsx:1264,1275` marks the current folder with a ✓ check.
fn item_with_check(
    cx: &Cx<'_>,
    label: impl Into<String>,
    icon_name: Option<IconName>,
    enabled: bool,
    checked: bool,
    intents: Vec<Intent>,
) -> Div {
    let p = palette(cx.mode);
    let label: String = label.into();
    let hover_bg = p.surface_hover;
    let mut row = div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(10.))
        .py(px(5.))
        .rounded(px(5.))
        .text_size(px(12.))
        .text_color(if enabled { p.ink } else { p.ink_faint })
        .when(enabled, move |el| el.hover(move |style| style.bg(hover_bg)));
    if let Some(name) = icon_name {
        row = row.child(super::widgets::icon(name, 12., p.ink_faint));
    }
    row = row.child(div().flex_1().min_w(px(0.))
        .id(format!("reqora-menu-item:{label}"))
        .test_support()
        .role(Role::MenuItem)
        .aria_label(label.clone())
        .child(label));
    if checked {
        row = row.child(super::widgets::icon(IconName::Check, 12., p.brand[6]));
    }
    if enabled {
        super::widgets::apply_click(row, item_click(cx, intents))
    } else {
        row
    }
}

fn separator(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    div().my(px(4.)).h(px(1.)).bg(p.border)
}

fn section_label(cx: &Cx<'_>, text: String) -> Div {
    let p = palette(cx.mode);
    div().px(px(10.)).py(px(4.))
        .child(super::widgets::raw_text(text, 10., p.ink_faint, FontWeight::SEMIBOLD))
}

/// Ordered tree-menu item keys (action rows first, then move targets).
/// Shared by rendering and tests so the UI and dispatched intents cannot drift.
pub fn tree_menu_keys(target: &ContextMenuTarget) -> Vec<String> {
    match target {
        ContextMenuTarget::TreeRequest { folders, .. } => {
            let mut keys = vec!["rename".into(), "duplicate".into(), "delete".into(), "root".into()];
            keys.extend(folders.iter().cloned());
            keys
        }
        ContextMenuTarget::TreeFolder { path, folders, .. } => {
            let mut keys = vec![
                "rename".into(),
                "configure".into(),
                "new-subfolder".into(),
                "delete".into(),
                "root".into(),
            ];
            for folder in folders {
                if folder != path && !folder.starts_with(&format!("{path}/")) {
                    keys.push(folder.clone());
                }
            }
            keys
        }
        _ => Vec::new(),
    }
}

fn tree_menu_label(cx: &Cx<'_>, target: &ContextMenuTarget, key: &str) -> String {
    let t = |k: &str| cx.t(k);
    match key {
        "rename" => match target {
            ContextMenuTarget::TreeRequest { .. } => t("shell.renameApi"),
            _ => t("shell.renameFolder"),
        },
        "duplicate" => t("shell.duplicateApi"),
        "configure" => "鉴权 / 变量 / 脚本".to_string(),
        "delete" => match target {
            ContextMenuTarget::TreeRequest { .. } => t("shell.deleteRequest"),
            _ => t("shell.deleteFolder"),
        },
        "new-subfolder" => t("shell.newSubfolder"),
        "root" => t("shell.rootFolder"),
        path => path.to_string(),
    }
}

/// Web `Sidebar.tsx:1272,1285` puts a ✓ on the current folder.
fn tree_menu_checked(target: &ContextMenuTarget, key: &str) -> bool {
    let current = match target {
        ContextMenuTarget::TreeRequest { folder, .. } => folder.as_str(),
        ContextMenuTarget::TreeFolder { path, .. } => path.rsplit_once('/').map(|(p, _)| p).unwrap_or(""),
        _ => return false,
    };
    (key == "root" && current.is_empty()) || current == key
}

fn with_highlight(row: Div, highlighted: bool, p: &crate::theme::Palette) -> Div {
    if highlighted { row.bg(p.selection_bg) } else { row }
}

fn tree_menu_items(cx: &Cx<'_>, target: &ContextMenuTarget, highlight: Option<usize>) -> Vec<Div> {
    let t = |key: &str| cx.t(key);
    let p = palette(cx.mode);
    let keys = tree_menu_keys(target);
    if keys.is_empty() { return Vec::new(); }
    let heading_key = match target {
        ContextMenuTarget::TreeRequest { .. } => "shell.moveApiTo",
        ContextMenuTarget::TreeFolder { .. } => "shell.moveFolderTo",
        _ => return Vec::new(),
    };
    let mut items = Vec::new();
    for (item_index, key) in keys.iter().take(3).enumerate() {
        let icon = match key.as_str() {
            "rename" => IconName::Pencil,
            "duplicate" => IconName::Copy,
            "delete" => IconName::Trash,
            _ => IconName::FolderPlus,
        };
        items.push(with_highlight(
            item(cx, tree_menu_label(cx, target, key), Some(icon), true,
                menu_item_intents(target, key)),
            highlight == Some(item_index), &p,
        ));
    }
    let move_targets = &keys[3..];
    items.push(separator(cx));
    items.push(section_label(cx, t(heading_key)));
    for (offset, key) in move_targets.iter().enumerate() {
        let icon = match key.as_str() {
            "root" => IconName::Folder,
            _ => IconName::FolderOpen,
        };
        items.push(with_highlight(
            item_with_check(cx, tree_menu_label(cx, target, key), Some(icon), true,
                tree_menu_checked(target, key), menu_item_intents(target, key)),
            highlight == Some(3 + offset), &p,
        ));
    }
    if move_targets.len() <= 1 {
        items.push(section_label(cx, t("shell.noOtherFolders")));
    }
    items
}

fn tab_menu_items(cx: &Cx<'_>, target: &ContextMenuTarget, highlight: Option<usize>) -> Vec<Div> {
    let t = |key: &str| cx.t(key);
    let p = palette(cx.mode);
    let (index, total) = match target {
        ContextMenuTarget::Tab { index, total, .. } => (*index, *total),
        _ => return Vec::new(),
    };
    let rows = [
        (0, item(cx, t("request.tabs.menu.close"), Some(IconName::X), true, menu_item_intents(target, "close"))),
        (1, item(cx, t("request.tabs.menu.closeOthers"), Some(IconName::X), total > 1, menu_item_intents(target, "close-others"))),
        (2, item(cx, t("request.tabs.menu.closeLeft"), Some(IconName::ChevronLeft), index > 0, menu_item_intents(target, "close-left"))),
        (3, item(cx, t("request.tabs.menu.closeRight"), Some(IconName::ChevronRight), index + 1 < total, menu_item_intents(target, "close-right"))),
        (5, item(cx, t("request.tabs.menu.closeAll"), Some(IconName::CircleX), true, menu_item_intents(target, "close-all"))),
    ];
    let mut items = Vec::new();
    for (row_index, row) in rows {
        if row_index == 4 { items.push(separator(cx)); }
        items.push(with_highlight(row, highlight == Some(row_index), &p));
    }
    items
}

/// Web `EnvironmentPicker` and `ProjectSwitcher` dropdown rows rendered inside
/// the same deferred overlay so topbar / sidebar panes cannot clip them.
fn env_picker_items(cx: &Cx<'_>, _target: &ContextMenuTarget, highlight: Option<usize>) -> Vec<Div> {
    let t = |key: &str| cx.t(key);
    let p = palette(cx.mode);
    let active_id = cx.snap.snapshot.get("activeEnvironmentId").and_then(Value::as_str).unwrap_or("");
    let envs = cx.snap.snapshot.get("environments").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut rows = vec![div().px(px(8.)).py(px(3.)).text_size(px(10.))
        .font_weight(FontWeight::BOLD).text_color(p.ink_faint)
        .child(t("shell.envPicker.switch"))];
    let mut index = 0usize;
    let mut next_index = || { let i = index; index += 1; i };
    let no_env_active = active_id.is_empty() || active_id == "null";
    let i = next_index();
    rows.push(picker_item(cx, t("shell.noEnv"), Some(IconName::Globe), no_env_active,
        highlight == Some(i), vec![Intent::ChangeEnvironment(String::new())]));
    for env in &envs {
        let id = env.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = env.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
        let count = env.get("variables").and_then(Value::as_array)
            .map(|vars| vars.iter().filter(|v| v.get("key").and_then(Value::as_str).is_some_and(|k| !k.trim().is_empty())).count())
            .unwrap_or(0);
        let label = if count > 0 {
            t("shell.envPicker.variableCount").replace("{count}", &count.to_string())
        } else {
            name.clone()
        };
        let action_name = name;
        let selected = !no_env_active && id == active_id;
        let i = next_index();
        rows.push(picker_item(cx, format!("{action_name}  ·  {label}"), Some(IconName::Globe), selected,
            highlight == Some(i), vec![Intent::ChangeEnvironment(id)]));
    }
    rows.push(separator(cx));
    let i = next_index();
    rows.push(picker_item(cx, t("modals.env.newEnv"), Some(IconName::Plus), false,
        highlight == Some(i), vec![
        Intent::EnvOp(json!({ "op": "create", "name": "" })),
        Intent::OpenModal("environment".into()),
    ]));
    let i = next_index();
    rows.push(picker_item(cx, t("shell.envPicker.manage"), Some(IconName::Settings2), false,
        highlight == Some(i), vec![Intent::OpenModal("environment".into())]));
    rows
}

fn project_picker_items(cx: &Cx<'_>, _target: &ContextMenuTarget, highlight: Option<usize>) -> Vec<Div> {
    let t = |key: &str| cx.t(key);
    let p = palette(cx.mode);
    let projects = &cx.snap.projects;
    let active_id = cx.snap.project.get("id").and_then(Value::as_str).unwrap_or("");
    let mut rows = vec![div().px(px(8.)).py(px(3.)).flex().items_center().justify_between()
        .text_size(px(10.)).text_color(p.ink_faint)
        .child(div().font_weight(FontWeight::BOLD).text_color(p.ink).child(t("shell.projects")))
        .child(format!("{} · {}", projects.len(), t("shell.projectCount").replace("{count}", &projects.len().to_string())))];
    let mut index = 0usize;
    let mut next_index = || { let i = index; index += 1; i };
    for project in projects {
        let id = project.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = project.get("name").and_then(Value::as_str)
            .or_else(|| project.get("title").and_then(Value::as_str))
            .unwrap_or_default().to_string();
        let selected = !active_id.is_empty() && id == active_id;
        let i = next_index();
        rows.push(picker_item(cx, name, None, selected, highlight == Some(i),
            vec![Intent::ChangeProject(id)]));
    }
    rows.push(separator(cx));
    let i = next_index();
    rows.push(picker_item(cx, t("shell.createProject"), Some(IconName::Plus), false, highlight == Some(i),
        vec![Intent::OpenModal("project-switcher".into())]));
    let i = next_index();
    rows.push(picker_item(cx, t("shell.settings"), Some(IconName::Settings2), false, highlight == Some(i),
        vec![Intent::OpenModal("settings".into())]));
    rows
}

/// Standard methods first (preserving the Web order), then common extension methods.
const HTTP_METHODS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
const EXTRA_HTTP_METHODS: [&str; 6] = ["PROPFIND", "MKCOL", "REPORT", "TRACE", "CONNECT", "MERGE"];

fn method_picker_items(cx: &Cx<'_>, target: &ContextMenuTarget, highlight: Option<usize>) -> Vec<Div> {
    let ContextMenuTarget::MethodPicker { current } = target else {
        return Vec::new();
    };
    let custom_index = HTTP_METHODS.len() + EXTRA_HTTP_METHODS.len();
    let mut rows: Vec<Div> = HTTP_METHODS.iter().chain(EXTRA_HTTP_METHODS.iter()).enumerate().map(|(index, method)| {
        picker_item(cx, (*method).to_string(), None, method == current, highlight == Some(index),
            vec![Intent::SetDraftField("method".into(), (*method).to_string())])
    }).collect();
    let custom_label = if !HTTP_METHODS.contains(&current.as_str()) && !EXTRA_HTTP_METHODS.contains(&current.as_str()) && !current.is_empty() {
        format!("自定义：{current}")
    } else {
        "自定义方法…".to_string()
    };
    rows.push(picker_item(cx, custom_label, None, false, highlight == Some(custom_index),
        vec![Intent::OpenModal("custom-method".into())]));
    rows
}

/// Web `Sidebar.tsx:1102-1114` history kind `<select>` — 5 options.
const HISTORY_KINDS: [(&str, &str); 5] = [
    ("all", "shell.history.allKinds"),
    ("api", "shell.history.kindApi"),
    ("case", "shell.history.kindCase"),
    ("scenario", "shell.history.kindScenario"),
    ("benchmark", "shell.history.kindBenchmark"),
];

fn history_kind_picker_items(cx: &Cx<'_>, target: &ContextMenuTarget, highlight: Option<usize>) -> Vec<Div> {
    let ContextMenuTarget::HistoryKindPicker { current } = target else {
        return Vec::new();
    };
    HISTORY_KINDS.iter().enumerate().map(|(index, (kind, key))| {
        picker_item(cx, cx.t(key), None, *kind == current.as_str(), highlight == Some(index),
            vec![Intent::SetHistoryKind((*kind).to_string())])
    }).collect()
}

/// Background paints for a picker row: current/keyboard-highlighted rows use
/// the low-saturation `selection_bg`; pointer hover uses the lighter
/// `surface_hover` so hover never overwhelms the current option.
pub fn picker_row_paints(selected: bool, highlighted: bool, p: &crate::theme::Palette) -> (Option<gpui_kit::Rgba>, Option<gpui_kit::Rgba>) {
    let base = (selected || highlighted).then_some(p.selection_bg);
    let hover = Some(if selected || highlighted { p.selection_bg_hover } else { p.surface_hover });
    (base, hover)
}

fn script_library_picker_items(cx: &Cx<'_>, target: &ContextMenuTarget, highlight: Option<usize>) -> Vec<Div> {
    let p = palette(cx.mode);
    let ContextMenuTarget::ScriptLibraryPicker { phase, caret } = target else {
        return Vec::new();
    };
    let rows = cx
        .snap
        .snapshot
        .get("scriptLibrary")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut items = vec![div().px(px(8.)).py(px(3.)).text_size(px(10.))
        .font_weight(FontWeight::BOLD).text_color(p.ink_faint)
        .child(cx.t("testing.script.library"))];
    for (index, row) in rows.iter().enumerate() {
        let id = row.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = row.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let phase = phase.clone();
        let caret = *caret;
        items.push(picker_item(
            cx,
            name,
            Some(IconName::BookMarked),
            false,
            highlight == Some(index),
            vec![Intent::EditorOp(json!({
                "op": "script-library-insert",
                "phase": phase,
                "id": id,
                "caret": caret,
            }))],
        ));
    }
    items
}

fn picker_item(
    cx: &Cx<'_>,
    label: impl Into<String>,
    icon_name: Option<IconName>,
    selected: bool,
    highlighted: bool,
    intents: Vec<Intent>,
) -> Div {
    let p = palette(cx.mode);
    let label: String = label.into();
    let (base_bg, hover_bg) = picker_row_paints(selected, highlighted, &p);
    let row = div()
        .w_full().flex().items_center().gap(px(8.))
        .px(px(8.)).py(px(6.)).rounded(px(6.))
        .text_size(px(11.))
        .text_color(if selected { p.text_on_selection } else { p.ink })
        .when_some(base_bg, |el, bg| el.bg(bg))
        .when_some(hover_bg, |el, bg| el.hover(move |style| style.bg(bg)));
    let mut row = row;
    if let Some(name) = icon_name {
        row = row.child(super::widgets::icon(name, 12., p.ink_faint));
    }
    row = row.child(div().flex_1().min_w(px(0.))
        .id(format!("reqora-menu-item:{label}"))
        .test_support()
        .role(Role::MenuItem)
        .aria_label(label.clone())
        .child(label));
    if selected {
        row = row.child(super::widgets::icon(IconName::Check, 12., p.brand[6]));
    }
    super::widgets::apply_click(row, item_click(cx, intents))
}

fn option_picker_items(
    cx: &Cx<'_>,
    title: &str,
    options: &[(String, String)],
    current: &str,
    highlight: Option<usize>,
    make_intents: impl Fn(&str) -> Vec<Intent>,
) -> Vec<Div> {
    let p = palette(cx.mode);
    let mut rows = vec![div().px(px(8.)).py(px(3.)).text_size(px(10.))
        .font_weight(FontWeight::BOLD).text_color(p.ink_faint)
        .child(title.to_string())];
    for (index, (value, label)) in options.iter().enumerate() {
        rows.push(picker_item(cx, label.clone(), None, value == current, highlight == Some(index),
            make_intents(value)));
    }
    rows
}

/// Number of keyboard-selectable rows in a picker dropdown.
pub fn picker_action_count(snap: &crate::workspace::WorkspaceSnapshot, target: &ContextMenuTarget) -> usize {
    match target {
        ContextMenuTarget::EnvPicker { .. } => {
            let envs = snap.snapshot.get("environments").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
            1 + envs + 2
        }
        ContextMenuTarget::ProjectPicker { .. } => snap.projects.len() + 2,
        ContextMenuTarget::MethodPicker { .. } => HTTP_METHODS.len() + EXTRA_HTTP_METHODS.len() + 1,
        ContextMenuTarget::HistoryKindPicker { .. } => HISTORY_KINDS.len(),
        ContextMenuTarget::DraftSelect { options, .. }
        | ContextMenuTarget::ModalSelect { options, .. }
        | ContextMenuTarget::RowSelect { options, .. } => options.len(),
        ContextMenuTarget::ScriptLibraryPicker { .. } => snap
            .snapshot
            .get("scriptLibrary")
            .and_then(Value::as_array)
            .map(Vec::len)
            .unwrap_or(0),
        ContextMenuTarget::TreeRequest { .. } | ContextMenuTarget::TreeFolder { .. } => {
            tree_menu_keys(target).len()
        }
        ContextMenuTarget::Tab { .. } => 5,
    }
}

/// Initial keyboard row for a picker. Opening a select-like control must make
/// Enter activate the current value (or the first actionable row), while
/// destructive tree/tab context menus retain the safer no-implicit-action state.
pub fn initial_highlight(
    snap: &crate::workspace::WorkspaceSnapshot,
    target: &ContextMenuTarget,
) -> Option<usize> {
    let count = picker_action_count(snap, target);
    if count == 0 {
        return None;
    }
    match target {
        ContextMenuTarget::EnvPicker { .. } => {
            let active = snap.snapshot.get("activeEnvironmentId").and_then(Value::as_str);
            let index = snap.snapshot.get("environments").and_then(Value::as_array)
                .and_then(|rows| rows.iter().position(|row| row.get("id").and_then(Value::as_str) == active))
                .map(|index| index + 1)
                .unwrap_or(0);
            Some(index.min(count - 1))
        }
        ContextMenuTarget::ProjectPicker { .. } => {
            let active = snap.project.get("id").and_then(Value::as_str)
                .or_else(|| snap.snapshot.get("projectId").and_then(Value::as_str));
            Some(snap.projects.iter()
                .position(|row| row.get("id").and_then(Value::as_str) == active)
                .unwrap_or(0)
                .min(count - 1))
        }
        ContextMenuTarget::MethodPicker { current } => Some(
            HTTP_METHODS.iter().chain(EXTRA_HTTP_METHODS.iter()).position(|method| method == current)
                .unwrap_or(HTTP_METHODS.len() + EXTRA_HTTP_METHODS.len())
        ),
        ContextMenuTarget::HistoryKindPicker { current } => Some(
            HISTORY_KINDS.iter().position(|(kind, _)| kind == current).unwrap_or(0)
        ),
        ContextMenuTarget::DraftSelect { options, current, .. }
        | ContextMenuTarget::ModalSelect { options, current, .. }
        | ContextMenuTarget::RowSelect { options, current, .. } => Some(
            options.iter().position(|(value, _)| value == current).unwrap_or(0)
        ),
        ContextMenuTarget::ScriptLibraryPicker { .. } => Some(0),
        ContextMenuTarget::TreeRequest { .. }
        | ContextMenuTarget::TreeFolder { .. }
        | ContextMenuTarget::Tab { .. } => None,
    }
            .filter(|index| *index < count)
}

/// Intents dispatched by activating a picker row with the keyboard (Enter).
pub fn picker_intents(snap: &crate::workspace::WorkspaceSnapshot, target: &ContextMenuTarget, index: usize) -> Vec<Intent> {
    match target {
        ContextMenuTarget::EnvPicker { .. } => {
            let envs = snap.snapshot.get("environments").and_then(Value::as_array).cloned().unwrap_or_default();
            if index == 0 {
                vec![Intent::ChangeEnvironment(String::new())]
            } else if index <= envs.len() {
                let id = envs[index - 1].get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                vec![Intent::ChangeEnvironment(id)]
            } else if index == envs.len() + 1 {
                vec![
                    Intent::EnvOp(json!({ "op": "create", "name": "" })),
                    Intent::OpenModal("environment".into()),
                ]
            } else if index == envs.len() + 2 {
                vec![Intent::OpenModal("environment".into())]
            } else {
                vec![]
            }
        }
        ContextMenuTarget::ProjectPicker { .. } => {
            if index < snap.projects.len() {
                let id = snap.projects[index].get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                vec![Intent::ChangeProject(id)]
            } else if index == snap.projects.len() {
                vec![Intent::OpenModal("project-switcher".into())]
            } else if index == snap.projects.len() + 1 {
                vec![Intent::OpenModal("settings".into())]
            } else {
                vec![]
            }
        }
        ContextMenuTarget::MethodPicker { .. } => {
            if let Some(method) = HTTP_METHODS.iter().chain(EXTRA_HTTP_METHODS.iter()).nth(index) {
                vec![Intent::SetDraftField("method".into(), (*method).to_string())]
            } else if index == HTTP_METHODS.len() + EXTRA_HTTP_METHODS.len() {
                vec![Intent::OpenModal("custom-method".into())]
            } else {
                vec![]
            }
        },
        ContextMenuTarget::HistoryKindPicker { .. } => HISTORY_KINDS.get(index)
            .map(|(kind, _)| vec![Intent::SetHistoryKind((*kind).to_string())])
            .unwrap_or_default(),
        ContextMenuTarget::DraftSelect { field, options, .. } => options.get(index)
            .map(|(value, _)| vec![Intent::SetDraftField(field.clone(), value.clone())])
            .unwrap_or_default(),
        ContextMenuTarget::ModalSelect { key, options, .. } => options.get(index)
            .map(|(value, _)| vec![Intent::SetModalField(key.clone(), value.clone())])
            .unwrap_or_default(),
        ContextMenuTarget::RowSelect { target, row_id, field, options, .. } => options.get(index)
            .map(|(value, _)| vec![Intent::SetRowField(target.clone(), row_id.clone(), field.clone(), value.clone())])
            .unwrap_or_default(),
        ContextMenuTarget::ScriptLibraryPicker { phase, caret } => snap
            .snapshot
            .get("scriptLibrary")
            .and_then(Value::as_array)
            .and_then(|rows| rows.get(index))
            .and_then(|row| row.get("id").and_then(Value::as_str))
            .map(|id| vec![Intent::EditorOp(json!({
                "op": "script-library-insert",
                "phase": phase,
                "id": id,
                "caret": caret,
            }))])
            .unwrap_or_default(),
        ContextMenuTarget::TreeRequest { .. } | ContextMenuTarget::TreeFolder { .. } => {
            tree_menu_keys(target)
                .get(index)
                .map(|key| menu_item_intents(target, key))
                .unwrap_or_default()
        }
        ContextMenuTarget::Tab { .. } => [
            "close", "close-others", "close-left", "close-right", "close-all",
        ]
        .get(index)
        .map(|item| menu_item_intents(target, item))
        .unwrap_or_default(),
    }
}

/// Render the active context menu as a deferred window-level overlay. A full
/// transparent backdrop catches outside clicks (including right-clicks), while
/// the menu itself paints above all sibling panes.
///
/// `scroll_handle` must outlive a single render (the caller keeps it on the
/// view and resets it when the menu target changes). Creating a fresh
/// `ScrollHandle` here reset the menu scroll offset to zero on every frame,
/// including the re-render triggered by the wheel event itself, so long menus
/// could not scroll.
pub fn overlay(
    cx: &Cx<'_>,
    menu: Option<&ContextMenu>,
    scroll_handle: &gpui_kit::ScrollHandle,
) -> Option<AnyElement> {
    let menu = menu?;
    let p = palette(cx.mode);
    let backdrop = div().occlude().absolute().inset_0()
        .on_mouse_down(MouseButton::Left, {
            let dispatch = cx.dispatch.clone();
            move |_, _, _| { if let Some(d) = &dispatch { d(Intent::CloseContextMenu); } }
        })
        .on_mouse_down(MouseButton::Right, {
            let dispatch = cx.dispatch.clone();
            move |_, _, _| { if let Some(d) = &dispatch { d(Intent::CloseContextMenu); } }
        });
    let width = match &menu.target {
        ContextMenuTarget::Tab { .. } => 190.,
        ContextMenuTarget::EnvPicker { width, .. } | ContextMenuTarget::ProjectPicker { width, .. } => *width,
        ContextMenuTarget::MethodPicker { .. } => 150.,
        ContextMenuTarget::HistoryKindPicker { .. } => 140.,
        ContextMenuTarget::DraftSelect { .. }
        | ContextMenuTarget::ModalSelect { .. }
        | ContextMenuTarget::RowSelect { .. }
        | ContextMenuTarget::ScriptLibraryPicker { .. } => 190.,
        _ => 210.,
    };
    let mut items = div().flex().flex_col();
    for row in match &menu.target {
        ContextMenuTarget::TreeRequest { .. } | ContextMenuTarget::TreeFolder { .. } => {
            tree_menu_items(cx, &menu.target, menu.highlight)
        }
        ContextMenuTarget::Tab { .. } => tab_menu_items(cx, &menu.target, menu.highlight),
        ContextMenuTarget::EnvPicker { .. } => env_picker_items(cx, &menu.target, menu.highlight),
        ContextMenuTarget::ProjectPicker { .. } => project_picker_items(cx, &menu.target, menu.highlight),
        ContextMenuTarget::MethodPicker { .. } => method_picker_items(cx, &menu.target, menu.highlight),
        ContextMenuTarget::HistoryKindPicker { .. } => history_kind_picker_items(cx, &menu.target, menu.highlight),
        ContextMenuTarget::DraftSelect { field, title, options, current } => option_picker_items(
            cx, title, options, current, menu.highlight,
            |value| vec![Intent::SetDraftField(field.clone(), value.to_string())],
        ),
        ContextMenuTarget::ModalSelect { key, title, options, current } => option_picker_items(
            cx, title, options, current, menu.highlight,
            |value| vec![Intent::SetModalField(key.clone(), value.to_string())],
        ),
        ContextMenuTarget::RowSelect { target, row_id, field, title, options, current } => option_picker_items(
            cx, title, options, current, menu.highlight,
            |value| vec![Intent::SetRowField(target.clone(), row_id.clone(), field.clone(), value.to_string())],
        ),
        ContextMenuTarget::ScriptLibraryPicker { .. } => script_library_picker_items(cx, &menu.target, menu.highlight),
    } {
        items = items.child(row);
    }
    // `.occlude()` keeps the full-window backdrop from also receiving presses
    // that land on a menu row; otherwise every row click would dismiss the
    // overlay on mouse-down before the row's click (mouse-up) could commit.
    // Scroll long folder lists instead of clipping past max_h (Web `max-h-64 overflow-y-auto`).
    let panel = div().occlude().absolute().left(px(menu.x)).top(px(menu.y)).w(px(width))
        .id("tree-context-menu")
        .role(gpui_kit::Role::Menu)
        .aria_label("上下文菜单")
        .min_h(px(28.)).max_h(px(320.))
        .flex_col().overflow_y_scroll()
        .track_scroll(scroll_handle)
        .vertical_scrollbar(scroll_handle)
        .test_support()
        .rounded(px(6.)).border_1().border_color(p.border).bg(p.surface)
        .shadow(super::widgets::modal_shadow_styles(cx.mode))
        .py(px(4.))
        .child(items.flex_none());
    Some(gpui_kit::deferred(
        div().absolute().inset_0().child(backdrop).child(panel),
    ).into_any_element())
}

/// Helper used by `AppView::render` to attach a context-menu trigger to a row.
pub fn dispatch_open(
    dispatch: &Option<std::sync::Arc<dyn Fn(Intent) + Send + Sync>>,
    target: ContextMenuTarget,
    position: gpui_kit::Point<gpui_kit::Pixels>,
) {
    if let Some(d) = dispatch {
        d(Intent::OpenContextMenu(Box::new(target), f32::from(position.x), f32::from(position.y)));
    }
}

/// Folder paths of a collection for menu move targets.
pub fn folder_paths(collection: &Value) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    let mut register = |path: &str| {
        let mut prefix = String::new();
        for part in path.split('/').map(str::trim).filter(|s| !s.is_empty()) {
            if !prefix.is_empty() { prefix.push('/'); }
            prefix.push_str(part);
            if !paths.iter().any(|p| p == &prefix) {
                paths.push(prefix.clone());
            }
        }
    };
    if let Some(folders) = collection.get("folders").and_then(Value::as_array) {
        for entry in folders {
            if let Some(path) = entry.as_str() { register(path); }
        }
    }
    if let Some(items) = collection.get("items").and_then(Value::as_array) {
        for item in items {
            if let Some(path) = item.get("folder").and_then(Value::as_str) { register(path); }
        }
    }
    paths.sort();
    paths
}

/// Test helper: sizes for a tab / tree menu, matching Web clamping.
pub fn clamped_position(target: &ContextMenuTarget, x: f32, y: f32, win_w: f32, win_h: f32) -> (f32, f32) {
    let mut menu = ContextMenu { target: target.clone(), x, y, highlight: None };
    menu.clamp(win_w, win_h);
    (menu.x, menu.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree_request() -> ContextMenuTarget {
        ContextMenuTarget::TreeRequest {
            collection_id: "col-default".into(),
            request_id: "req-1".into(),
            request_name: "登录".into(),
            folder: "auth".into(),
            folders: vec!["auth".into(), "users".into()],
        }
    }

    #[test]
    fn tree_menu_clamps_inside_window() {
        let (x, y) = clamped_position(&tree_request(), 1520., 960., 1536., 975.);
        assert!(x <= 1536. - 210. - 8.);
        assert!(y <= 975. - 320. - 8.);
        let (x, y) = clamped_position(&tree_request(), -20., -20., 1536., 975.);
        assert_eq!((x, y), (8., 8.));
    }

    #[test]
    fn tree_menu_dispatches_real_intents() {
        let target = tree_request();
        assert!(menu_item_intents(&target, "rename").iter().any(|i| matches!(i, Intent::OpenModal(m) if m == "request-rename")));
        assert!(matches!(menu_item_intents(&target, "duplicate").as_slice(), [Intent::CollectionOp(v)] if v["op"] == "duplicate-request"));
        assert!(matches!(menu_item_intents(&target, "delete").as_slice(), [Intent::CollectionOp(v)] if v["op"] == "delete-request"));
        assert!(matches!(menu_item_intents(&target, "users").as_slice(), [Intent::CollectionOp(v)] if v["op"] == "move-request-folder" && v["folder"] == "users"));
        assert!(menu_item_intents(&target, "auth").is_empty());
    }

    #[test]
    fn folder_menu_dispatches_real_intents() {
        let target = ContextMenuTarget::TreeFolder {
            collection_id: "col-default".into(),
            path: "auth".into(),
            folders: vec!["auth".into(), "auth/oauth".into(), "users".into()],
        };
        assert!(menu_item_intents(&target, "rename").iter().any(|i| matches!(i, Intent::OpenModal(m) if m == "folder-rename")));
        assert!(menu_item_intents(&target, "new-subfolder").iter().any(|i| matches!(i, Intent::OpenModal(m) if m == "collection-folder-create")));
        assert!(menu_item_intents(&target, "delete").iter().any(|i| matches!(i, Intent::OpenModal(m) if m == "confirm-delete-folder")));
        assert!(matches!(menu_item_intents(&target, "users").as_slice(), [Intent::CollectionOp(v)] if v["op"] == "move-folder"));
        assert!(menu_item_intents(&target, "auth/oauth").is_empty());
    }

    #[test]
    fn tree_menu_exposes_duplicate_delete_move_and_current_folder_check() {
        let target = tree_request();
        assert_eq!(tree_menu_keys(&target), ["rename", "duplicate", "delete", "root", "auth", "users"]);
        assert!(tree_menu_checked(&target, "auth"));
        assert!(!tree_menu_checked(&target, "root"));
        assert!(!tree_menu_checked(&target, "users"));
        let root = ContextMenuTarget::TreeRequest {
            collection_id: "col-default".into(),
            request_id: "req-1".into(),
            request_name: "登录".into(),
            folder: "".into(),
            folders: vec!["auth".into(), "users".into()],
        };
        assert!(tree_menu_checked(&root, "root"));
        let folder = ContextMenuTarget::TreeFolder {
            collection_id: "col-default".into(),
            path: "auth/oauth".into(),
            folders: vec!["auth".into(), "auth/oauth".into(), "auth/oauth/v1".into(), "users".into()],
        };
        assert_eq!(tree_menu_keys(&folder), ["rename", "configure", "new-subfolder", "delete", "root", "auth", "users"]);
        assert!(tree_menu_checked(&folder, "auth"));
        assert!(menu_item_intents(&folder, "auth").is_empty(), "moving to its own parent is a no-op");
        let root_folder = ContextMenuTarget::TreeFolder {
            collection_id: "col-default".into(),
            path: "auth".into(),
            folders: vec!["auth".into(), "users".into()],
        };
        assert!(tree_menu_checked(&root_folder, "root"));
        assert!(menu_item_intents(&root_folder, "root").is_empty());
    }

    #[test]
    fn mouse_rows_dismiss_the_overlay_before_dispatching_the_row_action() {
        let intents = close_then_intents(&[Intent::SetDraftField("method".into(), "PUT".into())]);
        assert!(matches!(intents.as_slice(), [Intent::CloseContextMenu, Intent::SetDraftField(key, value)] if key == "method" && value == "PUT"));
        // Keyboard Enter uses the same close-then-action order in AppView.
        assert!(matches!(close_then_intents(&[]).as_slice(), [Intent::CloseContextMenu]));
    }

    #[test]
    fn picker_rows_have_hover_and_active_backgrounds_in_both_themes() {
        for mode in [crate::theme::ThemeMode::Light, crate::theme::ThemeMode::Dark] {
            let p = palette(mode);
            let (base, hover) = picker_row_paints(false, false, &p);
            assert!(base.is_none());
            assert_eq!(hover, Some(p.surface_hover), "unselected picker rows use the faint hover tint");
            let (base, hover) = picker_row_paints(false, true, &p);
            assert_eq!(base, Some(p.selection_bg));
            assert_eq!(hover, Some(p.selection_bg_hover), "keyboard-highlighted rows darken slightly on pointer hover");
            let (base, hover) = picker_row_paints(true, false, &p);
            assert_eq!(base, Some(p.selection_bg));
            assert_eq!(hover, Some(p.selection_bg_hover), "the current row keeps a soft selected tint on hover");
        }
        let p = palette(crate::theme::ThemeMode::Light);
        assert!(p.surface_hover != p.selection_bg, "hover tint is visibly lighter than selected tint");
    }

    #[test]
    fn method_picker_exposes_standard_extension_and_custom_methods() {
        let snap = crate::workspace::WorkspaceSnapshot {
            draft: json!({ "method": "GET", "protocol": "http" }),
            ..Default::default()
        };
        let target = ContextMenuTarget::MethodPicker { current: "GET".into() };
        assert_eq!(picker_action_count(&snap, &target), HTTP_METHODS.len() + EXTRA_HTTP_METHODS.len() + 1);
        for (index, method) in HTTP_METHODS.iter().enumerate() {
            let intents = picker_intents(&snap, &target, index);
            assert!(
                matches!(intents.as_slice(), [Intent::SetDraftField(key, value)] if key == "method" && value == method),
                "row {index} must dispatch SetDraftField(method, {method})"
            );
            let click = close_then_intents(&intents);
            assert!(matches!(click.as_slice(), [Intent::CloseContextMenu, Intent::SetDraftField(..)]));
        }
        assert_eq!(HTTP_METHODS, ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"]);
        let last = picker_intents(&snap, &target, picker_action_count(&snap, &target) - 1);
        assert!(matches!(last.as_slice(), [Intent::OpenModal(name)] if name == "custom-method"));
    }

    #[test]
    fn opening_a_picker_selects_the_current_row_for_immediate_enter() {
        let snap = crate::workspace::WorkspaceSnapshot {
            snapshot: json!({
                "environments": [
                    { "id": "e1", "name": "local" },
                    { "id": "e2", "name": "staging" }
                ],
                "activeEnvironmentId": "e2"
            }),
            project: json!({ "id": "p2" }),
            projects: vec![
                json!({ "id": "p1", "name": "one" }),
                json!({ "id": "p2", "name": "two" })
            ],
            ..Default::default()
        };

        assert_eq!(
            initial_highlight(&snap, &ContextMenuTarget::EnvPicker {
                width: 248.,
                estimated_height: 180.,
            }),
            Some(2)
        );
        assert_eq!(
            initial_highlight(&snap, &ContextMenuTarget::ProjectPicker { width: 320. }),
            Some(1)
        );
        assert_eq!(
            initial_highlight(
                &snap,
                &ContextMenuTarget::MethodPicker {
                    current: "PATCH".into()
                },
            ),
            Some(3)
        );
        assert_eq!(
            initial_highlight(
                &snap,
                &ContextMenuTarget::ModalSelect {
                    key: "role".into(),
                    title: "Role".into(),
                    options: vec![("a".into(), "A".into()), ("b".into(), "B".into())],
                    current: "b".into(),
                },
            ),
            Some(1)
        );
        assert_eq!(
            initial_highlight(&snap, &tree_request()),
            None,
            "destructive right-click menus must not gain an implicit Enter action"
        );
    }

    #[test]
    fn tab_menu_dispatches_real_intents() {
        let target = ContextMenuTarget::Tab { tab_id: "req-1".into(), index: 1, total: 3 };
        assert!(matches!(menu_item_intents(&target, "close").as_slice(), [Intent::CloseTab(id)] if id == "req-1"));
        assert!(matches!(menu_item_intents(&target, "close-others").as_slice(), [Intent::CloseOtherTabs(id)] if id == "req-1"));
        assert!(matches!(menu_item_intents(&target, "close-left").as_slice(), [Intent::CloseTabsWhere(side, idx)] if side == "left" && *idx == 1));
        assert!(matches!(menu_item_intents(&target, "close-right").as_slice(), [Intent::CloseTabsWhere(side, idx)] if side == "right" && *idx == 1));
        assert!(matches!(menu_item_intents(&target, "close-all").as_slice(), [Intent::CloseAllTabs]));
        let first = ContextMenuTarget::Tab { tab_id: "req-1".into(), index: 0, total: 3 };
        assert!(menu_item_intents(&first, "close-left").is_empty());
    }
}
