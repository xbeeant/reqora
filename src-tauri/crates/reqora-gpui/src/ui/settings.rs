//! Settings center: eleven configuration panels matching Web `SettingsCenter.tsx`,
//! `SyncModePanel.tsx`, `OrgPanel.tsx` and `settingsCenter/FormAtoms.tsx`.
//!
//! Editable settings are a draft held in `modal_fields["settingDraft.*"]` and
//! committed by the footer Done button (or an action that flushes the draft,
//! matching Web `flushDraft`), so Cancel discards edits untouched.

use gpui_kit::assets::IconName;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Div, FontWeight, MouseButton, SharedString, div, px};
use serde_json::{Value, json};

use crate::state::Intent;
use crate::theme::{Palette, palette};

use super::Cx;
use super::context_menu::ContextMenuTarget;
use super::widgets::{
    BtnKind, ScrollExt, apply_click, area_box, button, clickable, danger_button, gpui_badge, icon,
    icon_button, on_intent, raw_mono, raw_text, styled_input, wb_button,
};

pub const SETTINGS_TABS: [(&str, &str); 11] = [
    ("request", "请求"),
    ("limits", "上限"),
    ("ai", "AI"),
    ("scripts", "脚本"),
    ("database", "数据库"),
    ("projects", "项目"),
    ("runtime", "运行时"),
    ("collab", "协作"),
    ("org", "组织"),
    ("admin", "管理"),
    ("danger", "危险操作"),
];

fn setting_value(cx: &Cx<'_>, key: &str, default: &str) -> String {
    match cx.snap.snapshot.get("settings").and_then(|s| s.get(key)) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(num)) => num.to_string(),
        _ => default.to_string(),
    }
}

fn setting_bool(cx: &Cx<'_>, key: &str, default: bool) -> bool {
    cx.snap
        .snapshot
        .get("settings")
        .and_then(|s| s.get(key))
        .and_then(Value::as_bool)
        .unwrap_or(default)
}

fn modal_field(cx: &Cx<'_>, key: &str) -> String {
    cx.snap.modal_fields.get(key).cloned().unwrap_or_default()
}

fn draft_str(cx: &Cx<'_>, key: &str, default: &str) -> String {
    cx.snap
        .modal_fields
        .get(&format!("settingDraft.{key}"))
        .cloned()
        .unwrap_or_else(|| setting_value(cx, key, default))
}

fn draft_bool(cx: &Cx<'_>, key: &str, default: bool) -> bool {
    match cx.snap.modal_fields.get(&format!("settingDraft.{key}")) {
        Some(text) => matches!(text.as_str(), "true" | "1" | "on"),
        None => setting_bool(cx, key, default),
    }
}

fn draft_mib(cx: &Cx<'_>, mib_key: &str, bytes_key: &str, default_mib: &str) -> String {
    if let Some(text) = cx.snap.modal_fields.get(&format!("settingDraft.{mib_key}")) {
        return text.clone();
    }
    let bytes = cx
        .snap
        .snapshot
        .get("settings")
        .and_then(|s| s.get(bytes_key))
        .and_then(Value::as_f64)
        .unwrap_or_else(|| default_mib.parse::<f64>().unwrap_or(0.0) * 1024.0 * 1024.0);
    let mib = bytes / (1024.0 * 1024.0);
    let rounded = mib.round();
    if (mib - rounded).abs() < 1e-9 {
        format!("{}", rounded as i64)
    } else {
        let mut text = format!("{mib:.4}");
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
        text
    }
}

fn settings_dirty(cx: &Cx<'_>) -> bool {
    let Some(raw) = cx.snap.modal_fields.get("settings.draftBaseline") else {
        return false;
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(raw) else {
        return false;
    };
    map.iter().any(|(key, base)| {
        let current = cx
            .snap
            .modal_fields
            .get(&format!("settingDraft.{key}"))
            .cloned()
            .unwrap_or_default();
        current != base.as_str().unwrap_or_default()
    })
}

fn active_local_project_id(cx: &Cx<'_>) -> String {
    cx.snap
        .project
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .unwrap_or("default")
        .to_string()
}

fn bound_space(cx: &Cx<'_>) -> Option<Value> {
    cx.snap.cloud_bindings.get(&active_local_project_id(cx)).cloned()
}

fn cloud_base(cx: &Cx<'_>) -> String {
    draft_str(cx, "cloudBaseUrl", "").trim().trim_end_matches('/').to_string()
}

fn server_configured(cx: &Cx<'_>) -> bool {
    !cloud_base(cx).is_empty()
}

fn cloud_user_label(cx: &Cx<'_>) -> String {
    let user = cx
        .snap
        .cloud_session
        .as_ref()
        .and_then(|session| session.get("user"));
    let name = user
        .and_then(|user| user.get("displayName").and_then(Value::as_str).filter(|text| !text.is_empty()))
        .or_else(|| user.and_then(|user| user.get("username").and_then(Value::as_str)))
        .unwrap_or_default()
        .to_string();
    if name.is_empty() { cx.t("shell.signedIn") } else { name }
}

pub fn fmt_time(ms: u64) -> String {
    if ms == 0 {
        return "-".into();
    }
    let total_seconds = ms / 1000;
    let secs = total_seconds % 60;
    let mins = (total_seconds / 60) % 60;
    let hours = (total_seconds / 3600) % 24;
    format!("{hours:02}:{mins:02}:{secs:02}")
}

/// Window anchor for a context-menu dropdown anchored inside the 940×680
/// settings card. Coordinates are approximate field positions; the overlay
/// clamps them inside the window.
fn anchor(cx: &Cx<'_>, dx: f32, dy: f32) -> (f32, f32) {
    let width = super::widgets::clamp_modal_width(cx, 940.);
    let height = super::widgets::clamp_modal_height(cx, 680.);
    let left = ((cx.window_width - width) / 2.).max(0.);
    let top = ((cx.window_height - height) / 2.).max(0.);
    (left + dx, top + dy)
}

// ---------------------------------------------------------------------------
// FormAtoms-aligned primitives
// ---------------------------------------------------------------------------

/// Web `FormAtoms.Section`: rounded-lg bordered card, p-4, 12/600 title,
/// 11/20 hint, then divide-y row list with 3.5 gap between cards.
fn section(p: Palette, title: String, desc: &str, body: Div) -> Div {
    let head = if title.is_empty() {
        div()
    } else {
        div().child(raw_text(title, 12., p.ink, FontWeight::SEMIBOLD))
    };
    let head = if desc.is_empty() {
        head
    } else {
        head.child(
            div()
                .mt(px(4.))
                .child(raw_text(desc.to_string(), 11., p.ink_faint, FontWeight::NORMAL)),
        )
    };
    div()
        .flex()
        .flex_col()
        .rounded(px(8.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .p(px(16.))
        .child(head)
        .child(div().mt(px(8.)).flex().flex_col().child(body))
}

/// Web `FormAtoms.Field`: grid 142px + 1fr, gap 16, py 10, label 12/500,
/// hint 10.5/16, control h32 rounded-md border bg surface-muted px 10.
fn field_row(p: Palette, heading: &str, hint: &str, control: Div) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(16.))
        .py(px(10.))
        .child(
            div()
                .w(px(142.))
                .flex_shrink_0()
                .pt(px(6.))
                .child(raw_text(heading.to_string(), 12., p.ink, FontWeight::MEDIUM))
                .when(!hint.is_empty(), |el| {
                    el.child(
                        div()
                            .mt(px(2.))
                            .child(raw_text(hint.to_string(), 10.5, p.ink_faint, FontWeight::NORMAL)),
                    )
                }),
        )
        .child(div().flex_1().min_w(px(0.)).child(control))
}

/// Web `FormAtoms.InfoRow`: 14px brand icon + 11.5/500 title + 10.5/16 desc.
fn info_row(p: Palette, icon_name: IconName, title: &str, desc: String) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(10.))
        .py(px(8.))
        .child(div().pt(px(2.)).child(icon(icon_name, 14., p.brand[6])))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .child(raw_text(title.to_string(), 11.5, p.ink, FontWeight::MEDIUM))
                .child(
                    div()
                        .mt(px(2.))
                        .child(raw_text(desc, 10.5, p.ink_faint, FontWeight::NORMAL)),
                ),
        )
}

fn divider(p: Palette) -> Div {
    div().h(px(1.)).bg(p.border.alpha(0.6))
}

