//! Detail subpages for the API workspace: Docs, History, Revisions, Cases,
//! Benchmark and Mock. Every action delegates to a workspace/engine intent.

use gpui_kit::prelude::*;
use gpui_kit::{Div, div, px};
use serde_json::{Value, json};

use crate::state::{DetailTab, Intent};
use crate::theme::{method_color, palette};

use super::widgets::ScrollExt;
use super::Cx;
use gpui_kit::assets::IconName;
use super::widgets::{
    button, clickable, clickable_many, copy_clickable, empty_state, field, hoverable, icon, label, mono, pill,
    raw_label, raw_mono, section_title, status_pill, wrap,
};

fn parse_u64(cx: &Cx<'_>, key: &str, default: u64) -> u64 {
    cx.snap.modal_fields.get(key).and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(default)
}

fn fmt_time(ms: u64) -> String {
    if ms == 0 {
        return "-".into();
    }
    // Millisecond epoch rendered as a locale-neutral UTC-ish HH:MM:SS.
    let total_seconds = ms / 1000;
    let secs = total_seconds % 60;
    let mins = (total_seconds / 60) % 60;
    let hours = (total_seconds / 3600) % 24;
    format!("{hours:02}:{mins:02}:{secs:02}")
}

fn action_bar() -> Div {
    div().flex().items_center().gap(px(6.)).flex_wrap()
}

fn small_action(cx: &Cx<'_>, text: &str, intents: Vec<Intent>) -> Div {
    let p = palette(cx.mode);
    clickable_many(cx,
        div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface_muted)
            .child(label(text.to_string(), 10., p.ink_soft)),
        move || intents.clone())
}

fn request_doc_markdown(draft: &Value) -> String {
    let name = draft.get("name").and_then(Value::as_str).unwrap_or("未命名请求");
    let method = draft.get("method").and_then(Value::as_str).unwrap_or("GET");
    let url = draft.get("url").and_then(Value::as_str).unwrap_or("");
    let mut out = format!("# {name}\n\n`{method} {url}`\n\n");
    let headers = draft.get("headers").and_then(Value::as_array).cloned().unwrap_or_default();
    if !headers.is_empty() {
        out.push_str("## 请求头\n\n| 名称 | 值 |\n| --- | --- |\n");
        for header in headers {
            if !header.get("enabled").and_then(Value::as_bool).unwrap_or(true) { continue; }
            let key = header.get("key").and_then(Value::as_str).unwrap_or("");
            let value = header.get("value").and_then(Value::as_str).unwrap_or("");
            if key.is_empty() { continue; }
            out.push_str(&format!("| `{key}` | `{}` |\n", value.replace('|', "\\|")));
        }
        out.push('\n');
    }
    let query = draft.get("query").and_then(Value::as_array).cloned().unwrap_or_default();
    if !query.is_empty() {
        out.push_str("## 查询参数\n\n| 名称 | 值 |\n| --- | --- |\n");
        for row in query {
            let key = row.get("key").and_then(Value::as_str).unwrap_or("");
            let value = row.get("value").and_then(Value::as_str).unwrap_or("");
            if !key.is_empty() {
                out.push_str(&format!("| `{key}` | `{value}` |\n"));
            }
        }
        out.push('\n');
    }
    let body = draft.get("body").cloned().unwrap_or(Value::Null);
    let kind = body.get("type").and_then(Value::as_str).unwrap_or("none");
    if kind != "none" {
        out.push_str(&format!("## 请求体（{kind}）\n\n```json\n{}\n```\n\n",
            body.get("content").and_then(Value::as_str)
                .or_else(|| body.get("query").and_then(Value::as_str))
                .unwrap_or("")));
    }
    let assertions = draft.get("assertions").and_then(Value::as_array).cloned().unwrap_or_default();
    if !assertions.is_empty() {
        out.push_str("## 断言\n\n");
        for row in assertions {
            out.push_str(&format!("- `{}`\n", row.get("expression").and_then(Value::as_str).unwrap_or("")));
        }
    }
    out
}

fn docs_page(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let markdown = request_doc_markdown(&cx.snap.draft);
    let title = cx.snap.draft.get("name").and_then(Value::as_str).unwrap_or("未命名请求").to_string();
    let copy = copy_clickable(markdown.clone(),
        div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface)
            .child(label("复制 Markdown", 10., p.ink_soft)), &p, "复制");
    let page_body = markdown.clone();
    let page_title = title;
    let save_doc = clickable_many(cx,
        div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface_muted)
            .child(label("保存为文档页", 10., p.ink_soft)),
        move || vec![
            Intent::SetModalField("doc.id".into(), "".into()),
            Intent::SetModalField("doc.title".into(), page_title.clone()),
            Intent::SetModalField("doc.body".into(), page_body.clone()),
            Intent::DocOp(json!({ "op": "update", "id": "", "title": page_title, "body": page_body })),
        ]);
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col().p(px(14.)).gap(px(8.));
    col = col.child(div().flex().items_center().gap(px(8.))
        .child(label("接口文档", 12., p.ink))
        .child(div().ml_auto().flex().items_center().gap(px(5.)).child(copy).child(save_doc)));
    col = col.child(div().flex_1().min_h(px(0.)).scroll_y()
        .rounded(px(8.)).border_1().border_color(p.border).bg(p.code_bg).p(px(14.))
        .child(raw_mono(markdown, 11., p.code_ink)));
    col
}

fn signed(delta: i64) -> String {
    if delta >= 0 { format!("+{delta}") } else { delta.to_string() }
}

