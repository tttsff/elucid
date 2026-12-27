use engine::{Engine, WorkspaceEvent, WorkspacePreferences};
use engine_workspace::snapshot::{
    SavedDocumentPosition, TabId, TabKind, TerminalHistorySnapshot, TerminalTabSnapshot,
    WorkspaceSnapshotV1, WorkspaceTab,
};
use engine_workspace::write_guard::{DirtyProbeResponse, PathSet};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;
use tempfile::tempdir;
use tokio::time::timeout;

fn paths(values: &[&str]) -> PathSet {
    values.iter().map(|value| (*value).to_owned()).collect()
}

fn snapshot(root: &Path) -> WorkspaceSnapshotV1 {
    let text = TabId("text-1".to_owned());
    WorkspaceSnapshotV1 {
        schema: 1,
        project_root: root.to_path_buf(),
        saved_at_ms: 0,
        tabs: vec![WorkspaceTab {
            id: text.clone(),
            kind: TabKind::Text,
            path: "src/a.ts".to_owned(),
        }],
        active_resource_id: Some(text.clone()),
        positions: BTreeMap::from([(
            text,
            SavedDocumentPosition {
                line: 1,
                column: 1,
                scroll_top_line: 1,
                scroll_top_line_offset_px: 0,
                scroll_left_px: 0,
                selections: vec![],
            },
        )]),
        sidebar_view_id: "explorer".to_owned(),
        expanded_folders: vec!["src".to_owned()],
        active_code_pane_tab: "editor".to_owned(),
        last_agent_session_id: None,
        last_story_action_id: None,
        terminal_tabs: vec![TerminalTabSnapshot {
            id: TabId("terminal-1".to_owned()),
            title: "Terminal 1".to_owned(),
            cwd: root.join("src"),
            history: Some(TerminalHistorySnapshot {
                data: "history".to_owned(),
                saved_at_ms: 1,
            }),
            live: None,
        }],
    }
}

#[tokio::test]
async fn snapshots_round_trip_and_enforce_generation_and_project_scope() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    assert!(engine.workspace_snapshot_list().await.unwrap().is_empty());
    let summary = engine.open_project(project.path()).await.unwrap();
    let generation = summary.workspace_generation;
    assert!(generation > 0);

    let initial = snapshot(project.path());
    let id = engine
        .workspace_snapshot_save(generation, initial.clone())
        .await
        .unwrap();
    let loaded = engine
        .workspace_snapshot_load(id.clone(), generation)
        .await
        .unwrap();
    assert_eq!(loaded.tabs, initial.tabs);
    assert_eq!(loaded.positions, initial.positions);
    assert_eq!(loaded.terminal_tabs, initial.terminal_tabs);
    assert_eq!(engine.workspace_snapshot_list().await.unwrap().len(), 1);
    assert!(
        engine
            .workspace_snapshot_load(id.clone(), generation + 1)
            .await
            .is_err()
    );

    let other = tempdir().unwrap();
    let mut cross_project = snapshot(project.path());
    cross_project.project_root = other.path().to_path_buf();
    assert!(
        engine
            .workspace_snapshot_save(generation, cross_project)
            .await
            .is_err()
    );
    assert!(
        engine
            .workspace_snapshot_forget(id.clone(), generation)
            .await
            .unwrap()
    );
    assert!(engine.workspace_snapshot_list().await.unwrap().is_empty());
}

#[tokio::test]
async fn dirty_probe_events_and_fail_closed_responses() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    let summary = engine.open_project(project.path()).await.unwrap();
    let generation = summary.workspace_generation;
    let mut events = engine.workspace_subscribe();
    let probe = engine
        .workspace_begin_dirty_probe(generation, paths(&["src/a.ts"]))
        .await
        .unwrap();
    let event = timeout(Duration::from_secs(1), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        event.event,
        WorkspaceEvent::DirtyProbeRequested(_)
    ));
    engine
        .workspace_dirty_probe_response(DirtyProbeResponse {
            request_id: probe.request_id.clone(),
            generation,
            dirty_paths: PathSet::new(),
        })
        .await
        .unwrap();
    assert!(
        engine
            .workspace_dirty_probe_response(DirtyProbeResponse {
                request_id: probe.request_id,
                generation: generation + 1,
                dirty_paths: PathSet::new(),
            })
            .await
            .is_err()
    );

    let expired = engine
        .workspace_begin_dirty_probe(generation, paths(&["src/a.ts"]))
        .await
        .unwrap();
    assert!(
        engine
            .workspace_expire_dirty_probe(expired.request_id)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn preferences_purge_snapshots_and_history_with_private_atomic_file() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    let summary = engine.open_project(project.path()).await.unwrap();
    let generation = summary.workspace_generation;
    engine
        .workspace_snapshot_save(generation, snapshot(project.path()))
        .await
        .unwrap();
    let defaults = engine.workspace_preferences();
    assert_eq!(defaults, WorkspacePreferences::default());
    let report = engine
        .workspace_set_preferences(WorkspacePreferences {
            remember_workspace: false,
            remember_terminal_history: false,
            keep_raw_file_checkpoints: false,
        })
        .unwrap();
    assert!(report.snapshots >= 1);
    assert!(report.history >= 1);
    assert!(engine.workspace_snapshot_list().await.unwrap().is_empty());
    let path = data.path().join("workspace-preferences.json");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[tokio::test]
async fn snapshot_paths_reject_symlink_hardlink_outside_and_protected_paths() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    let summary = engine.open_project(project.path()).await.unwrap();
    let generation = summary.workspace_generation;
    std::fs::create_dir(project.path().join("src")).unwrap();
    std::fs::write(project.path().join("src/a.ts"), "a").unwrap();
    std::fs::hard_link(
        project.path().join("src/a.ts"),
        project.path().join("src/hard.ts"),
    )
    .unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        project.path().join("src/a.ts"),
        project.path().join("src/link.ts"),
    )
    .unwrap();

    let mut hard = snapshot(project.path());
    hard.tabs[0].path = "src/hard.ts".to_owned();
    assert!(
        engine
            .workspace_snapshot_save(generation, hard)
            .await
            .is_err()
    );
    let mut link = snapshot(project.path());
    link.tabs[0].path = "src/link.ts".to_owned();
    assert!(
        engine
            .workspace_snapshot_save(generation, link)
            .await
            .is_err()
    );
    let mut outside = snapshot(project.path());
    outside.tabs[0].path = "../outside.ts".to_owned();
    assert!(
        engine
            .workspace_snapshot_save(generation, outside)
            .await
            .is_err()
    );
    let mut protected = snapshot(project.path());
    protected.tabs[0].path = ".git/config".to_owned();
    assert!(
        engine
            .workspace_snapshot_save(generation, protected)
            .await
            .is_err()
    );
}