fn banner(p: Palette, kind: &str, text: String) -> Div {
    let (fg, bg) = match kind {
        "error" => (p.danger, p.danger_soft),
        "ok" => (p.ok, p.ok_soft),
        _ => (p.warn, p.warn_soft),
    };
    div()
        .rounded(px(6.))
        .px(px(10.))
        .py(px(6.))
        .bg(bg)
        .child(raw_text(text, 11., fg, FontWeight::NORMAL))
}

fn tone_badge(_p: Palette, text: String, color: gpui_kit::Rgba, bg: gpui_kit::Rgba) -> Div {
    div()
        .px(px(6.))
        .py(px(2.))
        .rounded(px(4.))
        .bg(bg)
        .child(raw_text(text, 9.5, color, FontWeight::SEMIBOLD))
}

fn list_row(p: Palette, title: String, subtitle: String, right: Div) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .py(px(8.))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .child(raw_text(title, 11.5, p.ink, FontWeight::MEDIUM))
                .child(
                    div()
                        .mt(px(2.))
                        .child(raw_text(subtitle, 10., p.ink_faint, FontWeight::NORMAL)),
                ),
        )
        .child(right)
}

fn mini_button_shape(
    cx: &Cx<'_>,
    text: String,
    icon_name: IconName,
    enabled: bool,
    primary: bool,
    danger: bool,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> Div {
    let p = palette(cx.mode);
    let white = gpui_kit::rgb(0xFFFFFF);
    let fg = if primary {
        white
    } else if danger {
        p.danger
    } else {
        p.ink_soft
    };
    let el = div()
        .h(px(30.))
        .px(px(10.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(7.))
        .border_1()
        .border_color(if primary { p.brand[6] } else { p.border })
        .bg(if primary { p.brand[6] } else { p.surface })
        .when(!enabled, |el| el.opacity(0.45))
        .child(icon(icon_name, 13., fg))
        .child(raw_text(text, 11.5, fg, FontWeight::SEMIBOLD));
    if enabled {
        apply_click(el, on_intent(cx, make))
    } else {
        el
    }
}

fn mini_button(
    cx: &Cx<'_>,
    text: impl Into<String>,
    icon_name: IconName,
    enabled: bool,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> Div {
    mini_button_shape(cx, text.into(), icon_name, enabled, false, false, make)
}

fn mini_primary(
    cx: &Cx<'_>,
    text: impl Into<String>,
    icon_name: IconName,
    enabled: bool,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> Div {
    mini_button_shape(cx, text.into(), icon_name, enabled, true, false, make)
}

fn mini_danger(
    cx: &Cx<'_>,
    text: impl Into<String>,
    icon_name: IconName,
    enabled: bool,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> Div {
    mini_button_shape(cx, text.into(), icon_name, enabled, false, true, make)
}

fn setting_input(cx: &Cx<'_>, key: &str, placeholder: &str, numeric: bool) -> Div {
    styled_input(cx, &format!("setting:{key}"), placeholder, 32., 11.5, numeric, 6., 10.)
}

fn draft_mib_input(cx: &Cx<'_>, key: &str) -> Div {
    styled_input(cx, &format!("modal:settingDraft.{key}"), "10", 32., 11.5, true, 6., 10.)
}

fn modal_input(cx: &Cx<'_>, key: &str, placeholder: &str, mono: bool) -> Div {
    styled_input(cx, &format!("modal:{key}"), placeholder, 32., 11.5, mono, 6., 10.)
}

fn modal_select(
    cx: &Cx<'_>,
    key: &str,
    title: &str,
    options: Vec<(String, String)>,
    current: &str,
    dx: f32,
    dy: f32,
) -> Div {
    let current_label = options
        .iter()
        .find(|(value, _)| value == current)
        .map(|(_, label)| label.clone())
        .unwrap_or_else(|| current.to_string());
    let (x, y) = anchor(cx, dx, dy);
    super::widgets::select_box_full(
        cx,
        current_label,
        ContextMenuTarget::ModalSelect {
            key: key.to_string(),
            title: title.to_string(),
            options,
            current: current.to_string(),
        },
        x,
        y,
    )
}

fn segmented_draft(
    cx: &Cx<'_>,
    items: &[(&str, String)],
    active: &str,
    key: &str,
) -> Div {
    let p = palette(cx.mode);
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(6.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface_muted);
    for (value, text) in items {
        let on = *value == active;
        let cell = div()
            .h(px(26.))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(px(5.))
            .when(on, |el| el.bg(p.surface))
            .child(raw_text(
                text.clone(),
                11.5,
                if on { p.ink } else { p.ink_soft },
                if on { FontWeight::SEMIBOLD } else { FontWeight::NORMAL },
            ));
        let k = key.to_string();
        let v = (*value).to_string();
        row = row.child(clickable(cx, cell, move || {
            Intent::SetModalField(format!("settingDraft.{k}"), v.clone())
        }));
    }
    row
}

/// Web `Toggle`: 32×18 rounded-full brand-600 when on, white 14px knob.
/// Writes the draft modal field so Done commits and Cancel discards.
fn toggle_draft(cx: &Cx<'_>, title: &str, key: &str, value: bool) -> Div {
    let p = palette(cx.mode);
    let next = (!value).to_string();
    let draft_key = format!("settingDraft.{key}");
    clickable(
        cx,
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .h(px(18.))
                    .w(px(32.))
                    .rounded_full()
                    .bg(if value { p.brand[6] } else { p.surface_sunken })
                    .when(!value, |el| el.border_1().border_color(p.border))
                    .flex()
                    .items_center()
                    .px(px(2.))
                    .child(
                        div()
                            .w(px(14.))
                            .h(px(14.))
                            .rounded_full()
                            .bg(gpui_kit::rgb(0xFFFFFF))
                            .when(value, |el| el.ml(px(14.))),
                    ),
            )
            .child(raw_text(title.to_string(), 11.5, p.ink, FontWeight::NORMAL)),
        move || Intent::SetModalField(draft_key.clone(), next.clone()),
    )
}

fn checkbox_row(
    cx: &Cx<'_>,
    label: String,
    hint: String,
    checked: bool,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> Div {
    let p = palette(cx.mode);
    let white = gpui_kit::rgb(0xFFFFFF);
    clickable(
        cx,
        div()
            .flex()
            .items_start()
            .gap(px(8.))
            .py(px(4.))
            .child(
                div()
                    .mt(px(1.))
                    .w(px(14.))
                    .h(px(14.))
                    .flex_shrink_0()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(if checked { p.brand[6] } else { p.border })
                    .bg(if checked { p.brand[6] } else { p.surface })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(checked, |el| el.child(icon(IconName::Check, 10., white))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .child(raw_text(label, 11.5, p.ink_soft, FontWeight::NORMAL))
                    .when(!hint.is_empty(), |el| {
                        el.child(div().mt(px(1.)).child(raw_text(hint, 10., p.ink_faint, FontWeight::NORMAL)))
                    }),
            ),
        make,
    )
}

// ---------------------------------------------------------------------------
// Collaboration tab (SyncModePanel + backend + sync status)
// ---------------------------------------------------------------------------

fn sync_mode_section(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let mode = cx.snap.sync_mode.clone();
    let mode = if mode.is_empty() { "local".to_string() } else { mode };
    let configured = server_configured(cx);
    let busy = cx.snap.git_busy;
    let badge_tone = match mode.as_str() {
        "git" => (p.ok, p.ok_soft),
        "server" => (p.warn, p.warn_soft),
        _ => (p.ink_soft, p.surface_muted),
    };
    let mut cards = div().mt(px(12.)).flex().items_stretch().gap(px(8.));
    for (key, label_key, desc_key, symbol) in [
        ("local", "sync.mode.local", "sync.mode.local.desc", IconName::HardDrive),
        ("server", "sync.mode.server", "sync.mode.server.desc", IconName::Cloud),
        ("git", "sync.mode.git", "sync.mode.git.desc", IconName::GitBranch),
    ] {
        let active = mode == key;
        let disabled = busy || (key == "server" && !configured);
        let card = div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(4.))
            .p(px(12.))
            .rounded(px(8.))
            .border_1()
            .border_color(if active { p.selection_border } else { p.border })
            .bg(if active { p.selection_bg } else { p.surface_muted.alpha(0.4) })
            .when(disabled, |el| el.opacity(0.5))
            .child(
                div()
                    .flex()
                    .w_full()
                    .items_center()
                    .gap(px(6.))
                    .child(icon(symbol, 14., p.brand[6]))
                    .child(raw_text(t(label_key), 11.5, p.ink, FontWeight::SEMIBOLD))
                    .when(active, |el| {
                        el.child(div().ml_auto().child(icon(IconName::Check, 13., p.brand[6])))
                    }),
            )
            .child(raw_text(t(desc_key), 10.5, p.ink_faint, FontWeight::NORMAL));
        let k = key.to_string();
        cards = cards.child(if disabled {
            card
        } else {
            clickable(cx, card, move || Intent::SyncOp(json!({"op": "set-mode", "mode": k})))
        });
    }
    let body = div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(raw_text(t("sync.section.mode"), 12., p.ink, FontWeight::SEMIBOLD))
                .child(tone_badge(p, t(&format!("sync.mode.{mode}")), badge_tone.0, badge_tone.1)),
        )
        .child(div().mt(px(4.)).child(raw_text(t("sync.section.modeDesc"), 11., p.ink_faint, FontWeight::NORMAL)))
        .when(!configured, |el| {
            el.child(div().mt(px(8.)).child(banner(p, "warn", t("shell.collabNotConfigured"))))
        })
        .child(cards);
    section(p, String::new(), "", body)
}

fn sync_git_section(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let busy = cx.snap.git_busy;
    let dir = cx.snap.git_dir.clone();
    let has_dir = !dir.trim().is_empty();
    let dir_box = div()
        .h(px(32.))
        .flex_1()
        .min_w(px(0.))
        .flex()
        .items_center()
        .rounded(px(6.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface_muted)
        .px(px(10.))
        .overflow_hidden()
        .when(dir.is_empty(), |el| el.child(raw_text(t("sync.field.choosePlaceholder"), 11., p.ink_faint, FontWeight::NORMAL)))
        .when(!dir.is_empty(), |el| el.child(raw_mono(dir.clone(), 11., p.ink)));
    let choose = mini_button(cx, t("sync.action.chooseDir"), IconName::FolderOpen, !busy, || {
        Intent::SyncOp(json!({ "op": "pick-dir" }))
    });
    let auto_pull = cx.snap.git_auto_pull;
    let mut actions = div().flex().flex_wrap().items_center().gap(px(8.)).pt(px(4.));
    actions = actions
        .child(mini_primary(cx, t("sync.action.sync"), IconName::RefreshCw, !busy && has_dir, || {
            Intent::SyncOp(json!({ "op": "sync", "pull": false }))
        }))
        .child(mini_button(cx, t("sync.action.pull"), IconName::GitPullRequest, !busy && has_dir, || {
            Intent::SyncOp(json!({ "op": "sync", "pull": true }))
        }))
        .child(mini_button(cx, t("sync.action.commit"), IconName::GitCommitHorizontal, !busy && has_dir, || {
            Intent::SyncOp(json!({ "op": "sync", "pull": false, "commit": true }))
        }))
        .child(mini_button(cx, t("sync.action.push"), IconName::Upload, !busy && has_dir, || {
            Intent::SyncOp(json!({ "op": "run-action", "action": "push" }))
        }))
        .child(mini_button(cx, t("sync.action.init"), IconName::GitBranch, !busy && has_dir, || {
            Intent::SyncOp(json!({ "op": "run-action", "action": "init" }))
        }));
    let control = div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(div().flex().items_center().gap(px(8.)).child(dir_box).child(choose))
        .child(checkbox_row(
            cx,
            t("sync.field.autoPull"),
            t("sync.field.autoPullHint"),
            auto_pull,
            move || Intent::SyncOp(json!({ "op": "set-auto-pull", "value": !auto_pull })),
        ))
        .child(actions);
    section(
        p,
        t("sync.section.git"),
        &t("sync.section.gitDesc"),
        field_row(p, &t("sync.field.dir"), &t("sync.field.dirHint"), control),
    )
}

fn sync_transfer_section(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let busy = cx.snap.git_busy;
    let has_dir = !cx.snap.git_dir.trim().is_empty();
    let logged_in = cx.snap.cloud_session.is_some();
    let configured = server_configured(cx);
    let mut boxes = div().mt(px(8.)).flex().items_stretch().gap(px(8.));
    for (hint_key, action_key, target, enabled) in [
        ("sync.convert.toGitHint", "sync.action.convertToGit", "git", has_dir && !busy),
        (
            "sync.convert.toServerHint",
            "sync.action.convertToServer",
            "server",
            !busy && logged_in && configured,
        ),
    ] {
        let label = if busy { t("sync.action.converting") } else { t(action_key) };
        let box_el = div()
            .flex_1()
            .min_w(px(0.))
            .rounded(px(6.))
            .border_1()
            .border_color(p.border)
            .p(px(12.))
            .child(raw_text(t(hint_key), 10.5, p.ink_faint, FontWeight::NORMAL))
            .child(div().mt(px(8.)).child(mini_button(
                cx,
                label,
                IconName::ArrowLeftRight,
                enabled,
                move || Intent::SyncOp(json!({ "op": "convert", "target": target })),
            )));
        boxes = boxes.child(box_el);
    }
    section(p, t("sync.section.transfer"), &t("sync.section.transferDesc"), boxes)
}

fn sync_git_status_section(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let busy = cx.snap.git_busy;
    let has_dir = !cx.snap.git_dir.trim().is_empty();
    let status_text = if !has_dir {
        t("sync.status.noDir")
    } else {
        match &cx.snap.git_status {
            None => cx.snap.git_dir.clone(),
            Some(status) => {
                if status.get("available").and_then(Value::as_bool) == Some(false) {
                    t("sync.status.noGit")
                } else if status.get("repo").and_then(Value::as_bool) != Some(true) {
                    t("sync.status.notRepo")
                } else {
                    let branch = status.get("branch").and_then(Value::as_str).unwrap_or_default();
                    let repo = t("sync.status.repo").replace("{branch}", branch);
                    if status.get("dirty").and_then(Value::as_bool) == Some(true) {
                        let count = status
                            .get("changedFiles")
                            .or_else(|| status.get("changed_files"))
                            .and_then(Value::as_array)
                            .map(Vec::len)
                            .unwrap_or(0);
                        format!("{repo} · {}", t("sync.status.dirty").replace("{count}", &count.to_string()))
                    } else {
                        format!("{repo} · {}", t("sync.status.clean"))
                    }
                }
            }
        }
    };
    let last_at = cx.snap.git_last_sync_at;
    let last_text = if last_at > 0 {
        t("sync.status.lastAt").replace("{time}", &fmt_time(last_at))
    } else {
        t("sync.status.never")
    };
    let conflicts = cx.snap.git_conflicts.clone();
    let resolutions = cx.snap.git_resolutions.clone();
    let mut body = div().flex().flex_col();
    body = body.child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(raw_text(t("sync.section.status"), 12., p.ink, FontWeight::SEMIBOLD))
            .child(mini_button(cx, String::new(), IconName::RefreshCw, has_dir, || {
                Intent::SyncOp(json!({ "op": "refresh-status" }))
            })),
    );
    body = body.child(div().mt(px(4.)).child(raw_text(t("sync.section.statusDesc"), 11., p.ink_faint, FontWeight::NORMAL)));
    body = body.child(
        div()
            .mt(px(8.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(icon(IconName::GitBranch, 13., p.brand[6]))
            .child(raw_mono(status_text, 10.5, p.ink_soft))
            .child(raw_text(last_text, 10.5, p.ink_faint, FontWeight::NORMAL)),
    );
    if busy {
        body = body.child(div().mt(px(8.)).child(banner(p, "warn", t("sync.status.syncing"))));
    }
    if let Some(notice) = cx.snap.git_notice.clone() {
        body = body.child(div().mt(px(8.)).child(banner(p, "ok", notice)));
    }
    if let Some(error) = cx.snap.git_error.clone() {
        body = body.child(div().mt(px(8.)).child(banner(p, "error", error)));
    }
    body = body.child(div().mt(px(12.)).h(px(1.)).bg(p.border.alpha(0.6)));
    body = body.child(
        div().pt(px(8.)).child(raw_text(
            if conflicts.is_empty() {
                t("sync.conflict.noConflicts")
            } else {
                t("sync.conflict.count").replace("{count}", &conflicts.len().to_string())
            },
            11.,
            p.ink,
            FontWeight::SEMIBOLD,
        )),
    );
    if !conflicts.is_empty() {
        body = body.child(div().mt(px(4.)).child(raw_text(t("sync.conflict.hint"), 10.5, p.ink_faint, FontWeight::NORMAL)));
        for entry in &conflicts {
            let domain = entry.get("domain").and_then(Value::as_str).unwrap_or_default().to_string();
            let id = entry.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let name = entry.get("name").and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .unwrap_or(&id)
                .to_string();
            let key = format!("{domain}:{id}");
            let choice = resolutions.get(&key).cloned().unwrap_or_default();
            let domain_key = match domain.as_str() {
                "folders" => "sync.conflict.domain.folders",
                "requests" => "sync.conflict.domain.requests",
                "environments" => "sync.conflict.domain.environments",
                "cases" => "sync.conflict.domain.cases",
                "scenarios" => "sync.conflict.domain.scenarios",
                "suites" => "sync.conflict.domain.suites",
                "artifacts" => "sync.conflict.domain.artifacts",
                _ => "sync.conflict.domain.requests",
            };
            let d_local = domain.clone();
            let i_local = id.clone();
            let d_git = domain;
            let i_git = id;
            let local_btn = if choice == "local" {
                mini_primary(cx, t("sync.conflict.useLocal"), IconName::Check, !busy, move || {
                    Intent::SyncOp(json!({ "op": "resolve", "domain": d_local, "id": i_local, "choice": "local" }))
                })
            } else {
                mini_button(cx, t("sync.conflict.useLocal"), IconName::Check, !busy, move || {
                    Intent::SyncOp(json!({ "op": "resolve", "domain": d_local, "id": i_local, "choice": "local" }))
                })
            };
            let git_btn = if choice == "git" {
                mini_primary(cx, t("sync.conflict.useGit"), IconName::GitBranch, !busy, move || {
                    Intent::SyncOp(json!({ "op": "resolve", "domain": d_git, "id": i_git, "choice": "git" }))
                })
            } else {
                mini_button(cx, t("sync.conflict.useGit"), IconName::GitBranch, !busy, move || {
                    Intent::SyncOp(json!({ "op": "resolve", "domain": d_git, "id": i_git, "choice": "git" }))
                })
            };
            body = body.child(divider(p));
            body = body.child(list_row(
                p,
                name,
                t(domain_key),
                div().flex().items_center().gap(px(6.)).child(local_btn).child(git_btn),
            ));
        }
        let has_resolutions = !resolutions.is_empty();
        body = body.child(div().mt(px(8.)).child(mini_primary(
            cx,
            t("sync.action.applyResolutions"),
            IconName::RefreshCw,
            !busy && has_resolutions,
            || Intent::SyncOp(json!({ "op": "apply-resolutions" })),
        )));
    }
    section(p, String::new(), "", body)
}

fn collab_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let mut body = div().flex().flex_col().gap(px(14.));
    body = body.child(sync_mode_section(cx));
    if cx.snap.sync_mode == "git" {
        body = body.child(sync_git_section(cx));
    }
    body = body.child(sync_transfer_section(cx));
    if cx.snap.sync_mode == "git" {
        body = body.child(sync_git_status_section(cx));
    }

    // Web 协作空间 banner: brand-50/70 card, 9×9 brand tile, title + badge + desc.
    let logged_in = cx.snap.cloud_session.is_some();
    let bound = bound_space(cx);
    let configured = server_configured(cx);
    let desc = if logged_in {
        let mut parts = vec![cloud_user_label(cx)];
        let is_super = cx
            .snap
            .cloud_session
            .as_ref()
            .and_then(|session| session.get("user"))
            .and_then(|user| user.get("superAdmin"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if is_super {
            parts.push(t("shell.superAdmin"));
        }
        if let Some(space) = &bound {
            let name = space.get("name").and_then(Value::as_str).unwrap_or_default();
            parts.push(t("shell.spaceBound").replace("{name}", name));
        } else {
            parts.push(t("shell.spaceNotBound"));
        }
        parts.join(" · ")
    } else {
        t("shell.collabLoggedOutDesc")
    };
    let banner_card = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .rounded(px(8.))
        .border_1()
        .border_color(p.brand[2])
        .bg(p.brand[0].alpha(0.7))
        .p(px(16.))
        .child(
            div()
                .w(px(36.))
                .h(px(36.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .bg(p.brand[6])
                .child(icon(IconName::Cloud, 18., gpui_kit::rgb(0xFFFFFF))),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(raw_text(t("shell.collabTitle"), 12.5, p.ink, FontWeight::SEMIBOLD))
                        .child(if logged_in {
                            tone_badge(p, t("shell.connected"), p.ok, p.ok_soft)
                        } else {
                            tone_badge(p, t("shell.notLoggedIn"), p.ink_soft, p.surface_muted)
                        }),
                )
                .child(div().mt(px(4.)).child(raw_text(desc, 11., p.ink_soft, FontWeight::NORMAL)))
                .child(
                    div()
                        .mt(px(2.))
                        .child(raw_mono(
                            if configured { cloud_base(cx) } else { t("shell.collabNotConfiguredShort") },
                            10.,
                            p.ink_faint,
                        )),
                ),
        );
    body = body.child(banner_card);

    // 后端服务与同步 section.
    let mut backend = div().flex().flex_col();
    if !configured {
        backend = backend.child(div().mb(px(8.)).child(banner(p, "warn", t("shell.collabNotConfigured"))));
    }
    backend = backend.child(field_row(
        p,
        &t("shell.field.serverUrl"),
        &t("shell.field.serverUrlHint"),
        setting_input(cx, "cloudBaseUrl", "https://your-server.example.com/reqora", true),
    ));
    backend = backend.child(divider(p));
    let auto_sync_current = draft_str(cx, "autoSyncMinutes", "5");
    let auto_sync_options = vec![
        ("0".to_string(), t("shell.syncOff")),
        ("1".to_string(), t("shell.sync1")),
        ("5".to_string(), t("shell.sync5")),
        ("15".to_string(), t("shell.sync15")),
        ("30".to_string(), t("shell.sync30")),
    ];
    backend = backend.child(field_row(
        p,
        &t("shell.field.autoSync"),
        &t("shell.field.autoSyncHint"),
        modal_select(
            cx,
            "settingDraft.autoSyncMinutes",
            &t("shell.field.autoSync"),
            auto_sync_options,
            &auto_sync_current,
            430.,
            430.,
        ),
    ));
    backend = backend.child(divider(p));
    if !logged_in {
        let username = modal_field(cx, "loginName");
        let password = modal_field(cx, "loginPassword");
        let busy = cx.snap.cloud_busy;
        let can_login = !busy && configured && !username.trim().is_empty() && !password.is_empty();
        backend = backend.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .py(px(10.))
                .child(div().flex_1().min_w(px(120.)).child(modal_input(cx, "loginName", &t("shell.username"), false)))
                .child(div().flex_1().min_w(px(160.)).child(modal_input(cx, "loginPassword", &t("shell.password"), false)))
                .child(mini_primary(cx, t("shell.login"), IconName::LogIn, can_login, || {
                    Intent::CloudOp(json!({ "op": "login" }))
                })),
        );
        backend = backend.child(raw_text(t("shell.loginHint"), 10.5, p.ink_faint, FontWeight::NORMAL));
    } else {
        let busy = cx.snap.cloud_busy;
        let has_bound = bound.is_some();
        backend = backend.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .py(px(10.))
                .child(mini_primary(cx, t("shell.syncData"), IconName::CloudUpload, !busy, || {
                    Intent::CloudOp(json!({ "op": "sync-data" }))
                }))
                .child(mini_button(cx, t("shell.pickSpace"), IconName::Cloud, !busy, || {
                    Intent::CloudOp(json!({ "op": "pick-space" }))
                }))
                .child(mini_button(cx, t("shell.unbindSpace"), IconName::Unlink, has_bound && !busy, || {
                    Intent::CloudOp(json!({ "op": "unbind-space" }))
                }))
                .child(mini_button(cx, t("shell.logout"), IconName::LogOut, !busy, || {
                    Intent::CloudOp(json!({ "op": "logout" }))
                })),
        );
        if cx.snap.cloud_picker_open {
            let mut picker = div()
                .flex()
                .flex_col()
                .rounded(px(6.))
                .border_1()
                .border_color(p.border)
                .bg(p.surface_muted.alpha(0.4))
                .p(px(10.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(raw_text(t("shell.pickSpace"), 11., p.ink, FontWeight::SEMIBOLD))
                        .child(mini_button(cx, t("shell.close"), IconName::X, true, || {
                            Intent::CloudOp(json!({ "op": "close-picker" }))
                        })),
                );
            if cx.snap.cloud_projects.is_empty() {
                let empty = if cx.lang().code() == "en" { "No spaces found" } else { "未发现协作空间" };
                picker = picker.child(div().pt(px(6.)).child(raw_text(empty, 10.5, p.ink_faint, FontWeight::NORMAL)));
            }
            for space in &cx.snap.cloud_projects {
                let id = space.get("id").cloned().unwrap_or(Value::Null);
                let name = space.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
                let slug = space.get("slug").and_then(Value::as_str).unwrap_or_default().to_string();
                let payload = json!({ "op": "bind-space", "id": id, "name": name, "slug": slug });
                picker = picker.child(list_row(
                    p,
                    name,
                    format!("#{} · {slug}", id.as_i64().map(|n| n.to_string()).unwrap_or_default()),
                    mini_button(cx, if cx.lang().code() == "en" { "Bind" } else { "绑定" }, IconName::Link, true, move || {
                        Intent::CloudOp(payload.clone())
                    }),
                ));
            }
            backend = backend.child(picker);
        }
    }
    if let Some(error) = cx.snap.cloud_error.clone() {
        backend = backend.child(div().mt(px(8.)).child(banner(p, "error", error)));
    }
    if let Some(notice) = cx.snap.cloud_notice.clone() {
        backend = backend.child(div().mt(px(8.)).child(banner(p, "ok", notice)));
    }
    body = body.child(section(
        p,
        t("shell.section.backend"),
        &t("shell.section.backendDesc"),
        backend,
    ));

    // 同步状态 section.
    let last_sync_desc = match &cx.snap.cloud_last_import {
        Some(record) => {
            let project = record.get("projectName").and_then(Value::as_str)
                .filter(|name| !name.is_empty())
                .map(str::to_string)
                .or_else(|| record.get("projectId").map(|id| format!("#{id}")))
                .unwrap_or_default();
            let version = record.get("version").and_then(Value::as_i64).unwrap_or(0);
            let at = record.get("at").and_then(Value::as_u64).unwrap_or(0);
            t("shell.syncRecord")
                .replace("{project}", &project)
                .replace("{version}", &version.to_string())
                .replace("{time}", &fmt_time(at))
        }
        None => t("shell.noSyncRecord"),
    };
    let space_desc = match &bound {
        Some(space) => {
            let name = space.get("name").and_then(Value::as_str).unwrap_or_default();
            let id = space.get("id").map(|id| id.as_i64().map(|n| n.to_string()).unwrap_or_else(|| id.to_string())).unwrap_or_default();
            let slug = space.get("slug").and_then(Value::as_str).unwrap_or_default();
            t("shell.spaceDetail")
                .replace("{name}", name)
                .replace("{id}", &id)
                .replace("{slug}", slug)
        }
        None => t("shell.spaceNotBound"),
    };
    let status = div()
        .flex()
        .flex_col()
        .child(info_row(p, IconName::Activity, &t("shell.lastSync"), last_sync_desc))
        .child(divider(p))
        .child(info_row(p, IconName::Link, &t("shell.currentSpace"), space_desc))
        .child(divider(p))
        .child(info_row(
            p,
            IconName::Check,
            &t("shell.rowConflicts"),
            t("shell.noConflicts"),
        ));
    body = body.child(section(
        p,
        t("shell.section.syncStatus"),
        &t("shell.section.syncStatusDesc"),
        status,
    ));
    body
}

// ---------------------------------------------------------------------------
// Remaining panels
// ---------------------------------------------------------------------------

fn request_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let mut rows = div().flex().flex_col();
    rows = rows.child(field_row(
        p,
        &t("shell.field.timeout"),
        &t("shell.field.timeoutHint"),
        setting_input(cx, "timeoutSecs", "30", true),
    ));
    rows = rows.child(divider(p));
    rows = rows.child(field_row(
        p,
        &t("shell.field.scriptTimeout"),
        &t("shell.field.scriptTimeoutHint"),
        setting_input(cx, "scriptTimeoutMs", "2000", true),
    ));
    rows = rows.child(divider(p));
    let version = draft_str(cx, "httpVersion", "auto");
    let version = match version.as_str() {
        "http1" | "http1.0" | "http1.1" => "http1".to_string(),
        "http2" => "http2".to_string(),
        "http3" => "http3".to_string(),
        _ => "auto".to_string(),
    };
    rows = rows.child(field_row(
        p,
        &t("shell.field.httpVersion"),
        &t("shell.field.httpVersionHint"),
        segmented_draft(
            cx,
            &[
                ("auto", t("shell.httpAuto")),
                ("http1", t("shell.http1")),
                ("http2", t("shell.http2")),
                ("http3", t("shell.http3")),
            ],
            &version,
            "httpVersion",
        ),
    ));
    for (title, hint, key, default) in [
        ("shell.field.followRedirects", "shell.field.followRedirectsHint", "followRedirects", true),
        ("shell.field.verifyTls", "shell.field.verifyTlsHint", "verifyTls", true),
        ("shell.field.manageCookies", "shell.field.manageCookiesHint", "manageCookies", true),
    ] {
        rows = rows.child(divider(p));
        rows = rows.child(field_row(
            p,
            &t(title),
            &t(hint),
            div().h(px(32.)).flex().items_center().child(toggle_draft(
                cx,
                &t(title),
                key,
                draft_bool(cx, key, default),
            )),
        ));
    }
    rows = rows.child(divider(p));
    rows = rows.child(field_row(
        p,
        &t("shell.field.proxy"),
        &t("shell.field.proxyHint"),
        setting_input(cx, "proxyUrl", &t("shell.proxyPlaceholder"), true),
    ));
    rows = rows.child(divider(p));
    rows = rows.child(div().px(px(14.)).py(px(8.))
        .child(super::widgets::label("支持 http://、https://、socks5://（本地解析域名）与 socks5h://（代理解析域名）；socks5:// 本地 DNS 受限时请改用 socks5h://。示例：socks5h://127.0.0.1:1080", 10.5, palette(cx.mode).ink_faint)));
    section(p, t("shell.tab.request"), &t("shell.section.requestDesc"), rows)
}

fn request_limits(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let mut rows = div().flex().flex_col();
    for (mib_key, bytes_key, default_mib, label_key, hint_key) in [
        ("maxResponseMib", "maxResponseBytes", "10", "shell.limit.response.label", "shell.limit.response.hint"),
        ("maxRequestBodyMib", "maxRequestBodyBytes", "5", "shell.limit.request.label", "shell.limit.request.hint"),
        ("inlineBodyMib", "inlineBodyBytes", "0.25", "shell.limit.inline.label", "shell.limit.inline.hint"),
        ("maxBodySpoolMib", "maxBodySpoolBytes", "256", "shell.limit.spool.label", "shell.limit.spool.hint"),
        ("maxWorkspaceMib", "maxWorkspaceBytes", "64", "shell.limit.workspace.label", "shell.limit.workspace.hint"),
    ] {
        let _ = draft_mib(cx, mib_key, bytes_key, default_mib);
        rows = rows.child(field_row(
            p,
            &t(label_key),
            &t(hint_key),
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(draft_mib_input(cx, mib_key))
                .child(raw_text("MiB", 10.5, p.ink_faint, FontWeight::NORMAL)),
        ));
        rows = rows.child(divider(p));
    }
    rows = rows.child(info_row(
        p,
        IconName::Info,
        &t("shell.restoreDefaults"),
        t("shell.restoreDefaultsDesc"),
    ));
    section(p, t("shell.tab.limits"), &t("shell.limitsDesc"), rows)
}

fn ai_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let mut rows = div().flex().flex_col();
    rows = rows.child(field_row(
        p,
        "Base URL",
        &t("shell.field.aiBaseUrlHint"),
        setting_input(cx, "aiBaseUrl", "https://api.deepseek.com/v1", true),
    ));
    rows = rows.child(divider(p));
    rows = rows.child(field_row(
        p,
        "API Key",
        &t("shell.field.aiKeyHint"),
        setting_input(cx, "aiApiKey", &t("shell.aiKeyPlaceholder"), false),
    ));
    rows = rows.child(divider(p));
    rows = rows.child(field_row(
        p,
        &t("shell.field.aiModel"),
        "",
        setting_input(cx, "aiModel", "deepseek-chat", true),
    ));
    section(p, t("shell.tab.ai"), &t("shell.section.aiDesc"), rows)
}

fn scripts_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let mut hooks = div().flex().flex_col();
    hooks = hooks.child(field_row(
        p,
        &t("shell.field.preScript"),
        "global pre",
        div().flex().flex_col().child(area_box(cx, "setting:globalPreScript", 96.)),
    ));
    hooks = hooks.child(divider(p));
    hooks = hooks.child(field_row(
        p,
        &t("shell.field.postScript"),
        "global post",
        div().flex().flex_col().child(area_box(cx, "setting:globalPostScript", 96.)),
    ));

    let snippets = cx
        .snap
        .snapshot
        .get("scriptLibrary")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut library = div().flex().flex_col();
    if snippets.is_empty() {
        library = library.child(info_row(p, IconName::Info, &t("shell.noSnippets"), t("shell.noSnippetsDesc")));
    } else {
        for snippet in &snippets {
            let id = snippet.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let name = snippet.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
            let description = snippet.get("description").and_then(Value::as_str).unwrap_or_default().to_string();
            let code = snippet.get("code").and_then(Value::as_str).unwrap_or_default().to_string();
            let subtitle = if description.is_empty() {
                code.chars().take(60).collect::<String>()
            } else {
                description
            };
            library = library.child(list_row(
                p,
                name,
                subtitle,
                mini_danger(cx, t("shell.delete"), IconName::Trash, true, move || {
                    Intent::SettingsOp(json!({ "op": "snippet-delete", "id": id }))
                }),
            ));
            library = library.child(divider(p));
        }
    }
    let snippet_name = modal_field(cx, "snippet.name");
    let snippet_code = modal_field(cx, "snippet.code");
    let can_add = !snippet_name.trim().is_empty() && !snippet_code.trim().is_empty();
    library = library.child(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .py(px(10.))
            .child(div().flex_1().min_w(px(140.)).child(modal_input(cx, "snippet.name", &t("shell.snippetNamePlaceholder"), false)))
            .child(div().flex_1().min_w(px(220.)).child(modal_input(cx, "snippet.code", &t("shell.snippetCodePlaceholder"), true)))
            .child(mini_primary(cx, t("shell.add"), IconName::Plus, can_add, || {
                Intent::SettingsOp(json!({ "op": "snippet-add" }))
            })),
    );
    let library_title = t("shell.section.library").replace("{count}", &snippets.len().to_string());
    div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(section(p, t("shell.section.hooks"), &t("shell.section.hooksDesc"), hooks))
        .child(section(p, library_title, &t("shell.section.libraryDesc"), library))
}

fn database_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let connections = cx
        .snap
        .snapshot
        .get("dbConnections")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut body = div().flex().flex_col();
    if connections.is_empty() {
        body = body.child(info_row(p, IconName::Info, &t("shell.noDbConnections"), t("shell.noDbDesc")));
    } else {
        for conn in &connections {
            let id = conn.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let name = conn.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
            let url = conn.get("url").and_then(Value::as_str).unwrap_or_default().to_string();
            body = body.child(list_row(
                p,
                name,
                url,
                mini_danger(cx, t("shell.delete"), IconName::Trash, true, move || {
                    Intent::SettingsOp(json!({ "op": "db-delete", "id": id }))
                }),
            ));
            body = body.child(divider(p));
        }
    }
    let db_name = modal_field(cx, "db.name");
    let db_url = modal_field(cx, "db.url");
    let can_add = !db_name.trim().is_empty() && !db_url.trim().is_empty();
    body = body.child(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .py(px(10.))
            .child(div().flex_1().min_w(px(140.)).child(modal_input(cx, "db.name", &t("shell.dbNamePlaceholder"), false)))
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.))
                    .child(modal_input(cx, "db.url", "mysql://user:pass@127.0.0.1:3306/db", true)),
            )
            .child(mini_primary(cx, t("shell.add"), IconName::Plus, can_add, || {
                Intent::SettingsOp(json!({ "op": "db-add" }))
            })),
    );
    section(p, t("shell.tab.database"), &t("shell.section.dbDesc"), body)
}

