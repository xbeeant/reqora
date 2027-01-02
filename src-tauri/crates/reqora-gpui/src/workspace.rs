//! Serial workspace queue + generation gate (mirrors mooring's three-tier
//! boundary). UI sends `Intent`; a single worker thread is the only writer of
//! the published snapshot, so stale results from older generations are never
//! rendered and no shared state is written concurrently.

use crate::scenario_tools::{
    compute_repeat_iterations, evaluate_db_step, evaluate_step_condition, parse_csv_dataset,
    parse_db_asserts_text, parse_db_extracts_text, parse_condition_fields, parse_repeat_fields,
    substitute_variables, MAX_DATASET_ROWS,
};
use crate::state::{DesktopSnapshot, Intent, OpenTab, SideView, Snapshot};
use crate::variable_tools::{VariablePreview, VariableSource};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

tokio::task_local! {
    static STREAM_PROGRESS_TX: SenderHandle;
    static STREAM_PROGRESS_GEN: u64;
}

/// Maximum open centre tabs before the oldest editable tab is frozen.
const MAX_OPEN_TABS: usize = 12;
static OAUTH_DEVICE_CANCEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static OAUTH_CALLBACK_CANCEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static GQL_SUB_CANCEL: std::sync::LazyLock<std::sync::Mutex<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>>> = std::sync::LazyLock::new(|| std::sync::Mutex::new(None));
/// Maximum captured log lines kept in memory for the console / error view.
/// Web keeps 500 (`src/store/workspace/slices/core.ts`).
const MAX_LOGS: usize = 500;
/// Maximum protocol frames retained in the published snapshot.
const MAX_PROTOCOL_EVENTS: usize = 200;
/// Mirrors Web `MAX_TRASH_ENTRIES` and the storage layer's `MAX_TRASH`.
const MAX_TRASH_ENTRIES: usize = 200;
/// Maximum response body preview retained in a published snapshot.
const MAX_BODY_CHARS: usize = 512 * 1024;

fn now_ms() -> u64 {
    reqora_lib::logging::now_millis()
}

/// Latest real window viewport (bits of f32, 0 = not measured yet). Used by
/// the serial worker to clamp context menus to the actual window instead of a
/// hardcoded default size.
static VIEWPORT_WIDTH: AtomicU32 = AtomicU32::new(0);
static VIEWPORT_HEIGHT: AtomicU32 = AtomicU32::new(0);

fn current_viewport() -> (f32, f32) {
    let w = f32::from_bits(VIEWPORT_WIDTH.load(Ordering::Relaxed));
    let h = f32::from_bits(VIEWPORT_HEIGHT.load(Ordering::Relaxed));
    if w.is_finite() && h.is_finite() && w > 0. && h > 0. {
        (w, h)
    } else {
        (1536., 975.)
    }
}

/// A clonable handle that enqueues intents into the single workspace queue.
#[derive(Clone)]
pub struct SenderHandle(Arc<(Mutex<Shared>, Condvar)>);

impl SenderHandle {
    pub fn send(&self, intent: Intent) -> Result<(), std::sync::mpsc::SendError<Intent>> {
        let (lock, condvar) = &*self.0;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        // Cancellation must reach the in-flight `select!` immediately, even
        // while the serial worker is awaiting the HTTP future.
        if matches!(intent, Intent::CancelSend(_))
            && let Some(token) = &state.cancel
        {
            token.cancel();
        }
        if state.closed {
            return Err(std::sync::mpsc::SendError(intent));
        }
        state.generation = state.generation.wrapping_add(1);
        let generation = state.generation;
        state.queue.push_back(Task { generation, intent });
        condvar.notify_one();
        Ok(())
    }
}

pub type Generation = u64;

#[derive(Clone, Debug)]
pub struct WorkspaceSnapshot {
    pub generation: Generation,
    pub snapshot: Snapshot,
    pub response: Option<Value>,
    pub draft: Value,
    pub tabs: Vec<OpenTab>,
    pub active_tab: Option<String>,
    pub tab_drafts: HashMap<String, Value>,
    pub is_sending: bool,
    /// Generation of the live SSE send allowed to publish partial frames.
    pub live_stream_generation: Option<u64>,
    pub error: Option<String>,
    pub theme: String,
    pub view: String,
    pub detail_tab: String,
    pub editor_tab: String,
    pub response_tab: String,
    pub show_console: bool,
    pub stacked: bool,
    /// Request-editor send split menu (发送 / 发送并下载) open state.
    pub send_menu_open: bool,
    /// Right-click context menu open state (mirrors Web `treeMenu` / `menu`).
    pub context_menu_open: bool,
    /// Single source of truth for the active context menu: position, target and
    /// keyboard highlight travel together in the published snapshot.
    pub context_menu: Option<crate::ui::context_menu::ContextMenu>,
    pub modal: String,
    pub search_query: String,
    pub logs: Vec<String>,
/// Unix ms of each entry in `logs`, aligned by index. Used by the console
/// panel to render local HH:MM:SS timestamps like Web's `ConsoleEntry.at`.
pub log_times: Vec<u64>,
/// Structured console source per log line (`http`, `ws`, `mock`, `import`, …).
/// Mirrors Web's `ConsoleEntry.source`; GPUI-only log lines default to `http`.
pub log_sources: Vec<String>,
    pub modal_fields: HashMap<String, String>,
    pub export_text: String,
    pub protocol_result: Option<Value>,
    /// Last compiled/reflected gRPC schema (services, methods, streaming flags).
    pub grpc_schema: Option<Value>,
    /// gRPC streaming timeline state (`sessionId`, status, messages, error).
    pub grpc_stream: Option<Value>,
    /// Live MCP catalogs keyed by configured server name (tools/resources/prompts).
    pub mcp_catalog: BTreeMap<String, Value>,
    pub bench_result: Option<Value>,
    pub conflict: Option<String>,
    pub protocol_tab: String,
    pub protocol_events: Vec<Value>,
    pub mock_status: Option<Value>,
    pub history_items: Vec<Value>,
    pub history_detail: Option<Value>,
    pub history_stats: Option<Value>,
    pub history_next_cursor: Option<Value>,
    /// Web `Sidebar` history kind filter (`all` / `api` / `case` / `scenario` / `benchmark`).
    pub history_kind: String,
    pub toast: Option<Value>,
    pub project: Value,
    pub projects: Vec<Value>,
    pub runtime: Value,
    pub lang: String,
    pub dragging: Option<String>,
    pub drag_hover: Option<String>,
    pub dragging_tab: Option<String>,
    pub resolved_url: String,
    pub missing_variables: Vec<String>,
    pub selected_requests: Vec<String>,
    pub selected_case: Option<String>,
    pub selected_scenario: Option<String>,
    pub selected_suite: Option<String>,
    pub selected_model: Option<String>,
    pub selected_doc: Option<String>,
    pub batch_result: Option<Value>,
    pub revision_diff: Option<Value>,
    /// Decrypted pairwise history comparison (baseline/target response diff).
    pub history_diff: Option<Value>,
    pub ai_result: Option<Value>,
    pub settings_tab: String,
    pub find_query: String,
    pub console_filter: String,
    pub console_autoscroll: bool,
    pub console_collapsed: bool,
    /// Inline tab rename target (None when no rename editor is open).
    pub renaming_tab: Option<String>,
    /// Persisted horizontal split ratio (first panel / total), clamped 0.2–0.8.
    pub split_ratio: f32,
    /// True until the initial workspace load resolves; drives the loading mask.
    pub loading: bool,
    /// Startup load failure shown with retry/dismiss in the loading mask.
    pub load_error: Option<String>,
    /// Last workspace snapshot known to be on disk; used to detect external
    /// writes (MCP/CLI) before autosave overwrites them.
    pub disk_base: Option<Value>,
    /// Last on-disk `workspace_rev` baseline used for CAS saves and external
    /// change polling (window focus + 2s timer, matching the Web store).
    pub workspace_rev: Option<i64>,
    /// Transient flag: the published snapshot has unflushed persisted changes.
    pub autosave_dirty: bool,
    /// First rendered line of the virtualized response body window.
    pub response_line_offset: usize,
    /// True only after a workspace snapshot loaded successfully. Blocks
    /// autosave/force-overwrite after a failed load or project switch.
    pub loaded: bool,
    /// Increments on external reloads so heavy-task merge can rebase instead
    /// of misclassifying the reloaded snapshot as a user edit.
    pub external_epoch: u64,
    pub sync_mode: String,
    pub git_dir: String,
    pub git_auto_pull: bool,
    pub git_busy: bool,
    pub git_error: Option<String>,
    pub git_notice: Option<String>,
    pub git_last_sync_at: u64,
    pub git_conflicts: Vec<Value>,
    pub git_resolutions: BTreeMap<String, String>,
    pub git_status: Option<Value>,
    pub git_baseline: Option<Value>,
    /// In-memory cloud session (never written into the workspace snapshot).
    pub cloud_session: Option<Value>,
    pub cloud_busy: bool,
    pub cloud_error: Option<String>,
    pub cloud_notice: Option<String>,
    pub cloud_last_import: Option<Value>,
    /// Spaces returned by `GET /api/v1/projects` for the inline picker.
    pub cloud_projects: Vec<Value>,
    /// Local project id -> bound cloud space `{id,name,slug}` (in-memory).
    pub cloud_bindings: BTreeMap<String, Value>,
    pub cloud_picker_open: bool,
}

impl Default for WorkspaceSnapshot {
    fn default() -> Self {
        Self {
            generation: 0,
            context_menu_open: false,
            context_menu: None,
            snapshot: {
                let mut snapshot = json!({
                    "version": 1, "collections": [], "environments": [], "seeded": false,
                    "activeEnvironmentId": null,
                });
                ensure_arrays(&mut snapshot);
                snapshot
            },
            response: None,
            draft: default_draft("", "未命名请求", "GET"),
            tabs: Vec::new(),
            active_tab: None,
            tab_drafts: HashMap::new(),
            is_sending: false,
            live_stream_generation: None,
            error: None,
            theme: "light".into(),
            view: "apis".into(), detail_tab: "debug".into(),
            editor_tab: "params".into(), response_tab: "body".into(),
            show_console: false, stacked: false, send_menu_open: false, modal: String::new(),
            search_query: String::new(), logs: Vec::new(), log_times: Vec::new(), log_sources: Vec::new(),
            modal_fields: HashMap::new(), export_text: String::new(),
            protocol_result: None, grpc_schema: None, grpc_stream: None,
            mcp_catalog: BTreeMap::new(),
            bench_result: None, conflict: None,
            protocol_tab: "ws".into(),
            protocol_events: Vec::new(),
            mock_status: None,
            history_items: Vec::new(),
            history_detail: None,
            history_stats: None,
            history_next_cursor: None,
            history_kind: "all".into(),
            toast: None,
            project: Value::Null,
            projects: Vec::new(),
            runtime: Value::Null,
            lang: "zh".into(),
            dragging: None,
            drag_hover: None,
            dragging_tab: None,
            resolved_url: String::new(),
            missing_variables: Vec::new(),
            selected_requests: Vec::new(),
            selected_case: None,
            selected_scenario: None,
            selected_suite: None,
            selected_model: None,
            selected_doc: None,
            batch_result: None,
            revision_diff: None,
            history_diff: None,
            ai_result: None,
            settings_tab: "collab".into(),
            find_query: String::new(),
            console_filter: "all".into(),
            console_autoscroll: true,
            console_collapsed: false,
            renaming_tab: None,
            split_ratio: SPLIT_DEFAULT_RATIO,
            loading: true,
            load_error: None,
            disk_base: None,
            workspace_rev: None,
            autosave_dirty: false,
            response_line_offset: 0,
            loaded: false,
            external_epoch: 0,
            sync_mode: "local".into(),
            git_dir: String::new(),
            git_auto_pull: false,
            git_busy: false,
            git_error: None,
            git_notice: None,
            git_last_sync_at: 0,
            git_conflicts: Vec::new(),
            git_resolutions: BTreeMap::new(),
            git_status: None,
            git_baseline: None,
            cloud_session: None,
            cloud_busy: false,
            cloud_error: None,
            cloud_notice: None,
            cloud_last_import: None,
            cloud_projects: Vec::new(),
            cloud_bindings: BTreeMap::new(),
            cloud_picker_open: false,
        }
    }
}

fn default_draft(id: &str, name: &str, method: &str) -> Value {
    json!({
        "id": id,
        "name": name,
        "method": method,
        "url": "",
        "protocol": "http",
        "headers": [],
        "query": [],
        "body": { "type": "none" },
        "auth": { "type": "none" },
        "description": "",
        "folder": "",
        "httpVersion": "auto",
        "stream": "auto",
        "assertions": [],
        "preScript": "",
        "postScript": "",
        "variables": {},
        "grpc": { "address": "", "service": "", "method": "", "message": "{}" },
        "mqtt": { "host": "", "port": 1883, "clientId": "", "username": "", "password": "",
                   "version": "3.1.1", "useTls": false, "verifyTls": true,
                   "topic": "", "qos": 0, "payload": "", "retain": false },
        "updatedAt": now_ms(),
    })
}

pub(crate) fn draft_from_request(request: &Value) -> Value {
    let mut draft = default_draft(
        request.get("id").and_then(Value::as_str).unwrap_or_default(),
        request.get("name").and_then(Value::as_str).unwrap_or("未命名请求"),
        request.get("method").and_then(Value::as_str).unwrap_or("GET"),
    );
    if let Some(target) = draft.as_object_mut() {
        for key in [
            "url", "folder", "description", "doc", "protocol", "httpVersion", "stream",
            "headers", "query", "pathVariables", "body", "auth", "assertions",
            "preScript", "postScript", "variables", "grpc", "mqtt", "soap",
            "timeoutSecs", "followRedirects", "verifyTls", "proxyUrl", "useCookies",
            "updatedAt", "contentUpdatedAt",
        ] {
            if let Some(value) = request.get(key) {
                target.insert(key.into(), value.clone());
            }
        }
    }
    draft
}

struct Task {
    generation: Generation,
    intent: Intent,
}

struct Shared {
    /// Published snapshot behind an Arc: render and subscribers clone the Arc
    /// (O(1)) instead of deep-cloning the whole workspace on every frame.
    snapshot: Arc<WorkspaceSnapshot>,
    generation: Generation,
    published: Generation,
    queue: VecDeque<Task>,
    subscribers: Vec<Sender<Arc<WorkspaceSnapshot>>>,
    /// Real window viewport for clamping context menus (updated on render).
    viewport: (f32, f32),
    /// A debounced autosave timer is already scheduled for this worker.
    autosave_timer: bool,
    /// Cancel token for the send currently in flight on this workspace.
    cancel: Option<Arc<crate::engine::CancelToken>>,
    closed: bool,
}

pub struct Workspace {
    shared: Arc<(Mutex<Shared>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl Workspace {
    pub fn start() -> Self {
        let shared = Arc::new((
            Mutex::new(Shared {
                snapshot: Arc::new(WorkspaceSnapshot::default()),
                generation: 0,
                published: 0,
                queue: VecDeque::new(),
                subscribers: Vec::new(),
                viewport: (1536., 975.),
                autosave_timer: false,
                cancel: None,
                closed: false,
            }),
            Condvar::new(),
        ));
        let worker_shared = shared.clone();
        // Drive the serial worker on the shared managed runtime: its IO and
        // time drivers actually advance, so reqwest sends and timers complete
        // (a bare `enter()` + foreign executor left them parked forever).
        let worker = std::thread::spawn(move || {
            crate::engine::block_on(run_worker(worker_shared));
        });
        Self { shared, worker: Some(worker) }
    }

    /// Queue an intent with a fresh generation; only this function writes the
    /// queue under the shared lock, so ordering is total across UI threads.
    pub fn sender(&self) -> SenderHandle {
        SenderHandle(self.shared.clone())
    }

    pub fn dispatch(&self, intent: Intent) {
        let (lock, condvar) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        if state.closed {
            return;
        }
        if matches!(intent, Intent::CancelSend(_))
            && let Some(token) = &state.cancel
        {
            token.cancel();
        }
        state.generation = state.generation.wrapping_add(1);
        let generation = state.generation;
        state.queue.push_back(Task { generation, intent });
        condvar.notify_one();
    }

    pub fn snapshot(&self) -> Arc<WorkspaceSnapshot> {
        self.shared.0.lock()
            .map(|s| s.snapshot.clone())
            .unwrap_or_else(|_| Arc::new(WorkspaceSnapshot::default()))
    }

    /// Update the real viewport used to clamp context menus.
    pub fn set_viewport(&self, width: f32, height: f32) {
        if width.is_finite() && height.is_finite() && width > 0. && height > 0. {
            VIEWPORT_WIDTH.store(width.to_bits(), Ordering::Relaxed);
            VIEWPORT_HEIGHT.store(height.to_bits(), Ordering::Relaxed);
            if let Ok(mut state) = self.shared.0.lock() {
                state.viewport = (width, height);
            }
        }
    }

    pub fn viewport(&self) -> (f32, f32) {
        current_viewport()
    }

    pub fn generation(&self) -> Generation {
        self.shared.0.lock().map(|s| s.generation).unwrap_or(0)
    }

    pub fn subscribe(&self) -> Receiver<Arc<WorkspaceSnapshot>> {
        let (tx, rx) = channel();
        if let Ok(mut state) = self.shared.0.lock() {
            let _ = tx.send(state.snapshot.clone());
            state.subscribers.push(tx);
        }
        rx
    }

    pub fn close(&mut self) {
        let handle = {
            let (lock, condvar) = &*self.shared;
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            state.closed = true;
            state.queue.clear();
            state.subscribers.clear();
            condvar.notify_all();
            self.worker.take()
        };
        if let Some(handle) = handle {
            std::thread::spawn(move || { let _ = handle.join(); });
        }
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        self.close();
    }
}

async fn run_worker(shared: Arc<(Mutex<Shared>, Condvar)>) {
    loop {
        let shared_ref = shared.clone();
        let queued = smol::unblock(move || -> Option<(Task, Option<WorkspaceSnapshot>, bool)> {
            let (lock, condvar) = &*shared_ref;
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            while state.queue.is_empty() && !state.closed {
                state = condvar.wait(state).unwrap_or_else(|e| e.into_inner());
            }
            if state.closed {
                return None;
            }
            let task = state.queue.pop_front().unwrap();
            // Re-apply cancellation at pop time: a CancelSend queued while the
            // send was still arming would otherwise miss the token.
            if matches!(task.intent, Intent::CancelSend(_))
                && let Some(token) = &state.cancel
            {
                token.cancel();
            }
            // Generation gate: never publish a result older than the latest one.
            if task.generation < state.published {
                return Some((task, None, false));
            }
            let starts_send = matches!(
                &task.intent,
                Intent::SendRequest(_) | Intent::SendCurrent | Intent::SendCurrentDownload
            );
            // A send that arrives while one is already in flight is applied as
            // a no-op inline (its guard sees `is_sending`); only the first one
            // is spawned as a heavy task.
            let starts_sync = sync_op_is_blocking(&task.intent) && !state.snapshot.git_busy;
            let spawn_heavy = (starts_send && !state.snapshot.is_sending) || starts_sync;
            // Heavy tasks run against the pre-flag snapshot so their own guard
            // (`is_sending` / `git_busy`) does not see the pre-published busy flag.
            let base = spawn_heavy.then(|| (*state.snapshot).clone());
            if starts_send {
                Arc::make_mut(&mut state.snapshot).is_sending = true;
                Arc::make_mut(&mut state.snapshot).live_stream_generation = Some(task.generation);
                let published = state.snapshot.clone();
                state.subscribers.retain(|tx| tx.send(published.clone()).is_ok());
            }
            if starts_sync {
                // Publish the busy flag before the blocking sync starts so the
                // status bar shows "同步进行中" while git runs off-worker.
                Arc::make_mut(&mut state.snapshot).git_busy = true;
                let published = state.snapshot.clone();
                state.subscribers.retain(|tx| tx.send(published.clone()).is_ok());
            }
            Some((task, base, spawn_heavy))
        }).await;
        let Some((task, base, heavy)) = queued else { continue };
        if handle_graphql_subscription_intent(&task.intent, &shared) {
            continue;
        }
        if let Some(oauth_op) = oauth_background_op(&task.intent) {
            let shared_bg = shared.clone();
            spawn_oauth_background(oauth_op, task.generation, shared_bg);
            continue;
        }
        if heavy && is_heavy(&task.intent) {
            // Long-running send/protocol/run work leaves the state worker: it
            // runs on the shared runtime against a private snapshot clone and
            // re-enters the single-writer queue as `WorkerDone`, preserving
            // monotonic generation ordering.
            let shared2 = shared.clone();
            let previous = base.unwrap_or_default();
            let base = previous.clone();
            let sync_offload = sync_op_is_blocking(&task.intent);
            let cancellable = matches!(
                &task.intent,
                Intent::SendRequest(_) | Intent::SendCurrent | Intent::SendCurrentDownload
            );
            let cancel_token = cancellable.then(|| {
                let token = crate::engine::CancelToken::new();
                let (lock, _) = &*shared;
                let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
                state.cancel = Some(token.clone());
                token
            });
            tokio::spawn(async move {
                let result = match cancel_token {
                    Some(token) => {
                        let scoped = token.clone();
                        let value = crate::engine::with_cancel_scope(
                            scoped,
                            STREAM_PROGRESS_TX.scope(
                                SenderHandle(shared2.clone()),
                                STREAM_PROGRESS_GEN.scope(
                                    task.generation,
                                    apply(task.generation, previous, task.intent),
                                ),
                            ),
                        ).await;
                        let (lock, _) = &*shared2;
                        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
                        if state.cancel.as_ref().is_some_and(|current| Arc::ptr_eq(current, &token)) {
                            state.cancel = None;
                        }
                        value
                    }
                    None => {
                        STREAM_PROGRESS_TX.scope(
                            SenderHandle(shared2.clone()),
                            STREAM_PROGRESS_GEN.scope(
                                task.generation,
                                apply(task.generation, previous, task.intent),
                            ),
                        ).await
                    }
                };
                let (lock, condvar) = &*shared2;
                {
                    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
                    if state.closed {
                        return;
                    }
                    state.generation = state.generation.wrapping_add(1);
                    let generation = state.generation;
                    let intent = if sync_offload {
                        Intent::SyncWorkerDone(Box::new(base), Box::new(result))
                    } else {
                        Intent::WorkerDone(Box::new(base), Box::new(result))
                    };
                    state.queue.push_back(Task { generation, intent });
                }
                condvar.notify_one();
            });
            continue;
        }
        let previous = {
            let (lock, _) = &*shared;
            let state = lock.lock().unwrap_or_else(|e| e.into_inner());
            (*state.snapshot).clone()
        };
        let next = apply_inner(task.generation, previous, task.intent, PersistMode::Debounced).await;
        let (lock, _) = &*shared;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        state.snapshot = Arc::new(next);
        state.published = task.generation;
        let published = state.snapshot.clone();
        state.subscribers.retain(|tx| tx.send(published.clone()).is_ok());
        // Debounce disk writes: coalesce a burst of keystrokes into a single
        // save, while keeping the in-memory published snapshot immediate.
        if state.snapshot.autosave_dirty && !state.autosave_timer && !state.closed {
            state.autosave_timer = true;
            let sender = SenderHandle(shared.clone());
            let timer_shared = shared.clone();
            tokio::spawn(async move {
                smol::Timer::after(std::time::Duration::from_millis(AUTOSAVE_DEBOUNCE_MS)).await;
                {
                    let (lock, _) = &*timer_shared;
                    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
                    state.autosave_timer = false;
                }
                let _ = sender.send(Intent::FlushAutosave);
            });
        }
    }
}

/// Debounce window for autosaving draft edits (Web coalesces row writes too).
const AUTOSAVE_DEBOUNCE_MS: u64 = 350;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PersistMode {
    /// Persist synchronously at the end of `apply` (used by direct unit tests
    /// and heavy-task result snapshots).
    Immediate,
    /// Mark the snapshot dirty and let the worker's debounced timer flush it.
    Debounced,
}

/// O(1) dirty-path check: pure UI/view intents never mutate the persisted
/// snapshot, so keystrokes only flag `autosave_dirty` instead of cloning and
/// deep-comparing the whole workspace on every event.
fn intent_touches_snapshot(intent: &Intent) -> bool {
    !matches!(
        intent,
        Intent::SetView(_)
            | Intent::SetDetailTab(_)
            | Intent::SetEditorTab(_)
            | Intent::SetResponseTab(_)
            | Intent::SetSettingsTab(_)
            | Intent::OpenContextMenu(..)
            | Intent::CloseContextMenu
            | Intent::SetContextMenuHighlight(_)
            | Intent::CloseOtherTabs(_)
            | Intent::CloseTabsWhere(..)
            | Intent::CloseAllTabs
            | Intent::OpenModal(_)
            | Intent::CloseModal
            | Intent::SetModalField(..)
            | Intent::ResetModalField(_)
            | Intent::SetSearchQuery(_)
            | Intent::SetFindQuery(_)
            | Intent::ToggleSelectRequest(_)
            | Intent::BeginDrag(_)
            | Intent::DropOn(_)
            | Intent::BeginTabDrag(_)
            | Intent::DropOnTab(_)
            | Intent::CancelSend(_)
            | Intent::CheckExternalChanges(_)
            | Intent::FlushAutosave
            | Intent::ScrollResponseLines(..)
            | Intent::ResetResponseLineWindow
            | Intent::SetDragHover(_)
            | Intent::StreamProgress(..)
    )
}

/// Intents whose `apply` performs network/process I/O long enough to stall the
/// serial worker if awaited inline. They run on the shared runtime and report
/// back through `Intent::WorkerDone`.
fn is_heavy(intent: &Intent) -> bool {
    matches!(
        intent,
        Intent::SendRequest(_)
            | Intent::SendCurrent
            | Intent::SendCurrentDownload
            | Intent::InvokeProtocol(..)
            | Intent::ProtocolOp(_)
            | Intent::RunBenchmark(_)
            | Intent::CaseOp(_)
            | Intent::ScenarioOp(_)
            | Intent::SuiteOp(_)
            | Intent::AiGenerate(_)
            | Intent::MockOp(_)
            | Intent::StartMock(_)
            | Intent::StopMock
            | Intent::HistoryOp(_)
            | Intent::SyncOp(_)
    )
}

/// Git sync ops that run network/process work (pull/push/commit/init) or
/// conflict re-planning. They are offloaded so an unreachable remote never
/// stalls the serial worker; local sync ops stay inline.
fn sync_op_is_blocking(intent: &Intent) -> bool {
    let Intent::SyncOp(payload) = intent else { return false };
    matches!(
        payload.get("op").and_then(Value::as_str),
        Some("sync" | "apply-resolutions" | "run-action")
    )
}

/// Merge a completed heavy task's result into the live snapshot. Volatile
/// result fields are taken from the completed task; the persisted snapshot is
/// merged three-way (base -> result) so concurrent user edits win on conflict.
fn merge_worker_result(state: &mut WorkspaceSnapshot, base: &WorkspaceSnapshot, result: &WorkspaceSnapshot) {
    if state.response != base.response {
        state.response_line_offset = 0;
    }
    state.response = result.response.clone();
    state.is_sending = result.is_sending;
    state.live_stream_generation = result.live_stream_generation;
    state.protocol_result = result.protocol_result.clone();
    state.grpc_schema = result.grpc_schema.clone();
    state.grpc_stream = result.grpc_stream.clone();
    for (name, catalog) in &result.mcp_catalog {
        if base.mcp_catalog.get(name) != Some(catalog)
            && state.mcp_catalog.get(name) == base.mcp_catalog.get(name)
        {
            state.mcp_catalog.insert(name.clone(), catalog.clone());
        }
    }
    for name in base.mcp_catalog.keys() {
        if !result.mcp_catalog.contains_key(name)
            && state.mcp_catalog.get(name) == base.mcp_catalog.get(name)
        {
            state.mcp_catalog.remove(name);
        }
    }
    state.bench_result = result.bench_result.clone();
    state.batch_result = result.batch_result.clone();
    state.mock_status = result.mock_status.clone();
    state.ai_result = result.ai_result.clone();
    state.protocol_events = result.protocol_events.clone();
    state.history_items = result.history_items.clone();
    state.history_detail = result.history_detail.clone();
    state.history_stats = result.history_stats.clone();
    state.history_next_cursor = result.history_next_cursor.clone();
    state.history_diff = result.history_diff.clone();
    merge_console_logs(state, result);
    state.toast = result.toast.clone();
    if result.error.is_some() {
        state.error = result.error.clone();
    }
    // Selections the task refreshed (e.g. opened case) when the user has not
    // moved them since the task started.
    if state.selected_case == base.selected_case {
        state.selected_case = result.selected_case.clone();
    }
    if state.selected_scenario == base.selected_scenario {
        state.selected_scenario = result.selected_scenario.clone();
    }
    if state.selected_suite == base.selected_suite {
        state.selected_suite = result.selected_suite.clone();
    }
    if state.external_epoch != base.external_epoch {
        merge_json_rebase(&mut state.snapshot, &base.snapshot, &result.snapshot);
    } else {
        merge_json_three_way(&mut state.snapshot, &base.snapshot, &result.snapshot);
    }
}

/// Merge console logs produced by a heavy task with concurrent user log lines,
/// keeping `logs` / `log_times` / `log_sources` aligned by index. The task's
/// timestamps and sources are preserved instead of being reset to defaults.
fn merge_console_logs(state: &mut WorkspaceSnapshot, result: &WorkspaceSnapshot) {
    let common = state.logs.iter().zip(&result.logs).take_while(|(a, b)| a == b).count();
    let mut logs = state.logs.clone();
    let mut times = state.log_times.clone();
    let mut sources = state.log_sources.clone();
    times.resize(logs.len(), 0);
    sources.resize(logs.len(), "http".into());
    for (index, line) in result.logs.iter().enumerate().skip(common) {
        logs.push(line.clone());
        times.push(result.log_times.get(index).copied().unwrap_or_else(now_ms));
        sources.push(result.log_sources.get(index).cloned().unwrap_or_else(|| "http".into()));
    }
    if logs.len() > MAX_LOGS {
        let drop = logs.len() - MAX_LOGS;
        logs.drain(..drop);
        times.drain(..drop);
        sources.drain(..drop);
    }
    state.logs = logs;
    state.log_times = times;
    state.log_sources = sources;
}

/// Merge a completed offloaded Git sync task (`SyncWorkerDone`). Sync only
/// changes the workspace snapshot, persistence baselines and git status
/// fields, so volatile response/protocol state stays with the live snapshot
/// and a concurrent send is never clobbered by a stale clone.
fn merge_sync_worker_result(state: &mut WorkspaceSnapshot, base: &WorkspaceSnapshot, result: &WorkspaceSnapshot) {
    fn keep_if_unchanged<T: PartialEq + Clone>(state: &mut T, base: &T, result: &T) {
        if *state == *base {
            *state = result.clone();
        }
    }
    if result.error.is_some() {
        state.error = result.error.clone();
    }
    if state.conflict == base.conflict {
        state.conflict = result.conflict.clone();
    }
    if state.workspace_rev == base.workspace_rev {
        state.workspace_rev = result.workspace_rev;
        state.disk_base = result.disk_base.clone();
    }
    if result.toast != base.toast {
        state.toast = result.toast.clone();
    }
    if result.logs.len() > base.logs.len() {
        for entry in &result.logs[base.logs.len()..] {
            if !state.logs.contains(entry) {
                state.logs.push(entry.clone());
                state.log_times.push(now_ms());
                state.log_sources.push("http".into());
            }
        }
    }
    if state.external_epoch != base.external_epoch {
        merge_json_rebase(&mut state.snapshot, &base.snapshot, &result.snapshot);
    } else {
        merge_json_three_way(&mut state.snapshot, &base.snapshot, &result.snapshot);
    }
    // The pre-published busy flag belongs to this task and clears here.
    state.git_busy = result.git_busy;
    // A local SyncOp that switched directories while the sync ran owns the
    // git controls; the result computed for the old directory is stale.
    if state.git_dir != base.git_dir && result.git_dir == base.git_dir {
        return;
    }
    keep_if_unchanged(&mut state.git_dir, &base.git_dir, &result.git_dir);
    keep_if_unchanged(&mut state.sync_mode, &base.sync_mode, &result.sync_mode);
    keep_if_unchanged(&mut state.git_auto_pull, &base.git_auto_pull, &result.git_auto_pull);
    keep_if_unchanged(&mut state.git_error, &base.git_error, &result.git_error);
    keep_if_unchanged(&mut state.git_notice, &base.git_notice, &result.git_notice);
    keep_if_unchanged(&mut state.git_last_sync_at, &base.git_last_sync_at, &result.git_last_sync_at);
    keep_if_unchanged(&mut state.git_conflicts, &base.git_conflicts, &result.git_conflicts);
    keep_if_unchanged(&mut state.git_resolutions, &base.git_resolutions, &result.git_resolutions);
    keep_if_unchanged(&mut state.git_status, &base.git_status, &result.git_status);
    keep_if_unchanged(&mut state.git_baseline, &base.git_baseline, &result.git_baseline);
}

fn json_row_id(value: &Value) -> Option<String> {
    value.get("id").and_then(Value::as_str).map(str::to_string)
}

fn merge_json_arrays_by_id(current: &mut Vec<Value>, base: &[Value], result: &[Value]) {
    if base.iter().all(|item| json_row_id(item).is_none())
        || result.iter().all(|item| json_row_id(item).is_none())
    {
        return;
    }
    for item in result {
        let Some(id) = json_row_id(item) else { continue };
        let base_item = base.iter().find(|row| json_row_id(row).as_deref() == Some(id.as_str()));
        if base_item == Some(item) {
            continue;
        }
        let current_index = current.iter().position(|row| json_row_id(row).as_deref() == Some(id.as_str()));
        match (current_index, base_item) {
            (Some(index), Some(base_row)) => {
                if &current[index] == base_row {
                    current[index] = item.clone();
                } else {
                    merge_json_rebase(&mut current[index], base_row, item);
                }
            }
            (None, None) => current.push(item.clone()),
            _ => {}
        }
    }
    for base_row in base {
        let Some(id) = json_row_id(base_row) else { continue };
        if result.iter().any(|row| json_row_id(row).as_deref() == Some(id.as_str())) {
            continue;
        }
        if let Some(index) = current.iter().position(|row| json_row_id(row).as_deref() == Some(id.as_str()))
            && &current[index] == base_row
        {
            current.remove(index);
        }
    }
}

/// Rebase a heavy task's delta onto an externally reloaded snapshot: external
/// changes act as the baseline, and task edits apply unless both sides changed
/// the same entity (external wins). Lists of id-keyed rows merge per row.
fn merge_json_rebase(current: &mut Value, base: &Value, result: &Value) {
    if result == base || result == current {
        return;
    }
    if current == base {
        *current = result.clone();
        return;
    }
    if let (Value::Object(current_obj), Value::Object(base_obj), Value::Object(result_obj)) =
        (&mut *current, base, result)
    {
        let mut keys: Vec<String> = base_obj.keys().chain(result_obj.keys()).cloned().collect();
        keys.sort();
        keys.dedup();
        for key in keys {
            let base_value = base_obj.get(&key).cloned().unwrap_or(Value::Null);
            let result_value = result_obj.get(&key).cloned().unwrap_or(Value::Null);
            if base_value == result_value {
                continue;
            }
            if let Some(current_value) = current_obj.get_mut(&key) {
                merge_json_rebase(current_value, &base_value, &result_value);
            } else if !result_value.is_null() {
                current_obj.insert(key, result_value);
            }
        }
        return;
    }
    if let (Value::Array(current_arr), Value::Array(base_arr), Value::Array(result_arr)) =
        (&mut *current, base, result)
    {
        merge_json_arrays_by_id(current_arr, base_arr, result_arr);
    }
}

/// For every top-level key the heavy task changed relative to `base`, adopt
/// the change unless the live value also diverged from `base` (user edit wins).
fn merge_json_three_way(current: &mut Value, base: &Value, result: &Value) {
    let (Some(current_obj), Some(result_obj)) = (current.as_object_mut(), result.as_object()) else {
        return;
    };
    let base_obj = base.as_object();
    for (key, result_value) in result_obj {
        let base_value = base_obj.and_then(|obj| obj.get(key));
        if base_value == Some(result_value) {
            continue;
        }
        let current_value = current_obj.get(key);
        let user_changed = match (current_value, base_value) {
            (Some(current_value), Some(base_value)) => current_value != base_value,
            (Some(_), None) => true,
            (None, _) => false,
        };
        if !user_changed {
            current_obj.insert(key.clone(), result_value.clone());
        }
    }
}

// ---------------------------------------------------------------------------
// Snapshot helpers
// ---------------------------------------------------------------------------

/// Split ratios are clamped to keep both panes readable; the UI enforces the
/// same range via panel `size_range` while dragging.
pub const SPLIT_MIN_RATIO: f32 = 0.2;
pub const SPLIT_MAX_RATIO: f32 = 0.8;
/// Web `DebugSplit` starts at 0.52 (`useState(0.52)`), so the first pane is
/// 52% of the split container before the user drags the divider.
pub const SPLIT_DEFAULT_RATIO: f32 = 0.52;

pub fn clamp_split_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() { ratio.clamp(SPLIT_MIN_RATIO, SPLIT_MAX_RATIO) } else { SPLIT_DEFAULT_RATIO }
}

/// External write detection for autosave: the disk moved away from our last
/// loaded/saved base and differs from what we are about to write.
pub fn detect_external_write(disk_base: Option<&Value>, disk: &Value, current: &Value) -> bool {
    disk_base.is_some_and(|base| base != disk) && disk != current
}

/// Result of comparing the on-disk `workspace_rev` with our baseline.
/// Mirrors Web `decideExternalChange`:
/// - `AdvanceBaseline`: our own untracked desktop save; move baseline forward.
/// - `Reload`: external MCP/CLI write with no pending local edits; merge delta.
/// - `Conflict`: external write while local edits are unsaved; ask the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternalChangeDecision {
    None,
    AdvanceBaseline,
    Reload,
    Conflict,
}

pub fn decide_external_change(
    disk_rev: Option<i64>,
    disk_writer: &str,
    baseline: Option<i64>,
    has_pending_edits: bool,
) -> ExternalChangeDecision {
    let (Some(disk_rev), Some(baseline)) = (disk_rev, baseline) else {
        return ExternalChangeDecision::None;
    };
    if disk_rev <= baseline {
        return ExternalChangeDecision::None;
    }
    if disk_writer == "desktop" {
        return ExternalChangeDecision::AdvanceBaseline;
    }
    if has_pending_edits {
        ExternalChangeDecision::Conflict
    } else {
        ExternalChangeDecision::Reload
    }
}

fn read_workspace_rev() -> Option<i64> {
    crate::engine::workspace_rev()
        .ok()
        .and_then(|info| info.get("rev").and_then(Value::as_i64))
}

fn has_pending_edits(state: &WorkspaceSnapshot) -> bool {
    state.disk_base.as_ref().is_some_and(|base| base != &state.snapshot)
}

fn simple_domain_key(domain: &str) -> Option<&'static str> {
    match domain {
        "environments" => Some("environments"),
        "cases" => Some("cases"),
        "scenarios" => Some("scenarios"),
        "suites" => Some("suites"),
        "docPages" => Some("docPages"),
        "dataModels" => Some("dataModels"),
        "scriptLibrary" => Some("scriptLibrary"),
        "codeTemplates" => Some("codeTemplates"),
        "dbConnections" => Some("dbConnections"),
        "mcpServers" => Some("mcpServers"),
        _ => None,
    }
}

fn external_item_id(item: &Value) -> &str {
    item.get("id").and_then(Value::as_str).unwrap_or("")
}

fn external_array<'a>(
    arrays: &'a mut HashMap<String, Vec<Value>>,
    snapshot: &Value,
    domain: &str,
) -> Option<&'a mut Vec<Value>> {
    let key = simple_domain_key(domain)?;
    if !arrays.contains_key(domain) {
        let base = snapshot
            .get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        arrays.insert(domain.to_string(), base);
    }
    arrays.get_mut(domain)
}

fn put_external_item(
    array: &mut Vec<Value>,
    item: Value,
    position: usize,
    id: &str,
) -> bool {
    if let Some(index) = array.iter().position(|row| external_item_id(row) == id) {
        if index != position {
            return false;
        }
        array[index] = item;
        true
    } else if position <= array.len() {
        array.insert(position, item);
        true
    } else {
        false
    }
}

fn tombstone_domain(kind: &str) -> Option<&'static str> {
    match kind {
        "folder" => Some("collections"),
        "request" => Some("requests"),
        "environment" => Some("environments"),
        "case" => Some("cases"),
        "scenario" => Some("scenarios"),
        "suite" => Some("suites"),
        "docPage" => Some("docPages"),
        "dataModel" => Some("dataModels"),
        "scriptSnippet" => Some("scriptLibrary"),
        "codeTemplate" => Some("codeTemplates"),
        _ => None,
    }
}

/// Merge a `workspace_delta` payload into a snapshot using the same
/// position/parent consistency rules as Web `mergeExternalDelta`. Returning
/// `None` means the caller must fall back to a full reload so entity order and
/// references are rebuilt by the database.
pub fn merge_external_delta(snapshot: &Value, delta: &Value) -> Option<Value> {
    if delta.get("reset").and_then(Value::as_bool) == Some(true)
        || delta.get("auxChanged").and_then(Value::as_bool) == Some(true)
        || !snapshot.is_object()
    {
        return None;
    }
    let entries = delta.get("entries")?.as_array()?;
    let mut arrays: HashMap<String, Vec<Value>> = HashMap::new();
    arrays.insert(
        "collections".into(),
        snapshot.get("collections").and_then(Value::as_array).cloned().unwrap_or_default(),
    );
    arrays.insert(
        "tombstones".into(),
        snapshot.get("tombstones").and_then(Value::as_array).cloned().unwrap_or_default(),
    );
    let mut touched: HashSet<String> = HashSet::new();

    for entry in entries {
        let entry = entry.as_object()?;
        let raw_domain = entry.get("domain").and_then(Value::as_str)?;
        if entry.get("deleted").and_then(Value::as_bool) == Some(true) {
            let tombstone = entry.get("tombstone")?.as_object()?;
            let kind = tombstone.get("kind").and_then(Value::as_str)?;
            let id = tombstone.get("id").and_then(Value::as_str)?;
            let row = Value::Object(tombstone.clone());
            let rows = arrays.get_mut("tombstones")?;
            if let Some(index) = rows.iter().position(|existing| {
                existing.get("kind").and_then(Value::as_str) == Some(kind)
                    && existing.get("id").and_then(Value::as_str) == Some(id)
            }) {
                rows[index] = row;
            } else {
                rows.push(row);
            }
            touched.insert("tombstones".into());
            let domain = if raw_domain.is_empty() {
                tombstone_domain(kind)?
            } else {
                raw_domain
            };
            match domain {
                "requests" => {
                    let mut changed = false;
                    for collection in arrays.get_mut("collections")? {
                        if let Some(items) = collection.get_mut("items").and_then(Value::as_array_mut) {
                            let before = items.len();
                            items.retain(|item| external_item_id(item) != id);
                            changed |= items.len() != before;
                        }
                    }
                    if changed {
                        touched.insert("collections".into());
                    }
                }
                "collections" => {
                    let collections = arrays.get_mut("collections")?;
                    let before = collections.len();
                    collections.retain(|collection| external_item_id(collection) != id);
                    if collections.len() != before {
                        touched.insert("collections".into());
                    }
                }
                other => {
                    let array = external_array(&mut arrays, snapshot, other)?;
                    array.retain(|item| external_item_id(item) != id);
                    touched.insert(other.to_string());
                }
            }
            continue;
        }

        let item = entry.get("item")?.clone();
        let id_owned = external_item_id(&item).to_string();
        let id = id_owned.as_str();
        if id.is_empty() {
            return None;
        }
        match raw_domain {
            "collections" => {
                let existing = arrays
                    .get("collections")?
                    .iter()
                    .position(|collection| external_item_id(collection) == id);
                let position = match entry.get("position").and_then(Value::as_u64) {
                    Some(value) => value as usize,
                    None => existing.unwrap_or(arrays.get("collections")?.len()),
                };
                let collections = arrays.get_mut("collections")?;
                if let Some(index) = existing {
                    if index != position {
                        return None;
                    }
                    let items = collections[index]
                        .get("items")
                        .cloned()
                        .unwrap_or_else(|| json!([]));
                    let mut replacement = item;
                    replacement.as_object_mut()?.insert("items".into(), items);
                    collections[index] = replacement;
                } else if !put_external_item(collections, item, position, id) {
                    return None;
                }
                touched.insert("collections".into());
            }
            "requests" => {
                let parent_id = entry
                    .get("parentId")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())?;
                let position = entry.get("position").and_then(Value::as_u64)? as usize;
                let collections = arrays.get_mut("collections")?;
                let moved = collections.iter().any(|collection| {
                    external_item_id(collection) != parent_id
                        && collection
                            .get("items")
                            .and_then(Value::as_array)
                            .is_some_and(|items| {
                                items.iter().any(|row| external_item_id(row) == id)
                            })
                });
                if moved {
                    return None;
                }
                let target = collections
                    .iter_mut()
                    .find(|collection| external_item_id(collection) == parent_id)?;
                let items = target.get_mut("items").and_then(Value::as_array_mut)?;
                if !put_external_item(items, item, position, id) {
                    return None;
                }
                if items
                    .iter()
                    .position(|row| external_item_id(row) == id)
                    != Some(position)
                {
                    return None;
                }
                touched.insert("collections".into());
            }
            other => {
                let array = external_array(&mut arrays, snapshot, other)?;
                let position = match entry.get("position").and_then(Value::as_u64) {
                    Some(value) => value as usize,
                    None => array.len(),
                };
                if !put_external_item(array, item, position, id) {
                    return None;
                }
                touched.insert(other.to_string());
            }
        }
    }

    if touched.is_empty() {
        return Some(snapshot.clone());
    }
    let mut result = snapshot.clone();
    let object = result.as_object_mut()?;
    for domain in touched {
        if domain == "requests" {
            continue;
        }
        if domain == "collections" || domain == "tombstones" {
            let array = arrays.remove(&domain).unwrap_or_default();
            object.insert(domain, Value::Array(array));
        } else if let Some(key) = simple_domain_key(&domain) {
            let array = arrays.remove(&domain).unwrap_or_default();
            object.insert(key.to_string(), Value::Array(array));
        }
    }
    Some(result)
}

fn apply_external_reload(
    state: &mut WorkspaceSnapshot,
    snapshot: Value,
    revision: i64,
) {
    state.snapshot = snapshot;
    ensure_arrays(&mut state.snapshot);
    if state.snapshot.get("mockRules").and_then(Value::as_array).is_none() {
        state.snapshot["mockRules"] = json!([]);
    }
    state.workspace_rev = Some(revision);
    state.disk_base = Some(state.snapshot.clone());
    state.conflict = None;
    state.error = None;
    state.external_epoch = state.external_epoch.wrapping_add(1);
    recompute_preview(state);
}

fn check_external_changes(state: &mut WorkspaceSnapshot) {
    if state.loading || state.load_error.is_some() || state.conflict.is_some() {
        return;
    }
    let Some(baseline) = state.workspace_rev else { return };
    let Ok(info) = crate::engine::workspace_rev() else { return };
    let disk_rev = info.get("rev").and_then(Value::as_i64);
    let writer = info.get("writer").and_then(Value::as_str).unwrap_or("");
    match decide_external_change(disk_rev, writer, Some(baseline), has_pending_edits(state)) {
        ExternalChangeDecision::None => {}
        ExternalChangeDecision::AdvanceBaseline => {
            if let Some(rev) = disk_rev {
                state.workspace_rev = Some(rev);
            }
        }
        ExternalChangeDecision::Conflict => {
            state.conflict = Some("检测到 MCP / CLI 写入了新数据，但本地还有未保存的编辑。点「刷新（保留外部改动）」加载最新用例，或「备份并覆盖」保留当前编辑。".into());
            state.error = None;
            push_log(state, "检测到外部写入，自动保存已暂停；请在冲突合并中选择保留本地或采用外部版本");
            toast(state, "warn", "检测到外部写入（MCP / CLI），自动保存已暂停");
        }
        ExternalChangeDecision::Reload => {
            let mut merged_done = false;
            if let Ok(delta) = crate::engine::workspace_delta(baseline) {
                let reset = delta.get("reset").and_then(Value::as_bool) == Some(true);
                let delta_rev = delta.get("rev").and_then(Value::as_i64);
                let has_entries = delta
                    .get("entries")
                    .and_then(Value::as_array)
                    .is_some_and(|entries| !entries.is_empty());
                if !reset
                    && delta_rev.is_some_and(|rev| rev > baseline)
                    && has_entries
                    && !has_pending_edits(state)
                    && let Some(rev) = delta_rev
                    && let Some(merged) = merge_external_delta(&state.snapshot, &delta)
                {
                    apply_external_reload(state, merged, rev);
                    merged_done = true;
                }
            }
            if merged_done {
                return;
            }
            if let Ok(snapshot) = crate::engine::load_workspace() {
                if has_pending_edits(state) {
                    return;
                }
                let rev = disk_rev.unwrap_or(baseline);
                apply_external_reload(state, snapshot, rev);
            }
        }
    }
}

pub fn split_ratio_of(first: f32, total: f32) -> f32 {
    if total <= 0. { SPLIT_DEFAULT_RATIO } else { clamp_split_ratio(first / total) }
}

fn persist_ui_setting(state: &mut WorkspaceSnapshot, key: &str, value: Value) {
    if !state.snapshot.is_object() { state.snapshot = json!({}); }
    let Some(root) = state.snapshot.as_object_mut() else { return };
    let settings = root.entry("settings").or_insert_with(|| json!({}));
    if !settings.is_object() { *settings = json!({}); }
    if let Some(settings) = settings.as_object_mut() {
        settings.insert(key.into(), value);
    }
}

fn active_tab(state: &WorkspaceSnapshot) -> Option<&OpenTab> {
    let id = state.active_tab.as_deref()?;
    state.tabs.iter().find(|tab| tab.id == id)
}

fn active_tab_frozen(state: &WorkspaceSnapshot) -> bool {
    active_tab(state).map(|tab| tab.frozen).unwrap_or(false)
}

fn push_log(state: &mut WorkspaceSnapshot, line: impl Into<String>) {
    push_console_log(state, "info", "http", line);
}

/// Append a redacted structured console entry mirroring Web's `pushConsole`.
/// `level` and `source` stay aligned with `logs` / `log_times` by index.
fn push_console_log(state: &mut WorkspaceSnapshot, level: &str, source: &str, line: impl Into<String>) {
    let line = crate::redact::redact_free_text(&line.into());
    let level = if level == "warn" || level == "error" { level } else { "info" };
    let text = match level {
        "warn" | "error" => format!("✕ {line}"),
        _ => line,
    };
    state.logs.push(text);
    state.log_times.push(now_ms());
    state.log_sources.push(source.into());
    if state.logs.len() > MAX_LOGS {
        let drop_count = state.logs.len() - MAX_LOGS;
        state.logs.drain(..drop_count);
        state.log_times.drain(..drop_count);
        state.log_sources.drain(..drop_count);
    }
}

fn toast(state: &mut WorkspaceSnapshot, level: &str, text: impl Into<String>) {
    state.toast = Some(json!({ "level": level, "text": crate::redact::redact_free_text(&text.into()) }));
}

/// Ensure an object field exists (for `serde_json::Value` objects).
fn field_mut<'a>(value: &'a mut Value, key: &str, default: impl FnOnce() -> Value) -> &'a mut Value {
    if !value.is_object() {
        *value = json!({});
    }
    if !value.is_object() { *value = json!({}); }
    match value {
        Value::Object(obj) => obj.entry(key.to_string()).or_insert_with(default),
        _ => field_mut(value, key, default),
    }
}

fn ensure_arrays(snapshot: &mut Value) {
    if !snapshot.is_object() {
        *snapshot = json!({});
    }
    if let Some(obj) = snapshot.as_object_mut() {
        // The storage layer validates `version == 1`; a fresh workspace used to
        // omit it, making every autosave fail validation (L5).
        if obj.get("version").and_then(Value::as_u64) != Some(1) {
            obj.insert("version".into(), json!(1));
        }
        obj.entry("seeded").or_insert_with(|| json!(false));
        obj.entry("activeEnvironmentId").or_insert(Value::Null);
        for key in [
            "collections", "environments", "cases", "scenarios", "suites", "dataModels",
            "docPages", "codeTemplates", "trash", "mockRules", "imports", "history",
            "scriptLibrary", "dbConnections",
        ] {
            obj.entry(key).or_insert_with(|| json!([]));
        }
        // `revisions` is keyed by request id (`Record<string, RequestRevision[]>`)
        // like the Web snapshot and the storage rows; migrate a legacy flat array.
        let migrate_array = matches!(obj.get("revisions"), Some(Value::Array(_)));
        if migrate_array || !matches!(obj.get("revisions"), Some(Value::Object(_))) {
            let mut map = serde_json::Map::new();
            if let Some(old) = obj.remove("revisions")
                && let Some(list) = old.as_array() {
                    for revision in list {
                        let request_id = revision.get("requestId").and_then(Value::as_str).unwrap_or_default().to_string();
                        if request_id.is_empty() { continue; }
                        let entry = map.entry(request_id).or_insert_with(|| Value::Array(Vec::new()));
                        if !entry.is_array() { *entry = Value::Array(Vec::new()); }
                        if let Some(list) = entry.as_array_mut() {
                            list.push(revision.clone());
                        }
                    }
                }
            obj.insert("revisions".into(), Value::Object(map));
        }
        let settings_ok = obj.get("settings").is_some_and(Value::is_object);
        if !settings_ok {
            obj.insert("settings".into(), json!({
                "timeoutSecs": 30, "followRedirects": true, "verifyTls": true,
                "manageCookies": true, "httpVersion": "auto", "aiModel": "",
            }));
        }
    }
}

/// Active environment id: explicit selection, else the first environment, else
/// the implicit local environment.
fn active_env_id(state: &WorkspaceSnapshot) -> String {
    state
        .snapshot
        .get("activeEnvironmentId")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            state
                .snapshot
                .get("environments")
                .and_then(Value::as_array)
                .and_then(|list| list.first())
                .and_then(|env| env.get("id"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| "local".to_string())
}

fn kv_rows<'a>(value: &'a Value, field: &str) -> &'a [Value] {
    value
        .get(field)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn folder_chain(folder: &str) -> Vec<String> {
    let normalized = crate::transfer::normalize_folder_path(folder);
    let mut chain = Vec::new();
    let mut current = String::new();
    for segment in normalized.split('/').filter(|segment| !segment.is_empty()) {
        if !current.is_empty() {
            current.push('/');
        }
        current.push_str(segment);
        chain.push(current.clone());
    }
    chain
}

fn find_collection_item<'a>(
    snapshot: &'a Value,
    request_id: &str,
    fallback_folder: &str,
) -> Option<(&'a Value, String)> {
    if request_id.is_empty() {
        return None;
    }
    for collection in snapshot.get("collections").and_then(Value::as_array).into_iter().flatten() {
        for item in collection.get("items").and_then(Value::as_array).into_iter().flatten() {
            if item.get("id").and_then(Value::as_str) == Some(request_id) {
                let raw = item.get("folder").and_then(Value::as_str).unwrap_or(fallback_folder);
                return Some((collection, crate::transfer::normalize_folder_path(raw)));
            }
        }
    }
    None
}

/// Locate the owning collection and folder of a request draft. Case copies use
/// a fresh request id, so fall back through `cases[].requestId`; inline
/// scenario requests fall back to a unique collection that owns the folder.
fn request_scope_location<'a>(
    state: &'a WorkspaceSnapshot,
    request: &Value,
) -> (Option<&'a Value>, String) {
    let id = request.get("id").and_then(Value::as_str).unwrap_or_default();
    let fallback = crate::transfer::normalize_folder_path(
        request.get("folder").and_then(Value::as_str).unwrap_or_default(),
    );
    if let Some(hit) = find_collection_item(&state.snapshot, id, &fallback) {
        return (Some(hit.0), hit.1);
    }
    let owner = state
        .snapshot
        .get("cases")
        .and_then(Value::as_array)
        .and_then(|cases| {
            cases
                .iter()
                .find(|case| {
                    case.get("request").and_then(|request| request.get("id")).and_then(Value::as_str)
                        == Some(id)
                })
                .and_then(|case| case.get("requestId"))
                .and_then(Value::as_str)
        });
    if let Some(owner) = owner
        && let Some(hit) = find_collection_item(&state.snapshot, owner, &fallback)
    {
        return (Some(hit.0), hit.1);
    }
    if !fallback.is_empty() {
        let mut owners: Vec<&Value> = Vec::new();
        for collection in state.snapshot.get("collections").and_then(Value::as_array).into_iter().flatten() {
            let listed = collection.get("folders").and_then(Value::as_array).is_some_and(|folders| {
                folders.iter().any(|folder| {
                    folder
                        .as_str()
                        .map(crate::transfer::normalize_folder_path)
                        .as_deref()
                        == Some(fallback.as_str())
                })
            });
            let has_item = collection.get("items").and_then(Value::as_array).is_some_and(|items| {
                items.iter().any(|item| {
                    let folder = crate::transfer::normalize_folder_path(
                        item.get("folder").and_then(Value::as_str).unwrap_or_default(),
                    );
                    folder == fallback || folder.starts_with(&format!("{fallback}/"))
                })
            });
            if listed || has_item {
                owners.push(collection);
            }
        }
        if owners.len() == 1 {
            return (Some(owners[0]), fallback);
        }
    }
    (None, fallback)
}

fn merge_variable_rows(vars: &mut BTreeMap<String, String>, rows: &[Value]) {
    for row in rows {
        if !row.get("enabled").and_then(Value::as_bool).unwrap_or(true) {
            continue;
        }
        let key = row.get("key").and_then(Value::as_str).unwrap_or_default().trim();
        if key.is_empty() {
            continue;
        }
        let value = row.get("value").and_then(Value::as_str).unwrap_or_default();
        vars.insert(key.to_string(), value.to_string());
    }
}

fn merge_variable_previews(
    previews: &mut BTreeMap<String, VariablePreview>,
    rows: &[Value],
    source: VariableSource,
) {
    for row in rows {
        if !row.get("enabled").and_then(Value::as_bool).unwrap_or(true) {
            continue;
        }
        let key = row.get("key").and_then(Value::as_str).unwrap_or_default().trim();
        if key.is_empty() {
            continue;
        }
        let secret = row.get("secret").and_then(Value::as_bool).unwrap_or(false);
        let value = if secret {
            String::new()
        } else {
            row.get("value").and_then(Value::as_str).unwrap_or_default().to_string()
        };
        previews.insert(
            key.to_string(),
            VariablePreview { key: key.to_string(), value, source },
        );
    }
}

fn active_environment(state: &WorkspaceSnapshot) -> Option<&Value> {
    let envs = state.snapshot.get("environments").and_then(Value::as_array);
    let active_id = state.snapshot.get("activeEnvironmentId").and_then(Value::as_str);
    envs.and_then(|list| {
        list.iter()
            .find(|env| env.get("id").and_then(Value::as_str) == active_id)
            .or_else(|| list.first())
    })
}

/// Resolve every variable scope for one request.
///
/// Precedence (low → high): global < folder chain < collection < active
/// environment < request `variables` (iteration/data) < localVariables.
pub(crate) fn scoped_variables(state: &WorkspaceSnapshot, request: &Value) -> BTreeMap<String, String> {
    let mut vars = BTreeMap::new();
    merge_variable_rows(&mut vars, kv_rows(&state.snapshot, "globals"));
    let (collection, folder) = request_scope_location(state, request);
    if let Some(collection) = collection {
        let configs = collection.get("folderConfigs").and_then(Value::as_object);
        for path in folder_chain(&folder) {
            if let Some(config) = configs.and_then(|map| map.get(&path)) {
                merge_variable_rows(&mut vars, kv_rows(config, "variables"));
            }
        }
        merge_variable_rows(&mut vars, kv_rows(collection, "variables"));
    }
    if let Some(env) = active_environment(state) {
        merge_variable_rows(&mut vars, kv_rows(env, "variables"));
    }
    if let Some(extra) = request.get("variables").and_then(Value::as_object) {
        for (key, value) in extra {
            vars.insert(key.clone(), value.as_str().unwrap_or_default().to_string());
        }
    }
    merge_variable_rows(&mut vars, kv_rows(&state.snapshot, "localVariables"));
    vars
}

/// Scoped autocomplete previews with winning scope + secret masking.
pub(crate) fn scoped_variable_previews(
    state: &WorkspaceSnapshot,
    request: &Value,
) -> Vec<VariablePreview> {
    let mut map: BTreeMap<String, VariablePreview> = BTreeMap::new();
    merge_variable_previews(&mut map, kv_rows(&state.snapshot, "globals"), VariableSource::Global);
    let (collection, folder) = request_scope_location(state, request);
    if let Some(collection) = collection {
        let configs = collection.get("folderConfigs").and_then(Value::as_object);
        for path in folder_chain(&folder) {
            if let Some(config) = configs.and_then(|map| map.get(&path)) {
                merge_variable_previews(&mut map, kv_rows(config, "variables"), VariableSource::Folder);
            }
        }
        merge_variable_previews(&mut map, kv_rows(collection, "variables"), VariableSource::Collection);
    }
    if let Some(env) = active_environment(state) {
        merge_variable_previews(&mut map, kv_rows(env, "variables"), VariableSource::Environment);
    }
    if let Some(extra) = request.get("variables").and_then(Value::as_object) {
        for (key, value) in extra {
            map.insert(
                key.clone(),
                VariablePreview {
                    key: key.clone(),
                    value: value.as_str().unwrap_or_default().to_string(),
                    source: VariableSource::Data,
                },
            );
        }
    }
    merge_variable_previews(
        &mut map,
        kv_rows(&state.snapshot, "localVariables"),
        VariableSource::Local,
    );
    let mut out: Vec<VariablePreview> = map.into_values().collect();
    out.sort_by_key(|preview| std::cmp::Reverse(preview.source.rank()));
    out
}

pub(crate) fn request_variable_previews(state: &WorkspaceSnapshot) -> Vec<VariablePreview> {
    scoped_variable_previews(state, &state.draft)
}

pub(crate) fn env_variables(state: &WorkspaceSnapshot) -> BTreeMap<String, String> {
    scoped_variables(state, &state.draft)
}

/// Variables for code generation: variables marked `secret: true` are omitted
/// from substitution so `{{name}}` stays as a placeholder instead of leaking
/// the secret value into copied code snippets.
pub(crate) fn codegen_variables(state: &WorkspaceSnapshot) -> BTreeMap<String, String> {
    let mut vars = env_variables(state);
    let mut sources = Vec::new();
    sources.push(kv_rows(&state.snapshot, "globals"));
    let (collection, folder) = request_scope_location(state, &state.draft);
    if let Some(collection) = collection {
        let configs = collection.get("folderConfigs").and_then(Value::as_object);
        for path in folder_chain(&folder) {
            if let Some(config) = configs.and_then(|map| map.get(&path)) {
                sources.push(kv_rows(config, "variables"));
            }
        }
        sources.push(kv_rows(collection, "variables"));
    }
    if let Some(env) = active_environment(state) {
        sources.push(kv_rows(env, "variables"));
    }
    sources.push(kv_rows(&state.snapshot, "localVariables"));
    for rows in sources {
        for row in rows {
            if row.get("secret").and_then(Value::as_bool) == Some(true)
                && let Some(key) = row.get("key").and_then(Value::as_str)
            {
                vars.remove(key);
            }
        }
    }
    vars
}

/// Environment values offered as autocomplete previews. Secret rows keep their
/// key available for completion but never expose the stored value to the UI.
#[cfg(test)]
pub(crate) fn env_variable_previews(state: &WorkspaceSnapshot) -> Vec<(String, String)> {
    request_variable_previews(state)
        .into_iter()
        .map(|preview| (preview.key, preview.value))
        .collect()
}

fn recompute_preview(state: &mut WorkspaceSnapshot) {
    let draft = state.draft.clone();
    let vars = scoped_variables(state, &draft);
    let url = state.draft.get("url").and_then(Value::as_str).unwrap_or_default().to_string();
    let mut missing = Vec::new();
    let mut out = String::with_capacity(url.len());
    let mut rest = url.as_str();
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find("}}") {
            let name = after[..end].trim();
            if name.starts_with('$') {
                out.push_str(&rest[start..start + 2 + end + 2]);
            } else if let Some(value) = vars.get(name) {
                out.push_str(value);
            } else {
                if !name.is_empty() && !missing.iter().any(|m| m == name) {
                    missing.push(name.to_string());
                }
                out.push_str(&rest[start..start + 2 + end + 2]);
            }
            rest = &after[end + 2..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
        }
    }
    out.push_str(rest);
    state.resolved_url = out;
    // The active tab preview hides secrets from the resolved-url bar only when
    // a variable is marked secret; the value itself still stays local.
    state.missing_variables = missing;
}

fn commit_draft(state: &mut WorkspaceSnapshot, draft: Value) -> bool {
    if active_tab_frozen(state) {
        state.error = Some("当前标签页为只读冻结状态，请新建请求后编辑".into());
        return false;
    }
    let was_dirty = active_tab(state).map(|tab| tab.dirty).unwrap_or(true);
    state.draft = draft;
    state.draft["updatedAt"] = json!(now_ms());
    let name = state.draft.get("name").and_then(Value::as_str).unwrap_or("未命名请求").to_string();
    let method = state.draft.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
    if let Some(active) = state.active_tab.clone() {
        state.tab_drafts.insert(active.clone(), state.draft.clone());
        if let Some(tab) = state.tabs.iter_mut().find(|tab| tab.id == active) {
            tab.name = name;
            tab.method = method;
            tab.dirty = true;
            tab.frozen = false;
        }
    }
    sync_draft_to_snapshot(state, !was_dirty);
    recompute_preview(state);
    true
}

fn draft_items_equal(a: &Value, b: &Value) -> bool {
    let strip = |value: &Value| {
        let mut value = value.clone();
        if let Some(obj) = value.as_object_mut() {
            obj.remove("updatedAt");
            obj.remove("contentUpdatedAt");
        }
        value
    };
    strip(a) == strip(b)
}

/// Interface content (everything except documentation/metadata/identity) —
/// used to stamp `contentUpdatedAt`, which drives case staleness. Web
/// `contentUpdatedAt` is bumped only by request-definition edits: renames,
/// folders and documentation edits never mark cases stale.
fn request_content_face(value: &Value) -> Value {
    let mut face = value.clone();
    if let Some(obj) = face.as_object_mut() {
        for key in [
            "updatedAt", "contentUpdatedAt", "doc", "folder", "name", "description", "createdAt",
        ] {
            obj.remove(key);
        }
    }
    face
}

/// Write the active draft back into `snapshot.collections` so autosave
/// (`snapshot != before`) persists edits and a restart restores them. The
/// first edit of a saved request records the previously persisted version as
/// a revision (`record_revision`).
fn sync_draft_to_snapshot(state: &mut WorkspaceSnapshot, record_revision: bool) {
    ensure_arrays(&mut state.snapshot);
    let draft = state.draft.clone();
    let id = draft.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    if id.is_empty() {
        return;
    }
    let mut item = item_from_draft(&draft, &id);
    let mut old: Option<Value> = None;
    if let Some(collections) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut) {
        'outer: for collection in collections.iter_mut() {
            if let Some(items) = collection.get_mut("items").and_then(Value::as_array_mut)
                && let Some(existing) = items.iter_mut().find(|row| row.get("id").and_then(Value::as_str) == Some(id.as_str())) {
                    let content_changed = request_content_face(existing) != request_content_face(&item);
                    if let (Some(target), Some(prev)) = (item.as_object_mut(), existing.as_object()) {
                        for key in ["doc", "folder"] {
                            if let Some(value) = prev.get(key) {
                                target.entry(key).or_insert_with(|| value.clone());
                            }
                        }
                        if content_changed {
                            target.insert("contentUpdatedAt".into(), json!(now_ms()));
                        } else if let Some(stamp) = prev.get("contentUpdatedAt") {
                            target.insert("contentUpdatedAt".into(), stamp.clone());
                        }
                    }
                    if draft_items_equal(existing, &item) {
                        return;
                    }
                    old = Some(existing.clone());
                    *existing = item;
                    break 'outer;
                }
        }
    }
    if record_revision && let Some(old) = old {
        push_revision(state, &id, &old);
    }
}

fn modify_draft(state: &mut WorkspaceSnapshot, f: impl FnOnce(&mut Value)) {
    let mut draft = state.draft.clone();
    f(&mut draft);
    commit_draft(state, draft);
}

fn stash_active_draft(state: &mut WorkspaceSnapshot) {
    if let Some(active) = state.active_tab.clone() {
        state.tab_drafts.insert(active, state.draft.clone());
    }
}

fn freeze_oldest_if_needed(state: &mut WorkspaceSnapshot) {
    if state.tabs.len() < MAX_OPEN_TABS {
        return;
    }
    let active = state.active_tab.clone();
    if let Some(tab) = state.tabs.iter_mut().find(|tab| {
        Some(&tab.id) != active.as_ref() && !tab.frozen && tab.kind == "request"
    }) {
        tab.frozen = true;
    }
}

fn open_new_tab(
    state: &mut WorkspaceSnapshot,
    id: String,
    kind: &str,
    name: &str,
    method: &str,
    draft: Value,
    frozen: bool,
) {
    stash_active_draft(state);
    freeze_oldest_if_needed(state);
    state.tabs.push(OpenTab {
        id: id.clone(),
        kind: kind.into(),
        name: name.into(),
        method: method.into(),
        dirty: false,
        frozen,
    });
    state.active_tab = Some(id.clone());
    state.draft = draft;
    state.tab_drafts.insert(id, state.draft.clone());
    recompute_preview(state);
}

fn unlock_tab(state: &mut WorkspaceSnapshot, id: &str) {
    if let Some(tab) = state.tabs.iter_mut().find(|tab| tab.id == id) {
        tab.frozen = false;
    }
    if state.active_tab.as_deref() == Some(id) {
        let draft = state.draft.clone();
        commit_draft(state, draft);
    }
}

fn unique_request_name(state: &WorkspaceSnapshot) -> String {
    let existing: Vec<&str> = state.tabs.iter().map(|tab| tab.name.as_str()).collect();
    for index in 1..=999 {
        let candidate = format!("未命名请求 {index}");
        if !existing.contains(&candidate.as_str()) {
            return candidate;
        }
    }
    format!("未命名请求 {}", now_ms())
}

/// Web `initialize` opens the first request of the first collection as the
/// initial tab/draft (`core.ts`: `firstCollection?.items[0]`). GPUI starts
/// with the same selection so a fresh launch shows real request data instead
/// of an empty synthetic tab.
fn select_first_request(state: &mut WorkspaceSnapshot) -> bool {
    if !state.tabs.is_empty() || state.active_tab.is_some() {
        return false;
    }
    let Some(request) = state.snapshot.get("collections").and_then(Value::as_array)
        .and_then(|cols| cols.iter().find_map(|col| {
            col.get("items").and_then(Value::as_array).and_then(|items| items.first()).cloned()
        }))
    else {
        return false;
    };
    let id = request.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    if id.is_empty() {
        return false;
    }
    let name = request.get("name").and_then(Value::as_str).unwrap_or("未命名请求").to_string();
    let method = request.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
    let draft = draft_from_request(&request);
    state.tabs.push(OpenTab {
        id: id.clone(), kind: "request".into(), name, method, dirty: false, frozen: false,
    });
    state.active_tab = Some(id.clone());
    state.draft = draft.clone();
    state.tab_drafts.insert(id, draft);
    recompute_preview(state);
    true
}

fn activate_tab(state: &mut WorkspaceSnapshot, id: &str, fallback: Value) {
    stash_active_draft(state);
    state.active_tab = Some(id.to_string());
    let draft = state
        .tab_drafts
        .get(id)
        .cloned()
        .unwrap_or(fallback);
    state.draft = draft;
    recompute_preview(state);
}

fn find_request_in_items<'a>(items: &'a [Value], id: &str) -> Option<&'a Value> {
    for item in items {
        if item.get("id").and_then(Value::as_str) == Some(id) {
            return Some(item);
        }
        for key in ["items", "children", "folders"] {
            if let Some(nested) = item.get(key).and_then(Value::as_array)
                && let Some(found) = find_request_in_items(nested, id) {
                    return Some(found);
                }
        }
    }
    None
}

fn find_request<'a>(snapshot: &'a Value, id: &str) -> Option<&'a Value> {
    for collection in snapshot.get("collections")?.as_array()? {
        if let Some(items) = collection.get("items").and_then(Value::as_array)
            && let Some(found) = find_request_in_items(items, id) {
                return Some(found);
            }
    }
    None
}

/// Resolve a request id against persisted collection items first, then open
/// draft tabs, so selecting or saving a draft tab works before it hits disk.
fn resolve_request(state: &WorkspaceSnapshot, id: &str) -> Option<Value> {
    if let Some(request) = find_request(&state.snapshot, id) {
        return Some(request.clone());
    }
    if let Some(draft) = state.tab_drafts.get(id) {
        return Some(draft.clone());
    }
    if state.draft.get("id").and_then(Value::as_str) == Some(id) {
        return Some(state.draft.clone());
    }
    None
}

/// Request item projection written into collections.
fn item_from_draft(draft: &Value, id: &str) -> Value {
    let mut item = draft.clone();
    if let Some(obj) = item.as_object_mut() {
        obj.insert("id".into(), Value::String(id.to_string()));
        obj.entry("name").or_insert_with(|| json!("未命名请求"));
        obj.entry("method").or_insert_with(|| json!("GET"));
        obj.entry("url").or_insert_with(|| json!(""));
        obj.remove("updatedAt");
        obj.remove("contentUpdatedAt");
    }
    item
}

fn push_revision(state: &mut WorkspaceSnapshot, request_id: &str, old_item: &Value) {
    if request_id.is_empty() {
        return;
    }
    ensure_arrays(&mut state.snapshot);
    let id = format!("rev-{}-{}", state.generation, now_ms());
    let (parent_id, root_id) = state
        .snapshot
        .get("revisions")
        .and_then(Value::as_object)
        .and_then(|map| map.get(request_id))
        .and_then(Value::as_array)
        .and_then(|list| list.last())
        .map(|last| {
            let parent = last.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let root = last
                .get("rootId")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| parent.clone());
            (parent, root)
        })
        .unwrap_or_else(|| (String::new(), id.clone()));
    let revision = json!({
        "id": id,
        "requestId": request_id,
        "at": now_ms(),
        "parentId": parent_id,
        "rootId": root_id,
        "snapshot": old_item,
    });
    if let Some(map) = state.snapshot.get_mut("revisions").and_then(Value::as_object_mut) {
        let list = map.entry(request_id.to_string()).or_insert_with(|| json!([]));
        if let Some(list) = list.as_array_mut() {
            list.push(revision);
            if list.len() > 200 {
                let excess = list.len() - 200;
                list.drain(..excess);
            }
        }
    }
}

/// Flattened revisions for one request (or all when `request_id` is empty),
/// in stored order. Each revision carries its `requestId`.
pub(crate) fn revisions_for(snapshot: &Value, request_id: &str) -> Vec<Value> {
    let mut out = Vec::new();
    if let Some(map) = snapshot.get("revisions").and_then(Value::as_object) {
        for (owner, list) in map {
            if !request_id.is_empty() && owner != request_id {
                continue;
            }
            if let Some(list) = list.as_array() {
                for revision in list {
                    let mut revision = revision.clone();
                    if let Some(obj) = revision.as_object_mut() {
                        obj.entry("requestId").or_insert_with(|| json!(owner));
                    }
                    out.push(revision);
                }
            }
        }
    }
    out
}

/// Tree display order/depth for one request's revisions. Revisions are
/// stored oldest-first with a `parentId` chain; newest revisions sit at the
/// top of the UI tree and children indent one level per parent hop.
pub(crate) fn revision_tree(revisions: &[Value]) -> Vec<(Value, usize)> {
    let ids: std::collections::HashSet<&str> = revisions
        .iter()
        .filter_map(|rev| rev.get("id").and_then(Value::as_str))
        .collect();
    revisions
        .iter()
        .rev()
        .map(|rev| {
            let mut depth = 0usize;
            let mut parent = rev.get("parentId").and_then(Value::as_str).unwrap_or_default();
            let mut seen = std::collections::HashSet::new();
            while !parent.is_empty() && depth < 8 && seen.insert(parent) {
                if !ids.contains(parent) {
                    break;
                }
                depth += 1;
                parent = revisions
                    .iter()
                    .find(|item| item.get("id").and_then(Value::as_str) == Some(parent))
                    .and_then(|item| item.get("parentId"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
            }
            (rev.clone(), depth)
        })
        .collect()
}

/// Current saved request for a revision owner, falling back to the active
/// draft when the request no longer exists in a collection.
pub(crate) fn revision_current(snapshot: &Value, draft: &Value, request_id: &str) -> Value {
    find_request(snapshot, request_id)
        .cloned()
        .unwrap_or_else(|| draft.clone())
}

/// Which revision (if any) is the chain root for a node.
pub(crate) fn revision_root_id<'a>(rev: &'a Value, revisions: &'a [Value]) -> &'a str {
    let id = rev.get("id").and_then(Value::as_str).unwrap_or_default();
    let mut root = rev
        .get("rootId")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or(id);
    if !revisions.iter().any(|item| item.get("id").and_then(Value::as_str) == Some(root)) {
        root = id;
    }
    root
}

fn find_revision(snapshot: &Value, revision_id: &str) -> Option<(String, Value)> {
    let map = snapshot.get("revisions").and_then(Value::as_object)?;
    for (owner, list) in map {
        if let Some(list) = list.as_array()
            && let Some(revision) = list.iter().find(|rev| rev.get("id").and_then(Value::as_str) == Some(revision_id)) {
                let mut revision = revision.clone();
                if let Some(obj) = revision.as_object_mut() {
                    obj.entry("requestId").or_insert_with(|| json!(owner));
                }
                return Some((owner.clone(), revision));
            }
    }
    None
}

/// Save the active draft into the workspace snapshot's collections. Returns
/// the request id assigned to it.
fn save_active_request(state: &mut WorkspaceSnapshot) -> Result<String, String> {
    ensure_arrays(&mut state.snapshot);
    if let Some(id) = state.active_tab.as_deref() {
        if state.tabs.iter().any(|tab| tab.id == id && tab.frozen) {
            return Err("当前标签页为只读冻结状态，请取消冻结后保存".into());
        }
        if state.tab_drafts.contains_key(id) {
            state.tab_drafts.insert(id.to_string(), state.draft.clone());
        }
    }
    let draft = state.draft.clone();
    let mut id = draft.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    if id.is_empty() {
        id = next_request_id(state, state.generation, "req");
    }
    let mut item = item_from_draft(&draft, &id);
    let mut found = false;
    let mut old_revision: Option<Value> = None;
    if let Some(collections) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut) {
        'outer: for collection in collections.iter_mut() {
            if let Some(items) = collection.get_mut("items").and_then(Value::as_array_mut)
                && let Some(existing) = items.iter_mut().find(|row| row.get("id").and_then(Value::as_str) == Some(id.as_str())) {
                    let old = existing.clone();
                    old_revision = Some(old.clone());
                    // Preserve documentation-only keys to avoid data loss.
                    let content_changed = request_content_face(&old) != request_content_face(&item);
                    if let (Some(target), Some(prev)) = (item.as_object_mut(), old.as_object()) {
                        for key in ["doc", "folder"] {
                            if let Some(value) = prev.get(key) {
                                target.entry(key).or_insert_with(|| value.clone());
                            }
                        }
                        if content_changed {
                            target.insert("contentUpdatedAt".into(), json!(now_ms()));
                        } else if let Some(stamp) = prev.get("contentUpdatedAt") {
                            target.insert("contentUpdatedAt".into(), stamp.clone());
                        }
                    }
                    *existing = item.clone();
                    found = true;
                    break 'outer;
                }
        }
    }
    if let Some(old) = old_revision
        && !draft_items_equal(&old, &item) {
            push_revision(state, &id, &old);
        }
    if !found && item.get("contentUpdatedAt").is_none() {
        item["contentUpdatedAt"] = json!(now_ms());
    }
    if !found
        && let Some(collections) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut) {
            if collections.is_empty() {
                collections.push(json!({ "id": "col-default", "name": "默认集合", "items": [] }));
            }
            let Some(collection) = collections.first_mut() else { return Ok(String::new()); };
            if let Some(obj) = collection.as_object_mut() {
                obj.entry("items").or_insert_with(|| json!([]));
            }
            if let Some(items) = collection.get_mut("items").and_then(Value::as_array_mut) {
                items.push(item);
            }
        }
    let name = state.draft.get("name").and_then(Value::as_str).unwrap_or("未命名请求").to_string();
    state.draft["id"] = json!(id);
    if let Some(active) = state.active_tab.clone() {
        if let Some(tab) = state.tabs.iter_mut().find(|tab| tab.id == active) {
            tab.name = name;
            tab.method = state.draft.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
            tab.dirty = false;
        }
        state.tab_drafts.insert(active, state.draft.clone());
    }
    Ok(id)
}

/// Dispatch ⌘S by `active_tab.kind`, mirroring Web `App.tsx`: history and
/// revision tabs are read-only snapshots, case tabs save into `snapshot.cases`
/// (never into `collections`), and request tabs save into `collections`.
fn save_active_tab(state: &mut WorkspaceSnapshot) -> Result<String, String> {
    let active = state.active_tab.clone();
    let kind = active.as_deref()
        .and_then(|id| state.tabs.iter().find(|tab| tab.id == id))
        .map(|tab| tab.kind.clone());
    match kind.as_deref() {
        Some("history" | "revision") => Ok(String::new()),
        Some("case") => {
            let case_id = active.as_deref()
                .and_then(|id| id.strip_prefix("case:"))
                .unwrap_or_default()
                .to_string();
            if case_id.is_empty() {
                return Err("用例标签缺少用例 ID".into());
            }
            if state.tabs.iter().any(|tab| tab.id == active.as_deref().unwrap_or("") && tab.frozen) {
                return Err("当前标签页为只读冻结状态，请取消冻结后保存".into());
            }
            let mut request = state.draft.clone();
            request["updatedAt"] = json!(0);
            let mut found = false;
            if let Some(cases) = state.snapshot.get_mut("cases").and_then(Value::as_array_mut)
                && let Some(case) = cases.iter_mut().find(|row| {
                    row.get("id").and_then(Value::as_str) == Some(case_id.as_str())
                }) {
                    case["request"] = request;
                    case["updatedAt"] = json!(now_ms());
                    found = true;
                }
            if !found {
                return Err(format!("未找到用例 {case_id}"));
            }
            if let Some(id) = active.as_deref() {
                state.tab_drafts.insert(id.to_string(), state.draft.clone());
                if let Some(tab) = state.tabs.iter_mut().find(|tab| tab.id == id) {
                    tab.dirty = false;
                }
            }
            Ok(case_id)
        }
        _ => save_active_request(state),
    }
}

fn state_toast_and_log(state: &mut WorkspaceSnapshot, level: &str, text: impl Into<String>) {
    let text = text.into();
    push_log(state, text.clone());
    toast(state, level, text);
}

// ---------------------------------------------------------------------------
// Assertions / JSON path / schema inference
// ---------------------------------------------------------------------------

fn json_path_get(root: &Value, path: &str) -> Option<Value> {
    let mut current = root;
    let mut rest = path.trim();
    if rest == "$" {
        return Some(current.clone());
    }
    rest = rest.strip_prefix('$')?;
    loop {
        if rest.is_empty() {
            return Some(current.clone());
        }
        if let Some(after) = rest.strip_prefix('.') {
            let end = after.find(['.', '[']).unwrap_or(after.len());
            let key = &after[..end];
            current = current.get(key)?;
            rest = &after[end..];
        } else {
            let after = rest.strip_prefix('[')?;
            let end = after.find(']')?;
            let token = &after[..end];
            current = if let Ok(index) = token.parse::<usize>() {
                current.get(index)?
            } else {
                let key = token.trim_matches(|c| c == '"' || c == '\'');
                current.get(key)?
            };
            rest = &after[end + 1..];
        }
    }
}

fn evaluate_assertion(expr: &str, status: u16, time_ms: u64, body: &str) -> (bool, String) {
    let trimmed = expr.trim();
    let result = if let Some(rest) = trimmed.strip_prefix("status ") {
        let (op, number) = if let Some(n) = rest.strip_prefix("== ") {
            ("==", n)
        } else if let Some(n) = rest.strip_prefix("!= ") {
            ("!=", n)
        } else if let Some(n) = rest.strip_prefix(">= ") {
            (">=", n)
        } else if let Some(n) = rest.strip_prefix("<= ") {
            ("<=", n)
        } else if let Some(n) = rest.strip_prefix("> ") {
            (">", n)
        } else if let Some(n) = rest.strip_prefix("< ") {
            ("<", n)
        } else {
            ("", "")
        };
        match number.trim().parse::<u16>() {
            Ok(expected) => match op {
                "==" => status == expected,
                "!=" => status != expected,
                ">=" => status >= expected,
                "<=" => status <= expected,
                ">" => status > expected,
                "<" => status < expected,
                _ => false,
            },
            Err(_) => false,
        }
    } else if let Some(rest) = trimmed.strip_prefix("responseTime ") {
        let rest = rest.trim();
        if let Some(n) = rest.strip_prefix("< ") {
            n.trim().parse::<u64>().map(|limit| time_ms < limit).unwrap_or(false)
        } else {
            false
        }
    } else if let Some(rest) = trimmed.strip_prefix("body contains ") {
        let needle = rest.trim().trim_matches(|c| c == '"' || c == '\'');
        !needle.is_empty() && body.contains(needle)
    } else if let Some(rest) = trimmed.strip_prefix("jsonpath ") {
        let rest = rest.trim();
        let (path, rhs) = if let Some((p, r)) = rest.split_once(" == ") {
            (p.trim(), Some(("==", r.trim())))
        } else if let Some((p, r)) = rest.split_once(" != ") {
            (p.trim(), Some(("!=", r.trim())))
        } else if let Some((p, r)) = rest.split_once(" contains ") {
            (p.trim(), Some(("contains", r.trim())))
        } else {
            (rest, None)
        };
        let parsed: Option<Value> = serde_json::from_str(body).ok();
        match (parsed.as_ref().and_then(|value| json_path_get(value, path)), rhs) {
            (None, _) => false,
            (Some(_), None) => true,
            (Some(value), Some((op, expected))) => {
                let actual = match value {
                    Value::String(text) => text,
                    other => other.to_string(),
                };
                let expected = expected.trim_matches(|c| c == '"' || c == '\'');
                match op {
                    "==" => actual == expected,
                    "!=" => actual != expected,
                    "contains" => actual.contains(expected),
                    _ => false,
                }
            }
        }
    } else if trimmed.eq_ignore_ascii_case("ok") {
        (200..300).contains(&status)
    } else {
        false
    };
    (result, format!("{trimmed} -> {}", if result { "通过" } else { "失败" }))
}

#[cfg(test)]
fn run_assertions(draft: &Value, status: u16, time_ms: u64, body: &str, expected_status: Option<u16>) -> Vec<Value> {
    run_assertions_with_response(draft, status, time_ms, body, None, None, expected_status)
}

fn run_assertions_with_response(
    draft: &Value,
    status: u16,
    time_ms: u64,
    body: &str,
    headers: Option<&Value>,
    body_kind: Option<&str>,
    expected_status: Option<u16>,
) -> Vec<Value> {
    let mut tests = Vec::new();
    if let Some(expected) = expected_status {
        tests.push(json!({
            "name": format!("期望状态码 {expected}"),
            "ok": status == expected,
            "message": format!("实际状态码 {status}"),
            "source": "expect",
        }));
    }
    if let Some(rows) = draft.get("assertions").and_then(Value::as_array) {
        let header_lookup = crate::assertion_tools::header_map(headers);
        for row in rows {
            if !row.get("enabled").and_then(Value::as_bool).unwrap_or(true) {
                continue;
            }
            let expr = row.get("expression").and_then(Value::as_str).unwrap_or_default();
            if !expr.trim().is_empty() {
                let (ok, message) = evaluate_assertion(expr, status, time_ms, body);
                let name = row
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or(expr);
                tests.push(json!({
                    "id": row.get("id").cloned().unwrap_or(Value::Null),
                    "name": name,
                    "ok": ok,
                    "message": message,
                    "actual": Value::Null,
                    "source": "assertion",
                }));
                continue;
            }
            // Structured declarative assertions (Web `evaluateAssertions`).
            if !row.as_object().is_some_and(|obj| obj.contains_key("source") || obj.contains_key("op")) {
                continue;
            }
            let outcome = crate::assertion_tools::evaluate_row(
                row,
                status,
                time_ms,
                body,
                &header_lookup,
                body_kind,
            );
            tests.push(json!({
                "id": row.get("id").cloned().unwrap_or(Value::Null),
                "name": outcome.name,
                "ok": outcome.ok,
                "message": outcome.message,
                "actual": outcome.actual,
                "source": "assertion",
                "assertionSource": outcome.source,
                "path": outcome.path,
                "op": outcome.op,
                "expected": outcome.expected,
            }));
        }
    }
    tests
}

fn infer_schema(sample: &Value) -> Value {
    match sample {
        Value::Null => json!({ "type": "null" }),
        Value::Bool(_) => json!({ "type": "boolean" }),
        Value::Number(number) => {
            if number.is_i64() || number.is_u64() {
                json!({ "type": "integer" })
            } else {
                json!({ "type": "number" })
            }
        }
        Value::String(_) => json!({ "type": "string" }),
        Value::Array(items) => {
            let item_schema = items.first().map(infer_schema).unwrap_or_else(|| json!({}));
            json!({ "type": "array", "items": item_schema })
        }
        Value::Object(map) => {
            let mut properties = serde_json::Map::new();
            for (key, value) in map {
                properties.insert(key.clone(), infer_schema(value));
            }
            let required: Vec<&String> = map.keys().collect();
            json!({ "type": "object", "properties": properties, "required": required })
        }
    }
}

// ---------------------------------------------------------------------------
// HTTP send + history
// ---------------------------------------------------------------------------

fn truncate_body(response: &mut Value) {
    if let Some(body) = response.get("body").and_then(Value::as_str)
        && body.chars().count() > MAX_BODY_CHARS {
            let truncated: String = body.chars().take(MAX_BODY_CHARS).collect();
            if let Some(obj) = response.as_object_mut() {
                obj.insert("body".into(), Value::String(truncated));
                obj.insert("truncated".into(), Value::Bool(true));
            }
        }
}

fn attach_assertions(response: &mut Value, draft: &Value, expected_status: Option<u16>) {
    let status = response.get("status").and_then(Value::as_u64).unwrap_or(0) as u16;
    let time_ms = response.get("timeMs").and_then(Value::as_u64).unwrap_or(0);
    let body = response.get("body").and_then(Value::as_str).unwrap_or_default();
    let headers = response.get("headers").cloned();
    let body_kind = response.get("bodyKind").and_then(Value::as_str).map(str::to_string);
    let tests = run_assertions_with_response(
        draft,
        status,
        time_ms,
        body,
        headers.as_ref(),
        body_kind.as_deref(),
        expected_status,
    );
    if let Some(obj) = response.as_object_mut() {
        obj.insert("tests".into(), Value::Array(tests));
    }
}

fn log_response(state: &mut WorkspaceSnapshot, method: &str, url: &str, response: &Value) {
    let status = response.get("status").and_then(Value::as_u64).unwrap_or(0);
    let time_ms = response.get("timeMs").and_then(Value::as_u64).unwrap_or(0);
    let size = response.get("size").and_then(Value::as_u64).unwrap_or(0);
    let safe_url = crate::redact::redact_free_text(url);
    if status == 0 {
        let message = response.get("errorMessage").and_then(Value::as_str).unwrap_or("请求失败");
        let code = response.get("errorCode").and_then(Value::as_str).unwrap_or("error");
        let line = format!("{method} {safe_url} -> {code}: {}", crate::redact::redact_free_text(message));
        push_console_log(state, "error", "http", line);
    } else {
        let line = format!("← {status} {method} {safe_url} · {time_ms}ms · {size}B");
        let level = if (200..400).contains(&status) { "info" } else { "warn" };
        push_console_log(state, level, "http", line);
    }
}

#[allow(clippy::too_many_arguments)]
fn record_history(
    state: &mut WorkspaceSnapshot,
    kind: &str,
    subject_id: Option<&str>,
    name: &str,
    method: &str,
    url: &str,
    response: Option<&Value>,
    extra: Option<Value>,
) {
    let status = response.and_then(|r| r.get("status")).and_then(Value::as_u64).unwrap_or(0);
    let ok = response.map(|r| r.get("ok").and_then(Value::as_bool).unwrap_or(false)).unwrap_or(false);
    let time_ms = response.and_then(|r| r.get("timeMs")).and_then(Value::as_u64).unwrap_or(0);
    let size = response.and_then(|r| r.get("size")).and_then(Value::as_u64).unwrap_or(0);
    let error = response.and_then(|r| r.get("errorMessage")).and_then(Value::as_str).unwrap_or_default();
    let mut record = json!({
        "id": format!("run-{}-{}", state.generation, now_ms()),
        "kind": kind,
        "projectId": crate::engine::active_project_id(),
        "subjectId": subject_id.unwrap_or_default(),
        "name": name,
        "method": method,
        "url": url,
        "at": now_ms(),
        "ok": ok,
        "status": if status == 0 { Value::Null } else { json!(status) },
        "timeMs": time_ms,
        "size": size,
        "error": error,
        "request": state.draft,
        "response": response.cloned().unwrap_or(Value::Null),
        "truncated": [],
    });
    if let Some(extra) = extra
        && let (Some(target), Some(source)) = (record.as_object_mut(), extra.as_object()) {
            for (key, value) in source {
                target.insert(key.clone(), value.clone());
            }
        }
    if let Err(error) = crate::engine::history_append(&record) {
        push_log(state, format!("历史记录写入失败: {error}"));
    }
}

/// Deepest folder-level auth override (root → leaf), ignoring `inherit`.
fn folder_auth_for(collection: &Value, folder: &str) -> Option<Value> {
    let configs = collection.get("folderConfigs").and_then(Value::as_object)?;
    let mut found: Option<Value> = None;
    for segment in folder_chain(folder) {
        if let Some(auth) = configs
            .get(&segment)
            .and_then(|config| config.get("auth"))
            .filter(|auth| auth.get("type").and_then(Value::as_str).is_some_and(|kind| kind != "inherit"))
        {
            found = Some(auth.clone());
        }
    }
    found
}

pub(crate) fn collection_auth_for_draft(state: &WorkspaceSnapshot, draft: &Value) -> Value {
    let auth_type = draft.get("auth").and_then(|a| a.get("type")).and_then(Value::as_str).unwrap_or("none");
    if auth_type != "inherit" {
        return draft.clone();
    }
    // Cases keep a copy of the interface request with a fresh id; folder and
    // collection resolution maps back to the owning interface (same as Web
    // `requestScopeLocation` / `caseOwnerRequestId`).
    let (collection, folder) = request_scope_location(state, draft);
    let inherited = collection.and_then(|col| {
        folder_auth_for(col, &folder)
            .or_else(|| col.get("auth").cloned())
    });
    match inherited {
        Some(auth) if auth.get("type").and_then(Value::as_str) != Some("inherit") => {
            let mut next = draft.clone();
            next["auth"] = auth;
            next
        }
        _ => {
            let mut next = draft.clone();
            next["auth"] = json!({ "type": "none" });
            next
        }
    }
}

/// Merge request-level settings overrides (GPUI editor settings tab) into the
/// workspace settings view read by the single wire builder. Only fields the
/// draft explicitly carries override global settings.
fn request_settings(draft: &Value, settings: &Value) -> Value {
    let mut merged = settings.clone();
    if !merged.is_object() {
        merged = json!({});
    }
    if let Some(obj) = merged.as_object_mut() {
        if let Some(value) = draft.get("timeoutSecs").and_then(Value::as_u64) {
            obj.insert("timeoutSecs".into(), json!(value));
        }
        for key in ["followRedirects", "verifyTls"] {
            if let Some(value) = draft.get(key).and_then(Value::as_bool) {
                obj.insert(key.into(), json!(value));
            }
        }
        if let Some(proxy) = draft.get("proxyUrl").and_then(Value::as_str).map(str::trim).filter(|proxy| !proxy.is_empty()) {
            obj.insert("proxyUrl".into(), json!(proxy));
        } else if draft.get("proxyUrl").and_then(Value::as_str).is_some_and(|v| v.trim().is_empty()) {
            obj.remove("proxyUrl");
        }
        if let Some(value) = draft.get("useCookies").and_then(Value::as_bool) {
            obj.insert("manageCookies".into(), json!(value));
        }
    }
    merged
}

/// Enabled global header rows from the active environment. Disabled or blank
/// rows are skipped by `merge_global_headers`; request headers with the same
/// name (case-insensitive) always win.
fn active_env_global_headers(state: &WorkspaceSnapshot) -> Vec<Value> {
    let envs = state.snapshot.get("environments").and_then(Value::as_array);
    let active_id = state.snapshot.get("activeEnvironmentId").and_then(Value::as_str);
    let active = envs.and_then(|list| {
        list.iter()
            .find(|env| active_id.is_some_and(|id| env.get("id").and_then(Value::as_str) == Some(id)))
            .or_else(|| list.first())
    });
    active.and_then(|env| env.get("headers")).and_then(Value::as_array).cloned().unwrap_or_default()
}

fn apply_global_headers_to_draft(state: &WorkspaceSnapshot, draft: &Value) -> Value {
    let globals = active_env_global_headers(state);
    if globals.is_empty() {
        return draft.clone();
    }
    let request_headers = draft.get("headers").and_then(Value::as_array).cloned().unwrap_or_default();
    let merged = crate::ui::env_manager::merge_global_headers(&request_headers, &globals);
    let mut next = draft.clone();
    if !next.is_object() {
        next = json!({});
    }
    next["headers"] = json!(merged);
    next
}

async fn send_http_draft(state: &mut WorkspaceSnapshot, draft: Value, expected_status: Option<u16>) -> Value {
    send_http_draft_inner(state, draft, expected_status, false).await
}

async fn send_http_draft_inner(
    state: &mut WorkspaceSnapshot,
    draft: Value,
    expected_status: Option<u16>,
    allow_live_stream: bool,
) -> Value {
    let base_settings = state.snapshot.get("settings").cloned().unwrap_or_else(|| json!({}));
    let variables = env_variables(state);
    let effective = collection_auth_for_draft(state, &draft);
    let effective = apply_global_headers_to_draft(state, &effective);
    let settings = request_settings(&effective, &base_settings);
    if let Some(proxy) = settings.get("proxyUrl").and_then(Value::as_str).filter(|p| !p.trim().is_empty())
        && let Err(error) = reqora_core::service::http::parse_proxy_url(proxy)
    {
        return json!({ "ok": false, "status": 0, "error": error.to_string() });
    }
    let live_stream = allow_live_stream
        && crate::engine::should_use_stream(&effective)
        && STREAM_PROGRESS_TX.try_with(Clone::clone).ok().zip(STREAM_PROGRESS_GEN.try_with(|g| *g).ok()).is_some();
    let mut response = if live_stream {
        if let Ok(spec) = crate::engine::spec_from_draft_with_variables(&effective, &settings, &variables) {
            let generation = STREAM_PROGRESS_GEN.with(|g| *g);
            crate::engine::stream_spec_cancellable(spec, move |partial| {
                if let Ok(tx) = STREAM_PROGRESS_TX.try_with(Clone::clone) {
                    let _ = tx.send(Intent::StreamProgress(generation, partial));
                }
            }).await
        } else {
            crate::engine::send_draft_cancellable_with_variables(&effective, &settings, &variables).await
        }
    } else {
        crate::engine::send_draft_cancellable_with_variables(&effective, &settings, &variables).await
    };
    if response.get("errorCode").and_then(Value::as_str) == Some("invalid_input") {
        let message = response.get("errorMessage").and_then(Value::as_str).unwrap_or("请求参数校验失败");
        state.error = Some(format!("无法发送: {message}"));
    }
    truncate_body(&mut response);
    attach_assertions(&mut response, &draft, expected_status);
    let method = effective.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
    let url = effective.get("url").and_then(Value::as_str).unwrap_or_default().to_string();
    log_response(state, &method, &url, &response);
    state.response = Some(response.clone());
    state.is_sending = false;
    response
}

async fn handle_send_current(state: &mut WorkspaceSnapshot) {
    if state.is_sending {
        return;
    }
    let draft = state.draft.clone();
    let protocol = draft.get("protocol").and_then(Value::as_str).unwrap_or("http").to_string();
    let method = draft.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
    let url = draft.get("url").and_then(Value::as_str).unwrap_or_default().to_string();
    let name = draft.get("name").and_then(Value::as_str).unwrap_or("未命名请求").to_string();
    state.is_sending = true;
    match protocol.as_str() {
        "ws" => {
            state.is_sending = false;
            let globals = active_env_global_headers(state);
            let request_headers = draft.get("headers").and_then(Value::as_array).cloned().unwrap_or_default();
            let headers = if globals.is_empty() {
                json!(request_headers)
            } else {
                json!(crate::ui::env_manager::merge_global_headers(&request_headers, &globals))
            };
            let payload = json!({ "url": url, "headers": headers, "sessionId": "ws-main" });
            run_protocol(state, "ws-connect", &payload).await;
        }
        "mqtt" => {
            state.is_sending = false;
            let spec = draft.get("mqtt").cloned().unwrap_or_else(|| json!({}));
            let topic = spec.get("topic").and_then(Value::as_str).unwrap_or_default().to_string();
            let payload = spec.get("payload").and_then(Value::as_str).unwrap_or_default().to_string();
            let qos = spec.get("qos").and_then(Value::as_u64).unwrap_or(0);
            let retain = spec.get("retain").and_then(Value::as_bool).unwrap_or(false);
            let connect = json!({ "op": "connect", "sessionId": "mqtt-main", "spec": {
                "host": spec.get("host").cloned().unwrap_or(json!("")),
                "port": spec.get("port").cloned().unwrap_or(json!(1883)),
                "useTls": spec.get("useTls").cloned().unwrap_or(json!(false)),
                "clientId": spec.get("clientId").cloned().unwrap_or(Value::Null),
                "username": spec.get("username").cloned().unwrap_or(Value::Null),
                "password": spec.get("password").cloned().unwrap_or(Value::Null),
                "version": spec.get("version").cloned().unwrap_or(json!("3.1.1")),
                "verifyTls": spec.get("verifyTls").cloned().unwrap_or(json!(true)),
            }});
            run_protocol(state, "mqtt", &connect).await;
            if state.protocol_result.as_ref().and_then(|r| r.get("ok")).and_then(Value::as_bool) == Some(true) && !topic.is_empty() {
                let op = if payload.is_empty() {
                    json!({ "op": "subscribe", "sessionId": "mqtt-main", "topic": topic, "qos": qos })
                } else {
                    json!({ "op": "publish", "sessionId": "mqtt-main", "topic": topic, "payload": payload, "qos": qos, "retain": retain })
                };
                run_protocol(state, "mqtt", &op).await;
            }
        }
        "grpc" => {
            state.is_sending = false;
            let grpc = draft.get("grpc").cloned().unwrap_or_else(|| json!({}));
            let message = grpc.get("message").cloned().unwrap_or_else(|| json!("{}"));
            let message_json = match message {
                Value::String(text) => text,
                other => serde_json::to_string(&other).unwrap_or_else(|_| "{}".into()),
            };
            let payload = json!({
                "descriptorId": grpc.get("descriptorId").cloned().unwrap_or(json!("")),
                "address": grpc.get("address").cloned().unwrap_or(json!("")),
                "service": grpc.get("service").cloned().unwrap_or(json!("")),
                "method": grpc.get("method").cloned().unwrap_or(json!("")),
                "messageJson": message_json,
                "headers": grpc.get("headers").cloned().unwrap_or_else(|| json!({})),
                "timeoutMs": grpc.get("timeoutMs").cloned().unwrap_or(json!(60000)),
                "verifyTls": grpc.get("verifyTls").cloned().unwrap_or(json!(true)),
                "caPem": grpc.get("caPem").cloned().unwrap_or(Value::Null),
            });
            run_protocol(state, "grpc-invoke", &payload).await;
        }
        _ => {
            let response = send_http_draft_inner(state, draft.clone(), None, true).await;
            let status = response.get("status").and_then(Value::as_u64).unwrap_or(0);
            let bytes = response.get("size").and_then(Value::as_u64).unwrap_or(0);
            push_log(state, format!("响应 {status} · {} B", bytes));
            let subject = draft.get("id").and_then(Value::as_str).map(str::to_string);
            let expected = None;
            record_history(state, "api", subject.as_deref(), &name, &method, &url, Some(&response), expected);
            if let Some(code) = response.get("errorCode").and_then(Value::as_str) {
                let message = response.get("errorMessage").and_then(Value::as_str).unwrap_or("请求失败");
                toast(state, "warn", format!("{code}: {message}"));
            } else if status != 0 {
                toast(state, if response.get("ok").and_then(Value::as_bool).unwrap_or(false) { "ok" } else { "warn" }, format!("{method} {} -> {status}", crate::redact::redact_free_text(&url)));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Protocol operations (shared by protocol dock, protocol bar and dialogs)
// ---------------------------------------------------------------------------

fn parse_kv_lines(text: &str) -> serde_json::Map<String, Value> {
    let mut map = serde_json::Map::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let eq = trimmed.find('=');
        let colon = trimmed.find(':');
        let split_at = match (eq, colon) {
            (Some(eq), Some(colon)) => eq.min(colon),
            (Some(eq), None) => eq,
            (None, Some(colon)) => colon,
            (None, None) => continue,
        };
        let key = trimmed[..split_at].trim();
        let value = trimmed[split_at + 1..].trim();
        if key.is_empty() {
            continue;
        }
        map.insert(key.to_string(), json!(value));
    }
    map
}

fn mcp_string_map(value: Option<&Value>) -> Value {
    match value {
        Some(Value::Object(map)) => {
            let mut out = serde_json::Map::new();
            for (key, raw) in map {
                if let Some(text) = raw.as_str() {
                    out.insert(key.clone(), json!(text));
                }
            }
            Value::Object(out)
        }
        Some(Value::String(text)) => Value::Object(parse_kv_lines(text)),
        _ => json!({}),
    }
}

fn mcp_args_array(value: Option<&Value>) -> Vec<Value> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .map(|item| json!(item))
            .collect(),
        Some(Value::String(text)) => text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(|line| json!(line))
            .collect(),
        _ => Vec::new(),
    }
}

/// Build an MCP config object from flat UI fields (Web `fromForm` shape).
fn mcp_config_from_fields(payload: &Value) -> Value {
    let transport = payload
        .get("transport")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| {
            if payload.get("url").and_then(Value::as_str).is_some_and(|url| !url.trim().is_empty()) {
                "http".to_string()
            } else {
                "stdio".to_string()
            }
        });
    json!({
        "name": payload.get("name").and_then(Value::as_str).unwrap_or_default().trim(),
        "transport": transport,
        "command": payload.get("command").and_then(Value::as_str).unwrap_or_default().trim(),
        "args": mcp_args_array(payload.get("args")),
        "env": mcp_string_map(payload.get("env")),
        "url": payload.get("url").and_then(Value::as_str).unwrap_or_default().trim(),
        "headers": mcp_string_map(payload.get("headers")),
    })
}

/// Resolve an MCP config for `mcp-connect`: explicit `config`, flat fields, or
/// the saved server under `name`.
fn mcp_config_for_connect(state: &WorkspaceSnapshot, payload: &Value) -> Result<Value, String> {
    if let Some(config) = payload.get("config").filter(|value| value.is_object()) {
        return Ok(config.clone());
    }
    let has_fields = ["transport", "command", "args", "env", "url", "headers"]
        .iter()
        .any(|key| payload.get(key).is_some());
    if has_fields {
        return Ok(mcp_config_from_fields(payload));
    }
    let name = payload.get("name").and_then(Value::as_str).unwrap_or_default().trim();
    if name.is_empty() {
        return Err("MCP 服务器名称不能为空".into());
    }
    state
        .snapshot
        .get("mcpServers")
        .and_then(Value::as_array)
        .and_then(|servers| {
            servers.iter().find(|server| {
                server.get("name").and_then(Value::as_str).map(str::trim) == Some(name)
            })
        })
        .cloned()
        .ok_or_else(|| format!("MCP 服务器 {name} 未保存，请先填写并保存配置"))
}

fn mcp_connect_name(payload: &Value) -> String {
    payload
        .get("config")
        .and_then(|config| config.get("name"))
        .or_else(|| payload.get("name"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// Save a validated MCP server config. With `conflict` (Web `upsertMcpServer`
/// semantics) a name owned by another record fails instead of overwriting.
fn upsert_mcp_server(
    state: &mut WorkspaceSnapshot,
    config: &Value,
    editing: Option<&str>,
    conflict: bool,
) -> Result<(), String> {
    let name = config.get("name").and_then(Value::as_str).unwrap_or_default().trim().to_string();
    if name.is_empty() {
        return Err("MCP 服务器名称不能为空".into());
    }
    if !state.snapshot.is_object() {
        state.snapshot = json!({});
    }
    let Some(root) = state.snapshot.as_object_mut() else { return Err("工作区快照格式错误".into()) };
    let servers_val = root.entry("mcpServers").or_insert_with(|| json!([]));
    if !servers_val.is_array() {
        *servers_val = json!([]);
    }
    let Some(servers) = servers_val.as_array_mut() else { return Ok(()) };
    let old_name = editing.unwrap_or_default().trim();
    if conflict {
        let old_index = if old_name.is_empty() {
            None
        } else {
            servers.iter().position(|server| server.get("name").and_then(Value::as_str) == Some(old_name))
        };
        let taken = servers.iter().enumerate().any(|(index, server)| {
            Some(index) != old_index
                && server.get("name").and_then(Value::as_str).map(str::trim) == Some(name.as_str())
        });
        if taken {
            return Err(format!("已存在同名 MCP 服务器：{name}"));
        }
        if let Some(index) = old_index {
            servers[index] = config.clone();
        } else {
            servers.push(config.clone());
        }
        return Ok(());
    }
    if let Some(index) = servers
        .iter()
        .position(|server| server.get("name").and_then(Value::as_str).map(str::trim) == Some(name.as_str()))
    {
        servers[index] = config.clone();
    } else {
        servers.push(config.clone());
    }
    Ok(())
}

fn apply_protocol_success(state: &mut WorkspaceSnapshot, kind: &str, payload: &Value, value: &Value) {
    match kind {
        "grpc-compile" | "grpc-reflect" => {
            state.grpc_schema = Some(value.clone());
        }
        "grpc-stream-start" => {
            let session_id = value
                .get("sessionId")
                .and_then(Value::as_str)
                .or_else(|| payload.get("sessionId").and_then(Value::as_str))
                .unwrap_or("grpc-stream");
            state.grpc_stream = Some(json!({
                "sessionId": session_id, "status": "starting", "messages": [],
            }));
        }
        "grpc-stream-close" => {
            if let Some(stream) = state.grpc_stream.as_mut().and_then(Value::as_object_mut) {
                stream.insert("halfClosed".into(), json!(true));
            }
        }
        "grpc-stream-cancel" => {
            if let Some(stream) = state.grpc_stream.as_mut().and_then(Value::as_object_mut) {
                stream.insert("status".into(), json!("closed"));
                stream.insert("canceled".into(), json!(true));
            }
        }
        "mcp-connect" => {
            let name = mcp_connect_name(payload);
            if !name.is_empty() {
                state.mcp_catalog.insert(name, value.clone());
            }
        }
        "mcp-disconnect" | "mcp-delete" => {
            let name = payload.get("name").and_then(Value::as_str).unwrap_or_default().trim();
            state.mcp_catalog.remove(name);
        }
        _ => {}
    }
}

fn apply_protocol_failure(state: &mut WorkspaceSnapshot, kind: &str, payload: &Value, error: &str) {
    if kind == "grpc-stream-start" {
        let session_id = payload.get("sessionId").and_then(Value::as_str).unwrap_or("grpc-stream");
        state.grpc_stream = Some(json!({
            "sessionId": session_id, "status": "error", "error": error, "messages": [],
        }));
    } else if matches!(kind, "grpc-stream-send" | "grpc-stream-close" | "grpc-stream-cancel")
        && let Some(stream) = state.grpc_stream.as_mut().and_then(Value::as_object_mut)
    {
        stream.insert("error".into(), json!(error));
    }
}

fn mcp_save_flow(state: &mut WorkspaceSnapshot, payload: &Value) -> Result<Value, String> {
    let raw = if payload.get("config").is_some_and(Value::is_object) {
        payload.get("config").cloned().unwrap_or(Value::Null)
    } else {
        mcp_config_from_fields(payload)
    };
    let normalized = crate::engine::normalize_mcp_server(&raw)?;
    let editing = payload.get("editing").and_then(Value::as_str).unwrap_or_default();
    upsert_mcp_server(state, &normalized, Some(editing), true)?;
    let name = normalized.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
    state.modal_fields.remove("mcp.editing");
    state.modal_fields.insert("mcp.name".into(), name);
    state.modal_fields.insert("mcp.transport".into(), normalized.get("transport").and_then(Value::as_str).unwrap_or("stdio").to_string());
    state.modal_fields.insert("mcp.command".into(), normalized.get("command").and_then(Value::as_str).unwrap_or_default().to_string());
    state.modal_fields.insert("mcp.url".into(), normalized.get("url").and_then(Value::as_str).unwrap_or_default().to_string());
    Ok(json!({ "ok": true, "saved": true, "config": normalized }))
}

async fn mcp_delete_flow(state: &mut WorkspaceSnapshot, payload: &Value) -> Result<Value, String> {
    let name = payload.get("name").and_then(Value::as_str).unwrap_or_default().trim().to_string();
    if name.is_empty() {
        return Err("MCP 服务器名称不能为空".into());
    }
    if let Some(servers) = state.snapshot.get_mut("mcpServers").and_then(Value::as_array_mut) {
        servers.retain(|server| server.get("name").and_then(Value::as_str).map(str::trim) != Some(name.as_str()));
    }
    let was_connected = state.mcp_catalog.contains_key(&name);
    if was_connected {
        let _ = crate::engine::mcp_disconnect(&name).await;
    }
    state.mcp_catalog.remove(&name);
    Ok(json!({ "ok": true, "deleted": true, "name": name }))
}

async fn mcp_connect_flow(state: &mut WorkspaceSnapshot, payload: &Value) -> Result<Value, String> {
    let raw = mcp_config_for_connect(state, payload)?;
    let normalized = crate::engine::normalize_mcp_server(&raw)?;
    let connected = crate::engine::mcp_connect(&normalized)
        .await
        .map_err(|error| crate::engine::sanitize_message(&error))?;
    upsert_mcp_server(state, &normalized, None, false)?;
    let name = normalized.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
    if payload.get("save").and_then(Value::as_bool) == Some(true) {
        state.modal_fields.remove("mcp.editing");
        state.modal_fields.insert("mcp.name".into(), name.clone());
        state.modal_fields.insert("mcp.callServer".into(), name.clone());
        state.modal_fields.insert("mcp.expanded".into(), name);
    }
    Ok(connected)
}

async fn run_protocol(state: &mut WorkspaceSnapshot, kind: &str, payload: &Value) {
    if kind == "clear-result" {
        state.protocol_result = None;
        return;
    }
    let result: Result<Value, String> = match kind {
        "ws-connect" => crate::engine::ws_connect(payload).await,
        "ws-send" => {
            let session = payload.get("sessionId").and_then(Value::as_str).unwrap_or("ws-main");
            let message = payload.get("message").and_then(Value::as_str).unwrap_or_default();
            crate::engine::ws_send(session, message).await
        }
        "ws-close" => {
            let session = payload.get("sessionId").and_then(Value::as_str).unwrap_or("ws-main");
            crate::engine::ws_close(session).await
        }
        "mqtt" | "mqtt-connect" | "mqtt-subscribe" | "mqtt-publish" | "mqtt-unsubscribe" | "mqtt-disconnect" => {
            let mut normalized = payload.clone();
            let op = match kind {
                "mqtt-connect" => Some("connect"),
                "mqtt-subscribe" => Some("subscribe"),
                "mqtt-publish" => Some("publish"),
                "mqtt-unsubscribe" => Some("unsubscribe"),
                "mqtt-disconnect" => Some("disconnect"),
                _ => None,
            };
            if let Some(op) = op
                && let Some(obj) = normalized.as_object_mut() {
                    obj.insert("op".into(), json!(op));
                }
            crate::engine::mqtt_op(&normalized).await
        }
        "cookie-list" => Ok(crate::engine::cookie_list()),
        "cookie-set" => crate::engine::cookie_set(payload),
        "cookie-remove" => crate::engine::cookie_remove(payload),
        "cookie-clear" => {
            crate::engine::cookie_clear();
            Ok(json!({ "ok": true, "cleared": true }))
        }
        "tcp" => crate::engine::tcp_debug(payload).await.map_err(|error| crate::engine::sanitize_message(&error)),
        "grpc-compile" => crate::engine::grpc_compile(payload).await.map_err(|error| crate::engine::sanitize_message(&error)),
        "grpc-reflect" => crate::engine::grpc_reflect(payload).await.map_err(|error| crate::engine::sanitize_message(&error)),
        "grpc-invoke" => crate::engine::grpc_invoke(payload).await.map_err(|error| crate::engine::sanitize_message(&error)),
        "grpc-stream-start" => crate::engine::grpc_stream_start(payload).await.map_err(|error| crate::engine::sanitize_message(&error)),
        "grpc-stream-send" => crate::engine::grpc_stream_send(payload).await.map_err(|error| crate::engine::sanitize_message(&error)),
        "grpc-stream-close" => {
            let session = payload.get("sessionId").and_then(Value::as_str).unwrap_or("grpc-stream");
            crate::engine::grpc_stream_close(session).await.map_err(|error| crate::engine::sanitize_message(&error))
        }
        "grpc-stream-cancel" => {
            let session = payload.get("sessionId").and_then(Value::as_str).unwrap_or("grpc-stream");
            crate::engine::grpc_stream_cancel(session).await.map_err(|error| crate::engine::sanitize_message(&error))
        }
        "mcp-save" => mcp_save_flow(state, payload),
        "mcp-form-cancel" => {
            state.modal_fields.remove("mcp.editing");
            Ok(json!({ "ok": true }))
        }
        "mcp-delete" => mcp_delete_flow(state, payload).await,
        "mcp-connect" => mcp_connect_flow(state, payload).await,
        "mcp-call" => {
            let name = payload.get("name").and_then(Value::as_str).unwrap_or_default();
            let tool = payload.get("tool").and_then(Value::as_str).unwrap_or_default();
            let args = match payload.get("argumentsText").and_then(Value::as_str) {
                Some(text) => serde_json::from_str::<Value>(text)
                    .map_err(|error| format!("MCP 工具参数不是合法 JSON: {error}")),
                None => Ok(payload.get("arguments").cloned().unwrap_or_else(|| json!({}))),
            };
            match args {
                Ok(args) => crate::engine::mcp_call(name, tool, args)
                    .await
                    .map_err(|error| crate::engine::sanitize_message(&error)),
                Err(error) => Err(error),
            }
        }
        "mcp-disconnect" => {
            let name = payload.get("name").and_then(Value::as_str).unwrap_or_default();
            Ok(json!({ "ok": crate::engine::mcp_disconnect(name).await }))
        }
        "soap-send" => {
            let draft = payload.get("draft").cloned().unwrap_or_else(|| state.draft.clone());
            let effective = apply_global_headers_to_draft(state, &draft);
            let base_settings = state.snapshot.get("settings").cloned().unwrap_or_else(|| json!({}));
            let settings = request_settings(&effective, &base_settings);
            let variables = env_variables(state);
            let mut response = crate::engine::send_draft_cancellable_with_variables(&effective, &settings, &variables).await;
            if response.get("errorCode").and_then(Value::as_str) == Some("invalid_input") {
                let message = response.get("errorMessage").and_then(Value::as_str).unwrap_or("请求参数校验失败");
                state.error = Some(format!("无法发送: {message}"));
            }
            truncate_body(&mut response);
            attach_assertions(&mut response, &draft, None);
            let method = "POST";
            let url = draft.get("url").and_then(Value::as_str).unwrap_or_default();
            log_response(state, method, url, &response);
            state.response = Some(response.clone());
            record_history(state, "api", None, "SOAP", method, url, Some(&response), None);
            Ok(response)
        }
        other => Err(format!("未知协议操作: {other}")),
    };
    match &result {
        Ok(value) => {
            apply_protocol_success(state, kind, payload, value);
            state.protocol_result = Some(json!({ "ok": true, "kind": kind, "result": value }));
            push_console_log(state, "info", "ws", format!("协议操作成功: {kind}"));
        }
        Err(error) => {
            apply_protocol_failure(state, kind, payload, error);
            state.protocol_result = Some(json!({ "ok": false, "kind": kind, "error": error }));
            push_console_log(state, "error", "ws", format!("协议操作失败: {kind} — {error}"));
            state.error = Some(crate::redact::redact_free_text(&format!("协议操作失败: {kind} — {error}")));
            toast(state, "warn", format!("{kind} 失败"));
        }
    }
    drain_events(state);
}

fn fold_grpc_event(state: &mut WorkspaceSnapshot, event: &Value) {
    let kind = event.get("kind").and_then(Value::as_str).unwrap_or_default();
    let mut stream = state
        .grpc_stream
        .clone()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({ "messages": [] }));
    let Some(obj) = stream.as_object_mut() else { return };
    match kind {
        "open" => {
            for key in ["sessionId", "methodPath"] {
                if let Some(value) = event.get(key) {
                    obj.insert(key.into(), value.clone());
                }
            }
            obj.insert("clientStreaming".into(), event.get("clientStreaming").cloned().unwrap_or(json!(false)));
            obj.insert("serverStreaming".into(), event.get("serverStreaming").cloned().unwrap_or(json!(false)));
            obj.insert("status".into(), json!("open"));
            if let Some(at) = event.get("atMs") {
                obj.insert("openedAtMs".into(), at.clone());
            }
        }
        "message" => {
            let messages = obj.entry("messages").or_insert_with(|| json!([]));
            if !messages.is_array() {
                *messages = json!([]);
            }
            if let Some(list) = messages.as_array_mut() {
                list.push(json!({
                    "direction": event.get("direction").cloned().unwrap_or(json!("in")),
                    "json": event.get("json").cloned().unwrap_or(Value::Null),
                    "atMs": event.get("atMs").cloned().unwrap_or(json!(0)),
                }));
                if list.len() > 200 {
                    let drop_count = list.len() - 200;
                    list.drain(..drop_count);
                }
            }
        }
        "done" => {
            obj.insert("status".into(), json!("closed"));
            obj.insert("statusCode".into(), event.get("status").cloned().unwrap_or(json!(0)));
            obj.insert("message".into(), event.get("message").cloned().unwrap_or(json!("")));
            if let Some(at) = event.get("atMs") {
                obj.insert("closedAtMs".into(), at.clone());
            }
        }
        "error" => {
            obj.insert("status".into(), json!("error"));
            obj.insert("code".into(), event.get("code").cloned().unwrap_or(json!("")));
            obj.insert("error".into(), event.get("message").cloned().unwrap_or(json!("")));
        }
        _ => {}
    }
    state.grpc_stream = Some(stream);
}

fn drain_events(state: &mut WorkspaceSnapshot) {
    let mut events = crate::engine::drain_protocol_events();
    let grpc_events = crate::engine::drain_grpc_events();
    for event in &grpc_events {
        fold_grpc_event(state, event);
    }
    events.extend(grpc_events);
    if events.is_empty() {
        return;
    }
    state.protocol_events.extend(events);
    if state.protocol_events.len() > MAX_PROTOCOL_EVENTS {
        let drop_count = state.protocol_events.len() - MAX_PROTOCOL_EVENTS;
        state.protocol_events.drain(..drop_count);
    }
}

// ---------------------------------------------------------------------------
// Case / scenario / suite execution
// ---------------------------------------------------------------------------

async fn run_case(state: &mut WorkspaceSnapshot, case_id: &str) -> Option<Value> {
    let case = state
        .snapshot
        .get("cases")
        .and_then(Value::as_array)
        .and_then(|cases| cases.iter().find(|item| item.get("id").and_then(Value::as_str) == Some(case_id)))
        .cloned()?;
    let request = case.get("request").cloned().unwrap_or_else(|| default_draft("", "", "GET"));
    let expected = case.get("expectedStatus").and_then(Value::as_u64).map(|value| value as u16);
    let response = send_http_draft(state, request.clone(), expected).await;
    let status = response.get("status").and_then(Value::as_u64).unwrap_or(0) as u16;
    let ok = response.get("ok").and_then(Value::as_bool).unwrap_or(false);
    let time_ms = response.get("timeMs").and_then(Value::as_u64).unwrap_or(0);
    let tests = response.get("tests").and_then(Value::as_array).cloned().unwrap_or_default();
    let passed = tests.iter().filter(|test| test.get("ok").and_then(Value::as_bool).unwrap_or(false)).count() as u64;
    let failed = tests.len() as u64 - passed;
    let error = response.get("errorMessage").and_then(Value::as_str).unwrap_or_default().to_string();
    let result = json!({
        "at": now_ms(),
        "status": if status == 0 { Value::Null } else { json!(status) },
        "ok": ok && failed == 0,
        "timeMs": time_ms,
        "passed": passed,
        "failed": failed,
        "error": if error.is_empty() { Value::Null } else { json!(error) },
    });
    if let Some(cases) = state.snapshot.get_mut("cases").and_then(Value::as_array_mut)
        && let Some(target) = cases.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(case_id)) {
            target["lastRun"] = result.clone();
            let history = field_mut(target, "runHistory", || json!([]));
            if let Some(list) = history.as_array_mut() {
                list.insert(0, result.clone());
                list.truncate(20);
            }
            target["updatedAt"] = json!(now_ms());
        }
    let name = case.get("name").and_then(Value::as_str).unwrap_or("用例");
    let method = request.get("method").and_then(Value::as_str).unwrap_or("GET");
    let url = request.get("url").and_then(Value::as_str).unwrap_or_default();
    record_history(state, "case", Some(case_id), name, method, url, Some(&response), Some(json!({
        "subjectName": name,
        "summary": result,
    })));
    Some(result)
}

fn extract_value(response: &Value, source: &str, path: &str) -> Result<String, String> {
    match source {
        "status" => Ok(response.get("status").and_then(Value::as_u64).unwrap_or(0).to_string()),
        "header" => {
            let wanted = path.trim();
            response.get("headers").and_then(Value::as_array).and_then(|headers| {
                headers.iter().find_map(|header| {
                    let name = header.get("name").and_then(Value::as_str).unwrap_or_default();
                    name.trim().eq_ignore_ascii_case(wanted)
                        .then(|| header.get("value").and_then(Value::as_str).unwrap_or_default().to_string())
                })
            }).ok_or_else(|| format!("找不到 header:{path}"))
        }
        "json" => {
            let body = response.get("body").and_then(Value::as_str).unwrap_or_default();
            let parsed: Value = serde_json::from_str(body).map_err(|_| "响应体不是合法 JSON".to_string())?;
            let value = json_path_get(&parsed, path)
                .filter(|value| !value.is_null())
                .ok_or_else(|| format!("找不到 json:{path}"))?;
            Ok(match value {
                Value::String(text) => text,
                other => other.to_string(),
            })
        }
        other => Err(format!("未知提取来源 {other}")),
    }
}

fn scenario_vars_with(
    base: &BTreeMap<String, String>,
    scenario: &BTreeMap<String, String>,
    bindings: Option<&BTreeMap<String, String>>,
) -> BTreeMap<String, String> {
    let mut vars = base.clone();
    vars.extend(scenario.iter().map(|(key, value)| (key.clone(), value.clone())));
    if let Some(bindings) = bindings {
        vars.extend(bindings.iter().map(|(key, value)| (key.clone(), value.clone())));
    }
    vars
}

fn empty_step_result(step: &Value) -> Value {
    json!({
        "stepId": step.get("id").and_then(Value::as_str).unwrap_or_default(),
        "name": step.get("name").and_then(Value::as_str).unwrap_or("步骤"),
        "status": Value::Null,
        "ok": true,
        "skipped": false,
        "timeMs": 0,
        "passed": 0,
        "failed": 0,
        "extracted": {},
    })
}

fn skipped_step_result(step: &Value, ok: bool, note: &str) -> Value {
    let mut result = empty_step_result(step);
    result["ok"] = json!(ok);
    result["skipped"] = json!(true);
    result["skipReason"] = json!(note);
    result["note"] = json!(note);
    result
}

fn looping_repeat(step: &Value) -> bool {
    let Some(repeat) = step.get("repeat").filter(|value| value.is_object()) else {
        return false;
    };
    let over = repeat.get("over").and_then(Value::as_str).unwrap_or_default().trim();
    let count = repeat.get("count").and_then(Value::as_u64).unwrap_or(1);
    !over.is_empty() || count > 1
}

fn resolve_db_url(state: &WorkspaceSnapshot, config: &Value) -> String {
    let direct = config.get("url").and_then(Value::as_str).unwrap_or_default();
    if let Some(connection_id) = config.get("connectionId").and_then(Value::as_str).filter(|id| !id.trim().is_empty())
        && let Some(url) = state.snapshot.get("dbConnections").and_then(Value::as_array).and_then(|list| {
            list.iter().find(|item| item.get("id").and_then(Value::as_str) == Some(connection_id))
                .and_then(|item| item.get("url")).and_then(Value::as_str)
        }) {
            return url.to_string();
        }
    direct.to_string()
}

async fn run_scenario_iteration(
    state: &mut WorkspaceSnapshot,
    step: &Value,
    base_vars: &BTreeMap<String, String>,
    scenario_vars: &BTreeMap<String, String>,
    bindings: Option<&BTreeMap<String, String>>,
) -> Value {
    let vars = scenario_vars_with(base_vars, scenario_vars, bindings);
    let source = step.get("source").cloned().unwrap_or_else(|| json!({ "kind": "inline", "request": {} }));
    let source_kind = source.get("kind").and_then(Value::as_str).unwrap_or("inline");
    if source_kind == "wait" {
        let ms = source.get("ms").and_then(Value::as_u64).unwrap_or(0).min(60_000);
        if ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
        }
        let mut result = empty_step_result(step);
        result["timeMs"] = json!(ms);
        result["note"] = json!(format!("等待 {ms}ms"));
        return result;
    }
    if source_kind == "db" {
        let config = source.get("db").cloned().unwrap_or_else(|| json!({}));
        let started = std::time::Instant::now();
        let url = substitute_variables(&resolve_db_url(state, &config), &vars);
        let sql = substitute_variables(config.get("sql").and_then(Value::as_str).unwrap_or_default(), &vars);
        let mode = if config.get("mode").and_then(Value::as_str) == Some("execute") { "execute" } else { "query" };
        let mut spec = json!({ "url": url, "sql": sql, "mode": mode });
        if let Some(max_rows) = config.get("maxRows").and_then(Value::as_u64) {
            spec["maxRows"] = json!(max_rows);
        }
        let query = crate::engine::db_query(&spec).await;
        let elapsed = query.as_ref().ok()
            .and_then(|value| value.get("elapsedMs")).and_then(Value::as_u64)
            .unwrap_or_else(|| started.elapsed().as_millis() as u64);
        let failure = query.as_ref().err().cloned();
        let evaluation = evaluate_db_step(&config, query.as_ref().ok(), failure.as_deref());
        let extracted = evaluation.extracted.iter()
            .map(|(key, value)| (key.clone(), Value::String(value.clone())))
            .collect::<serde_json::Map<String, Value>>();
        let mut result = empty_step_result(step);
        result["ok"] = json!(evaluation.failed == 0 && evaluation.error.is_none());
        result["timeMs"] = json!(elapsed);
        result["passed"] = json!(evaluation.passed);
        result["failed"] = json!(evaluation.failed);
        result["extracted"] = Value::Object(extracted);
        if let Some(error) = evaluation.error {
            result["error"] = json!(error);
        }
        return result;
    }
    let request = if source_kind == "case" {
        let case_id = source.get("caseId").and_then(Value::as_str).unwrap_or_default();
        state.snapshot.get("cases").and_then(Value::as_array)
            .and_then(|cases| cases.iter().find(|item| item.get("id").and_then(Value::as_str) == Some(case_id)))
            .and_then(|case| case.get("request")).cloned()
    } else {
        source.get("request").cloned()
    };
    let Some(mut draft) = request else {
        let mut result = empty_step_result(step);
        result["ok"] = json!(false);
        result["failed"] = json!(1);
        result["error"] = json!("找不到步骤引用的用例（可能已被删除）");
        return result;
    };
    draft["variables"] = json!(vars);
    let response = send_http_draft(state, draft, None).await;
    let tests = response.get("tests").and_then(Value::as_array).cloned().unwrap_or_default();
    let script_failed = tests.iter().filter(|test| !test.get("ok").and_then(Value::as_bool).unwrap_or(false)).count() as u64;
    let passed = tests.len() as u64 - script_failed;
    let mut extracted = serde_json::Map::new();
    let mut extract_error = None;
    for extract in step.get("extracts").and_then(Value::as_array).into_iter().flatten() {
        let var = extract.get("varName").and_then(Value::as_str).unwrap_or_default().trim();
        if var.is_empty() {
            continue;
        }
        let extract_source = extract.get("source").and_then(Value::as_str).unwrap_or("json");
        let path = extract.get("path").and_then(Value::as_str).unwrap_or_default();
        match extract_value(&response, extract_source, path) {
            Ok(value) => {
                extracted.insert(var.to_string(), Value::String(value));
            }
            Err(detail) => {
                extract_error = Some(format!("提取「{var}」失败：{detail}"));
                break;
            }
        }
    }
    let transport_error = response.get("errorMessage").and_then(Value::as_str)
        .filter(|message| !message.is_empty()).map(str::to_string);
    let error = transport_error.or(extract_error);
    let status = response.get("status").and_then(Value::as_u64).unwrap_or(0);
    let time_ms = response.get("timeMs").and_then(Value::as_u64).unwrap_or(0);
    let body_text = response.get("body").and_then(Value::as_str).unwrap_or_default();
    let body_chars = body_text.chars().count();
    let body: String = body_text.chars().take(16_384).collect();
    let response_ok = response.get("ok").and_then(Value::as_bool).unwrap_or(false);
    let mut result = empty_step_result(step);
    result["status"] = if status == 0 { Value::Null } else { json!(status) };
    result["ok"] = json!(response_ok && script_failed == 0 && error.is_none());
    result["timeMs"] = json!(time_ms);
    result["passed"] = json!(passed);
    result["failed"] = json!(script_failed + u64::from(error.is_some()));
    if let Some(error) = error {
        result["error"] = json!(error);
    }
    result["extracted"] = Value::Object(extracted);
    if !body.is_empty() {
        result["body"] = json!(body);
        if body_chars > 16_384 {
            result["bodyTruncated"] = json!(true);
        }
    }
    result["method"] = response.get("method").cloned().unwrap_or(Value::Null);
    result["url"] = safe_url(response.get("url").and_then(Value::as_str).unwrap_or_default());
    result
}

async fn run_scenario_round(
    state: &mut WorkspaceSnapshot,
    steps: &[Value],
    base_vars: &BTreeMap<String, String>,
    dataset_row: &BTreeMap<String, String>,
) -> (Vec<Value>, BTreeMap<String, String>) {
    let mut base = base_vars.clone();
    base.extend(dataset_row.iter().map(|(key, value)| (key.clone(), value.clone())));
    let mut scenario_vars = dataset_row.clone();
    let mut results = Vec::new();
    let mut stop_chain = false;
    for step in steps {
        if !step.get("enabled").and_then(Value::as_bool).unwrap_or(true) {
            results.push(skipped_step_result(step, false, "步骤已停用"));
            continue;
        }
        if stop_chain {
            break;
        }
        let condition = scenario_vars_with(&base, &scenario_vars, None);
        if let Some(condition_config) = step.get("condition").filter(|value| value.is_object()) {
            let (met, actual) = evaluate_step_condition(Some(condition_config), &condition);
            if !met {
                let var = condition_config.get("varName").and_then(Value::as_str).unwrap_or_default();
                let op = condition_config.get("op").and_then(Value::as_str).unwrap_or("eq");
                let expected = condition_config.get("value").and_then(Value::as_str).unwrap_or_default();
                let actual_text = actual.unwrap_or_else(|| "未定义".to_string());
                let note = format!("条件未满足：{{{{{var}}}}} {op} {expected}（实际 {actual_text}），已跳过");
                results.push(skipped_step_result(step, true, &note));
                continue;
            }
        }
        let source_kind = step.get("source").and_then(|source| source.get("kind")).and_then(Value::as_str).unwrap_or("inline");
        if source_kind == "wait" {
            let result = run_scenario_iteration(state, step, &base, &scenario_vars, None).await;
            results.push(result);
            continue;
        }
        let iterations = match compute_repeat_iterations(step.get("repeat"), &condition) {
            Ok(iterations) => iterations,
            Err(error) => {
                let mut result = empty_step_result(step);
                result["ok"] = json!(false);
                result["failed"] = json!(1);
                result["error"] = json!(error);
                results.push(result);
                if !step.get("continueOnFailure").and_then(Value::as_bool).unwrap_or(false) {
                    stop_chain = true;
                }
                continue;
            }
        };
        let looping = looping_repeat(step);
        let mut aggregated = empty_step_result(step);
        if looping {
            aggregated["note"] = json!(format!("循环执行 {} 次", iterations.len()));
        }
        let continue_on_failure = step.get("continueOnFailure").and_then(Value::as_bool).unwrap_or(false);
        for iteration in &iterations {
            let outcome = run_scenario_iteration(state, step, &base, &scenario_vars, Some(&iteration.bindings)).await;
            if let Some(extracted) = outcome.get("extracted").and_then(Value::as_object) {
                for (key, value) in extracted {
                    if let Some(text) = value.as_str() {
                        scenario_vars.insert(key.clone(), text.to_string());
                    }
                }
                if let Some(target) = aggregated.get_mut("extracted").and_then(Value::as_object_mut) {
                    for (key, value) in extracted {
                        target.insert(key.clone(), value.clone());
                    }
                }
            }
            if let Some(status) = outcome.get("status").filter(|value| !value.is_null()) {
                aggregated["status"] = status.clone();
            }
            if let Some(body) = outcome.get("body") {
                aggregated["body"] = body.clone();
            }
            if let Some(truncated) = outcome.get("bodyTruncated") {
                aggregated["bodyTruncated"] = truncated.clone();
            }
            if let Some(method) = outcome.get("method").filter(|value| !value.is_null()) {
                aggregated["method"] = method.clone();
            }
            if let Some(url) = outcome.get("url").filter(|value| !value.is_null()) {
                aggregated["url"] = url.clone();
            }
            let add = |target: &mut Value, key: &str, source: &Value| {
                let total = target.get(key).and_then(Value::as_u64).unwrap_or(0)
                    + source.get(key).and_then(Value::as_u64).unwrap_or(0);
                target[key] = json!(total);
            };
            add(&mut aggregated, "timeMs", &outcome);
            add(&mut aggregated, "passed", &outcome);
            add(&mut aggregated, "failed", &outcome);
            if let Some(error) = outcome.get("error").and_then(Value::as_str)
                && aggregated.get("error").is_none_or(Value::is_null) {
                    let message = if iteration.label.is_empty() { error.to_string() } else { format!("[{}] {error}", iteration.label) };
                    aggregated["error"] = json!(message);
                }
            let ok = outcome.get("ok").and_then(Value::as_bool).unwrap_or(false);
            if !ok {
                aggregated["ok"] = json!(false);
                if !continue_on_failure {
                    stop_chain = true;
                    break;
                }
            }
        }
        results.push(aggregated);
    }
    (results, scenario_vars)
}

async fn run_scenario(state: &mut WorkspaceSnapshot, scenario_id: &str) -> Option<Value> {
    let scenario = state
        .snapshot
        .get("scenarios")
        .and_then(Value::as_array)
        .and_then(|list| list.iter().find(|item| item.get("id").and_then(Value::as_str) == Some(scenario_id)))
        .cloned()?;
    let steps = scenario.get("steps").and_then(Value::as_array).cloned().unwrap_or_default();
    let base_vars = env_variables(state);
    let mut rounds: Vec<BTreeMap<String, String>> = scenario.get("dataSet").and_then(|data| data.get("rows"))
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter().take(MAX_DATASET_ROWS).map(|row| {
                row.as_object().map(|object| {
                    object.iter().map(|(key, value)| {
                        let text = match value {
                            Value::String(text) => text.clone(),
                            Value::Null => String::new(),
                            other => other.to_string(),
                        };
                        (key.clone(), text)
                    }).collect()
                }).unwrap_or_default()
            }).collect()
        })
        .unwrap_or_default();
    if rounds.is_empty() {
        rounds.push(BTreeMap::new());
    }
    let round_count = rounds.len();
    let started = std::time::Instant::now();
    let mut results = Vec::new();
    for (index, row) in rounds.iter().enumerate() {
        let (mut round_results, _) = run_scenario_round(state, &steps, &base_vars, row).await;
        if round_count > 1 {
            let label = format!("第 {}/{} 轮", index + 1, round_count);
            for result in &mut round_results {
                let note = result.get("note").and_then(Value::as_str).filter(|note| !note.is_empty()).map(str::to_string);
                result["note"] = json!(match note {
                    Some(note) => format!("{label} · {note}"),
                    None => label.clone(),
                });
            }
        }
        results.extend(round_results);
    }
    let total = steps.len() * round_count;
    let skipped_in_results = results.iter().filter(|item| item.get("skipped").and_then(Value::as_bool).unwrap_or(false)).count();
    let not_run = total.saturating_sub(results.len());
    let passed = results.iter().filter(|item| item.get("ok").and_then(Value::as_bool).unwrap_or(false)).count() as u64;
    let failed = results.iter().filter(|item| {
        !item.get("ok").and_then(Value::as_bool).unwrap_or(false)
            && !item.get("skipped").and_then(Value::as_bool).unwrap_or(false)
    }).count() as u64;
    let summary = json!({
        "at": now_ms(),
        "total": total,
        "passed": passed,
        "failed": failed,
        "skipped": (skipped_in_results + not_run) as u64,
        "timeMs": started.elapsed().as_millis() as u64,
        "steps": results,
    });
    if let Some(list) = state.snapshot.get_mut("scenarios").and_then(Value::as_array_mut)
        && let Some(target) = list.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(scenario_id)) {
            target["lastRun"] = summary.clone();
            let history = field_mut(target, "runHistory", || json!([]));
            if let Some(rows) = history.as_array_mut() {
                rows.insert(0, summary.clone());
                rows.truncate(10);
            }
            target["updatedAt"] = json!(now_ms());
        }
    let name = scenario.get("name").and_then(Value::as_str).unwrap_or("场景");
    record_history(state, "scenario", Some(scenario_id), name, "", "", None, Some(json!({
        "subjectName": name,
        "summary": summary,
        "steps": summary.get("steps").cloned().unwrap_or_else(|| json!([])),
    })));
    Some(summary)
}

fn safe_url(url: &str) -> Value {
    if url.is_empty() {
        Value::Null
    } else {
        Value::String(reqora_lib::logging::safe_target(url))
    }
}

// ---------------------------------------------------------------------------
// Workspace operations
// ---------------------------------------------------------------------------

fn apply_collection_op(state: &mut WorkspaceSnapshot, payload: &Value) {
    ensure_arrays(&mut state.snapshot);
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default();
    let str_at = |key: &str| payload.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    match op {
        "create-collection" => {
            let name = str_at("name");
            let name = if name.trim().is_empty() { format!("新集合 {}", state.generation) } else { name };
            let id = state.snapshot.get("collections").and_then(Value::as_array)
                .map(|rows| next_generated_id(rows, "col", state.generation))
                .unwrap_or_else(|| format!("col-{}", state.generation));
            if let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut) {
                cols.push(json!({ "id": id, "name": name, "items": [] }));
            }
            state.modal.clear();
            state_toast_and_log(state, "ok", format!("已创建集合：{name}"));
        }
        "create-folder" => {
            let collection_id = str_at("collectionId");
            let name = str_at("name");
            let parts: Vec<&str> = name.split('/').map(str::trim).filter(|part| !part.is_empty()).collect();
            if !parts.is_empty()
                && let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut)
                    && let Some(col) = cols.iter_mut().find(|col| col.get("id").and_then(Value::as_str) == Some(collection_id.as_str())) {
                        let folders = field_mut(col, "folders", || json!([]));
                        if let Some(list) = folders.as_array_mut() {
                            let mut prefix = String::new();
                            for part in parts {
                                if !prefix.is_empty() { prefix.push('/'); }
                                prefix.push_str(part);
                                if !list.iter().any(|entry| entry.as_str() == Some(prefix.as_str())) {
                                    list.push(json!(prefix));
                                }
                            }
                        }
                        state.modal.clear();
                        state.modal_fields.remove("collection.folder.id");
                        state.modal_fields.remove("collection.folder.name");
                    }
        }
        "rename-collection" => {
            let id = str_at("id");
            let name = str_at("name");
            if !name.trim().is_empty()
                && let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut)
                    && let Some(col) = cols.iter_mut().find(|col| col.get("id").and_then(Value::as_str) == Some(id.as_str())) {
                        col["name"] = json!(name);
                    }
            state.modal.clear();
        }
        "delete-collection" => {
            let id = str_at("id");
            let mut removed = Vec::new();
            if let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut) {
                cols.retain(|col| {
                    let matches = col.get("id").and_then(Value::as_str) == Some(id.as_str());
                    if matches {
                        removed.push(col.clone());
                    }
                    !matches
                });
            }
            for col in removed {
                push_trash(state, json!({ "kind": "collection", "collection": col }));
            }
            state.modal.clear();
            toast(state, "warn", "集合已移入回收站");
        }
        "create-request" => {
            let collection_id = str_at("collectionId");
            let name = str_at("name");
            let name = if name.trim().is_empty() { unique_request_name(state) } else { name };
            let id = next_request_id(state, state.generation, "req");
            if let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut) {
                if cols.is_empty() {
                    cols.push(json!({ "id": "col-default", "name": "默认集合", "items": [] }));
                }
                let index = cols.iter().position(|col| {
                    col.get("id").and_then(Value::as_str) == Some(collection_id.as_str())
                }).unwrap_or(0);
                let Some(col) = cols.get_mut(index) else { return; };
                let items = field_mut(col, "items", || json!([]));
                if let Some(items) = items.as_array_mut() {
                    items.push(json!({
                        "id": id, "name": name, "method": "GET", "url": "",
                        "protocol": "http", "headers": [], "query": [], "body": { "type": "none" },
                        "auth": { "type": "none" }, "assertions": [], "preScript": "", "postScript": "",
                    }));
                }
            }
            let draft = default_draft(&id, &name, "GET");
            open_new_tab(state, id, "request", &name, "GET", draft, false);
            state.modal.clear();
        }
        "rename-request" => {
            let id = str_at("id");
            let name = str_at("name");
            if !name.trim().is_empty() {
                if let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut) {
                    for col in cols {
                        if let Some(items) = col.get_mut("items").and_then(Value::as_array_mut)
                            && let Some(item) = items.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str())) {
                                item["name"] = json!(name);
                            }
                    }
                }
                if state.draft.get("id").and_then(Value::as_str) == Some(id.as_str()) {
                    modify_draft(state, |draft| { draft["name"] = json!(name); });
                }
                if let Some(tab) = state.tabs.iter_mut().find(|tab| tab.id == id) {
                    tab.name = name;
                }
            }
            state.modal.clear();
        }
        "delete-request" => {
            let id = str_at("id");
            let mut removed: Option<(Value, String, String)> = None;
            if let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut) {
                for col in cols.iter_mut() {
                    let col_id = col.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                    let col_name = col.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
                    if let Some(items) = col.get_mut("items").and_then(Value::as_array_mut)
                        && let Some(index) = items.iter().position(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str())) {
                            let item = items.remove(index);
                            removed = Some((item, col_id, col_name));
                            break;
                        }
                }
            }
            if let Some((item, col_id, col_name)) = removed {
                push_trash(state, json!({
                    "kind": "request", "request": item, "collectionId": col_id, "collectionName": col_name,
                }));
                // Web `deleteRequest`: cases belong to their interface and go away with it.
                if let Some(cases) = state.snapshot.get_mut("cases").and_then(Value::as_array_mut) {
                    cases.retain(|case| {
                        case.get("requestId").and_then(Value::as_str) != Some(id.as_str())
                    });
                }
                let active_was = state.active_tab.as_deref() == Some(id.as_str());
                let tab_ids: Vec<String> = state.tabs.iter()
                    .filter(|tab| tab.kind == "request" && tab.id == id)
                    .map(|tab| tab.id.clone())
                    .collect();
                for tab_id in tab_ids {
                    close_tab(state, &tab_id, true);
                }
                state.selected_requests.retain(|entry| entry != &id);
                if active_was {
                    state.response = None;
                    state.protocol_result = None;
                    state.protocol_events.clear();
                }
            }
            state.modal.clear();
            toast(state, "warn", "接口已移入回收站");
        }
        "duplicate-request" => {
            let id = str_at("id");
            let mut copy: Option<(String, Value)> = None;
            if let Some(cols) = state.snapshot.get("collections").and_then(Value::as_array) {
                'outer: for col in cols {
                    if let Some(items) = col.get("items").and_then(Value::as_array)
                        && let Some(item) = items.iter().find(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str())) {
                            let new_id = next_request_id(state, state.generation, "req");
                            let mut duplicate = item.clone();
                            let name = format!("{} 副本", item.get("name").and_then(Value::as_str).unwrap_or("未命名请求"));
                            duplicate["id"] = json!(new_id);
                            duplicate["name"] = json!(name);
                            duplicate["updatedAt"] = json!(now_ms());
                            copy = Some((id.clone(), duplicate));
                            break 'outer;
                        }
                }
            }
            if let Some((_, duplicate)) = copy
                && let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut) {
                    for col in cols {
                        let contains = col.get("items").and_then(Value::as_array).map(|items| {
                            items.iter().any(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str()))
                        }).unwrap_or(false);
                        if contains {
                            if let Some(items) = col.get_mut("items").and_then(Value::as_array_mut) {
                                items.push(duplicate);
                            }
                            break;
                        }
                    }
                }
            state.modal.clear();
        }
        "move-request-folder" => {
            let request_id = str_at("requestId");
            let collection_id = str_at("collectionId");
            let folder = str_at("folder");
            let collection_id = if collection_id.is_empty() {
                state.snapshot.get("collections").and_then(Value::as_array)
                    .and_then(|cols| cols.iter().find(|col| {
                        col.get("items").and_then(Value::as_array).is_some_and(|items| {
                            items.iter().any(|item| item.get("id").and_then(Value::as_str) == Some(request_id.as_str()))
                        })
                    }))
                    .and_then(|col| col.get("id")).and_then(Value::as_str).unwrap_or_default().to_string()
            } else { collection_id };
            move_request_in_tree(
                state, &request_id, &collection_id, &folder,
                payload.get("beforeId").and_then(Value::as_str),
                payload.get("afterId").and_then(Value::as_str),
            );
            state.modal.clear();
        }
        "rename-folder" => {
            let collection_id = str_at("collectionId");
            let from = str_at("from");
            let to = str_at("to");
            let leaf = to.rsplit('/').next().unwrap_or_default().trim();
            let parent = from.rsplit_once('/').map(|(path, _)| format!("{path}/")).unwrap_or_default();
            let target = format!("{parent}{leaf}");
            if leaf.is_empty()
                || leaf == "."
                || leaf.contains("..")
                || to.contains("..")
                || from == target
                || from.starts_with(&format!("{target}/"))
                || target.starts_with(&format!("{from}/"))
            {
                return;
            }
            if let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut)
                && let Some(col) = cols.iter_mut().find(|col| col.get("id").and_then(Value::as_str) == Some(collection_id.as_str())) {
                    if let Some(folders) = col.get_mut("folders").and_then(Value::as_array_mut) {
                        for entry in folders.iter_mut() {
                            if let Some(path) = entry.as_str() {
                                if path == from {
                                    *entry = json!(target);
                                } else if path.starts_with(&format!("{from}/")) {
                                    *entry = json!(format!("{target}{}", &path[from.len()..]));
                                }
                            }
                        }
                    }
                    if let Some(items) = col.get_mut("items").and_then(Value::as_array_mut) {
                        for item in items.iter_mut() {
                            if let Some(path) = item.get("folder").and_then(Value::as_str) {
                                if path == from {
                                    item["folder"] = json!(target);
                                } else if path.starts_with(&format!("{from}/")) {
                                    item["folder"] = json!(format!("{target}{}", &path[from.len()..]));
                                }
                            }
                        }
                    }
                }
            state.modal.clear();
        }
        "move-folder" => {
            let collection_id = str_at("collectionId");
            let from = str_at("from");
            let to = str_at("to");
            if from.is_empty() || from.contains("..") || to.contains("..") || to.starts_with(&format!("{from}/")) {
                return;
            }
            let leaf = from.rsplit('/').next().unwrap_or(&from);
            let target = if to.is_empty() { leaf.to_string() } else { format!("{to}/{leaf}") };
            if target == from || target.starts_with(&format!("{from}/")) {
                return;
            }
            if let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut)
                && let Some(col) = cols.iter_mut().find(|col| col.get("id").and_then(Value::as_str) == Some(collection_id.as_str())) {
                    if let Some(folders) = col.get_mut("folders").and_then(Value::as_array_mut) {
                        for entry in folders.iter_mut() {
                            if let Some(path) = entry.as_str() {
                                if path == from {
                                    *entry = json!(target);
                                } else if path.starts_with(&format!("{from}/")) {
                                    *entry = json!(format!("{target}{}", &path[from.len()..]));
                                }
                            }
                        }
                    }
                    if let Some(items) = col.get_mut("items").and_then(Value::as_array_mut) {
                        for item in items.iter_mut() {
                            if let Some(path) = item.get("folder").and_then(Value::as_str) {
                                if path == from {
                                    item["folder"] = json!(target);
                                } else if path.starts_with(&format!("{from}/")) {
                                    item["folder"] = json!(format!("{target}{}", &path[from.len()..]));
                                }
                            }
                        }
                    }
                }
            state.modal.clear();
        }
        "delete-folder" => {
            let collection_id = str_at("collectionId");
            let path = str_at("path");
            if path.is_empty() { return; }
            if let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut)
                && let Some(col) = cols.iter_mut().find(|col| col.get("id").and_then(Value::as_str) == Some(collection_id.as_str())) {
                    let parent = path.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default();
                    if let Some(folders) = col.get_mut("folders").and_then(Value::as_array_mut) {
                        folders.retain(|entry| entry.as_str().map(|p| p != path && !p.starts_with(&format!("{path}/"))).unwrap_or(true));
                    }
                    if let Some(items) = col.get_mut("items").and_then(Value::as_array_mut) {
                        for item in items.iter_mut() {
                            if let Some(folder) = item.get("folder").and_then(Value::as_str)
                                && (folder == path || folder.starts_with(&format!("{path}/"))) {
                                    let rest = folder[path.len()..].to_string();
                                    let next = format!("{parent}{rest}");
                                    if next.is_empty() {
                                        item.as_object_mut().map(|obj| obj.remove("folder"));
                                    } else {
                                        item["folder"] = json!(next);
                                    }
                            }
                        }
                    }
                }
            state.modal.clear();
        }
        "move-request" => {
            let request_id = str_at("requestId");
            let target_col = str_at("collectionId");
            let folder = find_request(&state.snapshot, &request_id)
                .map(|request| folder_of(request).to_string())
                .unwrap_or_default();
            move_request_in_tree(state, &request_id, &target_col, &folder, None, None);
            state.modal.clear();
        }
        "reorder-request" => {
            let from = str_at("fromId");
            let to = str_at("toId");
            reorder_by_id(state.snapshot.get_mut("collections"), &from, &to, true);
        }
        "reorder-collection" => {
            let from = str_at("fromId");
            let to = str_at("toId");
            reorder_by_id(state.snapshot.get_mut("collections"), &from, &to, false);
        }
        "set-auth" => {
            let collection_id = str_at("collectionId");
            let auth = payload.get("auth").cloned().unwrap_or_else(|| json!({ "type": "none" }));
            if let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut)
                && let Some(col) = cols.iter_mut().find(|col| col.get("id").and_then(Value::as_str) == Some(collection_id.as_str())) {
                    col["auth"] = auth;
                }
            state.modal.clear();
        }
        "set-folder-config" => {
            let collection_id = str_at("collectionId");
            let raw_path = str_at("path");
            let path = crate::transfer::normalize_folder_path(&raw_path);
            if path.is_empty() {
                return;
            }
            if let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut)
                && let Some(col) = cols.iter_mut().find(|col| col.get("id").and_then(Value::as_str) == Some(collection_id.as_str()))
            {
                let configs = field_mut(col, "folderConfigs", || json!({}));
                if let Some(map) = configs.as_object_mut() {
                    let auth = payload.get("auth").cloned().unwrap_or(Value::Null);
                    let mut config = serde_json::Map::new();
                    if let Some(auth) = auth.as_object().filter(|auth| auth.get("type").and_then(Value::as_str).is_some_and(|kind| kind != "inherit")) {
                        config.insert("auth".into(), Value::Object(auth.clone()));
                    }
                    for key in ["preScript", "postScript"] {
                        let value = payload.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
                        if value.trim().is_empty() {
                            config.remove(key);
                        } else {
                            config.insert(key.into(), json!(value));
                        }
                    }
                    if config.is_empty() {
                        map.remove(&path);
                    } else {
                        config.insert("updatedAt".into(), json!(now_ms()));
                        map.insert(path.clone(), Value::Object(config));
                    }
                    if map.is_empty()
                        && let Some(obj) = col.as_object_mut() {
                            obj.remove("folderConfigs");
                        }
                    toast(state, "ok", format!("已保存文件夹配置：{path}"));
                }
            }
            state.modal.clear();
        }
        "toggle-expand" => {
            let id = str_at("id");
            let key = format!("collection.collapsed.{id}");
            let collapsed = state.modal_fields.get(&key).map(String::as_str) == Some("1");
            state.modal_fields.insert(key, if collapsed { "0".into() } else { "1".into() });
        }
        "toggle-select" => {
            let id = str_at("id");
            if let Some(pos) = state.selected_requests.iter().position(|x| x == &id) {
                state.selected_requests.remove(pos);
            } else {
                state.selected_requests.push(id);
            }
        }
        "bulk-method" => {
            let method = str_at("method");
            let ids = payload.get("ids").and_then(Value::as_array).map(|arr| {
                arr.iter().filter_map(|v| v.as_str().map(str::to_string)).collect::<Vec<_>>()
            }).unwrap_or_else(|| state.selected_requests.clone());
            if !method.is_empty() {
                for col in state.snapshot.get_mut("collections").and_then(Value::as_array_mut).into_iter().flatten() {
                    for item in col.get_mut("items").and_then(Value::as_array_mut).into_iter().flatten() {
                        if let Some(id) = item.get("id").and_then(Value::as_str)
                            && ids.iter().any(|x| x == id) {
                                item["method"] = json!(method);
                            }
                    }
                }
                toast(state, "ok", format!("已更新 {} 个接口方法", ids.len()));
            }
            state.modal.clear();
        }
        _ => {}
    }
}

fn reorder_by_id(container: Option<&mut Value>, from_id: &str, to_id: &str, nested: bool) {
    let Some(container) = container else { return };
    let Some(collection_list) = container.as_array_mut() else { return };
    if !nested {
        let Some(from) = collection_list.iter().position(|item| item.get("id").and_then(Value::as_str) == Some(from_id)) else { return };
        let Some(to) = collection_list.iter().position(|item| item.get("id").and_then(Value::as_str) == Some(to_id)) else { return };
        if from != to {
            let item = collection_list.remove(from);
            collection_list.insert(to, item);
        }
        return;
    }
    for col in collection_list.iter_mut() {
        let Some(items) = col.get_mut("items").and_then(Value::as_array_mut) else { continue };
        let Some(from) = items.iter().position(|item| item.get("id").and_then(Value::as_str) == Some(from_id)) else { continue };
        let Some(to) = items.iter().position(|item| item.get("id").and_then(Value::as_str) == Some(to_id)) else { continue };
        if from != to {
            let item = items.remove(from);
            items.insert(to, item);
        }
        break;
    }
}

fn folder_of(request: &Value) -> &str {
    request.get("folder").and_then(Value::as_str).map(str::trim).unwrap_or("")
}

/// Web `collectionTree.ts:moveRequestInTree` + `workspace.ts:moveRequestTo`:
/// remove from the source collection, insert into the target collection at the
/// end of the destination folder group (or before/after an anchor), and keep
/// the active draft's folder / collection in sync so the next save cannot move
/// the request back.
fn move_request_in_tree(
    state: &mut WorkspaceSnapshot,
    request_id: &str,
    target_col: &str,
    target_folder: &str,
    before_id: Option<&str>,
    after_id: Option<&str>,
) -> bool {
    let folder = target_folder.trim();
    let target_exists = state.snapshot.get("collections").and_then(Value::as_array).is_some_and(|cols| {
        cols.iter().any(|col| {
            col.get("id").and_then(Value::as_str) == Some(target_col)
                && col.get("items").is_some_and(Value::is_array)
        })
    });
    if !target_exists || request_id.is_empty() { return false; }
    let mut moved: Option<Value> = None;
    if let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut) {
        for col in cols.iter_mut() {
            if let Some(items) = col.get_mut("items").and_then(Value::as_array_mut)
                && let Some(index) = items.iter().position(|item| item.get("id").and_then(Value::as_str) == Some(request_id)) {
                    let mut item = items.remove(index);
                    if folder_of(&item) != folder {
                        if folder.is_empty() {
                            item.as_object_mut().map(|obj| obj.remove("folder"));
                        } else {
                            item["folder"] = json!(folder);
                        }
                    }
                    moved = Some(item);
                    break;
                }
        }
        if let Some(item) = moved
            && let Some(target) = cols.iter_mut().find(|col| col.get("id").and_then(Value::as_str) == Some(target_col))
                && let Some(items) = target.get_mut("items").and_then(Value::as_array_mut) {
                    let mut at = -1isize;
                    if let Some(before) = before_id {
                        at = items.iter().position(|row| row.get("id").and_then(Value::as_str) == Some(before))
                            .map(|index| index as isize).unwrap_or(-1);
                    }
                    if at < 0 && let Some(after) = after_id {
                        at = items.iter().position(|row| row.get("id").and_then(Value::as_str) == Some(after))
                            .map(|index| index as isize + 1).unwrap_or(-1);
                    }
                    if at < 0 {
                        at = items.iter().enumerate()
                            .filter(|(_, row)| folder_of(row) == folder)
                            .map(|(index, _)| index as isize + 1)
                            .next_back()
                            .unwrap_or(items.len() as isize);
                    }
                    items.insert(at as usize, item);
                }
    }
    let sync_draft = |draft: &mut Value| {
        if folder.is_empty() {
            draft.as_object_mut().map(|obj| obj.remove("folder"));
        } else {
            draft["folder"] = json!(folder);
        }
    };
    if state.active_tab.as_deref() == Some(request_id) {
        state.snapshot["activeCollectionId"] = json!(target_col);
        sync_draft(&mut state.draft);
    }
    if let Some(draft) = state.tab_drafts.get_mut(request_id) {
        sync_draft(draft);
    }
    // Reveal the destination like Web `moveRequestFromMenu`.
    state.modal_fields.insert(format!("collection.collapsed.{target_col}"), "0".into());
    let mut prefix = String::new();
    for segment in folder.split('/').filter(|s| !s.is_empty()) {
        if !prefix.is_empty() { prefix.push('/'); }
        prefix.push_str(segment);
        state.modal_fields.insert(format!("folder.collapsed.{target_col}:{prefix}"), "0".into());
    }
    true
}

fn push_trash(state: &mut WorkspaceSnapshot, payload: Value) {
    ensure_arrays(&mut state.snapshot);
    let name = payload.get("request").and_then(|r| r.get("name")).and_then(Value::as_str)
        .or_else(|| payload.get("caseItem").and_then(|c| c.get("name")).and_then(Value::as_str))
        .or_else(|| payload.get("scenario").and_then(|s| s.get("name")).and_then(Value::as_str))
        .unwrap_or("已删除项")
        .to_string();
    let deleted_at = now_ms();
    if let Some(trash) = state.snapshot.get_mut("trash").and_then(Value::as_array_mut) {
        let mut id = format!("trash-{deleted_at}");
        let mut suffix = 1usize;
        while trash
            .iter()
            .any(|entry| entry.get("id").and_then(Value::as_str) == Some(id.as_str()))
        {
            id = format!("trash-{deleted_at}-{suffix}");
            suffix += 1;
        }
        trash.push(json!({ "id": id, "name": name, "deletedAt": deleted_at, "payload": payload }));
        if trash.len() > MAX_TRASH_ENTRIES {
            let excess = trash.len() - MAX_TRASH_ENTRIES;
            trash.drain(..excess);
        }
    }
}

fn env_selected_id(state: &WorkspaceSnapshot) -> String {
    let envs = state.snapshot.get("environments").and_then(Value::as_array);
    let exists = |id: &str| envs.is_some_and(|list| list.iter().any(|env| env.get("id").and_then(Value::as_str) == Some(id)));
    if let Some(selected) = state.modal_fields.get("env.selected")
        && !selected.is_empty() && exists(selected) {
        return selected.clone();
    }
    let active = active_env_id(state);
    if !active.is_empty() && exists(&active) {
        return active;
    }
    envs.and_then(|list| list.first()).and_then(|env| env.get("id")).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn sync_env_fields(state: &mut WorkspaceSnapshot, env_id: Option<&str>) {
    let id = env_id.map(str::to_string).unwrap_or_else(|| env_selected_id(state));
    state.modal_fields.insert("env.selected".into(), id.clone());
    let name = state.snapshot.get("environments").and_then(Value::as_array)
        .and_then(|envs| envs.iter().find(|env| env.get("id").and_then(Value::as_str) == Some(id.as_str())))
        .and_then(|env| env.get("name")).and_then(Value::as_str).unwrap_or("").to_string();
    state.modal_fields.insert("env.name".into(), name);
}

fn tr_state(state: &WorkspaceSnapshot, key: &str) -> String {
    crate::i18n::t_for(crate::i18n::Lang::from_code(&state.lang), key)
}

fn apply_env_op(state: &mut WorkspaceSnapshot, payload: &Value) {
    ensure_arrays(&mut state.snapshot);
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default();
    let str_at = |key: &str| payload.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    match op {
        "create" => {
            let envs_len = state.snapshot.get("environments").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
            let name = str_at("name");
            let name = if name.trim().is_empty() { format!("环境 {}", envs_len + 1) } else { name };
            let id = state.snapshot.get("environments").and_then(Value::as_array)
                .map(|rows| next_generated_id(rows, "env", state.generation))
                .unwrap_or_else(|| format!("env-{}", state.generation));
            if let Some(envs) = state.snapshot.get_mut("environments").and_then(Value::as_array_mut) {
                envs.push(json!({ "id": id, "name": name, "variables": [], "headers": [] }));
            }
            state.snapshot["activeEnvironmentId"] = json!(id);
            state.modal_fields.remove("env.pendingDelete");
            sync_env_fields(state, Some(&id));
            recompute_preview(state);
        }
        "rename" => {
            let id = str_at("id");
            let name = str_at("name");
            if let Some(envs) = state.snapshot.get_mut("environments").and_then(Value::as_array_mut)
                && let Some(env) = envs.iter_mut().find(|env| env.get("id").and_then(Value::as_str) == Some(id.as_str()))
                    && !name.trim().is_empty() {
                        env["name"] = json!(name);
                    }
            // Keep the modal open when renaming from the environment manager;
            // other entry points still close their owning dialog.
            if state.modal != "environment" {
                state.modal.clear();
            } else {
                sync_env_fields(state, Some(&id));
            }
        }
        "duplicate" => {
            let source_id = str_at("id");
            let source = state.snapshot.get("environments").and_then(Value::as_array)
                .and_then(|envs| envs.iter().find(|env| env.get("id").and_then(Value::as_str) == Some(source_id.as_str())))
                .cloned();
            if let Some(source) = source {
                let count = state.snapshot.get("environments").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
                let mut id = format!("env-{}-dup-{}", now_ms(), count);
                let mut suffix = 2usize;
                while state.snapshot.get("environments").and_then(Value::as_array).is_some_and(|envs| {
                    envs.iter().any(|env| env.get("id").and_then(Value::as_str) == Some(id.as_str()))
                }) {
                    id = format!("env-{}-dup-{}-{suffix}", now_ms(), count);
                    suffix += 1;
                }
                let base_name = source.get("name").and_then(Value::as_str).unwrap_or("").trim();
                let base_name = if base_name.is_empty() { "环境" } else { base_name };
                let copy_rows = |rows: &[Value]| -> Vec<Value> {
                    rows.iter().enumerate().map(|(index, row)| {
                        let mut next = row.clone();
                        next["id"] = json!(format!("{id}-row-{index}"));
                        next
                    }).collect()
                };
                let mut copy = json!({
                    "id": id,
                    "name": format!("{base_name} 副本"),
                    "variables": copy_rows(source.get("variables").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])),
                    "headers": copy_rows(source.get("headers").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])),
                });
                if let Some(initial) = source.get("initialVariables").and_then(Value::as_array) {
                    copy["initialVariables"] = json!(copy_rows(initial));
                }
                if let Some(envs) = state.snapshot.get_mut("environments").and_then(Value::as_array_mut) {
                    envs.push(copy);
                }
                state.snapshot["activeEnvironmentId"] = json!(id);
                state.modal_fields.remove("env.pendingDelete");
                sync_env_fields(state, Some(&id));
                recompute_preview(state);
            }
        }
        "request-delete" => {
            let id = str_at("id");
            if !id.is_empty() {
                state.modal_fields.insert("env.pendingDelete".into(), id);
            }
        }
        "cancel-delete" => {
            state.modal_fields.remove("env.pendingDelete");
        }
        "delete" => {
            let id = str_at("id");
            if let Some(envs) = state.snapshot.get_mut("environments").and_then(Value::as_array_mut) {
                envs.retain(|env| env.get("id").and_then(Value::as_str) != Some(id.as_str()));
                let next = envs.first().and_then(|env| env.get("id")).cloned();
                if state.snapshot.get("activeEnvironmentId").and_then(Value::as_str) == Some(id.as_str()) {
                    state.snapshot["activeEnvironmentId"] = next.unwrap_or(Value::Null);
                }
            }
            state.modal_fields.remove("env.pendingDelete");
            let selected = env_selected_id(state);
            sync_env_fields(state, Some(&selected));
            recompute_preview(state);
        }
        "select" => {
            let id = str_at("id");
            if !id.is_empty() {
                sync_env_fields(state, Some(&id));
            }
        }
        "set-active" => {
            let id = str_at("id");
            if !id.is_empty() {
                state.snapshot["activeEnvironmentId"] = json!(id);
                sync_env_fields(state, Some(&id));
                recompute_preview(state);
            }
        }
        "env-row-field" => {
            let env_id = str_at("envId");
            let env_id = if env_id.is_empty() { env_selected_id(state) } else { env_id };
            let field = str_at("field");
            let field = if field == "headers" { "headers" } else { "variables" };
            let row_id = str_at("rowId");
            let cell = str_at("cell");
            let cell = if cell == "value" { "value" } else { "key" };
            let value = str_at("value");
            if row_id.is_empty() {
                return;
            }
            let changed = if let Some(envs) = state.snapshot.get_mut("environments").and_then(Value::as_array_mut)
                && let Some(env) = envs.iter_mut().find(|env| env.get("id").and_then(Value::as_str) == Some(env_id.as_str()))
            {
                let rows = field_mut(env, field, || json!([]));
                if let Some(rows) = rows.as_array_mut() {
                    let existing = rows.iter().position(|row| row.get("id").and_then(Value::as_str) == Some(row_id.as_str()));
                    let at = match existing {
                        Some(at) => at,
                        None => {
                            rows.push(json!({
                                "id": row_id,
                                "key": "",
                                "value": "",
                                "enabled": true,
                            }));
                            rows.len() - 1
                        }
                    };
                    rows[at][cell] = json!(value);
                    if !rows[at].get("enabled").is_some_and(Value::is_boolean) {
                        rows[at]["enabled"] = json!(true);
                    }
                }
                true
            } else {
                false
            };
            if changed {
                recompute_preview(state);
            }
        }
        "toggle-env-row-enabled" => {
            let env_id = str_at("envId");
            let env_id = if env_id.is_empty() { env_selected_id(state) } else { env_id };
            let field = str_at("field");
            let field = if field == "headers" { "headers" } else { "variables" };
            let row_id = str_at("rowId");
            let enabled = payload.get("enabled").and_then(Value::as_bool)
                .unwrap_or_else(|| str_at("enabled") == "true");
            if let Some(envs) = state.snapshot.get_mut("environments").and_then(Value::as_array_mut)
                && let Some(env) = envs.iter_mut().find(|env| env.get("id").and_then(Value::as_str) == Some(env_id.as_str()))
            {
                let rows = field_mut(env, field, || json!([]));
                if let Some(rows) = rows.as_array_mut() {
                    if let Some(row) = rows.iter_mut().find(|row| row.get("id").and_then(Value::as_str) == Some(row_id.as_str())) {
                        row["enabled"] = json!(enabled);
                    } else {
                        // Toggling a placeholder promotes it as a disabled row.
                        rows.push(json!({ "id": row_id, "key": "", "value": "", "enabled": enabled }));
                    }
                }
            }
            recompute_preview(state);
        }
        "toggle-env-row-secret" => {
            let env_id = str_at("envId");
            let env_id = if env_id.is_empty() { env_selected_id(state) } else { env_id };
            let field = str_at("field");
            let field = if field == "headers" { "headers" } else { "variables" };
            let row_id = str_at("rowId");
            if let Some(envs) = state.snapshot.get_mut("environments").and_then(Value::as_array_mut)
                && let Some(env) = envs.iter_mut().find(|env| env.get("id").and_then(Value::as_str) == Some(env_id.as_str()))
                && let Some(rows) = env.get_mut(field).and_then(Value::as_array_mut)
                && let Some(row) = rows.iter_mut().find(|row| row.get("id").and_then(Value::as_str) == Some(row_id.as_str()))
            {
                // Web checkbox toggles private (`secret: true`) vs unset (auto).
                if row.get("secret").and_then(Value::as_bool) == Some(true) {
                    if let Some(object) = row.as_object_mut() {
                        object.remove("secret");
                    }
                } else {
                    row["secret"] = json!(true);
                }
            }
            recompute_preview(state);
        }
        "toggle-env-row-secret-policy" => {
            let env_id = str_at("envId");
            let env_id = if env_id.is_empty() { env_selected_id(state) } else { env_id };
            let field = str_at("field");
            let field = if field == "headers" { "headers" } else { "variables" };
            let row_id = str_at("rowId");
            if let Some(envs) = state.snapshot.get_mut("environments").and_then(Value::as_array_mut)
                && let Some(env) = envs.iter_mut().find(|env| env.get("id").and_then(Value::as_str) == Some(env_id.as_str()))
                && let Some(rows) = env.get_mut(field).and_then(Value::as_array_mut)
                && let Some(row) = rows.iter_mut().find(|row| row.get("id").and_then(Value::as_str) == Some(row_id.as_str()))
            {
                // Web policy text toggles explicit shared (`secret: false`) vs unset (auto).
                if row.get("secret").and_then(Value::as_bool) == Some(false) {
                    if let Some(object) = row.as_object_mut() {
                        object.remove("secret");
                    }
                } else {
                    row["secret"] = json!(false);
                }
            }
            recompute_preview(state);
        }
        "delete-env-row" => {
            let env_id = str_at("envId");
            let env_id = if env_id.is_empty() { env_selected_id(state) } else { env_id };
            let field = str_at("field");
            let field = if field == "headers" { "headers" } else { "variables" };
            let row_id = str_at("rowId");
            if let Some(envs) = state.snapshot.get_mut("environments").and_then(Value::as_array_mut)
                && let Some(env) = envs.iter_mut().find(|env| env.get("id").and_then(Value::as_str) == Some(env_id.as_str()))
                && let Some(rows) = env.get_mut(field).and_then(Value::as_array_mut)
            {
                rows.retain(|row| row.get("id").and_then(Value::as_str) != Some(row_id.as_str()));
            }
            recompute_preview(state);
        }
        "commit-baseline" => {
            let env_id = str_at("envId");
            let env_id = if env_id.is_empty() { env_selected_id(state) } else { env_id };
            if let Some(envs) = state.snapshot.get_mut("environments").and_then(Value::as_array_mut)
                && let Some(env) = envs.iter_mut().find(|env| env.get("id").and_then(Value::as_str) == Some(env_id.as_str()))
            {
                let initial = crate::ui::env_manager::commit_env_initial(env);
                env["initialVariables"] = json!(initial);
                toast(state, "ok", "已提交当前变量为基线");
            }
        }
        "restore-baseline" => {
            let env_id = str_at("envId");
            let env_id = if env_id.is_empty() { env_selected_id(state) } else { env_id };
            let restored = state.snapshot.get("environments").and_then(Value::as_array)
                .and_then(|envs| envs.iter().find(|env| env.get("id").and_then(Value::as_str) == Some(env_id.as_str())))
                .and_then(crate::ui::env_manager::restore_env_initial);
            if let Some(variables) = restored
                && let Some(envs) = state.snapshot.get_mut("environments").and_then(Value::as_array_mut)
                && let Some(env) = envs.iter_mut().find(|env| env.get("id").and_then(Value::as_str) == Some(env_id.as_str()))
            {
                env["variables"] = json!(variables);
                recompute_preview(state);
                toast(state, "ok", "已从基线恢复变量");
            }
        }
        "merge-env" | "toggle-merge-select" => {
            if op == "toggle-merge-select" {
                let field = str_at("field");
                let key = str_at("key");
                let mut keys: Vec<String> = state.modal_fields.get(&field)
                    .and_then(|raw| serde_json::from_str::<Vec<String>>(raw).ok())
                    .unwrap_or_default();
                if let Some(index) = keys.iter().position(|item| item == &key) {
                    keys.remove(index);
                } else if !key.is_empty() {
                    keys.push(key);
                }
                keys.sort();
                state.modal_fields.insert(field, serde_json::to_string(&keys).unwrap_or_else(|_| "[]".into()));
                return;
            }
            let target_id = str_at("targetId");
            let source_id = str_at("sourceId");
            let overwrite = payload.get("overwrite").and_then(Value::as_bool).unwrap_or(false);
            let parse_keys = |field: &str| -> Option<Vec<String>> {
                payload.get(field).and_then(Value::as_array)
                    .map(|rows| rows.iter().filter_map(Value::as_str).map(str::to_string).collect())
            };
            let jobs: Vec<(&str, Vec<String>, &str)> = if payload.get("variableKeys").is_some() || payload.get("headerKeys").is_some() {
                vec![
                    ("variables", parse_keys("variableKeys").unwrap_or_default(), "env.merge.vars"),
                    ("headers", parse_keys("headerKeys").unwrap_or_default(), "env.merge.headers"),
                ]
            } else {
                let kind = if str_at("kind") == "headers" { "headers" } else { "variables" };
                let selection_field = if kind == "headers" { "env.merge.headers" } else { "env.merge.vars" };
                vec![(kind, parse_keys("keys").unwrap_or_default(), selection_field)]
            };
            let source_name = state.snapshot.get("environments").and_then(Value::as_array)
                .and_then(|envs| envs.iter().find(|env| env.get("id").and_then(Value::as_str) == Some(source_id.as_str())))
                .and_then(|env| env.get("name")).and_then(Value::as_str).unwrap_or("").to_string();
            let target_name = state.snapshot.get("environments").and_then(Value::as_array)
                .and_then(|envs| envs.iter().find(|env| env.get("id").and_then(Value::as_str) == Some(target_id.as_str())))
                .and_then(|env| env.get("name")).and_then(Value::as_str).unwrap_or("").to_string();
            let mut total_count = 0usize;
            let mut merged_any = false;
            for (kind, keys, selection_field) in jobs {
                if keys.is_empty() {
                    continue;
                }
                let source_rows = state.snapshot.get("environments").and_then(Value::as_array)
                    .and_then(|envs| envs.iter().find(|env| env.get("id").and_then(Value::as_str) == Some(source_id.as_str())))
                    .map(|env| env.get(kind).and_then(Value::as_array).cloned().unwrap_or_default())
                    .unwrap_or_default();
                let target_rows = state.snapshot.get("environments").and_then(Value::as_array)
                    .and_then(|envs| envs.iter().find(|env| env.get("id").and_then(Value::as_str) == Some(target_id.as_str())))
                    .map(|env| env.get(kind).and_then(Value::as_array).cloned().unwrap_or_default())
                    .unwrap_or_default();
                let selected: std::collections::HashSet<String> = keys.iter().cloned().collect();
                let merged = crate::ui::env_manager::apply_env_merge(
                    &target_rows, &source_rows, &selected, overwrite, kind == "headers",
                );
                if let Some(envs) = state.snapshot.get_mut("environments").and_then(Value::as_array_mut)
                    && let Some(env) = envs.iter_mut().find(|env| env.get("id").and_then(Value::as_str) == Some(target_id.as_str()))
                {
                    env[kind] = json!(merged);
                }
                total_count += keys.len();
                merged_any = true;
                state.modal_fields.remove(selection_field);
            }
            if merged_any {
                state.modal_fields.insert("env.mergedCount".into(), total_count.to_string());
                state.modal_fields.insert("env.mergedSource".into(), source_name);
                state.modal_fields.insert("env.mergedTarget".into(), target_name);
                recompute_preview(state);
            }
        }
        "add-var" | "update-var" => {
            let env_id = str_at("envId");
            let key = str_at("key");
            let value = str_at("value");
            let explicit_secret = payload.get("secret").and_then(Value::as_bool);
            if key.trim().is_empty() {
                state.error = Some("变量名不能为空".into());
                return;
            }
            let env_id = if env_id.is_empty() { active_env_id(state) } else { env_id };
            if let Some(envs) = state.snapshot.get_mut("environments").and_then(Value::as_array_mut) {
                if !envs.iter().any(|env| env.get("id").and_then(Value::as_str) == Some(env_id.as_str())) {
                    envs.push(json!({ "id": env_id, "name": "本地环境", "variables": [], "headers": [] }));
                }
                if let Some(env) = envs.iter_mut().find(|env| env.get("id").and_then(Value::as_str) == Some(env_id.as_str())) {
                    let vars = field_mut(env, "variables", || json!([]));
                    if let Some(rows) = vars.as_array_mut() {
                        if let Some(row) = rows.iter_mut().find(|row| row.get("key").and_then(Value::as_str) == Some(key.as_str())) {
                            row["value"] = json!(value);
                            if let Some(secret) = explicit_secret {
                                row["secret"] = json!(secret);
                            }
                            if row.get("id").and_then(Value::as_str).is_none() {
                                row["id"] = json!(format!("var-{env_id}-{key}"));
                            }
                            if !row.get("enabled").is_some_and(Value::is_boolean) {
                                row["enabled"] = json!(true);
                            }
                        } else {
                            // Web KeyValueTable rows omit `secret` until the
                            // user marks them private or explicitly shared.
                            let mut row = json!({
                                "id": format!("var-{env_id}-{key}"),
                                "key": key,
                                "value": value,
                                "enabled": true,
                            });
                            if let Some(secret) = explicit_secret {
                                row["secret"] = json!(secret);
                            }
                            rows.push(row);
                        }
                    }
                }
            }
            if !state.snapshot.get("activeEnvironmentId").is_some_and(Value::is_string) {
                state.snapshot["activeEnvironmentId"] = json!(env_id);
            }
            recompute_preview(state);
        }
        "delete-var" => {
            // Empty envId scopes to the active environment, never every env.
            let env_id = str_at("envId");
            let env_id = if env_id.is_empty() { active_env_id(state) } else { env_id };
            let key = str_at("key");
            if let Some(envs) = state.snapshot.get_mut("environments").and_then(Value::as_array_mut)
                && let Some(env) = envs.iter_mut().find(|env| env.get("id").and_then(Value::as_str) == Some(env_id.as_str()))
                && let Some(rows) = env.get_mut("variables").and_then(Value::as_array_mut) {
                    rows.retain(|row| row.get("key").and_then(Value::as_str) != Some(key.as_str()));
                }
            recompute_preview(state);
        }
        "toggle-secret" => {
            let env_id = str_at("envId");
            let env_id = if env_id.is_empty() { active_env_id(state) } else { env_id };
            let key = str_at("key");
            if let Some(envs) = state.snapshot.get_mut("environments").and_then(Value::as_array_mut)
                && let Some(env) = envs.iter_mut().find(|env| env.get("id").and_then(Value::as_str) == Some(env_id.as_str()))
                && let Some(rows) = env.get_mut("variables").and_then(Value::as_array_mut)
                    && let Some(row) = rows.iter_mut().find(|row| row.get("key").and_then(Value::as_str) == Some(key.as_str())) {
                        let next = !row.get("secret").and_then(Value::as_bool).unwrap_or(false);
                        row["secret"] = json!(next);
                    }
            recompute_preview(state);
        }
        "import" => {
            let text = str_at("text");
            let parse_env = |item: &Value, index: usize| -> Value {
                let id = item.get("id").and_then(Value::as_str).map(str::to_string)
                    .unwrap_or_else(|| format!("env-import-{}-{index}", now_ms()));
                let name = item.get("name").and_then(Value::as_str).unwrap_or("导入环境").to_string();
                let clean_rows = |rows: Option<&Vec<Value>>| -> Vec<Value> {
                    rows.map(|rows| rows.iter().enumerate().map(|(row_index, row)| {
                        let mut clean = json!({
                            "id": row.get("id").and_then(Value::as_str).map(str::to_string)
                                .unwrap_or_else(|| format!("{id}-row-{row_index}")),
                            "key": row.get("key").and_then(Value::as_str).unwrap_or(""),
                            "value": row.get("value").and_then(Value::as_str).unwrap_or(""),
                            "enabled": row.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                        });
                        if let Some(secret) = row.get("secret").and_then(Value::as_bool) {
                            clean["secret"] = json!(secret);
                        }
                        clean
                    }).collect()).unwrap_or_default()
                };
                let mut env = json!({
                    "id": id,
                    "name": name,
                    "variables": clean_rows(item.get("variables").and_then(Value::as_array)),
                    "headers": clean_rows(item.get("headers").and_then(Value::as_array)),
                });
                if let Some(initial) = item.get("initialVariables").and_then(Value::as_array) {
                    env["initialVariables"] = json!(clean_rows(Some(initial)));
                }
                env
            };
            match serde_json::from_str::<Value>(&text) {
                Ok(Value::Array(items)) => {
                    let mut added = 0usize;
                    if let Some(envs) = state.snapshot.get_mut("environments").and_then(Value::as_array_mut) {
                        for (index, item) in items.iter().enumerate() {
                            if item.is_object() {
                                envs.push(parse_env(item, index));
                                added += 1;
                            }
                        }
                    }
                    if added == 0 {
                        state.error = Some("环境导入需要数组或 JSON 对象".into());
                        return;
                    }
                    state.modal_fields.insert("env.extras".into(), "0".into());
                    toast(state, "ok", format!("已导入 {added} 个环境"));
                }
                Ok(Value::Object(mut map)) => {
                    let environments = map.remove("environments").unwrap_or(Value::Array(Vec::new()));
                    let text = environments.to_string();
                    apply_env_op(state, &json!({ "op": "import", "text": text }));
                }
                Ok(_) => state.error = Some("环境导入需要数组或 JSON 对象".into()),
                Err(error) => state.error = Some(format!("环境 JSON 解析失败: {error}")),
            }
        }
        "export" => {
            // Match the Web blankPrivateRows rule for both variables and
            // global headers; non-secret rows stay intact.
            let environments: Vec<Value> = state
                .snapshot
                .get("environments")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|mut env| {
                    if let Some(rows) = env.get_mut("variables").and_then(Value::as_array_mut) {
                        *rows = crate::redact::blank_private_rows(rows);
                    }
                    if let Some(rows) = env.get_mut("headers").and_then(Value::as_array_mut) {
                        *rows = crate::redact::blank_private_rows(rows);
                    }
                    if let Some(rows) = env.get_mut("initialVariables").and_then(Value::as_array_mut) {
                        *rows = crate::redact::blank_private_rows(rows);
                    }
                    env
                })
                .collect();
            let text = crate::redact::redact_free_text(&serde_json::to_string_pretty(&json!({
                "environments": environments,
                "activeEnvironmentId": state.snapshot.get("activeEnvironmentId").cloned().unwrap_or(Value::Null),
            })).unwrap_or_default());
            state.export_text = text.clone();
            state.modal_fields.insert("envExport".into(), text.clone());
            state.modal = "import-export".into();
            let _ = crate::engine::save_export("environments.json", &text);
            toast(state, "ok", "环境已导出到本地 exports/environments.json（私密变量值已置空）");
        }
        _ => {}
    }
}

fn apply_revision_op(state: &mut WorkspaceSnapshot, payload: &Value) {
    ensure_arrays(&mut state.snapshot);
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default();
    let id = payload.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    match op {
        "save" => {
            let draft = state.draft.clone();
            let request_id = draft.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let item = find_request(&state.snapshot, &request_id).cloned().unwrap_or_else(|| item_from_draft(&draft, &request_id));
            push_revision(state, &request_id, &item);
            toast(state, "ok", "已保存当前修订");
        }
        "restore" => {
            if let Some((owner, revision)) = find_revision(&state.snapshot, &id) {
                let request_id = revision
                    .get("requestId")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or(owner);
                let snapshot = revision.get("snapshot").cloned().unwrap_or_else(|| json!({}));
                if let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut) {
                    for col in cols {
                        if let Some(items) = col.get_mut("items").and_then(Value::as_array_mut)
                            && let Some(item) = items.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(request_id.as_str())) {
                                *item = snapshot.clone();
                            }
                    }
                }
                if state.draft.get("id").and_then(Value::as_str) == Some(request_id.as_str()) {
                    // Restoring is not a user edit: do not record the restored
                    // content itself as a new revision.
                    if let Some(tab) = state.tabs.iter_mut().find(|tab| tab.id == request_id) {
                        tab.dirty = true;
                    }
                    let restored = draft_from_request(&snapshot);
                    commit_draft(state, restored);
                }
                state.modal.clear();
                toast(state, "ok", "已恢复该修订版本");
            }
        }
        "delete" => {
            if let Some(map) = state.snapshot.get_mut("revisions").and_then(Value::as_object_mut) {
                for list in map.values_mut() {
                    if let Some(list) = list.as_array_mut() {
                        list.retain(|rev| rev.get("id").and_then(Value::as_str) != Some(id.as_str()));
                    }
                }
            }
            state.modal.clear();
        }
        "compare" => {
            if let Some((owner, revision)) = find_revision(&state.snapshot, &id) {
                let snapshot = revision.get("snapshot").cloned().unwrap_or(Value::Null);
                let current = revision_current(&state.snapshot, &state.draft, &owner);
                let changes = crate::diff::revision_diff(&current, &snapshot);
                state.revision_diff = Some(json!({
                    "revision": snapshot,
                    "current": current,
                    "at": revision.get("at").cloned().unwrap_or(Value::Null),
                    "revisionId": revision.get("id").cloned().unwrap_or(Value::Null),
                    "parentId": revision.get("parentId").cloned().unwrap_or(Value::Null),
                    "rootId": revision.get("rootId").cloned().unwrap_or(Value::Null),
                    "changes": changes,
                }));
                state.modal = "revision-diff".into();
            }
        }
        _ => {}
    }
}

fn apply_trash_op(state: &mut WorkspaceSnapshot, payload: &Value) {
    ensure_arrays(&mut state.snapshot);
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default();
    let id = payload.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    match op {
        "restore" | "delete" => {
            let mut found: Option<Value> = None;
            if let Some(trash) = state.snapshot.get_mut("trash").and_then(Value::as_array_mut)
                && let Some(index) = trash.iter().position(|row| row.get("id").and_then(Value::as_str) == Some(id.as_str())) {
                    found = Some(trash.remove(index));
                }
            if op == "delete" {
                state.modal.clear();
                toast(state, "warn", "已永久删除");
                return;
            }
            let Some(entry) = found else {
                state.error = Some("回收站中未找到该条目".into());
                return;
            };
            let payload = entry.get("payload").cloned().unwrap_or_else(|| json!({}));
            match payload.get("kind").and_then(Value::as_str).unwrap_or_default() {
                "request" => {
                    let request = payload.get("request").cloned().unwrap_or_else(|| json!({}));
                    let target_col = payload.get("collectionId").and_then(Value::as_str).unwrap_or_default().to_string();
                    if let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut) {
                        let index = cols.iter().position(|col| {
                            col.get("id").and_then(Value::as_str) == Some(target_col.as_str())
                        }).unwrap_or(0);
                        let col = cols.get_mut(index);
                        if let Some(col) = col {
                            if let Some(items) = col.get_mut("items").and_then(Value::as_array_mut) {
                                items.push(request);
                            }
                        } else {
                            cols.push(json!({ "id": target_col, "name": "默认集合", "items": [request] }));
                        }
                    }
                }
                "collection" => {
                    if let Some(collection) = payload.get("collection").cloned()
                        && let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut) {
                            cols.push(collection);
                        }
                }
                "case" => {
                    if let Some(case_item) = payload.get("caseItem").cloned()
                        && let Some(cases) = state.snapshot.get_mut("cases").and_then(Value::as_array_mut) {
                            cases.push(case_item);
                        }
                }
                "scenario" => {
                    if let Some(scenario) = payload.get("scenario").cloned()
                        && let Some(list) = state.snapshot.get_mut("scenarios").and_then(Value::as_array_mut) {
                            list.push(scenario);
                        }
                }
                other => {
                    state.error = Some(format!("回收站条目类型无法还原: {other}"));
                    return;
                }
            }
            state.modal.clear();
            toast(state, "ok", "已还原");
        }
        "purge-all" => {
            state.snapshot["trash"] = json!([]);
            state.modal.clear();
            toast(state, "warn", "回收站已清空");
        }
        _ => {}
    }
}

fn apply_model_op(state: &mut WorkspaceSnapshot, payload: &Value) {
    ensure_arrays(&mut state.snapshot);
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default();
    let str_at = |key: &str| payload.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    match op {
        "create" | "update" => {
            let id = if str_at("id").is_empty() {
                state.snapshot.get("dataModels").and_then(Value::as_array)
                    .map(|rows| next_generated_id(rows, "model", state.generation))
                    .unwrap_or_else(|| format!("model-{}", state.generation))
            } else {
                str_at("id")
            };
            let existing = state.snapshot.get("dataModels").and_then(Value::as_array).and_then(|list| {
                list.iter().find(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str())).cloned()
            });
            let prev_name = existing.as_ref().and_then(|m| m.get("name")).and_then(Value::as_str).unwrap_or("数据模型").to_string();
            let prev_desc = existing.as_ref().and_then(|m| m.get("description")).and_then(Value::as_str).unwrap_or("").to_string();
            let prev_schema = existing.as_ref().and_then(|m| m.get("schemaText")).and_then(Value::as_str).unwrap_or("").to_string();
            let name = payload.get("name").and_then(Value::as_str).map(str::to_string).unwrap_or(prev_name);
            let name = if name.trim().is_empty() { "数据模型".to_string() } else { name };
            let description = payload.get("description").and_then(Value::as_str).map(str::to_string).unwrap_or(prev_desc);
            let schema_text = payload.get("schemaText").and_then(Value::as_str).map(str::to_string).unwrap_or(prev_schema);
            let model = json!({
                "id": id, "name": name, "description": description,
                "schemaText": schema_text, "updatedAt": now_ms(),
            });
            if let Some(models) = state.snapshot.get_mut("dataModels").and_then(Value::as_array_mut) {
                if let Some(existing) = models.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str())) {
                    *existing = model;
                } else {
                    models.push(model);
                }
            }
            state.selected_model = Some(id);
            state.modal.clear();
        }
        "delete" => {
            let id = str_at("id");
            if let Some(models) = state.snapshot.get_mut("dataModels").and_then(Value::as_array_mut) {
                models.retain(|item| item.get("id").and_then(Value::as_str) != Some(id.as_str()));
            }
            if state.selected_model.as_deref() == Some(id.as_str()) {
                state.selected_model = None;
            }
            state.modal.clear();
        }
        "select" => {
            let id = str_at("id");
            state.selected_model = Some(id);
        }
        "generate" => {
            let sample = str_at("sample");
            match serde_json::from_str::<Value>(&sample) {
                Ok(parsed) => {
                    let schema = infer_schema(&parsed);
                    let schema_text = serde_json::to_string_pretty(&schema).unwrap_or_default();
                    let id = if str_at("id").is_empty() {
                        state.snapshot.get("dataModels").and_then(Value::as_array)
                            .map(|rows| next_generated_id(rows, "model", state.generation))
                            .unwrap_or_else(|| format!("model-{}", state.generation))
                    } else {
                        str_at("id")
                    };
                    let name = if str_at("name").is_empty() { "由示例生成的模型".to_string() } else { str_at("name") };
                    apply_model_op(state, &json!({
                        "op": "update", "id": id, "name": name,
                        "description": "由示例 JSON 推断的 JSON Schema",
                        "schemaText": schema_text,
                    }));
                    toast(state, "ok", "已由示例生成 JSON Schema");
                }
                Err(error) => state.error = Some(format!("示例 JSON 解析失败: {error}")),
            }
        }
        "export" => {
            let id = str_at("id");
            let model = state.snapshot.get("dataModels").and_then(Value::as_array).and_then(|list| {
                list.iter().find(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str())).cloned()
            });
            if let Some(model) = model {
                let name = model.get("name").and_then(Value::as_str).unwrap_or("model").to_string();
                let content = model.get("schemaText").and_then(Value::as_str).unwrap_or("{}").to_string();
                match crate::engine::save_export(&format!("{name}.schema.json"), &content) {
                    Ok(path) => state_toast_and_log(state, "ok", format!("模型已导出: {path}")),
                    Err(error) => state.error = Some(error),
                }
            }
        }
        _ => {}
    }
}

fn html_escape(input: &str) -> String {
    input.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn apply_doc_op(state: &mut WorkspaceSnapshot, payload: &Value) {
    ensure_arrays(&mut state.snapshot);
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default();
    let str_at = |key: &str| payload.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    match op {
        "create" | "update" => {
            let id = if str_at("id").is_empty() {
                state.snapshot.get("docPages").and_then(Value::as_array)
                    .map(|rows| next_generated_id(rows, "doc", state.generation))
                    .unwrap_or_else(|| format!("doc-{}", state.generation))
            } else {
                str_at("id")
            };
            let existing = state.snapshot.get("docPages").and_then(Value::as_array).and_then(|list| {
                list.iter().find(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str())).cloned()
            });
            let prev = |key: &str, fallback: &str| existing.as_ref().and_then(|p| p.get(key)).and_then(Value::as_str)
                .unwrap_or(fallback).to_string();
            let title = payload.get("title").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| prev("title", "未命名文档"));
            let title = if title.trim().is_empty() { "未命名文档".to_string() } else { title };
            let slug = payload.get("slug").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| prev("slug", ""));
            let group = payload.get("group").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| prev("group", "指南"));
            let group = if group.trim().is_empty() { "指南".to_string() } else { group };
            let body = payload.get("body").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| prev("body", ""));
            let page = json!({
                "id": id, "title": title, "slug": slug, "group": group,
                "body": body, "updatedAt": now_ms(),
            });
            if let Some(pages) = state.snapshot.get_mut("docPages").and_then(Value::as_array_mut) {
                if let Some(existing) = pages.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str())) {
                    *existing = page;
                } else {
                    pages.push(page);
                }
            }
            state.selected_doc = Some(id);
            if op == "create" {
                state.modal.clear();
            }
        }
        "delete" => {
            let id = str_at("id");
            if let Some(pages) = state.snapshot.get_mut("docPages").and_then(Value::as_array_mut) {
                pages.retain(|item| item.get("id").and_then(Value::as_str) != Some(id.as_str()));
            }
            if state.selected_doc.as_deref() == Some(id.as_str()) {
                state.selected_doc = None;
            }
            state.modal.clear();
        }
        "select" => {
            state.selected_doc = Some(str_at("id"));
        }
        "export-site" => {
            // Docs site is a shareable artifact: redact before rendering.
            let shareable = crate::redact::redact_snapshot(&state.snapshot);
            let pages = shareable.get("docPages").and_then(Value::as_array).cloned().unwrap_or_default();
            let collections = shareable.get("collections").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut html = String::from("<!doctype html><html lang=\"zh\"><head><meta charset=\"utf-8\"><title>Reqora 文档</title><style>body{font-family:system-ui;margin:24px;background:#f7f8fa;color:#1c2534}h1{font-size:20px}h2{font-size:15px}.card{background:#fff;border:1px solid #e3e7ee;border-radius:8px;padding:12px;margin:8px 0}code{font-family:ui-monospace,monospace;font-size:12px}pre{white-space:pre-wrap}</style></head><body><h1>Reqora API 文档</h1>");
            for page in &pages {
                let title = html_escape(page.get("title").and_then(Value::as_str).unwrap_or("文档"));
                let body = html_escape(page.get("body").and_then(Value::as_str).unwrap_or_default());
                html.push_str(&format!("<div class=\"card\"><h2>{title}</h2><pre>{body}</pre></div>"));
            }
            for col in &collections {
                let name = html_escape(col.get("name").and_then(Value::as_str).unwrap_or("集合"));
                html.push_str(&format!("<div class=\"card\"><h2>{name}</h2>"));
                for item in col.get("items").and_then(Value::as_array).into_iter().flatten() {
                    let method = html_escape(item.get("method").and_then(Value::as_str).unwrap_or("GET"));
                    let item_name = html_escape(item.get("name").and_then(Value::as_str).unwrap_or("请求"));
                    let url = html_escape(item.get("url").and_then(Value::as_str).unwrap_or_default());
                    html.push_str(&format!("<p><code>{method}</code> {item_name} <code>{url}</code></p>"));
                }
                html.push_str("</div>");
            }
            html.push_str("</body></html>");
            state.modal_fields.insert("docsSiteHtml".into(), html.clone());
            match crate::engine::save_export("docs-site.html", &html) {
                Ok(path) => {
                    state.modal_fields.insert("docsSitePath".into(), path.clone());
                    state_toast_and_log(state, "ok", format!("文档站点已生成: {path}"));
                }
                Err(error) => state.error = Some(error),
            }
            state.modal = "docs-site".into();
        }
        _ => {}
    }
}

fn unique_dom_id(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{}-{seq}", now_ms())
}

fn case_index_of(state: &WorkspaceSnapshot, id: &str) -> Option<usize> {
    state.snapshot.get("cases").and_then(Value::as_array)
        .and_then(|cases| cases.iter().position(|item| item.get("id").and_then(Value::as_str) == Some(id)))
}

fn case_snapshot(state: &WorkspaceSnapshot, id: &str) -> Option<Value> {
    state.snapshot.get("cases").and_then(Value::as_array)
        .and_then(|cases| cases.iter().find(|item| item.get("id").and_then(Value::as_str) == Some(id)).cloned())
}

fn open_case_tab(state: &mut WorkspaceSnapshot, case_id: &str) {
    let Some(case) = case_snapshot(state, case_id) else { return; };
    let tab_id = format!("case:{case_id}");
    let name = case.get("name").and_then(Value::as_str).unwrap_or("用例").to_string();
    let request = case.get("request").cloned().unwrap_or_else(|| default_draft("", "用例", "GET"));
    let method = request.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
    state.selected_case = Some(case_id.to_string());
    if let Some(index) = state.tabs.iter().position(|tab| tab.id == tab_id) {
        stash_active_draft(state);
        let draft = state.tab_drafts.get(&tab_id).cloned().unwrap_or_else(|| draft_from_request(&request));
        state.active_tab = Some(tab_id.clone());
        state.draft = draft;
        let tab = &mut state.tabs[index];
        tab.name = name;
        tab.method = method;
        tab.frozen = false;
        recompute_preview(state);
    } else {
        open_new_tab(state, tab_id, "case", &name, &method, draft_from_request(&request), false);
        if let Some(tab) = state.tabs.last_mut() {
            tab.frozen = false;
        }
    }
    state.view = "cases".into();
}

/// Persist a request documentation object into the collection item (and any
/// open draft) without bumping `updatedAt`/`contentUpdatedAt`, so doc edits
/// never mark cases stale (Web `updateDoc` / `patchDoc`).
fn persist_doc_for_request(state: &mut WorkspaceSnapshot, request_id: &str, doc: &Value) {
    if request_id.is_empty() {
        return;
    }
    ensure_arrays(&mut state.snapshot);
    if let Some(collections) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut) {
        'outer: for collection in collections.iter_mut() {
            if let Some(items) = collection.get_mut("items").and_then(Value::as_array_mut)
                && let Some(item) = items.iter_mut().find(|row| row.get("id").and_then(Value::as_str) == Some(request_id)) {
                    item["doc"] = doc.clone();
                    break 'outer;
                }
        }
    }
    for draft in state.tab_drafts.values_mut() {
        if draft.get("id").and_then(Value::as_str) == Some(request_id) {
            draft["doc"] = doc.clone();
        }
    }
    if state.draft.get("id").and_then(Value::as_str) == Some(request_id) {
        state.draft["doc"] = doc.clone();
        if let Some(active) = state.active_tab.clone() {
            state.tab_drafts.insert(active, state.draft.clone());
        }
    }
}

fn update_doc_state(state: &mut WorkspaceSnapshot, doc: Value) {
    let id = state.draft.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    state.draft["doc"] = doc.clone();
    if let Some(active) = state.active_tab.clone() {
        state.tab_drafts.insert(active, state.draft.clone());
    }
    persist_doc_for_request(state, &id, &doc);
}

fn patch_doc_responses(state: &mut WorkspaceSnapshot, update: impl FnOnce(&mut Vec<Value>)) {
    let mut doc = crate::ui::doc_model::doc_of(&state.draft);
    let mut responses = doc.get("responses").and_then(Value::as_array).cloned().unwrap_or_default();
    update(&mut responses);
    if let Some(obj) = doc.as_object_mut() {
        obj.insert("responses".into(), Value::Array(responses));
        obj.insert("updatedAt".into(), json!(now_ms()));
    }
    update_doc_state(state, doc);
}

fn apply_api_doc_op(state: &mut WorkspaceSnapshot, payload: &Value) {
    ensure_arrays(&mut state.snapshot);
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default();
    let str_at = |key: &str| payload.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let now = now_ms();
    match op {
        "update" => {
            let mut doc = crate::ui::doc_model::doc_of(&state.draft);
            if let (Some(target), Some(patch)) = (doc.as_object_mut(), payload.as_object()) {
                for (key, value) in patch {
                    if key == "op" { continue; }
                    target.insert(key.clone(), value.clone());
                }
                target.insert("updatedAt".into(), json!(now));
            }
            if payload.get("description").is_some() {
                state.modal_fields.remove("docs.editingDesc");
                state.modal_fields.remove("docs.descDraft");
            }
            update_doc_state(state, doc);
        }
        "update-param-meta" => {
            let key = str_at("key");
            let mut doc = crate::ui::doc_model::doc_of(&state.draft);
            let mut current = doc.get("paramMeta").and_then(Value::as_object)
                .and_then(|map| map.get(&key)).and_then(Value::as_object).cloned()
                .unwrap_or_default();
            if let Some(patch) = payload.get("patch").and_then(Value::as_object) {
                for (field, value) in patch {
                    current.insert(field.clone(), value.clone());
                }
            }
            if let Some(obj) = doc.as_object_mut() {
                let meta = obj.entry("paramMeta").or_insert_with(|| json!({}));
                if !meta.is_object() {
                    *meta = json!({});
                }
                if let Some(map) = meta.as_object_mut() {
                    map.insert(key, Value::Object(current));
                }
                obj.insert("updatedAt".into(), json!(now));
            }
            update_doc_state(state, doc);
        }
        "save-example" => {
            let base = crate::ui::doc_model::doc_of(&state.draft);
            let result = match state.response.clone() {
                Some(response) => {
                    let status = response.get("status").and_then(Value::as_u64).unwrap_or(0);
                    let name = if str_at("name").trim().is_empty() {
                        format!("示例 {status}")
                    } else {
                        str_at("name").trim().to_string()
                    };
                    let description = str_at("description");
                    match crate::ui::doc_model::build_response_example(
                        &response, &base, &name, &description, now, unique_dom_id("ex"),
                    ) {
                        crate::ui::doc_model::BuiltExample::Added { doc, .. } => {
                            update_doc_state(state, doc);
                            "added"
                        }
                        crate::ui::doc_model::BuiltExample::Duplicate => "duplicate",
                    }
                }
                None => "missing",
            };
            let hint = crate::ui::doc_model::response_example_hint(result, "doc");
            state.modal_fields.insert("docs.hint".into(), hint.clone());
            toast(state, if result == "added" { "ok" } else { "warn" }, hint);
        }
        "save-case-example" => {
            let case_id = str_at("caseId");
            let case = case_snapshot(state, &case_id);
            let response = state.response.clone();
            let result = match (case.as_ref(), response.as_ref()) {
                (Some(case_item), Some(response)) => {
                    let request_id = case_item.get("requestId").and_then(Value::as_str).unwrap_or_default().to_string();
                    match find_request(&state.snapshot, &request_id).cloned() {
                        Some(request) => {
                            let base = crate::ui::doc_model::doc_of(&request);
                            let status = response.get("status").and_then(Value::as_u64).unwrap_or(0);
                            let case_name = case_item.get("name").and_then(Value::as_str).unwrap_or("用例");
                            let result = crate::ui::doc_model::build_response_example(
                                response, &base, &format!("示例 {status}"),
                                &format!("来自用例「{case_name}」"), now, unique_dom_id("ex"),
                            );
                            match result {
                                crate::ui::doc_model::BuiltExample::Added { doc, .. } => {
                                    persist_doc_for_request(state, &request_id, &doc);
                                    "added"
                                }
                                crate::ui::doc_model::BuiltExample::Duplicate => "duplicate",
                            }
                        }
                        None => "missing",
                    }
                }
                _ => "missing",
            };
            let hint = crate::ui::doc_model::response_example_hint(result, "case");
            state.modal_fields.insert("docs.hint".into(), hint.clone());
            toast(state, if result == "added" { "ok" } else { "warn" }, hint);
        }
        "update-example" => {
            let example_id = str_at("id");
            let patch = payload.get("patch").and_then(Value::as_object).cloned().unwrap_or_default();
            let mut doc = crate::ui::doc_model::doc_of(&state.draft);
            if let Some(obj) = doc.as_object_mut() {
                if let Some(responses) = obj.get_mut("responses").and_then(Value::as_array_mut) {
                    for example in responses.iter_mut() {
                        if example.get("id").and_then(Value::as_str) == Some(example_id.as_str())
                            && let Some(target) = example.as_object_mut() {
                                for (field, value) in &patch {
                                    target.insert(field.clone(), value.clone());
                                }
                            }
                    }
                }
                obj.insert("updatedAt".into(), json!(now));
            }
            if patch.contains_key("body") {
                state.modal_fields.remove("docs.editingBody");
                state.modal_fields.remove("docs.bodyDraft");
            }
            update_doc_state(state, doc);
        }
        "delete-example" => {
            let example_id = str_at("id");
            let mut doc = crate::ui::doc_model::doc_of(&state.draft);
            if let Some(obj) = doc.as_object_mut() {
                if let Some(responses) = obj.get_mut("responses").and_then(Value::as_array_mut) {
                    responses.retain(|example| example.get("id").and_then(Value::as_str) != Some(example_id.as_str()));
                }
                obj.insert("updatedAt".into(), json!(now));
            }
            update_doc_state(state, doc);
        }
        "add-param" => {
            let example_id = str_at("exampleId");
            let location = if str_at("location") == "header" { "header" } else { "body" };
            let new_row = crate::ui::doc_model::empty_response_param(location, unique_dom_id("rparam"));
            patch_doc_responses(state, |responses| {
                for example in responses.iter_mut() {
                    if example.get("id").and_then(Value::as_str) == Some(example_id.as_str()) {
                        let mut params = crate::ui::doc_model::normalize_response_params(example.get("params"));
                        params.push(new_row.clone());
                        example["params"] = Value::Array(params);
                    }
                }
            });
        }
        "update-param" => {
            let example_id = str_at("exampleId");
            let param_id = str_at("paramId");
            let patch = payload.get("patch").and_then(Value::as_object).cloned().unwrap_or_default();
            patch_doc_responses(state, |responses| {
                for example in responses.iter_mut() {
                    if example.get("id").and_then(Value::as_str) == Some(example_id.as_str()) {
                        let mut params = crate::ui::doc_model::normalize_response_params(example.get("params"));
                        for row in params.iter_mut() {
                            if row.get("id").and_then(Value::as_str) == Some(param_id.as_str())
                                && let Some(target) = row.as_object_mut() {
                                    for (field, value) in &patch {
                                        target.insert(field.clone(), value.clone());
                                    }
                                }
                        }
                        example["params"] = Value::Array(params);
                    }
                }
            });
        }
        "delete-param" => {
            let example_id = str_at("exampleId");
            let param_id = str_at("paramId");
            patch_doc_responses(state, |responses| {
                for example in responses.iter_mut() {
                    if example.get("id").and_then(Value::as_str) == Some(example_id.as_str()) {
                        let params: Vec<Value> = crate::ui::doc_model::normalize_response_params(example.get("params"))
                            .into_iter()
                            .filter(|row| row.get("id").and_then(Value::as_str) != Some(param_id.as_str()))
                            .collect();
                        example["params"] = Value::Array(params);
                    }
                }
            });
        }
        "generate-params" => {
            let example_id = str_at("exampleId");
            let doc = crate::ui::doc_model::doc_of(&state.draft);
            let example = doc.get("responses").and_then(Value::as_array)
                .and_then(|responses| responses.iter().find(|item| item.get("id").and_then(Value::as_str) == Some(example_id.as_str())))
                .cloned();
            if let Some(example) = example {
                let existing = crate::ui::doc_model::normalize_response_params(example.get("params"));
                let body = example.get("body").and_then(Value::as_str).unwrap_or("");
                let content_type = example.get("contentType").and_then(Value::as_str).unwrap_or("application/json");
                let derived = crate::ui::doc_model::derive_response_params(body, content_type);
                let keys: HashSet<String> = existing.iter().map(|row| format!(
                    "{}:{}",
                    row.get("location").and_then(Value::as_str).unwrap_or("body"),
                    row.get("name").and_then(Value::as_str).unwrap_or(""),
                )).collect();
                let added = derived.iter().filter(|row| {
                    let key = format!(
                        "{}:{}",
                        row.get("location").and_then(Value::as_str).unwrap_or("body"),
                        row.get("name").and_then(Value::as_str).unwrap_or(""),
                    );
                    !keys.contains(&key)
                }).count();
                if !derived.is_empty() {
                    let merged = crate::ui::doc_model::merge_response_params(&existing, &derived);
                    patch_doc_responses(state, |responses| {
                        for item in responses.iter_mut() {
                            if item.get("id").and_then(Value::as_str) == Some(example_id.as_str()) {
                                item["params"] = Value::Array(merged.clone());
                            }
                        }
                    });
                }
                state.modal_fields.insert("docs.paramHint".into(), added.to_string());
            }
        }
        "save-as-case" => {
            let request_id = state.draft.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let draft_name = state.draft.get("name").and_then(Value::as_str).unwrap_or("未命名请求").to_string();
            let name = if str_at("name").trim().is_empty() {
                format!("{draft_name} 用例")
            } else {
                str_at("name").trim().to_string()
            };
            let now = now_ms();
            let mut case = crate::case_tools::new_case_from_request(
                &state.draft, &name, "正向",
                unique_dom_id("case"), unique_dom_id("req"), now,
            );
            case["requestId"] = json!(request_id);
            let case_id = case.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            if let Some(cases) = state.snapshot.get_mut("cases").and_then(Value::as_array_mut) {
                cases.push(case);
            }
            state.selected_case = Some(case_id);
            toast(state, "ok", "已保存为用例");
        }
        _ => {}
    }
}

fn apply_case_op(state: &mut WorkspaceSnapshot, payload: &Value) {
    ensure_arrays(&mut state.snapshot);
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default();
    let str_at = |key: &str| payload.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    match op {
        "create" => {
            let now = now_ms();
            let requested_id = str_at("requestId");
            let source = if let Some(request) = payload.get("request").filter(|value| value.is_object()) {
                request.clone()
            } else if requested_id.is_empty() {
                state.draft.clone()
            } else {
                find_request(&state.snapshot, &requested_id).cloned()
                    .or_else(|| (state.draft.get("id").and_then(Value::as_str) == Some(requested_id.as_str())).then(|| state.draft.clone()))
                    .unwrap_or_else(|| state.draft.clone())
            };
            let source_id = source.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let request_id = if requested_id.is_empty() { source_id } else { requested_id };
            let default_name = format!(
                "{} 用例",
                source.get("name").and_then(Value::as_str).unwrap_or("未命名请求"),
            );
            let requested_name = str_at("name");
            let name = if requested_name.trim().is_empty() { default_name } else { requested_name.trim().to_string() };
            let requested_group = str_at("group");
            let group = if requested_group.trim().is_empty() { "正向".to_string() } else { requested_group.trim().to_string() };
            let mut case = crate::case_tools::new_case_from_request(
                &source, &name, &group,
                unique_dom_id("case"), unique_dom_id("req"), now,
            );
            case["requestId"] = json!(request_id);
            if payload.get("description").is_some() {
                case["description"] = json!(str_at("description"));
            } else {
                case["description"] = json!("");
            }
            if let Some(expected) = payload.get("expectedStatus") {
                if expected.is_u64() {
                    case["expectedStatus"] = expected.clone();
                } else if expected.is_null() {
                    case["expectedStatus"] = Value::Null;
                }
            }
            case["enabled"] = json!(payload.get("enabled").and_then(Value::as_bool).unwrap_or(true));
            case["runHistory"] = json!([]);
            let id = case.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            if let Some(cases) = state.snapshot.get_mut("cases").and_then(Value::as_array_mut) {
                cases.push(case);
            }
            state.selected_case = Some(id.clone());
            state.modal.clear();
            toast(state, "ok", "已新建用例");
            let should_open = payload.get("open").and_then(Value::as_bool).unwrap_or(false)
                || payload.get("open").and_then(Value::as_str) == Some("1");
            if should_open {
                open_case_tab(state, &id);
            }
        }
        "update" => {
            let id = str_at("id");
            if let Some(index) = case_index_of(state, &id) {
                let now = now_ms();
                if let Some(cases) = state.snapshot.get_mut("cases").and_then(Value::as_array_mut) {
                    let case = &mut cases[index];
                    let name = str_at("name");
                    if !name.trim().is_empty() { case["name"] = json!(name.trim()); }
                    let group = str_at("group");
                    if !group.trim().is_empty() { case["group"] = json!(group.trim()); }
                    if payload.get("description").is_some() { case["description"] = json!(str_at("description")); }
                    if let Some(expected) = payload.get("expectedStatus") {
                        if expected.is_u64() { case["expectedStatus"] = expected.clone(); }
                        else if expected.is_null() { case["expectedStatus"] = Value::Null; }
                    }
                    if let Some(enabled) = payload.get("enabled").and_then(Value::as_bool) {
                        case["enabled"] = json!(enabled);
                    }
                    if let Some(request) = payload.get("request").cloned() {
                        let mut request = request;
                        if !request.is_object() {
                            request = state.draft.clone();
                        }
                        if let Some(obj) = request.as_object_mut() {
                            obj.insert("updatedAt".into(), json!(0));
                            obj.remove("doc");
                        }
                        case["request"] = request;
                    }
                    case["updatedAt"] = json!(now);
                }
                if let Some(request) = payload.get("request").cloned() {
                    let tab_id = format!("case:{id}");
                    let name = state.snapshot.get("cases").and_then(Value::as_array).and_then(|cases| cases.get(index))
                        .and_then(|case| case.get("name")).and_then(Value::as_str).unwrap_or("用例").to_string();
                    let method = request.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
                    if let Some(tab) = state.tabs.iter_mut().find(|tab| tab.id == tab_id) {
                        tab.name = name;
                        tab.method = method;
                        tab.dirty = false;
                        if state.active_tab.as_deref() == Some(tab_id.as_str()) {
                            let mut draft = draft_from_request(&request);
                            if let Some(obj) = draft.as_object_mut() {
                                obj.insert("updatedAt".into(), json!(now));
                            }
                            state.draft = draft.clone();
                            state.tab_drafts.insert(tab_id, draft.clone());
                        }
                    }
                }
            }
            state.modal.clear();
        }
        "delete" => {
            let id = str_at("id");
            let mut removed = None;
            if let Some(cases) = state.snapshot.get_mut("cases").and_then(Value::as_array_mut)
                && let Some(index) = cases.iter().position(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str())) {
                    removed = Some(cases.remove(index));
                }
            if let Some(case_item) = removed {
                push_trash(state, json!({ "kind": "case", "caseItem": case_item }));
            }
            if state.selected_case.as_deref() == Some(id.as_str()) {
                state.selected_case = None;
            }
            let tab_id = format!("case:{id}");
            if state.tabs.iter().any(|tab| tab.id == tab_id) {
                close_tab(state, &tab_id, true);
            }
            state.modal.clear();
        }
        "duplicate" => {
            let id = str_at("id");
            if let Some(source) = case_snapshot(state, &id) {
                let now = now_ms();
                let mut copy = source.clone();
                let copy_id = unique_dom_id("case");
                if let Some(obj) = copy.as_object_mut() {
                    let source_name = source.get("name").and_then(Value::as_str).unwrap_or("用例");
                    obj.insert("id".into(), json!(copy_id));
                    obj.insert("name".into(), json!(format!("{source_name} 副本")));
                    obj.insert("createdAt".into(), json!(now));
                    obj.insert("updatedAt".into(), json!(now));
                    obj.remove("lastRun");
                    obj.remove("runHistory");
                }
                if let Some(cases) = state.snapshot.get_mut("cases").and_then(Value::as_array_mut) {
                    cases.push(copy);
                }
                state.selected_case = Some(copy_id);
                toast(state, "ok", "已复制用例");
            }
            state.modal.clear();
        }
        "sync" => {
            let id = str_at("id");
            if let Some(case_item) = case_snapshot(state, &id) {
                let request_id = case_item.get("requestId").and_then(Value::as_str).unwrap_or_default().to_string();
                if let Some(request) = find_request(&state.snapshot, &request_id).cloned() {
                    let merged = crate::case_tools::sync_case_from_request(&case_item, &request, now_ms());
                    if let Some(index) = case_index_of(state, &id)
                        && let Some(cases) = state.snapshot.get_mut("cases").and_then(Value::as_array_mut) {
                            cases[index] = merged.clone();
                        }
                    let tab_id = format!("case:{id}");
                    let request_copy = merged.get("request").cloned().unwrap_or_else(|| request.clone());
                    if state.tabs.iter().any(|tab| tab.id == tab_id) {
                        let draft = draft_from_request(&request_copy);
                        state.tab_drafts.insert(tab_id.clone(), draft.clone());
                        if state.active_tab.as_deref() == Some(tab_id.as_str()) {
                            state.draft = draft;
                            recompute_preview(state);
                        }
                    } else if state.draft.get("id").and_then(Value::as_str) == request_copy.get("id").and_then(Value::as_str) {
                        state.draft = draft_from_request(&request_copy);
                        if let Some(active) = state.active_tab.clone() {
                            state.tab_drafts.insert(active, state.draft.clone());
                        }
                        recompute_preview(state);
                    }
                    toast(state, "ok", "已从接口同步用例请求");
                }
            }
            state.modal.clear();
        }
        "save-example" => {
            let case_id = str_at("id");
            apply_api_doc_op(state, &json!({ "op": "save-case-example", "caseId": case_id }));
        }
        "select" | "open" => {
            let id = str_at("id");
            open_case_tab(state, &id);
        }
        "edit" => {
            let id = str_at("id");
            if payload.get("name").is_some() || payload.get("expectedStatus").is_some() || payload.get("group").is_some() {
                let mut update = payload.clone();
                update["op"] = json!("update");
                apply_case_op(state, &update);
            } else {
                state.selected_case = Some(id);
            }
        }
        _ => {}
    }
}

async fn apply_case_run(state: &mut WorkspaceSnapshot, case_id: &str) {
    match run_case(state, case_id).await {
        Some(result) => {
            let ok = result.get("ok").and_then(Value::as_bool).unwrap_or(false);
            toast(state, if ok { "ok" } else { "warn" }, format!("用例{}", if ok { "通过" } else { "失败" }));
        }
        None => state.error = Some("用例不存在".into()),
    }
}

async fn apply_case_run_batch(state: &mut WorkspaceSnapshot, payload: &Value) {
    let ids: Vec<String> = payload.get("ids").and_then(Value::as_array).map(|arr| {
        arr.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()
    }).unwrap_or_else(|| {
        state.snapshot.get("cases").and_then(Value::as_array).map(|cases| {
            cases.iter().filter(|case| case.get("enabled").and_then(Value::as_bool).unwrap_or(true))
                .filter_map(|case| case.get("id").and_then(Value::as_str).map(str::to_string))
                .collect()
        }).unwrap_or_default()
    });
    let mut items = Vec::new();
    let mut passed = 0u64;
    let mut failed = 0u64;
    for id in &ids {
        match run_case(state, id).await {
            Some(result) => {
                let ok = result.get("ok").and_then(Value::as_bool).unwrap_or(false);
                if ok { passed += 1; } else { failed += 1; }
                items.push(json!({ "id": id, "ok": ok, "result": result }));
            }
            None => {
                failed += 1;
                items.push(json!({ "id": id, "ok": false, "error": "用例不存在" }));
            }
        }
    }
    state.batch_result = Some(json!({
        "kind": "case-batch", "total": ids.len(), "passed": passed, "failed": failed, "items": items,
    }));
    toast(state, if failed == 0 { "ok" } else { "warn" }, format!("批量运行完成：{passed} 通过 / {failed} 失败"));
}

fn payload_has_any(payload: &Value, keys: &[&str]) -> bool {
    keys.iter().any(|key| payload.get(*key).is_some())
}

fn parse_step_repeat_update(payload: &Value) -> Result<Option<Option<Value>>, String> {
    if !payload_has_any(payload, &["repeatCount", "repeatOver", "repeatItemVar", "repeatIndexVar"]) {
        return Ok(None);
    }
    let text = |key: &str| payload.get(key).and_then(Value::as_str).unwrap_or_default();
    Ok(Some(parse_repeat_fields(
        text("repeatCount"), text("repeatOver"), text("repeatItemVar"), text("repeatIndexVar"),
    )?))
}

fn parse_step_condition_update(payload: &Value) -> Result<Option<Option<Value>>, String> {
    if !payload_has_any(payload, &["conditionVar", "conditionOp", "conditionValue"]) {
        return Ok(None);
    }
    let text = |key: &str| payload.get(key).and_then(Value::as_str).unwrap_or_default();
    Ok(Some(parse_condition_fields(
        text("conditionVar"), text("conditionOp"), text("conditionValue"),
    )?))
}

fn apply_step_meta(step: &mut Value, repeat: Option<Option<Value>>, condition: Option<Option<Value>>) {
    if let Some(value) = repeat {
        match value {
            Some(value) => step["repeat"] = value,
            None => { if let Some(object) = step.as_object_mut() { object.remove("repeat"); } }
        }
    }
    if let Some(value) = condition {
        match value {
            Some(value) => step["condition"] = value,
            None => { if let Some(object) = step.as_object_mut() { object.remove("condition"); } }
        }
    }
}

fn parse_db_step_config(existing: Option<&Value>, payload: &Value) -> Result<Value, String> {
    let text = |key: &str| payload.get(key).and_then(Value::as_str);
    let existing_text = |key: &str| existing.and_then(|db| db.get(key)).and_then(Value::as_str);
    let existing_array = |key: &str| existing.and_then(|db| db.get(key)).and_then(Value::as_array)
        .map(|rows| rows.iter().map(|row| json!(row)).collect::<Vec<_>>());
    let url = match text("dbUrl") {
        Some(url) => url.to_string(),
        None => existing_text("url").unwrap_or_default().to_string(),
    };
    let sql = match text("dbSql").or_else(|| text("sql")) {
        Some(sql) => sql.to_string(),
        None => existing_text("sql").unwrap_or_default().to_string(),
    };
    let mode = match text("dbMode").map(str::trim).filter(|mode| !mode.is_empty()) {
        Some("query") => "query",
        Some("execute") => "execute",
        Some(other) => return Err(format!("数据库步骤模式无效：{other}")),
        None => existing_text("mode").unwrap_or("query"),
    };
    let existing_rows = existing.and_then(|db| db.get("maxRows")).and_then(Value::as_u64).unwrap_or(100);
    let max_rows = match text("dbMaxRows").map(str::trim).filter(|value| !value.is_empty()) {
        Some(raw) => {
            let parsed = raw.parse::<u64>().map_err(|_| format!("数据库最大行数无效：{raw}"))?;
            if !(1..=100_000).contains(&parsed) {
                return Err("数据库最大行数必须在 1-100000 之间".into());
            }
            parsed
        }
        None => existing_rows,
    };
    let extracts = match text("dbExtracts") {
        Some(raw) => parse_db_extracts_text(raw)?,
        None => existing_array("extracts").unwrap_or_default(),
    };
    let asserts = match text("dbAsserts") {
        Some(raw) => parse_db_asserts_text(raw)?,
        None => existing_array("asserts").unwrap_or_default(),
    };
    let mut config = serde_json::Map::new();
    config.insert("url".into(), json!(url));
    config.insert("sql".into(), json!(sql));
    config.insert("mode".into(), json!(mode));
    config.insert("maxRows".into(), json!(max_rows));
    config.insert("extracts".into(), json!(extracts));
    config.insert("asserts".into(), json!(asserts));
    let connection_id = match text("dbConnectionId") {
        Some(id) => id.trim().to_string(),
        None => existing_text("connectionId").unwrap_or_default().trim().to_string(),
    };
    if !connection_id.is_empty() {
        config.insert("connectionId".into(), json!(connection_id));
    }
    Ok(Value::Object(config))
}

fn apply_scenario_op(state: &mut WorkspaceSnapshot, payload: &Value) {
    ensure_arrays(&mut state.snapshot);
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default();
    let str_at = |key: &str| payload.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    match op {
        "create" => {
            let id = state.snapshot.get("scenarios").and_then(Value::as_array)
                .map(|rows| next_generated_id(rows, "scenario", state.generation))
                .unwrap_or_else(|| format!("scenario-{}", state.generation));
            let name = if str_at("name").is_empty() { format!("场景 {}", state.generation) } else { str_at("name") };
            let scenario = json!({
                "id": id, "name": name, "description": str_at("description"),
                "steps": [], "createdAt": now_ms(), "updatedAt": now_ms(), "runHistory": [],
            });
            if let Some(list) = state.snapshot.get_mut("scenarios").and_then(Value::as_array_mut) {
                list.push(scenario);
            }
            state.selected_scenario = Some(id);
            state.modal.clear();
        }
        "update" => {
            let id = str_at("id");
            if let Some(list) = state.snapshot.get_mut("scenarios").and_then(Value::as_array_mut)
                && let Some(scenario) = list.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str())) {
                    if !str_at("name").is_empty() { scenario["name"] = json!(str_at("name")); }
                    if payload.get("description").is_some() { scenario["description"] = json!(str_at("description")); }
                    scenario["updatedAt"] = json!(now_ms());
                }
            state.modal.clear();
        }
        "delete" => {
            let id = str_at("id");
            let mut removed = None;
            if let Some(list) = state.snapshot.get_mut("scenarios").and_then(Value::as_array_mut)
                && let Some(index) = list.iter().position(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str())) {
                    removed = Some(list.remove(index));
                }
            if let Some(scenario) = removed {
                push_trash(state, json!({ "kind": "scenario", "scenario": scenario }));
            }
            state.modal.clear();
        }
        "select" => {
            state.selected_scenario = Some(str_at("id"));
            state.view = "scenarios".into();
        }
        "add-step" => {
            let scenario_id = str_at("scenarioId");
            let kind = if str_at("kind").is_empty() { "inline".to_string() } else { str_at("kind") };
            let step_id = state.snapshot.get("scenarios").and_then(Value::as_array)
                .and_then(|scenarios| scenarios.iter()
                    .find(|item| item.get("id").and_then(Value::as_str) == Some(scenario_id.as_str())))
                .and_then(|scenario| scenario.get("steps"))
                .and_then(Value::as_array)
                .map(|steps| next_generated_id(steps, "step", state.generation))
                .unwrap_or_else(|| format!("step-{}", state.generation));
            let repeat_update = match parse_step_repeat_update(payload) {
                Ok(value) => value,
                Err(error) => { state.error = Some(error); return; }
            };
            let condition_update = match parse_step_condition_update(payload) {
                Ok(value) => value,
                Err(error) => { state.error = Some(error); return; }
            };
            let source = match kind.as_str() {
                "wait" => json!({ "kind": "wait", "ms": str_at("waitMs").parse::<u64>().unwrap_or(1000) }),
                "case" => json!({ "kind": "case", "caseId": str_at("caseId") }),
                "db" => {
                    let db = match parse_db_step_config(None, payload) {
                        Ok(value) => value,
                        Err(error) => { state.error = Some(error); return; }
                    };
                    json!({ "kind": "db", "db": db })
                }
                _ => {
                    let mut request = state.draft.clone();
                    if !str_at("url").is_empty() { request["url"] = json!(str_at("url")); }
                    if !str_at("method").is_empty() { request["method"] = json!(str_at("method").to_ascii_uppercase()); }
                    let name = str_at("name"); request["name"] = json!(if name.is_empty() { "步骤请求".to_string() } else { name });
                    json!({ "kind": "inline", "request": request })
                }
            };
            let mut step = json!({
                "id": step_id,
                "name": if str_at("name").is_empty() { "新步骤".to_string() } else { str_at("name") },
                "enabled": true, "source": source, "extracts": [], "continueOnFailure": false,
            });
            apply_step_meta(&mut step, repeat_update, condition_update);
            if let Some(list) = state.snapshot.get_mut("scenarios").and_then(Value::as_array_mut)
                && let Some(scenario) = list.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(scenario_id.as_str())) {
                    if let Some(steps) = scenario.get_mut("steps").and_then(Value::as_array_mut) {
                        steps.push(step);
                    }
                    scenario["updatedAt"] = json!(now_ms());
                }
            state.modal.clear();
        }
        "update-step" => {
            let scenario_id = str_at("scenarioId");
            let step_id = str_at("stepId");
            let kind = str_at("kind");
            let existing_step = state.snapshot.get("scenarios").and_then(Value::as_array)
                .and_then(|list| list.iter().find(|item| item.get("id").and_then(Value::as_str) == Some(scenario_id.as_str())))
                .and_then(|scenario| scenario.get("steps")).and_then(Value::as_array)
                .and_then(|steps| steps.iter().find(|item| item.get("id").and_then(Value::as_str) == Some(step_id.as_str())))
                .cloned();
            let repeat_update = match parse_step_repeat_update(payload) {
                Ok(value) => value,
                Err(error) => { state.error = Some(error); return; }
            };
            let condition_update = match parse_step_condition_update(payload) {
                Ok(value) => value,
                Err(error) => { state.error = Some(error); return; }
            };
            let db_update = if kind == "db" {
                let existing_db = existing_step.as_ref().and_then(|step| step.get("source")).and_then(|source| source.get("db"));
                match parse_db_step_config(existing_db, payload) {
                    Ok(value) => Some(value),
                    Err(error) => { state.error = Some(error); return; }
                }
            } else {
                None
            };
            let inline_request = if kind == "inline" {
                let mut request = existing_step.as_ref().and_then(|step| step.get("source"))
                    .and_then(|source| source.get("request")).cloned()
                    .unwrap_or_else(|| default_draft("", "步骤请求", "GET"));
                if !str_at("url").is_empty() { request["url"] = json!(str_at("url")); }
                if !str_at("method").is_empty() { request["method"] = json!(str_at("method")); }
                Some(request)
            } else {
                None
            };
            if let Some(list) = state.snapshot.get_mut("scenarios").and_then(Value::as_array_mut)
                && let Some(scenario) = list.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(scenario_id.as_str())) {
                    if let Some(steps) = scenario.get_mut("steps").and_then(Value::as_array_mut)
                        && let Some(step) = steps.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(step_id.as_str())) {
                            if !str_at("name").is_empty() { step["name"] = json!(str_at("name")); }
                            if let Some(enabled) = payload.get("enabled").and_then(Value::as_bool) {
                                step["enabled"] = json!(enabled);
                            }
                            if let Some(flag) = payload.get("continueOnFailure").and_then(Value::as_bool) {
                                step["continueOnFailure"] = json!(flag);
                            }
                            if !kind.is_empty() {
                                let source = match kind.as_str() {
                                    "wait" => json!({ "kind": "wait", "ms": str_at("waitMs").parse::<u64>().unwrap_or(1000) }),
                                    "case" => json!({ "kind": "case", "caseId": str_at("caseId") }),
                                    "db" => json!({ "kind": "db", "db": db_update.unwrap_or_else(|| json!({})) }),
                                    _ => json!({ "kind": "inline", "request": inline_request.unwrap_or_else(|| default_draft("", "步骤请求", "GET")) }),
                                };
                                step["source"] = source;
                            }
                            apply_step_meta(step, repeat_update, condition_update);
                        }
                    scenario["updatedAt"] = json!(now_ms());
                }
            state.modal.clear();
        }
        "move-step" => {
            let scenario_id = str_at("scenarioId");
            let step_id = str_at("stepId");
            let direction = str_at("direction");
            if let Some(list) = state.snapshot.get_mut("scenarios").and_then(Value::as_array_mut)
                && let Some(scenario) = list.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(scenario_id.as_str()))
                    && let Some(steps) = scenario.get_mut("steps").and_then(Value::as_array_mut)
                        && let Some(index) = steps.iter().position(|item| item.get("id").and_then(Value::as_str) == Some(step_id.as_str())) {
                            let target = match direction.as_str() {
                                "up" if index > 0 => Some(index - 1),
                                "down" if index + 1 < steps.len() => Some(index + 1),
                                _ => None,
                            };
                            if let Some(target) = target {
                                steps.swap(index, target);
                            }
                            scenario["updatedAt"] = json!(now_ms());
                        }
        }
        "clear-run" => {
            let raw_id = str_at("id");
            let scenario_id = if raw_id.is_empty() { str_at("scenarioId") } else { raw_id };
            if let Some(list) = state.snapshot.get_mut("scenarios").and_then(Value::as_array_mut)
                && let Some(scenario) = list.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(scenario_id.as_str()))
                    && let Some(object) = scenario.as_object_mut() {
                        object.remove("lastRun");
                    }
        }
        "set-dataset" => {
            let scenario_id = str_at("scenarioId");
            let csv = str_at("csv");
            let (columns, rows, warning) = parse_csv_dataset(&csv);
            if columns.is_empty() {
                state.error = Some(warning.unwrap_or_else(|| "数据集 CSV 无效".into()));
                return;
            }
            if let Some(list) = state.snapshot.get_mut("scenarios").and_then(Value::as_array_mut)
                && let Some(scenario) = list.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(scenario_id.as_str())) {
                    scenario["dataSet"] = json!({ "columns": columns, "rows": rows });
                    scenario["updatedAt"] = json!(now_ms());
                }
            if let Some(warning) = warning {
                toast(state, "warn", warning);
            }
            state.modal.clear();
        }
        "clear-dataset" => {
            let scenario_id = str_at("scenarioId");
            if let Some(list) = state.snapshot.get_mut("scenarios").and_then(Value::as_array_mut)
                && let Some(scenario) = list.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(scenario_id.as_str()))
                    && let Some(object) = scenario.as_object_mut() {
                        object.remove("dataSet");
                        object.insert("updatedAt".into(), json!(now_ms()));
                    }
            state.modal.clear();
        }
        "remove-step" => {
            let scenario_id = str_at("scenarioId");
            let step_id = str_at("stepId");
            if let Some(list) = state.snapshot.get_mut("scenarios").and_then(Value::as_array_mut)
                && let Some(scenario) = list.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(scenario_id.as_str()))
                    && let Some(steps) = scenario.get_mut("steps").and_then(Value::as_array_mut) {
                        steps.retain(|item| item.get("id").and_then(Value::as_str) != Some(step_id.as_str()));
                    }
            state.modal.clear();
        }
        "add-extract" => {
            let scenario_id = str_at("scenarioId");
            let step_id = str_at("stepId");
            let var_name = str_at("varName");
            let source = if str_at("source").is_empty() { "json".to_string() } else { str_at("source") };
            let path = str_at("path");
            if var_name.trim().is_empty() {
                state.error = Some("提取变量名不能为空".into());
                return;
            }
            if let Some(list) = state.snapshot.get_mut("scenarios").and_then(Value::as_array_mut)
                && let Some(scenario) = list.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(scenario_id.as_str()))
                    && let Some(steps) = scenario.get_mut("steps").and_then(Value::as_array_mut)
                        && let Some(step) = steps.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(step_id.as_str())) {
                            let extracts = field_mut(step, "extracts", || json!([]));
                            if let Some(rows) = extracts.as_array_mut() {
                                let extract_id = next_generated_id(rows, "extract", state.generation);
                                rows.push(json!({
                                    "id": extract_id,
                                    "varName": var_name, "source": source, "path": path,
                                }));
                            }
                        }
            state.modal.clear();
        }
        "remove-extract" => {
            let scenario_id = str_at("scenarioId");
            let step_id = str_at("stepId");
            let extract_id = str_at("extractId");
            if let Some(list) = state.snapshot.get_mut("scenarios").and_then(Value::as_array_mut)
                && let Some(scenario) = list.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(scenario_id.as_str()))
                    && let Some(steps) = scenario.get_mut("steps").and_then(Value::as_array_mut)
                        && let Some(step) = steps.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(step_id.as_str()))
                            && let Some(rows) = step.get_mut("extracts").and_then(Value::as_array_mut) {
                                rows.retain(|row| row.get("id").and_then(Value::as_str) != Some(extract_id.as_str()));
                            }
        }
        _ => {}
    }
}

fn apply_suite_op(state: &mut WorkspaceSnapshot, payload: &Value) {
    ensure_arrays(&mut state.snapshot);
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default();
    let str_at = |key: &str| payload.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    match op {
        "create" => {
            let id = state.snapshot.get("suites").and_then(Value::as_array)
                .map(|rows| next_generated_id(rows, "suite", state.generation))
                .unwrap_or_else(|| format!("suite-{}", state.generation));
            let name = if str_at("name").is_empty() { format!("套件 {}", state.generation) } else { str_at("name") };
            let suite = json!({
                "id": id, "name": name, "description": str_at("description"),
                "items": [], "createdAt": now_ms(), "updatedAt": now_ms(),
            });
            if let Some(list) = state.snapshot.get_mut("suites").and_then(Value::as_array_mut) {
                list.push(suite);
            }
            state.selected_suite = Some(id);
            state.modal.clear();
        }
        "update" => {
            let id = str_at("id");
            if let Some(list) = state.snapshot.get_mut("suites").and_then(Value::as_array_mut)
                && let Some(suite) = list.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str())) {
                    if !str_at("name").is_empty() { suite["name"] = json!(str_at("name")); }
                    if payload.get("description").is_some() { suite["description"] = json!(str_at("description")); }
                    suite["updatedAt"] = json!(now_ms());
                }
            state.modal.clear();
        }
        "delete" => {
            let id = str_at("id");
            if let Some(list) = state.snapshot.get_mut("suites").and_then(Value::as_array_mut) {
                list.retain(|item| item.get("id").and_then(Value::as_str) != Some(id.as_str()));
            }
            if state.selected_suite.as_deref() == Some(id.as_str()) {
                state.selected_suite = None;
            }
            state.modal.clear();
        }
        "select" => {
            state.selected_suite = Some(str_at("id"));
            state.view = "suites".into();
        }
        "add-item" => {
            let suite_id = str_at("suiteId");
            let kind = if str_at("kind").is_empty() { "case".to_string() } else { str_at("kind") };
            let ref_id = str_at("refId");
            if ref_id.is_empty() {
                state.error = Some("请选择要加入套件的用例或场景".into());
                return;
            }
            if let Some(list) = state.snapshot.get_mut("suites").and_then(Value::as_array_mut)
                && let Some(suite) = list.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(suite_id.as_str())) {
                    if let Some(items) = suite.get_mut("items").and_then(Value::as_array_mut) {
                        let item_id = next_generated_id(items, "suite-item", state.generation);
                        items.push(json!({
                            "id": item_id,
                            "kind": kind, "refId": ref_id,
                        }));
                    }
                    suite["updatedAt"] = json!(now_ms());
                }
            state.modal.clear();
        }
        "remove-item" => {
            let suite_id = str_at("suiteId");
            let item_id = str_at("itemId");
            if let Some(list) = state.snapshot.get_mut("suites").and_then(Value::as_array_mut)
                && let Some(suite) = list.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(suite_id.as_str()))
                    && let Some(items) = suite.get_mut("items").and_then(Value::as_array_mut) {
                        items.retain(|item| item.get("id").and_then(Value::as_str) != Some(item_id.as_str()));
                    }
        }
        "clear-run" => {
            let raw_id = str_at("id");
            let suite_id = if raw_id.is_empty() { str_at("suiteId") } else { raw_id };
            if let Some(list) = state.snapshot.get_mut("suites").and_then(Value::as_array_mut)
                && let Some(suite) = list.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(suite_id.as_str()))
                    && let Some(object) = suite.as_object_mut() {
                        object.remove("lastRun");
                    }
        }
        _ => {}
    }
}

async fn apply_suite_run(state: &mut WorkspaceSnapshot, payload: &Value) {
    let suite_id = payload.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    let suite = state.snapshot.get("suites").and_then(Value::as_array).and_then(|list| {
        list.iter().find(|item| item.get("id").and_then(Value::as_str) == Some(suite_id.as_str())).cloned()
    });
    let Some(suite) = suite else {
        state.error = Some("套件不存在".into());
        return;
    };
    let started = std::time::Instant::now();
    let items = suite.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut results = Vec::new();
    let mut passed = 0u64;
    let mut failed = 0u64;
    let mut skipped = 0u64;
    for item in &items {
        let kind = item.get("kind").and_then(Value::as_str).unwrap_or("case");
        let ref_id = item.get("refId").and_then(Value::as_str).unwrap_or_default().to_string();
        let item_id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let (name, result): (String, Option<Value>) = match kind {
            "scenario" => {
                let name = state.snapshot.get("scenarios").and_then(Value::as_array).and_then(|list| {
                    list.iter().find(|entry| entry.get("id").and_then(Value::as_str) == Some(ref_id.as_str()))
                }).and_then(|entry| entry.get("name").and_then(Value::as_str)).unwrap_or("场景").to_string();
                let result = run_scenario(state, &ref_id).await;
                (name, result)
            }
            _ => {
                let name = state.snapshot.get("cases").and_then(Value::as_array).and_then(|list| {
                    list.iter().find(|entry| entry.get("id").and_then(Value::as_str) == Some(ref_id.as_str()))
                }).and_then(|entry| entry.get("name").and_then(Value::as_str)).unwrap_or("用例").to_string();
                let result = run_case(state, &ref_id).await;
                (name, result)
            }
        };
        match result {
            Some(result) => {
                let failed_count = result.get("failed").and_then(Value::as_u64).unwrap_or(0);
                let ok = result.get("ok").and_then(Value::as_bool).unwrap_or(failed_count == 0);
                if ok { passed += 1; } else { failed += 1; }
                let error = result.get("error").and_then(Value::as_str).filter(|text| !text.is_empty())
                    .map(str::to_string)
                    .or_else(|| result.get("steps").and_then(Value::as_array).and_then(|steps| {
                        steps.iter().find_map(|step| {
                            step.get("error").and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_string)
                        })
                    }));
                results.push(json!({
                    "itemId": item_id, "kind": kind, "refId": ref_id, "name": name, "ok": ok,
                    "skipped": false,
                    "passed": result.get("passed").and_then(Value::as_u64).unwrap_or(0),
                    "failed": failed_count,
                    "timeMs": result.get("timeMs").and_then(Value::as_u64).unwrap_or(0),
                    "error": error.unwrap_or_default(),
                }));
            }
            None => {
                skipped += 1;
                results.push(json!({
                    "itemId": item_id, "kind": kind, "refId": ref_id, "name": name, "ok": false,
                    "skipped": true, "passed": 0, "failed": 0, "timeMs": 0, "error": "引用不存在",
                }));
            }
        }
    }
    let summary = json!({
        "at": now_ms(), "total": items.len(), "passed": passed, "failed": failed,
        "skipped": skipped, "timeMs": started.elapsed().as_millis() as u64, "items": results,
    });
    if let Some(list) = state.snapshot.get_mut("suites").and_then(Value::as_array_mut)
        && let Some(target) = list.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(suite_id.as_str())) {
            target["lastRun"] = summary.clone();
            let history = field_mut(target, "runHistory", || json!([]));
            if let Some(rows) = history.as_array_mut() {
                rows.insert(0, summary.clone());
                rows.truncate(10);
            }
        }
    state.batch_result = Some(json!({ "kind": "suite", "suiteId": suite_id, "summary": summary }));
    toast(state, if failed == 0 { "ok" } else { "warn" }, format!("套件运行完成：{passed} 通过 / {failed} 失败 / {skipped} 跳过"));
}

fn apply_delete_body_item(state: &mut WorkspaceSnapshot, id: &str) {
    if active_tab_frozen(state) {
        return;
    }
    modify_draft(state, |draft| {
        if let Some(items) = draft.get_mut("body").and_then(|b| b.get_mut("items")).and_then(Value::as_array_mut) {
            items.retain(|item| item.get("id").and_then(Value::as_str) != Some(id));
        }
    });
}

fn update_settings(state: &mut WorkspaceSnapshot, key: &str, value: &str) {
    ensure_arrays(&mut state.snapshot);
    if key == "theme" {
        if value == "dark" || value == "light" {
            state.theme = value.to_string();
            state.snapshot["theme"] = json!(value);
        }
        return;
    }
    if key == "lang" {
        let next = if value == "en" { "en" } else { "zh" };
        state.lang = next.to_string();
        if !state.snapshot.is_object() { state.snapshot = json!({}); }
        let Some(settings) = state.snapshot.as_object_mut()
            .map(|obj| obj.entry("settings").or_insert_with(|| json!({})))
        else { return; };
        if !settings.is_object() {
            *settings = json!({});
        }
        settings["language"] = json!(next);
        return;
    }
    let (absolute, key) = match key.strip_prefix("set:") {
        Some(rest) => (true, rest),
        None => (false, key),
    };
    // Web `setSseMergeConfig`: SSE merge settings live as one object
    // `settings.sseMerge = { mode, jsonPath, reasoningPath }`.
    if let Some(field) = key.strip_prefix("sseMerge.") {
        let current = state.snapshot.get("settings").cloned().unwrap_or_else(|| json!({}));
        let mut config = crate::ui::sse::SseMergeConfig::from_settings(Some(&current));
        match field {
            "mode" => {
                let mode = value.trim();
                if crate::ui::sse::SSE_MODES.iter().any(|(id, _, _)| *id == mode) {
                    config.mode = mode.to_string();
                } else {
                    state.error = Some(format!("不支持的 SSE 合并模式：{mode}"));
                    return;
                }
            }
            "jsonPath" => config.json_path = value.to_string(),
            "reasoningPath" => config.reasoning_path = value.to_string(),
            _ => return,
        }
        if !state.snapshot.is_object() { state.snapshot = json!({}); }
        let Some(settings) = state.snapshot.as_object_mut()
            .map(|obj| obj.entry("settings").or_insert_with(|| json!({})))
        else { return; };
        if !settings.is_object() {
            *settings = json!({});
        }
        if let Some(obj) = settings.as_object_mut() {
            obj.insert("sseMerge".into(), config.to_value());
        }
        return;
    }
    let bool_keys = ["followRedirects", "verifyTls", "manageCookies", "httpVersionAuto"];
    let number_keys = [
        "scriptTimeoutMs", "maxResponseBytes", "maxRequestBodyBytes", "inlineBodyBytes",
        "maxBodySpoolBytes", "maxWorkspaceBytes", "autoSyncMinutes",
    ];
    if !state.snapshot.is_object() { state.snapshot = json!({}); }
    let Some(settings) = state.snapshot.as_object_mut()
        .map(|obj| obj.entry("settings").or_insert_with(|| json!({})))
    else { return; };
    if !settings.is_object() {
        *settings = json!({});
    }
    let mut validation_error: Option<String> = None;
    let Some(obj) = settings.as_object_mut() else { return };
    if key == "timeoutSecs" {
        let current = obj.get("timeoutSecs").and_then(Value::as_u64).unwrap_or(30);
        if absolute {
            match value.trim().parse::<i64>() {
                Ok(next) => { obj.insert("timeoutSecs".into(), json!(next.clamp(1, 300))); }
                Err(_) => validation_error = Some("超时时间必须是 1–300 的整数秒".into()),
            }
        } else {
            match value.trim().parse::<i64>() {
                Ok(delta) => {
                    let next = current.saturating_add_signed(delta).clamp(1, 300);
                    obj.insert("timeoutSecs".into(), json!(next));
                }
                Err(_) => validation_error = Some("超时时间增量必须是整数秒".into()),
            }
        }
    } else if key == "httpVersion" {
        let next = value.trim();
        if matches!(next, "auto" | "http1" | "http2" | "http3") {
            obj.insert("httpVersion".into(), json!(next));
        } else {
            validation_error = Some(format!("不支持的 HTTP 版本：{next}（可选 auto / http1 / http2 / http3）"));
        }
    } else if bool_keys.contains(&key) {
        let parsed = matches!(value.trim(), "true" | "1" | "on");
        obj.insert(key.into(), json!(parsed));
    } else if number_keys.contains(&key) {
        if absolute {
            match value.trim().parse::<u64>() {
                Ok(parsed) => { obj.insert(key.into(), json!(parsed)); }
                Err(_) => { obj.insert(key.into(), json!(value)); }
            }
        } else if let Ok(parsed) = value.trim().parse::<u64>() {
            obj.insert(key.into(), json!(parsed));
        }
    } else {
        obj.insert(key.into(), json!(value));
    }
    if let Some(message) = validation_error {
        state.error = Some(message);
    }
}


/// Draft keys edited in the settings center (Web `Draft`). Text/number values
/// are held in `modal_fields["settingDraft.<key>"]` and only written to the
/// workspace snapshot when the footer Done / a sub-action flushes the draft.
const SETTINGS_DRAFT_DEFAULTS: &[(&str, &str)] = &[
    ("timeoutSecs", "30"),
    ("scriptTimeoutMs", "2000"),
    ("httpVersion", "auto"),
    ("followRedirects", "true"),
    ("verifyTls", "true"),
    ("manageCookies", "true"),
    ("proxyUrl", ""),
    ("aiBaseUrl", ""),
    ("aiApiKey", ""),
    ("aiModel", ""),
    ("globalPreScript", ""),
    ("globalPostScript", ""),
    ("autoSyncMinutes", "5"),
    ("cloudBaseUrl", ""),
];

/// Web edits the five limits in MiB; the snapshot stores bytes.
const LIMIT_MIB_DRAFT: &[(&str, &str, &str)] = &[
    ("maxResponseMib", "maxResponseBytes", "10"),
    ("maxRequestBodyMib", "maxRequestBodyBytes", "5"),
    ("inlineBodyMib", "inlineBodyBytes", "0.25"),
    ("maxBodySpoolMib", "maxBodySpoolBytes", "256"),
    ("maxWorkspaceMib", "maxWorkspaceBytes", "64"),
];

const MIB: f64 = 1024.0 * 1024.0;

fn compact_number(value: f64) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let rounded = value.round();
    if (value - rounded).abs() < 1e-9 {
        format!("{}", rounded as i64)
    } else {
        let mut text = format!("{value:.4}");
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
        text
    }
}

fn settings_string(settings: &Value, key: &str, default: &str) -> String {
    match settings.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(num)) => num.to_string(),
        _ => default.to_string(),
    }
}

fn normalize_cloud_base(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

fn settings_cloud_base(state: &WorkspaceSnapshot) -> String {
    let settings = state.snapshot.get("settings").cloned().unwrap_or_else(|| json!({}));
    normalize_cloud_base(&settings_string(&settings, "cloudBaseUrl", ""))
}

/// Populate the settings draft (and its dirty baseline) when the center opens.
/// Existing unsaved draft edits are reset, matching Web's `useEffect([open])`.
fn init_settings_draft(state: &mut WorkspaceSnapshot) {
    state.modal_fields.retain(|key, _| !key.starts_with("settingDraft.") && key != "settings.draftBaseline");
    let settings = state.snapshot.get("settings").cloned().unwrap_or_else(|| json!({}));
    let mut baseline = serde_json::Map::new();
    for (key, default) in SETTINGS_DRAFT_DEFAULTS {
        let value = settings_string(&settings, key, default);
        state.modal_fields.insert(format!("settingDraft.{key}"), value.clone());
        baseline.insert((*key).to_string(), json!(value));
    }
    for (mib_key, bytes_key, default_mib) in LIMIT_MIB_DRAFT {
        let bytes = settings
            .get(*bytes_key)
            .and_then(Value::as_f64)
            .unwrap_or_else(|| default_mib.parse::<f64>().unwrap_or(0.0) * MIB);
        let value = compact_number(bytes / MIB);
        state.modal_fields.insert(format!("settingDraft.{mib_key}"), value.clone());
        baseline.insert((*mib_key).to_string(), json!(value));
    }
    state.modal_fields.insert(
        "settings.draftBaseline".into(),
        serde_json::to_string(&Value::Object(baseline)).unwrap_or_else(|_| "{}".into()),
    );
}

fn settings_sync_baseline(state: &mut WorkspaceSnapshot) {
    let mut baseline = serde_json::Map::new();
    for (key, _) in SETTINGS_DRAFT_DEFAULTS {
        let value = state.modal_fields.get(&format!("settingDraft.{key}")).cloned().unwrap_or_default();
        baseline.insert((*key).to_string(), json!(value));
    }
    for (mib_key, _, _) in LIMIT_MIB_DRAFT {
        let value = state.modal_fields.get(&format!("settingDraft.{mib_key}")).cloned().unwrap_or_default();
        baseline.insert((*mib_key).to_string(), json!(value));
    }
    state.modal_fields.insert(
        "settings.draftBaseline".into(),
        serde_json::to_string(&Value::Object(baseline)).unwrap_or_else(|_| "{}".into()),
    );
}

fn clear_settings_draft(state: &mut WorkspaceSnapshot) {
    state.modal_fields.retain(|key, _| !key.starts_with("settingDraft.") && key != "settings.draftBaseline");
}

fn validate_settings_draft(state: &WorkspaceSnapshot) -> Result<(), String> {
    for (key, _) in SETTINGS_DRAFT_DEFAULTS {
        let Some(value) = state
            .modal_fields
            .get(&format!("settingDraft.{key}"))
            .map(String::as_str)
        else {
            continue;
        };
        let value = value.trim();
        match *key {
            "timeoutSecs" => {
                let parsed = value
                    .parse::<i64>()
                    .map_err(|_| "超时时间必须是 1–300 的整数秒".to_string())?;
                if !(1..=300).contains(&parsed) {
                    return Err("超时时间必须是 1–300 的整数秒".into());
                }
            }
            "scriptTimeoutMs" => {
                let parsed = value
                    .parse::<u64>()
                    .map_err(|_| "scriptTimeoutMs 必须是 200–10000 的整数毫秒".to_string())?;
                if !(200..=10_000).contains(&parsed) {
                    return Err("scriptTimeoutMs 必须是 200–10000 的整数毫秒".into());
                }
            }
            "httpVersion" => {
                if !matches!(value, "auto" | "http1" | "http2" | "http3") {
                    return Err(format!("不支持的 HTTP 版本：{value}"));
                }
            }
            "autoSyncMinutes" => {
                value
                    .parse::<u64>()
                    .map_err(|_| "autoSyncMinutes 必须是非负整数".to_string())?;
            }
            _ => {}
        }
    }
    if let Some(raw) = state.modal_fields.get("settingDraft.proxyUrl").map(String::as_str)
        && !raw.trim().is_empty()
    {
        reqora_core::service::http::parse_proxy_url(raw).map_err(|e| e.to_string())?;
    }
    for (mib_key, bytes_key, _) in LIMIT_MIB_DRAFT {
        let Some(raw) = state
            .modal_fields
            .get(&format!("settingDraft.{mib_key}"))
            .map(String::as_str)
        else {
            continue;
        };
        let raw = raw.trim();
        let parsed = raw
            .parse::<f64>()
            .map_err(|_| format!("{bytes_key} 必须是数字（MiB）"))?;
        if !parsed.is_finite() || parsed <= 0.0 {
            return Err(format!("{bytes_key} 必须大于 0（MiB）"));
        }
        let bytes = (parsed * MIB).round();
        let (minimum, maximum) = match *bytes_key {
            "maxResponseBytes" => (1024.0, 100.0 * MIB),
            "maxRequestBodyBytes" => (1024.0, 50.0 * MIB),
            "inlineBodyBytes" => (1024.0, 8.0 * MIB),
            "maxBodySpoolBytes" => (MIB, 1024.0 * MIB),
            "maxWorkspaceBytes" => (1024.0, 256.0 * MIB),
            _ => (1.0, u64::MAX as f64),
        };
        if bytes < minimum || bytes > maximum {
            return Err(format!("{bytes_key} 超出允许范围"));
        }
    }
    Ok(())
}

/// Flush the draft settings into `snapshot.settings` (Web `commit`).
fn commit_settings_draft(state: &mut WorkspaceSnapshot) -> Result<(), String> {
    if !state.modal_fields.contains_key("settings.draftBaseline") {
        return Ok(());
    }
    validate_settings_draft(state)?;
    for (key, _) in SETTINGS_DRAFT_DEFAULTS {
        if let Some(value) = state.modal_fields.get(&format!("settingDraft.{key}")).cloned() {
            update_settings(state, &format!("set:{key}"), &value);
        }
    }
    for (mib_key, bytes_key, _) in LIMIT_MIB_DRAFT {
        let Some(raw) = state.modal_fields.get(&format!("settingDraft.{mib_key}")).cloned() else { continue };
        let trimmed = raw.trim();
        let parsed = trimmed.parse::<f64>().map_err(|_| format!("{bytes_key} 必须是数字（MiB）"))?;
        if !parsed.is_finite() || parsed <= 0.0 {
            return Err(format!("{bytes_key} 必须大于 0（MiB）"));
        }
        let bytes = (parsed * MIB).round();
        update_settings(state, &format!("set:{bytes_key}"), &format!("{}", bytes as u64));
    }
    settings_sync_baseline(state);
    Ok(())
}

fn active_project_key(state: &WorkspaceSnapshot) -> String {
    state.project.get("id").and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .unwrap_or_else(crate::engine::active_project_id)
}

fn reload_after_data_root(state: &mut WorkspaceSnapshot) -> Result<(), String> {
    let snapshot = crate::engine::load_workspace()?;
    state.snapshot = snapshot;
    ensure_arrays(&mut state.snapshot);
    state.loaded = true;
    state.load_error = None;
    state.conflict = None;
    state.disk_base = Some(state.snapshot.clone());
    state.workspace_rev = read_workspace_rev();
    state.tabs.clear();
    state.tab_drafts.clear();
    state.active_tab = None;
    state.draft = default_draft("", "未命名请求", "GET");
    state.selected_requests.clear();
    state.selected_case = None;
    state.selected_scenario = None;
    state.selected_suite = None;
    reset_sync_fields_from_snapshot(state);
    apply_project_state(state);
    select_first_request(state);
    recompute_preview(state);
    Ok(())
}

fn refresh_backup_list(state: &mut WorkspaceSnapshot) {
    let list = crate::engine::store_dir().ok()
        .and_then(|d| crate::backup::list_backups(&d.join("backups")).ok())
        .unwrap_or_default();
    let rows: Vec<Value> = list.into_iter().map(|r| json!({
        "name": r.name,
        "sizeKb": (r.size / 1024).max(1),
        "path": r.path.to_string_lossy(),
    })).collect();
    state.modal_fields.insert("backup.list".into(), Value::Array(rows).to_string());
}

async fn apply_settings_op(state: &mut WorkspaceSnapshot, payload: &Value) {
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default();
    let lang = crate::i18n::Lang::from_code(&state.lang);
    let t = |key: &str| crate::i18n::t_for(lang, key);
    match op {
        "save-draft" => {
            if let Err(error) = commit_settings_draft(state) {
                state.error = Some(error);
                return;
            }
            clear_settings_draft(state);
            state.modal.clear();
            state.modal_fields.remove("settings.adminError");
            state.modal_fields.remove("settings.rootError");
            state.modal_fields.remove("settings.rootNotice");
        }
        "snippet-add" => {
            let name = state.modal_fields.get("snippet.name").cloned().unwrap_or_default().trim().to_string();
            let code = state.modal_fields.get("snippet.code").cloned().unwrap_or_default().trim().to_string();
            if name.is_empty() || code.is_empty() {
                return;
            }
            ensure_arrays(&mut state.snapshot);
            if let Some(list) = state.snapshot.get_mut("scriptLibrary").and_then(Value::as_array_mut) {
                let id = next_row_id(list, "snippet", state.generation);
                list.push(json!({
                    "id": id,
                    "name": name,
                    "description": "",
                    "code": code,
                }));
            }
            state.modal_fields.remove("snippet.name");
            state.modal_fields.remove("snippet.code");
            toast(state, "ok", t("shell.add"));
        }
        "snippet-delete" => {
            let id = payload.get("id").and_then(Value::as_str).unwrap_or_default();
            ensure_arrays(&mut state.snapshot);
            if let Some(list) = state.snapshot.get_mut("scriptLibrary").and_then(Value::as_array_mut) {
                list.retain(|item| item.get("id").and_then(Value::as_str) != Some(id));
            }
        }
        "db-add" => {
            let name = state.modal_fields.get("db.name").cloned().unwrap_or_default().trim().to_string();
            let url = state.modal_fields.get("db.url").cloned().unwrap_or_default().trim().to_string();
            if name.is_empty() || url.is_empty() {
                return;
            }
            ensure_arrays(&mut state.snapshot);
            if let Some(list) = state.snapshot.get_mut("dbConnections").and_then(Value::as_array_mut) {
                let id = next_row_id(list, "db", state.generation);
                list.push(json!({
                    "id": id,
                    "name": name,
                    "url": url,
                    "description": "",
                }));
            }
            state.modal_fields.remove("db.name");
            state.modal_fields.remove("db.url");
            toast(state, "ok", t("shell.add"));
        }
        "db-delete" => {
            let id = payload.get("id").and_then(Value::as_str).unwrap_or_default();
            ensure_arrays(&mut state.snapshot);
            if let Some(list) = state.snapshot.get_mut("dbConnections").and_then(Value::as_array_mut) {
                list.retain(|item| item.get("id").and_then(Value::as_str) != Some(id));
            }
        }
        "refresh-projects" => {
            apply_project_state(state);
        }
        "project-create" => {
            let name = state.modal_fields.get("project.newName").cloned().unwrap_or_default().trim().to_string();
            if name.is_empty() {
                return;
            }
            apply_project_op(state, &json!({"op": "create", "name": name})).await;
            if state.error.is_none() {
                state.modal = "settings".into();
                state.settings_tab = "projects".into();
                state.modal_fields.remove("project.newName");
                init_settings_draft(state);
            }
        }
        "backup-create" => {
            let password = state.modal_fields.get("backup.password").cloned().unwrap_or_default();
            let retention = state.modal_fields.get("backup.retention").and_then(|r| r.parse::<usize>().ok()).filter(|n| *n > 0).unwrap_or(crate::backup::DEFAULT_RETENTION);
            let result = crate::engine::store_dir().and_then(|dir| {
                let backup_dir = dir.join("backups");
                crate::backup::create_encrypted_backup(&dir.join("workspace.db"), &backup_dir, &password, retention)
            });
            match result {
                Ok((rec, bytes, rotated)) => {
                    refresh_backup_list(state);
                    state.modal_fields.remove("backup.password");
                    let msg = format!("已加密备份 {}（{} KB），按保留数 {} 轮转清理 {} 份旧备份", rec.name, bytes / 1024, retention, rotated);
                    state.modal_fields.insert("settings.rootNotice".into(), msg.clone());
                    state.modal_fields.remove("settings.rootError");
                    toast(state, "ok", msg);
                }
                Err(error) => {
                    state.modal_fields.insert("settings.rootError".into(), error.clone());
                    state.modal_fields.remove("settings.rootNotice");
                    state.error = Some(error);
                }
            }
        }
        "backup-refresh" => {
            refresh_backup_list(state);
            state.modal_fields.remove("settings.rootError");
        }
        "backup-restore" => {
            let password = state.modal_fields.get("backup.password").cloned().unwrap_or_default();
            let picked = if let Some(p) = payload.get("path").and_then(Value::as_str).filter(|p| !p.trim().is_empty()) {
                std::path::PathBuf::from(p)
            } else {
                let mut dialog = rfd::AsyncFileDialog::new().add_filter("Reqora 加密备份 (.rkb)", &["rkb"]);
                if let Ok(dir) = crate::engine::store_dir() {
                    dialog = dialog.set_directory(dir.join("backups"));
                }
                let Some(handle) = dialog.pick_file().await else { return };
                handle.path().to_path_buf()
            };
            let cur_dir = match crate::engine::store_dir() {
                Ok(d) => d,
                Err(error) => {
                    state.modal_fields.insert("settings.rootError".into(), error);
                    return;
                }
            };
            let stage_dir = cur_dir.parent().unwrap_or(&cur_dir).join(format!(".reqora-restore-{}", now_ms()));
            match crate::backup::verify_and_stage_backup(&picked, &password, &stage_dir) {
                Ok(staged_db) => {
                    // Keep a safety copy of current DB in memory/backup before replacing.
                    let safety = crate::engine::backup_workspace("before-restore");
                    match std::fs::copy(&staged_db, cur_dir.join("workspace.db")) {
                        Ok(_) => {
                            let _ = std::fs::remove_file(cur_dir.join("workspace.db-wal"));
                            let _ = std::fs::remove_file(cur_dir.join("workspace.db-shm"));
                            let _ = std::fs::remove_dir_all(&stage_dir);
                            if let Err(error) = crate::engine::switch_store_dir(cur_dir.clone()) {
                                state.modal_fields.insert("settings.rootError".into(), format!("恢复后重开数据库失败：{error}"));
                            } else if let Err(error) = reload_after_data_root(state) {
                                state.modal_fields.insert("settings.rootError".into(), format!("恢复后重新加载工作区失败：{error}"));
                            } else {
                                state.modal = "settings".into();
                                state.settings_tab = "projects".into();
                                state.modal_fields.remove("backup.password");
                                refresh_backup_list(state);
                                let msg = format!("已从加密备份恢复 {}（SQLite 完整性校验通过）", picked.file_name().and_then(|n| n.to_str()).unwrap_or(""));
                                state.modal_fields.insert("settings.rootNotice".into(), msg.clone());
                                state.modal_fields.remove("settings.rootError");
                                toast(state, "ok", msg);
                            }
                        }
                        Err(error) => {
                            let _ = std::fs::remove_dir_all(&stage_dir);
                            state.modal_fields.insert("settings.rootError".into(), format!("写入恢复数据库失败（安全备份：{safety:?}）：{error}"));
                        }
                    }
                }
                Err(error) => {
                    let _ = std::fs::remove_dir_all(&stage_dir);
                    state.modal_fields.insert("settings.rootError".into(), error.clone());
                    state.modal_fields.remove("settings.rootNotice");
                    state.error = Some(error);
                }
            }
        }
        "pick-data-root" => {
            let Some(handle) = rfd::AsyncFileDialog::new().pick_folder().await else { return };
            let dir = handle.path().to_string_lossy().into_owned();
            match crate::engine::set_data_root(Some(dir.clone())) {
                Ok(_) => {
                    state.modal_fields.remove("settings.rootError");
                    match reload_after_data_root(state) {
                        Ok(()) => {
                            state.modal = "settings".into();
                            state.settings_tab = "projects".into();
                            state.modal_fields.insert(
                                "settings.rootNotice".into(),
                                t("shell.dataRootChanged").replace("{path}", &dir),
                            );
                        }
                        Err(error) => {
                            state.modal_fields.insert(
                                "settings.rootError".into(),
                                crate::redact::redact_free_text(&error),
                            );
                        }
                    }
                }
                Err(error) => {
                    state.modal_fields.insert(
                        "settings.rootError".into(),
                        crate::redact::redact_free_text(&error),
                    );
                }
            }
        }
        "restore-data-root" => match crate::engine::set_data_root(None) {
            Ok(_) => {
                state.modal_fields.remove("settings.rootError");
                match reload_after_data_root(state) {
                    Ok(()) => {
                        state.modal = "settings".into();
                        state.settings_tab = "projects".into();
                        state.modal_fields.insert("settings.rootNotice".into(), t("shell.dataRootRestored"));
                    }
                    Err(error) => {
                        state.modal_fields.insert(
                            "settings.rootError".into(),
                            crate::redact::redact_free_text(&error),
                        );
                    }
                }
            }
            Err(error) => {
                state.modal_fields.insert(
                    "settings.rootError".into(),
                    crate::redact::redact_free_text(&error),
                );
            }
        },
        "reset-workspace" => match crate::engine::reset_workspace() {
            Ok(snapshot) => {
                state.snapshot = snapshot;
                ensure_arrays(&mut state.snapshot);
                state.loaded = true;
                state.load_error = None;
                state.conflict = None;
                state.disk_base = Some(state.snapshot.clone());
                state.workspace_rev = read_workspace_rev();
                state.tabs.clear();
                state.tab_drafts.clear();
                state.active_tab = None;
                state.draft = default_draft("", "未命名请求", "GET");
                state.selected_requests.clear();
                state.selected_case = None;
                state.selected_scenario = None;
                state.selected_suite = None;
                reset_sync_fields_from_snapshot(state);
                apply_project_state(state);
                select_first_request(state);
                recompute_preview(state);
                state.modal.clear();
                clear_settings_draft(state);
                toast(state, "ok", t("shell.resetWorkspace"));
            }
            Err(error) => {
                state.error = Some(crate::redact::redact_free_text(&error));
            }
        },
        "open-admin" => {
            if let Err(error) = commit_settings_draft(state) {
                state.error = Some(error);
                return;
            }
            let base = settings_cloud_base(state);
            if base.is_empty() {
                state.modal_fields.insert("settings.adminError".into(), t("shell.collabNotConfiguredShort"));
                return;
            }
            let url = format!("{base}/admin/index.html");
            match crate::engine::open_url(&url) {
                Ok(()) => { state.modal_fields.remove("settings.adminError"); }
                Err(error) => {
                    state.modal_fields.insert(
                        "settings.adminError".into(),
                        t("shell.browserError").replace("{error}", &crate::redact::redact_free_text(&error)),
                    );
                }
            }
        }
        _ => {
            state.error = Some(format!("不支持的设置操作：{op}"));
        }
    }
}

/// Call the collaboration backend JSON envelope (`{code,data,message}`).
async fn cloud_http(
    base: &str,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> Result<Value, String> {
    let base = normalize_cloud_base(base);
    if base.is_empty() {
        return Err("cloud backend URL is empty".into());
    }
    let url = format!("{base}{path}");
    let parsed = reqwest::Url::parse(&url).map_err(|_| "云端服务地址不是合法 URL".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err("只允许 http(s) 云端服务地址".into());
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|error| crate::redact::redact_free_text(&error.to_string()))?;
    let mut request = match method {
        "GET" => client.get(parsed),
        "POST" => client.post(parsed),
        _ => return Err(format!("不支持的云端请求方法：{method}")),
    };
    request = request.header("accept", "application/json").header("content-type", "application/json");
    if let Some(token) = token.filter(|value| !value.is_empty()) {
        request = request.bearer_auth(token);
    }
    if let Some(body) = body {
        let encoded = serde_json::to_string(&body)
            .map_err(|error| crate::redact::redact_free_text(&error.to_string()))?;
        request = request.body(encoded);
    }
    let response = request.send().await.map_err(|error| {
        let text = if error.is_timeout() { "请求超时" } else { "无法连接云端服务" };
        crate::redact::redact_free_text(&format!("{text}: {error}"))
    })?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let payload: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let message = payload.get("message").and_then(Value::as_str).unwrap_or_default().trim().to_string();
    let code = payload.get("code").and_then(Value::as_i64);
    if status.is_success() && code.unwrap_or(0) == 0 {
        return Ok(payload.get("data").cloned().unwrap_or(Value::Null));
    }
    let detail = if !message.is_empty() { message } else { format!("HTTP {}", status.as_u16()) };
    Err(crate::redact::redact_free_text(&detail))
}

async fn apply_cloud_op(state: &mut WorkspaceSnapshot, payload: &Value) {
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default();
    let lang = crate::i18n::Lang::from_code(&state.lang);
    let t = |key: &str| crate::i18n::t_for(lang, key);
    let session = state.cloud_session.clone();
    let access = session.as_ref()
        .and_then(|value| value.get("accessToken"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let refresh = session.as_ref()
        .and_then(|value| value.get("refreshToken"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    match op {
        "login" => {
            if let Err(error) = commit_settings_draft(state) {
                state.cloud_error = Some(error);
                return;
            }
            let base = settings_cloud_base(state);
            if base.is_empty() {
                state.cloud_error = Some(t("cloud.error.noBaseUrl"));
                return;
            }
            let username = state.modal_fields.get("loginName").cloned().unwrap_or_default().trim().to_string();
            let password = state.modal_fields.get("loginPassword").cloned().unwrap_or_default();
            if username.is_empty() || password.is_empty() {
                return;
            }
            state.cloud_busy = true;
            state.cloud_error = None;
            state.cloud_notice = None;
            let result = cloud_http(
                &base,
                "POST",
                "/api/v1/auth/login",
                None,
                Some(json!({ "username": username, "password": password })),
            ).await;
            state.cloud_busy = false;
            match result {
                Ok(data) => {
                    let token = data.get("accessToken").and_then(Value::as_str).unwrap_or_default().to_string();
                    if token.is_empty() {
                        state.cloud_error = Some(t("cloud.error.requestFailed"));
                        return;
                    }
                    let refresh_token = data.get("refreshToken").and_then(Value::as_str).unwrap_or_default().to_string();
                    let user = data.get("user").cloned().unwrap_or(Value::Null);
                    let display = user.get("displayName").and_then(Value::as_str)
                        .filter(|name| !name.is_empty())
                        .or_else(|| user.get("username").and_then(Value::as_str))
                        .unwrap_or(&username)
                        .to_string();
                    state.cloud_session = Some(json!({
                        "accessToken": token,
                        "refreshToken": refresh_token,
                        "user": user,
                    }));
                    state.modal_fields.remove("loginPassword");
                    state.cloud_notice = Some(t("store.cloud.loggedIn").replace("{name}", &display));
                    state.cloud_error = None;
                }
                Err(error) => { state.cloud_error = Some(error); }
            }
        }
        "logout" => {
            let base = settings_cloud_base(state);
            if !base.is_empty() && !refresh.is_empty() {
                state.cloud_busy = true;
                let _ = cloud_http(
                    &base,
                    "POST",
                    "/api/v1/auth/logout",
                    None,
                    Some(json!({ "refreshToken": refresh })),
                ).await;
                state.cloud_busy = false;
            }
            state.cloud_session = None;
            state.cloud_error = None;
            state.cloud_projects.clear();
            state.cloud_picker_open = false;
            state.cloud_notice = Some(t("store.cloud.loggedOut"));
        }
        "list-spaces" | "pick-space" => {
            if let Err(error) = commit_settings_draft(state) {
                state.cloud_error = Some(error);
                return;
            }
            if access.is_empty() {
                state.cloud_error = Some(t("store.cloud.loginRequired"));
                return;
            }
            let base = settings_cloud_base(state);
            if base.is_empty() {
                state.cloud_error = Some(t("cloud.error.noBaseUrl"));
                return;
            }
            state.cloud_busy = true;
            state.cloud_error = None;
            let result = cloud_http(&base, "GET", "/api/v1/projects?size=100", Some(&access), None).await;
            state.cloud_busy = false;
            match result {
                Ok(data) => {
                    let records = data.get("records").and_then(Value::as_array).cloned()
                        .or_else(|| data.as_array().cloned())
                        .unwrap_or_default();
                    state.cloud_projects = records;
                    state.cloud_picker_open = true;
                }
                Err(error) => { state.cloud_error = Some(error); }
            }
        }
        "bind-space" => {
            let id = payload.get("id").cloned().unwrap_or(Value::Null);
            let name = payload.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
            let slug = payload.get("slug").and_then(Value::as_str).unwrap_or_default().to_string();
            let local_id = active_project_key(state);
            state.cloud_bindings.insert(local_id, json!({ "id": id, "name": name, "slug": slug }));
            state.cloud_picker_open = false;
            state.cloud_notice = Some(t("store.cloud.justBound").trim().to_string());
        }
        "unbind-space" => {
            let local_id = active_project_key(state);
            state.cloud_bindings.remove(&local_id);
            state.cloud_notice = Some(t("store.cloud.unbound"));
        }
        "close-picker" => { state.cloud_picker_open = false; }
        "sync-data" => {
            if let Err(error) = commit_settings_draft(state) {
                state.cloud_error = Some(error);
                return;
            }
            if access.is_empty() {
                state.cloud_error = Some(t("store.cloud.loginRequired"));
                return;
            }
            let local_id = active_project_key(state);
            if !state.cloud_bindings.contains_key(&local_id) {
                state.cloud_error = Some(t("store.cloud.notBoundResolve"));
                return;
            }
            let message = if state.lang == "en" {
                "Row-level cloud sync is not implemented in GPUI yet; local data is unchanged."
            } else {
                "GPUI 尚未实现行级云端同步；本地数据未改动。"
            };
            state.cloud_error = Some(message.to_string());
        }
        _ => { state.cloud_error = Some(format!("不支持的云端操作：{op}")); }
    }
}

fn apply_project_state(state: &mut WorkspaceSnapshot) {
    let projects = crate::engine::projects_state();
    if let Some(active) = projects.get("activeProjectId").cloned()
        && let Some(list) = projects.get("projects").cloned() {
            if let Some(entry) = list.as_array().and_then(|entries| {
                entries.iter().find(|entry| entry.get("id") == Some(&active)).cloned()
            }) {
                state.project = entry;
            }
            state.projects = list.as_array().cloned().unwrap_or_default();
        }
    state.runtime = crate::engine::runtime_config();
}

fn reset_after_project_load_failure(state: &mut WorkspaceSnapshot, error: &str) {
    let message = crate::redact::redact_free_text(error);
    state.loaded = false;
    state.load_error = Some(message.clone());
    state.error = Some(message.clone());
    state.workspace_rev = None;
    state.disk_base = None;
    state.conflict = None;
    state.external_epoch = 0;
    state.snapshot = serde_json::to_value(DesktopSnapshot::default()).unwrap_or_default();
    ensure_arrays(&mut state.snapshot);
    reset_sync_fields_from_snapshot(state);
    state.tabs.clear();
    state.tab_drafts.clear();
    state.active_tab = None;
    state.draft = default_draft("", "未命名请求", "GET");
    state.selected_requests.clear();
    state.selected_case = None;
    state.selected_scenario = None;
    state.selected_suite = None;
    state.modal.clear();
    recompute_preview(state);
    toast(state, "error", format!("切换项目后加载失败: {message}"));
}

async fn apply_project_op(state: &mut WorkspaceSnapshot, payload: &Value) -> bool {
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default();
    let result: Result<bool, String> = match op {
        "create" => crate::engine::create_project(payload.get("name").and_then(Value::as_str).unwrap_or_default()).map(|_| true),
        "switch" => crate::engine::switch_project(payload.get("id").and_then(Value::as_str).unwrap_or_default()).map(|_| true),
        "rename" => crate::engine::rename_project(
            payload.get("id").and_then(Value::as_str).unwrap_or_default(),
            payload.get("name").and_then(Value::as_str).unwrap_or_default(),
        ).map(|_| false),
        _ => Ok(false),
    };
    match result {
        Ok(switched) => {
            apply_project_state(state);
            if switched {
                let baseline_rev = read_workspace_rev();
                match crate::engine::load_workspace() {
                    Ok(snapshot) => {
                        state.snapshot = snapshot;
                        ensure_arrays(&mut state.snapshot);
                        state.loaded = true;
                        state.load_error = None;
                        state.conflict = None;
                        state.disk_base = Some(state.snapshot.clone());
                        state.workspace_rev = baseline_rev;
                        reset_sync_fields_from_snapshot(state);
                        state.tabs.clear();
                        state.tab_drafts.clear();
                        state.active_tab = None;
                        state.draft = default_draft("", "未命名请求", "GET");
                        state.selected_requests.clear();
                        state.selected_case = None;
                        state.selected_scenario = None;
                        state.selected_suite = None;
                        recompute_preview(state);
                        select_first_request(state);
                        state.modal.clear();
                        if state.view == "history" || !state.history_items.is_empty() {
                            let _ = refresh_history(state).await;
                        }
                        toast(state, "ok", "已切换项目");
                    }
                    Err(error) => reset_after_project_load_failure(state, &error),
                }
            } else {
                state.modal.clear();
            }
            switched
        }
        Err(error) => {
            state.error = Some(crate::redact::redact_free_text(&error));
            false
        }
    }
}

async fn refresh_history(state: &mut WorkspaceSnapshot) {
    let project_id = crate::engine::active_project_id();
    let limit = 50;
    let kind = state.history_kind.clone();
    let kind_filter = (!kind.is_empty() && kind != "all").then_some(kind.as_str());
    match crate::engine::history_page(Some("project"), Some(&project_id), kind_filter, None, limit, None) {
        Ok(page) => {
            state.history_items = page.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
            state.history_next_cursor = page.get("nextCursor").cloned().filter(|v| !v.is_null());
            state.history_stats = crate::engine::history_stats().ok();
        }
        Err(error) => {
            state.history_items.clear();
            state.error = Some(error);
        }
    }
}

fn draft_auth_object(draft: &mut Value) -> Option<&mut serde_json::Map<String, Value>> {
    if !draft.is_object() { *draft = json!({}); }
    let root = draft.as_object_mut()?;
    let auth = root.entry("auth").or_insert_with(|| json!({}));
    if !auth.is_object() { *auth = json!({}); }
    auth.as_object_mut()
}

fn store_oauth2_token(state: &mut WorkspaceSnapshot, token: reqora_core::service::auth::OAuth2TokenState) {
    modify_draft(state, |draft| {
        let Some(obj) = draft_auth_object(draft) else { return };
        obj.insert("accessToken".into(), json!(token.access_token));
        obj.insert("refreshToken".into(), json!(token.refresh_token));
        obj.insert("tokenType".into(), json!(token.token_type));
        obj.insert("expiresAt".into(), json!(token.expires_at));
    });
    let lang = crate::i18n::Lang::from_code(&state.lang);
    state.modal_fields.remove("oauth.error");
    state.modal_fields.insert("oauth.hint".into(), crate::i18n::t_for(lang, "request.editor.oauth.hint.authorized"));
}



fn build_oauth2_cfg_from_value(auth: &Value) -> reqora_core::service::auth::OAuth2Config {
    let field = |key: &str| auth.get(key).and_then(Value::as_str).map(str::to_string);
    reqora_core::service::auth::OAuth2Config {
        grant: field("grant").unwrap_or_else(|| "authorizationCode".into()),
        token_url: field("tokenUrl"),
        auth_url: field("authUrl"),
        device_authorization_endpoint: field("deviceAuthorizationEndpoint"),
        client_id: field("clientId"),
        client_secret: field("clientSecret"),
        scope: field("scope"),
        audience: field("audience"),
        redirect_uri: field("redirectUri"),
        username: field("username"),
        password: field("password"),
        code: field("code"),
        code_verifier: field("codeVerifier"),
        access_token: field("accessToken"),
        refresh_token: field("refreshToken"),
        token_type: field("tokenType"),
        expires_at: auth.get("expiresAt").and_then(Value::as_i64),
        token_prefix: field("tokenPrefix"),
        client_auth: field("clientAuth"),
    }
}

fn oauth2_token_value(token: &reqora_core::service::auth::OAuth2TokenState) -> Value {
    json!({
        "accessToken": token.access_token,
        "refreshToken": token.refresh_token,
        "tokenType": token.token_type,
        "expiresAt": token.expires_at,
    })
}

fn apply_oauth_token_json(state: &mut WorkspaceSnapshot, token: &Value) {
    let Some(access) = token.get("accessToken").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
        return;
    };
    let access = access.to_string();
    let token_type = token.get("tokenType").and_then(Value::as_str).unwrap_or("Bearer").to_string();
    let refresh = token.get("refreshToken").cloned().unwrap_or(Value::Null);
    let expires = token.get("expiresAt").cloned().unwrap_or(Value::Null);
    modify_draft(state, |draft| {
        if let Some(obj) = draft_auth_object(draft) {
            obj.insert("accessToken".into(), json!(access));
            obj.insert("tokenType".into(), json!(token_type));
            if !refresh.is_null() { obj.insert("refreshToken".into(), refresh); }
            if !expires.is_null() { obj.insert("expiresAt".into(), expires); }
            obj.remove("code");
        }
    });
    state.modal_fields.remove("oauth.error");
    state.modal_fields.remove("oauth.deviceStatus");
    state.modal_fields.insert("oauth.hint".into(), "已获取 OAuth2 令牌并写入当前请求鉴权（仅保存在本机）。".into());
}


fn handle_graphql_subscription_intent(intent: &Intent, shared: &Arc<(Mutex<Shared>, Condvar)>) -> bool {
    let Intent::ProtocolOp(payload) = intent else { return false };
    let op = payload.get("op").and_then(Value::as_str).unwrap_or("");
    if !matches!(op, "graphql-sub-start" | "graphql-sub-stop") {
        return false;
    }
    if op == "graphql-sub-stop" {
        if let Ok(guard) = GQL_SUB_CANCEL.lock()
            && let Some(token) = guard.as_ref()
        {
            token.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        let cur = {
            let (lock, _) = &**shared;
            let st = lock.lock().unwrap_or_else(|e| e.into_inner());
            st.snapshot.modal_fields.get("graphql.sub").cloned()
        };
        if let Some(cur) = cur
            && let Ok(mut val) = serde_json::from_str::<Value>(&cur)
            && !matches!(val.get("status").and_then(Value::as_str), Some("stopped" | "error"))
        {
            val["status"] = json!("stopped");
            let sender = SenderHandle(shared.clone());
            let _ = sender.send(Intent::SetModalField("graphql.sub".into(), val.to_string()));
        }
        return true;
    }
    let (draft, vars, base_settings) = {
        let (lock, _) = &**shared;
        let state = lock.lock().unwrap_or_else(|e| e.into_inner());
        (state.snapshot.draft.clone(), env_variables(&state.snapshot), state.snapshot.snapshot.get("settings").cloned().unwrap_or_else(|| json!({})))
    };
    if let Ok(mut guard) = GQL_SUB_CANCEL.lock()
        && let Some(prev) = guard.take()
    {
        prev.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    if let Ok(mut guard) = GQL_SUB_CANCEL.lock() {
        *guard = Some(cancel.clone());
    }
    let sender = SenderHandle(shared.clone());
    let transport = payload.get("transport").and_then(Value::as_str).unwrap_or("ws").to_string();
    let shared_err = shared.clone();
    tokio::spawn(async move {
        if let Err(err) = run_graphql_subscription_session(draft, vars, base_settings, transport, cancel, sender).await {
            let sender2 = SenderHandle(shared_err.clone());
            let cur = {
                let (lock, _) = &*shared_err;
                let st = lock.lock().unwrap_or_else(|e| e.into_inner());
                st.snapshot.modal_fields.get("graphql.sub").cloned()
            };
            let mut val = cur.and_then(|c| serde_json::from_str::<Value>(&c).ok()).unwrap_or_else(|| json!({}));
            val["status"] = json!("error");
            val["error"] = json!(err);
            let _ = sender2.send(Intent::SetModalField("graphql.sub".into(), val.to_string()));
        }
    });
    true
}

async fn run_graphql_subscription_session(
    draft: Value,
    vars: std::collections::BTreeMap<String, String>,
    settings: Value,
    transport: String,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    sender: SenderHandle,
) -> Result<(), String> {
    use crate::graphql_subscription as gs;
    let (raw_url, query, variables) = gs::subscription_inputs(&draft, &vars)?;
    let transport_kind = if transport == "sse" { gs::Transport::Sse } else { gs::Transport::Ws };
    let sub_url = match transport_kind {
        gs::Transport::Ws => gs::http_to_ws_url(&raw_url),
        gs::Transport::Sse => gs::ws_to_http_url(&raw_url),
    };
    let verify_tls = draft.get("verifyTls").and_then(Value::as_bool)
        .or_else(|| settings.get("verifyTls").and_then(Value::as_bool)).unwrap_or(true);
    let initial = serde_json::json!({
        "transport": transport_kind.as_str(),
        "status": "connecting",
        "url": sub_url,
        "messageCount": 0,
        "merged": Value::Null,
        "timeline": [],
        "error": Value::Null,
    });
    let _ = sender.send(Intent::SetModalField("graphql.sub".into(), initial.to_string()));

    let last_progress = std::sync::Arc::new(std::sync::Mutex::new(std::time::Instant::now() - std::time::Duration::from_millis(500)));
    let sender_cb = sender.clone();
    let progress_url = sub_url.clone();
    let on_progress: std::sync::Arc<gs::ProgressFn> = std::sync::Arc::new(move |mut snap: Value| {
        if let Ok(mut last) = last_progress.lock() {
            let now = std::time::Instant::now();
            let finished = matches!(snap.get("status").and_then(Value::as_str), Some("stopped" | "error"));
            if !finished && now.duration_since(*last).as_millis() < 120 {
                return;
            }
            *last = now;
        }
        snap["url"] = json!(progress_url);
        let _ = sender_cb.send(Intent::SetModalField("graphql.sub".into(), snap.to_string()));
    });

    if transport_kind == gs::Transport::Sse {
        gs::run_sse_subscription(sub_url, query, variables, verify_tls, cancel, on_progress).await
    } else {
        let mut headers = gs::headers_array_to_pairs(draft.get("headers").unwrap_or(&Value::Null));
        if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Sec-WebSocket-Protocol")) {
            headers.push(("Sec-WebSocket-Protocol".into(), gs::WS_SUBPROTOCOL.into()));
        }
        gs::run_ws_subscription(sub_url, headers, query, variables, cancel, on_progress).await
    }
}

enum OAuthBgOp {
    DeviceFlow { auth: Value },
    BrowserCallback { auth: Value },
    DeviceCancel,
    CallbackCancel,
}

fn oauth_background_op(intent: &Intent) -> Option<OAuthBgOp> {
    let Intent::OAuth2Op(payload) = intent else { return None };
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default();
    let auth = payload.get("auth").cloned().unwrap_or_default();
    match op {
        "device-start" => Some(OAuthBgOp::DeviceFlow { auth }),
        "device-cancel" => Some(OAuthBgOp::DeviceCancel),
        "callback-listen" => Some(OAuthBgOp::BrowserCallback { auth }),
        "callback-cancel" => Some(OAuthBgOp::CallbackCancel),
        _ => None,
    }
}

fn spawn_oauth_background(op: OAuthBgOp, _generation: Generation, shared: Arc<(Mutex<Shared>, Condvar)>) {
    match op {
        OAuthBgOp::DeviceCancel => {
            OAUTH_DEVICE_CANCEL.store(true, std::sync::atomic::Ordering::SeqCst);
            let (lock, condvar) = &*shared;
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            let mut next = (*state.snapshot).clone();
            next.modal_fields.insert("oauth.deviceStatus".into(), "设备流授权已取消".into());
            state.snapshot = Arc::new(next);
            condvar.notify_all();
            return;
        }
        OAuthBgOp::CallbackCancel => {
            OAUTH_CALLBACK_CANCEL.store(true, std::sync::atomic::Ordering::SeqCst);
            return;
        }
        OAuthBgOp::DeviceFlow { .. } | OAuthBgOp::BrowserCallback { .. } => {}
    }
    let sender = SenderHandle(shared.clone());
    tokio::spawn(async move {
        let (op_name, result) = match op {
            OAuthBgOp::DeviceFlow { auth } => {
                OAUTH_DEVICE_CANCEL.store(false, std::sync::atomic::Ordering::SeqCst);
                let cfg = build_oauth2_cfg_from_value(&auth);
                match reqora_core::service::auth::request_device_authorization(&cfg).await {
                    Ok(device) => {
                        let summary = format!("{}|{}|{}", device.user_code, device.verification_uri, device.verification_uri_complete.clone().unwrap_or_default());
                        // Surface user_code immediately via a WorkerDone-free lightweight intent
                        let (lock, condvar) = &*shared;
                        {
                            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
                            if !state.closed {
                                let mut next = (*state.snapshot).clone();
                                next.modal_fields.insert("oauth.deviceUserCode".into(), device.user_code.clone());
                                next.modal_fields.insert("oauth.deviceVerifyUri".into(), device.verification_uri.clone());
                                if let Some(full) = device.verification_uri_complete.clone().or(Some(format!("{}?user_code={}", device.verification_uri, device.user_code))) {
                                    next.modal_fields.insert("oauth.deviceVerifyUrl".into(), full);
                                }
                                next.modal_fields.insert("oauth.deviceExpiresIn".into(), format!("{}", device.expires_in));
                                next.modal_fields.insert("oauth.deviceStatus".into(), format!("等待浏览器授权中（每 {}s 轮询）…", device.interval));
                                state.snapshot = Arc::new(next);
                                let published = state.snapshot.clone();
                                state.subscribers.retain(|tx| tx.send(published.clone()).is_ok());
                            }
                            let _ = summary;
                        }
                        condvar.notify_all();
                        let cancel = OAUTH_DEVICE_CANCEL.load(std::sync::atomic::Ordering::SeqCst);
                        let _ = cancel;
                        let outcome = reqora_core::service::auth::poll_device_token(&cfg, &device, &OAUTH_DEVICE_CANCEL).await;
                        ("device", outcome.map(|t| oauth2_token_value(&t)).map_err(|e| e.to_string()))
                    }
                    Err(error) => ("device", Err(error.to_string())),
                }
            }
            OAuthBgOp::BrowserCallback { auth } => {
                OAUTH_CALLBACK_CANCEL.store(false, std::sync::atomic::Ordering::SeqCst);
                let cfg = build_oauth2_cfg_from_value(&auth);
                let redirect = cfg.redirect_uri.clone().unwrap_or_default();
                let state_id = auth.get("state").and_then(Value::as_str).unwrap_or("");
                let res = reqora_core::service::auth::listen_loopback_callback(&redirect, state_id, 300, &OAUTH_CALLBACK_CANCEL).await;
                match res {
                    Ok(cb) => {
                        if let Some(token) = cb.access_token {
                            let expires = cb.expires_in.map(|s| now_ms() as i64 + s * 1000);
                            ("callback", Ok(json!({ "accessToken": token, "tokenType": cb.token_type.unwrap_or_else(|| "Bearer".into()), "expiresAt": expires })))
                        } else if let Some(code) = cb.code {
                            let verifier = cfg.code_verifier.clone();
                            ("callback", reqora_core::service::auth::exchange_code(&cfg, &code, verifier.as_deref()).await
                                .map(|t| oauth2_token_value(&t)).map_err(|e| e.to_string()))
                        } else {
                            ("callback", Err("回调参数中没有 code 或 access_token".into()))
                        }
                    }
                    Err(e) => ("callback", Err(e.to_string())),
                }
            }
            _ => ("unknown", Err("未知 OAuth 后台任务".into())),
        };
        let _ = sender.send(Intent::OAuthBackgroundResult { op: op_name.to_string(), result });
    });
}

async fn apply_oauth2_op(state: &mut WorkspaceSnapshot, payload: &Value) {
    use reqora_core::service::auth::{OAuth2Config, authorize_url, exchange_code, oauth2_outcome, pkce_pair};
    if active_tab_frozen(state) {
        state.error = Some("当前标签页为只读冻结状态，请新建请求后编辑".into());
        return;
    }
    let draft_auth = state.draft.get("auth").cloned().unwrap_or_else(|| json!({}));
    let field = |key: &str| draft_auth.get(key).and_then(Value::as_str).map(str::to_string);
    let cfg = OAuth2Config {
        grant: field("grant").unwrap_or_else(|| "authorizationCode".into()),
        token_url: field("tokenUrl"),
        auth_url: field("authUrl"),
        device_authorization_endpoint: field("deviceAuthorizationEndpoint"),
        client_id: field("clientId"),
        client_secret: field("clientSecret"),
        scope: field("scope"),
        audience: field("audience"),
        redirect_uri: field("redirectUri"),
        username: field("username"),
        password: field("password"),
        code: field("code"),
        code_verifier: field("codeVerifier"),
        access_token: field("accessToken"),
        refresh_token: field("refreshToken"),
        token_type: field("tokenType"),
        expires_at: draft_auth.get("expiresAt").and_then(Value::as_i64),
        token_prefix: field("tokenPrefix"),
        client_auth: field("clientAuth"),
    };
    let lang = crate::i18n::Lang::from_code(&state.lang);
    state.modal_fields.remove("oauth.error");
    match payload.get("op").and_then(Value::as_str).unwrap_or("token") {
        "authorize" => {
            let (verifier, challenge) = pkce_pair();
            let state_id = format!("st_{}", now_ms());
            match authorize_url(&cfg, &state_id, Some(&challenge)) {
                Ok(url) => {
                    modify_draft(state, |draft| {
                        let Some(obj) = draft_auth_object(draft) else { return };
                        obj.insert("codeVerifier".into(), json!(verifier));
                        obj.insert("state".into(), json!(state_id));
                        obj.insert("pkce".into(), json!(true));
                    });
                    state.modal_fields.insert("oauth.authorizeUrl".into(), url);
                    state.modal_fields.insert("oauth.hint".into(), crate::i18n::t_for(lang, "request.editor.oauth.hint.browser"));
                }
                Err(error) => {
                    state.modal_fields.insert("oauth.error".into(), error.to_string());
                }
            }
        }
        "exchange" => {
            let raw_code = cfg.code.clone().unwrap_or_default();
            if raw_code.trim().is_empty() {
                state.modal_fields.insert("oauth.error".into(), crate::i18n::t_for(lang, "request.editor.oauth.error.authorize"));
                return;
            }
            let expected_state = draft_auth.get("state").and_then(Value::as_str);
            let trimmed = raw_code.trim();
            let looks_like_callback = trimmed.contains("code=") || trimmed.starts_with("http") || trimmed.starts_with('#') || trimmed.starts_with("error=");
            let (code, parsed_token) = if looks_like_callback {
                match reqora_core::service::auth::parse_callback_url(trimmed, expected_state.filter(|s| !s.is_empty())) {
                    Ok(cb) => (cb.code.unwrap_or_default(), cb.access_token.map(|at| (at, cb.token_type, cb.expires_in))),
                    Err(error) => {
                        state.modal_fields.insert("oauth.error".into(), error.to_string());
                        return;
                    }
                }
            } else {
                (trimmed.to_string(), None)
            };
            if let Some((at, tt, exp)) = parsed_token {
                store_oauth2_token(state, reqora_core::service::auth::OAuth2TokenState {
                    access_token: at,
                    refresh_token: None,
                    token_type: tt.unwrap_or_else(|| "Bearer".into()),
                    expires_at: exp.map(|s| now_ms() as i64 + s * 1000),
                });
                return;
            }
            let verifier = cfg.code_verifier.clone();
            match exchange_code(&cfg, &code, verifier.as_deref()).await {
                Ok(token) => store_oauth2_token(state, token),
                Err(error) => { state.modal_fields.insert("oauth.error".into(), error.to_string()); }
            }
        }
        _ => match oauth2_outcome(&cfg).await {
            Ok(outcome) => {
                if let Some(token) = outcome.oauth2 {
                    store_oauth2_token(state, token);
                } else {
                    state.modal_fields.insert("oauth.error".into(), crate::i18n::t_for(lang, "request.editor.oauth.error.authorize"));
                }
            }
            Err(error) => { state.modal_fields.insert("oauth.error".into(), error.to_string()); }
        },
    }
}

async fn apply_history_op(state: &mut WorkspaceSnapshot, payload: &Value) {
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default();
    let id = payload.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    match op {
        "list" => {
            if payload.get("refresh").and_then(Value::as_bool).unwrap_or(true) {
                refresh_history(state).await;
            }
            if let Some(kind) = payload.get("kind").and_then(Value::as_str).filter(|k| *k != "all" && !k.is_empty()) {
                let search = payload.get("search").and_then(Value::as_str);
                let project_id = crate::engine::active_project_id();
                match crate::engine::history_page(Some("project"), Some(&project_id), Some(kind), search, 50, None) {
                    Ok(page) => {
                        state.history_items = page.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
                        state.history_next_cursor = page.get("nextCursor").cloned().filter(|v| !v.is_null());
                    }
                    Err(error) => state.error = Some(error),
                }
            }
        }
        "more" => {
            let cursor = state.history_next_cursor.clone();
            if let Some(cursor) = cursor {
                let project_id = crate::engine::active_project_id();
                let kind = state.history_kind.clone();
                let kind_filter = (!kind.is_empty() && kind != "all").then_some(kind.as_str());
                match crate::engine::history_page(Some("project"), Some(&project_id), kind_filter, None, 50, Some(cursor)) {
                    Ok(page) => {
                        if let Some(items) = page.get("items").and_then(Value::as_array) {
                            state.history_items.extend(items.iter().cloned());
                        }
                        state.history_next_cursor = page.get("nextCursor").cloned().filter(|v| !v.is_null());
                    }
                    Err(error) => state.error = Some(error),
                }
            }
        }
        "get" => {
            match crate::engine::history_get(&id) {
                Ok(detail) => {
                    state.history_detail = Some(detail);
                    state.detail_tab = "history".into();
                    state.modal.clear();
                }
                Err(error) => state.error = Some(error),
            }
        }
        "compare" => {
            let baseline_id = payload.get("baselineId").and_then(Value::as_str).unwrap_or_default().trim().to_string();
            let target_id = payload.get("targetId").and_then(Value::as_str).unwrap_or_default().trim().to_string();
            if baseline_id.is_empty() || target_id.is_empty() {
                state.error = Some("请选择用于对比的基线与目标历史记录".into());
                return;
            }
            if baseline_id == target_id {
                state.error = Some("基线与目标不能是同一条历史记录".into());
                return;
            }
            let baseline = crate::engine::history_get(&baseline_id);
            let target = crate::engine::history_get(&target_id);
            match (baseline, target) {
                (Ok(baseline), Ok(target)) => {
                    let comparison = crate::diff::compare_responses(
                        baseline.get("response"),
                        target.get("response"),
                    );
                    let Some(comparison) = comparison else {
                        state.error = Some("所选记录缺少可对比的响应数据".into());
                        return;
                    };
                    let label = |value: &Value| -> String {
                        let name = value.get("name").and_then(Value::as_str)
                            .or_else(|| value.get("subjectName").and_then(Value::as_str))
                            .unwrap_or("历史记录");
                        let at = value.get("at").and_then(Value::as_u64).unwrap_or(0);
                        format!("{name} · {at}")
                    };
                    state.history_diff = Some(json!({
                        "baselineId": baseline_id,
                        "targetId": target_id,
                        "baselineLabel": label(&baseline),
                        "targetLabel": label(&target),
                        "baselineAt": baseline.get("at").cloned().unwrap_or(Value::Null),
                        "targetAt": target.get("at").cloned().unwrap_or(Value::Null),
                        "comparison": comparison.to_value(),
                        "comparedAt": now_ms(),
                    }));
                    state.modal.clear();
                }
                (Err(error), _) | (_, Err(error)) => state.error = Some(error),
            }
        }
        "clear-compare" => {
            state.history_diff = None;
        }
        "delete" => {
            match crate::engine::history_delete(&id) {
                Ok(()) => {
                    state.history_items.retain(|item| item.get("id").and_then(Value::as_str) != Some(id.as_str()));
                    if state.history_detail.as_ref().and_then(|d| d.get("id")).and_then(Value::as_str) == Some(id.as_str()) {
                        state.history_detail = None;
                    }
                    if let Some(diff) = &state.history_diff
                        && (diff.get("baselineId").and_then(Value::as_str) == Some(id.as_str())
                            || diff.get("targetId").and_then(Value::as_str) == Some(id.as_str())) {
                        state.history_diff = None;
                    }
                    toast(state, "warn", "历史记录已删除");
                }
                Err(error) => state.error = Some(error),
            }
        }
        "clear" => {
            match crate::engine::history_clear() {
                Ok(count) => {
                    state.history_items.clear();
                    state.history_detail = None;
                    state.history_diff = None;
                    state.history_next_cursor = None;
                    state.snapshot["history"] = json!([]);
                    state_toast_and_log(state, "ok", format!("已清空 {count} 条历史记录"));
                }
                Err(error) => state.error = Some(error),
            }
        }
        "replay" => {
            match crate::engine::history_get(&id) {
                Ok(detail) => {
                    let request = detail.get("request").cloned().unwrap_or_else(|| default_draft("", "历史重放", "GET"));
                    let mut draft = draft_from_request(&request);
                    let name = format!("重放 · {}", detail.get("name").and_then(Value::as_str).unwrap_or("请求"));
                    draft["name"] = json!(name);
                    draft["id"] = json!("");
                    let method = draft.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
                    let tab_id = format!("history:{}", state.generation);
                    open_new_tab(state, tab_id, "request", &name, &method, draft, false);
                    state.view = "apis".into();
                    state.modal.clear();
                    if payload.get("send").and_then(Value::as_bool).unwrap_or(false) {
                        handle_send_current(state).await;
                    }
                    toast(state, "ok", "已载入历史请求");
                }
                Err(error) => state.error = Some(error),
            }
        }
        "stats" => {
            state.history_stats = crate::engine::history_stats().ok();
        }
        _ => {}
    }
}

fn apply_template(state: &mut WorkspaceSnapshot, template: &str) {
    if active_tab_frozen(state) {
        return;
    }
    let mut draft = state.draft.clone();
    let inserted = match template {
        "auth-bearer" => {
            draft["auth"] = json!({ "type": "bearer", "token": "{{token}}" });
            "Bearer 鉴权已写入当前请求"
        }
        "json" => {
            draft["body"] = json!({ "type": "json", "content": "{\n  \"name\": \"demo\"\n}" });
            "JSON 请求体模板已写入当前请求"
        }
        "form" => {
            draft["body"] = json!({ "type": "formUrlEncoded", "items": [
                { "id": "tpl-form-1", "key": "field", "value": "value", "enabled": true }
            ] });
            "表单请求体模板已写入当前请求"
        }
        "pre-script" => {
            let current = draft.get("preScript").and_then(Value::as_str).unwrap_or_default();
            draft["preScript"] = json!(format!("{current}// 在发送前执行\n"));
            "前置脚本片段已插入"
        }
        "assertion" => {
            let assertions = field_mut(&mut draft, "assertions", || json!([]));
            if let Some(rows) = assertions.as_array_mut() {
                let id = next_generated_id(rows, "row-tpl", state.generation);
                rows.push(json!({ "id": id, "expression": "status == 200", "enabled": true }));
            }
            "状态码断言已添加"
        }
        "soap" => {
            draft["protocol"] = json!("soap");
            draft["soap"] = json!({
                "soapAction": "",
                "envelope": "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<soap:Envelope xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\">\n  <soap:Body>\n  </soap:Body>\n</soap:Envelope>"
            });
            "SOAP 信封模板已写入当前请求"
        }
        "graphql" => {
            draft["body"] = json!({ "type": "graphql", "query": "query { __typename }", "variables": "{}" });
            "GraphQL 查询模板已写入当前请求"
        }
        "health" => {
            draft["method"] = json!("GET");
            draft["url"] = json!("{{baseUrl}}/health");
            draft["body"] = json!({ "type": "none" });
            "健康检查模板已写入（使用环境变量 {{baseUrl}}，不硬编码主机）"
        }
        _ => "未知模板",
    };
    commit_draft(state, draft);
    state.modal_fields.insert("templateResult".into(), inserted.into());
    state.modal_fields.insert("template".into(), template.into());
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) = (hex_digit(bytes[index + 1]), hex_digit(bytes[index + 2]))
        {
            let value = (high << 4) | low;
                out.push(value);
                index += 3;
                continue;
        }
        if bytes[index] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[index]);
        }
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn parse_bulk_query(text: &str) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    let trimmed = text.trim();
    let source = match top_level_delimiter(trimmed, '?') {
        Some(index) => &trimmed[index + 1..],
        None => trimmed,
    };
    let source = match top_level_delimiter(source, '#') {
        Some(index) => &source[..index],
        None => source,
    };
    for segment in source.split(['&', '\n']) {
        let segment = segment.trim();
        if segment.is_empty() {
            continue;
        }
        let (key, value) = segment.split_once('=').unwrap_or((segment, ""));
        rows.push((percent_decode(key.trim()), percent_decode(value.trim())));
    }
    rows
}

fn top_level_delimiter(input: &str, delimiter: char) -> Option<usize> {
    let mut depth = 0usize;
    for (index, ch) in input.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ch if ch == delimiter && depth == 0 => return Some(index),
            _ => {}
        }
    }
    None
}

fn apply_bulk_query(state: &mut WorkspaceSnapshot, text: &str, generation: Generation) {
    if active_tab_frozen(state) {
        return;
    }
    let parsed = parse_bulk_query(text);
    if parsed.is_empty() {
        state.error = Some("未解析到查询参数".into());
        return;
    }
    let count = parsed.len();
    modify_draft(state, |draft| {
        let query = field_mut(draft, "query", || json!([]));
        if let Some(rows) = query.as_array_mut() {
            for (key, value) in parsed {
                let id = next_row_id(rows, "query", generation);
                rows.push(json!({ "id": id, "key": key, "value": value, "enabled": true }));
            }
        }
    });
    state.modal.clear();
    state_toast_and_log(state, "ok", format!("已批量粘贴 {count} 个查询参数"));
}

async fn apply_ai_generate(state: &mut WorkspaceSnapshot, payload: &Value) {
    let settings = state.snapshot.get("settings").cloned().unwrap_or_else(|| json!({}));
    if let Some(text) = payload.get("applyText").and_then(Value::as_str) {
        apply_ai_text(state, text);
        return;
    }
    let prompt = payload.get("prompt").and_then(Value::as_str).unwrap_or_default().trim().to_string();
    if prompt.is_empty() {
        state.error = Some("请输入 AI 生成提示".into());
        return;
    }
    let system = "You are an API request generator. Return ONLY JSON with fields: \
method, url, headers (array of {key,value}), query (array of {key,value}), \
body ({type,content}). Do not include explanations or secrets.";
    state.ai_result = Some(json!({ "loading": true }));
    match crate::engine::ai_chat(&settings, system, &prompt).await {
        Ok(text) => {
            state.ai_result = Some(json!({ "ok": true, "text": text }));
            state_toast_and_log(state, "ok", "AI 生成完成");
        }
        Err(error) => {
            state.ai_result = Some(json!({ "ok": false, "error": error }));
            state.error = Some(error);
        }
    }
}

fn apply_ai_text(state: &mut WorkspaceSnapshot, text: &str) {
    let cleaned = text.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
    let Ok(parsed) = serde_json::from_str::<Value>(cleaned) else {
        state.error = Some("AI 输出不是合法 JSON 请求".into());
        return;
    };
    let mut draft = state.draft.clone();
    if let Some(method) = parsed.get("method").and_then(Value::as_str) {
        draft["method"] = json!(method.to_ascii_uppercase());
    }
    if let Some(url) = parsed.get("url").and_then(Value::as_str) {
        draft["url"] = json!(url);
    }
    let rows = |key: &str| -> Option<Value> {
        let rows = parsed.get(key)?.as_array()?;
        let mut out = Vec::new();
        for (index, row) in rows.iter().enumerate() {
            let key = row.get("key").and_then(Value::as_str).unwrap_or_default();
            let value = row.get("value").and_then(Value::as_str).unwrap_or_default();
            if key.is_empty() {
                continue;
            }
            out.push(json!({
                "id": format!("ai-{key}-{index}"), "key": key, "value": value, "enabled": true
            }));
        }
        Some(Value::Array(out))
    };
    if let Some(headers) = rows("headers") {
        draft["headers"] = headers;
    }
    if let Some(query) = rows("query") {
        draft["query"] = query;
    }
    if let Some(body) = parsed.get("body").filter(|b| b.is_object()) {
        draft["body"] = body.clone();
    }
    commit_draft(state, draft);
    state.ai_result = Some(json!({ "ok": true, "applied": true }));
    state.modal.clear();
    toast(state, "ok", "AI 生成结果已应用到当前请求");
}

async fn apply_benchmark(state: &mut WorkspaceSnapshot, payload: &Value) {
    let total = payload.get("total").and_then(Value::as_u64).unwrap_or(10) as usize;
    let concurrency = payload.get("concurrency").and_then(Value::as_u64).unwrap_or(2) as usize;
    let base_settings = state.snapshot.get("settings").cloned().unwrap_or_else(|| json!({}));
    let draft = state.draft.clone();
    let settings = request_settings(&draft, &base_settings);
    let variables = env_variables(state);
    match crate::engine::benchmark_run_with_variables(&draft, &settings, &variables, total, concurrency).await {
        Ok(report) => {
            state.bench_result = Some(report.clone());
            let name = draft.get("name").and_then(Value::as_str).unwrap_or("压测");
            let method = draft.get("method").and_then(Value::as_str).unwrap_or("GET");
            let url = draft.get("url").and_then(Value::as_str).unwrap_or_default();
            record_history(state, "benchmark", None, &format!("压测 · {name}"), method, url, None, Some(json!({
                "ok": report.get("failed").and_then(Value::as_u64).unwrap_or(1) == 0,
                "timeMs": report.get("timeMs").cloned().unwrap_or(json!(0)),
                "total": report.get("total").cloned().unwrap_or(json!(0)),
                "passed": report.get("success").cloned().unwrap_or(json!(0)),
                "failed": report.get("failed").cloned().unwrap_or(json!(0)),
                "benchmark": { "report": report },
            })));
            state_toast_and_log(state, "ok", format!(
                "压测完成: {} 成功 / {} 失败 · {:.1} RPS",
                report.get("success").and_then(Value::as_u64).unwrap_or(0),
                report.get("failed").and_then(Value::as_u64).unwrap_or(0),
                report.get("rps").and_then(Value::as_f64).unwrap_or(0.0),
            ));
        }
        Err(error) => {
            state.bench_result = Some(json!({ "error": error }));
            state.error = Some(error);
        }
    }
}

fn apply_mock_rules(state: &WorkspaceSnapshot) -> Result<Vec<reqora_core::service::mock::MockRule>, String> {
    ensure_mock_rules(state)?;
    let rules = state.snapshot.get("mockRules").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut parsed = Vec::new();
    for rule in rules {
        parsed.push(serde_json::from_value::<reqora_core::service::mock::MockRule>(rule)
            .map_err(|error| format!("Mock 规则无效: {error}"))?);
    }
    Ok(parsed)
}

fn ensure_mock_rules(state: &WorkspaceSnapshot) -> Result<(), String> {
    // `snapshot` is mutated by callers before parsing; this just validates the
    // array shape early so a malformed snapshot produces a clear message.
    if let Some(rules) = state.snapshot.get("mockRules")
        && !rules.is_array() && !rules.is_null() {
            return Err("mockRules 必须是数组".into());
        }
    Ok(())
}

async fn apply_mock_op(state: &mut WorkspaceSnapshot, payload: &Value) {
    ensure_arrays(&mut state.snapshot);
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default();
    let str_at = |key: &str| payload.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    match op {
        "add-rule" | "update-rule" => {
            let id = if str_at("id").is_empty() {
                state.snapshot.get("mockRules").and_then(Value::as_array)
                    .map(|rows| next_generated_id(rows, "mock-rule", state.generation))
                    .unwrap_or_else(|| format!("mock-rule-{}", state.generation))
            } else {
                str_at("id")
            };
            let method = if str_at("method").is_empty() { "GET".to_string() } else { str_at("method").to_ascii_uppercase() };
            let path = if str_at("path").is_empty() { "/".to_string() } else { str_at("path") };
            let status = payload.get("status").and_then(Value::as_u64).unwrap_or(200);
            if !(100..=599).contains(&status) {
                state.error = Some("Mock 状态码必须在 100-599 之间".into());
                return;
            }
            if !crate::mock_tools::MOCK_SUPPORTED_METHODS.contains(&method.as_str()) {
                state.error = Some(format!("Mock 规则方法无效: {method}"));
                return;
            }
            if !path.starts_with('/') {
                state.error = Some("Mock 规则路径必须以 / 开头".into());
                return;
            }
            let delay_ms = payload.get("delayMs").and_then(Value::as_u64).unwrap_or(0);
            if delay_ms > 60_000 {
                state.error = Some("Mock 延迟最多 60000 ms".into());
                return;
            }
            let existing_rule = state
                .snapshot
                .get("mockRules")
                .and_then(Value::as_array)
                .and_then(|rules| {
                    rules
                        .iter()
                        .find(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str()))
                })
                .cloned();
            let conditions = if let Some(items) = payload.get("conditions").and_then(Value::as_array) {
                match crate::mock_tools::validate_conditions_array(items) {
                    Ok(rows) => rows,
                    Err(error) => {
                        state.error = Some(error);
                        return;
                    }
                }
            } else if let Some(text) = payload
                .get("conditionsText")
                .and_then(Value::as_str)
                .or_else(|| payload.get("conditions").and_then(Value::as_str))
            {
                match crate::mock_tools::parse_condition_text(text) {
                    Ok(rows) => rows,
                    Err(error) => {
                        state.error = Some(error);
                        return;
                    }
                }
            } else {
                existing_rule
                    .as_ref()
                    .and_then(|rule| rule.get("conditions"))
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
            };
            let headers = if let Some(items) = payload.get("headers").and_then(Value::as_array) {
                match crate::mock_tools::validate_headers_array(items) {
                    Ok(rows) => rows,
                    Err(error) => {
                        state.error = Some(error);
                        return;
                    }
                }
            } else if let Some(text) = payload
                .get("headersText")
                .and_then(Value::as_str)
                .or_else(|| payload.get("headers").and_then(Value::as_str))
            {
                match crate::mock_tools::parse_headers_text(text) {
                    Ok(rows) => rows,
                    Err(error) => {
                        state.error = Some(error);
                        return;
                    }
                }
            } else {
                existing_rule
                    .as_ref()
                    .and_then(|rule| rule.get("headers"))
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
            };
            let rule = json!({
                "id": id, "method": method, "path": path, "status": status,
                "contentType": if str_at("contentType").is_empty() { "application/json".to_string() } else { str_at("contentType") },
                "body": str_at("body"),
                "delayMs": delay_ms,
                "description": str_at("description"),
                "smart": payload.get("smart").and_then(Value::as_bool).unwrap_or(false),
                "conditions": conditions,
                "headers": headers,
            });
            if let Some(rules) = state.snapshot.get_mut("mockRules").and_then(Value::as_array_mut) {
                if let Some(existing) = rules.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str())) {
                    *existing = rule;
                } else {
                    rules.push(rule);
                }
            }
            state.modal.clear();
        }
        "delete-rule" => {
            let id = str_at("id");
            if let Some(rules) = state.snapshot.get_mut("mockRules").and_then(Value::as_array_mut) {
                rules.retain(|item| item.get("id").and_then(Value::as_str) != Some(id.as_str()));
            }
            state.modal.clear();
        }
        "start" => {
            let port = payload.get("port").and_then(Value::as_u64)
                .or_else(|| state.modal_fields.get("mock.port").and_then(|p| p.parse::<u64>().ok()))
                .unwrap_or(0);
            if port == 0 || port > 65535 {
                state.error = Some("Mock 端口必须在 1-65535 之间".into());
                return;
            }
            match apply_mock_rules(state) {
                Ok(rules) => match crate::engine::mock_start(port as u16, rules).await {
                    Ok(info) => {
                        state.mock_status = Some(crate::engine::mock_status());
                        state.protocol_result = Some(json!({ "ok": true, "kind": "mock-start", "result": info }));
                        state_toast_and_log(state, "ok", format!("Mock 服务已启动于 127.0.0.1:{port}"));
                    }
                    Err(error) => {
                        state.mock_status = Some(crate::engine::mock_status());
                        state.error = Some(error);
                    }
                },
                Err(error) => state.error = Some(error),
            }
        }
        "stop" => {
            crate::engine::mock_stop().await;
            state.mock_status = Some(crate::engine::mock_status());
            state.protocol_result = Some(json!({ "ok": true, "kind": "mock-stop" }));
            toast(state, "ok", "Mock 服务已停止");
        }
        "status" => {
            state.mock_status = Some(crate::engine::mock_status());
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Git-native sync channel (managed worker; baseline in local sync state)
// ---------------------------------------------------------------------------

fn apply_sync_saved_fields(state: &mut WorkspaceSnapshot, saved: &Value) {
    if let Some(dir) = saved.get("dir").and_then(Value::as_str) {
        state.git_dir = dir.to_string();
    }
    if let Some(auto) = saved.get("autoPull").and_then(Value::as_bool) {
        state.git_auto_pull = auto;
    }
    if let Some(last) = saved.get("lastSyncAt").and_then(Value::as_u64) {
        state.git_last_sync_at = last;
    }
    state.git_baseline = saved.get("baseline").filter(|value| value.is_object()).cloned();
    state.git_conflicts = saved.get("conflicts").and_then(Value::as_array).cloned().unwrap_or_default();
    state.git_resolutions = saved.get("resolutions").and_then(Value::as_object).map(|map| {
        map.iter().filter_map(|(key, value)| value.as_str().map(|text| (key.clone(), text.to_string()))).collect()
    }).unwrap_or_default();
}

fn reset_sync_fields_from_snapshot(state: &mut WorkspaceSnapshot) {
    state.sync_mode = "local".into();
    state.git_dir = String::new();
    state.git_auto_pull = false;
    state.git_busy = false;
    state.git_error = None;
    state.git_notice = None;
    state.git_last_sync_at = 0;
    state.git_conflicts.clear();
    state.git_resolutions.clear();
    state.git_status = None;
    state.git_baseline = None;
    if let Ok(saved) = crate::engine::git_sync_state_load(&crate::engine::active_project_id()) {
        apply_sync_saved_fields(state, &saved);
    }
    let settings = state.snapshot.get("settings").cloned().unwrap_or_else(|| json!({}));
    if let Some(mode) = settings.get("syncMode").and_then(Value::as_str) {
        state.sync_mode = if mode == "git" { "git".into() } else { "local".into() };
    }
    if let Some(dir) = settings.get("gitSyncDir").and_then(Value::as_str) {
        state.git_dir = dir.to_string();
    }
    if let Some(auto) = settings.get("gitAutoPull").and_then(Value::as_bool) {
        state.git_auto_pull = auto;
    }
}

fn sync_state_value(state: &WorkspaceSnapshot) -> Value {
    json!({
        "dir": state.git_dir,
        "autoPull": state.git_auto_pull,
        "lastSyncAt": state.git_last_sync_at,
        "baseline": state.git_baseline,
        "conflicts": state.git_conflicts,
        "resolutions": state.git_resolutions,
    })
}

fn save_sync_state(state: &WorkspaceSnapshot) -> Result<(), String> {
    let project_id = crate::engine::active_project_id();
    crate::engine::git_sync_state_save(&project_id, &sync_state_value(state))
}

fn read_sync_files(dir: &str) -> Result<BTreeMap<String, String>, String> {
    let value = crate::engine::git_sync_read_files(dir)?;
    let object = value.as_object().ok_or_else(|| "Git 同步文件响应不是对象".to_string())?;
    let mut files = BTreeMap::new();
    for (name, content) in object {
        let text = content.as_str().ok_or_else(|| format!("同步文件内容不是字符串：{name}"))?;
        files.insert(name.clone(), text.to_string());
    }
    Ok(files)
}

fn git_result_text(result: &Value) -> String {
    let stderr = result.get("stderr").and_then(Value::as_str).unwrap_or_default().trim();
    let stdout = result.get("stdout").and_then(Value::as_str).unwrap_or_default().trim();
    let text = if !stderr.is_empty() { stderr } else if !stdout.is_empty() { stdout } else {
        return format!("退出码 {}", result.get("code").and_then(Value::as_i64).unwrap_or(-1));
    };
    crate::redact::redact_free_text(text)
}

fn refresh_git_status(state: &mut WorkspaceSnapshot) {
    let dir = state.git_dir.trim().to_string();
    if dir.is_empty() {
        state.git_status = None;
        return;
    }
    match crate::engine::git_sync_status(&dir) {
        Ok(status) => { state.git_status = Some(status); }
        Err(error) => {
            let message = crate::redact::redact_free_text(&error);
            state.git_status = Some(json!({ "available": false, "error": message }));
        }
    }
}

fn enter_external_conflict(state: &mut WorkspaceSnapshot) {
    state.conflict = Some("检测到 MCP / CLI 写入了新数据，但本地还有未保存的编辑。点「刷新（保留外部改动）」加载最新用例，或「备份并覆盖」保留当前编辑。".into());
    state.error = None;
    push_log(state, "检测到外部写入，自动保存已暂停；请在冲突合并中选择保留本地或采用外部版本");
    toast(state, "warn", "检测到外部写入（MCP / CLI），自动保存已暂停");
}

fn save_current_checked(state: &mut WorkspaceSnapshot) {
    if !state.loaded {
        state.error = Some("工作区尚未成功加载，当前为只读浏览，设置不会写入磁盘".into());
        return;
    }
    let snapshot = state.snapshot.clone();
    match crate::engine::save_workspace_checked(&snapshot, state.workspace_rev, false) {
        Ok(reqora_lib::storage::SaveResult::Saved(rev)) => {
            state.workspace_rev = Some(rev.rev);
            state.disk_base = Some(snapshot);
        }
        Ok(reqora_lib::storage::SaveResult::Conflict(_)) => enter_external_conflict(state),
        Err(error) => {
            let message = crate::redact::redact_free_text(&error);
            state.error = Some(message.clone());
            toast(state, "error", format!("工作区保存失败: {message}"));
        }
    }
}

fn run_git_sync(
    state: &mut WorkspaceSnapshot,
    pull: bool,
    commit: bool,
    push: bool,
    message: Option<&str>,
) {
    if !state.loaded {
        state.error = Some("工作区尚未成功加载，已禁止 Git 同步写入".into());
        return;
    }
    let dir = state.git_dir.trim().to_string();
    if dir.is_empty() {
        state.git_error = Some("请先配置 Git 同步目录".into());
        return;
    }
    if state.git_busy {
        // A blocking sync is already in flight (pre-published as git_busy).
        return;
    }
    state.git_busy = true;
    state.git_error = None;
    state.git_notice = None;
    let mut warnings: Vec<String> = Vec::new();
    if pull {
        match crate::engine::git_sync_status(&dir) {
            Ok(status)
                if status.get("available").and_then(Value::as_bool) == Some(true)
                    && status.get("repo").and_then(Value::as_bool) == Some(true) =>
            {
                match crate::engine::git_sync_run(&dir, "pull", None) {
                    Ok(result) if result.get("ok").and_then(Value::as_bool) == Some(true) => {}
                    Ok(result) => warnings.push(format!("Git pull 未完成: {}", git_result_text(&result))),
                    Err(error) => warnings.push(format!(
                        "Git pull 未完成: {}", crate::redact::redact_free_text(&error)
                    )),
                }
            }
            Ok(_) => warnings.push("同步目录不是 Git 仓库，已跳过拉取".into()),
            Err(error) => warnings.push(format!(
                "Git 状态不可用，已跳过拉取: {}", crate::redact::redact_free_text(&error)
            )),
        }
    }
    let files = match read_sync_files(&dir) {
        Ok(files) => files,
        Err(error) => {
            state.git_error = Some(format!("读取 Git 同步文件失败: {}", crate::redact::redact_free_text(&error)));
            refresh_git_status(state);
            state.git_busy = false;
            return;
        }
    };
    let baseline = state
        .git_baseline
        .as_ref()
        .filter(|value| value.get("dir").and_then(Value::as_str) == Some(dir.as_str()));
    let resolutions = state.git_resolutions.clone();
    let plan = match crate::git_native::plan_git_sync(&state.snapshot, &files, baseline, &resolutions) {
        Ok(plan) => plan,
        Err(error) => {
            state.git_error = Some(format!("Git 同步规划失败: {}", crate::redact::redact_free_text(&error)));
            refresh_git_status(state);
            state.git_busy = false;
            return;
        }
    };
    if !plan.conflicts.is_empty() {
        state.git_conflicts = plan.conflicts;
        state.git_last_sync_at = 0;
        state.git_notice = Some(format!(
            "检测到 {} 个 Git 同步冲突；未写入快照或文件，请选择「用本地」或「用 Git」裁决后应用",
            state.git_conflicts.len()
        ));
        if let Err(error) = save_sync_state(state) {
            state.git_error = Some(format!("Git 同步状态保存失败: {}", crate::redact::redact_free_text(&error)));
        }
        refresh_git_status(state);
        state.git_busy = false;
        return;
    }
    let changed_count = plan.changed_files.len();
    let git_changes = plan.git_changes;
    let mut tail_warnings = plan.warnings.clone();
    let mut candidate = plan.snapshot.clone();
    ensure_arrays(&mut candidate);
    if candidate.get("mockRules").and_then(Value::as_array).is_none() {
        candidate["mockRules"] = json!([]);
    }
    match crate::engine::save_workspace_checked(&candidate, state.workspace_rev, false) {
        Ok(reqora_lib::storage::SaveResult::Saved(rev)) => {
            state.workspace_rev = Some(rev.rev);
            state.snapshot = candidate.clone();
            state.disk_base = Some(candidate);
            if !plan.changed_files.is_empty() {
                let files_value = serde_json::to_value(&plan.changed_files).unwrap_or_else(|_| json!({}));
                if let Err(error) = crate::engine::git_sync_write_files(&dir, &files_value) {
                    state.git_error = Some(format!(
                        "写入 Git 同步文件失败（快照已合并保存，基线未推进）: {}",
                        crate::redact::redact_free_text(&error)
                    ));
                    refresh_git_status(state);
                    state.git_busy = false;
                    return;
                }
            }
            state.git_baseline = Some(json!({
                "dir": dir,
                "files": plan.files,
                "rows": plan.rows,
                "at": now_ms(),
            }));
            state.git_conflicts.clear();
            state.git_resolutions.clear();
            state.git_last_sync_at = now_ms();
            if let Err(error) = save_sync_state(state) {
                state.git_error = Some(format!("Git 同步状态保存失败: {}", crate::redact::redact_free_text(&error)));
            }
            if commit {
                match crate::engine::git_sync_run(&dir, "commit", message) {
                    Ok(result) if result.get("ok").and_then(Value::as_bool) == Some(true) => {}
                    Ok(result) => tail_warnings.push(format!("Git commit 未完成: {}", git_result_text(&result))),
                    Err(error) => tail_warnings.push(format!(
                        "Git commit 未完成: {}", crate::redact::redact_free_text(&error)
                    )),
                }
            }
            if push {
                match crate::engine::git_sync_run(&dir, "push", None) {
                    Ok(result) if result.get("ok").and_then(Value::as_bool) == Some(true) => {}
                    Ok(result) => tail_warnings.push(format!("Git push 未完成: {}", git_result_text(&result))),
                    Err(error) => tail_warnings.push(format!(
                        "Git push 未完成: {}", crate::redact::redact_free_text(&error)
                    )),
                }
            }
            refresh_git_status(state);
            if state.git_error.is_none() {
                let suffix = if tail_warnings.is_empty() {
                    String::new()
                } else {
                    format!("；提示: {}", tail_warnings.join("；"))
                };
                state.git_notice = Some(format!(
                    "Git 同步完成：写入 {changed_count} 个文件，应用 Git 变更 {git_changes} 项{suffix}"
                ));
            }
            state.git_busy = false;
        }
        Ok(reqora_lib::storage::SaveResult::Conflict(_)) => {
            enter_external_conflict(state);
            state.git_notice = Some("检测到外部写入冲突，Git 同步未写入任何文件".into());
            refresh_git_status(state);
            state.git_busy = false;
        }
        Err(error) => {
            let message = crate::redact::redact_free_text(&error);
            state.git_error = Some(format!("Git 同步保存快照失败: {message}"));
            refresh_git_status(state);
            state.git_busy = false;
        }
    }
}

fn run_git_action(state: &mut WorkspaceSnapshot, action: &str, message: Option<&str>) {
    if !state.loaded {
        state.error = Some("工作区尚未成功加载，已禁止 Git 同步操作".into());
        return;
    }
    if !matches!(action, "init" | "pull" | "push" | "commit") {
        state.git_error = Some(format!("不支持的 Git 操作：{action}"));
        return;
    }
    let dir = state.git_dir.trim().to_string();
    if dir.is_empty() {
        state.git_error = Some("请先配置 Git 同步目录".into());
        return;
    }
    if state.git_busy {
        // A blocking sync is already in flight (pre-published as git_busy).
        return;
    }
    state.git_busy = true;
    state.git_error = None;
    state.git_notice = None;
    match crate::engine::git_sync_run(&dir, action, message) {
        Ok(result) if result.get("ok").and_then(Value::as_bool) == Some(true) => {
            state.git_notice = Some(format!("Git {action} 完成"));
        }
        Ok(result) => {
            state.git_error = Some(format!("Git {action} 失败: {}", git_result_text(&result)));
        }
        Err(error) => {
            state.git_error = Some(format!("Git {action} 失败: {}", crate::redact::redact_free_text(&error)));
        }
    }
    refresh_git_status(state);
    state.git_busy = false;
}

fn convert_snapshot_to_git(state: &mut WorkspaceSnapshot) {
    if !state.loaded {
        state.error = Some("工作区尚未成功加载，已禁止写入 Git 同步文件".into());
        return;
    }
    let dir = state.git_dir.trim().to_string();
    if dir.is_empty() {
        state.git_error = Some("请先配置 Git 同步目录".into());
        return;
    }
    let files = crate::git_native::snapshot_to_git_files(&state.snapshot);
    let files_value = match serde_json::to_value(&files) {
        Ok(value) => value,
        Err(error) => {
            state.git_error = Some(format!("导出 Git 文件失败: {}", crate::redact::redact_free_text(&error.to_string())));
            return;
        }
    };
    if let Err(error) = crate::engine::git_sync_write_files(&dir, &files_value) {
        state.git_error = Some(format!(
            "导出 Git 文件失败: {}", crate::redact::redact_free_text(&error)
        ));
        return;
    }
    state.sync_mode = "git".into();
    persist_ui_setting(state, "syncMode", json!("git"));
    persist_ui_setting(state, "gitSyncDir", json!(dir));
    state.git_baseline = Some(json!({
        "dir": dir,
        "files": files,
        "rows": crate::git_native::project_git_sync_rows(&state.snapshot),
        "at": now_ms(),
    }));
    state.git_conflicts.clear();
    state.git_resolutions.clear();
    state.git_last_sync_at = now_ms();
    if let Err(error) = save_sync_state(state) {
        state.git_error = Some(format!("Git 同步状态保存失败: {}", crate::redact::redact_free_text(&error)));
    }
    save_current_checked(state);
    refresh_git_status(state);
    state.git_notice = Some("已将工作区导出到 Git 同步目录，并切换到 Git 通道".into());
}

fn apply_sync_op(state: &mut WorkspaceSnapshot, payload: &Value) {
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default();
    match op {
        "set-mode" => {
            let mode = payload.get("mode").and_then(Value::as_str).unwrap_or_default();
            if mode != "local" && mode != "git" {
                state.git_error = Some("云端通道依赖远端服务配置，当前仅支持本地与 Git 同步通道".into());
                return;
            }
            state.sync_mode = mode.to_string();
            state.git_error = None;
            persist_ui_setting(state, "syncMode", json!(mode));
            save_current_checked(state);
            if mode == "git" && !state.git_dir.trim().is_empty() {
                refresh_git_status(state);
            }
        }
        "set-dir" => {
            let dir = payload.get("dir").and_then(Value::as_str).unwrap_or_default().trim().to_string();
            if dir.len() > 4096 {
                state.git_error = Some("Git 同步目录过长".into());
                return;
            }
            let changed = dir != state.git_dir;
            state.git_dir = dir.clone();
            state.modal_fields.insert("gitSyncDir".into(), dir.clone());
            if changed {
                state.git_baseline = None;
                state.git_conflicts.clear();
                state.git_resolutions.clear();
                state.git_last_sync_at = 0;
                state.git_status = None;
                state.git_notice = None;
                state.git_error = None;
            }
            persist_ui_setting(state, "gitSyncDir", json!(dir));
            if let Err(error) = save_sync_state(state) {
                state.git_error = Some(format!("Git 同步状态保存失败: {}", crate::redact::redact_free_text(&error)));
            }
            save_current_checked(state);
            refresh_git_status(state);
        }
        "set-auto-pull" => {
            let value = payload
                .get("value")
                .and_then(Value::as_bool)
                .or_else(|| payload.get("value").and_then(Value::as_str).map(|text| matches!(text, "true" | "1" | "on")))
                .unwrap_or(!state.git_auto_pull);
            state.git_auto_pull = value;
            persist_ui_setting(state, "gitAutoPull", json!(value));
            if let Err(error) = save_sync_state(state) {
                state.git_error = Some(format!("Git 同步状态保存失败: {}", crate::redact::redact_free_text(&error)));
            }
            save_current_checked(state);
        }
        "refresh-status" => refresh_git_status(state),
        "sync" => {
            let pull = payload.get("pull").and_then(Value::as_bool).unwrap_or(state.git_auto_pull);
            let commit = payload.get("commit").and_then(Value::as_bool).unwrap_or(false);
            let push = payload.get("push").and_then(Value::as_bool).unwrap_or(false);
            let message = payload.get("message").and_then(Value::as_str);
            run_git_sync(state, pull, commit, push, message);
        }
        "apply-resolutions" => run_git_sync(state, false, false, false, None),
        "run-action" => {
            let action = payload.get("action").and_then(Value::as_str).unwrap_or_default();
            let message = payload.get("message").and_then(Value::as_str);
            run_git_action(state, action, message);
        }
        "resolve" => {
            let key = payload.get("key").and_then(Value::as_str).map(str::to_string).or_else(|| {
                let domain = payload.get("domain").and_then(Value::as_str)?;
                let id = payload.get("id").and_then(Value::as_str)?;
                Some(format!("{domain}:{id}"))
            });
            let choice = payload.get("choice").and_then(Value::as_str).unwrap_or_default();
            let Some(key) = key else {
                state.git_error = Some("缺少冲突条目标识".into());
                return;
            };
            if choice != "local" && choice != "git" {
                state.git_error = Some("冲突裁决只能是 local 或 git".into());
                return;
            }
            state.git_resolutions.insert(key, choice.to_string());
            if let Err(error) = save_sync_state(state) {
                state.git_error = Some(format!("Git 同步状态保存失败: {}", crate::redact::redact_free_text(&error)));
            } else {
                state.git_notice = Some(format!(
                    "已记录 {} 项冲突裁决；点击「应用裁决并同步」重新规划（未写入文件）",
                    state.git_resolutions.len()
                ));
            }
        }
        "convert-git" => convert_snapshot_to_git(state),
        "convert" => {
            let target = payload.get("target").and_then(Value::as_str).unwrap_or_default();
            match target {
                "git" => convert_snapshot_to_git(state),
                "server" => {
                    state.git_error = Some(
                        "Git → 服务端转换依赖云端行级同步，GPUI 尚未实现；本地数据未改动".into(),
                    );
                }
                other => { state.git_error = Some(format!("不支持的转换目标：{other}")); }
            }
        }
        "clear-conflicts" => {
            state.git_conflicts.clear();
            state.git_resolutions.clear();
            state.git_notice = None;
            state.git_error = None;
            if let Err(error) = save_sync_state(state) {
                state.git_error = Some(format!("Git 同步状态保存失败: {}", crate::redact::redact_free_text(&error)));
            }
        }
        _ => {
            state.git_error = Some(format!("不支持的 Git 同步操作：{op}"));
        }
    }
}

// ---------------------------------------------------------------------------
// Serial transition
// ---------------------------------------------------------------------------

/// State transition driven by the single worker. IO is delegated to the
/// desktop service layer; the generation gate and serialization order are
/// unit-tested without a GPU window.
fn build_import_preview(content: &str, format_hint: &str) -> crate::transfer::ImportPreview {
    use crate::transfer::ImportPreview;
    if format_hint.is_empty() || format_hint == "collection" {
        return crate::transfer::preview_import(content);
    }
    let detected = crate::transfer::detect_format(content);
    if detected != "unknown" && detected != format_hint {
        // A picked file is auto-detected when its content clearly identifies
        // another format; a card click only breaks ties for unknown content.
        return crate::transfer::preview_import(content);
    }
    let trimmed = content.trim();
    let input_error = if trimmed.len() > 20 * 1024 * 1024 {
        Some("导入内容超过 20MB，请拆分后再试".to_string())
    } else if trimmed.starts_with("PK\u{3}") || trimmed.starts_with("PK\u{4}") {
        Some("ZIP 压缩包请使用「选择文件」按钮导入".to_string())
    } else if trimmed.is_empty() {
        Some("导入内容不能为空".to_string())
    } else {
        None
    };
    let mut preview = ImportPreview { format: format_hint.to_string(), error: input_error, ..Default::default() };
    if preview.error.is_some() {
        return preview;
    }
    match crate::transfer::parse_import(trimmed, format_hint) {
        Ok(result) => {
            preview.collection_names = result.collections.iter()
                .map(|collection| collection.get("name").and_then(Value::as_str).unwrap_or_default().to_string())
                .collect();
            preview.request_count = result.collections.iter()
                .map(|collection| collection.get("items").and_then(Value::as_array).map(Vec::len).unwrap_or(0))
                .sum();
            preview.environment_names = result.environments.iter()
                .map(|env| env.get("name").and_then(Value::as_str).unwrap_or_default().to_string())
                .collect();
            preview.model_names = result.models.iter()
                .map(|model| model.get("name").and_then(Value::as_str).unwrap_or_default().to_string())
                .collect();
            let mut seen: HashSet<String> = HashSet::new();
            for env in &result.environments {
                for row in env.get("variables").and_then(Value::as_array).into_iter().flatten() {
                    let key = row.get("key").and_then(Value::as_str).unwrap_or_default().trim();
                    if !key.is_empty() && seen.insert(key.to_string()) {
                        preview.variable_names.push(key.to_string());
                    }
                }
            }
            preview.warnings = result.warnings;
        }
        Err(error) => preview.error = Some(error),
    }
    preview
}

fn stage_import_preview(state: &mut WorkspaceSnapshot, content: String, name: String, format_hint: &str) {
    let preview = build_import_preview(&content, format_hint);
    state.modal_fields.insert("import.preview".into(), serde_json::to_string(&preview).unwrap_or_default());
    state.modal_fields.insert("import.pendingContent".into(), content);
    state.modal_fields.insert("import.pendingName".into(), name);
    state.modal_fields.remove("import.message");
    state.modal_fields.remove("import.messageKind");
}

fn set_import_message(state: &mut WorkspaceSnapshot, kind: &str, message: String) {
    state.modal_fields.insert("import.message".into(), message);
    state.modal_fields.insert("import.messageKind".into(), kind.into());
}

fn stage_zip_preview(state: &mut WorkspaceSnapshot, files: Vec<(String, Vec<u8>)>, name: String) {
    let encoded: Vec<(String, String)> = files.iter().map(|(n, b)| {
        (n.clone(), base64::Engine::encode(&base64::engine::general_purpose::STANDARD, b))
    }).collect();
    let parsed = crate::zip_package::parse_multi_files(files);
    match parsed {
        Ok(parsed) => {
            let preview = crate::zip_package::preview_from_result("reqora-zip", encoded.len(), &parsed);
            state.modal_fields.insert("import.preview".into(), serde_json::to_string(&preview).unwrap_or_default());
            state.modal_fields.insert("import.pendingContent".into(), String::new());
            state.modal_fields.insert("import.pendingName".into(), name);
            state.modal_fields.insert("import.pendingZipFiles".into(), serde_json::to_string(&encoded).unwrap_or_default());
            state.modal_fields.remove("import.message");
            state.modal_fields.remove("import.messageKind");
        }
        Err(error) => {
            let preview = crate::transfer::ImportPreview {
                format: "reqora-zip".into(),
                error: Some(error),
                ..Default::default()
            };
            state.modal_fields.insert("import.preview".into(), serde_json::to_string(&preview).unwrap_or_default());
            state.modal_fields.insert("import.pendingContent".into(), String::new());
            state.modal_fields.remove("import.pendingZipFiles");
        }
    }
}

async fn apply_transfer_op(state: &mut WorkspaceSnapshot, payload: &Value) {
    use crate::transfer::{ImportPreview, ImportTarget, NEW_COLLECTION, NEW_FOLDER};
    let op = payload.get("op").and_then(Value::as_str).unwrap_or_default().to_string();
    match op.as_str() {
        "pick-import-file" => {
            let hint = payload.get("format").and_then(Value::as_str).unwrap_or_default().to_string();
            let multi = payload.get("multi").and_then(Value::as_bool).unwrap_or(false);
            let dialog = rfd::AsyncFileDialog::new()
                .add_filter("支持的导入格式（含 ZIP 压缩包）", &["json", "yaml", "yml", "har", "txt", "sh", "curl", "http", "rest", "hurl", "bru", "zip"]);
            let handles = if multi {
                dialog.pick_files().await.unwrap_or_default()
            } else {
                dialog.pick_file().await.into_iter().collect()
            };
            if handles.len() > 1 || handles.iter().any(|h| crate::zip_package::is_zip_bytes(&std::fs::read(h.path()).unwrap_or_default())) {
                let mut files = Vec::new();
                let mut total = 0u64;
                for h in &handles {
                    if let Ok(meta) = std::fs::metadata(h.path()) {
                        total += meta.len();
                    }
                    if total > crate::zip_package::MAX_ZIP_BYTES as u64 * handles.len().min(4) as u64 {
                        set_import_message(state, "error", "所选文件总大小超过上限，请分批导入".into());
                        return;
                    }
                    if let Ok(bytes) = std::fs::read(h.path()) {
                        files.push((h.file_name(), bytes));
                    }
                }
                let label = if handles.len() > 1 {
                    format!("{} 等 {} 个文件", handles.first().map(|h| h.file_name()).unwrap_or_default(), handles.len())
                } else {
                    handles.first().map(|h| h.file_name()).unwrap_or_default()
                };
                stage_zip_preview(state, files, label);
                return;
            }
            let Some(handle) = handles.into_iter().next() else { return; };
            let name = handle.file_name();
            let path = handle.path().to_path_buf();
            if let Ok(meta) = std::fs::metadata(&path)
                && meta.len() > 20 * 1024 * 1024
            {
                let preview = ImportPreview {
                    format: if hint.is_empty() { "unknown".into() } else { hint.clone() },
                    error: Some("导入内容超过 20MB，请拆分后再试".into()),
                    ..Default::default()
                };
                state.modal_fields.insert("import.preview".into(), serde_json::to_string(&preview).unwrap_or_default());
                state.modal_fields.insert("import.pendingContent".into(), String::new());
                state.modal_fields.insert("import.pendingName".into(), name);
                state.modal_fields.remove("import.message");
                state.modal_fields.remove("import.messageKind");
                return;
            }
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let content = String::from_utf8_lossy(&bytes).into_owned();
                    stage_import_preview(state, content, name, &hint);
                }
                Err(error) => {
                    let template = tr_state(state, "modals.importExport.parseError");
                    set_import_message(state, "error", template.replace("{error}", &error.to_string()));
                }
            }
        }
        "preview-paste" => {
            let hint = payload.get("hint").and_then(Value::as_str).unwrap_or("collection").to_string();
            let content = state.modal_fields.get("import.text").cloned().unwrap_or_default();
            if content.trim().is_empty() {
                return;
            }
            let name_key = if hint == "curl" {
                "modals.importExport.pastedCurlName"
            } else {
                "modals.importExport.pastedDocName"
            };
            let name = tr_state(state, name_key);
            stage_import_preview(state, content, name, "collection");
        }
        "cancel-import" => {
            state.modal_fields.remove("import.preview");
            state.modal_fields.remove("import.pendingZipFiles");
            state.modal_fields.remove("import.pendingContent");
            state.modal_fields.remove("import.pendingName");
            state.modal_fields.remove("import.message");
            state.modal_fields.remove("import.messageKind");
        }
        "confirm-import" => {
            let content = state.modal_fields.get("import.pendingContent").cloned().unwrap_or_default();
            let parsed_preview = state.modal_fields.get("import.preview")
                .and_then(|raw| serde_json::from_str::<ImportPreview>(raw).ok());
            let Some(preview) = parsed_preview else {
                let message = tr_state(state, "modals.importExport.importFailed");
                set_import_message(state, "error", message.clone());
                state.error = Some(message);
                return;
            };
            if let Some(error) = preview.error.clone() {
                let message = tr_state(state, "modals.importExport.parseError").replace("{error}", &error);
                set_import_message(state, "error", message.clone());
                state.error = Some(message);
                return;
            }
            if let Some(raw_zip) = state.modal_fields.get("import.pendingZipFiles").cloned() {
                let decoded: Vec<(String, String)> = serde_json::from_str(&raw_zip).unwrap_or_default();
                let files: Vec<(String, Vec<u8>)> = decoded.into_iter().map(|(n, b)| {
                    let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b).unwrap_or_default();
                    (n, bytes)
                }).collect();
                match crate::zip_package::parse_multi_files(files) {
                    Ok(parsed) => {
                        let (next_snapshot, summary) = crate::zip_package::apply_package_import(&state.snapshot, &parsed);
                        state.snapshot = next_snapshot;
                        ensure_arrays(&mut state.snapshot);
                        recompute_preview(state);
                        state.modal_fields.remove("import.preview");
                        state.modal_fields.remove("import.pendingContent");
                        state.modal_fields.remove("import.pendingName");
                        state.modal_fields.remove("import.pendingZipFiles");
                        let message = format!("已导入 ZIP / 多文件包：{} 个集合、{} 个环境、{} 个新请求", parsed.collections.len(), parsed.environments.len(), summary.added_requests);
                        set_import_message(state, "ok", message.clone());
                        state.error = None;
                        toast(state, "ok", message);
                    }
                    Err(error) => {
                        set_import_message(state, "error", error.clone());
                        state.error = Some(error);
                    }
                }
                return;
            }
            let target_choice = state.modal_fields.get("import.targetCollection").cloned().unwrap_or_default();
            let placeholder = state.snapshot.get("collections").and_then(Value::as_array)
                .and_then(|cols| {
                    let active = state.snapshot.get("activeCollectionId").and_then(Value::as_str);
                    cols.iter().find(|col| active.is_some_and(|id| col.get("id").and_then(Value::as_str) == Some(id)))
                        .or_else(|| cols.first())
                })
                .and_then(|col| col.get("id")).and_then(Value::as_str).unwrap_or(NEW_COLLECTION).to_string();
            let target_choice = if target_choice.is_empty() { placeholder } else { target_choice };
            let collections = state.snapshot.get("collections").and_then(Value::as_array).cloned().unwrap_or_default();
            let existing_target = collections.iter().any(|col| col.get("id").and_then(Value::as_str) == Some(target_choice.as_str()));
            let target_is_new = target_choice == NEW_COLLECTION || !existing_target;
            let folder_choice = state.modal_fields.get("import.folderChoice").cloned().unwrap_or_else(|| crate::transfer::KEEP_FOLDER.to_string());
            let new_folder = state.modal_fields.get("import.newFolder").cloned().unwrap_or_default();
            if !target_is_new && folder_choice == NEW_FOLDER && new_folder.trim().is_empty() {
                let message = tr_state(state, "modals.importExport.folderMissing");
                set_import_message(state, "error", message.clone());
                state.error = Some(message);
                return;
            }
            let (folder_mode, folder) = if target_is_new {
                ("keep".to_string(), String::new())
            } else if folder_choice == crate::transfer::ROOT_FOLDER {
                ("root".to_string(), String::new())
            } else if folder_choice == NEW_FOLDER {
                ("prefix".to_string(), new_folder.trim().to_string())
            } else if folder_choice == crate::transfer::KEEP_FOLDER {
                ("keep".to_string(), String::new())
            } else {
                ("prefix".to_string(), folder_choice.trim().to_string())
            };
            let preserve_source_folders = state.modal_fields.get("import.preserveSource").map(|value| value != "0").unwrap_or(true);
            let new_collection_name = if target_is_new {
                state.modal_fields.get("import.newCollection").cloned().filter(|name| !name.trim().is_empty())
            } else {
                None
            };
            let target = ImportTarget {
                collection_id: if target_is_new { None } else { Some(target_choice.clone()) },
                new_collection_name: new_collection_name.clone(),
                folder_mode,
                folder,
                preserve_source_folders,
            };
            let parsed = match crate::transfer::parse_import(&content, &preview.format) {
                Ok(parsed) => parsed,
                Err(error) => {
                    let message = tr_state(state, "modals.importExport.parseError").replace("{error}", &error);
                    set_import_message(state, "error", message.clone());
                    state.error = Some(message);
                    return;
                }
            };
            let (next_snapshot, summary) = crate::transfer::apply_import(&state.snapshot, &parsed, &target, &preview.format);
            let pending_name = state.modal_fields.get("import.pendingName").cloned().unwrap_or_default();
            let pending_name = if pending_name.trim().is_empty() {
                preview.collection_names.first().cloned().unwrap_or_else(|| tr_state(state, "modals.importExport.pasteLabel"))
            } else {
                pending_name
            };
            state.snapshot = next_snapshot;
            ensure_arrays(&mut state.snapshot);
            recompute_preview(state);

            let tr = |key: &str| crate::i18n::t_for(crate::i18n::Lang::from_code(&state.lang), key);
            let only_environment = parsed.collections.is_empty() && (!parsed.environments.is_empty() || !parsed.models.is_empty());
            let destination = if only_environment {
                tr("modals.importExport.envDestination")
            } else if target_is_new {
                let name = new_collection_name
                    .or_else(|| parsed.collections.first().and_then(|col| col.get("name")).and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_else(|| "导入的集合".into());
                tr("modals.importExport.labelNewCollection").replace("{name}", &name)
            } else {
                let name = state.snapshot.get("collections").and_then(Value::as_array)
                    .and_then(|cols| cols.iter().find(|col| col.get("id").and_then(Value::as_str) == Some(target_choice.as_str())))
                    .and_then(|col| col.get("name")).and_then(Value::as_str).unwrap_or("集合").to_string();
                tr("modals.importExport.labelCollection").replace("{name}", &name)
            };
            let mut counts: Vec<String> = Vec::new();
            if summary.added_requests > 0 || summary.overwritten_requests > 0 {
                counts.push(tr("modals.importExport.requestCounts")
                    .replace("{added}", &summary.added_requests.to_string())
                    .replace("{overwritten}", &summary.overwritten_requests.to_string()));
            }
            if summary.added_environments > 0 || summary.merged_environments > 0 {
                counts.push(tr("modals.importExport.envCounts")
                    .replace("{added}", &summary.added_environments.to_string())
                    .replace("{merged}", &summary.merged_environments.to_string()));
            }
            let warning_count = summary.warnings.len().max(preview.warnings.len());
            let warnings = if warning_count > 0 {
                tr("modals.importExport.warningSuffix").replace("{count}", &warning_count.to_string())
            } else {
                String::new()
            };
            let message = tr("modals.importExport.importedMessage")
                .replace("{name}", &pending_name)
                .replace("{destination}", &destination)
                .replace("{counts}", &counts.join("；"))
                .replace("{warnings}", &warnings);
            state.modal_fields.remove("import.preview");
            state.modal_fields.remove("import.pendingContent");
            state.modal_fields.remove("import.pendingName");
            state.modal_fields.remove("import.text");
            state.modal_fields.remove("export.error");
            set_import_message(state, "ok", message.clone());
            state.error = None;
            toast(state, "ok", message);
        }
        "export-zip-pack" => {
            let include_env = payload.get("includeEnvironments").and_then(Value::as_bool).unwrap_or(true);
            match crate::zip_package::build_workspace_zip(&state.snapshot, include_env) {
                Ok(zip_bytes) => {
                    let dialog = rfd::AsyncFileDialog::new()
                        .add_filter("Reqora 工作区 ZIP 包", &["zip"])
                        .set_file_name("reqora-workspace-pack.zip")
                        .save_file().await;
                    if let Some(handle) = dialog {
                        match std::fs::write(handle.path(), &zip_bytes) {
                            Ok(()) => {
                                let message = format!("已导出 ZIP 包 {}（{} 字节，密钥已脱敏）", handle.file_name(), zip_bytes.len());
                                set_import_message(state, "ok", message.clone());
                                state.error = None;
                                state_toast_and_log(state, "ok", message);
                            }
                            Err(error) => {
                                let message = format!("ZIP 包写入失败：{error}");
                                state.modal_fields.insert("export.error".into(), message.clone());
                                state.error = Some(message);
                            }
                        }
                    }
                }
                Err(error) => {
                    state.modal_fields.insert("export.error".into(), error.clone());
                    state.error = Some(error);
                }
            }
        }
        "export-run" => {
            let current_format = state.modal_fields.get("export.format").cloned().unwrap_or_default();
            let format_id = if crate::transfer::export_format_spec(&current_format).is_some() {
                current_format
            } else {
                let family_id = state.modal_fields.get("export.family").cloned().unwrap_or_default();
                let family = crate::transfer::EXPORT_FORMAT_GROUPS.iter().copied()
                    .find(|family| family.id() == family_id)
                    .unwrap_or(crate::transfer::ExportFamily::Postman);
                crate::transfer::formats_of_family(family).first().map(|spec| spec.id.to_string())
                    .unwrap_or_else(|| "postman-v21".into())
            };
            let Some(spec) = crate::transfer::export_format_spec(&format_id) else {
                let message = format!("未知的导出格式：{format_id}");
                state.modal_fields.insert("export.error".into(), message.clone());
                state.error = Some(message);
                return;
            };
            let password = state.modal_fields.get("export.password").cloned().unwrap_or_default();
            let password = if password.is_empty() { None } else { Some(password) };
            match crate::transfer::render_export(&state.snapshot, format_id.as_str(), password.as_deref()) {
                Err(error) => {
                    state.modal_fields.insert("export.error".into(), error.clone());
                    state.error = Some(error);
                }
                Ok(text) => {
                    state.modal_fields.remove("export.error");
                    state.export_text = text.clone();
                    state.modal_fields.insert("exportText".into(), text.clone());
                    let dialog = rfd::AsyncFileDialog::new().set_file_name(spec.file_name).save_file().await;
                    if let Some(handle) = dialog {
                        match std::fs::write(handle.path(), text.as_bytes()) {
                            Ok(()) => {
                                let file_name = handle.file_name();
                                let message = tr_state(state, "modals.importExport.exportDone")
                                    .replace("{fileName}", &file_name);
                                set_import_message(state, "ok", message.clone());
                                state.error = None;
                                state_toast_and_log(state, "ok", message);
                            }
                            Err(error) => {
                                let message = tr_state(state, "modals.importExport.parseError")
                                    .replace("{error}", &error.to_string());
                                state.modal_fields.insert("export.error".into(), message.clone());
                                state.error = Some(message.clone());
                                set_import_message(state, "error", message);
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

/// Apply one intent to a private snapshot and return the next snapshot.
/// Exposed for deterministic event-level tests.
pub async fn apply(generation: Generation, state: WorkspaceSnapshot, intent: Intent) -> WorkspaceSnapshot {
    apply_inner(generation, state, intent, PersistMode::Immediate).await
}

async fn apply_inner(
    generation: Generation,
    mut state: WorkspaceSnapshot,
    intent: Intent,
    mode: PersistMode,
) -> WorkspaceSnapshot {
    state.generation = generation;
    state.error = None;
    // Immediate mode (tests / heavy tasks) keeps the baseline clone; the UI
    // path uses an O(1) dirty-path check and only compares on autosave flush.
    let before = (mode == PersistMode::Immediate).then(|| state.snapshot.clone());
    let snapshot_dirty = intent_touches_snapshot(&intent);
    let mut persist = true;
    match intent {
        Intent::ScrollResponseLines(delta, total) => {
            persist = false;
            let max_offset = total.saturating_sub(crate::ui::response::RESPONSE_WINDOW_LINES);
            let next = (state.response_line_offset as i64 + delta as i64).clamp(0, max_offset as i64);
            state.response_line_offset = next as usize;
        }
        Intent::ResetResponseLineWindow => {
            persist = false;
            state.response_line_offset = 0;
        }
        Intent::FlushAutosave => {
            persist = false;
            if state.loaded && state.conflict.is_none() && state.autosave_dirty {
                state.autosave_dirty = false;
                if state.disk_base.as_ref() != Some(&state.snapshot) {
                    save_snapshot_checked(&mut state);
                }
            }
        }
        Intent::WorkerDone(base, result) => {
            merge_worker_result(&mut state, &base, &result);
        }
        Intent::StreamProgress(stream_generation, response) => {
            persist = false;
            if state.is_sending && state.live_stream_generation == Some(stream_generation) {
                state.response = Some(response);
                if state.response_tab != "sse" {
                    state.response_tab = "sse".into();
                }
            }
        }
        Intent::SyncWorkerDone(base, result) => {
            persist = false;
            merge_sync_worker_result(&mut state, &base, &result);
        }
        Intent::SyncOp(payload) => {
            persist = false;
            if payload.get("op").and_then(Value::as_str) == Some("pick-dir") {
                // Async native dialog: the UI/render thread is never blocked
                // while the user picks a folder.
                if !state.git_busy
                    && let Some(handle) = rfd::AsyncFileDialog::new().pick_folder().await
                {
                    let dir = handle.path().to_string_lossy().into_owned();
                    apply_sync_op(&mut state, &json!({ "op": "set-dir", "dir": dir }));
                }
            } else {
                apply_sync_op(&mut state, &payload);
            }
        }
        Intent::LoadWorkspace => {
            persist = false;
            state.modal_fields.remove("tab.rename");
            state.renaming_tab = None;
            let baseline_rev = read_workspace_rev();
            match crate::engine::load_workspace() {
                Ok(snapshot) => {
                    state.snapshot = snapshot;
                    ensure_arrays(&mut state.snapshot);
                    state.load_error = None;
                    state.loaded = true;
                    state.disk_base = Some(state.snapshot.clone());
                    state.theme = state.snapshot.get("theme").and_then(Value::as_str).unwrap_or("light").to_string();
                    let settings = state.snapshot.get("settings").cloned().unwrap_or_else(|| json!({}));
                    state.split_ratio = clamp_split_ratio(
                        settings.get("splitRatio").and_then(Value::as_f64).unwrap_or(SPLIT_DEFAULT_RATIO as f64) as f32,
                    );
                    state.stacked = settings.get("splitStacked").and_then(Value::as_bool).unwrap_or(false);
                    reset_sync_fields_from_snapshot(&mut state);
                    recompute_preview(&mut state);
                }
                Err(error) => {
                    let message = crate::redact::redact_free_text(&error);
                    state.error = Some(message.clone());
                    state.load_error = Some(message);
                    state.split_ratio = SPLIT_DEFAULT_RATIO;
                    state.loaded = false;
                    state.disk_base = None;
                    state.external_epoch = 0;
                    state.snapshot = serde_json::to_value(DesktopSnapshot::default()).unwrap_or_default();
                    ensure_arrays(&mut state.snapshot);
                    reset_sync_fields_from_snapshot(&mut state);
                }
            }
            state.workspace_rev = if state.load_error.is_none() { baseline_rev } else { None };
            state.loading = false;
            apply_project_state(&mut state);
            state.history_stats = crate::engine::history_stats().ok();
            state.mock_status = Some(crate::engine::mock_status());
            if state.snapshot.get("mockRules").and_then(Value::as_array).is_none() {
                state.snapshot["mockRules"] = json!([]);
            }
            state.lang = if state.snapshot.get("settings").and_then(|s| s.get("language")).and_then(Value::as_str) == Some("en") {
                "en".into()
            } else {
                "zh".into()
            };
            select_first_request(&mut state);
        }
        Intent::SaveSnapshot(snapshot) => {
            if !state.loaded {
                state.error = Some("工作区尚未成功加载，当前为只读浏览，已阻止覆盖保存".into());
                toast(&mut state, "warn", "工作区尚未加载，已阻止写入磁盘");
            } else {
            state.snapshot = *snapshot;
            ensure_arrays(&mut state.snapshot);
            if let Err(error) = crate::engine::save_workspace(&state.snapshot) {
                let message = crate::redact::redact_free_text(&error);
                state.error = Some(message);
            } else {
                state.disk_base = Some(state.snapshot.clone());
                state.workspace_rev = read_workspace_rev();
                state_toast_and_log(&mut state, "ok", "工作区已保存");
            }
            }
            persist = false;
        }
        Intent::SendRequest(spec) => {
            let spec = *spec;
            let settings = state.snapshot.get("settings").cloned().unwrap_or_else(|| json!({}));
            let variables = env_variables(&state);
            state.is_sending = true;
            let mut response = crate::engine::send_wire_cancellable_with_variables(&spec, &settings, &variables).await;
            if response.get("errorCode").and_then(Value::as_str) == Some("invalid_input") {
                let message = response.get("errorMessage").and_then(Value::as_str).unwrap_or("请求参数校验失败");
                state.error = Some(format!("无法发送: {message}"));
            }
            attach_assertions(&mut response, &state.draft, None);
            log_response(&mut state, &spec.method, &spec.url, &response);
            state.response = Some(response.clone());
            state.is_sending = false;
            record_history(
                &mut state, "api", Some(&spec.id), &spec.name, &spec.method, &spec.url,
                Some(&response), None,
            );
        }
        Intent::SendCurrent => {
            state.send_menu_open = false;
            handle_send_current(&mut state).await;
        }
        Intent::SendCurrentDownload => {
            state.send_menu_open = false;
            handle_send_current(&mut state).await;
            let body = state.response.as_ref().and_then(|r| r.get("body")).and_then(Value::as_str)
                .unwrap_or_default().to_string();
            if state.response.as_ref().and_then(|r| r.get("status")).and_then(Value::as_u64).unwrap_or(0) == 0 {
                state.error = Some("没有可下载的响应内容".into());
            } else {
                let content_type = state.response.as_ref().and_then(|r| r.get("headers")).and_then(Value::as_array)
                    .and_then(|headers| headers.iter().find_map(|h| {
                        let name = h.get("key").or_else(|| h.get("name")).and_then(Value::as_str)?;
                        if !name.eq_ignore_ascii_case("content-type") { return None; }
                        h.get("value").and_then(Value::as_str)
                    })).unwrap_or_default().to_ascii_lowercase();
                let ext = if content_type.contains("json") { "json" } else if content_type.contains("html") { "html" }
                    else if content_type.contains("xml") { "xml" } else if content_type.contains("csv") { "csv" }
                    else if content_type.contains("javascript") { "js" } else { "txt" };
                let file_name = format!("response-{}.{ext}", now_ms());
                match crate::engine::save_export(&file_name, &body) {
                    Ok(path) => state_toast_and_log(&mut state, "ok", format!("响应已下载: {path}")),
                    Err(error) => state.error = Some(error),
                }
            }
        }
        Intent::UnlockTab(id) => {
            unlock_tab(&mut state, &id);
            state_toast_and_log(&mut state, "ok", format!("已取消冻结标签页 {id}"));
        }
        Intent::CancelSend(_) => {
            state.is_sending = false;
            push_console_log(&mut state, "warn", "http", "请求已取消");
            toast(&mut state, "warn", "已取消当前请求");
        }
        Intent::ToggleTheme => {
            let next = if state.theme == "dark" { "light" } else { "dark" };
            state.theme = next.to_string();
            state.snapshot["theme"] = json!(next);
        }
        Intent::SetTheme(theme) => {
            if theme == "dark" || theme == "light" {
                state.theme = theme.clone();
                state.snapshot["theme"] = json!(theme);
            }
        }
        Intent::ToggleConsole => { state.show_console = !state.show_console; }
        Intent::ConsoleFilter(filter) => { state.console_filter = filter; }
        Intent::SetHistoryKind(kind) => {
            if state.history_kind != kind {
                state.history_kind = kind;
                refresh_history(&mut state).await;
            }
        }
        Intent::ConsoleAutoscroll(enabled) => { state.console_autoscroll = enabled; }
        Intent::ClearConsole => {
            state.logs.clear();
            state.log_times.clear();
            state.log_sources.clear();
            toast(&mut state, "ok", "控制台日志已清空");
        }
        Intent::ToggleSplitLayout => {
            state.stacked = !state.stacked;
            let stacked = state.stacked;
            persist_ui_setting(&mut state, "splitStacked", json!(stacked));
        }
        Intent::SetSplitLayout(stacked) => {
            if state.stacked != stacked {
                state.stacked = stacked;
                persist_ui_setting(&mut state, "splitStacked", json!(stacked));
            }
        }
        Intent::ToggleSendMenu => {
            state.send_menu_open = !state.send_menu_open;
        }
        Intent::CloseSendMenu => {
            state.send_menu_open = false;
        }
        Intent::SetSplitRatio(ratio) => {
            let clamped = clamp_split_ratio(ratio);
            state.split_ratio = clamped;
            persist_ui_setting(&mut state, "splitRatio", json!(clamped as f64));
        }
        Intent::SetSidebarWidth(width) => {
            let clamped = crate::ui::clamp_sidebar_width(width);
            persist_ui_setting(&mut state, "sidebarWidth", json!(clamped as f64));
        }
        Intent::RetryLoadWorkspace => {
            state.loading = true;
            state.load_error = None;
        }
        Intent::DismissLoadError => {
            state.load_error = None;
            if !state.loaded {
                state.error = Some("工作区加载失败；当前为只读浏览，编辑不会写入磁盘。请重试加载工作区。".into());
                toast(&mut state, "warn", "工作区尚未加载，当前为只读浏览");
            }
            persist = false;
        }
        Intent::SaveRequest => {
            let is_case = state.active_tab.as_deref()
                .and_then(|id| state.tabs.iter().find(|tab| tab.id == id))
                .is_some_and(|tab| tab.kind == "case");
            match save_active_tab(&mut state) {
                Ok(id) if id.is_empty() => {}
                Ok(id) => {
                    state_toast_and_log(&mut state, "ok", if is_case {
                        format!("用例已保存 ({id})")
                    } else {
                        format!("请求已保存 ({id})")
                    });
                }
                Err(error) => {
                    let message = crate::redact::redact_free_text(&error);
                    state.error = Some(message.clone());
                    push_log(&mut state, format!("保存请求失败: {message}"));
                    toast(&mut state, "error", format!("保存失败: {message}"));
                }
            }
        }
        Intent::Search => {
            state.modal = "search".into();
        }
        Intent::CloseActiveTab => {
            if let Some(active) = state.active_tab.clone() {
                close_tab(&mut state, &active, false);
            }
        }
        Intent::SetView(view) => {
            state.view = view.as_str().into();
            state.modal.clear();
            if view == SideView::History && state.history_items.is_empty() {
                refresh_history(&mut state).await;
            }
            if view == SideView::Models
                && state.selected_model.is_none() {
                    state.selected_model = state.snapshot.get("dataModels").and_then(Value::as_array)
                        .and_then(|list| list.first()).and_then(|m| m.get("id")).and_then(Value::as_str).map(str::to_string);
                }
            if view == SideView::Docs && state.selected_doc.is_none() {
                state.selected_doc = state.snapshot.get("docPages").and_then(Value::as_array)
                    .and_then(|list| list.first()).and_then(|m| m.get("id")).and_then(Value::as_str).map(str::to_string);
            }
            if view == SideView::Cases && state.selected_case.is_none() {
                state.selected_case = state.snapshot.get("cases").and_then(Value::as_array)
                    .and_then(|list| list.first()).and_then(|m| m.get("id")).and_then(Value::as_str).map(str::to_string);
            }
            if view == SideView::Scenarios && state.selected_scenario.is_none() {
                state.selected_scenario = state.snapshot.get("scenarios").and_then(Value::as_array)
                    .and_then(|list| list.first()).and_then(|m| m.get("id")).and_then(Value::as_str).map(str::to_string);
            }
            if view == SideView::Suites && state.selected_suite.is_none() {
                state.selected_suite = state.snapshot.get("suites").and_then(Value::as_array)
                    .and_then(|list| list.first()).and_then(|m| m.get("id")).and_then(Value::as_str).map(str::to_string);
            }
        }
        Intent::SetDetailTab(tab) => { state.detail_tab = tab.as_str().into(); }
        Intent::SetEditorTab(tab) => { state.editor_tab = tab.as_str().into(); }
        Intent::SetResponseTab(tab) => { state.response_tab = tab.as_str().into(); }
        Intent::SetSettingsTab(tab) => {
            state.settings_tab = tab;
            if !state.modal_fields.contains_key("settings.draftBaseline") {
                init_settings_draft(&mut state);
            }
        }
        Intent::OpenContextMenu(target, x, y) => {
            let (width, height) = current_viewport();
            let highlight = crate::ui::context_menu::initial_highlight(&state, &target);
            let mut menu = crate::ui::context_menu::ContextMenu {
                target: *target, x, y, highlight,
            };
            menu.clamp(width, height);
            state.context_menu = Some(menu);
            state.context_menu_open = true;
        }
        Intent::CloseContextMenu => {
            state.context_menu_open = false;
            state.context_menu = None;
        }
        Intent::SetContextMenuHighlight(highlight) => {
            if let Some(menu) = state.context_menu.as_mut() {
                menu.highlight = highlight;
            }
        }
        Intent::CloseOtherTabs(keep) => {
            let ids: Vec<String> = state.tabs.iter()
                .filter(|tab| tab.id != keep)
                .map(|tab| tab.id.clone())
                .collect();
            for id in ids {
                close_tab(&mut state, &id, false);
            }
            state.context_menu_open = false;
            state.context_menu = None;
        }
        Intent::CloseTabsWhere(side, index) => {
            let ids: Vec<String> = match side.as_str() {
                "left" => state.tabs.iter().take(index).map(|tab| tab.id.clone()).collect(),
                "right" => state.tabs.iter().skip(index + 1).map(|tab| tab.id.clone()).collect(),
                _ => Vec::new(),
            };
            for id in ids {
                close_tab(&mut state, &id, false);
            }
            state.context_menu_open = false;
            state.context_menu = None;
        }
        Intent::CloseAllTabs => {
            let ids: Vec<String> = state.tabs.iter().map(|tab| tab.id.clone()).collect();
            for id in ids {
                close_tab(&mut state, &id, false);
            }
            state.context_menu_open = false;
            state.context_menu = None;
        }
        Intent::OpenModal(name) => {
            if name == "update-checker" {
                state.modal = name;
                state.modal_fields.insert("updateChecking".into(), "1".into());
                match crate::engine::check_update().await {
                    Ok(result) => {
                        state.modal_fields.insert("updateResult".into(), result.to_string());
                    }
                    Err(error) => {
                        state.modal_fields.insert("updateResult".into(), json!({ "error": error }).to_string());
                    }
                }
                state.modal_fields.remove("updateChecking");
            } else if name == "error-log" {
                state.modal_fields.insert(
                    "errorLogText".into(),
                    crate::engine::error_log_tail(100).join("\n"),
                );
                state.modal = name;
            } else {
                if name == "sync-mode" {
                    state.modal_fields.insert("gitSyncDir".into(), state.git_dir.clone());
                    refresh_git_status(&mut state);
                }
                if name == "settings" {
                    state.settings_tab = "collab".into();
                    state.modal_fields.remove("settings.search");
                    state.modal_fields.remove("settings.adminError");
                    state.modal_fields.remove("settings.rootError");
                    state.modal_fields.remove("settings.rootNotice");
                    init_settings_draft(&mut state);
                }
                if name == "environment" {
                    let envs = state.snapshot.get("environments").and_then(Value::as_array)
                        .cloned().unwrap_or_default();
                    let active = state.snapshot.get("activeEnvironmentId").and_then(Value::as_str).map(str::to_string);
                    let selected = envs.iter()
                        .find(|env| active.as_deref().is_some_and(|id| env.get("id").and_then(Value::as_str) == Some(id)))
                        .or_else(|| envs.first());
                    let selected_id = selected.and_then(|env| env.get("id")).and_then(Value::as_str).unwrap_or_default().to_string();
                    state.modal_fields.insert("env.view".into(), "edit".into());
                    state.modal_fields.insert("env.selected".into(), selected_id);
                    state.modal_fields.remove("env.pendingDelete");
                    state.modal_fields.remove("env.mergedCount");
                    state.modal_fields.remove("env.mergedSource");
                    state.modal_fields.remove("env.mergedTarget");
                    sync_env_fields(&mut state, None);
                }
                if name == "import-export" {
                    // The Web dialog remounts fresh each open: import tab,
                    // active collection target, keep grouping, Postman v2.1.
                    state.modal_fields.insert("ie.mode".into(), "import".into());
                    let collections = state.snapshot.get("collections").and_then(Value::as_array).cloned().unwrap_or_default();
                    let active = state.snapshot.get("activeCollectionId").and_then(Value::as_str).map(str::to_string);
                    let target = active.filter(|id| collections.iter().any(|col| col.get("id").and_then(Value::as_str) == Some(id.as_str())))
                        .or_else(|| collections.first().and_then(|col| col.get("id")).and_then(Value::as_str).map(str::to_string))
                        .unwrap_or_else(|| crate::transfer::NEW_COLLECTION.to_string());
                    state.modal_fields.insert("import.targetCollection".into(), target);
                    state.modal_fields.insert("import.folderChoice".into(), crate::transfer::KEEP_FOLDER.into());
                    state.modal_fields.insert("import.preserveSource".into(), "1".into());
                    for key in [
                        "import.message", "import.messageKind", "import.preview",
                        "import.pendingContent", "import.pendingName", "import.text",
                        "import.newCollection", "import.newFolder", "export.error",
                        "export.password",
                    ] {
                        state.modal_fields.remove(key);
                    }
                    state.modal_fields.insert("export.family".into(), "postman".into());
                    state.modal_fields.insert("export.format".into(), "postman-v21".into());
                }
                if name == "custom-method" {
                    let current = state.draft.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
                    state.modal_fields.insert("customMethod.value".into(), current);
                    state.modal_fields.remove("method.error");
                }
                state.modal = name;
            }
        }
        Intent::CloseModal => {
            state.modal.clear();
            clear_settings_draft(&mut state);
            state.cloud_picker_open = false;
        }
        Intent::DismissToast => { state.toast = None; }
        Intent::SetSearchQuery(query) => {
            state.search_query = query;
            state.modal_fields.insert("search.input".into(), state.search_query.clone());
        }
        Intent::SetModalField(key, value) => {
            if key == "docs.status" {
                apply_api_doc_op(&mut state, &json!({ "op": "update", "status": value }));
            } else if key == "docs.requestModel" {
                let model = if value.is_empty() { Value::Null } else { json!(value) };
                apply_api_doc_op(&mut state, &json!({ "op": "update", "requestModelId": model }));
            } else if let Some(example_id) = key.strip_prefix("docs.exampleModel:") {
                let model = if value.is_empty() { Value::Null } else { json!(value) };
                apply_api_doc_op(&mut state, &json!({
                    "op": "update-example", "id": example_id, "patch": { "modelId": model },
                }));
            } else if let Some(case_id) = key.strip_prefix("case.group:") {
                apply_case_op(&mut state, &json!({ "op": "update", "id": case_id, "group": value }));
            } else {
                state.modal_fields.insert(key.clone(), value.clone());
                match key.as_str() {
                    "response.view" => state.response_line_offset = 0,
                    "search.input" => state.search_query = value,
                    "import.text" => state.export_text.clear(),
                    "import.targetCollection" => {
                        state.modal_fields.insert("import.folderChoice".into(), crate::transfer::KEEP_FOLDER.into());
                    }
                    "export.family" => {
                        if let Some(family) = crate::transfer::EXPORT_FORMAT_GROUPS.iter().copied()
                            .find(|family| family.id() == value)
                            && let Some(first) = crate::transfer::formats_of_family(family).first()
                        {
                            state.modal_fields.insert("export.format".into(), first.id.into());
                        }
                    }
                    "export.format" => {
                        if let Some(spec) = crate::transfer::export_format_spec(&value) {
                            state.modal_fields.insert("export.family".into(), spec.family.id().into());
                        }
                    }
                    "env.name" => {
                        let selected = state.modal_fields.get("env.selected").cloned()
                            .filter(|id| !id.is_empty())
                            .unwrap_or_else(|| env_selected_id(&state));
                        if let Some(envs) = state.snapshot.get_mut("environments").and_then(Value::as_array_mut)
                            && let Some(env) = envs.iter_mut().find(|env| env.get("id").and_then(Value::as_str) == Some(selected.as_str()))
                        {
                            env["name"] = json!(value);
                        }
                    }
                    // Switching language/template discards the manual code edit
                    // copy, mirroring Web's reset on generated-code change.
                    "response.code.target" => { state.modal_fields.remove("response.code.edit"); }
                    "bulk.text" | "bulk.format" => {
                        state.modal_fields.remove("bulk.copied");
                    }
                    "case.groupFilter" | "case.search" | "docs.editingDesc" => {}
                    _ => {}
                }
            }
        }
        Intent::ResetModalField(key) => {
            state.modal_fields.remove(&key);
            match key.as_str() {
                "docs.editingDesc" => {
                    state.modal_fields.remove("docs.descDraft");
                }
                "docs.editingBody" => {
                    state.modal_fields.remove("docs.bodyDraft");
                }
                "case.renaming" => {}
                "case.editingName" => {}
                _ => {}
            }
        }
        Intent::SetFindQuery(query) => { state.find_query = query; }
        Intent::SetMethod(method) => {
            match reqora_core::service::http::parse_method(&method) {
                Ok(parsed) => {
                    state.modal_fields.remove("method.error");
                    modify_draft(&mut state, |draft| { draft["method"] = json!(parsed.as_str()); });
                }
                Err(error) => { state.error = Some(error.to_string()); }
            }
        }
        Intent::ApplyCustomMethod(method) => {
            match reqora_core::service::http::parse_method(&method) {
                Ok(parsed) => {
                    state.modal_fields.remove("method.error");
                    if !active_tab_frozen(&state) {
                        modify_draft(&mut state, |draft| { draft["method"] = json!(parsed.as_str()); });
                    }
                    state.modal.clear();
                }
                Err(error) => {
                    state.modal_fields.insert("method.error".into(), error.to_string());
                }
            }
        }
        Intent::OpenExternalUrl(url) => {
            if let Err(err) = crate::engine::open_url(&url) {
                state.error = Some(err);
            }
        }
        Intent::SetUrl(url) => {
            modify_draft(&mut state, |draft| { draft["url"] = json!(url); });
        }
        Intent::SetDraftName(name) => {
            modify_draft(&mut state, |draft| { draft["name"] = json!(name); });
        }
        Intent::SetDraftField(key, value) => {
            if active_tab_frozen(&state) {
                state.error = Some("当前标签页为只读冻结状态，请新建请求后编辑".into());
            } else if key == "method" {
                match reqora_core::service::http::parse_method(&value) {
                    Ok(parsed) => {
                        let mut draft = state.draft.clone();
                        draft["method"] = json!(parsed.as_str());
                        commit_draft(&mut state, draft);
                    }
                    Err(error) => { state.error = Some(error.to_string()); }
                }
            } else {
                let mut draft = state.draft.clone();
                set_draft_path(&mut draft, &key, value);
                commit_draft(&mut state, draft);
            }
        }
        Intent::SetDraftBool(key, value) => {
            if !active_tab_frozen(&state) {
                let mut draft = state.draft.clone();
                set_draft_path(&mut draft, &key, value.to_string());
                commit_draft(&mut state, draft);
            }
        }
        Intent::CycleMethod => {
            const METHODS: [&str; 8] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "GRAPHQL"];
            let current = state.draft.get("method").and_then(Value::as_str).unwrap_or("GET");
            let next = METHODS.iter().position(|m| *m == current).map(|i| METHODS[(i + 1) % METHODS.len()]).unwrap_or("GET");
            modify_draft(&mut state, |draft| { draft["method"] = json!(next); });
        }
        Intent::SelectRequest(id) => {
            if let Some(request) = resolve_request(&state, &id) {
                let name = request.get("name").and_then(Value::as_str).unwrap_or("未命名请求").to_string();
                let method = request.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
                stash_active_draft(&mut state);
                let existing = state.tabs.iter().position(|tab| tab.id == id);
                let draft = state.tab_drafts.get(&id).cloned().unwrap_or_else(|| draft_from_request(&request));
                if let Some(index) = existing {
                    state.active_tab = Some(id.clone());
                    state.draft = draft;
                    state.tabs[index].name = name;
                    state.tabs[index].method = method;
                } else {
                    freeze_oldest_if_needed(&mut state);
                    state.tabs.push(OpenTab {
                        id: id.clone(), kind: "request".into(), name, method, dirty: false, frozen: false,
                    });
                    state.active_tab = Some(id.clone());
                    state.draft = draft;
                    state.tab_drafts.insert(id, state.draft.clone());
                }
                recompute_preview(&mut state);
                state.view = "apis".into();
                state.modal.clear();
            } else {
                // Unknown id (e.g. a request created outside the snapshot):
                // keep a stable tab so the selection still lands somewhere.
                if !state.tabs.iter().any(|tab| tab.id == id) {
                    freeze_oldest_if_needed(&mut state);
                    state.tabs.push(OpenTab {
                        id: id.clone(), kind: "request".into(), name: "未命名请求".into(),
                        method: "GET".into(), dirty: false, frozen: false,
                    });
                }
                activate_tab(&mut state, &id, default_draft("", "未命名请求", "GET"));
            }
            state.modal.clear();
            state.view = "apis".into();
        }
        Intent::NewRequest | Intent::NewTab => {
            ensure_arrays(&mut state.snapshot);
            let id = next_request_id(&state, generation, "req-new");
            let name = unique_request_name(&state);
            let mut draft = default_draft(&id, &name, "GET");
            if let Some(settings) = state.snapshot.get("settings")
                && let Some(version) = settings.get("httpVersion").and_then(Value::as_str) {
                    draft["httpVersion"] = json!(version);
                }
            // Persist the new request immediately (Web `newRequest` inserts the
            // empty request into the active collection before editing starts).
            if let Some(collections) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut) {
                if collections.is_empty() {
                    collections.push(json!({ "id": "col-default", "name": "默认集合", "items": [] }));
                }
                if let Some(collection) = collections.first_mut() {
                    let items = field_mut(collection, "items", || json!([]));
                    if let Some(items) = items.as_array_mut() {
                        items.push(item_from_draft(&draft, &id));
                    }
                }
            }
            open_new_tab(&mut state, id, "request", &name, "GET", draft, false);
            state.view = "apis".into();
            state.modal.clear();
        }
        Intent::SetActiveTab(id) => {
            if state.tabs.iter().any(|tab| tab.id == id) {
                let fallback = state.draft.clone();
                activate_tab(&mut state, &id, fallback);
                if id.starts_with("request") || state.snapshot.get("collections").is_some() {
                    state.view = "apis".into();
                }
            }
        }
        Intent::CloseTab(id) => {
            close_tab(&mut state, &id, false);
        }
        Intent::CloseTabForce(id) => {
            close_tab(&mut state, &id, true);
        }
        Intent::SaveAndCloseTab(id) => {
            if state.active_tab.as_deref() == Some(id.as_str()) {
                let _ = save_active_tab(&mut state);
            }
            close_tab(&mut state, &id, true);
        }
        Intent::ConfirmModal => {
            confirm_modal(&mut state);
        }
        Intent::LoadHistory => {
            refresh_history(&mut state).await;
            state.view = "history".into();
            state.detail_tab = "history".into();
        }
        Intent::ClearHistory => {
            let _ = crate::engine::history_clear();
            state.logs.clear();
            state.log_times.clear();
            state.log_sources.clear();
            state.snapshot["history"] = json!([]);
            state.history_items.clear();
            state.history_detail = None;
            state.history_stats = crate::engine::history_stats().ok();
        }
        Intent::SetRowField(target, row_id, field, value) => {
            if active_tab_frozen(&state) {
                return state;
            }
            let mut draft = state.draft.clone();
            if target == "assertions" {
                let assertions = field_mut(&mut draft, "assertions", || json!([]));
                if let Some(rows) = assertions.as_array_mut()
                    && let Some(index) = rows
                        .iter()
                        .position(|row| row.get("id").and_then(Value::as_str) == Some(row_id.as_str()))
                {
                    let row = &mut rows[index];
                    if field == "expression" {
                        row["expression"] = Value::String(value);
                    } else {
                        let mut materialized = if row.get("source").is_none()
                            && row.get("op").is_none()
                        {
                            let mut parsed = crate::assertion_tools::materialize_assertion(row);
                            if let Some(obj) = parsed.as_object_mut() {
                                obj.entry("enabled").or_insert(json!(true));
                                obj.entry("name").or_insert(json!(""));
                                obj.entry("source").or_insert(json!("status"));
                                obj.entry("path").or_insert(json!("$"));
                                obj.entry("op").or_insert(json!("eq"));
                                obj.entry("value").or_insert(json!("200"));
                            }
                            parsed
                        } else {
                            crate::assertion_tools::materialize_assertion(row)
                        };
                        if let Some(obj) = materialized.as_object_mut() {
                            obj.insert(field.clone(), Value::String(value));
                            if matches!(field.as_str(), "source" | "path" | "op" | "value") {
                                obj.remove("expression");
                            }
                        }
                        *row = materialized;
                    }
                }
                commit_draft(&mut state, draft);
                return state;
            }
            let arr_name = match target.as_str() {
                "headers" => "headers", "query" => "query", "body" => "body.items",
                _ => return state,
            };
            let body_type = draft
                .get("body")
                .and_then(|body| body.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("none")
                .to_string();
            let body_supports_rows = matches!(
                body_type.as_str(),
                "formData" | "form-data" | "formUrlEncoded" | "form-urlencoded"
            );
            // Web `placeholderRow.ts`: editing the trailing add-row promotes it
            // in place and keeps its id, so the focused input stays mounted.
            let placeholder = row_id.starts_with(ADD_ROW_ID_PREFIX)
                && (matches!(target.as_str(), "headers" | "query")
                    || (target == "body" && body_supports_rows));

            if target == "body" {
                let body = field_mut(&mut draft, "body", || json!({ "type": "formData" }));
                if !body.is_object() {
                    *body = json!({ "type": body_type });
                }
                // The form-data type select flips between text and file cells.
                if field == "type" && body_supports_rows {
                    let Some(items) = body.as_object_mut()
                        .map(|obj| obj.entry("items").or_insert_with(|| json!([])))
                    else { return state; };
                    if !items.is_array() {
                        *items = json!([]);
                    }
                    if let Some(rows) = items.as_array_mut() {
                        if let Some(row) = rows
                            .iter_mut()
                            .find(|row| row.get("id").and_then(Value::as_str) == Some(row_id.as_str()))
                        {
                            apply_form_row_kind(row, &value);
                        } else if placeholder
                            && let Some(mut row) = placeholder_row_for("body", &body_type, &row_id)
                        {
                            apply_form_row_kind(&mut row, &value);
                            rows.push(row);
                        }
                    }
                    commit_draft(&mut state, draft);
                    return state;
                }
                if !body_supports_rows && !placeholder {
                    return state;
                }
                let Some(items) = body.as_object_mut()
                    .map(|obj| obj.entry("items").or_insert_with(|| json!([])))
                else { return state; };
                if !items.is_array() {
                    *items = json!([]);
                }
                if let Some(rows) = items.as_array_mut() {
                    if let Some(row) = rows
                        .iter_mut()
                        .find(|row| row.get("id").and_then(Value::as_str) == Some(row_id.as_str()))
                    {
                        row[field.as_str()] = Value::String(value);
                    } else if placeholder
                        && let Some(mut row) = placeholder_row_for("body", &body_type, &row_id)
                    {
                        row[field.as_str()] = Value::String(value);
                        rows.push(row);
                    }
                }
                commit_draft(&mut state, draft);
                return state;
            }

            let arr = if placeholder && draft.get(arr_name).and_then(Value::as_array).is_none() {
                Some(field_mut(&mut draft, arr_name, || json!([])))
            } else {
                draft.get_mut(arr_name)
            };
            if let Some(rows) = arr.and_then(Value::as_array_mut) {
                if let Some(row) = rows
                    .iter_mut()
                    .find(|row| row.get("id").and_then(Value::as_str) == Some(row_id.as_str()))
                {
                    row[field.as_str()] = Value::String(value);
                } else if placeholder
                    && let Some(mut row) = placeholder_row_for(&target, "none", &row_id)
                {
                    row[field.as_str()] = Value::String(value);
                    rows.push(row);
                }
            }
            commit_draft(&mut state, draft);
        }
        Intent::ToggleRowEnabled(target, row_id, enabled) => {
            if active_tab_frozen(&state) {
                return state;
            }
            if !matches!(target.as_str(), "headers" | "query" | "body" | "assertions") {
                return state;
            }
            let mut draft = state.draft.clone();
            let body_type = draft
                .get("body")
                .and_then(|body| body.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("none")
                .to_string();
            let placeholder = row_id.starts_with(ADD_ROW_ID_PREFIX)
                && (matches!(target.as_str(), "headers" | "query")
                    || (target == "body"
                        && matches!(
                            body_type.as_str(),
                            "formData" | "form-data" | "formUrlEncoded" | "form-urlencoded"
                        )));
            let arr = match target.as_str() {
                "body" => {
                    if placeholder || draft.get("body").and_then(|b| b.get("items")).is_some() {
                        let body = field_mut(&mut draft, "body", || json!({ "type": "formData" }));
                        if let Some(obj) = body.as_object_mut() {
                            let items = obj.entry("items").or_insert_with(|| json!([]));
                            if !items.is_array() {
                                *items = json!([]);
                            }
                        }
                        body.get_mut("items")
                    } else {
                        None
                    }
                }
                "assertions" => draft.get_mut("assertions"),
                name => {
                    if placeholder && draft.get(name).and_then(Value::as_array).is_none() {
                        Some(field_mut(&mut draft, name, || json!([])))
                    } else {
                        draft.get_mut(name)
                    }
                }
            };
            if let Some(rows) = arr.and_then(Value::as_array_mut) {
                if let Some(row) = rows
                    .iter_mut()
                    .find(|row| row.get("id").and_then(Value::as_str) == Some(row_id.as_str()))
                {
                    row["enabled"] = Value::Bool(enabled == "true");
                } else if placeholder
                    && let Some(mut row) = placeholder_row_for(&target, &body_type, &row_id)
                {
                    row["enabled"] = Value::Bool(enabled == "true");
                    rows.push(row);
                }
            }
            commit_draft(&mut state, draft);
        }
        Intent::ToggleRowSecret(target, row_id) => {
            if active_tab_frozen(&state) {
                return state;
            }
            let mut draft = state.draft.clone();
            let rows = match target.as_str() {
                "headers" | "query" => draft.get_mut(target.as_str()),
                "body" => draft.get_mut("body").and_then(|body| body.get_mut("items")),
                _ => None,
            };
            if let Some(rows) = rows.and_then(Value::as_array_mut)
                && let Some(row) = rows.iter_mut().find(|r| r.get("id").and_then(Value::as_str) == Some(row_id.as_str())) {
                    // Web checkbox toggles private (`secret: true`) vs unset (auto).
                    if row.get("secret").and_then(Value::as_bool) == Some(true) {
                        if let Some(obj) = row.as_object_mut() { obj.remove("secret"); }
                    } else {
                        row["secret"] = Value::Bool(true);
                    }
                }
            commit_draft(&mut state, draft);
        }
        Intent::ToggleRowSecretPolicy(target, row_id) => {
            if active_tab_frozen(&state) {
                return state;
            }
            let mut draft = state.draft.clone();
            let rows = match target.as_str() {
                "headers" | "query" => draft.get_mut(target.as_str()),
                "body" => draft.get_mut("body").and_then(|body| body.get_mut("items")),
                _ => None,
            };
            if let Some(rows) = rows.and_then(Value::as_array_mut)
                && let Some(row) = rows.iter_mut().find(|r| r.get("id").and_then(Value::as_str) == Some(row_id.as_str())) {
                    // Web policy link toggles explicit shared (`secret: false`) vs unset (auto).
                    if row.get("secret").and_then(Value::as_bool) == Some(false) {
                        if let Some(obj) = row.as_object_mut() { obj.remove("secret"); }
                    } else {
                        row["secret"] = Value::Bool(false);
                    }
                }
            commit_draft(&mut state, draft);
        }
        Intent::AddRow(target, kind) => {
            if active_tab_frozen(&state) {
                return state;
            }
            let mut draft = state.draft.clone();
            let (key, new_row) = match (target.as_str(), kind.as_str()) {
                ("headers", _) => {
                    let id = next_row_id(draft_rows(&draft, "headers"), "row", generation);
                    ("headers", json!({ "id": id, "key": "", "value": "", "enabled": true }))
                }
                ("query", _) => {
                    let id = next_row_id(draft_rows(&draft, "query"), "row", generation);
                    ("query", json!({ "id": id, "key": "", "value": "", "enabled": true }))
                }
                ("body", "formUrlEncoded") | ("body", "form-urlencoded") => {
                    let id = next_row_id(draft_rows(&draft, "body.items"), "row", generation);
                    ("body.items", json!({ "id": id, "key": "", "value": "", "type": "text", "enabled": true }))
                }
                ("body", "formData") | ("body", "form-data") => {
                    let id = next_row_id(draft_rows(&draft, "body.items"), "row", generation);
                    ("body.items", json!({ "id": id, "key": "", "value": "", "type": "text", "enabled": true }))
                }
                ("assertions", _) => {
                    let id = next_row_id(draft_rows(&draft, "assertions"), "row", generation);
                    ("assertions", crate::assertion_tools::default_assertion_row(&id))
                }
                _ => return state,
            };
            if target == "body" {
                let canonical = if kind == "formData" || kind == "form-data" { "formData" } else { "formUrlEncoded" };
                let body = field_mut(&mut draft, "body", || json!({ "type": canonical }));
                if let Some(obj) = body.as_object_mut() {
                    obj.insert("type".into(), Value::String(canonical.into()));
                }
            }
            set_draft_array_item(&mut draft, key, new_row);
            commit_draft(&mut state, draft);
        }
        Intent::AddRowWithValues(target, key, value) => {
            if active_tab_frozen(&state) {
                return state;
            }
            let mut draft = state.draft.clone();
            let (arr_name, row) = match target.as_str() {
                "headers" => {
                    let id = next_row_id(draft_rows(&draft, "headers"), "row", generation);
                    ("headers", json!({ "id": id, "key": key, "value": value, "enabled": true }))
                }
                "query" => {
                    let id = next_row_id(draft_rows(&draft, "query"), "row", generation);
                    ("query", json!({ "id": id, "key": key, "value": value, "enabled": true }))
                }
                "assertions" => {
                    let id = next_row_id(draft_rows(&draft, "assertions"), "row", generation);
                    let expression = if value.trim().is_empty() { key } else { value };
                    ("assertions", json!({ "id": id, "expression": expression, "enabled": true }))
                }
                "body" => {
                    let id = next_row_id(draft_rows(&draft, "body.items"), "row", generation);
                    ("body.items", json!({ "id": id, "key": key, "value": value, "type": "text", "enabled": true }))
                }
                _ => return state,
            };
            set_draft_array_item(&mut draft, arr_name, row);
            commit_draft(&mut state, draft);
        }
        Intent::DeleteRow(target, row_id) => {
            if active_tab_frozen(&state) {
                return state;
            }
            let arr_name = match target.as_str() {
                "headers" => "headers", "query" => "query", "body" => "body.items",
                "assertions" => "assertions", _ => return state,
            };
            let mut draft = state.draft.clone();
            let arr = if arr_name == "body.items" {
                draft.get_mut("body").and_then(|b| b.get_mut("items"))
            } else {
                draft.get_mut(arr_name)
            };
            if let Some(rows) = arr.and_then(Value::as_array_mut) {
                rows.retain(|r| r.get("id").and_then(Value::as_str) != Some(row_id.as_str()));
            }
            commit_draft(&mut state, draft);
        }
        Intent::DeleteBodyItem(id) => apply_delete_body_item(&mut state, &id),
        Intent::SetBodyContent(content) => {
            if active_tab_frozen(&state) {
                state.error = Some("当前标签页为只读冻结状态，请新建请求后编辑".into());
            } else {
                let mut draft = state.draft.clone();
                let current_type = draft.get("body").and_then(|b| b.get("type")).and_then(Value::as_str).unwrap_or("none").to_string();
                let body = field_mut(&mut draft, "body", || json!({ "type": "none" }));
                if !body.is_object() {
                    *body = json!({ "type": "none" });
                }
                if let Some(obj) = body.as_object_mut() {
                    if current_type == "none" || current_type == "raw" {
                        obj.insert("type".into(), Value::String("raw".into()));
                        obj.insert("content".into(), Value::String(content));
                    } else {
                        obj.insert("content".into(), Value::String(content));
                    }
                }
                commit_draft(&mut state, draft);
            }
        }
        Intent::ImportText(format, text) => {
            if format == "curl-current" {
                match crate::engine::parse_curl(&text) {
                    Ok(spec) => {
                        if active_tab_frozen(&state) {
                            state.error = Some("当前标签页为只读冻结状态，请新建请求后导入".into());
                        } else {
                            let mut draft = state.draft.clone();
                            if let Some(obj) = draft.as_object_mut() {
                                for key in ["method", "url", "headers", "body"] {
                                    if let Some(value) = spec.get(key) {
                                        obj.insert(key.into(), value.clone());
                                    }
                                }
                                obj.insert("protocol".into(), json!("http"));
                            }
                            if let Some(url) = draft.get("url").and_then(Value::as_str).map(str::to_string) {
                                let (clean, query) = match url.split_once('?') {
                                    Some((base, query)) => (base.to_string(), query.to_string()),
                                    None => (url, String::new()),
                                };
                                draft["url"] = json!(clean);
                                if !query.is_empty() {
                                    let rows: Vec<Value> = parse_bulk_query(&query).into_iter().enumerate().map(|(index, (key, value))| {
                                        json!({ "id": format!("curl-q-{index}"), "key": key, "value": value, "enabled": true })
                                    }).collect();
                                    draft["query"] = Value::Array(rows);
                                }
                            }
                            commit_draft(&mut state, draft);
                            state.modal.clear();
                            push_console_log(&mut state, "info", "import", "cURL 已导入当前请求");
                        }
                    }
                    Err(error) => state.error = Some(error),
                }
            } else {
                let result = match format.as_str() {
                    "curl" => crate::engine::parse_curl(&text).map(|spec| {
                        let mut next = state.snapshot.clone();
                        if let Some(rows) = next.as_object_mut().map(|o| o.entry("imports").or_insert_with(|| json!([]))).and_then(Value::as_array_mut) {
                            rows.push(spec);
                        }
                        next
                    }),
                    _ => crate::engine::import_collection_json(&text, &state.snapshot),
                };
                match result {
                    Ok(snapshot) => {
                        state.snapshot = snapshot;
                        ensure_arrays(&mut state.snapshot);
                        state.modal.clear();
                        state_toast_and_log(&mut state, "ok", format!("已导入 {format}"));
                    }
                    Err(error) => state.error = Some(error),
                }
            }
        }
        Intent::ExportSnapshot => {
            // Share/export never leaves the device with live credentials:
            // mirror the Web `redactSnapshot` policy before serializing.
            let redacted = crate::redact::redact_snapshot(&state.snapshot);
            let text = serde_json::to_string_pretty(&redacted).unwrap_or_default();
            state.modal = "import-export".into();
            state.export_text = text.clone();
            state.modal_fields.insert("exportText".into(), text);
            push_console_log(&mut state, "info", "import", "已生成工作区 JSON 导出（已脱敏）");
        }
        Intent::InvokeProtocol(kind, payload) => {
            let kind = match kind.as_str() {
                "mock-start" => {
                    let port = payload.get("port").and_then(Value::as_u64).unwrap_or(0);
                    let rules = payload.get("rules").cloned().unwrap_or_else(|| json!([]));
                    apply_mock_op(&mut state, &json!({ "op": "start", "port": port, "rules": rules })).await;
                    return state;
                }
                "mock-stop" => {
                    apply_mock_op(&mut state, &json!({ "op": "stop" })).await;
                    return state;
                }
                "grpc-reflect" => "grpc-reflect",
                "grpc-invoke" => "grpc-invoke",
                "mcp-connect" => "mcp-connect",
                "mcp-call" => "mcp-call",
                "mcp-disconnect" => "mcp-disconnect",
                other => other,
            };
            run_protocol(&mut state, kind, &payload).await;
        }
        Intent::ProtocolOp(payload) => {
            let op = payload.get("op").and_then(Value::as_str).unwrap_or_default().to_string();
            let kind = match op.as_str() {
                "ws-connect" | "ws-send" | "ws-close" | "soap-send" | "tcp" | "grpc-reflect" | "grpc-invoke"
                | "mcp-connect" | "mcp-call" | "mcp-disconnect" => op.clone(),
                other => other.to_string(),
            };
            run_protocol(&mut state, &kind, &payload).await;
        }
        Intent::RunBenchmark(payload) => {
            apply_benchmark(&mut state, &payload).await;
        }
        Intent::StartMock(payload) => {
            let mut body = payload.clone();
            if let Some(obj) = body.as_object_mut() {
                obj.insert("op".into(), json!("start"));
            }
            apply_mock_op(&mut state, &body).await;
        }
        Intent::StopMock => {
            apply_mock_op(&mut state, &json!({ "op": "stop" })).await;
        }
        Intent::MockOp(payload) => {
            apply_mock_op(&mut state, &payload).await;
        }
        Intent::RefreshMock => {
            state.mock_status = Some(crate::engine::mock_status());
        }
        Intent::RefreshProtocols => {
            drain_events(&mut state);
        }
        Intent::RestoreTrash(id) => {
            apply_trash_op(&mut state, &json!({ "op": "restore", "id": id }));
        }
        Intent::DeleteTrash(id) => {
            apply_trash_op(&mut state, &json!({ "op": "delete", "id": id }));
        }
        Intent::TrashOp(payload) => {
            apply_trash_op(&mut state, &payload);
        }
        Intent::BulkEdit(payload) => {
            let method = payload.get("method").and_then(Value::as_str).unwrap_or("");
            let ids: Vec<String> = payload.get("ids").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
            let ids = if ids.is_empty() { state.selected_requests.clone() } else { ids };
            for col in state.snapshot.get_mut("collections").and_then(Value::as_array_mut).unwrap_or(&mut Vec::new()) {
                for item in col.get_mut("items").and_then(Value::as_array_mut).unwrap_or(&mut Vec::new()) {
                    if item.get("id").and_then(Value::as_str).is_some_and(|id| ids.iter().any(|x| x == id)) && !method.is_empty() {
                        item["method"] = Value::String(method.to_string());
                    }
                }
            }
            state.modal.clear();
        }
        Intent::ResolveConflict(choice) => {
            state.conflict = None;
            match choice.as_str() {
                "local" => {
                    if !state.loaded {
                        state.error = Some("工作区尚未成功加载，当前为只读浏览，已阻止覆盖保存".into());
                        toast(&mut state, "warn", "工作区尚未加载，已阻止覆盖保存");
                        return state;
                    }
                    let snapshot = state.snapshot.clone();
                    let saved = crate::engine::backup_and_force_save(&snapshot, state.workspace_rev);
                    match saved {
                        Ok((reqora_lib::storage::SaveResult::Saved(rev), backup)) => {
                            state.workspace_rev = Some(rev.rev);
                            state.disk_base = Some(snapshot);
                            let backup = crate::redact::redact_free_text(&backup);
                            state_toast_and_log(&mut state, "ok", format!("已保留本地草稿并覆盖外部写入（备份: {backup}）"));
                        }
                        Ok((reqora_lib::storage::SaveResult::Conflict(_), _)) => {
                            let message = "工作区已被外部写入修改，强制保存未完成".to_string();
                            state.error = Some(message.clone());
                            toast(&mut state, "error", format!("保存失败: {message}"));
                        }
                        Err(error) => {
                            let message = crate::redact::redact_free_text(&error);
                            state.error = Some(message.clone());
                            toast(&mut state, "error", format!("保存失败: {message}"));
                        }
                    }
                }
                "remote" => {
                    let baseline_rev = read_workspace_rev();
                    match crate::engine::load_workspace() {
                    Ok(snapshot) => {
                        state.snapshot = snapshot;
                        ensure_arrays(&mut state.snapshot);
                        state.loaded = true;
                        state.disk_base = Some(state.snapshot.clone());
                        state.workspace_rev = baseline_rev;
                        recompute_preview(&mut state);
                        state_toast_and_log(&mut state, "ok", "已采用外部版本");
                    }
                    Err(error) => {
                        let message = crate::redact::redact_free_text(&error);
                        state.error = Some(message);
                    }
                }}
                other => state_toast_and_log(&mut state, "ok", format!("冲突已按 {other} 处理")),
            }
        }
        Intent::CheckExternalChanges(_reason) => {
            persist = false;
            check_external_changes(&mut state);
        }
        Intent::ApplyTemplate(template) => {
            apply_template(&mut state, &template);
        }
        Intent::ChangeEnvironment(id) => {
            state.snapshot["activeEnvironmentId"] = Value::String(id);
            recompute_preview(&mut state);
        }
        Intent::UpdateSettings(key, value) => {
            update_settings(&mut state, &key, &value);
            if key == "set:timeoutSecs" || key == "timeoutSecs" {
                let timeout = state.snapshot["settings"]["timeoutSecs"].clone();
                toast(&mut state, "ok", format!("请求超时已调整为 {timeout}s"));
            }
        }
        Intent::AddEnvVariable(key, value) => {
            apply_env_op(&mut state, &json!({ "op": "add-var", "key": key, "value": value }));
        }
        Intent::DeleteEnvVariable(key) => {
            let active = active_env_id(&state);
            apply_env_op(&mut state, &json!({ "op": "delete-var", "envId": active, "key": key }));
        }
        Intent::ToggleProtocolDock => {
            let open = state.modal_fields.get("protocolOpen").map(String::as_str) == Some("1");
            state.modal_fields.insert("protocolOpen".into(), if open { "0".into() } else { "1".into() });
            if !open {
                drain_events(&mut state);
                state.mock_status = Some(crate::engine::mock_status());
            }
        }
        Intent::ChangeProject(id) => {
            let switched = apply_project_op(&mut state, &json!({ "op": "switch", "id": id })).await;
            if switched {
                persist = false;
            }
        }
        Intent::DismissError => { state.error = None; }
        Intent::CollectionOp(payload) => { apply_collection_op(&mut state, &payload); }
        Intent::ToggleSelectRequest(id) => {
            if !state.selected_requests.iter().any(|x| x == &id) {
                state.selected_requests.push(id);
            } else {
                state.selected_requests.retain(|x| x != &id);
            }
        }
        Intent::OAuth2Op(payload) => {
            let op = payload.get("op").and_then(Value::as_str).unwrap_or("").to_string();
            if op == "device-start" {
                OAUTH_DEVICE_CANCEL.store(false, std::sync::atomic::Ordering::SeqCst);
                state.modal_fields.remove("oauth.error");
                state.modal_fields.remove("oauth.deviceUserCode");
                state.modal_fields.remove("oauth.deviceVerifyUrl");
                state.modal_fields.insert("oauth.deviceStatus".into(), "正在请求设备授权码…".into());
            } else if op == "device-cancel" {
                state.modal_fields.insert("oauth.deviceStatus".into(), "正在取消设备流授权…".into());
            } else if op == "callback-listen" {
                OAUTH_CALLBACK_CANCEL.store(false, std::sync::atomic::Ordering::SeqCst);
                state.modal_fields.remove("oauth.error");
                state.modal_fields.insert("oauth.hint".into(), "本地回调监听已启动（最长 5 分钟），请在浏览器中完成登录…".into());
            } else if op != "device-cancel" && op != "callback-cancel" {
                apply_oauth2_op(&mut state, &payload).await;
            }
        }
        Intent::OAuthBackgroundResult { op, result } => {
            match (op.as_str(), result) {
                ("device", Ok(token)) | ("callback", Ok(token)) => apply_oauth_token_json(&mut state, &token),
                (_, Err(error)) => {
                    state.modal_fields.insert("oauth.error".into(), error);
                    state.modal_fields.insert("oauth.deviceStatus".into(), "授权未完成".into());
                }
                _ => {}
            }
        }
        Intent::SettingsOp(payload) => { apply_settings_op(&mut state, &payload).await; }
        Intent::CloudOp(payload) => { apply_cloud_op(&mut state, &payload).await; }
        Intent::EditorOp(payload) => { apply_editor_op(&mut state, generation, &payload).await; }
        Intent::EnvOp(payload) => { apply_env_op(&mut state, &payload); }
        Intent::TransferOp(payload) => { apply_transfer_op(&mut state, &payload).await; }
        Intent::RevisionOp(payload) => { apply_revision_op(&mut state, &payload); }
        Intent::ModelOp(payload) => { apply_model_op(&mut state, &payload); }
        Intent::OpenApiOp(payload) => { crate::openapi_designer::apply_op(&mut state, &payload); }
        Intent::DocOp(payload) => { apply_doc_op(&mut state, &payload); }
        Intent::ApiDocOp(payload) => { apply_api_doc_op(&mut state, &payload); }
        Intent::CaseOp(payload) => {
            apply_case_op(&mut state, &payload);
            match payload.get("op").and_then(Value::as_str).unwrap_or_default() {
                "run" => {
                    let id = payload.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                    apply_case_run(&mut state, &id).await;
                }
                "run-batch" => apply_case_run_batch(&mut state, &payload).await,
                _ => {}
            }
        }
        Intent::ScenarioOp(payload) => {
            let op = payload.get("op").and_then(Value::as_str).unwrap_or_default().to_string();
            if op == "run" {
                let id = payload.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                match run_scenario(&mut state, &id).await {
                    Some(summary) => {
                        state.batch_result = Some(json!({ "kind": "scenario", "scenarioId": id, "summary": summary }));
                        let failed = summary.get("failed").and_then(Value::as_u64).unwrap_or(1);
                        toast(&mut state, if failed == 0 { "ok" } else { "warn" }, format!(
                            "场景运行完成：{} 通过 / {} 失败",
                            summary.get("passed").and_then(Value::as_u64).unwrap_or(0),
                            failed,
                        ));
                    }
                    None => state.error = Some("场景不存在".into()),
                }
            } else {
                apply_scenario_op(&mut state, &payload);
            }
        }
        Intent::SuiteOp(payload) => {
            let op = payload.get("op").and_then(Value::as_str).unwrap_or_default().to_string();
            if op == "run" {
                apply_suite_run(&mut state, &payload).await;
            } else {
                apply_suite_op(&mut state, &payload);
            }
        }
        Intent::HistoryOp(payload) => { apply_history_op(&mut state, &payload).await; }
        Intent::ProjectOp(payload) => {
            let switched = apply_project_op(&mut state, &payload).await;
            if switched {
                persist = false;
            }
        }
        Intent::AiGenerate(payload) => { apply_ai_generate(&mut state, &payload).await; }
        Intent::SaveExport(name, content) => {
            match crate::engine::save_export(&name, &content) {
                Ok(path) => state_toast_and_log(&mut state, "ok", format!("已导出: {path}")),
                Err(error) => state.error = Some(error),
            }
        }
        Intent::BulkQueryPaste(text) => { apply_bulk_query(&mut state, &text, generation); }
        Intent::InsertUrlVar(key) => {
            if !active_tab_frozen(&state) {
                let mut draft = state.draft.clone();
                let url = draft.get("url").and_then(Value::as_str).unwrap_or_default().to_string();
                let placeholder = format!("{{{{{key}}}}}");
                if !url.contains(&placeholder) {
                    draft["url"] = json!(format!("{url}{placeholder}"));
                }
                commit_draft(&mut state, draft);
            }
        }
        Intent::BeginDrag(id) => {
            state.dragging = Some(id);
            state.drag_hover = None;
        }
        Intent::SetDragHover(target) => {
            state.drag_hover = target.filter(|_| state.dragging.is_some());
        }
        Intent::DropOn(target) => {
            if let Some(from) = state.dragging.take() {
                apply_drop(&mut state, &from, &target);
            }
            state.drag_hover = None;
        }
        Intent::BeginTabDrag(id) => { state.dragging_tab = Some(id); }
        Intent::DropOnTab(target) => {
            if let Some(from) = state.dragging_tab.take() {
                let from_index = state.tabs.iter().position(|tab| tab.id == from);
                let to_index = state.tabs.iter().position(|tab| tab.id == target);
                if let (Some(from_index), Some(to_index)) = (from_index, to_index)
                    && from_index != to_index {
                        let tab = state.tabs.remove(from_index);
                        state.tabs.insert(to_index, tab);
                    }
            }
        }
        Intent::BeginTabRename(id) => {
            if let Some(tab) = state.tabs.iter().find(|tab| tab.id == id && !tab.frozen) {
                state.modal_fields.insert("tab.rename".into(), tab.name.clone());
                state.renaming_tab = Some(id);
            }
        }
        Intent::SetTabRename(name) => {
            if state.renaming_tab.is_some() {
                state.modal_fields.insert("tab.rename".into(), name);
            }
        }
        Intent::CommitTabRename => {
            if let Some(tab_id) = state.renaming_tab.take() {
                let name = state.modal_fields.remove("tab.rename").unwrap_or_default().trim().to_string();
                if !name.is_empty() && !state.tabs.iter().any(|tab| tab.id == tab_id && tab.frozen) {
                    if let Some(tab) = state.tabs.iter_mut().find(|tab| tab.id == tab_id) {
                        tab.name = name.clone();
                    }
                    if let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut) {
                        for col in cols {
                            if let Some(items) = col.get_mut("items").and_then(Value::as_array_mut)
                                && let Some(item) = items.iter_mut().find(|item| item.get("id").and_then(Value::as_str) == Some(tab_id.as_str())) {
                                    item["name"] = json!(name);
                                }
                        }
                    }
                    if state.active_tab.as_deref() == Some(tab_id.as_str()) && !active_tab_frozen(&state) {
                        let mut draft = state.draft.clone();
                        draft["name"] = json!(name);
                        commit_draft(&mut state, draft);
                    }
                }
            }
            state.modal_fields.remove("tab.rename");
        }
        Intent::CancelTabRename => {
            state.renaming_tab = None;
            state.modal_fields.remove("tab.rename");
        }
    }
    match mode {
        PersistMode::Immediate => {
            if persist && state.loaded && before.as_ref() != Some(&state.snapshot) && state.conflict.is_none() {
                state.autosave_dirty = false;
                save_snapshot_checked(&mut state);
            }
        }
        PersistMode::Debounced => {
            if persist && snapshot_dirty && state.loaded && state.conflict.is_none() {
                state.autosave_dirty = true;
            }
        }
    }
    if let Some(error) = state.error.take() {
        state.error = Some(crate::redact::redact_free_text(&error));
    }
    state
}

fn save_snapshot_checked(state: &mut WorkspaceSnapshot) {
    let snapshot = state.snapshot.clone();
    match crate::engine::save_workspace_checked(&snapshot, state.workspace_rev, false) {
        Ok(reqora_lib::storage::SaveResult::Saved(rev)) => {
            state.workspace_rev = Some(rev.rev);
            state.disk_base = Some(snapshot);
        }
        Ok(reqora_lib::storage::SaveResult::Conflict(_)) => enter_external_conflict(state),
        Err(error) => {
            let message = crate::redact::redact_free_text(&error);
            state.error = Some(message.clone());
            push_log(state, format!("工作区保存失败: {message}"));
            toast(state, "error", format!("工作区保存失败: {message}"));
        }
    }
}

/// Apply a sidebar drag/drop. Drag identifiers are prefixed with `col:` or
/// `req:` so collections and requests can be reordered or moved across
/// collections with a single gesture.
fn apply_drop(state: &mut WorkspaceSnapshot, from: &str, target: &str) {
    let from_col = from.strip_prefix("col:");
    let to_col = target.strip_prefix("col:");
    let from_req = from.strip_prefix("req:");
    let to_req = target.strip_prefix("req:");
    match (from_col, to_col, from_req, to_req) {
        (Some(from), Some(to), _, _) => {
            if from != to {
                reorder_by_id(state.snapshot.get_mut("collections"), from, to, false);
            }
        }
        (_, _, Some(from), Some(to)) => {
            if from == to { return; }
            let target_col = state.snapshot.get("collections").and_then(Value::as_array).and_then(|cols| {
                cols.iter().find(|col| {
                    col.get("items").and_then(Value::as_array).map(|items| {
                        items.iter().any(|item| item.get("id").and_then(Value::as_str) == Some(to))
                    }).unwrap_or(false)
                }).and_then(|col| col.get("id")).and_then(Value::as_str).map(str::to_string)
            });
            let Some(target_col) = target_col else { return };
            let mut moved: Option<Value> = None;
            if let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut) {
                for col in cols.iter_mut() {
                    if let Some(items) = col.get_mut("items").and_then(Value::as_array_mut)
                        && let Some(index) = items.iter().position(|item| item.get("id").and_then(Value::as_str) == Some(from)) {
                            moved = Some(items.remove(index));
                            break;
                        }
                }
                if let Some(item) = moved
                    && let Some(col) = cols.iter_mut().find(|col| col.get("id").and_then(Value::as_str) == Some(target_col.as_str()))
                        && let Some(items) = col.get_mut("items").and_then(Value::as_array_mut) {
                            let insert_at = items.iter().position(|row| row.get("id").and_then(Value::as_str) == Some(to)).unwrap_or(items.len());
                            items.insert(insert_at, item);
                        }
            }
        }
        (_, Some(col), Some(req), _) => {
            let target_ready = state
                .snapshot
                .get("collections")
                .and_then(Value::as_array)
                .is_some_and(|cols| {
                    cols.iter().any(|item| {
                        item.get("id").and_then(Value::as_str) == Some(col)
                            && item.get("items").is_some_and(Value::is_array)
                    })
                });
            if !target_ready {
                return;
            }
            if let Some(cols) = state.snapshot.get_mut("collections").and_then(Value::as_array_mut) {
                let mut moved: Option<Value> = None;
                for c in cols.iter_mut() {
                    if let Some(items) = c.get_mut("items").and_then(Value::as_array_mut)
                        && let Some(index) = items.iter().position(|item| item.get("id").and_then(Value::as_str) == Some(req)) {
                            moved = Some(items.remove(index));
                            break;
                        }
                }
                if let Some(item) = moved
                    && let Some(target) = cols.iter_mut().find(|c| c.get("id").and_then(Value::as_str) == Some(col))
                        && let Some(items) = target.get_mut("items").and_then(Value::as_array_mut) {
                            items.push(item);
                        }
            }
        }
        _ => {}
    }
}

fn close_tab(state: &mut WorkspaceSnapshot, id: &str, force: bool) {
    let tab = state.tabs.iter().find(|tab| tab.id == id).cloned();
    let Some(tab) = tab else { return };
    if tab.dirty && !force {
        state.modal = "confirm-close-tab".into();
        state.modal_fields.insert("confirmTab".into(), id.to_string());
        return;
    }
    stash_active_draft(state);
    let active_was = state.active_tab.as_deref() == Some(id);
    if let Some(index) = state.tabs.iter().position(|tab| tab.id == id) {
        state.tabs.remove(index);
    }
    state.tab_drafts.remove(id);
    if active_was {
        let next = state.tabs.last().map(|tab| tab.id.clone());
        state.active_tab = next.clone();
        match next {
            Some(next_id) => {
                let draft = state.tab_drafts.get(&next_id).cloned()
                    .or_else(|| find_request(&state.snapshot, &next_id).map(draft_from_request))
                    .unwrap_or_else(|| default_draft("", "未命名请求", "GET"));
                state.draft = draft;
            }
            None => {
                state.draft = default_draft("", "未命名请求", "GET");
            }
        }
        recompute_preview(state);
    }
}

fn confirm_modal(state: &mut WorkspaceSnapshot) {
    match state.modal.as_str() {
        "confirm-close-tab" => {
            let id = state.modal_fields.remove("confirmTab").unwrap_or_default();
            if let Some(tab) = state.tabs.iter().find(|tab| tab.id == id).cloned() {
                if tab.dirty && state.active_tab.as_deref() == Some(id.as_str()) {
                    let _ = save_active_request(state);
                }
                close_tab(state, &id, true);
            }
            state.modal.clear();
        }
        "conflict-merge" => {
            state.modal.clear();
            state.conflict = None;
            toast(state, "ok", "已按所选策略合并");
        }
        _ => {
            state.modal.clear();
        }
    }
}

/// Prefix of the trailing KeyValueTable "add" row id (Web `placeholderRow.ts`).
pub const ADD_ROW_ID_PREFIX: &str = "__add_row__";

/// Id of the trailing "add" row Web's KeyValueTable always renders. Derived
/// from the draft: the lowest `__add_row__N` not used by a persisted row, so a
/// promoted row keeps its id (and the focused input) while the placeholder
/// rotates to a fresh id for the next entry.
/// Shape of a promoted trailing add-row (Web `applyRowEdit` + `makeRow` /
/// `makePart`), so the row keeps the placeholder id the focused input uses.
fn placeholder_row_for(target: &str, body_type: &str, row_id: &str) -> Option<Value> {
    match target {
        "headers" | "query" => Some(json!({ "id": row_id, "key": "", "value": "", "enabled": true })),
        "body" => match body_type {
            "formData" | "form-data" => Some(json!({
                "id": row_id, "key": "", "value": "", "enabled": true,
                "file": false, "fileName": "", "contentType": "", "type": "text",
            })),
            "formUrlEncoded" | "form-urlencoded" => Some(json!({
                "id": row_id, "key": "", "value": "", "enabled": true, "type": "text",
            })),
            _ => None,
        },
        _ => None,
    }
}

/// Switch one form-data row between text and file cells; both directions clear
/// the stored value/metadata (Web FormDataEditor select onChange).
fn apply_form_row_kind(row: &mut Value, kind: &str) {
    let is_file = kind == "file";
    if let Some(obj) = row.as_object_mut() {
        obj.insert("type".into(), Value::String(kind.to_string()));
        obj.insert("file".into(), Value::Bool(is_file));
        obj.insert("value".into(), Value::String(String::new()));
        obj.insert("fileName".into(), Value::String(String::new()));
        obj.insert("contentType".into(), Value::String(String::new()));
    }
}

pub fn placeholder_row_id(rows: &[Value]) -> String {
    let used: Vec<&str> = rows.iter().filter_map(|r| r.get("id").and_then(Value::as_str)).collect();
    (0usize..)
        .map(|n| format!("{ADD_ROW_ID_PREFIX}{n}"))
        .find(|id| !used.contains(&id.as_str()))
        .unwrap_or_else(|| format!("{ADD_ROW_ID_PREFIX}{}", now_ms()))
}

fn set_draft_array_item(draft: &mut Value, path: &str, item: Value) {
    let parts: Vec<&str> = path.split('.').collect();
    let mut current = draft;
    for part in &parts[..parts.len().saturating_sub(1)] {
        current = field_mut(current, part, || json!({}));
    }
    if let Some(last) = parts.last() {
        let arr = field_mut(current, last, || json!([]));
        if let Some(rows) = arr.as_array_mut() { rows.push(item); }
    }
}

fn draft_rows<'a>(draft: &'a Value, path: &str) -> &'a [Value] {
    let mut current = draft;
    for part in path.split('.') {
        let Some(next) = current.get(part) else {
            return &[];
        };
        current = next;
    }
    current.as_array().map(Vec::as_slice).unwrap_or(&[])
}

fn set_draft_path(draft: &mut Value, path: &str, value: String) {
    let parts: Vec<&str> = path.split('.').collect();
    let mut current: &mut Value = draft;
    for part in &parts[..parts.len().saturating_sub(1)] {
        current = field_mut(current, part, || json!({}));
    }
    if let Some(last) = parts.last() {
        if *last == "__add_row" {
            let key = if value == "headers" { "headers" } else { "query" };
            let Some(arr) = draft.as_object_mut()
                .map(|obj| obj.entry(key).or_insert_with(|| json!([])))
            else { return; };
            if let Some(rows) = arr.as_array_mut() {
                let id = unique_row_id(rows, "row");
                rows.push(json!({ "id": id, "key": "", "value": "", "enabled": true }));
            }
            return;
        }
        if *last == "__new_row_key" {
            return;
        }
        if !current.is_object() {
            *current = json!({});
        }
        if let Some(obj) = current.as_object_mut() {
            // Only known boolean/number leaves are coerced; credential and
            // script fields keep literal strings like `"true"`/`"false"`.
            let leaf = path.rsplit('.').next().unwrap_or(*last);
            let bool_leaf = matches!(
                leaf,
                "followRedirects" | "verifyTls" | "useCookies" | "wsSecurity" | "useTls"
                    | "retain" | "cleanSession" | "insecure" | "skipTlsVerify"
                    | "pkce" | "signQuery" | "unsignedPayload"
            );
            let number_leaf = matches!(leaf, "port" | "qos" | "timeoutSecs" | "expiresIn" | "maxRedirects");
            let converted = if bool_leaf && matches!(value.as_str(), "true" | "false") {
                Value::Bool(value == "true")
            } else if number_leaf {
                value.trim().parse::<u64>().map(|n| Value::Number(n.into())).unwrap_or(Value::String(value))
            } else {
                Value::String(value)
            };
            obj.insert((*last).to_string(), converted);
        }
    }
}

fn is_form_file_row(row: &Value) -> bool {
    row.get("file").and_then(Value::as_bool).unwrap_or(false)
        || row.get("type").and_then(Value::as_str) == Some("file")
}

fn next_row_id(rows: &[Value], prefix: &str, generation: Generation) -> String {
    let mut suffix = rows.len();
    loop {
        let candidate = format!("{prefix}-{generation}-{suffix}");
        if !rows
            .iter()
            .any(|row| row.get("id").and_then(Value::as_str) == Some(candidate.as_str()))
        {
            return candidate;
        }
        suffix += 1;
    }
}

fn next_generated_id(rows: &[Value], prefix: &str, generation: Generation) -> String {
    let base = format!("{prefix}-{generation}");
    if !rows.iter().any(|row| row.get("id").and_then(Value::as_str) == Some(base.as_str())) {
        return base;
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base}-{suffix}");
        if !rows.iter().any(|row| row.get("id").and_then(Value::as_str) == Some(candidate.as_str())) {
            return candidate;
        }
        suffix += 1;
    }
}

fn next_request_id(state: &WorkspaceSnapshot, generation: Generation, prefix: &str) -> String {
    let exists = |candidate: &str| {
        state.tabs.iter().any(|tab| tab.id == candidate)
            || state.snapshot.get("collections").and_then(Value::as_array).is_some_and(|collections| {
                collections.iter().any(|collection| {
                    collection.get("items").and_then(Value::as_array).is_some_and(|items| {
                        items.iter().any(|item| item.get("id").and_then(Value::as_str) == Some(candidate))
                    })
                })
            })
    };
    let base = format!("{prefix}-{generation}");
    if !exists(&base) {
        return base;
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base}-{suffix}");
        if !exists(&candidate) {
            return candidate;
        }
        suffix += 1;
    }
}

fn unique_row_id(rows: &[Value], prefix: &str) -> String {
    let mut suffix = rows.len();
    loop {
        let candidate = format!("{prefix}-{suffix}");
        if !rows
            .iter()
            .any(|row| row.get("id").and_then(Value::as_str) == Some(candidate.as_str()))
        {
            return candidate;
        }
        suffix += 1;
    }
}

fn empty_doc_value() -> Value {
    json!({
        "summary": "",
        "description": "",
        "owner": "",
        "status": "开发中",
        "tags": [],
        "paramMeta": {},
        "responses": [],
        "updatedAt": 0,
    })
}

enum PickOutcome {
    Cancelled,
    Picked(String, Vec<u8>),
    Failed(String),
}

async fn pick_file_bytes() -> PickOutcome {
    let Some(handle) = rfd::AsyncFileDialog::new().pick_file().await else {
        return PickOutcome::Cancelled;
    };
    let path = handle.path().to_path_buf();
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    match std::fs::read(&path) {
        Ok(bytes) => PickOutcome::Picked(name, bytes),
        Err(error) => PickOutcome::Failed(crate::redact::redact_free_text(&error.to_string())),
    }
}

fn localized_error(state: &WorkspaceSnapshot, key: &str) -> String {
    let lang = crate::i18n::Lang::from_code(&state.lang);
    crate::i18n::t_for(lang, key)
}

fn apply_p12_bytes_to_state(state: &mut WorkspaceSnapshot, bytes: &[u8]) {
    use base64::Engine as _;
    let passphrase = state
        .draft
        .get("auth")
        .and_then(|a| a.get("passphrase"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match reqora_core::service::pkcs12::decode_pkcs12_der(bytes, &passphrase) {
        Ok(_) => {
            let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
            let mut draft = state.draft.clone();
            set_draft_path(&mut draft, "auth.p12Base64", b64);
            commit_draft(state, draft);
            state.error = None;
            let loaded = localized_error(state, "request.editor.mtls.p12Loaded");
            state.modal_fields.insert("mtls.p12.status".into(), loaded);
        }
        Err(err) => {
            let msg = localized_error(state, "request.editor.mtls.p12Failed")
                .replace("{error}", &err);
            state.error = Some(msg.clone());
            state.modal_fields.insert("mtls.p12.status".into(), msg);
        }
    }
}

fn validate_mtls_p12_draft(state: &WorkspaceSnapshot) -> Result<(), String> {
    let auth = state.draft.get("auth");
    let p12 = auth
        .and_then(|a| a.get("p12Base64"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if p12.is_empty() {
        return Err(localized_error(state, "request.editor.mtls.noP12"));
    }
    let passphrase = auth
        .and_then(|a| a.get("passphrase"))
        .and_then(Value::as_str)
        .unwrap_or("");
    reqora_core::service::pkcs12::decode_pkcs12_base64(p12, passphrase).map(|_| ())
}

/// Editor-area declarative ops (body switch, format, assertions, scripts,
/// bulk edit modal, file pickers, GraphQL introspection).
async fn apply_editor_op(state: &mut WorkspaceSnapshot, generation: Generation, payload: &Value) {
    let op = payload.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "set-body-type" => {
            if active_tab_frozen(state) {
                return;
            }
            let kind = payload.get("kind").and_then(Value::as_str).unwrap_or("none");
            let body = match kind {
                "json" => json!({ "type": "json", "content": "" }),
                "raw" => json!({ "type": "raw", "content": "", "contentType": "text/plain" }),
                "formUrlEncoded" => json!({ "type": "formUrlEncoded", "items": [] }),
                "formData" => json!({ "type": "formData", "items": [] }),
                "binary" => json!({ "type": "binary", "data": "", "fileName": "", "contentType": "" }),
                "graphql" => json!({ "type": "graphql", "query": "", "variables": "" }),
                _ => json!({ "type": "none" }),
            };
            let mut draft = state.draft.clone();
            draft["body"] = body;
            commit_draft(state, draft);
        }
        "format-json" => {
            if active_tab_frozen(state) {
                return;
            }
            let mut draft = state.draft.clone();
            if draft.get("body").and_then(|body| body.get("type")).and_then(Value::as_str) != Some("json") {
                return;
            }
            let content = draft
                .get("body")
                .and_then(|body| body.get("content"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let formatted = crate::jsonc::pretty_jsonc(&content);
            if let Some(body) = draft.get_mut("body").and_then(Value::as_object_mut) {
                body.insert("content".into(), Value::String(formatted));
            }
            commit_draft(state, draft);
        }
        "assertion-add" | "assertion-add-quick" => {
            if active_tab_frozen(state) {
                return;
            }
            let mut draft = state.draft.clone();
            let existing = draft
                .get("assertions")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let id = next_row_id(&existing, "assert", generation);
            let row = if op == "assertion-add" {
                crate::assertion_tools::default_assertion_row(&id)
            } else {
                let label = payload.get("label").and_then(Value::as_str).unwrap_or("");
                let Some(rule) = crate::assertion_tools::QUICK_RULES
                    .iter()
                    .find(|rule| rule.label_key == label)
                else {
                    return;
                };
                crate::assertion_tools::quick_rule_row(&id, rule)
            };
            let assertions = field_mut(&mut draft, "assertions", || json!([]));
            if !assertions.is_array() {
                *assertions = json!([]);
            }
            if let Some(rows) = assertions.as_array_mut() {
                rows.push(row);
            }
            commit_draft(state, draft);
        }
        "assertion-generate-example" => {
            if active_tab_frozen(state) {
                return;
            }
            let examples = state
                .draft
                .get("doc")
                .and_then(|doc| doc.get("responses"))
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if examples.is_empty() {
                return;
            }
            let selected = state
                .modal_fields
                .get("assertion.example")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0);
            let Some(example) = examples.get(selected.min(examples.len() - 1)) else {
                return;
            };
            let status = example
                .get("status")
                .and_then(Value::as_i64)
                .or_else(|| example.get("status").and_then(Value::as_u64).map(|n| n as i64))
                .unwrap_or(0);
            let content_type = example
                .get("contentType")
                .or_else(|| example.get("content_type"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let body = example.get("body").and_then(Value::as_str).unwrap_or("");
            let mut draft = state.draft.clone();
            let existing = draft
                .get("assertions")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut rows_for_ids = existing.clone();
            let generated = crate::assertion_tools::assertions_from_example(
                status,
                content_type,
                body,
                None,
                false,
                || {
                    let id = next_row_id(&rows_for_ids, "assert", generation);
                    rows_for_ids.push(json!({ "id": id }));
                    id
                },
            );
            let merged = crate::assertion_tools::merge_assertions(&existing, generated);
            draft["assertions"] = Value::Array(merged);
            commit_draft(state, draft);
        }
        "script-save-open" => {
            let phase = payload.get("phase").and_then(Value::as_str).unwrap_or("pre");
            let phase = if phase == "post" { "post" } else { "pre" };
            let key = if phase == "pre" {
                "testing.script.snippet.pre"
            } else {
                "testing.script.snippet.post"
            };
            let default_name = localized_error(state, key);
            state.modal_fields.insert("script.save.phase".into(), phase.into());
            state.modal_fields.insert("script.saveName".into(), default_name);
            state.modal = "script-save".into();
        }
        "script-save" => {
            let name = state
                .modal_fields
                .get("script.saveName")
                .map(|name| name.trim().to_string())
                .unwrap_or_default();
            if name.is_empty() {
                return;
            }
            let phase = state
                .modal_fields
                .get("script.save.phase")
                .map(String::as_str)
                .unwrap_or("pre");
            let field = if phase == "post" { "postScript" } else { "preScript" };
            let code = state.draft.get(field).and_then(Value::as_str).unwrap_or("").to_string();
            if code.trim().is_empty() {
                return;
            }
            if !state.snapshot.is_object() {
                state.snapshot = json!({});
            }
            let library = field_mut(&mut state.snapshot, "scriptLibrary", || json!([]));
            if !library.is_array() {
                *library = json!([]);
            }
            let id = format!("snippet-{}-{}", generation, now_ms());
            if let Some(rows) = library.as_array_mut() {
                rows.push(json!({
                    "id": id,
                    "name": name,
                    "description": "",
                    "code": code,
                }));
            }
            state.modal.clear();
        }
        "script-library-insert" => {
            let phase = payload.get("phase").and_then(Value::as_str).unwrap_or("pre");
            let field = if phase == "post" { "postScript" } else { "preScript" };
            let id = payload.get("id").and_then(Value::as_str).unwrap_or("");
            let snippet = state
                .snapshot
                .get("scriptLibrary")
                .and_then(Value::as_array)
                .and_then(|rows| {
                    rows.iter()
                        .find(|row| row.get("id").and_then(Value::as_str) == Some(id))
                        .cloned()
                });
            let Some(snippet) = snippet else { return };
            let code = snippet.get("code").and_then(Value::as_str).unwrap_or("").to_string();
            let mut draft = state.draft.clone();
            let current = draft.get(field).and_then(Value::as_str).unwrap_or("").to_string();
            let offset = payload.get("caret").and_then(Value::as_u64).unwrap_or(current.len() as u64) as usize;
            let insertion = format!("\n{code}\n");
            let next = crate::codec_tools::insert_at_offset(&current, offset, &insertion);
            draft[field] = Value::String(next);
            commit_draft(state, draft);
            state
                .modal_fields
                .insert("script.inserted".into(), format!("{generation}-{}", now_ms()));
        }
        "bulk-open" => {
            let target = payload.get("target").and_then(Value::as_str).unwrap_or("query").to_string();
            let items: Vec<Value> = match target.as_str() {
                "query" => state.draft.get("query").and_then(Value::as_array).cloned().unwrap_or_default(),
                "headers" => state.draft.get("headers").and_then(Value::as_array).cloned().unwrap_or_default(),
                "formUrlEncoded" | "formData" => state
                    .draft
                    .get("body")
                    .and_then(|body| body.get("items"))
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
                _ => return,
            };
            let items: Vec<Value> = if target == "formData" {
                items.into_iter().filter(|row| !is_form_file_row(row)).collect()
            } else {
                items
            };
            let text = crate::bulk_tools::items_to_bulk_text(&items);
            state.modal = "bulk-edit-rows".into();
            state.modal_fields.insert("bulk.target".into(), target);
            state.modal_fields.insert("bulk.text".into(), text);
            state.modal_fields.insert("bulk.format".into(), "kv".into());
            state.modal_fields.insert("bulk.caseStyle".into(), "as-is".into());
            state.modal_fields.insert("bulk.mode".into(), "replace".into());
            state.modal_fields.remove("bulk.copied");
        }
        "bulk-apply" => {
            if active_tab_frozen(state) {
                return;
            }
            let target = state
                .modal_fields
                .get("bulk.target")
                .cloned()
                .unwrap_or_else(|| "query".into());
            if !matches!(target.as_str(), "query" | "headers" | "formUrlEncoded" | "formData") {
                return;
            }
            let format = crate::bulk_tools::BulkFormat::parse(
                state.modal_fields.get("bulk.format").map(String::as_str).unwrap_or("kv"),
            );
            let text = state.modal_fields.get("bulk.text").cloned().unwrap_or_default();
            let parsed = crate::bulk_tools::parse_bulk_text(&text, format);
            if parsed.error.is_some() {
                return;
            }
            let case_style = crate::bulk_tools::CaseStyle::parse(
                state.modal_fields.get("bulk.caseStyle").map(String::as_str).unwrap_or("as-is"),
            );
            let mode = crate::bulk_tools::BulkMode::parse(
                state.modal_fields.get("bulk.mode").map(String::as_str).unwrap_or("replace"),
            );
            let draft = state.draft.clone();
            let current: Vec<Value> = match target.as_str() {
                "query" => draft.get("query").and_then(Value::as_array).cloned().unwrap_or_default(),
                "headers" => draft.get("headers").and_then(Value::as_array).cloned().unwrap_or_default(),
                "formUrlEncoded" | "formData" => {
                    let body_type = draft.get("body").and_then(|body| body.get("type")).and_then(Value::as_str).unwrap_or("");
                    if body_type == "formUrlEncoded" || body_type == "formData" {
                        draft.get("body").and_then(|body| body.get("items")).and_then(Value::as_array).cloned().unwrap_or_default()
                    } else {
                        Vec::new()
                    }
                }
                _ => Vec::new(),
            };
            let file_parts: Vec<Value> = if target == "formData" {
                current.iter().filter(|row| is_form_file_row(row)).cloned().collect()
            } else {
                Vec::new()
            };
            let existing: Vec<Value> = if target == "formData" {
                current.iter().filter(|row| !is_form_file_row(row)).cloned().collect()
            } else {
                current
            };
            let mut sequence = 0usize;
            let result = crate::bulk_tools::apply_bulk_edit(
                &existing,
                &parsed.rows,
                case_style,
                mode,
                || {
                    sequence += 1;
                    format!("row-{generation}-bulk-{sequence}-{}", now_ms())
                },
            );
            let mut draft = state.draft.clone();
            match target.as_str() {
                "query" => draft["query"] = Value::Array(result.items.clone()),
                "headers" => draft["headers"] = Value::Array(result.items.clone()),
                "formUrlEncoded" => {
                    let body = field_mut(&mut draft, "body", || json!({}));
                    *body = json!({ "type": "formUrlEncoded", "items": result.items });
                }
                "formData" => {
                    let mut parts: Vec<Value> = result
                        .items
                        .iter()
                        .map(|item| {
                            let mut row = item.clone();
                            if let Some(obj) = row.as_object_mut() {
                                obj.insert("file".into(), json!(false));
                                obj.insert("fileName".into(), json!(""));
                                obj.insert("contentType".into(), json!(""));
                                obj.insert("type".into(), json!("text"));
                            }
                            row
                        })
                        .collect();
                    if mode == crate::bulk_tools::BulkMode::Append {
                        parts.extend(file_parts);
                    }
                    let body = field_mut(&mut draft, "body", || json!({}));
                    *body = json!({ "type": "formData", "items": parts });
                }
                _ => {}
            }
            if !result.descriptions.is_empty() {
                let prefix = match target.as_str() {
                    "query" => "q",
                    "headers" => "h",
                    _ => "b",
                };
                let existing_meta = draft
                    .get("doc")
                    .and_then(|doc| doc.get("paramMeta"))
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                let mut changes: Vec<(String, String)> = Vec::new();
                for (id, description) in &result.descriptions {
                    let key = format!("{prefix}:{id}");
                    let current = existing_meta
                        .get(&key)
                        .and_then(|entry| entry.get("description"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if current != description.as_str() {
                        changes.push((key, description.clone()));
                    }
                }
                if !changes.is_empty() {
                    let doc = field_mut(&mut draft, "doc", empty_doc_value);
                    if !doc.is_object() {
                        *doc = empty_doc_value();
                    }
                    if let Some(obj) = doc.as_object_mut() {
                        obj.entry("summary").or_insert(json!(""));
                        obj.entry("description").or_insert(json!(""));
                        obj.entry("owner").or_insert(json!(""));
                        obj.entry("status").or_insert(json!("开发中"));
                        obj.entry("tags").or_insert(json!([]));
                        obj.entry("responses").or_insert(json!([]));
                        obj.entry("updatedAt").or_insert(json!(0));
                        let meta = obj.entry("paramMeta").or_insert_with(|| json!({}));
                        if !meta.is_object() {
                            *meta = json!({});
                        }
                        if let Some(meta) = meta.as_object_mut() {
                            for (key, description) in changes {
                                let entry = meta.entry(key).or_insert_with(|| {
                                    json!({ "type": "string", "required": false, "description": "", "example": "" })
                                });
                                if !entry.is_object() {
                                    *entry = json!({ "type": "string", "required": false, "description": "", "example": "" });
                                }
                                entry["description"] = Value::String(description);
                            }
                        }
                    }
                }
            }
            commit_draft(state, draft);
            state.modal.clear();
        }
        "pick-binary-file" => {
            if active_tab_frozen(state) {
                return;
            }
            match pick_file_bytes().await {
                PickOutcome::Cancelled => {}
                PickOutcome::Failed(message) => {
                    state.error = Some(format!("读取文件失败：{message}"));
                }
                PickOutcome::Picked(name, bytes) => {
                    let mut draft = state.draft.clone();
                    draft["body"] = json!({
                        "type": "binary",
                        "data": crate::codec_tools::encode_base64(&bytes),
                        "fileName": name,
                        "contentType": crate::codec_tools::guess_content_type(&name),
                    });
                    commit_draft(state, draft);
                }
            }
        }
        "remove-binary-file" => {
            if active_tab_frozen(state) {
                return;
            }
            let mut draft = state.draft.clone();
            draft["body"] = json!({ "type": "binary", "data": "", "fileName": "", "contentType": "" });
            commit_draft(state, draft);
        }
        "pick-form-file" => {
            if active_tab_frozen(state) {
                return;
            }
            let row_id = payload.get("row_id").and_then(Value::as_str).unwrap_or("").to_string();
            if row_id.is_empty() {
                return;
            }
            match pick_file_bytes().await {
                PickOutcome::Cancelled => {}
                PickOutcome::Failed(message) => {
                    state.error = Some(format!("读取文件失败：{message}"));
                }
                PickOutcome::Picked(name, bytes) => {
                    let mut draft = state.draft.clone();
                    let body = field_mut(&mut draft, "body", || json!({ "type": "formData" }));
                    if let Some(obj) = body.as_object_mut() {
                        obj.insert("type".into(), json!("formData"));
                        let items = obj.entry("items").or_insert_with(|| json!([]));
                        if !items.is_array() {
                            *items = json!([]);
                        }
                    }
                    if let Some(rows) = body.get_mut("items").and_then(Value::as_array_mut) {
                        let mut row = rows
                            .iter()
                            .find(|row| row.get("id").and_then(Value::as_str) == Some(row_id.as_str()))
                            .cloned()
                            .unwrap_or_else(|| {
                                json!({
                                    "id": row_id, "key": "", "value": "", "enabled": true,
                                    "file": false, "fileName": "", "contentType": "", "type": "text",
                                })
                            });
                        if let Some(obj) = row.as_object_mut() {
                            obj.insert("value".into(), json!(crate::codec_tools::encode_base64(&bytes)));
                            obj.insert("fileName".into(), json!(name));
                            obj.insert("contentType".into(), json!(crate::codec_tools::guess_content_type(&name)));
                            obj.insert("file".into(), json!(true));
                            obj.insert("type".into(), json!("file"));
                        }
                        if let Some(existing) = rows
                            .iter_mut()
                            .find(|item| item.get("id").and_then(Value::as_str) == Some(row_id.as_str()))
                        {
                            *existing = row;
                        } else {
                            rows.push(row);
                        }
                    }
                    commit_draft(state, draft);
                }
            }
        }
        "pick-mtls-file" => {
            if active_tab_frozen(state) {
                return;
            }
            let field = payload.get("field").and_then(Value::as_str).unwrap_or("");
            if !matches!(field, "auth.certPem" | "auth.keyPem" | "auth.caPem") {
                return;
            }
            match pick_file_bytes().await {
                PickOutcome::Cancelled => {}
                PickOutcome::Failed(message) => {
                    state.error = Some(format!("读取文件失败：{message}"));
                }
                PickOutcome::Picked(_, bytes) => {
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    let mut draft = state.draft.clone();
                    set_draft_path(&mut draft, field, text);
                    commit_draft(state, draft);
                }
            }
        }
        "pick-mtls-p12" => {
            if active_tab_frozen(state) {
                return;
            }
            match pick_file_bytes().await {
                PickOutcome::Cancelled => {}
                PickOutcome::Failed(message) => {
                    state.error = Some(format!("读取文件失败：{message}"));
                }
                PickOutcome::Picked(_, bytes) => {
                    apply_p12_bytes_to_state(state, &bytes);
                }
            }
        }
        "validate-mtls-p12" => {
            if active_tab_frozen(state) {
                return;
            }
            match validate_mtls_p12_draft(state) {
                Ok(()) => {
                    state.error = None;
                    let loaded = localized_error(state, "request.editor.mtls.p12Loaded");
                    state.modal_fields.insert("mtls.p12.status".into(), loaded);
                }
                Err(detail) => {
                    let msg = localized_error(state, "request.editor.mtls.p12Failed")
                        .replace("{error}", &detail);
                    state.error = Some(msg.clone());
                    state.modal_fields.insert("mtls.p12.status".into(), msg);
                }
            }
        }
        "graphql-introspect" => {
            if state.modal_fields.get("graphql.introspecting").map(String::as_str) == Some("1") {
                return;
            }
            let body_type = state
                .draft
                .get("body")
                .and_then(|body| body.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("none");
            if body_type != "graphql" {
                let message = localized_error(state, "store.graphql.notGraphql");
                state.modal_fields.insert("graphql.error".into(), message);
                state.modal_fields.remove("graphql.schema");
                return;
            }
            let url = state.draft.get("url").and_then(Value::as_str).unwrap_or("").trim().to_string();
            if url.is_empty() {
                let message = localized_error(state, "store.send.urlRequired");
                state.modal_fields.insert("graphql.error".into(), message);
                state.modal_fields.remove("graphql.schema");
                return;
            }
            state.modal_fields.insert("graphql.introspecting".into(), "1".into());
            state.modal_fields.remove("graphql.error");
            state.modal_fields.remove("graphql.schema");
            let base_settings = state.snapshot.get("settings").cloned().unwrap_or_else(|| json!({}));
            let variables = env_variables(state);
            let mut draft = state.draft.clone();
            draft["name"] = json!("IntrospectionQuery");
            draft["body"] = json!({
                "type": "json",
                "content": json!({ "query": crate::graphql_tools::INTROSPECTION_QUERY }).to_string(),
            });
            let effective = collection_auth_for_draft(state, &draft);
            let settings = request_settings(&effective, &base_settings);
            let response = crate::engine::send_draft_cancellable_with_variables(&effective, &settings, &variables).await;
            state.modal_fields.remove("graphql.introspecting");
            let error_message = response.get("errorMessage").and_then(Value::as_str).unwrap_or("");
            let error_code = response.get("errorCode").and_then(Value::as_str).unwrap_or("");
            if !error_message.is_empty() || !error_code.is_empty() {
                let raw = if !error_message.is_empty() { error_message } else { error_code };
                state
                    .modal_fields
                    .insert("graphql.error".into(), crate::redact::redact_free_text(raw));
                return;
            }
            let body = response.get("body").and_then(Value::as_str).unwrap_or("");
            match crate::graphql_tools::parse_introspection(body) {
                Ok(schema) => {
                    let value = serde_json::to_value(&schema).unwrap_or(Value::Null);
                    state.modal_fields.insert("graphql.schema".into(), value.to_string());
                }
                Err(error) => {
                    state
                        .modal_fields
                        .insert("graphql.error".into(), crate::redact::redact_free_text(&error));
                }
            }
        }
        "graphql-clear" => {
            state.modal_fields.remove("graphql.schema");
            state.modal_fields.remove("graphql.error");
            state.modal_fields.remove("graphql.introspecting");
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::SideView;

    fn base() -> WorkspaceSnapshot { WorkspaceSnapshot::default() }

    #[test]
    fn codegen_variables_keep_secret_values_unsubstituted() {
        let mut state = base();
        state.snapshot = json!({
            "activeEnvironmentId": "env1",
            "environments": [{ "id": "env1", "variables": [
                { "key": "apiToken", "value": "super-secret-token", "enabled": true, "secret": true },
                { "key": "publicUrl", "value": "https://pub.test", "enabled": true, "secret": false }
            ]}],
            "globals": [{ "key": "globalSecret", "value": "global-secret-val", "secret": true }],
            "collections": []
        });
        let vars = codegen_variables(&state);
        assert!(!vars.contains_key("apiToken"));
        assert!(!vars.contains_key("globalSecret"));
        assert_eq!(vars.get("publicUrl").map(String::as_str), Some("https://pub.test"));
    }

    #[test]
    fn settings_proxy_draft_validates_socks_url_and_allows_clearing() {
        let mut state = base();
        state.snapshot = json!({ "settings": { "proxyUrl": "http://global.test:8080" } });
        init_settings_draft(&mut state);
        state.modal_fields.insert("settingDraft.proxyUrl".into(), "socks5h://127.0.0.1:1080".into());
        assert!(commit_settings_draft(&mut state).is_ok());
        assert_eq!(state.snapshot["settings"]["proxyUrl"], "socks5h://127.0.0.1:1080");
        state.modal_fields.insert("settingDraft.proxyUrl".into(), "ftp://bad".into());
        assert!(commit_settings_draft(&mut state).is_err());
        let merged = request_settings(&json!({ "proxyUrl": "  " }), &state.snapshot["settings"]);
        assert!(merged.get("proxyUrl").is_none());
    }

    #[test]
    fn oauth_device_flow_and_callback_states_update_draft_and_surface_errors() {
        let mut state = base();
        state.draft = json!({
            "method": "GET", "protocol": "http",
            "auth": {
                "type": "oauth2", "grant": "deviceCode", "clientId": "cid",
                "tokenUrl": "https://idp.test/token",
                "deviceAuthorizationEndpoint": "https://idp.test/device"
            }
        });
        state = smol::block_on(apply(1, state, Intent::OAuth2Op(json!({ "op": "device-start" }))));
        assert_eq!(state.modal_fields.get("oauth.deviceStatus").map(String::as_str), Some("正在请求设备授权码…"));
        state = smol::block_on(apply(2, state, Intent::OAuthBackgroundResult {
            op: "device".into(),
            result: Ok(json!({ "accessToken": "dev-at", "refreshToken": "dev-rt", "tokenType": "Bearer", "expiresAt": 9999999999999_i64 })),
        }));
        assert_eq!(state.draft["auth"]["accessToken"], "dev-at");
        assert_eq!(state.draft["auth"]["refreshToken"], "dev-rt");
        assert!(!state.modal_fields.contains_key("oauth.deviceStatus"));

        // Error result surfaces message without overwriting existing token.
        state = smol::block_on(apply(3, state, Intent::OAuthBackgroundResult {
            op: "device".into(),
            result: Err("OAuth2 设备授权已被用户拒绝（access_denied）".into()),
        }));
        assert_eq!(state.draft["auth"]["accessToken"], "dev-at");
        assert!(state.modal_fields.get("oauth.error").is_some_and(|v| v.contains("拒绝")));

        // Exchange accepts pasted full callback URL and validates state.
        state.draft["auth"]["grant"] = json!("authorizationCode");
        state.draft["auth"]["state"] = json!("expected-st");
        state.draft["auth"]["code"] = json!("http://127.0.0.1/cb?code=abc&state=wrong");
        state = smol::block_on(apply(4, state, Intent::OAuth2Op(json!({ "op": "exchange" }))));
        assert!(state.modal_fields.get("oauth.error").is_some_and(|v| v.contains("state")));

        state.draft["auth"]["code"] = json!("https://app.example/cb#access_token=frag-tok&token_type=Bearer&state=expected-st");
        state = smol::block_on(apply(5, state, Intent::OAuth2Op(json!({ "op": "exchange" }))));
        assert_eq!(state.draft["auth"]["accessToken"], "frag-tok");
    }

    #[test]
    fn custom_http_method_modal_validates_and_applies_token() {
        let mut state = base();
        state.draft = json!({ "method": "GET", "protocol": "http" });
        state = smol::block_on(apply(1, state, Intent::OpenModal("custom-method".into())));
        assert_eq!(state.modal_fields.get("customMethod.value").map(String::as_str), Some("GET"));
        state = smol::block_on(apply(2, state, Intent::ApplyCustomMethod("propfind".into())));
        assert_eq!(state.draft["method"], "PROPFIND");
        assert!(state.modal.is_empty());

        state = smol::block_on(apply(3, state, Intent::OpenModal("custom-method".into())));
        state = smol::block_on(apply(4, state, Intent::ApplyCustomMethod("BAD METHOD".into())));
        assert_eq!(state.draft["method"], "PROPFIND");
        assert_eq!(state.modal, "custom-method");
        assert!(state.modal_fields.get("method.error").is_some_and(|v| !v.is_empty()));
    }

    #[test]
    fn workspace_queue_serializes_intents_with_monotonic_generation() {
        let ws = Workspace::start();
        ws.dispatch(Intent::NewRequest);
        ws.dispatch(Intent::SelectRequest("req-1".into()));
        ws.dispatch(Intent::SetDraftField("url".into(), "https://example.test".into()));
        let mut last = ws.snapshot();
        for _ in 0..2000 {
            if last.generation >= 3 { break; }
            std::thread::sleep(std::time::Duration::from_millis(1));
            last = ws.snapshot();
        }
        assert_eq!(last.generation, 3);
        assert_eq!(last.draft["url"], "https://example.test");
        assert_eq!(last.active_tab.as_deref(), Some("req-1"));
        assert_eq!(last.tabs.len(), 2);
    }

    #[test]
    fn set_draft_path_updates_nested_body_and_rows() {
        let mut state = base();
        state = smol::block_on(apply(1, state, Intent::SetDraftField("body.type".into(), "json".into())));
        state = smol::block_on(apply(2, state, Intent::SetDraftField("__add_row".into(), "headers".into())));
        assert_eq!(state.draft["body"]["type"], "json");
        assert_eq!(state.draft["headers"].as_array().map(Vec::len), Some(1));
        assert_eq!(state.draft["headers"][0]["enabled"], true);
    }

    #[test]
    fn legacy_add_row_never_reuses_an_existing_id() {
        let mut state = base();
        state.draft["headers"] = json!([
            { "id": "row-1", "key": "Authorization", "value": "Bearer test", "enabled": true }
        ]);
        state = smol::block_on(apply(1, state, Intent::SetDraftField("__add_row".into(), "headers".into())));
        let rows = state.draft["headers"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        let ids: std::collections::HashSet<_> = rows
            .iter()
            .filter_map(|row| row["id"].as_str())
            .collect();
        assert_eq!(ids.len(), rows.len());
        assert_eq!(rows[0]["id"], "row-1");
    }

    #[test]
    fn close_active_tab_falls_back_to_last_tab() {
        let mut state = smol::block_on(apply(1, base(), Intent::NewRequest));
        let id = state.active_tab.clone().unwrap();
        state = smol::block_on(apply(2, state, Intent::CloseTab(id)));
        assert!(state.tabs.is_empty());
        assert_eq!(state.active_tab, None);
    }

    #[test]
    fn view_and_modal_intents_refresh_published_snapshot() {
        let state = smol::block_on(apply(1, base(), Intent::SetView(SideView::Cases)));
        assert_eq!(state.view, "cases");
        let state = smol::block_on(apply(2, state, Intent::OpenModal("settings".into())));
        assert_eq!(state.modal, "settings");
        let state = smol::block_on(apply(3, state, Intent::CloseModal));
        assert!(state.modal.is_empty());
        let state = smol::block_on(apply(4, state, Intent::ToggleConsole));
        assert!(state.show_console);
        let state = smol::block_on(apply(5, state, Intent::ToggleSplitLayout));
        assert!(state.stacked);
        assert_eq!(state.generation, 5);
        let state = smol::block_on(apply(6, state, Intent::ConsoleFilter("error".into())));
        assert_eq!(state.console_filter, "error");
        let mut state = smol::block_on(apply(7, state, Intent::ConsoleAutoscroll(false)));
        assert!(!state.console_autoscroll);
        state.logs.push("协议操作失败: ws-connect".into());
        state.log_times.push(now_ms());
        state.log_sources.push("ws".into());
        let state = smol::block_on(apply(8, state, Intent::ClearConsole));
        assert!(state.logs.is_empty());
        assert!(state.log_times.is_empty());
        assert!(state.log_sources.is_empty());
        assert!(state.toast.is_some());
    }

    #[test]
    fn console_entries_keep_aligned_source_time_and_redaction() {
        let mut state = base();
        state = smol::block_on(apply(1, state, Intent::ClearConsole));
        log_response(&mut state, "GET", "https://api.test/x?token=abc123&page=2", &json!({ "status": 200, "timeMs": 5, "size": 12 }));
        push_console_log(&mut state, "warn", "ws", "Bearer sk-secretvalue");
        assert_eq!(state.logs.len(), 2);
        assert_eq!(state.log_times.len(), 2);
        assert_eq!(state.log_sources, vec!["http", "ws"]);
        assert!(state.log_times.iter().all(|&t| t > 1_000_000_000_000));
        assert!(state.logs[0].starts_with("← 200 GET https://api.test/x?token=<redacted>&page=2"));
        assert!(state.logs[0].contains("5ms · 12B"));
        assert!(!state.logs[1].contains("sk-secretvalue"));
        assert!(state.logs[1].contains("<redacted>") || state.logs[1].contains("Bearer"));
    }

    #[test]
    /// Real HTTP round-trip through the serial worker on the shared managed
    /// runtime: proves reqwest's IO/time drivers are driven (regression for
    /// the undriven-runtime freeze) and that heavy sends re-enter the queue
    /// via `WorkerDone`.
    fn send_completes_on_managed_runtime_loopback() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        std::thread::spawn(move || {
            listener
                .set_nonblocking(false)
                .ok();
            for stream in listener.incoming().take(3) {
                let Ok(mut stream) = stream else { break };
                let mut buf = [0u8; 8192];
                let _ = stream.read(&mut buf);
                let body = "{\"ok\":true}";
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        let workspace = Workspace::start();
        let receiver = workspace.subscribe();
        let url = format!("http://{addr}/health");
        workspace.dispatch(Intent::SetUrl(url.clone()));
        workspace.dispatch(Intent::SendCurrent);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut settled = None;
        while std::time::Instant::now() < deadline {
            let Ok(snap) = receiver.recv_timeout(std::time::Duration::from_millis(250)) else {
                continue;
            };
            if let Some(response) = &snap.response
                && response.get("url").and_then(Value::as_str) == Some(url.as_str())
                && response.get("status").and_then(Value::as_u64).is_some_and(|status| status > 0)
            {
                settled = Some(snap);
                break;
            }
        }
        let snap = settled.expect("loopback send must complete on the managed runtime");
        let response = snap.response.clone().expect("response");
        assert_eq!(response["status"], 200);
        assert_eq!(response["body"], "{\"ok\":true}");
        assert!(!snap.is_sending, "WorkerDone must clear is_sending");
    }

    #[test]
    fn worker_publishes_git_busy_before_offloaded_sync_and_recovers_after_failure() {
        let workspace = Workspace::start();
        let receiver = workspace.subscribe();
        workspace.dispatch(Intent::SyncOp(json!({ "op": "sync", "pull": false })));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut saw_busy = false;
        let mut settled = None;
        while std::time::Instant::now() < deadline {
            let Ok(snap) = receiver.recv_timeout(std::time::Duration::from_millis(250)) else {
                continue;
            };
            if snap.git_busy {
                saw_busy = true;
            }
            if saw_busy && !snap.git_busy && snap.error.is_some() {
                settled = Some(snap);
                break;
            }
        }
        assert!(saw_busy, "git_busy=true snapshot must be published before the blocking sync");
        let settled = settled.expect("failed sync must clear git_busy and publish an error");
        assert!(!settled.git_busy);
        assert!(
            settled.error.as_deref().is_some_and(|text| text.contains("尚未成功加载")),
            "unexpected error: {:?}",
            settled.error
        );
    }

    #[test]
    fn sync_worker_done_clears_busy_and_drops_stale_dir_result() {
        let mut origin = base();
        origin.loaded = true;
        origin.sync_mode = "git".into();
        origin.git_dir = "/repo".into();
        let mut result = origin.clone();
        result.git_notice = Some("Git 同步完成".into());
        result.git_last_sync_at = 123;
        result.git_baseline = Some(json!({ "dir": "/repo", "at": 123 }));
        let mut live = origin.clone();
        live.git_busy = true;
        live.response = Some(json!({ "status": 200 }));
        merge_sync_worker_result(&mut live, &origin, &result);
        assert!(!live.git_busy);
        assert_eq!(live.git_notice.as_deref(), Some("Git 同步完成"));
        assert_eq!(live.git_last_sync_at, 123);
        assert_eq!(live.git_baseline, result.git_baseline);
        assert_eq!(live.response, Some(json!({ "status": 200 })));

        let mut switched = origin.clone();
        switched.git_busy = true;
        switched.git_dir = "/other".into();
        merge_sync_worker_result(&mut switched, &origin, &result);
        assert!(!switched.git_busy);
        assert_eq!(switched.git_dir, "/other");
        assert_eq!(switched.git_last_sync_at, 0);
        assert!(switched.git_notice.is_none());
        assert!(switched.git_baseline.is_none());
    }

    /// Three-way merge adopts the heavy task's changes unless the live state
    /// diverged from the base (user edit wins on conflict).
    #[test]
    fn worker_done_merge_keeps_concurrent_user_edits() {
        let mut origin = base();
        origin.snapshot = json!({ "collections": [{ "id": "c1", "name": "旧", "items": [] }], "environments": [], "settings": {} });
        // User renames the collection while a send is in flight.
        let mut current = origin.clone();
        current.snapshot["collections"][0]["name"] = json!("用户改名");
        // The heavy task (started from origin) also changed that key and
        // produced a response.
        let mut result = origin.clone();
        result.snapshot["collections"][0]["name"] = json!("任务改名");
        result.response = Some(json!({ "status": 200, "ok": true }));
        result.is_sending = false;
        merge_worker_result(&mut current, &origin, &result);
        assert_eq!(current.snapshot["collections"][0]["name"], "用户改名", "user edit must win");
        assert_eq!(current.response.as_ref().unwrap()["status"], 200, "task result must land");
        assert!(!current.is_sending);
        // Task-only changes are adopted when the user did not touch the key.
        let mut current2 = origin.clone();
        let mut result2 = origin.clone();
        result2.snapshot["cases"] = json!([{ "id": "k1", "lastRun": { "ok": true } }]);
        merge_worker_result(&mut current2, &origin, &result2);
        assert_eq!(current2.snapshot["cases"][0]["lastRun"]["ok"], true);
        assert_eq!(current2.snapshot["collections"][0]["name"], "旧");
    }
}

#[cfg(test)]
mod phase3_tests {
    use super::*;
    use crate::state::Intent;

    fn base() -> WorkspaceSnapshot { WorkspaceSnapshot::default() }

    #[test]
    fn row_and_body_editing_updates_draft() {
        let mut state = base();
        state = smol::block_on(apply(1, state, Intent::AddRowWithValues("headers".into(), "X-Token".into(), "abc".into())));
        assert_eq!(state.draft["headers"].as_array().map(Vec::len), Some(1));
        let id = state.draft["headers"][0]["id"].as_str().unwrap().to_string();
        state = smol::block_on(apply(2, state, Intent::SetRowField("headers".into(), id.clone(), "value".into(), "xyz".into())));
        assert_eq!(state.draft["headers"][0]["value"], "xyz");
        state = smol::block_on(apply(3, state, Intent::ToggleRowEnabled("headers".into(), id.clone(), "false".into())));
        assert_eq!(state.draft["headers"][0]["enabled"], false);
        state = smol::block_on(apply(4, state, Intent::DeleteRow("headers".into(), id)));
        assert_eq!(state.draft["headers"].as_array().map(Vec::len), Some(0));
        state = smol::block_on(apply(5, state, Intent::SetBodyContent("{\"a\":1}".into())));
        assert_eq!(state.draft["body"]["type"], "raw");
        assert_eq!(state.draft["body"]["content"], "{\"a\":1}");
    }

    #[test]
    fn editing_the_kv_placeholder_row_promotes_it_in_place() {
        let mut state = base();
        assert_eq!(placeholder_row_id(&[]), "__add_row__0");
        // First edit on the placeholder promotes it with the same id.
        state = smol::block_on(apply(1, state, Intent::SetRowField("query".into(), "__add_row__0".into(), "key".into(), "page".into())));
        let rows = state.draft["query"].as_array().cloned().unwrap_or_default();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "__add_row__0");
        assert_eq!(rows[0]["key"], "page");
        assert_eq!(rows[0]["enabled"], true);
        assert_eq!(placeholder_row_id(&rows), "__add_row__1");
        // Further edits on the promoted row update it instead of adding rows.
        state = smol::block_on(apply(2, state, Intent::SetRowField("query".into(), "__add_row__0".into(), "value".into(), "2".into())));
        let rows = state.draft["query"].as_array().cloned().unwrap_or_default();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["value"], "2");
        // The rotated placeholder promotes to a second row.
        state = smol::block_on(apply(3, state, Intent::SetRowField("query".into(), "__add_row__1".into(), "key".into(), "size".into())));
        let rows = state.draft["query"].as_array().cloned().unwrap_or_default();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1]["id"], "__add_row__1");
        assert_eq!(rows[1]["key"], "size");
        assert_eq!(placeholder_row_id(&rows), "__add_row__2");
        // Toggling the placeholder off also promotes it (Web applyRowEdit).
        state = smol::block_on(apply(4, state, Intent::ToggleRowEnabled("headers".into(), "__add_row__0".into(), "false".into())));
        let headers = state.draft["headers"].as_array().cloned().unwrap_or_default();
        assert_eq!(headers.len(), 1);
        assert_eq!(headers[0]["id"], "__add_row__0");
        assert_eq!(headers[0]["enabled"], false);
    }

    #[test]
    fn import_curl_and_settings_update_workspace() {
        let mut state = base();
        state = smol::block_on(apply(1, state, Intent::ImportText("curl".into(),
            "curl -X POST -H 'Content-Type: application/json' -d '{\"ok\":true}' https://example.test/api".into())));
        assert!(state.modal.is_empty());
        assert_eq!(state.snapshot["imports"][0]["method"], "POST");
        assert_eq!(state.snapshot["imports"][0]["headers"][0]["key"], "Content-Type");
        state = smol::block_on(apply(2, state, Intent::UpdateSettings("timeoutSecs".into(), "5".into())));
        assert_eq!(state.snapshot["settings"]["timeoutSecs"], 35);
        state = smol::block_on(apply(3, state, Intent::UpdateSettings("verifyTls".into(), "false".into())));
        assert_eq!(state.snapshot["settings"]["verifyTls"], false);
    }

    #[test]
    fn body_items_assertions_and_env_variables_round_trip() {
        let mut state = base();
        state = smol::block_on(apply(1, state, Intent::SetDraftField("body.type".into(), "formData".into())));
        state = smol::block_on(apply(2, state, Intent::AddRow("body".into(), "formData".into())));
        assert_eq!(state.draft["body"]["items"].as_array().map(Vec::len), Some(1));
        let body_id = state.draft["body"]["items"][0]["id"].as_str().unwrap().to_string();
        state = smol::block_on(apply(3, state, Intent::SetRowField("body".into(), body_id.clone(), "key".into(), "file".into())));
        assert_eq!(state.draft["body"]["items"][0]["key"], "file");
        state = smol::block_on(apply(4, state, Intent::DeleteBodyItem(body_id)));
        assert_eq!(state.draft["body"]["items"].as_array().map(Vec::len), Some(0));
        state = smol::block_on(apply(5, state, Intent::AddRow("assertions".into(), "row".into())));
        assert_eq!(state.draft["assertions"].as_array().map(Vec::len), Some(1));
        let assertion_id = state.draft["assertions"][0]["id"].as_str().unwrap().to_string();
        state = smol::block_on(apply(6, state, Intent::SetRowField("assertions".into(), assertion_id.clone(), "expression".into(), "status == 200".into())));
        assert_eq!(state.draft["assertions"][0]["expression"], "status == 200");
        state = smol::block_on(apply(7, state, Intent::DeleteRow("assertions".into(), assertion_id)));
        assert_eq!(state.draft["assertions"].as_array().map(Vec::len), Some(0));
        state = smol::block_on(apply(8, state, Intent::AddEnvVariable("BASE_URL".into(), "https://example.test".into())));
        assert_eq!(state.snapshot["environments"][0]["variables"][0]["key"], "BASE_URL");
        state = smol::block_on(apply(9, state, Intent::DeleteEnvVariable("BASE_URL".into())));
        assert_eq!(state.snapshot["environments"][0]["variables"].as_array().map(Vec::len), Some(0));
    }

    #[test]
    fn modal_intents_and_trash_restore_work() {
        let mut state = base();
        state.snapshot["trash"] = json!([{ "id": "t1", "name": "Old", "payload": { "kind": "request", "request": { "id": "r-old", "name": "Old" } } }]);
        state = smol::block_on(apply(1, state, Intent::OpenModal("trash".into())));
        assert_eq!(state.modal, "trash");
        state = smol::block_on(apply(2, state, Intent::RestoreTrash("t1".into())));
        assert_eq!(state.snapshot["trash"].as_array().map(Vec::len), Some(0));
        state = smol::block_on(apply(3, state, Intent::ToggleProtocolDock));
        assert_eq!(state.modal_fields.get("protocolOpen").map(String::as_str), Some("1"));
    }
}

#[cfg(test)]
mod p0_tests {
    use super::*;
    use crate::state::Intent;

    fn base() -> WorkspaceSnapshot { WorkspaceSnapshot::default() }

    #[test]
    fn per_tab_drafts_survive_switching_and_mark_dirty() {
        let mut state = base();
        state.snapshot = json!({
            "collections": [{ "id": "c1", "name": "集合", "items": [
                { "id": "r1", "name": "第一", "method": "GET", "url": "https://example.test/a" },
                { "id": "r2", "name": "第二", "method": "POST", "url": "https://example.test/b" }
            ]}],
            "environments": [], "settings": {}
        });
        state = smol::block_on(apply(1, state, Intent::SelectRequest("r1".into())));
        state = smol::block_on(apply(2, state, Intent::SetUrl("https://example.test/edited".into())));
        assert!(state.tabs[0].dirty);
        state = smol::block_on(apply(3, state, Intent::SelectRequest("r2".into())));
        assert_eq!(state.draft["url"], "https://example.test/b");
        assert_eq!(state.draft["name"], "第二");
        assert_eq!(state.draft["method"], "POST");
        state = smol::block_on(apply(4, state, Intent::SelectRequest("r1".into())));
        assert_eq!(state.draft["url"], "https://example.test/edited");
        assert!(state.tab_drafts.contains_key("r1"));
        assert_eq!(state.tab_drafts["r2"]["url"], "https://example.test/b");
    }

    #[test]
    fn new_tab_names_are_unique_and_frozen_tab_rejects_edits() {
        let mut state = base();
        state = smol::block_on(apply(1, state, Intent::NewRequest));
        let first = state.draft["name"].as_str().unwrap().to_string();
        state = smol::block_on(apply(2, state, Intent::NewRequest));
        let second = state.draft["name"].as_str().unwrap().to_string();
        assert_ne!(first, second);
        let active = state.active_tab.clone().unwrap();
        if let Some(tab) = state.tabs.iter_mut().find(|tab| tab.id == active) {
            tab.frozen = true;
        }
        state = smol::block_on(apply(3, state, Intent::SetUrl("https://example.test/blocked".into())));
        assert_eq!(state.draft["url"], "");
        assert!(state.error.is_some());
    }

    #[test]
    fn bulk_query_parse_and_paste_rows() {
        let state = smol::block_on(apply(1, base(), Intent::BulkQueryPaste("a=1&b=hello+world&c=%E4%B8%AD".into())));
        let rows = state.draft["query"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1]["value"], "hello world");
        assert_eq!(rows[2]["value"], "中");
    }

    #[test]
    fn bulk_query_handles_malformed_unicode_percent_escapes() {
        let state = smol::block_on(apply(
            1,
            base(),
            Intent::BulkQueryPaste("a=%aé&b=%ZZ&c=100%25&d=你好%".into()),
        ));
        let rows = state.draft["query"].as_array().unwrap();
        assert_eq!(rows[0]["value"], "%aé");
        assert_eq!(rows[1]["value"], "%ZZ");
        assert_eq!(rows[2]["value"], "100%");
        assert_eq!(rows[3]["value"], "你好%");
    }

    #[test]
    fn bulk_query_keeps_templates_intact_and_drops_url_fragments() {
        let state = smol::block_on(apply(
            1,
            base(),
            Intent::BulkQueryPaste(
                "https://example.test/search?filter={{a?b}}&page=2#结果".into(),
            ),
        ));
        let rows = state.draft["query"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["key"], "filter");
        assert_eq!(rows[0]["value"], "{{a?b}}");
        assert_eq!(rows[1]["key"], "page");
        assert_eq!(rows[1]["value"], "2");
    }

    #[test]
    fn repeated_bulk_query_paste_keeps_row_ids_unique() {
        let mut state = base();
        for generation in 1..=100 {
            state = smol::block_on(apply(
                generation,
                state,
                Intent::BulkQueryPaste(format!("key{generation}=value{generation}")),
            ));
        }
        let rows = state.draft["query"].as_array().unwrap();
        assert_eq!(rows.len(), 100);
        let ids: std::collections::HashSet<_> = rows
            .iter()
            .filter_map(|row| row["id"].as_str())
            .collect();
        assert_eq!(ids.len(), rows.len());
    }

    #[test]
    fn collection_crud_and_trash_restore_round_trip() {
        let mut state = base();
        state.snapshot = json!({
            "version": 1,
            "collections": [{ "id": "col-1", "name": "集合", "items": [{
                "id": "req-1", "name": "旧名", "method": "GET", "url": "https://example.test/old"
            }]}],
            "environments": [], "settings": {}, "trash": []
        });
        let col_id = "col-1".to_string();
        state = smol::block_on(apply(1, state, Intent::SelectRequest("req-1".into())));
        state = smol::block_on(apply(2, state, Intent::SetUrl("https://example.test/new".into())));
        state = smol::block_on(apply(3, state, Intent::CloseTabForce("req-1".into())));
        assert!(state.tab_drafts.is_empty());
        state = smol::block_on(apply(4, state, Intent::CollectionOp(json!({ "op": "delete-collection", "id": col_id }))));
        assert_eq!(state.snapshot["collections"].as_array().map(Vec::len), Some(0));
        assert_eq!(state.snapshot["trash"].as_array().map(Vec::len), Some(1));
        let trash_id = state.snapshot["trash"][0]["id"].as_str().unwrap().to_string();
        state = smol::block_on(apply(5, state, Intent::TrashOp(json!({ "op": "restore", "id": trash_id }))));
        assert_eq!(state.snapshot["collections"].as_array().map(Vec::len), Some(1));
        assert_eq!(state.snapshot["collections"][0]["items"][0]["name"], "旧名");
    }

    #[test]
    fn request_delete_removes_cases_tabs_and_pushes_trash() {
        let mut state = base();
        state.snapshot = json!({
            "version": 1,
            "collections": [{ "id": "c1", "name": "主集合", "items": [
                { "id": "r1", "name": "第一", "method": "GET", "url": "https://example.test/a", "folder": "auth" },
                { "id": "r2", "name": "第二", "method": "POST", "url": "https://example.test/b" }
            ]}],
            "cases": [
                { "id": "case-1", "name": "用例一", "requestId": "r1" },
                { "id": "case-2", "name": "用例二", "requestId": "r2" }
            ],
            "environments": [], "settings": {}, "trash": []
        });
        state = smol::block_on(apply(1, state, Intent::SelectRequest("r1".into())));
        state = smol::block_on(apply(2, state, Intent::SelectRequest("r2".into())));
        state = smol::block_on(apply(3, state, Intent::CollectionOp(json!({ "op": "delete-request", "id": "r1" }))));
        let items = state.snapshot["collections"][0]["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["id"], "r2");
        let cases = state.snapshot["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 1);
        assert_eq!(cases[0]["id"], "case-2");
        let trash = state.snapshot["trash"].as_array().unwrap();
        assert_eq!(trash.len(), 1);
        assert_eq!(trash[0]["payload"]["collectionId"], "c1");
        assert_eq!(trash[0]["payload"]["collectionName"], "主集合");
        assert_eq!(trash[0]["payload"]["request"]["id"], "r1");
        assert!(!state.tabs.iter().any(|tab| tab.id == "r1"));
        assert!(!state.tab_drafts.contains_key("r1"));

        // Deleting the active request falls back to an empty workspace cleanly.
        state = smol::block_on(apply(4, state, Intent::CollectionOp(json!({ "op": "delete-request", "id": "r2" }))));
        assert_eq!(state.active_tab, None);
        assert!(state.tabs.is_empty());
        assert_eq!(state.response, None);
    }

    #[test]
    fn request_duplicate_appends_copy_with_suffix_and_updated_at() {
        let mut state = base();
        state.snapshot = json!({
            "version": 1,
            "collections": [{ "id": "c1", "name": "集合", "items": [
                { "id": "r1", "name": "登录", "method": "POST", "url": "https://example.test/login",
                  "folder": "auth", "updatedAt": 1 }
            ]}],
            "environments": [], "settings": {}
        });
        state = smol::block_on(apply(4, state, Intent::CollectionOp(json!({ "op": "duplicate-request", "id": "r1" }))));
        let items = state.snapshot["collections"][0]["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[1]["id"], "req-4");
        assert_eq!(items[1]["name"], "登录 副本");
        assert_eq!(items[1]["folder"], "auth");
        assert_eq!(items[1]["url"], "https://example.test/login");
        assert!(items[1]["updatedAt"].as_u64().unwrap() > 1);
        assert_eq!(items[0]["updatedAt"], 1);
    }

    #[test]
    fn request_move_folder_syncs_draft_reorders_and_reveals_destination() {
        let mut state = base();
        state.snapshot = json!({
            "version": 1,
            "collections": [{ "id": "c1", "name": "集合", "folders": ["auth", "users"], "items": [
                { "id": "r1", "name": "接口一", "method": "GET", "url": "https://example.test/1", "folder": "auth" },
                { "id": "r2", "name": "接口二", "method": "GET", "url": "https://example.test/2", "folder": "users" },
                { "id": "r3", "name": "接口三", "method": "GET", "url": "https://example.test/3" }
            ]}],
            "environments": [], "settings": {}
        });
        state = smol::block_on(apply(1, state, Intent::SelectRequest("r1".into())));
        state = smol::block_on(apply(2, state, Intent::CollectionOp(json!({
            "op": "move-request-folder", "collectionId": "c1", "requestId": "r1", "folder": "users"
        }))));
        let items = state.snapshot["collections"][0]["items"].as_array().unwrap();
        let ids: Vec<&str> = items.iter().map(|item| item["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["r2", "r1", "r3"], "moved request lands at the end of the destination folder group");
        assert_eq!(items[1]["folder"], "users");
        assert_eq!(state.draft["folder"], "users");
        assert_eq!(state.tab_drafts["r1"]["folder"], "users");
        assert_eq!(state.modal_fields.get("folder.collapsed.c1:users").map(String::as_str), Some("0"));

        state = smol::block_on(apply(3, state, Intent::CollectionOp(json!({
            "op": "move-request-folder", "collectionId": "c1", "requestId": "r1", "folder": ""
        }))));
        let items = state.snapshot["collections"][0]["items"].as_array().unwrap();
        assert!(items.iter().find(|item| item["id"] == "r1").unwrap().get("folder").is_none());
        assert!(state.draft.get("folder").is_none());
    }

    #[test]
    fn draft_edits_write_back_and_new_requests_persist() {
        let mut state = base();
        state.snapshot = json!({
            "version": 1,
            "collections": [{ "id": "c1", "name": "集合", "items": [
                { "id": "r1", "name": "旧名", "method": "GET", "url": "https://example.test/old" }
            ]}],
            "environments": [], "settings": {}
        });
        state = smol::block_on(apply(1, state, Intent::SelectRequest("r1".into())));
        let before = state.snapshot.clone();
        state = smol::block_on(apply(2, state, Intent::SetUrl("https://example.test/new".into())));
        assert_ne!(state.snapshot, before, "draft edit must mark the snapshot dirty for autosave");
        assert_eq!(state.snapshot["collections"][0]["items"][0]["url"], "https://example.test/new");
        state = smol::block_on(apply(3, state, Intent::SetDraftName("新名".into())));
        assert_eq!(state.snapshot["collections"][0]["items"][0]["name"], "新名");
        // One revision captured the last persisted content before the edit began.
        let revisions = state.snapshot["revisions"]["r1"].as_array().cloned().unwrap_or_default();
        assert_eq!(revisions.len(), 1);
        assert_eq!(revisions[0]["snapshot"]["url"], "https://example.test/old");
        // New request is inserted into the collection immediately and edits persist.
        state = smol::block_on(apply(4, state, Intent::NewRequest));
        let new_id = state.draft["id"].as_str().unwrap().to_string();
        assert!(!new_id.is_empty());
        let before_new = state.snapshot.clone();
        state = smol::block_on(apply(5, state, Intent::SetUrl("https://example.test/fresh".into())));
        assert_ne!(state.snapshot, before_new);
        let items = state.snapshot["collections"][0]["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[1]["id"], new_id);
        assert_eq!(items[1]["url"], "https://example.test/fresh");
        // Saved snapshot passes the storage validator (version + arrays present).
        assert_eq!(state.snapshot["version"], 1);
        assert!(state.snapshot["history"].is_array());
    }

    #[test]
    fn default_and_repaired_snapshots_satisfy_storage_shape() {
        let state = base();
        assert_eq!(state.snapshot["version"], 1);
        assert!(state.snapshot["history"].is_array());
        let mut snapshot = json!({ "collections": [] });
        ensure_arrays(&mut snapshot);
        assert_eq!(snapshot["version"], 1);
        assert!(snapshot["history"].is_array());
        assert!(snapshot["revisions"].is_object());
        // Legacy flat revision arrays migrate to the keyed map shape.
        let mut legacy = json!({ "revisions": [
            { "id": "rev1", "requestId": "r1", "at": 1, "snapshot": {} }
        ] });
        ensure_arrays(&mut legacy);
        assert_eq!(legacy["revisions"]["r1"][0]["id"], "rev1");
    }

    #[test]
    fn revision_restore_compare_and_delete_use_keyed_map() {
        let mut state = base();
        state.snapshot = json!({
            "version": 1,
            "collections": [{ "id": "c1", "name": "集合", "items": [
                { "id": "r1", "name": "旧名", "method": "GET", "url": "https://example.test/old" }
            ]}],
            "environments": [], "settings": {}
        });
        state = smol::block_on(apply(1, state, Intent::SelectRequest("r1".into())));
        state = smol::block_on(apply(2, state, Intent::SetUrl("https://example.test/new".into())));
        let rev_id = state.snapshot["revisions"]["r1"][0]["id"].as_str().unwrap().to_string();
        state = smol::block_on(apply(3, state, Intent::RevisionOp(json!({ "op": "compare", "id": rev_id }))));
        assert_eq!(state.modal, "revision-diff");
        assert_eq!(state.revision_diff.as_ref().unwrap()["current"]["url"], "https://example.test/new");
        state = smol::block_on(apply(4, state, Intent::RevisionOp(json!({ "op": "restore", "id": rev_id }))));
        assert_eq!(state.snapshot["collections"][0]["items"][0]["url"], "https://example.test/old");
        assert_eq!(state.draft["url"], "https://example.test/old");
        state = smol::block_on(apply(5, state, Intent::RevisionOp(json!({ "op": "delete", "id": rev_id }))));
        assert_eq!(state.snapshot["revisions"]["r1"].as_array().map(Vec::len), Some(0));
    }

    #[test]
    fn save_request_updates_collection_and_records_revision() {
        let mut state = base();
        state.snapshot = json!({
            "collections": [{ "id": "c1", "name": "集合", "items": [
                { "id": "r1", "name": "旧名", "method": "GET", "url": "https://example.test/old" }
            ]}],
            "environments": [], "settings": {}
        });
        state = smol::block_on(apply(1, state, Intent::SelectRequest("r1".into())));
        state = smol::block_on(apply(2, state, Intent::SetDraftName("新名".into())));
        state = smol::block_on(apply(3, state, Intent::SetUrl("https://example.test/new".into())));
        state = smol::block_on(apply(4, state, Intent::SaveRequest));
        assert_eq!(state.snapshot["collections"][0]["items"][0]["name"], "新名");
        assert_eq!(state.snapshot["collections"][0]["items"][0]["url"], "https://example.test/new");
        assert_eq!(state.snapshot["revisions"]["r1"].as_array().map(Vec::len), Some(1));
        assert_eq!(state.snapshot["revisions"]["r1"][0]["snapshot"]["name"], "旧名");
        assert!(!state.tabs[0].dirty);
    }

    #[test]
    fn assertion_evaluator_checks_status_body_and_jsonpath() {
        let draft = json!({ "assertions": [
            { "id": "a1", "expression": "status == 200", "enabled": true },
            { "id": "a2", "expression": "status >= 201", "enabled": true },
            { "id": "a3", "expression": "body contains \"ok\"", "enabled": true },
            { "id": "a4", "expression": "jsonpath $.data.id == 7", "enabled": true }
        ]});
        let tests = run_assertions(&draft, 200, 12, "{\"ok\":true,\"data\":{\"id\":7}}", None);
        assert_eq!(tests.len(), 4);
        assert_eq!(tests[0]["ok"], true);
        assert_eq!(tests[1]["ok"], false);
        assert_eq!(tests[2]["ok"], true);
        assert_eq!(tests[3]["ok"], true);
    }

    #[test]
    fn infer_schema_describes_nested_document() {
        let schema = infer_schema(&json!({ "id": 1, "name": "x", "tags": ["a"], "meta": { "ok": true } }));
        assert_eq!(schema["type"], "object");
        assert_eq!(schema["properties"]["id"]["type"], "integer");
        assert_eq!(schema["properties"]["tags"]["items"]["type"], "string");
        assert_eq!(schema["properties"]["meta"]["properties"]["ok"]["type"], "boolean");
    }

    #[test]
    fn workflow_1_2_3_send_editable_body_fields_and_cancel_intent() {
        let mut state = base();
        state = smol::block_on(apply(1, state, Intent::SetDraftField("body.type".into(), "formUrlEncoded".into())));
        state = smol::block_on(apply(2, state, Intent::AddRow("body".into(), "formUrlEncoded".into())));
        let row_id = state.draft["body"]["items"][0]["id"].as_str().unwrap().to_string();
        state = smol::block_on(apply(3, state, Intent::SetRowField("body".into(), row_id.clone(), "key".into(), "k".into())));
        state = smol::block_on(apply(4, state, Intent::SetRowField("body".into(), row_id, "value".into(), "v".into())));
        assert_eq!(state.draft["body"]["items"][0]["value"], "v");
        state = smol::block_on(apply(5, state, Intent::SetBodyContent("{\"x\":1}".into())));
        assert_eq!(state.draft["body"]["type"], "formUrlEncoded");
        assert_eq!(state.draft["body"]["content"], "{\"x\":1}");
        let new_state = smol::block_on(apply(6, state, Intent::CancelSend("".into())));
        assert!(!new_state.is_sending);
    }

    #[test]
    fn templates_insert_real_content_and_env_ops_manage_secrets() {
        let mut state = base();
        state = smol::block_on(apply(1, state, Intent::ApplyTemplate("assertion".into())));
        assert_eq!(state.draft["assertions"][0]["expression"], "status == 200");
        state = smol::block_on(apply(2, state, Intent::EnvOp(json!({ "op": "create", "name": "测试环境" }))));
        assert_eq!(state.snapshot["environments"][0]["name"], "测试环境");
        state = smol::block_on(apply(3, state, Intent::EnvOp(json!({ "op": "add-var", "key": "token", "value": "secret", "secret": true }))));
        let row = &state.snapshot["environments"][0]["variables"][0];
        assert_eq!(row["secret"], true);
        assert_eq!(row["enabled"], true);
        assert!(row["id"].as_str().is_some_and(|id| !id.is_empty()));
        state = smol::block_on(apply(4, state, Intent::EnvOp(json!({ "op": "toggle-secret", "key": "token" }))));
        assert_eq!(state.snapshot["environments"][0]["variables"][0]["secret"], false);
    }

    #[test]
    fn env_var_delete_scopes_to_active_environment_only() {
        let mut state = base();
        state.snapshot = json!({
            "collections": [],
            "environments": [
                { "id": "e1", "name": "one", "variables": [{ "id": "v1", "key": "K", "value": "a", "enabled": true, "secret": false }] },
                { "id": "e2", "name": "two", "variables": [{ "id": "v2", "key": "K", "value": "b", "enabled": true, "secret": false }] },
            ],
            "activeEnvironmentId": "e2",
            "settings": {}
        });
        state = smol::block_on(apply(1, state, Intent::EnvOp(json!({ "op": "delete-var", "key": "K" }))));
        assert_eq!(state.snapshot["environments"][0]["variables"].as_array().unwrap().len(), 1);
        assert_eq!(state.snapshot["environments"][1]["variables"].as_array().unwrap().len(), 0);
        state = smol::block_on(apply(2, state, Intent::EnvOp(json!({ "op": "add-var", "envId": "e1", "key": "K", "value": "a2" }))));
        state = smol::block_on(apply(3, state, Intent::DeleteEnvVariable("K".into())));
        assert_eq!(state.snapshot["environments"][0]["variables"].as_array().unwrap().len(), 1);
        assert_eq!(state.snapshot["environments"][1]["variables"].as_array().unwrap().len(), 0);
        state = smol::block_on(apply(4, state, Intent::ChangeEnvironment("e1".into())));
        state = smol::block_on(apply(5, state, Intent::DeleteEnvVariable("K".into())));
        assert_eq!(state.snapshot["environments"][0]["variables"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn export_snapshot_redacts_secrets_and_logs_redact_url_tokens() {
        let mut state = base();
        state.snapshot = json!({
            "collections": [{ "id": "c1", "name": "c", "items": [{
                "id": "r1", "name": "r", "method": "GET", "url": "https://api.test/x",
                "auth": { "type": "bearer", "token": "live-token-value" },
                "headers": [{ "id": "h1", "key": "Authorization", "value": "Bearer abcdefghijklmnop", "enabled": true }]
            }] }],
            "environments": [{ "id": "e1", "name": "env", "variables": [
                { "id": "v1", "key": "SECRET_TOKEN", "value": "s3cr3t", "enabled": true, "secret": true },
                { "id": "v2", "key": "BASE_URL", "value": "https://api.test", "enabled": true, "secret": false }
            ] }],
            "mcp": { "headers": { "Authorization": "Bearer abcdefghijklmnop" } },
            "settings": {}
        });
        state = smol::block_on(apply(1, state, Intent::ExportSnapshot));
        let exported: Value = serde_json::from_str(&state.export_text).expect("export json");
        assert_eq!(exported["environments"][0]["variables"][0]["value"], "");
        assert_eq!(exported["environments"][0]["variables"][1]["value"], "https://api.test");
        assert_eq!(exported["collections"][0]["items"][0]["auth"]["token"], "");
        assert_eq!(exported["collections"][0]["items"][0]["headers"][0]["value"], "");
        assert_eq!(exported["mcp"]["headers"]["Authorization"], "");
        // local snapshot untouched
        assert_eq!(state.snapshot["environments"][0]["variables"][0]["value"], "s3cr3t");
        log_response(&mut state, "GET", "https://api.test/x?token=abc123&page=2", &json!({ "status": 200, "timeMs": 5 }));
        let last = state.logs.last().expect("log line");
        assert!(last.contains("token=<redacted>"), "{last}");
        assert!(last.contains("page=2"), "{last}");
        assert!(!last.contains("abc123"), "{last}");
    }

    #[test]
    fn add_row_with_values_supports_assertions_body_and_headers() {
        let mut state = base();
        state = smol::block_on(apply(1, state, Intent::AddRowWithValues("assertions".into(), "".into(), "status == 201".into())));
        state = smol::block_on(apply(2, state, Intent::AddRowWithValues("headers".into(), "Accept".into(), "application/json".into())));
        state = smol::block_on(apply(3, state, Intent::AddRowWithValues("body".into(), "field".into(), "value".into())));
        assert_eq!(state.draft["assertions"][0]["expression"], "status == 201");
        assert_eq!(state.draft["headers"][0]["key"], "Accept");
        assert_eq!(state.draft["body"]["items"][0]["key"], "field");
    }

    #[test]
    fn collection_collapse_modal_and_auth_prefill_round_trip() {
        let mut state = base();
        state.snapshot = json!({
            "collections": [{ "id": "c1", "name": "集合", "auth": { "type": "bearer", "token": "t" }, "items": [] }],
            "environments": [], "settings": {}
        });
        state.modal = "collection-auth".into();
        state.modal_fields.insert("collection.auth.type".into(), "bearer".into());
        state.modal_fields.insert("collection.auth.token".into(), "t".into());
        state = smol::block_on(apply(1, state, Intent::CollectionOp(json!({ "op": "toggle-expand", "id": "c1" }))));
        assert_eq!(state.modal_fields.get("collection.collapsed.c1").map(String::as_str), Some("1"));
        state = smol::block_on(apply(2, state, Intent::CollectionOp(json!({ "op": "toggle-expand", "id": "c1" }))));
        assert_eq!(state.modal_fields.get("collection.collapsed.c1").map(String::as_str), Some("0"));
    }

    #[test]
    fn sidebar_drop_reorders_collections_moves_requests_and_reorders_within_collection() {
        let mut state = base();
        state.snapshot = json!({
            "collections": [
                { "id": "c1", "name": "一", "items": [
                    { "id": "r1", "name": "A", "method": "GET" }, { "id": "r2", "name": "B", "method": "GET" }
                ]},
                { "id": "c2", "name": "二", "items": [] }
            ],
            "environments": [], "settings": {}
        });
        state.dragging = Some("col:c2".into());
        state = smol::block_on(apply(1, state, Intent::DropOn("col:c1".into())));
        assert_eq!(state.snapshot["collections"][0]["id"], "c2");
        state.dragging = Some("req:r2".into());
        state = smol::block_on(apply(2, state, Intent::DropOn("req:r1".into())));
        assert_eq!(state.snapshot["collections"][1]["items"][0]["id"], "r2");
        state.dragging = Some("req:r2".into());
        state = smol::block_on(apply(3, state, Intent::DropOn("col:c2".into())));
        assert_eq!(state.snapshot["collections"][0]["items"].as_array().map(Vec::len), Some(1));
        assert_eq!(state.snapshot["collections"][0]["items"][0]["id"], "r2");
    }

    #[test]
    fn request_drop_onto_missing_collection_preserves_the_request() {
        let mut state = base();
        state.snapshot = json!({
            "collections": [
                { "id": "c1", "name": "一", "items": [
                    { "id": "r1", "name": "A", "method": "GET" }
                ]}
            ],
            "environments": [],
            "settings": {}
        });
        state = smol::block_on(apply(1, state, Intent::BeginDrag("req:r1".into())));
        state = smol::block_on(apply(2, state, Intent::DropOn("col:missing".into())));
        let items = state.snapshot["collections"][0]["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["id"], "r1");
        assert!(state.dragging.is_none());
    }

    #[test]
    fn nested_folder_rename_preserves_parent_path_and_rejects_blank_leaf() {
        let mut state = base();
        state.snapshot = json!({
            "collections": [{
                "id": "c1",
                "name": "集合",
                "folders": ["a", "a/b", "a/b/c"],
                "items": [
                    { "id": "r1", "name": "A", "method": "GET", "folder": "a/b" },
                    { "id": "r2", "name": "B", "method": "GET", "folder": "a/b/c" }
                ]
            }],
            "environments": [],
            "settings": {}
        });
        state = smol::block_on(apply(1, state, Intent::CollectionOp(json!({
            "op": "rename-folder", "collectionId": "c1", "from": "a/b", "to": "a/renamed"
        }))));
        let folders = state.snapshot["collections"][0]["folders"].as_array().unwrap();
        assert_eq!(folders, &vec![json!("a"), json!("a/renamed"), json!("a/renamed/c")]);
        assert_eq!(state.snapshot["collections"][0]["items"][0]["folder"], "a/renamed");
        assert_eq!(state.snapshot["collections"][0]["items"][1]["folder"], "a/renamed/c");

        state = smol::block_on(apply(2, state, Intent::CollectionOp(json!({
            "op": "rename-folder", "collectionId": "c1", "from": "a/renamed", "to": "a/"
        }))));
        assert_eq!(state.snapshot["collections"][0]["folders"][1], "a/renamed");
        assert_eq!(state.snapshot["collections"][0]["items"][0]["folder"], "a/renamed");
    }

    #[test]
    fn moving_request_to_corrupted_collection_preserves_it() {
        let mut state = base();
        state.snapshot = json!({
            "collections": [
                { "id": "c1", "name": "源", "items": [
                    { "id": "r1", "name": "A", "method": "GET" }
                ]},
                { "id": "c2", "name": "损坏", "items": "not-an-array" }
            ],
            "environments": [],
            "settings": {}
        });
        state = smol::block_on(apply(1, state, Intent::CollectionOp(json!({
            "op": "move-request", "requestId": "r1", "collectionId": "c2"
        }))));
        let source_items = state.snapshot["collections"][0]["items"].as_array().unwrap();
        assert_eq!(source_items.len(), 1);
        assert_eq!(source_items[0]["id"], "r1");
    }

    #[test]
    fn trash_is_bounded_to_web_and_storage_limit_with_unique_ids() {
        let mut state = base();
        state.snapshot["trash"] = json!([]);
        for index in 0..205 {
            push_trash(&mut state, json!({
                "kind": "request",
                "request": { "id": format!("r{index}"), "name": format!("请求 {index}") }
            }));
        }
        let trash = state.snapshot["trash"].as_array().unwrap();
        assert_eq!(trash.len(), 200);
        assert_eq!(trash[0]["name"], "请求 5");
        assert_eq!(trash[199]["name"], "请求 204");
        let ids: std::collections::HashSet<_> = trash
            .iter()
            .filter_map(|entry| entry["id"].as_str())
            .collect();
        assert_eq!(ids.len(), trash.len());
    }

    #[test]
    fn model_and_doc_partial_updates_preserve_other_fields() {
        let mut state = base();
        state = smol::block_on(apply(1, state, Intent::ModelOp(json!({
            "op": "create", "name": "用户", "description": "原始", "schemaText": "{}"
        }))));
        let model_id = state.snapshot["dataModels"][0]["id"].as_str().unwrap().to_string();
        state = smol::block_on(apply(2, state, Intent::ModelOp(json!({
            "op": "update", "id": model_id, "description": "更新后"
        }))));
        assert_eq!(state.snapshot["dataModels"][0]["name"], "用户");
        assert_eq!(state.snapshot["dataModels"][0]["schemaText"], "{}");
        assert_eq!(state.snapshot["dataModels"][0]["description"], "更新后");
        state = smol::block_on(apply(3, state, Intent::DocOp(json!({
            "op": "create", "title": "指南", "group": "入门", "body": "# 正文"
        }))));
        let doc_id = state.snapshot["docPages"][0]["id"].as_str().unwrap().to_string();
        state = smol::block_on(apply(4, state, Intent::DocOp(json!({
            "op": "update", "id": doc_id, "body": "新正文"
        }))));
        assert_eq!(state.snapshot["docPages"][0]["title"], "指南");
        assert_eq!(state.snapshot["docPages"][0]["group"], "入门");
        assert_eq!(state.snapshot["docPages"][0]["body"], "新正文");
    }

    #[test]
    fn scenario_db_step_accepts_ui_payload_and_health_template_uses_env_var() {
        let mut state = base();
        state.snapshot["scenarios"] = json!([{ "id": "s1", "name": "场景", "steps": [], "extracts": [] }]);
        state = smol::block_on(apply(1, state, Intent::ScenarioOp(json!({
            "op": "add-step", "scenarioId": "s1", "kind": "db",
            "dbUrl": "sqlite::memory:", "dbSql": "select 1"
        }))));
        let step = &state.snapshot["scenarios"][0]["steps"][0];
        assert_eq!(step["source"]["db"]["url"], "sqlite::memory:");
        assert_eq!(step["source"]["db"]["sql"], "select 1");
        state = smol::block_on(apply(2, state, Intent::ApplyTemplate("health".into())));
        assert_eq!(state.draft["method"], "GET");
        assert_eq!(state.draft["url"], "{{baseUrl}}/health");
    }

    #[test]
    fn settings_keep_invalid_numeric_text_and_select_request_closes_modal() {
        let mut state = base();
        state = smol::block_on(apply(1, state, Intent::UpdateSettings("set:maxResponseBytes".into(), "".into())));
        assert_eq!(state.snapshot["settings"]["maxResponseBytes"], "");
        state = smol::block_on(apply(2, state, Intent::UpdateSettings("set:maxResponseBytes".into(), "4096".into())));
        assert_eq!(state.snapshot["settings"]["maxResponseBytes"], 4096);
        state.modal = "request-actions".into();
        state.snapshot["collections"] = json!([{ "id": "c1", "name": "集合", "items": [
            { "id": "r1", "name": "请求", "method": "GET", "url": "https://example.test" }
        ]}]);
        state = smol::block_on(apply(3, state, Intent::SelectRequest("r1".into())));
        assert_eq!(state.modal, "");
        assert_eq!(state.view, "apis");
    }

    #[test]
    fn unlock_tab_intent_clears_frozen_flag() {
        let mut state = base();
        state = smol::block_on(apply(1, state, Intent::NewRequest));
        let id = state.active_tab.clone().unwrap();
        state.tabs[0].frozen = true;
        state = smol::block_on(apply(2, state, Intent::UnlockTab(id)));
        assert!(!state.tabs[0].frozen);
    }

    #[test]
    fn history_replay_restores_request_from_engine_detail() {
        let mut state = base();
        let detail = json!({
            "id": "run-1", "name": "已存请求", "request": { "name": "历史请求", "method": "POST", "url": "https://example.test/x" }
        });
        state.history_detail = Some(detail);
        state.modal_fields.insert("historyId".into(), "run-1".into());
        // Replay path is driven by engine in production; verify draft building
        // and tab creation stay consistent for the same shape.
        let request = state.history_detail.as_ref().unwrap()["request"].clone();
        let draft = draft_from_request(&request);
        assert_eq!(draft["method"], "POST");
        assert_eq!(draft["url"], "https://example.test/x");
    }

    #[test]
    fn settings_timeout_bounds_and_typed_draft_fields_keep_strings() {
        let mut state = base();
        state = smol::block_on(apply(1, state, Intent::UpdateSettings("set:timeoutSecs".into(), "9999".into())));
        assert_eq!(state.snapshot["settings"]["timeoutSecs"], 300);
        state = smol::block_on(apply(2, state, Intent::UpdateSettings("set:timeoutSecs".into(), "0".into())));
        assert_eq!(state.snapshot["settings"]["timeoutSecs"], 1);
        state = smol::block_on(apply(3, state, Intent::UpdateSettings("set:timeoutSecs".into(), "not-a-number".into())));
        assert_eq!(state.snapshot["settings"]["timeoutSecs"], 1);
        assert!(state.error.as_deref().is_some_and(|error| error.contains("超时时间")));
        state = smol::block_on(apply(4, state, Intent::UpdateSettings("timeoutSecs".into(), "999999999999999999999".into())));
        assert_eq!(state.snapshot["settings"]["timeoutSecs"], 1);

        state = smol::block_on(apply(5, state, Intent::SetDraftField("auth.token".into(), "true".into())));
        assert_eq!(state.draft["auth"]["token"], "true");
        state = smol::block_on(apply(6, state, Intent::SetDraftField("preScript".into(), "false".into())));
        assert_eq!(state.draft["preScript"], "false");
        state = smol::block_on(apply(7, state, Intent::SetDraftField("mqtt.port".into(), "1884".into())));
        assert_eq!(state.draft["mqtt"]["port"], 1884);
        state = smol::block_on(apply(8, state, Intent::SetDraftField("soap.wsSecurity".into(), "true".into())));
        assert_eq!(state.draft["soap"]["wsSecurity"], true);
        state = smol::block_on(apply(9, state, Intent::SetDraftField("mqtt.retain".into(), "false".into())));
        assert_eq!(state.draft["mqtt"]["retain"], false);
    }

    #[test]
    fn language_update_persists_settings_and_flips_state() {
        let mut state = base();
        assert_eq!(state.lang, "zh");
        state = smol::block_on(apply(1, state, Intent::UpdateSettings("lang".into(), "en".into())));
        assert_eq!(state.lang, "en");
        assert_eq!(state.snapshot["settings"]["language"], "en");
        state = smol::block_on(apply(2, state, Intent::UpdateSettings("lang".into(), "zh".into())));
        assert_eq!(state.lang, "zh");
        assert_eq!(state.snapshot["settings"]["language"], "zh");
        state = smol::block_on(apply(3, state, Intent::UpdateSettings("lang".into(), "fr".into())));
        assert_eq!(state.lang, "zh");
        assert_eq!(state.snapshot["settings"]["language"], "zh");
    }

    #[test]
    fn request_settings_merge_and_env_variables_skip_disabled_rows() {
        let settings = json!({
            "timeoutSecs": 30, "followRedirects": true, "verifyTls": true,
            "manageCookies": true, "proxyUrl": "http://global.test:8080", "httpVersion": "auto",
        });
        let draft = json!({
            "timeoutSecs": 12, "followRedirects": false, "verifyTls": false,
            "useCookies": false, "proxyUrl": "  http://local.test:9090  ",
        });
        let merged = request_settings(&draft, &settings);
        assert_eq!(merged["timeoutSecs"], 12);
        assert_eq!(merged["followRedirects"], false);
        assert_eq!(merged["verifyTls"], false);
        assert_eq!(merged["manageCookies"], false);
        assert_eq!(merged["proxyUrl"], "http://local.test:9090");

        let mut state = base();
        state.snapshot["environments"] = json!([{
            "id": "env-1", "name": "dev",
            "variables": [
                { "id": "v1", "key": " base ", "value": "https://api.test", "enabled": true },
                { "id": "v2", "key": "off", "value": "x", "enabled": false },
                { "id": "v3", "key": "secret", "value": "s3", "enabled": true, "secret": true },
            ],
        }]);
        state.snapshot["activeEnvironmentId"] = json!("env-1");
        let vars = env_variables(&state);
        assert_eq!(vars.get("base").map(String::as_str), Some("https://api.test"));
        assert_eq!(vars.get("secret").map(String::as_str), Some("s3"));
        assert!(!vars.contains_key("off"));
        let previews: BTreeMap<String, String> = env_variable_previews(&state).into_iter().collect();
        assert_eq!(previews.get("base").map(String::as_str), Some("https://api.test"));
        assert_eq!(previews.get("secret").map(String::as_str), Some(""));
        assert!(!previews.contains_key("off"));
    }

    #[test]
    fn search_and_new_tab_intents_are_real_transitions() {
        let mut state = base();
        state = smol::block_on(apply(1, state, Intent::Search));
        assert_eq!(state.modal, "search");
        state = smol::block_on(apply(2, state, Intent::NewTab));
        assert_eq!(state.tabs.len(), 1);
        let first_name = state.draft["name"].as_str().unwrap_or_default().to_string();
        assert!(!first_name.is_empty());
        state = smol::block_on(apply(3, state, Intent::NewTab));
        assert_eq!(state.tabs.len(), 2);
        let second_name = state.draft["name"].as_str().unwrap_or_default().to_string();
        assert_ne!(first_name, second_name);
        assert_eq!(state.snapshot["collections"][0]["items"].as_array().map(Vec::len), Some(2));
    }

    #[test]
    fn find_request_scans_nested_folders_and_selects_open_draft_tabs() {
        let mut state = base();
        state.snapshot = json!({
            "collections": [{
                "id": "c1", "name": "集合",
                "items": [{
                    "id": "folder-1", "name": "用户", "children": [{
                        "id": "nested-req", "name": "嵌套接口", "method": "POST",
                        "url": "https://nested.example.test", "headers": []
                    }]
                }]
            }],
            "environments": [], "settings": {}
        });
        state = smol::block_on(apply(1, state, Intent::SelectRequest("nested-req".into())));
        assert_eq!(state.draft["url"], "https://nested.example.test");
        assert_eq!(state.draft["method"], "POST");
        assert_eq!(state.active_tab.as_deref(), Some("nested-req"));

        state.tab_drafts.insert("draft-only".into(), json!({
            "id": "draft-only", "name": "未保存草稿", "method": "PUT",
            "url": "https://draft.example.test", "headers": [],
        }));
        state = smol::block_on(apply(2, state, Intent::SelectRequest("draft-only".into())));
        assert_eq!(state.draft["url"], "https://draft.example.test");
        assert_eq!(state.draft["method"], "PUT");
        assert!(state.tabs.iter().any(|tab| tab.id == "draft-only"));
    }

    #[test]
    fn closing_active_tab_loads_neighbour_cached_draft() {
        let mut state = base();
        state.snapshot = json!({
            "collections": [{ "id": "c1", "name": "集合", "items": [
                { "id": "r1", "name": "第一", "method": "GET", "url": "https://example.test/a" },
                { "id": "r2", "name": "第二", "method": "POST", "url": "https://example.test/b" }
            ]}],
            "environments": [], "settings": {}
        });
        state = smol::block_on(apply(1, state, Intent::SelectRequest("r1".into())));
        state = smol::block_on(apply(2, state, Intent::SetUrl("https://example.test/a-edited".into())));
        state = smol::block_on(apply(3, state, Intent::SelectRequest("r2".into())));
        state = smol::block_on(apply(4, state, Intent::SetUrl("https://example.test/b-edited".into())));
        state = smol::block_on(apply(5, state, Intent::SetActiveTab("r1".into())));
        assert_eq!(state.draft["url"], "https://example.test/a-edited");
        state = smol::block_on(apply(6, state, Intent::CloseTabForce("r1".into())));
        assert_eq!(state.active_tab.as_deref(), Some("r2"));
        assert_eq!(state.draft["url"], "https://example.test/b-edited");
        assert_eq!(state.draft["name"], "第二");
    }

    #[test]
    fn cancel_send_aborts_inflight_loopback_request() {
        use std::io::{Read, Write};
        use std::sync::mpsc;
        use std::time::{Duration, Instant};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let (hit_tx, hit_rx) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let _ = hit_tx.send(());
                std::thread::sleep(Duration::from_secs(4));
                let body = "ok";
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(), body
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        let workspace = Workspace::start();
        let receiver = workspace.subscribe();
        let url = format!("http://{addr}/slow");
        workspace.dispatch(Intent::SetUrl(url));
        workspace.dispatch(Intent::SendCurrent);

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_sending = false;
        while Instant::now() < deadline {
            let snapshot = workspace.snapshot();
            if snapshot.is_sending && snapshot.response.is_none() {
                saw_sending = true;
                break;
            }
            let _ = receiver.recv_timeout(Duration::from_millis(50));
        }
        assert!(saw_sending, "is_sending must be published before the send await finishes");
        hit_rx.recv_timeout(Duration::from_secs(5)).expect("request reached loopback server");

        let cancel_at = Instant::now();
        workspace.dispatch(Intent::CancelSend(String::new()));
        let mut settled = None;
        while Instant::now() < cancel_at + Duration::from_secs(3) {
            let snapshot = workspace.snapshot();
            let cancelled = snapshot.response.as_ref()
                .and_then(|response| response.get("cancelled"))
                .and_then(Value::as_bool) == Some(true);
            if cancelled && !snapshot.is_sending {
                settled = Some(snapshot);
                break;
            }
            let _ = receiver.recv_timeout(Duration::from_millis(50));
        }
        let elapsed = cancel_at.elapsed();
        let snapshot = settled.expect("cancelled response must settle before the slow server replies");
        assert!(elapsed < Duration::from_secs(2), "cancel should abort promptly, took {elapsed:?}");
        assert_eq!(snapshot.response.as_ref().unwrap()["errorCode"], "cancelled");
    }

    #[test]
    fn cancel_send_does_not_abort_another_workspaces_request() {
        use std::io::{Read, Write};
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        let start_server = || {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
            let addr = listener.local_addr().expect("addr");
            let (hit_tx, hit_rx) = mpsc::channel::<()>();
            let (release_tx, release_rx) = mpsc::channel::<()>();
            std::thread::spawn(move || {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut buf = [0u8; 4096];
                    let _ = stream.read(&mut buf);
                    let _ = hit_tx.send(());
                    let _ = release_rx.recv_timeout(Duration::from_secs(5));
                    let body = "ok";
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(), body
                    );
                    let _ = stream.write_all(response.as_bytes());
                }
            });
            (addr, hit_rx, release_tx)
        };
        let start_send = |workspace: &Workspace, addr: std::net::SocketAddr| {
            let receiver = workspace.subscribe();
            workspace.dispatch(Intent::SetUrl(format!("http://{addr}/slow")));
            workspace.dispatch(Intent::SendCurrent);
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                let snapshot = workspace.snapshot();
                if snapshot.is_sending && snapshot.response.is_none() {
                    return receiver;
                }
                let _ = receiver.recv_timeout(Duration::from_millis(50));
            }
            panic!("is_sending was not published");
        };

        let (addr_a, hit_rx_a, release_tx_a) = start_server();
        let (addr_b, hit_rx_b, release_tx_b) = start_server();
        let workspace_a = Workspace::start();
        let workspace_b = Workspace::start();
        let receiver_a = start_send(&workspace_a, addr_a);
        let receiver_b = start_send(&workspace_b, addr_b);
        hit_rx_a.recv_timeout(Duration::from_secs(5)).expect("request A reached loopback server");
        hit_rx_b.recv_timeout(Duration::from_secs(5)).expect("request B reached loopback server");

        workspace_a.dispatch(Intent::CancelSend(String::new()));
        let cancel_at = Instant::now();
        let mut cancelled_a = false;
        while Instant::now() < cancel_at + Duration::from_secs(2) {
            let snapshot = workspace_a.snapshot();
            if snapshot.response.as_ref().and_then(|response| response.get("cancelled"))
                .and_then(Value::as_bool) == Some(true) && !snapshot.is_sending
            {
                cancelled_a = true;
                break;
            }
            let _ = receiver_a.recv_timeout(Duration::from_millis(50));
        }
        let _ = release_tx_a.send(());
        assert!(cancelled_a, "workspace A should settle as cancelled");
        assert!(workspace_b.snapshot().is_sending, "workspace B should still be in flight");

        release_tx_b.send(()).expect("release workspace B response");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut completed_b = None;
        while Instant::now() < deadline {
            let snapshot = workspace_b.snapshot();
            if !snapshot.is_sending && snapshot.response.is_some() {
                completed_b = Some(snapshot);
                break;
            }
            let _ = receiver_b.recv_timeout(Duration::from_millis(50));
        }
        let snapshot_b = completed_b.expect("workspace B should complete after workspace A is cancelled");
        assert_eq!(snapshot_b.response.as_ref().unwrap()["status"], 200);
        assert_eq!(snapshot_b.response.as_ref().unwrap()["body"], "ok");
    }
}

#[cfg(test)]
mod visual_p1_tests {
    use super::*;
    use crate::state::{Intent, OpenTab};

    fn base() -> WorkspaceSnapshot { WorkspaceSnapshot::default() }

    fn rename_state() -> WorkspaceSnapshot {
        let mut state = base();
        state.conflict = Some("test-guard: skip autosave".into());
        state.snapshot = json!({
            "version": 1,
            "collections": [{ "id": "c1", "name": "集合", "items": [
                { "id": "r1", "name": "旧名", "method": "GET", "url": "https://example.test/a" }
            ]}],
            "environments": [], "settings": {}
        });
        state.tabs.push(OpenTab {
            id: "r1".into(), kind: "request".into(), name: "旧名".into(),
            method: "GET".into(), dirty: false, frozen: false,
        });
        state.active_tab = Some("r1".into());
        state.draft = json!({ "id": "r1", "name": "旧名", "method": "GET", "url": "https://example.test/a" });
        state
    }

    #[test]
    fn log_and_toast_redact_free_text_credentials() {
        let mut state = base();
        push_log(&mut state, "GET https://api.test/x?token=abc123&page=2 Authorization: Bearer abcdefghijklmnop");
        toast(&mut state, "error", "失败 password=supersecret token=abc123");
        let log = state.logs.last().expect("log written");
        assert!(!log.contains("abc123"), "query token leaked in log: {log}");
        assert!(!log.contains("abcdefghijklmnop"), "bearer token leaked in log: {log}");
        assert!(log.contains("page=2"), "non-secret parameters stay visible: {log}");
        let text = state.toast.as_ref().and_then(|t| t["text"].as_str()).unwrap_or_default();
        assert!(!text.contains("supersecret"), "password leaked in toast: {text}");
        assert!(!text.contains("abc123"), "token leaked in toast: {text}");
    }

    #[test]
    fn tab_double_click_rename_updates_tab_item_and_draft() {
        let mut state = rename_state();
        state = smol::block_on(apply(1, state, Intent::BeginTabRename("r1".into())));
        assert_eq!(state.renaming_tab.as_deref(), Some("r1"));
        assert_eq!(state.modal_fields.get("tab.rename").map(String::as_str), Some("旧名"));
        state = smol::block_on(apply(2, state, Intent::SetTabRename("  新名  ".into())));
        state = smol::block_on(apply(3, state, Intent::CommitTabRename));
        assert!(state.renaming_tab.is_none());
        assert!(!state.modal_fields.contains_key("tab.rename"));
        assert_eq!(state.tabs[0].name, "新名");
        assert_eq!(state.snapshot["collections"][0]["items"][0]["name"], "新名");
        assert_eq!(state.draft["name"], "新名");
    }

    #[test]
    fn tab_rename_blank_is_ignored_and_escape_cancels() {
        let mut state = rename_state();
        state = smol::block_on(apply(1, state, Intent::BeginTabRename("r1".into())));
        state = smol::block_on(apply(2, state, Intent::SetTabRename("   ".into())));
        state = smol::block_on(apply(3, state, Intent::CommitTabRename));
        assert_eq!(state.tabs[0].name, "旧名", "blank rename must not overwrite the name");
        state = smol::block_on(apply(4, state, Intent::BeginTabRename("r1".into())));
        state = smol::block_on(apply(5, state, Intent::SetTabRename("丢弃".into())));
        state = smol::block_on(apply(6, state, Intent::CancelTabRename));
        assert!(state.renaming_tab.is_none());
        assert!(!state.modal_fields.contains_key("tab.rename"));
        assert_eq!(state.tabs[0].name, "旧名");
    }

    #[test]
    fn tab_drag_reorders_and_clears_dragging_state() {
        let mut state = rename_state();
        state.tabs.push(OpenTab {
            id: "r2".into(), kind: "request".into(), name: "第二".into(),
            method: "POST".into(), dirty: false, frozen: true,
        });
        state = smol::block_on(apply(1, state, Intent::BeginTabDrag("r2".into())));
        assert_eq!(state.dragging_tab.as_deref(), Some("r2"));
        state = smol::block_on(apply(2, state, Intent::DropOnTab("r1".into())));
        assert!(state.dragging_tab.is_none());
        assert_eq!(state.tabs.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["r2", "r1"]);
    }

    #[test]
    fn split_ratio_clamps_persists_and_round_trips_geometry() {
        assert_eq!(clamp_split_ratio(0.05), 0.2);
        assert_eq!(clamp_split_ratio(0.95), 0.8);
        assert_eq!(clamp_split_ratio(f32::NAN), 0.52);
        assert_eq!(split_ratio_of(250., 1000.), 0.25);
        assert_eq!(split_ratio_of(10., 0.), 0.52);

        let mut state = base();
        state.conflict = Some("test-guard: skip autosave".into());
        state.snapshot = json!({ "collections": [], "environments": [], "settings": {} });
        state = smol::block_on(apply(1, state, Intent::SetSplitRatio(0.95)));
        assert_eq!(state.split_ratio, 0.8);
        let persisted = state.snapshot["settings"]["splitRatio"].as_f64().unwrap_or_default();
        assert!((persisted - 0.8).abs() < 1e-5, "settings.splitRatio = {persisted}");
        state = smol::block_on(apply(2, state, Intent::SetSplitRatio(f32::NAN)));
        assert_eq!(state.split_ratio, 0.52);
        state = smol::block_on(apply(3, state, Intent::ToggleSplitLayout));
        assert!(state.stacked);
        assert_eq!(state.snapshot["settings"]["splitStacked"], json!(true));
    }

    #[test]
    fn sidebar_width_clamps_persists_and_drives_layout() {
        use crate::ui::{SIDEBAR_DEFAULT_WIDTH, SIDEBAR_MAX_WIDTH, SIDEBAR_MIN_WIDTH, clamp_sidebar_width, sidebar_width};

        assert_eq!(clamp_sidebar_width(100.), SIDEBAR_MIN_WIDTH);
        assert_eq!(clamp_sidebar_width(900.), SIDEBAR_MAX_WIDTH);
        assert_eq!(clamp_sidebar_width(f32::NAN), SIDEBAR_DEFAULT_WIDTH);

        let mut state = base();
        state.conflict = Some("test-guard: skip autosave".into());
        state.snapshot = json!({ "collections": [], "environments": [], "settings": {} });
        assert_eq!(sidebar_width(&state), SIDEBAR_DEFAULT_WIDTH);
        state = smol::block_on(apply(1, state, Intent::SetSidebarWidth(900.)));
        assert_eq!(sidebar_width(&state), SIDEBAR_MAX_WIDTH);
        assert_eq!(state.snapshot["settings"]["sidebarWidth"], json!(SIDEBAR_MAX_WIDTH as f64));
        state = smol::block_on(apply(2, state, Intent::SetSidebarWidth(f32::NAN)));
        assert_eq!(sidebar_width(&state), SIDEBAR_DEFAULT_WIDTH);
    }

    #[test]
    fn external_change_decision_matches_web_rev_baseline_semantics() {
        assert_eq!(decide_external_change(None, "mcp", Some(1), false), ExternalChangeDecision::None);
        assert_eq!(decide_external_change(Some(2), "mcp", None, false), ExternalChangeDecision::None);
        assert_eq!(decide_external_change(Some(1), "mcp", Some(1), false), ExternalChangeDecision::None);
        assert_eq!(decide_external_change(Some(1), "desktop", Some(2), false), ExternalChangeDecision::None);
        assert_eq!(decide_external_change(Some(3), "desktop", Some(2), true), ExternalChangeDecision::AdvanceBaseline);
        assert_eq!(decide_external_change(Some(3), "mcp", Some(2), true), ExternalChangeDecision::Conflict);
        assert_eq!(decide_external_change(Some(3), "cli", Some(2), false), ExternalChangeDecision::Reload);
    }

    #[test]
    fn external_delta_merge_updates_collections_requests_and_simple_domains() {
        let snapshot = json!({
            "version": 1,
            "collections": [
                { "id": "c1", "name": "One", "items": [
                    { "id": "r1", "name": "old", "method": "GET", "url": "https://a.test" },
                    { "id": "r2", "name": "stay", "method": "GET", "url": "https://b.test" }
                ]},
                { "id": "c2", "name": "Two", "items": [] }
            ],
            "cases": [{ "id": "k1", "name": "old case" }],
            "environments": [], "tombstones": []
        });
        let delta = json!({
            "rev": 9, "writer": "mcp", "auxChanged": false,
            "entries": [
                { "domain": "collections", "position": 0, "item": { "id": "c1", "name": "Renamed", "items": [] } },
                { "domain": "requests", "position": 0, "parentId": "c1",
                  "item": { "id": "r3", "name": "new", "method": "POST", "url": "https://c.test" } },
                { "domain": "requests", "position": 1, "parentId": "c1",
                  "item": { "id": "r1", "name": "edited", "method": "PUT", "url": "https://a.test/2" } },
                { "domain": "requests", "position": 0, "parentId": "c2",
                  "item": { "id": "r4", "name": "other", "method": "GET", "url": "https://d.test" } },
                { "domain": "cases", "position": 1, "item": { "id": "k2", "name": "new case" } },
                { "domain": "cases", "deleted": true, "tombstone": { "kind": "case", "id": "k1", "updatedAt": 7 } },
                { "domain": "environments", "deleted": true, "tombstone": { "kind": "environment", "id": "e1", "updatedAt": 8 } }
            ]
        });
        let merged = merge_external_delta(&snapshot, &delta).expect("delta should merge cleanly");
        assert_eq!(merged["collections"][0]["name"], json!("Renamed"));
        let c1_items = merged["collections"][0]["items"].as_array().unwrap();
        assert_eq!(c1_items.len(), 3);
        assert_eq!(c1_items[0]["id"], json!("r3"));
        assert_eq!(c1_items[1]["name"], json!("edited"));
        assert_eq!(c1_items[2]["id"], json!("r2"));
        assert_eq!(merged["collections"][1]["items"][0]["id"], json!("r4"));
        let cases = merged["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 1);
        assert_eq!(cases[0]["id"], json!("k2"));
        let tombstones = merged["tombstones"].as_array().unwrap();
        assert_eq!(tombstones.len(), 2);
        assert!(tombstones.iter().any(|row| row["kind"] == json!("case") && row["id"] == json!("k1")));
        assert!(tombstones.iter().any(|row| row["kind"] == json!("environment") && row["id"] == json!("e1")));
    }

    #[test]
    fn external_delta_merge_rejects_auxiliary_drift_and_malformed_entries() {
        let snapshot = json!({
            "version": 1,
            "collections": [
                { "id": "c1", "name": "One", "items": [
                    { "id": "r1", "name": "old", "method": "GET", "url": "https://a.test" }
                ]},
                { "id": "c2", "name": "Two", "items": [] }
            ],
            "cases": []
        });
        let base = |entry: Value| json!({ "rev": 2, "entries": [entry] });
        assert!(merge_external_delta(&snapshot, &json!({ "reset": true, "entries": [] })).is_none());
        assert!(merge_external_delta(&snapshot, &json!({ "auxChanged": true, "entries": [] })).is_none());
        assert!(merge_external_delta(&snapshot, &base(json!({ "domain": "mystery", "item": { "id": "x" } }))).is_none());
        assert!(merge_external_delta(&snapshot, &base(json!({
            "domain": "collections", "position": 1, "item": { "id": "c1", "name": "Drift", "items": [] }
        }))).is_none());
        assert!(merge_external_delta(&snapshot, &base(json!({
            "domain": "requests", "position": 0, "parentId": "missing",
            "item": { "id": "r2", "name": "orphan" }
        }))).is_none());
        assert!(merge_external_delta(&snapshot, &base(json!({
            "domain": "requests", "parentId": "c1", "item": { "id": "r2", "name": "no position" }
        }))).is_none());
        assert!(merge_external_delta(&snapshot, &base(json!({
            "domain": "requests", "position": 0, "parentId": "c2",
            "item": { "id": "r1", "name": "moved" }
        }))).is_none());
        assert!(merge_external_delta(&snapshot, &base(json!({
            "domain": "cases", "position": 0, "item": { "id": "k1" }
        }))).is_some());
    }

    #[test]
    fn external_reload_helper_preserves_editor_state_and_advances_baseline() {
        let mut state = WorkspaceSnapshot {
            loading: false,
            workspace_rev: Some(2),
            error: Some("old error".into()),
            conflict: Some("old conflict".into()),
            draft: json!({ "id": "r9", "name": "Local draft", "url": "{{host}}/x" }),
            ..WorkspaceSnapshot::default()
        };
        state.tabs.push(OpenTab {
            id: "r9".into(), kind: "request".into(), name: "Local draft".into(),
            method: "GET".into(), dirty: true, frozen: false,
        });
        state.active_tab = Some("r9".into());
        let disk = json!({
            "version": 1,
            "collections": [{ "id": "c1", "name": "External", "items": [] }],
            "environments": [], "settings": {}
        });
        apply_external_reload(&mut state, disk, 7);
        assert_eq!(state.workspace_rev, Some(7));
        assert_eq!(state.snapshot["collections"][0]["name"], json!("External"));
        assert_eq!(state.disk_base, Some(state.snapshot.clone()));
        assert_eq!(state.draft["name"], json!("Local draft"));
        assert_eq!(state.tabs.len(), 1);
        assert_eq!(state.active_tab.as_deref(), Some("r9"));
        assert!(state.conflict.is_none());
        assert!(state.error.is_none());
        assert!(state.snapshot.get("cases").is_some());
    }

    #[test]
    fn external_check_is_noop_without_loaded_baseline() {
        let mut state = WorkspaceSnapshot { loading: false, ..WorkspaceSnapshot::default() };
        check_external_changes(&mut state);
        assert!(state.conflict.is_none());
        assert!(state.workspace_rev.is_none());
    }

    #[test]
    fn external_write_detection_compares_base_disk_and_current() {
        let base = json!({ "a": 1 });
        let disk = json!({ "a": 2 });
        let current = json!({ "a": 3 });
        assert!(!detect_external_write(None, &disk, &current), "no base yet is never external");
        assert!(!detect_external_write(Some(&base), &base, &current), "disk unchanged");
        assert!(!detect_external_write(Some(&base), &current, &current), "disk already matches us");
        assert!(detect_external_write(Some(&base), &disk, &current), "disk moved away from base");
    }

    #[test]
    fn loading_overlay_state_retries_and_dismisses() {
        let mut state = base();
        state.loading = false;
        state.load_error = Some("读取失败".into());
        state = smol::block_on(apply(1, state, Intent::RetryLoadWorkspace));
        assert!(state.loading);
        assert!(state.load_error.is_none());
        state.loading = false;
        state.load_error = Some("boom".into());
        state = smol::block_on(apply(2, state, Intent::DismissLoadError));
        assert!(state.load_error.is_none());
        assert!(!state.loading);
    }

    #[test]
    fn response_and_load_overlay_helpers_expose_expected_visibility() {
        let mut state = base();
        state.loading = false;
        assert!(!crate::ui::modals::load_overlay_visible(&state));
        state.loading = true;
        assert!(crate::ui::modals::load_overlay_visible(&state));
        state.loading = false;
        state.load_error = Some("err".into());
        assert!(crate::ui::modals::load_overlay_visible(&state));

        state.is_sending = true;
        assert!(crate::ui::response::response_loading(&state));
        state.is_sending = false;
        assert!(!crate::ui::response::response_loading(&state));
        assert!(crate::ui::response::response_retry_visible(Some(&json!({ "status": 0 }))));
        assert!(!crate::ui::response::response_retry_visible(Some(&json!({ "status": 200 }))));
        assert!(!crate::ui::response::response_retry_visible(None));
    }

    #[test]
    fn failed_load_ignore_stays_read_only_and_blocks_persistence() {
        let mut state = base();
        state.load_error = Some("读取项目库失败".into());
        state.loaded = false;
        state.workspace_rev = None;
        state = smol::block_on(apply(1, state, Intent::DismissLoadError));
        assert!(state.load_error.is_none());
        assert!(!state.loaded);
        assert!(state.error.as_deref().is_some_and(|text| text.contains("只读")));
        state = smol::block_on(apply(2, state, Intent::SaveSnapshot(Box::new(json!({
            "version": 1, "collections": [], "environments": [], "settings": {}
        })))));
        assert!(!state.loaded);
        assert!(state.workspace_rev.is_none());
        assert!(state.error.as_deref().is_some_and(|text| text.contains("只读")));
        let mut conflict_state = base();
        conflict_state.conflict = Some("guard".into());
        conflict_state = smol::block_on(apply(3, conflict_state, Intent::ResolveConflict("local".into())));
        assert!(!conflict_state.loaded);
        assert!(conflict_state.workspace_rev.is_none());
        assert!(conflict_state.error.as_deref().is_some_and(|text| text.contains("只读")));
    }

    #[test]
    fn external_reload_rebases_heavy_task_edits_per_row() {
        let mut origin = base();
        origin.loaded = true;
        origin.external_epoch = 1;
        origin.snapshot = json!({
            "collections": [{ "id": "c1", "name": "C", "items": [
                { "id": "r1", "name": "a" }, { "id": "r2", "name": "b" }
            ]}],
            "settings": {}
        });
        let mut result = origin.clone();
        result.snapshot["collections"][0]["items"][1]["name"] = json!("task-b");
        result.response = Some(json!({ "status": 200 }));
        let mut current = origin.clone();
        current.external_epoch = 2;
        current.snapshot["collections"][0]["items"][0]["name"] = json!("external-a");
        merge_worker_result(&mut current, &origin, &result);
        assert_eq!(current.snapshot["collections"][0]["items"][0]["name"], json!("external-a"));
        assert_eq!(current.snapshot["collections"][0]["items"][1]["name"], json!("task-b"));
        assert_eq!(current.response, Some(json!({ "status": 200 })));
    }

    #[test]
    fn project_load_failure_resets_old_snapshot_and_sync_state() {
        let mut state = base();
        state.loaded = true;
        state.workspace_rev = Some(9);
        state.disk_base = Some(json!({ "collections": [{ "id": "old" }] }));
        state.snapshot = json!({ "collections": [{ "id": "old" }], "settings": {} });
        state.tabs.push(OpenTab { id: "r1".into(), kind: "request".into(), name: "x".into(), method: "GET".into(), dirty: false, frozen: false });
        reset_after_project_load_failure(&mut state, "读取新项目失败 token=secret-value");
        assert!(!state.loaded);
        assert!(state.workspace_rev.is_none());
        assert!(state.disk_base.is_none());
        assert!(state.tabs.is_empty());
        assert!(state.active_tab.is_none());
        assert!(state.snapshot["collections"].as_array().is_some_and(Vec::is_empty));
        assert!(state.error.as_deref().is_some_and(|text| !text.contains("secret-value")));
        assert!(state.load_error.is_some());
    }

    #[test]
    fn http_version_setting_rejects_non_contract_values() {
        let mut state = base();
        state.snapshot = json!({ "settings": {} });
        update_settings(&mut state, "set:httpVersion", "http1.1");
        assert!(state.error.as_deref().is_some_and(|text| text.contains("HTTP 版本")));
        assert!(state.snapshot["settings"].get("httpVersion").is_none());
        update_settings(&mut state, "set:httpVersion", "http2");
        assert_eq!(state.snapshot["settings"]["httpVersion"], json!("http2"));
        update_settings(&mut state, "set:httpVersion", "http3");
        assert_eq!(state.snapshot["settings"]["httpVersion"], json!("http3"));
        update_settings(&mut state, "set:httpVersion", "auto");
        assert_eq!(state.snapshot["settings"]["httpVersion"], json!("auto"));
    }

    #[test]
    fn git_sync_channel_is_honest_about_cloud_and_requires_directory() {
        let mut state = base();
        state.loaded = true;
        state.snapshot = json!({ "settings": {} });
        apply_sync_op(&mut state, &json!({ "op": "set-mode", "mode": "cloud" }));
        assert!(state.git_error.as_deref().is_some_and(|text| text.contains("云端")));
        apply_sync_op(&mut state, &json!({ "op": "set-mode", "mode": "local" }));
        assert_eq!(state.sync_mode, "local");
        assert_eq!(state.snapshot["settings"]["syncMode"], json!("local"));
        apply_sync_op(&mut state, &json!({ "op": "sync", "pull": false }));
        assert!(state.git_error.as_deref().is_some_and(|text| text.contains("目录")));
        assert!(!state.git_busy);
        let state_value = sync_state_value(&state);
        assert!(state_value.get("baseline").is_some());
        assert!(state_value.get("resolutions").is_some());
    }
}

#[cfg(test)]
mod protocol_p1_tests {
    use super::*;

    #[test]
    fn mock_rule_conditions_headers_validate_and_preserve_on_update() {
        let mut state = WorkspaceSnapshot {
            snapshot: json!({"mockRules": [], "collections": [], "environments": [], "settings": {}}),
            ..Default::default()
        };
        smol::block_on(apply_mock_op(&mut state, &json!({
            "op": "add-rule", "id": "r1", "method": "post", "path": "/users", "status": 201,
            "delayMs": 50, "smart": true, "contentType": "application/json", "body": "{\"id\":1}",
            "description": "创建用户",
            "conditionsText": "query.userId eq 42\nheader X-Test contains hi there\ncookie.session exists",
            "headersText": "X-Mock: yes\nSet-Cookie= sid=1",
        })));
        assert!(state.error.is_none(), "{:?}", state.error);
        let rules = state.snapshot["mockRules"].as_array().cloned().unwrap_or_default();
        assert_eq!(rules.len(), 1);
        let rule = &rules[0];
        assert_eq!(rule["method"], "POST");
        assert_eq!(rule["status"], 201);
        assert_eq!(rule["smart"], true);
        assert_eq!(rule["conditions"].as_array().map(Vec::len), Some(3));
        assert_eq!(rule["conditions"][0]["source"], "query");
        assert_eq!(rule["conditions"][0]["key"], "userId");
        assert_eq!(rule["conditions"][0]["op"], "eq");
        assert_eq!(rule["conditions"][0]["value"], "42");
        assert_eq!(rule["conditions"][1]["source"], "header");
        assert_eq!(rule["conditions"][1]["op"], "contains");
        assert_eq!(rule["conditions"][1]["value"], "hi there");
        assert_eq!(rule["conditions"][2]["source"], "cookie");
        assert_eq!(rule["conditions"][2]["op"], "exists");
        assert_eq!(rule["headers"].as_array().map(Vec::len), Some(2));
        assert_eq!(rule["headers"][0]["key"], "X-Mock");
        assert_eq!(rule["headers"][0]["value"], "yes");
        assert_eq!(rule["headers"][1]["key"], "Set-Cookie");
        assert_eq!(rule["headers"][1]["value"], "sid=1");
        assert_eq!(crate::mock_tools::format_conditions_text(rule).lines().count(), 3);

        smol::block_on(apply_mock_op(&mut state, &json!({
            "op": "update-rule", "id": "r1", "method": "POST", "path": "/users", "status": 202,
            "delayMs": 0, "smart": true, "description": "更新", "contentType": "application/json",
            "body": "{\"ok\":true}",
        })));
        assert!(state.error.is_none(), "{:?}", state.error);
        let updated = &state.snapshot["mockRules"][0];
        assert_eq!(updated["status"], 202);
        assert_eq!(updated["description"], "更新");
        assert_eq!(updated["conditions"].as_array().map(Vec::len), Some(3));
        assert_eq!(updated["headers"].as_array().map(Vec::len), Some(2));

        smol::block_on(apply_mock_op(&mut state, &json!({
            "op": "add-rule", "id": "r2", "method": "GET", "path": "/bad",
            "conditionsText": "bogus.x eq 1",
        })));
        assert!(state.error.as_deref().is_some_and(|error| error.contains("条件")), "{:?}", state.error);
        assert_eq!(state.snapshot["mockRules"].as_array().map(Vec::len), Some(1));

        smol::block_on(apply_mock_op(&mut state, &json!({"op": "add-rule", "id": "r3", "method": "TRACE", "path": "/x"})));
        assert!(state.error.as_deref().is_some_and(|error| error.contains("方法")));
        smol::block_on(apply_mock_op(&mut state, &json!({"op": "add-rule", "id": "r4", "method": "GET", "path": "no-slash"})));
        assert!(state.error.as_deref().is_some_and(|error| error.contains("路径")));
        smol::block_on(apply_mock_op(&mut state, &json!({"op": "add-rule", "id": "r5", "method": "GET", "path": "/", "status": 700})));
        assert!(state.error.as_deref().is_some_and(|error| error.contains("状态码")));
        assert_eq!(state.snapshot["mockRules"].as_array().map(Vec::len), Some(1));

        smol::block_on(apply_mock_op(&mut state, &json!({"op": "delete-rule", "id": "r1"})));
        assert!(state.snapshot["mockRules"].as_array().is_some_and(Vec::is_empty));
    }

    #[test]
    fn mcp_save_conflict_rename_and_catalog_state() {
        let mut state = WorkspaceSnapshot {
            snapshot: json!({}),
            ..Default::default()
        };
        let first = mcp_save_flow(&mut state, &json!({
            "op": "mcp-save", "editing": "", "name": " demo ", "transport": "stdio", "command": " npx ",
            "args": "-y\n@modelcontextprotocol/server-filesystem\n/tmp",
            "env": "A=1\nB=2", "url": "", "headers": "",
        })).expect("save first");
        assert_eq!(first["saved"], true);
        assert_eq!(first["config"]["name"], "demo");
        assert_eq!(first["config"]["command"], "npx");
        assert_eq!(first["config"]["args"], json!(["-y", "@modelcontextprotocol/server-filesystem", "/tmp"]));
        assert_eq!(first["config"]["env"], json!({"A": "1", "B": "2"}));
        assert_eq!(first["config"]["headers"], json!({}));
        assert_eq!(state.modal_fields.get("mcp.name").map(String::as_str), Some("demo"));
        assert_eq!(state.modal_fields.get("mcp.command").map(String::as_str), Some("npx"));
        assert!(!state.modal_fields.contains_key("mcp.editing"));

        let duplicate = mcp_save_flow(&mut state, &json!({
            "op": "mcp-save", "editing": "", "name": "demo", "transport": "http",
            "url": "http://127.0.0.1:9999/mcp", "headers": "Authorization: Bearer abc",
        }));
        assert!(duplicate.expect_err("duplicate must fail").contains("同名"));
        assert_eq!(state.snapshot["mcpServers"].as_array().map(Vec::len), Some(1));

        let renamed = mcp_save_flow(&mut state, &json!({
            "op": "mcp-save", "editing": "demo", "name": "remote", "transport": "http",
            "url": " http://127.0.0.1:9999/mcp ", "headers": "Authorization: Bearer abc\nX-Test=1",
        })).expect("rename");
        assert_eq!(renamed["config"]["name"], "remote");
        assert_eq!(renamed["config"]["url"], "http://127.0.0.1:9999/mcp");
        assert_eq!(renamed["config"]["headers"]["Authorization"], "Bearer abc");
        assert_eq!(renamed["config"]["headers"]["X-Test"], "1");
        let servers = state.snapshot["mcpServers"].as_array().cloned().unwrap_or_default();
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0]["name"], "remote");

        let second = mcp_save_flow(&mut state, &json!({
            "op": "mcp-save", "editing": "", "name": "local", "transport": "stdio",
            "command": "node", "args": "server.js",
        })).expect("second");
        assert_eq!(second["config"]["name"], "local");
        let collision = mcp_save_flow(&mut state, &json!({
            "op": "mcp-save", "editing": "local", "name": "remote", "transport": "stdio", "command": "node",
        }));
        assert!(collision.expect_err("rename collision").contains("同名"));
        assert_eq!(state.snapshot["mcpServers"].as_array().map(Vec::len), Some(2));

        assert!(mcp_save_flow(&mut state, &json!({"name": "x", "transport": "http", "url": "ftp://example.test"})).is_err());
        assert!(mcp_save_flow(&mut state, &json!({"name": "x", "transport": "stdio", "command": "sh"})).is_err());
        assert!(mcp_save_flow(&mut state, &json!({"name": "   ", "transport": "stdio", "command": "node"})).is_err());

        apply_protocol_success(
            &mut state,
            "mcp-connect",
            &json!({"name": "remote"}),
            &json!({"serverInfo": "demo", "tools": [], "resources": [], "prompts": []}),
        );
        assert!(state.mcp_catalog.contains_key("remote"));
        apply_protocol_success(&mut state, "mcp-disconnect", &json!({"name": "remote"}), &json!({"ok": true}));
        assert!(!state.mcp_catalog.contains_key("remote"));
        let deleted = smol::block_on(mcp_delete_flow(&mut state, &json!({"name": "remote"})));
        assert_eq!(deleted.expect("delete")["deleted"], true);
        assert_eq!(state.snapshot["mcpServers"].as_array().map(Vec::len), Some(1));
        assert!(smol::block_on(mcp_delete_flow(&mut state, &json!({"name": ""}))).is_err());
    }

    #[test]
    fn grpc_stream_events_fold_into_timeline_and_session_state() {
        let mut state = WorkspaceSnapshot::default();
        apply_protocol_success(&mut state, "grpc-reflect", &json!({}), &json!({"services": [{"name": "demo.Echo"}]}));
        assert_eq!(state.grpc_schema.as_ref().unwrap()["services"][0]["name"], "demo.Echo");
        apply_protocol_success(&mut state, "grpc-stream-start", &json!({"sessionId": "s1"}), &json!({"sessionId": "s1"}));
        let stream = state.grpc_stream.as_ref().expect("stream");
        assert_eq!(stream["sessionId"], "s1");
        assert_eq!(stream["status"], "starting");

        fold_grpc_event(&mut state, &json!({
            "kind": "open", "sessionId": "s1", "methodPath": "/demo.Echo/Watch",
            "clientStreaming": false, "serverStreaming": true, "atMs": 100,
        }));
        let stream = state.grpc_stream.as_ref().expect("stream");
        assert_eq!(stream["status"], "open");
        assert_eq!(stream["methodPath"], "/demo.Echo/Watch");
        assert_eq!(stream["serverStreaming"], true);
        assert_eq!(stream["openedAtMs"], 100);

        fold_grpc_event(&mut state, &json!({
            "kind": "message", "direction": "in", "json": {"event": "tick"}, "atMs": 110,
        }));
        fold_grpc_event(&mut state, &json!({
            "kind": "message", "direction": "out", "json": {"ack": true}, "atMs": 115,
        }));
        let messages = state.grpc_stream.as_ref().unwrap()["messages"].as_array().cloned().unwrap_or_default();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["direction"], "in");
        assert_eq!(messages[0]["json"]["event"], "tick");
        assert_eq!(messages[0]["atMs"], 110);
        assert_eq!(messages[1]["direction"], "out");

        fold_grpc_event(&mut state, &json!({"kind": "done", "status": 0, "message": "", "atMs": 120}));
        let stream = state.grpc_stream.as_ref().unwrap();
        assert_eq!(stream["status"], "closed");
        assert_eq!(stream["statusCode"], 0);
        assert_eq!(stream["closedAtMs"], 120);
        assert_eq!(stream["messages"].as_array().map(Vec::len), Some(2));

        fold_grpc_event(&mut state, &json!({"kind": "error", "code": "UNAVAILABLE", "message": "gone"}));
        let stream = state.grpc_stream.as_ref().unwrap();
        assert_eq!(stream["status"], "error");
        assert_eq!(stream["code"], "UNAVAILABLE");
        assert_eq!(stream["error"], "gone");

        apply_protocol_success(&mut state, "grpc-stream-start", &json!({"sessionId": "s2"}), &json!({"sessionId": "s2"}));
        apply_protocol_success(&mut state, "grpc-stream-close", &json!({"sessionId": "s2"}), &json!({"ok": true}));
        assert_eq!(state.grpc_stream.as_ref().unwrap()["halfClosed"], true);
        apply_protocol_success(&mut state, "grpc-stream-cancel", &json!({"sessionId": "s2"}), &json!({"ok": true}));
        assert_eq!(state.grpc_stream.as_ref().unwrap()["status"], "closed");
        assert_eq!(state.grpc_stream.as_ref().unwrap()["canceled"], true);

        apply_protocol_failure(&mut state, "grpc-stream-start", &json!({"sessionId": "s3"}), "连接失败");
        let failed = state.grpc_stream.as_ref().unwrap();
        assert_eq!(failed["sessionId"], "s3");
        assert_eq!(failed["status"], "error");
        assert_eq!(failed["error"], "连接失败");
    }
}

#[cfg(test)]
mod scenario_p1_tests {
    use super::*;

    #[test]
    fn scenario_runner_rounds_conditions_repeat_and_chain_reporting() {
        let mut state = WorkspaceSnapshot {
            snapshot: json!({
                "scenarios": [{
                    "id": "s1", "name": "数据驱动场景",
                    "steps": [
                        {"id": "st1", "name": "条件等待", "enabled": true, "source": {"kind": "wait", "ms": 0},
                         "extracts": [], "continueOnFailure": false,
                         "condition": {"varName": "run", "op": "eq", "value": "yes"}},
                        {"id": "st2", "name": "停用步骤", "enabled": false, "source": {"kind": "wait", "ms": 0},
                         "extracts": [], "continueOnFailure": false},
                        {"id": "st3", "name": "条件跳过", "enabled": true, "source": {"kind": "wait", "ms": 0},
                         "extracts": [], "continueOnFailure": false,
                         "condition": {"varName": "missing", "op": "exists", "value": ""}},
                        {"id": "st4", "name": "坏循环", "enabled": true,
                         "source": {"kind": "inline", "request": {"method": "GET", "url": ""}},
                         "extracts": [], "continueOnFailure": false, "repeat": {"over": "missing"}},
                        {"id": "st5", "name": "未执行", "enabled": true, "source": {"kind": "wait", "ms": 0},
                         "extracts": [], "continueOnFailure": false}
                    ],
                    "dataSet": {"columns": ["run"], "rows": [{"run": "yes"}, {"run": "no"}]}
                }],
                "environments": [], "settings": {}
            }),
            ..Default::default()
        };
        let summary = smol::block_on(run_scenario(&mut state, "s1")).expect("scenario summary");
        assert_eq!(summary["total"], 10);
        assert_eq!(summary["passed"], 4);
        assert_eq!(summary["failed"], 2);
        assert_eq!(summary["skipped"], 7);
        assert!(summary["at"].as_u64().is_some());
        let steps = summary["steps"].as_array().cloned().unwrap_or_default();
        assert_eq!(steps.len(), 8, "chain stops leave remaining steps omitted");
        assert_eq!(steps[0]["stepId"], "st1");
        assert_eq!(steps[0]["note"], "第 1/2 轮 · 等待 0ms");
        assert_eq!(steps[0]["ok"], true);
        assert_eq!(steps[1]["skipped"], true);
        assert_eq!(steps[1]["ok"], false);
        assert_eq!(steps[1]["note"], "第 1/2 轮 · 步骤已停用");
        assert_eq!(steps[2]["ok"], true);
        assert!(steps[2]["note"].as_str().is_some_and(|note| note.contains("条件未满足")));
        assert_eq!(steps[3]["failed"], 1);
        assert!(steps[3]["error"].as_str().is_some_and(|error| error.contains("循环遍历失败")));
        assert_eq!(steps[4]["stepId"], "st1");
        assert!(steps[4]["note"].as_str().is_some_and(|note| note.starts_with("第 2/2 轮 · 条件未满足")));
        assert_eq!(steps[4]["skipReason"], "条件未满足：{{run}} eq yes（实际 no），已跳过");
        assert_eq!(summary["steps"][7]["stepId"], "st4");

        let stored = &state.snapshot["scenarios"][0]["lastRun"];
        assert_eq!(stored["failed"], 2);
        assert_eq!(stored["steps"].as_array().map(Vec::len), Some(8));
    }

    #[test]
    fn scenario_ops_roundtrip_repeat_condition_db_dataset_and_move() {
        let mut state = WorkspaceSnapshot {
            snapshot: json!({
                "scenarios": [{"id": "s1", "name": "场景", "steps": [], "lastRun": {"at": 1}}],
                "environments": [], "settings": {}
            }),
            generation: 1,
            ..Default::default()
        };
        apply_scenario_op(&mut state, &json!({
            "op": "add-step", "scenarioId": "s1", "name": "DB 步骤", "kind": "db",
            "dbUrl": "postgres://user@host/db?sslmode=disable", "dbSql": "select * from {{table}}",
            "dbMode": "query", "dbMaxRows": "200",
            "dbExtracts": "userId=id@0\nname=name@1",
            "dbAsserts": "rows eq 2\ncell.name@1 contains alice",
            "repeatCount": "2", "repeatIndexVar": "idx",
            "conditionVar": "run", "conditionOp": "EQ", "conditionValue": "1"
        }));
        assert!(state.error.is_none(), "{:?}", state.error);
        let step = &state.snapshot["scenarios"][0]["steps"][0];
        assert_eq!(step["id"], "step-1");
        assert_eq!(step["source"]["db"]["url"], "postgres://user@host/db?sslmode=disable");
        assert_eq!(step["source"]["db"]["mode"], "query");
        assert_eq!(step["source"]["db"]["maxRows"], 200);
        assert_eq!(step["source"]["db"]["extracts"].as_array().map(Vec::len), Some(2));
        assert_eq!(step["source"]["db"]["extracts"][1]["row"], 1);
        assert_eq!(step["source"]["db"]["asserts"].as_array().map(Vec::len), Some(2));
        assert_eq!(step["source"]["db"]["asserts"][1]["value"], "alice");
        assert_eq!(step["repeat"], json!({"count": 2, "indexVar": "idx"}));
        assert_eq!(step["condition"], json!({"varName": "run", "op": "eq", "value": "1"}));

        apply_scenario_op(&mut state, &json!({
            "op": "update-step", "scenarioId": "s1", "stepId": "step-1", "name": "", "enabled": false,
        }));
        let toggled = &state.snapshot["scenarios"][0]["steps"][0];
        assert_eq!(toggled["enabled"], false);
        assert_eq!(toggled["repeat"]["count"], 2);
        assert_eq!(toggled["condition"]["varName"], "run");
        assert_eq!(toggled["source"]["db"]["maxRows"], 200);

        apply_scenario_op(&mut state, &json!({
            "op": "update-step", "scenarioId": "s1", "stepId": "step-1", "name": "改名 DB", "kind": "db",
            "dbMode": "execute", "dbMaxRows": "50", "dbExtracts": "total=count@0", "dbAsserts": "",
            "repeatCount": "", "repeatOver": "items", "repeatItemVar": "", "repeatIndexVar": "i",
            "conditionVar": "", "conditionOp": "eq", "conditionValue": ""
        }));
        assert!(state.error.is_none(), "{:?}", state.error);
        let updated = &state.snapshot["scenarios"][0]["steps"][0];
        assert_eq!(updated["name"], "改名 DB");
        assert_eq!(updated["source"]["db"]["url"], "postgres://user@host/db?sslmode=disable");
        assert_eq!(updated["source"]["db"]["sql"], "select * from {{table}}");
        assert_eq!(updated["source"]["db"]["mode"], "execute");
        assert_eq!(updated["source"]["db"]["maxRows"], 50);
        assert_eq!(updated["source"]["db"]["extracts"], json!([{"varName": "total", "column": "count", "row": 0}]));
        assert_eq!(updated["source"]["db"]["asserts"], json!([]));
        assert_eq!(updated["repeat"], json!({"over": "items", "itemVar": "item", "indexVar": "i"}));
        assert!(updated.get("condition").is_none());

        state.generation = 2;
        apply_scenario_op(&mut state, &json!({
            "op": "add-step", "scenarioId": "s1", "name": "等待", "kind": "wait", "waitMs": "5"
        }));
        apply_scenario_op(&mut state, &json!({
            "op": "move-step", "scenarioId": "s1", "stepId": "step-1", "direction": "down"
        }));
        let ids = state.snapshot["scenarios"][0]["steps"].as_array()
            .map(|steps| steps.iter().map(|step| step["id"].as_str().unwrap_or_default().to_string()).collect::<Vec<_>>())
            .unwrap_or_default();
        assert_eq!(ids, vec!["step-2", "step-1"]);
        apply_scenario_op(&mut state, &json!({
            "op": "move-step", "scenarioId": "s1", "stepId": "step-2", "direction": "up"
        }));
        assert_eq!(state.snapshot["scenarios"][0]["steps"][0]["id"], "step-2");

        apply_scenario_op(&mut state, &json!({
            "op": "set-dataset", "scenarioId": "s1", "csv": "userId,name\n101,Ada\n102,\"Bob, B\""
        }));
        let data_set = &state.snapshot["scenarios"][0]["dataSet"];
        assert_eq!(data_set["columns"], json!(["userId", "name"]));
        assert_eq!(data_set["rows"][1]["name"], "Bob, B");
        apply_scenario_op(&mut state, &json!({
            "op": "set-dataset", "scenarioId": "s1", "csv": "only-header"
        }));
        assert!(state.error.as_deref().is_some_and(|error| error.contains("数据集")));
        assert_eq!(state.snapshot["scenarios"][0]["dataSet"]["rows"].as_array().map(Vec::len), Some(2));
        state.error = None;
        apply_scenario_op(&mut state, &json!({"op": "clear-dataset", "scenarioId": "s1"}));
        assert!(state.snapshot["scenarios"][0].get("dataSet").is_none());
        apply_scenario_op(&mut state, &json!({"op": "clear-run", "scenarioId": "s1"}));
        assert!(state.snapshot["scenarios"][0].get("lastRun").is_none());

        state.error = None;
        apply_scenario_op(&mut state, &json!({
            "op": "add-step", "scenarioId": "s1", "kind": "db", "dbUrl": "postgres://x/y",
            "dbSql": "select 1", "dbMode": "bogus"
        }));
        assert!(state.error.as_deref().is_some_and(|error| error.contains("模式")));
        assert_eq!(state.snapshot["scenarios"][0]["steps"].as_array().map(Vec::len), Some(2));
    }

    #[test]
    fn suite_run_uses_first_step_error_and_clear_run_removes_report() {
        let mut state = WorkspaceSnapshot {
            snapshot: json!({
                "scenarios": [{
                    "id": "s1", "name": "失败场景",
                    "steps": [
                        {"id": "st1", "name": "坏循环", "enabled": true,
                         "source": {"kind": "inline", "request": {"method": "GET", "url": ""}},
                         "extracts": [], "continueOnFailure": false, "repeat": {"over": "missing"}}
                    ]
                }],
                "cases": [], "suites": [{
                    "id": "suite1", "name": "套件",
                    "items": [{"id": "i1", "kind": "scenario", "refId": "s1"}]
                }],
                "environments": [], "settings": {}
            }),
            ..Default::default()
        };
        smol::block_on(apply_suite_run(&mut state, &json!({"id": "suite1"})));
        let last_run = &state.snapshot["suites"][0]["lastRun"];
        assert_eq!(last_run["failed"], 1);
        assert_eq!(last_run["passed"], 0);
        assert!(last_run["at"].as_u64().is_some());
        let item = &last_run["items"][0];
        assert_eq!(item["ok"], false);
        assert_eq!(item["itemId"], "i1");
        assert!(item["error"].as_str().is_some_and(|error| error.contains("循环遍历失败")));
        apply_suite_op(&mut state, &json!({"op": "clear-run", "id": "suite1"}));
        assert!(state.snapshot["suites"][0].get("lastRun").is_none());
    }

    #[test]
    fn create_folder_registers_path_prefixes_and_settings_opens_on_collab() {
        let mut state = WorkspaceSnapshot::default();
        state.snapshot["collections"] = json!([{ "id": "c-folder", "name": "集合", "items": [] }]);
        state = smol::block_on(apply(1, state, Intent::CollectionOp(json!({
            "op": "create-folder", "collectionId": "c-folder", "name": " 用户 / 管理 "
        }))));
        let folders = |state: &WorkspaceSnapshot| -> Value {
            state.snapshot["collections"].as_array().unwrap().iter()
                .find(|col| col["id"] == "c-folder").unwrap()["folders"].clone()
        };
        assert_eq!(folders(&state), json!(["用户", "用户/管理"]));
        state = smol::block_on(apply(2, state, Intent::CollectionOp(json!({
            "op": "create-folder", "collectionId": "c-folder", "name": "用户"
        }))));
        assert_eq!(folders(&state), json!(["用户", "用户/管理"]));
        state.settings_tab = "ai".into();
        state.modal_fields.insert("settings.search".into(), "x".into());
        state = smol::block_on(apply(3, state, Intent::OpenModal("settings".into())));
        assert_eq!(state.settings_tab, "collab");
        assert!(!state.modal_fields.contains_key("settings.search"));
    }

    #[test]
    fn first_request_is_selected_on_load_like_web_initialize() {
        let mut state = WorkspaceSnapshot::default();
        state.snapshot["collections"] = json!([
            { "id": "c-empty", "name": "空集合", "items": [] },
            { "id": "c1", "name": "集合", "items": [
                { "id": "r1", "name": "未命名请求 1", "method": "POST", "url": "https://api.test/login" },
                { "id": "r2", "name": "未命名请求 2", "method": "GET", "url": "" }
            ]}
        ]);
        assert!(select_first_request(&mut state));
        assert_eq!(state.active_tab.as_deref(), Some("r1"));
        assert_eq!(state.tabs.len(), 1);
        assert_eq!(state.tabs[0].name, "未命名请求 1");
        assert_eq!(state.tabs[0].method, "POST");
        assert_eq!(state.draft["name"], "未命名请求 1");
        assert_eq!(state.draft["url"], "https://api.test/login");
        assert!(!select_first_request(&mut state), "existing tabs are never replaced");
        assert_eq!(state.tabs.len(), 1);
    }

    #[test]
    fn settings_draft_commits_on_done_and_cancel_discards() {
        let mut state = WorkspaceSnapshot::default();
        state.snapshot["settings"] = json!({
            "timeoutSecs": 30, "followRedirects": true, "cloudBaseUrl": "",
            "maxResponseBytes": 10485760,
        });
        state = smol::block_on(apply(1, state, Intent::OpenModal("settings".into())));
        assert_eq!(state.modal_fields.get("settingDraft.timeoutSecs").map(String::as_str), Some("30"));
        assert_eq!(state.modal_fields.get("settingDraft.maxResponseMib").map(String::as_str), Some("10"));
        state = smol::block_on(apply(2, state, Intent::SetModalField("settingDraft.timeoutSecs".into(), "45".into())));
        state = smol::block_on(apply(3, state, Intent::SetModalField("settingDraft.maxResponseMib".into(), "20".into())));
        assert_eq!(state.snapshot["settings"]["timeoutSecs"], json!(30), "draft is not committed while editing");
        state = smol::block_on(apply(4, state, Intent::SettingsOp(json!({ "op": "save-draft" }))));
        assert_eq!(state.snapshot["settings"]["timeoutSecs"], json!(45));
        assert_eq!(state.snapshot["settings"]["maxResponseBytes"], json!(20 * 1024 * 1024));
        assert!(state.modal.is_empty());
        assert!(!state.modal_fields.contains_key("settingDraft.timeoutSecs"));

        state = smol::block_on(apply(5, state, Intent::OpenModal("settings".into())));
        state = smol::block_on(apply(6, state, Intent::SetModalField("settingDraft.timeoutSecs".into(), "99".into())));
        state = smol::block_on(apply(7, state, Intent::CloseModal));
        assert_eq!(state.snapshot["settings"]["timeoutSecs"], json!(45), "cancel must not write draft");
        assert!(!state.modal_fields.contains_key("settingDraft.timeoutSecs"));
    }

    #[test]
    fn settings_draft_rejects_invalid_values_without_partial_commit() {
        let mut state = WorkspaceSnapshot::default();
        state.snapshot["settings"] = json!({
            "timeoutSecs": 30,
            "scriptTimeoutMs": 2000,
            "maxResponseBytes": 10485760,
        });
        state = smol::block_on(apply(1, state, Intent::OpenModal("settings".into())));
        state = smol::block_on(apply(2, state, Intent::SetModalField("settingDraft.timeoutSecs".into(), "45".into())));
        state = smol::block_on(apply(3, state, Intent::SetModalField("settingDraft.scriptTimeoutMs".into(), "not-a-number".into())));
        state = smol::block_on(apply(4, state, Intent::SettingsOp(json!({ "op": "save-draft" }))));
        assert!(state.error.as_deref().is_some_and(|error| error.contains("scriptTimeoutMs")));
        assert_eq!(state.snapshot["settings"]["timeoutSecs"], 30);
        assert_eq!(state.modal, "settings");
        assert!(state.modal_fields.contains_key("settingDraft.timeoutSecs"));

        state = smol::block_on(apply(5, state, Intent::SetModalField("settingDraft.scriptTimeoutMs".into(), "2500".into())));
        state = smol::block_on(apply(6, state, Intent::SetModalField("settingDraft.maxResponseMib".into(), "101".into())));
        state = smol::block_on(apply(7, state, Intent::SettingsOp(json!({ "op": "save-draft" }))));
        assert!(state.error.as_deref().is_some_and(|error| error.contains("maxResponseBytes")));
        assert_eq!(state.snapshot["settings"]["timeoutSecs"], 30);
        assert_eq!(state.snapshot["settings"]["scriptTimeoutMs"], 2000);
        assert_eq!(state.modal, "settings");
    }

    #[test]
    fn settings_draft_only_validates_present_fields_and_rejects_out_of_range_values() {
        let mut partial = WorkspaceSnapshot::default();
        partial.snapshot["settings"] = json!({ "timeoutSecs": 30 });
        partial.modal_fields.insert("settings.draftBaseline".into(), "{}".into());
        partial.modal_fields.insert("settingDraft.timeoutSecs".into(), "45".into());
        partial = smol::block_on(apply(
            1,
            partial,
            Intent::SettingsOp(json!({ "op": "save-draft" })),
        ));
        assert!(partial.error.is_none());
        assert_eq!(partial.snapshot["settings"]["timeoutSecs"], json!(45));

        for (timeout, script_timeout) in [("0", "2000"), ("301", "2000"), ("45", "199"), ("45", "10001")] {
            let mut invalid = WorkspaceSnapshot::default();
            invalid.snapshot["settings"] = json!({
                "timeoutSecs": 30,
                "scriptTimeoutMs": 2000,
            });
            invalid.modal_fields.insert("settings.draftBaseline".into(), "{}".into());
            invalid.modal_fields.insert("settingDraft.timeoutSecs".into(), timeout.into());
            invalid.modal_fields.insert("settingDraft.scriptTimeoutMs".into(), script_timeout.into());
            invalid = smol::block_on(apply(
                2,
                invalid,
                Intent::SettingsOp(json!({ "op": "save-draft" })),
            ));
            assert!(invalid.error.is_some(), "must reject timeout={timeout}, script={script_timeout}");
            assert_eq!(invalid.snapshot["settings"]["timeoutSecs"], json!(30));
            assert_eq!(invalid.snapshot["settings"]["scriptTimeoutMs"], json!(2000));
        }
    }

    #[test]
    fn settings_ops_add_and_delete_snippets_and_db_connections() {
        let mut state = WorkspaceSnapshot::default();
        state.modal_fields.insert("snippet.name".into(), "auth".into());
        state.modal_fields.insert("snippet.code".into(), "return token".into());
        state = smol::block_on(apply(1, state, Intent::SettingsOp(json!({ "op": "snippet-add" }))));
        let snippets = state.snapshot["scriptLibrary"].as_array().unwrap();
        assert_eq!(snippets.len(), 1);
        assert_eq!(snippets[0]["name"], json!("auth"));
        assert!(!state.modal_fields.contains_key("snippet.name"));
        let snippet_id = snippets[0]["id"].as_str().unwrap().to_string();
        state = smol::block_on(apply(2, state, Intent::SettingsOp(json!({ "op": "snippet-delete", "id": snippet_id }))));
        assert!(state.snapshot["scriptLibrary"].as_array().unwrap().is_empty());

        state.modal_fields.insert("db.name".into(), "local".into());
        state.modal_fields.insert("db.url".into(), "postgres://user@127.0.0.1/db".into());
        state = smol::block_on(apply(3, state, Intent::SettingsOp(json!({ "op": "db-add" }))));
        let conns = state.snapshot["dbConnections"].as_array().unwrap();
        assert_eq!(conns.len(), 1);
        assert_eq!(conns[0]["name"], json!("local"));
        let db_id = conns[0]["id"].as_str().unwrap().to_string();
        state = smol::block_on(apply(4, state, Intent::SettingsOp(json!({ "op": "db-delete", "id": db_id }))));
        assert!(state.snapshot["dbConnections"].as_array().unwrap().is_empty());
    }

    #[test]
    fn cloud_login_without_backend_url_is_honest_and_never_fakes_session() {
        let mut state = WorkspaceSnapshot::default();
        state.snapshot["settings"] = json!({ "cloudBaseUrl": "" });
        state.modal_fields.insert("loginName".into(), "alice".into());
        state.modal_fields.insert("loginPassword".into(), "secret".into());
        state = smol::block_on(apply(1, state, Intent::CloudOp(json!({ "op": "login" }))));
        assert!(state.cloud_session.is_none());
        assert!(state.cloud_error.as_deref().is_some_and(|text| !text.is_empty()));
        assert_eq!(state.modal_fields.get("loginPassword").map(String::as_str), Some("secret"));
    }

    #[test]
    fn git_convert_to_server_reports_boundary_without_faking_upload() {
        let mut state = WorkspaceSnapshot {
            loaded: true,
            git_dir: "/tmp/not-used-reqora-sync".into(),
            ..Default::default()
        };
        state = smol::block_on(apply(1, state, Intent::SyncOp(json!({ "op": "convert", "target": "server" }))));
        assert!(state.git_error.as_deref().is_some_and(|text| text.contains("GPUI")));
        assert_eq!(state.sync_mode, "local");
    }

    #[test]
    fn method_picker_click_sequence_updates_draft_tab_and_wire_method() {
        let mut state = WorkspaceSnapshot::default();
        state.loaded = true;
        state.tabs = vec![crate::state::OpenTab {
            id: "r1".into(), kind: "request".into(), name: "请求".into(),
            method: "GET".into(), dirty: false, frozen: false,
        }];
        state.active_tab = Some("r1".into());
        state.draft = default_draft("r1", "请求", "GET");
        state.draft["url"] = json!("https://api.test/x");
        // Legacy GPUI drafts carried an empty SOAP placeholder; it must not
        // force the sent request to POST.
        state.draft["soap"] = json!({ "soapAction": "", "envelope": "" });

        for method in ["POST", "PUT"] {
            state = smol::block_on(apply(1, state, Intent::CloseContextMenu));
            state = smol::block_on(apply(2, state, Intent::SetDraftField("method".into(), method.into())));
            assert!(!state.context_menu_open);
            assert_eq!(state.draft["method"], method);
            assert_eq!(state.tabs[0].method, method);
            let spec = crate::engine::spec_from_draft(&state.draft, &state.snapshot["settings"]).unwrap();
            assert_eq!(spec.method, method, "wire request must use the clicked method");
        }
    }
}

#[cfg(test)]
mod case_doc_ops_tests {
    use super::*;

    fn state_with_request() -> WorkspaceSnapshot {
        let mut state = WorkspaceSnapshot {
            snapshot: json!({
            "collections": [{
                "id": "col-1", "name": "Users",
                "items": [{
                    "id": "req-1", "name": "Create user", "method": "POST",
                    "url": "https://api.test/users",
                    "query": [{ "id": "q1", "key": "page", "value": "1" }],
                    "headers": [{ "id": "h1", "key": "X-A", "value": "1" }],
                    "body": { "type": "json", "content": "{\"name\":\"a\"}" },
                    "auth": { "type": "none" },
                    "doc": { "status": "开发中", "owner": "", "description": "", "responses": [], "paramMeta": {} },
                    "updatedAt": 1000, "contentUpdatedAt": 2000,
                }],
            }],
            "cases": [], "dataModels": [], "docPages": [], "codeTemplates": [], "trash": [],
            "settings": {},
            }),
            ..Default::default()
        };
        ensure_arrays(&mut state.snapshot);
        state.draft = draft_from_request(find_request(&state.snapshot, "req-1").unwrap());
        state
    }

    fn first_case(state: &WorkspaceSnapshot) -> Value {
        state.snapshot["cases"][0].clone()
    }

    #[test]
    fn create_case_from_interface_opens_tab_and_strips_doc() {
        let mut state = state_with_request();
        apply_case_op(&mut state, &json!({
            "op": "create", "requestId": "req-1", "name": "  ", "group": "", "open": true,
        }));
        let case = first_case(&state);
        assert_eq!(case["name"], "Create user 用例");
        assert_eq!(case["group"], "正向");
        assert_eq!(case["requestId"], "req-1");
        assert_eq!(case["syncedAt"], 2000);
        assert_eq!(case["request"]["updatedAt"], 0);
        assert_ne!(case["request"]["id"], "req-1");
        assert!(case["request"].get("doc").is_none());
        let case_id = case["id"].as_str().unwrap().to_string();
        assert_eq!(state.selected_case.as_deref(), Some(case_id.as_str()));
        let tab_id = format!("case:{case_id}");
        assert!(state.tabs.iter().any(|tab| tab.id == tab_id && tab.kind == "case" && !tab.frozen));
        assert_eq!(state.active_tab.as_deref(), Some(tab_id.as_str()));
    }

    #[test]
    fn quick_add_uses_live_draft_request_payload() {
        let mut state = state_with_request();
        let mut draft = state.draft.clone();
        draft["url"] = json!("https://api.test/live");
        draft["doc"] = json!({ "status": "开发中" });
        apply_case_op(&mut state, &json!({
            "op": "create", "requestId": "req-1", "name": "用例 1",
            "request": draft, "open": false,
        }));
        let case = first_case(&state);
        assert_eq!(case["request"]["url"], "https://api.test/live");
        assert!(case["request"].get("doc").is_none());
        assert_eq!(case["requestId"], "req-1");
    }

    #[test]
    fn update_expected_null_and_group_and_sync_keeps_case_values() {
        let mut state = state_with_request();
        apply_case_op(&mut state, &json!({ "op": "create", "requestId": "req-1", "name": "C1" }));
        let id = first_case(&state)["id"].as_str().unwrap().to_string();

        apply_case_op(&mut state, &json!({ "op": "update", "id": id, "expectedStatus": 201 }));
        assert_eq!(first_case(&state)["expectedStatus"], 201);
        apply_case_op(&mut state, &json!({ "op": "update", "id": id, "expectedStatus": null }));
        assert!(first_case(&state)["expectedStatus"].is_null());

        // Saved case header value differs from the interface; syncing accepts new
        // interface rows while keeping the case's own saved value.
        apply_case_op(&mut state, &json!({
            "op": "update", "id": id, "group": "负向",
            "request": {
                "id": "case-req", "name": "Create user", "method": "POST",
                "url": "https://api.test/users",
                "headers": [{ "id": "h1", "key": "X-A", "value": "case-value" }],
                "body": { "type": "json", "content": "{\"name\":\"a\"}" },
                "auth": { "type": "none" },
            },
        }));
        apply_case_op(&mut state, &json!({ "op": "update", "id": id, "group": "负向" }));
        assert_eq!(first_case(&state)["group"], "负向");

        // Interface gains a new header + newer content stamp.
        state.snapshot["collections"][0]["items"][0]["headers"].as_array_mut().unwrap()
            .push(json!({ "id": "h2", "key": "X-New", "value": "iface" }));
        state.snapshot["collections"][0]["items"][0]["contentUpdatedAt"] = json!(3000);
        assert!(crate::case_tools::is_case_stale(&first_case(&state), find_request(&state.snapshot, "req-1")));
        apply_case_op(&mut state, &json!({ "op": "sync", "id": id }));
        let case = first_case(&state);
        assert_eq!(case["syncedAt"], 3000);
        let headers = case["request"]["headers"].as_array().unwrap();
        assert!(headers.iter().any(|h| h["key"] == "X-New"));
        assert_eq!(
            headers.iter().find(|h| h["key"] == "X-A").unwrap()["value"],
            "case-value",
        );
    }

    #[test]
    fn duplicate_delete_and_save_example_ops() {
        let mut state = state_with_request();
        apply_case_op(&mut state, &json!({ "op": "create", "requestId": "req-1", "name": "C1", "open": true }));
        let id = first_case(&state)["id"].as_str().unwrap().to_string();
        apply_case_op(&mut state, &json!({ "op": "duplicate", "id": id }));
        let cases = state.snapshot["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 2);
        let copy = cases[1].clone();
        assert_ne!(copy["id"], id.as_str());
        assert_eq!(copy["name"], "C1 副本");
        assert!(copy.get("lastRun").is_none());
        assert!(copy.get("runHistory").is_none());
        let copy_id = copy["id"].as_str().unwrap().to_string();
        assert_eq!(state.selected_case.as_deref(), Some(copy_id.as_str()));

        apply_case_op(&mut state, &json!({ "op": "delete", "id": copy_id }));
        assert_eq!(state.snapshot["cases"].as_array().unwrap().len(), 1);
        assert_eq!(state.snapshot["trash"][0]["payload"]["kind"], "case");
        assert!(state.selected_case.is_none());

        // Case editor save-example stores the example on the interface doc.
        state.response = Some(json!({
            "status": 200, "body": "{\"id\":1,\"name\":\"ok\"}", "truncated": false,
            "headers": [{ "name": "Content-Type", "value": "application/json" }],
        }));
        apply_case_op(&mut state, &json!({ "op": "save-example", "id": id }));
        let doc = &state.snapshot["collections"][0]["items"][0]["doc"];
        assert_eq!(doc["responses"].as_array().unwrap().len(), 1);
        assert!(state.modal_fields.get("docs.hint").unwrap().contains("返回示例"));
    }

    #[test]
    fn api_doc_ops_persist_without_bumping_content_stamp() {
        let mut state = state_with_request();
        apply_api_doc_op(&mut state, &json!({ "op": "update", "status": "联调中", "owner": "amy", "description": "hi" }));
        let doc = &state.snapshot["collections"][0]["items"][0]["doc"];
        assert_eq!(doc["status"], "联调中");
        assert_eq!(doc["owner"], "amy");
        assert_eq!(state.draft["doc"]["description"], "hi");
        assert_eq!(state.snapshot["collections"][0]["items"][0]["contentUpdatedAt"], 2000);

        apply_api_doc_op(&mut state, &json!({
            "op": "update-param-meta", "key": "q:q1", "patch": { "type": "integer", "required": true, "description": "页数" },
        }));
        let meta = &state.draft["doc"]["paramMeta"]["q:q1"];
        assert_eq!(meta["type"], "integer");
        assert_eq!(meta["required"], true);
        assert_eq!(meta["description"], "页数");

        state.response = Some(json!({
            "status": 200, "body": "{\"id\":1,\"name\":\"ok\"}", "truncated": false,
            "headers": [{ "name": "Content-Type", "value": "application/json" }],
        }));
        apply_api_doc_op(&mut state, &json!({ "op": "save-example" }));
        let responses = state.draft["doc"]["responses"].as_array().unwrap().clone();
        assert_eq!(responses.len(), 1);
        let example = responses[0].clone();
        assert_eq!(example["name"], "示例 200");
        assert!(!example["params"].as_array().unwrap().is_empty());

        apply_api_doc_op(&mut state, &json!({ "op": "save-example" }));
        assert_eq!(state.draft["doc"]["responses"].as_array().unwrap().len(), 1);

        let example_id = example["id"].as_str().unwrap().to_string();
        apply_api_doc_op(&mut state, &json!({
            "op": "update-example", "id": example_id,
            "patch": { "name": "成功", "modelId": "m1" },
        }));
        assert_eq!(state.draft["doc"]["responses"][0]["name"], "成功");
        assert_eq!(state.draft["doc"]["responses"][0]["modelId"], "m1");

        apply_api_doc_op(&mut state, &json!({ "op": "add-param", "exampleId": example_id, "location": "header" }));
        let params = state.draft["doc"]["responses"][0]["params"].as_array().unwrap().clone();
        let heading = params.iter().find(|row| row["location"] == "header").cloned().unwrap();
        let param_id = heading["id"].as_str().unwrap().to_string();
        apply_api_doc_op(&mut state, &json!({
            "op": "update-param", "exampleId": example_id, "paramId": param_id,
            "patch": { "name": "X-Trace", "location": "body", "required": true },
        }));
        let updated = state.draft["doc"]["responses"][0]["params"].as_array().unwrap()
            .iter().find(|row| row["id"] == param_id.as_str()).cloned().unwrap();
        assert_eq!(updated["name"], "X-Trace");
        assert_eq!(updated["location"], "body");
        assert_eq!(updated["required"], true);
        apply_api_doc_op(&mut state, &json!({
            "op": "delete-param", "exampleId": example_id, "paramId": param_id,
        }));
        assert!(state.draft["doc"]["responses"][0]["params"].as_array().unwrap()
            .iter().all(|row| row["id"] != param_id.as_str()));

        apply_api_doc_op(&mut state, &json!({ "op": "generate-params", "exampleId": example_id }));
        assert!(state.modal_fields.contains_key("docs.paramHint"));

        apply_api_doc_op(&mut state, &json!({ "op": "delete-example", "id": example_id }));
        assert!(state.draft["doc"]["responses"].as_array().unwrap().is_empty());

        apply_api_doc_op(&mut state, &json!({ "op": "save-as-case" }));
        let cases = state.snapshot["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 1);
        assert_eq!(cases[0]["requestId"], "req-1");
        assert_eq!(cases[0]["name"], "Create user 用例");
        assert!(cases[0]["request"].get("doc").is_none());
    }

    #[test]
    fn sse_merge_settings_persist_and_validate() {
        let mut state = state_with_request();
        update_settings(&mut state, "sseMerge.mode", "jsonPath");
        update_settings(&mut state, "sseMerge.jsonPath", "$.delta.content");
        update_settings(&mut state, "set:sseMerge.reasoningPath", "$.reasoning");
        let config = &state.snapshot["settings"]["sseMerge"];
        assert_eq!(config["mode"], "jsonPath");
        assert_eq!(config["jsonPath"], "$.delta.content");
        assert_eq!(config["reasoningPath"], "$.reasoning");

        update_settings(&mut state, "sseMerge.mode", "bogus");
        assert!(state.error.as_deref().unwrap_or("").contains("不支持的 SSE 合并模式"));
        assert_eq!(state.snapshot["settings"]["sseMerge"]["mode"], "jsonPath");

        update_settings(&mut state, "sseMerge.mode", "off");
        assert_eq!(state.snapshot["settings"]["sseMerge"]["mode"], "off");
    }
}


#[cfg(test)]
mod modal_p0_remediation_tests {
    use super::*;

    fn env_state() -> WorkspaceSnapshot {
        WorkspaceSnapshot { snapshot: json!({
            "collections": [],
            "environments": [
                { "id": "e1", "name": "one", "variables": [
                    { "id": "v1", "key": "BASE", "value": "local", "enabled": true, "secret": false },
                    { "id": "v2", "key": "KEEP", "value": "old", "enabled": true, "secret": false }
                ], "headers": [
                    { "id": "h1", "key": "X-Tenant", "value": "acme", "enabled": true, "secret": false }
                ]},
                { "id": "e2", "name": "two", "variables": [
                    { "id": "v3", "key": "BASE", "value": "remote", "enabled": true, "secret": true }
                ], "headers": [] }
            ],
            "activeEnvironmentId": "e1",
            "settings": {}
        }), ..Default::default() }
    }

    #[test]
    fn env_modal_selection_is_local_and_set_active_switches_environment() {
        let mut state = env_state();
        state = smol::block_on(apply(1, state, Intent::OpenModal("environment".into())));
        assert_eq!(state.modal_fields.get("env.selected").map(String::as_str), Some("e1"));
        assert_eq!(state.modal_fields.get("env.name").map(String::as_str), Some("one"));
        assert_eq!(state.modal_fields.get("env.view").map(String::as_str), Some("edit"));
        state = smol::block_on(apply(2, state, Intent::EnvOp(json!({ "op": "select", "id": "e2" }))));
        assert_eq!(state.snapshot["activeEnvironmentId"], "e1", "select only changes the highlighted row");
        assert_eq!(state.modal_fields.get("env.selected").map(String::as_str), Some("e2"));
        assert_eq!(state.modal_fields.get("env.name").map(String::as_str), Some("two"));
        state = smol::block_on(apply(3, state, Intent::EnvOp(json!({ "op": "set-active", "id": "e2" }))));
        assert_eq!(state.snapshot["activeEnvironmentId"], "e2");
        state = smol::block_on(apply(4, state, Intent::SetModalField("env.name".into(), "renamed".into())));
        assert_eq!(state.snapshot["environments"][1]["name"], "renamed");
    }

    #[test]
    fn env_row_placeholder_promotes_in_place_and_toggles_delete() {
        let mut state = env_state();
        let placeholder = placeholder_row_id(state.snapshot["environments"][0]["variables"].as_array().unwrap());
        state = smol::block_on(apply(1, state, Intent::EnvOp(json!({
            "op": "env-row-field", "envId": "e1", "field": "variables",
            "rowId": placeholder, "cell": "key", "value": "NEW_KEY",
        }))));
        let rows = state.snapshot["environments"][0]["variables"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2]["id"], placeholder);
        assert_eq!(rows[2]["key"], "NEW_KEY");
        assert_eq!(rows[2]["enabled"], true);
        assert!(rows[2].get("secret").is_none(), "new rows start on Auto via absent secret");
        state = smol::block_on(apply(2, state, Intent::EnvOp(json!({
            "op": "env-row-field", "envId": "e1", "field": "variables",
            "rowId": placeholder, "cell": "value", "value": "v",
        }))));
        let rows = state.snapshot["environments"][0]["variables"].as_array().unwrap();
        assert_eq!(rows.len(), 3, "same placeholder row is updated, not duplicated");
        assert_eq!(rows[2]["value"], "v");
        state = smol::block_on(apply(3, state, Intent::EnvOp(json!({
            "op": "toggle-env-row-secret", "envId": "e1", "field": "variables", "rowId": placeholder,
        }))));
        state = smol::block_on(apply(4, state, Intent::EnvOp(json!({
            "op": "toggle-env-row-enabled", "envId": "e1", "field": "variables", "rowId": placeholder,
        }))));
        let row = &state.snapshot["environments"][0]["variables"][2];
        assert_eq!(row["secret"], true);
        assert_eq!(row["enabled"], false);
        state = smol::block_on(apply(5, state, Intent::EnvOp(json!({
            "op": "delete-env-row", "envId": "e1", "field": "variables", "rowId": placeholder,
        }))));
        assert_eq!(state.snapshot["environments"][0]["variables"].as_array().unwrap().len(), 2);

        let header_placeholder = placeholder_row_id(state.snapshot["environments"][0]["headers"].as_array().unwrap());
        state = smol::block_on(apply(6, state, Intent::EnvOp(json!({
            "op": "env-row-field", "envId": "e1", "field": "headers",
            "rowId": header_placeholder, "cell": "key", "value": "X-New",
        }))));
        assert_eq!(state.snapshot["environments"][0]["headers"][1]["key"], "X-New");
    }

    #[test]
    fn env_row_secret_policy_toggles_private_auto_and_shared() {
        let mut state = env_state();
        let secret_of = |state: &WorkspaceSnapshot, field: &str, row_id: &str| -> Value {
            state.snapshot["environments"][0][field]
                .as_array()
                .and_then(|rows| rows.iter().find(|row| row["id"] == row_id))
                .and_then(|row| row.get("secret"))
                .cloned()
                .unwrap_or(Value::Null)
        };

        // `env_state` rows carry explicit secret:false (Shared). Policy text
        // click removes the flag -> Auto, then adds false again -> Shared.
        assert_eq!(secret_of(&state, "variables", "v1"), json!(false));
        state = smol::block_on(apply(1, state, Intent::EnvOp(json!({
            "op": "toggle-env-row-secret-policy", "envId": "e1", "field": "variables", "rowId": "v1",
        }))));
        assert!(secret_of(&state, "variables", "v1").is_null(), "shared policy toggles back to Auto (unset)");
        state = smol::block_on(apply(2, state, Intent::EnvOp(json!({
            "op": "toggle-env-row-secret-policy", "envId": "e1", "field": "variables", "rowId": "v1",
        }))));
        assert_eq!(secret_of(&state, "variables", "v1"), json!(false), "Auto toggles to explicit Shared");

        // Checkbox toggles Local only (true) vs Auto (unset), leaving explicit
        // Shared on headers reachable through the same policy click.
        state = smol::block_on(apply(3, state, Intent::EnvOp(json!({
            "op": "toggle-env-row-secret", "envId": "e1", "field": "variables", "rowId": "v1",
        }))));
        assert_eq!(secret_of(&state, "variables", "v1"), json!(true));
        state = smol::block_on(apply(4, state, Intent::EnvOp(json!({
            "op": "toggle-env-row-secret", "envId": "e1", "field": "variables", "rowId": "v1",
        }))));
        assert!(secret_of(&state, "variables", "v1").is_null(), "unchecking private returns to Auto, not Shared");
        state = smol::block_on(apply(5, state, Intent::EnvOp(json!({
            "op": "toggle-env-row-secret-policy", "envId": "e1", "field": "headers", "rowId": "h1",
        }))));
        assert!(secret_of(&state, "headers", "h1").is_null(), "global header policy follows the same tri-state");
    }

    #[test]
    fn env_duplicate_delete_confirmation_and_active_fallback() {
        let mut state = env_state();
        state = smol::block_on(apply(1, state, Intent::EnvOp(json!({ "op": "duplicate", "id": "e1" }))));
        let envs = state.snapshot["environments"].as_array().unwrap();
        assert_eq!(envs.len(), 3);
        let dup_id = envs[2]["id"].as_str().unwrap().to_string();
        assert_eq!(envs[2]["name"], "one 副本");
        assert_eq!(state.snapshot["activeEnvironmentId"], dup_id);
        assert_eq!(state.modal_fields.get("env.selected").map(String::as_str), Some(dup_id.as_str()));
        let dup_var_id = envs[2]["variables"][0]["id"].as_str().unwrap().to_string();
        assert_ne!(dup_var_id, "v1");
        state = smol::block_on(apply(2, state, Intent::EnvOp(json!({ "op": "request-delete", "id": dup_id }))));
        assert_eq!(state.modal_fields.get("env.pendingDelete").map(String::as_str), Some(dup_id.as_str()));
        state = smol::block_on(apply(3, state, Intent::EnvOp(json!({ "op": "cancel-delete" }))));
        assert!(!state.modal_fields.contains_key("env.pendingDelete"));
        assert_eq!(state.snapshot["environments"].as_array().unwrap().len(), 3);
        state = smol::block_on(apply(4, state, Intent::EnvOp(json!({ "op": "delete", "id": dup_id }))));
        assert_eq!(state.snapshot["environments"].as_array().unwrap().len(), 2);
        assert_eq!(state.snapshot["activeEnvironmentId"], "e1");
        assert_eq!(state.modal_fields.get("env.selected").map(String::as_str), Some("e1"));
        assert_eq!(state.modal_fields.get("env.name").map(String::as_str), Some("one"));
    }

    #[test]
    fn env_baseline_commit_and_restore_round_trip() {
        let mut state = env_state();
        state = smol::block_on(apply(1, state, Intent::EnvOp(json!({ "op": "commit-baseline", "envId": "e1" }))));
        let initial = state.snapshot["environments"][0]["initialVariables"].as_array().unwrap().clone();
        assert_eq!(initial.len(), 2);
        assert_ne!(initial[0]["id"], "v1");
        state = smol::block_on(apply(2, state, Intent::EnvOp(json!({
            "op": "env-row-field", "envId": "e1", "field": "variables",
            "rowId": "v1", "cell": "value", "value": "changed",
        }))));
        let current = state.snapshot["environments"][0]["variables"][0]["value"].as_str().unwrap();
        assert_eq!(current, "changed");
        state = smol::block_on(apply(3, state, Intent::EnvOp(json!({ "op": "restore-baseline", "envId": "e1" }))));
        let restored = state.snapshot["environments"][0]["variables"].as_array().unwrap();
        assert_eq!(restored[0]["value"], "local");
        assert_eq!(restored[1]["value"], "old");
    }

    #[test]
    fn env_compare_merge_variables_and_headers_respects_overwrite() {
        let mut state = env_state();
        state = smol::block_on(apply(1, state, Intent::EnvOp(json!({
            "op": "toggle-merge-select", "field": "env.merge.vars", "key": "BASE",
        }))));
        state = smol::block_on(apply(2, state, Intent::EnvOp(json!({
            "op": "toggle-merge-select", "field": "env.merge.vars", "key": "NEW",
        }))));
        state = smol::block_on(apply(3, state, Intent::EnvOp(json!({
            "op": "toggle-merge-select", "field": "env.merge.vars", "key": "NEW",
        }))));
        let selected: Vec<String> = serde_json::from_str(
            state.modal_fields.get("env.merge.vars").map(String::as_str).unwrap_or("[]"),
        ).unwrap();
        assert_eq!(selected, vec!["BASE".to_string()]);
        state = smol::block_on(apply(4, state, Intent::EnvOp(json!({
            "op": "merge-env", "targetId": "e1", "sourceId": "e2", "kind": "variables",
            "keys": ["BASE"], "overwrite": false,
        }))));
        assert_eq!(state.snapshot["environments"][0]["variables"][0]["value"], "local");
        assert_eq!(state.modal_fields.get("env.mergedCount").map(String::as_str), Some("1"));
        assert_eq!(state.modal_fields.get("env.mergedSource").map(String::as_str), Some("two"));
        assert_eq!(state.modal_fields.get("env.mergedTarget").map(String::as_str), Some("one"));
        state = smol::block_on(apply(5, state, Intent::EnvOp(json!({
            "op": "merge-env", "targetId": "e1", "sourceId": "e2", "kind": "variables",
            "keys": ["BASE"], "overwrite": true,
        }))));
        let row = &state.snapshot["environments"][0]["variables"][0];
        assert_eq!(row["value"], "remote");
        assert_eq!(row["secret"], true);
        assert_eq!(row["id"], "v1");
    }

    #[test]
    fn env_compare_merge_adds_enabled_source_rows_and_skips_disabled() {
        let mut state = env_state();
        state.snapshot["environments"][0]["variables"].as_array_mut().unwrap().push(json!({
            "id": "v4", "key": "X-Tenant", "value": "local", "enabled": true, "secret": false,
        }));
        state.snapshot["environments"][0]["headers"] = json!([
            { "id": "h1", "key": "x-tenant", "value": "local", "enabled": true, "secret": false }
        ]);
        state.snapshot["environments"][1]["headers"] = json!([
            { "id": "h2", "key": "X-Tenant", "value": "remote", "enabled": true, "secret": false },
            { "id": "h3", "key": "X-Off", "value": "off", "enabled": false, "secret": false },
        ]);
        state = smol::block_on(apply(1, state, Intent::EnvOp(json!({
            "op": "merge-env", "targetId": "e1", "sourceId": "e2", "kind": "headers",
            "keys": ["x-tenant", "x-off"], "overwrite": true,
        }))));
        let headers = state.snapshot["environments"][0]["headers"].as_array().unwrap();
        assert_eq!(headers.len(), 1);
        assert_eq!(headers[0]["key"], "X-Tenant");
        assert_eq!(headers[0]["value"], "remote");
        assert_eq!(headers[0]["id"], "h1");
    }

    #[test]
    fn encrypted_backup_restore_verification_roundtrip_and_rejects_bad_password() {
        let dir = std::env::temp_dir().join(format!("reqora-gpui-bak-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("workspace.db");
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute_batch("CREATE TABLE meta (k TEXT PRIMARY KEY, v TEXT); INSERT INTO meta VALUES ('name', 'proj-original');").unwrap();
        }
        let bak_dir = dir.join("backups");
        for i in 0..4 {
            {
                let conn = rusqlite::Connection::open(&db_path).unwrap();
                conn.execute("UPDATE meta SET v = ?1 WHERE k='name'", rusqlite::params![format!("proj-{i}")]).unwrap();
            }
            crate::backup::create_encrypted_backup(&db_path, &bak_dir, "strong-backup-pw", 2).unwrap();
        }
        let list = crate::backup::list_backups(&bak_dir).unwrap();
        assert_eq!(list.len(), 2);

        // Simulate subsequent edits after the latest backup.
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute("UPDATE meta SET v='after-backup' WHERE k='name'", []).unwrap();
        }
        let stage = dir.join("stage");
        assert!(crate::backup::verify_and_stage_backup(&list[0].path, "wrong-pw", &stage).is_err());
        crate::backup::verify_and_stage_backup(&list[0].path, "strong-backup-pw", &stage).unwrap();
        std::fs::copy(stage.join("workspace.db"), &db_path).unwrap();
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        let v: String = conn.query_row("SELECT v FROM meta WHERE k='name'", [], |r| r.get(0)).unwrap();
        assert_eq!(v, "proj-3");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn zip_multi_workspace_package_stages_and_imports_via_transfer_op() {
        let mut state = env_state();
        state.snapshot["collections"] = json!([{ "id": "orig", "name": "原有", "items": [] }]);
        state.snapshot["environments"] = json!([]);
        let snapshot_in = json!({
            "collections": [
                { "id": "a", "name": "A集合", "items": [{ "name": "r1", "method": "GET", "url": "https://a.test/1" }] },
                { "id": "b", "name": "B集合", "items": [{ "name": "r2", "method": "GET", "url": "https://b.test/2" }] }
            ],
            "environments": [{ "id": "e1", "name": "dev", "variables": [{ "key": "BASE", "value": "https://a.test" }] }]
        });
        let zip_bytes = crate::zip_package::build_workspace_zip(&snapshot_in, true).unwrap();
        let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &zip_bytes);
        let encoded_files = serde_json::to_string(&vec![("pack.zip", b64)]).unwrap();
        let files: Vec<(String, Vec<u8>)> = vec![("pack.zip".into(), zip_bytes)];
        stage_zip_preview(&mut state, files, "pack.zip".into());
        assert_eq!(state.modal_fields.get("import.pendingZipFiles").cloned().unwrap(), encoded_files);
        let preview: crate::transfer::ImportPreview = serde_json::from_str(&state.modal_fields["import.preview"]).unwrap();
        assert!(preview.error.is_none());
        assert_eq!(preview.collection_names.len(), 2);

        state = smol::block_on(apply(1, state, Intent::TransferOp(json!({ "op": "confirm-import" }))));
        let names: Vec<&str> = state.snapshot["collections"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"原有") && names.contains(&"A集合") && names.contains(&"B集合"), "{names:?}");
        assert!(!state.modal_fields.contains_key("import.pendingZipFiles"));
    }

    #[test]
    fn import_export_modal_defaults_and_family_selection_sync() {
        let mut state = env_state();
        state.snapshot["collections"] = json!([
            { "id": "c1", "name": "集合一", "items": [] }
        ]);
        state.snapshot["activeCollectionId"] = json!("c1");
        state = smol::block_on(apply(1, state, Intent::OpenModal("import-export".into())));
        assert_eq!(state.modal_fields.get("ie.mode").map(String::as_str), Some("import"));
        assert_eq!(state.modal_fields.get("import.targetCollection").map(String::as_str), Some("c1"));
        assert_eq!(state.modal_fields.get("import.folderChoice").map(String::as_str), Some(crate::transfer::KEEP_FOLDER));
        assert_eq!(state.modal_fields.get("import.preserveSource").map(String::as_str), Some("1"));
        assert_eq!(state.modal_fields.get("export.family").map(String::as_str), Some("postman"));
        assert_eq!(state.modal_fields.get("export.format").map(String::as_str), Some("postman-v21"));
        state = smol::block_on(apply(2, state, Intent::SetModalField("export.family".into(), "openapi".into())));
        let first = crate::transfer::formats_of_family(crate::transfer::ExportFamily::Openapi)[0].id;
        assert_eq!(state.modal_fields.get("export.format").map(String::as_str), Some(first));
        state = smol::block_on(apply(3, state, Intent::SetModalField("export.format".into(), "har-12".into())));
        assert_eq!(state.modal_fields.get("export.family").map(String::as_str), Some("har"));
        state = smol::block_on(apply(4, state, Intent::SetModalField("export.format".into(), "docsite-encrypted".into())));
        assert_eq!(state.modal_fields.get("export.family").map(String::as_str), Some("doc"));
        state = smol::block_on(apply(5, state, Intent::SetModalField("import.targetCollection".into(), crate::transfer::NEW_COLLECTION.into())));
        assert_eq!(state.modal_fields.get("import.folderChoice").map(String::as_str), Some(crate::transfer::KEEP_FOLDER));
    }

    #[test]
    fn paste_preview_then_confirm_import_overwrites_matching_request() {
        let mut state = env_state();
        state.snapshot["collections"] = json!([
            { "id": "c1", "name": "集合一", "items": [
                { "id": "r1", "name": "旧名称", "method": "POST", "url": "https://api.test/login",
                  "headers": [], "query": [] }
            ]}
        ]);
        state.snapshot["activeCollectionId"] = json!("c1");
        state = smol::block_on(apply(1, state, Intent::OpenModal("import-export".into())));
        state = smol::block_on(apply(2, state, Intent::SetModalField("import.text".into(),
            "curl -X POST https://api.test/login -H 'Content-Type: application/json' -d '{\"a\":1}'".into())));
        state = smol::block_on(apply(3, state, Intent::TransferOp(json!({ "op": "preview-paste", "hint": "curl" }))));
        let preview: crate::transfer::ImportPreview = serde_json::from_str(
            state.modal_fields.get("import.preview").expect("preview stored"),
        ).unwrap();
        assert_eq!(preview.format, "curl");
        assert_eq!(preview.error, None);
        assert_eq!(preview.request_count, 1);
        assert_eq!(state.modal_fields.get("import.pendingName").map(String::as_str), Some("粘贴的 cURL 命令"));
        assert_eq!(state.snapshot["collections"][0]["items"].as_array().unwrap().len(), 1, "preview does not write");
        state = smol::block_on(apply(4, state, Intent::TransferOp(json!({ "op": "confirm-import" }))));
        let items = state.snapshot["collections"][0]["items"].as_array().unwrap();
        assert_eq!(items.len(), 1, "same method + URL merges instead of duplicating");
        assert_eq!(items[0]["id"], "r1");
        assert_eq!(state.modal_fields.get("import.messageKind").map(String::as_str), Some("ok"));
        let message = state.modal_fields.get("import.message").cloned().unwrap_or_default();
        assert!(message.contains("导入"), "{message}");
        assert!(!state.modal_fields.contains_key("import.preview"));
        assert!(!state.modal_fields.contains_key("import.pendingContent"));
    }

    #[test]
    fn paste_preview_error_and_empty_new_folder_block_confirmation() {
        let mut state = env_state();
        state.snapshot["collections"] = json!([{ "id": "c1", "name": "集合一", "items": [] }]);
        state.modal_fields.insert("import.targetCollection".into(), "c1".into());
        state.modal_fields.insert("import.folderChoice".into(), crate::transfer::NEW_FOLDER.into());
        state.modal_fields.insert("import.newFolder".into(), "".into());
        state.modal_fields.insert("import.text".into(),
            "curl -X GET https://api.test/x".into());
        state = smol::block_on(apply(1, state, Intent::TransferOp(json!({ "op": "preview-paste", "hint": "curl" }))));
        state = smol::block_on(apply(2, state, Intent::TransferOp(json!({ "op": "confirm-import" }))));
        assert_eq!(state.modal_fields.get("import.messageKind").map(String::as_str), Some("error"));
        assert!(state.modal_fields.get("import.message").is_some_and(|m| m.contains("文件夹")));
        assert!(state.modal_fields.contains_key("import.preview"), "pending preview stays open");
        state.modal_fields.insert("import.text".into(), "{not json".into());
        state = smol::block_on(apply(3, state, Intent::SetModalField("import.folderChoice".into(), crate::transfer::KEEP_FOLDER.into())));
        state = smol::block_on(apply(4, state, Intent::SetModalField("import.text".into(), "{not json".into())));
        state = smol::block_on(apply(5, state, Intent::TransferOp(json!({ "op": "preview-paste", "hint": "collection" }))));
        state = smol::block_on(apply(6, state, Intent::TransferOp(json!({ "op": "confirm-import" }))));
        assert_eq!(state.modal_fields.get("import.messageKind").map(String::as_str), Some("error"));
        assert!(state.snapshot["collections"][0]["items"].as_array().unwrap().is_empty());
    }

    #[test]
    fn global_headers_merge_into_request_draft_without_overriding_request() {
        let mut state = env_state();
        state.snapshot["environments"][0]["headers"].as_array_mut().unwrap().extend([
            json!({ "id": "h2", "key": "X-Tenant", "value": "global-tenant", "enabled": true, "secret": false }),
            json!({ "id": "h3", "key": "X-Global", "value": "on", "enabled": true, "secret": false }),
            json!({ "id": "h4", "key": "X-Off", "value": "off", "enabled": false, "secret": false }),
        ]);
        let draft = json!({
            "method": "GET", "url": "https://api.test/x",
            "headers": [
                { "id": "r1", "key": "x-tenant", "value": "request-wins", "enabled": true }
            ]
        });
        let merged = apply_global_headers_to_draft(&state, &draft);
        let headers = merged["headers"].as_array().unwrap();
        assert_eq!(headers.len(), 2);
        assert_eq!(headers[0]["value"], "request-wins");
        assert_eq!(headers[1]["key"], "X-Global");
        assert_eq!(headers[1]["value"], "on");
        // No active environment headers -> draft untouched.
        state.snapshot["activeEnvironmentId"] = json!("e2");
        let untouched = apply_global_headers_to_draft(&state, &draft);
        assert_eq!(untouched["headers"], draft["headers"]);
    }
}

#[cfg(test)]
mod editor_p0_tests {
    use super::*;

    fn state_with(draft: Value) -> WorkspaceSnapshot {
        WorkspaceSnapshot {
            draft,
            snapshot: json!({ "settings": {}, "environments": [] }),
            ..Default::default()
        }
    }

    fn edit_op(generation: Generation, state: WorkspaceSnapshot, payload: Value) -> WorkspaceSnapshot {
        smol::block_on(apply(generation, state, Intent::EditorOp(payload)))
    }

    #[test]
    fn editor_ops_switch_body_shape_format_json_and_honor_frozen_tabs() {
        let mut state = state_with(json!({
            "id": "r1", "url": "https://api.test",
            "body": { "type": "raw", "content": "plain", "contentType": "text/plain" },
        }));
        state = edit_op(1, state, json!({ "op": "set-body-type", "kind": "json" }));
        assert_eq!(state.draft["body"], json!({ "type": "json", "content": "" }));
        state = edit_op(2, state, json!({ "op": "set-body-type", "kind": "formData" }));
        assert_eq!(state.draft["body"], json!({ "type": "formData", "items": [] }));
        state = edit_op(3, state, json!({ "op": "set-body-type", "kind": "graphql" }));
        assert_eq!(state.draft["body"], json!({ "type": "graphql", "query": "", "variables": "" }));

        state = edit_op(4, state, json!({ "op": "set-body-type", "kind": "json" }));
        state.draft["body"]["content"] = json!("{\"b\":2,\"a\":[1,2]}");
        state = edit_op(5, state, json!({ "op": "format-json" }));
        assert_eq!(state.draft["body"]["content"], "{\n  \"b\": 2,\n  \"a\": [\n    1,\n    2\n  ]\n}");
        // Malformed JSON stays as typed (Web formatJson only runs when parseable).
        state.draft["body"]["content"] = json!("{broken");
        state = edit_op(6, state, json!({ "op": "format-json" }));
        assert_eq!(state.draft["body"]["content"], "{broken");

        // Frozen tabs reject body-shape edits.
        state.tabs = vec![OpenTab {
            id: "r1".into(), kind: "request".into(), name: "r1".into(), method: "GET".into(), dirty: false, frozen: true,
        }];
        state.active_tab = Some("r1".into());
        state = edit_op(7, state, json!({ "op": "set-body-type", "kind": "raw" }));
        assert_eq!(state.draft["body"]["type"], "json");
    }

    #[test]
    fn editor_ops_add_quick_and_example_assertions_then_evaluate_structured_rows() {
        let mut state = state_with(json!({
            "id": "r1", "url": "https://api.test",
            "doc": { "responses": [{
                "name": "创建成功",
                "status": 201,
                "contentType": "application/json; charset=utf-8",
                "body": "{\"data\":{\"id\":7,\"name\":\"neo\",\"tags\":[\"a\"]}}",
            }] },
        }));
        state = edit_op(1, state, json!({ "op": "assertion-add" }));
        let rows = state.draft["assertions"].as_array().cloned().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["source"], "status");
        assert_eq!(rows[0]["path"], "$");
        assert_eq!(rows[0]["op"], "eq");
        assert_eq!(rows[0]["value"], "200");

        state = edit_op(2, state, json!({ "op": "assertion-add-quick", "label": "testing.assert.quick.status2xx" }));
        state = edit_op(3, state, json!({ "op": "assertion-generate-example" }));
        let rows = state.draft["assertions"].as_array().cloned().unwrap();
        assert!(rows.len() >= 4, "example generation merges status/content-type/jsonpath rules: {rows:?}");
        assert!(rows.iter().any(|row| row["source"] == "status" && row["value"] == "201"));
        assert!(rows.iter().any(|row| row["source"] == "json" && row["path"] == "$.data.id"));
        assert!(rows.iter().any(|row| row["source"] == "json" && row["path"] == "$.data.tags[0]"));
        let ids: Vec<&str> = rows.iter().filter_map(|row| row["id"].as_str()).collect();
        let mut unique = ids.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(ids.len(), unique.len(), "generated assertions need unique ids");

        // Web structured rows evaluate to ok/actual/source details.
        let draft = state.draft;
        let headers = json!({ "content-type": "application/json; charset=utf-8" });
        let tests = run_assertions_with_response(
            &draft,
            201,
            12,
            "{\"data\":{\"id\":7,\"name\":\"neo\",\"tags\":[\"a\"]}}",
            Some(&headers),
            Some("json"),
            Some(201),
        );
        let expect = tests.iter().find(|test| test["source"] == "expect").unwrap();
        assert_eq!(expect["ok"], true);
        assert!(expect.get("id").is_none());
        let id_rule = tests
            .iter()
            .find(|test| test["assertionSource"] == "json" && test["path"] == "$.data.id")
            .unwrap_or_else(|| panic!("structured json assertion result missing: {tests:?} rows={rows:?}"));
        assert_eq!(id_rule["ok"], true);
        assert_eq!(id_rule["actual"], "7");
        assert_eq!(id_rule["expected"], "7");
        assert_eq!(id_rule["op"], "eq");
        let status_rule = tests
            .iter()
            .find(|test| test["assertionSource"] == "status" && test["expected"] == "200")
            .unwrap();
        assert_eq!(status_rule["ok"], false);
        assert_eq!(status_rule["actual"], "201");

        // Disabled rows are skipped entirely.
        let mut disabled = draft;
        for row in disabled["assertions"].as_array_mut().unwrap() {
            if row["source"] == "json" && row["path"] == "$.data.id" {
                row["enabled"] = json!(false);
            }
        }
        let tests = run_assertions_with_response(&disabled, 201, 12, "{\"data\":{\"id\":7}}", None, Some("json"), None);
        assert!(!tests.iter().any(|test| test["path"] == "$.data.id"));
    }

    #[test]
    fn editor_ops_save_script_snippets_and_insert_them_at_the_caret() {
        let mut state = state_with(json!({
            "id": "r1", "preScript": "a\nb", "postScript": "",
        }));
        state.snapshot["scriptLibrary"] = json!([
            { "id": "s0", "name": "Trace", "description": "", "code": "setHeader(\"X\", \"1\");" }
        ]);
        state = edit_op(1, state, json!({ "op": "script-save-open", "phase": "pre" }));
        assert_eq!(state.modal, "script-save");
        assert_eq!(state.modal_fields.get("script.save.phase").map(String::as_str), Some("pre"));
        assert!(state.modal_fields.get("script.saveName").is_some_and(|name| !name.trim().is_empty()));
        // Blank names never save.
        state.modal_fields.insert("script.saveName".into(), "   ".into());
        state = edit_op(2, state, json!({ "op": "script-save" }));
        assert_eq!(state.snapshot["scriptLibrary"].as_array().map(Vec::len), Some(1));
        state.modal_fields.insert("script.saveName".into(), "My snippet".into());
        state = edit_op(3, state, json!({ "op": "script-save" }));
        assert!(state.modal.is_empty());
        let library = state.snapshot["scriptLibrary"].as_array().unwrap();
        assert_eq!(library.len(), 2);
        assert_eq!(library[1]["name"], "My snippet");
        assert_eq!(library[1]["code"], "a\nb");
        let saved_id = library[1]["id"].as_str().unwrap().to_string();
        assert_ne!(saved_id, "s0");

        state = edit_op(4, state, json!({ "op": "script-library-insert", "phase": "pre", "id": "s0", "caret": 1 }));
        assert_eq!(state.draft["preScript"], "a\nsetHeader(\"X\", \"1\");\n\nb");
        assert!(state.modal_fields.contains_key("script.inserted"));
        let stamp = state.modal_fields.get("script.inserted").cloned();
        state = edit_op(5, state, json!({ "op": "script-library-insert", "phase": "pre", "id": "missing", "caret": 0 }));
        assert_eq!(state.modal_fields.get("script.inserted").cloned(), stamp);
        state = edit_op(6, state, json!({ "op": "script-library-insert", "phase": "post", "id": "s0" }));
        assert_eq!(state.draft["postScript"], "\nsetHeader(\"X\", \"1\");\n");
    }

    #[test]
    fn editor_ops_bulk_edit_query_form_data_and_preserve_file_parts() {
        let mut state = state_with(json!({
            "id": "r1",
            "query": [{ "id": "q1", "key": "page", "value": "1", "enabled": true }],
            "body": { "type": "formData", "items": [
                { "id": "b1", "key": "note", "value": "hi", "enabled": true, "file": false, "fileName": "", "contentType": "", "type": "text" },
                { "id": "b2", "key": "avatar", "value": "iVBORw0KGgo=", "enabled": true, "file": true, "fileName": "a.png", "contentType": "image/png", "type": "file" },
            ] },
        }));
        state = edit_op(1, state, json!({ "op": "bulk-open", "target": "formData" }));
        assert_eq!(state.modal, "bulk-edit-rows");
        let seeded = state.modal_fields.get("bulk.text").cloned().unwrap();
        assert!(seeded.contains("note"), "text rows seed the editor: {seeded}");
        assert!(!seeded.contains("avatar"), "file rows are excluded from bulk text: {seeded}");
        assert_eq!(state.modal_fields.get("bulk.format").map(String::as_str), Some("kv"));
        assert_eq!(state.modal_fields.get("bulk.mode").map(String::as_str), Some("replace"));

        // Invalid JSON blocks apply (format=json, malformed text).
        state = smol::block_on(apply(2, state, Intent::SetModalField("bulk.format".into(), "json".into())));
        state = smol::block_on(apply(3, state, Intent::SetModalField("bulk.text".into(), "{".into())));
        state = edit_op(4, state, json!({ "op": "bulk-apply" }));
        assert_eq!(state.modal, "bulk-edit-rows");
        assert_eq!(state.draft["body"]["items"].as_array().map(Vec::len), Some(2));

        // Append camelCased kv rows keeps the picked file part at the end.
        state = smol::block_on(apply(5, state, Intent::SetModalField("bulk.format".into(), "kv".into())));
        state = smol::block_on(apply(6, state, Intent::SetModalField("bulk.mode".into(), "append".into())));
        state = smol::block_on(apply(7, state, Intent::SetModalField("bulk.caseStyle".into(), "camel".into())));
        state = smol::block_on(apply(8, state, Intent::SetModalField("bulk.text".into(), "user_id=7\nUser Name=neo".into())));
        state = edit_op(9, state, json!({ "op": "bulk-apply" }));
        assert!(state.modal.is_empty(), "successful apply closes the modal");
        let items = state.draft["body"]["items"].as_array().unwrap();
        let keys: Vec<&str> = items.iter().filter_map(|row| row["key"].as_str()).collect();
        assert_eq!(keys, vec!["note", "userId", "userName", "avatar"]);
        assert_eq!(items[3]["file"], true);
        assert_eq!(items[3]["fileName"], "a.png");
        assert_eq!(items[3]["contentType"], "image/png");

        // Replace removes previously picked file parts (Web description).
        state = edit_op(10, state, json!({ "op": "bulk-open", "target": "formData" }));
        state = smol::block_on(apply(11, state, Intent::SetModalField("bulk.mode".into(), "replace".into())));
        state = smol::block_on(apply(12, state, Intent::SetModalField("bulk.text".into(), "only=1".into())));
        state = edit_op(13, state, json!({ "op": "bulk-apply" }));
        let items = state.draft["body"]["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["key"], "only");
        assert_eq!(items[0]["file"], false);

        // Description format writes doc.paramMeta descriptions keyed q:<row id>.
        state = edit_op(14, state, json!({ "op": "bulk-open", "target": "query" }));
        assert_eq!(state.modal_fields.get("bulk.text").map(String::as_str), Some("page: 1"));
        state = smol::block_on(apply(15, state, Intent::SetModalField("bulk.format".into(), "desc".into())));
        state = smol::block_on(apply(16, state, Intent::SetModalField("bulk.text".into(), "size: 20: 每页条数".into())));
        state = edit_op(17, state, json!({ "op": "bulk-apply" }));
        let query = state.draft["query"].as_array().unwrap();
        assert_eq!(query.len(), 1);
        assert_eq!(query[0]["key"], "size");
        assert_eq!(query[0]["value"], "20");
        let row_id = query[0]["id"].as_str().unwrap().to_string();
        assert_ne!(row_id, "q1");
        let meta = state.draft["doc"]["paramMeta"][format!("q:{row_id}")].clone();
        assert_eq!(meta["description"], "每页条数");
        assert_eq!(meta["required"], false);
    }

    #[test]
    fn editor_ops_graphql_guards_binary_removal_and_mtls_whitelist() {
        let mut state = state_with(json!({
            "id": "r1", "url": "https://api.test/graphql",
            "body": { "type": "binary", "data": "aGVsbG8=", "fileName": "a.bin", "contentType": "application/octet-stream" },
            "auth": { "type": "mtls", "certPem": "", "keyPem": "", "caPem": "" },
        }));
        // Introspection requires body.type=graphql and a non-empty URL, and never runs for other bodies.
        state = edit_op(1, state, json!({ "op": "graphql-introspect" }));
        assert!(state.modal_fields.get("graphql.error").is_some_and(|error| !error.is_empty()));
        assert!(!state.modal_fields.contains_key("graphql.schema"));

        state = edit_op(2, state, json!({ "op": "set-body-type", "kind": "graphql" }));
        state.draft["url"] = json!("   ");
        state = edit_op(3, state, json!({ "op": "graphql-introspect" }));
        assert!(state.modal_fields.get("graphql.error").is_some_and(|error| !error.is_empty()));
        assert!(!state.modal_fields.contains_key("graphql.introspecting"));

        // Clearing drops schema/error/introspecting state.
        state.modal_fields.insert("graphql.schema".into(), "{}".into());
        state.modal_fields.insert("graphql.introspecting".into(), "1".into());
        state = edit_op(4, state, json!({ "op": "graphql-clear" }));
        assert!(!state.modal_fields.contains_key("graphql.schema"));
        assert!(!state.modal_fields.contains_key("graphql.error"));
        assert!(!state.modal_fields.contains_key("graphql.introspecting"));

        // Binary removal resets all part metadata.
        state = edit_op(5, state, json!({ "op": "set-body-type", "kind": "binary" }));
        state.draft["body"] = json!({ "type": "binary", "data": "aGVsbG8=", "fileName": "a.bin", "contentType": "application/pdf" });
        state = edit_op(6, state, json!({ "op": "remove-binary-file" }));
        assert_eq!(state.draft["body"], json!({ "type": "binary", "data": "", "fileName": "", "contentType": "" }));

        // mTLS picker rejects any field outside the PEM whitelist before opening a dialog.
        let before = state.draft.clone();
        state = edit_op(7, state, json!({ "op": "pick-mtls-file", "field": "auth.token" }));
        state = edit_op(8, state, json!({ "op": "pick-mtls-file", "field": "body.content" }));
        assert_eq!(state.draft, before);
        assert!(state.error.is_none(), "rejected fields must not invoke the native picker");
    }

    #[test]
    fn form_data_kind_flips_clear_file_metadata_and_run_assertions_skip_expect_rows() {
        let mut state = state_with(json!({
            "id": "r1",
            "body": { "type": "formData", "items": [
                { "id": "b1", "key": "f", "value": "", "enabled": true, "file": false, "fileName": "", "contentType": "", "type": "text" }
            ] },
        }));
        state = smol::block_on(apply(1, state, Intent::SetRowField("body".into(), "b1".into(), "type".into(), "file".into())));
        let row = &state.draft["body"]["items"][0];
        assert_eq!(row["type"], "file");
        assert_eq!(row["file"], true);
        assert_eq!(row["value"], "");
        assert_eq!(row["fileName"], "");
        assert_eq!(row["contentType"], "");
        // Legacy expression rows still evaluate with expression as name.
        let tests = run_assertions(draft_with_legacy_assertion(), 200, 10, "{\"ok\":true}", None);
        assert_eq!(tests.len(), 1);
        assert_eq!(tests[0]["name"], "status == 200");
        assert_eq!(tests[0]["ok"], true);
    }

    fn draft_with_legacy_assertion() -> &'static Value {
        use std::sync::OnceLock;
        static DRAFT: OnceLock<Value> = OnceLock::new();
        DRAFT.get_or_init(|| json!({
            "assertions": [{ "id": "a1", "expression": "status == 200", "enabled": true }]
        }))
    }
}

#[cfg(test)]
mod p1_p2_regression_tests {
    use super::*;
    use crate::state::{Intent, OpenTab};
    use crate::ui::context_menu::ContextMenuTarget;

    fn case_state() -> WorkspaceSnapshot {
        let mut state = WorkspaceSnapshot::default();
        state.snapshot["cases"] = json!([{
            "id": "k1", "name": "登录用例",
            "request": { "id": "r1", "name": "登录", "method": "POST", "url": "https://api.test/old" }
        }]);
        state.snapshot["collections"] = json!([{ "id": "col-default", "name": "默认集合", "items": [] }]);
        state.tabs.push(OpenTab {
            id: "case:k1".into(), kind: "case".into(), name: "登录用例".into(),
            method: "POST".into(), dirty: true, frozen: false,
        });
        state.active_tab = Some("case:k1".into());
        state.draft = json!({ "id": "r1", "name": "登录", "method": "POST", "url": "https://api.test/new" });
        state
    }

    #[test]
    fn cmd_s_on_case_tab_writes_case_request_not_collections() {
        let state = smol::block_on(apply(1, case_state(), Intent::SaveRequest));
        assert_eq!(state.snapshot["cases"][0]["request"]["url"], "https://api.test/new");
        assert_eq!(state.snapshot["cases"][0]["request"]["updatedAt"], 0);
        assert_eq!(state.snapshot["collections"][0]["items"].as_array().map(Vec::len), Some(0));
        assert!(!state.tabs[0].dirty);
        assert!(state.toast.as_ref().and_then(|t| t["text"].as_str()).is_some_and(|t| t.contains("用例已保存")));
    }

    #[test]
    fn cmd_s_on_history_and_revision_tabs_is_a_noop() {
        for kind in ["history", "revision"] {
            let mut state = case_state();
            state.tabs[0].kind = kind.into();
            let before = state.snapshot.clone();
            let next = smol::block_on(apply(1, state, Intent::SaveRequest));
            assert_eq!(next.snapshot, before, "{kind} tab must never write collections");
        }
    }

    #[test]
    fn frozen_tab_cannot_be_renamed() {
        let mut state = case_state();
        state.tabs[0].frozen = true;
        let next = smol::block_on(apply(1, state, Intent::BeginTabRename("case:k1".into())));
        assert!(next.renaming_tab.is_none());
        assert_eq!(next.tabs[0].name, "登录用例");
    }

    #[test]
    fn merge_worker_result_keeps_aligned_log_times_and_sources() {
        let mut state = WorkspaceSnapshot {
            logs: vec!["a".into(), "b".into()],
            log_times: vec![1, 2],
            log_sources: vec!["http".into(), "http".into()],
            ..Default::default()
        };
        let result = WorkspaceSnapshot {
            logs: vec!["a".into(), "b".into(), "ws frame".into()],
            log_times: vec![1, 2, 987],
            log_sources: vec!["http".into(), "http".into(), "ws".into()],
            ..Default::default()
        };
        let base = WorkspaceSnapshot::default();
        merge_worker_result(&mut state, &base, &result);
        assert_eq!(state.logs.len(), 3);
        assert_eq!(state.log_times, vec![1, 2, 987]);
        assert_eq!(state.log_sources, vec!["http", "http", "ws"]);
    }

    #[test]
    fn debounced_mode_flags_dirty_without_serializing_then_flushes() {
        let mut state = WorkspaceSnapshot::default();
        state.loaded = true;
        state.disk_base = Some(state.snapshot.clone());
        let next = smol::block_on(apply_inner(1, state, Intent::SetUrl("https://api.test/x".into()), PersistMode::Debounced));
        assert!(next.autosave_dirty, "debounced mode must mark dirty");
        assert_eq!(next.disk_base, Some(next.snapshot.clone()), "no disk write before debounce flush");
        let flushed = smol::block_on(apply_inner(2, next, Intent::FlushAutosave, PersistMode::Debounced));
        assert!(!flushed.autosave_dirty);
    }

    #[test]
    fn pure_ui_intents_do_not_mark_snapshot_dirty() {
        assert!(!intent_touches_snapshot(&Intent::SetView("history".into())));
        assert!(!intent_touches_snapshot(&Intent::SetContextMenuHighlight(Some(0))));
        assert!(intent_touches_snapshot(&Intent::SetUrl("https://api.test".into())));
        assert!(intent_touches_snapshot(&Intent::CommitTabRename));
    }

    #[test]
    fn context_menu_state_is_single_sourced_and_clamped_to_viewport() {
        let target = ContextMenuTarget::MethodPicker { current: "GET".into() };
        let menu = smol::block_on(apply(1, WorkspaceSnapshot::default(),
            Intent::OpenContextMenu(Box::new(target), 99999., 99999.)));
        assert!(menu.context_menu_open);
        let open = menu.context_menu.as_ref().expect("menu in snapshot");
        let (w, h) = current_viewport();
        assert!(open.x <= w - 112. - 8. && open.y <= h - 224. - 8.);
        let highlighted = smol::block_on(apply(2, menu, Intent::SetContextMenuHighlight(Some(3))));
        assert_eq!(highlighted.context_menu.as_ref().and_then(|m| m.highlight), Some(3));
        let closed = smol::block_on(apply(3, highlighted, Intent::CloseContextMenu));
        assert!(!closed.context_menu_open);
        assert!(closed.context_menu.is_none());
    }

    #[test]
    fn drag_hover_and_response_line_window_are_exposed_and_clamped() {
        let s1 = smol::block_on(apply(1, WorkspaceSnapshot::default(), Intent::BeginDrag("req:r1".into())));
        assert_eq!(s1.dragging.as_deref(), Some("req:r1"));
        let s2 = smol::block_on(apply(2, s1, Intent::SetDragHover(Some("req:r2".into()))));
        assert!(crate::ui::sidebar::drag_row_opacity(&s2, "req:r1") < 1.);
        assert!(crate::ui::sidebar::drag_insertion_line(&s2, "req:r2"));
        let s3 = smol::block_on(apply(3, s2, Intent::DropOn("req:r2".into())));
        assert!(s3.dragging.is_none() && s3.drag_hover.is_none());
        let s4 = smol::block_on(apply(4, s3, Intent::ScrollResponseLines(9999, 3000)));
        assert_eq!(s4.response_line_offset, 3000 - crate::ui::response::RESPONSE_WINDOW_LINES);
        let s5 = smol::block_on(apply(5, s4, Intent::ScrollResponseLines(-9999, 3000)));
        assert_eq!(s5.response_line_offset, 0);
        assert_eq!(crate::ui::response::response_line_window(0, 3000), (0, 200));
    }

    #[test]
    fn response_view_switching_preserves_raw_body_and_resets_line_window() {
        let raw = "{\"context_length\":32768,\"data\":[{\"text\":\"hello\\nworld\"}]}";
        let mut state = WorkspaceSnapshot { response: Some(json!({ "body": raw, "bodyKind": "json" })), ..Default::default() };
        for mode in ["raw", "pretty", "tree", "raw"] {
            state = smol::block_on(apply(1, state, Intent::ScrollResponseLines(400, 1000)));
            assert!(state.response_line_offset > 0);
            state = smol::block_on(apply(2, state, Intent::SetModalField("response.view".into(), mode.into())));
            assert_eq!(state.response_line_offset, 0);
            assert_eq!(state.response.as_ref().and_then(|r| r.get("body")).and_then(Value::as_str), Some(raw));
            assert_eq!(state.modal_fields.get("response.view").map(String::as_str), Some(mode));
        }
    }

    #[test]
    fn published_snapshot_is_shared_by_arc() {
        let mut workspace = Workspace::start();
        let a = workspace.snapshot();
        let b = workspace.snapshot();
        assert!(Arc::ptr_eq(&a, &b), "render must share the published Arc, not deep clone");
        workspace.close();
    }

    #[test]
    fn generated_ids_never_collide_with_preloaded_entities() {
        let mut state = WorkspaceSnapshot {
            generation: 7,
            snapshot: json!({
                "collections": [{ "id": "col-default", "name": "默认", "items": [
                    { "id": "req-new-7", "name": "已有请求", "method": "GET" }
                ]}],
                "environments": [{ "id": "env-7", "name": "已有环境" }],
                "dataModels": [{ "id": "model-7", "name": "已有模型" }],
                "docPages": [{ "id": "doc-7", "title": "已有文档" }],
                "scenarios": [{ "id": "scenario-7", "name": "已有场景", "steps": [] }],
                "suites": [{ "id": "suite-7", "name": "已有套件", "items": [] }],
                "projectId": "default"
            }),
            ..Default::default()
        };

        state = smol::block_on(apply(
            7,
            state,
            Intent::EnvOp(json!({ "op": "create", "name": "新环境" })),
        ));
        state = smol::block_on(apply(
            7,
            state,
            Intent::ModelOp(json!({ "op": "create", "name": "新模型" })),
        ));
        state = smol::block_on(apply(
            7,
            state,
            Intent::DocOp(json!({ "op": "create", "title": "新文档" })),
        ));
        state = smol::block_on(apply(
            7,
            state,
            Intent::ScenarioOp(json!({ "op": "create", "name": "新场景" })),
        ));
        state = smol::block_on(apply(
            7,
            state,
            Intent::SuiteOp(json!({ "op": "create", "name": "新套件" })),
        ));
        state = smol::block_on(apply(7, state, Intent::NewRequest));

        let unique_count = |rows: &Value| {
            let ids: std::collections::HashSet<_> = rows
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|row| row["id"].as_str())
                .collect();
            (ids.len(), rows.as_array().unwrap().len())
        };
        for (name, rows) in [
            ("environments", &state.snapshot["environments"]),
            ("dataModels", &state.snapshot["dataModels"]),
            ("docPages", &state.snapshot["docPages"]),
            ("scenarios", &state.snapshot["scenarios"]),
            ("suites", &state.snapshot["suites"]),
        ] {
            let (unique, total) = unique_count(rows);
            assert_eq!(unique, total, "{name} contains a duplicate generated id");
        }
        let request_ids: std::collections::HashSet<_> = state.snapshot["collections"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|collection| collection["items"].as_array().into_iter().flatten())
            .filter_map(|request| request["id"].as_str())
            .collect();
        let request_count = state.snapshot["collections"]
            .as_array()
            .unwrap()
            .iter()
            .map(|collection| collection["items"].as_array().map(Vec::len).unwrap_or(0))
            .sum::<usize>();
        assert_eq!(request_ids.len(), request_count);
    }

    #[test]
    fn request_creation_duplicate_and_unsaved_save_use_unique_ids() {
        let mut state = WorkspaceSnapshot {
            generation: 7,
            snapshot: json!({
                "collections": [{ "id": "col-7", "name": "集合", "items": [{
                    "id": "req-7", "name": "原始", "method": "GET", "url": "https://old.test"
                }] }],
                "environments": [], "settings": {}
            }),
            draft: json!({ "id": "", "name": "未保存", "method": "POST", "url": "https://new.test" }),
            ..Default::default()
        };

        state = smol::block_on(apply(
            7,
            state,
            Intent::CollectionOp(json!({ "op": "duplicate-request", "id": "req-7" })),
        ));
        let ids: std::collections::HashSet<_> = state.snapshot["collections"][0]["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| row["id"].as_str())
            .collect();
        assert_eq!(ids.len(), 2, "duplicating req-7 must not reuse its own id");
        assert_eq!(
            state.snapshot["collections"][0]["items"][0]["name"],
            "原始"
        );

        state = smol::block_on(apply(7, state, Intent::SaveRequest));
        let rows = state.snapshot["collections"][0]["items"].as_array().unwrap();
        assert_eq!(rows[0]["url"], "https://old.test", "saving must not overwrite req-7");
        assert!(rows.iter().any(|row| row["url"] == "https://new.test"));
        let ids: std::collections::HashSet<_> = rows.iter()
            .filter_map(|row| row["id"].as_str())
            .collect();
        assert_eq!(ids.len(), rows.len());

        state.generation = 8;
        state.snapshot["collections"].as_array_mut().unwrap().push(json!({
            "id": "col-8",
            "name": "已有集合",
            "items": [{
                "id": "req-8", "name": "已有请求", "method": "GET", "url": "https://eight.test"
            }]
        }));
        state = smol::block_on(apply(
            8,
            state,
            Intent::CollectionOp(json!({
                "op": "create-collection", "name": "第二集合"
            })),
        ));
        let second_collection_id = state.snapshot["collections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == "第二集合")
            .and_then(|row| row["id"].as_str())
            .unwrap()
            .to_string();
        assert_eq!(second_collection_id, "col-8-2");
        state.generation = 8;
        state = smol::block_on(apply(
            8,
            state,
            Intent::CollectionOp(json!({
                "op": "create-request", "collectionId": second_collection_id, "name": "新请求"
            })),
        ));
        let collection_ids: std::collections::HashSet<_> = state.snapshot["collections"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| row["id"].as_str())
            .collect();
        assert_eq!(collection_ids.len(), state.snapshot["collections"].as_array().unwrap().len());
        let request_ids: std::collections::HashSet<_> = state.snapshot["collections"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|collection| collection["items"].as_array().into_iter().flatten())
            .filter_map(|row| row["id"].as_str())
            .collect();
        assert!(request_ids.contains("req-8"));
        assert!(
            request_ids.contains("req-8-2"),
            "unexpected request ids: {request_ids:?}"
        );
    }

    #[test]
    fn add_row_intents_never_reuse_preloaded_or_existing_ids() {
        let mut state = WorkspaceSnapshot::default();
        state.draft["headers"] = json!([
            { "id": "row-1", "key": "Authorization", "value": "Bearer test", "enabled": true }
        ]);
        state.draft["query"] = json!([
            { "id": "row-1", "key": "page", "value": "1", "enabled": true }
        ]);
        state.draft["body"] = json!({
            "type": "formData",
            "items": [{ "id": "row-1", "key": "file", "value": "v", "enabled": true }]
        });
        state.draft["assertions"] = json!([
            { "id": "row-1", "expression": "status == 200", "enabled": true }
        ]);

        for intent in [
            Intent::AddRow("headers".into(), "row".into()),
            Intent::AddRow("headers".into(), "row".into()),
            Intent::AddRow("query".into(), "row".into()),
            Intent::AddRow("body".into(), "formData".into()),
            Intent::AddRow("assertions".into(), "row".into()),
            Intent::AddRowWithValues("headers".into(), "Accept".into(), "application/json".into()),
            Intent::AddRowWithValues("query".into(), "limit".into(), "10".into()),
            Intent::AddRowWithValues("body".into(), "name".into(), "value".into()),
            Intent::AddRowWithValues("assertions".into(), "".into(), "status == 201".into()),
        ] {
            state = smol::block_on(apply(1, state, intent));
        }

        for rows in [
            &state.draft["headers"],
            &state.draft["query"],
            &state.draft["body"]["items"],
            &state.draft["assertions"],
        ] {
            let rows = rows.as_array().unwrap();
            let ids: std::collections::HashSet<_> = rows
                .iter()
                .filter_map(|row| row["id"].as_str())
                .collect();
            assert_eq!(ids.len(), rows.len(), "duplicate row id in {rows:?}");
        }
    }
}

#[cfg(test)]
mod folder_scope_tests {
    use super::*;
    use crate::state::Intent;

    #[test]
    fn folder_config_auth_overrides_collection_auth_and_scripts_round_trip() {
        let mut state = WorkspaceSnapshot { snapshot: json!({
            "collections": [{
                "id": "c1",
                "name": "集合",
                "auth": { "type": "bearer", "token": "collection-token" },
                "items": [
                    { "id": "r-parent", "name": "父请求", "folder": "父", "auth": { "type": "inherit" } },
                    { "id": "r-child", "name": "子请求", "folder": "父/子", "auth": { "type": "inherit" } },
                    { "id": "r-none", "name": "关闭", "folder": "公开", "auth": { "type": "inherit" } },
                ]
            }],
            "environments": [],
            "settings": {},
        }), ..Default::default() };
        let set = |state: WorkspaceSnapshot, path: &str, auth: Value| -> WorkspaceSnapshot {
            let payload = json!({
                "op": "set-folder-config",
                "collectionId": "c1",
                "path": path,
                "auth": auth,
                "preScript": "pre(parent);",
                "postScript": "post(parent);",
            });
            smol::block_on(apply(1, state, Intent::CollectionOp(payload)))
        };
        state = set(state, " 父 / 子 ", json!({ "type": "apiKey", "key": "X-Key", "value": "v", "location": "header" }));
        let configs = state.snapshot["collections"][0]["folderConfigs"].as_object().unwrap();
        assert_eq!(configs.len(), 1);
        let config = &configs["父/子"];
        assert_eq!(config["auth"]["key"], "X-Key");
        assert_eq!(config["preScript"], "pre(parent);");
        assert_eq!(config["postScript"], "post(parent);");

        // Deepest folder auth wins over collection; explicit none disables it;
        // unrelated folders still inherit the collection.
        let parent = collection_auth_for_draft(&state, &json!({ "id": "r-parent", "folder": "父", "auth": { "type": "inherit" } }));
        assert_eq!(parent["auth"]["type"], "bearer");
        let child = collection_auth_for_draft(&state, &json!({ "id": "r-child", "folder": "父/子", "auth": { "type": "inherit" } }));
        assert_eq!(child["auth"]["type"], "apiKey");
        state = set(state, "公开", json!({ "type": "none" }));
        let none = collection_auth_for_draft(&state, &json!({ "id": "r-none", "folder": "公开", "auth": { "type": "inherit" } }));
        assert_eq!(none["auth"]["type"], "none");

        // Saving `inherit` with scripts removed removes the override entirely;
        // removing the last config also removes the `folderConfigs` object.
        let clear = |state: WorkspaceSnapshot, path: &str| -> WorkspaceSnapshot {
            let payload = json!({
                "op": "set-folder-config",
                "collectionId": "c1",
                "path": path,
                "auth": Value::Null,
                "preScript": "",
                "postScript": "",
            });
            smol::block_on(apply(1, state, Intent::CollectionOp(payload)))
        };
        state = clear(state, "父/子");
        if let Some(configs) = state.snapshot["collections"][0].get("folderConfigs").and_then(Value::as_object) {
            assert!(configs.get("父/子").is_none());
        }
        state = clear(state, "父");
        state = clear(state, "公开");
        assert!(state.snapshot["collections"][0].get("folderConfigs").is_none());
    }

    #[test]
    fn scoped_variable_resolution_follows_folder_collection_env_data_local() {
        let state = WorkspaceSnapshot { snapshot: json!({
            "globals": [{ "id": "g1", "key": "host", "value": "global" }, { "id": "g2", "key": "onlyGlobal", "value": "g" }],
            "localVariables": [{ "id": "l1", "key": "localOnly", "value": "l" }],
            "collections": [{
                "id": "c1",
                "name": "集合",
                "variables": [{ "id": "cv", "key": "host", "value": "collection" }],
                "folderConfigs": {
                    "父": { "variables": [{ "id": "fv", "key": "folderOnly", "value": "parent" }] },
                    "父/子": { "variables": [{ "id": "cfv", "key": "host", "value": "folder-child" }] },
                },
                "items": [{ "id": "r1", "name": "r", "folder": "父/子" }]
            }],
            "environments": [{ "id": "e1", "name": "env", "variables": [{ "id": "ev", "key": "host", "value": "env" }] }],
            "activeEnvironmentId": "e1",
            "settings": {},
        }), ..Default::default() };
        let request = json!({ "id": "r1", "folder": "父/子" });
        let mut vars = scoped_variables(&state, &request);
        assert_eq!(vars.get("host").map(String::as_str), Some("env"));
        assert_eq!(vars.get("folderOnly").map(String::as_str), Some("parent"));
        assert_eq!(vars.get("onlyGlobal").map(String::as_str), Some("g"));

        vars.insert("host".into(), "data".into());
        let data_state = state.clone();
        let mut with_data = data_state;
        with_data.draft = request.clone();
        assert_eq!(
            scoped_variables(&with_data, &request).get("host").map(String::as_str),
            Some("env"),
            "request.variables is not stored in the draft by this helper"
        );

        let previews = scoped_variable_previews(&state, &request);
        let host = previews.iter().find(|preview| preview.key == "host").unwrap();
        assert_eq!(host.source, VariableSource::Environment);
        assert_eq!(host.value, "env");
        assert!(previews.iter().any(|preview| preview.key == "localOnly" && preview.source == VariableSource::Local));
    }
}

#[cfg(test)]
mod mtls_p12_tests {
    use super::*;

    fn p12_state(bytes: &[u8], pass: &str) -> WorkspaceSnapshot {
        WorkspaceSnapshot {
            draft: json!({
                "auth": {
                    "type": "mtls",
                    "passphrase": pass,
                    "p12Base64": base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes)
                }
            }),
            ..Default::default()
        }
    }

    #[test]
    fn p12_pick_and_validate_helpers_enforce_passphrase_and_surface_errors() {
        let der: &[u8] = include_bytes!("../../reqora-core/src/service/testdata/mtls_pbes2_aes256.p12");

        let mut ok = WorkspaceSnapshot {
            draft: p12_state(der, "secret123").draft,
            ..Default::default()
        };
        assert!(validate_mtls_p12_draft(&ok).is_ok());
        apply_p12_bytes_to_state(&mut ok, der);
        assert!(ok.error.is_none(), "valid P12 should clear errors");
        assert!(
            ok.modal_fields["mtls.p12.status"].contains("成功")
                || ok.modal_fields["mtls.p12.status"].contains("decoded")
        );

        let mut wrong = p12_state(der, "bad-password");
        assert!(validate_mtls_will_fail(&mut wrong));

        let mut corrupt = p12_state(b"not a p12 der file", "");
        apply_p12_bytes_to_state(&mut corrupt, b"not a p12 der file");
        assert!(corrupt.error.as_deref().unwrap_or("").contains("PKCS#12"));
        assert!(!corrupt.error.as_deref().unwrap_or("").contains("private key"));
    }

    fn validate_mtls_will_fail(s: &mut WorkspaceSnapshot) -> bool {
        match validate_mtls_p12_draft(s) {
            Ok(()) => false,
            Err(detail) => {
                s.error = Some(
                    localized_error(s, "request.editor.mtls.p12Failed").replace("{error}", &detail),
                );
                s.error.as_deref().unwrap_or("").contains("口令") || s.error.as_deref().unwrap_or("").contains("password")
            }
        }
    }
}
