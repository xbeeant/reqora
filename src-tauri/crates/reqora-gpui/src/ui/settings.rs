//! Settings center: eleven configuration panels matching Web `SettingsCenter.tsx`,
//! `SyncModePanel.tsx` and `settingsCenter/FormAtoms.tsx`.
//!
//! Every control binds to a real workspace setting or local intent. Remote
//! cloud login/collaboration actions are never simulated.

use gpui_kit::{AnyElement, Div, FontWeight, MouseButton, SharedString};
use gpui_kit::div;
use gpui_kit::prelude::*;
use gpui_kit::px;
use serde_json::{Value, json};

use crate::state::Intent;
use crate::theme::{Palette, palette};

use super::widgets::ScrollExt;
use super::Cx;
use gpui_kit::assets::IconName;
use super::widgets::{
    BtnKind, apply_click, button, clickable, danger_button, icon, icon_button,
    on_intent, raw_mono, raw_text, styled_input, wb_button,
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

fn setting_str(cx: &Cx<'_>, key: &str, default: &str) -> String {
    let settings = cx.snap.snapshot.get("settings");
    match settings.and_then(|s| s.get(key)) {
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

/// Web `FormAtoms.Section`: rounded-lg bordered card, p-4, 12/600 title,
/// 11/20 hint, then divide-y row list with 3.5 gap between cards.
fn section(p: Palette, title: String, desc: &str, body: Div) -> Div {
    let head = div().child(raw_text(title, 12., p.ink, FontWeight::SEMIBOLD));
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

/// Web `FormAtoms.Field`: grid 142px + 1fr, gap 16, py 2.5, label 12/500,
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
                .child(heading.to_string())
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

/// Web `Toggle`: 32×18 rounded-full brand-600 when on, white 14px knob.
fn toggle_setting(cx: &Cx<'_>, title: &str, key: &str, value: bool) -> Div {
    let p = palette(cx.mode);
    let next = (!value).to_string();
    let key = key.to_string();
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
        move || Intent::UpdateSettings(format!("set:{key}"), next.clone()),
    )
}

fn setting_input(cx: &Cx<'_>, key: &str, placeholder: &str, numeric: bool) -> Div {
    styled_input(cx, &format!("setting:{key}"), placeholder, 32., 12., numeric, 6., 10.)
}

fn web_input(cx: &Cx<'_>, key: &str, placeholder: &str, mono: bool) -> Div {
    styled_input(cx, &format!("modal:{key}"), placeholder, 32., 11.5, mono, 6., 10.)
}

fn segmented(
    cx: &Cx<'_>,
    items: &[(&str, &str)],
    active: &str,
    make: fn(String) -> Intent,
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
    for (key, text) in items {
        let on = *key == active;
        let cell = div()
            .h(px(26.))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(px(5.))
            .when(on, |el| el.bg(p.surface))
            .child(raw_text(
                (*text).to_string(),
                11.5,
                if on { p.ink } else { p.ink_soft },
                if on {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                },
            ));
        let k = key.to_string();
        row = row.child(clickable(cx, cell, move || make(k.clone())));
    }
    row
}

fn tone_badge(_p: Palette, text: String, color: gpui_kit::Rgba, bg: gpui_kit::Rgba) -> Div {
    div()
        .px(px(6.))
        .py(px(2.))
        .rounded(px(4.))
        .bg(bg)
        .child(raw_text(text, 9.5, color, FontWeight::SEMIBOLD))
}

fn warning_bar(_p: Palette, text: String) -> Div {
    div()
        .rounded(px(6.))
        .border_1()
        .border_color(gpui_kit::rgb(0xFCD34D))
        .bg(gpui_kit::rgb(0xFFFBEB))
        .px(px(10.))
        .py(px(6.))
        .child(raw_text(text, 10.5, gpui_kit::rgb(0x92400E), FontWeight::NORMAL))
}

fn mini_button(
    cx: &Cx<'_>,
    _id: &'static str,
    text: String,
    icon_name: IconName,
    enabled: bool,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> Div {
    let p = palette(cx.mode);
    let el = div()
        .h(px(30.))
        .px(px(12.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(7.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .when(!enabled, |el| el.opacity(0.5))
        .child(icon(icon_name, 13., p.ink_soft))
        .child(raw_text(text, 11.5, p.ink_soft, FontWeight::SEMIBOLD));
    if enabled {
        apply_click(el, on_intent(cx, make))
    } else {
        el
    }
}

fn sync_mode_section(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let mode = cx.snap.sync_mode.clone();
    let mode = if mode.is_empty() {
        "local".to_string()
    } else {
        mode
    };
    let server_configured = !cx.snap.modal_fields.get("cloudBaseUrl")
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
        .is_empty();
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
        let disabled = key == "server" && !server_configured;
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
            .border_color(if active { p.brand[4] } else { p.border })
            .bg(if active { p.brand[0] } else { p.surface_muted.alpha(0.4) })
            .when(disabled, |el| el.opacity(0.55))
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
                .child(tone_badge(
                    p,
                    t(&format!("sync.mode.{mode}")),
                    badge_tone.0,
                    badge_tone.1,
                )),
        )
        .child(
            div()
                .mt(px(4.))
                .child(raw_text(t("sync.section.modeDesc"), 11., p.ink_faint, FontWeight::NORMAL)),
        )
        .when(!server_configured, |el| {
            el.child(div().mt(px(8.)).child(warning_bar(p, t("shell.collabNotConfigured"))))
        })
        .child(cards);
    section(p, "".into(), "", body)
}

fn sync_transfer_section(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let busy = cx.snap.git_busy;
    let mut boxes = div().mt(px(8.)).flex().items_stretch().gap(px(8.));
    for (hint_key, action_key, op, enabled) in [
        ("sync.convert.toGitHint", "sync.action.convertToGit", "git", !cx.snap.git_dir.is_empty() && !busy),
        ("sync.convert.toServerHint", "sync.action.convertToServer", "server", false),
    ] {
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
                "settings-sync-transfer",
                t(action_key),
                IconName::ArrowLeftRight,
                enabled,
                move || Intent::SyncOp(json!({"op": "convert", "target": op})),
            )));
        boxes = boxes.child(box_el);
    }
    section(p, t("sync.section.transfer"), &t("sync.section.transferDesc"), boxes)
}

fn collab_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let mut body = div().flex().flex_col().gap(px(14.));
    body = body.child(sync_mode_section(cx));
    // Web `SyncModePanel` renders the transfer cards immediately after the
    // mode cards, before the collaboration account banner and backend card.
    body = body.child(sync_transfer_section(cx));

    // Web 协作空间 banner: brand-50/70 card, 9×9 brand tile, title + badge + desc.
    let banner = div()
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
                        .child(tone_badge(p, t("shell.notLoggedIn"), p.ink_soft, p.surface_muted)),
                )
                .child(
                    div()
                        .mt(px(4.))
                        .child(raw_text(t("shell.collabLoggedOutDesc"), 11., p.ink_soft, FontWeight::NORMAL)),
                )
                .child(
                    div()
                        .mt(px(2.))
                        .child(raw_text(t("shell.collabNotConfiguredShort"), 10., p.ink_faint, FontWeight::NORMAL)),
                ),
        );
    body = body.child(banner);

    // 后端服务与同步 section.
    let mut backend = div().flex().flex_col();
    backend = backend.child(div().mb(px(8.)).child(warning_bar(p, t("shell.collabNotConfigured"))));
    backend = backend.child(field_row(
        p,
        &t("shell.field.serverUrl"),
        &t("shell.field.serverUrlHint"),
        web_input(cx, "cloudBaseUrl", "https://your-server.example.com/reqora", true),
    ));
    backend = backend.child(divider(p));
    backend = backend.child(field_row(
        p,
        &t("shell.field.autoSync"),
        &t("shell.field.autoSyncHint"),
        setting_input(cx, "autoSyncMinutes", "0", true),
    ));
    backend = backend.child(divider(p));
    backend = backend.child(div().flex().items_center().gap(px(8.)).py(px(10.)).flex_wrap()
        .child(div().flex_1().min_w(px(0.)).child(web_input(cx, "loginName", &t("shell.username"), false)))
        .child(div().flex_1().min_w(px(0.)).child(web_input(cx, "loginPassword", &t("shell.password"), false)))
        .child(mini_button(cx, "settings-collab-login", t("shell.login"), IconName::LogIn, false, || Intent::OpenModal("settings".into()))));
    backend = backend.child(raw_text(t("shell.loginHint"), 10.5, p.ink_faint, FontWeight::NORMAL));
    body = body.child(section(p, t("shell.section.backend"), &t("shell.section.backendDesc"), backend));

    // 同步状态 section.
    let status = div()
        .flex()
        .flex_col()
        .child(info_row(p, IconName::Activity, &t("shell.lastSync"), t("shell.noSyncRecord")))
        .child(divider(p))
        .child(info_row(p, IconName::Link, &t("shell.currentSpace"), t("shell.spaceNotBound")))
        .child(divider(p))
        .child(info_row(p, IconName::Check, &t("shell.rowConflicts"), t("shell.noConflicts")));
    body = body.child(section(p, t("shell.section.syncStatus"), &t("shell.section.syncStatusDesc"), status));
    body
}