fn diff_lines_block(result: &Value, p: &crate::theme::Palette) -> Div {
    let lines = result.get("lines").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut col = div().flex().flex_col();
    if lines.is_empty() {
        return col.child(label("无变化", 10., p.ink_faint));
    }
    for line in lines.iter().take(240) {
        let kind = line.get("kind").and_then(Value::as_str).unwrap_or("context");
        let (prefix, color, bg) = match kind {
            "add" => ("+", p.ok, p.ok_soft),
            "remove" => ("-", p.danger, p.danger_soft),
            _ => (" ", p.ink_faint, p.surface_muted),
        };
        let no = if kind == "remove" {
            line.get("oldLine").and_then(Value::as_u64).unwrap_or(0)
        } else {
            line.get("newLine").and_then(Value::as_u64).unwrap_or(0)
        };
        col = col.child(div().flex().items_start().gap(px(4.)).px(px(4.)).bg(bg)
            .child(label(format!("{no:>4}"), 9., p.ink_faint))
            .child(label(prefix, 9.5, color))
            .child(raw_mono(line.get("text").and_then(Value::as_str).unwrap_or("").to_string(), 9.5, color)));
    }
    if lines.len() > 240 {
        col = col.child(label(format!("仅显示前 240 行（共 {} 行）", lines.len()), 9.5, p.ink_faint));
    }
    col
}

/// Pairwise history response comparison panel (decrypted, local-only records).
pub fn history_diff_panel(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let Some(diff) = cx.snap.history_diff.clone() else {
        return div();
    };
    let cmp = diff.get("comparison").cloned().unwrap_or(Value::Null);
    let status_before = cmp.get("statusBefore").and_then(Value::as_u64);
    let status_after = cmp.get("statusAfter").and_then(Value::as_u64);
    let status_changed = cmp.get("statusChanged").and_then(Value::as_bool).unwrap_or(false);
    let time_delta = cmp.get("timeDeltaMs").and_then(Value::as_i64).unwrap_or(0);
    let size_delta = cmp.get("sizeDelta").and_then(Value::as_i64).unwrap_or(0);
    let mode = cmp.get("mode").and_then(Value::as_str).unwrap_or("text");
    let truncated = cmp.get("truncated").and_then(Value::as_bool).unwrap_or(false);
    let status_text = |v: Option<u64>| v.map(|n| n.to_string()).unwrap_or_else(|| "ERR".into());
    let fields = cmp.get("fields").and_then(Value::as_array).cloned().unwrap_or_default();
    let headers = cmp.get("headers").cloned().unwrap_or(Value::Null);
    let body = cmp.get("body").cloned().unwrap_or(Value::Null);
    let mut col = div().flex().flex_col().gap(px(4.)).p(px(8.)).rounded(px(7.))
        .border_1().border_color(p.border).bg(p.surface_muted)
        .child(div().flex().items_center().gap(px(6.)).flex_wrap()
            .child(label("响应对比", 11., p.ink_soft))
            .child(raw_label(diff.get("baselineLabel").and_then(Value::as_str).unwrap_or("基线").to_string(), 9.5, p.ink_faint))
            .child(icon(IconName::ArrowRight, 10., p.ink_faint))
            .child(raw_label(diff.get("targetLabel").and_then(Value::as_str).unwrap_or("目标").to_string(), 9.5, p.ink_faint))
            .child(pill(status_text(status_before), if status_changed { p.danger } else { p.ok }, if status_changed { p.danger_soft } else { p.ok_soft }))
            .child(icon(IconName::ArrowRight, 10., p.ink_faint))
            .child(pill(status_text(status_after), if status_changed { p.danger } else { p.ok }, if status_changed { p.danger_soft } else { p.ok_soft }))
            .child(pill(format!("耗时 {}", signed(time_delta)), if time_delta > 0 { p.warn } else { p.ink_soft }, p.surface))
            .child(pill(format!("大小 {}", signed(size_delta)), p.ink_soft, p.surface))
            .child(pill(if mode == "json" { "JSON 字段 + 行差异" } else { "文本行差异" }, p.brand[6], p.brand[0]))
            .when(truncated, |el| el.child(pill("已截断", p.warn, p.warn_soft)))
            .child(div().ml_auto().child(small_action(cx, "关闭对比", vec![Intent::HistoryOp(json!({ "op": "clear-compare" }))]))));
    if !fields.is_empty() {
        let added = fields.iter().filter(|f| f.get("kind").and_then(Value::as_str) != Some("removed")).count();
        let removed = fields.iter().filter(|f| f.get("kind").and_then(Value::as_str) == Some("removed")).count();
        col = col.child(label(format!("JSON 字段差异 · 新增/变更 {added} / 删除 {removed}"), 10., p.ink_soft));
        let mut list = div().max_h(px(130.)).scroll_y().flex().flex_col().gap(px(1.));
        for field in fields.iter().take(120) {
            let kind = field.get("kind").and_then(Value::as_str).unwrap_or("changed");
            list = list.child(div().flex().items_start().gap(px(6.))
                .child(raw_mono(field.get("path").and_then(Value::as_str).unwrap_or("").to_string(), 9.5, p.brand[6]))
                .child(pill(kind, if kind == "removed" { p.danger } else { p.ok }, if kind == "removed" { p.danger_soft } else { p.ok_soft }))
                .child(raw_mono(field.get("before").and_then(Value::as_str).unwrap_or("-").to_string(), 9., p.ink_faint))
                .child(icon(IconName::ArrowRight, 9., p.ink_faint))
                .child(raw_mono(field.get("after").and_then(Value::as_str).unwrap_or("-").to_string(), 9., p.ink)));
        }
        col = col.child(list);
    }
    col = col.child(label("请求头差异", 10., p.ink_soft))
        .child(div().max_h(px(100.)).scroll_y().rounded(px(4.)).bg(p.surface).p(px(4.)).child(diff_lines_block(&headers, &p)))
        .child(label(format!("响应体差异（+{} / -{}）",
            body.get("added").and_then(Value::as_u64).unwrap_or(0),
            body.get("removed").and_then(Value::as_u64).unwrap_or(0)), 10., p.ink_soft))
        .child(div().max_h(px(180.)).scroll_y().rounded(px(4.)).bg(p.surface).p(px(4.)).child(diff_lines_block(&body, &p)));
    col
}

