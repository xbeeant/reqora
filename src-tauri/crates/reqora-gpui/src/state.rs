//! UI-facing state: workspace snapshot, drafts, tabs, response and modal flags.
//! All mutations pass through the workspace Intent queue; the UI never touches
//! `reqora-core` or the filesystem directly.

use serde_json::Value;
use std::collections::BTreeMap;

pub type Snapshot = Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideView {
    Apis,
    Cases,
    Scenarios,
    Models,
    Docs,
    History,
}

impl SideView {
    pub fn label(self) -> &'static str {
        match self {
            Self::Apis => "接口",
            Self::Cases => "用例",
            Self::Scenarios => "场景",
            Self::Models => "模型",
            Self::Docs => "文档",
            Self::History => "历史",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetailTab {
    Docs,
    Edit,
    Debug,
    History,
    Revisions,
    Benchmark,
    Cases,
    Mock,
}

impl DetailTab {
    pub const ALL: [Self; 8] = [
        Self::Docs, Self::Edit, Self::Debug, Self::History,
        Self::Revisions, Self::Benchmark, Self::Cases, Self::Mock,
    ];
    pub const READONLY: [Self; 4] = [Self::Debug, Self::History, Self::Revisions, Self::Benchmark];

    pub fn label(self) -> &'static str {
        match self {
            Self::Docs => "文档",
            Self::Edit => "编辑",
            Self::Debug => "调试",
            Self::History => "运行历史",
            Self::Revisions => "修订",
            Self::Benchmark => "压测",
            Self::Cases => "用例",
            Self::Mock => "Mock",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorTab {
    Params,
    Headers,
    Body,
    Auth,
    Scripts,
    Assertions,
    Settings,
}

impl EditorTab {
    pub const ALL: [Self; 7] = [
        Self::Params, Self::Headers, Self::Body, Self::Auth,
        Self::Scripts, Self::Assertions, Self::Settings,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Params => "请求参数",
            Self::Headers => "请求头",
            Self::Body => "请求体",
            Self::Auth => "鉴权",
            Self::Scripts => "脚本",
            Self::Assertions => "断言",
            Self::Settings => "设置",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResponseTab {
    Body,
    Sse,
    Timing,
    Raw,
    Headers,
    Cookies,
    Tests,
    Logs,
    Assertions,
    Validate,
    Curl,
}

impl ResponseTab {
    pub const ALL: [Self; 11] = [
        Self::Body, Self::Sse, Self::Timing, Self::Raw, Self::Headers,
        Self::Cookies, Self::Tests, Self::Logs, Self::Assertions, Self::Validate, Self::Curl,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Body => "Body",
            Self::Sse => "SSE",
            Self::Timing => "Timing",
            Self::Raw => "Raw",
            Self::Headers => "Headers",
            Self::Cookies => "Cookies",
            Self::Tests => "Tests",
            Self::Logs => "Logs",
            Self::Assertions => "断言",
            Self::Validate => "校验",
            Self::Curl => "cURL",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenTab {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub method: String,
    pub dirty: bool,
}

/// Serializable shape of the RequestSpec wire contract
/// (`src/lib/wireSpec.ts` <-> `reqora_core::models::RequestSpec`).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireRequestSpec {
    pub id: String,
    pub name: String,
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: Vec<Value>,
    #[serde(default)]
    pub query: Vec<Value>,
    #[serde(default)]
    pub body: Value,
    #[serde(default)]
    pub auth: Value,
    #[serde(default)]
    pub variables: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_redirects: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_tls: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_cookies: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_version: Option<String>,
}

/// Full desktop snapshot projection (the Web `WorkspaceSnapshot`).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopSnapshot {
    #[serde(default = "one")]
    pub version: u32,
    #[serde(default)]
    pub seeded: bool,
    #[serde(default)]
    pub collections: Vec<Collection>,
    #[serde(default)]
    pub environments: Vec<Environment>,
    #[serde(default)]
    pub active_environment_id: Option<String>,
    #[serde(default)]
    pub cases: Vec<serde_json::Value>,
    #[serde(default)]
    pub scenarios: Vec<serde_json::Value>,
    #[serde(default)]
    pub trash: Vec<serde_json::Value>,
    #[serde(default)]
    pub settings: serde_json::Value,
    #[serde(default)]
    pub theme: Option<String>,
}

fn one() -> u32 { 1 }

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Collection {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub auth: serde_json::Value,
    #[serde(default)]
    pub items: Vec<RequestItem>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestItem {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub protocol: Option<String>,
    #[serde(default)]
    pub headers: Vec<serde_json::Value>,
    #[serde(default)]
    pub query: Vec<serde_json::Value>,
    #[serde(default)]
    pub body: serde_json::Value,
    #[serde(default)]
    pub auth: serde_json::Value,
    #[serde(default)]
    pub doc: serde_json::Value,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Environment {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub variables: Vec<serde_json::Value>,
}

impl Default for DesktopSnapshot {
    fn default() -> Self {
        Self {
            version: 1, seeded: false, collections: Vec::new(), environments: Vec::new(),
            active_environment_id: None, cases: Vec::new(), scenarios: Vec::new(),
            trash: Vec::new(),
            settings: serde_json::json!({ "timeoutSecs": 30, "followRedirects": true, "verifyTls": true }),
            theme: None,
        }
    }
}

#[allow(clippy::large_enum_variant)]
/// Intent emitted by GPUI views. Workspace processes these on a single serial
/// queue with a monotonic generation and publishes `WorkspaceSnapshot` back.
pub enum Intent {
    LoadWorkspace,
    SaveSnapshot(Box<Snapshot>),
    SendRequest(Box<WireRequestSpec>),
    CancelSend(String),
    SetTheme(String),
    ToggleTheme,
    ToggleConsole,
    SetView(SideView),
    SaveRequest,
    Search,
    NewTab,
    CloseActiveTab,
    ToggleSplitLayout,

    SetDetailTab(DetailTab),
    SetEditorTab(EditorTab),
    SetResponseTab(ResponseTab),
    SelectRequest(String),
    NewRequest,
    CloseTab(String),
    SetDraftField(String, String),
    LoadHistory,
    ChangeProject(String),
    DismissError,
}
