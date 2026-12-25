//! Page-level views: sidebar variants, detail pages, modals and console.
//! Reuses the exact Web design tokens from `theme::palette`.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::*;
use gpui_kit::{Div, div, px};
use serde_json::{Value, json};

use crate::state::{DetailTab, Intent, SideView};
use crate::theme::{ThemeMode, method_color, palette};

use super::{Cx, action_chip, apply_click, label, on_intent};

pub fn format_bytes(size: u64) -> String {
    if size < 1024 { format!("{size} B") }
    else if size < 1024 * 1024 { format!("{:.1} KB", size as f64 / 1024.0) }
    else { format!("{:.1} MB", size as f64 / (1024.0 * 1024.0)) }
}

pub fn empty_state(title: &str, hint: &str, mode: ThemeMode) -> Div {
    let p = palette(mode);
    div().flex_1().flex().flex_col().items_center().justify_center().gap(px(6.))
        .child(label(title, 13., p.ink_soft))
        .child(label(hint, 11., p.ink_faint))
}

fn section_head(title: &str, mode: ThemeMode) -> Div {
    let p = palette(mode);
    div().px(px(12.)).pt(px(10.)).pb(px(5.)).child(label(title, 10., p.ink_faint))
}

fn clickable(cx: &Cx<'_>, element: Div, make: impl Fn() -> Intent + Send + Sync + 'static) -> Div {
    apply_click(super::hoverable(element, &palette(cx.mode)), on_intent(cx, make))
}

fn dialog_input(cx: &Cx<'_>, id: &str, key: &str, placeholder: &str) -> Div {
    let p = palette(cx.mode);
    div().flex().flex_col().gap(px(3.))
        .child(label(key, 10.5, p.ink_soft))
        .child(cx.inputs.get(id).map(|state| {
            div().h(px(30.)).px(px(7.)).rounded(px(6.))
                .border_1().border_color(p.border).bg(p.surface_muted)
                .child(Input::new(state).id(key.to_string()).h(px(26.)).flex_1())
        }).unwrap_or_else(|| div().h(px(30.)).px(px(7.)).rounded(px(6.))
            .border_1().border_color(p.border).bg(p.surface_muted)
            .child(label(placeholder, 10.5, p.ink_faint))))
}

fn form_field(cx: &Cx<'_>, id: &str, placeholder: &str) -> Div {
    let p = palette(cx.mode);
    cx.form_edits.get(id).map(|state| {
        div().h(px(30.)).px(px(6.)).flex().items_center()
            .rounded(px(6.)).border_1().border_color(p.border).bg(p.surface_muted)
            .child(Input::new(state).id(placeholder.to_string()).h(px(26.)).flex_1())
    }).unwrap_or_else(|| div().h(px(30.)).child(label(placeholder, 10.5, p.ink_faint)))
}

