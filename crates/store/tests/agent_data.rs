use engine_store::{
    AGENT_PROFILE_MAX_CHARS, MEMORY_CONTENT_MAX_CHARS, MEMORY_TAG_MAX_CHARS, MEMORY_TAGS_MAX,
    MEMORY_TITLE_MAX_CHARS, MemoryCategory, MemoryEntryRecord, MemoryImportBatchItemRecord,
    MemoryImportBatchRecord, MemoryImportBatchStatus, MemoryOrigin, MemoryProposalAction,
    MemoryProposalRecord, MemoryScope, MemoryTarget, SCHEMA_VERSION, SkillPreferenceRecord,
    SkillRootRecord, SkillRootScope, SkillScope, Store, StoreError, memory_content_hash,
    profile_content_hash,
};
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::tempdir;

const MIGRATIONS_THROUGH_12: &[(i64, &str)] = &[
    (1, include_str!("../src/migrations/0001_initial.sql")),
    (2, include_str!("../src/migrations/0002_project_index.sql")),
    (
        3,
        include_str!("../src/migrations/0003_project_index_meta.sql"),
    ),
    (
        4,
        include_str!("../src/migrations/0004_language_servers.sql"),
    ),
    (5, include_str!("../src/migrations/0005_search.sql")),
    (6, include_str!("../src/migrations/0006_run_plans.sql")),
    (7, include_str!("../src/migrations/0007_run_sessions.sql")),
    (8, include_str!("../src/migrations/0008_evidence.sql")),
    (9, include_str!("../src/migrations/0009_ai.sql")),
    (10, include_str!("../src/migrations/0010_retention.sql")),
    (
        11,
        include_str!("../src/migrations/0011_action_project.sql"),
    ),
    (12, include_str!("../src/migrations/0012_agent.sql")),
];

fn hex_digest(byte: char) -> String {
    byte.to_string().repeat(64)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn new_database(data: &Path, through: i64) -> Connection {
    fs::create_dir_all(data).unwrap();
    let conn = Connection::open(data.join("engine.db")).unwrap();
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         CREATE TABLE IF NOT EXISTS schema_migrations (
             version INTEGER PRIMARY KEY NOT NULL,
             applied_at_ms INTEGER NOT NULL
         );",
    )
    .unwrap();
    for &(version, sql) in MIGRATIONS_THROUGH_12 {
        if version > through {
            break;
        }
        conn.execute_batch(sql).unwrap();
        conn.execute(
            "INSERT INTO schema_migrations (version, applied_at_ms) VALUES (?1, 0)",
            params![version],
        )
        .unwrap();
    }
    conn
}

fn create_v12(data: &Path) -> Connection {
    let conn = new_database(data, 12);
    conn.execute(
        "INSERT INTO agent_sessions
            (id, project_root, title, mode, provider_id, model, created_at_ms, updated_at_ms)
         VALUES ('session-1', '/tmp/project-a', 'Session A', 'build', NULL, NULL, 1000, 1000)",
        [],
    )
    .unwrap();
    for (id, role, content, created_at_ms) in [
        ("msg-user", "user", "alpha user token", 1001),
        ("msg-assistant", "assistant", "beta assistant token", 1002),
        ("msg-tool", "tool", "gamma tool payload", 1003),
        ("msg-context", "context", "delta context payload", 1004),
    ] {
        conn.execute(
            "INSERT INTO agent_messages
                (id, session_id, role, content, metadata, created_at_ms)
             VALUES (?1, 'session-1', ?2, ?3, NULL, ?4)",
            params![id, role, content, created_at_ms],
        )
        .unwrap();
    }
    conn
}

fn create_v11(data: &Path) -> Connection {
    let conn = new_database(data, 11);
    conn.execute(
        "INSERT INTO run_sessions
            (session_id, project_root, plan_json, state, started_at_ms, finished_at_ms, error)
         VALUES ('older-session', '/tmp/project-a', '{}', 'stopped', 1000, NULL, NULL)",
        [],
    )
    .unwrap();
    conn
}

fn table_exists(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        params![name],
        |row| row.get::<_, i64>(0),
    )
    .unwrap()
        > 0
}

fn migration_count(conn: &Connection, version: i64) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM schema_migrations WHERE version = ?1",
        params![version],
        |row| row.get(0),
    )
    .unwrap()
}

fn backup_paths(data: &Path) -> Vec<PathBuf> {
    let mut paths = fs::read_dir(data)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name().is_some_and(|name| {
                name.to_string_lossy()
                    .starts_with("engine.db.pre-migration-")
            })
        })
        .collect::<Vec<_>>();
    paths.sort();
    paths
}

fn open_store() -> (tempfile::TempDir, Store, PathBuf) {
    let dir = tempdir().unwrap();
    let data = dir.path().join("data");
    let store = Store::open(&data).unwrap();
    (dir, store, data)
}

fn agent_fts_matches(conn: &Connection, token: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM agent_messages_fts WHERE agent_messages_fts MATCH ?1",
        params![token],
        |row| row.get(0),
    )
    .unwrap()
}

fn memory_fts_matches(conn: &Connection, token: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM memory_entries_fts WHERE memory_entries_fts MATCH ?1",
        params![token],
        |row| row.get(0),
    )
    .unwrap()
}

/// Count truly indexed documents. A plain `SELECT COUNT(*) FROM fts` on an
/// external-content FTS5 table scans the content table and therefore includes
/// rows the triggers deliberately did not index (for example tool messages).
/// The fts5vocab instance table exposes only indexed documents.
fn fts_indexed_rows(conn: &Connection, table: &str) -> i64 {
    conn.execute_batch(&format!(
        "CREATE VIRTUAL TABLE IF NOT EXISTS temp.{table}_vocab
         USING fts5vocab(main, {table}, 'instance');"
    ))
    .unwrap();
    conn.query_row(
        &format!("SELECT COUNT(DISTINCT doc) FROM temp.{table}_vocab"),
        [],
        |row| row.get(0),
    )
    .unwrap()
}

fn make_entry(
    id: &str,
    scope: MemoryScope,
    project_root: Option<&str>,
    title: &str,
    content: &str,
    tags: &[&str],
) -> MemoryEntryRecord {
    let tags = tags
        .iter()
        .map(|tag| (*tag).to_owned())
        .collect::<Vec<String>>();
    MemoryEntryRecord {
        id: id.to_owned(),
        scope,
        project_root: project_root.map(str::to_owned),
        category: MemoryCategory::Fact,
        title: title.to_owned(),
        content: content.to_owned(),
        content_hash: memory_content_hash(MemoryCategory::Fact, title, content, &tags),
        tags,
        pinned: false,
        origin: MemoryOrigin::User,
        source_session_id: None,
        source_label: None,
        import_batch_id: None,
        created_at_ms: 1_000,
        updated_at_ms: 1_000,
        last_used_at_ms: None,
    }
}

fn make_add_proposal(
    id: &str,
    scope: MemoryScope,
    project_root: Option<&str>,
    title: &str,
    content: &str,
    tags: &[&str],
) -> MemoryProposalRecord {
    MemoryProposalRecord {
        id: id.to_owned(),
        action: MemoryProposalAction::Add,
        target_id: None,
        base_hash: None,
        scope,
        project_root: project_root.map(str::to_owned),
        category: Some(MemoryCategory::Fact),
        title: Some(title.to_owned()),
        content: Some(content.to_owned()),
        tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
        pinned: Some(false),
        origin: MemoryOrigin::Agent,
        source_session_id: None,
        source_label: None,
        created_at_ms: 1_000,
        expires_at_ms: 2_000,
    }
}

fn make_entry_proposal(
    id: &str,
    entry: &MemoryEntryRecord,
    action: MemoryProposalAction,
) -> MemoryProposalRecord {
    let tags = entry.tags.iter().map(String::as_str).collect::<Vec<_>>();
    let mut proposal = make_add_proposal(
        id,
        entry.scope,
        entry.project_root.as_deref(),
        &entry.title,
        &entry.content,
        &tags,
    );
    proposal.action = action;
    proposal.target_id = Some(entry.id.clone());
    proposal.base_hash = Some(entry.content_hash.clone());
    if action == MemoryProposalAction::Remove {
        proposal.category = None;
        proposal.title = None;
        proposal.content = None;
        proposal.pinned = None;
    }
    proposal
}

fn make_batch(
    id: &str,
    imported_at_ms: i64,
    expires_at_ms: i64,
    entry_count: u64,
) -> MemoryImportBatchRecord {
    MemoryImportBatchRecord {
        id: id.to_owned(),
        source_format: "elucid.agent-memory".to_owned(),
        source_version: 1,
        source_digest: hex_digest('a'),
        source_label: Some("memory.json".to_owned()),
        target_mapping: "{}".to_owned(),
        imported_at_ms,
        expires_at_ms,
        status: MemoryImportBatchStatus::Applied,
        profile_replaced: false,
        previous_profile_content: None,
        profile_post_hash: None,
        pins_applied: false,
        entry_count,
    }
}

fn make_batch_item(
    batch_id: &str,
    entry: &MemoryEntryRecord,
    initial_pinned: bool,
) -> MemoryImportBatchItemRecord {
    MemoryImportBatchItemRecord {
        batch_id: batch_id.to_owned(),
        entry_id: entry.id.clone(),
        scope: entry.scope,
        project_root: entry.project_root.clone(),
        title: entry.title.clone(),
        initial_content_hash: entry.content_hash.clone(),
        initial_updated_at_ms: entry.updated_at_ms,
        initial_pinned,
    }
}

fn make_root(
    id: &str,
    scope: SkillRootScope,
    project_root: Option<&str>,
    kind: &str,
    path: &str,
) -> SkillRootRecord {
    SkillRootRecord {
        id: id.to_owned(),
        scope,
        project_root: project_root.map(str::to_owned),
        kind: kind.to_owned(),
        path: path.to_owned(),
        read_only: true,
        added_at_ms: 1_000,
        updated_at_ms: 1_000,
    }
}

fn make_preference(
    key: &str,
    scope: SkillScope,
    project_root: Option<&str>,
    root_id: Option<&str>,
    enabled: bool,
    pinned: bool,
) -> SkillPreferenceRecord {
    SkillPreferenceRecord {
        key: key.to_owned(),
        scope,
        project_root: project_root.map(str::to_owned),
        root_id: root_id.map(str::to_owned),
        relative_path: format!("skills/{key}"),
        name: key.to_owned(),
        enabled,
        manifest_digest: pinned.then(|| hex_digest('b')),
        manifest: "{}".to_owned(),
        pinned_at_ms: pinned.then_some(2_000),
        reviewed_at_ms: pinned.then_some(2_000),
        created_at_ms: 1_000,
        updated_at_ms: 2_000,
    }
}

#[test]
fn migration_thirteen_creates_the_frozen_schema_at_version_thirteen() {
    let (_dir, _store, data) = open_store();
    assert_eq!(SCHEMA_VERSION, 16);

    let conn = Connection::open(data.join("engine.db")).unwrap();
    assert_eq!(migration_count(&conn, 13), 1);
    assert_eq!(migration_count(&conn, 14), 1);
    for table in [
        "agent_profile",
        "import_batches",
        "memory_entries",
        "memory_proposals",
        "import_batch_items",
        "skill_roots",
        "skill_preferences",
        "memory_entries_fts",
        "agent_messages_fts",
    ] {
        assert!(table_exists(&conn, table), "missing table {table}");
    }
    for trigger in [
        "memory_entries_fts_ai",
        "memory_entries_fts_ad",
        "memory_entries_fts_au",
        "agent_messages_fts_ai",
        "agent_messages_fts_ad",
        "agent_messages_fts_au",
    ] {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND name = ?1",
                params![trigger],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "missing trigger {trigger}");
    }
}

