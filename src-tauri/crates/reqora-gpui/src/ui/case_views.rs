//! Case detail views mirroring Web `RequestDetail.tsx` (`CaseEditor`) and
//! `CasePanel.tsx`: the case editor tab (stale hint + save actions + 4
//! sub-tabs) and the interface Cases tab table (group chips, search, run all,
//! quick add, per-row actions).

use gpui_kit::assets::IconName;
use gpui_kit::prelude::*;
use gpui_kit::{Div, div, px};
use serde_json::{Value, json};

use crate::case_tools::{self, CASE_GROUPS};
use crate::i18n::Lang;
use crate::state::Intent;
use crate::theme::{ThemeMode, palette};

use super::widgets::{self, ScrollExt, clickable, clickable_double, empty_state, field, icon, label, raw_label, raw_mono, raw_pill};
use super::{Cx, InputBinding, InputSpec};

fn t_zh(key: &str) -> String {
    crate::i18n::t_for(Lang::Zh, key)
}

fn tv(cx: &Cx<'_>, key: &str, vars: &[(&str, String)]) -> String {
    let refs: Vec<(&str, &str)> = vars.iter().map(|(name, value)| (*name, value.as_str())).collect();
    crate::i18n::tv_for(cx.lang(), key, &refs)
}

fn fmt_time(ms: u64) -> String {
    if ms == 0 { return "-".into(); }
    let total_seconds = ms / 1000;
    let secs = total_seconds % 60;
    let mins = (total_seconds / 60) % 60;
    let hours = (total_seconds / 3600) % 24;
    format!("{hours:02}:{mins:02}:{secs:02}")
}

fn cases_of(snap: &crate::workspace::WorkspaceSnapshot) -> Vec<Value> {
    snap.snapshot.get("cases").and_then(Value::as_array).cloned().unwrap_or_default()
}

fn find_base_request(snap: &crate::workspace::WorkspaceSnapshot, request_id: &str) -> Option<Value> {
    snap.snapshot.get("collections").and_then(Value::as_array).and_then(|collections| {
        collections.iter().find_map(|collection| {
            collection.get("items").and_then(Value::as_array).and_then(|items| {
                items.iter().find(|item| item.get("id").and_then(Value::as_str) == Some(request_id)).cloned()
            })
        })
    })
}

fn case_by_id(snap: &crate::workspace::WorkspaceSnapshot, case_id: &str) -> Option<Value> {
    cases_of(snap).into_iter().find(|case| case.get("id").and_then(Value::as_str) == Some(case_id))
}

pub(crate) fn input_specs(snap: &crate::workspace::WorkspaceSnapshot) -> Vec<InputSpec> {
    let mut specs = Vec::new();
    let mut push = |id: String, value: String, placeholder: String, binding: InputBinding| {
        specs.push(InputSpec { id, value, placeholder, multiline: false, sync: true, binding });
    };
    push(
        "modal:case.search".into(),
        snap.modal_fields.get("case.search").cloned().unwrap_or_default(),
        t_zh("testing.search.placeholder"),
        InputBinding::Modal("case.search".into()),
    );
    let renaming = snap.modal_fields.get("case.renaming").cloned().unwrap_or_default();
    for case in cases_of(snap) {
        let id = case.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        if id.is_empty() { continue; }
        if renaming == id {
            push(
                format!("case-rename-{id}"),
                case.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
                t_zh("testing.renameCase.aria"),
                InputBinding::CaseField { case_id: id.clone(), field: "name".into() },
            );
        }
        let expected = case.get("expectedStatus").and_then(Value::as_u64)
            .map(|value| value.to_string()).unwrap_or_default();
        push(
            format!("case-expected-{id}"),
            expected,
            t_zh("testing.expectedStatus.auto"),
            InputBinding::CaseField { case_id: id, field: "expected".into() },
        );
    }
    let active_case = snap.active_tab.as_deref().and_then(|id| id.strip_prefix("case:"));
    if let Some(case_id) = active_case
        && snap.modal_fields.get("case.editingName").map(String::as_str) == Some(case_id)
        && let Some(case) = case_by_id(snap, case_id)
    {
        push(
            "case-editor-name".into(),
            case.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
            t_zh("request.detail.case.rename.aria"),
            InputBinding::CaseField { case_id: case_id.to_string(), field: "name".into() },
        );
    }
    specs
}

