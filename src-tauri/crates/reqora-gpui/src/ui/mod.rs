//! Native GPUI workbench. Views render only the published workspace snapshot
//! and emit `Intent`s; the serial workspace queue owns all state transitions.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::resizable::{h_resizable, resizable_panel, v_resizable};
use gpui_kit::prelude::*;
use gpui_kit::Focusable;
use gpui_kit::{Context, Div, MouseButton, Window, actions, div, px, rgb};
use serde_json::{Value, json};

use crate::state::{DetailTab, EditorTab, Intent, ResponseTab, SideView};
use crate::theme::{ThemeMode, palette};
use crate::workspace::WorkspaceSnapshot;

use self::widgets::ScrollExt;

pub mod detail;
pub mod editor;
pub mod modals;
pub mod protocols;
pub mod response;
pub mod settings;
pub mod side_pages;
pub mod sidebar;
pub mod widgets;

actions!(
    reqora_gpui,
    [
        SendAction,
        SaveAction,
        CancelAction,
        ConsoleAction,
        SearchAction,
        ThemeAction,
        NewTabAction,
        CloseTabAction,
        LangAction,
        ProtocolDockAction,
        SettingsAction
    ]
);

pub struct Cx<'a> {
    pub snap: &'a WorkspaceSnapshot,
    pub mode: ThemeMode,
    pub view: SideView,
    pub detail_tab: DetailTab,
    pub editor_tab: EditorTab,
    pub response_tab: ResponseTab,
    pub show_console: bool,
    pub stacked: bool,
    pub dispatch: Option<Arc<dyn Fn(Intent) + Send + Sync>>,
    pub inputs: &'a HashMap<String, gpui_kit::Entity<InputState>>,
    pub textareas: &'a HashMap<String, gpui_kit::Entity<TextareaState>>,
}

pub fn active_tab_frozen(snap: &WorkspaceSnapshot) -> bool {
    snap.active_tab.as_deref()
        .and_then(|id| snap.tabs.iter().find(|tab| tab.id == id))
        .map(|tab| tab.frozen)
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Input bindings and snapshot-driven input registry
// ---------------------------------------------------------------------------

#[derive(Clone)]
enum InputBinding {
    Url,
    DraftName,
    DraftPath(String),
    BodyContent,
    RowField { target: String, row_id: String, field: String },
    Modal(String),
    Search,
    Find,
    EnvVar { env_id: String, key: String, secret: bool },
    ModelField { id: String, field: String },
    DocField { id: String, field: String },
    Setting(String),
}

impl InputBinding {
    fn intent(&self, value: String) -> Intent {
        match self {
            Self::Url => Intent::SetUrl(value),
            Self::DraftName => Intent::SetDraftName(value),
            Self::DraftPath(path) => Intent::SetDraftField(path.clone(), value),
            Self::BodyContent => Intent::SetBodyContent(value),
            Self::RowField { target, row_id, field } => {
                Intent::SetRowField(target.clone(), row_id.clone(), field.clone(), value)
            }
            Self::Modal(key) => Intent::SetModalField(key.clone(), value),
            Self::Search => Intent::SetSearchQuery(value),
            Self::Find => Intent::SetFindQuery(value),
            Self::EnvVar { env_id, key, secret } => Intent::EnvOp(json!({
                "op": "update-var", "envId": env_id, "key": key, "value": value, "secret": secret,
            })),
            Self::ModelField { id, field } => {
                let mut payload = json!({ "op": "update", "id": id });
                payload[field] = json!(value);
                Intent::ModelOp(payload)
            }
            Self::DocField { id, field } => {
                let mut payload = json!({ "op": "update", "id": id });
                payload[field] = json!(value);
                Intent::DocOp(payload)
            }
            Self::Setting(key) => Intent::UpdateSettings(format!("set:{key}"), value),
        }
    }
}

#[derive(Clone)]
struct InputSpec {
    id: String,
    value: String,
    placeholder: String,
    multiline: bool,
    sync: bool,
    binding: InputBinding,
}

fn value_at<'a>(root: &'a Value, path: &str) -> &'a Value {
    let mut current = root;
    for part in path.split('.') {
        match current.get(part) {
            Some(next) => current = next,
            None => return &Value::Null,
        }
    }
    current
}

fn string_at(root: &Value, path: &str) -> String {
    match value_at(root, path) {
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(num) => num.to_string(),
        _ => String::new(),
    }
}