#[test]
fn migration_thirteen_from_v12_backfills_only_user_and_assistant_session_fts() {
    let dir = tempdir().unwrap();
    let data = dir.path().join("data");
    let conn = create_v12(&data);
    drop(conn);

    let store = Store::open(&data).unwrap();
    let backups = backup_paths(&data);
    assert_eq!(backups.len(), 1, "expected one pre-migration backup");
    assert!(
        backups[0]
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("engine.db.pre-migration-v12-to-v16-")
    );

    let backup = Connection::open(&backups[0]).unwrap();
    assert_eq!(migration_count(&backup, 13), 0);
    assert!(!table_exists(&backup, "agent_profile"));
    let backup_messages: i64 = backup
        .query_row("SELECT COUNT(*) FROM agent_messages", [], |row| row.get(0))
        .unwrap();
    assert_eq!(backup_messages, 4);

    let conn = Connection::open(data.join("engine.db")).unwrap();
    assert_eq!(migration_count(&conn, 13), 1);
    for token in ["alpha", "beta"] {
        assert_eq!(agent_fts_matches(&conn, token), 1, "expected {token}");
    }
    for token in ["gamma", "delta"] {
        assert_eq!(agent_fts_matches(&conn, token), 0, "excluded {token}");
    }

    let session = store.agent_session("session-1").unwrap().unwrap();
    assert_eq!(session.project_root, "/tmp/project-a");
    assert_eq!(store.agent_messages("session-1").unwrap().len(), 4);
    assert_eq!(
        store
            .search_agent_messages("alpha", Some(Path::new("/tmp/project-a")), 20)
            .unwrap()
            .len(),
        1
    );
    assert!(
        store
            .search_agent_messages("gamma", Some(Path::new("/tmp/project-a")), 20)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .search_agent_messages("alpha", Some(Path::new("/tmp/project-b")), 20)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn migration_thirteen_from_v11_applies_both_pending_migrations_after_one_backup() {
    let dir = tempdir().unwrap();
    let data = dir.path().join("data");
    drop(create_v11(&data));

    let store = Store::open(&data).unwrap();
    let backups = backup_paths(&data);
    assert_eq!(backups.len(), 1, "expected one pre-migration backup");
    let backup_name = backups[0]
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();
    assert!(
        backup_name.starts_with("engine.db.pre-migration-v11-to-v16-"),
        "{backup_name}"
    );
    let backup = Connection::open(&backups[0]).unwrap();
    assert_eq!(migration_count(&backup, 12), 0);
    assert_eq!(migration_count(&backup, 13), 0);
    assert!(!table_exists(&backup, "agent_profile"));

    let conn = Connection::open(data.join("engine.db")).unwrap();
    assert_eq!(migration_count(&conn, 12), 1);
    assert_eq!(migration_count(&conn, 13), 1);
    assert!(table_exists(&conn, "agent_sessions"));
    assert!(table_exists(&conn, "agent_profile"));
    let sessions = store
        .list_run_sessions(Path::new("/tmp/project-a"), 10)
        .unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].session_id, "older-session");
}

#[test]
fn conflicting_migration_object_hard_fails_and_rolls_migration_thirteen_back() {
    let dir = tempdir().unwrap();
    let data = dir.path().join("data");
    let conn = create_v12(&data);
    conn.execute_batch(
        "CREATE TABLE skill_roots (sentinel TEXT NOT NULL);
         INSERT INTO skill_roots (sentinel) VALUES ('kept');",
    )
    .unwrap();
    drop(conn);

    let error = match Store::open(&data) {
        Ok(_) => panic!("conflicting migration object must fail the migration"),
        Err(error) => error,
    };
    assert!(matches!(error, StoreError::Sqlite(_)), "{error}");

    let conn = Connection::open(data.join("engine.db")).unwrap();
    assert_eq!(migration_count(&conn, 12), 1);
    assert_eq!(migration_count(&conn, 13), 0);
    assert!(!table_exists(&conn, "agent_profile"));
    assert!(!table_exists(&conn, "memory_entries_fts"));
    assert!(table_exists(&conn, "agent_messages"));
    let messages: i64 = conn
        .query_row("SELECT COUNT(*) FROM agent_messages", [], |row| row.get(0))
        .unwrap();
    assert_eq!(messages, 4);
    let sentinel: String = conn
        .query_row("SELECT sentinel FROM skill_roots", [], |row| row.get(0))
        .unwrap();
    assert_eq!(sentinel, "kept");
    assert_eq!(backup_paths(&data).len(), 1);
}

#[test]
fn failed_migration_thirteen_in_v11_keeps_the_committed_migration_twelve() {
    let dir = tempdir().unwrap();
    let data = dir.path().join("data");
    let conn = create_v11(&data);
    conn.execute_batch("CREATE TABLE skill_roots (sentinel TEXT NOT NULL);")
        .unwrap();
    drop(conn);

    assert!(Store::open(&data).is_err());
    let conn = Connection::open(data.join("engine.db")).unwrap();
    assert_eq!(migration_count(&conn, 12), 1);
    assert_eq!(migration_count(&conn, 13), 0);
    assert!(table_exists(&conn, "agent_sessions"));
    assert!(!table_exists(&conn, "agent_profile"));
    assert!(table_exists(&conn, "skill_roots"));
    assert_eq!(backup_paths(&data).len(), 1);
    drop(conn);

    let conn = Connection::open(data.join("engine.db")).unwrap();
    conn.execute("DROP TABLE skill_roots", []).unwrap();
    drop(conn);

    let store = Store::open(&data).unwrap();
    let sessions = store
        .list_run_sessions(Path::new("/tmp/project-a"), 10)
        .unwrap();
    assert_eq!(sessions.len(), 1);
    let conn = Connection::open(data.join("engine.db")).unwrap();
    assert_eq!(migration_count(&conn, 12), 1);
    assert_eq!(migration_count(&conn, 13), 1);
    assert!(table_exists(&conn, "agent_profile"));
    assert_eq!(backup_paths(&data).len(), 2);
}

#[test]
fn profile_hashes_replaces_and_clears_with_import_snapshots() {
    let (_dir, store, data) = open_store();
    assert!(store.agent_profile().unwrap().is_none());

    let first = store.set_agent_profile("hello profile", 100).unwrap();
    assert_eq!(first.content, "hello profile");
    assert_eq!(first.content_hash, profile_content_hash("hello profile"));
    assert_eq!(first.content_hash, sha256_hex(b"hello profile"));
    assert_eq!(store.agent_profile().unwrap().unwrap(), first);

    let second = store.set_agent_profile("replacement profile", 200).unwrap();
    assert_eq!(store.agent_profile().unwrap().unwrap(), second);
    assert_eq!(store.agent_data_usage().unwrap().memory_profiles, 1);

    let mut batch = make_batch("batch-profile", 300, 400, 0);
    batch.profile_replaced = true;
    batch.previous_profile_content = Some("previous profile".to_owned());
    batch.profile_post_hash = Some(profile_content_hash("replacement profile"));
    store.insert_import_batch(&batch, &[]).unwrap();

    assert!(store.clear_agent_profile().unwrap());
    assert!(store.agent_profile().unwrap().is_none());
    let batch = store.import_batch("batch-profile").unwrap().unwrap();
    assert!(!batch.profile_replaced);
    assert!(batch.previous_profile_content.is_none());
    assert!(batch.profile_post_hash.is_none());
    assert!(!store.clear_agent_profile().unwrap());
    drop(store);

    let conn = Connection::open(data.join("engine.db")).unwrap();
    let profiles: i64 = conn
        .query_row("SELECT COUNT(*) FROM agent_profile", [], |row| row.get(0))
        .unwrap();
    assert_eq!(profiles, 0);
}

#[test]
fn astral_character_limits_are_unicode_scalars() {
    let (_dir, store, _data) = open_store();
    let astral = "😀";

    let profile = astral.repeat(AGENT_PROFILE_MAX_CHARS);
    assert_eq!(profile.chars().count(), AGENT_PROFILE_MAX_CHARS);
    assert!(profile.len() > AGENT_PROFILE_MAX_CHARS);
    store.set_agent_profile(&profile, 100).unwrap();
    assert_eq!(
        store
            .agent_profile()
            .unwrap()
            .unwrap()
            .content
            .chars()
            .count(),
        AGENT_PROFILE_MAX_CHARS
    );
    let too_long_profile = astral.repeat(AGENT_PROFILE_MAX_CHARS + 1);
    assert!(matches!(
        store.set_agent_profile(&too_long_profile, 100),
        Err(StoreError::InvalidAgentData(_))
    ));
    store.clear_agent_profile().unwrap();

    let title = astral.repeat(MEMORY_TITLE_MAX_CHARS);
    let content = astral.repeat(MEMORY_CONTENT_MAX_CHARS);
    let tags = (0..MEMORY_TAGS_MAX)
        .map(|_| astral.repeat(MEMORY_TAG_MAX_CHARS))
        .collect::<Vec<_>>();
    let tag_refs = tags.iter().map(String::as_str).collect::<Vec<_>>();
    store
        .insert_memory_entry(&make_entry(
            "astral-entry",
            MemoryScope::Global,
            None,
            &title,
            &content,
            &tag_refs,
        ))
        .unwrap();

    let mut too_long_title = make_entry(
        "too-long-title",
        MemoryScope::Global,
        None,
        &astral.repeat(MEMORY_TITLE_MAX_CHARS + 1),
        "content",
        &[],
    );
    too_long_title.content = "content".to_owned();
    assert!(matches!(
        store.insert_memory_entry(&too_long_title),
        Err(StoreError::InvalidAgentData(_))
    ));
    assert!(matches!(
        store.insert_memory_entry(&make_entry(
            "too-long-content",
            MemoryScope::Global,
            None,
            "title",
            &astral.repeat(MEMORY_CONTENT_MAX_CHARS + 1),
            &[],
        )),
        Err(StoreError::InvalidAgentData(_))
    ));
    let too_many_tags = (0..=MEMORY_TAGS_MAX)
        .map(|_| "tag".to_owned())
        .collect::<Vec<_>>();
    let too_many_refs = too_many_tags.iter().map(String::as_str).collect::<Vec<_>>();
    assert!(matches!(
        store.insert_memory_entry(&make_entry(
            "too-many-tags",
            MemoryScope::Global,
            None,
            "title",
            "content",
            &too_many_refs,
        )),
        Err(StoreError::InvalidAgentData(_))
    ));
    let too_long_tag = [astral.repeat(MEMORY_TAG_MAX_CHARS + 1)];
    let too_long_tag_refs = too_long_tag.iter().map(String::as_str).collect::<Vec<_>>();
    assert!(matches!(
        store.insert_memory_entry(&make_entry(
            "too-long-tag",
            MemoryScope::Global,
            None,
            "title",
            "content",
            &too_long_tag_refs,
        )),
        Err(StoreError::InvalidAgentData(_))
    ));
}

#[test]
fn memory_is_scoped_and_content_hashes_are_not_unique() {
    let (_dir, store, _data) = open_store();
    let global_target = MemoryTarget::global();
    let project_a = MemoryTarget::project("/tmp/project-a");
    let project_b = MemoryTarget::project("/tmp/project-b");

    let global = make_entry(
        "memory-global",
        MemoryScope::Global,
        None,
        "Shared title",
        "scope canary",
        &["beta", "alpha"],
    );
    let in_a = make_entry(
        "memory-a",
        MemoryScope::Project,
        Some("/tmp/project-a"),
        "Shared title",
        "scope canary",
        &["alpha", "beta"],
    );
    assert_eq!(global.content_hash, in_a.content_hash);
    store.insert_memory_entry(&global).unwrap();
    store.insert_memory_entry(&in_a).unwrap();

    assert_eq!(store.memory_entries(&global_target, 10).unwrap().len(), 1);
    assert_eq!(store.memory_entries(&project_a, 10).unwrap().len(), 1);
    assert!(store.memory_entries(&project_b, 10).unwrap().is_empty());
    assert_eq!(
        store.search_memory("canary", &global_target, 20).unwrap()[0].id,
        "memory-global"
    );
    assert_eq!(
        store.search_memory("canary", &project_a, 20).unwrap()[0].id,
        "memory-a"
    );
    assert!(
        store
            .search_memory("canary", &project_b, 20)
            .unwrap()
            .is_empty()
    );

    assert!(
        !store
            .set_memory_pinned("memory-a", &project_b, true, 2_000)
            .unwrap()
    );
    assert!(
        store
            .set_memory_pinned("memory-a", &project_a, true, 2_000)
            .unwrap()
    );
    assert!(
        !store
            .delete_memory_entry("memory-a", &global_target)
            .unwrap()
    );
    assert!(
        !store
            .delete_memory_entry("memory-global", &project_a)
            .unwrap()
    );

    assert!(matches!(
        store.update_memory_entry(&in_a, &project_b),
        Err(StoreError::InvalidAgentData(_))
    ));
    assert!(store.memory_entry("memory-a").unwrap().unwrap().pinned);
}

