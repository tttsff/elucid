use engine_store::{RunSessionRecord, Store};
use rusqlite::Connection;
use std::fs;
use tempfile::tempdir;

fn record(session_id: &str, state: &str, started: i64) -> RunSessionRecord {
    RunSessionRecord {
        session_id: session_id.into(),
        project_root: "/tmp/project".into(),
        plan_json: r#"{"title":"fixture"}"#.into(),
        state: state.into(),
        started_at_ms: started,
        finished_at_ms: None,
        error: None,
    }
}

#[test]
fn session_history_round_trips_orders_and_marks_interrupted() {
    let dir = tempdir().unwrap();
    let data = dir.path().join("data");
    let store = Store::open(&data).unwrap();
    store
        .save_run_session(&record("old", "running", 100))
        .unwrap();
    store
        .save_run_session(&record("new", "running", 200))
        .unwrap();
    let loaded = store.load_run_session("old").unwrap().unwrap();
    assert_eq!(loaded.state, "running");
    assert_eq!(loaded.started_at_ms, 100);
    store
        .finish_run_session("old", "stopped", 150, None)
        .unwrap();
    assert_eq!(
        store.load_run_session("old").unwrap().unwrap().state,
        "stopped"
    );
    assert_eq!(
        store
            .load_run_session("old")
            .unwrap()
            .unwrap()
            .finished_at_ms,
        Some(150)
    );
    let sessions = store
        .list_run_sessions(std::path::Path::new("/tmp/project"), 10)
        .unwrap();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0].session_id, "new");
    let changed = store
        .interrupt_running_sessions(500, "engine stopped before session finished")
        .unwrap();
    assert_eq!(changed, 1);
    let interrupted = store.load_run_session("new").unwrap().unwrap();
    assert_eq!(interrupted.state, "interrupted");
    assert_eq!(interrupted.finished_at_ms, Some(500));
    assert_eq!(
        interrupted.error.as_deref(),
        Some("engine stopped before session finished")
    );
    assert_eq!(
        store.load_run_session("old").unwrap().unwrap().state,
        "stopped"
    );
    assert_eq!(
        store.load_run_session("missing").unwrap().map(|r| r.state),
        None
    );
    store
        .finish_run_session("new", "failed", 600, Some("prepare step failed"))
        .unwrap();
    let failed = store.load_run_session("new").unwrap().unwrap();
    assert_eq!(failed.state, "failed");
    assert_eq!(failed.error.as_deref(), Some("prepare step failed"));
    assert_eq!(failed.finished_at_ms, Some(600));
}

#[test]
fn migration_seven_backs_up_v6_and_preserves_run_plans() {
    let dir = tempdir().unwrap();
    let data = dir.path().join("data");
    {
        let store = Store::open(&data).unwrap();
        store
            .save_run_plan(std::path::Path::new("/tmp/project"), r#"{"title":"plan"}"#)
            .unwrap();
    }
    {
        let conn = Connection::open(data.join("engine.db")).unwrap();
        conn.execute_batch(
            "DROP TABLE IF EXISTS run_sessions; DELETE FROM schema_migrations WHERE version = 7;",
        )
        .unwrap();
    }
    let store = Store::open(&data).unwrap();
    assert!(store.load_run_session("missing").unwrap().is_none());
    assert_eq!(
        store
            .load_run_plan(std::path::Path::new("/tmp/project"))
            .unwrap()
            .as_deref(),
        Some(r#"{"title":"plan"}"#)
    );
    store.save_run_session(&record("s1", "running", 1)).unwrap();
    assert_eq!(
        store.load_run_session("s1").unwrap().unwrap().state,
        "running"
    );
    let backups = fs::read_dir(&data)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("engine.db.pre-migration-v6-to-v7-")
        })
        .count();
    assert_eq!(backups, 1);
}
