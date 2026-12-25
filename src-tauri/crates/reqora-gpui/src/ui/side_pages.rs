//! Full workspace pages for the non-API side views: Scenarios, Suites,
//! Models and Docs (Cases and History reuse the detail pages).

use gpui_kit::prelude::*;
use gpui_kit::{Div, div, px};
use serde_json::{Value, json};

use crate::state::{Intent, SideView};
use crate::theme::{method_color, palette};

use super::widgets::ScrollExt;
use super::Cx;
use super::detail;
use gpui_kit::assets::IconName;
use super::widgets::{
    icon,
    area_box, button, clickable_many, empty_state, field, label, mono, pill, section_title, status_pill,
    wrap,
};

fn page_shell(cx: &Cx<'_>, title: &str, hint: &str, actions: Div) -> Div {
    let p = palette(cx.mode);
    div().flex_1().min_w(px(0.)).min_h(px(0.)).flex().flex_col().bg(p.surface)
        .child(
            div().flex().items_center().gap(px(10.)).px(px(16.)).py(px(11.))
                .border_b_1().border_color(p.border)
                .child(label(title.to_string(), 14., p.ink))
                .child(label(hint.to_string(), 10.5, p.ink_faint))
                .child(div().ml_auto().child(actions)),
        )
}

pub fn view_page(cx: &Cx<'_>) -> Div {
    match cx.view {
        SideView::Scenarios => scenarios_page(cx),
        SideView::Suites => suites_page(cx),
        SideView::Models => models_page(cx),
        SideView::Docs => docs_page(cx),
        SideView::History => page_shell(cx, "运行历史", "本机加密 SQLite 历史库", div())
            .child(detail::history_page(cx)),
        SideView::Cases => page_shell(cx, "接口用例", "用例可单条/批量运行并保留运行历史", div())
            .child(detail::cases_page(cx)),
        SideView::Apis => div(),
    }
}

