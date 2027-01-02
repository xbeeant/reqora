//! Native GPUI workbench. Views render only the published workspace snapshot
//! and emit `Intent`s; the serial workspace queue owns all state transitions.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::Focusable;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState, Position, TextareaState};
use gpui_kit::component::resizable::{ResizableState, h_resizable, resizable_panel, v_resizable};
use gpui_kit::prelude::*;
use gpui_kit::{
    Context, Div, FontWeight, MouseButton, Role, StatefulInteractiveElement, Window, actions, div,
    px,
};
use serde_json::{Value, json};

use crate::i18n::{Lang, localize_text};
use crate::state::{DetailTab, EditorTab, Intent, ResponseTab, SideView};
use crate::theme::{ThemeMode, palette};
use crate::variable_tools::{
    CompletionKeyAction, CompletionTrigger, VariableSuggestion, apply_completion,
    collect_scoped_variable_suggestions, completion_key_action, detect_trigger,
    filter_variable_suggestions, move_highlight,
};
use crate::workspace::WorkspaceSnapshot;

use self::widgets::icon;

pub mod api_doc_view;
pub mod case_views;
pub mod code_view;
pub mod codegen;
pub mod context_menu;
pub mod detail;
pub mod doc_model;
pub mod editor;
pub mod editor_subtabs;
pub mod env_manager;
pub mod import_export;
pub mod modals;
pub mod openapi_designer_view;
pub mod protocols;
pub mod response;
pub mod settings;
pub mod side_pages;
pub mod sidebar;
pub mod sse;
pub mod sse_view;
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
        ProtocolDockAction,
        SettingsAction,
        EscapeAction,
        LangAction
    ]
);

#[derive(Clone)]
pub struct VarMenu {
    pub input_id: String,
    pub query: String,
    pub trigger: CompletionTrigger,
    pub suggestions: Vec<VariableSuggestion>,
    pub highlight: usize,
}

impl<'a> Cx<'a> {
    pub fn lang(&self) -> Lang {
        Lang::from_code(&self.snap.lang)
    }

    pub fn t(&self, key: &str) -> String {
        crate::i18n::t_for(self.lang(), key)
    }
}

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
    pub var_menu: Option<&'a VarMenu>,
    pub context_menu: Option<&'a self::context_menu::ContextMenu>,
    pub window_width: f32,
    pub window_height: f32,
    pub split_h: Option<&'a gpui_kit::Entity<ResizableState>>,
    pub split_v: Option<&'a gpui_kit::Entity<ResizableState>>,
}