#[test]
fn memory_fts_tracks_writes_excludes_proposals_and_bounds_queries() {
    let (_dir, store, data) = open_store();
    let target = MemoryTarget::global();
    store
        .insert_memory_entry(&make_entry(
            "fts-entry",
            MemoryScope::Global,
            None,
            "Alpha title",
            "needleone",
            &["tagword"],
        ))
        .unwrap();
    assert_eq!(
        store.search_memory("needleone", &target, 20).unwrap().len(),
        1
    );
    assert_eq!(
        store.search_memory("tagword", &target, 20).unwrap().len(),
        1
    );
    assert_eq!(store.search_memory("alpha", &target, 20).unwrap().len(), 1);
    assert!(
        store
            .memory_entry("fts-entry")
            .unwrap()
            .unwrap()
            .last_used_at_ms
            .is_none()
    );
    assert_eq!(
        store
            .mark_memory_entries_last_used(&["fts-entry".to_owned()], 1_500)
            .unwrap(),
        1
    );
    let _ = store.search_memory("needleone", &target, 20).unwrap();
    assert_eq!(
        store
            .memory_entry("fts-entry")
            .unwrap()
            .unwrap()
            .last_used_at_ms,
        Some(1_500)
    );

    store
        .insert_memory_proposal(&make_add_proposal(
            "proposal-only",
            MemoryScope::Global,
            None,
            "Proposal title",
            "proposalonlytoken",
            &[],
        ))
        .unwrap();
    assert!(
        store
            .search_memory("proposalonlytoken", &target, 20)
            .unwrap()
            .is_empty()
    );

    let mut entry = store.memory_entry("fts-entry").unwrap().unwrap();
    entry.content = "needletwo".to_owned();
    entry.tags = vec!["newtag".to_owned()];
    entry.updated_at_ms = 2_000;
    assert!(store.update_memory_entry(&entry, &target).unwrap());
    assert!(
        store
            .search_memory("needleone", &target, 20)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store.search_memory("needletwo", &target, 20).unwrap().len(),
        1
    );
    assert_eq!(store.search_memory("newtag", &target, 20).unwrap().len(), 1);

    assert!(store.search_memory("needletwo\" OR *", &target, 20).is_ok());
    assert!(matches!(
        store.search_memory(&"x".repeat(513), &target, 20),
        Err(StoreError::InvalidAgentData(_))
    ));
    assert!(
        store
            .search_memory("needletwo", &target, 0)
            .unwrap()
            .is_empty()
    );

    let conn = Connection::open(data.join("engine.db")).unwrap();
    assert_eq!(memory_fts_matches(&conn, "needleone"), 0);
    assert_eq!(memory_fts_matches(&conn, "needletwo"), 1);
    assert_eq!(memory_fts_matches(&conn, "proposalonlytoken"), 0);

    assert!(store.delete_memory_entry("fts-entry", &target).unwrap());
    assert!(
        store
            .search_memory("needletwo", &target, 20)
            .unwrap()
            .is_empty()
    );
    assert_eq!(memory_fts_matches(&conn, "needletwo"), 0);
}

#[test]
fn memory_proposals_validate_targets_and_cascade_with_their_entries() {
    let (_dir, store, _data) = open_store();
    let target = MemoryTarget::global();
    store
        .insert_memory_entry(&make_entry(
            "target-entry",
            MemoryScope::Global,
            None,
            "Target",
            "base content",
            &["one"],
        ))
        .unwrap();
    let entry = store.memory_entry("target-entry").unwrap().unwrap();

    let add = make_add_proposal(
        "add-proposal",
        MemoryScope::Global,
        None,
        "Add",
        "add proposal",
        &[],
    );
    store.insert_memory_proposal(&add).unwrap();
    assert_eq!(store.memory_proposals(&target, 10).unwrap().len(), 1);

    let mut update = make_entry_proposal("update-proposal", &entry, MemoryProposalAction::Update);
    update.title = Some("Updated title".to_owned());
    update.content = Some("updated proposal".to_owned());
    store.insert_memory_proposal(&update).unwrap();

    let mut stale = make_entry_proposal("stale-proposal", &entry, MemoryProposalAction::Update);
    stale.base_hash = Some(hex_digest('c'));
    assert!(matches!(
        store.insert_memory_proposal(&stale),
        Err(StoreError::InvalidAgentData(_))
    ));

    let mut wrong_project =
        make_entry_proposal("wrong-project", &entry, MemoryProposalAction::Update);
    wrong_project.scope = MemoryScope::Project;
    wrong_project.project_root = Some("/tmp/project-b".to_owned());
    assert!(matches!(
        store.insert_memory_proposal(&wrong_project),
        Err(StoreError::InvalidAgentData(_))
    ));

    let mut missing_target =
        make_entry_proposal("missing-target", &entry, MemoryProposalAction::Remove);
    missing_target.target_id = Some("missing".to_owned());
    assert!(matches!(
        store.insert_memory_proposal(&missing_target),
        Err(StoreError::InvalidAgentData(_))
    ));

    let mut bad_add = add.clone();
    bad_add.id = "bad-add".to_owned();
    bad_add.target_id = Some(entry.id.clone());
    assert!(matches!(
        store.insert_memory_proposal(&bad_add),
        Err(StoreError::InvalidAgentData(_))
    ));

    let remove = make_entry_proposal("remove-proposal", &entry, MemoryProposalAction::Remove);
    store.insert_memory_proposal(&remove).unwrap();

    assert!(
        !store
            .delete_memory_proposal("add-proposal", &MemoryTarget::project("/tmp/project-a"))
            .unwrap()
    );
    assert!(
        store
            .delete_memory_proposal("add-proposal", &target)
            .unwrap()
    );

    let mut current = store.memory_entry("target-entry").unwrap().unwrap();
    current.content = "edited content".to_owned();
    current.content_hash = memory_content_hash(
        current.category,
        &current.title,
        &current.content,
        &current.tags,
    );
    current.updated_at_ms = 2_000;
    assert!(store.update_memory_entry(&current, &target).unwrap());

    let mut stale_now = make_entry_proposal("stale-now", &current, MemoryProposalAction::Update);
    stale_now.base_hash = Some(entry.content_hash.clone());
    assert!(matches!(
        store.insert_memory_proposal(&stale_now),
        Err(StoreError::InvalidAgentData(_))
    ));

    assert!(store.delete_memory_entry("target-entry", &target).unwrap());
    assert!(store.memory_proposal("update-proposal").unwrap().is_none());
    assert!(store.memory_proposal("remove-proposal").unwrap().is_none());
    assert!(store.memory_proposal("add-proposal").unwrap().is_none());
    assert!(store.memory_entry("target-entry").unwrap().is_none());
}

#[test]
fn skill_roots_are_scoped_unique_and_removal_revokes_preferences() {
    let (_dir, store, _data) = open_store();
    let root_a = make_root(
        "root-a",
        SkillRootScope::Project,
        Some("/tmp/project-a"),
        "claude",
        ".claude/skills",
    );
    let root_b = make_root(
        "root-b",
        SkillRootScope::Project,
        Some("/tmp/project-b"),
        "claude",
        ".claude/skills",
    );
    let user_root = make_root(
        "root-user",
        SkillRootScope::User,
        None,
        "claude",
        "/home/tester/.claude/skills",
    );
    store.add_skill_root(&root_a).unwrap();
    store.add_skill_root(&root_b).unwrap();
    store.add_skill_root(&user_root).unwrap();

    let mut duplicate_project = root_a.clone();
    duplicate_project.id = "root-a-duplicate".to_owned();
    assert!(store.add_skill_root(&duplicate_project).is_err());
    let mut duplicate_user = user_root.clone();
    duplicate_user.id = "root-user-duplicate".to_owned();
    assert!(store.add_skill_root(&duplicate_user).is_err());

    let pref_a = make_preference(
        "pref-a",
        SkillScope::ProjectOptional,
        Some("/tmp/project-a"),
        Some("root-a"),
        true,
        true,
    );
    let pref_b = make_preference(
        "pref-b",
        SkillScope::ProjectOptional,
        Some("/tmp/project-b"),
        Some("root-b"),
        true,
        true,
    );
    let pref_user = make_preference(
        "pref-user",
        SkillScope::UserOptional,
        None,
        Some("root-user"),
        true,
        true,
    );
    let pref_native = make_preference(
        "pref-native",
        SkillScope::UserNative,
        None,
        None,
        false,
        false,
    );
    store.set_skill_preference(&pref_a).unwrap();
    store.set_skill_preference(&pref_b).unwrap();
    store.set_skill_preference(&pref_user).unwrap();
    store.set_skill_preference(&pref_native).unwrap();

    let mut cross_bound = pref_a.clone();
    cross_bound.key = "pref-cross".to_owned();
    cross_bound.root_id = Some("root-user".to_owned());
    assert!(matches!(
        store.set_skill_preference(&cross_bound),
        Err(StoreError::InvalidAgentData(_))
    ));

    assert!(
        store
            .skill_roots_for_project("/tmp/project-a")
            .unwrap()
            .iter()
            .any(|root| root.id == "root-a")
    );
    assert!(
        store
            .skill_roots_for_project("/tmp/project-a")
            .unwrap()
            .iter()
            .any(|root| root.id == "root-user")
    );

    let wrong_binding = store
        .remove_skill_root("root-a", SkillRootScope::User, None)
        .unwrap();
    assert!(!wrong_binding.root_removed);
    assert_eq!(wrong_binding.preferences_removed, 0);
    assert!(store.skill_root("root-a").unwrap().is_some());
    assert_eq!(store.skill_preferences_for_root("root-a").unwrap().len(), 1);

    let removed = store
        .remove_skill_root("root-a", SkillRootScope::Project, Some("/tmp/project-a"))
        .unwrap();
    assert!(removed.root_removed);
    assert_eq!(removed.preferences_removed, 1);
    assert!(store.skill_root("root-a").unwrap().is_none());
    assert!(
        store
            .skill_preferences_for_root("root-a")
            .unwrap()
            .is_empty()
    );
    assert!(store.skill_preference("pref-b").unwrap().is_some());
    assert!(store.skill_preference("pref-native").unwrap().is_some());
    assert!(store.skill_preference("pref-user").unwrap().is_some());

    let readded = make_root(
        "root-a-readded",
        SkillRootScope::Project,
        Some("/tmp/project-a"),
        "claude",
        ".claude/skills",
    );
    store.add_skill_root(&readded).unwrap();
    assert!(
        store
            .skill_preferences_for_root("root-a-readded")
            .unwrap()
            .is_empty()
    );

    let removed_user = store
        .remove_skill_root("root-user", SkillRootScope::User, None)
        .unwrap();
    assert!(removed_user.root_removed);
    assert_eq!(removed_user.preferences_removed, 1);
    assert!(store.skill_preference("pref-user").unwrap().is_none());
    assert!(store.skill_preference("pref-native").unwrap().is_some());

    let conn = Connection::open(_data.join("engine.db")).unwrap();
    let roots: i64 = conn
        .query_row("SELECT COUNT(*) FROM skill_roots", [], |row| row.get(0))
        .unwrap();
    assert_eq!(roots, 2);
}

#[test]
fn skill_roots_and_preferences_validate_paths_bindings_and_pins() {
    let (_dir, store, _data) = open_store();
    let project_root = "/tmp/project-a";

    assert!(matches!(
        store.add_skill_root(&make_root(
            "absolute-project",
            SkillRootScope::Project,
            Some(project_root),
            "claude",
            "/absolute/path"
        )),
        Err(StoreError::InvalidAgentData(_))
    ));
    assert!(matches!(
        store.add_skill_root(&make_root(
            "relative-user",
            SkillRootScope::User,
            None,
            "claude",
            "relative/path"
        )),
        Err(StoreError::InvalidAgentData(_))
    ));
    assert!(matches!(
        store.add_skill_root(&make_root(
            "escaping-project",
            SkillRootScope::Project,
            Some(project_root),
            "claude",
            "../outside"
        )),
        Err(StoreError::InvalidAgentData(_))
    ));
    assert!(matches!(
        store.add_skill_root(&make_root(
            "missing-project",
            SkillRootScope::Project,
            None,
            "claude",
            ".claude/skills"
        )),
        Err(StoreError::InvalidAgentData(_))
    ));
    assert!(matches!(
        store.add_skill_root(&make_root(
            "user-with-project",
            SkillRootScope::User,
            Some(project_root),
            "claude",
            "/home/tester/.claude/skills"
        )),
        Err(StoreError::InvalidAgentData(_))
    ));

    let root = make_root(
        "optional-root",
        SkillRootScope::Project,
        Some(project_root),
        "claude",
        ".claude/skills",
    );
    store.add_skill_root(&root).unwrap();

    let mut enabled_without_pin = make_preference(
        "enabled-without-pin",
        SkillScope::ProjectOptional,
        Some(project_root),
        Some("optional-root"),
        true,
        false,
    );
    assert!(matches!(
        store.set_skill_preference(&enabled_without_pin),
        Err(StoreError::InvalidAgentData(_))
    ));
    enabled_without_pin.enabled = false;
    store.set_skill_preference(&enabled_without_pin).unwrap();

    let mut optional_without_root = make_preference(
        "optional-without-root",
        SkillScope::UserOptional,
        None,
        None,
        false,
        false,
    );
    optional_without_root.scope = SkillScope::ProjectOptional;
    optional_without_root.project_root = Some(project_root.to_owned());
    assert!(matches!(
        store.set_skill_preference(&optional_without_root),
        Err(StoreError::InvalidAgentData(_))
    ));

    let bundled = make_preference("bundled", SkillScope::Bundled, None, None, true, false);
    store.set_skill_preference(&bundled).unwrap();

    let mut bad_bundled = bundled.clone();
    bad_bundled.key = "bad-bundled".to_owned();
    bad_bundled.project_root = Some(project_root.to_owned());
    assert!(matches!(
        store.set_skill_preference(&bad_bundled),
        Err(StoreError::InvalidAgentData(_))
    ));

    let mut bad_digest = make_preference(
        "bad-digest",
        SkillScope::UserNative,
        None,
        None,
        false,
        false,
    );
    bad_digest.manifest_digest = Some("not-a-digest".to_owned());
    assert!(matches!(
        store.set_skill_preference(&bad_digest),
        Err(StoreError::InvalidAgentData(_))
    ));

    let mut bad_json = bad_digest.clone();
    bad_json.key = "bad-json".to_owned();
    bad_json.manifest_digest = None;
    bad_json.manifest = "{".to_owned();
    assert!(matches!(
        store.set_skill_preference(&bad_json),
        Err(StoreError::InvalidAgentData(_))
    ));
}