fn scenarios_page(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let scenarios = cx.snap.snapshot.get("scenarios").and_then(Value::as_array).cloned().unwrap_or_default();
    let selected = cx.snap.selected_scenario.clone()
        .or_else(|| scenarios.first().and_then(|s| s.get("id")).and_then(Value::as_str).map(str::to_string));
    let actions = div().flex().items_center().gap(px(6.))
        .child(button(cx, "scenario-create-page", "+ 新建场景", || Intent::OpenModal("scenario-create".into())));
    let mut body = div().flex_1().min_h(px(0.)).flex().flex_col();
    let Some(scenario) = selected.as_deref().and_then(|id| scenarios.iter().find(|s| s.get("id").and_then(Value::as_str) == Some(id))).cloned() else {
        return page_shell(cx, "测试场景", "跨接口编排、变量提取与断言", actions)
            .child(empty_state("暂无场景", "创建场景后添加接口/用例/等待/数据库步骤，运行查看逐步报告", cx.mode));
    };
    let scenario_id = scenario.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    let name = scenario.get("name").and_then(Value::as_str).unwrap_or("未命名场景").to_string();
    let desc = scenario.get("description").and_then(Value::as_str).unwrap_or("").to_string();
    let steps = scenario.get("steps").and_then(Value::as_array).cloned().unwrap_or_default();
    let name_for_edit = name.clone();
    let desc_for_edit = desc.clone();
    let scenario_for_edit = scenario_id.clone();
    let run_scenario = scenario_id.clone();
    let add_scenario = scenario_id.clone();
    let step_url = cx_url(&cx.snap.draft);
    let step_method = cx_method(&cx.snap.draft);
    body = body.child(
        div().flex().items_center().gap(px(8.)).px(px(16.)).py(px(9.)).border_b_1().border_color(p.border)
            .child(label(name, 13., p.ink))
            .child(label(if desc.is_empty() { "（无描述）".to_string() } else { desc }, 10.5, p.ink_faint))
            .child(div().ml_auto().flex().items_center().gap(px(6.))
                .child(clickable_many(cx,
                    div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface_muted)
                        .child(label("编辑场景", 10., p.ink_soft)),
                    move || vec![
                        Intent::SetModalField("scenario.edit.id".into(), scenario_for_edit.clone()),
                        Intent::SetModalField("scenario.edit.name".into(), name_for_edit.clone()),
                        Intent::SetModalField("scenario.edit.desc".into(), desc_for_edit.clone()),
                        Intent::OpenModal("scenario-edit".into()),
                    ]))
                .child(clickable_many(cx,
                    div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.brand[3]).bg(p.brand[0])
                        .child(label("+ 添加步骤", 10., p.brand[6])),
                    move || vec![
                        Intent::SetModalField("step.scenarioId".into(), add_scenario.clone()),
                        Intent::SetModalField("step.id".into(), "".into()),
                        Intent::SetModalField("step.name".into(), "".into()),
                        Intent::SetModalField("step.kind".into(), "inline".into()),
                        Intent::SetModalField("step.url".into(), step_url.clone()),
                        Intent::SetModalField("step.method".into(), step_method.clone()),
                        Intent::SetModalField("step.waitMs".into(), "1000".into()),
                        Intent::SetModalField("step.caseId".into(), "".into()),
                        Intent::SetModalField("step.dbUrl".into(), "".into()),
                        Intent::SetModalField("step.dbSql".into(), "select 1".into()),
                        Intent::OpenModal("step-edit".into()),
                    ]))
                .child(button(cx, "scenario-run", "运行场景", move || Intent::ScenarioOp(json!({
                    "op": "run", "id": run_scenario.clone(),
                }))))));
    if let Some(report) = scenario.get("lastRun").cloned() {
        let passed = report.get("passed").and_then(Value::as_u64).unwrap_or(0);
        let failed = report.get("failed").and_then(Value::as_u64).unwrap_or(0);
        let skipped = report.get("skipped").and_then(Value::as_u64).unwrap_or(0);
        let time_ms = report.get("timeMs").and_then(Value::as_u64).unwrap_or(0);
        body = body.child(
            div().px(px(16.)).py(px(8.)).border_b_1().border_color(p.border).bg(p.surface_muted)
                .flex().items_center().gap(px(8.))
                .child(label("最近运行", 10.5, p.ink_soft))
                .child(pill(format!("通过 {passed}"), p.ok, p.ok_soft))
                .child(pill(format!("失败 {failed}"), p.danger, p.danger_soft))
                .child(pill(format!("跳过 {skipped}"), p.ink_faint, p.surface))
                .child(label(format!("总耗时 {time_ms} ms"), 10., p.ink_faint)),
        );
    }
    body = body.child(div().px(px(16.)).py(px(8.)).child(label(format!("步骤 · {}", steps.len()), 11., p.ink_soft)));
    if steps.is_empty() {
        body = body.child(empty_state("暂无步骤", "点击「+ 添加步骤」，支持当前接口、用例、等待、数据库", cx.mode));
    }
    let mut list = div().flex().flex_col().gap(px(6.)).px(px(16.)).pb(px(16.));
    let last_steps = scenario.get("lastRun").and_then(|r| r.get("steps")).and_then(Value::as_array).cloned().unwrap_or_default();
    for (index, step) in steps.iter().enumerate() {
        let step_id = step.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let step_name = step.get("name").and_then(Value::as_str).unwrap_or("步骤").to_string();
        let enabled = step.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let continue_on_failure = step.get("continueOnFailure").and_then(Value::as_bool).unwrap_or(false);
        let source = step.get("source").cloned().unwrap_or_else(|| json!({}));
        let kind = source.get("kind").and_then(Value::as_str).unwrap_or("inline").to_string();
        let source_desc = match kind.as_str() {
            "wait" => format!("等待 {} ms", source.get("ms").and_then(Value::as_u64).unwrap_or(0)),
            "case" => format!("引用用例 {}", source.get("caseId").and_then(Value::as_str).unwrap_or("")),
            "db" => format!("数据库 {} · {}", source.get("db").and_then(|d| d.get("url")).and_then(Value::as_str).unwrap_or(""), source.get("db").and_then(|d| d.get("sql")).and_then(Value::as_str).unwrap_or("")),
            _ => {
                let req = source.get("request").cloned().unwrap_or(Value::Null);
                format!("{} {}", req.get("method").and_then(Value::as_str).unwrap_or("GET"), req.get("url").and_then(Value::as_str).unwrap_or(""))
            }
        };
        let extracts = step.get("extracts").and_then(Value::as_array).cloned().unwrap_or_default();
        let edit_step = step_id.clone();
        let toggle_step = step_id.clone();
        let remove_step = step_id.clone();
        let remove_scenario = scenario_id.clone();
        let extract_scenario = scenario_id.clone();
        let extract_step = step_id.clone();
        let edit_name = step_name.clone();
        let edit_kind = kind.clone();
        let edit_case_id = source.get("caseId").and_then(Value::as_str).unwrap_or("").to_string();
        let edit_wait = source.get("ms").and_then(Value::as_u64).unwrap_or(1000).to_string();
        let edit_db_url = source.get("db").and_then(|d| d.get("url")).and_then(Value::as_str).unwrap_or("").to_string();
        let edit_db_sql = source.get("db").and_then(|d| d.get("sql")).and_then(Value::as_str).unwrap_or("select 1").to_string();
        let inline_req = source.get("request").cloned().unwrap_or(Value::Null);
        let edit_url = inline_req.get("url").and_then(Value::as_str).unwrap_or("").to_string();
        let edit_method = inline_req.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
        let edit_scenario = scenario_id.clone();
        let mut card = div().rounded(px(8.)).border_1().border_color(p.border).bg(p.surface_muted).p(px(10.))
            .flex().flex_col().gap(px(6.))
            .child(div().flex().items_center().gap(px(8.))
                .child(label(format!("#{}", index + 1), 10., p.ink_faint))
                .child(label(step_name, 11.5, p.ink))
                .child(pill(kind, p.brand[6], p.brand[0]))
                .when(!enabled, |el| el.child(pill("已停用", p.ink_faint, p.surface)))
                .when(continue_on_failure, |el| el.child(pill("失败继续", p.warn, p.warn_soft)))
                .child(div().ml_auto().flex().items_center().gap(px(4.))
                    .child(clickable_many(cx,
                        div().px(px(7.)).py(px(3.)).rounded(px(4.)).border_1().border_color(p.border).bg(p.surface)
                            .child(label(if enabled { "停用" } else { "启用" }, 9.5, p.ink_soft)),
                        move || vec![Intent::ScenarioOp(json!({
                            "op": "update-step", "scenarioId": toggle_step.clone(), "stepId": toggle_step.clone(),
                            "name": "", "enabled": !enabled,
                        }))]))
                    .child(clickable_many(cx,
                        div().px(px(7.)).py(px(3.)).rounded(px(4.)).border_1().border_color(p.border).bg(p.surface)
                            .child(label("编辑", 9.5, p.ink_soft)),
                        move || vec![
                            Intent::SetModalField("step.scenarioId".into(), edit_scenario.clone()),
                            Intent::SetModalField("step.id".into(), edit_step.clone()),
                            Intent::SetModalField("step.name".into(), edit_name.clone()),
                            Intent::SetModalField("step.kind".into(), edit_kind.clone()),
                            Intent::SetModalField("step.caseId".into(), edit_case_id.clone()),
                            Intent::SetModalField("step.waitMs".into(), edit_wait.clone()),
                            Intent::SetModalField("step.dbUrl".into(), edit_db_url.clone()),
                            Intent::SetModalField("step.dbSql".into(), edit_db_sql.clone()),
                            Intent::SetModalField("step.url".into(), edit_url.clone()),
                            Intent::SetModalField("step.method".into(), edit_method.clone()),
                            Intent::OpenModal("step-edit".into()),
                        ]))
                    .child(clickable_many(cx,
                        div().px(px(7.)).py(px(3.)).rounded(px(4.)).border_1().border_color(p.border).bg(p.surface)
                            .child(label("删除", 9.5, p.danger)),
                        move || vec![Intent::ScenarioOp(json!({
                            "op": "remove-step", "scenarioId": remove_scenario.clone(), "stepId": remove_step.clone(),
                        }))]))))
            .child(div().flex().items_center().gap(px(6.))
                .child(mono(source_desc, 10.5, p.code_ink))
                .child(div().ml_auto().child(clickable_many(cx,
                    div().px(px(7.)).py(px(3.)).rounded(px(4.)).border_1().border_color(p.border).bg(p.surface)
                        .child(label("+ 提取变量", 9.5, p.brand[6])),
                    move || vec![
                        Intent::SetModalField("extract.scenarioId".into(), extract_scenario.clone()),
                        Intent::SetModalField("extract.stepId".into(), extract_step.clone()),
                        Intent::SetModalField("extract.var".into(), "".into()),
                        Intent::SetModalField("extract.source".into(), "json".into()),
                        Intent::SetModalField("extract.path".into(), "$.data.id".into()),
                        Intent::OpenModal("extract-add".into()),
                    ]))));
        for extract in &extracts {
            let extract_id = extract.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let var = extract.get("varName").and_then(Value::as_str).unwrap_or("");
            let source = extract.get("source").and_then(Value::as_str).unwrap_or("json");
            let path = extract.get("path").and_then(Value::as_str).unwrap_or("");
            let r_scenario = scenario_id.clone();
            let r_step = step_id.clone();
            card = card.child(div().flex().items_center().gap(px(6.)).pl(px(10.))
                .child(label("↳", 10., p.ink_faint))
                .child(div().flex().items_center().gap(px(4.))
                    .child(label(var, 10., p.code_ink))
                    .child(icon(IconName::ArrowLeft, 9., p.ink_faint))
                    .child(mono(format!("{source}:{path}"), 10., p.code_ink)))
                .child(div().ml_auto().child(clickable_many(cx,
                    div().px(px(5.)).child(icon(IconName::X, 11., p.ink_faint)),
                    move || vec![Intent::ScenarioOp(json!({
                        "op": "remove-extract", "scenarioId": r_scenario.clone(),
                        "stepId": r_step.clone(), "extractId": extract_id.clone(),
                    }))]))));
        }
        if let Some(report) = last_steps.iter().find(|r| r.get("stepId").and_then(Value::as_str) == Some(step_id.as_str())) {
            let ok = report.get("ok").and_then(Value::as_bool).unwrap_or(false);
            let skipped = report.get("skipped").and_then(Value::as_bool).unwrap_or(false);
            let time = report.get("timeMs").and_then(Value::as_u64).unwrap_or(0);
            let status = report.get("status").and_then(Value::as_u64);
            let mut line = div().flex().items_center().gap(px(6.)).pt(px(4.)).border_t_1().border_color(p.border)
                .child(if skipped { pill("跳过", p.ink_faint, p.surface) } else if ok { pill("通过", p.ok, p.ok_soft) } else { pill("失败", p.danger, p.danger_soft) });
            if let Some(status) = status
                && status > 0 {
                    line = line.child(status_pill(status, cx.mode));
                }
            line = line.child(label(format!("{time} ms"), 9.5, p.ink_faint));
            if let Some(note) = report.get("note").and_then(Value::as_str)
                && !note.is_empty() {
                    line = line.child(label(note.to_string(), 9.5, p.ink_faint));
                }
            if let Some(error) = report.get("error").and_then(Value::as_str)
                && !error.is_empty() {
                    line = line.child(label(error.to_string(), 9.5, p.danger));
                }
            card = card.child(line);
            if let Some(body) = report.get("body").and_then(Value::as_str).filter(|b| !b.is_empty()) {
                card = card.child(mono(body.chars().take(300).collect::<String>(), 9.5, p.ink_soft));
            }
        }
        list = list.child(card);
    }
    body.child(div().flex_1().min_h(px(0.)).scroll_y().child(list))
}