fn projects_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let projects = cx.snap.projects.clone();
    let active_id = cx
        .snap
        .project
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let active_name = projects
        .iter()
        .find(|item| item.get("id").and_then(Value::as_str) == Some(active_id.as_str()))
        .or_else(|| projects.iter().find(|item| item.get("active").and_then(Value::as_bool) == Some(true)))
        .and_then(|item| item.get("name").and_then(Value::as_str))
        .or_else(|| cx.snap.project.get("name").and_then(Value::as_str))
        .unwrap_or("—")
        .to_string();
    let data_root = cx
        .snap
        .runtime
        .get("dataRoot")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
        .or_else(|| cx.snap.runtime.get("dataDirectory").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default();
    let root_notice = cx.snap.modal_fields.get("settings.rootNotice").cloned().unwrap_or_default();
    let root_error = cx.snap.modal_fields.get("settings.rootError").cloned().unwrap_or_default();
    let mut root = div().flex().flex_col();
    root = root.child(info_row(p, IconName::Folder, &t("shell.currentProject"), active_name));
    root = root.child(divider(p));
    root = root.child(info_row(
        p,
        IconName::FolderOpen,
        &t("shell.dataRootLabel"),
        if data_root.is_empty() { t("shell.loadingFull") } else { data_root },
    ));
    root = root.child(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .py(px(10.))
            .child(mini_button(cx, t("shell.changeDataRoot"), IconName::FolderOpen, true, || {
                Intent::SettingsOp(json!({ "op": "pick-data-root" }))
            }))
            .child(mini_button(cx, t("shell.restoreDataRoot"), IconName::RotateCcw, true, || {
                Intent::SettingsOp(json!({ "op": "restore-data-root" }))
            })),
    );
    if !root_notice.is_empty() {
        root = root.child(div().mb(px(6.)).child(banner(p, "ok", root_notice)));
    }
    if !root_error.is_empty() {
        root = root.child(div().mb(px(6.)).child(banner(p, "error", root_error)));
    }
    let data_root_section = section(p, t("shell.section.dataRoot"), &t("shell.section.dataRootDesc"), root);

    let mut list = div().flex().flex_col();
    if projects.is_empty() {
        list = list.child(info_row(p, IconName::Info, &t("shell.projectListTitle"), t("shell.projectsNotLoaded")));
    } else {
        for project in &projects {
            let id = project.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let name = project.get("name").and_then(Value::as_str).unwrap_or("—").to_string();
            let dir = project
                .get("dataDirectory")
                .or_else(|| project.get("data_directory"))
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| id.clone());
            let active = id == active_id || project.get("active").and_then(Value::as_bool) == Some(true);
            let right = if active {
                tone_badge(p, t("shell.current"), p.brand[6], p.brand[0])
            } else {
                mini_button(cx, t("shell.switch"), IconName::Folder, true, move || {
                    Intent::ChangeProject(id.clone())
                })
            };
            list = list.child(list_row(p, name, dir, right));
            list = list.child(divider(p));
        }
    }
    let new_name = modal_field(cx, "project.newName");
    let can_create = !new_name.trim().is_empty();
    list = list.child(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .py(px(10.))
            .child(div().flex_1().min_w(px(200.)).child(modal_input(cx, "project.newName", &t("shell.newProjectName"), false)))
            .child(mini_primary(cx, t("shell.create"), IconName::Plus, can_create, || {
                Intent::SettingsOp(json!({ "op": "project-create" }))
            }))
            .child(mini_button(cx, t("shell.refresh"), IconName::RefreshCw, true, || {
                Intent::SettingsOp(json!({ "op": "refresh-projects" }))
            })),
    );
    let title = t("shell.section.projectList").replace("{count}", &projects.len().to_string());
    let project_list = section(p, title, &t("shell.section.projectListDesc"), list);
    let retention_value = cx.snap.modal_fields.get("backup.retention").cloned().unwrap_or_else(|| "10".into());
    let mut backup_card = div().flex().flex_col().gap(px(8.))
        .child(div().flex().flex_wrap().items_center().gap(px(8.)).py(px(8.))
            .child(div().w(px(210.)).child(modal_input(cx, "backup.password", "备份/恢复密码（至少 6 位）", false)))
            .child(div().w(px(100.)).child(modal_input(cx, "backup.retention", "保留份数", true)))
            .child(mini_primary(cx, "立即加密备份", IconName::Shield, true, || {
                Intent::SettingsOp(json!({ "op": "backup-create" }))
            }))
            .child(mini_button(cx, "恢复备份…", IconName::RotateCcw, true, || {
                Intent::SettingsOp(json!({ "op": "backup-restore" }))
            }))
            .child(mini_button(cx, "刷新列表", IconName::RefreshCw, true, || {
                Intent::SettingsOp(json!({ "op": "backup-refresh" }))
            })));
    let _ = retention_value;
    backup_card = backup_card.child(raw_text("备份以 PBKDF2-SHA256 + AES-256-GCM 加密当前项目整库 SQLite 数据，默认保留最近 10 份。恢复前会校验密码、GCM 认证标签和 SQLite integrity_check；恢复后请重启确认跨重启加载。".to_string(), 10.5, p.ink_faint, FontWeight::NORMAL));
    if let Some(raw) = cx.snap.modal_fields.get("backup.list")
        && let Ok(rows) = serde_json::from_str::<Vec<Value>>(raw)
    {
        for row in rows.iter().take(10) {
            let name = row.get("name").and_then(Value::as_str).unwrap_or("");
            let size_kb = row.get("sizeKb").and_then(Value::as_u64).unwrap_or(0);
            backup_card = backup_card.child(raw_text(format!("• {name}（{size_kb} KB）"), 10., p.ink_soft, FontWeight::NORMAL));
        }
    }
    let backup_section = section(p, "整库加密备份与轮转".to_string(), "一键加密备份当前项目全部数据并按保留数自动清理旧备份。", backup_card);
    div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(data_root_section)
        .child(project_list)
        .child(backup_section)
}

