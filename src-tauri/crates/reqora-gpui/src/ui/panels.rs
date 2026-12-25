//! Page-level views: sidebar variants, detail pages, modals and console.
//! Reuses the exact Web design tokens from `theme::palette`.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::prelude::*;
use gpui_kit::{Div, div, px, rgb};

use crate::state::{DetailTab, Intent, SideView};
use crate::theme::{ThemeMode, method_color, palette};

use super::{Cx, action_chip, label, on_intent};

pub fn format_bytes(size: u64) -> String {
    if size < 1024 { format!("{size} B") }
    else if size < 1024 * 1024 { format!("{:.1} KB", size as f64 / 1024.0) }
    else { format!("{:.1} MB", size as f64 / (1024.0 * 1024.0)) }
}

fn empty_state(title: &str, hint: &str, mode: ThemeMode) -> Div {
    let p = palette(mode);
    div().flex_1().flex().flex_col().items_center().justify_center().gap(px(6.))
        .child(label(title, 13., p.ink_soft))
        .child(label(hint, 11., p.ink_faint))
}

fn section_head(title: &str, mode: ThemeMode) -> Div {
    let p = palette(mode);
    div().px(px(12.)).pt(px(10.)).pb(px(5.))
        .child(label(title, 10., p.ink_faint))
}

/// Tab-specific sidebar content (cases / scenarios / docs / models / history).
pub fn sidebar_content(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let snap = &cx.snap.snapshot;
    match cx.view {
        SideView::Apis => div(),
        SideView::Cases => {
            let cases = snap.get("cases").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let mut body = div().flex_1().min_h(px(0.)).px(px(6.));
            for item in &cases {
                let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("未命名用例");
                let group = item.get("group").and_then(|v| v.as_str()).unwrap_or("");
                body = body.child(
                    div().px(px(8.)).py(px(6.)).rounded(px(6.))
                        .child(label(name, 11.5, p.ink_soft))
                        .child(label(group, 10., p.ink_faint)),
                );
            }
            if cases.is_empty() { body = body.child(empty_state("暂无用例", "在接口调试页保存响应示例或新建用例", cx.mode)); }
            div().child(section_head("用例列表", cx.mode)).child(body)
        }
        SideView::Scenarios => {
            let items = snap.get("scenarios").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let mut body = div().flex_1().min_h(px(0.)).px(px(6.));
            for item in &items {
                let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("未命名场景");
                body = body.child(div().px(px(8.)).py(px(6.)).rounded(px(6.)).child(label(name, 11.5, p.ink_soft)));
            }
            if items.is_empty() { body = body.child(empty_state("暂无场景", "创建跨接口编排场景", cx.mode)); }
            div().child(section_head("测试场景", cx.mode)).child(body)
        }
        SideView::Models => {
            let items = snap.get("dataModels").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let mut body = div().flex_1().min_h(px(0.)).px(px(6.));
            for item in &items {
                let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("数据模型");
                body = body.child(div().px(px(8.)).py(px(6.)).rounded(px(6.)).child(label(name, 11.5, p.ink_soft)));
            }
            if items.is_empty() { body = body.child(empty_state("暂无模型", "定义 JSON Schema 复用数据结构", cx.mode)); }
            div().child(section_head("数据模型", cx.mode)).child(body)
        }
        SideView::Docs => {
            let pages = snap.get("docPages").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let mut body = div().flex_1().min_h(px(0.)).px(px(6.));
            for item in &pages {
                let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("文档章节");
                body = body.child(div().px(px(8.)).py(px(6.)).rounded(px(6.)).child(label(title, 11.5, p.ink_soft)));
            }
            if pages.is_empty() { body = body.child(empty_state("暂无公共文档", "添加鉴权 / 流程 / 错误码章节", cx.mode)); }
            div().child(section_head("公共文档", cx.mode)).child(body)
        }
        SideView::History => {
            let mut body = div().flex_1().min_h(px(0.)).px(px(6.));
            body = body.child(
                action_chip(cx, "history-clear", "清空历史", || crate::state::Intent::LoadHistory),
            );
            body = body.child(empty_state("执行历史", "发送接口请求后在此查看加密运行记录", cx.mode));
            div().child(section_head("运行历史", cx.mode)).child(body)
        }
    }
}

