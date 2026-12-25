//! Narrow icon rail + 272px contextual sidebar (collections tree or side-view
//! lists). Collection and request rows expose context actions, drag reorder
//! handles and selection checkboxes.

use gpui_kit::MouseButton;
use gpui_kit::prelude::*;
use gpui_kit::{Div, div, px};
use serde_json::{Value, json};

use crate::state::{Intent, SideView};
use crate::theme::{ThemeMode, method_color, palette};

use super::widgets::ScrollExt;
use super::Cx;
use gpui_kit::assets::IconName;
use super::widgets::{
    icon, button, clickable, clickable_many, clickable_tip, empty_state, hoverable, label, pill, raw_label, section_title, wrap};

pub fn rail(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let views = [
        (SideView::Apis, IconName::Braces, "apis", "接口视图"),
        (SideView::Cases, IconName::ListChecks, "cases", "测试用例"),
        (SideView::Scenarios, IconName::Workflow, "scenarios", "测试场景"),
        (SideView::Suites, IconName::Boxes, "suites", "测试套件"),
        (SideView::Models, IconName::Database, "models", "数据模型"),
        (SideView::Docs, IconName::FileText, "docs", "文档"),
        (SideView::History, IconName::Clock, "history", "运行历史"),
    ];
    let mut col = div().w(px(46.)).flex_shrink_0().flex().flex_col().items_center().gap(px(4.))
        .py(px(10.)).border_r_1().border_color(p.border).bg(p.surface_muted);
    for (item, symbol, key, tip) in views {
        let active = cx.view == item;
        let cell = div().w(px(34.)).h(px(34.)).rounded(px(8.))
            .border_1().border_color(if active { p.brand[3] } else { p.surface_muted })
            .bg(if active { p.brand[0] } else { p.surface_muted })
            .flex().items_center().justify_center()
            .child(icon(symbol, 15., if active { p.brand[6] } else { p.ink_faint }));
        col = col.child(clickable_tip(cx, cell, format!("rail-{key}"), tip, move || Intent::SetView(item)));
    }
    let theme = div().w(px(34.)).h(px(34.)).rounded(px(8.)).flex().items_center().justify_center()
        .child(icon(if cx.mode == ThemeMode::Dark { IconName::Sun } else { IconName::Moon }, 14., p.ink_faint));
    let about = div().w(px(34.)).h(px(34.)).rounded(px(8.)).flex().items_center().justify_center()
        .child(icon(IconName::Info, 14., p.ink_faint));
    let settings = div().w(px(34.)).h(px(34.)).rounded(px(8.)).flex().items_center().justify_center()
        .child(icon(IconName::Settings, 14., p.ink_faint));
    let theme_tip = if cx.mode == ThemeMode::Dark { "切换浅色模式" } else { "切换深色模式" };
    col.child(div().mt_auto().flex().flex_col().items_center().gap(px(4.))
        .child(clickable_tip(cx, theme, "rail-theme", theme_tip, || Intent::ToggleTheme))
        .child(clickable_tip(cx, about, "rail-about", "关于 Reqora", || Intent::OpenModal("about".into())))
        .child(clickable_tip(cx, settings, "rail-settings", "设置", || Intent::OpenModal("settings".into()))))
}

pub fn sidebar(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut col = div().w(px(272.)).flex_shrink_0().flex().flex_col()
        .border_r_1().border_color(p.border).bg(p.surface);
    col = col.child(clickable(cx,
        div().mx(px(10.)).mt(px(10.)).mb(px(8.)).h(px(30.))
            .flex().items_center().gap(px(8.)).px(px(9.))
            .rounded(px(7.)).border_1().border_color(p.border).bg(p.surface_muted)
            .child(label("搜索接口 / 用例 / 文档…", 11., p.ink_faint))
            .child(div().ml_auto().child(label("⌘K", 9.5, p.ink_faint))),
        || Intent::OpenModal("search".into())));
    let body = match cx.view {
        SideView::Apis => apis_tree(cx),
        SideView::Cases => cases_list(cx),
        SideView::Scenarios => scenarios_list(cx),
        SideView::Suites => suites_list(cx),
        SideView::Models => models_list(cx),
        SideView::Docs => docs_list(cx),
        SideView::History => history_list(cx),
    };
    col.child(body)
        .child(
            div().px(px(12.)).py(px(8.)).border_t_1().border_color(p.border)
                .flex().items_center().gap(px(8.))
                .child(div().w(px(7.)).h(px(7.)).rounded_full().bg(if cx.snap.error.is_some() { p.warn } else { p.ok }))
                .child(if let Some(name) = cx.snap.project.get("name").and_then(Value::as_str) { raw_label(name, 10., p.ink_soft) } else { label("默认项目", 10., p.ink_soft) })
                .child(div().ml_auto().child(clickable(cx, div().child(label("切换", 9.5, p.brand[6])), || Intent::OpenModal("project-switcher".into()))))
                .child(clickable(cx, div().child(label("同步", 9.5, p.ink_faint)), || Intent::OpenModal("sync-mode".into()))),
        )
}