fn placeholder_for(id: &str) -> String {
    if id == "url" { return "输入请求 URL（支持 {{变量}} 补全）".into(); }
    if id == "draft.name" { return "请求名称".into(); }
    if id == "draft.timeoutSecs" { return "30".into(); }
    if id == "draft.proxyUrl" { return "代理地址（留空不使用代理）".into(); }
    if id == "search.input" { return "搜索接口 / 用例 / 场景 / 文档…".into(); }
    if id == "find" { return "查找响应内容…".into(); }
    if id == "body.binaryPath" { return "/path/to/file.bin".into(); }
    if id == "soap.action" { return "urn:example:Action".into(); }
    if id == "model.schema" { return "{\n  \"type\": \"object\"\n}".into(); }
    if id == "doc.body" { return "# 文档标题".into(); }
    if id == "auth.token" { return "{{token}}".into(); }
    if id == "auth.key" { return "X-API-Key".into(); }
    if id == "auth.value" { return "{{apiKey}}".into(); }
    if id == "auth.username" { return "username".into(); }
    if id == "auth.password" { return "password".into(); }
    if id == "auth.tokenUrl" { return "https://{{host}}/oauth/token".into(); }
    if id == "auth.clientId" { return "client-id".into(); }
    if id == "auth.clientSecret" { return "{{clientSecret}}".into(); }
    if id == "auth.scope" { return "read write".into(); }
    if id == "draft.mqtt.host" { return "broker.example.com".into(); }
    if id == "draft.mqtt.port" { return "端口".into(); }
    if id == "draft.mqtt.clientId" { return "client-id".into(); }
    if id == "draft.mqtt.username" { return "用户名".into(); }
    if id == "draft.mqtt.password" { return "密码（不落日志）".into(); }
    if id == "draft.mqtt.topic" { return "主题 topic".into(); }
    if id == "draft.mqtt.qos" { return "QoS 0-2".into(); }
    if let Some(rest) = id.strip_prefix("modal:") {
        return match rest {
            "bench.total" => "10",
            "bench.concurrency" => "2",
            "mock.port" => "监听端口",
            "proto.tcp.timeoutMs" => "5000",
            _ => "",
        }.to_string();
    }
    if let Some(rest) = id.strip_prefix("setting:") {
        return match rest {
            "timeoutSecs" => "30",
            "maxResponseBytes" => "10485760",
            "maxRequestBodyBytes" => "20971520",
            "inlineBodyBytes" => "262144",
            "maxBodySpoolBytes" => "268435456",
            "maxWorkspaceBytes" => "8388608",
            "scriptTimeoutMs" => "2000",
            "aiBaseUrl" => "OpenAI 兼容端点",
            "aiApiKey" => "sk-…",
            "aiModel" => "模型名称",
            "proxyUrl" => "代理地址",
            "dbUrl" => "postgres://user@host/db",
            "autoSyncMinutes" => "0",
            _ => "",
        }.to_string();
    }
    String::new()
}

const MODAL_INPUT_KEYS: &[(&str, &str)] = &[
    ("env.newName", ""), ("env.renameName", ""), ("env.var.key", ""), ("env.var.value", ""),
    ("env.import.text", ""), ("import.text", ""), ("curl.text", ""), ("bulk.text", ""),
    ("collection.create.name", ""), ("collection.rename.id", ""), ("collection.rename.name", ""),
    ("collection.delete.id", ""), ("collection.delete.name", ""),
    ("collection.ctx.id", ""), ("collection.ctx.name", ""),
    ("collection.auth.id", ""), ("collection.auth.type", ""), ("collection.auth.token", ""),
    ("collection.auth.username", ""), ("collection.auth.password", ""),
    ("collection.auth.key", ""), ("collection.auth.value", ""),
    ("request.createCollectionId", ""), ("request.create.name", ""),
    ("request.ctx.id", ""), ("request.ctx.name", ""), ("request.ctx.collectionId", ""),
    ("request.move.collectionId", ""), ("request.rename.name", ""),
    ("case.delete.id", ""), ("case.delete.name", ""),
    ("case.create.requestId", ""), ("case.create.name", ""), ("case.create.group", ""),
    ("case.create.expected", ""), ("case.create.desc", ""),
    ("case.edit.id", ""), ("case.edit.name", ""), ("case.edit.group", ""),
    ("case.edit.expected", ""), ("case.edit.desc", ""),
    ("scenario.create.name", ""), ("scenario.create.desc", ""),
    ("scenario.edit.id", ""), ("scenario.edit.name", ""), ("scenario.edit.desc", ""),
    ("step.scenarioId", ""), ("step.id", ""), ("step.name", ""), ("step.kind", ""),
    ("step.caseId", ""), ("step.waitMs", ""), ("step.dbUrl", ""), ("step.dbSql", ""),
    ("step.url", ""), ("step.method", ""),
    ("extract.scenarioId", ""), ("extract.stepId", ""), ("extract.var", ""),
    ("extract.source", ""), ("extract.path", ""),
    ("suite.create.name", ""), ("suite.create.desc", ""),
    ("suite.edit.id", ""), ("suite.edit.name", ""), ("suite.edit.desc", ""), ("suite.delete.id", ""),
    ("model.gen.id", ""), ("model.gen.name", ""), ("model.gen.sample", ""), ("model.delete.id", ""),
    ("model.gen.description", ""), ("model.gen.schema", ""),
    ("doc.create.title", ""), ("doc.create.slug", ""), ("doc.create.group", ""),
    ("doc.create.body", ""), ("doc.delete.id", ""),
    ("revision.diff.id", ""), ("revision.restore.id", ""),
    ("mock.rule.id", ""), ("mock.rule.method", ""), ("mock.rule.path", ""), ("mock.rule.status", ""),
    ("mock.rule.contentType", ""), ("mock.rule.body", ""), ("mock.rule.delayMs", ""),
    ("mock.rule.description", ""), ("mock.rule.smart", ""),
    ("ai.prompt", ""), ("project.newName", ""), ("project.renameName", ""),
    ("bench.total", "10"), ("bench.concurrency", "2"), ("mock.port", ""), ("bulk.method", ""),
    ("proto.ws.message", ""), ("proto.mqtt.payload", ""),
    ("proto.tcp.address", ""), ("proto.tcp.timeoutMs", "5000"), ("proto.tcp.newline", "1"),
    ("proto.tcp.payload", ""),
    ("grpc.address", ""), ("grpc.service", ""), ("grpc.method", ""), ("grpc.message", ""),
    ("mcp.name", "local"), ("mcp.url", ""), ("mcp.command", ""), ("mcp.tool", ""), ("mcp.args", "{}"),
    ("confirmTab", ""),
];