fn result_box(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let Some(value) = &cx.snap.protocol_result else { return div() };
    let text = serde_json::to_string_pretty(value).unwrap_or_default();
    div().max_h(px(130.)).overflow_hidden().p(px(8.)).rounded(px(6.))
        .border_1().border_color(p.border).bg(p.code_bg)
        .child(label(text.chars().take(600).collect::<String>(), 10., p.code_ink))
}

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
                body = body.child(clickable(cx, div().px(px(8.)).py(px(6.)).rounded(px(6.))
                    .child(label(name, 11.5, p.ink_soft)), || Intent::SetDetailTab(DetailTab::Cases)));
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
            let mut body = div().flex_1().min_h(px(0.)).px(px(6.));
            body = body.child(clickable(cx,
                div().px(px(8.)).py(px(6.)).rounded(px(6.)).flex().items_center().gap(px(8.))
                    .child(label("◫", 11., p.brand[5])).child(label("公共文档总览", 11.5, p.ink)),
                || Intent::OpenModal("docs-site".into())));
            body = body.child(clickable(cx,
                div().px(px(8.)).py(px(6.)).rounded(px(6.)).flex().items_center().gap(px(8.))
                    .child(label("⌘", 11., p.brand[5])).child(label("代码模板", 11.5, p.ink)),
                || Intent::OpenModal("code-template".into())));
            div().child(section_head("公共文档", cx.mode)).child(body)
        }
        SideView::History => {
            let mut body = div().flex_1().min_h(px(0.)).px(px(6.));
            body = body.child(action_chip(cx, "history-clear", "清空历史", || Intent::ClearHistory));
            body = body.child(empty_state("执行历史", "发送接口请求后在此查看加密运行记录", cx.mode));
            div().child(section_head("运行历史", cx.mode)).child(body)
        }
    }
}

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
        DetailTab::History => div().flex_1().flex().flex_col().p(px(14.)).gap(px(6.))
            .child(action_chip(cx, "history-clear-detail", "清空历史", || Intent::ClearHistory))
            .child(empty_state("运行历史", "请求与响应记录由本机加密历史库托管", cx.mode)),
        DetailTab::Revisions => empty_state("修订历史", "每次保存接口时自动留存旧版本", cx.mode),
        DetailTab::Benchmark => {
            let mut col = div().flex_1().flex().flex_col().p(px(14.)).gap(px(8.))
                .child(label("压测配置", 12., p.ink));
            if let Some(result) = &cx.snap.bench_result {
                col = col.child(label(result.to_string(), 10.5, p.code_ink));
            }
            col.child(empty_state("压测", "并发执行由 reqora-core bench 服务提供，GPUI 侧为只读配置", cx.mode))
        }
        DetailTab::Cases => empty_state("接口用例", "为当前接口创建期望状态与断言", cx.mode),
        DetailTab::Mock => div().flex_1().flex().flex_col().p(px(14.)).gap(px(8.))
            .child(dialog_input(cx, "modal.mock.port", "本地端口", "3000"))
            .child(div().flex().gap(px(6.))
                .child(action_chip(cx, "mock-start", "启动 Mock", {
                    let port = cx.snap.modal_fields.get("modal.mock.port").cloned().unwrap_or_else(|| "3000".into());
                    move || Intent::InvokeProtocol("mock-start".into(), json!({ "port": port.parse::<u16>().unwrap_or(3000), "rules": [] }))
                }))
                .child(action_chip(cx, "mock-stop", "停止 Mock", || Intent::InvokeProtocol("mock-stop".into(), json!({})))))
            .child(result_box(cx)),
    }
}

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
    BulkEdit,
    ConflictMerge,
    CodeTemplate,
    DocsSite,
    CloudPull,
    Org,
    SyncMode,
    UpdateChecker,
    Confirm,
}

