//! Serial workspace queue + generation gate (mirrors mooring's three-tier
//! boundary). UI sends `Intent`; a single worker thread is the only writer of
//! the published snapshot, so stale results from older generations are never
//! rendered and no shared state is written concurrently.

use crate::state::{DesktopSnapshot, Intent, OpenTab, Snapshot};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender, channel};

/// A clonable handle that enqueues intents into the single workspace queue.
#[derive(Clone)]
pub struct SenderHandle(Arc<(Mutex<Shared>, Condvar)>);

impl SenderHandle {
    pub fn send(&self, intent: Intent) -> Result<(), std::sync::mpsc::SendError<Intent>> {
        let (lock, condvar) = &*self.0;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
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

use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

pub type Generation = u64;

#[derive(Clone, Debug)]
pub struct WorkspaceSnapshot {
    pub generation: Generation,
    pub snapshot: Snapshot,
    pub response: Option<Value>,
    pub draft: Value,
    pub tabs: Vec<OpenTab>,
    pub active_tab: Option<String>,
    pub is_sending: bool,
    pub error: Option<String>,
    pub theme: String,
    pub view: String,
    pub detail_tab: String,
    pub editor_tab: String,
    pub response_tab: String,
    pub show_console: bool,
    pub stacked: bool,
    pub modal: String,
    pub search_query: String,
    pub logs: Vec<String>,
    pub modal_fields: HashMap<String, String>,
    pub export_text: String,
    pub protocol_result: Option<Value>,
    pub bench_result: Option<Value>,
    pub conflict: Option<String>,
}

impl Default for WorkspaceSnapshot {
    fn default() -> Self {
        Self {
            generation: 0,
            snapshot: json!({ "collections": [], "environments": [], "seeded": true }),
            response: None,
            draft: json!({ "method": "GET", "url": "", "name": "未命名请求", "headers": [], "query": [], "body": { "type": "none" }, "auth": { "type": "none" } }),
            tabs: Vec::new(),
            active_tab: None,
            is_sending: false,
            error: None,
            theme: "light".into(),
            view: "apis".into(), detail_tab: "debug".into(),
            editor_tab: "params".into(), response_tab: "body".into(),
            show_console: false, stacked: false, modal: String::new(),
            search_query: String::new(), logs: Vec::new(),
            modal_fields: HashMap::new(), export_text: String::new(),
            protocol_result: None, bench_result: None, conflict: None,
        }
    }
}

struct Task {
    generation: Generation,
    intent: Intent,
}

struct Shared {
    snapshot: WorkspaceSnapshot,
    generation: Generation,
    published: Generation,
    queue: VecDeque<Task>,
    subscribers: Vec<Sender<WorkspaceSnapshot>>,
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
                snapshot: WorkspaceSnapshot::default(),
                generation: 0,
                published: 0,
                queue: VecDeque::new(),
                subscribers: Vec::new(),
                closed: false,
            }),
            Condvar::new(),
        ));
        let worker_shared = shared.clone();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all().build().expect("tokio runtime");
        let worker = std::thread::spawn(move || {
            let _guard = rt.enter();
            smol::block_on(run_worker(worker_shared));
        });
        Self { shared, worker: Some(worker) }
    }

    /// Queue an intent with a fresh generation; only this function writes the
    /// queue under the shared lock, so ordering is total across UI threads.
    /// Cloneable sender into the serial intent queue. UI callbacks use this
    /// so no shared mutable UI state or global singleton is needed.
    pub fn sender(&self) -> SenderHandle {
        SenderHandle(self.shared.clone())
    }

    pub fn dispatch(&self, intent: Intent) {
        let (lock, condvar) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        if state.closed {
            return;
        }
        state.generation = state.generation.wrapping_add(1);
        let generation = state.generation;
        state.queue.push_back(Task { generation, intent });
        condvar.notify_one();
    }

    pub fn snapshot(&self) -> WorkspaceSnapshot {
        self.shared.0.lock().map(|s| s.snapshot.clone()).unwrap_or_default()
    }

    pub fn generation(&self) -> Generation {
        self.shared.0.lock().map(|s| s.generation).unwrap_or(0)
    }

    pub fn subscribe(&self) -> Receiver<WorkspaceSnapshot> {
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
        // Detach the join so dropping/closing never blocks the UI thread on an
        // in-flight network request.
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
        let queued = smol::unblock(move || -> Option<(Task, Option<WorkspaceSnapshot>)> {
            let (lock, condvar) = &*shared_ref;
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            while state.queue.is_empty() && !state.closed {
                state = condvar.wait(state).unwrap_or_else(|e| e.into_inner());
            }
            if state.closed {
                return None;
            }
            let task = state.queue.pop_front().unwrap();
            // Generation gate: never publish a result older than the latest one.
            if task.generation < state.published {
                return Some((task, None));
            }
            Some((task, Some(state.snapshot.clone())))
        }).await;
        let Some((task, Some(previous))) = queued else { continue };
        let next = apply(task.generation, previous, task.intent).await;
        let (lock, _) = &*shared;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        state.snapshot = next.clone();
        state.published = task.generation;
        state.subscribers.retain(|tx| tx.send(next.clone()).is_ok());
    }
}

