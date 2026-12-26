//! Response viewer: all eleven sub-tabs (Body / SSE / Timing / Raw / Headers /
//! Cookies / Tests / Logs / Assertions / Validate / cURL), pretty/tree/raw
//! views, find highlighting, copy and download.

use gpui_kit::prelude::*;
use gpui_kit::FontWeight;
use gpui_kit::SharedString;
use gpui_kit::{Div, div, px};
use serde_json::Value;

use crate::i18n::localize_text;
use crate::state::{Intent, ResponseTab};
use crate::theme::{Palette, ThemeMode, palette};

use super::widgets::ScrollExt;
use gpui_kit::assets::IconName;
use super::widgets::{
    icon,
    apply_click_app, button, chip, copy_clickable, empty_state, field, hoverable, label, mini_badge, mono,
    pill, raw_label, raw_mono, section_title, status_pill,
};
use super::Cx;

pub fn response_loading(snap: &crate::workspace::WorkspaceSnapshot) -> bool {
    snap.is_sending
}

pub fn response_retry_visible(resp: Option<&Value>) -> bool {
    resp.and_then(|r| r.get("status")).and_then(Value::as_u64) == Some(0)
}

fn response<'a>(cx: &'a Cx<'_>) -> Option<&'a Value> {
    cx.snap.response.as_ref()
}

