//! Narrow icon rail + 272px contextual sidebar (collections tree or side-view
//! lists). Mirrors Web `ActivityRail.tsx` / `Sidebar.tsx`: `.wb-rail`,
//! `.wb-sidebar-search`, `.wb-section-head`, `.wb-tree-group`,
//! `.wb-tree-row`, `.wb-sidebar-foot`.

use gpui_kit::prelude::*;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::{Div, FontWeight, MouseButton, TestSupportExt, div, px};
use serde_json::{Value, json};

use crate::state::{Intent, SideView};
use crate::theme::{Palette, ThemeMode, method_color, palette};

use super::Cx;
use super::widgets::ScrollExt;
use gpui_kit::assets::IconName;
use super::widgets::{
    icon, icon_button, mini_badge, raw_label, raw_mono, raw_text, button, empty_state,
    clickable, clickable_tip, clickable_tip_many, clickable_double, apply_click, apply_click_id,
    focus_visible, on_intent, label, selection_bar, selection_fill, selection_text_color,
};

/// Semantic role used by `row_visual` to derive non-overlapping row states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowRole {
    Request,
    Folder { expanded: bool },
    SectionItem,
}

/// Unified row visual model shared by collection, folder, request and side
/// panel list rows. Hover, current request, multi-select and keyboard focus
/// remain distinct and never paint an opaque saturated fill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowVisual {
    pub bg: gpui_kit::Rgba,
    pub hover_bg: gpui_kit::Rgba,
    pub text: gpui_kit::Rgba,
    pub icon: gpui_kit::Rgba,
    pub accent_bar: bool,
    pub weight: FontWeight,
}

pub fn row_visual(role: RowRole, current: bool, selected: bool, p: &Palette) -> RowVisual {
    let is_selected = current || selected;
    let (text, icon, weight, hover_bg, base_bg) = match role {
        RowRole::Request => (
            selection_text_color(is_selected, p),
            if is_selected { p.icon_on_selection } else { p.ink_faint },
            if is_selected { FontWeight::SEMIBOLD } else { FontWeight::NORMAL },
            if is_selected { p.selection_bg_hover } else { p.surface_hover },
            if is_selected { selection_fill(true, p) } else { p.surface.alpha(0.) },
        ),
        RowRole::Folder { expanded } => (
            if is_selected { p.text_on_selection } else if expanded { p.ink } else { p.ink_soft },
            if expanded { p.brand[5] } else { p.ink_faint },
            FontWeight::MEDIUM,
            if is_selected { p.selection_bg } else { p.surface_hover },
            if is_selected { selection_fill(true, p) } else { p.surface.alpha(0.) },
        ),
        RowRole::SectionItem => (
            if is_selected { p.text_on_selection } else { p.ink_soft },
            if is_selected { p.icon_on_selection } else { p.ink_faint },
            if is_selected { FontWeight::SEMIBOLD } else { FontWeight::NORMAL },
            if is_selected { p.selection_bg_hover } else { p.surface_hover },
            if is_selected { selection_fill(true, p) } else { p.surface.alpha(0.) },
        ),
    };
    RowVisual { bg: base_bg, hover_bg, text, icon, accent_bar: is_selected, weight }
}

/// Web `TreeRows.tsx` drag feedback: the dragged row is dimmed while a hovered
/// drop target shows a 2px insertion line above it.
pub fn drag_row_opacity(snap: &crate::workspace::WorkspaceSnapshot, row_id: &str) -> f32 {
    if snap.dragging.as_deref() == Some(row_id) { 0.5 } else { 1.0 }
}

pub fn drag_insertion_line(snap: &crate::workspace::WorkspaceSnapshot, row_id: &str) -> bool {
    snap.dragging.is_some()
        && snap.drag_hover.as_deref() == Some(row_id)
        && snap.dragging.as_deref() != Some(row_id)
}

fn action_icon(p: &Palette, name: IconName) -> Div {
    div().w(px(24.)).h(px(24.)).flex().flex_shrink_0().items_center().justify_center().rounded(px(7.))
        .child(icon(name, 12., p.ink_faint))
}

/// Intents dispatched by a request row's hover buttons (Web `TreeRows.tsx`).
pub fn request_row_action_intents(op: &str, request_id: &str) -> Vec<Intent> {
    match op {
        "duplicate" => vec![Intent::CollectionOp(json!({ "op": "duplicate-request", "id": request_id }))],
        "delete" => vec![Intent::CollectionOp(json!({ "op": "delete-request", "id": request_id }))],
        _ => Vec::new(),
    }
}

/// Hover-only icon button on a tree row (Web `TreeRows.tsx` `.wb-icon-btn`).
/// Stops mouse/click propagation so the row's select and drag handlers don't
/// consume the action.
fn row_action_icon(
    cx: &Cx<'_>,
    id: impl Into<gpui_kit::ElementId>,
    name: IconName,
    tip: String,
    make: impl Fn() -> Vec<Intent> + Send + Sync + 'static,
) -> impl IntoElement {
    let p = palette(cx.mode);
    let dispatch = cx.dispatch.clone();
    let raw_tip: gpui_kit::SharedString = tip.into();
    let tip: gpui_kit::SharedString = crate::i18n::localize_text(&raw_tip).into();
    let hover = p.surface_hover;
    div().w(px(18.)).h(px(18.)).flex_shrink_0().flex().items_center().justify_center()
        .rounded(px(4.))
        .id(id).tab_index(0)
        .hover(move |style| style.bg(hover))
        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_click(move |_: &gpui_kit::ClickEvent, _, cx| {
            if let Some(d) = &dispatch {
                for intent in make() { d(intent); }
            }
            cx.stop_propagation();
        })
        .child(icon(name, 11., p.ink_soft))
}

pub fn rail(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let active_fg = p.icon_on_selection;
    let views = [
        (SideView::Apis, IconName::Boxes, "apis", "core.view.apis"),
        (SideView::Cases, IconName::TestTube, "cases", "core.view.cases"),
        (SideView::Scenarios, IconName::ListChecks, "scenarios", "core.view.scenarios"),
        (SideView::OpenApi, IconName::Braces, "openapi", "core.view.openapi"),
        (SideView::Models, IconName::Component, "models", "core.view.models"),
        (SideView::Docs, IconName::FileText, "docs", "core.view.docs"),
        (SideView::History, IconName::Clock, "history", "core.view.history"),
    ];
    let mut top = div().flex().flex_col().items_center().gap(px(2.));
    for (item, symbol, key, tip_key) in views {
        let active = cx.view == item;
        let cell = div().w(px(32.)).h(px(32.)).rounded(px(6.))
            .bg(if active { p.selection_bg } else { p.surface_muted.alpha(0.) })
            .flex().items_center().justify_center()
            .child(icon(symbol, 17., if active { active_fg } else { p.ink_faint }));
        top = top.child(clickable_tip(cx, cell, format!("rail-{key}"), cx.t(tip_key), move || Intent::SetView(item)));
    }
    let theme_tip = cx.t(if cx.mode == ThemeMode::Dark { "shell.toLightTheme" } else { "shell.toDarkTheme" });
    let about_tip = cx.t("shell.about");
    let settings_tip = cx.t("shell.settings");
    let theme = div().w(px(32.)).h(px(32.)).rounded(px(6.)).flex().items_center().justify_center()
        .child(icon(if cx.mode == ThemeMode::Dark { IconName::Sun } else { IconName::Moon }, 17., p.ink_faint));
    let about = div().w(px(32.)).h(px(32.)).rounded(px(6.)).flex().items_center().justify_center()
        .child(icon(IconName::Info, 17., p.ink_faint));
    let settings = div().w(px(32.)).h(px(32.)).rounded(px(6.)).flex().items_center().justify_center()
        .child(icon(IconName::Settings2, 17., p.ink_faint));
    let mut foot = div().mt_auto().flex().flex_col().items_center().gap(px(2.));
    foot = foot
        .child(clickable_tip(cx, theme, "rail-theme", theme_tip, || Intent::ToggleTheme))
        .child(clickable_tip(cx, about, "rail-about", about_tip, || Intent::OpenModal("about".into())))
        .child(clickable_tip(cx, settings, "rail-settings", settings_tip, || Intent::OpenModal("settings".into())));
    div().w(px(44.)).flex_shrink_0().flex().flex_col().items_center().gap(px(6.))
        .py(px(12.)).border_r_1().border_color(p.border).bg(p.surface_muted)
        .child(top).child(foot)
}