#[test]
fn agent_data_usage_counts_and_sweep_expire_only_pending_rows() {
    let (_dir, store, _data) = open_store();
    store.set_agent_profile("profile", 100).unwrap();

    let mut expired_entry = make_entry(
        "entry-expired-batch",
        MemoryScope::Global,
        None,
        "Expired batch entry",
        "sweepable batch entry",
        &[],
    );
    let expired_batch = make_batch("batch-expired", 1_000, 1_500, 1);
    store
        .insert_import_batch(
            &expired_batch,
            &[make_batch_item("batch-expired", &expired_entry, false)],
        )
        .unwrap();
    expired_entry.import_batch_id = Some("batch-expired".to_owned());
    store.insert_memory_entry(&expired_entry).unwrap();

    let mut live_entry = make_entry(
        "live-batch-entry",
        MemoryScope::Project,
        Some("/tmp/project-a"),
        "Live batch entry",
        "live batch entry",
        &[],
    );
    let live_batch = make_batch("batch-live", 1_000, 5_000, 1);
    store
        .insert_import_batch(
            &live_batch,
            &[make_batch_item("batch-live", &live_entry, false)],
        )
        .unwrap();
    live_entry.import_batch_id = Some("batch-live".to_owned());
    store.insert_memory_entry(&live_entry).unwrap();

    store
        .insert_memory_entry(&make_entry(
            "entry-project",
            MemoryScope::Project,
            Some("/tmp/project-a"),
            "Project entry",
            "project memory",
            &[],
        ))
        .unwrap();

    let mut live_proposal = make_add_proposal(
        "proposal-live",
        MemoryScope::Global,
        None,
        "Live proposal",
        "live",
        &[],
    );
    live_proposal.expires_at_ms = 5_000;
    let mut expired_proposal = live_proposal.clone();
    expired_proposal.id = "proposal-expired".to_owned();
    expired_proposal.title = Some("Expired proposal".to_owned());
    expired_proposal.expires_at_ms = 1_500;
    store.insert_memory_proposal(&live_proposal).unwrap();
    store.insert_memory_proposal(&expired_proposal).unwrap();

    store
        .insert_agent_session(&engine_store::AgentSessionRecord {
            id: "usage-session".to_owned(),
            project_root: "/tmp/project-a".to_owned(),
            title: "Usage".to_owned(),
            mode: "build".to_owned(),
            provider_id: None,
            model: None,
            created_at_ms: 1_000,
            updated_at_ms: 1_000,
        })
        .unwrap();
    for (id, role, content) in [
        ("usage-user", "user", "usage user token"),
        ("usage-assistant", "assistant", "usage assistant token"),
        ("usage-tool", "tool", "usage tool payload"),
    ] {
        store
            .insert_agent_message(&engine_store::AgentMessageRecord {
                id: id.to_owned(),
                session_id: "usage-session".to_owned(),
                role: role.to_owned(),
                content: content.to_owned(),
                metadata: None,
                created_at_ms: 1_000,
            })
            .unwrap();
    }

    let root = make_root(
        "usage-root",
        SkillRootScope::User,
        None,
        "claude",
        "/home/tester/.claude/skills",
    );
    store.add_skill_root(&root).unwrap();
    store
        .set_skill_preference(&make_preference(
            "usage-pref",
            SkillScope::UserOptional,
            None,
            Some("usage-root"),
            true,
            true,
        ))
        .unwrap();

    let usage = store.agent_data_usage().unwrap();
    assert_eq!(usage.memory_profiles, 1);
    assert_eq!(usage.memory_entries, 3);
    assert_eq!(usage.memory_proposals, 2);
    assert_eq!(usage.import_batches, 2);
    assert_eq!(usage.import_batch_items, 2);
    assert_eq!(usage.memory_index_rows, 3);
    assert_eq!(usage.agent_sessions, 1);
    assert_eq!(usage.agent_messages, 3);
    assert_eq!(usage.session_index_rows, 2);
    assert_eq!(usage.skill_roots, 1);
    assert_eq!(usage.skill_preferences, 1);
    assert_eq!(usage.skill_pins, 1);
    assert_eq!(usage.staged_previews, 0);
    assert_eq!(usage.staged_tokens, 0);

    let report = store.sweep_agent_data(2_000).unwrap();
    assert_eq!(report.proposals, 1);
    assert_eq!(report.import_batches, 1);
    assert_eq!(report.import_batch_items, 1);

    assert!(store.memory_proposal("proposal-expired").unwrap().is_none());
    assert!(store.memory_proposal("proposal-live").unwrap().is_some());
    assert!(store.import_batch("batch-expired").unwrap().is_none());
    assert!(store.import_batch("batch-live").unwrap().is_some());
    let entry = store.memory_entry("entry-expired-batch").unwrap().unwrap();
    assert!(entry.import_batch_id.is_none());
    assert_eq!(
        store
            .search_memory("sweepable", &MemoryTarget::global(), 20)
            .unwrap()
            .len(),
        1
    );
    let live = store.memory_entry("live-batch-entry").unwrap().unwrap();
    assert_eq!(live.import_batch_id.as_deref(), Some("batch-live"));
    let usage = store.agent_data_usage().unwrap();
    assert_eq!(usage.memory_entries, 3);
    assert_eq!(usage.memory_proposals, 1);
    assert_eq!(usage.import_batches, 1);
    assert_eq!(usage.import_batch_items, 1);
}

#[test]
fn session_fts_tracks_updates_and_is_removed_by_prune_and_delete_evidence() {
    let (_dir, store, data) = open_store();
    store
        .insert_agent_session(&engine_store::AgentSessionRecord {
            id: "prune-session".to_owned(),
            project_root: "/tmp/project-a".to_owned(),
            title: "Prune".to_owned(),
            mode: "build".to_owned(),
            provider_id: None,
            model: None,
            created_at_ms: 1_000,
            updated_at_ms: 1_000,
        })
        .unwrap();
    for (id, role, content, created_at_ms) in [
        ("prune-user", "user", "prunetoken", 1_001),
        ("prune-assistant", "assistant", "pruneassistant", 1_002),
        ("prune-tool", "tool", "prunetool", 1_003),
    ] {
        store
            .insert_agent_message(&engine_store::AgentMessageRecord {
                id: id.to_owned(),
                session_id: "prune-session".to_owned(),
                role: role.to_owned(),
                content: content.to_owned(),
                metadata: None,
                created_at_ms,
            })
            .unwrap();
    }
    store
        .insert_agent_session(&engine_store::AgentSessionRecord {
            id: "keep-session".to_owned(),
            project_root: "/tmp/project-a".to_owned(),
            title: "Keep".to_owned(),
            mode: "build".to_owned(),
            provider_id: None,
            model: None,
            created_at_ms: 6_000,
            updated_at_ms: 6_000,
        })
        .unwrap();
    store
        .insert_agent_message(&engine_store::AgentMessageRecord {
            id: "keep-user".to_owned(),
            session_id: "keep-session".to_owned(),
            role: "user".to_owned(),
            content: "keeptoken".to_owned(),
            metadata: None,
            created_at_ms: 6_001,
        })
        .unwrap();

    let conn = Connection::open(data.join("engine.db")).unwrap();
    assert_eq!(agent_fts_matches(&conn, "prunetoken"), 1);
    assert_eq!(agent_fts_matches(&conn, "prunetool"), 0);

    conn.execute(
        "UPDATE agent_messages SET content = 'changedtoken' WHERE id = 'prune-user'",
        [],
    )
    .unwrap();
    assert_eq!(agent_fts_matches(&conn, "prunetoken"), 0);
    assert_eq!(agent_fts_matches(&conn, "changedtoken"), 1);
    conn.execute(
        "UPDATE agent_messages SET role = 'tool' WHERE id = 'prune-user'",
        [],
    )
    .unwrap();
    assert_eq!(agent_fts_matches(&conn, "changedtoken"), 0);
    conn.execute(
        "UPDATE agent_messages
         SET role = 'assistant', content = 'restoredtoken'
         WHERE id = 'prune-user'",
        [],
    )
    .unwrap();
    assert_eq!(agent_fts_matches(&conn, "restoredtoken"), 1);
    assert_eq!(
        store
            .search_agent_messages("restoredtoken", Some(Path::new("/tmp/project-a")), 20)
            .unwrap()
            .len(),
        1
    );

    let report = store.prune_evidence(5_000, u64::MAX).unwrap();
    assert_eq!(report.agent_sessions, 1);
    assert_eq!(agent_fts_matches(&conn, "restoredtoken"), 0);
    assert_eq!(agent_fts_matches(&conn, "pruneassistant"), 0);
    assert_eq!(agent_fts_matches(&conn, "keeptoken"), 1);
    assert_eq!(store.agent_messages("prune-session").unwrap().len(), 0);

    store.delete_evidence(true).unwrap();
    assert_eq!(agent_fts_matches(&conn, "keeptoken"), 0);
    assert!(store.agent_messages("keep-session").unwrap().is_empty());
    assert!(store.agent_session("keep-session").unwrap().is_none());

    store
        .insert_agent_session(&engine_store::AgentSessionRecord {
            id: "delete-session".to_owned(),
            project_root: "/tmp/project-a".to_owned(),
            title: "Delete".to_owned(),
            mode: "build".to_owned(),
            provider_id: None,
            model: None,
            created_at_ms: 7_000,
            updated_at_ms: 7_000,
        })
        .unwrap();
    store
        .insert_agent_message(&engine_store::AgentMessageRecord {
            id: "delete-user".to_owned(),
            session_id: "delete-session".to_owned(),
            role: "user".to_owned(),
            content: "deletetoken".to_owned(),
            metadata: None,
            created_at_ms: 7_001,
        })
        .unwrap();
    assert_eq!(agent_fts_matches(&conn, "deletetoken"), 1);
    assert!(store.delete_agent_session("delete-session").unwrap());
    assert_eq!(agent_fts_matches(&conn, "deletetoken"), 0);
}