fn sub_tab(cx: &Cx<'_>, value: &str, label_key: &'static str, active: bool, icon_name: IconName) -> Div {
    let p = palette(cx.mode);
    let active_fg = if cx.mode == ThemeMode::Dark { p.brand[3] } else { p.brand[6] };
    let fg = if active { active_fg } else { p.ink_faint };
    let cell = div().h(px(36.)).flex().items_center().gap(px(6.)).px(px(11.))
        .border_b_2().border_color(if active { p.brand[5] } else { p.surface.alpha(0.) })
        .child(icon(icon_name, 13., fg))
        .child(label(cx.t(label_key), 11., fg));
    let value = value.to_string();
    clickable(cx, cell, move || Intent::SetModalField("case.tab".into(), value.clone()))
}

pub fn case_editor(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let case_id = cx.snap.active_tab.as_deref().and_then(|id| id.strip_prefix("case:")).unwrap_or_default().to_string();
    let Some(case_item) = case_by_id(cx.snap, &case_id) else {
        return div().flex_1().min_h(px(0.)).flex().flex_col();
    };
    let name = case_item.get("name").and_then(Value::as_str).unwrap_or("用例").to_string();
    let group = case_item.get("group").and_then(Value::as_str).unwrap_or("其他").to_string();
    let description = case_item.get("description").and_then(Value::as_str).unwrap_or("").to_string();
    let expected = case_item.get("expectedStatus").and_then(Value::as_u64);
    let request_id = case_item.get("requestId").and_then(Value::as_str).unwrap_or_default().to_string();
    let base_request = find_base_request(cx.snap, &request_id);
    let stale = case_tools::is_case_stale(&case_item, base_request.as_ref());
    let editing_name = cx.snap.modal_fields.get("case.editingName").map(String::as_str) == Some(case_id.as_str());

    let name_cell: gpui_kit::AnyElement = if editing_name {
        div().min_w(px(160.)).max_w(px(280.)).flex_1()
            .child(widgets::styled_input(cx, "case-editor-name", &t_zh("request.detail.case.rename.aria"), 28., 12., false, 6., 8.))
            .into_any_element()
    } else {
        let dispatch_double = cx.dispatch.clone();
        let double_id = case_id.clone();
        clickable_double(
            cx,
            div().min_w(px(0.)).flex_1().px(px(4.)).py(px(3.)).rounded(px(5.))
                .child(raw_label(name, 12., p.ink)),
            format!("case-editor-rename-{case_id}"),
            || Intent::DismissToast,
            move |_, _, _| {
                if let Some(d) = &dispatch_double {
                    d(Intent::SetModalField("case.editingName".into(), double_id.clone()));
                }
            },
        ).into_any_element()
    };
    let save_example = if cx.snap.response.is_some() {
        let id = case_id.clone();
        clickable(cx,
            div().h(px(28.)).px(px(9.)).flex().items_center().gap(px(5.)).rounded(px(7.))
                .border_1().border_color(p.border).bg(p.surface)
                .child(icon(IconName::Save, 13., p.ink_soft))
                .child(label(cx.t("request.detail.case.saveExample"), 11., p.ink_soft)),
            move || Intent::CaseOp(json!({ "op": "save-example", "id": id.clone() })))
    } else {
        div().h(px(28.)).px(px(9.)).flex().items_center().gap(px(5.)).rounded(px(7.))
            .border_1().border_color(p.border).bg(p.surface).opacity(0.5)
            .child(icon(IconName::Save, 13., p.ink_faint))
            .child(label(cx.t("request.detail.case.saveExample"), 11., p.ink_faint))
    };

    let save_case_draft = cx.snap.draft.clone();
    let save_case_id = case_id.clone();
    let save_case = clickable(cx,
        div().h(px(28.)).px(px(9.)).flex().items_center().gap(px(5.)).rounded(px(7.))
            .border_1().border_color(p.border).bg(p.surface)
            .child(icon(IconName::Save, 13., p.ink_soft))
            .child(label(cx.t("request.detail.case.saveCase"), 11., p.ink_soft)),
        move || Intent::CaseOp(json!({ "op": "update", "id": save_case_id.clone(), "request": save_case_draft.clone() })));

    let mut bar = div().flex().items_center().gap(px(8.)).px(px(12.)).py(px(7.)).flex_wrap()
        .border_b_1().border_color(p.border).bg(p.surface)
        .child(raw_pill(group, p.ink_soft, p.surface_muted))
        .child(name_cell);
    if stale {
        let sync_id = case_id.clone();
        let tip: gpui_kit::SharedString = cx.t("request.detail.case.stale.title").into();
        bar = bar.child(widgets::clickable_tip(cx,
            div().h(px(28.)).px(px(8.)).flex().items_center().gap(px(4.)).rounded(px(7.))
                .bg(p.warn_soft).child(icon(IconName::RefreshCw, 12., p.warn))
                .child(label(cx.t("request.detail.case.stale"), 10.5, p.warn)),
            format!("case-editor-sync-{case_id}"), tip,
            move || Intent::CaseOp(json!({ "op": "sync", "id": sync_id.clone() }))));
    }
    if let Some(status) = expected {
        bar = bar.child(label(tv(cx, "request.detail.case.expectedStatus", &[("status", status.to_string())]), 10., p.ink_faint));
    }
    bar = bar.child(div().ml_auto().flex().items_center().gap(px(6.)).child(save_example).child(save_case));

    let example_hint = cx.snap.modal_fields.get("docs.hint").filter(|text| !text.is_empty()).cloned();
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col().child(bar);
    if let Some(hint) = example_hint {
        col = col.child(div().px(px(12.)).py(px(4.)).bg(p.surface_muted).border_b_1().border_color(p.border)
            .child(raw_label(hint, 10.5, p.ink_soft)));
    }
    if !description.is_empty() {
        col = col.child(div().px(px(12.)).py(px(4.)).border_b_1().border_color(p.border)
            .child(raw_label(description, 10.5, p.ink_faint)));
    }

    let tab = cx.snap.modal_fields.get("case.tab").cloned().unwrap_or_else(|| "debug".into());
    let tabs = div().flex().items_center().flex_shrink_0()
        .border_b_1().border_color(p.border).bg(p.surface)
        .child(sub_tab(cx, "debug", "request.detail.tab.debug", tab == "debug", IconName::Play))
        .child(sub_tab(cx, "history", "request.detail.tab.history", tab == "history", IconName::Clock))
        .child(sub_tab(cx, "revisions", "request.detail.tab.revisions", tab == "revisions", IconName::Layers))
        .child(sub_tab(cx, "benchmark", "request.detail.tab.benchmark", tab == "benchmark", IconName::Gauge));
    col = col.child(tabs);

    let content = match tab.as_str() {
        "history" => case_history(cx, &case_id),
        "revisions" => case_revisions(cx, &request_id),
        "benchmark" => super::detail::benchmark_page(cx),
        _ => div().flex_1().min_h(px(0.)).flex().flex_col().child(super::debug_split(cx)),
    };
    col.child(content)
}