fn apis_tree(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut body = div().flex_1().min_h(px(0.)).flex().flex_col();
    body = body.child(
        div().flex().items_center().gap(px(6.)).px(px(10.)).pb(px(6.))
            .child(label("集合", 10.5, p.ink_faint))
            .child(div().ml_auto().child(button(cx, "collection-new", "+ 新集合", || Intent::OpenModal("collection-create".into())))),
    );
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
    let collections = cx.snap.snapshot.get("collections").and_then(Value::as_array).cloned().unwrap_or_default();
    if collections.is_empty() {
        tree = tree.child(empty_state("暂无集合", "点击上方「+ 新集合」创建；可导入 Postman/OpenAPI/cURL", cx.mode));
    }
    for collection in &collections {
        let col_id = collection.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = collection.get("name").and_then(Value::as_str).unwrap_or("未命名集合").to_string();
        let items = collection.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
        let auth = collection.get("auth").cloned().unwrap_or_else(|| serde_json::json!({ "type": "none" }));
        let auth_type = auth.get("type").and_then(Value::as_str).unwrap_or("none").to_string();
        let has_auth = auth_type != "none";
        let collapsed = cx.snap.modal_fields.get(&format!("collection.collapsed.{col_id}")).map(String::as_str) == Some("1");
        let col_id_drag = col_id.clone();
        let target_id = format!("col:{col_id}");
        let drag_id = format!("col:{col_id}");
        let mut head = div().flex().items_center().gap(px(5.)).px(px(6.)).py(px(6.)).rounded(px(6.))
            .child(icon(IconName::EllipsisVertical, 9., p.ink_faint))
            .child(icon(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown }, 9.5, p.ink_faint))
            .child(div().flex_1().min_w(px(0.)).child(raw_label(name.clone(), 11.5, p.ink_soft)))
            .child(label(format!("{}", items.len()), 9.5, p.ink_faint));
        if has_auth {
            head = head.child(icon(IconName::KeyRound, 9.5, p.ink_faint));
        }
        // Hover-free compact action buttons (always visible for discoverability).
        let create_c = col_id.clone();
        head = head
            .child(clickable_many(cx, div().px(px(3.)).child(label("+", 12., p.ink_faint)), move || {
                vec![
                    Intent::SetModalField("request.createCollectionId".into(), create_c.clone()),
                    Intent::OpenModal("request-create".into()),
                ]
            }));
        let auth_c = col_id.clone();
        let auth_fields = |key: &str| auth.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        let auth_prefill = vec![
            Intent::SetModalField("collection.auth.id".into(), auth_c),
            Intent::SetModalField("collection.auth.type".into(), auth_type),
            Intent::SetModalField("collection.auth.token".into(), auth_fields("token")),
            Intent::SetModalField("collection.auth.username".into(), auth_fields("username")),
            Intent::SetModalField("collection.auth.password".into(), auth_fields("password")),
            Intent::SetModalField("collection.auth.key".into(), auth_fields("key")),
            Intent::SetModalField("collection.auth.value".into(), auth_fields("value")),
            Intent::OpenModal("collection-auth".into()),
        ];
        head = head.child(clickable_many(cx, div().px(px(3.)).child(icon(IconName::Lock, 10., p.ink_faint)), move || {
            auth_prefill.clone()
        }));
        let rename_c = col_id.clone();
        let rename_name = name.clone();
        head = head.child(clickable_many(cx, div().px(px(3.)).child(icon(IconName::Pencil, 10., p.ink_faint)), move || {
            vec![
                Intent::SetModalField("collection.rename.id".into(), rename_c.clone()),
                Intent::SetModalField("collection.rename.name".into(), rename_name.clone()),
                Intent::OpenModal("collection-rename".into()),
            ]
        }));
        let del_c = col_id.clone();
        let del_name = name.clone();
        head = head.child(clickable_many(cx, div().px(px(3.)).child(icon(IconName::X, 12., p.ink_faint)), move || {
            vec![
                Intent::SetModalField("collection.delete.id".into(), del_c.clone()),
                Intent::SetModalField("collection.delete.name".into(), del_name.clone()),
                Intent::OpenModal("confirm-delete-collection".into()),
            ]
        }));
        let head = hoverable(head, &p);
        let down = cx.dispatch.clone();
        let up = cx.dispatch.clone();
        let ctx = cx.dispatch.clone();
        let ctx_id = col_id.clone();
        let ctx_name = name;
        let drag_payload = drag_id;
        let head = head
            .on_mouse_down(MouseButton::Right, move |_, _, _| {
                if let Some(d) = &ctx {
                    d(Intent::SetModalField("collection.ctx.id".into(), ctx_id.clone()));
                    d(Intent::SetModalField("collection.ctx.name".into(), ctx_name.clone()));
                    d(Intent::OpenModal("collection-actions".into()));
                }
            })
            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                if let Some(d) = &down { d(Intent::BeginDrag(drag_payload.clone())); }
            })
            .on_mouse_up(MouseButton::Left, move |_, _, _| {
                if let Some(d) = &up { d(Intent::DropOn(target_id.clone())); }
            });
        let head = super::widgets::apply_click(head, super::widgets::on_intent(cx, {
            let id = col_id.clone();
            move || Intent::CollectionOp(json!({ "op": "toggle-expand", "id": id }))
        }));
        tree = tree.child(head);
        if collapsed { continue; }
        for item in &items {
            let id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let req_name = item.get("name").and_then(Value::as_str).unwrap_or("未命名请求").to_string();
            let method = item.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
            let active = cx.snap.active_tab.as_deref() == Some(id.as_str());
            let selected = cx.snap.selected_requests.iter().any(|x| x == &id);
            let target = format!("req:{id}");
            let drag = format!("req:{id}");
            let row = div().flex().items_center().gap(px(5.)).pl(px(14.)).pr(px(6.)).py(px(5.)).rounded(px(6.))
                .when(active, |el| el.bg(p.brand[0]))
                .when(selected, |el| el.bg(p.surface_sunken))
                .child(clickable(cx,
                    div().w(px(15.)).child(icon(if selected { IconName::SquareCheck } else { IconName::Square }, 10., if selected { p.brand[5] } else { p.ink_faint })),
                    {
                        let id = id.clone();
                        move || Intent::ToggleSelectRequest(id.clone())
                    }))
                .child(div().w(px(38.)).child(label(method.as_str(), 9., method_color(&method, cx.mode))))
                .child(div().flex_1().min_w(px(0.)).child(raw_label(req_name.as_str(), 11., if active { p.ink } else { p.ink_soft })))
                .child(icon(IconName::EllipsisVertical, 8.5, p.ink_faint));
            let mut row = hoverable(row, &p);
            let down = cx.dispatch.clone();
            let up = cx.dispatch.clone();
            let ctx = cx.dispatch.clone();
            let ctx_id = id.clone();
            let ctx_name = req_name;
            let ctx_col = col_id.clone();
            let drag_payload = drag;
            row = row
                .on_mouse_down(MouseButton::Right, move |_, _, _| {
                    if let Some(d) = &ctx {
                        d(Intent::SetModalField("request.ctx.id".into(), ctx_id.clone()));
                        d(Intent::SetModalField("request.ctx.name".into(), ctx_name.clone()));
                        d(Intent::SetModalField("request.ctx.collectionId".into(), ctx_col.clone()));
                        d(Intent::OpenModal("request-actions".into()));
                    }
                })
                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                    if let Some(d) = &down { d(Intent::BeginDrag(drag_payload.clone())); }
                })
                .on_mouse_up(MouseButton::Left, move |_, _, _| {
                    if let Some(d) = &up { d(Intent::DropOn(target.clone())); }
                });
            row = super::widgets::apply_click(row, super::widgets::on_intent(cx, move || {
                Intent::SelectRequest(id.clone())
            }));
            tree = tree.child(row);
        }
        let _ = col_id_drag;
    }
    body.child(tree)
}