#[test]
fn memory_schema_checks_enforce_scope_project_and_field_limits() {
    let (_dir, _store, data) = open_store();
    let conn = Connection::open(data.join("engine.db")).unwrap();
    let digest = hex_digest('d');
    let tag_json = "[]";
    let base_entry = "INSERT INTO memory_entries
        (id, scope, project_root, category, title, content, tags, pinned, origin,
         content_hash, created_at_ms, updated_at_ms)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, 'user', ?8, 1, 1)";
    for (id, scope, project_root) in [
        ("global-with-root", "global", Some("/tmp/project-a")),
        ("project-without-root", "project", None),
    ] {
        assert!(
            conn.execute(
                base_entry,
                params![
                    id,
                    scope,
                    project_root,
                    "fact",
                    "title",
                    "content",
                    tag_json,
                    digest
                ],
            )
            .is_err()
        );
    }
    assert!(
        conn.execute(
            base_entry,
            params![
                "bad-category",
                "global",
                None::<&str>,
                "procedure",
                "title",
                "content",
                tag_json,
                digest
            ],
        )
        .is_err()
    );
    let too_long_title = "t".repeat(MEMORY_TITLE_MAX_CHARS + 1);
    assert!(
        conn.execute(
            base_entry,
            params![
                "bad-title",
                "global",
                None::<&str>,
                "fact",
                too_long_title,
                "content",
                tag_json,
                digest
            ],
        )
        .is_err()
    );
    let too_long_content = "c".repeat(MEMORY_CONTENT_MAX_CHARS + 1);
    assert!(
        conn.execute(
            base_entry,
            params![
                "bad-content",
                "global",
                None::<&str>,
                "fact",
                "title",
                too_long_content,
                tag_json,
                digest
            ],
        )
        .is_err()
    );
    assert!(
        conn.execute(
            base_entry,
            params![
                "bad-tags",
                "global",
                None::<&str>,
                "fact",
                "title",
                "content",
                "not json",
                digest
            ],
        )
        .is_err()
    );

    let base_proposal = "INSERT INTO memory_proposals
        (id, action, target_id, base_hash, scope, project_root, category, title,
         content, tags, pinned, origin, created_at_ms, expires_at_ms)
        VALUES (?1, 'add', NULL, NULL, ?2, ?3, 'fact', 'title', 'content',
                '[]', 0, 'agent', 1, 2)";
    assert!(
        conn.execute(
            base_proposal,
            params!["global-proposal-root", "global", Some("/tmp/project-a")]
        )
        .is_err()
    );
    assert!(
        conn.execute(
            base_proposal,
            params!["project-proposal-root", "project", None::<&str>]
        )
        .is_err()
    );
    assert!(
        conn.execute(
            "INSERT INTO memory_proposals
                (id, action, target_id, base_hash, scope, project_root, category,
                 title, content, tags, pinned, origin, created_at_ms, expires_at_ms)
             VALUES ('update-missing-target', 'update', NULL, NULL, 'global', NULL,
                     'fact', 'title', 'content', '[]', 0, 'agent', 1, 2)",
            [],
        )
        .is_err()
    );
    assert!(
        conn.execute(
            "INSERT INTO memory_proposals
                (id, action, target_id, base_hash, scope, project_root, category,
                 title, content, tags, pinned, origin, created_at_ms, expires_at_ms)
             VALUES ('expired-proposal', 'add', NULL, NULL, 'global', NULL, 'fact',
                     'title', 'content', '[]', 0, 'agent', 2, 2)",
            [],
        )
        .is_err()
    );

    assert!(
        conn.execute(
            "INSERT INTO agent_profile (id, content, content_hash, updated_at_ms)
             VALUES (1, '', ?1, 1)",
            params![digest],
        )
        .is_err()
    );
    let too_long_profile = "p".repeat(AGENT_PROFILE_MAX_CHARS + 1);
    assert!(
        conn.execute(
            "INSERT INTO agent_profile (id, content, content_hash, updated_at_ms)
             VALUES (1, ?1, ?2, 1)",
            params![too_long_profile, digest],
        )
        .is_err()
    );

    conn.execute(
        "INSERT INTO import_batches
            (id, source_format, source_version, source_digest, source_label,
             target_mapping, imported_at_ms, expires_at_ms, status, profile_replaced,
             previous_profile_content, profile_post_hash, pins_applied, entry_count)
         VALUES ('batch', 'elucid.agent-memory', 1, ?1, 'file', '{}', 1, 2,
                 'applied', 0, NULL, NULL, 0, 0)",
        params![digest],
    )
    .unwrap();
    let base_item = "INSERT INTO import_batch_items
        (batch_id, entry_id, scope, project_root, title, initial_content_hash,
         initial_updated_at_ms, initial_pinned)
        VALUES ('batch', ?1, ?2, ?3, 'title', ?4, 1, 0)";
    assert!(
        conn.execute(
            base_item,
            params!["item-global-root", "global", Some("/tmp/project-a"), digest],
        )
        .is_err()
    );
    assert!(
        conn.execute(
            base_item,
            params!["item-project-root", "project", None::<&str>, digest],
        )
        .is_err()
    );
}

#[test]
fn skill_schema_checks_enforce_bindings_uniqueness_and_pin_rules() {
    let (_dir, _store, data) = open_store();
    let conn = Connection::open(data.join("engine.db")).unwrap();
    let digest = hex_digest('e');
    let insert_root = "INSERT INTO skill_roots
        (id, scope, project_root, kind, path, read_only, added_at_ms, updated_at_ms)
        VALUES (?1, ?2, ?3, 'claude', ?4, 1, 1, 1)";
    assert!(
        conn.execute(
            insert_root,
            params![
                "bad-project-root",
                "project",
                None::<&str>,
                ".claude/skills"
            ],
        )
        .is_err()
    );
    assert!(
        conn.execute(
            insert_root,
            params![
                "bad-user-root",
                "user",
                Some("/tmp/project-a"),
                "/home/tester/.claude/skills"
            ],
        )
        .is_err()
    );
    conn.execute(
        insert_root,
        params![
            "project-root",
            "project",
            Some("/tmp/project-a"),
            ".claude/skills"
        ],
    )
    .unwrap();
    assert!(
        conn.execute(
            insert_root,
            params![
                "project-root-2",
                "project",
                Some("/tmp/project-a"),
                ".claude/skills"
            ],
        )
        .is_err()
    );
    conn.execute(
        insert_root,
        params![
            "user-root",
            "user",
            None::<&str>,
            "/home/tester/.claude/skills"
        ],
    )
    .unwrap();
    assert!(
        conn.execute(
            insert_root,
            params![
                "user-root-2",
                "user",
                None::<&str>,
                "/home/tester/.claude/skills"
            ],
        )
        .is_err()
    );

    let insert_preference = "INSERT INTO skill_preferences
        (key, scope, project_root, root_id, relative_path, name, enabled,
         manifest_digest, manifest, pinned_at_ms, reviewed_at_ms, created_at_ms,
         updated_at_ms)
        VALUES (?1, ?2, ?3, ?4, 'skills/a', 'A', ?5, ?6, '{}', ?7, NULL, 1, 2)";
    assert!(
        conn.execute(
            insert_preference,
            params![
                "pref-project-no-root",
                "project_native",
                None::<&str>,
                None::<&str>,
                false,
                None::<&str>,
                None::<i64>
            ],
        )
        .is_err()
    );
    assert!(
        conn.execute(
            insert_preference,
            params![
                "pref-user-with-root",
                "user_native",
                Some("/tmp/project-a"),
                None::<&str>,
                false,
                None::<&str>,
                None::<i64>
            ],
        )
        .is_err()
    );
    assert!(
        conn.execute(
            insert_preference,
            params![
                "pref-enabled-no-pin",
                "project_native",
                Some("/tmp/project-a"),
                None::<&str>,
                true,
                None::<&str>,
                None::<i64>
            ],
        )
        .is_err()
    );
    assert!(
        conn.execute(
            insert_preference,
            params![
                "pref-optional-no-root",
                "project_optional",
                Some("/tmp/project-a"),
                None::<&str>,
                false,
                None::<&str>,
                None::<i64>
            ],
        )
        .is_err()
    );
    conn.execute(
        insert_preference,
        params![
            "pref-enabled-pinned",
            "project_native",
            Some("/tmp/project-a"),
            None::<&str>,
            true,
            Some(digest.as_str()),
            Some(2_i64)
        ],
    )
    .unwrap();
    conn.execute(
        insert_preference,
        params![
            "pref-bundled",
            "bundled",
            None::<&str>,
            None::<&str>,
            true,
            None::<&str>,
            None::<i64>
        ],
    )
    .unwrap();
    assert!(
        conn.execute(
            insert_preference,
            params![
                "pref-bundled-with-root",
                "bundled",
                Some("/tmp/project-a"),
                None::<&str>,
                true,
                None::<&str>,
                None::<i64>
            ],
        )
        .is_err()
    );
}

#[allow(clippy::too_many_arguments)]
fn make_imported_entry(
    id: &str,
    batch_id: &str,
    scope: MemoryScope,
    project_root: Option<&str>,
    title: &str,
    content: &str,
    pinned: bool,
    updated_at_ms: i64,
) -> MemoryEntryRecord {
    let tags: Vec<String> = Vec::new();
    let mut entry = make_entry(id, scope, project_root, title, content, &[]);
    entry.origin = MemoryOrigin::Import;
    entry.import_batch_id = Some(batch_id.to_owned());
    entry.pinned = pinned;
    entry.created_at_ms = updated_at_ms;
    entry.updated_at_ms = updated_at_ms;
    entry.content_hash = memory_content_hash(MemoryCategory::Fact, title, content, &tags);
    entry
}

fn apply_test_import(
    store: &Store,
    batch: &MemoryImportBatchRecord,
    entries: &[MemoryEntryRecord],
    profile_content: Option<&str>,
) -> Result<engine_store::MemoryImportApplyReport, StoreError> {
    let items = entries
        .iter()
        .map(|entry| make_batch_item(&batch.id, entry, entry.pinned))
        .collect::<Vec<_>>();
    store.apply_memory_import(batch, &items, entries, profile_content)
}

fn open_read_connection(data: &Path) -> Connection {
    Connection::open(data.join("engine.db")).unwrap()
}

#[test]
fn memory_import_apply_is_atomic_across_entries_items_batch_and_profile() {
    let (_dir, store, _data) = open_store();
    store.set_agent_profile("old profile", 500).unwrap();
    let batch_id = "apply-batch";
    let imported_at = 10_000;
    let mut batch = make_batch(
        batch_id,
        imported_at,
        imported_at + engine_store::MEMORY_IMPORT_BATCH_TTL_MS,
        2,
    );
    batch.profile_replaced = true;
    batch.previous_profile_content = Some("old profile".to_owned());
    batch.profile_post_hash = Some(profile_content_hash("new profile"));
    batch.pins_applied = true;
    let global = make_imported_entry(
        "import-global",
        batch_id,
        MemoryScope::Global,
        None,
        "Imported global",
        "imported global content",
        false,
        imported_at,
    );
    let project = make_imported_entry(
        "import-project",
        batch_id,
        MemoryScope::Project,
        Some("/tmp/project-a"),
        "Imported project",
        "imported project content",
        true,
        imported_at,
    );
    let report = apply_test_import(
        &store,
        &batch,
        &[global.clone(), project.clone()],
        Some("new profile"),
    )
    .unwrap();
    assert_eq!(report.batch_id, batch_id);
    assert_eq!(report.entries, 2);
    assert_eq!(report.items, 2);
    assert!(report.profile_replaced);
    assert_eq!(report.expired_batches_swept, 0);

    let stored_batch = store.import_batch(batch_id).unwrap().unwrap();
    assert_eq!(stored_batch.entry_count, 2);
    let items = store.import_batch_items(batch_id).unwrap();
    assert_eq!(
        items.len(),
        usize::try_from(stored_batch.entry_count).unwrap()
    );
    assert_eq!(
        store.agent_profile().unwrap().unwrap().content,
        "new profile"
    );
    for expected in [&global, &project] {
        let stored = store.memory_entry(&expected.id).unwrap().unwrap();
        assert_eq!(stored.scope, expected.scope);
        assert_eq!(stored.project_root, expected.project_root);
        assert_eq!(stored.pinned, expected.pinned);
        assert_eq!(stored.origin, MemoryOrigin::Import);
        assert_eq!(stored.import_batch_id.as_deref(), Some(batch_id));
        assert_eq!(stored.content_hash, expected.content_hash);
    }
    let conn = open_read_connection(&_data);
    assert_eq!(memory_fts_matches(&conn, "imported"), 2);
    assert_eq!(
        store.memory_archive_usage().unwrap().entries,
        2,
        "app-wide usage counts the two imported entries"
    );

    let mismatch = store.apply_memory_import(&batch, &items[..1], &[global], None);
    assert!(
        mismatch.is_err(),
        "entry_count must match items and entries"
    );
}