impl Modal {
    pub fn from_key(key: &str) -> Self {
        match key {
            "search" => Self::Search,
            "environment" => Self::Environment,
            "settings" => Self::Settings,
            "import-export" => Self::ImportExport,
            "about" => Self::About,
            "trash" => Self::Trash,
            "mcp" => Self::Mcp,
            "grpc" => Self::Grpc,
            "error-log" => Self::ErrorLog,
            "bulk-edit" => Self::BulkEdit,
            "conflict-merge" => Self::ConflictMerge,
            "code-template" => Self::CodeTemplate,
            "docs-site" => Self::DocsSite,
            "cloud-pull" => Self::CloudPull,
            "org" => Self::Org,
            "sync-mode" => Self::SyncMode,
            "update-checker" => Self::UpdateChecker,
            "confirm" => Self::Confirm,
            _ => Self::None,
        }
    }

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
            Self::BulkEdit => "批量编辑",
            Self::ConflictMerge => "冲突合并",
            Self::CodeTemplate => "代码模板",
            Self::DocsSite => "文档站点分享",
            Self::CloudPull => "云端拉取",
            Self::Org => "组织设置",
            Self::SyncMode => "同步模式",
            Self::UpdateChecker => "更新检查",
            Self::Confirm => "确认操作",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Search => "搜索集合、接口、用例与文档",
            Self::Environment => "管理变量与私密标记（私密值绝不离开本机）",
            Self::Settings => "超时、TLS、代理、主题与存储上限",
            Self::ImportExport => "Postman / OpenAPI / HAR / cURL 等格式",
            Self::About => "本地优先、多协议 API 工作台（GPUI 原生桌面端）",
            Self::Trash => "还原或永久删除已移除的实体",
            Self::Mcp => "配置并调用 Model Context Protocol 服务",
            Self::Grpc => "反射或调用 gRPC 方法",
            Self::ErrorLog => "本地诊断日志（外发前自动脱敏）",
            Self::BulkEdit => "按选择批量修改接口方法与标签",
            Self::ConflictMerge => "外部写入导致版本冲突时的合并策略",
            Self::CodeTemplate => "插入常用鉴权、请求体与脚本片段",
            Self::DocsSite => "生成并预览只读 API 文档站点",
            Self::CloudPull => "从受控远端拉取工作区快照",
            Self::Org => "组织与成员权限视图",
            Self::SyncMode => "配置 Git / 本地同步模式",
            Self::UpdateChecker => "校验更新签名与版本清单",
            Self::Confirm => "确认不可逆操作",
        }
    }
}

