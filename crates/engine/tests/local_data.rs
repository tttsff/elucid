use engine::{
    Engine, LocalDataStatus, WorkspacePreferences, checkpoint_complete, redact_mutating_arguments,
    redact_mutating_tool_metadata,
};
use engine_store::{AgentFileChangeRecord, AgentSessionRecord, Store};
use serde_json::json;
use tempfile::tempdir;

fn record(action: &str) -> AgentFileChangeRecord {
    AgentFileChangeRecord {
        id: "change-1".to_owned(),
        session_id: "session-1".to_owned(),
        tool_call_id: "call-1".to_owned(),
        path: "src/a.ts".to_owned(),
        action: action.to_owned(),
        before_hash: Some("before".to_owned()),
        after_hash: Some("after".to_owned()),
        before_content: Some("before secret".to_owned()),
        after_content: Some("after secret".to_owned()),
        created_at_ms: 1,
    }
}

#[test]
fn mutating_arguments_are_redacted_but_reads_are_unchanged() {
    let secret = "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789";
    let arguments = json!({"path":"src/a.ts","content":secret});
    let redacted = redact_mutating_arguments("write_file", &arguments).unwrap();
    assert!(!redacted.to_string().contains(secret));
    assert!(redacted.to_string().contains("[redacted]"));
    assert_eq!(
        redact_mutating_arguments("read_file", &arguments).unwrap(),
        arguments
    );

    let mut metadata = json!({
        "toolCall": {"name":"write_file","arguments":arguments}
    });
    redact_mutating_tool_metadata(&mut metadata).unwrap();
    assert!(!metadata.to_string().contains(secret));
}

#[test]
fn checkpoint_completeness_depends_on_action() {
    let mut change = record("update");
    assert!(checkpoint_complete(&change));
    change.after_content = None;
    assert!(checkpoint_complete(&change));
    change.before_content = None;
    assert!(!checkpoint_complete(&change));
    change.action = "create".to_owned();
    assert!(checkpoint_complete(&change));
    change.action = "delete".to_owned();
    change.before_content = None;
    assert!(!checkpoint_complete(&change));
}

#[test]
fn local_status_and_preference_purge_remove_raw_content() {
    let data = tempdir().unwrap();
    let store = Store::open(data.path()).unwrap();
    store
        .insert_agent_session(&AgentSessionRecord {
            id: "session-1".to_owned(),
            project_root: "/repo".to_owned(),
            title: "Session".to_owned(),
            mode: "build".to_owned(),
            provider_id: None,
            model: None,
            created_at_ms: 1,
            updated_at_ms: 1,
        })
        .unwrap();
    store.insert_agent_file_change(&record("update")).unwrap();
    drop(store);
    let engine = Engine::new(data.path()).unwrap();
    let status: LocalDataStatus = engine.local_data_status().unwrap();
    assert_eq!(status.raw_checkpoint_count, 1);
    assert!(status.raw_checkpoint_bytes > 0);
    assert!(!status.keep_raw_file_checkpoints);

    let report = engine
        .workspace_set_preferences(WorkspacePreferences {
            remember_workspace: true,
            remember_terminal_history: false,
            keep_raw_file_checkpoints: false,
        })
        .unwrap();
    assert_eq!(report.checkpoints, Some(1));
    assert_eq!(engine.local_data_status().unwrap().raw_checkpoint_count, 0);
    assert_eq!(engine.purge_raw_checkpoints().unwrap(), 0);
}