fn request_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let mut rows = div().flex().flex_col();
    rows = rows.child(field_row(p, &t("shell.field.timeout"), &t("shell.field.timeoutHint"),
        setting_input(cx, "timeoutSecs", "30", true)));
    rows = rows.child(divider(p));
    rows = rows.child(field_row(p, &t("shell.field.scriptTimeout"), &t("shell.field.scriptTimeoutHint"),
        setting_input(cx, "scriptTimeoutMs", "2000", true)));
    rows = rows.child(divider(p));
    let raw = setting_str(cx, "httpVersion", "auto");
    let version = match raw.as_str() {
        "http1.1" | "http1.0" => "http1",
        "http2" => "http2",
        "http3" => "http3",
        _ => "auto",
    };
    rows = rows.child(field_row(p, &t("shell.field.httpVersion"), &t("shell.field.httpVersionHint"),
        segmented(cx, &[("auto", &t("shell.httpAuto")), ("http1", "HTTP/1.1"), ("http2", "HTTP/2"), ("http3", "HTTP/3")],
            version, |v| Intent::UpdateSettings("set:httpVersion".into(), v))));
    for (title, hint, key, default) in [
        ("shell.field.followRedirects", "shell.field.followRedirectsHint", "followRedirects", true),
        ("shell.field.verifyTls", "shell.field.verifyTlsHint", "verifyTls", true),
        ("shell.field.manageCookies", "shell.field.manageCookiesHint", "manageCookies", true),
    ] {
        rows = rows.child(divider(p));
        rows = rows.child(field_row(p, &t(title), &t(hint),
            div().h(px(32.)).flex().items_center()
                .child(toggle_setting(cx, &t(title), key, setting_bool(cx, key, default)))));
    }
    rows = rows.child(divider(p));
    rows = rows.child(field_row(p, &t("shell.field.proxy"), &t("shell.field.proxyHint"),
        setting_input(cx, "proxyUrl", &t("shell.proxyPlaceholder"), false)));
    rows = rows.child(divider(p));
    rows = rows.child(field_row(p, "界面语言", "即时切换全部界面中英文文案",
        segmented(cx, &[("zh", "中文"), ("en", "English")], cx.lang().code(),
            |v| Intent::UpdateSettings("lang".into(), v))));
    section(p, t("shell.tab.request"), &t("shell.section.requestDesc"), rows)
}

