//! Settings center: eleven configuration tabs matching the Web SettingsCenter.
//! Values persist through `UpdateSettings` into the workspace snapshot; the
//! runtime/project/danger tabs read real local state and call real intents.

use gpui_kit::{AnyElement, Div, FontWeight, MouseButton, SharedString};
use gpui_kit::div;
use gpui_kit::prelude::*;
use gpui_kit::px;
use serde_json::{Value, json};

use crate::i18n::Lang;
use crate::state::Intent;
use crate::theme::palette;

use super::widgets::ScrollExt;
use super::Cx;
use gpui_kit::assets::IconName;
use super::widgets::{
    apply_click, icon, icon_button, on_intent, raw_text, styled_input,
    button, chip, clickable, clickable_many, danger_button, field, label, mono, pill, raw_label, raw_mono, section_title,
    wb_button, BtnKind,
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
    cx.snap.snapshot.get("settings").and_then(|s| s.get(key)).and_then(Value::as_bool).unwrap_or(default)
}

fn toggle_setting(cx: &Cx<'_>, title: &str, hint: &str, key: &str, value: bool) -> Div {
    let p = palette(cx.mode);
    let next = (!value).to_string();
    let key = key.to_string();
    clickable(cx,
        div().flex().items_center().gap(px(8.)).px(px(10.)).py(px(7.)).rounded(px(7.))
            .border_1().border_color(p.border).bg(p.surface_muted)
            .child(div().w(px(28.)).h(px(16.)).rounded(px(9.))
                .bg(if value { p.brand[5] } else { p.ink_faint })
                .flex().items_center().px(px(2.))
                .child(div().w(px(12.)).h(px(12.)).rounded(px(6.)).bg(p.surface)
                    .when(!value, |el| el.ml(px(11.)))))
            .child(div().flex().flex_col().gap(px(1.))
                .child(label(title.to_string(), 11., p.ink))
                .child(label(hint.to_string(), 9.5, p.ink_faint))),
        move || Intent::UpdateSettings(format!("set:{key}"), next.clone()))
}