fn cx_url(draft: &Value) -> String {
    draft.get("url").and_then(Value::as_str).unwrap_or("").to_string()
}

fn cx_method(draft: &Value) -> String {
    draft.get("method").and_then(Value::as_str).unwrap_or("GET").to_string()
}

fn suites_page(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let suites = cx.snap.snapshot.get("suites").and_then(Value::as_array).cloned().unwrap_or_default();
    let cases = cx.snap.snapshot.get("cases").and_then(Value::as_array).cloned().unwrap_or_default();
    let scenarios = cx.snap.snapshot.get("scenarios").and_then(Value::as_array).cloned().unwrap_or_default();
    let selected = cx.snap.selected_suite.clone()
        .or_else(|| suites.first().and_then(|s| s.get("id")).and_then(Value::as_str).map(str::to_string));
    let actions = div().flex().items_center().gap(px(6.))
        .child(button(cx, "suite-create-page", "+ 新建套件", || Intent::OpenModal("suite-create".into())));
    let Some(suite) = selected.as_deref().and_then(|id| suites.iter().find(|s| s.get("id").and_then(Value::as_str) == Some(id))).cloned() else {
        return page_shell(cx, "测试套件", "组合用例与场景批量运行并输出报告", actions)
            .child(empty_state("暂无套件", "新建套件后添加用例或场景成员，一键运行全部", cx.mode));
    };
    let suite_id = suite.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    let name = suite.get("name").and_then(Value::as_str).unwrap_or("未命名套件").to_string();
    let desc = suite.get("description").and_then(Value::as_str).unwrap_or("").to_string();
    let items = suite.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
    let edit_id = suite_id.clone();
    let edit_name = name.clone();
    let edit_desc = desc.clone();
    let run_id = suite_id.clone();
    let delete_suite = suite_id.clone();
    let mut body = div().flex_1().min_h(px(0.)).flex().flex_col();
    body = body.child(
        div().flex().items_center().gap(px(8.)).px(px(16.)).py(px(9.)).border_b_1().border_color(p.border)
            .child(label(name, 13., p.ink))
            .child(label(if desc.is_empty() { "（无描述）".to_string() } else { desc }, 10.5, p.ink_faint))
            .child(div().ml_auto().flex().items_center().gap(px(6.))
                .child(clickable_many(cx,
                    div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface_muted)
                        .child(label("编辑套件", 10., p.ink_soft)),
                    move || vec![
                        Intent::SetModalField("suite.edit.id".into(), edit_id.clone()),
                        Intent::SetModalField("suite.edit.name".into(), edit_name.clone()),
                        Intent::SetModalField("suite.edit.desc".into(), edit_desc.clone()),
                        Intent::OpenModal("suite-edit".into()),
                    ]))
                .child(clickable_many(cx,
                    div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.danger).bg(p.danger_soft)
                        .child(label("删除套件", 10., p.danger)),
                    move || vec![
                        Intent::SetModalField("suite.delete.id".into(), delete_suite.clone()),
                        Intent::OpenModal("confirm-delete-suite".into()),
                    ]))
                .child(button(cx, "suite-run", "运行套件", move || Intent::SuiteOp(json!({
                    "op": "run", "id": run_id.clone(),
                }))))));
    let mut add_case_row = div().flex().items_center().gap(px(5.)).flex_wrap();
    for case in &cases {
        let case_id = case.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let case_name = case.get("name").and_then(Value::as_str).unwrap_or("用例").to_string();
        let sid = suite_id.clone();
        let rid = case_id;
        add_case_row = add_case_row.child(clickable_many(cx,
            div().px(px(7.)).py(px(3.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface_muted)
                .child(label(format!("+ {case_name}"), 9.5, p.ink_soft)),
            move || vec![Intent::SuiteOp(json!({
                "op": "add-item", "suiteId": sid.clone(), "kind": "case", "refId": rid.clone(),
            }))]));
    }
    let mut add_scenario_row = div().flex().items_center().gap(px(5.)).flex_wrap();
    for scenario in &scenarios {
        let scenario_id = scenario.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let scenario_name = scenario.get("name").and_then(Value::as_str).unwrap_or("场景").to_string();
        let sid = suite_id.clone();
        let rid = scenario_id;
        add_scenario_row = add_scenario_row.child(clickable_many(cx,
            div().px(px(7.)).py(px(3.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface_muted)
                .child(label(format!("+ {scenario_name}"), 9.5, p.ink_soft)),
            move || vec![Intent::SuiteOp(json!({
                "op": "add-item", "suiteId": sid.clone(), "kind": "scenario", "refId": rid.clone(),
            }))]));
    }
    body = body.child(
        div().px(px(16.)).py(px(8.)).border_b_1().border_color(p.border).flex().flex_col().gap(px(5.))
            .child(div().flex().items_center().gap(px(6.))
                .child(label("添加用例:", 10., p.ink_faint)).child(add_case_row))
            .child(div().flex().items_center().gap(px(6.))
                .child(label("添加场景:", 10., p.ink_faint)).child(add_scenario_row)));
    let mut list = div().flex().flex_col().gap(px(4.)).px(px(16.)).py(px(8.));
    if items.is_empty() {
        list = list.child(label("套件暂无成员，点击上方条目添加", 10.5, p.ink_faint));
    }
    let report_items = suite.get("lastRun").and_then(|r| r.get("items")).and_then(Value::as_array).cloned().unwrap_or_default();
    for item in &items {
        let item_id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let kind = item.get("kind").and_then(Value::as_str).unwrap_or("case").to_string();
        let ref_id = item.get("refId").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = if kind == "case" {
            cases.iter().find(|c| c.get("id").and_then(Value::as_str) == Some(ref_id.as_str()))
                .and_then(|c| c.get("name")).and_then(Value::as_str).unwrap_or("用例（引用已失效）").to_string()
        } else {
            scenarios.iter().find(|s| s.get("id").and_then(Value::as_str) == Some(ref_id.as_str()))
                .and_then(|s| s.get("name")).and_then(Value::as_str).unwrap_or("场景（引用已失效）").to_string()
        };
        let last = report_items.iter().find(|r| r.get("itemId").and_then(Value::as_str) == Some(item_id.as_str()));
        let sid = suite_id.clone();
        let remove_id = item_id.clone();
        list = list.child(div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(6.)).rounded(px(6.)).bg(p.surface_muted)
            .child(pill(kind, p.brand[6], p.brand[0]))
            .child(label(name, 11., p.ink))
            .child(mono(ref_id, 9., p.ink_faint))
            .when(last.is_some(), |el| {
                let last = last.cloned().unwrap_or(Value::Null);
                let ok = last.get("ok").and_then(Value::as_bool).unwrap_or(false);
                let skipped = last.get("skipped").and_then(Value::as_bool).unwrap_or(false);
                el.child(if skipped { pill("跳过", p.ink_faint, p.surface) } else if ok { pill("通过", p.ok, p.ok_soft) } else { pill("失败", p.danger, p.danger_soft) })
                    .child(label(format!("{} ms", last.get("timeMs").and_then(Value::as_u64).unwrap_or(0)), 9.5, p.ink_faint))
            })
            .child(div().ml_auto().child(clickable_many(cx,
                div().px(px(6.)).child(icon(IconName::X, 12., p.ink_faint)),
                move || vec![Intent::SuiteOp(json!({
                    "op": "remove-item", "suiteId": sid.clone(), "itemId": remove_id.clone(),
                }))]))));
    }
    body = body.child(list);
    if let Some(report) = suite.get("lastRun").cloned() {
        let total = report.get("total").and_then(Value::as_u64).unwrap_or(0);
        let passed = report.get("passed").and_then(Value::as_u64).unwrap_or(0);
        let failed = report.get("failed").and_then(Value::as_u64).unwrap_or(0);
        let skipped = report.get("skipped").and_then(Value::as_u64).unwrap_or(0);
        let time_ms = report.get("timeMs").and_then(Value::as_u64).unwrap_or(0);
        body = body.child(div().px(px(16.)).py(px(9.)).border_t_1().border_color(p.border).bg(p.surface_muted)
            .flex().items_center().gap(px(8.))
            .child(label("套件报告", 11., p.ink_soft))
            .child(label(format!("共 {total} 项"), 10., p.ink_faint))
            .child(pill(format!("通过 {passed}"), p.ok, p.ok_soft))
            .child(pill(format!("失败 {failed}"), p.danger, p.danger_soft))
            .child(pill(format!("跳过 {skipped}"), p.ink_faint, p.surface))
            .child(label(format!("总耗时 {time_ms} ms"), 10., p.ink_faint)));
    }
    body
}

