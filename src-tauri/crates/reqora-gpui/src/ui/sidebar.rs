//! Narrow icon rail + 272px contextual sidebar (collections tree or side-view
//! lists). Mirrors Web `ActivityRail.tsx` / `Sidebar.tsx`: `.wb-rail`,
//! `.wb-sidebar-search`, `.wb-section-head`, `.wb-tree-group`,
//! `.wb-tree-row`, `.wb-sidebar-foot`.

use gpui_kit::MouseButton;
use gpui_kit::prelude::*;
use gpui_kit::component::input::Input;
use gpui_kit::{BoxShadow, Div, FontWeight, div, px};
use serde_json::{Value, json};

use crate::state::{Intent, SideView};
use crate::theme::{Palette, ThemeMode, method_color, palette};

use super::Cx;
use super::widgets::ScrollExt;
use gpui_kit::assets::IconName;
use super::widgets::{
    icon, icon_button, mini_badge, raw_label, raw_mono, raw_text, section_title, button, empty_state,
    clickable, clickable_many, clickable_tip, clickable_tip_many, clickable_double, apply_click,
    focus_visible, on_intent, label,
};

fn action_icon(p: &Palette, name: IconName) -> Div {
    div().w(px(24.)).h(px(24.)).flex().flex_shrink_0().items_center().justify_center().rounded(px(7.))
        .child(icon(name, 12., p.ink_faint))
}

