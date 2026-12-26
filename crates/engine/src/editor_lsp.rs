use engine_languages::lsp::editor::{
    EditorSession, EditorSessionCommand, EditorSessionEvent, EditorSessionStart,
    apply_text_changes, client_capabilities,
};
use serde::Serialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;
use url::Url;

const EVENT_CAPACITY: usize = 256;
const RESTART_WINDOW: Duration = Duration::from_secs(5 * 60);
const READY_RESET: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorLspEventEnvelope {
    pub server_id: String,
    pub event: EditorSessionEvent,
}

#[derive(Debug, Clone)]
struct DocumentSnapshot {
    language_id: String,
    version: i64,
    text: String,
}

#[derive(Debug, Clone)]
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
    restart: StdMutex<BTreeMap<String, RestartState>>,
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
                restart: StdMutex::new(BTreeMap::new()),
            }),
        }
    }

    pub fn bind_project(&self, root: PathBuf) {
        self.stop_all();
        *self.inner.root.lock().unwrap_or_else(|p| p.into_inner()) = Some(root);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<EditorLspEventEnvelope> {
        self.inner.events.subscribe()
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
                if kind == Some("ready") {
                    service.on_ready(&event_server_id, generation);
                }
                let _ = service.inner.events.send(EditorLspEventEnvelope {
                    server_id: event_server_id.clone(),
                    event,
                });
                if kind == Some("closed") {
                    service.maybe_restart(&event_server_id, generation);
                }
            }
            service.maybe_restart(&event_server_id, generation);
        });
        Ok(())
    }

    pub fn send(&self, server_id: &str, command: EditorSessionCommand) -> Result<(), String> {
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
        let mut documents = self
            .inner
            .documents
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let documents = documents.entry(server_id.to_owned()).or_default();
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
            if let Some(document) = documents.get_mut(&path) {
                if let Ok(text) = apply_text_changes(&document.text, &changes) {
                    document.text = text;
                    document.version = version;
                }
            }
        } else if let Some(path) = close {
            documents.remove(&path);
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

    fn on_ready(&self, server_id: &str, generation: u64) {
        if !self.is_current(server_id, generation) {
            return;
        }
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
        let _ = self.start_inner(server_id.to_owned(), command, true);
    }

    fn is_current(&self, server_id: &str, generation: u64) -> bool {
        self.inner
            .generations
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(server_id)
            == Some(&generation)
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

impl Drop for EditorLspService {
    fn drop(&mut self) {
        if Arc::strong_count(&self.inner) == 1 {
            self.stop_all();
        }
    }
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

    async fn wait_ready(events: &mut broadcast::Receiver<EditorLspEventEnvelope>) {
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
}
