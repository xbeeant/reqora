//! SSE / timeline response sub-tab mirroring Web `SseViewer.tsx`:
//! merged text (+ reasoning fold), event timeline with filter/expand, raw
//! event copy and merge-rule settings persisted in `settings.sseMerge`.

use gpui_kit::prelude::*;
use gpui_kit::FontWeight;
use gpui_kit::SharedString;
use gpui_kit::{Div, div, px};
use serde_json::Value;

use crate::i18n::{Lang, t_for};
use crate::state::Intent;
use crate::theme::{palette, ThemeMode};

use super::sse::{self, SseFrame, SseMergeConfig};
use super::widgets::{
    ScrollExt, clickable, copy_clickable, empty_state, field, icon, label,
    mini_badge, pill, raw_label, raw_mono,
};
use super::{Cx, InputBinding, InputSpec};

fn zh(key: &str) -> String {
    t_for(Lang::Zh, key)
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

fn field_modal(cx: &Cx<'_>, key: &str, default: &str) -> String {
    cx.snap.modal_fields.get(key).cloned().unwrap_or_else(|| default.to_string())
}

fn mode_hint_key(mode: &str) -> &'static str {
    sse::SSE_MODES.iter().find(|(id, _, _)| *id == mode).map(|(_, _, hint)| *hint).unwrap_or("")
}

fn mode_label_key(mode: &str) -> &'static str {
    sse::SSE_MODES.iter().find(|(id, _, _)| *id == mode).map(|(_, label, _)| *label).unwrap_or("")
}

/// Registered model inputs for the SSE view.
pub(crate) fn input_specs(snap: &crate::workspace::WorkspaceSnapshot) -> Vec<InputSpec> {
    vec![InputSpec {
        id: "modal:sse.filter".into(),
        value: snap.modal_fields.get("sse.filter").cloned().unwrap_or_default(),
        placeholder: zh("response.sse.filterPlaceholder"),
        multiline: false,
        sync: true,
        binding: InputBinding::Modal("sse.filter".into()),
    }]
}

fn status_chip(cx: &Cx<'_>, resp: &Value, format: &str, frames_len: usize, merged_len: usize) -> Div {
    let p = palette(cx.mode);
    let status = resp.get("status").and_then(Value::as_u64).unwrap_or(0);
    let status_text = resp.get("statusText").and_then(Value::as_str).unwrap_or("");
    let size = resp.get("size").and_then(Value::as_u64).unwrap_or(0);
    let time = resp.get("timeMs").and_then(Value::as_u64).unwrap_or(0);
    let truncated = resp.get("truncated").and_then(Value::as_bool).unwrap_or(false);
    let streaming = resp.get("sseStreaming").and_then(Value::as_bool).unwrap_or(false);
    let content_type = sse::content_type(resp);
    let ct_main = content_type.split(';').next().unwrap_or("").trim().to_string();
    let events_text = cx.t("response.sse.events").replace("{count}", &frames_len.to_string());
    let chars_text = cx.t("response.sse.chars").replace("{count}", &merged_len.to_string());
    let meta = format!("{status} {status_text} · {ct_main}");
    div().flex().flex_wrap().items_center().gap(px(8.)).px(px(12.)).py(px(6.))
        .border_b_1().border_color(p.border).bg(p.surface_muted)
        .text_size(px(10.5))
        .child(if streaming {
            pill("SSE 接收中…", p.brand[6], p.brand[0])
        } else {
            pill(cx.t("response.sse.done"), p.ok, p.ok_soft)
        })
        .child(pill(sse::format_label(format), p.ink_soft, p.surface_sunken))
        .child(label(events_text, 10.5, p.ink_soft))
        .when(merged_len > 0, |el| el.child(label(chars_text, 10.5, p.ink_soft)))
        .child(label(format_bytes(size), 10.5, p.ink_faint))
        .child(label(format!("{time} ms"), 10.5, p.ink_faint))
        .when(truncated, |el| el.child(pill(cx.t("response.sse.truncated"), p.warn, p.warn_soft)))
        .child(div().ml_auto().child(raw_label(meta, 10., p.ink_faint)))
}