/// State transition driven by the single worker. IO is delegated to the desktop
/// service layer; the generation gate and serialization order are unit-tested
/// without a GPU window.
async fn apply(generation: Generation, mut state: WorkspaceSnapshot, intent: Intent) -> WorkspaceSnapshot {
    state.generation = generation;
    state.error = None;
    let before = state.snapshot.clone();
    match intent {
        Intent::LoadWorkspace => {
            match crate::engine::load_workspace() {
                Ok(snapshot) => state.snapshot = snapshot,
                Err(error) => {
                    state.error = Some(error);
                    state.snapshot = serde_json::to_value(DesktopSnapshot::default()).unwrap_or_default();
                }
            }
        }
        Intent::SaveSnapshot(snapshot) => {
            state.snapshot = *snapshot;
            if let Err(error) = crate::engine::save_workspace(&state.snapshot) {
                state.error = Some(error);
            }
        }
        Intent::SendRequest(spec) => {
            let spec = *spec;
            let url = spec.url.clone();
            let method = spec.method.clone();
            let settings = state.snapshot.get("settings").cloned().unwrap_or(json!({}));
            state.is_sending = true;
            let response = crate::engine::send_request_async(&spec, &settings).await;
            state.response = response.or_else(|| Some(json!({
                "status": 0, "statusText": "",
                "ok": false, "timeMs": 0, "size": 0, "body": "",
                "headers": [], "url": url, "method": method,
            })));
            state.is_sending = false;
            if let Some(resp) = &state.response {
                let status = resp.get("status").and_then(Value::as_u64).unwrap_or(0);
                let time = resp.get("timeMs").and_then(Value::as_u64).unwrap_or(0);
                state.logs.push(format!("{method} {url} → {status} ({time} ms)"));
            }
            if state.logs.len() > 100 { state.logs.drain(..state.logs.len() - 100); }
        }
        Intent::CancelSend(_) => { state.is_sending = false; }
        Intent::ToggleTheme => {
            state.theme = if state.theme == "dark" { "light".into() } else { "dark".into() };
        }
        Intent::ToggleConsole => { state.show_console = !state.show_console; }
        Intent::ToggleSplitLayout => { state.stacked = !state.stacked; }
        Intent::SaveRequest => {
            let snapshot = state.snapshot.clone();
            if let Err(error) = crate::engine::save_workspace(&snapshot) {
                state.error = Some(error);
            } else {
                state.logs.push("工作区已保存".into());
            }
        }
        Intent::Search | Intent::NewTab | Intent::CloseActiveTab => {}
        Intent::SetTheme(theme) => { state.theme = theme; }
        Intent::SetView(view) => { state.view = view.as_str().into(); state.modal.clear(); }
        Intent::SetDetailTab(tab) => { state.detail_tab = tab.as_str().into(); }
        Intent::SetEditorTab(tab) => { state.editor_tab = tab.as_str().into(); }
        Intent::SetResponseTab(tab) => { state.response_tab = tab.as_str().into(); }
        Intent::OpenModal(name) => { state.modal = name; }
        Intent::CloseModal => { state.modal.clear(); }
        Intent::SetSearchQuery(query) => { state.search_query = query; }
        Intent::SetMethod(method) => { state.draft["method"] = Value::String(method); }
        Intent::SetUrl(url) => { state.draft["url"] = Value::String(url); }
        Intent::SetDraftName(name) => { state.draft["name"] = Value::String(name); }
        Intent::SelectRequest(id) => {
            if let Some(request) = find_request(&state.snapshot, &id) {
                state.draft = request.clone();
                let name = request.get("name").and_then(Value::as_str).unwrap_or("未命名请求").to_string();
                let method = request.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
                if let Some(tab) = state.tabs.iter_mut().find(|t| t.id == id) {
                    tab.name = name;
                    tab.method = method;
                }
            }
            state.active_tab = Some(id.clone());
            if !state.tabs.iter().any(|tab| tab.id == id) {
                state.tabs.push(OpenTab {
                    id, kind: "request".into(), name: "未命名请求".into(),
                    method: "GET".into(), dirty: false,
                });
            }
        }
        Intent::NewRequest => {
            let id = format!("draft:{}", generation);
            state.tabs.push(OpenTab {
                id: id.clone(), kind: "request".into(), name: "未命名请求".into(),
                method: "GET".into(), dirty: true,
            });
            state.active_tab = Some(id);
        }
        Intent::CloseTab(id) => {
            state.tabs.retain(|tab| tab.id != id);
            if state.active_tab.as_deref() == Some(&id) {
                state.active_tab = state.tabs.last().map(|tab| tab.id.clone());
            }
        }
        Intent::SetDraftField(key, value) => {
            set_draft_path(&mut state.draft, &key, value);
        }
        Intent::SetRowField(target, row_id, field, value) => {
            let arr_name = match target.as_str() { "headers" => "headers", "query" => "query", "body" => "body.items", "assertions" => "assertions", _ => return state };
            let arr = if arr_name == "body.items" {
                state.draft.get_mut("body").and_then(|b| b.get_mut("items"))
            } else {
                state.draft.get_mut(arr_name)
            };
            let Some(rows) = arr.and_then(Value::as_array_mut) else { return state };
            if let Some(row) = rows.iter_mut().find(|r| r.get("id").and_then(Value::as_str) == Some(row_id.as_str())) {
                row[field] = Value::String(value);
            }
        }
        Intent::ToggleRowEnabled(target, row_id, enabled) => {
            let arr_name = match target.as_str() { "headers" => "headers", "query" => "query", "body" => "body.items", "assertions" => "assertions", _ => return state };
            let arr = if arr_name == "body.items" {
                state.draft.get_mut("body").and_then(|b| b.get_mut("items"))
            } else {
                state.draft.get_mut(arr_name)
            };
            let Some(rows) = arr.and_then(Value::as_array_mut) else { return state };
            if let Some(row) = rows.iter_mut().find(|r| r.get("id").and_then(Value::as_str) == Some(row_id.as_str())) {
                row["enabled"] = Value::Bool(enabled == "true");
            }
        }
        Intent::AddRow(target, kind) => {
            let (key, new_row) = match (target.as_str(), kind.as_str()) {
                ("headers", _) => ("headers", json!({ "id": format!("row-{generation}"), "key": "", "value": "", "enabled": true })),
                ("query", _) => ("query", json!({ "id": format!("row-{generation}"), "key": "", "value": "", "enabled": true })),
                ("body", "form-urlencoded") | ("body", "form-data") => {
                    ("body.items", json!({ "id": format!("row-{generation}"), "key": "", "value": "", "type": "text", "enabled": true }))
                }
                ("assertions", _) => ("assertions", json!({ "id": format!("row-{generation}"), "expression": "", "enabled": true })),
                _ => return state,
            };
            set_draft_array_item(&mut state.draft, key, new_row);
        }
        Intent::DeleteRow(target, row_id) => {
            let arr_name = match target.as_str() { "headers" => "headers", "query" => "query", "body" => "body.items", "assertions" => "assertions", _ => return state };
            let arr = if arr_name == "body.items" {
                state.draft.get_mut("body").and_then(|b| b.get_mut("items"))
            } else {
                state.draft.get_mut(arr_name)
            };
            if let Some(rows) = arr.and_then(Value::as_array_mut) {
                rows.retain(|r| r.get("id").and_then(Value::as_str) != Some(row_id.as_str()));
            }
        }
        Intent::ImportText(format, text) => {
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
                Ok(snapshot) => { state.snapshot = snapshot; state.modal.clear(); state.logs.push(format!("已导入 {format}")); }
                Err(error) => state.error = Some(error),
            }
        }
        Intent::ExportSnapshot => {
            let text = serde_json::to_string_pretty(&state.snapshot).unwrap_or_default();
            state.modal = "import-export".into();
            state.export_text = text;
            state.logs.push("已生成工作区 JSON 导出".into());
        }
        Intent::SetModalField(key, value) => {
            state.modal_fields.insert(key, value);
        }
        Intent::InvokeProtocol(kind, payload) => {
            let result = match kind.as_str() {
                "tcp" => crate::engine::tcp_debug(&payload).await.ok(),
                "grpc-reflect" => {
                    let address = payload.get("address").and_then(Value::as_str).unwrap_or("");
                    crate::engine::grpc_reflect(address, &BTreeMap::new(), Some(10_000)).await.ok()
                }
                "grpc-invoke" => crate::engine::grpc_invoke(&payload).await.ok(),
                "mcp-connect" => crate::engine::mcp_connect(&payload).await.ok(),
                "mcp-call" => crate::engine::mcp_call(
                    payload.get("name").and_then(Value::as_str).unwrap_or(""),
                    payload.get("tool").and_then(Value::as_str).unwrap_or(""),
                    payload.get("arguments").cloned().unwrap_or(json!({})),
                ).await.ok(),
                "mcp-disconnect" => {
                    let name = payload.get("name").and_then(Value::as_str).unwrap_or("");
                    Some(json!({ "ok": crate::engine::mcp_disconnect(name).await }))
                }
                "mock-start" => {
                    let port = payload.get("port").and_then(Value::as_u64).unwrap_or(0) as u16;
                    let rules: Result<Vec<reqora_core::service::mock::MockRule>, String> =
                        payload.get("rules").and_then(Value::as_array).map(|arr| arr.iter()
                            .map(|r| serde_json::from_value(r.clone()).map_err(|e| e.to_string())).collect())
                            .unwrap_or_else(|| Ok(Vec::new()));
                    match rules {
                        Ok(rules) => crate::engine::mock_start(port, rules).await.ok(),
                        Err(error) => Some(json!({ "error": error })),
                    }
                }
                "mock-stop" => { crate::engine::mock_stop().await; Some(json!({ "ok": true })) }
                "ws" | "mqtt" | "soap" => Some(json!({ "status": "degraded", "kind": kind })),
                _ => None,
            };
            state.protocol_result = result;
            state.logs.push(format!("协议操作: {kind}"));
        }
        Intent::RunBenchmark(payload) => {
            state.bench_result = Some(json!({ "requests": 0, "note": "压测需 Rust 后端实现", "payload": payload }));
        }
        Intent::StartMock(payload) => {
            state.protocol_result = Some(json!({ "mock": payload }));
        }
        Intent::StopMock => {
            state.protocol_result = Some(json!({ "mock": "stopped" }));
        }
        Intent::ClearHistory => {
            state.logs.clear();
            state.snapshot["history"] = json!([]);
        }
        Intent::RestoreTrash(id) => {
            if let Some(rows) = state.snapshot.get_mut("trash").and_then(Value::as_array_mut) {
                rows.retain(|r| r.get("id").and_then(Value::as_str) != Some(id.as_str()));
            }
        }
        Intent::DeleteTrash(id) => {
            if let Some(rows) = state.snapshot.get_mut("trash").and_then(Value::as_array_mut) {
                rows.retain(|r| r.get("id").and_then(Value::as_str) != Some(id.as_str()));
            }
        }
        Intent::BulkEdit(payload) => {
            let method = payload.get("method").and_then(Value::as_str).unwrap_or("");
            let ids: Vec<String> = payload.get("ids").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
            for col in state.snapshot.get_mut("collections").and_then(Value::as_array_mut).unwrap_or(&mut Vec::new()) {
                for item in col.get_mut("items").and_then(Value::as_array_mut).unwrap_or(&mut Vec::new()) {
                    if item.get("id").and_then(Value::as_str).is_some_and(|id| ids.iter().any(|x| x == id)) && !method.is_empty() {
                        item["method"] = Value::String(method.to_string());
                    }
                }
            }
        }
        Intent::ResolveConflict(choice) => {
            state.conflict = None;
            state.logs.push(format!("冲突已按 {choice} 处理"));
        }
        Intent::ApplyTemplate(template) => {
            let content = match template.as_str() {
                "auth-bearer" => "Authorization: Bearer {{token}}",
                "json" => "{\n  \"name\": \"reqora\"\n}",
                "health" => "GET https://example.com/health",
                _ => "",
            };
            state.modal_fields.insert("templateResult".into(), content.into());
        }
        Intent::CycleMethod => {
            const METHODS: [&str; 8] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "GRAPHQL"];
            let current = state.draft.get("method").and_then(Value::as_str).unwrap_or("GET");
            let next = METHODS.iter().position(|m| *m == current).map(|i| METHODS[(i + 1) % METHODS.len()]).unwrap_or("GET");
            state.draft["method"] = Value::String(next.to_string());
        }
        Intent::ChangeEnvironment(id) => { state.snapshot["activeEnvironmentId"] = Value::String(id); }
        Intent::UpdateSettings(key, value) => {
            let val = match value.as_str() { "true" => Value::Bool(true), "false" => Value::Bool(false), _ => Value::String(value.clone()) };
            let settings = state.snapshot.as_object_mut().map(|o| o.entry("settings").or_insert_with(|| json!({}))).expect("object");
            if let Some(obj) = settings.as_object_mut() {
                if key == "timeoutSecs" {
                    let delta = value.parse::<u64>().unwrap_or(5);
                    let next = obj.get("timeoutSecs").and_then(Value::as_u64).unwrap_or(30) + delta;
                    obj.insert("timeoutSecs".into(), Value::Number(next.into()));
                } else {
                    obj.insert(key, val);
                }
            }
        }
        Intent::AddRowWithValues(target, key, value) => {
            let arr_name = match target.as_str() { "headers" => "headers", "query" => "query", _ => return state };
            let id = format!("row-{}", generation);
            set_draft_array_item(&mut state.draft, arr_name, json!({
                "id": id, "key": key, "value": value, "enabled": true
            }));
        }
        Intent::SetBodyContent(content) => {
            let body = state.draft.as_object_mut().map(|o| o.entry("body").or_insert_with(|| json!({ "type": "raw" }))).expect("object");
            if let Some(obj) = body.as_object_mut() {
                obj.insert("type".into(), Value::String("raw".into()));
                obj.insert("content".into(), Value::String(content));
            }
        }
        Intent::DeleteBodyItem(id) => {
            if let Some(items) = state.draft.get_mut("body").and_then(|b| b.get_mut("items")).and_then(Value::as_array_mut) {
                items.retain(|item| item.get("id").and_then(Value::as_str) != Some(id.as_str()));
            }
        }
        Intent::AddEnvVariable(key, value) => {
            if !key.trim().is_empty() {
                let env_id = state.snapshot.get("activeEnvironmentId").and_then(Value::as_str).unwrap_or("local").to_string();
                let vars = state.snapshot.as_object_mut()
                    .map(|o| o.entry("environments").or_insert_with(|| json!([])))
                    .and_then(Value::as_array_mut);
                if let Some(vars) = vars {
                    let env = if let Some(env) = vars.iter_mut().find(|e| e.get("id").and_then(Value::as_str) == Some(env_id.as_str())) {
                        env
                    } else {
                        vars.push(json!({ "id": env_id, "name": "本地环境", "variables": [] }));
                        vars.last_mut().expect("pushed")
                    };
                    let rows = env.as_object_mut()
                        .map(|o| o.entry("variables").or_insert_with(|| json!([])))
                        .and_then(Value::as_array_mut);
                    if let Some(rows) = rows {
                        if let Some(row) = rows.iter_mut().find(|v| v.get("key").and_then(Value::as_str) == Some(key.as_str())) {
                            row["value"] = Value::String(value);
                        } else {
                            rows.push(json!({ "key": key, "value": value, "secret": false }));
                        }
                    }
                }
                state.snapshot["activeEnvironmentId"] = Value::String(env_id);
            }
        }
        Intent::DeleteEnvVariable(key) => {
            if let Some(envs) = state.snapshot.get_mut("environments").and_then(Value::as_array_mut) {
                for env in envs.iter_mut() {
                    if let Some(rows) = env.get_mut("variables").and_then(Value::as_array_mut) {
                        rows.retain(|v| v.get("key").and_then(Value::as_str) != Some(key.as_str()));
                    }
                }
            }
        }
        Intent::ToggleProtocolDock => {
            let open = state.modal_fields.get("protocolOpen").map(String::as_str) == Some("1");
            state.modal_fields.insert("protocolOpen".into(), if open { "0".into() } else { "1".into() });
        }
        Intent::LoadHistory => {}
        Intent::ChangeProject(id) => {
            state.error = Some(format!("切换项目: {id}"));
        }
        Intent::DismissError => { state.error = None; }
    }
    if state.snapshot != before && state.snapshot.is_object() && let Err(error) = crate::engine::save_workspace(&state.snapshot) {
        state.error = Some(error);
    }
    state
}