pub fn active_tab_frozen(snap: &WorkspaceSnapshot) -> bool {
    snap.active_tab
        .as_deref()
        .and_then(|id| snap.tabs.iter().find(|tab| tab.id == id))
        .map(|tab| tab.frozen)
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Input bindings and snapshot-driven input registry
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(crate) enum InputBinding {
    Url,
    DraftName,
    DraftPath(String),
    BodyContent,
    RowField {
        target: String,
        row_id: String,
        field: String,
    },
    Modal(String),
    Search,
    Find,
    EnvVar {
        env_id: String,
        key: String,
        secret: bool,
    },
    EnvRow {
        env_id: String,
        field: String,
        row_id: String,
        cell: String,
    },
    ModelField {
        id: String,
        field: String,
    },
    DocField {
        id: String,
        field: String,
    },
    Setting(String),
    TabRename,
    /// Inline case edits (`CaseEditor` header / `CasePanel` table rows).
    CaseField {
        case_id: String,
        field: String,
    },
    /// Structured API documentation header fields (owner / status text).
    ApiDocField {
        field: String,
    },
    /// Per-request parameter metadata (type / example / description).
    ApiDocParamMeta {
        key: String,
        field: String,
    },
    /// Response example name / description.
    ApiDocExample {
        example_id: String,
        field: String,
    },
    /// Response parameter row fields (name / type / example / description).
    ApiDocParam {
        example_id: String,
        param_id: String,
        field: String,
    },
}

impl InputBinding {
    pub(crate) fn intent(&self, value: String) -> Intent {
        match self {
            Self::Url => Intent::SetUrl(value),
            Self::DraftName => Intent::SetDraftName(value),
            Self::DraftPath(path) => Intent::SetDraftField(path.clone(), value),
            Self::BodyContent => Intent::SetBodyContent(value),
            Self::RowField {
                target,
                row_id,
                field,
            } => Intent::SetRowField(target.clone(), row_id.clone(), field.clone(), value),
            Self::Modal(key) => Intent::SetModalField(key.clone(), value),
            Self::Search => Intent::SetSearchQuery(value),
            Self::Find => Intent::SetFindQuery(value),
            Self::EnvVar {
                env_id,
                key,
                secret,
            } => Intent::EnvOp(json!({
                "op": "update-var", "envId": env_id, "key": key, "value": value, "secret": secret,
            })),
            Self::EnvRow {
                env_id,
                field,
                row_id,
                cell,
            } => Intent::EnvOp(json!({
                "op": "env-row-field", "envId": env_id, "field": field,
                "rowId": row_id, "cell": cell, "value": value,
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
            Self::Setting(key) => Intent::SetModalField(format!("settingDraft.{key}"), value),
            Self::TabRename => Intent::SetTabRename(value),
            Self::CaseField { case_id, field } => match field.as_str() {
                "expected" => {
                    let trimmed = value.trim();
                    let expected = if trimmed.is_empty() {
                        Value::Null
                    } else {
                        trimmed
                            .parse::<u64>()
                            .map(Value::from)
                            .unwrap_or(Value::Null)
                    };
                    Intent::CaseOp(json!({
                        "op": "update", "id": case_id, "expectedStatus": expected,
                    }))
                }
                other => Intent::CaseOp(json!({
                    "op": "update", "id": case_id, other: value,
                })),
            },
            Self::ApiDocField { field } => {
                Intent::ApiDocOp(json!({ "op": "update", field: value }))
            }
            Self::ApiDocParamMeta { key, field } => Intent::ApiDocOp(json!({
                "op": "update-param-meta", "key": key,
                "patch": { field: value },
            })),
            Self::ApiDocExample { example_id, field } => Intent::ApiDocOp(json!({
                "op": "update-example", "id": example_id,
                "patch": { field: value },
            })),
            Self::ApiDocParam {
                example_id,
                param_id,
                field,
            } => {
                if let Some(prefix) = field.strip_prefix("leaf:") {
                    let next = if value.trim().is_empty() {
                        String::new()
                    } else {
                        format!("{prefix}{value}")
                    };
                    Intent::ApiDocOp(json!({
                        "op": "update-param", "exampleId": example_id, "paramId": param_id,
                        "patch": { "name": next },
                    }))
                } else {
                    Intent::ApiDocOp(json!({
                        "op": "update-param", "exampleId": example_id, "paramId": param_id,
                        "patch": { field: value },
                    }))
                }
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct InputSpec {
    pub(crate) id: String,
    pub(crate) value: String,
    pub(crate) placeholder: String,
    pub(crate) multiline: bool,
    pub(crate) sync: bool,
    pub(crate) binding: InputBinding,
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
    if id == "url" {
        return "https://api.example.com/users/:id 或 {{baseUrl}}/users/{id} · 输入 {{ 选择变量"
            .into();
    }
    if id == "draft.name" {
        return "接口名称".into();
    }
    if id == "modal:env.name" {
        return "环境名称".into();
    }
    if id == "modal:import.newCollection" {
        return "新集合名称（留空则自动命名）".into();
    }
    if id == "modal:import.newFolder" {
        return "例如：用户模块/登录".into();
    }
    if id == "modal:export.password" {
        return "加密文档站密码".into();
    }
    if let Some(rest) = id.strip_prefix("envv:") {
        if rest.ends_with(":key") {
            return "变量名，如 baseUrl".into();
        }
        if rest.ends_with(":value") {
            return "变量值".into();
        }
    }
    if let Some(rest) = id.strip_prefix("envh:") {
        if rest.ends_with(":key") {
            return "Header 名，如 X-Tenant-Id".into();
        }
        if rest.ends_with(":value") {
            return "Header 值，支持 {{变量}}".into();
        }
    }
    if let Some(rest) = id.strip_prefix("query:") {
        if rest.ends_with(":key") {
            return "参数名".into();
        }
        if rest.ends_with(":value") {
            return "参数值（支持 {{变量}}）".into();
        }
    }
    if let Some(rest) = id.strip_prefix("headers:") {
        if rest.ends_with(":key") {
            return "Header 名".into();
        }
        if rest.ends_with(":value") {
            return "Header 值（支持 {{变量}}）".into();
        }
    }
    if id == "draft.timeoutSecs" {
        return "30".into();
    }
    if id == "draft.proxyUrl" {
        return "代理地址（留空不使用代理）".into();
    }
    if id == "draft.description" {
        return "这个请求做什么？".into();
    }
    if id == "draft.folder" {
        return "例如：用户模块".into();
    }
    if id == "body.contentType" {
        return "text/plain".into();
    }
    if id == "body.query" {
        return "query {\n  user(id: 1) {\n    name\n  }\n}".into();
    }
    if id == "body.variables" {
        return "{\n  \"id\": 1\n}".into();
    }
    if id == "draft.preScript" {
        return crate::i18n::t_for(Lang::Zh, "testing.script.placeholder.pre");
    }
    if id == "draft.postScript" {
        return crate::i18n::t_for(Lang::Zh, "testing.script.placeholder.post");
    }
    if id.starts_with("body-key-") {
        return "字段名".into();
    }
    if id.starts_with("body-val-") {
        return "字段值（支持 {{变量}}）".into();
    }
    if let Some(rest) = id.strip_prefix("assertion-") {
        if rest.ends_with("-name") {
            return "断言名称（留空自动生成）".into();
        }
        if rest.ends_with("-path") {
            return "$.data.items[0].id".into();
        }
        if rest.ends_with("-value") {
            return "期望值".into();
        }
        return "status == 200".into();
    }
    if id == "search.input" {
        return "搜索接口 / 用例 / 场景 / 文档…".into();
    }
    if id == "find" {
        return "查找响应内容…".into();
    }
    if id == "body.binaryPath" {
        return "/path/to/file.bin".into();
    }
    if id == "soap.action" {
        return "urn:example:Action".into();
    }
    if id == "model.schema" {
        return "{\n  \"type\": \"object\"\n}".into();
    }
    if id == "doc.body" {
        return "# 文档标题".into();
    }
    if id == "auth.token" {
        return "{{token}}".into();
    }
    if id == "auth.key" {
        return "X-API-Key".into();
    }
    if id == "auth.value" {
        return "{{apiKey}}".into();
    }
    if id == "auth.username" {
        return "username".into();
    }
    if id == "auth.password" {
        return "password".into();
    }
    if id == "auth.tokenUrl" {
        return "https://{{host}}/oauth/token".into();
    }
    if id == "auth.clientId" {
        return "client-id".into();
    }
    if id == "auth.clientSecret" {
        return "{{clientSecret}}".into();
    }
    if id == "auth.scope" {
        return "read write".into();
    }
    if id == "draft.mqtt.host" {
        return "broker.example.com".into();
    }
    if id == "draft.mqtt.port" {
        return "端口".into();
    }
    if id == "draft.mqtt.path" {
        return "mqtt".into();
    }
    if id == "draft.mqtt.clientId" {
        return "client-id".into();
    }
    if id == "draft.mqtt.username" {
        return "用户名".into();
    }
    if id == "draft.mqtt.password" {
        return "密码（不落日志）".into();
    }
    if id == "draft.mqtt.topic" {
        return "主题 topic".into();
    }
    if id == "draft.mqtt.qos" {
        return "QoS 0-2".into();
    }
    if let Some(rest) = id.strip_prefix("modal:") {
        return match rest {
            "bench.total" => "10",
            "bench.concurrency" => "2",
            "mock.port" => "监听端口",
            "proto.tcp.timeoutMs" => "5000",
            "proto.tcp.connectTimeoutMs" => "10000",
            "proto.tcp.readTimeoutMs" => "2000",
            "grpc.timeoutMs" => "30000",
            "step.repeatCount" => "1",
            "step.repeatOver" => "items",
            "step.repeatItemVar" => "item",
            "step.repeatIndexVar" => "index",
            "step.conditionVar" => "userId",
            "step.conditionOp" => "eq",
            "step.conditionValue" => "42",
            "step.dbMaxRows" => "100",
            "step.dbExtracts" => "userId=id@0",
            "step.dbAsserts" => "rows eq 2",
            "dataset.csv" => "userId,name\n1,Ada",
            "script.saveName" => "片段名称",
            "script.pre.filter" | "script.post.filter" => "搜索 helper…",
            _ => "",
        }
        .to_string();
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
            "autoSyncMinutes" => "5",
            "cloudBaseUrl" => "",
            "sseMerge.jsonPath" => "$.choices[0].delta.content",
            "sseMerge.reasoningPath" => "$.choices[0].delta.reasoning_content",
            _ => "",
        }
        .to_string();
    }
    String::new()
}

const MODAL_INPUT_KEYS: &[(&str, &str)] = &[
    ("env.newName", ""),
    ("env.renameName", ""),
    ("env.var.key", ""),
    ("env.var.value", ""),
    ("env.name", ""),
    ("env.import.text", ""),
    ("import.text", ""),
    ("curl.text", ""),
    ("bulk.text", ""),
    ("import.newCollection", ""),
    ("import.newFolder", ""),
    ("export.password", ""),
    ("collection.create.name", ""),
    ("collection.rename.id", ""),
    ("collection.rename.name", ""),
    ("collection.folder.id", ""),
    ("collection.folder.name", ""),
    ("settings.search", ""),
    ("collection.delete.id", ""),
    ("collection.delete.name", ""),
    ("collection.ctx.id", ""),
    ("collection.ctx.name", ""),
    ("collection.auth.id", ""),
    ("collection.auth.type", ""),
    ("collection.auth.token", ""),
    ("collection.auth.username", ""),
    ("collection.auth.password", ""),
    ("collection.auth.key", ""),
    ("collection.auth.value", ""),
    ("folder.config.authType", ""),
    ("folder.config.token", ""),
    ("folder.config.username", ""),
    ("folder.config.password", ""),
    ("folder.config.key", ""),
    ("folder.config.value", ""),
    ("folder.config.preScript", ""),
    ("folder.config.postScript", ""),
    ("request.createCollectionId", ""),
    ("request.create.name", ""),
    ("request.ctx.id", ""),
    ("request.ctx.name", ""),
    ("request.ctx.collectionId", ""),
    ("request.move.collectionId", ""),
    ("request.rename.name", ""),
    ("case.delete.id", ""),
    ("case.delete.name", ""),
    ("case.create.requestId", ""),
    ("case.create.name", ""),
    ("case.create.group", ""),
    ("case.create.expected", ""),
    ("case.create.desc", ""),
    ("case.edit.id", ""),
    ("case.edit.name", ""),
    ("case.edit.group", ""),
    ("case.edit.expected", ""),
    ("case.edit.desc", ""),
    ("scenario.create.name", ""),
    ("scenario.create.desc", ""),
    ("scenario.edit.id", ""),
    ("scenario.edit.name", ""),
    ("scenario.edit.desc", ""),
    ("step.scenarioId", ""),
    ("step.id", ""),
    ("step.name", ""),
    ("step.kind", ""),
    ("step.caseId", ""),
    ("step.waitMs", ""),
    ("step.dbUrl", ""),
    ("step.dbSql", ""),
    ("step.url", ""),
    ("step.method", ""),
    ("step.repeatCount", ""),
    ("step.repeatOver", ""),
    ("step.repeatItemVar", ""),
    ("step.repeatIndexVar", ""),
    ("step.conditionVar", ""),
    ("step.conditionOp", "eq"),
    ("step.conditionValue", ""),
    ("step.dbMode", "query"),
    ("step.dbMaxRows", "100"),
    ("step.dbExtracts", ""),
    ("step.dbAsserts", ""),
    ("dataset.scenarioId", ""),
    ("dataset.csv", ""),
    ("extract.scenarioId", ""),
    ("extract.stepId", ""),
    ("extract.var", ""),
    ("extract.source", ""),
    ("extract.path", ""),
    ("suite.create.name", ""),
    ("suite.create.desc", ""),
    ("suite.edit.id", ""),
    ("suite.edit.name", ""),
    ("suite.edit.desc", ""),
    ("suite.delete.id", ""),
    ("model.gen.id", ""),
    ("model.gen.name", ""),
    ("model.gen.sample", ""),
    ("model.delete.id", ""),
    ("model.gen.description", ""),
    ("model.gen.schema", ""),
    ("doc.create.title", ""),
    ("doc.create.slug", ""),
    ("doc.create.group", ""),
    ("doc.create.body", ""),
    ("doc.delete.id", ""),
    ("revision.diff.id", ""),
    ("revision.restore.id", ""),
    ("mock.rule.id", ""),
    ("mock.rule.method", ""),
    ("mock.rule.path", ""),
    ("mock.rule.status", ""),
    ("mock.rule.contentType", ""),
    ("mock.rule.body", ""),
    ("mock.rule.delayMs", ""),
    ("mock.rule.description", ""),
    ("mock.rule.smart", "false"),
    ("mock.rule.conditionsText", ""),
    ("mock.rule.headersText", ""),
    ("ai.prompt", ""),
    ("project.newName", ""),
    ("project.renameName", ""),
    ("bench.total", "10"),
    ("bench.concurrency", "2"),
    ("mock.port", ""),
    ("bulk.method", ""),
    ("proto.ws.message", ""),
    ("proto.mqtt.payload", ""),
    ("proto.tcp.address", ""),
    ("proto.tcp.timeoutMs", "5000"),
    ("proto.tcp.newline", "lf"),
    ("proto.tcp.encoding", "text"),
    ("proto.tcp.connectTimeoutMs", "10000"),
    ("proto.tcp.readTimeoutMs", "2000"),
    ("proto.tcp.payload", ""),
    ("grpc.address", ""),
    ("grpc.files", ""),
    ("grpc.service", ""),
    ("grpc.method", ""),
    ("grpc.descriptorId", ""),
    ("grpc.message", ""),
    ("grpc.streamMessage", ""),
    ("grpc.headers", ""),
    ("grpc.caPem", ""),
    ("grpc.timeoutMs", "30000"),
    ("mcp.name", "local"),
    ("mcp.url", ""),
    ("mcp.command", ""),
    ("mcp.tool", ""),
    ("mcp.args", "{}"),
    ("mcp.transport", "stdio"),
    ("mcp.argsText", ""),
    ("mcp.envText", ""),
    ("mcp.headersText", ""),
    ("mcp.callServer", ""),
    ("confirmTab", ""),
    ("gitSyncDir", ""),
    ("gitCommitMessage", ""),
    ("cloudBaseUrl", ""),
    ("loginName", ""),
    ("loginPassword", ""),
    ("snippet.name", ""),
    ("snippet.code", ""),
    ("db.name", ""),
    ("db.url", ""),
    ("settingDraft.maxResponseMib", "10"),
    ("settingDraft.maxRequestBodyMib", "5"),
    ("settingDraft.inlineBodyMib", "0.25"),
    ("settingDraft.maxBodySpoolMib", "256"),
    ("settingDraft.maxWorkspaceMib", "64"),
    ("script.saveName", ""),
    ("script.pre.filter", ""),
    ("script.post.filter", ""),
];

const SETTING_INPUT_KEYS: &[&str] = &[
    "timeoutSecs",
    "proxyUrl",
    "maxResponseBytes",
    "maxRequestBodyBytes",
    "inlineBodyBytes",
    "maxBodySpoolBytes",
    "maxWorkspaceBytes",
    "scriptTimeoutMs",
    "aiBaseUrl",
    "aiApiKey",
    "aiModel",
    "dbUrl",
    "autoSyncMinutes",
    "cloudBaseUrl",
    "sseMerge.jsonPath",
    "sseMerge.reasoningPath",
];

/// Web renders `VariableInput` on every URL / Header / Query / Body / Auth field.
/// These are the single-line `InputState` keys where `{{` completion applies.
const VAR_COMPLETION_IDS: &[&str] = &[
    "url",
    "body.binaryPath",
    "draft.proxyUrl",
    "body.contentType",
    "auth.token",
    "auth.username",
    "auth.password",
    "auth.key",
    "auth.value",
    "auth.tokenUrl",
    "auth.clientId",
    "auth.clientSecret",
    "auth.scope",
    "auth.grant",
    "auth.clientAuth",
    "auth.authUrl",
    "auth.audience",
    "auth.redirectUri",
    "auth.tokenPrefix",
    "auth.code",
    "auth.accessToken",
    "auth.accessKeyId",
    "auth.sessionToken",
    "auth.region",
    "auth.service",
    "auth.expiresIn",
    "auth.serverName",
    "soap.action",
    "soap.envelope",
];

fn var_completion_input(id: &str) -> bool {
    if VAR_COMPLETION_IDS.contains(&id) {
        return true;
    }
    if id == "body.content" {
        return true;
    }
    if id.starts_with("body-key-") || id.starts_with("body-val-") {
        return true;
    }
    if id.starts_with("assertion-") {
        return !(id.ends_with("-name") || id.ends_with("-path") || id.ends_with("-value"));
    }
    let Some(rest) = id
        .strip_prefix("headers:")
        .or_else(|| id.strip_prefix("query:"))
    else {
        return false;
    };
    rest.ends_with(":key") || rest.ends_with(":value")
}

/// Resolve the exact `Intent` for a completed input id without access to a snapshot.
fn input_binding_for(id: &str) -> InputBinding {
    if let Some((target, tail)) = id.split_once(':')
        && let Some((row_id, field)) = tail.rsplit_once(':')
        && matches!(target, "headers" | "query")
    {
        return InputBinding::RowField {
            target: target.to_string(),
            row_id: row_id.to_string(),
            field: field.to_string(),
        };
    }
    if let Some(rest) = id.strip_prefix("body-key-") {
        return InputBinding::RowField {
            target: "body".into(),
            row_id: rest.to_string(),
            field: "key".into(),
        };
    }
    if let Some(rest) = id.strip_prefix("body-val-") {
        return InputBinding::RowField {
            target: "body".into(),
            row_id: rest.to_string(),
            field: "value".into(),
        };
    }
    if let Some(rest) = id.strip_prefix("assertion-") {
        if let Some(row_id) = rest.strip_suffix("-name") {
            return InputBinding::RowField {
                target: "assertions".into(),
                row_id: row_id.to_string(),
                field: "name".into(),
            };
        }
        if let Some(row_id) = rest.strip_suffix("-path") {
            return InputBinding::RowField {
                target: "assertions".into(),
                row_id: row_id.to_string(),
                field: "path".into(),
            };
        }
        if let Some(row_id) = rest.strip_suffix("-value") {
            return InputBinding::RowField {
                target: "assertions".into(),
                row_id: row_id.to_string(),
                field: "value".into(),
            };
        }
        return InputBinding::RowField {
            target: "assertions".into(),
            row_id: rest.to_string(),
            field: "expression".into(),
        };
    }
    match id {
        "url" => InputBinding::Url,
        "draft.name" => InputBinding::DraftName,
        "body.content" => InputBinding::BodyContent,
        "body.query" => InputBinding::DraftPath("body.query".into()),
        "body.variables" => InputBinding::DraftPath("body.variables".into()),
        "body.contentType" => InputBinding::DraftPath("body.contentType".into()),
        "body.binaryPath" => InputBinding::DraftPath("body.binaryPath".into()),
        "search.input" => InputBinding::Search,
        "find" => InputBinding::Find,
        "tab.rename" => InputBinding::TabRename,
        _ => {
            if let Some(path) = id.strip_prefix("draft.") {
                InputBinding::DraftPath(path.to_string())
            } else if let Some(key) = id.strip_prefix("modal:") {
                InputBinding::Modal(key.to_string())
            } else if let Some(key) = id.strip_prefix("setting:") {
                InputBinding::Setting(key.to_string())
            } else if let Some(rest) = id.strip_prefix("envv:")
                && let Some((env_id, tail)) = rest.split_once(':')
                && let Some((row_id, cell)) = tail.rsplit_once(':')
            {
                InputBinding::EnvRow {
                    env_id: env_id.to_string(),
                    field: "variables".into(),
                    row_id: row_id.to_string(),
                    cell: cell.to_string(),
                }
            } else if let Some(rest) = id.strip_prefix("envh:")
                && let Some((env_id, tail)) = rest.split_once(':')
                && let Some((row_id, cell)) = tail.rsplit_once(':')
            {
                InputBinding::EnvRow {
                    env_id: env_id.to_string(),
                    field: "headers".into(),
                    row_id: row_id.to_string(),
                    cell: cell.to_string(),
                }
            } else if let Some(rest) = id.strip_prefix("env:")
                && let Some((env_id, key)) = rest.split_once(':')
            {
                InputBinding::EnvVar {
                    env_id: env_id.to_string(),
                    key: key.to_string(),
                    secret: false,
                }
            } else {
                InputBinding::DraftPath(id.to_string())
            }
        }
    }
}

const ROW_INPUT_TARGETS: &[(&str, &str, &str)] = &[
    ("headers", "headers", "headers"),
    ("query", "query", "query"),
    ("body", "body.items", "body"),
    ("assertions", "assertions", "assertions"),
];

/// Stable input ids shared by the editor widgets and the spec registry.
/// Body form rows and assertion rows use the fixed id families requested by
/// the page spec (`body-key-*`, `body-val-*`, `assertion-*`).
pub(crate) fn row_input_id(target: &str, row_id: &str, field: &str) -> String {
    match (target, field) {
        ("body", "key") => format!("body-key-{row_id}"),
        ("body", "value") => format!("body-val-{row_id}"),
        ("assertions", "expression") => format!("assertion-{row_id}"),
        ("assertions", "name") => format!("assertion-{row_id}-name"),
        ("assertions", "path") => format!("assertion-{row_id}-path"),
        ("assertions", "value") => format!("assertion-{row_id}-value"),
        _ => format!("{target}:{row_id}:{field}"),
    }
}

fn collect_input_specs(snap: &WorkspaceSnapshot) -> Vec<InputSpec> {
    let mut specs: Vec<InputSpec> = Vec::new();
    macro_rules! push {
        ($id:expr, $value:expr, $multiline:expr, $sync:expr, $binding:expr) => {{
            let id: String = $id;
            specs.push(InputSpec {
                placeholder: placeholder_for(&id),
                id,
                value: $value,
                multiline: $multiline,
                sync: $sync,
                binding: $binding,
            });
        }};
    }
    let draft = &snap.draft;

    push!(
        "url".into(),
        string_at(draft, "url"),
        false,
        true,
        InputBinding::Url
    );
    push!(
        "draft.name".into(),
        string_at(draft, "name"),
        false,
        true,
        InputBinding::DraftName
    );
    push!(
        "draft.description".into(),
        string_at(draft, "description"),
        false,
        true,
        InputBinding::DraftPath("description".into())
    );
    push!(
        "draft.folder".into(),
        string_at(draft, "folder"),
        false,
        true,
        InputBinding::DraftPath("folder".into())
    );
    push!(
        "body.contentType".into(),
        string_at(draft, "body.contentType"),
        false,
        true,
        InputBinding::DraftPath("body.contentType".into())
    );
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
        push!(id.into(), string_at(draft, path), multiline, true, binding);
    }
    for (id, path, multiline) in [
        ("draft.preScript", "preScript", true),
        ("draft.postScript", "postScript", true),
        ("draft.timeoutSecs", "timeoutSecs", false),
        ("draft.proxyUrl", "proxyUrl", false),
        ("draft.mqtt.host", "mqtt.host", false),
        ("draft.mqtt.port", "mqtt.port", false),
        ("draft.mqtt.path", "mqtt.path", false),
        ("draft.mqtt.clientId", "mqtt.clientId", false),
        ("draft.mqtt.username", "mqtt.username", false),
        ("draft.mqtt.password", "mqtt.password", false),
        ("draft.mqtt.topic", "mqtt.topic", false),
        ("draft.mqtt.qos", "mqtt.qos", false),
    ] {
        push!(
            id.into(),
            string_at(draft, path),
            multiline,
            true,
            InputBinding::DraftPath(path.into())
        );
    }
    for (id, path) in [
        ("soap.action", "soap.soapAction"),
        ("soap.envelope", "soap.envelope"),
    ] {
        push!(
            id.into(),
            string_at(draft, path),
            id == "soap.envelope",
            true,
            InputBinding::DraftPath(path.into())
        );
    }
    for field in [
        "token",
        "username",
        "password",
        "key",
        "value",
        "tokenUrl",
        "clientId",
        "clientSecret",
        "scope",
        "grant",
        "clientAuth",
        "authUrl",
        "audience",
        "redirectUri",
        "tokenPrefix",
        "code",
        "accessToken",
        "accessKeyId",
        "secretAccessKey",
        "sessionToken",
        "region",
        "service",
        "expiresIn",
        "passphrase",
        "minTlsVersion",
        "serverName",
        "location",
    ] {
        let id = format!("auth.{field}");
        let value = match draft.get("auth").and_then(|a| a.get(field)) {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Number(number)) => number.to_string(),
            Some(Value::Bool(flag)) => flag.to_string(),
            _ => String::new(),
        };
        push!(
            id,
            value,
            false,
            true,
            InputBinding::DraftPath(format!("auth.{field}"))
        );
    }
    for field in ["certPem", "keyPem", "caPem", "p12Base64"] {
        let id = format!("auth.{field}");
        push!(
            id,
            string_at(draft, &format!("auth.{field}")),
            true,
            true,
            InputBinding::DraftPath(format!("auth.{field}"))
        );
    }
    for (target, arr_path, row_target) in ROW_INPUT_TARGETS {
        let rows = value_at(draft, arr_path)
            .as_array()
            .cloned()
            .unwrap_or_default();
        for row in &rows {
            let row_id = row
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if row_id.is_empty() {
                continue;
            }
            if *target == "assertions" {
                let materialized = crate::assertion_tools::materialize_assertion(row);
                let source = materialized
                    .get("source")
                    .and_then(Value::as_str)
                    .unwrap_or("status");
                let op = materialized
                    .get("op")
                    .and_then(Value::as_str)
                    .unwrap_or("eq");
                let path_placeholder = crate::assertion_tools::source_path_label(source);
                let value_placeholder = if crate::assertion_tools::op_needs_value(op) {
                    "期望值"
                } else {
                    "无需填值"
                };
                for field in ["expression", "name", "path", "value"] {
                    let id = row_input_id(target, &row_id, field);
                    let value = if field == "expression" {
                        string_at(row, field)
                    } else {
                        string_at(&materialized, field)
                    };
                    let placeholder = match field {
                        "name" => placeholder_for(&id),
                        "path" => path_placeholder.to_string(),
                        "value" => value_placeholder.to_string(),
                        _ => placeholder_for(&id),
                    };
                    specs.push(InputSpec {
                        placeholder,
                        id,
                        value,
                        multiline: false,
                        sync: true,
                        binding: InputBinding::RowField {
                            target: row_target.to_string(),
                            row_id: row_id.clone(),
                            field: field.to_string(),
                        },
                    });
                }
                continue;
            }
            for field in ["key", "value"] {
                let id = row_input_id(target, &row_id, field);
                let value = string_at(row, field);
                push!(
                    id,
                    value,
                    false,
                    true,
                    InputBinding::RowField {
                        target: row_target.to_string(),
                        row_id: row_id.clone(),
                        field: field.to_string(),
                    }
                );
            }
        }
        // Web tables always render one trailing placeholder row; its inputs
        // exist up front and promote the row on first edit.
        let body_form = *target == "body"
            && matches!(
                value_at(draft, "body.type").as_str(),
                Some("formUrlEncoded" | "formData" | "form-urlencoded" | "form-data")
            );
        if matches!(*target, "query" | "headers") || body_form {
            let placeholder_id = crate::workspace::placeholder_row_id(&rows);
            for field in ["key", "value"] {
                let id = row_input_id(target, &placeholder_id, field);
                push!(
                    id,
                    String::new(),
                    false,
                    true,
                    InputBinding::RowField {
                        target: row_target.to_string(),
                        row_id: placeholder_id.clone(),
                        field: field.to_string(),
                    }
                );
            }
        }
    }
    if let Some(envs) = snap.snapshot.get("environments").and_then(Value::as_array) {
        for env in envs.clone() {
            let env_id = env
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            for var in env
                .get("variables")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let key = var
                    .get("key")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if key.is_empty() {
                    continue;
                }
                let secret = var.get("secret").and_then(Value::as_bool).unwrap_or(false);
                let value = if secret {
                    String::new()
                } else {
                    string_at(var, "value")
                };
                let id = format!("env:{env_id}:{key}");
                push!(
                    id,
                    value,
                    false,
                    !secret,
                    InputBinding::EnvVar {
                        env_id: env_id.clone(),
                        key,
                        secret,
                    }
                );
            }
        }
    }
    // Environment management modal: KV table row inputs (variables + global
    // headers) for the currently selected environment, including one trailing
    // placeholder row per table (Web KeyValueTable semantics).
    if let Some(envs) = snap.snapshot.get("environments").and_then(Value::as_array) {
        let selected = snap
            .modal_fields
            .get("env.selected")
            .cloned()
            .unwrap_or_default();
        let active = snap
            .snapshot
            .get("activeEnvironmentId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let chosen = if !selected.is_empty()
            && envs
                .iter()
                .any(|env| env.get("id").and_then(Value::as_str) == Some(selected.as_str()))
        {
            Some(selected)
        } else if !active.is_empty()
            && envs
                .iter()
                .any(|env| env.get("id").and_then(Value::as_str) == Some(active.as_str()))
        {
            Some(active)
        } else {
            envs.first()
                .and_then(|env| env.get("id"))
                .and_then(Value::as_str)
                .map(str::to_string)
        };
        if let Some(env_id) = chosen
            && let Some(env) = envs
                .iter()
                .find(|env| env.get("id").and_then(Value::as_str) == Some(env_id.as_str()))
        {
            for (field, prefix) in [("variables", "envv"), ("headers", "envh")] {
                let rows = env
                    .get(field)
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                for row in &rows {
                    let Some(row_id) = row.get("id").and_then(Value::as_str) else {
                        continue;
                    };
                    if row_id.is_empty() {
                        continue;
                    }
                    let secret = row.get("secret").and_then(Value::as_bool).unwrap_or(false);
                    for cell in ["key", "value"] {
                        let id = if prefix == "envv" {
                            env_manager::env_row_value_input(&env_id, row_id, cell)
                        } else {
                            env_manager::env_header_input(&env_id, row_id, cell)
                        };
                        let raw = string_at(row, cell);
                        let (value, sync) = if cell == "value" && secret {
                            (String::new(), false)
                        } else {
                            (raw, true)
                        };
                        push!(
                            id,
                            value,
                            false,
                            sync,
                            InputBinding::EnvRow {
                                env_id: env_id.clone(),
                                field: field.into(),
                                row_id: row_id.to_string(),
                                cell: cell.into(),
                            }
                        );
                    }
                }
                let placeholder_id = crate::workspace::placeholder_row_id(&rows);
                for cell in ["key", "value"] {
                    let id = if prefix == "envv" {
                        env_manager::env_row_value_input(&env_id, &placeholder_id, cell)
                    } else {
                        env_manager::env_header_input(&env_id, &placeholder_id, cell)
                    };
                    push!(
                        id,
                        String::new(),
                        false,
                        true,
                        InputBinding::EnvRow {
                            env_id: env_id.clone(),
                            field: field.into(),
                            row_id: placeholder_id.clone(),
                            cell: cell.into(),
                        }
                    );
                }
            }
        }
    }
    let selected_model = snap.selected_model.clone().or_else(|| {
        snap.snapshot
            .get("dataModels")
            .and_then(Value::as_array)
            .and_then(|l| l.first())
            .and_then(|m| m.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string)
    });
    if let Some(id) = selected_model
        && let Some(model) = snap
            .snapshot
            .get("dataModels")
            .and_then(Value::as_array)
            .and_then(|list| {
                list.iter()
                    .find(|m| m.get("id").and_then(Value::as_str) == Some(id.as_str()))
            })
            .cloned()
    {
        push!(
            "model.name".into(),
            string_at(&model, "name"),
            false,
            true,
            InputBinding::ModelField {
                id: id.clone(),
                field: "name".into()
            }
        );
        push!(
            "model.description".into(),
            string_at(&model, "description"),
            false,
            true,
            InputBinding::ModelField {
                id: id.clone(),
                field: "description".into()
            }
        );
        push!(
            "model.schema".into(),
            string_at(&model, "schemaText"),
            true,
            true,
            InputBinding::ModelField {
                id,
                field: "schemaText".into()
            }
        );
    }
    let selected_doc = snap.selected_doc.clone().or_else(|| {
        snap.snapshot
            .get("docPages")
            .and_then(Value::as_array)
            .and_then(|l| l.first())
            .and_then(|m| m.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string)
    });
    if let Some(id) = selected_doc
        && let Some(page) = snap
            .snapshot
            .get("docPages")
            .and_then(Value::as_array)
            .and_then(|list| {
                list.iter()
                    .find(|m| m.get("id").and_then(Value::as_str) == Some(id.as_str()))
            })
            .cloned()
    {
        for (field, multiline) in [
            ("title", false),
            ("slug", false),
            ("group", false),
            ("body", true),
        ] {
            let input_id = format!("doc.{field}");
            push!(
                input_id,
                string_at(&page, field),
                multiline,
                true,
                InputBinding::DocField {
                    id: id.clone(),
                    field: field.into()
                }
            );
        }
    }
    if let Some(tab_id) = &snap.renaming_tab
        && let Some(tab) = snap.tabs.iter().find(|tab| &tab.id == tab_id)
    {
        let value = snap
            .modal_fields
            .get("tab.rename")
            .cloned()
            .unwrap_or_else(|| tab.name.clone());
        push!(
            "tab.rename".into(),
            value,
            false,
            true,
            InputBinding::TabRename
        );
    }
    push!(
        "find".into(),
        snap.find_query.clone(),
        false,
        true,
        InputBinding::Find
    );
    push!(
        "search.input".into(),
        snap.search_query.clone(),
        false,
        true,
        InputBinding::Search
    );
    for key in [
        "oas.path",
        "oas.method",
        "oas.summary",
        "oas.operationId",
        "oas.folder",
        "oas.description",
        "oas.operationExtra",
        "oas.schemaName",
        "oas.schemaText",
        "oas.infoTitle",
        "oas.infoVersion",
        "oas.infoDescription",
        "oas.serverUrl",
    ] {
        let multiline = matches!(key, "oas.operationExtra" | "oas.schemaText");
        let value = snap.modal_fields.get(key).cloned().unwrap_or_default();
        push!(
            format!("modal:{key}"),
            value,
            multiline,
            true,
            InputBinding::Modal(key.to_string())
        );
    }
    let settings = snap
        .snapshot
        .get("settings")
        .cloned()
        .unwrap_or_else(|| json!({}));
    for key in SETTING_INPUT_KEYS {
        let draft_key = format!("settingDraft.{key}");
        let value = match snap.modal_fields.get(&draft_key) {
            Some(text) => text.clone(),
            None => match value_at(&settings, key) {
                Value::Bool(flag) => flag.to_string(),
                Value::Number(num) => num.to_string(),
                Value::String(text) => text.clone(),
                _ => String::new(),
            },
        };
        let multiline = matches!(*key, "globalPreScript" | "globalPostScript");
        push!(
            format!("setting:{key}"),
            value,
            multiline,
            true,
            InputBinding::Setting((*key).to_string())
        );
    }
    for (key, default) in MODAL_INPUT_KEYS {
        let value = snap
            .modal_fields
            .get(*key)
            .cloned()
            .unwrap_or_else(|| (*default).to_string());
        let multiline = widgets::is_textarea_key(key);
        push!(
            format!("modal:{key}"),
            value,
            multiline,
            true,
            InputBinding::Modal((*key).to_string())
        );
    }
    let body_kind = value_at(draft, "body.type")
        .as_str()
        .unwrap_or("none")
        .to_string();
    let bulk_format = snap
        .modal_fields
        .get("bulk.format")
        .map(String::as_str)
        .unwrap_or("kv");
    for item in specs.iter_mut() {
        match item.id.as_str() {
            "body.content" => {
                item.placeholder = match body_kind.as_str() {
                    "json" => "{\n  \"key\": \"value\"\n}".into(),
                    "raw" => "原始请求体".into(),
                    _ => String::new(),
                };
            }
            "body.contentType" => {
                item.placeholder = if body_kind == "binary" {
                    "application/octet-stream".into()
                } else {
                    "text/plain".into()
                };
            }
            "modal:bulk.text" if snap.modal == "bulk-edit-rows" => {
                item.placeholder = match bulk_format {
                    "json" => "{\n  \"page\": 1,\n  \"keyword\": \"abc\"\n}".into(),
                    "desc" => "page: 1: 页码\nkeyword: abc: 搜索关键字".into(),
                    _ => "page: 1\nkeyword: abc".into(),
                };
            }
            _ => {}
        }
    }
    specs.extend(sse_view::input_specs(snap));
    specs.extend(code_view::input_specs(snap));
    specs.extend(case_views::input_specs(snap));
    specs.extend(api_doc_view::input_specs(snap));
    specs
}

// ---------------------------------------------------------------------------
// Topbar / tabs / detail tabs / split / console / status
// ---------------------------------------------------------------------------

fn top_icon_button(
    cx: &Cx<'_>,
    id: &'static str,
    name: IconName,
    active: bool,
    tip: gpui_kit::SharedString,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> gpui_kit::AnyElement {
    widgets::icon_button(cx, id, name, 28., 14., active, Some(tip), make)
}

fn top_chip(
    cx: &Cx<'_>,
    id: &'static str,
    name: Option<IconName>,
    text: impl Into<gpui_kit::SharedString>,
    tip: gpui_kit::SharedString,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> impl gpui_kit::IntoElement {
    let p = palette(cx.mode);
    let handler = widgets::on_intent(cx, make);
    let raw: gpui_kit::SharedString = text.into();
    let hover = p.hover;
    div()
        .id(id)
        .h(px(28.))
        .px(px(9.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(7.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .hover(move |style| style.bg(hover))
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
        })
        .on_click(
            move |_: &gpui_kit::ClickEvent, _: &mut Window, _: &mut gpui_kit::App| {
                if let Some(h) = &handler {
                    h();
                }
            },
        )
        .when_some(name, |el, icon_name| {
            el.child(widgets::icon(icon_name, 14., p.ink_soft))
        })
        .child(widgets::label(raw, 11., p.ink_soft))
}

/// Web topbar view labels (`VIEW_LABELS` + `core.view.*`).
pub fn view_display_label(cx: &Cx<'_>) -> String {
    match cx.view {
        SideView::Apis => cx.t("core.view.apis"),
        SideView::Cases => cx.t("core.view.cases"),
        SideView::Scenarios => cx.t("core.view.scenarios"),
        SideView::Suites => cx.t("shell.suites"),
        SideView::OpenApi => "OpenAPI".into(),
        SideView::Models => cx.t("core.view.models"),
        SideView::Docs => cx.t("core.view.docs"),
        SideView::History => cx.t("core.view.history"),
    }
}

pub fn topbar(cx: &Cx<'_>) -> gpui_kit::Stateful<Div> {
    let p = palette(cx.mode);
    let project_name = cx
        .snap
        .project
        .get("title")
        .and_then(Value::as_str)
        .or_else(|| cx.snap.project.get("name").and_then(Value::as_str))
        .unwrap_or("默认项目")
        .to_string();
    let env_name = cx
        .snap
        .snapshot
        .get("activeEnvironmentId")
        .and_then(Value::as_str)
        .and_then(|id| {
            cx.snap
                .snapshot
                .get("environments")
                .and_then(Value::as_array)
                .and_then(|envs| {
                    envs.iter()
                        .find(|e| e.get("id").and_then(Value::as_str) == Some(id))
                })
                .and_then(|e| e.get("name"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| cx.t("shell.noEnv"));
    let count: usize = cx
        .snap
        .snapshot
        .get("collections")
        .and_then(Value::as_array)
        .map(|cols| {
            cols.iter()
                .map(|c| {
                    c.get("items")
                        .and_then(Value::as_array)
                        .map(Vec::len)
                        .unwrap_or(0)
                })
                .sum()
        })
        .unwrap_or(0);
    let count_text = cx
        .t("core.requestCount")
        .replace("{count}", &count.to_string());
    let env_x = cx.window_width - 260.;
    div()
        .h(px(52.))
        .flex()
        .items_center()
        .gap(px(14.))
        .pl(px(14.))
        .pr(px(12.))
        .flex_shrink_0()
        .border_b_1()
        .border_color(p.border)
        .bg(p.surface)
        .id("reqora-topbar")
        .role(Role::Toolbar)
        .aria_label("Reqora")
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(widgets::brand_mark(30.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(widgets::text("Reqora", 13., p.ink, FontWeight::BOLD))
                        .child(widgets::label(cx.t("core.brand.tagline"), 10., p.ink_faint)),
                ),
        )
        .child(
            div()
                .pl(px(14.))
                .border_l_1()
                .border_color(p.border)
                .flex()
                .items_center()
                .gap(px(8.))
                .child(widgets::clickable(
                    cx,
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .rounded(px(5.))
                        .px(px(4.))
                        .py(px(2.))
                        .child(widgets::raw_label(project_name, 11., p.ink_soft))
                        .child(widgets::icon(IconName::ChevronDown, 12., p.ink_faint)),
                    || {
                        Intent::OpenContextMenu(
                            Box::new(self::context_menu::ContextMenuTarget::ProjectPicker {
                                width: 320.,
                            }),
                            12.,
                            54.,
                        )
                    },
                ))
                .child(widgets::text("/", 11., p.ink_faint, FontWeight::NORMAL))
                .child(widgets::text(
                    view_display_label(cx),
                    11.,
                    p.ink_faint,
                    FontWeight::NORMAL,
                ))
                .child(widgets::mini_badge(count_text, &p)),
        )
        .child(widgets::clickable_tip(
            cx,
            div()
                .ml(px(8.))
                .h(px(28.))
                .px(px(9.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(7.))
                .border_1()
                .border_color(p.border)
                .bg(p.surface)
                .child(widgets::icon(IconName::Search, 14., p.ink_faint))
                .child(widgets::label(cx.t("core.search"), 11., p.ink_soft))
                .child(widgets::kbd("⌘K", &p)),
            "reqora-search",
            cx.t("core.search.title"),
            || Intent::OpenModal("search".into()),
        ))
        .child(
            div()
                .ml_auto()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(widgets::label(cx.t("core.environment"), 10., p.ink_faint))
                .child(widgets::gpui_badge(cx))
                .child(widgets::clickable(
                    cx,
                    div()
                        .h(px(28.))
                        .min_w(px(96.))
                        .max_w(px(180.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .rounded(px(7.))
                        .border_1()
                        .border_color(p.border)
                        .bg(p.surface)
                        .child(widgets::icon(IconName::Globe, 14., p.ink_faint))
                        .child(div().flex_1().min_w(px(0.)).child(widgets::raw_label(
                            env_name.clone(),
                            11.,
                            if env_name == cx.t("shell.noEnv") {
                                p.ink_faint
                            } else {
                                p.ink_soft
                            },
                        )))
                        .child(widgets::icon(IconName::ChevronDown, 12., p.ink_faint)),
                    move || {
                        Intent::OpenContextMenu(
                            Box::new(self::context_menu::ContextMenuTarget::EnvPicker {
                                width: 248.,
                                estimated_height: 120.,
                            }),
                            env_x,
                            54.,
                        )
                    },
                ))
                .child(div().mx(px(4.)).h(px(16.)).w(px(1.)).bg(p.border))
                .child(top_chip(
                    cx,
                    "reqora-import",
                    Some(IconName::Upload),
                    cx.t("core.import"),
                    cx.t("core.import.title").into(),
                    || Intent::OpenModal("import-export".into()),
                ))
                .child(top_chip(
                    cx,
                    "reqora-export",
                    Some(IconName::Download),
                    cx.t("core.export"),
                    cx.t("core.export.title").into(),
                    || Intent::OpenModal("import-export".into()),
                ))
                .child(top_icon_button(
                    cx,
                    "reqora-console",
                    IconName::Monitor,
                    cx.show_console,
                    if cx.show_console {
                        cx.t("core.console.close")
                    } else {
                        cx.t("core.console.open")
                    }
                    .into(),
                    || Intent::ToggleConsole,
                ))
                .child(top_icon_button(
                    cx,
                    "reqora-theme-toggle",
                    if cx.mode == ThemeMode::Dark {
                        IconName::Sun
                    } else {
                        IconName::Moon
                    },
                    false,
                    cx.t(if cx.mode == ThemeMode::Dark {
                        "core.theme.toLight"
                    } else {
                        "core.theme.toDark"
                    })
                    .into(),
                    || Intent::ToggleTheme,
                ))
                .child(top_chip(
                    cx,
                    "reqora-lang",
                    Some(IconName::Languages),
                    cx.lang().code().to_uppercase(),
                    cx.t("core.lang.title").into(),
                    {
                        let next_lang = cx.lang().toggle().code().to_string();
                        move || Intent::UpdateSettings("lang".into(), next_lang.clone())
                    },
                ))
                .child(top_chip(
                    cx,
                    "reqora-ai",
                    Some(IconName::Sparkles),
                    cx.t("core.aiGenerate"),
                    cx.t("core.aiGenerate.title").into(),
                    || Intent::OpenModal("ai-generate".into()),
                ))
                .child(top_icon_button(
                    cx,
                    "reqora-grpc",
                    IconName::Network,
                    false,
                    cx.t("core.grpc.title").into(),
                    || Intent::OpenModal("grpc".into()),
                ))
                .child(top_icon_button(
                    cx,
                    "reqora-mcp",
                    IconName::Plug,
                    false,
                    "MCP".into(),
                    || Intent::OpenModal("mcp".into()),
                ))
                .child(top_icon_button(
                    cx,
                    "reqora-trash",
                    IconName::Trash,
                    false,
                    cx.t("core.trash.title").into(),
                    || Intent::OpenModal("trash".into()),
                ))
                .child(top_icon_button(
                    cx,
                    "reqora-settings",
                    IconName::Settings2,
                    false,
                    cx.t("shell.settings").into(),
                    || Intent::OpenModal("settings".into()),
                )),
        )
}

pub fn tab_is_dragging(snap: &WorkspaceSnapshot, tab_id: &str) -> bool {
    snap.dragging_tab.as_deref() == Some(tab_id)
}

pub fn tab_is_renaming(snap: &WorkspaceSnapshot, tab_id: &str) -> bool {
    snap.renaming_tab.as_deref() == Some(tab_id)
}

pub fn tabs(cx: &Cx<'_>) -> gpui_kit::Stateful<Div> {
    let p = palette(cx.mode);
    let fallback: Vec<crate::state::OpenTab> = if cx.snap.tabs.is_empty() {
        vec![crate::state::OpenTab {
            id: cx
                .snap
                .draft
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("draft")
                .to_string(),
            kind: "request".into(),
            name: cx
                .snap
                .draft
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("未命名请求")
                .to_string(),
            method: cx
                .snap
                .draft
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("GET")
                .to_string(),
            dirty: false,
            frozen: false,
        }]
    } else {
        Vec::new()
    };
    let display_tabs: &[crate::state::OpenTab] = if fallback.is_empty() {
        &cx.snap.tabs
    } else {
        &fallback
    };
    let mut row = div()
        .h(px(39.))
        .flex()
        .items_stretch()
        .flex_shrink_0()
        .border_b_1()
        .border_color(p.border)
        .bg(p.surface_muted)
        .id("reqora-tab-list")
        .role(Role::TabList)
        .aria_label("标签页");
    for tab in display_tabs {
        let active = cx.snap.active_tab.as_deref() == Some(tab.id.as_str()) || !fallback.is_empty();
        let renaming = tab_is_renaming(cx.snap, &tab.id);
        let dragging = tab_is_dragging(cx.snap, &tab.id);
        let id = tab.id.clone();
        let close_id = id.clone();
        let drag_id = id.clone();
        let drop_id = id.clone();
        let group: gpui_kit::SharedString = format!("reqora-tab-{}", tab.id).into();
        let hover_bg = p.hover;
        let hover_faint = p.ink_faint;
        let mut cell = div()
            .relative()
            .h_full()
            .max_w(px(220.))
            .flex()
            .items_center()
            .gap(px(7.))
            .pl(px(12.))
            .pr(px(9.))
            .border_r_1()
            .border_color(p.border)
            .group(group.clone())
            .bg(if active { p.surface } else { p.surface_muted })
            .when(!active, |el| el.hover(move |style| style.bg(hover_bg)))
            .when(dragging, |el| el.bg(p.brand[0]).opacity(0.72))
            .when(active, |el| {
                el.child(
                    div()
                        .absolute()
                        .top(px(0.))
                        .left(px(0.))
                        .right(px(0.))
                        .h(px(2.))
                        .bg(p.brand[5]),
                )
            });
        let title = if renaming {
            div()
                .w(px(132.))
                .child(widgets::input_box(cx, "tab.rename", "接口名称", 24.))
        } else {
            div().child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .id(format!("tab-title-text-{}", tab.id))
                    .role(Role::Tab)
                    .aria_label(format!("{} {}", tab.method, tab.name))
                    .child(widgets::raw_text(
                        tab.method.clone(),
                        9.5,
                        crate::theme::method_color(&tab.method, cx.mode),
                        FontWeight::EXTRA_BOLD,
                    ))
                    .child(widgets::raw_text(
                        tab.name.clone(),
                        11.5,
                        if active { p.ink } else { hover_faint },
                        if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        },
                    ))
                    .when(tab.dirty, |el| {
                        el.child(div().w(px(5.)).h(px(5.)).rounded_full().bg(p.warn))
                    })
                    .when(tab.frozen, |el| {
                        el.child(widgets::pill("只读", p.ink_faint, p.surface))
                    }),
            )
        };
        let double_dispatch = cx.dispatch.clone();
        let double_id = tab.id.clone();
        cell = cell.child(widgets::clickable_double(
            cx,
            title,
            format!("tab-title-{}", tab.id),
            move || Intent::SetActiveTab(id.clone()),
            move |_, _, _| {
                if let Some(d) = &double_dispatch {
                    d(Intent::BeginTabRename(double_id.clone()));
                }
            },
        ));
        // Close stays hidden until the tab is hovered or active (`.wb-tab-close`).
        let close_handler = widgets::on_intent(cx, move || Intent::CloseTab(close_id.clone()));
        let close_tip: gpui_kit::SharedString = localize_text("关闭标签页 ⌘W").into();
        let danger = p.danger;
        let close = div()
            .w(px(16.))
            .h(px(16.))
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .opacity(if active { 1. } else { 0. })
            .when(!active, move |el| {
                el.group_hover(group, |style| style.opacity(1.))
            })
            .hover(move |style| style.bg(p.surface_sunken).border_color(danger))
            .id(format!("tab-close-{}", tab.id))
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(close_tip.clone()).build(window, cx)
            })
            .on_click(
                move |_: &gpui_kit::ClickEvent, _: &mut Window, _: &mut gpui_kit::App| {
                    if let Some(h) = &close_handler {
                        h();
                    }
                },
            )
            .child(widgets::icon(IconName::X, 11., p.ink_faint));
        cell = cell.child(close);
        let down = cx.dispatch.clone();
        let up = cx.dispatch.clone();
        let ctx = cx.dispatch.clone();
        let ctx_tab = crate::ui::context_menu::ContextMenuTarget::Tab {
            tab_id: tab.id.clone(),
            index: display_tabs
                .iter()
                .position(|t| t.id == tab.id)
                .unwrap_or(0),
            total: display_tabs.len(),
        };
        cell = cell
            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                if let Some(d) = &down {
                    d(Intent::BeginTabDrag(drag_id.clone()));
                }
            })
            .on_mouse_up(MouseButton::Left, move |_, _, _| {
                if let Some(d) = &up {
                    d(Intent::DropOnTab(drop_id.clone()));
                }
            })
            .on_mouse_down(MouseButton::Right, move |event, _, _| {
                crate::ui::context_menu::dispatch_open(&ctx, ctx_tab.clone(), event.position);
            });
        row = row.child(cell);
    }
    row = row.child(widgets::clickable_tip(
        cx,
        div()
            .h_full()
            .px(px(11.))
            .flex()
            .items_center()
            .child(widgets::icon(IconName::Plus, 13., p.ink_faint)),
        "tab-new",
        "新建请求 ⌘T",
        || Intent::NewRequest,
    ));
    row.child(
        div()
            .ml_auto()
            .pr(px(12.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(widgets::text(
                "⌘/Ctrl + Enter 发送",
                10.,
                p.ink_faint,
                FontWeight::NORMAL,
            ))
            .child(widgets::text("·", 10., p.ink_faint, FontWeight::NORMAL))
            .child(widgets::text(
                "⌘/Ctrl + S 保存",
                10.,
                p.ink_faint,
                FontWeight::NORMAL,
            )),
    )
}

pub fn detail_tab_icon(tab: DetailTab) -> IconName {
    match tab {
        DetailTab::Docs => IconName::FileText,
        DetailTab::Edit => IconName::Pencil,
        DetailTab::Debug => IconName::Play,
        DetailTab::History => IconName::Clock,
        DetailTab::Revisions => IconName::Layers,
        DetailTab::Benchmark => IconName::Gauge,
        DetailTab::Cases => IconName::FlaskConical,
        DetailTab::Mock => IconName::WandSparkles,
    }
}

pub fn detail_tabs(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let active_fg = if cx.mode == ThemeMode::Dark {
        p.brand[3]
    } else {
        p.brand[6]
    };
    let draft_id = cx
        .snap
        .draft
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let case_count = cx
        .snap
        .snapshot
        .get("cases")
        .and_then(Value::as_array)
        .map(|cases| {
            cases
                .iter()
                .filter(|case| case.get("requestId").and_then(Value::as_str) == Some(draft_id))
                .count()
        })
        .unwrap_or(0);
    let mut row = div()
        .min_h(px(38.))
        .flex()
        .items_center()
        .gap(px(2.))
        .flex_shrink_0()
        .border_b_1()
        .border_color(p.border)
        .bg(p.surface);
    for tab in DetailTab::ALL {
        let active = cx.detail_tab == tab;
        let fg = if active { active_fg } else { p.ink_faint };
        let mut cell = div()
            .h(px(38.))
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(12.))
            .border_b_2()
            .border_color(if active {
                p.brand[5]
            } else {
                p.surface.alpha(0.)
            })
            .child(widgets::icon(detail_tab_icon(tab), 14., fg))
            .child(widgets::text(tab.label(), 12., fg, FontWeight::MEDIUM));
        if tab == DetailTab::Cases && case_count > 0 {
            cell = cell.child(widgets::mini_badge(case_count.to_string(), &p));
        }
        row = row.child(widgets::clickable(cx, cell, move || {
            Intent::SetDetailTab(tab)
        }));
    }
    let split_tip: gpui_kit::SharedString = localize_text("左右分栏").into();
    let stacked_tip: gpui_kit::SharedString = localize_text("上下分栏").into();
    row.child(
        div()
            .ml_auto()
            .pr(px(8.))
            .flex()
            .items_center()
            .gap(px(4.))
            .child(widgets::icon_button(
                cx,
                "detail-layout-split",
                IconName::SquareSplitHorizontal,
                28.,
                14.,
                !cx.stacked,
                Some(split_tip),
                || Intent::SetSplitLayout(false),
            ))
            .child(widgets::icon_button(
                cx,
                "detail-layout-stacked",
                IconName::SquareSplitVertical,
                28.,
                14.,
                cx.stacked,
                Some(stacked_tip),
                || Intent::SetSplitLayout(true),
            )),
    )
}

/// Contextual sidebar width, persisted in `settings.sidebarWidth` so the
/// detail pane can be widened or narrowed by dragging the sidebar divider.
pub const SIDEBAR_DEFAULT_WIDTH: f32 = 272.;
pub const SIDEBAR_MIN_WIDTH: f32 = 240.;
pub const SIDEBAR_MAX_WIDTH: f32 = 440.;
/// Narrow icon rail to the left of the contextual sidebar.
pub const RAIL_WIDTH: f32 = 44.;

pub fn clamp_sidebar_width(width: f32) -> f32 {
    if width.is_finite() {
        width.clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH)
    } else {
        SIDEBAR_DEFAULT_WIDTH
    }
}

pub fn sidebar_width(snap: &WorkspaceSnapshot) -> f32 {
    snap.snapshot
        .get("settings")
        .and_then(|settings| settings.get("sidebarWidth"))
        .and_then(Value::as_f64)
        .map(|value| clamp_sidebar_width(value as f32))
        .unwrap_or(SIDEBAR_DEFAULT_WIDTH)
}

/// Split panel geometry: first pane size for a ratio and available extent,
/// with the ratio clamped to the same 0.2–0.8 range the workspace persists.
pub fn split_first_extent(ratio: f32, extent: f32) -> f32 {
    let clamped = crate::workspace::clamp_split_ratio(ratio);
    if extent <= 0. { 0. } else { extent * clamped }
}

/// Static drag clamp for the first pane: 20%–80% of the available extent with
/// a 200px minimum, so both panes stay usable in narrow windows.
pub fn split_drag_range(extent: f32) -> (f32, f32) {
    let extent = extent.max(320.);
    let min = (extent * crate::workspace::SPLIT_MIN_RATIO)
        .max(200.)
        .min(extent * 0.5);
    let max = (extent * crate::workspace::SPLIT_MAX_RATIO)
        .min(extent - 200.)
        .max(min + 1.);
    (min, max)
}

pub fn debug_split(cx: &Cx<'_>) -> gpui_kit::AnyElement {
    let dispatch = cx.dispatch.clone();
    let report_ratio = move |state: &gpui_kit::Entity<ResizableState>,
                             _window: &mut Window,
                             cx: &mut gpui_kit::App| {
        let sizes = state.read(cx).sizes();
        if sizes.len() >= 2 {
            let first: f32 = sizes[0].into();
            let total: f32 = sizes.iter().map(|size| f32::from(*size)).sum();
            if let Some(dispatch) = &dispatch {
                dispatch(Intent::SetSplitRatio(crate::workspace::split_ratio_of(
                    first, total,
                )));
            }
        }
    };
    if cx.stacked {
        let extent = (cx.window_height - 252.).max(320.);
        let (min, max) = split_drag_range(extent);
        let mut group = v_resizable("editor-response-split");
        if let Some(state) = cx.split_v {
            group = group.with_state(state);
        }
        group
            .child(
                resizable_panel()
                    .size(px(split_first_extent(cx.snap.split_ratio, extent)))
                    .size_range(px(min)..px(max))
                    .child(editor::request_editor(cx)),
            )
            .child(resizable_panel().child(response::response_viewer(cx)))
            .on_resize(report_ratio)
            .into_any_element()
    } else {
        let extent = (cx.window_width - 318.).max(420.);
        let (min, max) = split_drag_range(extent);
        let mut group = h_resizable("editor-response-split");
        if let Some(state) = cx.split_h {
            group = group.with_state(state);
        }
        group
            .child(
                resizable_panel()
                    .size(px(split_first_extent(cx.snap.split_ratio, extent)))
                    .size_range(px(min)..px(max))
                    .child(editor::request_editor(cx)),
            )
            .child(resizable_panel().child(response::response_viewer(cx)))
            .on_resize(report_ratio)
            .into_any_element()
    }
}

pub fn main_pane(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let mut col = div()
        .flex_1()
        .min_w(px(0.))
        .min_h(px(0.))
        .flex()
        .flex_col()
        .child(tabs(cx));
    if let Some(error) = &cx.snap.error {
        col = col.child(
            div()
                .px(px(12.))
                .py(px(6.))
                .border_b_1()
                .border_color(p.border)
                .bg(p.warn_soft)
                .flex()
                .items_center()
                .gap(px(8.))
                .child(widgets::raw_label(error.clone(), 10.5, p.warn))
                .child(div().ml_auto().child(widgets::clickable(
                    cx,
                    div().px(px(5.)).child(icon(IconName::X, 11., p.warn)),
                    || Intent::DismissError,
                ))),
        );
    }
    let case_tab = cx
        .snap
        .active_tab
        .as_deref()
        .and_then(|id| cx.snap.tabs.iter().find(|tab| tab.id == id))
        .is_some_and(|tab| tab.kind == "case");
    if case_tab {
        return col.child(case_views::case_editor(cx));
    }
    col = col.child(detail_tabs(cx));
    col = col.child(match cx.detail_tab {
        DetailTab::Debug | DetailTab::Edit => div().flex_1().min_h(px(0.)).child(debug_split(cx)),
        _ => detail::detail_content(cx),
    });
    col
}

/// Web `ConsolePanel` source filter chips, in the exact Web order.
const CONSOLE_SOURCES: [(&str, &str); 8] = [
    ("all", "response.console.all"),
    ("http", "response.console.source.http"),
    ("ws", "response.console.source.ws"),
    ("mock", "response.console.source.mock"),
    ("import", "response.console.source.import"),
    ("mqtt", "response.console.source.mqtt"),
    ("soap", "response.console.source.soap"),
    ("grpc", "response.console.source.grpc"),
];

/// Local `HH:MM:SS` aligned with Web's `toLocaleTimeString("zh-CN", { hour12: false })`.
/// Uses `date` with an explicit format string so no extra crate is needed; the
/// value is a pure timestamp display and never touches request execution.
fn console_time(ms: u64) -> String {
    let secs = (ms / 1000) as i64;
    let output = std::process::Command::new("date")
        .args(["-r", &secs.to_string(), "+%H:%M:%S"])
        .output();
    if let Ok(output) = output
        && output.status.success()
        && let Ok(text) = String::from_utf8(output.stdout)
    {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    let s = secs.unsigned_abs() % 86_400;
    format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
}

thread_local! {
    static CONSOLE_SCROLL: std::cell::RefCell<Option<gpui_kit::ScrollHandle>> = const { std::cell::RefCell::new(None) };
    static CONSOLE_LOG_MARK: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
}

/// Console log viewport with autoscroll-to-bottom. A single tracked
/// `ScrollHandle` is kept per UI thread so toggling autoscroll / appending new
/// log lines scrolls the next frame to the newest entry.
fn console_scroll(body: Div, autoscroll: bool, visible_count: usize) -> impl gpui_kit::IntoElement {
    let handle = CONSOLE_SCROLL.with(|cell| {
        let mut slot = cell.borrow_mut();
        slot.get_or_insert_with(gpui_kit::ScrollHandle::new).clone()
    });
    if autoscroll {
        let changed = CONSOLE_LOG_MARK.with(|mark| {
            let previous = mark.get();
            let next = visible_count;
            if previous != next {
                mark.set(next);
                true
            } else {
                false
            }
        });
        if changed {
            handle.scroll_to_bottom();
        }
    } else {
        CONSOLE_LOG_MARK.with(|mark| mark.set(visible_count));
    }
    div()
        .flex_1()
        .min_h(px(0.))
        .id("console-log-scroll")
        .overflow_y_scroll()
        .track_scroll(&handle)
        .child(body)
}

pub fn console(cx: &Cx<'_>) -> Div {
    if !cx.show_console {
        return div();
    }
    let p = palette(cx.mode);
    let filter = cx.snap.console_filter.as_str();
    let sources = &cx.snap.log_sources;
    let indices: Vec<usize> = (0..cx.snap.logs.len())
        .filter(|&i| filter == "all" || sources.get(i).map(String::as_str) == Some(filter))
        .collect();
    let empty = cx.t("response.console.empty");

    let mut body = div().flex_1().min_h(px(0.)).py(px(4.));
    if indices.is_empty() {
        body = body.child(
            widgets::label(empty, 10.5, p.ink_faint)
                .px(px(12.))
                .py(px(3.)),
        );
    } else {
        let skip = indices.len().saturating_sub(200);
        for i in indices.iter().skip(skip) {
            let line = cx.snap.logs[*i].clone();
            let src = sources.get(*i).map(String::as_str).unwrap_or("http");
            let src_label = cx.t(&format!("response.console.source.{src}"));
            let time = console_time(cx.snap.log_times.get(*i).copied().unwrap_or(0));
            let color = if src == "ws" { p.brand[6] } else { p.ink_faint };
            body = body.child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(1.5))
                    .font_family("Menlo")
                    .text_size(px(10.5))
                    .line_height(px(16.8))
                    .child(widgets::raw_label(time, 10.5, p.ink_faint))
                    .child(
                        div()
                            .px(px(5.))
                            .rounded(px(4.))
                            .bg(p.surface_sunken)
                            .child(widgets::raw_label(src_label, 9., color)),
                    )
                    .child(
                        div()
                            .min_w(px(0.))
                            .whitespace_normal()
                            .child(widgets::raw_label(line, 10.5, p.ink_soft)),
                    ),
            );
        }
    }
    let mut head = div()
        .h(px(28.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(8.))
        .border_b_1()
        .border_color(p.border)
        .bg(p.surface_muted)
        .px(px(10.))
        .child(widgets::text(
            cx.t("response.console.title"),
            10.,
            p.ink_soft,
            FontWeight::BOLD,
        ))
        .child(widgets::mini_badge(indices.len().to_string(), &p))
        .child(div().ml(px(8.)).flex().items_center().gap(px(2.)));
    for (key, label_key) in CONSOLE_SOURCES {
        let active = filter == key;
        let key_static: &'static str = match key {
            "all" => "all",
            "http" => "http",
            "ws" => "ws",
            "mock" => "mock",
            "import" => "import",
            "mqtt" => "mqtt",
            "soap" => "soap",
            _ => "grpc",
        };
        let chip = div()
            .px(px(8.))
            .py(px(2.))
            .rounded(px(999.))
            .text_size(px(10.))
            .text_color(if active { p.brand[6] } else { p.ink_faint })
            .bg(if active {
                p.brand[0]
            } else {
                p.surface.alpha(0.)
            })
            .child(widgets::label(
                cx.t(label_key),
                10.,
                if active { p.brand[6] } else { p.ink_faint },
            ));
        head = head.child(widgets::clickable(cx, chip, move || {
            Intent::ConsoleFilter(key_static.into())
        }));
    }
    let autoscroll = cx.snap.console_autoscroll;
    let auto_check = widgets::clickable(
        cx,
        div()
            .flex()
            .items_center()
            .gap(px(5.))
            .child(icon(
                if autoscroll {
                    IconName::SquareCheck
                } else {
                    IconName::Square
                },
                10.,
                p.brand[6],
            ))
            .child(widgets::label(
                cx.t("response.console.autoScroll"),
                10.,
                p.ink_faint,
            )),
        move || Intent::ConsoleAutoscroll(!autoscroll),
    );
    let icon_action = |id: &'static str, name: IconName, tip: String, intent: Intent| {
        widgets::icon_button(cx, id, name, 24., 12., false, Some(tip.into()), move || {
            intent.clone()
        })
    };
    div()
        .h(px(200.))
        .flex_shrink_0()
        .flex()
        .flex_col()
        .border_t_1()
        .border_color(p.border)
        .bg(p.surface)
        .child(
            head.child(
                div()
                    .ml_auto()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(auto_check)
                    .child(icon_action(
                        "console-clear",
                        IconName::Trash,
                        cx.t("response.console.clear"),
                        Intent::ClearConsole,
                    ))
                    .child(icon_action(
                        "console-collapse",
                        IconName::ChevronDown,
                        cx.t("response.console.collapse"),
                        Intent::ToggleConsole,
                    ))
                    .child(icon_action(
                        "console-close",
                        IconName::X,
                        cx.t("response.console.close"),
                        Intent::ToggleConsole,
                    )),
            ),
        )
        .child(console_scroll(
            body,
            autoscroll && !indices.is_empty(),
            indices.len(),
        ))
}

pub const STATUS_SYNC_LABEL: &str = "同步 本机模式";

/// Dynamic status-bar sync label: local channel keeps the fixed local label;
/// Git channel reflects directory, busy/conflict/error and `git status`.
pub fn status_sync_label(snap: &WorkspaceSnapshot) -> String {
    if snap.sync_mode != "git" {
        return STATUS_SYNC_LABEL.to_string();
    }
    let mut parts: Vec<String> = vec!["同步 Git".into()];
    let dir = snap.git_dir.trim();
    if dir.is_empty() {
        parts.push("未配置目录".into());
    }
    if snap.git_busy {
        parts.push("同步中".into());
    }
    if !snap.git_conflicts.is_empty() {
        parts.push(format!("冲突 {}", snap.git_conflicts.len()));
    }
    if let Some(error) = snap
        .git_error
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        let redacted = crate::redact::redact_free_text(error);
        let short: String = redacted.chars().take(36).collect();
        parts.push(format!("错误: {short}"));
    }
    if let Some(status) = snap.git_status.as_ref() {
        let available = status
            .get("available")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let repo = status.get("repo").and_then(Value::as_bool).unwrap_or(false);
        if !available {
            parts.push(if status.get("error").is_some() {
                "Git 不可用".into()
            } else {
                "未检测到 git".into()
            });
        } else if !repo {
            parts.push("非 Git 仓库".into());
        } else {
            let branch = status
                .get("branch")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            if !branch.is_empty() {
                parts.push(format!("分支 {branch}"));
            }
            let dirty = status
                .get("dirty")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            parts.push(if dirty {
                "有未提交改动".into()
            } else {
                "工作区干净".into()
            });
            let changed = status
                .get("changedFiles")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            if changed > 0 {
                parts.push(format!("{} 文件", changed));
            }
        }
    } else if !dir.is_empty() {
        parts.push("状态未刷新".into());
    }
    if !dir.is_empty() {
        let name = std::path::Path::new(dir)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(dir);
        parts.push(name.to_string());
    }
    parts.join(" · ")
}

/// Web `App.tsx:243-280` tooltip for the status-bar sync indicator.
pub fn status_sync_tooltip(snap: &WorkspaceSnapshot, lang: Lang) -> String {
    let t = |key: &str| crate::i18n::t_for(lang, key);
    if snap.sync_mode == "git" {
        if snap.git_busy {
            return t("sync.status.syncing");
        }
        if snap.git_last_sync_at > 0 {
            let time = self::settings::fmt_time(snap.git_last_sync_at);
            return t("sync.status.lastAt").replace("{time}", &time);
        }
        return if snap.git_dir.trim().is_empty() {
            t("sync.status.noDir")
        } else {
            t("sync.status.never")
        };
    }
    if snap.sync_mode == "cloud" {
        let cloud = snap.snapshot.get("cloud");
        let cloud_last_import = cloud
            .and_then(|c| c.get("lastImportAt"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let project_id = cloud
            .and_then(|c| c.get("projectId"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if snap.cloud_busy {
            return t("shell.cloudSyncing");
        }
        if !project_id.is_empty() && cloud_last_import > 0 {
            let time = self::settings::fmt_time(cloud_last_import);
            return t("shell.cloudSyncAt").replace("{time}", &time);
        }
        if !project_id.is_empty() {
            return t("shell.cloudSyncPending");
        }
        return t("shell.loggedInNotBound");
    }
    String::new()
}

/// Visible sync label mounted in the status bar, matching Web's conditional
/// sync status span (`syncMode === "git"` or cloud logged in).
pub fn status_bar_sync_text(snap: &WorkspaceSnapshot) -> Option<String> {
    if snap.sync_mode == "git" || snap.sync_mode == "cloud" {
        Some(status_sync_label(snap))
    } else {
        None
    }
}

pub fn status_state_text(snap: &WorkspaceSnapshot) -> &'static str {
    if snap.is_sending {
        "发送中…"
    } else if snap.error.is_some() {
        "存在错误"
    } else {
        "已就绪"
    }
}

pub fn status_protocol_method(snap: &WorkspaceSnapshot) -> (String, String) {
    let protocol = snap
        .draft
        .get("protocol")
        .and_then(Value::as_str)
        .unwrap_or("http")
        .to_uppercase();
    let method = snap
        .draft
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("GET")
        .to_string();
    (protocol, method)
}

/// Web status-bar view label: `{VIEW_LABEL} · {kind}视图`.
pub fn status_view_kind_label(snap: &WorkspaceSnapshot, view: SideView) -> String {
    let kind = snap
        .active_tab
        .as_deref()
        .and_then(|id| snap.tabs.iter().find(|tab| tab.id == id))
        .map(|tab| {
            if tab.kind == "case" {
                "用例"
            } else {
                "接口"
            }
        })
        .unwrap_or("接口");
    let view_label = match view {
        SideView::Apis => "接口管理",
        SideView::Cases => "用例",
        SideView::Scenarios => "测试场景",
        SideView::Suites => "测试套件",
        SideView::OpenApi => "OpenAPI 设计器",
        SideView::Models => "数据模型",
        SideView::Docs => "接口文档",
        SideView::History => "执行历史",
    };
    format!("{view_label} · {kind}视图")
}

pub fn statusbar(cx: &Cx<'_>) -> gpui_kit::Stateful<Div> {
    let p = palette(cx.mode);
    let version = cx
        .snap
        .runtime
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or(env!("CARGO_PKG_VERSION"));
    let status_text = localize_text(status_state_text(cx.snap));
    let state_color = if cx.snap.error.is_some() {
        p.warn
    } else if cx.snap.is_sending {
        p.brand[6]
    } else {
        p.ok
    };
    let kind = cx
        .snap
        .active_tab
        .as_deref()
        .and_then(|id| cx.snap.tabs.iter().find(|tab| tab.id == id))
        .map(|tab| {
            if tab.kind == "case" {
                cx.t("shell.kindCase")
            } else {
                cx.t("shell.kindApi")
            }
        })
        .unwrap_or_else(|| cx.t("shell.kindApi"));
    let view_label = format!(
        "{} · {}",
        view_display_label(cx),
        cx.t("shell.viewSuffix").replace("{kind}", &kind)
    );
    let save_hint = cx.t("shell.shortcutSave").replace("{kind}", &kind);
    let halo: gpui_kit::Hsla = state_color.into();
    let sync_text = status_bar_sync_text(cx.snap);
    let sync_tip = status_sync_tooltip(cx.snap, cx.lang());
    div()
        .h(px(26.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(14.))
        .px(px(12.))
        .border_t_1()
        .border_color(p.border)
        .bg(p.surface)
        .id("reqora-statusbar")
        .role(Role::Status)
        .aria_label("Reqora 状态")
        .child(
            div()
                .w(px(7.))
                .h(px(7.))
                .rounded_full()
                .bg(state_color)
                .shadow(vec![
                    gpui_kit::BoxShadow::new(px(0.), px(0.), halo.alpha(0.13))
                        .spread_radius(px(3.)),
                ]),
        )
        .child(widgets::raw_text(
            format!("Reqora {version} · {status_text}"),
            10.,
            p.ink_faint,
            FontWeight::NORMAL,
        ))
        .child(widgets::gpui_badge(cx))
        .when(cx.snap.is_sending, |el| el.child(widgets::send_pulse(&p)))
        .when_some(sync_text, |el, text| {
            el.child(
                widgets::raw_label(text, 10., p.ink_faint)
                    .id("status-sync-label")
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(sync_tip.clone())
                            .build(window, cx)
                    }),
            )
        })
        .child(widgets::label(view_label, 10., p.ink_faint))
        .child(
            div()
                .ml_auto()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(widgets::label(cx.t("shell.shortcutSend"), 10., p.ink_faint))
                .child(widgets::label(
                    cx.t("shell.shortcutSearch"),
                    10.,
                    p.ink_faint,
                ))
                .child(widgets::label(save_hint, 10., p.ink_faint)),
        )
}

// ---------------------------------------------------------------------------
// Root view
// ---------------------------------------------------------------------------

pub struct AppView {
    workspace: crate::workspace::Workspace,
    refresh_subscribed: AtomicBool,
    inputs: HashMap<String, gpui_kit::Entity<InputState>>,
    textareas: HashMap<String, gpui_kit::Entity<TextareaState>>,
    input_subscriptions: HashMap<String, gpui_kit::Subscription>,
    textarea_subscriptions: HashMap<String, gpui_kit::Subscription>,
    sync_context: String,
    applied_mode: Option<ThemeMode>,
    applied_split_ratio: Option<f32>,
    applied_sidebar_width: Option<f32>,
    split_h: gpui_kit::Entity<ResizableState>,
    split_v: gpui_kit::Entity<ResizableState>,
    sidebar_split: gpui_kit::Entity<ResizableState>,
    focus_handle: gpui_kit::FocusHandle,
    modal_focus_handle: gpui_kit::FocusHandle,
    /// Id of the currently focused registered input (cached once per render
    /// from `sync_inputs`, so keystroke handlers locate it in O(1)).
    focused_input_id: Option<String>,
    applied_lang: Option<Lang>,
    var_highlight: usize,
    var_signature: String,
    var_dismissed: bool,
    /// Persistent scroll state for the right-click / dropdown context menu.
    /// Recreating this per render resets the offset on every frame, so long
    /// menus (e.g. folder move targets) could not scroll.
    context_menu_scroll: gpui_kit::ScrollHandle,
    /// Identifies the menu instance that owns `context_menu_scroll`; when the
    /// target or anchor changes, the scroll offset resets to the top.
    context_menu_scroll_key: Option<String>,
    _keystroke_subscription: Option<gpui_kit::Subscription>,
    _activation_subscription: Option<gpui_kit::Subscription>,
}

/// Anything that changes what the input registry represents (active tab,
/// draft identity, open modal, side view). When this changes, focused inputs
/// must also be refreshed from the new snapshot instead of keeping stale text.
fn input_sync_context(snap: &WorkspaceSnapshot) -> String {
    let draft_id = snap
        .draft
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let body_type = value_at(&snap.draft, "body.type").as_str().unwrap_or("");
    let bulk_format = snap
        .modal_fields
        .get("bulk.format")
        .map(String::as_str)
        .unwrap_or("");
    let script_inserted = snap
        .modal_fields
        .get("script.inserted")
        .map(String::as_str)
        .unwrap_or("");
    let assertions_sig = snap
        .draft
        .get("assertions")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .map(|row| {
                    let row = crate::assertion_tools::materialize_assertion(row);
                    format!(
                        "{}:{}:{}",
                        row.get("id").and_then(Value::as_str).unwrap_or_default(),
                        row.get("source").and_then(Value::as_str).unwrap_or(""),
                        row.get("op").and_then(Value::as_str).unwrap_or(""),
                    )
                })
                .collect::<Vec<_>>()
                .join(",")
        })
        .unwrap_or_default();
    format!(
        "{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}",
        snap.active_tab.as_deref().unwrap_or_default(),
        draft_id,
        snap.modal,
        snap.view,
        snap.settings_tab,
        snap.detail_tab,
        snap.editor_tab,
        snap.renaming_tab.as_deref().unwrap_or_default(),
        snap.lang,
        snap.modal_fields
            .get("env.selected")
            .map(String::as_str)
            .unwrap_or_default(),
        snap.modal_fields
            .get("env.view")
            .map(String::as_str)
            .unwrap_or_default(),
        body_type,
        bulk_format,
        script_inserted,
        assertions_sig,
    )
}

fn should_sync_input(sync: bool, focused: bool, context_changed: bool) -> bool {
    sync && (!focused || context_changed)
}

fn modal_allows_workspace_shortcut(modal: &str) -> bool {
    modal.is_empty()
}

fn modal_input_prefix(modal: &str) -> Option<&'static str> {
    match modal {
        "collection-create" => Some("modal:collection.create."),
        "collection-rename" => Some("modal:collection.rename."),
        "collection-folder-create" => Some("modal:collection.folder."),
        "folder-rename" => Some("modal:folder.rename."),
        "folder-config" => Some("modal:folder.config."),
        "collection-auth" => Some("modal:collection.auth."),
        "request-create" => Some("modal:request.create."),
        "request-rename" => Some("modal:request.rename."),
        "request-actions" => Some("modal:request."),
        "case-create" => Some("modal:case.create."),
        "case-edit" => Some("modal:case.edit."),
        "scenario-create" => Some("modal:scenario.create."),
        "scenario-edit" => Some("modal:scenario.edit."),
        "step-edit" => Some("modal:step."),
        "extract-add" => Some("modal:extract."),
        "dataset-edit" => Some("modal:dataset."),
        "suite-create" => Some("modal:suite.create."),
        "suite-edit" => Some("modal:suite.edit."),
        "model-generate" => Some("modal:model.gen."),
        "doc-create" => Some("modal:doc.create."),
        "mock-rule" => Some("modal:mock.rule."),
        "ai-generate" => Some("modal:ai."),
        "project-switcher" => Some("modal:project."),
        "curl-current" => Some("modal:curl."),
        "bulk-query" | "bulk-edit-rows" => Some("modal:bulk.text"),
        "bulk-edit" => Some("modal:bulk.method"),
        "script-save" => Some("modal:script.saveName"),
        "mcp" => Some("modal:mcp."),
        "grpc" => Some("modal:grpc."),
        _ => None,
    }
}

fn modal_input_ids(snap: &WorkspaceSnapshot) -> Vec<String> {
    let mode = snap.modal.as_str();
    let prefix = modal_input_prefix(mode);
    collect_input_specs(snap)
        .into_iter()
        .filter(|spec| match mode {
            "search" => spec.id == "search.input",
            "settings" => {
                spec.id.starts_with("setting:")
                    || spec.id == "modal:settings.search"
                    || spec.id == "modal:loginName"
                    || spec.id == "modal:loginPassword"
                    || spec.id.starts_with("modal:snippet.")
                    || spec.id.starts_with("modal:db.")
                    || spec.id == "modal:project.newName"
            }
            "environment" => {
                spec.id.starts_with("envv:")
                    || spec.id.starts_with("envh:")
                    || spec.id.starts_with("modal:env.")
            }
            "import-export" => {
                spec.id.starts_with("modal:import.") || spec.id.starts_with("modal:export.")
            }
            "sync-mode" => spec.id == "modal:gitSyncDir" || spec.id == "modal:gitCommitMessage",
            _ => prefix.is_some_and(|prefix| spec.id.starts_with(prefix)),
        })
        .map(|spec| spec.id)
        .collect()
}

/// S2: layout values to apply on this render. Returns `None` while the
/// workspace is still loading so the initial frame keeps its default geometry,
/// and re-emits the values whenever an external reload changes them.
pub fn persisted_layout_targets(
    snap: &WorkspaceSnapshot,
    applied_ratio: Option<f32>,
    applied_sidebar: Option<f32>,
) -> (Option<f32>, Option<f32>) {
    if snap.loading {
        return (None, None);
    }
    let ratio = crate::workspace::clamp_split_ratio(snap.split_ratio);
    let sidebar = RAIL_WIDTH + sidebar_width(snap);
    (
        (applied_ratio != Some(ratio)).then_some(ratio),
        (applied_sidebar != Some(sidebar)).then_some(sidebar),
    )
}

/// Convert a UTF-8 byte offset from `InputState::cursor()` / `TextareaState::cursor()`
/// into gpui-base's `Position` (line + Unicode scalar column). `position_to_offset`
/// uses `char_to_byte_idx`, so passing a raw byte offset (textareas) or a UTF-16
/// offset (single-line inputs) misplaces the caret after Chinese/emoji prefixes.
pub fn caret_position(value: &str, byte_offset: usize) -> Position {
    let mut offset = byte_offset.min(value.len());
    while offset > 0 && !value.is_char_boundary(offset) {
        offset -= 1;
    }
    let line = value[..offset].matches('\n').count() as u32;
    let line_start = value[..offset]
        .rfind('\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    let column = value[line_start..offset].chars().count() as u32;
    Position::new(line, column)
}

impl AppView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let workspace = crate::workspace::Workspace::start();
        workspace.dispatch(Intent::LoadWorkspace);
        let focus_handle = cx.focus_handle();
        let modal_focus_handle = cx.focus_handle();
        let split_h = cx.new(|_| ResizableState::default());
        let split_v = cx.new(|_| ResizableState::default());
        let sidebar_split = cx.new(|_| ResizableState::default());
        cx.bind_keys([
            gpui_kit::KeyBinding::new("cmd-enter", SendAction, Some("Workspace")),
            gpui_kit::KeyBinding::new("cmd-s", SaveAction, Some("Workspace")),
            gpui_kit::KeyBinding::new("cmd-k", SearchAction, Some("Workspace")),
            gpui_kit::KeyBinding::new("cmd-`", ConsoleAction, Some("Workspace")),
            gpui_kit::KeyBinding::new("cmd-w", CloseTabAction, Some("Workspace")),
            gpui_kit::KeyBinding::new("cmd-t", NewTabAction, Some("Workspace")),
            gpui_kit::KeyBinding::new("cmd-,", SettingsAction, Some("Workspace")),
            gpui_kit::KeyBinding::new("escape", EscapeAction, Some("Workspace")),
        ]);
        let _ = window;
        let weak = cx.weak_entity();
        let keystroke_subscription = cx.intercept_keystrokes(move |event, window, cx| {
            let _ = weak.update(cx, |view, cx| {
                if !view.handle_picker_keystroke(event, cx)
                    && !view.handle_script_tab_keystroke(event, window, cx)
                {
                    view.handle_var_keystroke(event, window, cx);
                }
            });
        });
        Self {
            workspace,
            refresh_subscribed: AtomicBool::new(false),
            inputs: HashMap::new(),
            textareas: HashMap::new(),
            input_subscriptions: HashMap::new(),
            textarea_subscriptions: HashMap::new(),
            sync_context: String::new(),
            applied_mode: None,
            applied_split_ratio: None,
            applied_sidebar_width: None,
            split_h,
            split_v,
            sidebar_split,
            focus_handle,
            modal_focus_handle,
            focused_input_id: None,
            applied_lang: None,
            var_highlight: 0,
            var_signature: String::new(),
            var_dismissed: false,
            context_menu_scroll: gpui_kit::ScrollHandle::default(),
            context_menu_scroll_key: None,
            _keystroke_subscription: Some(keystroke_subscription),
            _activation_subscription: None,
        }
    }

    fn compute_var_menu(
        &mut self,
        window: &Window,
        cx: &Context<Self>,
        snap: &WorkspaceSnapshot,
    ) -> Option<VarMenu> {
        let id = self.focused_input_id.as_deref()?;
        if !var_completion_input(id) {
            return None;
        }
        let (value, caret, focused) = if let Some(entity) = self.inputs.get(id) {
            let state = entity.read(cx);
            (
                state.value().to_string(),
                state.cursor(),
                state.focus_handle(cx).is_focused(window),
            )
        } else {
            let entity = self.textareas.get(id)?;
            let state = entity.read(cx);
            (
                state.value().to_string(),
                state.cursor(),
                state.focus_handle(cx).is_focused(window),
            )
        };
        let signature = format!("{id}\0{value}\0{caret}\0{focused}");
        if self.var_signature != signature {
            self.var_signature = signature;
            self.var_highlight = 0;
            self.var_dismissed = false;
        }
        if !focused || self.var_dismissed {
            return None;
        }
        let trigger = detect_trigger(&value, caret)?;
        let scopes = crate::workspace::request_variable_previews(snap);
        let all = collect_scoped_variable_suggestions(&scopes, &value);
        let suggestions = filter_variable_suggestions(&all, &trigger.query, 12);
        if suggestions.is_empty() {
            return None;
        }
        let highlight = self.var_highlight.min(suggestions.len() - 1);
        self.var_highlight = highlight;
        Some(VarMenu {
            input_id: id.to_string(),
            query: trigger.query.clone(),
            trigger,
            suggestions,
            highlight,
        })
    }

    fn accept_var_completion(
        &mut self,
        menu: &VarMenu,
        insert: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = if let Some(entity) = self.inputs.get(&menu.input_id).cloned() {
            let value = entity.read(cx).value().to_string();
            let (next, caret) = apply_completion(&value, &menu.trigger, insert);
            let position = caret_position(&next, caret);
            entity.update(cx, |state, cx| {
                state.set_value(next.clone(), window, cx);
                state.set_cursor_position(position, window, cx);
            });
            next
        } else if let Some(entity) = self.textareas.get(&menu.input_id).cloned() {
            let value = entity.read(cx).value().to_string();
            let (next, caret) = apply_completion(&value, &menu.trigger, insert);
            let position = caret_position(&next, caret);
            entity.update(cx, |state, cx| {
                state.set_value(next.clone(), window, cx);
                state.set_cursor_position(position, window, cx);
            });
            next
        } else {
            return;
        };
        let intent = if menu.input_id == "url" {
            Intent::SetUrl(next)
        } else if menu.input_id == "body.content" {
            Intent::SetBodyContent(next)
        } else {
            input_binding_for(&menu.input_id).intent(next)
        };
        self.workspace.dispatch(intent);
    }

    /// Web `ScriptEditor` Tab handling: two-space indentation inserted at the
    /// caret of the focused pre/post script textarea instead of moving focus.
    fn handle_script_tab_keystroke(
        &mut self,
        event: &gpui_kit::KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.keystroke.key.as_str() != "tab" {
            return false;
        }
        let modifiers = &event.keystroke.modifiers;
        if modifiers.platform || modifiers.control || modifiers.alt {
            return false;
        }
        if !matches!(
            self.focused_input_id.as_deref(),
            Some("draft.preScript" | "draft.postScript")
        ) {
            return false;
        }
        for (area_id, field) in [
            ("draft.preScript", "preScript"),
            ("draft.postScript", "postScript"),
        ] {
            let Some(entity) = self.textareas.get(area_id).cloned() else {
                continue;
            };
            if !entity.read(cx).focus_handle(cx).is_focused(window) {
                continue;
            }
            let value = entity.read(cx).value().to_string();
            let raw_cursor = entity.read(cx).cursor();
            let mut cursor = raw_cursor.min(value.len());
            while cursor > 0 && !value.is_char_boundary(cursor) {
                cursor -= 1;
            }
            let next = crate::codec_tools::insert_at_offset(&value, cursor, "  ");
            let caret = (cursor + 2).min(next.len());
            let line = next[..caret].matches('\n').count() as u32;
            let line_start = next[..caret]
                .rfind('\n')
                .map(|index| index + 1)
                .unwrap_or(0);
            let column = next[line_start..caret].chars().count() as u32;
            entity.update(cx, |state, cx| {
                state.set_value(next.clone(), window, cx);
                state.set_cursor_position(Position::new(line, column), window, cx);
            });
            self.workspace
                .dispatch(Intent::SetDraftField(field.into(), next));
            cx.stop_propagation();
            cx.notify();
            return true;
        }
        false
    }

    /// Keyboard navigation for topbar / editor picker dropdowns: Arrow keys,
    /// Home/End, Enter to commit and Escape to dismiss (Web listbox behavior).
    fn handle_picker_keystroke(
        &mut self,
        event: &gpui_kit::KeystrokeEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let snap = self.workspace.snapshot();
        let Some(menu) = snap.context_menu.as_ref() else {
            return false;
        };
        let target = menu.target.clone();
        let current = menu.highlight;
        let count = self::context_menu::picker_action_count(&snap, &target);
        if count == 0 {
            return false;
        }
        let key = event.keystroke.key.as_str();
        let mut set_highlight = |view: &mut Self, next: Option<usize>| {
            view.workspace
                .dispatch(Intent::SetContextMenuHighlight(next));
            cx.stop_propagation();
            cx.notify();
            true
        };
        match key {
            "escape" => {
                self.workspace.dispatch(Intent::CloseContextMenu);
                cx.stop_propagation();
                cx.notify();
                true
            }
            "down" | "arrowdown" => {
                let next = match current {
                    Some(i) if i + 1 < count => i + 1,
                    _ => 0,
                };
                set_highlight(self, Some(next))
            }
            "up" | "arrowup" => {
                let next = match current {
                    Some(i) if i > 0 => i - 1,
                    _ => count - 1,
                };
                set_highlight(self, Some(next))
            }
            "home" => set_highlight(self, Some(0)),
            "end" => set_highlight(self, Some(count.saturating_sub(1))),
            "enter" => {
                if let Some(index) = current {
                    let intents = self::context_menu::picker_intents(&snap, &target, index);
                    self.workspace.dispatch(Intent::CloseContextMenu);
                    for intent in intents {
                        self.workspace.dispatch(intent);
                    }
                    cx.stop_propagation();
                    cx.notify();
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    fn handle_var_keystroke(
        &mut self,
        event: &gpui_kit::KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let snap = self.workspace.snapshot();
        let Some(menu) = self.compute_var_menu(window, cx, &snap) else {
            return;
        };
        let modifiers = &event.keystroke.modifiers;
        let action = completion_key_action(
            &event.keystroke.key,
            modifiers.platform || modifiers.control,
            modifiers.alt,
        );
        match action {
            CompletionKeyAction::None => {}
            CompletionKeyAction::Next | CompletionKeyAction::Prev => {
                self.var_highlight = move_highlight(
                    menu.highlight,
                    menu.suggestions.len(),
                    action == CompletionKeyAction::Next,
                );
                cx.stop_propagation();
                cx.notify();
            }
            CompletionKeyAction::Dismiss => {
                self.var_dismissed = true;
                cx.stop_propagation();
                cx.notify();
            }
            CompletionKeyAction::Accept => {
                let insert = menu.suggestions[menu.highlight].insert.clone();
                self.accept_var_completion(&menu, &insert, window, cx);
                cx.stop_propagation();
                cx.notify();
            }
        }
    }

    fn sync_inputs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        snap: &WorkspaceSnapshot,
    ) {
        let specs = collect_input_specs(snap);
        let sender = self.workspace.sender();
        let context = input_sync_context(snap);
        let context_changed = self.sync_context != context;
        if context_changed {
            self.sync_context = context;
        }
        let mut single_ids = HashSet::new();
        let mut multiline_ids = HashSet::new();
        let mut focused_id: Option<String> = None;
        for mut spec in specs {
            let binding = spec.binding.clone();
            let spec_id = spec.id.clone();
            if spec.multiline {
                multiline_ids.insert(spec_id.clone());
                if let Some(entity) = self.textareas.get(&spec_id).cloned() {
                    if context_changed && !spec.placeholder.is_empty() {
                        let placeholder = localize_text(&spec.placeholder);
                        entity.update(cx, |state, cx| {
                            state.set_placeholder(placeholder, window, cx);
                        });
                    }
                    let focused = entity.read(cx).focus_handle(cx).is_focused(window);
                    if focused {
                        focused_id = Some(spec_id.clone());
                    }
                    if should_sync_input(spec.sync, focused, context_changed) {
                        let current = entity.read(cx).value().to_string();
                        if current != spec.value {
                            // `set_value` updates the text without emitting
                            // `InputEvent::Change`, so sync never re-dispatches
                            // an intent that could overwrite a new draft.
                            entity.update(cx, |state, cx| {
                                state.set_value(std::mem::take(&mut spec.value), window, cx);
                            });
                        }
                    }
                } else {
                    let initial = spec.value.clone();
                    let placeholder = localize_text(&spec.placeholder);
                    let state = cx.new(|cx| {
                        let mut state = TextareaState::new(window, cx);
                        if !initial.is_empty() {
                            state = state.default_value(initial.clone());
                        }
                        if !placeholder.is_empty() {
                            state.set_placeholder(placeholder.clone(), window, cx);
                        }
                        state
                    });
                    let sender = sender.clone();
                    let sub = cx.subscribe(&state, move |_this, input, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            let value = input.read(cx).value().to_string();
                            let _ = sender.send(binding.intent(value));
                        }
                    });
                    self.textareas.insert(spec_id.clone(), state);
                    self.textarea_subscriptions.insert(spec_id, sub);
                }
            } else {
                single_ids.insert(spec_id.clone());
                if let Some(entity) = self.inputs.get(&spec_id).cloned() {
                    if context_changed && !spec.placeholder.is_empty() {
                        let placeholder = localize_text(&spec.placeholder);
                        entity.update(cx, |state, cx| {
                            state.set_placeholder(placeholder, window, cx);
                        });
                    }
                    let focused = entity.read(cx).focus_handle(cx).is_focused(window);
                    if focused {
                        focused_id = Some(spec_id.clone());
                    }
                    if should_sync_input(spec.sync, focused, context_changed) {
                        let current = entity.read(cx).value().to_string();
                        if current != spec.value {
                            entity.update(cx, |state, cx| {
                                state.set_value(std::mem::take(&mut spec.value), window, cx);
                            });
                        }
                    }
                } else {
                    let initial = spec.value.clone();
                    let placeholder = localize_text(&spec.placeholder);
                    let state = cx.new(|cx| {
                        let mut state = InputState::new(window, cx);
                        if !initial.is_empty() {
                            state = state.default_value(initial.clone());
                        }
                        if !placeholder.is_empty() {
                            state.set_placeholder(placeholder.clone(), window, cx);
                        }
                        state
                    });
                    let sender = sender.clone();
                    let is_tab_rename = spec_id == "tab.rename";
                    let case_rename_commit: Option<Intent> = if spec_id.starts_with("case-rename-")
                    {
                        Some(Intent::ResetModalField("case.renaming".into()))
                    } else if spec_id == "case-editor-name" {
                        Some(Intent::ResetModalField("case.editingName".into()))
                    } else {
                        None
                    };
                    let sub = cx.subscribe(&state, move |_this, input, event: &InputEvent, cx| {
                        if is_tab_rename
                            && matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur)
                        {
                            let _ = sender.send(Intent::CommitTabRename);
                            return;
                        }
                        if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur)
                            && let Some(commit) = &case_rename_commit
                        {
                            let _ = sender.send(commit.clone());
                            return;
                        }
                        if matches!(event, InputEvent::Change) {
                            let value = input.read(cx).value().to_string();
                            let _ = sender.send(binding.intent(value));
                        }
                    });
                    self.inputs.insert(spec_id.clone(), state);
                    self.input_subscriptions.insert(spec_id, sub);
                }
            }
        }
        // Drop inputs that are no longer registered (closed modal, deleted row,
        // removed env var) together with their event subscriptions.
        self.inputs.retain(|id, _| single_ids.contains(id));
        self.input_subscriptions
            .retain(|id, _| single_ids.contains(id));
        self.textareas.retain(|id, _| multiline_ids.contains(id));
        self.textarea_subscriptions
            .retain(|id, _| multiline_ids.contains(id));
        self.focused_input_id = focused_id;
        if context_changed
            && snap.renaming_tab.is_some()
            && let Some(entity) = self.inputs.get("tab.rename").cloned()
        {
            let handle = entity.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
        if context_changed && !snap.modal.is_empty() {
            let modal_ids = modal_input_ids(snap);
            let modal_focused = modal_ids.iter().any(|id| {
                self.inputs
                    .get(id)
                    .is_some_and(|entity| entity.read(cx).focus_handle(cx).is_focused(window))
                    || self
                        .textareas
                        .get(id)
                        .is_some_and(|entity| entity.read(cx).focus_handle(cx).is_focused(window))
            });
            if !modal_focused {
                let first = modal_ids.iter().find_map(|id| {
                    self.inputs
                        .get(id)
                        .map(|entity| entity.read(cx).focus_handle(cx))
                        .or_else(|| {
                            self.textareas
                                .get(id)
                                .map(|entity| entity.read(cx).focus_handle(cx))
                        })
                });
                if let Some(handle) = first {
                    window.focus(&handle, cx);
                } else {
                    window.focus(&self.modal_focus_handle, cx);
                }
            }
        }
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        widgets::reset_label_ids();
        let snap = self.workspace.snapshot();
        let lang = Lang::from_code(&snap.lang);
        crate::i18n::set_lang(lang);
        self.sync_inputs(window, cx, &snap);
        if self.applied_lang != Some(lang) {
            self.applied_lang = Some(lang);
            install_menus(cx);
        }
        let mode = ThemeMode::from_mode_name(&snap.theme);
        if self.applied_mode != Some(mode) {
            widgets::apply_scrollbar_theme(cx, mode);
            self.applied_mode = Some(mode);
        }
        let sender = self.workspace.sender();
        let dispatch = Some(Arc::new(move |intent: Intent| {
            let _ = sender.send(intent);
        }) as Arc<dyn Fn(Intent) + Send + Sync>);
        let viewport = window.viewport_size();
        let window_width: f32 = viewport.width.into();
        let window_height: f32 = viewport.height.into();
        self.workspace.set_viewport(window_width, window_height);
        let horizontal_extent = (window_width - 318.).max(420.);
        let vertical_extent = (window_height - 252.).max(320.);
        // S2: keep the render-order default geometry while `LoadWorkspace` is
        // pending; apply the persisted split ratio / sidebar width once loaded,
        // and re-apply when an external reload changes those values.
        let (apply_ratio, apply_sidebar) =
            persisted_layout_targets(&snap, self.applied_split_ratio, self.applied_sidebar_width);
        if let Some(ratio) = apply_ratio {
            let split_h = self.split_h.clone();
            if split_h.read(cx).sizes().len() >= 2 && !split_h.read(cx).is_resizing() {
                let desired = px(split_first_extent(ratio, horizontal_extent));
                split_h.update(cx, |state, cx| state.resize_panel(0, desired, window, cx));
                self.applied_split_ratio = Some(ratio);
            }
            let split_v = self.split_v.clone();
            if split_v.read(cx).sizes().len() >= 2 && !split_v.read(cx).is_resizing() {
                let desired = px(split_first_extent(ratio, vertical_extent));
                split_v.update(cx, |state, cx| state.resize_panel(0, desired, window, cx));
                self.applied_split_ratio = Some(ratio);
            }
        }
        if let Some(desired) = apply_sidebar {
            let sidebar_split = self.sidebar_split.clone();
            if sidebar_split.read(cx).sizes().len() >= 2 && !sidebar_split.read(cx).is_resizing() {
                sidebar_split.update(cx, |state, cx| {
                    state.resize_panel(0, px(desired), window, cx)
                });
                self.applied_sidebar_width = Some(desired);
            }
        }
        if self
            .refresh_subscribed
            .compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            let rx = self.workspace.subscribe();
            cx.spawn(async move |this, cx| {
                loop {
                    match rx.try_recv() {
                        Ok(_) => {
                            let _ = this.update(cx, |_, cx| cx.notify());
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            smol::Timer::after(std::time::Duration::from_millis(16)).await;
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                    }
                }
            })
            .detach();
            // External MCP/CLI writes: poll `workspace_rev` every 2s, matching
            // the Web store watch. Focus activation triggers an immediate check.
            cx.spawn(async move |this, cx| {
                loop {
                    smol::Timer::after(std::time::Duration::from_secs(2)).await;
                    if this
                        .update(cx, |view, _| {
                            view.workspace
                                .dispatch(Intent::CheckExternalChanges("poll".into()));
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        if self._activation_subscription.is_none() {
            let subscription = cx.observe_window_activation(window, |this, window, _cx| {
                if window.is_window_active() {
                    this.workspace
                        .dispatch(Intent::CheckExternalChanges("window-focus".into()));
                }
            });
            self._activation_subscription = Some(subscription);
        }
        let view = SideView::from(snap.view.as_str());
        let var_menu = self.compute_var_menu(window, cx, &snap);
        // A new menu (different target or anchor) starts scrolled to the top;
        // keeping the handle alive across renders lets the current menu scroll.
        let menu_scroll_key = snap
            .context_menu
            .as_ref()
            .map(|menu| format!("{:?}:{}:{}", menu.target, menu.x, menu.y));
        if self.context_menu_scroll_key != menu_scroll_key {
            self.context_menu_scroll
                .set_offset(gpui_kit::point(px(0.), px(0.)));
            self.context_menu_scroll_key = menu_scroll_key;
        }
        let render_cx = Cx {
            snap: snap.as_ref(),
            mode,
            view,
            detail_tab: DetailTab::from(snap.detail_tab.as_str()),
            editor_tab: EditorTab::from(snap.editor_tab.as_str()),
            response_tab: ResponseTab::from(snap.response_tab.as_str()),
            show_console: snap.show_console,
            stacked: snap.stacked,
            dispatch: dispatch.clone(),
            inputs: &self.inputs,
            textareas: &self.textareas,
            var_menu: var_menu.as_ref(),
            context_menu: snap.context_menu.as_ref(),
            window_width,
            window_height,
            split_h: Some(&self.split_h),
            split_v: Some(&self.split_v),
        };
        let p = palette(mode);
        // Web 的「用例」入口只切换侧栏内容，中间仍保持已打开的请求编辑 / 响应区。
        // GPUI 原有「从当前请求建用例 / 批量运行 / 新建用例」等用例管理入口迁至 Suites 页。
        let main = if view == SideView::Apis || view == SideView::Cases {
            main_pane(&render_cx)
        } else {
            div()
                .flex_1()
                .min_w(px(0.))
                .min_h(px(0.))
                .flex()
                .flex_col()
                .child(side_pages::view_page(&render_cx))
        };
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.surface)
            .text_color(p.ink)
            .font_family("-apple-system")
            .track_focus(&self.focus_handle)
            .tab_group()
            .key_context("Workspace")
            .on_action(cx.listener(
                |this: &mut AppView, _: &SendAction, _: &mut Window, cx: &mut Context<Self>| {
                    if !modal_allows_workspace_shortcut(&this.workspace.snapshot().modal) {
                        return;
                    }
                    this.workspace.dispatch(Intent::SendCurrent);
                    cx.notify();
                },
            ))
            .on_action(cx.listener(
                |this: &mut AppView, _: &SaveAction, _: &mut Window, cx: &mut Context<Self>| {
                    if !modal_allows_workspace_shortcut(&this.workspace.snapshot().modal) {
                        return;
                    }
                    this.workspace.dispatch(Intent::SaveRequest);
                    cx.notify();
                },
            ))
            .on_action(cx.listener(
                |this: &mut AppView, _: &CancelAction, _: &mut Window, cx: &mut Context<Self>| {
                    if !modal_allows_workspace_shortcut(&this.workspace.snapshot().modal) {
                        return;
                    }
                    this.workspace.dispatch(Intent::CancelSend(String::new()));
                    cx.notify();
                },
            ))
            .on_action(cx.listener(
                |this: &mut AppView, _: &ConsoleAction, _: &mut Window, cx: &mut Context<Self>| {
                    if !modal_allows_workspace_shortcut(&this.workspace.snapshot().modal) {
                        return;
                    }
                    this.workspace.dispatch(Intent::ToggleConsole);
                    cx.notify();
                },
            ))
            .on_action(cx.listener(
                |this: &mut AppView, _: &SearchAction, _: &mut Window, cx: &mut Context<Self>| {
                    if !modal_allows_workspace_shortcut(&this.workspace.snapshot().modal) {
                        return;
                    }
                    this.workspace.dispatch(Intent::OpenModal("search".into()));
                    cx.notify();
                },
            ))
            .on_action(cx.listener(
                |this: &mut AppView, _: &ThemeAction, _: &mut Window, cx: &mut Context<Self>| {
                    if !modal_allows_workspace_shortcut(&this.workspace.snapshot().modal) {
                        return;
                    }
                    this.workspace.dispatch(Intent::ToggleTheme);
                    cx.notify();
                },
            ))
            .on_action(cx.listener(
                |this: &mut AppView, _: &NewTabAction, _: &mut Window, cx: &mut Context<Self>| {
                    if !modal_allows_workspace_shortcut(&this.workspace.snapshot().modal) {
                        return;
                    }
                    this.workspace.dispatch(Intent::NewRequest);
                    cx.notify();
                },
            ))
            .on_action(cx.listener(
                |this: &mut AppView, _: &CloseTabAction, _: &mut Window, cx: &mut Context<Self>| {
                    if !modal_allows_workspace_shortcut(&this.workspace.snapshot().modal) {
                        return;
                    }
                    this.workspace.dispatch(Intent::CloseActiveTab);
                    cx.notify();
                },
            ))
            .on_action(cx.listener(
                |this: &mut AppView,
                 _: &ProtocolDockAction,
                 _: &mut Window,
                 cx: &mut Context<Self>| {
                    if !modal_allows_workspace_shortcut(&this.workspace.snapshot().modal) {
                        return;
                    }
                    this.workspace.dispatch(Intent::ToggleProtocolDock);
                    cx.notify();
                },
            ))
            .on_action(cx.listener(
                |this: &mut AppView, _: &SettingsAction, _: &mut Window, cx: &mut Context<Self>| {
                    if !modal_allows_workspace_shortcut(&this.workspace.snapshot().modal) {
                        return;
                    }
                    this.workspace
                        .dispatch(Intent::OpenModal("settings".into()));
                    cx.notify();
                },
            ))
            .on_action(cx.listener(
                |this: &mut AppView, _: &LangAction, _: &mut Window, cx: &mut Context<Self>| {
                    if !modal_allows_workspace_shortcut(&this.workspace.snapshot().modal) {
                        return;
                    }
                    let next = Lang::from_code(&this.workspace.snapshot().lang)
                        .toggle()
                        .code()
                        .to_string();
                    this.workspace
                        .dispatch(Intent::UpdateSettings("lang".into(), next));
                    cx.notify();
                },
            ))
            .on_action(cx.listener(
                |this: &mut AppView, _: &EscapeAction, _: &mut Window, cx: &mut Context<Self>| {
                    let snap = this.workspace.snapshot();
                    if snap.context_menu_open {
                        this.workspace.dispatch(Intent::CloseContextMenu);
                    } else if snap.renaming_tab.is_some() {
                        this.workspace.dispatch(Intent::CancelTabRename);
                    } else if !snap.modal.is_empty() {
                        this.workspace.dispatch(Intent::CloseModal);
                    } else if snap.is_sending {
                        this.workspace.dispatch(Intent::CancelSend(String::new()));
                    }
                    cx.notify();
                },
            ))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(
                    |this: &mut AppView,
                     _: &gpui_kit::MouseDownEvent,
                     window: &mut Window,
                     cx: &mut Context<Self>| {
                        // Inputs (gpui-component Input / gpui-base) focus their inner
                        // text state and call `window.prevent_default()` on the same
                        // press so an outer frame cannot steal focus. Reclaiming focus
                        // here unconditionally would blur the URL field before the
                        // first keystroke, so only focus the workspace shell when no
                        // child consumed the press.
                        if !window.default_prevented() {
                            window.focus(&this.focus_handle, cx);
                        }
                    },
                ),
            )
            .child(topbar(&render_cx))
            .child(widgets::conflict_bar(&render_cx))
            .child(
                // `ResizablePanelGroup` renders `size_full()`, so give it a
                // bounded flex row to keep the rail footer (about/settings)
                // above the status bar instead of overflowing the window.
                div().flex_1().min_h(px(0.)).flex().child({
                    let on_sidebar_resize = dispatch.clone();
                    let mut group = h_resizable("sidebar-main-split")
                        .with_state(&self.sidebar_split)
                        .on_resize(move |state, _, cx| {
                            let sizes = state.read(cx).sizes();
                            if let (Some(dispatch), Some(first)) =
                                (&on_sidebar_resize, sizes.first())
                            {
                                let width = (f32::from(*first) - RAIL_WIDTH).round();
                                if width.is_finite() && width >= SIDEBAR_MIN_WIDTH {
                                    dispatch(Intent::SetSidebarWidth(clamp_sidebar_width(width)));
                                }
                            }
                        });
                    let first = RAIL_WIDTH + sidebar_width(&snap);
                    group = group
                        .child(
                            resizable_panel()
                                .size(px(first))
                                .size_range(
                                    px(RAIL_WIDTH + SIDEBAR_MIN_WIDTH)
                                        ..px(RAIL_WIDTH + SIDEBAR_MAX_WIDTH),
                                )
                                .fixed()
                                .child(
                                    div()
                                        .flex()
                                        .size_full()
                                        .child(sidebar::rail(&render_cx))
                                        .child(sidebar::sidebar(&render_cx)),
                                ),
                        )
                        .child(resizable_panel().child(main));
                    group
                }),
            )
            .child(console(&render_cx))
            .child(protocols::protocol_dock(&render_cx))
            .child(statusbar(&render_cx))
            .child(modals::load_overlay(&render_cx))
            .child(widgets::toast_bar(&render_cx))
            .child(modals::modal_overlay_with_focus(
                &render_cx,
                &self.modal_focus_handle,
            ))
            .children(self::context_menu::overlay(
                &render_cx,
                snap.context_menu.as_ref(),
                &self.context_menu_scroll,
            ))
    }
}

/// Native menu bar labels follow the active UI language. Re-installed by
/// `AppView::render` whenever the workspace language changes.
pub fn install_menus(cx: &mut gpui_kit::App) {
    use gpui_kit::{Menu, MenuItem};
    let tr = |text: &str| localize_text(text);
    cx.set_menus([
        Menu::new(tr("Reqora")).items([
            MenuItem::action(tr("设置…"), SettingsAction),
            MenuItem::separator(),
            MenuItem::action(tr("切换主题"), ThemeAction),
            MenuItem::action(tr("切换界面语言"), LangAction),
        ]),
        Menu::new(tr("文件")).items([
            MenuItem::action(tr("新建标签页"), NewTabAction),
            MenuItem::action(tr("保存请求"), SaveAction),
            MenuItem::separator(),
            MenuItem::action(tr("关闭标签页"), CloseTabAction),
        ]),
        Menu::new(tr("请求")).items([
            MenuItem::action(tr("发送请求"), SendAction),
            MenuItem::action(tr("取消发送"), CancelAction),
            MenuItem::separator(),
            MenuItem::action(tr("协议面板"), ProtocolDockAction),
        ]),
        Menu::new(tr("视图")).items([
            MenuItem::action(tr("搜索"), SearchAction),
            MenuItem::action(tr("控制台"), ConsoleAction),
            MenuItem::action(tr("协议面板"), ProtocolDockAction),
        ]),
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec<'a>(specs: &'a [InputSpec], id: &str) -> &'a InputSpec {
        specs
            .iter()
            .find(|spec| spec.id == id)
            .unwrap_or_else(|| panic!("missing input spec {id}"))
    }

    #[test]
    fn collect_input_specs_registers_auth_rows_scripts_env_and_modal_keys() {
        let mut snap = WorkspaceSnapshot {
            draft: json!({
                "id": "r1", "name": "请求", "url": "https://example.test/{{id}}",
                "headers": [{ "id": "h1", "key": "X-Test", "value": "hv" }],
                "query": [{ "id": "q1", "key": "page", "value": "2" }],
                "body": {
                    "type": "formUrlEncoded", "content": "raw-content",
                    "query": "query { me { id } }", "variables": "{\"a\":1}",
                    "binaryPath": "/tmp/a.bin",
                    "items": [{ "id": "b1", "key": "field", "value": "value" }]
                },
                "auth": {
                    "type": "bearer", "token": "tok", "username": "u", "password": "p",
                    "key": "X-API-Key", "value": "key-value", "tokenUrl": "https://auth.test/token",
                    "clientId": "cid", "clientSecret": "secret", "scope": "read"
                },
                "assertions": [{ "id": "a1", "expression": "status == 200", "enabled": true }],
                "preScript": "pre-script", "postScript": "post-script",
                "timeoutSecs": 12, "proxyUrl": "http://proxy.test:8080",
                "soap": { "soapAction": "urn:test", "envelope": "<env/>" },
                "mqtt": {
                    "host": "broker.test", "port": 1883, "clientId": "cid",
                    "username": "mu", "password": "mp", "topic": "t", "qos": 1
                }
            }),
            ..Default::default()
        };
        snap.snapshot["environments"] = json!([{
            "id": "e1", "name": "dev",
            "variables": [
                { "id": "v1", "key": "BASE", "value": "https://base.test", "secret": false, "enabled": true },
                { "id": "v2", "key": "SECRET", "value": "hidden", "secret": true, "enabled": true }
            ]
        }]);
        snap.modal_fields
            .insert("import.text".into(), "curl https://example.test".into());
        snap.modal_fields
            .insert("mcp.args".into(), "{\"x\":1}".into());

        let specs = collect_input_specs(&snap);
        for field in [
            "token",
            "username",
            "password",
            "key",
            "value",
            "tokenUrl",
            "clientId",
            "clientSecret",
            "scope",
        ] {
            let id = format!("auth.{field}");
            let item = spec(&specs, &id);
            assert!(
                matches!(&item.binding, InputBinding::DraftPath(path) if path == &id),
                "{id}"
            );
            assert!(
                matches!(
                    item.binding.intent("entered".into()),
                    Intent::SetDraftField(ref key, ref value) if key == &id && value == "entered"
                ),
                "{id}"
            );
        }
        for (id, target, row, field, value) in [
            ("headers:h1:key", "headers", "h1", "key", "X-Test"),
            ("headers:h1:value", "headers", "h1", "value", "hv"),
            ("query:q1:key", "query", "q1", "key", "page"),
            ("body-key-b1", "body", "b1", "key", "field"),
            ("body-val-b1", "body", "b1", "value", "value"),
            (
                "assertion-a1",
                "assertions",
                "a1",
                "expression",
                "status == 200",
            ),
        ] {
            let item = spec(&specs, id);
            assert_eq!(item.value, value, "{id}");
            assert!(
                matches!(&item.binding, InputBinding::RowField { target: t, row_id: r, field: f }
                if t == target && r == row && f == field),
                "{id}"
            );
            assert!(
                matches!(
                    item.binding.intent("new".into()),
                    Intent::SetRowField(ref t, ref r, ref f, ref v)
                        if t == target && r == row && f == field && v == "new"
                ),
                "{id}"
            );
        }
        // Web KeyValueTable renders one trailing placeholder row whose inputs
        // exist up front and promote the row on the first edit.
        let ph = spec(&specs, "query:__add_row__0:key");
        assert_eq!(ph.value, "");
        assert_eq!(ph.placeholder, "参数名");
        assert!(
            matches!(&ph.binding, InputBinding::RowField { target, row_id, field }
            if target == "query" && row_id == "__add_row__0" && field == "key")
        );
        let ph = spec(&specs, "headers:__add_row__0:value");
        assert_eq!(ph.placeholder, "Header 值（支持 {{变量}}）");
        assert_eq!(spec(&specs, "headers:h1:key").placeholder, "Header 名");
        assert_eq!(
            spec(&specs, "query:q1:value").placeholder,
            "参数值（支持 {{变量}}）"
        );
        assert!(matches!(
            &spec(&specs, "body.content").binding,
            InputBinding::BodyContent
        ));
        assert_eq!(spec(&specs, "body.content").value, "raw-content");
        assert_eq!(spec(&specs, "body.query").value, "query { me { id } }");
        assert_eq!(spec(&specs, "body.variables").value, "{\"a\":1}");
        assert_eq!(spec(&specs, "body.binaryPath").value, "/tmp/a.bin");
        assert_eq!(spec(&specs, "draft.preScript").value, "pre-script");
        assert_eq!(spec(&specs, "draft.postScript").value, "post-script");
        assert!(spec(&specs, "draft.preScript").multiline);

        let env = spec(&specs, "env:e1:BASE");
        assert_eq!(env.value, "https://base.test");
        assert!(env.sync);
        let secret = spec(&specs, "env:e1:SECRET");
        assert_eq!(secret.value, "");
        assert!(!secret.sync);

        let import = spec(&specs, "modal:import.text");
        assert_eq!(import.value, "curl https://example.test");
        assert!(matches!(&import.binding, InputBinding::Modal(key) if key == "import.text"));
        let mcp = spec(&specs, "modal:mcp.args");
        assert_eq!(mcp.value, "{\"x\":1}");
        assert!(mcp.multiline);
        assert!(matches!(&mcp.binding, InputBinding::Modal(key) if key == "mcp.args"));
        for (key, _) in MODAL_INPUT_KEYS {
            let prefixed = format!("modal:{key}");
            assert!(
                specs.iter().any(|item| item.id == prefixed),
                "missing {prefixed}"
            );
            assert!(
                specs.iter().all(|item| item.id != *key),
                "modal key must not be registered unprefixed: {key}"
            );
        }

        snap.draft["url"] = json!("https://second.test");
        snap.draft["auth"]["token"] = json!("tok2");
        snap.draft["headers"][0]["value"] = json!("hv2");
        let refreshed = collect_input_specs(&snap);
        assert_eq!(spec(&refreshed, "url").value, "https://second.test");
        assert_eq!(spec(&refreshed, "auth.token").value, "tok2");
        assert_eq!(spec(&refreshed, "headers:h1:value").value, "hv2");
    }

    #[test]
    fn input_sync_rules_refresh_focused_fields_on_context_change() {
        assert!(should_sync_input(true, false, false));
        assert!(!should_sync_input(true, true, false));
        assert!(should_sync_input(true, true, true));
        assert!(!should_sync_input(false, false, true));
        let mut snap = WorkspaceSnapshot {
            active_tab: Some("r1".into()),
            draft: json!({ "id": "r1" }),
            ..Default::default()
        };
        let first = input_sync_context(&snap);
        snap.draft["url"] = json!("https://changed.test");
        assert_eq!(
            input_sync_context(&snap),
            first,
            "same request keeps focus sync disabled"
        );
        snap.active_tab = Some("r2".into());
        snap.draft = json!({ "id": "r2" });
        assert_ne!(
            input_sync_context(&snap),
            first,
            "switching request forces sync"
        );
        let switched = input_sync_context(&snap);
        snap.settings_tab = "ai".into();
        assert_ne!(
            input_sync_context(&snap),
            switched,
            "switching settings tab forces sync"
        );
    }

    #[test]
    fn open_modal_blocks_workspace_shortcuts() {
        assert!(modal_allows_workspace_shortcut(""));
        for modal in ["settings", "search", "collection-create", "confirm"] {
            assert!(
                !modal_allows_workspace_shortcut(modal),
                "{modal} must keep save/send/search/close-tab shortcuts off the background workbench"
            );
        }
    }
}

#[cfg(test)]
mod visual_view_tests {
    use super::*;
    use crate::state::OpenTab;

    fn rich_snapshot() -> WorkspaceSnapshot {
        let mut snap = WorkspaceSnapshot {
            loading: false,
            ..Default::default()
        };
        snap.snapshot = json!({
            "version": 1,
            "collections": [{ "id": "c1", "name": "集合", "items": [
                { "id": "r1", "name": "登录", "method": "POST", "url": "https://api.test/login" },
                { "id": "c2", "name": "列表", "method": "GET", "url": "https://api.test/items" }
            ]}],
            "environments": [{ "id": "e1", "name": "开发", "variables": [{ "key": "BASE", "value": "https://api.test" }] }],
            "settings": { "splitRatio": 0.42, "splitStacked": false },
            "history": [], "revisions": [], "trash": [], "docs": [], "cases": [],
            "scenarios": [], "suites": [], "models": [],
        });
        snap.draft = json!({
            "id": "r1", "name": "登录", "method": "POST", "url": "https://api.test/login?token=abc123&page=2",
            "headers": [{ "id": "h1", "key": "Authorization", "value": "Bearer abcdefghijklmnop" }],
            "query": [{ "id": "q1", "key": "page", "value": "2" }],
            "body": { "type": "json", "content": "{\"password\":\"supersecret\"}" },
            "auth": { "type": "bearer", "token": "tok-secret" },
        });
        snap.tabs = vec![
            OpenTab {
                id: "r1".into(),
                kind: "request".into(),
                name: "登录".into(),
                method: "POST".into(),
                dirty: true,
                frozen: false,
            },
            OpenTab {
                id: "case-1".into(),
                kind: "case".into(),
                name: "登录用例".into(),
                method: "CASE".into(),
                dirty: false,
                frozen: true,
            },
        ];
        snap.active_tab = Some("r1".into());
        snap.response = Some(json!({
            "status": 200, "statusText": "OK", "headers": { "content-type": "application/json" },
            "body": "{\"ok\":true}", "timeMs": 12, "sizeBytes": 11,
        }));
        snap.logs = vec!["GET https://api.test/?token={{token}}".into()];
        snap.runtime = json!({ "version": "0.1.0" });
        snap.project = json!({ "id": "p1", "title": "默认项目" });
        snap
    }

    fn smoke(
        snap: &WorkspaceSnapshot,
        mode: ThemeMode,
        view: SideView,
        detail_tab: DetailTab,
        editor_tab: EditorTab,
        response_tab: ResponseTab,
        settings_tab: &str,
    ) {
        smoke_at(
            snap,
            mode,
            view,
            detail_tab,
            editor_tab,
            response_tab,
            settings_tab,
            1280.,
            820.,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn smoke_at(
        snap: &WorkspaceSnapshot,
        mode: ThemeMode,
        view: SideView,
        detail_tab: DetailTab,
        editor_tab: EditorTab,
        response_tab: ResponseTab,
        settings_tab: &str,
        window_width: f32,
        window_height: f32,
    ) {
        let mut owned = snap.clone();
        owned.settings_tab = settings_tab.to_string();
        let snap = &owned;
        crate::i18n::set_lang(Lang::from_code(&snap.lang));
        let inputs: HashMap<String, gpui_kit::Entity<InputState>> = HashMap::new();
        let textareas: HashMap<String, gpui_kit::Entity<TextareaState>> = HashMap::new();
        let cx = Cx {
            snap,
            mode,
            view,
            detail_tab,
            editor_tab,
            response_tab,
            show_console: true,
            stacked: snap.stacked,
            dispatch: None,
            inputs: &inputs,
            textareas: &textareas,
            var_menu: None,
            context_menu: None,
            window_width,
            window_height,
            split_h: None,
            split_v: None,
        };
        let _ = topbar(&cx);
        let _ = tabs(&cx);
        let _ = detail_tabs(&cx);
        let _ = main_pane(&cx);
        let _ = console(&cx);
        let _ = statusbar(&cx);
        let _ = sidebar::rail(&cx);
        let _ = sidebar::sidebar(&cx);
        let _ = side_pages::view_page(&cx);
        let _ = detail::detail_content(&cx);
        let _ = detail::history_page(&cx);
        let _ = detail::cases_page(&cx);
        let _ = editor::request_editor(&cx);
        let _ = editor::protocol_inline(&cx);
        let _ = editor::editor_tab_body(&cx);
        let _ = editor::response_status(&cx);
        let _ = response::response_viewer(&cx);
        let _ = response::response_tab_body(&cx);
        let _ = settings::settings_body(&cx);
        let _ = protocols::protocol_dock(&cx);
        let _ = protocols::grpc_panel(&cx);
        let _ = protocols::mcp_panel(&cx);
        let _ = modals::modal_overlay(&cx);
        let _ = modals::load_overlay(&cx);
        let _ = widgets::toast_bar(&cx);
        let _ = widgets::conflict_bar(&cx);
    }

    #[test]
    fn variable_dropdown_constructs_for_env_path_and_dynamic_sources() {
        let snap = rich_snapshot();
        let inputs: HashMap<String, gpui_kit::Entity<InputState>> = HashMap::new();
        let textareas: HashMap<String, gpui_kit::Entity<TextareaState>> = HashMap::new();
        let menu = VarMenu {
            input_id: "url".into(),
            query: "t".into(),
            trigger: CompletionTrigger {
                start: 0,
                end: 3,
                query: "t".into(),
            },
            suggestions: vec![
                VariableSuggestion {
                    key: "token".into(),
                    insert: "{{token}}".into(),
                    source: crate::variable_tools::VariableSource::Environment,
                    value: Some(String::new()),
                    detail: None,
                },
                VariableSuggestion {
                    key: "tenant".into(),
                    insert: ":tenant".into(),
                    source: crate::variable_tools::VariableSource::Path,
                    value: None,
                    detail: Some("URL 路径参数，值在 Params 的路径参数中填写".into()),
                },
                VariableSuggestion {
                    key: "$timestamp".into(),
                    insert: "{{$timestamp}}".into(),
                    source: crate::variable_tools::VariableSource::Dynamic,
                    value: None,
                    detail: Some("秒级 Unix 时间戳".into()),
                },
            ],
            highlight: 1,
        };
        let cx = Cx {
            snap: &snap,
            mode: ThemeMode::Dark,
            view: SideView::Apis,
            detail_tab: DetailTab::Debug,
            editor_tab: EditorTab::Params,
            response_tab: ResponseTab::Body,
            show_console: false,
            stacked: false,
            dispatch: None,
            inputs: &inputs,
            textareas: &textareas,
            var_menu: Some(&menu),
            context_menu: None,
            window_width: 1280.,
            window_height: 820.,
            split_h: None,
            split_v: None,
        };
        let _ = editor::request_editor(&cx);
        let _ = editor::variable_menu(&cx, &menu);
    }

    #[test]
    fn long_response_and_history_panels_construct_with_scroll_and_wrap() {
        let long_line = "LONGWORD".repeat(120);
        let mut snap = rich_snapshot();
        snap.response = Some(json!({
            "status": 200, "statusText": "OK", "timeMs": 12, "size": 180000,
            "bodyKind": "json", "body": format!("{{\"long\":\"{long_line}\",\"lines\":[{}]}}",
                (0..400).map(|i| format!("\"line-{i:04}-{}\"", "x".repeat(180))).collect::<Vec<_>>().join(",")),
            "rawRequest": format!("POST /long HTTP/1.1\r\nHost: api.test\r\nX-Long: {long_line}\r\n"),
            "rawResponse": format!("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\r\n{long_line}\r\n"),
            "headers": [{ "name": "set-cookie", "value": format!("sid={long_line}; Path=/; HttpOnly") }],
            "tests": [{ "name": long_line, "ok": true, "message": long_line }],
            "timings": { "totalMs": 12, "dnsMs": 1 },
        }));
        snap.history_detail = Some(json!({
            "id": "h1", "name": long_line, "kind": "api", "url": format!("https://api.test/{long_line}"),
            "status": 200, "timeMs": 12, "at": 1700000000000u64,
            "response": { "body": format!("{long_line}\n{}", "y".repeat(4000)) },
        }));
        snap.find_query = "LONGWORD".into();
        snap.modal_fields
            .insert("response.view".into(), "raw".into());
        let inputs: HashMap<String, gpui_kit::Entity<InputState>> = HashMap::new();
        let textareas: HashMap<String, gpui_kit::Entity<TextareaState>> = HashMap::new();
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for tab in ResponseTab::ALL {
                let cx = Cx {
                    snap: &snap,
                    mode,
                    view: SideView::Apis,
                    detail_tab: DetailTab::Debug,
                    editor_tab: EditorTab::Params,
                    response_tab: tab,
                    show_console: false,
                    stacked: false,
                    dispatch: None,
                    inputs: &inputs,
                    textareas: &textareas,
                    var_menu: None,
                    context_menu: None,
                    window_width: 1280.,
                    window_height: 820.,
                    split_h: None,
                    split_v: None,
                };
                let _ = response::response_viewer(&cx);
            }
            for view in ["raw", "pretty", "tree"] {
                snap.modal_fields
                    .insert("response.view".into(), view.into());
                let cx = Cx {
                    snap: &snap,
                    mode,
                    view: SideView::Apis,
                    detail_tab: DetailTab::History,
                    editor_tab: EditorTab::Params,
                    response_tab: ResponseTab::Body,
                    show_console: false,
                    stacked: false,
                    dispatch: None,
                    inputs: &inputs,
                    textareas: &textareas,
                    var_menu: None,
                    context_menu: None,
                    window_width: 1280.,
                    window_height: 820.,
                    split_h: None,
                    split_v: None,
                };
                let _ = detail::detail_content(&cx);
                let _ = side_pages::view_page(&cx);
            }
        }
    }

    #[test]
    fn status_helpers_reflect_sending_error_protocol_and_tab_kind() {
        let mut snap = WorkspaceSnapshot::default();
        assert_eq!(status_state_text(&snap), "已就绪");
        snap.is_sending = true;
        assert_eq!(status_state_text(&snap), "发送中…");
        snap.is_sending = false;
        snap.error = Some("失败".into());
        assert_eq!(status_state_text(&snap), "存在错误");

        snap.draft["protocol"] = json!("grpc");
        snap.draft["method"] = json!("post");
        assert_eq!(
            status_protocol_method(&snap),
            ("GRPC".into(), "post".into())
        );
        let mut no_proto = WorkspaceSnapshot::default();
        no_proto.draft.as_object_mut().unwrap().remove("protocol");
        no_proto.draft["method"] = json!("DELETE");
        assert_eq!(
            status_protocol_method(&no_proto),
            ("HTTP".into(), "DELETE".into())
        );

        let mut with_tabs = rich_snapshot();
        assert_eq!(
            status_view_kind_label(&with_tabs, SideView::Apis),
            "接口管理 · 接口视图"
        );
        with_tabs.active_tab = Some("case-1".into());
        assert_eq!(
            status_view_kind_label(&with_tabs, SideView::Cases),
            "用例 · 用例视图"
        );
        with_tabs.active_tab = Some("missing".into());
        assert_eq!(
            status_view_kind_label(&with_tabs, SideView::Docs),
            "接口文档 · 接口视图"
        );
        assert_eq!(STATUS_SYNC_LABEL, "同步 本机模式");
        let mut git_snap = WorkspaceSnapshot {
            sync_mode: "git".into(),
            git_dir: "/tmp/reqora-sync".into(),
            git_status: Some(json!({
                "available": true, "repo": true, "branch": "main", "dirty": true,
                "changedFiles": ["reqora.requests.yaml"]
            })),
            ..Default::default()
        };
        assert_eq!(
            status_sync_label(&git_snap),
            "同步 Git · 分支 main · 有未提交改动 · 1 文件 · reqora-sync"
        );
        git_snap
            .git_conflicts
            .push(json!({ "domain": "requests", "id": "r1" }));
        assert!(status_sync_label(&git_snap).contains("冲突 1"));
        git_snap.git_error = Some("token=secret-value".into());
        assert!(!status_sync_label(&git_snap).contains("secret-value"));
    }

    #[test]
    fn split_geometry_clamps_both_panes() {
        assert_eq!(split_first_extent(0.5, 1000.), 500.);
        assert!((split_first_extent(-2., 1000.) - 200.).abs() < 0.01);
        assert!((split_first_extent(9., 1000.) - 800.).abs() < 0.01);
        assert_eq!(split_first_extent(0.5, 0.), 0.);
        assert!((split_first_extent(f32::NAN, 1000.) - 520.).abs() < 0.01);
        assert_eq!(split_drag_range(1000.), (200., 800.));
        let (min, max) = split_drag_range(100.);
        assert!(
            min >= 160. && max > min,
            "tiny extent stays usable: {min}..{max}"
        );
        let (min, max) = split_drag_range(320.);
        assert_eq!(min, 160.);
        assert_eq!(max, 161.);
    }

    #[test]
    fn tab_drag_and_rename_helpers_match_state() {
        let mut snap = rich_snapshot();
        assert!(!tab_is_dragging(&snap, "r1"));
        snap.dragging_tab = Some("r1".into());
        assert!(tab_is_dragging(&snap, "r1"));
        assert!(!tab_is_dragging(&snap, "case-1"));
        snap.renaming_tab = Some("case-1".into());
        assert!(tab_is_renaming(&snap, "case-1"));
        assert!(!tab_is_renaming(&snap, "r1"));
    }

    #[test]
    fn draft_to_curl_redacts_tokens_and_query_secrets() {
        let snap = rich_snapshot();
        let curl = response::draft_to_curl(&snap.draft);
        assert!(!curl.contains("abcdefghijklmnop"), "bearer leaked: {curl}");
        assert!(!curl.contains("abc123"), "query token leaked: {curl}");
        assert!(
            !curl.contains("supersecret"),
            "body password leaked: {curl}"
        );
        assert!(!curl.contains("tok-secret"), "auth token leaked: {curl}");
        assert!(curl.contains("page=2"), "non-secret query stays: {curl}");
    }

    #[test]
    fn view_tree_constructs_across_modes_views_tabs_and_overlays() {
        let snap = rich_snapshot();
        const VIEWS: [SideView; 8] = [
            SideView::Apis,
            SideView::Cases,
            SideView::Scenarios,
            SideView::Suites,
            SideView::OpenApi,
            SideView::Models,
            SideView::Docs,
            SideView::History,
        ];
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for view in VIEWS {
                smoke(
                    &snap,
                    mode,
                    view,
                    DetailTab::Debug,
                    EditorTab::Params,
                    ResponseTab::Body,
                    "request",
                );
            }
            for detail_tab in DetailTab::ALL {
                smoke(
                    &snap,
                    mode,
                    SideView::Apis,
                    detail_tab,
                    EditorTab::Headers,
                    ResponseTab::Headers,
                    "request",
                );
            }
            for editor_tab in EditorTab::ALL {
                smoke(
                    &snap,
                    mode,
                    SideView::Apis,
                    DetailTab::Edit,
                    editor_tab,
                    ResponseTab::Raw,
                    "request",
                );
            }
            for response_tab in ResponseTab::ALL {
                smoke(
                    &snap,
                    mode,
                    SideView::Apis,
                    DetailTab::Debug,
                    EditorTab::Body,
                    response_tab,
                    "request",
                );
            }
            for settings_tab in [
                "request", "ai", "script", "database", "project", "runtime", "collab", "org",
                "admin",
            ] {
                smoke(
                    &snap,
                    mode,
                    SideView::Apis,
                    DetailTab::Debug,
                    EditorTab::Params,
                    ResponseTab::Body,
                    settings_tab,
                );
            }
        }
        let mut stacked = rich_snapshot();
        stacked.stacked = true;
        smoke(
            &stacked,
            ThemeMode::Dark,
            SideView::Apis,
            DetailTab::Edit,
            EditorTab::Params,
            ResponseTab::Body,
            "request",
        );
    }

    #[test]
    fn english_language_snapshot_constructs_all_views_and_uses_translated_labels() {
        let mut snap = rich_snapshot();
        snap.lang = "en".into();
        snap.snapshot["settings"]["language"] = json!("en");
        crate::i18n::set_lang(Lang::En);
        assert_eq!(
            crate::i18n::localize_text("本地优先 · 多协议 API 工作台"),
            "Local-first · multi-protocol API workbench"
        );
        smoke(
            &snap,
            ThemeMode::Light,
            SideView::Apis,
            DetailTab::Debug,
            EditorTab::Params,
            ResponseTab::Body,
            "request",
        );
        smoke(
            &snap,
            ThemeMode::Dark,
            SideView::Scenarios,
            DetailTab::History,
            EditorTab::Settings,
            ResponseTab::Validate,
            "request",
        );
        smoke(
            &snap,
            ThemeMode::Dark,
            SideView::Suites,
            DetailTab::Revisions,
            EditorTab::Headers,
            ResponseTab::Curl,
            "request",
        );
        smoke(
            &snap,
            ThemeMode::Light,
            SideView::Docs,
            DetailTab::Docs,
            EditorTab::Body,
            ResponseTab::Timing,
            "request",
        );
        let inputs: HashMap<String, gpui_kit::Entity<InputState>> = HashMap::new();
        let textareas: HashMap<String, gpui_kit::Entity<TextareaState>> = HashMap::new();
        let cx = Cx {
            snap: &snap,
            mode: ThemeMode::Light,
            view: SideView::Apis,
            detail_tab: DetailTab::Debug,
            editor_tab: EditorTab::Params,
            response_tab: ResponseTab::Body,
            show_console: false,
            stacked: false,
            dispatch: None,
            inputs: &inputs,
            textareas: &textareas,
            var_menu: None,
            context_menu: None,
            window_width: 1280.,
            window_height: 820.,
            split_h: None,
            split_v: None,
        };
        assert_eq!(cx.lang(), Lang::En);
        assert_eq!(cx.t("core.lang.title"), "Switch UI language");
        assert_eq!(crate::i18n::localize_text("设置…"), "Settings…");
        crate::i18n::set_lang(Lang::Zh);
    }

    #[test]
    fn view_tree_constructs_for_sending_loading_error_conflict_and_rename_states() {
        let mut sending = rich_snapshot();
        sending.is_sending = true;
        sending.response = None;
        smoke(
            &sending,
            ThemeMode::Dark,
            SideView::Apis,
            DetailTab::Debug,
            EditorTab::Params,
            ResponseTab::Body,
            "request",
        );

        let loading = WorkspaceSnapshot::default();
        smoke(
            &loading,
            ThemeMode::Light,
            SideView::Apis,
            DetailTab::Docs,
            EditorTab::Params,
            ResponseTab::Body,
            "request",
        );

        let load_error = WorkspaceSnapshot {
            loading: false,
            load_error: Some("无法读取工作区: token=abc123".into()),
            ..Default::default()
        };
        smoke(
            &load_error,
            ThemeMode::Dark,
            SideView::Apis,
            DetailTab::Docs,
            EditorTab::Params,
            ResponseTab::Body,
            "request",
        );

        let mut problem = rich_snapshot();
        problem.error = Some("保存失败".into());
        problem.toast =
            Some(json!({ "level": "error", "text": "保存失败: password={{password}}" }));
        problem.conflict = Some("检测到外部写入（MCP / CLI），自动保存已暂停".into());
        problem.renaming_tab = Some("r1".into());
        problem
            .modal_fields
            .insert("tab.rename".into(), "新名称".into());
        problem.dragging_tab = Some("case-1".into());
        problem.response =
            Some(json!({ "status": 0, "errorCode": "network", "error": "连接失败" }));
        smoke(
            &problem,
            ThemeMode::Dark,
            SideView::Apis,
            DetailTab::Debug,
            EditorTab::Params,
            ResponseTab::Body,
            "request",
        );
        smoke(
            &problem,
            ThemeMode::Light,
            SideView::Cases,
            DetailTab::History,
            EditorTab::Auth,
            ResponseTab::Raw,
            "request",
        );
    }

    #[test]
    fn every_modal_overlay_constructs_in_both_modes() {
        const MODALS: &[&str] = &[
            "search",
            "environment",
            "settings",
            "import-export",
            "curl-current",
            "bulk-query",
            "about",
            "trash",
            "mcp",
            "grpc",
            "error-log",
            "bulk-edit",
            "conflict-merge",
            "code-template",
            "docs-page",
            "docs-site",
            "cloud-pull",
            "org",
            "sync-mode",
            "update-checker",
            "confirm",
            "confirm-close-tab",
            "confirm-danger-clear-history",
            "confirm-danger-clear-cookies",
            "confirm-danger-purge-trash",
            "collection-create",
            "collection-rename",
            "confirm-delete-collection",
            "collection-actions",
            "collection-auth",
            "request-create",
            "request-actions",
            "case-create",
            "folder-config",
            "case-edit",
            "confirm-delete-case",
            "scenario-create",
            "scenario-edit",
            "step-edit",
            "extract-add",
            "suite-create",
            "suite-edit",
            "confirm-delete-suite",
            "model-generate",
            "confirm-delete-model",
            "doc-create",
            "confirm-delete-doc",
            "revision-diff",
            "mock-rule",
            "ai-generate",
            "project-switcher",
            "bulk-edit-rows",
            "script-save",
        ];
        let mut snap = rich_snapshot();
        snap.conflict = Some("检测到外部写入".into());
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for key in MODALS {
                snap.modal = (*key).into();
                let inputs: HashMap<String, gpui_kit::Entity<InputState>> = HashMap::new();
                let textareas: HashMap<String, gpui_kit::Entity<TextareaState>> = HashMap::new();
                let cx = Cx {
                    snap: &snap,
                    mode,
                    view: SideView::Apis,
                    detail_tab: DetailTab::Debug,
                    editor_tab: EditorTab::Params,
                    response_tab: ResponseTab::Body,
                    show_console: false,
                    stacked: false,
                    dispatch: None,
                    inputs: &inputs,
                    textareas: &textareas,
                    var_menu: None,
                    context_menu: None,
                    window_width: 1280.,
                    window_height: 820.,
                    split_h: None,
                    split_v: None,
                };
                let _ = modals::modal_overlay(&cx);
            }
        }
    }

    #[test]
    fn environment_and_import_export_modal_states_construct_in_both_languages() {
        use crate::transfer::ImportPreview;
        let mut snap = rich_snapshot();
        snap.snapshot["environments"] = json!([
            {
                "id": "e1", "name": "开发",
                "variables": [
                    { "id": "v1", "key": "BASE", "value": "https://api.test", "enabled": true, "secret": false },
                    { "id": "v2", "key": "TOKEN", "value": "secret", "enabled": true, "secret": true }
                ],
                "headers": [{ "id": "h1", "key": "X-Tenant", "value": "acme", "enabled": true, "secret": false }],
                "initialVariables": [{ "id": "i1", "key": "BASE", "value": "https://old.test", "enabled": true, "secret": false }]
            },
            {
                "id": "e2", "name": "生产",
                "variables": [{ "id": "v3", "key": "BASE", "value": "https://prod.test", "enabled": true, "secret": false }],
                "headers": [{ "id": "h2", "key": "X-Env", "value": "prod", "enabled": true, "secret": false }]
            }
        ]);
        snap.snapshot["activeEnvironmentId"] = json!("e1");
        let inputs: HashMap<String, gpui_kit::Entity<InputState>> = HashMap::new();
        let textareas: HashMap<String, gpui_kit::Entity<TextareaState>> = HashMap::new();
        let render = |snap: &WorkspaceSnapshot, mode: ThemeMode, lang: Lang| {
            crate::i18n::set_lang(lang);
            widgets::reset_label_ids();
            let cx = Cx {
                snap,
                mode,
                view: SideView::Apis,
                detail_tab: DetailTab::Debug,
                editor_tab: EditorTab::Params,
                response_tab: ResponseTab::Body,
                show_console: false,
                stacked: false,
                dispatch: None,
                inputs: &inputs,
                textareas: &textareas,
                var_menu: None,
                context_menu: None,
                window_width: 1280.,
                window_height: 820.,
                split_h: None,
                split_v: None,
            };
            let _ = modals::modal_overlay(&cx);
        };
        for lang in [Lang::Zh, Lang::En] {
            for mode in [ThemeMode::Light, ThemeMode::Dark] {
                snap.modal = "environment".into();
                snap.modal_fields.insert("env.selected".into(), "e1".into());
                snap.modal_fields.insert("env.name".into(), "开发".into());
                for view in ["edit", "compare", "drift"] {
                    snap.modal_fields.insert("env.view".into(), view.into());
                    if view == "compare" {
                        snap.modal_fields
                            .insert("env.compareSource".into(), "e2".into());
                        snap.modal_fields
                            .insert("env.merge.vars".into(), json!(["BASE"]).to_string());
                        snap.modal_fields
                            .insert("env.merge.headers".into(), json!(["x-env"]).to_string());
                        snap.modal_fields.insert("env.overwrite".into(), "1".into());
                        snap.modal_fields
                            .insert("env.mergedCount".into(), "2".into());
                        snap.modal_fields
                            .insert("env.mergedSource".into(), "生产".into());
                        snap.modal_fields
                            .insert("env.mergedTarget".into(), "开发".into());
                    }
                    render(&snap, mode, lang);
                }
                snap.modal_fields
                    .insert("env.pendingDelete".into(), "e2".into());
                snap.modal_fields.insert("env.view".into(), "edit".into());
                render(&snap, mode, lang);
                snap.modal_fields.remove("env.pendingDelete");

                snap.modal = "import-export".into();
                snap.modal_fields.insert("ie.mode".into(), "import".into());
                snap.modal_fields
                    .insert("import.targetCollection".into(), "c1".into());
                snap.modal_fields.insert(
                    "import.folderChoice".into(),
                    crate::transfer::NEW_FOLDER.into(),
                );
                snap.modal_fields
                    .insert("import.newFolder".into(), "".into());
                let preview = ImportPreview {
                    format: "curl".into(),
                    collection_names: vec!["cURL 导入".into()],
                    request_count: 1,
                    environment_names: vec!["开发".into()],
                    model_names: vec!["模型".into()],
                    variable_names: vec!["BASE".into()],
                    warnings: vec!["warning".into()],
                    error: None,
                    package_files: None,
                };
                snap.modal_fields.insert(
                    "import.preview".into(),
                    serde_json::to_string(&preview).unwrap(),
                );
                snap.modal_fields
                    .insert("import.pendingName".into(), "粘贴的 cURL 命令".into());
                snap.modal_fields
                    .insert("import.message".into(), "解析失败".into());
                snap.modal_fields
                    .insert("import.messageKind".into(), "error".into());
                render(&snap, mode, lang);
                let broken = ImportPreview {
                    format: "postman".into(),
                    error: Some("bad json".into()),
                    ..Default::default()
                };
                snap.modal_fields.insert(
                    "import.preview".into(),
                    serde_json::to_string(&broken).unwrap(),
                );
                render(&snap, mode, lang);
                snap.modal_fields.insert(
                    "import.targetCollection".into(),
                    crate::transfer::NEW_COLLECTION.into(),
                );
                snap.modal_fields.insert(
                    "import.folderChoice".into(),
                    crate::transfer::KEEP_FOLDER.into(),
                );
                snap.modal_fields.remove("import.preview");
                render(&snap, mode, lang);

                snap.modal_fields.insert("ie.mode".into(), "export".into());
                for spec in crate::transfer::EXPORT_FORMATS {
                    snap.modal_fields
                        .insert("export.family".into(), spec.family.id().into());
                    snap.modal_fields
                        .insert("export.format".into(), spec.id.into());
                    if spec.encrypted {
                        snap.modal_fields
                            .insert("export.password".into(), "pass".into());
                    } else {
                        snap.modal_fields.remove("export.password");
                    }
                    render(&snap, mode, lang);
                }
                snap.modal_fields
                    .insert("export.error".into(), "导出失败".into());
                render(&snap, mode, lang);
            }
        }
        crate::i18n::set_lang(Lang::Zh);
    }

    #[test]
    fn every_tab_group_and_menu_entry_registers_clickable_element_ids() {
        let snap = rich_snapshot();
        crate::i18n::set_lang(Lang::from_code(&snap.lang));
        let inputs: HashMap<String, gpui_kit::Entity<InputState>> = HashMap::new();
        let textareas: HashMap<String, gpui_kit::Entity<TextareaState>> = HashMap::new();
        let dispatch: Option<Arc<dyn Fn(Intent) + Send + Sync>> = Some(Arc::new(|_| {}));
        let render_with = |detail_tab: DetailTab,
                           editor_tab: EditorTab,
                           response_tab: ResponseTab,
                           render: &dyn Fn(&Cx<'_>)|
         -> u64 {
            widgets::reset_label_ids();
            let cx = Cx {
                snap: &snap,
                mode: ThemeMode::Light,
                view: SideView::Apis,
                detail_tab,
                editor_tab,
                response_tab,
                show_console: false,
                stacked: false,
                dispatch: dispatch.clone(),
                inputs: &inputs,
                textareas: &textareas,
                var_menu: None,
                context_menu: None,
                window_width: 1280.,
                window_height: 820.,
                split_h: None,
                split_v: None,
            };
            render(&cx);
            widgets::widget_id_count()
        };

        let detail_ids = render_with(
            DetailTab::Debug,
            EditorTab::Params,
            ResponseTab::Body,
            &|cx| {
                let _ = detail_tabs(cx);
            },
        );
        assert_eq!(
            detail_ids,
            DetailTab::ALL.len() as u64,
            "every detail tab needs an element id or GPUI drops its click handler (split toggles use explicit stateful ids)"
        );

        for tab in EditorTab::ALL {
            let count = render_with(DetailTab::Debug, tab, ResponseTab::Body, &|cx| {
                let _ = editor::request_editor(cx);
            });
            assert!(
                count >= EditorTab::ALL.len() as u64,
                "every editor sub-tab needs an element id (tab {})",
                tab.as_str()
            );
        }
        for tab in ResponseTab::ALL {
            let count = render_with(DetailTab::Debug, EditorTab::Params, tab, &|cx| {
                let _ = response::response_viewer(cx);
            });
            assert!(
                count >= ResponseTab::ALL.len() as u64,
                "every response sub-tab needs an element id (tab {})",
                tab.as_str()
            );
        }
        let topbar_ids = render_with(
            DetailTab::Debug,
            EditorTab::Params,
            ResponseTab::Body,
            &|cx| {
                let _ = topbar(cx);
            },
        );
        assert!(
            topbar_ids >= 1,
            "the project menu trigger needs an element id"
        );
        let sidebar_ids = render_with(
            DetailTab::Debug,
            EditorTab::Params,
            ResponseTab::Body,
            &|cx| {
                let _ = sidebar::sidebar(cx);
            },
        );
        assert!(sidebar_ids >= 2, "sidebar action menus need element ids");
    }

    #[test]
    fn editor_action_group_and_chrome_are_identical_in_zh_and_en() {
        let inputs: HashMap<String, gpui_kit::Entity<InputState>> = HashMap::new();
        let textareas: HashMap<String, gpui_kit::Entity<TextareaState>> = HashMap::new();
        let dispatch: Option<Arc<dyn Fn(Intent) + Send + Sync>> = Some(Arc::new(|_| {}));
        let mut counts = Vec::new();
        for lang in [Lang::Zh, Lang::En] {
            crate::i18n::set_lang(lang);
            let mut snap = rich_snapshot();
            snap.lang = lang.code().into();
            let cx = Cx {
                snap: &snap,
                mode: ThemeMode::Light,
                view: SideView::Apis,
                detail_tab: DetailTab::Debug,
                editor_tab: EditorTab::Params,
                response_tab: ResponseTab::Body,
                show_console: false,
                stacked: false,
                dispatch: dispatch.clone(),
                inputs: &inputs,
                textareas: &textareas,
                var_menu: None,
                context_menu: None,
                window_width: 1536.,
                window_height: 975.,
                split_h: None,
                split_v: None,
            };
            widgets::reset_label_ids();
            let _ = editor::request_editor(&cx);
            let editor_ids = widgets::widget_id_count();
            widgets::reset_label_ids();
            let _ = topbar(&cx);
            let topbar_ids = widgets::widget_id_count();
            widgets::reset_label_ids();
            let _ = sidebar::sidebar(&cx);
            let sidebar_ids = widgets::widget_id_count();
            widgets::reset_label_ids();
            let _ = response::response_viewer(&cx);
            let response_ids = widgets::widget_id_count();
            counts.push((editor_ids, topbar_ids, sidebar_ids, response_ids));
        }
        crate::i18n::set_lang(Lang::Zh);
        assert_eq!(
            counts[0], counts[1],
            "en and zh must expose the same clickable controls (editor, topbar, sidebar, response)"
        );
        assert!(
            counts[0].0 >= 12,
            "editor action group (method, send, send menu, save, copy link, protocol, SSE, dock) must be present: {}",
            counts[0].0
        );
        assert!(
            counts[0].1 >= 1,
            "the project menu trigger must be present: {}",
            counts[0].1
        );
        assert!(
            counts[0].2 >= 4,
            "sidebar actions must be present: {}",
            counts[0].2
        );
        assert!(
            counts[0].3 >= 10,
            "response tabs must be present: {}",
            counts[0].3
        );

        crate::i18n::set_lang(Lang::En);
        for (zh, en) in [
            ("发送", "Send"),
            ("发送并下载", "Send and Download"),
            ("保存", "Save"),
            ("复制链接", "Copy link"),
            ("取消发送", "Cancel send"),
            ("只读冻结", "Read-only frozen"),
            ("已就绪", "Ready"),
            ("关闭", "Close"),
            ("参数名", "Parameter name"),
            (
                "参数值（支持 {{变量}}）",
                "Parameter value (supports {{var}})",
            ),
            ("Header 名", "Header name"),
            (
                "Header 值（支持 {{变量}}）",
                "Header value (supports {{var}})",
            ),
            ("创建文件夹", "Create folder"),
        ] {
            let localized = crate::i18n::localize_text(zh);
            assert_eq!(localized, en, "English label for {zh}");
            assert!(
                !localized.is_empty()
                    && !localized
                        .chars()
                        .any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch))
            );
        }
        crate::i18n::set_lang(Lang::Zh);
    }

    #[test]
    fn send_action_group_renders_for_normal_unknown_and_empty_drafts_zh_en() {
        let inputs: HashMap<String, gpui_kit::Entity<InputState>> = HashMap::new();
        let textareas: HashMap<String, gpui_kit::Entity<TextareaState>> = HashMap::new();
        let dispatch: Option<Arc<dyn Fn(Intent) + Send + Sync>> = Some(Arc::new(|_| {}));
        for lang in [Lang::Zh, Lang::En] {
            crate::i18n::set_lang(lang);
            for detail_tab in [DetailTab::Debug, DetailTab::Edit] {
                for (case, draft) in [
                    (
                        "normal http",
                        json!({
                            "id": "r1", "name": "normal", "method": "GET", "protocol": "http",
                            "url": "https://api.test/x", "body": { "type": "none" }, "auth": { "type": "none" }
                        }),
                    ),
                    (
                        "unknown protocol",
                        json!({
                            "id": "r2", "name": "unknown", "method": "GET", "protocol": "unknown", "url": ""
                        }),
                    ),
                    (
                        "empty protocol",
                        json!({
                            "id": "r3", "name": "empty", "method": "GET", "protocol": "", "url": ""
                        }),
                    ),
                    (
                        "missing protocol",
                        json!({
                            "id": "r4", "name": "missing", "method": "GET", "url": ""
                        }),
                    ),
                    ("empty draft", json!({})),
                    ("null draft", Value::Null),
                ] {
                    let mut snap = rich_snapshot();
                    snap.lang = lang.code().into();
                    snap.draft = draft;
                    snap.is_sending = false;
                    snap.send_menu_open = false;
                    snap.response = None;
                    snap.error = None;
                    let cx = Cx {
                        snap: &snap,
                        mode: ThemeMode::Light,
                        view: SideView::Apis,
                        detail_tab,
                        editor_tab: EditorTab::Params,
                        response_tab: ResponseTab::Body,
                        show_console: false,
                        stacked: false,
                        dispatch: dispatch.clone(),
                        inputs: &inputs,
                        textareas: &textareas,
                        var_menu: None,
                        context_menu: None,
                        window_width: 1536.,
                        window_height: 975.,
                        split_h: None,
                        split_v: None,
                    };
                    widgets::reset_label_ids();
                    let _ = editor::request_editor(&cx);
                    let ids = widgets::button_ids();
                    assert!(
                        ids.iter().any(|id| id.contains("editor-send")),
                        "{lang:?}/{detail_tab:?}/{case}: send button missing; buttons={ids:?}"
                    );
                    assert!(
                        ids.iter().any(|id| id.contains("editor-send-toggle")),
                        "{lang:?}/{detail_tab:?}/{case}: send split-menu toggle missing; buttons={ids:?}"
                    );
                    assert!(
                        ids.iter().any(|id| id.contains("editor-save")),
                        "{lang:?}/{detail_tab:?}/{case}: save action missing; buttons={ids:?}"
                    );
                }
                // Web `RequestEditor.tsx` hides the HTTP send group for ws/mqtt
                // because those protocols are driven from dedicated panels.
                for protocol in ["ws", "mqtt"] {
                    let mut snap = rich_snapshot();
                    snap.lang = lang.code().into();
                    snap.draft = json!({ "id": "r5", "name": "p", "method": "GET", "protocol": protocol, "url": "" });
                    snap.is_sending = false;
                    let cx = Cx {
                        snap: &snap,
                        mode: ThemeMode::Light,
                        view: SideView::Apis,
                        detail_tab,
                        editor_tab: EditorTab::Params,
                        response_tab: ResponseTab::Body,
                        show_console: false,
                        stacked: false,
                        dispatch: dispatch.clone(),
                        inputs: &inputs,
                        textareas: &textareas,
                        var_menu: None,
                        context_menu: None,
                        window_width: 1536.,
                        window_height: 975.,
                        split_h: None,
                        split_v: None,
                    };
                    widgets::reset_label_ids();
                    let _ = editor::request_editor(&cx);
                    let ids = widgets::button_ids();
                    assert!(
                        !ids.iter().any(|id| id.contains("editor-send")),
                        "{lang:?}/{detail_tab:?}/{protocol}: HTTP send must stay hidden like Web; buttons={ids:?}"
                    );
                }
            }
        }
        crate::i18n::set_lang(Lang::Zh);
    }

    #[test]
    fn editor_subtabs_render_for_scripts_assertions_body_kinds_and_bulk_modal() {
        // Pre/Post script editor: sample, library insert, filter and collapsed helpers.
        let mut scripts = rich_snapshot();
        scripts.draft["preScript"] = json!("setVar('a', 1);\nlog(getVar('a'));");
        scripts.draft["postScript"] = json!("test('ok', () => assert(response.ok));");
        scripts.snapshot["scriptLibrary"] = json!([
            { "id": "s1", "name": "Trace", "description": "", "code": "setHeader('X', '1');" }
        ]);
        scripts
            .modal_fields
            .insert("script.pre.filter".into(), "header".into());
        scripts
            .modal_fields
            .insert("script.post.helpersCollapsed".into(), "1".into());
        smoke(
            &scripts,
            ThemeMode::Light,
            SideView::Apis,
            DetailTab::Debug,
            EditorTab::PreScript,
            ResponseTab::Body,
            "request",
        );
        smoke(
            &scripts,
            ThemeMode::Dark,
            SideView::Apis,
            DetailTab::Debug,
            EditorTab::PostScript,
            ResponseTab::Body,
            "request",
        );
        {
            scripts.draft["preScript"] = json!("");
            scripts.draft["postScript"] = json!("");
            smoke(
                &scripts,
                ThemeMode::Light,
                SideView::Apis,
                DetailTab::Debug,
                EditorTab::PreScript,
                ResponseTab::Body,
                "request",
            );
        }
        scripts.modal = "script-save".into();
        scripts
            .modal_fields
            .insert("script.save.phase".into(), "post".into());
        scripts
            .modal_fields
            .insert("script.saveName".into(), "Saved".into());
        smoke(
            &scripts,
            ThemeMode::Dark,
            SideView::Apis,
            DetailTab::Debug,
            EditorTab::PostScript,
            ResponseTab::Body,
            "request",
        );

        // Structured assertions with example selector, pass/fail/skip/not-run states.
        let mut assertions = rich_snapshot();
        assertions.draft["doc"] = json!({
            "responses": [{ "name": "200 OK", "status": 200, "contentType": "application/json", "body": "{\"a\":1}" }]
        });
        assertions
            .modal_fields
            .insert("assertion.example".into(), "0".into());
        assertions.draft["assertions"] = json!([
            { "id": "a1", "enabled": true, "name": "", "source": "json", "path": "$.a", "op": "eq", "value": "1" },
            { "id": "a2", "enabled": true, "name": "状态", "source": "status", "path": "$", "op": "eq", "value": "500" },
            { "id": "a3", "enabled": false, "source": "text", "path": "$", "op": "contains", "value": "x" },
            { "id": "a4", "enabled": true, "source": "status", "path": "$", "op": "exists", "value": "" },
        ]);
        assertions.response = Some(json!({
            "status": 200,
            "headers": { "content-type": "application/json" },
            "body": "{\"a\":1}", "timeMs": 12, "sizeBytes": 7,
            "tests": [
                { "id": "a1", "ok": true, "name": "json eq 1", "message": "", "actual": "1", "source": "assertion" },
                { "id": "a2", "ok": false, "name": "状态", "message": "期望 eq 500，实际 200", "actual": "200", "source": "assertion" },
                { "name": "期望状态码 200", "ok": true, "message": "实际状态码 200", "source": "expect" },
            ],
        }));
        smoke(
            &assertions,
            ThemeMode::Light,
            SideView::Apis,
            DetailTab::Debug,
            EditorTab::Assertions,
            ResponseTab::Assertions,
            "request",
        );
        smoke(
            &assertions,
            ThemeMode::Dark,
            SideView::Apis,
            DetailTab::Debug,
            EditorTab::Assertions,
            ResponseTab::Tests,
            "request",
        );
        assertions.draft["assertions"] = json!([]);
        smoke(
            &assertions,
            ThemeMode::Light,
            SideView::Apis,
            DetailTab::Debug,
            EditorTab::Assertions,
            ResponseTab::Assertions,
            "request",
        );

        // Every body kind, including malformed JSON, empty/new form-data file rows.
        let bodies = [
            json!({ "type": "none" }),
            json!({ "type": "json", "content": "{\n  \"a\": 1\n}" }),
            json!({ "type": "json", "content": "{broken" }),
            json!({ "type": "raw", "content": "hello", "contentType": "text/plain" }),
            json!({ "type": "formUrlEncoded", "items": [
                { "id": "f1", "key": "a", "value": "1", "enabled": true, "type": "text" },
                { "id": "f2", "key": "off", "value": "2", "enabled": false, "type": "text" },
            ] }),
            json!({ "type": "formData", "items": [
                { "id": "b1", "key": "note", "value": "x", "enabled": true, "file": false, "fileName": "", "contentType": "", "type": "text" },
                { "id": "b2", "key": "avatar", "value": "aGVsbG8=", "enabled": true, "file": true, "fileName": "a.png", "contentType": "image/png", "type": "file" },
                { "id": "b3", "key": "pending", "value": "", "enabled": true, "file": true, "fileName": "", "contentType": "", "type": "file" },
            ] }),
            json!({ "type": "binary", "data": "aGVsbG8=", "fileName": "a.bin", "contentType": "application/octet-stream" }),
            json!({ "type": "binary", "data": "", "fileName": "", "contentType": "" }),
            json!({ "type": "graphql", "query": "query { a }", "variables": "{\n  \"id\": 1\n}" }),
        ];
        for (index, body) in bodies.into_iter().enumerate() {
            let mut snap = rich_snapshot();
            snap.draft["body"] = body;
            let mode = if index % 2 == 0 {
                ThemeMode::Light
            } else {
                ThemeMode::Dark
            };
            smoke(
                &snap,
                mode,
                SideView::Apis,
                DetailTab::Debug,
                EditorTab::Body,
                ResponseTab::Body,
                "request",
            );
        }

        // GraphQL schema outline (expanded + introspecting/error states).
        let mut graphql = rich_snapshot();
        graphql.draft["body"] = json!({ "type": "graphql", "query": "", "variables": "" });
        graphql.modal_fields.insert("graphql.schema".into(), json!({
            "queryType": "Query",
            "mutationType": "Mutation",
            "types": [{
                "name": "Query",
                "kind": "OBJECT",
                "description": null,
                "fields": [{ "name": "user", "description": null, "type": "User", "args": [{ "name": "id", "type": "ID!" }] }]
            }]
        }).to_string());
        smoke(
            &graphql,
            ThemeMode::Light,
            SideView::Apis,
            DetailTab::Debug,
            EditorTab::Body,
            ResponseTab::Body,
            "request",
        );
        graphql
            .modal_fields
            .insert("graphql.introspecting".into(), "1".into());
        graphql
            .modal_fields
            .insert("graphql.error".into(), "请求超时 token=abc".into());
        graphql.modal_fields.remove("graphql.schema");
        smoke(
            &graphql,
            ThemeMode::Dark,
            SideView::Apis,
            DetailTab::Debug,
            EditorTab::Body,
            ResponseTab::Body,
            "request",
        );

        // Bearer JWT inspector card (invalid token) and mTLS file picker chips.
        let mut auth = rich_snapshot();
        auth.draft["auth"] = json!({ "type": "bearer", "token": "header.payload.signature" });
        smoke(
            &auth,
            ThemeMode::Light,
            SideView::Apis,
            DetailTab::Debug,
            EditorTab::Auth,
            ResponseTab::Body,
            "request",
        );
        auth.draft["auth"] = json!({ "type": "mtls", "certPem": "", "keyPem": "", "caPem": "" });
        smoke(
            &auth,
            ThemeMode::Dark,
            SideView::Apis,
            DetailTab::Debug,
            EditorTab::Auth,
            ResponseTab::Body,
            "request",
        );

        // Settings panel with active env, show-values toggle and secret variable.
        let mut settings = rich_snapshot();
        settings.snapshot["activeEnvironmentId"] = json!("e1");
        settings.snapshot["environments"] = json!([{
            "id": "e1", "name": "开发", "variables": [
                { "key": "BASE", "value": "https://api.test", "enabled": true },
                { "key": "TOKEN", "value": "plain-demo-secret", "enabled": true, "secret": true },
            ]
        }]);
        settings
            .modal_fields
            .insert("settings.env.show".into(), "1".into());
        settings.draft["httpVersion"] = json!("http2");
        settings.draft["stream"] = json!("on");
        smoke(
            &settings,
            ThemeMode::Light,
            SideView::Apis,
            DetailTab::Debug,
            EditorTab::Settings,
            ResponseTab::Body,
            "request",
        );
        settings.snapshot["environments"] = json!([]);
        settings
            .modal_fields
            .insert("settings.env.show".into(), "0".into());
        smoke(
            &settings,
            ThemeMode::Dark,
            SideView::Apis,
            DetailTab::Debug,
            EditorTab::Settings,
            ResponseTab::Body,
            "request",
        );

        // Bulk edit modal: valid decode with tabs/preview, json decode error, copied state.
        let mut bulk = rich_snapshot();
        bulk.modal = "bulk-edit-rows".into();
        bulk.modal_fields
            .insert("bulk.target".into(), "headers".into());
        bulk.modal_fields
            .insert("bulk.text".into(), "x-trace: 1\nX-User: neo".into());
        bulk.modal_fields.insert("bulk.format".into(), "kv".into());
        bulk.modal_fields
            .insert("bulk.caseStyle".into(), "camel".into());
        bulk.modal_fields
            .insert("bulk.mode".into(), "append".into());
        bulk.modal_fields.insert("bulk.copied".into(), "1".into());
        smoke(
            &bulk,
            ThemeMode::Light,
            SideView::Apis,
            DetailTab::Debug,
            EditorTab::Params,
            ResponseTab::Body,
            "request",
        );
        bulk.modal_fields
            .insert("bulk.format".into(), "json".into());
        bulk.modal_fields.insert("bulk.text".into(), "{".into());
        bulk.modal_fields.remove("bulk.copied");
        smoke(
            &bulk,
            ThemeMode::Dark,
            SideView::Apis,
            DetailTab::Debug,
            EditorTab::Headers,
            ResponseTab::Body,
            "request",
        );
    }

    #[test]
    fn every_view_and_panel_survives_extreme_data_at_narrow_and_wide_viewports() {
        const VIEWS: [SideView; 8] = [
            SideView::Apis,
            SideView::Cases,
            SideView::Scenarios,
            SideView::Suites,
            SideView::OpenApi,
            SideView::Models,
            SideView::Docs,
            SideView::History,
        ];
        let long = format!("{}{}", "超长标题😀".repeat(180), "🧪".repeat(80));
        let mut extreme = rich_snapshot();
        extreme.snapshot["collections"] = Value::Array(
            (0..120)
                .map(|index| {
                    json!({
                        "id": format!("c-{index}"),
                        "name": format!("{long}-{index}"),
                        "folders": ["父级/子级🪪"],
                        "items": [{
                            "id": format!("r-{index}"),
                            "name": format!("{long}-{index}"),
                            "method": "OPTIONS",
                            "url": format!("https://api.test/{}?value=😀中的空格", "x".repeat(400)),
                            "folder": "父级/子级🪪"
                        }]
                    })
                })
                .collect(),
        );
        extreme.snapshot["environments"] = json!([{
            "id": "e-long",
            "name": long,
            "variables": [{ "key": long, "value": "🔐".repeat(1000), "enabled": true }]
        }]);
        extreme.snapshot["activeEnvironmentId"] = json!("missing-environment");
        extreme.snapshot["cases"] = json!([{
            "id": "case-long", "name": long, "request": extreme.draft.clone()
        }]);
        extreme.snapshot["scenarios"] = json!([{
            "id": "scenario-long", "name": long, "description": long,
            "steps": [{ "id": "step-long", "name": long, "source": { "kind": "wait", "ms": 0 } }]
        }]);
        extreme.snapshot["suites"] = json!([{
            "id": "suite-long", "name": long,
            "items": [{ "id": "item-long", "kind": "case", "refId": "missing-case" }]
        }]);
        extreme.snapshot["dataModels"] = json!([{
            "id": "model-long", "name": long, "schemaText": "{broken",
            "description": long
        }]);
        extreme.snapshot["docPages"] = json!([{
            "id": "doc-long", "title": long, "group": long,
            "body": format!("{long}\n# 结束"), "slug": "missing-resource"
        }]);
        extreme.tabs = vec![OpenTab {
            id: "missing-request".into(),
            kind: "request".into(),
            name: long.clone(),
            method: "OPTIONS".into(),
            dirty: true,
            frozen: false,
        }];
        extreme.draft["name"] = json!(long);
        extreme.draft["url"] = json!(format!("https://api.test/{}", "路径😀".repeat(300)));
        extreme.response = Some(json!({
            "status": 500,
            "headers": { "content-type": "application/json" },
            "body": format!("{{\"broken\":\"{long}"),
            "timeMs": u64::MAX,
            "sizeBytes": u64::MAX
        }));
        extreme.logs = (0..1000).map(|index| format!("{index}: {long}")).collect();
        extreme.log_times = (0..1000).collect();
        extreme.log_sources = (0..1000)
            .map(|index| if index % 2 == 0 { "http" } else { "ws" }.into())
            .collect();

        for (width, height) in [(320., 240.), (600., 480.), (1600., 1200.)] {
            for mode in [ThemeMode::Light, ThemeMode::Dark] {
                for (index, view) in VIEWS.into_iter().enumerate() {
                    smoke_at(
                        &extreme,
                        mode,
                        view,
                        DetailTab::ALL[index % DetailTab::ALL.len()],
                        EditorTab::ALL[index % EditorTab::ALL.len()],
                        ResponseTab::ALL[index % ResponseTab::ALL.len()],
                        "request",
                        width,
                        height,
                    );
                }
                let empty = WorkspaceSnapshot {
                    loading: false,
                    snapshot: json!({
                        "collections": [], "environments": [], "cases": [], "scenarios": [],
                        "suites": [], "models": [], "docPages": [], "history": []
                    }),
                    ..Default::default()
                };
                smoke_at(
                    &empty,
                    mode,
                    SideView::Apis,
                    DetailTab::Debug,
                    EditorTab::Params,
                    ResponseTab::Body,
                    "request",
                    width,
                    height,
                );
            }
        }
    }
}