fn body_text(cx: &Cx<'_>) -> String {
    response(cx).and_then(|r| r.get("body")).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn body_kind(cx: &Cx<'_>) -> String {
    response(cx).and_then(|r| r.get("bodyKind")).and_then(Value::as_str).unwrap_or("empty").to_string()
}

fn format_bytes(size: u64) -> String {
    if size < 1024 {
        format!("{size} B")
    } else if size < 1024 * 1024 {
        format!("{:.1} KB", size as f64 / 1024.0)
    } else {
        format!("{:.1} MB", size as f64 / (1024.0 * 1024.0))
    }
}

fn view_mode(cx: &Cx<'_>) -> String {
    cx.snap.modal_fields.get("response.view").cloned().unwrap_or_else(|| "pretty".into())
}

pub fn response_viewer(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let active_fg = if cx.mode == ThemeMode::Dark { p.brand[3] } else { p.brand[6] };
    let resp = response(cx);
    let headers: Vec<&Value> = resp.and_then(|r| r.get("headers")).and_then(Value::as_array)
        .map(|rows| rows.iter().collect()).unwrap_or_default();
    let headers_len = headers.len();
    let cookies_len = headers.iter().filter(|h| {
        h.get("name").and_then(Value::as_str).map(|n| n.eq_ignore_ascii_case("set-cookie")).unwrap_or(false)
    }).count();
    let tests_len = resp.and_then(|r| r.get("tests")).and_then(Value::as_array).map(Vec::len).unwrap_or(0);
    let tests_passed = resp.and_then(|r| r.get("tests")).and_then(Value::as_array).map(|rows| {
        rows.iter().filter(|t| t.get("ok").and_then(Value::as_bool).unwrap_or(false)).count()
    }).unwrap_or(0);
    let body = body_text(cx);
    let sse_active = headers.iter().any(|h| {
        h.get("name").and_then(Value::as_str).map(|n| n.eq_ignore_ascii_case("content-type")).unwrap_or(false)
            && h.get("value").and_then(Value::as_str).map(|v| v.to_ascii_lowercase().contains("text/event-stream")).unwrap_or(false)
    });
    let sse_frames = if sse_active {
        body.lines().filter(|line| line.starts_with("data:")).count()
    } else { 0 };
    let validate_issues = resp.map(|r| {
        let status = r.get("status").and_then(Value::as_u64).unwrap_or(0);
        let body_kind = r.get("bodyKind").and_then(Value::as_str).unwrap_or("empty");
        let mut n = 0usize;
        if r.get("missingVariables").and_then(Value::as_array).map(|m| !m.is_empty()).unwrap_or(false) { n += 1; }
        if status == 0 && r.get("errorCode").is_some() { n += 1; }
        if body_kind == "json" && serde_json::from_str::<Value>(&body).is_err() { n += 1; }
        if r.get("truncated").and_then(Value::as_bool).unwrap_or(false) { n += 1; }
        n
    }).unwrap_or(0);
    let logs_badge = cx.snap.logs.len();
    let tab_badge = |tab: ResponseTab| -> Option<usize> {
        match tab {
            ResponseTab::Body | ResponseTab::Timing | ResponseTab::Raw | ResponseTab::Curl => None,
            ResponseTab::Sse => sse_active.then_some(sse_frames),
            ResponseTab::Headers => (headers_len > 0).then_some(headers_len),
            ResponseTab::Cookies => (cookies_len > 0).then_some(cookies_len),
            ResponseTab::Tests | ResponseTab::Assertions => (tests_len > 0).then_some(tests_len),
            ResponseTab::Logs => (logs_badge > 0).then_some(logs_badge),
            ResponseTab::Validate => (validate_issues > 0).then_some(validate_issues),
        }
    };
    let hover_ink = p.ink;
    let mut tabs = div().flex_1().min_w(px(0.)).h(px(38.)).flex().items_center().gap(px(2.))
        .scroll_x();
    for tab in ResponseTab::ALL {
        let active = cx.response_tab == tab;
        let mut cell = div().relative().h(px(33.)).flex().flex_shrink_0().items_center().gap(px(5.)).px(px(10.))
            .text_size(px(11.)).line_height(px(15.))
            .text_color(if active { active_fg } else { p.ink_faint })
            .font_weight(if active { FontWeight::BOLD } else { FontWeight::MEDIUM })
            .hover(move |style| style.text_color(hover_ink))
            .child(SharedString::from(localize_text(tab.label())));
        if let Some(count) = tab_badge(tab) {
            cell = cell.child(mini_badge(count.to_string(), &p));
        }
        if active {
            cell = cell.child(div().absolute().bottom(px(-1.)).left(px(8.)).right(px(8.)).h(px(2.))
                .rounded_tl(px(2.)).rounded_tr(px(2.)).bg(p.brand[5]));
        }
        tabs = tabs.child(super::widgets::apply_click(
            cell.tab_index(0),
            super::widgets::on_intent(cx, move || Intent::SetResponseTab(tab)),
        ));
    }
    let mut header = div().h(px(38.)).flex().items_center().gap(px(10.)).pl(px(8.)).pr(px(10.))
        .border_b_1().border_color(p.border).bg(p.surface).child(tabs);
    if let Some(resp) = resp {
        let status = resp.get("status").and_then(Value::as_u64).unwrap_or(0);
        let time = resp.get("timeMs").and_then(Value::as_u64).unwrap_or(0);
        let size = resp.get("size").and_then(Value::as_u64).unwrap_or(0);
        let mut info = div().flex_shrink_0().flex().items_center().gap(px(10.));
        if tests_len > 0 {
            let all_ok = tests_passed == tests_len;
            info = info.child(pill(
                if all_ok { format!("PASS {tests_passed}") } else { format!("FAIL {}", tests_len - tests_passed) },
                if all_ok { p.ok } else { p.danger },
                if all_ok { p.ok_soft } else { p.danger_soft },
            ));
        }
        if status == 0 {
            info = info.child(pill(
                resp.get("errorCode").and_then(Value::as_str).unwrap_or("error"),
                p.danger, p.danger_soft,
            ));
            if response_retry_visible(response(cx)) {
                info = info.child(button(cx, "response-retry", "重试", || Intent::SendCurrent));
            }
        } else {
            info = info.child(status_pill(status, cx.mode));
        }
        info = info.child(label(format!("{time} ms"), 10.5, p.ink_soft))
            .child(label(format_bytes(size), 10.5, p.ink_soft));
        if resp.get("truncated").and_then(Value::as_bool).unwrap_or(false) {
            info = info.child(pill("已截断", p.warn, p.warn_soft));
        }
        header = header.child(info);
    }
    let mut body = div().relative().flex_1().min_h(px(0.)).flex().child(response_tab_body(cx));
    if response_loading(cx.snap) {
        let overlay = div().absolute().inset_0().flex().items_center().justify_center().bg(p.surface)
            .child(super::widgets::modal_shadow(
                div().flex().items_center().gap(px(10.)).px(px(14.)).py(px(10.)).rounded(px(10.))
                    .border_1().border_color(p.border).bg(p.surface)
                    .child(super::widgets::send_pulse(&p))
                    .child(label("正在发送请求…", 11.5, p.ink))
                    .child(button(cx, "response-cancel", "取消发送", || Intent::CancelSend(String::new()))),
                cx.mode,
            ));
        body = body.child(overlay);
    }
    div().flex_1().min_w(px(0.)).min_h(px(0.)).flex().flex_col().bg(p.surface)
        .child(header)
        .child(body)
}

pub fn response_tab_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let Some(resp) = response(cx) else {
        return div().flex_1().min_h(px(0.)).flex().flex_col().bg(p.surface)
            .child(empty_state("还没有响应", "填写 URL 点击「发送」，响应体、状态码、脚本日志与断言结果会出现在这里。", cx.mode));
    };
    match cx.response_tab {
        ResponseTab::Body => body_tab(cx, resp),
        ResponseTab::Sse => sse_tab(cx, resp),
        ResponseTab::Timing => timing_tab(cx, resp),
        ResponseTab::Raw => raw_tab(cx, resp),
        ResponseTab::Headers => headers_tab(cx, resp),
        ResponseTab::Cookies => cookies_tab(cx, resp),
        ResponseTab::Tests => tests_tab(cx, resp),
        ResponseTab::Logs => logs_tab(cx),
        ResponseTab::Assertions => assertions_tab(cx, resp),
        ResponseTab::Validate => validate_tab(cx, resp),
        ResponseTab::Curl => curl_tab(cx),
    }
}