fn search_input(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let query = cx.snap.search_query.clone();
    let mut row = div().mx(px(10.)).mt(px(10.)).mb(px(8.)).h(px(30.))
        .flex().items_center().gap(px(8.)).px(px(9.))
        .rounded(px(7.)).border_1().border_color(p.border).bg(p.surface_muted)
        .child(icon(IconName::Search, 14., p.ink_faint));
    row = row.child(cx.inputs.get("search.input").map(|state| {
        div().flex_1().min_w(px(0.)).child(
            Input::new(state)
                .id("sidebar-search-input")
                .h(px(26.))
                .px(px(0.))
                .text_size(px(11.))
                .text_color(p.ink)
                .bg(p.surface.alpha(0.))
                .border_1()
                .border_color(p.surface.alpha(0.)),
        )
    }).unwrap_or_else(|| {
        div().flex_1().min_w(px(0.)).child(raw_text(cx.t("shell.searchPh"), 11., p.ink_faint, FontWeight::NORMAL))
    }));
    if !query.is_empty() {
        row = row.child(clickable(cx,
            div().flex().items_center().justify_center()
                .child(icon(IconName::X, 12., p.ink_faint)),
            || Intent::SetSearchQuery(String::new())));
    }
    row
}

pub fn sidebar(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut col = div().w(px(super::sidebar_width(cx.snap))).flex_shrink_0().min_h(px(0.)).flex().flex_col()
        .border_r_1().border_color(p.border).bg(p.surface);
    col = col.child(search_input(cx));
    let body = match cx.view {
        SideView::Apis => apis_tree(cx),
        SideView::Cases => cases_list(cx),
        SideView::Scenarios => scenarios_list(cx),
        SideView::Suites => suites_list(cx),
        SideView::OpenApi => openapi_designer_list(cx),
        SideView::Models => models_list(cx),
        SideView::Docs => docs_list(cx),
        SideView::History => history_list(cx),
    };
    col.child(body).child(sidebar_footer(cx))
}

fn search_needle(cx: &Cx<'_>) -> String {
    cx.snap.search_query.trim().to_lowercase()
}

fn matches_needle(needle: &str, parts: &[&str]) -> bool {
    needle.is_empty() || parts.iter().any(|part| part.to_lowercase().contains(needle))
}

fn sidebar_footer(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let version = cx.snap.runtime.get("version").and_then(Value::as_str).unwrap_or(env!("CARGO_PKG_VERSION"));
    let case_count = cx.snap.snapshot.get("cases").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
    let mut text = div().min_w(px(0.)).flex_1().whitespace_normal().line_clamp(2)
        .child(raw_text(format!("Reqora {version}"), 10., p.ink_faint, FontWeight::NORMAL));
    if case_count > 0 {
        let badge = cx.t("shell.caseBadge").replace("{count}", &case_count.to_string());
        text = text.child(raw_text(badge, 10., p.ink_faint, FontWeight::NORMAL));
    }
    div().flex_shrink_0().border_t_1().border_color(p.border).bg(p.surface_muted)
        .px(px(8.)).pt(px(9.)).pb(px(10.))
        .child(div().flex().items_center().gap(px(6.)).child(text))
}

fn section_label(label_text: String, p: &Palette) -> Div {
    div().flex_1().min_w(px(0.)).child(raw_text(label_text, 10., p.ink_faint, FontWeight::BOLD))
}

/// One sidebar list row (`.wb-tree-row`): 11.5px, hover/active states.
fn action_row(cx: &Cx<'_>, name: &str, sub: &str, active: bool, make: impl Fn() -> Intent + Send + Sync + 'static) -> Div {
    let p = palette(cx.mode);
    let v = row_visual(RowRole::SectionItem, active, false, &p);
    let hover_bg = v.hover_bg;
    let mut row = div().relative().flex().flex_col().items_start().gap(px(2.)).min_h(px(36.)).px(px(8.)).py(px(5.)).rounded(px(6.))
        .bg(v.bg)
        .hover(move |style| style.bg(hover_bg))
        .child(div().w_full().whitespace_normal().line_clamp(2)
            .child(raw_text(name.to_string(), 11.5, v.text, v.weight)))
        .child(div().w_full().whitespace_normal().line_clamp(2)
            .child(raw_text(sub.to_string(), 9.5, p.ink_soft, FontWeight::NORMAL)));
    if v.accent_bar {
        row = row.child(selection_bar(&p));
    }
    apply_click(focus_visible(row.tab_index(0), &p), on_intent(cx, make))
}

fn clickable_tip_icon(
    cx: &Cx<'_>,
    id: impl Into<gpui_kit::ElementId>,
    name: IconName,
    tip: String,
    make: impl Fn() -> Vec<Intent> + Send + Sync + 'static,
) -> impl IntoElement {
    let p = palette(cx.mode);
    clickable_tip_many(cx, action_icon(&p, name), id, tip, make)
}

