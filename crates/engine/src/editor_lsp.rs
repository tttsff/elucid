use engine_languages::lsp::editor::{
    EditorSession, EditorSessionCommand, EditorSessionEvent, EditorSessionStart,
    apply_text_changes, client_capabilities,
};
use serde::Serialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;
use url::Url;

const EVENT_CAPACITY: usize = 256;
const RESTART_WINDOW: Duration = Duration::from_secs(5 * 60);
const READY_RESET: Duration = Duration::from_secs(5 * 60);
const DIAGNOSTICS_PER_DOCUMENT: usize = 500;
const DIAGNOSTICS_SNAPSHOT: usize = 5_000;

type DiagnosticItems = (Vec<serde_json::Value>, bool);
type DiagnosticsByUri = BTreeMap<String, DiagnosticItems>;
type DiagnosticsByServer = BTreeMap<String, DiagnosticsByUri>;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorLspEventEnvelope {
    pub server_id: String,
    pub event: EditorSessionEvent,
}

pub struct EditorLspSubscription {
    receiver: broadcast::Receiver<EditorLspEventEnvelope>,
    initial: VecDeque<EditorLspEventEnvelope>,
}

impl EditorLspSubscription {
    pub async fn recv(&mut self) -> Result<EditorLspEventEnvelope, broadcast::error::RecvError> {
        if let Some(event) = self.initial.pop_front() {
            return Ok(event);
        }
        self.receiver.recv().await
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorLspDiagnosticSnapshot {
    pub server_id: String,
    pub uri: String,
    pub diagnostics: Vec<serde_json::Value>,
    pub truncated: bool,
}

#[derive(Debug, Clone)]
struct DocumentSnapshot {
    language_id: String,
    version: i64,
    text: String,
}

#[derive(Debug, Clone)]
struct CompletionRequest {
    server_id: String,
    path: String,
    version: i64,
}

struct CompletionResolve {
    server_id: String,
    token: u64,
    index: usize,
}

struct RestartState {
    count: u32,
    window_start: Instant,
    ready_since: Option<Instant>,
}

struct ServiceInner {
    root: StdMutex<Option<PathBuf>>,
    sessions: StdMutex<BTreeMap<String, EditorSession>>,
    events: broadcast::Sender<EditorLspEventEnvelope>,
    commands: StdMutex<BTreeMap<String, Vec<String>>>,
    documents: StdMutex<BTreeMap<String, BTreeMap<String, DocumentSnapshot>>>,
    stopping: StdMutex<BTreeSet<String>>,
    generations: StdMutex<BTreeMap<String, u64>>,
    reopen: StdMutex<BTreeSet<String>>,
    ever_ready: StdMutex<BTreeSet<String>>,
    ready_now: StdMutex<BTreeSet<String>>,
    server_info: StdMutex<BTreeMap<String, serde_json::Value>>,
    capabilities: StdMutex<BTreeMap<String, serde_json::Value>>,
    restart: StdMutex<BTreeMap<String, RestartState>>,
    diagnostics: StdMutex<DiagnosticsByServer>,
    diagnostics_overflow: StdMutex<BTreeSet<String>>,
    completion_requests: StdMutex<BTreeMap<u64, CompletionRequest>>,
    completion_items: StdMutex<BTreeMap<u64, Vec<serde_json::Value>>>,
    completion_resolves: StdMutex<BTreeMap<u64, CompletionResolve>>,
}

/// Owns the editor pool for one open project. The index pool remains separate.
#[derive(Clone)]
pub struct EditorLspService {
    inner: Arc<ServiceInner>,
}

impl EditorLspService {
    pub fn new() -> Self {
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        Self {
            inner: Arc::new(ServiceInner {
                root: StdMutex::new(None),
                sessions: StdMutex::new(BTreeMap::new()),
                events,
                commands: StdMutex::new(BTreeMap::new()),
                documents: StdMutex::new(BTreeMap::new()),
                stopping: StdMutex::new(BTreeSet::new()),
                generations: StdMutex::new(BTreeMap::new()),
                reopen: StdMutex::new(BTreeSet::new()),
                ever_ready: StdMutex::new(BTreeSet::new()),
                ready_now: StdMutex::new(BTreeSet::new()),
                server_info: StdMutex::new(BTreeMap::new()),
                capabilities: StdMutex::new(BTreeMap::new()),
                restart: StdMutex::new(BTreeMap::new()),
                diagnostics: StdMutex::new(BTreeMap::new()),
                diagnostics_overflow: StdMutex::new(BTreeSet::new()),
                completion_requests: StdMutex::new(BTreeMap::new()),
                completion_items: StdMutex::new(BTreeMap::new()),
                completion_resolves: StdMutex::new(BTreeMap::new()),
            }),
        }
    }

    pub fn bind_project(&self, root: PathBuf) {
        self.stop_all();
        *self.inner.root.lock().unwrap_or_else(|p| p.into_inner()) = Some(root);
    }

    pub fn subscribe(&self) -> EditorLspSubscription {
        let receiver = self.inner.events.subscribe();
        let mut initial = VecDeque::new();
        for server_id in self
            .inner
            .ready_now
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
        {
            let server_info = self
                .inner
                .server_info
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(server_id)
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            let capabilities = self
                .inner
                .capabilities
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(server_id)
                .cloned()
                .unwrap_or_else(|| serde_json::json!({}));
            initial.push_back(EditorLspEventEnvelope {
                server_id: server_id.clone(),
                event: EditorSessionEvent::Ready {
                    server_info,
                    capabilities,
                },
            });
        }
        for snapshot in self.diagnostics_snapshot(None) {
            initial.push_back(EditorLspEventEnvelope {
                server_id: snapshot.server_id,
                event: EditorSessionEvent::Notification(serde_json::json!({
                    "method": "textDocument/publishDiagnostics",
                    "params": {
                        "uri": snapshot.uri,
                        "diagnostics": snapshot.diagnostics,
                        "truncated": snapshot.truncated
                    }
                })),
            });
        }
        EditorLspSubscription { receiver, initial }
    }

    pub fn start(&self, server_id: String, command: Vec<String>) -> Result<(), String> {
        self.start_inner(server_id, command, false)
    }

    fn start_inner(
        &self,
        server_id: String,
        command: Vec<String>,
        reopen: bool,
    ) -> Result<(), String> {
        let root = self
            .inner
            .root
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .ok_or_else(|| "no project is open".to_owned())?;
        let generation = {
            let mut generations = self
                .inner
                .generations
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            let generation = generations.get(&server_id).copied().unwrap_or(0) + 1;
            generations.insert(server_id.clone(), generation);
            generation
        };
        self.inner
            .stopping
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&server_id);
        self.inner
            .commands
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(server_id.clone(), command.clone());
        if !reopen {
            self.inner
                .documents
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&server_id);
            self.inner
                .ever_ready
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&server_id);
            self.inner
                .restart
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&server_id);
        } else {
            self.inner
                .reopen
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(server_id.clone());
        }
        self.remove_session(&server_id);

        let start = EditorSessionStart::new(command, &root);
        let (session, receiver) = EditorSession::start(start)?;
        self.inner
            .sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(server_id.clone(), session);
        let root_uri = Url::from_directory_path(&root)
            .map_err(|_| "could not build project URI".to_owned())?;
        let name = root
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("workspace");
        self.inner
            .sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&server_id)
            .expect("inserted editor session")
            .send(EditorSessionCommand::Initialize {
                params: json!({
                    "processId": std::process::id(),
                    "rootUri": root_uri.as_str(),
                    "capabilities": client_capabilities(),
                    "workspaceFolders": [{"uri": root_uri.as_str(), "name": name}]
                }),
            })
            .map_err(|error| error.to_string())?;

        let service = self.clone();
        let event_server_id = server_id.clone();
        std::thread::spawn(move || {
            while let Ok(event) = receiver.recv() {
                let kind = event_kind(&event);
                let (event, diagnostics_overflow) = {
                    // Keep generation changes serialized with event handling.
                    // A restart therefore cannot leave a half-processed event
                    // from the previous session in the public stream.
                    let generations = service
                        .inner
                        .generations
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
                    if generations.get(&event_server_id) != Some(&generation) {
                        continue;
                    }
                    if kind == Some("ready") {
                        service.on_ready(&event_server_id, generation, &event);
                    }
                    let event = if kind == Some("response") {
                        service
                            .on_response(&event_server_id, &event)
                            .unwrap_or(event)
                    } else {
                        event
                    };
                    let diagnostics_overflow = if kind == Some("notification") {
                        let Some(overflow) = service.on_notification(&event_server_id, &event)
                        else {
                            continue;
                        };
                        overflow
                    } else {
                        false
                    };
                    (event, diagnostics_overflow)
                };
                if diagnostics_overflow {
                    service.send_event(
                        &event_server_id,
                        generation,
                        EditorLspEventEnvelope {
                            server_id: event_server_id.clone(),
                            event: EditorSessionEvent::Error(
                                "diagnostics limit exceeded; oldest entries discarded".to_owned(),
                            ),
                        },
                    );
                }
                if !service.send_event(
                    &event_server_id,
                    generation,
                    EditorLspEventEnvelope {
                        server_id: event_server_id.clone(),
                        event,
                    },
                ) {
                    continue;
                }
                if kind == Some("closed") {
                    service.maybe_restart(&event_server_id, generation);
                }
            }
            service.maybe_restart(&event_server_id, generation);
        });
        Ok(())
    }

    pub fn send(&self, server_id: &str, mut command: EditorSessionCommand) -> Result<(), String> {
        let mut completion_request = None;
        let mut completion_request_id = None;
        let mut completion_resolve = None;
        if let EditorSessionCommand::Request {
            request_id,
            method,
            params,
        } = &mut command
        {
            if method == "textDocument/completion" {
                completion_request_id = Some(*request_id);
                let uri = params
                    .pointer("/textDocument/uri")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| "completion requires a document URI".to_owned())?;
                let root = self
                    .inner
                    .root
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .clone();
                let documents = self
                    .inner
                    .documents
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                let document = documents.get(server_id).and_then(|documents| {
                    documents.iter().find(|(path, _)| {
                        document_uri(root.as_deref(), path).as_deref() == Some(uri)
                    })
                });
                let Some((path, document)) = document else {
                    return Err("completion document is not open".to_owned());
                };
                completion_request = Some(CompletionRequest {
                    server_id: server_id.to_owned(),
                    path: path.clone(),
                    version: document.version,
                });
            } else if method == "completionItem/resolve" {
                if self
                    .inner
                    .completion_resolves
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .values()
                    .any(|resolve| resolve.server_id == server_id)
                {
                    return Err("only one completion resolve may be outstanding".to_owned());
                }
                let token = *request_id;
                let index = params
                    .get("index")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0) as usize;
                let item = self
                    .inner
                    .completion_items
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .get(&token)
                    .and_then(|items| items.get(index))
                    .cloned()
                    .ok_or_else(|| "completion item is not retained".to_owned())?;
                *params = item;
                completion_resolve = Some(CompletionResolve {
                    server_id: server_id.to_owned(),
                    token,
                    index,
                });
            }
        }
        let open = match &command {
            EditorSessionCommand::Open {
                path,
                language_id,
                version,
                text,
            } => Some((path.clone(), language_id.clone(), *version, text.clone())),
            _ => None,
        };
        let change = match &command {
            EditorSessionCommand::Change {
                path,
                version,
                changes,
            } => Some((path.clone(), *version, changes.clone())),
            _ => None,
        };
        let close = match &command {
            EditorSessionCommand::Close { path } => Some(path.clone()),
            _ => None,
        };
        let affected_path = match &command {
            EditorSessionCommand::Change { path, .. } | EditorSessionCommand::Close { path } => {
                Some(path.clone())
            }
            _ => None,
        };
        let sessions = self
            .inner
            .sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let session = sessions
            .get(server_id)
            .ok_or_else(|| format!("editor language server {server_id} is not running"))?;
        session.send(command)?;
        drop(sessions);
        if let Some(request) = completion_request {
            self.inner
                .completion_requests
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(
                    completion_request_id.expect("completion request id"),
                    request,
                );
        }
        if let Some(resolve) = completion_resolve {
            self.inner
                .completion_resolves
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(resolve.token, resolve);
        }
        let mut documents_guard = self
            .inner
            .documents
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let documents = documents_guard.entry(server_id.to_owned()).or_default();
        if let Some((path, language_id, version, text)) = open {
            documents.insert(
                path,
                DocumentSnapshot {
                    language_id,
                    version,
                    text,
                },
            );
        } else if let Some((path, version, changes)) = change {
            if let Some(document) = documents.get_mut(&path)
                && let Ok(text) = apply_text_changes(&document.text, &changes)
            {
                document.text = text;
                document.version = version;
            }
        } else if let Some(path) = close {
            documents.remove(&path);
        }
        drop(documents_guard);
        if affected_path.is_some() {
            self.clear_completions(server_id);
        }
        if let Some(path) = affected_path {
            self.clear_document_diagnostics(server_id, &path);
        }
        Ok(())
    }

    pub fn stop(&self, server_id: &str) {
        self.inner
            .stopping
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(server_id.to_owned());
        self.inner
            .generations
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(server_id.to_owned(), u64::MAX);
        self.remove_session(server_id);
        self.inner
            .documents
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(server_id);
        self.inner
            .ever_ready
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(server_id);
        self.inner
            .restart
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(server_id);
    }

    pub fn stop_all(&self) {
        let ids = self
            .inner
            .sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        for server_id in ids {
            self.stop(&server_id);
        }
    }

    fn remove_session(&self, server_id: &str) {
        let session = self
            .inner
            .sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(server_id);
        if let Some(session) = session {
            session.shutdown();
        }
    }

    fn on_ready(&self, server_id: &str, _generation: u64, event: &EditorSessionEvent) {
        // The event thread holds the generation guard while calling this.
        if let EditorSessionEvent::Ready {
            server_info,
            capabilities,
        } = event
        {
            self.inner
                .server_info
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(server_id.to_owned(), server_info.clone());
            self.inner
                .capabilities
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(server_id.to_owned(), capabilities.clone());
        }
        self.inner
            .ready_now
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(server_id.to_owned());
        let now = Instant::now();
        self.inner
            .ever_ready
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(server_id.to_owned());
        self.inner
            .restart
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .entry(server_id.to_owned())
            .or_insert(RestartState {
                count: 0,
                window_start: now,
                ready_since: Some(now),
            })
            .ready_since = Some(now);
        let should_reopen = self
            .inner
            .reopen
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(server_id);
        if !should_reopen {
            return;
        }
        let snapshots = self
            .inner
            .documents
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(server_id)
            .cloned()
            .unwrap_or_default();
        let _ = self.send(
            server_id,
            EditorSessionCommand::Notify {
                method: "initialized".to_owned(),
                params: json!({}),
            },
        );
        for (path, mut snapshot) in snapshots {
            snapshot.version = 1;
            let _ = self.send(
                server_id,
                EditorSessionCommand::Open {
                    path,
                    language_id: snapshot.language_id,
                    version: 1,
                    text: snapshot.text,
                },
            );
        }
    }

    fn maybe_restart(&self, server_id: &str, generation: u64) {
        if self.is_current(server_id, generation) {
            self.inner
                .ready_now
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(server_id);
        }
        if !self.is_current(server_id, generation)
            || self
                .inner
                .stopping
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .contains(server_id)
            || !self
                .inner
                .ever_ready
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .contains(server_id)
            || self
                .inner
                .documents
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(server_id)
                .is_none_or(BTreeMap::is_empty)
        {
            return;
        }
        let command = self
            .inner
            .commands
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(server_id)
            .cloned();
        let Some(command) = command else { return };
        let now = Instant::now();
        let mut restart = self.inner.restart.lock().unwrap_or_else(|p| p.into_inner());
        let state = restart.entry(server_id.to_owned()).or_insert(RestartState {
            count: 0,
            window_start: now,
            ready_since: None,
        });
        if state
            .ready_since
            .is_some_and(|ready| now.duration_since(ready) >= READY_RESET)
            || now.duration_since(state.window_start) >= RESTART_WINDOW
        {
            state.count = 0;
            state.window_start = now;
        }
        eprintln!(
            "restart state for {server_id}: count={} window={:?} ready={:?}",
            state.count, state.window_start, state.ready_since
        );
        if state.count >= 1 {
            return;
        }
        state.count += 1;
        state.window_start = now;
        state.ready_since = None;
        drop(restart);
        self.inner
            .ready_now
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(server_id);
        self.clear_server_diagnostics(server_id);
        self.clear_completions(server_id);
        let _ = self.start_inner(server_id.to_owned(), command, true);
    }

    fn on_response(
        &self,
        server_id: &str,
        event: &EditorSessionEvent,
    ) -> Option<EditorSessionEvent> {
        let EditorSessionEvent::Response {
            request_id,
            result,
            error,
        } = event
        else {
            return None;
        };
        if let Some(resolve) = self
            .inner
            .completion_resolves
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(request_id)
        {
            if resolve.server_id != server_id {
                return None;
            }
            return Some(EditorSessionEvent::Notification(json!({
                "method": "elucid/completionResolved",
                "params": {"token": resolve.token, "index": resolve.index, "item": result, "error": error}
            })));
        }
        let request = self
            .inner
            .completion_requests
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(request_id)?;
        if request.server_id != server_id {
            return None;
        }
        let stale = {
            let documents = self
                .inner
                .documents
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            documents
                .get(&request.server_id)
                .and_then(|documents| documents.get(&request.path))
                .is_none_or(|document| document.version != request.version)
        };
        if stale {
            return Some(EditorSessionEvent::Notification(json!({
                "method": "elucid/completionReady",
                "params": {"token": request_id, "items": [], "error": "stale completion version"}
            })));
        }
        let items = result
            .as_ref()
            .and_then(|result| {
                result.as_array().cloned().or_else(|| {
                    result
                        .get("items")
                        .and_then(serde_json::Value::as_array)
                        .cloned()
                })
            })
            .unwrap_or_default();
        let views = items.iter().take(500).map(|item| {
            let command = item.get("command").is_some_and(|command| !command.is_null());
            let insert_replace = item.get("insertReplace").is_some_and(|edit| !edit.is_null())
                || item.pointer("/textEdit/insertReplace").is_some();
            let snippet = item.get("insertTextFormat").and_then(serde_json::Value::as_u64) == Some(2);
            let reason = if command {
                Some("command-bearing completion items are disabled")
            } else if insert_replace {
                Some("InsertReplace completion items are not supported")
            } else if snippet {
                Some("snippet completion items are not supported")
            } else {
                None
            };
            json!({
                "label": item.get("label").and_then(serde_json::Value::as_str).unwrap_or("completion"),
                "kind": item.get("kind").and_then(serde_json::Value::as_u64),
                "disabled": reason.is_some(),
                "reason": reason
            })
        }).collect::<Vec<_>>();
        self.inner
            .completion_items
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(*request_id, items);
        Some(EditorSessionEvent::Notification(json!({
            "method": "elucid/completionReady",
            "params": {"token": request_id, "items": views, "error": error}
        })))
    }

    fn clear_completions(&self, server_id: &str) {
        self.inner
            .completion_requests
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|_, request| request.server_id != server_id);
        self.inner
            .completion_resolves
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|_, resolve| resolve.server_id != server_id);
        self.inner
            .completion_items
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
    }

    fn on_notification(&self, server_id: &str, event: &EditorSessionEvent) -> Option<bool> {
        let EditorSessionEvent::Notification(message) = event else {
            return Some(false);
        };
        if message.get("method").and_then(serde_json::Value::as_str)
            != Some("textDocument/publishDiagnostics")
        {
            return Some(false);
        }
        let params = message.get("params")?;
        let uri = params.get("uri").and_then(serde_json::Value::as_str)?;
        let root = self
            .inner
            .root
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let document = {
            let documents = self
                .inner
                .documents
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            documents.get(server_id).and_then(|documents| {
                documents
                    .iter()
                    .find(|(path, _)| document_uri(root.as_deref(), path).as_deref() == Some(uri))
                    .map(|(_, document)| document.clone())
            })
        };
        let Some(document) = document else {
            // Diagnostics for closed, unknown or outside-project URIs must not
            // be forwarded to the webview or retained as current state.
            return None;
        };
        if let Some(version_value) = params.get("version") {
            let version = version_value.as_i64()?;
            if document.version != version {
                return None;
            }
        }
        let items = params
            .get("diagnostics")
            .and_then(serde_json::Value::as_array)?;
        let mut items = items.clone();
        if items.iter().any(|item| {
            let Some(range) = item.get("range") else {
                return true;
            };
            let Ok(range) = serde_json::from_value(range.clone()) else {
                return true;
            };
            engine_languages::lsp::lsp_range_to_ucm(&document.text, range).is_err()
        }) {
            return None;
        }
        let mut truncated = items.len() > DIAGNOSTICS_PER_DOCUMENT;
        items.truncate(DIAGNOSTICS_PER_DOCUMENT);
        let mut diagnostics = self
            .inner
            .diagnostics
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let server = diagnostics.entry(server_id.to_owned()).or_default();
        server.insert(uri.to_owned(), (items, truncated));
        let mut total = server.values().map(|(items, _)| items.len()).sum::<usize>();
        while total > DIAGNOSTICS_SNAPSHOT {
            if let Some((uri, _)) = server.first_key_value() {
                let uri = uri.clone();
                server.remove(&uri);
                truncated = true;
                total = server.values().map(|(items, _)| items.len()).sum();
            } else {
                break;
            }
        }
        drop(diagnostics);
        if truncated {
            self.inner
                .diagnostics_overflow
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(server_id.to_owned());
        }
        Some(truncated)
    }

    pub fn diagnostics_snapshot(
        &self,
        server_id: Option<&str>,
    ) -> Vec<EditorLspDiagnosticSnapshot> {
        let overflow = self
            .inner
            .diagnostics_overflow
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let diagnostics = self
            .inner
            .diagnostics
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        diagnostics
            .iter()
            .filter(|(id, _)| server_id.is_none_or(|expected| expected == id.as_str()))
            .flat_map(|(id, documents)| {
                let overflow = overflow.clone();
                documents.iter().map(
                    move |(uri, (items, truncated))| EditorLspDiagnosticSnapshot {
                        server_id: id.clone(),
                        uri: uri.clone(),
                        diagnostics: items.clone(),
                        truncated: *truncated || overflow.contains(id),
                    },
                )
            })
            .collect()
    }

    fn clear_document_diagnostics(&self, server_id: &str, path: &str) {
        let root = self
            .inner
            .root
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let uri = document_uri(root.as_deref(), path);
        if let Some(uri) = uri
            && let Some(documents) = self
                .inner
                .diagnostics
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get_mut(server_id)
        {
            documents.remove(&uri);
        }
    }

    fn clear_server_diagnostics(&self, server_id: &str) {
        self.inner
            .diagnostics
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(server_id);
        self.inner
            .diagnostics_overflow
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(server_id);
    }

    fn is_current(&self, server_id: &str, generation: u64) -> bool {
        self.inner
            .generations
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(server_id)
            == Some(&generation)
    }

    fn send_event(&self, server_id: &str, generation: u64, event: EditorLspEventEnvelope) -> bool {
        let generations = self
            .inner
            .generations
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        if generations.get(server_id) != Some(&generation) {
            return false;
        }
        let _ = self.inner.events.send(event);
        true
    }
}