fn setting_row(cx: &Cx<'_>, title: &str, key: &str, hint: &str, placeholder: &str) -> Div {
    let p = palette(cx.mode);
    let id = format!("setting:{key}");
    div().flex().items_center().gap(px(10.))
        .child(div().w(px(160.)).flex_shrink_0().flex().flex_col()
            .child(label(title.to_string(), 11., p.ink_soft))
            .child(label(hint.to_string(), 9., p.ink_faint)))
        .child(div().w(px(240.)).child(field(cx, &id, placeholder)))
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

pub fn settings_body(cx: &Cx<'_>) -> Div {
    div().flex().flex_col().gap(px(14.)).child(settings_panel(cx, &cx.snap.settings_tab))
}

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

/// Web `SettingsCenter` shell: 940×680 card, 56px header with brand tile,
/// 218px grouped nav with search, content header + scroll, 56px footer.
pub fn settings_center(cx: &Cx<'_>) -> AnyElement {
    let p = palette(cx.mode);
    let active = cx.snap.settings_tab.clone();
    let query = cx.snap.modal_fields.get("settings.search").cloned().unwrap_or_default().trim().to_lowercase();
    let active_id = SETTINGS_GROUPS.iter()
        .flat_map(|(_, tabs)| tabs.iter())
        .find(|(id, _)| *id == active.as_str())
        .map(|(id, _)| *id)
        .unwrap_or("request");
    let (group_key, active_icon) = SETTINGS_GROUPS.iter()
        .find_map(|(group, tabs)| tabs.iter().find(|(id, _)| *id == active_id).map(|(_, icon)| (*group, *icon)))
        .unwrap_or(("shell.group.request", IconName::Send));
    let active_label = cx.t(&format!("shell.tab.{active_id}"));
    let active_hint = cx.t(&format!("shell.tabHint.{active_id}"));
    let white = gpui_kit::rgb(0xFFFFFF);

    // Header: brand tile, title/subtitle, close.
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

    // Left nav: search + grouped tabs.
    let search_placeholder = cx.t("shell.searchSettings");
    let search = div().relative().px(px(12.)).pt(px(12.))
        .child(styled_input(cx, "modal:settings.search", &search_placeholder, 32., 11.5, false, 6., 28.))
        .child(div().absolute().left(px(22.)).top(px(21.)).child(icon(IconName::Search, 13., p.ink_faint)));
    let mut nav_list = div().flex_1().min_h(px(0.)).scroll_y().px(px(8.)).pb(px(12.));
    let mut any_visible = false;
    for (group_key, tabs) in SETTINGS_GROUPS {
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
        nav_list = nav_list.child(raw_text(format!("  {}", cx.t(group_key).to_uppercase()), 10., p.ink_faint, FontWeight::BOLD));
        for (id, symbol, label, _hint) in visible {
            let is_active = id == active_id;
            let hover_bg = p.surface_sunken;
            let hover_fg = p.ink;
            let mut cell = div().relative().w_full().flex().items_center().gap(px(8.))
                .py(px(7.)).pl(px(10.)).pr(px(8.)).rounded(px(6.))
                .text_size(px(12.)).text_color(if is_active { p.brand[7] } else { p.ink_soft })
                .font_weight(if is_active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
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

    // Right column: content header, scroll panel, footer.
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

fn request_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    div().flex().flex_col().gap(px(8.))
        .child(setting_row(cx, "请求超时 (秒)", "timeoutSecs", "1-300，单请求可在编辑器设置覆盖", "30"))
        .child(setting_row(cx, "代理 URL", "proxyUrl", "留空直连；支持 http:// 与 socks5://", "代理地址"))
        .child(toggle_setting(cx, "跟随重定向", "关闭后 3xx 直接作为响应返回", "followRedirects", setting_bool(cx, "followRedirects", true)))
        .child(toggle_setting(cx, "校验 TLS 证书", "仅调试自签证书时关闭", "verifyTls", setting_bool(cx, "verifyTls", true)))
        .child(toggle_setting(cx, "启用 Cookie 罐", "共享 CookieStore，按域隔离", "manageCookies", setting_bool(cx, "manageCookies", true)))
        .child(toggle_setting(cx, "SSE 合并输出", "按事件流解析并合并展示", "sseMerge", setting_bool(cx, "sseMerge", true)))
        .child(div().flex().items_center().gap(px(8.))
            .child(div().w(px(160.)).flex().flex_col()
                .child(label("HTTP 版本", 11., p.ink_soft))
                .child(label("契约值：auto / http1 / http2 / http3", 9., p.ink_faint)))
            .children(["auto", "http1", "http2", "http3"].iter().map(|ver| {
                let raw = setting_str(cx, "httpVersion", "auto");
                let version = match raw.as_str() {
                    "http1.1" | "http1.0" => "http1",
                    "http2" => "http2",
                    "http3" => "http3",
                    _ => "auto",
                };
                chip(cx, *ver, version == *ver, {
                    let ver = ver.to_string();
                    move || Intent::UpdateSettings("set:httpVersion".into(), ver.clone())
                })
            })))
        .child(div().flex().items_center().gap(px(8.))
            .child(div().w(px(160.)).flex().flex_col()
                .child(label("界面语言", 11., p.ink_soft))
                .child(label("即时切换全部界面中英文文案", 9., p.ink_faint)))
            .child(div().flex().items_center().gap(px(4.))
                .child(chip(cx, "中文", cx.lang() == Lang::Zh, || Intent::UpdateSettings("lang".into(), "zh".into())))
                .child(chip(cx, "English", cx.lang() == Lang::En, || Intent::UpdateSettings("lang".into(), "en".into())))))
        .child(label("每个请求可在「请求设置」覆盖超时、重定向、TLS、Cookie 与 HTTP 版本。", 10., p.ink_faint))
}

fn request_limits(cx: &Cx<'_>) -> Div {
    div().flex().flex_col().gap(px(8.))
        .child(setting_row(cx, "响应体上限 (字节)", "maxResponseBytes", "超出后内联截断并落盘", "10485760"))
        .child(setting_row(cx, "请求体上限 (字节)", "maxRequestBodyBytes", "超出拒绝发送", "20971520"))
        .child(setting_row(cx, "内联响应阈值 (字节)", "inlineBodyBytes", "响应超过该值进入 spool", "262144"))
        .child(setting_row(cx, "Body spool 上限 (字节)", "maxBodySpoolBytes", "落盘缓存总上限", "268435456"))
        .child(setting_row(cx, "工作区快照上限 (字节)", "maxWorkspaceBytes", "保存前校验", "8388608"))
        .child(label("上限由 reqora-core 与桌面服务层共同执行，UI 仅展示与保存配置。", 10., palette(cx.mode).ink_faint))
}

fn ai_tab(cx: &Cx<'_>) -> Div {
    div().flex().flex_col().gap(px(8.))
        .child(setting_row(cx, "API Base URL", "aiBaseUrl", "OpenAI 兼容端点", "OpenAI 兼容端点"))
        .child(setting_row(cx, "API Key", "aiApiKey", "仅保存在本机设置，不导出到日志", "sk-…"))
        .child(setting_row(cx, "模型", "aiModel", "模型名称", "模型名称"))
        .child(div().flex().items_center().gap(px(6.))
            .child(button(cx, "settings-ai-open", "打开 AI 生成", || Intent::OpenModal("ai-generate".into())))
            .child(label("AI 仅生成草稿 JSON，应用前需你确认；密钥不进入历史与日志", 10., palette(cx.mode).ink_faint)))
}

fn scripts_tab(cx: &Cx<'_>) -> Div {
    div().flex().flex_col().gap(px(8.))
        .child(setting_row(cx, "脚本超时 (ms)", "scriptTimeoutMs", "前置/后置脚本执行上限", "2000"))
        .child(label("前置/后置脚本位于请求编辑器的「脚本」标签；在 reqora-core 受限运行时执行。", 10.5, palette(cx.mode).ink_soft))
        .child(div().flex().items_center().gap(px(6.))
            .child(button(cx, "settings-script-tpl", "打开代码模板", || Intent::OpenModal("code-template".into()))))
}

fn database_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let runtime = cx.snap.runtime.clone();
    let stats = cx.snap.history_stats.clone().unwrap_or(Value::Null);
    div().flex().flex_col().gap(px(8.))
        .child(setting_row(cx, "DB Query 默认连接", "dbUrl", "场景数据库步骤与 DB 面板的连接串（凭据走保险库）", "postgres://user@host/db"))
        .child(div().flex().items_center().gap(px(10.))
            .child(div().w(px(160.)).flex_shrink_0().flex().flex_col()
                .child(label("历史库说明", 11., p.ink_soft))
                .child(label("本机 SQLite 加密历史；由 reqora-lib 管理", 9., p.ink_faint)))
            .child(div().w(px(240.)).child(mono("sqlite (encrypted)", 10., p.code_ink))))
        .child(div().px(px(10.)).py(px(8.)).rounded(px(7.)).bg(p.surface_muted).border_1().border_color(p.border)
            .flex().flex_col().gap(px(3.))
            .child(label("本地数据", 10.5, p.ink_soft))
            .child(raw_mono(format!("runtime: {}", runtime), 9.5, p.code_ink))
            .child(raw_mono(format!("history: {}", stats), 9.5, p.code_ink)))
}

fn projects_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let projects = cx.snap.projects.clone();
    let active_id = cx.snap.project.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    let mut list = div().flex().flex_col().gap(px(4.));
    if projects.is_empty() {
        list = list.child(label("暂无项目信息", 10.5, p.ink_faint));
    }
    for project in &projects {
        let id = project.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = project.get("name").and_then(Value::as_str).unwrap_or("未命名项目").to_string();
        let active = id == active_id;
        let switch_id = id.clone();
        let del_id = id.clone();
        list = list.child(div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(5.)).rounded(px(6.))
            .bg(if active { p.brand[0] } else { p.surface_muted })
            .child(icon(if active { IconName::CircleCheck } else { IconName::Circle }, 10., p.brand[5]))
            .child(raw_label(name, 11., p.ink))
            .child(raw_mono(id, 9., p.ink_faint))
            .child(div().ml_auto().flex().items_center().gap(px(4.))
                .when(!active, |el| el.child(button(cx, format!("settings-proj-switch-{switch_id}"), "切换", {
                    let sid = switch_id.clone();
                    move || Intent::ProjectOp(json!({ "op": "switch", "id": sid.clone() }))
                })))
                .child(label("", 9., p.ink_faint))));
        let _ = del_id;
    }
    div().flex().flex_col().gap(px(8.))
        .child(section_title(format!("项目列表 · {} 个", projects.len()), &p))
        .child(list)
        .child(div().flex().items_center().gap(px(6.))
            .child(div().w(px(220.)).child(field(cx, "modal:project.newName", "新项目名称")))
            .child(button(cx, "settings-proj-create", "创建项目", {
                let new_name = cx.snap.modal_fields.get("project.newName").cloned().unwrap_or_default();
                move || Intent::ProjectOp(json!({ "op": "create", "name": new_name.clone() }))
            })))
        .child(div().flex().items_center().gap(px(6.))
            .child(div().w(px(220.)).child(field(cx, "modal:project.renameName", "重命名当前项目")))
            .child(button(cx, "settings-proj-rename", "重命名当前项目", {
                let rename_name = cx.snap.modal_fields.get("project.renameName").cloned().unwrap_or_default();
                let pid = active_id;
                move || Intent::ProjectOp(json!({ "op": "rename", "id": pid.clone(), "name": rename_name.clone() }))
            })))
        .child(label("切换项目会重新加载该项目的工作区快照与加密数据目录；未保存草稿将随标签页清空。", 10., p.ink_faint))
}

fn runtime_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let runtime = serde_json::to_string_pretty(&cx.snap.runtime).unwrap_or_default();
    let project = serde_json::to_string_pretty(&cx.snap.project).unwrap_or_default();
    div().flex().flex_col().gap(px(8.))
        .child(section_title("运行时配置（reqora-core::config::Config）", &p))
        .child(div().rounded(px(7.)).border_1().border_color(p.border).bg(p.code_bg).p(px(10.))
            .child(raw_mono(runtime.chars().take(1600).collect::<String>(), 10., p.code_ink)))
        .child(section_title("当前项目", &p))
        .child(div().rounded(px(7.)).border_1().border_color(p.border).bg(p.code_bg).p(px(10.))
            .child(raw_mono(project.chars().take(800).collect::<String>(), 10., p.code_ink)))
        .child(div().flex().items_center().gap(px(6.))
            .child(button(cx, "settings-update-check", "检查更新", || Intent::OpenModal("update-checker".into())))
            .child(button(cx, "settings-error-log", "错误日志", || Intent::OpenModal("error-log".into())))
            .child(button(cx, "settings-import-export", "导入 / 导出", || Intent::OpenModal("import-export".into()))))
}