fn models_page(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let models = cx.snap.snapshot.get("dataModels").and_then(Value::as_array).cloned().unwrap_or_default();
    let selected = cx.snap.selected_model.clone()
        .or_else(|| models.first().and_then(|m| m.get("id")).and_then(Value::as_str).map(str::to_string));
    let model_name = format!("数据模型 {}", cx.snap.generation);
    let actions = div().flex().items_center().gap(px(6.))
        .child(button(cx, "model-create-page", "+ 新建模型", move || Intent::ModelOp(json!({
            "op": "create", "name": model_name.clone(), "schemaText": "{\n  \"type\": \"object\",\n  \"properties\": {}\n}",
        }))));
    let Some(model) = selected.as_deref().and_then(|id| models.iter().find(|m| m.get("id").and_then(Value::as_str) == Some(id))).cloned() else {
        return page_shell(cx, "数据模型", "JSON Schema 定义、示例生成与导出", actions)
            .child(empty_state("暂无模型", "新建模型，或使用「由示例生成」粘贴 JSON 自动推断 Schema", cx.mode));
    };
    let id = model.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    let name = model.get("name").and_then(Value::as_str).unwrap_or("数据模型").to_string();
    let schema_text = model.get("schemaText").and_then(Value::as_str).unwrap_or("{}").to_string();
    let schema_valid = serde_json::from_str::<Value>(&schema_text).is_ok();
    let export_id = id.clone();
    let gen_id = id.clone();
    let gen_name = name.clone();
    let del_id = id;
    let mut body = div().flex_1().min_h(px(0.)).flex().flex_col().gap(px(8.)).p(px(16.));
    body = body.child(div().flex().items_center().gap(px(8.))
        .child(label(name, 13., p.ink))
        .child(if schema_valid { pill("Schema 合法", p.ok, p.ok_soft) } else { pill("Schema JSON 非法", p.danger, p.danger_soft) })
        .child(div().ml_auto().flex().items_center().gap(px(6.))
            .child(clickable_many(cx,
                div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.brand[3]).bg(p.brand[0])
                    .child(label("由示例生成", 10., p.brand[6])),
                move || vec![
                    Intent::SetModalField("model.gen.id".into(), gen_id.clone()),
                    Intent::SetModalField("model.gen.name".into(), gen_name.clone()),
                    Intent::SetModalField("model.gen.sample".into(), "{\n  \"id\": 1,\n  \"name\": \"demo\",\n  \"tags\": [\"a\"]\n}".into()),
                    Intent::OpenModal("model-generate".into()),
                ]))
            .child(button(cx, "model-export", "导出 Schema", move || Intent::ModelOp(json!({
                "op": "export", "id": export_id.clone(),
            }))))
            .child(clickable_many(cx,
                div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.danger).bg(p.danger_soft)
                    .child(label("删除模型", 10., p.danger)),
                move || vec![
                    Intent::SetModalField("model.delete.id".into(), del_id.clone()),
                    Intent::OpenModal("confirm-delete-model".into()),
                ]))));
    body = body.child(div().flex().items_center().gap(px(8.))
        .child(div().w(px(70.)).child(label("名称", 10.5, p.ink_soft)))
        .child(div().flex_1().child(field(cx, "model.name", "模型名称"))));
    body = body.child(div().flex().items_center().gap(px(8.))
        .child(div().w(px(70.)).child(label("描述", 10.5, p.ink_soft)))
        .child(div().flex_1().child(field(cx, "model.description", "描述"))));
    body = body.child(label("JSON Schema（实时保存）", 10.5, p.ink_soft));
    body = body.child(arrow_flex(area_box(cx, "model.schema", 320.)));
    body
}