fn apis_tree(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let collections = cx.snap.snapshot.get("collections").and_then(Value::as_array).cloned().unwrap_or_default();
    let total_items: usize = collections.iter()
        .map(|col| col.get("items").and_then(Value::as_array).map(Vec::len).unwrap_or(0))
        .sum();
    let count_label = cx.t("shell.countApis").replace("{count}", &total_items.to_string());
    let head = div().flex().items_center().gap(px(4.)).pt(px(10.)).pl(px(8.)).pr(px(8.)).pb(px(5.))
        .child(section_label(count_label, &p))
        .child(icon_button(cx, "collection-new", IconName::FolderPlus, 24., 14., false,
            Some(cx.t("shell.newCollection").into()), || Intent::OpenModal("collection-create".into())))
        .child(clickable_tip_icon(cx, "sidebar-request-new", IconName::Plus, cx.t("shell.newRequest"), || {
            vec![
                Intent::SetModalField("request.createCollectionId".into(), "".into()),
                Intent::SetModalField("request.create.name".into(), "".into()),
                Intent::OpenModal("request-create".into()),
            ]
        }));
    let mut body = div().flex_1().min_h(px(0.)).flex().flex_col();
    body = body.child(head);
    if !cx.snap.selected_requests.is_empty() {
        let ids = cx.snap.selected_requests.clone();
        body = body.child(
            div().mx(px(10.)).mb(px(6.)).px(px(8.)).py(px(5.)).rounded(px(6.)).bg(p.selection_bg).border_1().border_color(p.selection_border)
                .flex().items_center().gap(px(6.))
                .child(label(format!("已选 {} 项", ids.len()), 10., p.text_on_selection))
                .child(div().ml_auto().child(clickable(cx,
                    div().child(label("批量编辑", 10., p.brand[6])),
                    move || Intent::OpenModal("bulk-edit".into())))),
        );
    }
    let mut tree = div().flex_1().min_h(px(0.)).px(px(6.)).flex_col();
    let needle = search_needle(cx);
    if collections.is_empty() {
        tree = tree.child(empty_state(
            &cx.t("shell.emptyCollections"),
            &cx.t("shell.emptyCollectionsDesc"),
            cx.mode,
        ));
    }
    for collection in &collections {
        let col_id = collection.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = collection.get("name").and_then(Value::as_str).unwrap_or("未命名集合").to_string();
        let mut items = collection.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
        if !needle.is_empty() {
            items.retain(|item| {
                let name = item.get("name").and_then(Value::as_str).unwrap_or("");
                let url = item.get("url").and_then(Value::as_str).unwrap_or("");
                let folder = item.get("folder").and_then(Value::as_str).unwrap_or("");
                matches_needle(&needle, &[name, url, folder])
            });
            if items.is_empty() {
                continue;
            }
        }
        let auth = collection.get("auth").cloned().unwrap_or_else(|| json!({ "type": "none" }));
        let auth_type = auth.get("type").and_then(Value::as_str).unwrap_or("none").to_string();
        let collapsed = cx.snap.modal_fields.get(&format!("collection.collapsed.{col_id}")).map(String::as_str) == Some("1");
        let group_id: gpui_kit::SharedString = format!("reqora-collection-{col_id}").into();
        let mut head_cell = div().flex_1().min_w(px(0.)).flex().items_center().gap(px(6.))
            .pl(px(6.)).py(px(5.)).rounded(px(6.))
            .text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink)
            .child(icon(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown }, 13., p.ink_faint))
            .child(icon(if collapsed { IconName::Folder } else { IconName::FolderOpen }, 14., if collapsed { p.ink_faint } else { p.brand[5] }))
            .child(div().flex_1().min_w(px(0.)).h(px(16.)).overflow_hidden().line_clamp(1).text_ellipsis()
                .child(raw_text(name.clone(), 11., p.ink, FontWeight::SEMIBOLD)));
        if auth_type != "none" {
            head_cell = head_cell.child(icon(IconName::Lock, 10.5, p.ink_faint));
        }
        let rename_dispatch = cx.dispatch.clone();
        let rename_id = col_id.clone();
        let rename_name = name.clone();
        let head_cell = clickable_double(
            cx,
            head_cell,
            format!("collection-head-{col_id}"),
            {
                let id = col_id.clone();
                move || Intent::CollectionOp(json!({ "op": "toggle-expand", "id": id.clone() }))
            },
            move |_, _, _| {
                if let Some(d) = &rename_dispatch {
                    d(Intent::SetModalField("collection.rename.id".into(), rename_id.clone()));
                    d(Intent::SetModalField("collection.rename.name".into(), rename_name.clone()));
                    d(Intent::OpenModal("collection-rename".into()));
                }
            },
        );

        // Hover-only 24×24 collection actions (`.wb-tree-group .wb-icon-btn`).
        let new_req = clickable_tip_icon(cx, format!("collection-new-request-{col_id}"), IconName::Plus, cx.t("shell.newRequest"), {
            let c = col_id.clone();
            move || vec![
                Intent::SetModalField("request.createCollectionId".into(), c.clone()),
                Intent::SetModalField("request.create.name".into(), "".into()),
                Intent::OpenModal("request-create".into()),
            ]
        });
        let new_folder = clickable_tip_icon(cx, format!("collection-new-folder-{col_id}"), IconName::FolderTree, cx.t("shell.newSubfolder"), {
            let c = col_id.clone();
            move || vec![
                Intent::SetModalField("collection.folder.id".into(), c.clone()),
                Intent::SetModalField("collection.folder.name".into(), "".into()),
                Intent::OpenModal("collection-folder-create".into()),
            ]
        });
        let auth_fields = |key: &str| auth.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        let auth_btn = clickable_tip_icon(cx, format!("collection-auth-{col_id}"), IconName::Lock, cx.t("shell.collectionAuth"), {
            let c = col_id.clone();
            let token = auth_fields("token");
            let username = auth_fields("username");
            let password = auth_fields("password");
            let key = auth_fields("key");
            let value = auth_fields("value");
            move || vec![
                Intent::SetModalField("collection.auth.id".into(), c.clone()),
                Intent::SetModalField("collection.auth.type".into(), auth_type.clone()),
                Intent::SetModalField("collection.auth.token".into(), token.clone()),
                Intent::SetModalField("collection.auth.username".into(), username.clone()),
                Intent::SetModalField("collection.auth.password".into(), password.clone()),
                Intent::SetModalField("collection.auth.key".into(), key.clone()),
                Intent::SetModalField("collection.auth.value".into(), value.clone()),
                Intent::OpenModal("collection-auth".into()),
            ]
        });
        let delete_btn = clickable_tip_icon(cx, format!("collection-delete-{col_id}"), IconName::Trash, cx.t("shell.deleteCollection"), {
            let c = col_id.clone();
            let n = name;
            move || vec![
                Intent::SetModalField("collection.delete.id".into(), c.clone()),
                Intent::SetModalField("collection.delete.name".into(), n.clone()),
                Intent::OpenModal("confirm-delete-collection".into()),
            ]
        });
        let actions = div().w(px(0.)).h(px(24.)).overflow_hidden().flex_shrink_0()
            .group_hover(group_id.clone(), |style| style.w(px(96.)))
            .child(div().w(px(96.)).h(px(24.)).flex().items_center()
            .child(new_req).child(new_folder).child(auth_btn).child(delete_btn));
        let down = cx.dispatch.clone();
        let up = cx.dispatch.clone();
        let hover = cx.dispatch.clone();
        let dragging_active = cx.snap.dragging.is_some();
        let drag_payload = format!("col:{col_id}");
        let target_id = format!("col:{col_id}");
        let hover_target = target_id.clone();
        let col_head_hover = p.surface_hover;
        let mut head = div().flex().items_center().pr(px(8.)).h(px(32.)).rounded(px(6.))
                .id(format!("collection-row-{col_id}"))
            .group(group_id)
            .hover(move |style| style.bg(col_head_hover))
            .child(head_cell)
            .child(actions)
            .child(div().id(format!("collection-badge-{col_id}")).test_support()
                .w(px(15.)).flex_shrink_0().flex().justify_end()
                .child(mini_badge(items.len().to_string(), &p)))
            .when(drag_row_opacity(cx.snap, &target_id) < 1., |el| el.opacity(0.5))
            .on_mouse_move(move |_, _, _| {
                if dragging_active && let Some(d) = &hover {
                    d(Intent::SetDragHover(Some(hover_target.clone())));
                }
            })
            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                if let Some(d) = &down { d(Intent::BeginDrag(drag_payload.clone())); }
            })
            .on_mouse_up(MouseButton::Left, move |_, _, _| {
                if let Some(d) = &up { d(Intent::DropOn(target_id.clone())); }
            })
            .test_support();
        if drag_insertion_line(cx.snap, &format!("col:{col_id}")) {
            head = head.child(div().absolute().top(px(-1.)).left_0().right_0().h(px(2.))
                .bg(p.selection_bar));
        }
        tree = tree.child(div().mb(px(4.)).child(head));
        if collapsed { continue; }

        // Loose requests (no folder path) render at depth 0.
        let loose: Vec<&Value> = items.iter().filter(|item| {
            item.get("folder").and_then(Value::as_str).map(|f| f.trim().is_empty()).unwrap_or(true)
        }).collect();
        for item in loose {
            tree = tree.child(request_row(cx, &col_id, item, 0));
        }

        // Folder paths from explicit `collection.folders` + item `folder` fields.
        let mut folder_paths: Vec<String> = Vec::new();
        let register_path = |raw: &str, out: &mut Vec<String>| {
            let parts: Vec<&str> = raw.split('/').map(str::trim).filter(|part| !part.is_empty()).collect();
            let mut prefix = String::new();
            for part in parts {
                if !prefix.is_empty() { prefix.push('/'); }
                prefix.push_str(part);
                if !out.iter().any(|existing| existing == &prefix) {
                    out.push(prefix.clone());
                }
            }
        };
        if let Some(explicit) = collection.get("folders").and_then(Value::as_array) {
            for entry in explicit {
                if let Some(path) = entry.as_str() {
                    register_path(path, &mut folder_paths);
                }
            }
        }
        for item in &items {
            if let Some(path) = item.get("folder").and_then(Value::as_str) {
                register_path(path, &mut folder_paths);
            }
        }
        for path in &folder_paths {
            let depth = path.matches('/').count() + 1;
            let ancestor_collapsed = path.split('/').collect::<Vec<_>>().iter().enumerate().any(|(index, _)| {
                let prefix = path.split('/').take(index + 1).collect::<Vec<_>>().join("/");
                cx.snap.modal_fields.get(&format!("folder.collapsed.{col_id}:{prefix}")).map(String::as_str) == Some("1")
            });
            let hidden = path.split('/').collect::<Vec<_>>().iter().enumerate().skip(1).any(|(index, _)| {
                let prefix = path.split('/').take(index).collect::<Vec<_>>().join("/");
                cx.snap.modal_fields.get(&format!("folder.collapsed.{col_id}:{prefix}")).map(String::as_str) == Some("1")
            });
            if hidden {
                continue;
            }
            let key = format!("folder.collapsed.{col_id}:{path}");
            let collapsed_f = cx.snap.modal_fields.get(&key).map(String::as_str) == Some("1");
            let subtree_count = items.iter().filter(|item| {
                item.get("folder").and_then(Value::as_str).map(|f| {
                    let f = f.trim();
                    f == path.as_str() || f.starts_with(&format!("{path}/"))
                }).unwrap_or(false)
            }).count();
            let folder_label = path.rsplit('/').next().unwrap_or(path).to_string();
            let ctx = cx.dispatch.clone();
            let ctx_col = col_id.clone();
            let ctx_path = path.clone();
            let ctx_folders = crate::ui::context_menu::folder_paths(collection);
            let folder_group: gpui_kit::SharedString = format!("reqora-folder-{col_id}:{path}").into();
            let new_sub_col = col_id.clone();
            let new_sub_path = path.clone();
            let hover_new_subfolder = div().w(px(0.)).h(px(18.)).overflow_hidden().flex_shrink_0()
                .group_hover(folder_group.clone(), |style| style.w(px(18.)))
                .child(div().w(px(18.)).h(px(18.))
                    .child(row_action_icon(
                        cx,
                        format!("folder-new-subfolder-{col_id}-{path}"),
                        IconName::FolderPlus,
                        cx.t("shell.newSubfolder"),
                        move || vec![
                            Intent::SetModalField("collection.folder.id".into(), new_sub_col.clone()),
                            Intent::SetModalField("collection.folder.parent".into(), new_sub_path.clone()),
                            Intent::SetModalField("collection.folder.name".into(), "".into()),
                            Intent::OpenModal("collection-folder-create".into()),
                        ],
                    )));
            let fv = row_visual(RowRole::Folder { expanded: !collapsed_f }, false, false, &p);
            let folder_hover_bg = fv.hover_bg;
            let folder_row = div().relative().flex().items_center().gap(px(6.)).h(px(30.))
                        .id(format!("folder-row-{col_id}-{path}"))
                .pl(px(12. + (depth as f32 - 1.) * 10.)).pr(px(8.)).py(px(4.)).rounded(px(6.))
                .group(folder_group)
                .bg(fv.bg)
                .hover(move |style| style.bg(folder_hover_bg))
                .child(icon(if collapsed_f { IconName::ChevronRight } else { IconName::ChevronDown }, 12., p.ink_faint))
                .child(icon(if collapsed_f { IconName::Folder } else { IconName::FolderOpen }, 14., fv.icon))
                .child(div().flex_1().min_w(px(0.)).h(px(18.)).overflow_hidden().line_clamp(1).text_ellipsis()
                    .child(raw_text(folder_label, 11.5, fv.text, fv.weight)))
                .child(hover_new_subfolder)
                .child(div().id(format!("folder-badge-{col_id}-{path}")).test_support()
                    .w(px(15.)).flex_shrink_0().flex().justify_end()
                    .child(mini_badge(subtree_count.to_string(), &p)))
                .test_support();
            let folder_row = apply_click(
                focus_visible(folder_row.tab_index(0), &p),
                on_intent(cx, move || Intent::SetModalField(key.clone(), if collapsed_f { "0".into() } else { "1".into() })),
            )
            .on_mouse_down(MouseButton::Right, move |event, _, _| {
                crate::ui::context_menu::dispatch_open(&ctx,
                    crate::ui::context_menu::ContextMenuTarget::TreeFolder {
                        collection_id: ctx_col.clone(), path: ctx_path.clone(),
                        folders: ctx_folders.clone(),
                    }, event.position);
            });
            tree = tree.child(folder_row);
            if collapsed_f || ancestor_collapsed {
                continue;
            }
            for item in items.iter().filter(|item| {
                item.get("folder").and_then(Value::as_str).map(|f| f.trim() == path.as_str()).unwrap_or(false)
            }) {
                tree = tree.child(request_row(cx, &col_id, item, depth));
            }
        }
    }
    body.child(tree.overflow_y_scrollbar())
}