fn collab_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    div().flex().flex_col().gap(px(8.))
        .child(section_title("本机同步与协作", &p))
        .child(setting_row(cx, "自动同步间隔 (分钟)", "autoSyncMinutes", "仅保存配置；当前 GPUI 提供手动 Git 同步与外部写入监听（2 秒 + 聚焦），不伪造后台定时或云端同步", "0"))
        .child(div().flex().items_center().gap(px(6.))
            .child(button(cx, "settings-sync-mode", "同步模式", || Intent::OpenModal("sync-mode".into())))
            .child(button(cx, "settings-conflict", "冲突合并", || Intent::OpenModal("conflict-merge".into()))))
        .child(label("多人实时协作需要远端协作服务；当前桌面端保持本地优先，不展示伪造的在线成员或云端状态。", 10., p.ink_faint))
}

fn org_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let project_name = cx.snap.project.get("name").and_then(Value::as_str).unwrap_or("默认项目").to_string();
    let project_id = cx.snap.project.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    div().flex().flex_col().gap(px(8.))
        .child(section_title("本地组织视图", &p))
        .child(div().flex().items_center().gap(px(6.))
            .child(label("当前项目", 11., p.ink_soft))
            .child(raw_label(project_name, 11., p.ink))
            .child(raw_mono(project_id, 9.5, p.ink_faint)))
        .child(div().flex().items_center().gap(px(6.))
            .child(button(cx, "settings-org-projects", "打开项目切换", || Intent::OpenModal("project-switcher".into())))
            .child(button(cx, "settings-org-cloud", "云端拉取", || Intent::OpenModal("cloud-pull".into()))))
        .child(label("组织结构、成员与角色由服务端管理；桌面端仅显示本机项目边界，不提供虚假的成员管理操作。", 10., p.ink_faint))
}