fn body_toolbar(cx: &Cx<'_>, text: &str, file: &str) -> Div {
    let p = palette(cx.mode);
    let mode = view_mode(cx);
    let target = if body_kind(cx) == "json" { format!("response.{file}.json") } else { format!("response.{file}.txt") };
    let copy_btn = copy_clickable(text.to_string(),
        div().px(px(7.)).py(px(3.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface)
            .child(label("复制", 9.5, p.ink_soft)), &p, "复制");
    let download_btn = super::widgets::save_clickable(target, text.to_string(),
        div().px(px(7.)).py(px(3.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface)
            .child(label("下载", 9.5, p.ink_soft)), &p, cx.dispatch.clone());
    div().flex().items_center().gap(px(6.)).px(px(12.)).py(px(6.))
        .border_b_1().border_color(p.border).bg(p.surface)
        .child(chip(cx, "Pretty", mode == "pretty", || Intent::SetModalField("response.view".into(), "pretty".into())))
        .child(chip(cx, "Tree", mode == "tree", || Intent::SetModalField("response.view".into(), "tree".into())))
        .child(chip(cx, "Raw", mode == "raw", || Intent::SetModalField("response.view".into(), "raw".into())))
        .child(div().w(px(180.)).child(field(cx, "find", "查找响应内容…")))
        .child(find_count(cx, text))
        .child(div().ml_auto().flex().items_center().gap(px(5.))
            .child(label(format!("内容类型: {}", body_kind(cx)), 9.5, p.ink_faint))
            .child(copy_btn)
            .child(download_btn))
}

fn find_count(cx: &Cx<'_>, text: &str) -> Div {
    let p = palette(cx.mode);
    let query = cx.snap.find_query.trim();
    let count = if query.is_empty() { 0 } else { text.to_lowercase().matches(&query.to_lowercase()).count() };
    div().child(label(format!("{count} 处匹配"), 9.5, if count > 0 { p.brand[6] } else { p.ink_faint }))
}

fn body_tab(cx: &Cx<'_>, resp: &Value) -> Div {
    let p = palette(cx.mode);
    let text = body_text(cx);
    let mode = view_mode(cx);
    let missing = resp.get("missingVariables").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col();
    if !missing.is_empty() {
        col = col.child(div().px(px(12.)).py(px(5.)).bg(p.warn_soft).border_b_1().border_color(p.border)
            .child(div().flex().items_center().gap(px(2.)).child(label("未解析变量：", 10., p.warn))
                .child(raw_label(missing.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "), 10., p.warn))));
    }
    col = col.child(body_toolbar(cx, &text, "body"));
    let pane = if text.is_empty() {
        div().flex_1().min_h(px(0.)).flex().flex_col().bg(p.code_bg)
            .child(empty_state("响应体为空", match resp.get("bodyKind").and_then(Value::as_str) {
                Some("empty") => "服务器返回空响应体",
                _ => "没有可显示的内容",
            }, cx.mode))
    } else if mode == "raw" || body_kind(cx) != "json" {
        let lines = highlighted_lines(&text, &cx.snap.find_query, &p);
        scroll_pane(lines, &p)
    } else if mode == "tree" {
        match serde_json::from_str::<Value>(&text) {
            Ok(parsed) => scroll_pane(render_json_tree(&parsed, &cx.snap.find_query, &p, 0), &p),
            Err(_) => scroll_pane(highlighted_lines(&text, &cx.snap.find_query, &p), &p),
        }
    } else {
        let pretty = match serde_json::from_str::<Value>(&text) {
            Ok(parsed) => serde_json::to_string_pretty(&parsed).unwrap_or(text.clone()),
            Err(_) => text.clone(),
        };
        scroll_pane(highlighted_lines(&pretty, &cx.snap.find_query, &p), &p)
    };
    col.child(pane)
}

fn scroll_pane(content: Div, p: &Palette) -> Div {
    div().flex_1().min_h(px(0.)).scroll_y()
        .bg(p.code_bg).p(px(12.)).child(content)
}

fn highlighted_lines(text: &str, query: &str, p: &Palette) -> Div {
    let mut col = div().flex().flex_col().gap(px(1.));
    let query_lower = query.trim().to_lowercase();
    let max_lines = 3000usize;
    for (index, line) in text.lines().take(max_lines).enumerate() {
        let row = json_highlight_line(line, p, &query_lower, index as u32 + 1);
        col = col.child(row);
    }
    if text.lines().count() > max_lines {
        col = col.child(label(format!("… 其余 {} 行已折叠（下载查看完整内容）", text.lines().count() - max_lines), 10., p.ink_faint));
    }
    col
}

fn line_spans(line: &str, query_lower: &str, base_color: gpui_kit::Rgba, match_bg: gpui_kit::Rgba) -> Div {
    if query_lower.is_empty() {
        return div().child(raw_label(line.to_string(), 11., base_color));
    }
    let lower = line.to_lowercase();
    if !lower.contains(query_lower) {
        return div().child(raw_label(line.to_string(), 11., base_color));
    }
    let mut row = div().flex().flex_wrap();
    let mut rest = line;
    let mut lower_rest = lower.as_str();
    let query_len = query_lower.len();
    while let Some(pos) = lower_rest.find(query_lower) {
        if pos > 0 {
            row = row.child(raw_label(rest[..pos].to_string(), 11., base_color));
        }
        let end = (pos + query_len).min(rest.len());
        row = row.child(div().bg(match_bg).child(raw_label(rest[pos..end].to_string(), 11., base_color)));
        rest = &rest[end..];
        lower_rest = &lower_rest[end..];
    }
    if !rest.is_empty() {
        row = row.child(raw_label(rest.to_string(), 11., base_color));
    }
    row
}

fn json_highlight_line(line: &str, p: &Palette, query_lower: &str, _line_no: u32) -> Div {
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();
    let pad = " ".repeat(indent.min(40));
    let mut row = div().flex().items_center();
    if !pad.is_empty() {
        row = row.child(raw_mono(pad, 11., p.code_ink));
    }
    if let Some((key, rest_colon_and_value)) = trimmed.split_once(':') {
        let key_clean = key.trim().trim_matches('"');
        let looks_like_key = key.trim_start().starts_with('"') && key.trim_end().ends_with('"');
        if looks_like_key {
            row = row.child(raw_mono(format!("\"{key_clean}\""), 11., p.json_key));
            row = row.child(raw_mono(":", 11., p.code_ink));
            let value = rest_colon_and_value.trim_end().trim_end_matches(',');
            row = row.child(line_spans(&format!(" {}", rest_colon_and_value.trim_start()), query_lower, value_color(value, p), p.brand[1]));
            return row;
        }
    }
    let color = value_color(trimmed, p);
    row.child(line_spans(trimmed, query_lower, color, p.brand[1]))
}

fn value_color(value: &str, p: &Palette) -> gpui_kit::Rgba {
    let trimmed = value.trim();
    if trimmed.starts_with('"') {
        p.json_string
    } else if trimmed == "true" || trimmed == "false" || trimmed == "null" {
        p.json_bool
    } else if trimmed.chars().next().is_some_and(|c| c == '-' || c.is_ascii_digit()) {
        p.json_number
    } else {
        p.code_ink
    }
}

fn render_json_tree(value: &Value, query: &str, p: &Palette, depth: usize) -> Div {
    let mut col = div().flex().flex_col().gap(px(2.));
    if depth > 12 {
        return col.child(label("… 嵌套过深，切换到 Raw 查看", 10.5, p.ink_faint));
    }
    match value {
        Value::Object(map) => {
            for (index, (key, child)) in map.iter().enumerate() {
                if index >= 200 {
                    col = col.child(label(format!("… 其余 {} 项已折叠", map.len() - 200), 10., p.ink_faint));
                    break;
                }
                let key_match = !query.trim().is_empty() && key.to_lowercase().contains(&query.trim().to_lowercase());
                let header = div().flex().items_center().gap(px(6.))
                    .when(depth > 0, |el| el.pl(px((depth * 14) as f32)))
                    .child(icon(IconName::ChevronDown, 9., p.ink_faint))
                    .child(raw_mono(format!("\"{key}\""), 11., p.json_key))
                    .when(child.is_object() || child.is_array(), |el| el.child(label(
                        if child.is_object() { "object" } else { "array" }, 9.5, p.ink_faint,
                    )))
                    .when(key_match, |el| el.bg(p.brand[1]).rounded(px(4.)));
                col = col.child(header);
                match child {
                    Value::Object(_) | Value::Array(_) => col = col.child(render_json_tree(child, query, p, depth + 1)),
                    scalar => col = col.child(
                        div().pl(px((depth * 14 + 22) as f32)).child(scalar_line(scalar, query, p)),
                    ),
                }
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                if index >= 100 {
                    col = col.child(label(format!("… 其余 {} 项已折叠", items.len() - 100), 10., p.ink_faint));
                    break;
                }
                let head = div().flex().items_center().gap(px(6.)).pl(px((depth * 14) as f32))
                    .child(icon(IconName::ChevronDown, 9., p.ink_faint))
                    .child(mono(format!("[{index}]"), 10., p.ink_faint));
                col = col.child(head);
                match child {
                    Value::Object(_) | Value::Array(_) => col = col.child(render_json_tree(child, query, p, depth + 1)),
                    scalar => col = col.child(div().pl(px((depth * 14 + 22) as f32)).child(scalar_line(scalar, query, p))),
                }
            }
        }
        scalar => col = col.child(scalar_line(scalar, query, p)),
    }
    col
}

fn scalar_line(value: &Value, query: &str, p: &Palette) -> Div {
    let text = match value {
        Value::String(s) => format!("\"{s}\""),
        other => other.to_string(),
    };
    let color = match value {
        Value::String(_) => p.json_string,
        Value::Bool(_) | Value::Null => p.json_bool,
        Value::Number(_) => p.json_number,
        _ => p.code_ink,
    };
    let query_lower = query.trim().to_lowercase();
    let mut row = div().flex().items_center().gap(px(6.));
    if query_lower.is_empty() || !text.to_lowercase().contains(&query_lower) {
        return row.child(raw_mono(text, 11., color));
    }
    let lower = text.to_lowercase();
    let mut rest = text.as_str();
    let mut lower_rest = lower.as_str();
    while let Some(pos) = lower_rest.find(&query_lower) {
        if pos > 0 {
            row = row.child(raw_mono(rest[..pos].to_string(), 11., color));
        }
        let end = (pos + query_lower.len()).min(rest.len());
        row = row.child(div().bg(p.brand[1]).child(raw_mono(rest[pos..end].to_string(), 11., color)));
        rest = &rest[end..];
        lower_rest = &lower_rest[end..];
    }
    if !rest.is_empty() {
        row = row.child(raw_mono(rest.to_string(), 11., color));
    }
    row
}

fn sse_tab(cx: &Cx<'_>, resp: &Value) -> Div {
    let p = palette(cx.mode);
    let text = body_text(cx);
    let is_sse = resp.get("headers").and_then(Value::as_array).map(|headers| {
        headers.iter().any(|h| {
            h.get("name").and_then(Value::as_str).map(|n| n.eq_ignore_ascii_case("content-type")).unwrap_or(false)
                && h.get("value").and_then(Value::as_str).map(|v| v.contains("text/event-stream")).unwrap_or(false)
        })
    }).unwrap_or(false);
    let events: Vec<&str> = text.lines().filter(|line| line.starts_with("data:") || line.starts_with("event:")).take(500).collect();
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col();
    col = col.child(div().px(px(12.)).py(px(6.)).border_b_1().border_color(p.border).bg(p.surface)
        .flex().items_center().gap(px(8.))
        .child(pill(if is_sse { "SSE 流" } else { "非 SSE" }, if is_sse { p.ok } else { p.ink_faint }, if is_sse { p.ok_soft } else { p.surface_muted }))
        .child(label(format!("事件行 {} 条", events.len()), 10., p.ink_faint))
        .child(label("响应体已由 reqora-core 收集，可复制/下载原始流", 10., p.ink_faint)));
    let mut list = div().flex().flex_col().gap(px(4.));
    if events.is_empty() {
        list = list.child(label(if is_sse { "流中没有 data/event 行" } else { "响应不是 text/event-stream；切换到 Body 查看内容" }, 10.5, p.ink_faint));
    }
    for (index, line) in events.iter().enumerate() {
        list = list.child(div().flex().items_start().gap(px(8.)).px(px(8.)).py(px(4.)).rounded(px(5.)).bg(p.surface_muted)
            .child(label(format!("{}", index + 1), 9.5, p.ink_faint))
            .child(raw_mono(line.trim_start_matches("data:").trim_start_matches("event:").trim(), 10.5, p.code_ink)));
    }
    col.child(div().flex_1().min_h(px(0.)).scroll_y().p(px(12.)).child(list))
}

fn timing_tab(cx: &Cx<'_>, resp: &Value) -> Div {
    let p = palette(cx.mode);
    let timings = resp.get("timings").cloned().unwrap_or(Value::Null);
    let total = timings.get("totalMs").and_then(Value::as_u64)
        .or_else(|| resp.get("timeMs").and_then(Value::as_u64)).unwrap_or(0).max(1);
    let rows = [
        ("DNS 解析", "dnsMs", p.brand[4]),
        ("TCP 连接", "tcpMs", p.json_bool),
        ("TLS 握手", "tlsMs", p.json_number),
        ("服务器处理 (TTFB)", "serverMs", p.ok),
        ("内容传输", "transferMs", p.danger),
    ];
    let mut col = div().flex_1().min_h(px(0.)).scroll_y().p(px(14.)).flex().flex_col().gap(px(10.));
    col = col.child(div().flex().items_center().gap(px(12.))
        .child(label(format!("总耗时 {} ms", resp.get("timeMs").and_then(Value::as_u64).unwrap_or(0)), 13., p.ink))
        .child(pill(format!("协议 {}", timings.get("protocol").and_then(Value::as_str).unwrap_or("-")), p.ink_soft, p.surface_muted))
        .child(if timings.get("reused").and_then(Value::as_bool).unwrap_or(false) {
            pill("复用连接", p.ok, p.ok_soft)
        } else {
            pill("新建连接", p.warn, p.warn_soft)
        })
        .child(if timings.get("tlsMerged").and_then(Value::as_bool).unwrap_or(false) {
            pill("TLS 计入 TCP", p.ink_soft, p.surface_muted)
        } else {
            div()
        }));
    for (title, key, color) in rows {
        let ms = timings.get(key).and_then(Value::as_u64).unwrap_or(0);
        let ratio = (ms as f32 / total as f32).clamp(0.0, 1.0);
        col = col.child(div().flex().flex_col().gap(px(3.))
            .child(div().flex().items_center().gap(px(8.))
                .child(div().w(px(150.)).child(label(title, 11., p.ink_soft)))
                .child(raw_mono(format!("{ms} ms"), 11., p.ink))
                .child(label(format!("{:.0}%", ratio * 100.0), 10., p.ink_faint)))
            .child(div().h(px(6.)).w_full().rounded(px(3.)).bg(p.surface_muted)
                .child(div().h(px(6.)).w(px((ratio * 520.0).max(if ms > 0 { 3.0 } else { 0.0 }))).rounded(px(3.)).bg(color))));
    }
    col.child(div().pt(px(6.)).border_t_1().border_color(p.border)
        .child(label("所有计时点均来自 reqora-core 真实测量；0 表示该阶段未发生（连接复用/字面 IP/非 TLS）", 10., p.ink_faint)))
}

fn raw_tab(cx: &Cx<'_>, resp: &Value) -> Div {
    let p = palette(cx.mode);
    let raw_req = resp.get("rawRequest").and_then(Value::as_str).unwrap_or("").to_string();
    let raw_resp = resp.get("rawResponse").and_then(Value::as_str).unwrap_or("").to_string();
    let mut col = div().flex_1().min_h(px(0.)).scroll_y().p(px(12.)).flex().flex_col().gap(px(10.));
    for (title, text) in [("原始请求（已脱敏）", raw_req), ("原始响应", raw_resp)] {
        let copy = copy_clickable(text.clone(),
            div().px(px(7.)).py(px(3.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface)
                .child(label("复制", 9.5, p.ink_soft)), &p, "复制");
        let mut block = div().rounded(px(6.)).border_1().border_color(p.border).bg(p.code_bg).p(px(10.));
        if text.is_empty() {
            block = block.child(label("无内容", 10.5, p.ink_faint));
        } else {
            for line in text.lines().take(200) {
                block = block.child(raw_mono(line.to_string(), 10.5, p.code_ink));
            }
            if text.lines().count() > 200 {
                block = block.child(label(format!("… 其余 {} 行已折叠", text.lines().count() - 200), 10., p.ink_faint));
            }
        }
        col = col.child(div().flex().flex_col().gap(px(4.))
            .child(div().flex().items_center().gap(px(8.)).child(label(title, 11., p.ink_soft)).child(div().ml_auto().child(copy)))
            .child(block));
    }
    col
}

fn headers_tab(cx: &Cx<'_>, resp: &Value) -> Div {
    let p = palette(cx.mode);
    let headers = resp.get("headers").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut col = div().flex_1().min_h(px(0.)).scroll_y().p(px(12.)).flex().flex_col().gap(px(4.));
    col = col.child(section_title(format!("响应头 · {} 项", headers.len()), &p));
    if headers.is_empty() {
        return col.child(label("无响应头", 10.5, p.ink_faint));
    }
    for header in &headers {
        let name = header.get("name").and_then(Value::as_str).unwrap_or("");
        let value = header.get("value").and_then(Value::as_str).unwrap_or("");
        let copy = copy_clickable(format!("{name}: {value}"),
            div().px(px(6.)).py(px(2.)).rounded(px(4.)).child(label("复制", 9., p.ink_faint)), &p, "复制");
        col = col.child(div().flex().items_start().gap(px(10.)).px(px(8.)).py(px(5.)).rounded(px(5.)).bg(p.surface_muted)
            .child(div().w(px(170.)).child(raw_mono(name.to_string(), 10.5, p.json_key)))
            .child(div().flex_1().child(raw_mono(value.to_string(), 10.5, p.code_ink)))
            .child(copy));
    }
    col
}

fn cookies_tab(cx: &Cx<'_>, resp: &Value) -> Div {
    let p = palette(cx.mode);
    let headers = resp.get("headers").and_then(Value::as_array).cloned().unwrap_or_default();
    let set_cookies: Vec<String> = headers.iter().filter_map(|h| {
        let name = h.get("name").and_then(Value::as_str).unwrap_or("");
        if name.eq_ignore_ascii_case("set-cookie") {
            h.get("value").and_then(Value::as_str).map(str::to_string)
        } else { None }
    }).collect();
    let mut col = div().flex_1().min_h(px(0.)).scroll_y().p(px(12.)).flex().flex_col().gap(px(6.));
    col = col.child(div().flex().items_center().gap(px(8.))
        .child(label(format!("Set-Cookie · {} 项", set_cookies.len()), 11.5, p.ink))
        .child(div().ml_auto().child(button(cx, "cookies-clear", "清空 Cookie 罐", || Intent::InvokeProtocol("cookie-clear".into(), serde_json::json!({})))))
        .child(button(cx, "cookies-refresh", "刷新罐", || Intent::InvokeProtocol("cookie-list".into(), serde_json::json!({})))));
    if set_cookies.is_empty() {
        col = col.child(label("此响应未设置 Cookie。Cookie 罐内容由 reqora-core CookieStore 管理。", 10.5, p.ink_faint));
    }
    for cookie in set_cookies {
        let mut parts = cookie.split(';');
        let pair = parts.next().unwrap_or("");
        let attrs: Vec<&str> = parts.map(str::trim).filter(|s| !s.is_empty()).collect();
        col = col.child(div().rounded(px(6.)).border_1().border_color(p.border).bg(p.surface_muted).p(px(8.))
            .flex().flex_col().gap(px(3.))
            .child(raw_mono(pair, 10.5, p.code_ink))
            .when(!attrs.is_empty(), |el| el.child(raw_label(attrs.join(" · "), 9.5, p.ink_faint))));
    }
    if let Some(cookies) = cx.snap.protocol_result.as_ref().and_then(|r| r.get("result")) {
        let text = serde_json::to_string_pretty(cookies).unwrap_or_default();
        col = col.child(div().flex().items_center().gap(px(4.)).child(label("Cookie 罐:", 10., p.ink_soft)).child(raw_label(text.chars().take(400).collect::<String>(), 10., p.ink_soft)));
    }
    col
}

fn tests_tab(cx: &Cx<'_>, resp: &Value) -> Div {
    let p = palette(cx.mode);
    let tests = resp.get("tests").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut col = div().flex_1().min_h(px(0.)).scroll_y().p(px(12.)).flex().flex_col().gap(px(6.));
    if tests.is_empty() {
        return col.child(empty_state("暂无测试结果", "在编辑器「断言」中添加 status/body/jsonpath 断言后发送即可评估", cx.mode));
    }
    let passed = tests.iter().filter(|t| t.get("ok").and_then(Value::as_bool).unwrap_or(false)).count();
    col = col.child(div().flex().items_center().gap(px(6.))
        .child(pill(format!("通过 {passed}"), p.ok, p.ok_soft))
        .child(pill(format!("失败 {}", tests.len() - passed), p.danger, p.danger_soft)));
    for test in &tests {
        let ok = test.get("ok").and_then(Value::as_bool).unwrap_or(false);
        let name = test.get("name").and_then(Value::as_str).unwrap_or("");
        let message = test.get("message").and_then(Value::as_str).unwrap_or("");
        col = col.child(div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(6.)).rounded(px(6.))
            .border_1().border_color(if ok { p.ok } else { p.danger })
            .bg(if ok { p.ok_soft } else { p.danger_soft })
            .child(icon(if ok { IconName::CircleCheck } else { IconName::CircleX }, 12., if ok { p.ok } else { p.danger }))
            .child(div().flex_1().flex().flex_col()
                .child(raw_mono(name.to_string(), 10.5, p.ink))
                .child(raw_label(message.to_string(), 9.5, p.ink_soft))));
    }
    col
}

fn logs_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let filter = cx.snap.console_filter.clone();
    let mut col = div().flex_1().min_h(px(0.)).scroll_y().p(px(12.)).flex().flex_col().gap(px(4.));
    col = col.child(div().flex().items_center().gap(px(6.))
        .child(chip(cx, "全部", filter == "all", || Intent::SetModalField("console.filter".into(), "all".into())))
        .child(chip(cx, "仅本次响应", filter == "last", || Intent::SetModalField("console.filter".into(), "last".into())))
        .child(div().ml_auto().child(button(cx, "logs-clear", "清空日志", || Intent::ClearHistory))));
    let logs: Vec<&String> = cx.snap.logs.iter().rev()
        .filter(|line| filter != "last" || line.contains("响应"))
        .take(300).collect();
    if logs.is_empty() {
        col = col.child(label("暂无运行日志", 10.5, p.ink_faint));
    }
    for line in logs {
        col = col.child(raw_mono(line.as_str(), 10., p.code_ink));
    }
    col
}

fn assertions_tab(cx: &Cx<'_>, resp: &Value) -> Div {
    let p = palette(cx.mode);
    let tests = resp.get("tests").and_then(Value::as_array).cloned().unwrap_or_default();
    let draft_assertions = cx.snap.draft.get("assertions").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut col = div().flex_1().min_h(px(0.)).scroll_y().p(px(12.)).flex().flex_col().gap(px(6.));
    col = col.child(section_title(format!("当前请求断言 · 配置 {} 条 / 已评估 {} 条", draft_assertions.len(), tests.len()), &p));
    for row in &draft_assertions {
        let id = row.get("id").and_then(Value::as_str).unwrap_or("");
        let name = row.get("name").and_then(Value::as_str).unwrap_or("");
        let label = crate::assertion_tools::assertion_label(row);
        let enabled = row.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let matched = tests.iter().find(|test| {
            if !id.is_empty() && test.get("id").and_then(Value::as_str) == Some(id) {
                return true;
            }
            if test.get("source").and_then(Value::as_str) == Some("expect") {
                return false;
            }
            if test.get("id").and_then(Value::as_str).is_some_and(|value| !value.is_empty()) {
                return false;
            }
            let test_name = test.get("name").and_then(Value::as_str).unwrap_or("");
            (!name.trim().is_empty() && test_name == name) || test_name == label
        });
        let (text, fg, bg) = match matched {
            Some(test) if test.get("ok").and_then(Value::as_bool).unwrap_or(false) => ("通过", p.ok, p.ok_soft),
            Some(_) => ("失败", p.danger, p.danger_soft),
            None => ("未评估", p.ink_faint, p.surface_muted),
        };
        col = col.child(div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(5.)).rounded(px(6.)).bg(p.surface_muted)
            .child(pill(text, fg, bg))
            .when(!enabled, |el| el.opacity(0.55))
            .child(raw_mono(label, 10.5, p.code_ink)));
    }
    if draft_assertions.is_empty() {
        col = col.child(label("当前请求尚未配置断言", 10.5, p.ink_faint));
    }
    col
}

fn validate_tab(cx: &Cx<'_>, resp: &Value) -> Div {
    let p = palette(cx.mode);
    let mut col = div().flex_1().min_h(px(0.)).scroll_y().p(px(12.)).flex().flex_col().gap(px(6.));
    let status = resp.get("status").and_then(Value::as_u64).unwrap_or(0);
    let body_kind = resp.get("bodyKind").and_then(Value::as_str).unwrap_or("empty");
    let body = body_text(cx);
    let missing = resp.get("missingVariables").and_then(Value::as_array).cloned().unwrap_or_default();
    let json_valid = body_kind != "json" || serde_json::from_str::<Value>(&body).is_ok();
    let rows: Vec<(&str, bool, String)> = vec![
        ("URL 合法", resp.get("url").and_then(Value::as_str).map(|u| u.starts_with("http://") || u.starts_with("https://") || u.starts_with("ws://") || u.starts_with("wss://")).unwrap_or(false),
         resp.get("url").and_then(Value::as_str).unwrap_or("").to_string()),
        ("未缺失变量", missing.is_empty(), if missing.is_empty() { "所有 {{变量}} 已解析".into() } else { format!("缺失: {}", missing.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")) }),
        ("HTTP 状态有效", status >= 100 || resp.get("errorCode").is_some(), format!("status={status}")),
        ("JSON 响应可解析", json_valid, if json_valid { "OK".into() } else { "Content-Type 为 JSON 但正文解析失败".into() }),
        ("响应未截断", !resp.get("truncated").and_then(Value::as_bool).unwrap_or(false), format!("inlineBytes={} totalLines={}", resp.get("inlineBytes").and_then(Value::as_u64).unwrap_or(0), resp.get("totalLines").and_then(Value::as_u64).unwrap_or(0))),
        ("内容编码", true, resp.get("contentEncoding").and_then(Value::as_str).unwrap_or("未压缩/未应用解码器").to_string()),
    ];
    for (title, ok, detail) in rows {
        col = col.child(div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(6.)).rounded(px(6.))
            .border_1().border_color(if ok { p.border } else { p.danger }).bg(if ok { p.surface_muted } else { p.danger_soft })
            .child(icon(if ok { IconName::CircleCheck } else { IconName::CircleAlert }, 12., if ok { p.ok } else { p.danger }))
            .child(div().w(px(150.)).child(label(title, 10.5, p.ink)))
            .child(div().flex_1().child(raw_label(detail, 10., p.ink_soft))));
    }
    col
}

pub fn draft_to_curl(draft: &Value) -> String {
    let method = draft.get("method").and_then(Value::as_str).unwrap_or("GET");
    let url = draft.get("url").and_then(Value::as_str).unwrap_or("");
    let mut parts = vec!["curl".to_string()];
    if method != "GET" {
        parts.push(format!("-X {method}"));
    }
    if let Some(headers) = draft.get("headers").and_then(Value::as_array) {
        for header in headers {
            if !header.get("enabled").and_then(Value::as_bool).unwrap_or(true) { continue; }
            let key = header.get("key").and_then(Value::as_str).unwrap_or("");
            let value = header.get("value").and_then(Value::as_str).unwrap_or("");
            if !key.is_empty() {
                parts.push(format!("-H '{}'", format!("{key}: {value}").replace('\'', "'\\''")));
            }
        }
    }
    let body = draft.get("body").cloned().unwrap_or(Value::Null);
    let kind = body.get("type").and_then(Value::as_str).unwrap_or("none");
    match kind {
        "json" => {
            let content = body.get("content").and_then(Value::as_str).unwrap_or("");
            if !content.is_empty() {
                if !draft_has_header(draft, "content-type") {
                    parts.push("-H 'Content-Type: application/json'".into());
                }
                parts.push(format!("-d '{}'", content.replace('\'', "'\\''")));
            }
        }
        "raw" => {
            let content = body.get("content").and_then(Value::as_str).unwrap_or("");
            if !content.is_empty() {
                parts.push(format!("-d '{}'", content.replace('\'', "'\\''")));
            }
        }
        "graphql" => {
            let query = body.get("query").and_then(Value::as_str).unwrap_or("");
            let variables = body.get("variables").and_then(Value::as_str).unwrap_or("{}");
            let payload = serde_json::json!({ "query": query, "variables": serde_json::from_str::<Value>(variables).unwrap_or(serde_json::json!({})) });
            parts.push("-H 'Content-Type: application/json'".into());
            parts.push(format!("-d '{}'", payload.to_string().replace('\'', "'\\''")));
        }
        "formUrlEncoded" | "formData" | "form-urlencoded" | "form-data" => {
            for row in body.get("items").and_then(Value::as_array).into_iter().flatten() {
                let key = row.get("key").and_then(Value::as_str).unwrap_or("");
                let value = row.get("value").and_then(Value::as_str).unwrap_or("");
                if key.is_empty() { continue; }
                if kind == "formData" || kind == "form-data" {
                    parts.push(format!("-F '{}'", format!("{key}={value}").replace('\'', "'\\''")));
                } else {
                    parts.push("--data-urlencode".into());
                    parts.push(format!("'{}'", format!("{key}={value}").replace('\'', "'\\''")));
                }
            }
        }
        "binary" => {
            if let Some(path) = body.get("path").or_else(|| body.get("content")).and_then(Value::as_str)
                && !path.is_empty() {
                    parts.push(format!("--data-binary '@{}'", path.replace('\'', "'\\''")));
                }
        }
        _ => {}
    }
    if let Some(auth) = draft.get("auth") {
        match auth.get("type").and_then(Value::as_str).unwrap_or("none") {
            "bearer" => {
                if !draft_has_header(draft, "authorization") {
                    let token = auth.get("token").and_then(Value::as_str).unwrap_or("");
                    parts.push(format!("-H 'Authorization: Bearer {}'", token.replace('\'', "'\\''")));
                }
            }
            "basic"
                if !draft_has_header(draft, "authorization") => {
                    let user = auth.get("username").and_then(Value::as_str).unwrap_or("");
                    parts.push(format!("-u '{}'", format!("{user}:<password>").replace('\'', "'\\''")));
                }
            _ => {}
        }
    }
    parts.push(format!("'{}'", url.replace('\'', "'\\''")));
    // Egress gate mirrors Web `exportFormats.ts` (`redactSnapshot` + `egressText`):
    // cURL is copied/downloaded outside the device, so redact free text here
    // as well as at the `Intent::SaveExport` / `engine::save_export` outlet.
    crate::redact::redact_free_text(&parts.join(" "))
}

fn draft_has_header(draft: &Value, name: &str) -> bool {
    draft.get("headers").and_then(Value::as_array).map(|headers| headers.iter().any(|h| {
        h.get("key").and_then(Value::as_str).map(|k| k.eq_ignore_ascii_case(name)).unwrap_or(false)
    })).unwrap_or(false)
}

fn curl_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let command = draft_to_curl(&cx.snap.draft);
    let copy = copy_clickable(command.clone(),
        div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface)
            .child(label("复制 cURL", 10., p.ink_soft)), &p, "复制");
    let download = super::widgets::save_clickable("request.curl.sh".into(), command.clone(),
        div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface)
            .child(label("下载脚本", 10., p.ink_soft)), &p, cx.dispatch.clone());
    div().flex_1().min_h(px(0.)).flex().flex_col()
        .child(div().flex().items_center().gap(px(8.)).px(px(12.)).py(px(6.)).border_b_1().border_color(p.border)
            .child(label("cURL 代码生成（与当前请求草稿一致）", 11., p.ink_soft))
            .child(div().ml_auto().flex().items_center().gap(px(5.)).child(copy).child(download)))
        .child(div().flex_1().min_h(px(0.)).scroll_y().p(px(12.)).bg(p.code_bg)
            .child(raw_mono(command, 11., p.code_ink)))
}

#[allow(dead_code)]
fn _unused(cx: &Cx<'_>) -> Div {
    let _ = apply_click_app(div(), |_| {});
    let _ = hoverable(div(), &palette(cx.mode));
    let _ = ThemeMode::Light;
    div()
}