#[test]
fn memory_import_apply_rolls_back_late_conflicts_profile_and_fts() {
    let (_dir, store, data) = open_store();
    store.set_agent_profile("old profile", 500).unwrap();
    let mut existing = make_entry(
        "pinned-existing",
        MemoryScope::Global,
        None,
        "Pinned existing",
        &"p".repeat(3_990),
        &[],
    );
    existing.pinned = true;
    store.insert_memory_entry(&existing).unwrap();
    let batch_id = "rollback-batch";
    let imported_at = 10_000;
    let mut batch = make_batch(
        batch_id,
        imported_at,
        imported_at + engine_store::MEMORY_IMPORT_BATCH_TTL_MS,
        2,
    );
    batch.profile_replaced = true;
    batch.previous_profile_content = Some("old profile".to_owned());
    batch.profile_post_hash = Some(profile_content_hash("new profile"));
    let first = make_imported_entry(
        "rollback-first",
        batch_id,
        MemoryScope::Global,
        None,
        "Rollback first entry",
        "rollback first content",
        false,
        imported_at,
    );
    let second = make_imported_entry(
        "rollback-second",
        batch_id,
        MemoryScope::Global,
        None,
        "Rollback second entry",
        "pinned overflow content",
        true,
        imported_at,
    );
    let error = apply_test_import(
        &store,
        &batch,
        &[first.clone(), second],
        Some("new profile"),
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("pinned memory budget"),
        "the late pinned-budget conflict must fail the apply: {error}"
    );
    assert!(store.memory_entry(&first.id).unwrap().is_none());
    assert!(store.memory_entry("rollback-second").unwrap().is_none());
    assert!(store.import_batch(batch_id).unwrap().is_none());
    assert!(store.import_batches(10).unwrap().is_empty());
    assert_eq!(
        store.memory_entry(&existing.id).unwrap().unwrap().id,
        existing.id
    );
    assert_eq!(
        store.agent_profile().unwrap().unwrap().content,
        "old profile",
        "the profile replacement must roll back with the entries"
    );
    let conn = open_read_connection(&data);
    assert_eq!(memory_fts_matches(&conn, "rollback"), 0);
    assert_eq!(memory_fts_matches(&conn, "Pinned"), 1);
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM import_batch_items", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );

    // A duplicate entry id fails after some rows are inserted; it must also
    // roll back the batch, its first entries, FTS rows and the profile.
    let duplicate_batch_id = "duplicate-conflict-batch";
    let mut duplicate_batch = make_batch(
        duplicate_batch_id,
        imported_at + 1,
        imported_at + 1 + engine_store::MEMORY_IMPORT_BATCH_TTL_MS,
        2,
    );
    duplicate_batch.profile_replaced = true;
    duplicate_batch.previous_profile_content = Some("old profile".to_owned());
    duplicate_batch.profile_post_hash = Some(profile_content_hash("new profile"));
    let fresh = make_imported_entry(
        "duplicate-fresh",
        duplicate_batch_id,
        MemoryScope::Global,
        None,
        "Duplicate fresh entry",
        "duplicate fresh content",
        false,
        imported_at + 1,
    );
    let colliding = make_imported_entry(
        "pinned-existing",
        duplicate_batch_id,
        MemoryScope::Global,
        None,
        "Duplicate colliding entry",
        "duplicate colliding content",
        false,
        imported_at + 1,
    );
    let error = apply_test_import(
        &store,
        &duplicate_batch,
        &[fresh, colliding],
        Some("new profile"),
    )
    .unwrap_err();
    assert!(error.to_string().contains("sqlite"), "{error}");
    assert!(store.memory_entry("duplicate-fresh").unwrap().is_none());
    assert!(store.import_batch(duplicate_batch_id).unwrap().is_none());
    assert_eq!(
        store.agent_profile().unwrap().unwrap().content,
        "old profile"
    );
    assert_eq!(memory_fts_matches(&conn, "Duplicate"), 0);
}

#[test]
fn memory_import_apply_refuses_the_101st_live_batch_without_evicting() {
    let (_dir, store, _data) = open_store();
    let now = 10_000;
    let mut ids = Vec::new();
    for index in 0..engine_store::MEMORY_IMPORT_LIVE_BATCH_MAX {
        let id = format!("live-batch-{index}");
        let batch = make_batch(&id, now, now + engine_store::MEMORY_IMPORT_BATCH_TTL_MS, 0);
        store.insert_import_batch(&batch, &[]).unwrap();
        ids.push(id);
    }
    let extra_id = "refused-batch";
    let extra = make_batch(
        extra_id,
        now + 1,
        now + 1 + engine_store::MEMORY_IMPORT_BATCH_TTL_MS,
        0,
    );
    let error = apply_test_import(&store, &extra, &[], None).unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains("import batch cap reached: 100 live import batches of 100"),
        "{message}"
    );
    assert!(store.import_batch(extra_id).unwrap().is_none());
    for id in &ids {
        assert!(
            store.import_batch(id).unwrap().is_some(),
            "no live batch may be evicted: {id}"
        );
    }
    assert_eq!(
        store.import_batches(200).unwrap().len(),
        usize::try_from(engine_store::MEMORY_IMPORT_LIVE_BATCH_MAX).unwrap()
    );
}