pub fn rail(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let active_fg = if cx.mode == ThemeMode::Dark { p.brand[3] } else { p.brand[6] };
    let views = [
        (SideView::Apis, IconName::Boxes, "apis", "core.view.apis"),
        (SideView::Cases, IconName::TestTube, "cases", "core.view.cases"),
        (SideView::Scenarios, IconName::ListChecks, "scenarios", "core.view.scenarios"),
        (SideView::Models, IconName::Component, "models", "core.view.models"),
        (SideView::Docs, IconName::FileText, "docs", "core.view.docs"),
        (SideView::History, IconName::Clock, "history", "core.view.history"),
    ];
    let mut top = div().flex().flex_col().items_center().gap(px(2.));
    for (item, symbol, key, tip_key) in views {
        let active = cx.view == item;
        let cell = div().w(px(32.)).h(px(32.)).rounded(px(8.))
            .bg(if active { p.brand[0] } else { p.surface_muted.alpha(0.) })
            .flex().items_center().justify_center()
            .child(icon(symbol, 17., if active { active_fg } else { p.ink_faint }));
        top = top.child(clickable_tip(cx, cell, format!("rail-{key}"), cx.t(tip_key), move || Intent::SetView(item)));
    }
    let theme_tip = cx.t(if cx.mode == ThemeMode::Dark { "shell.toLightTheme" } else { "shell.toDarkTheme" });
    let about_tip = cx.t("shell.about");
    let settings_tip = cx.t("shell.settings");
    let theme = div().w(px(32.)).h(px(32.)).rounded(px(8.)).flex().items_center().justify_center()
        .child(icon(if cx.mode == ThemeMode::Dark { IconName::Sun } else { IconName::Moon }, 17., p.ink_faint));
    let about = div().w(px(32.)).h(px(32.)).rounded(px(8.)).flex().items_center().justify_center()
        .child(icon(IconName::Info, 17., p.ink_faint));
    let settings = div().w(px(32.)).h(px(32.)).rounded(px(8.)).flex().items_center().justify_center()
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
    let mut col = div().w(px(272.)).flex_shrink_0().flex().flex_col()
        .border_r_1().border_color(p.border).bg(p.surface);
    col = col.child(search_input(cx));
    let body = match cx.view {
        SideView::Apis => apis_tree(cx),
        SideView::Cases => cases_list(cx),
        SideView::Scenarios => scenarios_list(cx),
        SideView::Suites => suites_list(cx),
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
    let status_text = crate::i18n::localize_text(super::status_state_text(cx.snap));
    let state_color = if cx.snap.error.is_some() { p.warn } else if cx.snap.is_sending { p.brand[6] } else { p.ok };
    let halo: gpui_kit::Hsla = state_color.into();
    let case_count = cx.snap.snapshot.get("cases").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
    let mut text = div().min_w(px(0.)).flex_1().overflow_hidden()
        .child(raw_text(format!("Reqora {version} · {status_text}"), 10., p.ink_faint, FontWeight::NORMAL));
    if case_count > 0 {
        let badge = cx.t("shell.caseBadge").replace("{count}", &case_count.to_string());
        text = text.child(raw_text(badge, 10., p.ink_faint, FontWeight::NORMAL));
    }
    div().flex_shrink_0().border_t_1().border_color(p.border).bg(p.surface_muted)
        .px(px(10.)).pt(px(9.)).pb(px(10.))
        .child(div().flex().items_center().gap(px(8.))
            .child(div().w(px(7.)).h(px(7.)).rounded_full().bg(state_color)
                .shadow(vec![BoxShadow::new(px(0.), px(0.), halo.alpha(0.13)).spread_radius(px(3.))]))
            .child(text))
}

fn section_label(label_text: String, p: &Palette) -> Div {
    div().flex_1().min_w(px(0.)).child(raw_text(label_text, 10., p.ink_faint, FontWeight::BOLD))
}

/// One sidebar list row (`.wb-tree-row`): 11.5px, hover/active states.
fn action_row(cx: &Cx<'_>, name: &str, sub: &str, active: bool, make: impl Fn() -> Intent + Send + Sync + 'static) -> Div {
    let p = palette(cx.mode);
    let hover_bg = p.hover;
    let row = div().flex().flex_col().gap(px(2.)).px(px(8.)).py(px(6.)).rounded(px(6.))
        .when(active, |el| el.bg(p.brand[0]))
        .hover(move |style| style.bg(hover_bg))
        .child(raw_text(name.to_string(), 11.5, if active { p.brand[7] } else { p.ink_soft },
            if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }))
        .child(raw_text(sub.to_string(), 9.5, p.ink_faint, FontWeight::NORMAL));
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
    let hover_bg = p.hover;
    let collections = cx.snap.snapshot.get("collections").and_then(Value::as_array).cloned().unwrap_or_default();
    let total_items: usize = collections.iter()
        .map(|col| col.get("items").and_then(Value::as_array).map(Vec::len).unwrap_or(0))
        .sum();
    let count_label = cx.t("shell.countApis").replace("{count}", &total_items.to_string());
    let head = div().flex().items_center().gap(px(4.)).pt(px(10.)).pl(px(12.)).pr(px(12.)).pb(px(5.))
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
            div().mx(px(10.)).mb(px(6.)).px(px(8.)).py(px(5.)).rounded(px(6.)).bg(p.brand[0]).border_1().border_color(p.brand[3])
                .flex().items_center().gap(px(6.))
                .child(label(format!("已选 {} 项", ids.len()), 10., p.brand[6]))
                .child(div().ml_auto().child(clickable(cx,
                    div().child(label("批量编辑", 10., p.brand[6])),
                    move || Intent::OpenModal("bulk-edit".into())))),
        );
    }
    let mut tree = div().flex_1().min_h(px(0.)).scroll_y().px(px(6.));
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
        let mut head_cell = div().flex_1().min_w(px(0.)).flex().items_center().gap(px(5.))
            .px(px(6.)).py(px(6.)).rounded(px(6.))
            .text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink_soft)
            .child(icon(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown }, 14., p.ink_faint))
            .child(icon(IconName::Folder, 14., p.brand[5]))
            .child(div().flex_1().min_w(px(0.)).overflow_hidden().child(raw_text(name.clone(), 11., p.ink_soft, FontWeight::SEMIBOLD)))
            .child(mini_badge(items.len().to_string(), &p));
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
            let n = name.clone();
            move || vec![
                Intent::SetModalField("collection.delete.id".into(), c.clone()),
                Intent::SetModalField("collection.delete.name".into(), n.clone()),
                Intent::OpenModal("confirm-delete-collection".into()),
            ]
        });
        let actions = div().flex().items_center().opacity(0.)
            .group_hover(group_id.clone(), |style| style.opacity(1.))
            .child(new_req).child(new_folder).child(auth_btn).child(delete_btn);
        let down = cx.dispatch.clone();
        let up = cx.dispatch.clone();
        let drag_payload = format!("col:{col_id}");
        let target_id = format!("col:{col_id}");
        let head = div().flex().items_center().gap(px(1.))
            .group(group_id)
            .child(head_cell)
            .child(actions)
            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                if let Some(d) = &down { d(Intent::BeginDrag(drag_payload.clone())); }
            })
            .on_mouse_up(MouseButton::Left, move |_, _, _| {
                if let Some(d) = &up { d(Intent::DropOn(target_id.clone())); }
            });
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
            let mut folder_row = div().flex().items_center().gap(px(7.))
                .pl(px(22. + (depth as f32 - 1.) * 12.)).pr(px(8.)).py(px(6.)).rounded(px(6.))
                .hover(move |style| style.bg(hover_bg))
                .child(icon(if collapsed_f { IconName::ChevronRight } else { IconName::ChevronDown }, 12., p.ink_faint))
                .child(icon(IconName::Folder, 14., p.ink_faint))
                .child(div().flex_1().min_w(px(0.)).overflow_hidden()
                    .child(raw_text(folder_label, 11.5, p.ink_faint, FontWeight::NORMAL)))
                .child(mini_badge(subtree_count.to_string(), &p));
            folder_row = apply_click(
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
    body.child(tree)
}