fn runtime_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let runtime = &cx.snap.runtime;
    let version = runtime.get("version").and_then(Value::as_str).filter(|text| !text.is_empty());
    let status = runtime.get("status").and_then(Value::as_str).unwrap_or("ready");
    let status_label = match (cx.lang().code(), status) {
        ("en", "ready") => "Ready".to_string(),
        ("zh", "ready") => "已就绪".to_string(),
        _ => status.to_string(),
    };
    let status_desc = match version {
        Some(version) => format!("{status_label} · {version}"),
        None => t("shell.runtimeConnecting").replace("{version}", ""),
    };
    let log_level = runtime.get("logLevel").and_then(Value::as_str).unwrap_or("—").to_string();
    let max_response = runtime
        .get("maxResponseBytes")
        .and_then(Value::as_f64)
        .map(|bytes| format!("{:.1} MB", bytes / 1024.0 / 1024.0))
        .unwrap_or_else(|| "—".to_string());
    let workspace = runtime
        .get("workspacePath")
        .or_else(|| runtime.get("dataDirectory"))
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .unwrap_or("—")
        .to_string();
    let body = div()
        .flex()
        .flex_col()
        .child(info_row(p, IconName::Activity, &t("shell.statusVersion"), status_desc))
        .child(divider(p))
        .child(info_row(p, IconName::Info, &t("shell.logLevel"), log_level))
        .child(divider(p))
        .child(info_row(p, IconName::Info, &t("shell.limit.response.label"), max_response))
        .child(divider(p))
        .child(info_row(p, IconName::Folder, &t("shell.workspaceDir"), workspace));
    section(p, t("shell.tab.runtime"), &t("shell.section.runtimeDesc"), body)
}