fn request_row(cx: &Cx<'_>, col_id: &str, item: &Value, folder_depth: usize) -> impl IntoElement {
    let p = palette(cx.mode);
    let id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    let req_name = item.get("name").and_then(Value::as_str).unwrap_or("未命名请求").to_string();
    let method = item.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
    let active = cx.snap.active_tab.as_deref() == Some(id.as_str());
    let selected = cx.snap.selected_requests.iter().any(|x| x == &id);
    let rv = row_visual(RowRole::Request, active, selected, &p);
    let hover_bg = rv.hover_bg;
    let group_id: gpui_kit::SharedString = format!("reqora-request-{id}").into();
    let checkbox = {
        let id = id.clone();
        let cell = div().w(px(15.)).flex().items_center().justify_center()
            .opacity(if selected || active { 1. } else { 0. })
            .when(!(selected || active), {
                let group_id = group_id.clone();
                move |el| el.group_hover(group_id, |style| style.opacity(1.))
            });
        apply_click(
            focus_visible(cell.tab_index(0), &p),
            on_intent(cx, move || Intent::ToggleSelectRequest(id.clone())),
        )
        .child(icon(if selected { IconName::SquareCheck } else { IconName::Square }, 10.,
            if selected { p.selection_bar } else if active { p.icon_on_selection } else { p.ink_faint }))
    };
    let drag_id = format!("req:{id}");
    let mut row = div().relative().flex().items_center().gap(px(6.)).h(px(30.)).overflow_hidden()
        .pl(px(12. + folder_depth as f32 * 10.)).pr(px(8.)).rounded(px(6.))
        .group(group_id.clone())
        .when(drag_row_opacity(cx.snap, &drag_id) < 1., |el| el.opacity(0.5))
        .bg(rv.bg)
        .hover(move |style| style.bg(hover_bg))
        .child(checkbox)
        .child(div().w(px(40.)).flex_shrink_0().flex().justify_center()
            .child(raw_mono(method.clone(), 9.5, method_color(&method, cx.mode)).font_weight(FontWeight::EXTRA_BOLD)))
        .child(div().flex_1().min_w(px(0.)).h(px(18.)).overflow_hidden().line_clamp(1).text_ellipsis()
            .child(raw_text(req_name.clone(), 11.5, rv.text, rv.weight)));
    if rv.accent_bar {
        row = row.child(selection_bar(&p));
    }
    // Web `TreeRows.tsx` RequestRow: hover-only Copy then Trash on the right.
    let dup_id = id.clone();
    let del_id = id.clone();
    let hover_actions = div().flex().items_center().gap(px(1.))
        .opacity(0.).group_hover(group_id, |style| style.opacity(1.))
        .child(row_action_icon(
            cx, format!("request-duplicate-{id}"), IconName::Copy, cx.t("shell.duplicateApi"),
            move || request_row_action_intents("duplicate", &dup_id),
        ))
        .child(row_action_icon(
            cx, format!("request-delete-{id}"), IconName::Trash, cx.t("shell.deleteRequest"),
            move || request_row_action_intents("delete", &del_id),
        ));
    row = row.child(hover_actions);
    if drag_insertion_line(cx.snap, &drag_id) {
        row = row.child(div().absolute().top(px(-1.)).left_0().right_0().h(px(2.)).bg(p.selection_bar));
    }
    let down = cx.dispatch.clone();
    let up = cx.dispatch.clone();
    let hover = cx.dispatch.clone();
    let dragging_active = cx.snap.dragging.is_some();
    let ctx = cx.dispatch.clone();
    let ctx_id = id.clone();
    let ctx_name = req_name;
    let ctx_col = col_id.to_string();
    let ctx_parent = item.get("folder").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let ctx_collection = cx.snap.snapshot.get("collections").and_then(Value::as_array)
        .and_then(|cols| cols.iter().find(|c| c.get("id").and_then(Value::as_str) == Some(col_id)));
    let ctx_folders = ctx_collection.map(crate::ui::context_menu::folder_paths).unwrap_or_default();
    let drag_payload = drag_id.clone();
    let target = drag_id.clone();
    let hover_target = drag_id;
    let element_suffix = id.clone();
    apply_click_id(
        focus_visible(row.tab_index(0), &p),
        format!("reqora-request-row:{id}"),
        on_intent(cx, move || Intent::SelectRequest(id.clone())),
    )
    .on_mouse_move(move |_, _, _| {
        if dragging_active && let Some(d) = &hover {
            d(Intent::SetDragHover(Some(hover_target.clone())));
        }
    })
    .on_mouse_down(MouseButton::Right, move |event, _, _| {
        crate::ui::context_menu::dispatch_open(&ctx,
            crate::ui::context_menu::ContextMenuTarget::TreeRequest {
                collection_id: ctx_col.clone(), request_id: ctx_id.clone(),
                request_name: ctx_name.clone(), folder: ctx_parent.clone(),
                folders: ctx_folders.clone(),
            }, event.position);
    })
    .on_mouse_down(MouseButton::Left, move |_, _, _| {
        if let Some(d) = &down { d(Intent::BeginDrag(drag_payload.clone())); }
    })
    .on_mouse_up(MouseButton::Left, move |_, _, _| {
        if let Some(d) = &up { d(Intent::DropOn(target.clone())); }
    })
    .id(format!("reqora-request-row-element:{element_suffix}"))
    .test_support()
}

