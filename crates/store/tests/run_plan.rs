use engine_store::Store;
use rusqlite::Connection;
use std::fs;
use tempfile::tempdir;

#[test]
fn migration_six_backs_up_v5_and_round_trips_run_plans() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("repo");
    fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let data = dir.path().join("data");
    {
        let store = Store::open(&data).unwrap();
        store
            .save_run_plan(&root, r#"{"title":"fixture"}"#)
            .unwrap();
        assert_eq!(
            store.load_run_plan(&root).unwrap().as_deref(),
            Some(r#"{"title":"fixture"}"#)
        );
    }
    {
        let conn = Connection::open(data.join("engine.db")).unwrap();
        conn.execute_batch(
            "DROP TABLE IF EXISTS run_plans; DROP TABLE IF EXISTS run_sessions; DELETE FROM schema_migrations WHERE version IN (6, 7);",
        )
        .unwrap();
    }
    let store = Store::open(&data).unwrap();
    assert!(store.load_run_plan(&root).unwrap().is_none());
    store
        .save_run_plan(&root, r#"{"title":"reopened"}"#)
        .unwrap();
    assert_eq!(
        store.load_run_plan(&root).unwrap().as_deref(),
        Some(r#"{"title":"reopened"}"#)
    );
    store
        .save_run_plan(&root, r#"{"title":"updated"}"#)
        .unwrap();
    assert_eq!(
        store.load_run_plan(&root).unwrap().as_deref(),
        Some(r#"{"title":"updated"}"#)
    );
    let backups = fs::read_dir(&data)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("engine.db.pre-migration-v5-to-v7-")
        })
        .count();
    assert_eq!(backups, 1);
    store.delete_run_plan(&root).unwrap();
    assert!(store.load_run_plan(&root).unwrap().is_none());
    let conn = Connection::open(data.join("engine.db")).unwrap();
    let version: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM schema_migrations WHERE version = 6",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(version, 1);
}