#[test]
fn memory_import_apply_sweeps_expired_batches_before_the_cap() {
    let (_dir, store, _data) = open_store();
    let now = 100_000;
    for index in 0..engine_store::MEMORY_IMPORT_LIVE_BATCH_MAX {
        let id = format!("expired-batch-{index}");
        let batch = make_batch(&id, 100, 500, 0);
        store.insert_import_batch(&batch, &[]).unwrap();
    }
    let live_id = "live-batch";
    let live = make_batch(
        live_id,
        now,
        now + engine_store::MEMORY_IMPORT_BATCH_TTL_MS,
        0,
    );
    store.insert_import_batch(&live, &[]).unwrap();
    let new_id = "after-sweep-batch";
    let new_batch = make_batch(
        new_id,
        now + 1,
        now + 1 + engine_store::MEMORY_IMPORT_BATCH_TTL_MS,
        0,
    );
    let report = apply_test_import(&store, &new_batch, &[], None).unwrap();
    assert_eq!(
        report.expired_batches_swept,
        engine_store::MEMORY_IMPORT_LIVE_BATCH_MAX
    );
    assert!(store.import_batch(new_id).unwrap().is_some());
    assert!(store.import_batch(live_id).unwrap().is_some());
    for index in 0..engine_store::MEMORY_IMPORT_LIVE_BATCH_MAX {
        assert!(
            store
                .import_batch(&format!("expired-batch-{index}"))
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn memory_import_undo_removes_only_unchanged_entries_and_restores_profile() {
    let (_dir, store, data) = open_store();
    store.set_agent_profile("old profile", 500).unwrap();
    let batch_id = "undo-batch";
    let imported_at = 10_000;
    let mut batch = make_batch(
        batch_id,
        imported_at,
        imported_at + engine_store::MEMORY_IMPORT_BATCH_TTL_MS,
        4,
    );
    batch.profile_replaced = true;
    batch.previous_profile_content = Some("old profile".to_owned());
    batch.profile_post_hash = Some(profile_content_hash("new profile"));
    let removed = make_imported_entry(
        "undo-remove",
        batch_id,
        MemoryScope::Global,
        None,
        "Undo remove",
        "undo remove content",
        false,
        imported_at,
    );
    let changed = make_imported_entry(
        "undo-change",
        batch_id,
        MemoryScope::Global,
        None,
        "Undo change",
        "undo change content",
        false,
        imported_at,
    );
    let deleted = make_imported_entry(
        "undo-delete",
        batch_id,
        MemoryScope::Global,
        None,
        "Undo delete",
        "undo delete content",
        false,
        imported_at,
    );
    let pinned = make_imported_entry(
        "undo-pin",
        batch_id,
        MemoryScope::Global,
        None,
        "Undo pin",
        "undo pin content",
        false,
        imported_at,
    );
    apply_test_import(
        &store,
        &batch,
        &[
            removed.clone(),
            changed.clone(),
            deleted.clone(),
            pinned.clone(),
        ],
        Some("new profile"),
    )
    .unwrap();

    let mut edited = changed.clone();
    edited.title = "Edited after import".to_owned();
    edited.content = "edited after import content".to_owned();
    edited.updated_at_ms = 20_000;
    edited.content_hash = memory_content_hash(
        edited.category,
        &edited.title,
        &edited.content,
        &edited.tags,
    );
    assert!(
        store
            .update_memory_entry(&edited, &MemoryTarget::global())
            .unwrap()
    );
    assert!(
        store
            .delete_memory_entry(&deleted.id, &MemoryTarget::global())
            .unwrap()
    );
    assert!(
        store
            .set_memory_pinned(&pinned.id, &MemoryTarget::global(), true, 20_001)
            .unwrap()
    );
    store
        .set_agent_profile("user profile later", 20_002)
        .unwrap();
    let proposal = make_entry_proposal("undo-proposal", &removed, MemoryProposalAction::Remove);
    store.insert_memory_proposal(&proposal).unwrap();

    let outcome = store.undo_memory_import(batch_id, None, 30_000).unwrap();
    assert_eq!(outcome.entries_removed, 1);
    assert_eq!(outcome.entries_changed, 1);
    assert_eq!(outcome.entries_deleted, 1);
    assert_eq!(outcome.entries_pin_changed, 1);
    assert!(!outcome.profile_restored);
    assert!(outcome.profile_conflict);
    assert!(outcome.profile_snapshot_dropped);
    assert_eq!(outcome.items_removed, 1);
    assert_eq!(outcome.items_remaining, 3);
    assert!(!outcome.batch_deleted);
    assert_eq!(outcome.conflicts.len(), 4);
    assert!(
        outcome.conflicts.iter().any(|conflict| {
            conflict.kind == engine_store::MemoryImportUndoConflictKind::Profile
        })
    );
    assert!(store.memory_entry(&removed.id).unwrap().is_none());
    assert!(store.memory_proposal("undo-proposal").unwrap().is_none());
    assert_eq!(
        store.memory_entry(&changed.id).unwrap().unwrap().title,
        "Edited after import"
    );
    assert!(store.memory_entry(&pinned.id).unwrap().unwrap().pinned);
    assert_eq!(
        store.agent_profile().unwrap().unwrap().content,
        "user profile later"
    );
    let stored_batch = store.import_batch(batch_id).unwrap().unwrap();
    assert!(!stored_batch.profile_replaced);
    assert!(stored_batch.previous_profile_content.is_none());
    assert!(stored_batch.profile_post_hash.is_none());
    assert_eq!(stored_batch.entry_count, 3);
    assert_eq!(store.import_batch_items(batch_id).unwrap().len(), 3);
    let conn = open_read_connection(&data);
    assert_eq!(memory_fts_matches(&conn, "Undo"), 1);

    let second = store.undo_memory_import(batch_id, None, 30_001).unwrap();
    assert_eq!(second.entries_removed, 0);
    assert_eq!(second.entries_changed, 1);
    assert_eq!(second.entries_deleted, 1);
    assert_eq!(second.entries_pin_changed, 1);
    assert!(!second.profile_conflict);
    assert_eq!(second.items_remaining, 3);
}

#[test]
fn memory_import_undo_restores_prior_profile_and_deletes_empty_batch() {
    let (_dir, store, data) = open_store();
    store.set_agent_profile("old profile", 500).unwrap();
    let batch_id = "profile-undo-batch";
    let imported_at = 10_000;
    let mut batch = make_batch(
        batch_id,
        imported_at,
        imported_at + engine_store::MEMORY_IMPORT_BATCH_TTL_MS,
        2,
    );
    batch.profile_replaced = true;
    batch.previous_profile_content = Some("old profile".to_owned());
    batch.profile_post_hash = Some(profile_content_hash("new profile"));
    let first = make_imported_entry(
        "profile-undo-first",
        batch_id,
        MemoryScope::Global,
        None,
        "Profile undo first",
        "profile undo first content",
        false,
        imported_at,
    );
    let second = make_imported_entry(
        "profile-undo-second",
        batch_id,
        MemoryScope::Global,
        None,
        "Profile undo second",
        "profile undo second content",
        false,
        imported_at,
    );
    apply_test_import(
        &store,
        &batch,
        &[first.clone(), second.clone()],
        Some("new profile"),
    )
    .unwrap();
    let proposal = make_entry_proposal(
        "profile-undo-proposal",
        &first,
        MemoryProposalAction::Remove,
    );
    store.insert_memory_proposal(&proposal).unwrap();

    let outcome = store.undo_memory_import(batch_id, None, 20_000).unwrap();
    assert_eq!(outcome.entries_removed, 2);
    assert!(outcome.profile_restored);
    assert!(!outcome.profile_cleared);
    assert!(!outcome.profile_conflict);
    assert!(outcome.profile_snapshot_dropped);
    assert_eq!(outcome.items_removed, 2);
    assert_eq!(outcome.items_remaining, 0);
    assert!(outcome.batch_deleted);
    assert!(outcome.conflicts.is_empty());
    assert!(store.memory_entry(&first.id).unwrap().is_none());
    assert!(store.memory_entry(&second.id).unwrap().is_none());
    assert!(
        store
            .memory_proposal("profile-undo-proposal")
            .unwrap()
            .is_none()
    );
    assert!(store.import_batch(batch_id).unwrap().is_none());
    assert!(store.import_batch_items(batch_id).unwrap().is_empty());
    assert_eq!(
        store.agent_profile().unwrap().unwrap().content,
        "old profile"
    );
    let conn = open_read_connection(&data);
    assert_eq!(memory_fts_matches(&conn, "Profile"), 0);
}

#[test]
fn memory_import_undo_clears_profile_when_the_prior_profile_was_absent() {
    let (_dir, store, _data) = open_store();
    let batch_id = "profile-clear-batch";
    let imported_at = 10_000;
    let mut batch = make_batch(
        batch_id,
        imported_at,
        imported_at + engine_store::MEMORY_IMPORT_BATCH_TTL_MS,
        0,
    );
    batch.profile_replaced = true;
    batch.previous_profile_content = None;
    batch.profile_post_hash = Some(profile_content_hash("imported profile"));
    apply_test_import(&store, &batch, &[], Some("imported profile")).unwrap();
    assert_eq!(
        store.agent_profile().unwrap().unwrap().content,
        "imported profile"
    );
    let outcome = store.undo_memory_import(batch_id, None, 20_000).unwrap();
    assert!(outcome.profile_restored);
    assert!(outcome.profile_cleared);
    assert!(outcome.batch_deleted);
    assert!(store.agent_profile().unwrap().is_none());
}

#[test]
fn memory_import_undo_refuses_another_projects_batch_without_changes() {
    let (_dir, store, _data) = open_store();
    let batch_id = "project-undo-batch";
    let imported_at = 10_000;
    let batch = make_batch(
        batch_id,
        imported_at,
        imported_at + engine_store::MEMORY_IMPORT_BATCH_TTL_MS,
        1,
    );
    let entry = make_imported_entry(
        "project-undo-entry",
        batch_id,
        MemoryScope::Project,
        Some("/tmp/project-a"),
        "Project undo entry",
        "project undo content",
        false,
        imported_at,
    );
    apply_test_import(&store, &batch, std::slice::from_ref(&entry), None).unwrap();
    let error = store
        .undo_memory_import(batch_id, Some("/tmp/project-b"), 20_000)
        .unwrap_err();
    assert!(error.to_string().contains("current memory view"), "{error}");
    let error = store
        .undo_memory_import(batch_id, None, 20_000)
        .unwrap_err();
    assert!(error.to_string().contains("current memory view"), "{error}");
    assert!(store.memory_entry(&entry.id).unwrap().is_some());
    assert!(store.import_batch(batch_id).unwrap().is_some());
    assert_eq!(store.import_batch_items(batch_id).unwrap().len(), 1);

    let outcome = store
        .undo_memory_import(batch_id, Some("/tmp/project-a"), 20_000)
        .unwrap();
    assert_eq!(outcome.entries_removed, 1);
    assert!(store.memory_entry(&entry.id).unwrap().is_none());
    assert!(store.import_batch(batch_id).unwrap().is_none());
}

#[test]
fn memory_import_batch_expiry_keeps_entries_and_clears_their_batch_links() {
    let (_dir, store, _data) = open_store();
    let batch_id = "expiring-batch";
    let imported_at = 10_000;
    let expires = imported_at + engine_store::MEMORY_IMPORT_BATCH_TTL_MS;
    let batch = make_batch(batch_id, imported_at, expires, 1);
    let entry = make_imported_entry(
        "expiring-entry",
        batch_id,
        MemoryScope::Global,
        None,
        "Expiring entry",
        "expiring content",
        false,
        imported_at,
    );
    apply_test_import(&store, &batch, std::slice::from_ref(&entry), None).unwrap();
    assert_eq!(
        store
            .memory_entry(&entry.id)
            .unwrap()
            .unwrap()
            .import_batch_id,
        Some(batch_id.to_owned())
    );
    let report = store.sweep_agent_data(expires + 1).unwrap();
    assert_eq!(report.import_batches, 1);
    assert_eq!(report.import_batch_items, 1);
    let stored = store.memory_entry(&entry.id).unwrap().unwrap();
    assert!(stored.import_batch_id.is_none());
    assert!(store.import_batch(batch_id).unwrap().is_none());
    assert!(store.import_batch_items(batch_id).unwrap().is_empty());
}

// ---------------------------------------------------------------------------
// Task 7: session recall, role exclusion, session FTS and admin wipes.
// ---------------------------------------------------------------------------

fn insert_session(store: &Store, id: &str, project_root: &str, title: &str, updated_at_ms: i64) {
    store
        .insert_agent_session(&engine_store::AgentSessionRecord {
            id: id.to_owned(),
            project_root: project_root.to_owned(),
            title: title.to_owned(),
            mode: "ask".to_owned(),
            provider_id: None,
            model: None,
            created_at_ms: updated_at_ms,
            updated_at_ms,
        })
        .unwrap();
}

fn insert_message(
    store: &Store,
    id: &str,
    session_id: &str,
    role: &str,
    content: &str,
    created_at_ms: i64,
) {
    store
        .insert_agent_message(&engine_store::AgentMessageRecord {
            id: id.to_owned(),
            session_id: session_id.to_owned(),
            role: role.to_owned(),
            content: content.to_owned(),
            metadata: None,
            created_at_ms,
        })
        .unwrap();
}

/// Seed one row of every category the P3-17 full wipe enumerates, including
/// categories that only the Engine can count (there are no staging rows here).
fn seed_admin_fixture(store: &Store, data: &Path) {
    store.set_agent_profile("profile body", 1_000).unwrap();
    store
        .insert_memory_entry(&make_entry(
            "admin-global",
            MemoryScope::Global,
            None,
            "Global admin entry",
            "global body",
            &[],
        ))
        .unwrap();
    store
        .insert_memory_entry(&make_entry(
            "admin-project",
            MemoryScope::Project,
            Some("/tmp/project-a"),
            "Project admin entry",
            "project body",
            &[],
        ))
        .unwrap();
    store
        .insert_memory_entry(&make_entry(
            "admin-project-b",
            MemoryScope::Project,
            Some("/tmp/project-b"),
            "Other project admin entry",
            "other project body",
            &[],
        ))
        .unwrap();
    store
        .insert_memory_proposal(&make_add_proposal(
            "admin-proposal",
            MemoryScope::Global,
            None,
            "Admin proposal",
            "proposal body",
            &[],
        ))
        .unwrap();
    let item_entry = make_entry(
        "admin-batch-entry",
        MemoryScope::Global,
        None,
        "Batch entry",
        "batch body",
        &[],
    );
    store
        .insert_import_batch(
            &make_batch("admin-batch", 1_000, 5_000, 1),
            &[make_batch_item("admin-batch", &item_entry, false)],
        )
        .unwrap();

    store
        .add_skill_root(&make_root(
            "admin-root",
            SkillRootScope::User,
            None,
            "custom",
            "/tmp/user-skills",
        ))
        .unwrap();
    let mut optional = make_preference(
        "admin-optional",
        SkillScope::UserOptional,
        None,
        Some("admin-root"),
        true,
        true,
    );
    optional.manifest_digest = Some(hex_digest('c'));
    store.set_skill_preference(&optional).unwrap();
    let bundled = make_preference(
        "admin-bundled",
        SkillScope::Bundled,
        None,
        None,
        true,
        false,
    );
    store.set_skill_preference(&bundled).unwrap();

    insert_session(
        store,
        "admin-session",
        "/tmp/project-a",
        "Admin session",
        1_000,
    );
    insert_message(
        store,
        "admin-user-message",
        "admin-session",
        "user",
        "adminusertoken",
        1_000,
    );
    insert_message(
        store,
        "admin-tool-message",
        "admin-session",
        "tool",
        "admintooltoken",
        1_001,
    );
    insert_session(
        store,
        "admin-session-b",
        "/tmp/project-b",
        "Admin session B",
        1_000,
    );
    insert_message(
        store,
        "admin-user-message-b",
        "admin-session-b",
        "user",
        "adminbprojecttoken",
        1_000,
    );
    store
        .insert_agent_file_change(&engine_store::AgentFileChangeRecord {
            id: "admin-change".to_owned(),
            session_id: "admin-session".to_owned(),
            tool_call_id: "admin-call".to_owned(),
            path: "src/a.js".to_owned(),
            action: "write".to_owned(),
            before_hash: None,
            after_hash: None,
            before_content: None,
            after_content: Some("changed".to_owned()),
            created_at_ms: 1_000,
        })
        .unwrap();
    store
        .upsert_ai_provider(&engine_store::AiProviderRecord {
            id: "admin-provider".to_owned(),
            name: "Admin provider".to_owned(),
            kind: "openai_compatible".to_owned(),
            base_url: "http://127.0.0.1:1".to_owned(),
            model: "admin-model".to_owned(),
            timeout_ms: 1_000,
            context_tokens: 4_000,
            is_default: true,
        })
        .unwrap();
    store
        .set_app_setting("memory.recall.cross_project.v1", "true")
        .unwrap();
    fs::write(data.join("admin-export.json"), b"export bytes").unwrap();

    let conn = Connection::open(data.join("engine.db")).unwrap();
    conn.execute(
        "INSERT INTO run_sessions (session_id, project_root, plan_json, state, started_at_ms)
         VALUES ('admin-run', '/tmp/project-a', '{}', 'completed', 1000)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO actions (id, session_id, kind, label, root_trace_ids, started_at_ms, status,
             source_refs, project_root)
         VALUES ('admin-action', 'admin-run', 'ui', 'Admin action', '[]', 1000,
             'completed', '[]', '/tmp/project-a')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO steps (trace_id, span_id, action_id, kind, stage, name, status,
             started_at_ms, duration_ms, attributes, source, source_resolution, call_site,
             frames, links, value_refs)
         VALUES ('admin-trace', 'admin-span', 'admin-action', 'span', 'service', 'admin step',
             'ok', 1000, 0, '{}', '{}', 'local', '{}', '[]', '[]', '[]')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO payloads (hash, media_type, content, truncated, redaction)
         VALUES ('admin-payload', 'text/plain', X'61646D696E', 0, 'none')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO ai_answers (id, target_kind, target_id, question, answer, provider_id,
             provider_name, model, citations, sources, created_at_ms)
         VALUES ('admin-answer', 'file', NULL, 'q', 'a', 'admin-provider', 'Admin provider',
             'admin-model', '[]', '{}', 1000)",
        [],
    )
    .unwrap();
}

#[test]
fn session_search_is_quoted_or_excludes_non_human_roles_and_bounds_queries() {
    let (_dir, store, _data) = open_store();
    insert_session(&store, "recall-a", "/tmp/project-a", "Project A", 2_000);
    insert_session(&store, "recall-b", "/tmp/project-b", "Project B", 2_000);
    insert_message(&store, "a-user", "recall-a", "user", "alphaonly", 1_000);
    insert_message(
        &store,
        "a-assistant",
        "recall-a",
        "assistant",
        "betaonly",
        1_001,
    );
    insert_message(
        &store,
        "a-tool",
        "recall-a",
        "tool",
        "toolpayloadonly alphaonly",
        1_002,
    );
    insert_message(
        &store,
        "a-context",
        "recall-a",
        "context",
        "contextpayloadonly alphaonly",
        1_003,
    );
    insert_message(
        &store,
        "a-tool-result",
        "recall-a",
        "tool_result",
        "toolresultpayloadonly alphaonly",
        1_004,
    );
    insert_message(&store, "b-user", "recall-b", "user", "alphaonly", 1_005);
    insert_message(
        &store,
        "b-assistant",
        "recall-b",
        "assistant",
        "betaonly",
        1_006,
    );

    // Quoted-OR term semantics: two separate terms match every human message
    // containing either term. AND or a phrase would match none.
    let hits = store
        .search_agent_messages("alphaonly betaonly", None, 20)
        .unwrap();
    assert_eq!(hits.len(), 4, "OR semantics across all human messages");
    for query in ["alphaonly AND betaonly", "\"alphaonly betaonly\""] {
        assert_eq!(
            store.search_agent_messages(query, None, 20).unwrap().len(),
            4,
            "the quoted-OR tokenizer must ignore FTS syntax in {query:?}"
        );
    }
    assert!(
        store
            .search_agent_messages("toolpayloadonly", None, 20)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .search_agent_messages("contextpayloadonly", None, 20)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .search_agent_messages("toolresultpayloadonly", None, 20)
            .unwrap()
            .is_empty()
    );

    let page = store.agent_session_message_page("recall-a", 0, 10).unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(page.messages.len(), 2);
    assert_eq!(page.messages[0].role, "user");
    assert_eq!(page.messages[1].role, "assistant");
    let filtered = store
        .search_agent_messages("alphaonly", Some(Path::new("/tmp/project-b")), 20)
        .unwrap();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].session_id, "recall-b");

    let projects = store.agent_session_projects().unwrap();
    assert_eq!(projects, vec!["/tmp/project-a", "/tmp/project-b"]);

    assert!(matches!(
        store.search_agent_messages(&"x".repeat(513), None, 20),
        Err(StoreError::InvalidAgentData(_))
    ));
    for index in 0..25 {
        insert_message(
            &store,
            &format!("many-{index}"),
            "recall-b",
            "user",
            "manyhits",
            3_000 + index,
        );
    }
    assert_eq!(
        store
            .search_agent_messages("manyhits", None, 100)
            .unwrap()
            .len(),
        20,
        "search results are capped at the top 20"
    );
    // Backfill/update paths keep the index limited to human messages.
    let conn = Connection::open(_data.join("engine.db")).unwrap();
    assert_eq!(agent_fts_matches(&conn, "toolpayloadonly"), 0);
    assert_eq!(agent_fts_matches(&conn, "alphaonly"), 2);
}

#[test]
fn admin_memory_wipe_removes_memory_only_and_preserves_sessions_evidence_skills_settings() {
    let (_dir, store, data) = open_store();
    seed_admin_fixture(&store, &data);

    let counts = store.wipe_agent_memory().unwrap();
    assert_eq!(counts.memory_profiles, Some(1));
    assert_eq!(counts.memory_entries, Some(3));
    assert_eq!(counts.memory_proposals, Some(1));
    assert_eq!(counts.import_batches, Some(1));
    assert_eq!(counts.import_batch_items, Some(1));
    assert_eq!(counts.memory_index_rows, Some(3));
    assert_eq!(
        counts.staged_previews, None,
        "the Store cannot count staging"
    );
    assert_eq!(counts.staged_tokens, None);

    assert!(store.agent_profile().unwrap().is_none());
    assert!(
        store
            .memory_entries(&MemoryTarget::global(), 10)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .memory_proposals(&MemoryTarget::global(), 10)
            .unwrap()
            .is_empty()
    );
    assert!(store.import_batches(10).unwrap().is_empty());
    let conn = Connection::open(data.join("engine.db")).unwrap();
    assert_eq!(memory_fts_matches(&conn, "global"), 0);
    assert_eq!(memory_fts_matches(&conn, "project"), 0);

    let usage = store.agent_data_usage().unwrap();
    assert_eq!(usage.actions, 1);
    assert_eq!(usage.steps, 1);
    assert_eq!(usage.payloads, 1);
    assert_eq!(usage.run_sessions, 1);
    assert_eq!(usage.answers, 1);
    assert_eq!(usage.agent_sessions, 2);
    assert_eq!(usage.agent_messages, 3);
    assert_eq!(usage.agent_file_changes, 1);
    assert_eq!(usage.memory_profiles, 0);
    assert_eq!(usage.memory_entries, 0);
    assert_eq!(usage.memory_proposals, 0);
    assert_eq!(usage.import_batches, 0);
    assert_eq!(usage.import_batch_items, 0);
    assert_eq!(usage.memory_index_rows, 0);
    assert_eq!(usage.session_index_rows, 2);
    assert_eq!(usage.skill_preferences, 2);
    assert_eq!(usage.skill_pins, 1);
    assert_eq!(usage.skill_roots, 1);
    let memory_fts_rows = fts_indexed_rows(&conn, "memory_entries_fts");
    let session_fts_rows = fts_indexed_rows(&conn, "agent_messages_fts");
    assert_eq!(
        usage.memory_index_rows,
        u64::try_from(memory_fts_rows).unwrap()
    );
    assert_eq!(
        usage.session_index_rows,
        u64::try_from(session_fts_rows).unwrap()
    );
    assert_eq!(store.agent_messages("admin-session").unwrap().len(), 2);
    assert_eq!(store.ai_providers().unwrap().len(), 1);
    assert_eq!(
        store
            .app_setting("memory.recall.cross_project.v1")
            .unwrap()
            .as_deref(),
        Some("true")
    );
    assert_eq!(agent_fts_matches(&conn, "adminusertoken"), 1);
    assert!(data.join("admin-export.json").is_file());
}

#[test]
fn admin_full_wipe_enumerates_every_category_and_preserves_roots_settings_exports_providers() {
    let (_dir, store, data) = open_store();
    seed_admin_fixture(&store, &data);

    let (memory_fts_before, session_fts_before) = {
        let conn = Connection::open(data.join("engine.db")).unwrap();
        (
            fts_indexed_rows(&conn, "memory_entries_fts"),
            fts_indexed_rows(&conn, "agent_messages_fts"),
        )
    };
    assert_eq!(memory_fts_before, 3);
    assert_eq!(session_fts_before, 2);
    let counts = store.wipe_agent_data().unwrap();
    assert_eq!(counts.actions, Some(1));
    assert_eq!(counts.steps, Some(1));
    assert_eq!(counts.payloads, Some(1));
    assert_eq!(counts.run_sessions, Some(1));
    assert_eq!(counts.answers, Some(1));
    assert_eq!(counts.agent_sessions, Some(2));
    assert_eq!(counts.agent_messages, Some(3));
    assert_eq!(counts.agent_file_changes, Some(1));
    assert_eq!(counts.memory_profiles, Some(1));
    assert_eq!(counts.memory_entries, Some(3));
    assert_eq!(counts.memory_proposals, Some(1));
    assert_eq!(counts.import_batches, Some(1));
    assert_eq!(counts.import_batch_items, Some(1));
    assert_eq!(
        counts.memory_index_rows,
        Some(u64::try_from(memory_fts_before).unwrap()),
        "memory index count must equal the FTS row count"
    );
    assert_eq!(
        counts.session_index_rows,
        Some(u64::try_from(session_fts_before).unwrap()),
        "session index count must equal the FTS row count"
    );
    assert_eq!(counts.skill_preferences, Some(2));
    assert_eq!(counts.skill_pins, Some(1));
    assert_eq!(counts.staged_previews, None);
    assert_eq!(counts.staged_tokens, None);

    let usage = store.agent_data_usage().unwrap();
    assert_eq!(usage.actions, 0);
    assert_eq!(usage.steps, 0);
    assert_eq!(usage.payloads, 0);
    assert_eq!(usage.run_sessions, 0);
    assert_eq!(usage.answers, 0);
    assert_eq!(usage.agent_sessions, 0);
    assert_eq!(usage.agent_messages, 0);
    assert_eq!(usage.agent_file_changes, 0);
    assert_eq!(usage.memory_profiles, 0);
    assert_eq!(usage.memory_entries, 0);
    assert_eq!(usage.memory_proposals, 0);
    assert_eq!(usage.import_batches, 0);
    assert_eq!(usage.import_batch_items, 0);
    assert_eq!(usage.memory_index_rows, 0);
    assert_eq!(usage.session_index_rows, 0);
    assert_eq!(usage.skill_preferences, 0);
    assert_eq!(usage.skill_pins, 0);
    assert_eq!(usage.skill_roots, 1, "optional-root records are preserved");
    assert!(store.skill_roots().unwrap().len() == 1);
    assert_eq!(store.ai_providers().unwrap().len(), 1);
    assert_eq!(
        store
            .app_setting("memory.recall.cross_project.v1")
            .unwrap()
            .as_deref(),
        Some("true")
    );
    assert!(data.join("admin-export.json").is_file());

    let conn = Connection::open(data.join("engine.db")).unwrap();
    assert_eq!(memory_fts_matches(&conn, "global"), 0);
    assert_eq!(memory_fts_matches(&conn, "project"), 0);
    assert_eq!(agent_fts_matches(&conn, "adminusertoken"), 0);
    assert_eq!(agent_fts_matches(&conn, "admintooltoken"), 0);
    for table in [
        "actions",
        "steps",
        "payloads",
        "run_sessions",
        "ai_answers",
        "agent_sessions",
        "agent_messages",
        "agent_file_changes",
        "agent_profile",
        "memory_entries",
        "memory_proposals",
        "import_batches",
        "import_batch_items",
        "skill_preferences",
    ] {
        let remaining: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(
            remaining, 0,
            "table {table} must be empty after the full wipe"
        );
    }
}

#[test]
fn admin_wipes_roll_back_the_whole_transaction_when_a_late_delete_fails() {
    let (_dir, store, data) = open_store();
    seed_admin_fixture(&store, &data);
    let before = store.agent_data_usage().unwrap();
    let conn = Connection::open(data.join("engine.db")).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER block_skill_preference_delete
         BEFORE DELETE ON skill_preferences
         BEGIN SELECT RAISE(ABORT, 'blocked'); END;",
    )
    .unwrap();
    drop(conn);

    assert!(store.wipe_agent_data().is_err());
    let after = store.agent_data_usage().unwrap();
    assert_eq!(
        after, before,
        "a failed full wipe must roll back every table"
    );
    assert_eq!(store.agent_messages("admin-session").unwrap().len(), 2);
    let conn = Connection::open(data.join("engine.db")).unwrap();
    let actions: i64 = conn
        .query_row("SELECT COUNT(*) FROM actions", [], |row| row.get(0))
        .unwrap();
    assert_eq!(actions, 1, "a failed full wipe must roll back every table");

    let conn = Connection::open(data.join("engine.db")).unwrap();
    conn.execute_batch("DROP TRIGGER block_skill_preference_delete;")
        .unwrap();
    drop(conn);
    let counts = store.wipe_agent_data().unwrap();
    assert_eq!(counts.agent_sessions, Some(2));

    // The narrower memory wipe is transactional too.
    store
        .insert_memory_entry(&make_entry(
            "rollback-entry",
            MemoryScope::Global,
            None,
            "Rollback entry",
            "rollback body",
            &[],
        ))
        .unwrap();
    let conn = Connection::open(data.join("engine.db")).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER block_memory_entry_delete
         BEFORE DELETE ON memory_entries
         BEGIN SELECT RAISE(ABORT, 'blocked'); END;",
    )
    .unwrap();
    drop(conn);
    assert!(store.wipe_agent_memory().is_err());
    assert!(
        !store
            .memory_entries(&MemoryTarget::global(), 10)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn memory_import_apply_allows_the_hundredth_live_batch_and_refuses_the_hundred_first() {
    let (_dir, store, _data) = open_store();
    let now = 10_000;
    for index in 0..99 {
        let id = format!("live-{index}");
        let batch = make_batch(&id, now, now + engine_store::MEMORY_IMPORT_BATCH_TTL_MS, 0);
        store.insert_import_batch(&batch, &[]).unwrap();
    }
    let hundred = make_batch(
        "live-99",
        now + 1,
        now + 1 + engine_store::MEMORY_IMPORT_BATCH_TTL_MS,
        0,
    );
    let report = apply_test_import(&store, &hundred, &[], None).unwrap();
    assert_eq!(report.expired_batches_swept, 0);
    assert!(store.import_batch("live-99").unwrap().is_some());
    assert_eq!(store.import_batches(200).unwrap().len(), 100);

    let extra = make_batch(
        "live-100",
        now + 2,
        now + 2 + engine_store::MEMORY_IMPORT_BATCH_TTL_MS,
        0,
    );
    let error = apply_test_import(&store, &extra, &[], None)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("import batch cap reached: 100 live import batches of 100"),
        "{error}"
    );
    assert!(store.import_batch("live-100").unwrap().is_none());
    assert_eq!(store.import_batches(200).unwrap().len(), 100);
}