fn request_limits(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let mut rows = div().flex().flex_col();
    for (label_key, hint_key, key, placeholder) in [
        ("shell.limit.response.label", "shell.limit.response.hint", "maxResponseBytes", "10485760"),
        ("shell.limit.request.label", "shell.limit.request.hint", "maxRequestBodyBytes", "20971520"),
        ("shell.limit.inline.label", "shell.limit.inline.hint", "inlineBodyBytes", "262144"),
        ("shell.limit.spool.label", "shell.limit.spool.hint", "maxBodySpoolBytes", "268435456"),
        ("shell.limit.workspace.label", "shell.limit.workspace.hint", "maxWorkspaceBytes", "8388608"),
    ] {
        rows = rows.child(field_row(p, &t(label_key), &t(hint_key), setting_input(cx, key, placeholder, true)));
        rows = rows.child(divider(p));
    }
    rows = rows.child(info_row(p, IconName::Info, &t("shell.restoreDefaults"), t("shell.restoreDefaultsDesc")));
    section(p, t("shell.tab.limits"), &t("shell.section.limitsDesc"), rows)
}

fn ai_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let mut rows = div().flex().flex_col();
    rows = rows.child(field_row(p, "Base URL", &t("shell.field.aiBaseUrlHint"),
        setting_input(cx, "aiBaseUrl", "OpenAI 兼容端点", false)));
    rows = rows.child(divider(p));
    rows = rows.child(field_row(p, "API Key", &t("shell.field.aiKeyHint"),
        setting_input(cx, "aiApiKey", &t("shell.aiKeyPlaceholder"), false)));
    rows = rows.child(divider(p));
    rows = rows.child(field_row(p, &t("shell.field.aiModel"), "",
        setting_input(cx, "aiModel", "模型名称", false)));
    section(p, t("shell.tab.ai"), &t("shell.section.aiDesc"), rows)
}