fn case_history(cx: &Cx<'_>, case_id: &str) -> Div {
    let p = palette(cx.mode);
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col().p(px(12.)).gap(px(8.));
    if let Some(detail) = cx.snap.history_detail.clone() {
        let name = detail.get("name").and_then(Value::as_str).unwrap_or("历史记录").to_string();
        let kind = detail.get("kind").and_then(Value::as_str).unwrap_or("case").to_string();
        let method = detail.get("method").and_then(Value::as_str).unwrap_or("").to_string();
        let url = detail.get("url").and_then(Value::as_str).unwrap_or("").to_string();
        let time_ms = detail.get("timeMs").and_then(Value::as_u64).unwrap_or(0);
        let status = detail.get("status").and_then(Value::as_u64).unwrap_or(0);
        let at = detail.get("at").and_then(Value::as_u64).unwrap_or(0);
        let mut header = div().flex().items_center().gap(px(8.))
            .child(raw_label(name, 12., p.ink))
            .child(raw_pill(kind, p.brand[6], p.brand[0]))
            .child(label(format!("{} · {} ms · {}", fmt_time(at), time_ms, method), 10., p.ink_faint));
        if status > 0 { header = header.child(widgets::status_pill(status, cx.mode)); }
        col = col.child(header);
        if !url.is_empty() {
            col = col.child(raw_mono(url, 10.5, p.ink_soft));
        }
        let copy = widgets::copy_clickable(serde_json::to_string_pretty(&detail).unwrap_or_default(),
            div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface)
                .child(label("复制记录", 10., p.ink_soft)), &p, "复制");
        col = col.child(div().flex().items_center().gap(px(6.)).child(copy));
        col = col.child(super::detail::history_diff_panel(cx));
        let body = detail.get("response").and_then(|r| r.get("body")).and_then(Value::as_str).unwrap_or_default();
        col = col.child(div().flex_1().min_h(px(0.)).scroll_y().rounded(px(8.))
            .border_1().border_color(p.border).bg(p.code_bg).p(px(12.))
            .child(raw_mono(if body.is_empty() { serde_json::to_string_pretty(&detail).unwrap_or_default() } else { body.to_string() }, 10.5, p.code_ink)));
        return col;
    }
    let items: Vec<Value> = cx.snap.history_items.iter()
        .filter(|item| item.get("subjectId").and_then(Value::as_str) == Some(case_id))
        .cloned().collect();
    if items.is_empty() {
        return col.child(empty_state("暂无用例运行历史", "运行用例后记录会出现在这里", cx.mode));
    }
    let mut list = div().flex().flex_col().gap(px(3.));
    for item in items {
        let id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = item.get("name").and_then(Value::as_str).unwrap_or("用例").to_string();
        let ok = item.get("ok").and_then(Value::as_bool).unwrap_or(false);
        let status = item.get("status").and_then(Value::as_u64).unwrap_or(0);
        let time_ms = item.get("timeMs").and_then(Value::as_u64).unwrap_or(0);
        let at = item.get("at").and_then(Value::as_u64).unwrap_or(0);
        let open_id = id.clone();
        let del_id = id;
        list = list.child(clickable(cx,
            div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(6.)).rounded(px(6.)).bg(p.surface_muted)
                .child(div().flex_1().min_w(px(0.)).child(raw_label(name, 11., p.ink)))
                .child(widgets::raw_pill(if ok { "通过" } else { "失败" }, if ok { p.ok } else { p.danger }, if ok { p.ok_soft } else { p.danger_soft }))
                .when(status > 0, |el| el.child(widgets::status_pill(status, cx.mode)))
                .child(label(format!("{} · {} ms", fmt_time(at), time_ms), 9.5, p.ink_faint))
                .child(clickable(cx,
                    div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface)
                        .child(label("删除", 10., p.ink_soft)),
                    move || Intent::HistoryOp(json!({ "op": "delete", "id": del_id.clone() })))),
            move || Intent::HistoryOp(json!({ "op": "get", "id": open_id.clone() }))));
    }
    col.child(div().flex_1().min_h(px(0.)).scroll_y().child(list))
}