pub fn history_page(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col().p(px(14.)).gap(px(8.));
    col = col.child(div().flex().items_center().gap(px(6.))
        .child(label("加密运行历史", 12., p.ink))
        .child(div().ml_auto().child(action_bar()
            .child(button(cx, "detail-history-refresh", "刷新", || Intent::HistoryOp(json!({ "op": "list", "refresh": true }))))
            .child(button(cx, "detail-history-clear", "清空", || Intent::ClearHistory)))));
    if let Some(detail) = cx.snap.history_detail.clone() {
        let id = detail.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = detail.get("name").and_then(Value::as_str).unwrap_or("历史记录").to_string();
        let kind = detail.get("kind").and_then(Value::as_str).unwrap_or("api").to_string();
        let method = detail.get("method").and_then(Value::as_str).unwrap_or("").to_string();
        let url = detail.get("url").and_then(Value::as_str).unwrap_or("").to_string();
        let status = detail.get("status").and_then(Value::as_u64).unwrap_or(0);
        let time_ms = detail.get("timeMs").and_then(Value::as_u64).unwrap_or(0);
        let at = detail.get("at").and_then(Value::as_u64).unwrap_or(0);
        let mut header = div().flex().items_center().gap(px(8.))
            .child(raw_label(name, 12., p.ink))
            .child(pill(kind, p.brand[6], p.brand[0]))
            .child(label(format!("{} · {} ms · {}", fmt_time(at), time_ms, method), 10., p.ink_faint));
        if status > 0 {
            header = header.child(status_pill(status, cx.mode));
        }
        col = col.child(header);
        col = col.child(div().child(raw_mono(if url.is_empty() { "(无 URL)".into() } else { url }, 10.5, p.ink_soft)));
        let retry_id = id.clone();
        let del_id = id.clone();
        let detail_for_copy = detail.clone();
        let copy = copy_clickable(serde_json::to_string_pretty(&detail).unwrap_or_default(),
            div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface)
                .child(label("复制记录", 10., p.ink_soft)), &p, "复制");
        let _ = detail_for_copy;
        let baseline_default = cx.snap.history_items.iter()
            .find_map(|item| {
                let item_id = item.get("id").and_then(Value::as_str).unwrap_or_default();
                (!item_id.is_empty() && item_id != id.as_str()).then(|| item_id.to_string())
            })
            .unwrap_or_default();
        let target_for_compare = id.clone();
        col = col.child(action_bar()
            .child(button(cx, "history-replay", "重放到编辑器", move || Intent::HistoryOp(json!({ "op": "replay", "id": retry_id.clone(), "send": false }))))
            .child(button(cx, "history-replay-send", "重放并发送", move || Intent::HistoryOp(json!({ "op": "replay", "id": id.clone(), "send": true }))))
            .child(small_action(cx, "对比基线/目标", vec![
                Intent::SetModalField("history.compare.baseline".into(), baseline_default),
                Intent::SetModalField("history.compare.target".into(), target_for_compare),
                Intent::OpenModal("history-compare".into()),
            ]))
            .child(button(cx, "history-delete", "删除", move || Intent::HistoryOp(json!({ "op": "delete", "id": del_id.clone() }))))
            .child(copy));
        col = col.child(history_diff_panel(cx));
        let body = detail.get("response").and_then(|r| r.get("body")).and_then(Value::as_str).unwrap_or_default();
        let summary = detail.get("summary").map(|s| serde_json::to_string_pretty(s).unwrap_or_default());
        col = col.child(div().flex_1().min_h(px(0.)).scroll_y().rounded(px(8.))
            .border_1().border_color(p.border).bg(p.code_bg).p(px(12.))
            .child(raw_mono(if !body.is_empty() {
                body.chars().take(12000).collect::<String>()
            } else if let Some(summary) = summary {
                summary
            } else {
                serde_json::to_string_pretty(&detail).unwrap_or_default()
            }, 10.5, p.code_ink)));
        return col;
    }
    if cx.snap.history_diff.is_some() {
        col = col.child(history_diff_panel(cx));
    }
    if cx.snap.history_items.is_empty() {
        return col.child(empty_state("暂无运行历史", "发送请求或在列表中点击某条历史查看详情", cx.mode));
    }
    let mut list = div().flex().flex_col().gap(px(3.));
    for item in &cx.snap.history_items {
        let id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = item.get("name").and_then(Value::as_str).unwrap_or("请求").to_string();
        let kind = item.get("kind").and_then(Value::as_str).unwrap_or("api");
        let status = item.get("status").and_then(Value::as_u64).unwrap_or(0);
        let time_ms = item.get("timeMs").and_then(Value::as_u64).unwrap_or(0);
        let at = item.get("at").and_then(Value::as_u64).unwrap_or(0);
        let open_id = id.clone();
        let del_id = id.clone();
        let ok = item.get("ok").and_then(Value::as_bool).unwrap_or(false);
        list = list.child(
            clickable(cx,
                div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(6.)).rounded(px(6.)).bg(p.surface_muted)
                    .child(pill(kind, p.brand[6], p.brand[0]))
                    .child(div().flex_1().min_w(px(0.)).child(raw_label(name, 11., p.ink)))
                    .child(if status > 0 { status_pill(status, cx.mode) } else { pill(if ok { "ok" } else { "失败" }, if ok { p.ok } else { p.danger }, if ok { p.ok_soft } else { p.danger_soft }) })
                    .child(label(format!("{} · {} ms", fmt_time(at), time_ms), 9.5, p.ink_faint))
                    .child(small_action(cx, "打开", vec![Intent::HistoryOp(json!({ "op": "get", "id": open_id }))]))
                    .child(small_action(cx, "删除", vec![Intent::HistoryOp(json!({ "op": "delete", "id": del_id }))])),
                move || Intent::HistoryOp(json!({ "op": "get", "id": id.clone() }))));
    }
    col.child(div().flex_1().min_h(px(0.)).scroll_y().child(list))
}

