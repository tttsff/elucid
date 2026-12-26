use engine_languages::lsp::editor::{
    EditorSession, EditorSessionCommand, EditorSessionEvent, EditorSessionStart,
    client_capabilities,
};
use serde::Serialize;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex as StdMutex;
use tokio::sync::broadcast;
use url::Url;

const EVENT_CAPACITY: usize = 256;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorLspEventEnvelope {
    pub server_id: String,
    pub event: EditorSessionEvent,
}

/// Owns the editor pool for one open project. The index pool remains separate.
pub struct EditorLspService {
    root: StdMutex<Option<PathBuf>>,
    sessions: StdMutex<BTreeMap<String, EditorSession>>,
    events: broadcast::Sender<EditorLspEventEnvelope>,
}

impl EditorLspService {
    pub fn new() -> Self {
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        Self {
            root: StdMutex::new(None),
            sessions: StdMutex::new(BTreeMap::new()),
            events,
        }
    }

    pub fn bind_project(&self, root: PathBuf) {
        let old = {
            let mut sessions = self.sessions.lock().unwrap_or_else(|p| p.into_inner());
            std::mem::take(&mut *sessions)
        };
        for (_, session) in old {
            session.shutdown();
        }
        *self.root.lock().unwrap_or_else(|p| p.into_inner()) = Some(root);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<EditorLspEventEnvelope> {
        self.events.subscribe()
    }

    pub fn start(&self, server_id: String, command: Vec<String>) -> Result<(), String> {
        let root = self
            .root
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .ok_or_else(|| "no project is open".to_owned())?;
        self.stop(&server_id);
        let start = EditorSessionStart::new(command, &root);
        let (session, receiver) = EditorSession::start(start)?;
        self.sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(server_id.clone(), session);
        let root_uri = Url::from_directory_path(&root)
            .map_err(|_| "could not build project URI".to_owned())?;
        let name = root
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("workspace");
        self.sessions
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
        let events = self.events.clone();
        let event_server_id = server_id.clone();
        std::thread::spawn(move || {
            while let Ok(event) = receiver.recv() {
                if events
                    .send(EditorLspEventEnvelope {
                        server_id: event_server_id.clone(),
                        event,
                    })
                    .is_err()
                {
                    // No subscribers is normal; the session remains alive.
                }
            }
        });
        Ok(())
    }

    pub fn send(&self, server_id: &str, command: EditorSessionCommand) -> Result<(), String> {
        let sessions = self.sessions.lock().unwrap_or_else(|p| p.into_inner());
        let session = sessions
            .get(server_id)
            .ok_or_else(|| format!("editor language server {server_id} is not running"))?;
        session.send(command)
    }

    pub fn stop(&self, server_id: &str) {
        let session = self
            .sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(server_id);
        if let Some(session) = session {
            session.shutdown();
        }
    }

    pub fn stop_all(&self) {
        let old = {
            let mut sessions = self.sessions.lock().unwrap_or_else(|p| p.into_inner());
            std::mem::take(&mut *sessions)
        };
        for (_, session) in old {
            session.shutdown();
        }
    }
}

impl Drop for EditorLspService {
    fn drop(&mut self) {
        self.stop_all();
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
}