fn list_scroll(cx: &Cx<'_>, mut body: Div) -> Div {
    let p = palette(cx.mode);
    if cx.snap.error.is_some() {
        body = body.child(div().mx(px(8.)).my(px(4.)).px(px(8.)).py(px(5.)).rounded(px(6.)).bg(p.danger_soft)
            .child(raw_label(cx.snap.error.clone().unwrap_or_default(), 10., p.danger)));
    }
    div().flex_1().min_h(px(0.)).scroll_y().px(px(6.)).child(body)
}

fn list_header(cx: &Cx<'_>, label_text: String, right: Div) -> Div {
    let p = palette(cx.mode);
    div().flex().items_center().gap(px(4.)).pt(px(10.)).pl(px(8.)).pr(px(8.)).pb(px(5.))
        .child(section_label(label_text, &p))
        .child(right)
}

fn cases_list(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let all_cases = cx.snap.snapshot.get("cases").and_then(Value::as_array).cloned().unwrap_or_default();
    let needle = search_needle(cx);
    let cases: Vec<Value> = all_cases.into_iter().filter(|case| {
        let name = case.get("name").and_then(Value::as_str).unwrap_or("");
        let desc = case.get("description").and_then(Value::as_str).unwrap_or("");
        matches_needle(&needle, &[name, desc])
    }).collect();
    let mut body = div().flex().flex_col().gap(px(2.));
    if cases.is_empty() {
        body = body.child(
            div().flex_1().min_h(px(150.)).flex().flex_col().items_center().justify_center().gap(px(8.))
                .p(px(24.)).text_center()
                .child(div().opacity(0.5).child(icon(IconName::Play, 32., p.ink_faint)))
                .child(raw_text(cx.t(if needle.is_empty() { "shell.emptyCases" } else { "shell.noMatchCase" }), 12.5, p.ink_soft, FontWeight::SEMIBOLD))
                .child(div().max_w(px(220.)).text_center()
                    .child(raw_text(cx.t("shell.emptyCasesDesc"), 12., p.ink_faint, FontWeight::NORMAL))),
        );
    }
    for case in &cases {
        let id = case.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = case.get("name").and_then(Value::as_str).unwrap_or("未命名用例");
        let group = case.get("group").and_then(Value::as_str).unwrap_or("其他");
        let last = case.get("lastRun").and_then(|r| r.get("ok")).and_then(Value::as_bool);
        let sub = match last {
            Some(true) => format!("{group} · 最近通过"),
            Some(false) => format!("{group} · 最近失败"),
            None => format!("{group} · 未运行"),
        };
        let active = cx.snap.selected_case.as_deref() == Some(id.as_str());
        let select_id = id;
        body = body.child(action_row(cx, name, &sub, active, move || Intent::CaseOp(json!({ "op": "open", "id": select_id.clone() }))));
    }
    let count_label = cx.t("shell.countCases").replace("{count}", &cases.len().to_string());
    let right = div().flex().items_center().child(icon_button(
        cx, "case-new", IconName::Plus, 24., 12., false, Some("新建用例".into()),
        || Intent::OpenModal("case-create".into()),
    ));
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col();
    col = col.child(list_header(cx, count_label, right));
    col.child(list_scroll(cx, body))
}