fn org_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let name = cx.snap.project.get("name").and_then(Value::as_str).unwrap_or("—").to_string();
    let id = cx.snap.project.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    let logged_in = cx.snap.cloud_session.is_some();
    let mut body = div().flex().flex_col();
    body = body.child(info_row(p, IconName::Users, &t("shell.currentProject"), format!("{name} · {id}")));
    body = body.child(divider(p));
    body = body.child(info_row(
        p,
        IconName::Globe,
        &t("shell.tab.org"),
        if logged_in { t("shell.connected") } else { t("shell.notLoggedIn") },
    ));
    body = body.child(divider(p));
    body = body.child(info_row(p, IconName::Info, &t("shell.tabHint.org"), t("shell.section.backendDesc")));
    section(p, t("shell.tab.org"), &t("shell.tabHint.org"), body)
}

fn admin_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let configured = server_configured(cx);
    let base = cloud_base(cx);
    let admin_url = if configured { format!("{base}/admin/index.html") } else { String::new() };
    let url_box = div()
        .h(px(32.))
        .flex_1()
        .min_w(px(0.))
        .flex()
        .items_center()
        .rounded(px(6.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface_muted)
        .px(px(10.))
        .overflow_hidden()
        .when(admin_url.is_empty(), |el| {
            el.child(raw_text(t("shell.collabNotConfiguredShort"), 10.5, p.ink_faint, FontWeight::NORMAL))
        })
        .when(!admin_url.is_empty(), |el| el.child(raw_mono(admin_url, 11., p.ink)));
    let mut body = div().flex().flex_col();
    body = body.child(field_row(
        p,
        &t("shell.field.consoleUrl"),
        &t("shell.field.consoleUrlHint"),
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(url_box)
            .child(mini_primary(cx, t("shell.openAdmin"), IconName::ExternalLink, configured, || {
                Intent::SettingsOp(json!({ "op": "open-admin" }))
            })),
    ));
    if let Some(error) = cx.snap.modal_fields.get("settings.adminError").filter(|text| !text.is_empty()) {
        body = body.child(div().my(px(6.)).child(banner(p, "error", error.clone())));
    }
    body = body.child(divider(p));
    body = body.child(info_row(
        p,
        IconName::Shield,
        &t("shell.loginRequirement"),
        t("shell.loginRequirementDesc"),
    ));
    section(p, t("shell.section.admin"), &t("shell.section.adminDesc"), body)
}