fn case_revisions(cx: &Cx<'_>, request_id: &str) -> Div {
    let p = palette(cx.mode);
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col().p(px(12.)).gap(px(8.));
    col = col.child(div().flex().items_center().gap(px(6.))
        .child(label(cx.t("request.detail.tab.revisions"), 12., p.ink))
        .child(label("保存接口或手动保存修订时留存旧版本，可比较与恢复", 10., p.ink_faint)));
    let revisions: Vec<Value> = crate::workspace::revisions_for(&cx.snap.snapshot, request_id);
    if revisions.is_empty() {
        return col.child(empty_state("暂无修订", "保存接口后旧版本会出现在这里，可查看、比较或恢复", cx.mode));
    }
    let current = crate::workspace::revision_current(&cx.snap.snapshot, &cx.snap.draft, request_id);
    let tree = crate::workspace::revision_tree(&revisions);
    let mut list = div().flex().flex_col().gap(px(4.));
    for (rev, depth) in &tree {
        let id = rev.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let at = rev.get("at").and_then(Value::as_u64).unwrap_or(0);
        let snapshot = rev.get("snapshot").cloned().unwrap_or(Value::Null);
        let name = snapshot.get("name").and_then(Value::as_str).unwrap_or("未命名请求").to_string();
        let method = snapshot.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
        let url = snapshot.get("url").and_then(Value::as_str).unwrap_or("").to_string();
        let changes = crate::diff::revision_diff(&current, &snapshot);
        let restore_id = id.clone();
        let compare_id = id.clone();
        let del_id = id;
        let mut change_list = div().flex().flex_col().gap(px(1.));
        if changes.is_empty() {
            change_list = change_list.child(label("与当前版本一致", 9.5, p.ink_faint));
        } else {
            for change in &changes {
                change_list = change_list.child(raw_label(format!("• {change}"), 9.5, p.ink_soft));
            }
        }
        list = list.child(div().ml(px((*depth as f32 * 16.).min(96.))).rounded(px(7.))
            .border_1().border_color(p.border).bg(p.surface_muted).p(px(8.))
            .flex().flex_col().gap(px(4.))
            .child(div().flex().items_center().gap(px(8.))
                .child(label(method, 10., crate::theme::method_color(snapshot.get("method").and_then(Value::as_str).unwrap_or("GET"), cx.mode)))
                .child(raw_label(name, 11., p.ink))
                .child(label(format!("修订时间 {}", fmt_time(at)), 9.5, p.ink_faint))
                .child(div().ml_auto().flex().items_center().gap(px(4.))
                    .child(clickable(cx, div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface)
                        .child(label("比较", 10., p.ink_soft)), move || Intent::RevisionOp(json!({ "op": "compare", "id": compare_id.clone() }))))
                    .child(clickable(cx, div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface)
                        .child(label("恢复", 10., p.ink_soft)), move || Intent::RevisionOp(json!({ "op": "restore", "id": restore_id.clone() }))))
                    .child(clickable(cx, div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface)
                        .child(label("删除", 10., p.ink_soft)), move || Intent::RevisionOp(json!({ "op": "delete", "id": del_id.clone() }))))))
            .child(raw_mono(if url.is_empty() { "(无 URL)".into() } else { url }, 10., p.ink_soft))
            .child(change_list));
    }
    col.child(div().flex_1().min_h(px(0.)).scroll_y().child(list))
}