fn list_header(cx: &Cx<'_>, title: &str, button_id: &'static str, button_text: &'static str, modal: &'static str) -> Div {
    let p = palette(cx.mode);
    div().flex().items_center().gap(px(6.)).px(px(10.)).pb(px(6.))
        .child(label(title, 10.5, p.ink_faint))
        .child(div().ml_auto().child(button(cx, button_id, button_text, move || Intent::OpenModal(modal.into()))))
}

fn action_row(cx: &Cx<'_>, name: &str, sub: &str, active: bool, make: impl Fn() -> Intent + Send + Sync + 'static) -> Div {
    let p = palette(cx.mode);
    clickable(cx,
        div().flex().flex_col().gap(px(2.)).px(px(8.)).py(px(6.)).rounded(px(6.))
            .when(active, |el| el.bg(p.brand[0]))
            .child(raw_label(name.to_string(), 11.5, if active { p.ink } else { p.ink_soft }))
            .child(raw_label(sub.to_string(), 9.5, p.ink_faint)),
        make)
}

fn list_scroll(cx: &Cx<'_>, mut body: Div) -> Div {
    let p = palette(cx.mode);
    if cx.snap.error.is_some() {
        body = body.child(div().mx(px(8.)).my(px(4.)).px(px(8.)).py(px(5.)).rounded(px(6.)).bg(p.danger_soft)
            .child(raw_label(cx.snap.error.clone().unwrap_or_default(), 10., p.danger)));
    }
    div().flex_1().min_h(px(0.)).scroll_y().px(px(6.)).child(body)
}