#[test]
fn memory_import_apply_requires_entries_and_items_to_match_when_entry_count_matches() {
    let (_dir, store, _data) = open_store();
    let batch_id = "entries-items-guard";
    let imported_at = 10_000;
    let batch = make_batch(
        batch_id,
        imported_at,
        imported_at + engine_store::MEMORY_IMPORT_BATCH_TTL_MS,
        1,
    );
    let entry = make_imported_entry(
        "guard-entry",
        batch_id,
        MemoryScope::Global,
        None,
        "Guard entry",
        "guard content",
        false,
        imported_at,
    );
    let items = vec![make_batch_item(batch_id, &entry, entry.pinned)];
    assert_eq!(
        batch.entry_count,
        u64::try_from(items.len()).unwrap(),
        "validate_batch must pass so only the entries/items guard can reject"
    );
    let error = store
        .apply_memory_import(&batch, &items, &[], None)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("import batch entry count must match its items"),
        "{error}"
    );
    assert!(store.import_batch(batch_id).unwrap().is_none());
    assert!(store.import_batches(10).unwrap().is_empty());
    assert!(store.import_batch_items(batch_id).unwrap().is_empty());
    assert!(store.memory_entry("guard-entry").unwrap().is_none());

    let second = make_imported_entry(
        "guard-entry-two",
        batch_id,
        MemoryScope::Global,
        None,
        "Guard entry two",
        "guard content two",
        false,
        imported_at,
    );
    let error = store
        .apply_memory_import(&batch, &items, &[entry.clone(), second], None)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("import batch entry count must match its items"),
        "{error}"
    );
    assert!(store.import_batch(batch_id).unwrap().is_none());
    assert!(store.import_batches(10).unwrap().is_empty());
}