const SETTING_INPUT_KEYS: &[&str] = &[
    "timeoutSecs", "proxyUrl", "maxResponseBytes", "maxRequestBodyBytes", "inlineBodyBytes",
    "maxBodySpoolBytes", "maxWorkspaceBytes", "scriptTimeoutMs", "aiBaseUrl", "aiApiKey",
    "aiModel", "dbUrl", "historyStore", "autoSyncMinutes",
];

const ROW_INPUT_TARGETS: &[(&str, &str, &str)] = &[
    ("headers", "headers", "headers"),
    ("query", "query", "query"),
    ("body", "body.items", "body"),
    ("assertions", "assertions", "assertions"),
];

fn collect_input_specs(snap: &WorkspaceSnapshot) -> Vec<InputSpec> {
    let mut specs: Vec<InputSpec> = Vec::new();
    let mut push = |id: String, value: String, multiline: bool, sync: bool, binding: InputBinding| {
        specs.push(InputSpec { placeholder: placeholder_for(&id), id, value, multiline, sync, binding });
    };
    let draft = &snap.draft;

    push("url".into(), string_at(draft, "url"), false, true, InputBinding::Url);
    push("draft.name".into(), string_at(draft, "name"), false, true, InputBinding::DraftName);
    for (id, path, multiline) in [
        ("body.content", "body.content", true),
        ("body.query", "body.query", true),
        ("body.variables", "body.variables", true),
        ("body.binaryPath", "body.binaryPath", false),
    ] {
        let binding = if id == "body.content" {
            InputBinding::BodyContent
        } else {
            InputBinding::DraftPath(path.to_string())
        };
        push(id.into(), string_at(draft, path), multiline, true, binding);
    }
    for (id, path, multiline) in [
        ("draft.preScript", "preScript", true),
        ("draft.postScript", "postScript", true),
        ("draft.timeoutSecs", "timeoutSecs", false),
        ("draft.proxyUrl", "proxyUrl", false),
        ("draft.mqtt.host", "mqtt.host", false),
        ("draft.mqtt.port", "mqtt.port", false),
        ("draft.mqtt.clientId", "mqtt.clientId", false),
        ("draft.mqtt.username", "mqtt.username", false),
        ("draft.mqtt.password", "mqtt.password", false),
        ("draft.mqtt.topic", "mqtt.topic", false),
        ("draft.mqtt.qos", "mqtt.qos", false),
    ] {
        push(id.into(), string_at(draft, path), multiline, true, InputBinding::DraftPath(path.into()));
    }
    for (id, path) in [("soap.action", "soap.soapAction"), ("soap.envelope", "soap.envelope")] {
        push(id.into(), string_at(draft, path), id == "soap.envelope", true, InputBinding::DraftPath(path.into()));
    }
    for field in ["token", "username", "password", "key", "value", "tokenUrl", "clientId", "clientSecret", "scope"] {
        let id = format!("auth.{field}");
        push(id, string_at(draft, &format!("auth.{field}")), false, true, InputBinding::DraftPath(format!("auth.{field}")));
    }
    for (target, arr_path, row_target) in ROW_INPUT_TARGETS {
        let rows = value_at(draft, arr_path).as_array().cloned().unwrap_or_default();
        for row in rows {
            let row_id = row.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            if row_id.is_empty() { continue; }
            for field in ["key", "value", "expression"] {
                let expected = matches!((*target, field), ("assertions", "expression"))
                    || (!matches!(*target, "assertions") && field != "expression");
                if !expected { continue; }
                let id = format!("{target}:{row_id}:{field}");
                let value = string_at(&row, field);
                push(id, value, false, true, InputBinding::RowField {
                    target: row_target.to_string(), row_id: row_id.clone(), field: field.to_string(),
                });
            }
        }
    }
    if let Some(envs) = snap.snapshot.get("environments").and_then(Value::as_array) {
        for env in envs.clone() {
            let env_id = env.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            for var in env.get("variables").and_then(Value::as_array).into_iter().flatten() {
                let key = var.get("key").and_then(Value::as_str).unwrap_or_default().to_string();
                if key.is_empty() { continue; }
                let secret = var.get("secret").and_then(Value::as_bool).unwrap_or(false);
                let value = if secret { String::new() } else { string_at(var, "value") };
                let id = format!("env:{env_id}:{key}");
                push(id, value, false, !secret, InputBinding::EnvVar {
                    env_id: env_id.clone(), key, secret,
                });
            }
        }
    }
    let selected_model = snap.selected_model.clone().or_else(|| {
        snap.snapshot.get("dataModels").and_then(Value::as_array).and_then(|l| l.first())
            .and_then(|m| m.get("id")).and_then(Value::as_str).map(str::to_string)
    });
    if let Some(id) = selected_model
        && let Some(model) = snap.snapshot.get("dataModels").and_then(Value::as_array)
            .and_then(|list| list.iter().find(|m| m.get("id").and_then(Value::as_str) == Some(id.as_str()))).cloned()
        {
            push("model.name".into(), string_at(&model, "name"), false, true,
                InputBinding::ModelField { id: id.clone(), field: "name".into() });
            push("model.description".into(), string_at(&model, "description"), false, true,
                InputBinding::ModelField { id: id.clone(), field: "description".into() });
            push("model.schema".into(), string_at(&model, "schemaText"), true, true,
                InputBinding::ModelField { id, field: "schemaText".into() });
        }
    let selected_doc = snap.selected_doc.clone().or_else(|| {
        snap.snapshot.get("docPages").and_then(Value::as_array).and_then(|l| l.first())
            .and_then(|m| m.get("id")).and_then(Value::as_str).map(str::to_string)
    });
    if let Some(id) = selected_doc
        && let Some(page) = snap.snapshot.get("docPages").and_then(Value::as_array)
            .and_then(|list| list.iter().find(|m| m.get("id").and_then(Value::as_str) == Some(id.as_str()))).cloned()
        {
            for (field, multiline) in [("title", false), ("slug", false), ("group", false), ("body", true)] {
                let input_id = format!("doc.{field}");
                push(input_id, string_at(&page, field), multiline, true,
                    InputBinding::DocField { id: id.clone(), field: field.into() });
            }
        }
    push("find".into(), snap.find_query.clone(), false, true, InputBinding::Find);
    push("search.input".into(), snap.search_query.clone(), false, true, InputBinding::Search);
    let settings = snap.snapshot.get("settings").cloned().unwrap_or_else(|| json!({}));
    for key in SETTING_INPUT_KEYS {
        let value = match settings.get(*key) {
            Some(Value::Bool(flag)) => flag.to_string(),
            Some(Value::Number(num)) => num.to_string(),
            Some(Value::String(text)) => text.clone(),
            _ => String::new(),
        };
        push(format!("setting:{key}"), value, false, true, InputBinding::Setting((*key).to_string()));
    }
    for (key, default) in MODAL_INPUT_KEYS {
        let value = snap.modal_fields.get(*key).cloned().unwrap_or_else(|| (*default).to_string());
        let multiline = widgets::is_textarea_key(key);
        push(format!("modal:{key}"), value, multiline, true, InputBinding::Modal((*key).to_string()));
    }
    specs
}