fn cases_list(cx: &Cx<'_>) -> Div {
    let cases = cx.snap.snapshot.get("cases").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut body = div().flex().flex_col().gap(px(3.));
    if cases.is_empty() {
        body = body.child(empty_state("暂无用例", "基于当前请求创建期望状态与断言", cx.mode));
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
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col();
    col = col.child(list_header(cx, "用例列表", "case-new", "+ 用例", "case-create"));
    col.child(list_scroll(cx, body))
}

fn scenarios_list(cx: &Cx<'_>) -> Div {
    let items = cx.snap.snapshot.get("scenarios").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut body = div().flex().flex_col().gap(px(3.));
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
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col();
    col = col.child(list_header(cx, "测试场景", "scenario-new", "+ 场景", "scenario-create"));
    col.child(list_scroll(cx, body))
}

fn suites_list(cx: &Cx<'_>) -> Div {
    let items = cx.snap.snapshot.get("suites").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut body = div().flex().flex_col().gap(px(3.));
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
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col();
    col = col.child(list_header(cx, "测试套件", "suite-new", "+ 套件", "suite-create"));
    col.child(list_scroll(cx, body))
}

fn models_list(cx: &Cx<'_>) -> Div {
    let items = cx.snap.snapshot.get("dataModels").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut body = div().flex().flex_col().gap(px(3.));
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
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col();
    col = col.child(list_header(cx, "数据模型", "model-new", "+ 模型", "model-create"));
    col.child(list_scroll(cx, body))
}

fn docs_list(cx: &Cx<'_>) -> Div {
    let pages = cx.snap.snapshot.get("docPages").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut body = div().flex().flex_col().gap(px(3.));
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
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col();
    col = col.child(list_header(cx, "文档页面", "doc-new", "+ 文档", "doc-create"));
    col = col.child(
        div().flex().items_center().gap(px(6.)).px(px(10.)).pb(px(6.))
            .child(button(cx, "doc-site", "分享站点", || Intent::DocOp(json!({ "op": "export-site" }))))
            .child(button(cx, "doc-code-tpl", "代码模板", || Intent::OpenModal("code-template".into())))
            .child(button(cx, "doc-public", "公共文档", || Intent::OpenModal("docs-page".into()))),
    );
    col.child(list_scroll(cx, body))
}

fn history_list(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let items = cx.snap.history_items.clone();
    let mut body = div().flex().flex_col().gap(px(3.));
    if items.is_empty() {
        body = body.child(empty_state("执行历史", "发送请求、运行用例/场景/压测后在此查看加密记录", cx.mode));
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
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col();
    col = col.child(
        div().flex().items_center().gap(px(6.)).px(px(10.)).pb(px(6.))
            .child(label("运行历史", 10.5, p.ink_faint))
            .child(div().ml_auto().flex().items_center().gap(px(4.))
                .child(button(cx, "history-refresh", "刷新", || Intent::HistoryOp(json!({ "op": "list", "refresh": true }))))
                .child(button(cx, "history-clear", "清空", || Intent::ClearHistory))),
    );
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
    let _ = wrap("", 10., p.ink_faint);
    let _ = pill("", p.ok, p.ok_soft);
    div()
}
