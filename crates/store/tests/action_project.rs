use engine_domain::{Action, ActionId, ActionKind, ActionStatus, SessionId};
use engine_store::{RunSessionRecord, Store};
use std::path::Path;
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

fn session(session_id: &str, root: &str) -> RunSessionRecord {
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

#[test]
fn actions_are_scoped_to_the_project_of_their_session() {
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    store
        .save_run_session(&session("01ARZ3NDEKTSV4RRFFQ69G5FAX", "/tmp/project-a"))
        .unwrap();
    store
        .save_run_session(&session("01ARZ3NDEKTSV4RRFFQ69G5FAY", "/tmp/project-b"))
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
    store
        .insert_action(&action(
            "01ARZ3NDEKTSV4RRFFQ69G5FA3",
            "01ARZ3NDEKTSV4RRFFQ69G5FAZ",
            "unattached action",
        ))
        .unwrap();

    let a = store
        .list_actions_for_project(Path::new("/tmp/project-a"))
        .unwrap();
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].label, "project a action");

    let b = store
        .list_actions_for_project(Path::new("/tmp/project-b"))
        .unwrap();
    assert_eq!(b.len(), 1);
    assert_eq!(b[0].label, "project b action");

    let missing = store
        .list_actions_for_project(Path::new("/tmp/project-c"))
        .unwrap();
    assert!(missing.is_empty());
}

#[test]
fn an_action_written_before_its_session_row_attaches_when_the_session_is_saved() {
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let session_id = "01ARZ3NDEKTSV4RRFFQ69G5FAX";
    store
        .insert_action(&action(
            "01ARZ3NDEKTSV4RRFFQ69G5FA1",
            session_id,
            "early action",
        ))
        .unwrap();
    assert!(
        store
            .list_actions_for_project(Path::new("/tmp/project-a"))
            .unwrap()
            .is_empty()
    );

    store
        .save_run_session(&session(session_id, "/tmp/project-a"))
        .unwrap();
    let actions = store
        .list_actions_for_project(Path::new("/tmp/project-a"))
        .unwrap();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].label, "early action");
}