fn danger_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let body = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .py(px(8.))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .child(raw_text(t("shell.resetWorkspace"), 11.5, p.ink, FontWeight::MEDIUM))
                .child(div().mt(px(2.)).child(raw_text(t("shell.resetDesc"), 10.5, p.ink_faint, FontWeight::NORMAL))),
        )
        .child(danger_button(
            cx,
            "danger-reset-workspace",
            t("shell.resetWorkspace"),
            || Intent::OpenModal("confirm-danger-reset".into()),
        ));
    section(p, t("shell.tab.danger"), &t("shell.section.dangerDesc"), body)
}

/// Web `SettingsCenter.tsx` grouped navigation (collaboration first/default).
const SETTINGS_GROUPS: [(&str, &[(&str, IconName)]); 3] = [
    ("shell.group.collab", &[
        ("collab", IconName::Cloud),
        ("org", IconName::Users),
        ("admin", IconName::Shield),
    ]),
    ("shell.group.request", &[
        ("request", IconName::Send),
        ("limits", IconName::Gauge),
        ("ai", IconName::Sparkles),
        ("scripts", IconName::Code),
        ("database", IconName::Database),
    ]),
    ("shell.group.system", &[
        ("projects", IconName::Folder),
        ("runtime", IconName::Activity),
        ("danger", IconName::RotateCcw),
    ]),
];