// ---------------------------------------------------------------------------
// Topbar / tabs / detail tabs / split / console / status
// ---------------------------------------------------------------------------

fn top_button(cx: &Cx<'_>, text: impl Into<gpui_kit::SharedString>, make: impl Fn() -> Intent + Send + Sync + 'static) -> Div {
    let p = palette(cx.mode);
    widgets::clickable(cx,
        div().h(px(28.)).px(px(8.)).flex().items_center().gap(px(4.)).rounded(px(6.))
            .border_1().border_color(p.border).bg(p.surface)
            .child(widgets::label(text, 10.5, p.ink_soft)),
        make)
}

pub fn topbar(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let project_name = cx.snap.project.get("title").and_then(Value::as_str)
        .or_else(|| cx.snap.project.get("name").and_then(Value::as_str))
        .unwrap_or("默认项目").to_string();
    let version = cx.snap.runtime.get("version").and_then(Value::as_str).unwrap_or(env!("CARGO_PKG_VERSION")).to_string();
    let env_name = cx.snap.snapshot.get("activeEnvironmentId").and_then(Value::as_str)
        .and_then(|id| {
            cx.snap.snapshot.get("environments").and_then(Value::as_array)
                .and_then(|envs| envs.iter().find(|e| e.get("id").and_then(Value::as_str) == Some(id)))
                .and_then(|e| e.get("name")).and_then(Value::as_str).map(str::to_string)
        })
        .unwrap_or_else(|| "环境".into());
    div().h(px(52.)).flex().items_center().gap(px(10.)).px(px(12.)).flex_shrink_0()
        .border_b_1().border_color(p.border).bg(p.surface)
        .child(div().flex().items_center().gap(px(8.))
            .child(div().w(px(30.)).h(px(30.)).rounded(px(8.)).bg(p.brand[5]).flex().items_center().justify_center()
                .child(widgets::label("驿", 15., rgb(0xffffff))))
            .child(div().flex().flex_col()
                .child(widgets::label("Reqora", 13., p.ink))
                .child(widgets::label("本地优先 · 多协议 API 工作台", 9.5, p.ink_faint))))
        .child(div().pl(px(10.)).border_l_1().border_color(p.border).flex().items_center().gap(px(5.))
            .child(widgets::label(project_name, 11., p.ink_soft))
            .child(widgets::label("/", 11., p.ink_faint))
            .child(widgets::label(cx.view.label(), 11., p.ink_soft))
            .child(widgets::clickable(cx,
                div().px(px(6.)).py(px(2.)).rounded(px(5.)).bg(p.surface_muted)
                    .child(widgets::label("切换项目", 9.5, p.ink_faint)),
                || Intent::OpenModal("project-switcher".into()))))
        .child(widgets::clickable(cx,
            div().ml(px(8.)).h(px(28.)).px(px(9.)).flex().items_center().gap(px(6.)).rounded(px(7.))
                .border_1().border_color(p.border).bg(p.surface)
                .child(widgets::label("全局搜索", 10.5, p.ink_soft))
                .child(widgets::kbd("⌘K", &p)),
            || Intent::OpenModal("search".into())))
        .child(div().ml_auto().flex().items_center().gap(px(5.))
            .child(top_button(cx, env_name, || Intent::OpenModal("environment".into())))
            .child(top_button(cx, "导入", || Intent::OpenModal("import-export".into())))
            .child(top_button(cx, "导出", || Intent::OpenModal("import-export".into())))
            .child(top_button(cx, "控制台", || Intent::ToggleConsole))
            .child(top_button(cx, "AI 生成", || Intent::OpenModal("ai-generate".into())))
            .child(top_button(cx, "协议面板", || Intent::ToggleProtocolDock))
            .child(top_button(cx, "gRPC", || Intent::OpenModal("grpc".into())))
            .child(top_button(cx, "MCP", || Intent::OpenModal("mcp".into())))
            .child(top_button(cx, "回收站", || Intent::OpenModal("trash".into())))
            .child(top_button(cx, "设置", || Intent::OpenModal("settings".into())))
            .child(top_button(cx, if cx.mode == ThemeMode::Dark { "☀" } else { "☾" }, || Intent::ToggleTheme))
            .child(top_button(cx, if cx.snap.lang == "en" { "EN" } else { "中" }, || Intent::ToggleLang))
            .child(widgets::label(format!("v{version}"), 9.5, p.ink_faint)))
}