fn merged_view(cx: &Cx<'_>, merged: &sse::MergeSnapshot, config: &SseMergeConfig) -> Div {
    let p = palette(cx.mode);
    let show_reasoning = field_modal(cx, "sse.showReasoning", "1") != "0";
    let mut col = div().flex_1().min_h(px(0.)).flex().flex_col();
    if !merged.reasoning_text.is_empty() {
        let label_text = cx.t("response.sse.reasoning").replace("{count}", &merged.reasoning_text.chars().count().to_string());
        let toggle = clickable(cx,
            div().flex().items_center().gap(px(6.)).text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(p.ink_soft)
                .child(icon(if show_reasoning { gpui_kit::assets::IconName::ChevronDown } else { gpui_kit::assets::IconName::ChevronRight }, 13., p.ink_soft))
                .child(icon(gpui_kit::assets::IconName::Sparkles, 13., p.brand[6]))
                .child(label(label_text, 11., p.ink_soft)),
            move || Intent::SetModalField("sse.showReasoning".into(), if show_reasoning { "0".into() } else { "1".into() }));
        let mut reasoning = div().flex().flex_col().gap(px(4.)).px(px(12.)).py(px(8.))
            .bg(p.surface_muted).border_b_1().border_color(p.border).child(toggle);
        if show_reasoning {
            reasoning = reasoning.child(div().max_h(px(180.)).scroll_y()
                .child(raw_mono(merged.reasoning_text.clone(), 10.5, p.ink_soft)));
        }
        col = col.child(reasoning);
    }
    let mode_note = if config.mode == "auto" {
        cx.t("response.sse.autoHint")
    } else {
        let key = mode_label_key(&config.mode);
        if key.is_empty() { String::new() } else { cx.t(key) }
    };
    let copy = copy_clickable(merged.merged_text.clone(),
        div().px(px(8.)).py(px(3.)).rounded(px(6.)).border_1().border_color(p.border).bg(p.surface)
            .child(label(cx.t("response.common.copy"), 10., p.ink_soft)), &p, "复制");
    col = col.child(
        div().flex_shrink_0().flex().items_center().gap(px(8.)).px(px(12.)).py(px(6.))
            .border_b_1().border_color(p.border).bg(p.surface_muted)
            .child(label(cx.t("response.sse.mergedTitle"), 10.5, p.ink_soft))
            .child(label(mode_note, 10., p.ink_faint))
            .child(div().ml_auto().child(copy)));
    if config.mode == "off" {
        col = col.child(div().m(px(12.)).p(px(10.)).rounded(px(7.)).bg(p.surface_muted)
            .child(label(cx.t("response.sse.offHint"), 10.5, p.ink_faint)));
    } else if merged.merged_text.is_empty() {
        col = col.child(div().m(px(12.)).p(px(10.)).rounded(px(7.)).bg(p.surface_muted)
            .child(label(cx.t("response.sse.noText"), 10.5, p.ink_faint)));
    } else {
        col = col.child(div().flex_1().min_h(px(0.)).scroll_y().p(px(12.)).bg(p.code_bg)
            .child(raw_mono(merged.merged_text.clone(), 11., p.code_ink)));
    }
    col
}

