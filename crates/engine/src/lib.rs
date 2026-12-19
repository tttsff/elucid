mod engine;
mod error;
mod pipeline;

pub use engine::{Engine, ManualStart, ProjectSummary, SessionInfo, SourceContent};
pub use error::EngineError;

#[cfg(test)]
mod tests {
    use super::*;
    use engine_domain::{ActionId, SessionId};
    use engine_launch::{ProcessSpec, start_process};
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::Path;
    use tempfile::tempdir;

    fn write_project(root: &Path) {
        let path = root.join("web/src/App.tsx");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            path,
            "export function App() { return <button>Load order</button>; }\n",
        )
        .unwrap();
    }

    fn assert_send_sync<T: Send + Sync + 'static>() {}

    #[test]
    fn engine_is_send_sync_static() {
        assert_send_sync::<Engine>();
    }

    #[tokio::test]
    async fn open_project_returns_summary_and_rejects_bad_roots() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        fs::create_dir_all(project_root.join("node_modules/pkg")).unwrap();
        fs::write(
            project_root.join("node_modules/pkg/index.js"),
            "export function ignored() {}\n",
        )
        .unwrap();
        let engine = Engine::new(&data_dir).unwrap();

        let summary = engine.open_project(&project_root).await.unwrap();
        let expected_root = project_root
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert_eq!(summary.root, expected_root);
        assert_eq!(summary.files, 2);
        assert!(summary.ucm_nodes > 0);
        assert!(summary.ucm_edges > 0);

        let not_a_directory = project_root.join("web/src/App.tsx");
        assert!(engine.open_project(&not_a_directory).await.is_err());
    }

    #[tokio::test]
    async fn open_project_excludes_engine_data_inside_the_project() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("home");
        write_project(&project_root);
        let data_dir = project_root.join(".engine-data");
        let engine = Engine::new(&data_dir).unwrap();
        fs::write(data_dir.join("secret.txt"), "engine state").unwrap();

        let summary = engine.open_project(&project_root).await.unwrap();
        assert_eq!(summary.files, 1);
        assert!(engine.read_source(".engine-data/secret.txt").await.is_err());
    }

    #[tokio::test]
    async fn read_source_rejects_traversal_absolute_and_symlink_escape() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        let outside = dir.path().join("secret.txt");
        fs::write(&outside, "secret").unwrap();
        let link = project_root.join("leak.txt");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&project_root).await.unwrap();

        let source = engine.read_source("web/src/App.tsx").await.unwrap();
        assert!(source.content.contains("Load order"));

        assert!(engine.read_source("../secret.txt").await.is_err());
        assert!(engine.read_source(outside.to_str().unwrap()).await.is_err());
        #[cfg(unix)]
        assert!(engine.read_source("leak.txt").await.is_err());
        #[cfg(unix)]
        fs::remove_file(&link).unwrap();
    }

    #[tokio::test]
    async fn read_source_replaces_invalid_utf8() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        fs::write(project_root.join("bad.txt"), [0xff, b'a']).unwrap();
        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&project_root).await.unwrap();

        let source = engine.read_source("bad.txt").await.unwrap();
        assert_eq!(source.path, "bad.txt");
        assert!(source.content.contains('\u{fffd}'));
        assert!(source.content.ends_with('a'));
    }

    #[tokio::test]
    async fn start_manual_requires_project_and_valid_port() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        let engine = Engine::new(&data_dir).unwrap();

        assert!(matches!(
            engine
                .start_manual(ManualStart {
                    program: "node".into(),
                    args: vec!["server.mjs".into()],
                    port: 3000,
                })
                .await,
            Err(EngineError::ProjectNotOpen)
        ));

        engine.open_project(&project_root).await.unwrap();
        assert!(matches!(
            engine
                .start_manual(ManualStart {
                    program: "node".into(),
                    args: vec!["server.mjs".into()],
                    port: 0,
                })
                .await,
            Err(EngineError::InvalidPort)
        ));
    }

    #[test]
    fn engine_new_cleans_stale_records() {
        let dir = tempdir().unwrap();
        let data_dir = dir.path().join("data");
        fs::create_dir_all(&data_dir).unwrap();
        let session_id = SessionId::generate();
        let running = start_process(
            &ProcessSpec {
                program: "sleep".into(),
                args: vec!["30".into()],
                cwd: data_dir.clone(),
                env: BTreeMap::new(),
            },
            &session_id,
            &data_dir,
        )
        .unwrap();
        let record = data_dir.join("sessions").join(format!("{session_id}.json"));
        assert!(record.exists());
        drop(running);

        let _engine = Engine::new(&data_dir).unwrap();
        assert!(!record.exists());
    }

    #[tokio::test]
    async fn start_manual_starts_and_stop_session_is_idempotent() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&project_root).await.unwrap();

        let failed = engine
            .start_manual(ManualStart {
                program: "engine-program-that-does-not-exist".into(),
                args: Vec::new(),
                port: 8787,
            })
            .await;
        assert!(
            matches!(failed, Err(EngineError::Launch(_))),
            "unexpected failed-start result: {failed:?}"
        );

        let info = engine
            .start_manual(ManualStart {
                program: "sleep".into(),
                args: vec!["5".into()],
                port: 8787,
            })
            .await
            .unwrap();
        assert!(info.preview_url.starts_with("http://127.0.0.1:"));
        assert!(info.preview_url.ends_with('/'));
        assert!(info.ingest_url.starts_with("http://127.0.0.1:"));
        assert!(!info.ingest_url.ends_with("/v1/traces"));

        assert!(matches!(
            engine
                .start_manual(ManualStart {
                    program: "sleep".into(),
                    args: vec!["5".into()],
                    port: 8787,
                })
                .await,
            Err(EngineError::SessionActive)
        ));
        assert!(matches!(
            engine.open_project(&project_root).await,
            Err(EngineError::SessionActive)
        ));
        assert!(engine.actions().unwrap().is_empty());
        assert!(engine.story(&ActionId::generate()).unwrap().is_none());

        let record = data_dir
            .join("sessions")
            .join(format!("{}.json", info.session_id));
        assert!(record.exists());
        engine.stop_session().await.unwrap();
        assert!(!record.exists());
        engine.stop_session().await.unwrap();
    }
}