pub fn tabs(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut row = div().h(px(38.)).flex().items_stretch().flex_shrink_0()
        .border_b_1().border_color(p.border).bg(p.surface_muted);
    for tab in &cx.snap.tabs {
        let active = cx.snap.active_tab.as_deref() == Some(tab.id.as_str());
        let id = tab.id.clone();
        let close_id = id.clone();
        let drag_id = id.clone();
        let drop_id = id.clone();
        let mut cell = div().max_w(px(230.)).flex().items_center().gap(px(7.)).px(px(11.))
            .border_r_1().border_color(p.border)
            .bg(if active { p.surface } else { p.surface_muted });
        let title_row = div().flex().items_center().gap(px(6.))
            .child(widgets::label(tab.method.clone(), 9.5, crate::theme::method_color(&tab.method, cx.mode)))
            .child(widgets::label(tab.name.clone(), 11.5, if active { p.ink } else { p.ink_faint }))
            .when(tab.dirty, |el| el.child(div().w(px(5.)).h(px(5.)).rounded_full().bg(p.warn)))
            .when(tab.frozen, |el| el.child(widgets::pill("只读", p.ink_faint, p.surface)));
        cell = cell.child(widgets::clickable(cx, title_row, move || Intent::SetActiveTab(id.clone())));
        cell = cell.child(widgets::clickable(cx,
            div().w(px(18.)).h(px(18.)).rounded(px(4.)).flex().items_center().justify_center()
                .child(widgets::label("×", 11., p.ink_faint)),
            move || Intent::CloseTab(close_id.clone())));
        let down = cx.dispatch.clone();
        let up = cx.dispatch.clone();
        cell = cell
            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                if let Some(d) = &down { d(Intent::BeginTabDrag(drag_id.clone())); }
            })
            .on_mouse_up(MouseButton::Left, move |_, _, _| {
                if let Some(d) = &up { d(Intent::DropOnTab(drop_id.clone())); }
            });
        row = row.child(cell);
    }
    row.child(widgets::clickable(cx,
        div().px(px(11.)).flex().items_center().child(widgets::label("+", 14., p.ink_faint)),
        || Intent::NewRequest))
}

