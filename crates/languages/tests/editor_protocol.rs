use engine_languages::lsp::editor::{
    EditorLimits, EditorSession, EditorSessionCommand, EditorSessionEvent, EditorSessionStart,
    EditorTimeouts,
};
use engine_languages::lsp::rpc::{MessageClass, classify_message, is_response_for};
use serde_json::json;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::mpsc::sync_channel;
use std::thread;
use std::time::Duration;
use tempfile::tempdir;

#[test]
fn editor_protocol_classifies_mixed_batch_and_rejects_malformed_messages() {
    let batch = json!([
        {"jsonrpc":"2.0","id":"call-1","method":"textDocument/hover","params":{}},
        {"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{}},
        {"jsonrpc":"2.0","id":7,"result":{"capabilities":{}}}
    ]);
    let MessageClass::Batch(items) = classify_message(&batch).unwrap() else {
        panic!("expected batch")
    };
    assert_eq!(items.len(), 3);
    let classes = items
        .iter()
        .map(classify_message)
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert!(matches!(classes[0], MessageClass::Request));
    assert!(matches!(classes[1], MessageClass::Notification));
    assert!(matches!(classes[2], MessageClass::Response));
    assert!(classify_message(&json!({"jsonrpc":"2.0","id":1,"result":null,"error":{}})).is_err());
    assert!(classify_message(&json!({"jsonrpc":"1.0","method":"x"})).is_err());
}

#[test]
fn editor_protocol_matches_ids_without_cross_type_aliasing() {
    let response = json!({"jsonrpc":"2.0","id":"42","result":null});
    assert!(is_response_for(&response, &json!("42")));
    assert!(!is_response_for(&response, &json!(42)));
    assert!(!is_response_for(
        &json!({"jsonrpc":"2.0","id":42,"method":"x"}),
        &json!(42)
    ));
}

fn test_server() -> PathBuf {
    let executable = std::env::current_exe().unwrap();
    let name = format!("engine-lsp-test-server{}", std::env::consts::EXE_SUFFIX);
    executable
        .ancestors()
        .skip(1)
        .map(|directory| directory.join(&name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| panic!("build the test server first"))
}

#[test]
fn editor_session_ready_and_concurrent_responses() {
    let root = tempdir().unwrap();
    let root_uri = url::Url::from_directory_path(root.path()).unwrap();
    let server = test_server();
    let (session, events) = EditorSession::start(EditorSessionStart::new(
        vec![
            server.to_string_lossy().into_owned(),
            "--mode".to_owned(),
            "full".to_owned(),
        ],
        root.path(),
    ))
    .unwrap();
    session
        .send(EditorSessionCommand::Initialize {
            params: json!({
                "processId": null,
                "rootUri": root_uri.as_str(),
                "capabilities": {},
                "workspaceFolders": [{"uri":root_uri.as_str(),"name":"project"}]
            }),
        })
        .unwrap();
    let ready = events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(
        matches!(ready, EditorSessionEvent::Ready { .. }),
        "{ready:?}"
    );

    for (request_id, method) in [(10, "custom/one"), (11, "custom/two")] {
        session
            .send(EditorSessionCommand::Request {
                request_id,
                method: method.to_owned(),
                params: json!({}),
            })
            .unwrap();
    }
    let mut ids = BTreeSet::new();
    for _ in 0..2 {
        let event = events.recv_timeout(Duration::from_secs(5)).unwrap();
        match event {
            EditorSessionEvent::Response { request_id, .. } => {
                ids.insert(request_id);
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }
    assert_eq!(ids, BTreeSet::from([10, 11]));
    session.shutdown();
}

#[test]
fn editor_session_request_timeout_leaves_the_session_alive() {
    let root = tempdir().unwrap();
    let root_uri = url::Url::from_directory_path(root.path()).unwrap();
    let server = test_server();
    let mut start = EditorSessionStart::new(
        vec![
            server.to_string_lossy().into_owned(),
            "--mode".to_owned(),
            "hang".to_owned(),
        ],
        root.path(),
    );
    start.timeouts = EditorTimeouts {
        initialize: Duration::from_secs(2),
        request: Duration::from_millis(100),
        shutdown: Duration::from_millis(100),
        idle: Duration::from_secs(1),
    };
    let (session, events) = EditorSession::start(start).unwrap();
    session
        .send(EditorSessionCommand::Initialize {
            params: json!({
                "processId": null,
                "rootUri": root_uri.as_str(),
                "capabilities": {},
                "workspaceFolders": [{"uri":root_uri.as_str(),"name":"project"}]
            }),
        })
        .unwrap();
    assert!(matches!(
        events.recv_timeout(Duration::from_secs(5)).unwrap(),
        EditorSessionEvent::Ready { .. }
    ));
    session
        .send(EditorSessionCommand::Request {
            request_id: 99,
            method: "custom/hang".to_owned(),
            params: json!({}),
        })
        .unwrap();
    let event = events.recv_timeout(Duration::from_secs(3)).unwrap();
    match event {
        EditorSessionEvent::Response {
            request_id,
            error: Some(error),
            ..
        } => {
            assert_eq!(request_id, 99);
            assert_eq!(error["code"], -32801);
        }
        other => panic!("unexpected event: {other:?}"),
    }
    session
        .send(EditorSessionCommand::Request {
            request_id: 100,
            method: "custom/still-alive".to_owned(),
            params: json!({}),
        })
        .unwrap();
    session.shutdown();
}

#[test]
fn editor_session_event_overflow_does_not_deadlock_shutdown() {
    let root = tempdir().unwrap();
    let root_uri = url::Url::from_directory_path(root.path()).unwrap();
    let server = test_server();
    let mut start = EditorSessionStart::new(
        vec![
            server.to_string_lossy().into_owned(),
            "--mode".to_owned(),
            "flood-events".to_owned(),
        ],
        root.path(),
    );
    start.limits = EditorLimits {
        event_queue: 1,
        ..EditorLimits::default()
    };
    start.timeouts.shutdown = Duration::from_millis(100);
    let (session, events) = EditorSession::start(start).unwrap();
    session
        .send(EditorSessionCommand::Initialize {
            params: json!({
                "processId": null,
                "rootUri": root_uri.as_str(),
                "capabilities": {},
                "workspaceFolders": [{"uri":root_uri.as_str(),"name":"project"}]
            }),
        })
        .unwrap();
    assert!(matches!(
        events.recv_timeout(Duration::from_secs(5)).unwrap(),
        EditorSessionEvent::Ready { .. }
    ));
    session
        .send(EditorSessionCommand::Notify {
            method: "initialized".to_owned(),
            params: json!({}),
        })
        .unwrap();
    // Keep `events` alive but do not consume it. The old blocking send_event
    // left the actor stuck and shutdown could not join it.
    thread::sleep(Duration::from_millis(200));
    let (done_tx, done_rx) = sync_channel(1);
    thread::spawn(move || {
        session.shutdown();
        let _ = done_tx.send(());
    });
    assert!(
        done_rx.recv_timeout(Duration::from_secs(2)).is_ok(),
        "shutdown deadlocked on a full event queue"
    );
}