fn arrow_flex(child: Div) -> Div {
    div().flex_1().min_h(px(160.)).flex().flex_col().child(child)
}

fn docs_page(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let pages = cx.snap.snapshot.get("docPages").and_then(Value::as_array).cloned().unwrap_or_default();
    let selected = cx.snap.selected_doc.clone()
        .or_else(|| pages.first().and_then(|d| d.get("id")).and_then(Value::as_str).map(str::to_string));
    let actions = div().flex().items_center().gap(px(6.))
        .child(button(cx, "doc-create-page", "+ 新建文档", || Intent::OpenModal("doc-create".into())))
        .child(button(cx, "doc-export-page", "分享站点", || Intent::DocOp(json!({ "op": "export-site" }))));
    let Some(page) = selected.as_deref().and_then(|id| pages.iter().find(|d| d.get("id").and_then(Value::as_str) == Some(id))).cloned() else {
        return page_shell(cx, "文档", "编辑文档、预览 Markdown、生成静态只读站点", actions)
            .child(empty_state("暂无文档", "新建文档页后在此编辑正文并实时预览，或导出静态站点", cx.mode));
    };
    let id = page.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    let title = page.get("title").and_then(Value::as_str).unwrap_or("未命名文档").to_string();
    let body_text = page.get("body").and_then(Value::as_str).unwrap_or("").to_string();
    let del_id = id;
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col().p(px(16.)).gap(px(8.));
    col = col.child(div().flex().items_center().gap(px(8.))
        .child(label(title, 13., p.ink))
        .child(div().ml_auto().flex().items_center().gap(px(6.))
            .child(button(cx, "doc-code-template", "代码模板", || Intent::OpenModal("code-template".into())))
            .child(clickable_many(cx,
                div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.danger).bg(p.danger_soft)
                    .child(label("删除文档", 10., p.danger)),
                move || vec![
                    Intent::SetModalField("doc.delete.id".into(), del_id.clone()),
                    Intent::OpenModal("confirm-delete-doc".into()),
                ]))));
    col = col.child(div().flex().items_center().gap(px(8.))
        .child(div().w(px(48.)).child(label("标题", 10., p.ink_soft)))
        .child(div().flex_1().child(field(cx, "doc.title", "文档标题")))
        .child(div().w(px(40.)).child(label("Slug", 10., p.ink_soft)))
        .child(div().w(px(150.)).child(field(cx, "doc.slug", "api-guide")))
        .child(div().w(px(48.)).child(label("分组", 10., p.ink_soft)))
        .child(div().w(px(120.)).child(field(cx, "doc.group", "指南"))));
    let mut panes = div().flex_1().min_h(px(0.)).flex().gap(px(10.));
    panes = panes.child(div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(4.))
        .child(label("Markdown 编辑", 10.5, p.ink_soft))
        .child(div().flex_1().min_h(px(0.)).flex().flex_col().child(area_box(cx, "doc.body", 400.))));
    panes = panes.child(div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(4.))
        .child(label("实时预览", 10.5, p.ink_soft))
        .child(div().flex_1().min_h(px(0.)).scroll_y()
            .rounded(px(6.)).border_1().border_color(p.border).bg(p.surface_muted).p(px(12.))
            .child(render_markdown(&body_text, cx.mode))));
    col.child(panes)
}