fn timeline_view(cx: &Cx<'_>, merged: &sse::MergeSnapshot) -> Div {
    let p = palette(cx.mode);
    let frames: &[SseFrame] = &merged.frames;
    let filter = field_modal(cx, "sse.filter", "");
    let needle = filter.trim().to_lowercase();
    let visible: Vec<(usize, &SseFrame)> = frames.iter().enumerate()
        .filter(|(_, frame)| {
            needle.is_empty() || format!("{} {} {}", frame.seq, frame.event, frame.data).to_lowercase().contains(&needle)
        })
        .collect();
    let selected = field_modal(cx, "sse.selected", "");
    let counter = format!("{} / {}", visible.len(), frames.len());
    let mut rows = div().flex().flex_col();
    if visible.is_empty() {
        rows = rows.child(empty_state("", &cx.t("response.sse.noMatch"), cx.mode));
    }
    for (position, (_, frame)) in visible.iter().enumerate() {
        let selected = selected.clone();
        let previous = if position > 0 { Some(visible[position - 1].1) } else { None };
        let delta = frame.at_ms.saturating_sub(previous.map(|prev| prev.at_ms).unwrap_or(0));
        let snippet = merged.snippets.get(frame.seq.saturating_sub(1)).cloned().unwrap_or_default();
        let open = selected == frame.seq.to_string();
        let data_preview = if frame.data.is_empty() {
            cx.t("response.sse.noData")
        } else {
            frame.data.replace('\n', " ⏎ ")
        };
        let seq_text = frame.seq.to_string();
        let data_label = data_preview.chars().take(160).collect::<String>();
        let mut row = div().flex().items_center().gap(px(6.)).px(px(10.)).py(px(4.))
            .border_b_1().border_color(p.border).text_size(px(10.5))
            .child(label("↓", 10., p.ink_faint))
            .child(mini_badge(seq_text.clone(), &p));
        let seq_for_click = seq_text;
        if frame.event != "message" {
            row = row.child(pill(frame.event.clone(), p.brand[6], p.brand[0]));
        }
        row = row.child(div().flex_1().min_w(px(0.)).child(raw_mono(data_label, 10.5, p.ink_soft)));
        if !snippet.is_empty() {
            let snippet_label: String = snippet.chars().take(24).collect();
            row = row.child(div().px(px(4.)).rounded(px(4.)).bg(p.surface_sunken)
                .child(raw_mono(snippet_label, 9.5, p.ink_soft)));
        }
        row = row.child(raw_mono(format!("+{}ms", frame.at_ms), 10., p.ink_faint));
        row = row.child(raw_mono(format!("Δ{delta}ms"), 10., p.ink_faint));
        let mut cell = div().flex().flex_col().border_b_1().border_color(p.border)
            .child(clickable(cx, row, move || {
                let next = if seq_for_click == selected { String::new() } else { seq_for_click.clone() };
                Intent::SetModalField("sse.selected".into(), next)
            }));
        if open {
            let copy_raw = copy_clickable(frame.raw.clone(),
                div().px(px(6.)).py(px(2.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface)
                    .child(label(cx.t("response.common.copy"), 9.5, p.ink_soft)), &p, "复制");
            let mut meta = div().flex().items_center().gap(px(8.)).text_size(px(10.)).text_color(p.ink_faint)
                .child(pill("Raw", p.ink_faint, p.surface_sunken));
            if !frame.id.is_empty() {
                meta = meta.child(label(format!("id: {}", frame.id), 10., p.ink_faint));
            }
            meta = meta.child(label(format!("seq: {}", frame.seq), 10., p.ink_faint))
                .child(div().ml_auto().child(copy_raw));
            cell = cell.child(div().flex().flex_col().gap(px(5.)).px(px(12.)).py(px(8.)).bg(p.surface_muted)
                .child(meta)
                .child(div().p(px(8.)).rounded(px(6.)).bg(p.code_bg)
                    .child(raw_mono(frame.raw.clone(), 10.5, p.code_ink))));
        }
        rows = rows.child(cell);
    }
    let filter_row = div().flex().items_center().gap(px(6.)).px(px(12.)).py(px(6.))
        .border_b_1().border_color(p.border).bg(p.surface_muted)
        .child(icon(gpui_kit::assets::IconName::Funnel, 13., p.ink_faint))
        .child(div().flex_1().child(field(cx, "modal:sse.filter", &cx.t("response.sse.filterPlaceholder"))))
        .child(label(counter, 10., p.ink_faint));
    div().flex_1().min_h(px(0.)).flex().flex_col()
        .child(filter_row)
        .child(div().flex_1().min_h(px(0.)).scroll_y().child(rows))
}

fn raw_view(cx: &Cx<'_>, merged: &sse::MergeSnapshot) -> Div {
    let p = palette(cx.mode);
    let raw_text: String = merged.frames.iter().map(|frame| format!("{}\n\n", frame.raw)).collect();
    let copy = copy_clickable(raw_text.clone(),
        div().px(px(8.)).py(px(3.)).rounded(px(6.)).border_1().border_color(p.border).bg(p.surface)
            .child(label(cx.t("response.common.copy"), 10., p.ink_soft)), &p, "复制");
    let header = div().flex().items_center().gap(px(8.)).px(px(12.)).py(px(6.))
        .border_b_1().border_color(p.border).bg(p.surface_muted)
        .child(label(cx.t("response.sse.rawTitle"), 10.5, p.ink_faint))
        .child(div().ml_auto().child(copy));
    let body_text = if raw_text.is_empty() { cx.t("response.sse.waitingEvents") } else { raw_text };
    div().flex_1().min_h(px(0.)).flex().flex_col()
        .child(header)
        .child(div().flex_1().min_h(px(0.)).scroll_y().p(px(12.)).bg(p.code_bg)
            .child(raw_mono(body_text, 10.5, p.code_ink)))
}

fn settings_view(cx: &Cx<'_>, merged: &sse::MergeSnapshot, config: &SseMergeConfig) -> Div {
    let p = palette(cx.mode);
    let active_fg = if cx.mode == ThemeMode::Dark { p.brand[3] } else { p.brand[6] };
    let mut mode_segment = div().flex().flex_wrap().gap(px(2.)).p(px(2.)).rounded(px(7.)).bg(p.surface_muted);
    for (id, label_key, _) in sse::SSE_MODES {
        let active = config.mode == id;
        let cell = div().px(px(10.)).py(px(5.)).rounded(px(5.))
            .bg(if active { p.surface } else { p.surface.alpha(0.) })
            .text_size(px(10.5))
            .text_color(if active { active_fg } else { p.ink_faint })
            .font_weight(if active { FontWeight::BOLD } else { FontWeight::MEDIUM })
            .child(SharedString::from(cx.t(label_key)));
        mode_segment = mode_segment.child(clickable(cx, cell, move || {
            Intent::UpdateSettings("sseMerge.mode".into(), id.to_string())
        }));
    }
    let hint = {
        let key = mode_hint_key(&config.mode);
        if key.is_empty() { String::new() } else { cx.t(key) }
    };
    let mut col = div().flex_1().min_h(px(0.)).scroll_y().p(px(12.)).flex().flex_col().gap(px(14.))
        .child(div().flex().flex_col().gap(px(5.))
            .child(label(cx.t("response.sse.mergeMode"), 10., p.ink_faint))
            .child(mode_segment)
            .child(label(hint, 10.5, p.ink_faint)));
    if config.mode == "jsonPath" {
        let mut quick = div().flex().flex_wrap().gap(px(5.));
        for path in sse::QUICK_PATHS {
            let active = config.json_path == path;
            let cell = div().h(px(24.)).px(px(8.)).flex().items_center().rounded(px(6.))
                .border_1().border_color(if active { p.brand[3] } else { p.border })
                .bg(if active { p.brand[0] } else { p.surface })
                .child(raw_mono(path, 10., p.ink_soft));
            quick = quick.child(clickable(cx, cell, move || {
                Intent::UpdateSettings("sseMerge.jsonPath".into(), path.to_string())
            }));
        }
        col = col.child(div().flex().flex_col().gap(px(8.))
            .child(div().flex().flex_col().gap(px(4.))
                .child(label(cx.t("response.sse.textPath"), 10., p.ink_faint))
                .child(field(cx, "setting:sseMerge.jsonPath", "$.choices[0].delta.content")))
            .child(quick)
            .child(div().flex().flex_col().gap(px(4.))
                .child(label(cx.t("response.sse.reasoningPath"), 10., p.ink_faint))
                .child(field(cx, "setting:sseMerge.reasoningPath", "$.choices[0].delta.reasoning_content"))));
    }
    let hint_line = format!(
        "{}{}{}{}{}{}",
        cx.t("response.sse.ruleHint.a"),
        cx.t("response.sse.ruleHint.b"),
        cx.t("response.sse.ruleHint.c"),
        sse::format_label(&merged.format),
        cx.t("response.sse.ruleHint.d")
            .replace("{merged}", &merged.merged_text.chars().count().to_string())
            .replace("{reasoning}", &merged.reasoning_text.chars().count().to_string()),
        "",
    );
    col = col.child(div().p(px(10.)).rounded(px(7.)).bg(p.surface_muted)
        .child(label(hint_line, 10.5, p.ink_faint)));
    col
}

pub fn sse_tab(cx: &Cx<'_>, resp: &Value) -> Div {
    let p = palette(cx.mode);
    if !sse::is_stream_response(resp) {
        let hint = format!(
            "{} text/event-stream {}「{}」{}\n{}",
            cx.t("response.sse.empty.intro"),
            cx.t("response.sse.empty.mid"),
            cx.t("response.sse.empty.merge"),
            cx.t("response.sse.empty.outro"),
            cx.t("response.sse.empty.example"),
        );
        return div().flex_1().min_h(px(0.)).flex().flex_col()
            .child(empty_state(&cx.t("response.sse.empty.title"), &hint, cx.mode));
    }
    let frames = sse::frames_for_response(resp);
    let config = SseMergeConfig::from_settings(cx.snap.snapshot.get("settings"));
    let merged = sse::merge_frames(&config, &frames);
    let view = field_modal(cx, "sse.view", "merged");
    let active_fg = if cx.mode == ThemeMode::Dark { p.brand[3] } else { p.brand[6] };
    let mut tabs = div().flex().items_center().gap(px(2.)).px(px(6.)).border_b_1().border_color(p.border);
    let timeline_label = if frames.is_empty() {
        cx.t("response.sse.tab.timeline")
    } else {
        format!("{} {}", cx.t("response.sse.tab.timeline"), frames.len())
    };
    let entries = [
        ("merged", cx.t(mode_label_key("auto"))),
        ("timeline", timeline_label),
        ("raw", cx.t("response.sse.tab.raw")),
        ("settings", cx.t("response.sse.tab.settings")),
    ];
    for (id, text) in entries {
        let active = view == id;
        let cell = div().h(px(32.)).px(px(10.)).flex().items_center().text_size(px(10.5))
            .text_color(if active { active_fg } else { p.ink_faint })
            .font_weight(if active { FontWeight::BOLD } else { FontWeight::MEDIUM })
            .border_b_2().border_color(if active { p.brand[5] } else { p.surface.alpha(0.) })
            .child(SharedString::from(text));
        tabs = tabs.child(clickable(cx, cell, move || Intent::SetModalField("sse.view".into(), id.to_string())));
    }
    let content = match view.as_str() {
        "timeline" => timeline_view(cx, &merged),
        "raw" => raw_view(cx, &merged),
        "settings" => settings_view(cx, &merged, &config),
        _ => merged_view(cx, &merged, &config),
    };
    div().flex_1().min_h(px(0.)).flex().flex_col()
        .child(status_chip(cx, resp, &merged.format, frames.len(), merged.merged_text.chars().count()))
        .child(tabs)
        .child(content)
}