impl Drop for ServiceInner {
    fn drop(&mut self) {
        if let Ok(sessions) = self.sessions.get_mut() {
            for (_, session) in std::mem::take(sessions) {
                session.shutdown();
            }
        }
    }
}

impl Default for EditorLspService {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for EditorLspService {
    fn drop(&mut self) {
        if Arc::strong_count(&self.inner) == 1 {
            self.stop_all();
        }
    }
}

fn document_uri(root: Option<&Path>, path: &str) -> Option<String> {
    if path.starts_with("file:") {
        return Some(path.to_owned());
    }
    let root = root?;
    Url::from_file_path(root.join(path))
        .ok()
        .map(|url| url.to_string())
}

fn event_kind(event: &EditorSessionEvent) -> Option<&'static str> {
    match event {
        EditorSessionEvent::Ready { .. } => Some("ready"),
        EditorSessionEvent::Response { .. } => Some("response"),
        EditorSessionEvent::Notification(_) => Some("notification"),
        EditorSessionEvent::Error(_) => Some("error"),
        EditorSessionEvent::Closed => Some("closed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::time::timeout;

    fn test_server() -> PathBuf {
        let executable = std::env::current_exe().unwrap();
        let name = format!("engine-lsp-test-server{}", std::env::consts::EXE_SUFFIX);
        executable
            .ancestors()
            .skip(1)
            .map(|directory| directory.join(&name))
            .find(|candidate| candidate.is_file())
            .expect("build engine-lsp-test-server first")
    }

    #[tokio::test]
    async fn service_starts_and_forwards_ready() {
        let root = tempfile::tempdir().unwrap();
        let service = EditorLspService::new();
        service.bind_project(root.path().to_path_buf());
        let mut events = service.subscribe();
        service
            .start(
                "typescript".to_owned(),
                vec![
                    test_server().to_string_lossy().into_owned(),
                    "--mode".to_owned(),
                    "full".to_owned(),
                ],
            )
            .unwrap();
        let event = timeout(Duration::from_secs(5), events.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(event.event, EditorSessionEvent::Ready { .. }));
        let mut snapshot = service.subscribe();
        let first = timeout(Duration::from_secs(1), snapshot.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(first.event, EditorSessionEvent::Ready { .. }));
        service
            .send(
                "typescript",
                EditorSessionCommand::Open {
                    path: "a.ts".to_owned(),
                    language_id: "typescript".to_owned(),
                    version: 1,
                    text: "const a = 1;".to_owned(),
                },
            )
            .unwrap();
        service.stop("typescript");
    }

    async fn wait_ready(events: &mut EditorLspSubscription) {
        timeout(Duration::from_secs(5), async {
            loop {
                let envelope = events.recv().await.unwrap();
                if matches!(envelope.event, EditorSessionEvent::Ready { .. }) {
                    return;
                }
            }
        })
        .await
        .expect("editor did not become ready");
    }

    #[tokio::test]
    async fn service_restarts_once_and_reopens_documents() {
        let root = tempfile::tempdir().unwrap();
        let log = root.path().join("restart-methods.log");
        let service = EditorLspService::new();
        service.bind_project(root.path().to_path_buf());
        let mut events = service.subscribe();
        service
            .start(
                "typescript".to_owned(),
                vec![
                    test_server().to_string_lossy().into_owned(),
                    "--mode".to_owned(),
                    "crash".to_owned(),
                    "--log-methods".to_owned(),
                    log.to_string_lossy().into_owned(),
                ],
            )
            .unwrap();
        wait_ready(&mut events).await;
        service
            .send(
                "typescript",
                EditorSessionCommand::Open {
                    path: "a.ts".to_owned(),
                    language_id: "typescript".to_owned(),
                    version: 1,
                    text: "const a = 1;".to_owned(),
                },
            )
            .unwrap();
        service
            .send(
                "typescript",
                EditorSessionCommand::Notify {
                    method: "initialized".to_owned(),
                    params: json!({}),
                },
            )
            .unwrap();
        service
            .send(
                "typescript",
                EditorSessionCommand::Request {
                    request_id: 1,
                    method: "custom/crash".to_owned(),
                    params: json!({}),
                },
            )
            .unwrap();
        wait_ready(&mut events).await;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let methods = std::fs::read_to_string(&log).unwrap_or_default();
            if methods.lines().filter(|line| *line == "initialize").count() >= 2
                && methods.matches("textDocument/didOpen").count() >= 2
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "restart did not reopen document: {methods}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        service
            .send(
                "typescript",
                EditorSessionCommand::Request {
                    request_id: 2,
                    method: "custom/crash".to_owned(),
                    params: json!({}),
                },
            )
            .unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let methods = std::fs::read_to_string(&log).unwrap();
        assert_eq!(
            methods.lines().filter(|line| *line == "initialize").count(),
            2,
            "second crash must require manual restart"
        );
        service.stop("typescript");
    }

    #[test]
    fn diagnostics_are_coalesced_versioned_and_bounded() {
        let root = tempfile::tempdir().unwrap();
        let service = EditorLspService::new();
        service.bind_project(root.path().to_path_buf());
        let uri = document_uri(Some(root.path()), "a.ts").unwrap();
        service.inner.documents.lock().unwrap().insert(
            "typescript".to_owned(),
            BTreeMap::from([(
                "a.ts".to_owned(),
                DocumentSnapshot {
                    language_id: "typescript".to_owned(),
                    version: 1,
                    text: "a".to_owned(),
                },
            )]),
        );
        let notification = |version, count| {
            EditorSessionEvent::Notification(json!({
                "method": "textDocument/publishDiagnostics",
                "params": {
                    "uri": uri,
                    "version": version,
                    "diagnostics": vec![json!({
                        "message":"error",
                        "range": {"start":{"line":0,"character":0},"end":{"line":0,"character":1}}
                    }); count]
                }
            }))
        };
        assert_eq!(
            service.on_notification("typescript", &notification(1, 600)),
            Some(true)
        );
        let snapshot = service.diagnostics_snapshot(Some("typescript"));
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].diagnostics.len(), 500);
        assert!(snapshot[0].truncated);
        assert_eq!(
            service.on_notification("typescript", &notification(1, 2)),
            Some(false)
        );
        assert_eq!(service.diagnostics_snapshot(None)[0].diagnostics.len(), 2);
        assert_eq!(
            service.on_notification("typescript", &notification(0, 1)),
            None
        );
        assert_eq!(service.diagnostics_snapshot(None)[0].diagnostics.len(), 2);
        let mut outside = notification(1, 1);
        let EditorSessionEvent::Notification(message) = &mut outside else {
            unreachable!()
        };
        message["params"]["uri"] = json!("file:///outside.ts");
        assert_eq!(service.on_notification("typescript", &outside), None);
        let mut invalid = notification(1, 1);
        let EditorSessionEvent::Notification(message) = &mut invalid else {
            unreachable!()
        };
        message["params"]["diagnostics"][0]["range"]["start"]["line"] = json!(99);
        assert_eq!(service.on_notification("typescript", &invalid), None);
        assert_eq!(service.diagnostics_snapshot(None)[0].diagnostics.len(), 2);

        for index in 0..11 {
            let path = format!("file-{index}.ts");
            let uri = document_uri(Some(root.path()), &path).unwrap();
            service
                .inner
                .documents
                .lock()
                .unwrap()
                .get_mut("typescript")
                .unwrap()
                .insert(
                    path,
                    DocumentSnapshot {
                        language_id: "typescript".to_owned(),
                        version: 1,
                        text: "a".to_owned(),
                    },
                );
            let event = EditorSessionEvent::Notification(json!({
                "method": "textDocument/publishDiagnostics",
                "params": {
                    "uri": uri,
                    "version": 1,
                    "diagnostics": vec![json!({"message":"error"}); 500]
                }
            }));
            service.on_notification("typescript", &event);
        }
        let total = service
            .diagnostics_snapshot(None)
            .iter()
            .map(|snapshot| snapshot.diagnostics.len())
            .sum::<usize>();
        assert!(total <= DIAGNOSTICS_SNAPSHOT);
        assert!(
            service
                .diagnostics_snapshot(None)
                .iter()
                .any(|snapshot| snapshot.truncated)
        );
    }