pub fn modal_body(cx: &Cx<'_>, modal: Modal) -> Div {
    let p = palette(cx.mode);
    let f = |key: &str| cx.snap.modal_fields.get(key).cloned().unwrap_or_default();
    match modal {
        Modal::None => div(),
        Modal::Search => {
            let q = f("modal.search");
            let mut list = div().flex_1().min_h(px(0.)).flex().flex_col().gap(px(4.));
            if let Some(cols) = cx.snap.snapshot.get("collections").and_then(|v| v.as_array()) {
                for col in cols {
                    for item in col.get("items").and_then(|v| v.as_array()).cloned().unwrap_or_default() {
                        let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
                        let method = item.get("method").and_then(|v| v.as_str()).unwrap_or("GET");
                        if !q.is_empty() && !name.to_lowercase().contains(&q.to_lowercase()) && !method.to_lowercase().contains(&q.to_lowercase()) { continue; }
                        let id = item.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        list = list.child(clickable(cx,
                            div().flex().gap(px(8.)).px(px(8.)).py(px(6.)).rounded(px(6.)).bg(p.surface_muted)
                                .child(label(method, 10.5, method_color(method, cx.mode)))
                                .child(label(name, 11.5, p.ink)),
                            move || Intent::SelectRequest(id.clone())));
                    }
                }
            }
            div().flex_1().min_h(px(0.)).flex().flex_col().gap(px(8.))
                .child(dialog_input(cx, "modal.search", "关键字", "搜索集合、接口、用例"))
                .child(list)
        }
        Modal::Environment => {
            let mut col = div().flex_1().min_h(px(0.)).flex().flex_col().gap(px(6.));
            let envs = cx.snap.snapshot.get("environments").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            for env in &envs {
                let name = env.get("name").and_then(|v| v.as_str()).unwrap_or("环境");
                let active = cx.snap.snapshot.get("activeEnvironmentId").and_then(|v| v.as_str())
                    .map(|id| env.get("id").and_then(Value::as_str) == Some(id)).unwrap_or(false);
                let id = env.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                col = col.child(clickable(cx,
                    div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(6.)).rounded(px(6.))
                        .bg(if active { p.brand[0] } else { p.surface_muted })
                        .child(label(if active { "●" } else { "○" }, 10., p.brand[5]))
                        .child(label(name, 11.5, p.ink)),
                    move || Intent::ChangeEnvironment(id.clone())));
                if active {
                    for var in env.get("variables").and_then(Value::as_array).cloned().unwrap_or_default() {
                        let key = var.get("key").and_then(Value::as_str).unwrap_or("").to_string();
                        let val = var.get("value").and_then(Value::as_str).unwrap_or("");
                        let secret = var.get("secret").and_then(Value::as_bool).unwrap_or(false);
                        let display = if secret { "••••••••".to_string() } else { val.to_string() };
                        let dk = key.clone();
                        col = col.child(div().flex().items_center().gap(px(8.)).pl(px(22.)).py(px(3.))
                            .child(div().w(px(110.)).child(label(&key, 11., p.ink_soft)))
                            .child(div().flex_1().child(label(display, 11., p.ink)))
                            .child(super::hoverable(apply_click(
                                div().w(px(20.)).child(label("×", 12., p.ink_faint)),
                                on_intent(cx, move || Intent::DeleteEnvVariable(dk.clone())),
                            ), &p)));
                    }
                    col = col.child(div().flex().items_center().gap(px(6.)).pl(px(22.)).py(px(5.))
                        .child(form_field(cx, "field.env.key", "变量名"))
                        .child(form_field(cx, "field.env.value", "变量值"))
                        .child(action_chip(cx, "env-add-var", "添加", {
                            let key = f("__env_key"); let value = f("__env_value");
                            move || Intent::AddEnvVariable(key.clone(), value.clone())
                        })));
                }
            }
            if envs.is_empty() { col = col.child(empty_state("暂无环境", "添加变量名与值即可创建本地环境", cx.mode)); }
            col.child(label("私密变量由本机保险库加密，不进入导出和日志", 10., p.ink_faint))
        }
        Modal::Settings => {
            let settings = cx.snap.snapshot.get("settings").cloned().unwrap_or(json!({}));
            let timeout = settings.get("timeoutSecs").and_then(Value::as_u64).unwrap_or(30);
            let verify = settings.get("verifyTls").and_then(Value::as_bool).unwrap_or(true);
            div().flex_1().flex().flex_col().gap(px(8.))
                .child(label(format!("请求超时: {timeout}s"), 11.5, p.ink))
                .child(action_chip(cx, "settings-timeout", "超时 +5s", || Intent::UpdateSettings("timeoutSecs".into(), "5".into())))
                .child(label(format!("TLS 校验: {}", if verify { "开启" } else { "关闭" }), 11.5, p.ink))
                .child(action_chip(cx, "settings-tls", if verify { "关闭校验（仅调试）" } else { "恢复校验" },
                    move || Intent::UpdateSettings("verifyTls".into(), (!verify).to_string())))
                .child(label(format!("当前主题: {}", cx.mode.as_str()), 11.5, p.ink))
                .child(action_chip(cx, "settings-theme", "切换亮/暗主题", || Intent::ToggleTheme))
                .child(label("更多全局配置由 reqora-core::config::Config 管理", 10., p.ink_faint))
        }
        Modal::ImportExport => div().flex_1().flex().flex_col().gap(px(8.))
            .child(dialog_input(cx, "modal.import", "导入文本", "粘贴 Postman / OpenAPI JSON 或 cURL 命令"))
            .child(div().flex().gap(px(6.))
                .child(action_chip(cx, "import-curl", "导入 cURL", {
                    let text = f("modal.import");
                    move || Intent::ImportText("curl".into(), text.clone())
                }))
                .child(action_chip(cx, "import-json", "导入 JSON", {
                    let text = f("modal.import");
                    move || Intent::ImportText("json".into(), text.clone())
                }))
                .child(action_chip(cx, "export-json", "导出工作区 JSON", || Intent::ExportSnapshot)))
            .child(div().flex_1().min_h(px(0.)).p(px(8.)).rounded(px(6.))
                .border_1().border_color(p.border).bg(p.code_bg)
                .child(label(cx.snap.export_text.chars().take(500).collect::<String>(), 10., p.code_ink))),
        Modal::About => div().flex_1().flex().flex_col().gap(px(8.))
            .child(label("Reqora GPUI 原生桌面端", 13., p.ink))
            .child(label("本地优先 · reqora-core 唯一请求引擎 · 保险库加密存储", 11., p.ink_soft))
            .child(label("设计令牌与 Web 版 src/index.css 保持同步", 10.5, p.ink_faint)),
        Modal::Trash => {
            let mut col = div().flex_1().flex().flex_col().gap(px(5.));
            let trash = cx.snap.snapshot.get("trash").and_then(Value::as_array).cloned().unwrap_or_default();
            for item in &trash {
                let name = item.get("name").and_then(Value::as_str).unwrap_or("已删除项");
                let id = item.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                let rid = id.clone();
                let did = id.clone();
                col = col.child(div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(5.)).rounded(px(6.)).bg(p.surface_muted)
                    .child(div().flex_1().child(label(name, 11.5, p.ink)))
                    .child(action_chip(cx, format!("restore-{id}"), "还原", move || Intent::RestoreTrash(rid.clone())))
                    .child(action_chip(cx, format!("purge-{id}"), "删除", move || Intent::DeleteTrash(did.clone()))));
            }
            if trash.is_empty() { col = col.child(empty_state("回收站为空", "删除的接口会保留在此以便还原", cx.mode)); }
            col
        }
        Modal::Mcp => div().flex_1().flex().flex_col().gap(px(7.))
            .child(dialog_input(cx, "modal.mcp.name", "服务器名称", "local"))
            .child(dialog_input(cx, "modal.mcp.url", "HTTP URL", "http://127.0.0.1:3000/mcp"))
            .child(dialog_input(cx, "modal.mcp.command", "stdio 命令", "留空则使用 http"))
            .child(div().flex().gap(px(6.))
                .child(action_chip(cx, "mcp-connect", "连接", {
                    let url = f("modal.mcp.url"); let cmd = f("modal.mcp.command"); let name = f("modal.mcp.name");
                    move || Intent::InvokeProtocol("mcp-connect".into(), json!({
                        "name": name, "transport": if cmd.is_empty() { "http" } else { "stdio" },
                        "url": url, "command": cmd, "args": []
                    }))
                }))
                .child(dialog_input(cx, "modal.mcp.tool", "工具名", "tool-name"))
                .child(action_chip(cx, "mcp-call", "调用", {
                    let name = f("modal.mcp.name"); let tool = f("modal.mcp.tool"); let args = f("modal.mcp.args");
                    move || Intent::InvokeProtocol("mcp-call".into(), json!({ "name": name, "tool": tool, "arguments": serde_json::from_str::<Value>(&args).unwrap_or(json!({})) }))
                }))
                .child(action_chip(cx, "mcp-disconnect", "断开", {
                    let name = f("modal.mcp.name");
                    move || Intent::InvokeProtocol("mcp-disconnect".into(), json!({ "name": name }))
                })))
            .child(result_box(cx)),
        Modal::Grpc => div().flex_1().flex().flex_col().gap(px(7.))
            .child(dialog_input(cx, "modal.grpc.address", "地址 (host:port)", "127.0.0.1:50051"))
            .child(div().flex().gap(px(6.))
                .child(action_chip(cx, "grpc-reflect", "反射服务", {
                    let address = f("modal.grpc.address");
                    move || Intent::InvokeProtocol("grpc-reflect".into(), json!({ "address": address }))
                }))
                .child(dialog_input(cx, "modal.grpc.service", "服务名", "package.Service")))
            .child(dialog_input(cx, "modal.grpc.method", "方法名", "Method"))
            .child(dialog_input(cx, "modal.grpc.message", "proto3 JSON", "{}"))
            .child(action_chip(cx, "grpc-invoke", "调用", {
                let address = f("modal.grpc.address"); let service = f("modal.grpc.service");
                let method = f("modal.grpc.method"); let message = f("modal.grpc.message");
                move || Intent::InvokeProtocol("grpc-invoke".into(), json!({
                    "descriptorId": "", "address": address, "service": service, "method": method,
                    "messageJson": message, "headers": {}, "timeoutMs": 60000
                }))
            }))
            .child(result_box(cx)),
        Modal::ErrorLog => {
            let mut col = div().flex_1().flex().flex_col().gap(px(4.));
            for line in cx.snap.logs.iter().rev().take(20) { col = col.child(label(line.as_str(), 10.5, p.ink_soft)); }
            if cx.snap.logs.is_empty() { col = col.child(label("暂无日志", 10.5, p.ink_faint)); }
            col
        }
        Modal::BulkEdit | Modal::ConflictMerge | Modal::CodeTemplate | Modal::DocsSite
        | Modal::CloudPull | Modal::Org | Modal::SyncMode | Modal::UpdateChecker | Modal::Confirm => {
            let mut col = div().flex_1().flex().flex_col().gap(px(8.));
            match modal {
                Modal::BulkEdit => {
                    col = col.child(dialog_input(cx, "modal.bulk.method", "批量方法", "GET"));
                    let method = f("modal.bulk.method");
                    col = col.child(action_chip(cx, "bulk-apply", "应用到选中接口", move || Intent::BulkEdit(json!({ "ids": [], "method": method }))));
                }
                Modal::ConflictMerge => {
                    col = col.child(label("工作区版本冲突：选择保留本地或远端", 11., p.ink_soft))
                        .child(div().flex().gap(px(6.))
                            .child(action_chip(cx, "conflict-local", "保留本地", || Intent::ResolveConflict("local".into())))
                            .child(action_chip(cx, "conflict-remote", "采用远端", || Intent::ResolveConflict("remote".into()))));
                }
                Modal::CodeTemplate => {
                    col = col.child(div().flex().gap(px(6.))
                        .child(action_chip(cx, "tpl-auth", "Bearer 鉴权", || Intent::ApplyTemplate("auth-bearer".into())))
                        .child(action_chip(cx, "tpl-json", "JSON 请求体", || Intent::ApplyTemplate("json".into())))
                        .child(action_chip(cx, "tpl-health", "健康检查", || Intent::ApplyTemplate("health".into()))))
                        .child(label(f("templateResult"), 10.5, p.code_ink));
                }
                Modal::DocsSite => col = col.child(label("文档站点由 Web 静态生成器导出，GPUI 提供入口与预览状态", 10.5, p.ink_faint)),
                Modal::CloudPull => col = col.child(label("云端拉取需显式配置远端与签名校验，当前为离线只读视图", 10.5, p.ink_faint)),
                Modal::Org => col = col.child(label("组织成员与权限由服务端管理，当前显示本机项目", 10.5, p.ink_faint)),
                Modal::SyncMode => col = col.child(label("同步模式：本机 SQLite / Git 同步由 reqora-lib 托管", 10.5, p.ink_faint)),
                Modal::UpdateChecker => col = col.child(label("更新清单需 Ed25519 签名校验，当前未配置远端", 10.5, p.ink_faint)),
                Modal::Confirm => col = col.child(empty_state("确认操作", "点击关闭以取消", cx.mode)),
                _ => {}
            }
            col
        }
    }
}

