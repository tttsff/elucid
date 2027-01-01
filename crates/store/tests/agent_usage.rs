use engine_store::{
    AgentMessageRecord, AgentSessionRecord, AgentUsageRecord, AgentUsageSummary, Store,
};
use rusqlite::Connection;
use std::path::Path;
use tempfile::tempdir;

fn add_session(store: &Store, id: &str) {
    store
        .insert_agent_session(&AgentSessionRecord {
            id: id.to_owned(),
            project_root: "/tmp/project".to_owned(),
            title: id.to_owned(),
            mode: "ask".to_owned(),
            provider_id: None,
            model: None,
            created_at_ms: 1,
            updated_at_ms: 1,
        })
        .unwrap();
}

fn add_message(store: &Store, session: &str, id: &str, role: &str, at: i64) {
    store
        .insert_agent_message(&AgentMessageRecord {
            id: id.to_owned(),
            session_id: session.to_owned(),
            role: role.to_owned(),
            content: "text".to_owned(),
            metadata: None,
            created_at_ms: at,
        })
        .unwrap();
}

fn usage(
    session: &str,
    input: Option<(u64, bool)>,
    output: Option<(u64, bool)>,
    at: i64,
) -> AgentUsageRecord {
    AgentUsageRecord {
        session_id: session.to_owned(),
        model: "model".to_owned(),
        context_tokens: 32_000,
        input_tokens: input.map(|(tokens, _)| tokens),
        input_estimated: input.is_some_and(|(_, estimated)| estimated),
        output_tokens: output.map(|(tokens, _)| tokens),
        output_estimated: output.is_some_and(|(_, estimated)| estimated),
        created_at_ms: at,
    }
}

fn usage_rows(data: &Path) -> i64 {
    Connection::open(data.join("engine.db"))
        .unwrap()
        .query_row("SELECT COUNT(*) FROM agent_usage", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn reported_estimated_and_unknown_usage_are_summed_apart() {
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    add_session(&store, "one");
    add_session(&store, "two");
    for record in [
        usage("one", Some((1_000, false)), Some((50, false)), 10),
        usage("one", Some((1_200, false)), Some((7, true)), 20),
        usage("two", Some((9_999, false)), Some((9_999, false)), 25),
        usage("one", Some((300, true)), None, 30),
    ] {
        store.insert_agent_usage(&record).unwrap();
    }
    assert_eq!(
        store.agent_usage("one").unwrap(),
        AgentUsageSummary {
            requests: 3,
            reported_input_tokens: 2_200,
            reported_output_tokens: 50,
            estimated_input_tokens: 300,
            estimated_output_tokens: 7,
            incomplete_requests: 1,
            unrecorded_replies: 0,
            latest: Some(usage("one", Some((300, true)), None, 30)),
        }
    );
    assert_eq!(
        store.agent_usage("missing").unwrap(),
        AgentUsageSummary::default()
    );
}

#[test]
fn a_database_from_before_usage_opens_and_tells_its_old_replies_apart() {
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    add_session(&store, "old");
    add_message(&store, "old", "q1", "user", 10);
    add_message(&store, "old", "a1", "assistant", 20);
    add_message(&store, "old", "a2", "assistant", 30);
    drop(store);
    Connection::open(dir.path().join("engine.db"))
        .unwrap()
        .execute_batch("DROP TABLE agent_usage; DELETE FROM schema_migrations WHERE version = 15;")
        .unwrap();

    let store = Store::open(dir.path()).unwrap();
    assert_eq!(store.agent_messages("old").unwrap().len(), 3);
    assert_eq!(
        store.agent_usage("old").unwrap(),
        AgentUsageSummary {
            unrecorded_replies: 2,
            ..AgentUsageSummary::default()
        }
    );

    store
        .insert_agent_usage(&usage("old", Some((5, false)), Some((6, false)), 40))
        .unwrap();
    add_message(&store, "old", "a3", "assistant", 40);
    let summary = store.agent_usage("old").unwrap();
    assert_eq!((summary.requests, summary.unrecorded_replies), (1, 2));
}

#[test]
fn usage_is_deleted_with_its_session() {
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    for id in ["one", "two"] {
        add_session(&store, id);
        store
            .insert_agent_usage(&usage(id, Some((5, false)), Some((6, false)), 10))
            .unwrap();
    }
    store.delete_agent_session("one").unwrap();
    assert_eq!(usage_rows(dir.path()), 1);
    store.prune_evidence(i64::MAX, u64::MAX).unwrap();
    assert_eq!(usage_rows(dir.path()), 0);
    assert!(
        store
            .insert_agent_usage(&usage("one", None, None, 20))
            .is_err(),
        "usage cannot outlive its session"
    );
}