fn scenarios_list(cx: &Cx<'_>) -> Div {
    let needle = search_needle(cx);
    let items: Vec<Value> = cx.snap.snapshot.get("scenarios").and_then(Value::as_array).cloned().unwrap_or_default()
        .into_iter().filter(|item| {
            matches_needle(&needle, &[
                item.get("name").and_then(Value::as_str).unwrap_or(""),
                item.get("description").and_then(Value::as_str).unwrap_or(""),
            ])
        }).collect();
    let mut body = div().flex().flex_col().gap(px(2.));
    if items.is_empty() {
        body = body.child(empty_state("暂无场景", "编排跨接口步骤、提取变量与等待/数据库步骤", cx.mode));
    }
    for item in &items {
        let id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = item.get("name").and_then(Value::as_str).unwrap_or("未命名场景");
        let count = item.get("steps").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
        let active = cx.snap.selected_scenario.as_deref() == Some(id.as_str());
        let sid = id;
        body = body.child(action_row(cx, name, &format!("{count} 个步骤"), active, move || Intent::ScenarioOp(json!({ "op": "select", "id": sid.clone() }))));
    }
    let count_label = cx.t("shell.countScenarios").replace("{count}", &items.len().to_string());
    let right = div().flex().items_center()
        .child(icon_button(cx, "scenario-new", IconName::Plus, 24., 12., false,
            Some(cx.t("shell.newScenario").into()), || Intent::OpenModal("scenario-create".into())))
        .child(icon_button(cx, "suite-new", IconName::Layers, 24., 12., false,
            Some(cx.t("shell.newSuite").into()), || Intent::OpenModal("suite-create".into())));
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col();
    col = col.child(list_header(cx, count_label, right));
    col.child(list_scroll(cx, body))
}

fn suites_list(cx: &Cx<'_>) -> Div {
    let needle = search_needle(cx);
    let items: Vec<Value> = cx.snap.snapshot.get("suites").and_then(Value::as_array).cloned().unwrap_or_default()
        .into_iter().filter(|item| {
            matches_needle(&needle, &[
                item.get("name").and_then(Value::as_str).unwrap_or(""),
                item.get("description").and_then(Value::as_str).unwrap_or(""),
            ])
        }).collect();
    let mut body = div().flex().flex_col().gap(px(2.));
    if items.is_empty() {
        body = body.child(empty_state("暂无套件", "把用例与场景组合批量运行并查看报告", cx.mode));
    }
    for item in &items {
        let id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = item.get("name").and_then(Value::as_str).unwrap_or("未命名套件");
        let count = item.get("items").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
        let active = cx.snap.selected_suite.as_deref() == Some(id.as_str());
        let sid = id;
        body = body.child(action_row(cx, name, &format!("{count} 个成员"), active, move || Intent::SuiteOp(json!({ "op": "select", "id": sid.clone() }))));
    }
    let count_label = format!("{} · {}", cx.t("shell.suites"), items.len());
    let right = div().flex().items_center()
        .child(icon_button(cx, "suite-new-view", IconName::Plus, 24., 12., false,
            Some(cx.t("shell.newSuite").into()), || Intent::OpenModal("suite-create".into())));
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col();
    col = col.child(list_header(cx, count_label, right));
    col.child(list_scroll(cx, body))
}

fn openapi_designer_list(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let nodes = crate::ui::openapi_designer_view::tree_nodes(&cx.snap.snapshot);
    let node_count = nodes.len();
    let selected = cx.snap.modal_fields.get("openapi.selected").map(String::as_str).unwrap_or("root");
    let mut body = div().flex().flex_col().gap(px(1.)).py(px(4.));
    for node in nodes {
        let key = node.key.clone();
        let mut intents = vec![Intent::OpenApiOp(serde_json::json!({ "op": "select", "key": key }))];
        if node.kind == "operation" {
            intents.push(Intent::SetModalField("oas.path".into(), node.path.clone()));
            intents.push(Intent::SetModalField("oas.method".into(), node.method.to_ascii_uppercase()));
            intents.push(Intent::SetModalField("oas.requestId".into(), node.request_id.clone().unwrap_or_default()));
            intents.push(Intent::SetModalField("oas.summary".into(), node.detail.clone()));
        }
        let active = selected == node.key;
        let indent = if node.kind == "operation" || node.kind == "schema" { 16. } else if node.kind == "path" { 8. } else { 2. };
        let label_text = if node.kind == "operation" { format!("{}  {}", node.label, if node.detail.is_empty() { node.path.as_str() } else { node.detail.as_str() }) } else { node.label };
        body = body.child(super::widgets::clickable_many(cx,
            div().pl(px(8. + indent)).pr(px(6.)).py(px(4.)).rounded(px(4.)).flex().items_center()
                .bg(if active { p.selection_bg } else { p.surface.alpha(0.) })
                .child(label(label_text, 10., if active { p.text_on_selection } else { p.ink_soft })),
            move || intents.clone()));
    }
    let header = list_header(cx, format!("OpenAPI · {node_count} 节点"), div());
    div().flex_1().min_h(px(0.)).flex().flex_col().child(header).child(list_scroll(cx, body))
}