fn request_row(cx: &Cx<'_>, col_id: &str, item: &Value, folder_depth: usize) -> Div {
    let p = palette(cx.mode);
    let hover_bg = p.hover;
    let id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    let req_name = item.get("name").and_then(Value::as_str).unwrap_or("未命名请求").to_string();
    let method = item.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
    let active = cx.snap.active_tab.as_deref() == Some(id.as_str());
    let selected = cx.snap.selected_requests.iter().any(|x| x == &id);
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
            if selected { p.brand[5] } else { p.ink_faint }))
    };
    let mut row = div().flex().items_center().gap(px(7.))
        .pl(px(22. + folder_depth as f32 * 12.)).pr(px(8.)).py(px(6.)).rounded(px(6.))
        .group(group_id)
        .when(active, |el| el.bg(p.brand[0]))
        .when(selected && !active, |el| el.bg(p.surface_sunken))
        .when(!active, |el| el.hover(move |style| style.bg(hover_bg)))
        .child(checkbox)
        .child(div().w(px(42.)).flex_shrink_0().flex().justify_center()
            .child(raw_mono(method.clone(), 9.5, method_color(&method, cx.mode)).font_weight(FontWeight::EXTRA_BOLD)))
        .child(div().flex_1().min_w(px(0.)).overflow_hidden()
            .child(raw_text(req_name.clone(), 11.5, if active { p.brand[7] } else { p.ink_soft },
                if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })));
    if let Some(status) = item.get("doc").and_then(|doc| doc.get("status")).and_then(Value::as_str)
        && !status.trim().is_empty()
    {
        row = row.child(mini_badge(status.to_string(), &p));
    }
    let down = cx.dispatch.clone();
    let up = cx.dispatch.clone();
    let ctx = cx.dispatch.clone();
    let ctx_id = id.clone();
    let ctx_name = req_name;
    let ctx_col = col_id.to_string();
    let ctx_parent = item.get("folder").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let ctx_collection = cx.snap.snapshot.get("collections").and_then(Value::as_array)
        .and_then(|cols| cols.iter().find(|c| c.get("id").and_then(Value::as_str) == Some(col_id)));
    let ctx_folders = ctx_collection.map(crate::ui::context_menu::folder_paths).unwrap_or_default();
    let drag_payload = format!("req:{id}");
    let target = format!("req:{id}");
    apply_click(
        focus_visible(row.tab_index(0), &p),
        on_intent(cx, move || Intent::SelectRequest(id.clone())),
    )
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
    div().flex().items_center().gap(px(4.)).pt(px(10.)).pl(px(12.)).pr(px(12.)).pb(px(5.))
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

#[allow(dead_code)]
fn _keep(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let _ = section_title("", &p);
    let _ = mini_badge("", &p);
    let _ = clickable_many(cx, div(), Vec::new);
    div()
}