pub fn detail_tabs(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut row = div().h(px(36.)).flex().items_center().gap(px(2.)).flex_shrink_0()
        .border_b_1().border_color(p.border).bg(p.surface);
    for tab in DetailTab::ALL {
        let active = cx.detail_tab == tab;
        let cell = div().h_full().flex().items_center().px(px(11.))
            .border_b_2().border_color(if active { p.brand[5] } else { p.surface })
            .child(widgets::label(tab.label(), 11., if active { p.brand[5] } else { p.ink_soft }));
        row = row.child(widgets::clickable(cx, cell, move || Intent::SetDetailTab(tab)));
    }
    row.child(div().ml_auto().pr(px(8.)).child(widgets::clickable(cx,
        div().px(px(6.)).py(px(3.)).rounded(px(5.)).border_1().border_color(p.border)
            .child(widgets::label(if cx.stacked { "上下分栏" } else { "左右分栏" }, 9.5, p.ink_faint)),
        || Intent::ToggleSplitLayout)))
}

pub fn debug_split(cx: &Cx<'_>) -> gpui_kit::AnyElement {
    if cx.stacked {
        v_resizable("editor-response-split")
            .child(resizable_panel().size(px(320.)).child(editor::request_editor(cx)))
            .child(resizable_panel().child(response::response_viewer(cx)))
            .into_any_element()
    } else {
        h_resizable("editor-response-split")
            .child(resizable_panel().size(px(560.)).child(editor::request_editor(cx)))
            .child(resizable_panel().child(response::response_viewer(cx)))
            .into_any_element()
    }
}

pub fn main_pane(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut col = div().flex_1().min_w(px(0.)).min_h(px(0.)).flex().flex_col()
        .child(tabs(cx));
    if let Some(error) = &cx.snap.error {
        col = col.child(div().px(px(12.)).py(px(6.)).border_b_1().border_color(p.border).bg(p.warn_soft)
            .flex().items_center().gap(px(8.))
            .child(widgets::label(error.clone(), 10.5, p.warn))
            .child(div().ml_auto().child(widgets::clickable(cx,
                div().px(px(5.)).child(widgets::label("×", 11., p.warn)),
                || Intent::DismissError))));
    }
    col = col.child(detail_tabs(cx));
    col = col.child(match cx.detail_tab {
        DetailTab::Debug | DetailTab::Edit => div().flex_1().min_h(px(0.)).child(debug_split(cx)),
        _ => detail::detail_content(cx),
    });
    col
}

pub fn console(cx: &Cx<'_>) -> Div {
    if !cx.show_console { return div(); }
    let p = palette(cx.mode);
    let mut col = div().flex_1().min_h(px(0.)).scroll_y().flex().flex_col().gap(px(2.));
    for line in cx.snap.logs.iter().rev().take(60) {
        col = col.child(widgets::mono(line.clone(), 10., p.ink_soft));
    }
    if cx.snap.logs.is_empty() {
        col = col.child(widgets::label("发送请求、运行用例/场景/压测后将在此显示诊断日志", 10., p.ink_faint));
    }
    div().h(px(140.)).flex_shrink_0().flex().flex_col().gap(px(4.))
        .border_t_1().border_color(p.border).bg(p.surface_muted).px(px(12.)).py(px(7.))
        .child(div().flex().items_center().gap(px(8.))
            .child(widgets::label("控制台日志", 11., p.ink_soft))
            .child(widgets::pill(format!("{} 条", cx.snap.logs.len()), p.brand[5], p.brand[0]))
            .child(div().ml_auto().child(widgets::clickable(cx,
                div().px(px(6.)).child(widgets::label("收起", 9.5, p.ink_faint)),
                || Intent::ToggleConsole))))
        .child(col)
}

pub fn statusbar(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let version = cx.snap.runtime.get("version").and_then(Value::as_str).unwrap_or(env!("CARGO_PKG_VERSION"));
    let project = cx.snap.project.get("title").and_then(Value::as_str)
        .or_else(|| cx.snap.project.get("name").and_then(Value::as_str))
        .unwrap_or("默认项目");
    let state_text = if cx.snap.is_sending { "发送中…" } else if cx.snap.error.is_some() { "存在错误" } else { "就绪" };
    let state_color = if cx.snap.error.is_some() { p.warn } else if cx.snap.is_sending { p.brand[5] } else { p.ok };
    div().h(px(26.)).flex_shrink_0().flex().items_center().gap(px(12.)).px(px(12.))
        .border_t_1().border_color(p.border).bg(p.surface)
        .child(div().w(px(7.)).h(px(7.)).rounded_full().bg(state_color))
        .child(widgets::label(state_text, 9.5, state_color))
        .child(widgets::label(format!("项目 {project}"), 9.5, p.ink_faint))
        .child(widgets::label(format!("reqora-core v{version}"), 9.5, p.ink_faint))
        .child(widgets::label(format!("主题 {}", cx.mode.as_str()), 9.5, p.ink_faint))
        .child(div().ml_auto().child(widgets::label(
            if cx.snap.lang == "en" { "⌘↩ Send · ⌘S Save · ⌘K Search · ⌘` Console · ⌘W Close" } else { "⌘↩ 发送 · ⌘S 保存 · ⌘K 搜索 · ⌘` 控制台 · ⌘W 关闭" },
            9.5, p.ink_faint)))
}