fn models_list(cx: &Cx<'_>) -> Div {
    let needle = search_needle(cx);
    let items: Vec<Value> = cx.snap.snapshot.get("dataModels").and_then(Value::as_array).cloned().unwrap_or_default()
        .into_iter().filter(|item| {
            matches_needle(&needle, &[
                item.get("name").and_then(Value::as_str).unwrap_or(""),
                item.get("description").and_then(Value::as_str).unwrap_or(""),
            ])
        }).collect();
    let mut body = div().flex().flex_col().gap(px(2.));
    if items.is_empty() {
        body = body.child(empty_state("暂无模型", "定义 JSON Schema，或由示例 JSON 自动生成", cx.mode));
    }
    for item in &items {
        let id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = item.get("name").and_then(Value::as_str).unwrap_or("数据模型");
        let desc = item.get("description").and_then(Value::as_str).unwrap_or("JSON Schema");
        let active = cx.snap.selected_model.as_deref() == Some(id.as_str());
        let sid = id;
        body = body.child(action_row(cx, name, desc, active, move || Intent::ModelOp(json!({ "op": "select", "id": sid.clone() }))));
    }
    let count_label = cx.t("shell.countModels").replace("{count}", &items.len().to_string());
    let right = div().flex().items_center().child(icon_button(
        cx, "model-new", IconName::Plus, 24., 12., false, Some("新建模型".into()),
        || Intent::OpenModal("model-generate".into()),
    ));
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col();
    col = col.child(list_header(cx, count_label, right));
    col.child(list_scroll(cx, body))
}

fn docs_list(cx: &Cx<'_>) -> Div {
    let needle = search_needle(cx);
    let pages: Vec<Value> = cx.snap.snapshot.get("docPages").and_then(Value::as_array).cloned().unwrap_or_default()
        .into_iter().filter(|page| {
            matches_needle(&needle, &[
                page.get("title").and_then(Value::as_str).unwrap_or(""),
                page.get("slug").and_then(Value::as_str).unwrap_or(""),
                page.get("body").and_then(Value::as_str).unwrap_or(""),
            ])
        }).collect();
    let mut body = div().flex().flex_col().gap(px(2.));
    if pages.is_empty() {
        body = body.child(empty_state("暂无文档", "新建 API 文档页，或生成只读文档站点分享", cx.mode));
    }
    for page in &pages {
        let id = page.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let title = page.get("title").and_then(Value::as_str).unwrap_or("未命名文档");
        let group = page.get("group").and_then(Value::as_str).unwrap_or("指南");
        let active = cx.snap.selected_doc.as_deref() == Some(id.as_str());
        let sid = id;
        body = body.child(action_row(cx, title, group, active, move || Intent::DocOp(json!({ "op": "select", "id": sid.clone() }))));
    }
    let count_label = cx.t("shell.countDocs").replace("{count}", &pages.len().to_string());
    let right = div().flex().items_center()
        .child(icon_button(cx, "doc-manage", IconName::Settings2, 24., 12., false,
            Some(cx.t("shell.manageDocPages").into()), || Intent::OpenModal("docs-page".into())))
        .child(icon_button(cx, "doc-new", IconName::Plus, 24., 12., false,
            Some(cx.t("shell.newDocPage").into()), || Intent::OpenModal("doc-create".into())));
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col();
    col = col.child(list_header(cx, count_label, right));
    col.child(list_scroll(cx, body))
}

fn history_kind_label(cx: &Cx<'_>, kind: &str) -> String {
    let key = match kind {
        "api" => "shell.history.kindApi",
        "case" => "shell.history.kindCase",
        "scenario" => "shell.history.kindScenario",
        "benchmark" => "shell.history.kindBenchmark",
        _ => "shell.history.allKinds",
    };
    cx.t(key)
}

fn history_list(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let needle = search_needle(cx);
    let items: Vec<Value> = cx.snap.history_items.clone().into_iter().filter(|item| {
        matches_needle(&needle, &[
            item.get("name").and_then(Value::as_str).unwrap_or(""),
            item.get("kind").and_then(Value::as_str).unwrap_or(""),
            item.get("url").and_then(Value::as_str).unwrap_or(""),
        ])
    }).collect();
    let kind = cx.snap.history_kind.clone();
    let kind_current = kind.clone();
    let filter = div().px(px(10.)).pt(px(3.)).pb(px(5.))
        .child(clickable(cx,
            div().h(px(28.)).w_full().flex().items_center().gap(px(6.)).px(px(8.))
                .rounded(px(7.)).border_1().border_color(p.border).bg(p.surface_muted)
                .child(label(history_kind_label(cx, &kind), 11., p.ink))
                .child(div().ml_auto().child(icon(IconName::ChevronDown, 12., p.ink_faint))),
            move || Intent::OpenContextMenu(
                Box::new(crate::ui::context_menu::ContextMenuTarget::HistoryKindPicker { current: kind_current.clone() }),
                52., 96.)));
    let mut body = div().flex().flex_col().gap(px(2.));
    if items.is_empty() {
        let (title_key, desc_key) = if kind == "all" {
            ("shell.emptyHistory", "shell.history.emptyDesc")
        } else {
            ("shell.noMatchHistory", "shell.history.emptyDesc")
        };
        body = body.child(empty_state(&cx.t(title_key), &cx.t(desc_key), cx.mode));
    }
    for item in &items {
        let id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = item.get("name").and_then(Value::as_str).unwrap_or("请求");
        let kind = item.get("kind").and_then(Value::as_str).unwrap_or("api");
        let ok = item.get("ok").and_then(Value::as_bool).unwrap_or(false);
        let status = item.get("status").and_then(Value::as_u64);
        let active = cx.snap.history_detail.as_ref().and_then(|d| d.get("id")).and_then(Value::as_str) == Some(id.as_str());
        let hid = id;
        let sub = format!("{kind} · {} · {} ms", status.map(|s| s.to_string()).unwrap_or_else(|| if ok { "ok" } else { "失败" }.into()), item.get("timeMs").and_then(Value::as_u64).unwrap_or(0));
        body = body.child(action_row(cx, name, &sub, active, move || Intent::HistoryOp(json!({ "op": "get", "id": hid.clone() }))));
    }
    let count_label = cx.t("shell.countHistory").replace("{count}", &items.len().to_string());
    let right = div().flex().items_center().gap(px(2.))
        .child(icon_button(cx, "history-refresh", IconName::RotateCcw, 24., 12., false, Some("刷新".into()),
            || Intent::HistoryOp(json!({ "op": "list", "refresh": true }))))
        .child(clickable(cx, div().px(px(6.)).py(px(3.)).text_size(px(10.)).font_weight(FontWeight::MEDIUM)
            .text_color(p.ink_faint).child(label("清空", 10., p.ink_faint)), || Intent::ClearHistory));
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col();
    col = col.child(filter);
    col = col.child(list_header(cx, count_label, right));
    if cx.snap.history_next_cursor.is_some() {
        col = col.child(div().px(px(10.)).pb(px(6.))
            .child(button(cx, "history-more", "加载更多", || Intent::HistoryOp(json!({ "op": "more" })))));
    }
    if let Some(stats) = &cx.snap.history_stats {
        let total = stats.get("total").and_then(Value::as_u64).or_else(|| stats.get("count").and_then(Value::as_u64)).unwrap_or(0);
        let size = stats.get("sizeBytes").and_then(Value::as_u64).unwrap_or(0);
        col = col.child(div().px(px(10.)).pb(px(6.))
            .child(label(format!("共 {total} 条 · {:.1} KB 加密存储", size as f64 / 1024.0), 9.5, p.ink_faint)));
    }
    col.child(list_scroll(cx, body))
}