fn revisions_page(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col().p(px(14.)).gap(px(8.));
    col = col.child(div().flex().items_center().gap(px(6.))
        .child(label("修订历史", 12., p.ink))
        .child(label("保存接口或手动保存修订时留存旧版本，可比较与恢复", 10., p.ink_faint))
        .child(div().ml_auto().child(button(cx, "revision-save", "保存当前修订", || Intent::RevisionOp(json!({ "op": "save" }))))));
    let active_id = cx.snap.draft.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    let revisions: Vec<Value> = crate::workspace::revisions_for(&cx.snap.snapshot, &active_id);
    if revisions.is_empty() {
        return col.child(empty_state("暂无修订", "保存当前接口后旧版本会出现在这里，可查看、比较或恢复", cx.mode));
    }
    let current = crate::workspace::revision_current(&cx.snap.snapshot, &cx.snap.draft, &active_id);
    let tree = crate::workspace::revision_tree(&revisions);
    let mut list = div().flex().flex_col().gap(px(4.));
    for (rev, depth) in &tree {
        let id = rev.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let request_id = rev.get("requestId").and_then(Value::as_str).unwrap_or_default().to_string();
        let at = rev.get("at").and_then(Value::as_u64).unwrap_or(0);
        let snapshot = rev.get("snapshot").cloned().unwrap_or(Value::Null);
        let name = snapshot.get("name").and_then(Value::as_str).unwrap_or("未命名请求");
        let method = snapshot.get("method").and_then(Value::as_str).unwrap_or("GET");
        let url = snapshot.get("url").and_then(Value::as_str).unwrap_or("");
        let changes = crate::diff::revision_diff(&current, &snapshot);
        let root = crate::workspace::revision_root_id(rev, &revisions);
        let root_short: String = root.chars().rev().take(6).collect::<String>().chars().rev().collect();
        let lineage = if *depth == 0 {
            format!("分支起点 · {root_short}")
        } else {
            format!("第 {} 层续接 · 分支 {}", depth, root_short)
        };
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
                .when(*depth > 0, |el| el.child(icon(IconName::CornerDownRight, 11., p.brand[6])))
                .child(label(method.to_string(), 10., method_color(method, cx.mode)))
                .child(raw_label(name.to_string(), 11., p.ink))
                .child(label(lineage, 9., p.brand[6]))
                .child(label(format!("修订时间 {}", fmt_time(at)), 9.5, p.ink_faint))
                .child(div().ml_auto().flex().items_center().gap(px(4.))
                    .child(small_action(cx, "比较", vec![
                        Intent::SetModalField("revision.diff.id".into(), compare_id.clone()),
                        Intent::RevisionOp(json!({ "op": "compare", "id": compare_id })),
                    ]))
                    .child(small_action(cx, "恢复", vec![
                        Intent::SetModalField("revision.restore.id".into(), restore_id.clone()),
                        Intent::RevisionOp(json!({ "op": "restore", "id": restore_id })),
                    ]))
                    .child(small_action(cx, "删除", vec![Intent::RevisionOp(json!({ "op": "delete", "id": del_id }))]))))
            .child(raw_mono(if url.is_empty() { "(无 URL)".to_string() } else { url.to_string() }, 10., p.ink_soft))
            .child(change_list)
            .child(label(format!("接口 {}", request_id), 9., p.ink_faint)));
    }
    col.child(div().flex_1().min_h(px(0.)).scroll_y().child(list))
}