fn scripts_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let mut hooks = div().flex().flex_col();
    hooks = hooks.child(field_row(p, &t("shell.field.scriptTimeout"), &t("shell.field.scriptTimeoutHint"),
        setting_input(cx, "scriptTimeoutMs", "2000", true)));
    hooks = hooks.child(divider(p));
    hooks = hooks.child(field_row(p, &t("shell.field.preScript"), "global pre",
        web_input(cx, "globalPreScript", &t("shell.preScriptPlaceholder"), false)));
    hooks = hooks.child(divider(p));
    hooks = hooks.child(field_row(p, &t("shell.field.postScript"), "global post",
        web_input(cx, "globalPostScript", &t("shell.postScriptPlaceholder"), false)));
    let library = section(p, t("sync.section.library"), &t("shell.section.libraryDesc"),
        info_row(p, IconName::Info, &t("sync.conflict.noConflicts"), t("shell.section.hooksDesc")));
    div().flex().flex_col().gap(px(14.))
        .child(section(p, t("shell.section.hooks"), &t("shell.section.hooksDesc"), hooks))
        .child(library)
}

fn database_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let mut body = div().flex().flex_col();
    body = body.child(field_row(p, &t("shell.dbNamePlaceholder"), "DB Query",
        web_input(cx, "dbConnectionName", &t("shell.dbNamePlaceholder"), false)));
    body = body.child(divider(p));
    body = body.child(field_row(p, "DB Query 默认连接", "本机 SQLite 加密历史；由 reqora-core 管理",
        setting_input(cx, "dbUrl", "postgres://user@host/db", false)));
    section(p, t("shell.tab.database"), &t("shell.section.dbDesc"), body)
}

fn projects_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let projects = cx.snap.projects.clone();
    let active_id = cx.snap.project.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    let mut root = div().flex().flex_col();
    root = root.child(info_row(p, IconName::Folder, &t("shell.currentProject"),
        cx.snap.project.get("name").and_then(Value::as_str).unwrap_or("默认项目").to_string()));
    root = root.child(divider(p));
    root = root.child(info_row(p, IconName::FolderOpen, &t("shell.dataRootLabel"), "~/.reqora".to_string()));
    let data_root = section(p, t("shell.section.dataRoot"), &t("shell.section.dataRootDesc"), root);

    let mut list = div().flex().flex_col();
    for project in &projects {
        let id = project.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = project.get("name").and_then(Value::as_str).unwrap_or("未命名项目").to_string();
        let active = id == active_id;
        let sid = id.clone();
        list = list.child(div().flex().items_center().gap(px(8.)).py(px(8.))
            .child(div().flex_1().min_w(px(0.))
                .child(raw_text(name, 11.5, p.ink, FontWeight::MEDIUM))
                .child(div().mt(px(2.)).child(raw_mono(id, 10., p.ink_faint))))
            .when(active, |el| el.child(tone_badge(p, t("shell.current"), p.brand[6], p.brand[0])))
            .when(!active, |el| el.child(mini_button(cx, "settings-proj-switch",
                t("shell.switch"), IconName::Folder, true,
                move || Intent::ChangeProject(sid.clone())))));
        list = list.child(divider(p));
    }
    list = list.child(div().flex().items_center().gap(px(8.)).py(px(10.))
        .child(div().flex_1().min_w(px(0.)).child(web_input(cx, "project.newName", &t("shell.newProjectName"), false)))
        .child(mini_button(cx, "settings-proj-create", t("shell.create"), IconName::Plus, true, || {
            Intent::OpenModal("project-switcher".into())
        })));
    let project_list = section(
        p,
        format!("{} ({})", t("shell.section.projectList"), projects.len()),
        &t("shell.section.projectListDesc"),
        list,
    );
    div().flex().flex_col().gap(px(14.)).child(data_root).child(project_list)
}