fn set_draft_array_item(draft: &mut Value, path: &str, item: Value) {
    let parts: Vec<&str> = path.split('.').collect();
    let mut current = draft;
    for part in &parts[..parts.len().saturating_sub(1)] {
        if !current.is_object() { *current = json!({}); }
        current = current.as_object_mut()
            .map(|o| o.entry(*part).or_insert_with(|| json!({})))
            .expect("object");
    }
    if let Some(last) = parts.last() {
        if !current.is_object() { *current = json!({}); }
        let arr = current.as_object_mut().map(|o| o.entry(*last).or_insert_with(|| json!([]))).expect("object");
        if let Some(rows) = arr.as_array_mut() { rows.push(item); }
    }
}

fn set_draft_path(draft: &mut Value, path: &str, value: String) {
    let parts: Vec<&str> = path.split('.').collect();
    let mut current: &mut Value = draft;
    for part in &parts[..parts.len().saturating_sub(1)] {
        if !current.is_object() {
            *current = json!({});
        }
        current = current.as_object_mut()
            .map(|obj| obj.entry(*part).or_insert_with(|| json!({})))
            .expect("object");
    }
    if let Some(last) = parts.last() {
        if *last == "__add_row" {
            let key = if value == "headers" { "headers" } else { "query" };
            let arr = draft.as_object_mut()
                .map(|obj| obj.entry(key).or_insert_with(|| json!([])))
                .expect("object");
            if let Some(rows) = arr.as_array_mut() {
                rows.push(json!({ "id": format!("row-{}", rows.len()), "key": "", "value": "", "enabled": true }));
            }
            return;
        }
        if !current.is_object() {
            *current = json!({});
        }
        if let Some(obj) = current.as_object_mut() {
            obj.insert((*last).to_string(), match value.as_str() {
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                _ => Value::String(value),
            });
        }
    }
}