/// Non-debug detail pages: docs / edit / history / revisions / benchmark / cases / mock.
pub fn detail_content(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let snap = &cx.snap.snapshot;
    match cx.detail_tab {
        DetailTab::Debug | DetailTab::Edit => div(),
        DetailTab::Docs => {
            let mut body = div().flex_1().min_h(px(0.)).p(px(16.));
            let items = snap.get("collections").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            for col in items {
                let name = col.get("name").and_then(|v| v.as_str()).unwrap_or("集合");
                body = body.child(label(name, 13., p.ink));
                if let Some(reqs) = col.get("items").and_then(|v| v.as_array()) {
                    for req in reqs {
                        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("GET");
                        let rname = req.get("name").and_then(|v| v.as_str()).unwrap_or("未命名请求");
                        let url = req.get("url").and_then(|v| v.as_str()).unwrap_or("");
                        body = body.child(
                            div().mt(px(6.)).p(px(10.)).rounded(px(7.))
                                .border_1().border_color(p.border).bg(p.surface)
                                .child(label(format!("{method}  {rname}"), 11.5, method_color(method, cx.mode)))
                                .child(label(url, 10.5, p.ink_faint)),
                        );
                    }
                }
            }
            body
        }
        DetailTab::History => empty_state("运行历史", "按接口筛选并查看请求、响应与耗时", cx.mode),
        DetailTab::Revisions => empty_state("修订历史", "每次保存接口时自动留存旧版本", cx.mode),
        DetailTab::Benchmark => empty_state("压测", "配置并发数与持续时间，统计延迟分布", cx.mode),
        DetailTab::Cases => empty_state("接口用例", "为当前接口创建期望状态与断言", cx.mode),
        DetailTab::Mock => empty_state("Mock 服务", "启动本地 Mock 并按规则返回响应", cx.mode),
    }
}

/// Modal overlay: Search / Environment / Settings / Import-Export / About etc.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modal {
    None,
    Search,
    Environment,
    Settings,
    ImportExport,
    About,
    Trash,
    Mcp,
    Grpc,
    ErrorLog,
}

impl Modal {
    pub fn title(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Search => "全局搜索",
            Self::Environment => "环境变量",
            Self::Settings => "设置中心",
            Self::ImportExport => "导入 / 导出",
            Self::About => "关于 Reqora",
            Self::Trash => "回收站",
            Self::Mcp => "MCP 服务",
            Self::Grpc => "gRPC 调试",
            Self::ErrorLog => "错误日志",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Search => "搜索集合、接口、用例与文档",
            Self::Environment => "管理变量与私密标记（私密值绝不离开本机）",
            Self::Settings => "超时、TLS、代理、主题与存储上限",
            Self::ImportExport => "Postman / OpenAPI / HAR / cURL / Bruno 等格式",
            Self::About => "本地优先、多协议 API 工作台（GPUI 原生桌面端）",
            Self::Trash => "还原或永久删除已移除的实体",
            Self::Mcp => "配置并调用 Model Context Protocol 服务",
            Self::Grpc => "编译 .proto 并调用 gRPC 方法",
            Self::ErrorLog => "本地诊断日志（外发前自动脱敏）",
        }
    }
}

pub fn modal_overlay(cx: &Cx<'_>) -> Div {
    let modal = match cx.snap.modal.as_str() {
        "search" => Modal::Search,
        "environment" => Modal::Environment,
        "settings" => Modal::Settings,
        "import-export" => Modal::ImportExport,
        "about" => Modal::About,
        "trash" => Modal::Trash,
        "mcp" => Modal::Mcp,
        "grpc" => Modal::Grpc,
        "error-log" => Modal::ErrorLog,
        _ => return div(),
    };
    let p = palette(cx.mode);
    let close = on_intent(cx, || Intent::CloseModal);
    let mut btn = Button::new("modal-close").label("关闭").secondary();
    if let Some(h) = close { btn = btn.on_click(move |_, _, _| h()); }
    div().absolute().inset_0().flex().items_center().justify_center()
        .bg(rgb(0x00000000))
        .child(
            div().w(px(460.)).rounded(px(10.))
                .border_1().border_color(p.border).bg(p.surface)
                .p(px(18.)).flex().flex_col().gap(px(10.))
                .child(label(modal.title(), 14., p.ink))
                .child(label(modal.hint(), 11., p.ink_soft))
                .child(div().h(px(1.)).bg(p.border))
                .child(super::editor_tab_body_for_modal(modal, cx))
                .child(div().mt_auto().flex().justify_end().child(btn)),
        )
}

/// Live response status/bytes/time summary strip, matching Web response header.
pub fn response_summary(response: &Option<serde_json::Value>, mode: ThemeMode) -> Div {
    let p = palette(mode);
    let Some(resp) = response else {
        return div().child(label("尚未发送", 10.5, p.ink_faint));
    };
    let status = resp.get("status").and_then(|v| v.as_u64()).unwrap_or(0);
    let time = resp.get("timeMs").and_then(|v| v.as_u64()).unwrap_or(0);
    let size = resp.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
    let ok = (200..300).contains(&status);
    div().flex().items_center().gap(px(8.))
        .child(
            div().px(px(7.)).py(px(2.)).rounded(px(5.))
                .bg(if ok { p.ok_soft } else { p.danger_soft })
                .child(label(status.to_string(), 10.5, if ok { p.ok } else { p.danger })),
        )
        .child(label(format!("{time} ms"), 10.5, p.ink_soft))
        .child(label(format_bytes(size), 10.5, p.ink_faint))
}