    #[test]
    fn completion_responses_use_handles_and_retained_items() {
        let root = tempfile::tempdir().unwrap();
        let service = EditorLspService::new();
        service.bind_project(root.path().to_path_buf());
        let path = "a.ts";
        service.inner.documents.lock().unwrap().insert(
            "typescript".to_owned(),
            BTreeMap::from([(
                path.to_owned(),
                DocumentSnapshot {
                    language_id: "typescript".to_owned(),
                    version: 1,
                    text: "a".to_owned(),
                },
            )]),
        );
        service.inner.completion_requests.lock().unwrap().insert(
            1,
            CompletionRequest {
                server_id: "typescript".to_owned(),
                path: path.to_owned(),
                version: 1,
            },
        );
        let ready = service
            .on_response(
                "typescript",
                &EditorSessionEvent::Response {
                    request_id: 1,
                    result: Some(json!([
                        {"label":"foo","kind":1,"data":{"secret":true}},
                        {"label":"command-item","kind":1,"command":{"command":"x"}}
                    ])),
                    error: None,
                },
            )
            .unwrap();
        let EditorSessionEvent::Notification(message) = ready else {
            panic!("expected completion notification")
        };
        assert_eq!(message["method"], "elucid/completionReady");
        assert_eq!(message["params"]["items"][0]["label"], "foo");
        assert!(message["params"]["items"][0].get("data").is_none());
        assert_eq!(
            service
                .inner
                .completion_items
                .lock()
                .unwrap()
                .get(&1)
                .unwrap()
                .len(),
            2
        );
        assert_eq!(message["params"]["items"][1]["disabled"], true);
        assert!(
            message["params"]["items"][1]["reason"]
                .as_str()
                .unwrap()
                .contains("command")
        );
        service.inner.completion_resolves.lock().unwrap().insert(
            2,
            CompletionResolve {
                server_id: "typescript".to_owned(),
                token: 1,
                index: 0,
            },
        );
        let resolved = service
            .on_response(
                "typescript",
                &EditorSessionEvent::Response {
                    request_id: 2,
                    result: Some(json!({"label":"foo","documentation":"docs"})),
                    error: None,
                },
            )
            .unwrap();
        let EditorSessionEvent::Notification(message) = resolved else {
            panic!("expected resolve notification")
        };
        assert_eq!(message["method"], "elucid/completionResolved");
        assert_eq!(message["params"]["token"], 1);
        assert_eq!(message["params"]["index"], 0);
        assert_eq!(message["params"]["item"]["documentation"], "docs");
    }

    #[tokio::test]
    async fn stale_generation_events_are_not_forwarded() {
        let service = EditorLspService::new();
        let mut events = service.subscribe();
        service
            .inner
            .generations
            .lock()
            .unwrap()
            .insert("typescript".to_owned(), 2);
        let envelope = |message: &str| EditorLspEventEnvelope {
            server_id: "typescript".to_owned(),
            event: EditorSessionEvent::Error(message.to_owned()),
        };

        assert!(!service.send_event("typescript", 1, envelope("stale")));
        assert!(service.send_event("typescript", 2, envelope("current")));
        let received = timeout(Duration::from_secs(1), events.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(received.event, EditorSessionEvent::Error(message) if message == "current")
        );
    }
}