pub fn modal_overlay(cx: &Cx<'_>) -> Div {
    let modal = Modal::from_key(&cx.snap.modal);
    if modal == Modal::None { return div(); }
    let p = palette(cx.mode);
    let close = on_intent(cx, || Intent::CloseModal);
    let mut btn = Button::new("modal-close").label("关闭").secondary();
    if let Some(h) = close { btn = btn.on_click(move |_, _, _| h()); }
    div().absolute().inset_0().flex().items_center().justify_center()
        .child(
            div().w(px(560.)).max_h(px(460.)).rounded(px(10.))
                .border_1().border_color(p.border).bg(p.surface)
                .p(px(18.)).flex().flex_col().gap(px(10.))
                .child(label(modal.title(), 14., p.ink))
                .child(label(modal.hint(), 11., p.ink_soft))
                .child(div().h(px(1.)).bg(p.border))
                .child(modal_body(cx, modal))
                .child(div().mt_auto().flex().justify_end().child(btn)),
        )
}

/// Protocol workbench panel: WS / TCP / MQTT / SOAP / gRPC / MCP.
/// Real operations delegate to `reqora-lib` / `reqora-core` where supported;
/// protocols without a Rust backend show an explicit degraded form.
pub fn protocol_panel(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let protocols = [("WS", "ws"), ("TCP", "tcp"), ("MQTT", "mqtt"), ("SOAP", "soap"), ("gRPC", "grpc"), ("MCP", "mcp")];
    let mut tabs = div().flex().gap(px(4.));
    for (label_text, key) in protocols {
        let active = cx.snap.modal_fields.get("protocol").map(String::as_str) == Some(key);
        tabs = tabs.child(clickable(cx,
            div().px(px(9.)).py(px(4.)).rounded(px(5.))
                .bg(if active { p.brand[0] } else { p.surface_muted })
                .child(label(label_text, 10.5, if active { p.brand[5] } else { p.ink_faint })),
            move || Intent::SetModalField("protocol".into(), key.into())));
    }
    let active = cx.snap.modal_fields.get("protocol").map(String::as_str).unwrap_or("tcp");
    let body = match active {
        "tcp" => div().flex_1().flex().flex_col().gap(px(6.))
            .child(dialog_input(cx, "modal.tcp.address", "地址", "127.0.0.1:9000"))
            .child(dialog_input(cx, "modal.tcp.payload", "发送内容", "PING"))
            .child(action_chip(cx, "tcp-send", "发送并读取", {
                let address = cx.snap.modal_fields.get("modal.tcp.address").cloned().unwrap_or_default();
                let payload = cx.snap.modal_fields.get("modal.tcp.payload").cloned().unwrap_or_default();
                move || Intent::InvokeProtocol("tcp".into(), json!({
                    "address": address, "encoding": "text", "payload": payload,
                    "newline": "none", "connectTimeoutMs": 3000, "readTimeoutMs": 1000
                }))
            })),
        "grpc" => div().flex_1().flex().flex_col().gap(px(6.))
            .child(label("gRPC 反射 / 调用", 11., p.ink_soft))
            .child(action_chip(cx, "protocol-grpc", "打开 gRPC 对话框", || Intent::OpenModal("grpc".into()))),
        "mcp" => div().flex_1().flex().flex_col().gap(px(6.))
            .child(label("MCP 连接与工具调用", 11., p.ink_soft))
            .child(action_chip(cx, "protocol-mcp", "打开 MCP 对话框", || Intent::OpenModal("mcp".into()))),
        "soap" => div().flex_1().flex().flex_col().gap(px(6.))
            .child(label("SOAP 请求可复用 HTTP 发送链（设置 SOAPAction 请求头与 XML 请求体）", 10.5, p.ink_faint))
            .child(action_chip(cx, "soap-edit", "打开 SOAP 请求编辑器", || Intent::SetDetailTab(DetailTab::Debug))),
        "ws" | "mqtt" => div().flex_1().flex().flex_col().gap(px(6.))
            .child(label("降级视图：持久会话的帧推送/订阅需桌面事件通道，GPUI 暂提供连接参数与状态编辑", 10.5, p.ink_faint))
            .child(dialog_input(cx, "modal.tcp.address", "服务端地址", "ws://127.0.0.1:8080")),
        _ => div(),
    };
    div().flex_1().min_h(px(0.)).flex().flex_col().gap(px(8.)).p(px(10.))
        .child(tabs).child(body).child(result_box(cx))
}

pub fn protocol_dock(cx: &Cx<'_>) -> Div {
    if cx.snap.modal_fields.get("protocolOpen").map(String::as_str) != Some("1") { return div(); }
    let p = palette(cx.mode);
    div().h(px(180.)).flex_shrink_0().border_t_1().border_color(p.border).bg(p.surface_muted)
        .child(protocol_panel(cx))
}
