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
    Suites,
    Models,
    Docs,
    History,
    OpenApi,
}

impl SideView {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Apis => "apis", Self::Cases => "cases", Self::Scenarios => "scenarios",
            Self::Suites => "suites", Self::Models => "models", Self::Docs => "docs",
            Self::History => "history",
            Self::OpenApi => "openapi",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Apis => "接口",
            Self::Cases => "用例",
            Self::Scenarios => "场景",
            Self::Suites => "套件",
            Self::Models => "模型",
            Self::Docs => "文档",
            Self::History => "历史",
            Self::OpenApi => "OpenAPI",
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

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Docs => "docs", Self::Edit => "edit", Self::Debug => "debug",
            Self::History => "history", Self::Revisions => "revisions",
            Self::Benchmark => "benchmark", Self::Cases => "cases", Self::Mock => "mock",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Docs => "文档",
            Self::Edit => "编辑",
            Self::Debug => "调试",
            Self::History => "历史",
            Self::Revisions => "版本",
            Self::Benchmark => "压测",
            Self::Cases => "测试用例",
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
    PreScript,
    PostScript,
    Assertions,
    Settings,
}

impl EditorTab {    pub fn as_str(self) -> &'static str {
        match self {
            Self::Params => "params", Self::Headers => "headers", Self::Body => "body",
            Self::Auth => "auth", Self::PreScript => "pre", Self::PostScript => "post",
            Self::Assertions => "assertions", Self::Settings => "settings",
        }
    }

    pub const ALL: [Self; 8] = [
        Self::Params, Self::Headers, Self::Body, Self::Auth,
        Self::PreScript, Self::PostScript, Self::Assertions, Self::Settings,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Params => "Params",
            Self::Headers => "Headers",
            Self::Body => "Body",
            Self::Auth => "Auth",
            Self::PreScript => "Pre-request Script",
            Self::PostScript => "Tests / 后置脚本",
            Self::Assertions => "Assertions",
            Self::Settings => "Settings",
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
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Body => "body", Self::Sse => "sse", Self::Timing => "timing",
            Self::Raw => "raw", Self::Headers => "headers", Self::Cookies => "cookies",
            Self::Tests => "tests", Self::Logs => "logs", Self::Assertions => "assertions",
            Self::Validate => "validate", Self::Curl => "curl",
        }
    }

    pub const ALL: [Self; 11] = [
        Self::Body, Self::Sse, Self::Timing, Self::Raw, Self::Headers,
        Self::Cookies, Self::Tests, Self::Logs, Self::Assertions, Self::Validate, Self::Curl,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Body => "Body",
            Self::Sse => "SSE / 时间线",
            Self::Timing => "耗时",
            Self::Raw => "原始报文",
            Self::Headers => "Headers",
            Self::Cookies => "Cookies",
            Self::Tests => "Tests",
            Self::Logs => "Script Logs",
            Self::Assertions => "Assertions",
            Self::Validate => "校验",
            Self::Curl => "代码",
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
    /// A frozen tab is read-only: the workspace keeps its draft cached but
    /// rejects edits, and the tab strip shows a read-only badge.
    pub frozen: bool,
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

#[derive(Clone)]
#[allow(clippy::large_enum_variant)]
/// Intent emitted by GPUI views. Workspace processes these on a single serial
/// queue with a monotonic generation and publishes `WorkspaceSnapshot` back.
pub enum Intent {
    LoadWorkspace,
    SaveSnapshot(Box<Snapshot>),
    SendRequest(Box<WireRequestSpec>),
    CancelSend(String),
    UnlockTab(String),
    SetTheme(String),
    ToggleTheme,
    ToggleConsole,
    SetView(SideView),
    SaveRequest,
    Search,
    NewTab,
    CloseActiveTab,
    ToggleSplitLayout,
    SetSplitLayout(bool),
    ToggleSendMenu,
    CloseSendMenu,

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
    OpenModal(String),
    CloseModal,
    SetSearchQuery(String),
    SetMethod(String),
    ApplyCustomMethod(String),
    OpenExternalUrl(String),
    OAuthBackgroundResult {
        op: String,
        result: Result<Value, String>,
    },
    SetUrl(String),
    SetDraftName(String),
    SetRowField(String, String, String, String),
    ToggleRowEnabled(String, String, String),
    ToggleRowSecret(String, String),
    /// Web KeyValueTable policy link: toggle explicit shared (`secret: false`) vs auto (unset).
    ToggleRowSecretPolicy(String, String),
    AddRow(String, String),
    DeleteRow(String, String),
    ImportText(String, String),
    ExportSnapshot,
    SetModalField(String, String),
    /// Remove a transient modal field (discard edit draft / restore generated).
    ResetModalField(String),
    InvokeProtocol(String, serde_json::Value),
    RunBenchmark(serde_json::Value),
    StartMock(serde_json::Value),
    StopMock,
    ClearHistory,
    RestoreTrash(String),
    DeleteTrash(String),
    BulkEdit(serde_json::Value),
    ResolveConflict(String),
    ApplyTemplate(String),
    CycleMethod,
    ChangeEnvironment(String),
    UpdateSettings(String, String),
    AddRowWithValues(String, String, String),
    SetBodyContent(String),
    ToggleProtocolDock,
    DeleteBodyItem(String),
    AddEnvVariable(String, String),
    DeleteEnvVariable(String),

    /// Build a wire spec from the active draft (protocol aware) and send it.
    SendCurrent,
    /// Send the active draft and persist the response body into the exports folder.
    SendCurrentDownload,
    /// Set a draft boolean (e.g. `useCookies`, `followRedirects`).
    SetDraftBool(String, bool),
    /// Switch the active tab without touching its cached draft.
    SetActiveTab(String),
    /// Close a tab, discarding unsaved edits.
    CloseTabForce(String),
    /// Save the active request into the workspace snapshot and close the tab.
    SaveAndCloseTab(String),
    /// Confirm the pending action recorded in `modal_fields`.
    ConfirmModal,
    /// Drain protocol event buffers (WS/MQTT frames) into the snapshot.
    RefreshProtocols,
    /// Refresh mock server status + access log.
    RefreshMock,
    /// Request/collection/sidebar mutations (`op` in the payload).
    CollectionOp(serde_json::Value),
    CaseOp(serde_json::Value),
    ScenarioOp(serde_json::Value),
    SuiteOp(serde_json::Value),
    ModelOp(serde_json::Value),
    /// OpenAPI specification designer mutations (info/servers/operation/schema/lint/export).
    OpenApiOp(serde_json::Value),
    DocOp(serde_json::Value),
    /// Per-request API documentation edits (`ApiDocView`): update doc,
    /// param meta, response examples, response params, save example/case.
    ApiDocOp(serde_json::Value),
    RevisionOp(serde_json::Value),
    SyncOp(serde_json::Value),
    TrashOp(serde_json::Value),
    MockOp(serde_json::Value),
    ProtocolOp(serde_json::Value),
    HistoryOp(serde_json::Value),
    EnvOp(serde_json::Value),
    /// Import/export dialog operations (stage / preview / confirm / export).
    TransferOp(serde_json::Value),
    ProjectOp(serde_json::Value),
    AiGenerate(serde_json::Value),
    /// Persist text into the local exports folder.
    SaveExport(String, String),
    /// Parse `a=1&b=2` / newline pairs into query rows.
    BulkQueryPaste(String),
    /// Append `{{variable}}` at the end of the request URL.
    InsertUrlVar(String),
    /// Start/end sidebar drag reorder operations.
    BeginDrag(String),
    DropOn(String),
    BeginTabDrag(String),
    DropOnTab(String),
    /// Double-click on a tab title enters inline rename mode.
    BeginTabRename(String),
    /// Inline rename input edits the pending tab name.
    SetTabRename(String),
    /// Commit the inline tab rename on Enter or blur.
    CommitTabRename,
    /// Abort the inline tab rename (Escape).
    CancelTabRename,
    /// Persist the editor/response split ratio (already clamped by workspace).
    SetSplitRatio(f32),
    /// Persist the contextual sidebar width after dragging its divider.
    SetSidebarWidth(f32),
    /// Show the startup loading overlay again before retrying the load.
    RetryLoadWorkspace,
    /// Dismiss the startup load failure overlay without reloading.
    DismissLoadError,
    /// Check the local workspace revision for external MCP/CLI writes.
    CheckExternalChanges(String),
    DismissToast,
    ConsoleFilter(String),
    ConsoleAutoscroll(bool),
    ClearConsole,
    /// Web `Sidebar` history kind filter (`all` / `api` / `case` / `scenario` / `benchmark`).
    SetHistoryKind(String),
    /// OAuth2 authorize / token / exchange against the active draft auth.
    OAuth2Op(serde_json::Value),
    /// Settings-center mutations (snippet/db/project/root/reset/admin/draft save).
    SettingsOp(serde_json::Value),
    /// Cloud collaboration login/logout/spaces/binding (real HTTP, no simulation).
    CloudOp(serde_json::Value),
    /// Editor-area declarative ops (`op` in the payload): body type switch,
    /// format JSON, assertion helpers, script save/library, bulk edit modal,
    /// file pickers and GraphQL introspection.
    EditorOp(serde_json::Value),
    ToggleSelectRequest(String),
    SetFindQuery(String),
    SetSettingsTab(String),
    /// Pointer-anchored right-click context menu: open / close.
    OpenContextMenu(Box<crate::ui::context_menu::ContextMenuTarget>, f32, f32),
    CloseContextMenu,
    /// Keyboard highlight index inside the open context menu.
    SetContextMenuHighlight(Option<usize>),
    /// Debounced autosave flush emitted by the workspace worker.
    FlushAutosave,
    /// Virtualized response body line window: scroll delta in lines and total
    /// line count so the worker can clamp the offset.
    ScrollResponseLines(i32, usize),
    ResetResponseLineWindow,
    /// Currently hovered sidebar drop target while a drag is in progress.
    SetDragHover(Option<String>),
    /// Tab context menu batch actions.
    CloseOtherTabs(String),
    CloseTabsWhere(String, usize),
    CloseAllTabs,
    /// Internal completion of a heavy async task (send/protocol/run): carries
    /// the snapshot the task started from (`base`) and the snapshot it
    /// produced (`result`); the serial worker three-way merges them so edits
    /// made while the task ran are never lost.
    WorkerDone(
        Box<crate::workspace::WorkspaceSnapshot>,
        Box<crate::workspace::WorkspaceSnapshot>,
    ),
    /// Internal live-progress snapshot published by a streaming SSE send.
    /// Updates `response` in place while keeping `is_sending` true; never
    /// persists and is superseded by `WorkerDone` on completion.
    StreamProgress(u64, serde_json::Value),
    /// Internal completion of an offloaded blocking Git sync task. Carries
    /// the same base/result pair as `WorkerDone`; the serial worker merges
    /// git sync fields and clears the pre-published busy flag.
    SyncWorkerDone(
        Box<crate::workspace::WorkspaceSnapshot>,
        Box<crate::workspace::WorkspaceSnapshot>,
    ),
}

impl From<&str> for SideView {
    fn from(value: &str) -> Self {
        match value {
            "cases" => Self::Cases, "scenarios" => Self::Scenarios,
            "suites" => Self::Suites, "models" => Self::Models,
            "docs" => Self::Docs, "history" => Self::History, "openapi" => Self::OpenApi, _ => Self::Apis,
        }
    }
}

impl From<&str> for DetailTab {
    fn from(value: &str) -> Self {
        match value {
            "docs" => Self::Docs, "edit" => Self::Edit, "history" => Self::History,
            "revisions" => Self::Revisions, "benchmark" => Self::Benchmark,
            "cases" => Self::Cases, "mock" => Self::Mock, _ => Self::Debug,
        }
    }
}

impl From<&str> for EditorTab {
    fn from(value: &str) -> Self {
        match value {
            "headers" => Self::Headers, "body" => Self::Body, "auth" => Self::Auth,
            "pre" => Self::PreScript, "post" => Self::PostScript,
            "scripts" => Self::PreScript, "assertions" => Self::Assertions,
            "settings" => Self::Settings, _ => Self::Params,
        }
    }
}

impl From<&str> for ResponseTab {
    fn from(value: &str) -> Self {
        match value {
            "sse" => Self::Sse, "timing" => Self::Timing, "raw" => Self::Raw,
            "headers" => Self::Headers, "cookies" => Self::Cookies,
            "tests" => Self::Tests, "logs" => Self::Logs,
            "assertions" => Self::Assertions, "validate" => Self::Validate,
            "curl" => Self::Curl, _ => Self::Body,
        }
    }
}