fn admin_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let stats = cx.snap.history_stats.clone().unwrap_or(Value::Null);
    let size = stats.get("sizeBytes").and_then(Value::as_u64).unwrap_or(0);
    let logs = cx.snap.logs.len();
    div().flex().flex_col().gap(px(8.))
        .child(section_title("本机管理", &p))
        .child(div().flex().items_center().gap(px(8.))
            .child(pill(format!("历史 {:.1} KB", size as f64 / 1024.0), p.brand[6], p.brand[0]))
            .child(pill(format!("诊断日志 {logs} 条"), p.ink_soft, p.surface_muted))
            .child(pill(format!("项目 {} 个", cx.snap.projects.len()), p.ok, p.ok_soft)))
        .child(div().flex().items_center().gap(px(6.)).flex_wrap()
            .child(button(cx, "admin-error-log", "错误日志", || Intent::OpenModal("error-log".into())))
            .child(button(cx, "admin-trash", "回收站", || Intent::OpenModal("trash".into())))
            .child(button(cx, "admin-update", "更新检查", || Intent::OpenModal("update-checker".into())))
            .child(button(cx, "admin-about", "关于", || Intent::OpenModal("about".into()))))
}

fn danger_tab(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    div().flex().flex_col().gap(px(8.))
        .child(section_title("危险操作（不可恢复，需二次确认）", &p))
        .child(div().flex().items_center().gap(px(8.)).px(px(10.)).py(px(8.)).rounded(px(7.))
            .border_1().border_color(p.danger).bg(p.danger_soft)
            .child(div().flex().flex_col().gap(px(2.))
                .child(label("清空运行历史", 11., p.danger))
                .child(label("删除本机加密历史库内全部请求/用例记录", 9.5, p.ink_soft)))
            .child(div().ml_auto().child(danger_button(cx, "danger-clear-history", "清空", || Intent::OpenModal("confirm-danger-clear-history".into())))))
        .child(div().flex().items_center().gap(px(8.)).px(px(10.)).py(px(8.)).rounded(px(7.))
            .border_1().border_color(p.danger).bg(p.danger_soft)
            .child(div().flex().flex_col().gap(px(2.))
                .child(label("清空 Cookie 罐", 11., p.danger))
                .child(label("删除 reqora-core CookieStore 中全部会话 Cookie", 9.5, p.ink_soft)))
            .child(div().ml_auto().child(danger_button(cx, "danger-clear-cookies", "清空", || Intent::OpenModal("confirm-danger-clear-cookies".into())))))
        .child(div().flex().items_center().gap(px(8.)).px(px(10.)).py(px(8.)).rounded(px(7.))
            .border_1().border_color(p.danger).bg(p.danger_soft)
            .child(div().flex().flex_col().gap(px(2.))
                .child(label("永久清空回收站", 11., p.danger))
                .child(label("回收站条目将无法还原", 9.5, p.ink_soft)))
            .child(div().ml_auto().child(danger_button(cx, "danger-purge-trash", "清空", || Intent::OpenModal("confirm-danger-purge-trash".into())))))
        .child(label("导出、环境与错误日志均做脱敏处理；私密变量永不进入导出与日志。", 10., p.ink_faint))
}

#[allow(dead_code)]
fn _keep(cx: &Cx<'_>) -> Div {
    let _ = clickable_many(cx, div(), std::vec::Vec::new);
    let _ = button(cx, "noop", "", || Intent::CloseModal);
    div()
}