fn runtime_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let mut body = div().flex().flex_col();
    for (title, value) in [
        (t("shell.statusVersion"), "Reqora · reqora-core"),
        (t("shell.loginRequirement"), "info"),
        (t("shell.limit.response.label"), "10.0 MB"),
    ] {
        body = body.child(info_row(p, IconName::Activity, &title, value.to_string()));
        body = body.child(divider(p));
    }
    body = body.child(info_row(p, IconName::Folder, &t("shell.workspaceDir"), "~/.reqora".to_string()));
    body = body.child(divider(p));
    body = body.child(div().flex().items_center().gap(px(8.)).py(px(10.)).flex_wrap()
        .child(button(cx, "settings-error-log", "错误日志", || Intent::OpenModal("error-log".into())))
        .child(button(cx, "settings-import-export", "导入 / 导出", || Intent::OpenModal("import-export".into())))
        .child(button(cx, "settings-trash", "回收站", || Intent::OpenModal("trash".into()))));
    section(p, t("shell.tab.runtime"), &t("shell.section.runtimeDesc"), body)
}

fn org_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let name = cx.snap.project.get("name").and_then(Value::as_str).unwrap_or("默认项目").to_string();
    let id = cx.snap.project.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    let mut body = div().flex().flex_col();
    body = body.child(info_row(p, IconName::Users, &t("shell.currentProject"), format!("{name} · {id}")));
    body = body.child(divider(p));
    body = body.child(info_row(p, IconName::Info, &t("shell.tab.org"), t("shell.tabHint.org")));
    body = body.child(divider(p));
    body = body.child(div().flex().items_center().gap(px(8.)).py(px(10.))
        .child(button(cx, "settings-org-projects", "打开项目切换", || Intent::OpenModal("project-switcher".into()))));
    section(p, t("shell.tab.org"), &t("shell.tabHint.org"), body)
}

fn admin_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let mut body = div().flex().flex_col();
    body = body.child(info_row(p, IconName::Shield, &t("shell.loginRequirement"), t("shell.loginRequirementDesc")));
    body = body.child(divider(p));
    body = body.child(div().flex().items_center().gap(px(8.)).py(px(10.)).flex_wrap()
        .child(button(cx, "admin-error-log", "错误日志", || Intent::OpenModal("error-log".into())))
        .child(button(cx, "admin-trash", "回收站", || Intent::OpenModal("trash".into())))
        .child(button(cx, "admin-import-export", "导入 / 导出", || Intent::OpenModal("import-export".into()))));
    section(p, t("shell.tab.admin"), &t("shell.section.adminDesc"), body)
}