fn settings_panel(cx: &Cx<'_>, tab: &str) -> Div {
    match tab {
        "limits" => request_limits(cx),
        "ai" => ai_tab(cx),
        "scripts" => scripts_tab(cx),
        "database" => database_tab(cx),
        "projects" => projects_tab(cx),
        "runtime" => runtime_tab(cx),
        "collab" => collab_tab(cx),
        "org" => org_tab(cx),
        "admin" => admin_tab(cx),
        "danger" => danger_tab(cx),
        _ => request_tab(cx),
    }
}

pub fn settings_body(cx: &Cx<'_>) -> Div {
    div().flex().flex_col().gap(px(14.)).child(settings_panel(cx, &cx.snap.settings_tab))
}

/// Web `SettingsCenter` shell: 940×680 card, 56px header with brand tile,
/// 218px grouped nav with search, content header + scroll, 56px footer.
pub fn settings_center(cx: &Cx<'_>) -> AnyElement {
    let p = palette(cx.mode);
    let active = cx.snap.settings_tab.clone();
    let query = cx
        .snap
        .modal_fields
        .get("settings.search")
        .map(|q| q.trim().to_lowercase())
        .unwrap_or_default();
    let active_id = SETTINGS_GROUPS
        .iter()
        .flat_map(|(_, tabs)| tabs.iter())
        .find(|(id, _)| *id == active.as_str())
        .map(|(id, _)| *id)
        .unwrap_or("collab");
    let (group_key, active_icon) = SETTINGS_GROUPS
        .iter()
        .find_map(|(group, tabs)| {
            tabs.iter()
                .find(|(id, _)| *id == active_id)
                .map(|(_, icon)| (*group, *icon))
        })
        .unwrap_or(("shell.group.collab", IconName::Cloud));
    let active_label = cx.t(&format!("shell.tab.{active_id}"));
    let active_hint = cx.t(&format!("shell.tabHint.{active_id}"));
    let white = gpui_kit::rgb(0xFFFFFF);

    let close_tip: SharedString = cx.t("shell.closeSettings").into();
    let header = div()
        .h(px(56.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_between()
        .px(px(20.))
        .border_b_1()
        .border_color(p.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .w(px(28.))
                        .h(px(28.))
                        .rounded(px(8.))
                        .bg(p.brand[6])
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(IconName::Settings, 15., white)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(raw_text(cx.t("shell.settingsTitle"), 13., p.ink, FontWeight::SEMIBOLD))
                                .child(gpui_badge(cx)),
                        )
                        .child(raw_text(cx.t("shell.settingsSubtitle"), 10., p.ink_faint, FontWeight::NORMAL)),
                ),
        )
        .child(icon_button(
            cx,
            "settings-close",
            IconName::X,
            28.,
            16.,
            false,
            Some(close_tip),
            || Intent::CloseModal,
        ));

    let search_placeholder = cx.t("shell.searchSettings");
    let search = div()
        .relative()
        .px(px(12.))
        .pt(px(12.))
        .child(styled_input(
            cx,
            "modal:settings.search",
            &search_placeholder,
            32.,
            11.5,
            false,
            6.,
            28.,
        ))
        .child(
            div()
                .absolute()
                .left(px(22.))
                .top(px(21.))
                .child(icon(IconName::Search, 13., p.ink_faint)),
        )
        .when(!query.is_empty(), |el| {
            el.child(
                div()
                    .absolute()
                    .right(px(22.))
                    .top(px(21.))
                    .child(clickable(
                        cx,
                        div().p(px(2.)).rounded(px(4.)).child(icon(IconName::X, 12., p.ink_faint)),
                        || Intent::SetModalField("settings.search".into(), String::new()),
                    )),
            )
        });
    let mut nav_list = div().flex_1().min_h(px(0.)).scroll_y().px(px(8.)).pb(px(12.));
    let mut any_visible = false;
    for (group_index, (group_title, tabs)) in SETTINGS_GROUPS.iter().enumerate() {
        let visible: Vec<(&str, IconName, String, String)> = tabs
            .iter()
            .filter_map(|(id, symbol)| {
                let label = cx.t(&format!("shell.tab.{id}"));
                let hint = cx.t(&format!("shell.tabHint.{id}"));
                if query.is_empty()
                    || label.to_lowercase().contains(&query)
                    || hint.to_lowercase().contains(&query)
                {
                    Some((*id, *symbol, label, hint))
                } else {
                    None
                }
            })
            .collect();
        if visible.is_empty() {
            continue;
        }
        any_visible = true;
        nav_list = nav_list.child(
            div()
                .px(px(8.))
                .pt(px(16.))
                .pb(px(4.))
                .child(raw_text(cx.t(group_title).to_uppercase(), 9.5, p.ink_faint, FontWeight::BOLD)),
        );
        for (id, symbol, label, _hint) in visible {
            let is_active = id == active_id;
            let hover_bg = p.surface_hover;
            let hover_fg = p.ink;
            let mut cell = div()
                .relative()
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .py(px(7.))
                .pl(px(10.))
                .pr(px(8.))
                .rounded(px(6.))
                .when(is_active, |el| el.bg(p.selection_bg))
                .when(!is_active, move |el| el.hover(move |style| style.bg(hover_bg).text_color(hover_fg)))
                .when(is_active, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top(px(6.))
                            .bottom(px(6.))
                            .left(px(0.))
                            .w(px(2.))
                            .rounded_full()
                            .bg(p.selection_bar),
                    )
                })
                .child(icon(symbol, 14., if is_active { p.brand[6] } else { p.ink_faint }))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .child(raw_text(
                            label,
                            12.,
                            if is_active { p.text_on_selection } else { p.ink_soft },
                            if is_active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL },
                        )),
                );
            if id == "collab" {
                cell = cell.child(
                    div()
                        .ml_auto()
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(px(4.))
                        .bg(p.brand[1])
                        .child(raw_text(cx.t("shell.defaultBadge"), 9., p.brand[7], FontWeight::BOLD)),
                );
            }
            let tab = id.to_string();
            nav_list = nav_list.child(apply_click(
                cell.tab_index(0),
                on_intent(cx, move || Intent::SetSettingsTab(tab.clone())),
            ));
        }
        let _ = group_index;
    }
    if !any_visible {
        nav_list = nav_list.child(
            div()
                .pt(px(24.))
                .flex()
                .justify_center()
                .child(raw_text(cx.t("shell.noSettingsMatch"), 11., p.ink_faint, FontWeight::NORMAL)),
        );
    }
    let nav = div()
        .w(px(218.))
        .flex_shrink_0()
        .flex()
        .flex_col()
        .border_r_1()
        .border_color(p.border)
        .bg(p.surface_muted)
        .child(search)
        .child(nav_list);

    let content_header = div()
        .flex_shrink_0()
        .border_b_1()
        .border_color(p.border)
        .px(px(24.))
        .py(px(16.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(raw_text(cx.t(group_key), 10.5, p.ink_faint, FontWeight::NORMAL))
                .child(icon(IconName::ChevronRight, 11., p.ink_faint))
                .child(raw_text(active_label.clone(), 10.5, p.ink_soft, FontWeight::NORMAL)),
        )
        .child(
            div()
                .mt(px(6.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(icon(active_icon, 16., p.brand[6]))
                .child(raw_text(active_label, 15., p.ink, FontWeight::SEMIBOLD)),
        )
        .child(div().mt(px(4.)).child(raw_text(active_hint, 11., p.ink_faint, FontWeight::NORMAL)));
    let content = div()
        .flex_1()
        .min_h(px(0.))
        .scroll_y()
        .px(px(24.))
        .py(px(20.))
        .child(settings_panel(cx, active_id));
    let dirty = settings_dirty(cx);
    let dirty_color = if dirty { p.brand[6] } else { p.ink_faint };
    let dirty_text = if dirty { cx.t("shell.unsavedChanges") } else { cx.t("shell.allSaved") };
    let dirty_icon = if dirty {
        div().w(px(6.)).h(px(6.)).rounded_full().bg(p.brand[5])
    } else {
        div().child(icon(IconName::Check, 12., dirty_color))
    };
    let footer = div()
        .h(px(56.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_between()
        .px(px(20.))
        .border_t_1()
        .border_color(p.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(dirty_icon)
                .child(raw_text(dirty_text, 11., dirty_color, FontWeight::NORMAL)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(button(cx, "settings-cancel", cx.t("shell.cancel"), || Intent::CloseModal))
                .child(wb_button(
                    cx,
                    "settings-done",
                    BtnKind::Primary,
                    Some(IconName::Save),
                    cx.t("shell.done"),
                    || Intent::SettingsOp(json!({ "op": "save-draft" })),
                )),
        );
    let right = div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .child(content_header)
        .child(content)
        .child(footer);

    let backdrop_dispatch = cx.dispatch.clone();
    let backdrop = div()
        .absolute()
        .inset_0()
        .bg(gpui_kit::rgb(0x000000))
        .opacity(0.45)
        .on_mouse_down(MouseButton::Left, move |_, _, _| {
            if let Some(dispatch) = &backdrop_dispatch {
                dispatch(Intent::CloseModal);
            }
        });
    let shell = div()
        .occlude()
        .shadow(super::widgets::modal_shadow_styles(cx.mode))
        .w(px(super::widgets::clamp_modal_width(cx, 940.)))
        .h(px(super::widgets::clamp_modal_height(cx, 680.)))
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(px(12.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .child(header)
        .child(div().flex_1().min_h(px(0.)).flex().child(nav).child(right));
    let shell = super::widgets::with_accessibility(
        shell, "reqora-settings-dialog", gpui_kit::Role::Dialog, cx.t("shell.settings"),
    );
    super::widgets::entrance_animation(
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(backdrop)
            .child(shell),
        "reqora-settings-modal",
    )
}
