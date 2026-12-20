use engine::Engine;
use engine_domain::{Action, ActionId, ActionKind, ActionStatus, SessionId};
use engine_store::{RunSessionRecord, Store};
use std::fs;
use tempfile::tempdir;

fn action(id: &str, session_id: &str, label: &str) -> Action {
    Action {
        id: ActionId::parse(id).unwrap(),
        session_id: SessionId::parse(session_id).unwrap(),
        kind: ActionKind::Ui,
        label: label.to_owned(),
        trigger: None,
        root_trace_ids: Vec::new(),
        started_at_ms: 1_000,
        ended_at_ms: None,
        duration_ms: None,
        status: ActionStatus::Completed,
        source_refs: Vec::new(),
        root_provenance: None,
    }
}

fn run_session(session_id: &str, root: &str) -> RunSessionRecord {
    RunSessionRecord {
        session_id: session_id.to_owned(),
        project_root: root.to_owned(),
        plan_json: "{}".to_owned(),
        state: "stopped".to_owned(),
        started_at_ms: 1_000,
        finished_at_ms: None,
        error: None,
    }
}

#[tokio::test]
async fn project_actions_follow_the_active_project_and_are_empty_without_one() {
    let dir = tempdir().unwrap();
    let root_a = dir.path().join("project-a");
    let root_b = dir.path().join("project-b");
    fs::create_dir_all(&root_a).unwrap();
    fs::create_dir_all(&root_b).unwrap();
    fs::write(root_a.join("main.rs"), "fn main() {}\n").unwrap();
    fs::write(root_b.join("main.rs"), "fn main() {}\n").unwrap();
    let data = dir.path().join("data");
    let engine = Engine::new(&data).unwrap();

    assert!(
        engine.project_actions().await.unwrap().is_empty(),
        "no project means no project evidence"
    );

    let summary_a = engine.open_project(&root_a).await.unwrap();
    let summary_b = engine.open_project(&root_b).await.unwrap();
    assert_ne!(summary_a.root, summary_b.root);
    let store = Store::open(&data).unwrap();
    store
        .save_run_session(&run_session("01ARZ3NDEKTSV4RRFFQ69G5FAX", &summary_a.root))
        .unwrap();
    store
        .save_run_session(&run_session("01ARZ3NDEKTSV4RRFFQ69G5FAY", &summary_b.root))
        .unwrap();
    store
        .insert_action(&action(
            "01ARZ3NDEKTSV4RRFFQ69G5FA1",
            "01ARZ3NDEKTSV4RRFFQ69G5FAX",
            "project a action",
        ))
        .unwrap();
    store
        .insert_action(&action(
            "01ARZ3NDEKTSV4RRFFQ69G5FA2",
            "01ARZ3NDEKTSV4RRFFQ69G5FAY",
            "project b action",
        ))
        .unwrap();

    let actions_b = engine.project_actions().await.unwrap();
    assert_eq!(actions_b.len(), 1);
    assert_eq!(actions_b[0].label, "project b action");

    engine.open_project(&root_a).await.unwrap();
    let actions_a = engine.project_actions().await.unwrap();
    assert_eq!(actions_a.len(), 1);
    assert_eq!(actions_a[0].label, "project a action");
}