#[cfg(test)]
mod sidebar_tests {
    use super::*;
    use std::collections::HashMap;
    use gpui_kit::component::input::InputState;
    use crate::workspace::WorkspaceSnapshot;

    #[test]
    fn request_row_hover_actions_dispatch_web_parity_ops() {
        assert!(matches!(request_row_action_intents("duplicate", "r1").as_slice(),
            [Intent::CollectionOp(v)] if v["op"] == "duplicate-request" && v["id"] == "r1"));
        assert!(matches!(request_row_action_intents("delete", "r1").as_slice(),
            [Intent::CollectionOp(v)] if v["op"] == "delete-request" && v["id"] == "r1"));
        assert!(request_row_action_intents("unknown", "r1").is_empty());
    }

    #[test]
    fn apis_tree_constructs_with_many_requests_and_folders() {
        let mut snap = WorkspaceSnapshot { loading: false, ..Default::default() };
        let mut items = Vec::new();
        for index in 0..120 {
            items.push(json!({
                "id": format!("r{index}"), "name": format!("接口 {index}"), "method": "GET",
                "url": format!("https://example.test/{index}"),
                "folder": if index % 3 == 0 { String::new() } else { format!("group-{}/sub-{}", index % 5, index % 4) },
            }));
        }
        snap.snapshot = json!({ "version": 1, "collections": [
            { "id": "c1", "name": "集合", "items": items }
        ], "environments": [], "settings": {} });
        let inputs: HashMap<String, gpui_kit::Entity<InputState>> = HashMap::new();
        let textareas = HashMap::new();
        let cx = Cx {
            snap: &snap, mode: ThemeMode::Light, view: SideView::Apis,
            detail_tab: crate::state::DetailTab::Debug,
            editor_tab: crate::state::EditorTab::Params,
            response_tab: crate::state::ResponseTab::Body,
            show_console: false, stacked: false, dispatch: None,
            inputs: &inputs, textareas: &textareas, var_menu: None,
            context_menu: None, window_width: 1280., window_height: 820.,
            split_h: None, split_v: None,
        };
        let _ = sidebar(&cx);
        let menu = crate::ui::context_menu::ContextMenuTarget::TreeRequest {
            collection_id: "c1".into(), request_id: "r1".into(),
            request_name: "接口 1".into(), folder: "".into(),
            folders: (0..20).map(|i| format!("group-{}/sub-{}", i % 5, i % 4)).collect(),
        };
        let menu_scroll = gpui_kit::ScrollHandle::default();
        let _ = crate::ui::context_menu::overlay(&cx, Some(&crate::ui::context_menu::ContextMenu {
            target: menu, x: 40., y: 40., highlight: None,
        }), &menu_scroll);
    }

    #[test]
    fn long_request_name_and_description_construct_without_status_badge() {
        let long_name = "非常长的接口名称用于验证自动换行与可读性-".repeat(6);
        let long_desc = "接口描述信息过长时也应该换行显示而不是被裁切-".repeat(6);
        let mut snap = WorkspaceSnapshot { loading: false, ..Default::default() };
        snap.snapshot = json!({ "version": 1, "collections": [
            { "id": "c1", "name": "集合", "items": [
                { "id": "r1", "name": long_name, "description": long_desc,
                  "doc": { "status": "deprecated" }, "method": "GET", "url": "https://example.test/long" }
            ]}
        ], "cases": [
            { "id": "case-1", "name": long_name, "description": long_desc, "group": "主流程" }
        ], "environments": [], "settings": { "sidebarWidth": 380. } });
        let inputs: HashMap<String, gpui_kit::Entity<InputState>> = HashMap::new();
        let textareas = HashMap::new();
        let cx = Cx {
            snap: &snap, mode: ThemeMode::Light, view: SideView::Apis,
            detail_tab: crate::state::DetailTab::Debug,
            editor_tab: crate::state::EditorTab::Params,
            response_tab: crate::state::ResponseTab::Body,
            show_console: false, stacked: false, dispatch: None,
            inputs: &inputs, textareas: &textareas, var_menu: None,
            context_menu: None, window_width: 1280., window_height: 820.,
            split_h: None, split_v: None,
        };
        let _ = sidebar(&cx);
        let cases_cx = Cx { view: SideView::Cases, ..cx };
        let _ = sidebar(&cases_cx);
        assert_eq!(super::super::sidebar_width(&snap), 380.);
    }

    #[test]
    fn row_visuals_distinguish_hover_current_multiselect_and_folder_expansion() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let p = palette(mode);
            let idle_req = row_visual(RowRole::Request, false, false, &p);
            let current_req = row_visual(RowRole::Request, true, false, &p);
            let multi_req = row_visual(RowRole::Request, false, true, &p);

            assert_eq!(idle_req.bg.a, 0., "idle rows stay on the sidebar surface");
            assert_eq!(idle_req.hover_bg, p.surface_hover, "hover uses the faint hover token");
            assert!(!idle_req.accent_bar, "unselected rows never draw the accent bar");
            assert_eq!(idle_req.weight, FontWeight::NORMAL);

            assert_eq!(current_req.bg, p.selection_bg, "current request uses the low-saturation selection fill");
            assert!(current_req.accent_bar, "current request draws the 2px left accent bar");
            assert_eq!(current_req.text, p.text_on_selection);
            assert_ne!(current_req.bg, p.brand[5], "selected fill is never the saturated brand-500");
            assert_eq!(current_req.weight, FontWeight::SEMIBOLD);

            assert_eq!(multi_req.bg, p.selection_bg, "multi-select uses the same calm selection tint");
            assert!(multi_req.accent_bar);
            assert_ne!(current_req.hover_bg, p.surface_hover, "hovering a selected row slightly deepens the tint");

            let expanded = row_visual(RowRole::Folder { expanded: true }, false, false, &p);
            let collapsed = row_visual(RowRole::Folder { expanded: false }, false, false, &p);
            assert_eq!(expanded.bg.a, 0., "expanded folders never paint a full blue background");
            assert_eq!(collapsed.bg.a, 0., "collapsed folders never paint a full blue background");
            assert_eq!(expanded.text, p.ink, "expanded folder label stays crisp dark ink");
            assert_eq!(expanded.icon, p.brand[5], "expanded folder icon is tinted brand");
            assert_eq!(expanded.hover_bg, p.surface_hover, "folder hover matches request hover");
            assert_ne!(collapsed.text, expanded.text, "expanded vs collapsed folders are visually distinct");
        }
    }

    #[test]
    fn focus_ring_is_soft_and_separate_from_selection_fill() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let p = palette(mode);
            assert_ne!(p.focus_ring, p.selection_bg);
            let style = super::super::widgets::focus_ring_style(
                gpui_kit::StyleRefinement::default(),
                &p,
            );
            assert_eq!(style.border_color, Some(p.focus_ring.into()));
            assert!(style.background.is_none(), "focus ring never fills the row background");
        }
    }
}
