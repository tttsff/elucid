use engine::{Engine, ManualStart, ProjectSummary, SessionInfo, SourceContent};
use engine_domain::{Action, ActionId, Story};
use std::io;
use std::path::Path;
use tauri::State;
use url::Url;

fn validate_preview_url(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw).map_err(|error| format!("invalid preview URL: {error}"))?;
    let allowed = url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && url.port().is_some_and(|port| port != 0)
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none();

    if !allowed {
        return Err(
            "only the local session preview URL (http://127.0.0.1:<port>/) may be opened".into(),
        );
    }
    Ok(url)
}

fn open_preview_url_with<F>(raw: &str, open: F) -> Result<(), String>
where
    F: FnOnce(&str) -> io::Result<()>,
{
    let url = validate_preview_url(raw)?;
    open(url.as_str()).map_err(|error| format!("could not open the preview in a browser: {error}"))
}

#[tauri::command]
pub async fn open_project(
    engine: State<'_, Engine>,
    path: String,
) -> Result<ProjectSummary, String> {
    open_project_core(engine.inner(), path).await
}

#[tauri::command]
pub async fn start_manual(
    engine: State<'_, Engine>,
    request: ManualStart,
) -> Result<SessionInfo, String> {
    start_manual_core(engine.inner(), request).await
}

#[tauri::command]
pub async fn stop_session(engine: State<'_, Engine>) -> Result<(), String> {
    stop_session_core(engine.inner()).await
}

#[tauri::command]
pub async fn list_actions(engine: State<'_, Engine>) -> Result<Vec<Action>, String> {
    list_actions_core(engine.inner())
}

#[tauri::command]
pub async fn get_story(
    engine: State<'_, Engine>,
    action_id: String,
) -> Result<Option<Story>, String> {
    get_story_core(engine.inner(), action_id)
}

#[tauri::command]
pub async fn read_source(engine: State<'_, Engine>, path: String) -> Result<SourceContent, String> {
    read_source_core(engine.inner(), path).await
}

#[tauri::command]
pub fn open_external(url: String) -> Result<(), String> {
    open_preview_url_with(&url, |url| open::that_detached(url))
}

async fn open_project_core(engine: &Engine, path: String) -> Result<ProjectSummary, String> {
    engine
        .open_project(Path::new(&path))
        .await
        .map_err(|error| error.to_string())
}

async fn start_manual_core(engine: &Engine, request: ManualStart) -> Result<SessionInfo, String> {
    engine
        .start_manual(request)
        .await
        .map_err(|error| error.to_string())
}

async fn stop_session_core(engine: &Engine) -> Result<(), String> {
    engine
        .stop_session()
        .await
        .map_err(|error| error.to_string())
}

fn list_actions_core(engine: &Engine) -> Result<Vec<Action>, String> {
    engine.actions().map_err(|error| error.to_string())
}

fn get_story_core(engine: &Engine, action_id: String) -> Result<Option<Story>, String> {
    let action_id = ActionId::parse(&action_id).map_err(|error| error.to_string())?;
    engine.story(&action_id).map_err(|error| error.to_string())
}

async fn read_source_core(engine: &Engine, path: String) -> Result<SourceContent, String> {
    engine
        .read_source(&path)
        .await
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::{IndexRunState, IndexStatus};
    use std::cell::{Cell, RefCell};
    use std::fs;
    use std::time::{Duration, Instant};

    async fn wait_for_index(engine: &Engine) -> IndexStatus {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let status = engine.index_status();
            if status.state != IndexRunState::Running {
                return status;
            }
            if Instant::now() >= deadline {
                panic!("command index did not finish before the deadline: {status:?}");
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[test]
    fn opens_the_loopback_session_preview_origin() {
        let opened = RefCell::new(None);
        let result = open_preview_url_with("http://127.0.0.1:43123/", |url| {
            *opened.borrow_mut() = Some(url.to_owned());
            Ok(())
        });

        assert!(result.is_ok(), "unexpected error: {result:?}");
        assert_eq!(opened.borrow().as_deref(), Some("http://127.0.0.1:43123/"));
    }

    #[test]
    fn rejects_urls_that_are_not_the_loopback_preview_origin() {
        let invalid = [
            "https://127.0.0.1:43123/",
            "http://localhost:43123/",
            "http://127.0.0.1/",
            "http://127.0.0.1:0/",
            "http://user@127.0.0.1:43123/",
            "http://127.0.0.1:43123/orders",
            "http://127.0.0.1:43123/?x=1",
            "http://127.0.0.1:43123/#x",
            "http://127.0.0.1.evil:43123/",
            "http://[::1]:43123/",
            "file:///etc/passwd",
            "not a url",
        ];

        for raw in invalid {
            let opened = Cell::new(false);
            let result = open_preview_url_with(raw, |_| {
                opened.set(true);
                Ok(())
            });
            assert!(result.is_err(), "expected rejection: {raw}");
            assert!(!opened.get(), "opener was called for: {raw}");
        }
    }

    #[tokio::test]
    async fn command_core_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("web/src")).unwrap();
        fs::write(
            root.join("web/src/App.tsx"),
            "export function App() { return <button>Load order</button>; }\n",
        )
        .unwrap();
        let engine = Engine::new(&dir.path().join("data")).unwrap();

        let summary = open_project_core(&engine, root.to_string_lossy().into_owned())
            .await
            .unwrap();
        assert_eq!(summary.files, 0);
        assert_eq!(summary.root, root.canonicalize().unwrap().to_string_lossy());
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert_eq!(status.files, 1);

        let session = start_manual_core(
            &engine,
            ManualStart {
                program: "sleep".into(),
                args: vec!["5".into()],
                port: 43123,
            },
        )
        .await
        .unwrap();
        assert!(session.preview_url.starts_with("http://127.0.0.1:"));
        assert!(list_actions_core(&engine).unwrap().is_empty());
        assert!(
            get_story_core(&engine, ActionId::generate().to_string())
                .unwrap()
                .is_none()
        );

        let source = read_source_core(&engine, "web/src/App.tsx".into())
            .await
            .unwrap();
        assert!(source.content.contains("Load order"));

        stop_session_core(&engine).await.unwrap();
        stop_session_core(&engine).await.unwrap();
    }

    #[tokio::test]
    async fn command_core_reports_engine_errors_as_strings() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(&dir.path().join("data")).unwrap();

        let start = start_manual_core(
            &engine,
            ManualStart {
                program: "sleep".into(),
                args: vec!["5".into()],
                port: 43123,
            },
        )
        .await
        .unwrap_err();
        assert_eq!(start, "no project is open");

        let source = read_source_core(&engine, "web/src/App.tsx".into())
            .await
            .unwrap_err();
        assert_eq!(source, "no project is open");

        let project = open_project_core(
            &engine,
            dir.path().join("missing").to_string_lossy().into_owned(),
        )
        .await
        .unwrap_err();
        assert!(!project.is_empty());
    }

    #[tokio::test]
    async fn get_story_rejects_invalid_action_ids() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(&dir.path().join("data")).unwrap();

        let error = get_story_core(&engine, "not-a-ulid".into()).unwrap_err();
        assert!(error.contains("ULID"), "unexpected error: {error}");
    }
}