pub fn cases_page(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let cases = cx.snap.snapshot.get("cases").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col().p(px(14.)).gap(px(8.));
    let create_request = cx.snap.draft.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    let create_name = format!("{} 用例", cx.snap.draft.get("name").and_then(Value::as_str).unwrap_or("未命名请求"));
    col = col.child(div().flex().items_center().gap(px(6.))
        .child(label("接口用例", 12., p.ink))
        .child(label("期望状态 + 断言 + 抽取变量，可单条运行或批量运行", 10., p.ink_faint))
        .child(div().ml_auto().child(action_bar()
            .child(clickable_many(cx,
                div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.brand[3]).bg(p.brand[0])
                    .child(label("+ 从当前请求建用例", 10., p.brand[6])),
                move || vec![
                    Intent::SetModalField("case.create.requestId".into(), create_request.clone()),
                    Intent::SetModalField("case.create.name".into(), create_name.clone()),
                    Intent::OpenModal("case-create".into()),
                ]))
            .child(button(cx, "case-batch-run", "批量运行", || Intent::CaseOp(json!({ "op": "run-batch", "ids": [] }))))
            .child(button(cx, "case-new-detail", "新建用例", || Intent::OpenModal("case-create".into()))))));
    if let Some(batch) = cx.snap.batch_result.as_ref().filter(|b| b.get("kind").and_then(Value::as_str) == Some("case-batch")) {
        let total = batch.get("total").and_then(Value::as_u64).unwrap_or(0);
        let passed = batch.get("passed").and_then(Value::as_u64).unwrap_or(0);
        let failed = batch.get("failed").and_then(Value::as_u64).unwrap_or(0);
        col = col.child(div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(5.)).rounded(px(6.)).bg(p.surface_muted)
            .child(label(format!("批量结果: {total} 条 · {passed} 通过 / {failed} 失败"), 10.5, p.ink_soft)));
    }
    if cases.is_empty() {
        return col.child(empty_state("暂无用例", "点击「从当前请求建用例」，设置期望状态码与断言后运行", cx.mode));
    }
    let selected = cx.snap.selected_case.clone()
        .or_else(|| cases.first().and_then(|c| c.get("id")).and_then(Value::as_str).map(str::to_string));
    let mut list = div().flex().flex_col().gap(px(4.));
    for case in &cases {
        let id = case.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = case.get("name").and_then(Value::as_str).unwrap_or("未命名用例");
        let group = case.get("group").and_then(Value::as_str).unwrap_or("其他");
        let enabled = case.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let expected = case.get("expectedStatus").and_then(Value::as_u64);
        let active = selected.as_deref() == Some(id.as_str());
        let last = case.get("lastRun").cloned();
        let open_id = id.clone();
        let run_id = id.clone();
        let edit_id = id.clone();
        let edit_name = name.to_string();
        let edit_group = group.to_string();
        let edit_expected = expected.map(|v| v.to_string()).unwrap_or_default();
        let edit_desc = case.get("description").and_then(Value::as_str).unwrap_or("").to_string();
        let del_id = id.clone();
        let sync_id = id;
        let row = clickable(cx,
            div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(6.)).rounded(px(6.))
                .when(active, |el| el.bg(p.brand[0]))
                .when(!enabled, |el| el.opacity(0.55))
                .child(raw_label(group, 9.5, p.brand[6]))
                .child(div().flex_1().min_w(px(0.)).child(raw_label(name, 11., p.ink)))
                .when(expected.is_some(), |el| el.child(label(format!("期望 {}", expected.unwrap_or(0)), 9.5, p.ink_faint)))
                .child(match last.as_ref().and_then(|r| r.get("ok")).and_then(Value::as_bool) {
                    Some(true) => pill("通过", p.ok, p.ok_soft),
                    Some(false) => pill("失败", p.danger, p.danger_soft),
                    None => pill("未运行", p.ink_faint, p.surface_muted),
                })
                .child(small_action(cx, "运行", vec![Intent::CaseOp(json!({ "op": "run", "id": run_id }))]))
                .child(small_action(cx, "编辑", vec![
                    Intent::SetModalField("case.edit.id".into(), edit_id),
                    Intent::SetModalField("case.edit.name".into(), edit_name),
                    Intent::SetModalField("case.edit.group".into(), edit_group),
                    Intent::SetModalField("case.edit.expected".into(), edit_expected),
                    Intent::SetModalField("case.edit.desc".into(), edit_desc),
                    Intent::OpenModal("case-edit".into()),
                ]))
                .child(small_action(cx, "同步", vec![Intent::CaseOp(json!({ "op": "sync", "id": sync_id }))]))
                .child(small_action(cx, "删除", vec![
                    Intent::SetModalField("case.delete.id".into(), del_id),
                    Intent::OpenModal("confirm-delete-case".into()),
                ])),
            move || Intent::CaseOp(json!({ "op": "open", "id": open_id.clone() })));
        list = list.child(row);
    }
    col = col.child(div().flex_1().min_h(px(0.)).scroll_y().child(list));
    if let Some(selected) = selected {
        let case = cases.iter().find(|c| c.get("id").and_then(Value::as_str) == Some(selected.as_str()));
        if let Some(case) = case {
            let history = case.get("runHistory").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut hist = div().max_h(px(150.)).scroll_y().flex().flex_col().gap(px(2.));
            for run in history.iter().take(20) {
                let ok = run.get("ok").and_then(Value::as_bool).unwrap_or(false);
                let passed = run.get("passed").and_then(Value::as_u64).unwrap_or(0);
                let failed = run.get("failed").and_then(Value::as_u64).unwrap_or(0);
                let time = run.get("timeMs").and_then(Value::as_u64).unwrap_or(0);
                let at = run.get("at").and_then(Value::as_u64).unwrap_or(0);
                hist = hist.child(div().flex().items_center().gap(px(8.)).px(px(6.)).py(px(3.)).rounded(px(4.)).bg(p.surface_muted)
                    .child(pill(if ok { "通过" } else { "失败" }, if ok { p.ok } else { p.danger }, if ok { p.ok_soft } else { p.danger_soft }))
                    .child(label(format!("{} 通过 / {} 失败 · {time} ms · {}", passed, failed, fmt_time(at)), 9.5, p.ink_faint)));
            }
            col = col.child(div().flex().flex_col().gap(px(4.))
                .child(label("最近运行", 10.5, p.ink_soft))
                .child(if history.is_empty() { div().child(label("尚未运行", 10., p.ink_faint)) } else { hist }));
        }
    }
    col
}