fn danger_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let t = |key: &str| cx.t(key);
    let mut body = div().flex().flex_col();
    body = body.child(div().flex().items_center().justify_between().gap(px(12.)).py(px(8.))
        .child(div().flex_1().min_w(px(0.))
            .child(raw_text(t("shell.resetWorkspace"), 11.5, p.ink, FontWeight::MEDIUM))
            .child(div().mt(px(2.)).child(raw_text(t("shell.resetDesc"), 10.5, p.ink_faint, FontWeight::NORMAL))))
        .child(danger_button(cx, "danger-reset-workspace", "重置工作区", || Intent::OpenModal("confirm-danger-reset".into()))));
    for (title, desc, id, modal) in [
        ("清空运行历史", "删除本机加密历史库内全部请求/用例记录", "danger-clear-history", "confirm-danger-clear-history"),
        ("清空 Cookie 罐", "删除 reqora-core CookieStore 中全部会话 Cookie", "danger-clear-cookies", "confirm-danger-clear-cookies"),
        ("永久清空回收站", "回收站条目将无法还原", "danger-purge-trash", "confirm-danger-purge-trash"),
    ] {
        body = body.child(divider(p));
        body = body.child(div().flex().items_center().justify_between().gap(px(12.)).py(px(8.))
            .child(div().flex_1().min_w(px(0.))
                .child(raw_text(title, 11.5, p.ink, FontWeight::MEDIUM))
                .child(div().mt(px(2.)).child(raw_text(desc, 10.5, p.ink_faint, FontWeight::NORMAL))))
            .child(danger_button(cx, id, "清空", move || Intent::OpenModal(modal.into()))));
    }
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
    let query = cx.snap.modal_fields.get("settings.search")
        .map(|q| q.trim().to_lowercase())
        .unwrap_or_default();
    let active_id = SETTINGS_GROUPS.iter()
        .flat_map(|(_, tabs)| tabs.iter())
        .find(|(id, _)| *id == active.as_str())
        .map(|(id, _)| *id)
        .unwrap_or("collab");
    let (group_key, active_icon) = SETTINGS_GROUPS.iter()
        .find_map(|(group, tabs)| tabs.iter().find(|(id, _)| *id == active_id).map(|(_, icon)| (*group, *icon)))
        .unwrap_or(("shell.group.collab", IconName::Cloud));
    let active_label = cx.t(&format!("shell.tab.{active_id}"));
    let active_hint = cx.t(&format!("shell.tabHint.{active_id}"));
    let white = gpui_kit::rgb(0xFFFFFF);

    let close_tip: SharedString = cx.t("shell.closeSettings").into();
    let header = div().h(px(56.)).flex_shrink_0().flex().items_center().justify_between()
        .px(px(20.)).border_b_1().border_color(p.border)
        .child(div().flex().items_center().gap(px(10.))
            .child(div().w(px(28.)).h(px(28.)).rounded(px(8.)).bg(p.brand[6])
                .flex().items_center().justify_center().child(icon(IconName::Settings, 15., white)))
            .child(div().flex().flex_col()
                .child(raw_text(cx.t("shell.settingsTitle"), 13., p.ink, FontWeight::SEMIBOLD))
                .child(raw_text(cx.t("shell.settingsSubtitle"), 10., p.ink_faint, FontWeight::NORMAL))))
        .child(icon_button(cx, "settings-close", IconName::X, 28., 16., false, Some(close_tip), || Intent::CloseModal));

    let search_placeholder = cx.t("shell.searchSettings");
    let search = div().relative().px(px(12.)).pt(px(12.))
        .child(styled_input(cx, "modal:settings.search", &search_placeholder, 32., 11.5, false, 6., 28.))
        .child(div().absolute().left(px(22.)).top(px(21.)).child(icon(IconName::Search, 13., p.ink_faint)));
    let mut nav_list = div().flex_1().min_h(px(0.)).scroll_y().px(px(8.)).pb(px(12.));
    let mut any_visible = false;
    for (group_title, tabs) in SETTINGS_GROUPS {
        let visible: Vec<(&str, IconName, String, String)> = tabs.iter().filter_map(|(id, symbol)| {
            let label = cx.t(&format!("shell.tab.{id}"));
            let hint = cx.t(&format!("shell.tabHint.{id}"));
            if query.is_empty() || label.to_lowercase().contains(&query) || hint.to_lowercase().contains(&query) {
                Some((*id, *symbol, label, hint))
            } else {
                None
            }
        }).collect();
        if visible.is_empty() { continue; }
        any_visible = true;
        nav_list = nav_list.child(div().px(px(8.)).pt(px(16.)).pb(px(4.))
            .child(raw_text(cx.t(group_title).to_uppercase(), 9.5, p.ink_faint, FontWeight::BOLD)));
        for (id, symbol, label, _hint) in visible {
            let is_active = id == active_id;
            let hover_bg = p.surface_sunken;
            let hover_fg = p.ink;
            let mut cell = div().relative().w_full().flex().items_center().gap(px(8.))
                .py(px(7.)).pl(px(10.)).pr(px(8.)).rounded(px(6.))
                .when(is_active, |el| el.bg(p.brand[0]))
                .when(!is_active, move |el| el.hover(move |style| style.bg(hover_bg).text_color(hover_fg)))
                .when(is_active, |el| el.child(div().absolute().top(px(6.)).bottom(px(6.)).left(px(0.))
                    .w(px(2.)).rounded_full().bg(p.brand[5])))
                .child(icon(symbol, 14., if is_active { p.brand[6] } else { p.ink_faint }))
                .child(div().flex_1().min_w(px(0.)).overflow_hidden()
                    .child(raw_text(label, 12., if is_active { p.brand[7] } else { p.ink_soft },
                        if is_active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })));
            if id == "collab" {
                cell = cell.child(div().ml_auto().px(px(6.)).py(px(2.)).rounded(px(4.)).bg(p.brand[1])
                    .child(raw_text(cx.t("shell.defaultBadge"), 9., p.brand[7], FontWeight::BOLD)));
            }
            let tab = id.to_string();
            nav_list = nav_list.child(apply_click(
                cell.tab_index(0),
                on_intent(cx, move || Intent::SetSettingsTab(tab.clone())),
            ));
        }
    }
    if !any_visible {
        nav_list = nav_list.child(div().pt(px(24.)).flex().justify_center()
            .child(raw_text(cx.t("shell.noSettingsMatch"), 11., p.ink_faint, FontWeight::NORMAL)));
    }
    let nav = div().w(px(218.)).flex_shrink_0().flex().flex_col()
        .border_r_1().border_color(p.border).bg(p.surface_muted)
        .child(search).child(nav_list);

    let content_header = div().flex_shrink_0().border_b_1().border_color(p.border).px(px(24.)).py(px(16.))
        .child(div().flex().items_center().gap(px(6.))
            .child(raw_text(cx.t(group_key), 10.5, p.ink_faint, FontWeight::NORMAL))
            .child(icon(IconName::ChevronRight, 11., p.ink_faint))
            .child(raw_text(active_label.clone(), 10.5, p.ink_soft, FontWeight::NORMAL)))
        .child(div().mt(px(6.)).flex().items_center().gap(px(8.))
            .child(icon(active_icon, 16., p.brand[6]))
            .child(raw_text(active_label, 15., p.ink, FontWeight::SEMIBOLD)))
        .child(div().mt(px(4.)).child(raw_text(active_hint, 11., p.ink_faint, FontWeight::NORMAL)));
    let content = div().flex_1().min_h(px(0.)).scroll_y().px(px(24.)).py(px(20.))
        .child(settings_panel(cx, active_id));
    let footer = div().h(px(56.)).flex_shrink_0().flex().items_center().justify_between()
        .px(px(20.)).border_t_1().border_color(p.border)
        .child(div().flex().items_center().gap(px(6.))
            .child(icon(IconName::Check, 12., p.ink_faint))
            .child(raw_text(cx.t("shell.allSaved"), 11., p.ink_faint, FontWeight::NORMAL)))
        .child(div().flex().items_center().gap(px(8.))
            .child(button(cx, "settings-cancel", "取消", || Intent::CloseModal))
            .child(wb_button(cx, "settings-done", BtnKind::Primary, Some(IconName::Save), "完成", || Intent::CloseModal)));
    let right = div().flex_1().min_w(px(0.)).flex().flex_col()
        .child(content_header).child(content).child(footer);

    let backdrop_dispatch = cx.dispatch.clone();
    let backdrop = div().absolute().inset_0().bg(gpui_kit::rgb(0x000000)).opacity(0.45)
        .on_mouse_down(MouseButton::Left, move |_, _, _| {
            if let Some(dispatch) = &backdrop_dispatch { dispatch(Intent::CloseModal); }
        });
    let shell = div().occlude().w(px(940.)).h(px(680.)).flex().flex_col().overflow_hidden()
        .rounded(px(12.)).border_1().border_color(p.border).bg(p.surface)
        .child(header)
        .child(div().flex_1().min_h(px(0.)).flex().child(nav).child(right));
    super::widgets::entrance_animation(
        div().absolute().inset_0().flex().items_center().justify_center()
            .child(backdrop)
            .child(super::widgets::modal_shadow(shell, cx.mode)),
        "reqora-settings-modal",
    )
}
