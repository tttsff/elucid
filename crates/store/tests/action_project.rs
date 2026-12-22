use engine_domain::{Action, ActionId, ActionKind, ActionStatus, SessionId};
use engine_store::{RunSessionRecord, Store, StoreError};
use std::fs;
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

#[test]
fn action_inserted_with_an_explicit_project_root_lists_without_a_run_session() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("project-a");
    fs::create_dir_all(&root).unwrap();
    let store = Store::open(dir.path()).unwrap();
    let mut running = action(
        "01ARZ3NDEKTSV4RRFFQ69G5FA4",
        "01ARZ3NDEKTSV4RRFFQ69G5FAX",
        "Tests: CTRF · all",
    );
    running.kind = ActionKind::Command;
    running.status = ActionStatus::Running;
    running.trigger = Some("test-service".to_owned());
    running.started_at_ms = 2_000;
    let trace: engine_domain::TraceId = "0123456789abcdef0123456789abcdef".parse().unwrap();
    let span: engine_domain::SpanId = "0123456789abcdef".parse().unwrap();
    running.root_trace_ids = vec![trace.clone()];
    // A non-canonical spelling of the same existing root must normalize to
    // the stored canonical project root.
    store
        .insert_action_for_project(&running, &root.join("."))
        .unwrap();

    let listed = store.list_actions_for_project(&root).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, running.id);
    assert_eq!(listed[0].status, ActionStatus::Running);
    assert_eq!(listed[0].trigger.as_deref(), Some("test-service"));

    let step = engine_domain::Step {
        id: span.clone(),
        trace_id: trace.clone(),
        action_id: Some(running.id.clone()),
        parent_id: None,
        kind: engine_domain::StepKind::Process,
        stage: engine_domain::Stage::Process,
        name: "Run tests".to_owned(),
        service: None,
        status: engine_domain::StepStatus::Ok,
        error: None,
        started_at_ms: 2_000,
        duration_ms: 12,
        attributes: serde_json::json!({"engine.testRun": true}),
        source: None,
        source_resolution: engine_domain::SourceResolution::Unknown,
        call_site: None,
        frames: Vec::new(),
        links: Vec::new(),
        language: None,
        process_id: None,
        adapter: None,
        raw_evidence: Some(engine_domain::RawEvidence::bounded(
            "engine-test",
            2_012,
            serde_json::json!({"schema": "engine.test-run.v1"}),
        )),
        values: Vec::new(),
    };
    store.insert_step(&step).unwrap();
    store
        .end_action(&running.id, 2_012, ActionStatus::Completed)
        .unwrap();

    let steps = store.steps_for_action(&running.id).unwrap();
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].kind, engine_domain::StepKind::Process);
    assert_eq!(
        steps[0].raw_evidence.as_ref().unwrap().source,
        "engine-test"
    );
    let ended = store.get_action(&running.id).unwrap().unwrap();
    assert_eq!(ended.status, ActionStatus::Completed);
    assert_eq!(ended.duration_ms, Some(12));

    let conn = rusqlite::Connection::open(dir.path().join("engine.db")).unwrap();
    let sessions: i64 = conn
        .query_row("SELECT COUNT(*) FROM run_sessions", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        sessions, 0,
        "test actions must not create run_sessions rows"
    );
    let stored_root: Option<String> = conn
        .query_row(
            "SELECT project_root FROM actions WHERE id = ?1",
            [running.id.0.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        stored_root.as_deref(),
        Some(root.to_string_lossy().as_ref())
    );
}

#[test]
fn duplicate_action_inserts_and_unknown_action_ends_are_reported() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("project-a");
    fs::create_dir_all(&root).unwrap();
    let store = Store::open(dir.path()).unwrap();
    let action = action(
        "01ARZ3NDEKTSV4RRFFQ69G5FA6",
        "01ARZ3NDEKTSV4RRFFQ69G5FAX",
        "Tests: CTRF · all",
    );
    store.insert_action_for_project(&action, &root).unwrap();
    let duplicate = store.insert_action_for_project(&action, &root).unwrap_err();
    assert!(matches!(duplicate, StoreError::Sqlite(_)), "{duplicate}");
    let missing_id = engine_domain::ActionId::parse("01ARZ3NDEKTSV4RRFFQ69G5FA7").unwrap();
    let missing = store
        .end_action(&missing_id, 2_000, ActionStatus::Failed)
        .unwrap_err();
    assert!(
        matches!(missing, StoreError::ActionNotFound(ref id) if id == &missing_id.0),
        "{missing}"
    );
}