fn benchmark_page(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col().p(px(14.)).gap(px(8.));
    let total = parse_u64(cx, "bench.total", 10);
    let concurrency = parse_u64(cx, "bench.concurrency", 2);
    col = col.child(div().flex().items_center().gap(px(6.))
        .child(label("并发压测", 12., p.ink))
        .child(label("复用 reqora-core 发送链；并发上限 64，总数上限 1000", 10., p.ink_faint)));
    col = col.child(div().flex().items_center().gap(px(8.))
        .child(div().w(px(60.)).child(label("请求总数", 10., p.ink_soft)))
        .child(div().w(px(90.)).child(field(cx, "modal:bench.total", "10")))
        .child(div().w(px(60.)).child(label("并发数", 10., p.ink_soft)))
        .child(div().w(px(90.)).child(field(cx, "modal:bench.concurrency", "2")))
        .child(button(cx, "bench-run", "开始压测", move || Intent::RunBenchmark(json!({
            "total": total.clamp(1, 1000), "concurrency": concurrency.clamp(1, 64)
        }))))
        .child(div().ml_auto().child(raw_label(format!("{} {}", cx.snap.draft.get("method").and_then(Value::as_str).unwrap_or("GET"), cx.snap.draft.get("url").and_then(Value::as_str).unwrap_or("")), 10., p.ink_faint))));
    let Some(report) = cx.snap.bench_result.clone() else {
        return col.child(empty_state("尚未压测", "设置总数与并发数后点击「开始压测」查看真实统计", cx.mode));
    };
    if let Some(error) = report.get("error").and_then(Value::as_str) {
        return col.child(div().px(px(10.)).py(px(8.)).rounded(px(6.)).bg(p.danger_soft)
            .child(raw_label(error, 10.5, p.danger)));
    }
    let stats = [
        ("总数", report.get("total").and_then(Value::as_u64).unwrap_or(0).to_string()),
        ("成功", report.get("success").and_then(Value::as_u64).unwrap_or(0).to_string()),
        ("失败", report.get("failed").and_then(Value::as_u64).unwrap_or(0).to_string()),
        ("总耗时", format!("{} ms", report.get("timeMs").and_then(Value::as_u64).unwrap_or(0))),
        ("吞吐", format!("{:.1} RPS", report.get("rps").and_then(Value::as_f64).unwrap_or(0.0))),
    ];
    let mut tiles = div().flex().gap(px(8.)).flex_wrap();
    for (title, value) in stats {
        tiles = tiles.child(div().min_w(px(90.)).px(px(10.)).py(px(8.)).rounded(px(7.))
            .border_1().border_color(p.border).bg(p.surface_muted)
            .child(label(title, 9.5, p.ink_faint))
            .child(raw_label(value, 14., p.ink)));
    }
    col = col.child(tiles);
    let latency = report.get("latency").cloned().unwrap_or(Value::Null);
    let mut table = div().rounded(px(7.)).border_1().border_color(p.border).bg(p.surface_muted).p(px(10.)).flex().flex_col().gap(px(4.));
    table = table.child(label("延迟分布 (ms)", 10.5, p.ink_soft));
    for (title, key) in [("最小", "minMs"), ("平均", "avgMs"), ("P50", "p50Ms"), ("P90", "p90Ms"), ("P95", "p95Ms"), ("P99", "p99Ms"), ("最大", "maxMs")] {
        let value = latency.get(key).and_then(Value::as_f64).or_else(|| latency.get(key).and_then(Value::as_u64).map(|v| v as f64)).unwrap_or(0.0);
        table = table.child(div().flex().items_center().gap(px(10.))
            .child(div().w(px(48.)).child(label(title, 10., p.ink_faint)))
            .child(div().flex_1().h(px(8.)).rounded(px(4.)).bg(p.surface)
                .child(div().h(px(8.)).rounded(px(4.)).bg(p.brand[4]).w(px((value as f32 * 2.0).clamp(2.0, 500.0)))))
            .child(mono(format!("{value:.1}"), 10., p.code_ink)));
    }
    col = col.child(table);
    let statuses = report.get("statuses").and_then(Value::as_object).cloned().unwrap_or_default();
    if !statuses.is_empty() {
        let mut status_row = div().flex().items_center().gap(px(6.)).flex_wrap();
        for (code, count) in statuses {
            let code_num = code.parse::<u64>().unwrap_or(0);
            status_row = status_row.child(div().flex().items_center().gap(px(4.))
                .child(status_pill(code_num, cx.mode))
                .child(label(format!("{}", count), 10., p.ink_soft)));
        }
        col = col.child(status_row);
    }
    let errors = report.get("errors").cloned().unwrap_or(Value::Null);
    if !errors.is_null() && errors.as_array().map(|a| !a.is_empty()).unwrap_or(false) {
        col = col.child(raw_mono(serde_json::to_string_pretty(&errors).unwrap_or_default(), 10., p.danger));
    }
    col
}

