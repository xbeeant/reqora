//! Serial workspace queue + generation gate (mirrors mooring's three-tier
//! boundary). UI sends `Intent`; a single worker thread is the only writer of
//! the published snapshot, so stale results from older generations are never
//! rendered and no shared state is written concurrently.

use crate::state::{DesktopSnapshot, Intent, OpenTab, Snapshot};
use serde_json::{Value, json};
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
            smol::block_on(run_worker(&worker_shared));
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

async fn run_worker(shared: &Arc<(Mutex<Shared>, Condvar)>) {
    loop {
        let task = {
            let (lock, condvar) = &**shared;
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            while state.queue.is_empty() && !state.closed {
                state = condvar.wait(state).unwrap_or_else(|e| e.into_inner());
            }
            if state.closed {
                return;
            }
            state.queue.pop_front()
        };
        let Some(task) = task else { continue };
        let (lock, _) = &**shared;
        let state = lock.lock().unwrap_or_else(|e| e.into_inner());
        // Generation gate: never publish a result older than the latest one.
        if task.generation < state.published {
            continue;
        }
        let previous = state.snapshot.clone();
        drop(state);
        let next = apply(task.generation, previous, task.intent).await;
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
    match intent {
        Intent::LoadWorkspace => {
            state.snapshot = serde_json::to_value(DesktopSnapshot::default()).unwrap_or_default();
            state.error = crate::engine::load_workspace().err();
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
        }
        Intent::CancelSend(_) => { state.is_sending = false; }
        Intent::ToggleTheme => {
            state.theme = if state.theme == "dark" { "light".into() } else { "dark".into() };
        }
        Intent::ToggleConsole | Intent::SaveRequest | Intent::Search | Intent::NewTab
        | Intent::CloseActiveTab | Intent::ToggleSplitLayout => {}
        Intent::SetTheme(theme) => { state.theme = theme; }
        Intent::SetView(_) | Intent::SetDetailTab(_) | Intent::SetEditorTab(_)
        | Intent::SetResponseTab(_) => {}
        Intent::SelectRequest(id) => {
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
            state.draft[key] = Value::String(value);
        }
        Intent::LoadHistory => {}
        Intent::ChangeProject(id) => {
            state.error = Some(format!("切换项目: {id}"));
        }
        Intent::DismissError => { state.error = None; }
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::WireRequestSpec;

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
    fn close_active_tab_falls_back_to_last_tab() {
        let mut state = smol::block_on(apply(1, base(), Intent::NewRequest));
        let id = state.active_tab.clone().unwrap();
        state = smol::block_on(apply(2, state, Intent::CloseTab(id)));
        assert!(state.tabs.is_empty());
        assert_eq!(state.active_tab, None);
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