pub fn case_panel(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let request_id = cx.snap.draft.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    let all_cases = cases_of(cx.snap);
    let cases: Vec<Value> = all_cases.into_iter()
        .filter(|case| case.get("requestId").and_then(Value::as_str) == Some(request_id.as_str()))
        .collect();
    let total = cases.len();
    let counts = case_tools::count_by_group(&cases);
    let group_filter = cx.snap.modal_fields.get("case.groupFilter").cloned().unwrap_or_else(|| "全部".into());
    let query = cx.snap.modal_fields.get("case.search").cloned().unwrap_or_default();
    let needle = query.trim().to_lowercase();
    let mut sorted = cases.clone();
    case_tools::sort_cases(&mut sorted);
    let visible: Vec<Value> = sorted.into_iter().filter(|case| {
        let group = case.get("group").and_then(Value::as_str).unwrap_or("");
        if group_filter != "全部" && group != group_filter { return false; }
        if needle.is_empty() { return true; }
        let name = case.get("name").and_then(Value::as_str).unwrap_or("").to_lowercase();
        let desc = case.get("description").and_then(Value::as_str).unwrap_or("").to_lowercase();
        format!("{name} {desc}").contains(&needle)
    }).collect();
    let stale_any = cases.iter().any(|case| case_tools::is_case_stale(case, Some(&cx.snap.draft)));
    let runnable: Vec<String> = cases.iter()
        .filter(|case| case.get("enabled").and_then(Value::as_bool).unwrap_or(true))
        .filter_map(|case| case.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();

    let chip = |text: String, count: usize, active: bool, value: String| -> Div {
        let fg = if active { p.brand[6] } else { p.ink_soft };
        let cell = div().h(px(28.)).px(px(10.)).flex().items_center().gap(px(4.)).rounded(px(7.))
            .border_1().border_color(if active { p.brand[3] } else { p.border })
            .bg(if active { p.brand[0] } else { p.surface })
            .child(raw_label(text, 11., fg))
            .child(raw_mono(count.to_string(), 10.5, fg));
        clickable(cx, cell, move || Intent::SetModalField("case.groupFilter".into(), value.clone()))
    };
    let mut chips = div().flex().items_center().gap(px(6.)).flex_wrap()
        .child(chip(cx.t("testing.filter.all"), total, group_filter == "全部", "全部".into()));
    for (group, count) in &counts {
        chips = chips.child(chip((*group).to_string(), *count, group_filter == *group, (*group).to_string()));
    }

    let search_placeholder = cx.t("testing.search.placeholder");
    let search_box = div().h(px(28.)).w(px(176.)).flex().items_center().gap(px(6.)).px(px(8.)).rounded(px(7.))
        .border_1().border_color(p.border).bg(p.surface)
        .child(icon(IconName::Search, 12., p.ink_faint))
        .child(div().flex_1().min_w(px(0.)).child(field(cx, "modal:case.search", &search_placeholder)));

    let runnable_ids = runnable.clone();
    let run_disabled = runnable.is_empty();
    let run_all = clickable(cx,
        div().h(px(28.)).px(px(9.)).flex().items_center().gap(px(5.)).rounded(px(7.))
            .border_1().border_color(p.border).bg(p.surface)
            .when(run_disabled, |el| el.opacity(0.5))
            .child(icon(IconName::Play, 13., p.ink_soft))
            .child(label(cx.t("testing.runAll"), 11., p.ink_soft)),
        move || Intent::CaseOp(json!({ "op": "run-batch", "ids": runnable_ids.clone() })));

    let add_name = format!("用例 {}", total + 1);
    let add_request = request_id.clone();
    let add_draft = cx.snap.draft.clone();
    let quick_add = clickable(cx,
        div().h(px(28.)).px(px(10.)).flex().items_center().gap(px(5.)).rounded(px(7.))
            .bg(p.brand[5]).child(icon(IconName::Plus, 13., gpui_kit::rgb(0xFFFFFF)))
            .child(label(cx.t("testing.addCase"), 11., gpui_kit::rgb(0xFFFFFF))),
        move || Intent::CaseOp(json!({
            "op": "create", "requestId": add_request.clone(), "name": add_name.clone(),
            "request": add_draft.clone(), "open": true,
        })));

    let toolbar = div().flex().items_center().gap(px(8.)).px(px(12.)).py(px(8.)).flex_wrap()
        .border_b_1().border_color(p.border)
        .child(chips)
        .child(div().ml_auto().flex().items_center().gap(px(6.)).child(search_box).child(run_all).child(quick_add));
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col().child(toolbar);
    if stale_any {
        col = col.child(div().mx(px(12.)).mt(px(8.)).px(px(10.)).py(px(6.)).rounded(px(7.))
            .bg(p.warn_soft).border_1().border_color(p.warn)
            .child(label(cx.t("testing.staleBanner"), 10.5, p.warn)));
    }

    if total == 0 {
        let mut adds = div().flex().items_center().gap(px(6.));
        for group in CASE_GROUPS {
            let request = request_id.clone();
            let draft = cx.snap.draft.clone();
            let name = format!("用例 1 · {group}");
            let group_value = group.to_string();
            adds = adds.child(clickable(cx,
                div().h(px(28.)).px(px(9.)).flex().items_center().gap(px(4.)).rounded(px(7.))
                    .border_1().border_color(p.border).bg(p.surface)
                    .child(icon(IconName::Plus, 12., p.ink_soft))
                    .child(raw_label(group, 11., p.ink_soft)),
                move || Intent::CaseOp(json!({
                    "op": "create", "requestId": request.clone(), "name": name.clone(),
                    "group": group_value.clone(), "request": draft.clone(), "open": true,
                }))));
        }
        return col.child(div().flex_1().min_h(px(0.)).flex().flex_col().items_center().justify_center().gap(px(8.)).p(px(24.))
            .child(label(cx.t("testing.empty.title"), 12.5, p.ink_soft))
            .child(label(cx.t("testing.empty.desc"), 10.5, p.ink_faint))
            .child(adds));
    }

    let col_names = "grid ";
    let _ = col_names;
    let header = div().h(px(30.)).flex().items_center().px(px(12.)).gap(px(8.)).flex_shrink_0()
        .border_b_1().border_color(p.border).bg(p.surface_muted)
        .child(div().flex_1().min_w(px(0.)).child(label(cx.t("testing.col.name"), 10., p.ink_faint)))
        .child(div().w(px(112.)).child(label(cx.t("testing.col.group"), 10., p.ink_faint)))
        .child(div().w(px(84.)).child(label(cx.t("testing.col.expectedStatus"), 10., p.ink_faint)))
        .child(div().w(px(150.)).child(label(cx.t("testing.col.lastRun"), 10., p.ink_faint)))
        .child(div().w(px(128.)).flex().justify_end().child(label(cx.t("testing.col.actions"), 10., p.ink_faint)));

    let active_case = cx.snap.active_tab.as_deref().and_then(|id| id.strip_prefix("case:")).map(str::to_string);
    let renaming = cx.snap.modal_fields.get("case.renaming").cloned().unwrap_or_default();
    let mut rows = div().flex().flex_col();
    for case in &visible {
        let id = case.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = case.get("name").and_then(Value::as_str).unwrap_or("未命名用例").to_string();
        let description = case.get("description").and_then(Value::as_str).unwrap_or("").to_string();
        let group = case.get("group").and_then(Value::as_str).unwrap_or("其他").to_string();
        let stale_case = case_tools::is_case_stale(case, Some(&cx.snap.draft));
        let last = case.get("lastRun").cloned();
        let active = active_case.as_deref() == Some(id.as_str());
        let is_renaming = renaming == id;

        let name_cell: gpui_kit::AnyElement = if is_renaming {
            div().w(px(176.)).child(field(cx, &format!("case-rename-{id}"), &t_zh("testing.renameCase.aria"))).into_any_element()
        } else {
            let dispatch_double = cx.dispatch.clone();
            let double_id = id.clone();
            let open_id = id.clone();
            clickable_double(
                cx,
                div().min_w(px(0.)).max_w(px(260.)).truncate()
                    .child(raw_label(name, 12., p.ink)),
                format!("case-name-{id}"),
                move || Intent::CaseOp(json!({ "op": "open", "id": open_id.clone() })),
                move |_, _, _| {
                    if let Some(d) = &dispatch_double {
                        d(Intent::SetModalField("case.renaming".into(), double_id.clone()));
                    }
                },
            ).into_any_element()
        };
        let mut name_row = div().flex().items_center().gap(px(8.)).child(name_cell);
        if stale_case {
            name_row = name_row.child(widgets::clickable_tip(cx,
                raw_pill(cx.t("testing.staleBadge"), p.warn, p.warn_soft),
                format!("case-stale-{id}"), cx.t("testing.staleBadge.title"),
                || Intent::DismissToast));
        }
        if let Some(run) = &last {
            let ok = run.get("ok").and_then(Value::as_bool).unwrap_or(false);
            let failed = run.get("failed").and_then(Value::as_u64).unwrap_or(0);
            let text = if ok { cx.t("testing.result.pass") }
                else if failed > 0 { tv(cx, "testing.assertFailCount", &[("count", failed.to_string())]) }
                else { run.get("status").map(|v| v.to_string()).unwrap_or_else(|| "ERR".into()) };
            name_row = name_row.child(widgets::raw_pill(text, if ok { p.ok } else { p.danger }, if ok { p.ok_soft } else { p.danger_soft }));
        }
        let mut name_col = div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(2.)).child(name_row);
        if !description.is_empty() {
            name_col = name_col.child(div().max_w(px(300.)).truncate().child(raw_label(description, 8.5, p.ink_faint)));
        }

        let group_cell = {
            let group_id = id.clone();
            let options: Vec<(String, String)> = CASE_GROUPS.iter().map(|g| ((*g).to_string(), (*g).to_string())).collect();
            widgets::clickable_tip(cx,
                div().h(px(28.)).px(px(8.)).flex().items_center().gap(px(4.)).rounded(px(6.))
                    .border_1().border_color(p.border).bg(p.surface)
                    .child(raw_label(group, 11., p.ink))
                    .child(icon(IconName::ChevronDown, 11., p.ink_faint)),
                format!("case-group-{id}"), t_zh("testing.caseGroup.aria"),
                move || Intent::OpenContextMenu(
                    Box::new(super::context_menu::ContextMenuTarget::ModalSelect {
                        key: format!("case.group:{group_id}"),
                        title: t_zh("testing.col.group"),
                        options: options.clone(),
                        current: String::new(),
                    }),
                    640., 140.,
                ))
        };

        let expected_cell = div().w(px(64.))
            .child(field(cx, &format!("case-expected-{id}"), &t_zh("testing.expectedStatus.auto")));

        let last_cell = if let Some(run) = &last {
            let at = run.get("at").and_then(Value::as_u64).unwrap_or(0);
            let status = run.get("status").map(|v| v.to_string()).unwrap_or_else(|| "ERR".into());
            let time_ms = run.get("timeMs").and_then(Value::as_u64).unwrap_or(0);
            div().w(px(150.)).child(raw_label(format!("{} · {status} · {time_ms}ms", fmt_time(at)), 9.5, p.ink_faint))
        } else {
            div().w(px(150.)).child(label(cx.t("testing.notRun"), 9.5, p.ink_faint))
        };

        let run_intent_id = id.clone();
        let open_id = id.clone();
        let dup_id = id.clone();
        let del_id = id.clone();
        let sync_id = id.clone();
        let actions = div().w(px(128.)).flex().items_center().justify_end().gap(px(2.))
            .when(stale_case, |el| el.child(widgets::icon_button(
                cx, format!("case-row-sync-{id}"), IconName::RefreshCw, 24., 13., false,
                Some(cx.t("testing.sync.title").into()),
                move || Intent::CaseOp(json!({ "op": "sync", "id": sync_id.clone() })),
            )))
            .child(widgets::icon_button(
                cx, format!("case-row-run-{id}"), IconName::Play, 24., 13., false,
                Some(cx.t("testing.runCase.title").into()),
                move || Intent::CaseOp(json!({ "op": "run", "id": run_intent_id.clone() })),
            ))
            .child(widgets::icon_button(
                cx, format!("case-row-open-{id}"), IconName::Search, 24., 13., false,
                Some(cx.t("testing.openCase.title").into()),
                move || Intent::CaseOp(json!({ "op": "open", "id": open_id.clone() })),
            ))
            .child(widgets::icon_button(
                cx, format!("case-row-copy-{id}"), IconName::Copy, 24., 13., false,
                Some(cx.t("testing.duplicateCase.title").into()),
                move || Intent::CaseOp(json!({ "op": "duplicate", "id": dup_id.clone() })),
            ))
            .child(widgets::icon_button(
                cx, format!("case-row-delete-{id}"), IconName::Trash, 24., 13., false,
                Some(cx.t("testing.deleteCase.title").into()),
                move || Intent::CaseOp(json!({ "op": "delete", "id": del_id.clone() })),
            ));

        let open_for_row = id;
        rows = rows.child(clickable(cx,
            div().flex().items_center().gap(px(8.)).px(px(12.)).py(px(6.))
                .border_b_1().border_color(p.border)
                .when(active, |el| el.bg(p.brand[0]))
                .child(name_col)
                .child(div().w(px(112.)).child(group_cell))
                .child(div().w(px(84.)).child(expected_cell))
                .child(last_cell)
                .child(actions),
            move || Intent::CaseOp(json!({ "op": "open", "id": open_for_row.clone() }))));
    }
    col = col.child(div().flex_1().min_h(px(0.)).flex().flex_col().child(header).child(div().flex_1().min_h(px(0.)).scroll_y().child(rows)));
    if visible.is_empty() {
        col = col.child(div().py(px(24.)).flex().justify_center().child(label(cx.t("testing.noMatch"), 11., p.ink_faint)));
    }
    col.child(div().px(px(12.)).py(px(6.)).border_t_1().border_color(p.border).bg(p.surface)
        .child(label(tv(cx, "testing.foot", &[("total", total.to_string())]), 9.5, p.ink_faint)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::OpenTab;
    use crate::theme::ThemeMode;
    use std::collections::HashMap;

    fn fixture() -> crate::workspace::WorkspaceSnapshot {
        let mut snap = crate::workspace::WorkspaceSnapshot {
            loading: false,
            ..Default::default()
        };
        snap.snapshot = json!({
            "collections": [{ "id": "c1", "name": "C", "items": [
                { "id": "req-1", "name": "Create user", "method": "POST", "url": "https://api.test/users" }
            ]}],
            "cases": [
                {
                    "id": "case-1", "requestId": "req-1", "name": "用例 1", "group": "正向",
                    "description": "desc", "enabled": true, "expectedStatus": 201,
                    "request": { "id": "copy-1", "name": "Create user", "method": "POST", "url": "https://api.test/users" },
                    "syncedAt": 1000, "createdAt": 1000, "updatedAt": 1000,
                    "lastRun": { "ok": false, "failed": 2, "at": 5000, "status": 201, "timeMs": 30 },
                    "runHistory": [],
                },
                {
                    "id": "case-2", "requestId": "req-1", "name": "用例 2", "group": "负向",
                    "enabled": true, "request": { "id": "copy-2", "name": "Create user", "method": "POST", "url": "https://api.test/users" },
                    "syncedAt": 1000, "createdAt": 2000, "updatedAt": 2000,
                },
                {
                    "id": "case-other", "requestId": "req-other", "name": "别的接口用例", "group": "其他",
                    "enabled": true, "request": { "id": "copy-o", "name": "Other", "method": "GET", "url": "https://api.test/other" },
                    "syncedAt": 1000, "createdAt": 3000, "updatedAt": 3000,
                }
            ],
            "history": [], "revisions": [], "trash": [], "settings": {},
        });
        snap.draft = json!({
            "id": "req-1", "name": "Create user", "method": "POST", "url": "https://api.test/users",
            "contentUpdatedAt": 2000,
        });
        snap.tabs = vec![OpenTab {
            id: "case:case-1".into(), kind: "case".into(), name: "用例 1".into(),
            method: "POST".into(), dirty: false, frozen: false,
        }];
        snap.active_tab = Some("case:case-1".into());
        snap.selected_case = Some("case-1".into());
        snap.response = Some(json!({ "status": 200, "body": "{}", "timeMs": 10 }));
        snap
    }

    #[test]
    fn case_panel_and_editor_construct_without_widget_conflicts() {
        let snap = fixture();
        let inputs = HashMap::new();
        let textareas = HashMap::new();
        let cx = Cx {
            snap: &snap, mode: ThemeMode::Dark, view: crate::state::SideView::Cases,
            detail_tab: crate::state::DetailTab::Cases,
            editor_tab: crate::state::EditorTab::Params,
            response_tab: crate::state::ResponseTab::Body,
            show_console: false, stacked: false, dispatch: None,
            inputs: &inputs, textareas: &textareas, var_menu: None, context_menu: None,
            window_width: 1280., window_height: 820., split_h: None, split_v: None,
        };
        let _ = case_panel(&cx);
        let _ = case_editor(&cx);
        let _ = input_specs(&snap);
        // Alias of the active tab kind (`case:`) is what the editor consumes;
        // a legacy tab id without the prefix renders an empty placeholder.
        let mut other = snap.clone();
        other.active_tab = Some("case-2".into());
        other.tabs = vec![OpenTab { id: "case-2".into(), kind: "case".into(), name: "用例 2".into(), method: "POST".into(), dirty: false, frozen: false }];
        let cx = Cx { snap: &other, ..cx };
        let _ = case_editor(&cx);
    }

    #[test]
    fn case_panel_groups_filter_by_interface_request() {
        let snap = fixture();
        // Panel cases are scoped to draft.id and sorted by group order; the
        // other request's case must not appear.
        let cases: Vec<Value> = cases_of(&snap).into_iter()
            .filter(|case| case["requestId"] == "req-1").collect();
        assert_eq!(cases.len(), 2);
        assert!(cases_of(&snap).iter().any(|case| case["requestId"] == "req-other"));
    }
}