fn mock_page(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mock_port = parse_u64(cx, "mock.port", 0);
    let status = cx.snap.mock_status.clone().unwrap_or(Value::Null);
    let running = status.get("running").and_then(Value::as_bool).unwrap_or(false);
    let live_port = status.get("port").and_then(Value::as_u64);
    let port = live_port.unwrap_or_else(|| parse_u64(cx, "mock.port", 0));
    let served = status.get("requestsServed").and_then(Value::as_u64).unwrap_or(0);
    let tab = cx.snap.modal_fields.get("mock.tab").map(String::as_str).unwrap_or("server");
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col().p(px(14.)).gap(px(8.));
    col = col.child(div().flex().items_center().gap(px(8.))
        .child(label("本地 Mock 服务", 12., p.ink))
        .child(if running { pill("运行中", p.ok, p.ok_soft) } else { pill("已停止", p.ink_faint, p.surface_muted) })
        .child(label(if port == 0 { format!("端口未设置 · 已处理 {served} 次请求") } else { format!("端口 {port} · 已处理 {served} 次请求") }, 10., p.ink_faint))
        .child(div().ml_auto().child(action_bar()
            .child(button(cx, "mock-refresh", "刷新状态", || Intent::MockOp(json!({ "op": "status" }))))
            .child(if running {
                super::widgets::danger_button(cx, "mock-stop", "停止 Mock", || Intent::MockOp(json!({ "op": "stop" })))
            } else {
                super::widgets::primary_button(cx, "mock-start", "启动 Mock", move || {
                    Intent::MockOp(json!({ "op": "start", "port": mock_port }))
                })
            }))));
    col = col.child(div().flex().items_center().gap(px(6.))
        .child(clickable_many(cx,
            div().px(px(10.)).py(px(4.)).rounded(px(6.)).border_1()
                .border_color(if tab != "preview" { p.brand[3] } else { p.border })
                .bg(if tab != "preview" { p.brand[0] } else { p.surface_muted })
                .child(label("服务与规则", 10., if tab != "preview" { p.brand[6] } else { p.ink_soft })),
            || vec![Intent::SetModalField("mock.tab".into(), "server".into())]))
        .child(clickable_many(cx,
            div().px(px(10.)).py(px(4.)).rounded(px(6.)).border_1()
                .border_color(if tab == "preview" { p.brand[3] } else { p.border })
                .bg(if tab == "preview" { p.brand[0] } else { p.surface_muted })
                .child(label("数据预览", 10., if tab == "preview" { p.brand[6] } else { p.ink_soft })),
            || vec![Intent::SetModalField("mock.tab".into(), "preview".into())])));
    if tab == "preview" {
        let models = cx.snap.snapshot.get("dataModels").and_then(Value::as_array).cloned().unwrap_or_default();
        let model_id = cx.snap.modal_fields.get("mock.previewModel").cloned().unwrap_or_default();
        let (body, source) = crate::mock_tools::preview_body(&cx.snap.draft, &models, &model_id);
        let auto_active = model_id.is_empty();
        let mut picker = div().flex().items_center().gap(px(6.)).flex_wrap()
            .child(clickable_many(cx,
                div().px(px(8.)).py(px(3.)).rounded(px(5.)).border_1()
                    .border_color(if auto_active { p.brand[3] } else { p.border })
                    .bg(if auto_active { p.brand[0] } else { p.surface_muted })
                    .child(label("自动（文档示例）", 9.5, if auto_active { p.brand[6] } else { p.ink_soft })),
                || vec![Intent::SetModalField("mock.previewModel".into(), String::new())]));
        for model in &models {
            let id = model.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let name = model.get("name").and_then(Value::as_str).unwrap_or("未命名模型").to_string();
            let active = model_id == id;
            let pick_id = id;
            picker = picker.child(clickable_many(cx,
                div().px(px(8.)).py(px(3.)).rounded(px(5.)).border_1()
                    .border_color(if active { p.brand[3] } else { p.border })
                    .bg(if active { p.brand[0] } else { p.surface_muted })
                    .child(raw_label(name, 9.5, if active { p.brand[6] } else { p.ink_soft })),
                move || vec![Intent::SetModalField("mock.previewModel".into(), pick_id.clone())]));
        }
        let copy = copy_clickable(body.clone(),
            div().px(px(8.)).py(px(3.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface_muted)
                .child(label("复制响应体", 9.5, p.ink_soft)),
            &p, "复制预览响应");
        col = col.child(picker)
            .child(raw_label(source, 10., p.ink_faint))
            .child(div().flex().items_center().gap(px(6.))
                .child(label("预览响应体", 10.5, p.ink_soft))
                .child(copy))
            .child(div().flex_1().min_h(px(0.)).scroll_y().p(px(8.)).rounded(px(6.)).bg(p.surface_muted)
                .child(raw_mono(body, 10.5, p.ink)))
            .child(label("预览优先使用所选数据模型的 Schema 示例；选择自动时读取当前接口文档响应示例与绑定模型，否则返回兜底 JSON。", 9.5, p.ink_faint));
    } else {
        col = col.child(div().flex().items_center().gap(px(8.))
            .child(div().w(px(52.)).child(label("端口", 10., p.ink_soft)))
            .child(div().w(px(100.)).child(field(cx, "modal:mock.port", "监听端口")))
            .child(label("监听 127.0.0.1；规则按顺序匹配方法+路径，先匹配带条件规则，支持 smart 动态响应与延迟", 10., p.ink_faint))
            .child(div().ml_auto().child(small_action(cx, "+ 新增规则", vec![
                Intent::SetModalField("mock.rule.id".into(), "".into()),
                Intent::SetModalField("mock.rule.method".into(), "GET".into()),
                Intent::SetModalField("mock.rule.path".into(), "/".into()),
                Intent::SetModalField("mock.rule.status".into(), "200".into()),
                Intent::SetModalField("mock.rule.contentType".into(), "application/json".into()),
                Intent::SetModalField("mock.rule.body".into(), "{}".into()),
                Intent::SetModalField("mock.rule.delayMs".into(), "0".into()),
                Intent::SetModalField("mock.rule.description".into(), "".into()),
                Intent::SetModalField("mock.rule.smart".into(), "true".into()),
                Intent::SetModalField("mock.rule.conditionsText".into(), "".into()),
                Intent::SetModalField("mock.rule.headersText".into(), "".into()),
                Intent::OpenModal("mock-rule".into()),
            ]))));
        let rules = cx.snap.snapshot.get("mockRules").and_then(Value::as_array).cloned().unwrap_or_default();
        if rules.is_empty() {
            col = col.child(empty_state("暂无 Mock 规则", "新增规则后启动本地服务，用「发送」直接请求 http://127.0.0.1:<port>/<path>", cx.mode));
        } else {
            let mut list = div().flex().flex_col().gap(px(4.));
            for rule in &rules {
                let id = rule.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                let method = rule.get("method").and_then(Value::as_str).unwrap_or("GET");
                let path = rule.get("path").and_then(Value::as_str).unwrap_or("/");
                let status_code = rule.get("status").and_then(Value::as_u64).unwrap_or(200);
                let delay = rule.get("delayMs").and_then(Value::as_u64).unwrap_or(0);
                let desc = rule.get("description").and_then(Value::as_str).unwrap_or("");
                let smart = rule.get("smart").and_then(Value::as_bool).unwrap_or(false);
                let conditions = rule.get("conditions").and_then(Value::as_array).cloned().unwrap_or_default();
                let headers = rule.get("headers").and_then(Value::as_array).cloned().unwrap_or_default();
                let cond_text = crate::mock_tools::format_conditions_text(rule);
                let mut cond_summary = cond_text.lines().filter(|line| !line.is_empty()).collect::<Vec<_>>().join("; ");
                if cond_summary.chars().count() > 48 {
                    cond_summary = format!("{}…", cond_summary.chars().take(48).collect::<String>());
                }
                let url = crate::mock_tools::mock_url_for(live_port, rule);
                let edit_id = id.clone();
                let edit_method = method.to_string();
                let edit_path = path.to_string();
                let edit_status = status_code.to_string();
                let edit_ct = rule.get("contentType").and_then(Value::as_str).unwrap_or("application/json").to_string();
                let edit_body = rule.get("body").and_then(Value::as_str).unwrap_or("").to_string();
                let edit_delay = delay.to_string();
                let edit_desc = desc.to_string();
                let edit_smart = if smart { "true" } else { "false" }.to_string();
                let edit_headers = crate::mock_tools::format_headers_text(rule);
                let del_id = id;
                let mut row = div().flex().items_center().flex_wrap().gap(px(6.)).px(px(8.)).py(px(6.)).rounded(px(6.)).bg(p.surface_muted)
                    .child(label(method.to_string(), 10., method_color(method, cx.mode)))
                    .child(raw_mono(path.to_string(), 10.5, p.code_ink))
                    .child(status_pill(status_code, cx.mode))
                    .when(delay > 0, |el| el.child(label(format!("延迟 {delay}ms"), 9.5, p.ink_faint)))
                    .when(smart, |el| el.child(pill("smart", p.brand[6], p.brand[0])))
                    .child(pill(format!("{} 条件", conditions.len()), if conditions.is_empty() { p.ink_faint } else { p.brand[6] }, if conditions.is_empty() { p.surface_muted } else { p.brand[0] }))
                    .child(pill(format!("{} 响应头", headers.len()), if headers.is_empty() { p.ink_faint } else { p.brand[6] }, if headers.is_empty() { p.surface_muted } else { p.brand[0] }));
                if !cond_summary.is_empty() {
                    row = row.child(raw_label(cond_summary, 9.5, p.ink_faint));
                }
                if !desc.is_empty() {
                    row = row.child(raw_label(desc.to_string(), 9.5, p.ink_faint));
                }
                if !url.is_empty() {
                    row = row.child(copy_clickable(url.clone(),
                        div().child(raw_mono(url, 9.5, p.brand[6])),
                        &p, "复制 Mock URL"));
                }
                row = row.child(div().ml_auto().flex().items_center().gap(px(4.))
                    .child(small_action(cx, "编辑", vec![
                        Intent::SetModalField("mock.rule.id".into(), edit_id),
                        Intent::SetModalField("mock.rule.method".into(), edit_method),
                        Intent::SetModalField("mock.rule.path".into(), edit_path),
                        Intent::SetModalField("mock.rule.status".into(), edit_status),
                        Intent::SetModalField("mock.rule.contentType".into(), edit_ct),
                        Intent::SetModalField("mock.rule.body".into(), edit_body),
                        Intent::SetModalField("mock.rule.delayMs".into(), edit_delay),
                        Intent::SetModalField("mock.rule.description".into(), edit_desc),
                        Intent::SetModalField("mock.rule.smart".into(), edit_smart),
                        Intent::SetModalField("mock.rule.conditionsText".into(), cond_text),
                        Intent::SetModalField("mock.rule.headersText".into(), edit_headers),
                        Intent::OpenModal("mock-rule".into()),
                    ]))
                    .child(small_action(cx, "删除", vec![Intent::MockOp(json!({ "op": "delete-rule", "id": del_id }))])));
                list = list.child(row);
            }
            col = col.child(div().flex_1().min_h(px(0.)).scroll_y().child(list));
        }
        col = col.child(label("smart 占位符：@cname @name @email @phone @idCard @integer(1,100) @float(0,100) @boolean @guid @url @ip @date @datetime @time @province @city @ctitle @cparagraph @string(8) @increment；支持 {{request.query.userId}} / {{request.body.name}} 请求上下文", 9.5, p.ink_faint));
        let log = status.get("log").and_then(Value::as_array).cloned().unwrap_or_default();
        let json_export = crate::mock_tools::serialize_mock_log(&log, "json");
        let csv_export = crate::mock_tools::serialize_mock_log(&log, "csv");
        let export_style = || div().px(px(8.)).py(px(3.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface_muted);
        let mut log_section = div().flex().flex_col().gap(px(4.))
            .child(div().flex().items_center().gap(px(6.))
                .child(label("最近请求日志", 10.5, p.ink_soft))
                .child(label(format!("{} 条", log.len()), 9.5, p.ink_faint))
                .child(div().ml_auto().flex().items_center().gap(px(4.))
                    .child(super::widgets::save_clickable("mock-access-log.json".into(), json_export,
                        export_style().child(label("导出 JSON", 9.5, p.ink_soft)), &p, cx.dispatch.clone()))
                    .child(super::widgets::save_clickable("mock-access-log.csv".into(), csv_export,
                        export_style().child(label("导出 CSV", 9.5, p.ink_soft)), &p, cx.dispatch.clone()))));
        if log.is_empty() {
            log_section = log_section.child(label("暂无访问日志；请求本地 Mock 服务后在此显示方法、路径、命中规则、状态码与耗时。", 9.5, p.ink_faint));
        } else {
            let mut rows = div().max_h(px(140.)).scroll_y().flex().flex_col().gap(px(2.));
            for entry in log.iter().rev().take(40) {
                let at = entry.get("at").and_then(Value::as_u64).unwrap_or(0);
                let method = entry.get("method").and_then(Value::as_str).unwrap_or("");
                let path = entry.get("path").and_then(Value::as_str).unwrap_or("");
                let matched = entry.get("matchedId").and_then(Value::as_str).unwrap_or("");
                let code = entry.get("status").and_then(Value::as_u64).unwrap_or(0);
                let duration = entry.get("durationMs").and_then(Value::as_u64).unwrap_or(0);
                rows = rows.child(div().flex().items_center().gap(px(6.)).px(px(6.)).py(px(3.)).rounded(px(4.)).bg(p.surface_muted)
                    .child(mono(fmt_time(at), 9.5, p.ink_faint))
                    .child(label(method.to_string(), 9.5, method_color(method, cx.mode)))
                    .child(raw_mono(path.to_string(), 9.5, p.code_ink))
                    .child(status_pill(code, cx.mode))
                    .child(mono(format!("{duration}ms"), 9.5, p.ink_faint))
                    .child(if matched.is_empty() { label("未命中规则", 9.5, p.ink_faint) } else { raw_label(format!("规则 {matched}"), 9.5, p.ink_faint) }));
            }
            log_section = log_section.child(rows);
        }
        col = col.child(log_section);
    }
    if let Some(error) = &cx.snap.error {
        col = col.child(div().px(px(8.)).py(px(5.)).rounded(px(6.)).bg(p.danger_soft).child(raw_label(error, 10., p.danger)));
    }
    col
}

pub fn detail_content(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    match cx.detail_tab {
        DetailTab::Debug | DetailTab::Edit => div(),
        DetailTab::Docs => docs_page(cx),
        DetailTab::History => history_page(cx),
        DetailTab::Revisions => revisions_page(cx),
        DetailTab::Benchmark => benchmark_page(cx),
        DetailTab::Cases => cases_page(cx),
        DetailTab::Mock => mock_page(cx),
    }
    .child(div().h(px(0.)))
    .bg(p.surface)
}

#[allow(dead_code)]
fn _keep(cx: &Cx<'_>) -> Div {
    let _ = section_title("", &palette(cx.mode));
    let _ = wrap("", 10., palette(cx.mode).ink_faint);
    let _ = status_pill(200, cx.mode);
    let _ = hoverable(div(), &palette(cx.mode));
    let _ = request_doc_markdown(&Value::Null);
    let _ = field(cx, "", "");
    div()
}