fn render_markdown(text: &str, mode: crate::theme::ThemeMode) -> Div {
    let p = palette(mode);
    let mut col = div().flex().flex_col().gap(px(4.));
    let mut in_code = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            col = col.child(mono(line.to_string(), 10.5, p.code_ink));
        } else if let Some(rest) = trimmed.strip_prefix("# ") {
            col = col.child(label(rest.to_string(), 16., p.ink));
        } else if let Some(rest) = trimmed.strip_prefix("## ") {
            col = col.child(label(rest.to_string(), 13., p.ink));
        } else if let Some(rest) = trimmed.strip_prefix("- ") {
            col = col.child(div().pl(px(8.)).child(label(format!("• {rest}"), 11., p.ink_soft)));
        } else if trimmed.is_empty() {
            col = col.child(div().h(px(4.)));
        } else {
            col = col.child(label(line.to_string(), 11., p.ink_soft));
        }
    }
    col
}

#[allow(dead_code)]
fn _keep(cx: &Cx<'_>) -> Div {
    let _ = section_title("", &palette(cx.mode));
    let _ = wrap("", 10., palette(cx.mode).ink_faint);
    let _ = method_color("GET", cx.mode);
    let _ = field(cx, "", "");
    let _ = super::widgets::area_box(cx, "", 80.);
    div()
}