// ---------------------------------------------------------------------------
// Root view
// ---------------------------------------------------------------------------

pub struct AppView {
    workspace: crate::workspace::Workspace,
    refresh_subscribed: AtomicBool,
    inputs: HashMap<String, gpui_kit::Entity<InputState>>,
    textareas: HashMap<String, gpui_kit::Entity<TextareaState>>,
    _input_subscriptions: Vec<gpui_kit::Subscription>,
    _textarea_subscriptions: Vec<gpui_kit::Subscription>,
    focus_handle: gpui_kit::FocusHandle,
}

impl AppView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let workspace = crate::workspace::Workspace::start();
        workspace.dispatch(Intent::LoadWorkspace);
        let focus_handle = cx.focus_handle();
        cx.bind_keys([
            gpui_kit::KeyBinding::new("cmd-enter", SendAction, Some("Workspace")),
            gpui_kit::KeyBinding::new("cmd-s", SaveAction, Some("Workspace")),
            gpui_kit::KeyBinding::new("cmd-k", SearchAction, Some("Workspace")),
            gpui_kit::KeyBinding::new("cmd-`", ConsoleAction, Some("Workspace")),
            gpui_kit::KeyBinding::new("cmd-w", CloseTabAction, Some("Workspace")),
            gpui_kit::KeyBinding::new("cmd-t", NewTabAction, Some("Workspace")),
            gpui_kit::KeyBinding::new("cmd-,", SettingsAction, Some("Workspace")),
        ]);
        let _ = window;
        Self {
            workspace,
            refresh_subscribed: AtomicBool::new(false),
            inputs: HashMap::new(),
            textareas: HashMap::new(),
            _input_subscriptions: Vec::new(),
            _textarea_subscriptions: Vec::new(),
            focus_handle,
        }
    }

    fn sync_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>, snap: &WorkspaceSnapshot) {
        let specs = collect_input_specs(snap);
        let sender = self.workspace.sender();
        for spec in specs {
            let binding = spec.binding.clone();
            if spec.multiline {
                if let Some(entity) = self.textareas.get(&spec.id).cloned() {
                    let focused = entity.read(cx).focus_handle(cx).is_focused(window);
                    if spec.sync && !focused {
                        let current = entity.read(cx).value().to_string();
                        if current != spec.value {
                            let value = spec.value.clone();
                            entity.update(cx, |state, cx| { state.replace_all(value.clone(), window, cx); });
                        }
                    }
                } else {
                    let initial = spec.value.clone();
                    let placeholder = spec.placeholder.clone();
                    let state = cx.new(|cx| {
                        let mut state = TextareaState::new(window, cx);
                        if !initial.is_empty() { state = state.default_value(initial.clone()); }
                        if !placeholder.is_empty() { state.set_placeholder(placeholder.clone(), window, cx); }
                        state
                    });
                    let sender = sender.clone();
                    let sub = cx.subscribe(&state, move |_this, input, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            let value = input.read(cx).value().to_string();
                            let _ = sender.send(binding.intent(value));
                        }
                    });
                    self.textareas.insert(spec.id, state);
                    self._textarea_subscriptions.push(sub);
                }
            } else if let Some(entity) = self.inputs.get(&spec.id).cloned() {
                let focused = entity.read(cx).focus_handle(cx).is_focused(window);
                if spec.sync && !focused {
                    let current = entity.read(cx).value().to_string();
                    if current != spec.value {
                        let value = spec.value.clone();
                        entity.update(cx, |state, cx| { state.replace_all(value.clone(), window, cx); });
                    }
                }
            } else {
                let initial = spec.value.clone();
                let placeholder = spec.placeholder.clone();
                let state = cx.new(|cx| {
                    let mut state = InputState::new(window, cx);
                    if !initial.is_empty() { state = state.default_value(initial.clone()); }
                    if !placeholder.is_empty() { state.set_placeholder(placeholder.clone(), window, cx); }
                    state
                });
                let sender = sender.clone();
                let sub = cx.subscribe(&state, move |_this, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let value = input.read(cx).value().to_string();
                        let _ = sender.send(binding.intent(value));
                    }
                });
                self.inputs.insert(spec.id, state);
                self._input_subscriptions.push(sub);
            }
        }
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snap = self.workspace.snapshot();
        self.sync_inputs(window, cx, &snap);
        let mode = ThemeMode::from_mode_name(&snap.theme);
        let sender = self.workspace.sender();
        let dispatch = Some(Arc::new(move |intent: Intent| {
            let _ = sender.send(intent);
        }) as Arc<dyn Fn(Intent) + Send + Sync>);
        if self.refresh_subscribed.compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
            let rx = self.workspace.subscribe();
            cx.spawn(async move |this, cx| {
                loop {
                    match rx.try_recv() {
                        Ok(_) => { let _ = this.update(cx, |_, cx| cx.notify()); }
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            smol::Timer::after(std::time::Duration::from_millis(16)).await;
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                    }
                }
            }).detach();
        }
        let view = SideView::from(snap.view.as_str());
        let render_cx = Cx {
            snap: &snap,
            mode,
            view,
            detail_tab: DetailTab::from(snap.detail_tab.as_str()),
            editor_tab: EditorTab::from(snap.editor_tab.as_str()),
            response_tab: ResponseTab::from(snap.response_tab.as_str()),
            show_console: snap.show_console,
            stacked: snap.stacked,
            dispatch,
            inputs: &self.inputs,
            textareas: &self.textareas,
        };
        let p = palette(mode);
        let main = if view == SideView::Apis {
            main_pane(&render_cx)
        } else {
            div().flex_1().min_w(px(0.)).min_h(px(0.)).flex().flex_col()
                .child(side_pages::view_page(&render_cx))
        };
        div().relative().size_full().flex().flex_col().bg(p.surface).text_color(p.ink)
            .font_family("-apple-system")
            .track_focus(&self.focus_handle)
            .key_context("Workspace")
            .on_action(cx.listener(|this: &mut AppView, _: &SendAction, _: &mut Window, cx: &mut Context<Self>| {
                this.workspace.dispatch(Intent::SendCurrent);
                cx.notify();
            }))
            .on_action(cx.listener(|this: &mut AppView, _: &SaveAction, _: &mut Window, cx: &mut Context<Self>| {
                this.workspace.dispatch(Intent::SaveRequest);
                cx.notify();
            }))
            .on_action(cx.listener(|this: &mut AppView, _: &CancelAction, _: &mut Window, cx: &mut Context<Self>| {
                this.workspace.dispatch(Intent::CancelSend(String::new()));
                cx.notify();
            }))
            .on_action(cx.listener(|this: &mut AppView, _: &ConsoleAction, _: &mut Window, cx: &mut Context<Self>| {
                this.workspace.dispatch(Intent::ToggleConsole);
                cx.notify();
            }))
            .on_action(cx.listener(|this: &mut AppView, _: &SearchAction, _: &mut Window, cx: &mut Context<Self>| {
                this.workspace.dispatch(Intent::OpenModal("search".into()));
                cx.notify();
            }))
            .on_action(cx.listener(|this: &mut AppView, _: &ThemeAction, _: &mut Window, cx: &mut Context<Self>| {
                this.workspace.dispatch(Intent::ToggleTheme);
                cx.notify();
            }))
            .on_action(cx.listener(|this: &mut AppView, _: &NewTabAction, _: &mut Window, cx: &mut Context<Self>| {
                this.workspace.dispatch(Intent::NewRequest);
                cx.notify();
            }))
            .on_action(cx.listener(|this: &mut AppView, _: &CloseTabAction, _: &mut Window, cx: &mut Context<Self>| {
                this.workspace.dispatch(Intent::CloseActiveTab);
                cx.notify();
            }))
            .on_action(cx.listener(|this: &mut AppView, _: &LangAction, _: &mut Window, cx: &mut Context<Self>| {
                this.workspace.dispatch(Intent::ToggleLang);
                cx.notify();
            }))
            .on_action(cx.listener(|this: &mut AppView, _: &ProtocolDockAction, _: &mut Window, cx: &mut Context<Self>| {
                this.workspace.dispatch(Intent::ToggleProtocolDock);
                cx.notify();
            }))
            .on_action(cx.listener(|this: &mut AppView, _: &SettingsAction, _: &mut Window, cx: &mut Context<Self>| {
                this.workspace.dispatch(Intent::OpenModal("settings".into()));
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this: &mut AppView, _: &gpui_kit::MouseDownEvent, window: &mut Window, cx: &mut Context<Self>| {
                window.focus(&this.focus_handle, cx);
            }))
            .child(topbar(&render_cx))
            .child(
                div().flex_1().min_h(px(0.)).flex()
                    .child(sidebar::rail(&render_cx))
                    .child(sidebar::sidebar(&render_cx))
                    .child(main),
            )
            .child(console(&render_cx))
            .child(protocols::protocol_dock(&render_cx))
            .child(statusbar(&render_cx))
            .child(widgets::toast_bar(&render_cx))
            .child(modals::modal_overlay(&render_cx))
    }
}