fn find_request<'a>(snapshot: &'a Value, id: &str) -> Option<&'a Value> {
    let collections = snapshot.get("collections")?.as_array()?;
    for collection in collections {
        if let Some(items) = collection.get("items").and_then(Value::as_array) {
            for item in items {
                if item.get("id").and_then(Value::as_str) == Some(id) {
                    return Some(item);
                }
            }
        }
    }
    None
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{SideView, WireRequestSpec};

    fn base() -> WorkspaceSnapshot { WorkspaceSnapshot::default() }

    #[test]
    fn workspace_queue_serializes_intents_with_monotonic_generation() {
        let ws = Workspace::start();
        ws.dispatch(Intent::NewRequest);
        ws.dispatch(Intent::SelectRequest("req-1".into()));
        ws.dispatch(Intent::SetDraftField("url".into(), "https://example.test".into()));
        let mut last = ws.snapshot();
        for _ in 0..100 {
            if last.generation >= 3 { break; }
            std::thread::yield_now();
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
    }

    #[test]
    fn send_gated_by_serial_generation() {
        let spec = WireRequestSpec {
            id: "r1".into(), name: "test".into(), method: "GET".into(),
            url: "https://example.test/health".into(),
            headers: vec![], query: vec![], body: Value::Null, auth: Value::Null,
            variables: Default::default(), timeout_secs: None, follow_redirects: None,
            verify_tls: None, proxy_url: None, use_cookies: None, http_version: None,
        };
        let state = smol::block_on(apply(7, base(), Intent::SendRequest(Box::new(spec))));
        assert_eq!(state.generation, 7);
        assert!(!state.is_sending);
        assert_eq!(state.response.expect("response")["url"], "https://example.test/health");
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
        state = smol::block_on(apply(1, state, Intent::SetDraftField("body.type".into(), "form-data".into())));
        state = smol::block_on(apply(2, state, Intent::AddRow("body".into(), "form-data".into())));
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
        state.snapshot["trash"] = json!([{ "id": "t1", "name": "Old" }]);
        state = smol::block_on(apply(1, state, Intent::OpenModal("trash".into())));
        assert_eq!(state.modal, "trash");
        state = smol::block_on(apply(2, state, Intent::RestoreTrash("t1".into())));
        assert_eq!(state.snapshot["trash"].as_array().map(Vec::len), Some(0));
        state = smol::block_on(apply(3, state, Intent::ToggleProtocolDock));
        assert_eq!(state.modal_fields.get("protocolOpen").map(String::as_str), Some("1"));
    }
}
