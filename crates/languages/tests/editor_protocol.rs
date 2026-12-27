use engine_languages::lsp::editor::{
    EditorLimits, EditorSession, EditorSessionCommand, EditorSessionEvent, EditorSessionStart,
    EditorTimeouts, TextChange,
};
use engine_languages::lsp::rpc::{MessageClass, classify_message, is_response_for};
use lsp_types::{Position, Range};
use serde_json::json;
use std::collections::BTreeSet;
use std::fs;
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

#[test]
fn editor_session_synchronizes_documents_with_versions_and_sync_kind() {
    let root = tempdir().unwrap();
    let root_uri = url::Url::from_directory_path(root.path()).unwrap();
    let server = test_server();
    let sync_log = root.path().join("sync.jsonl");
    let methods_log = root.path().join("methods.log");
    let (session, events) = EditorSession::start(EditorSessionStart::new(
        vec![
            server.to_string_lossy().into_owned(),
            "--mode".to_owned(),
            "incremental".to_owned(),
            "--sync-log".to_owned(),
            sync_log.to_string_lossy().into_owned(),
            "--log-methods".to_owned(),
            methods_log.to_string_lossy().into_owned(),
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
    assert!(matches!(
        events.recv_timeout(Duration::from_secs(5)).unwrap(),
        EditorSessionEvent::Ready { .. }
    ));
    // Open before initialized: the actor must queue it, not send an early
    // didOpen to the server.
    session
        .send(EditorSessionCommand::Open {
            path: "a.ts".to_owned(),
            language_id: "typescript".to_owned(),
            version: 1,
            text: "ab".to_owned(),
        })
        .unwrap();
    session
        .send(EditorSessionCommand::Notify {
            method: "initialized".to_owned(),
            params: json!({}),
        })
        .unwrap();
    let change = TextChange {
        range: Some(Range {
            start: Position::new(0, 1),
            end: Position::new(0, 1),
        }),
        text: "X".to_owned(),
    };
    session
        .send(EditorSessionCommand::Change {
            path: "a.ts".to_owned(),
            version: 2,
            changes: vec![change.clone()],
        })
        .unwrap();
    // A repeated version is rejected without changing the mirror or forwarding
    // a second notification.
    session
        .send(EditorSessionCommand::Change {
            path: "a.ts".to_owned(),
            version: 2,
            changes: vec![change],
        })
        .unwrap();
    assert!(matches!(
        events.recv_timeout(Duration::from_secs(5)).unwrap(),
        EditorSessionEvent::Error(message) if message.contains("stale document version")
    ));
    session
        .send(EditorSessionCommand::Save {
            path: "a.ts".to_owned(),
        })
        .unwrap();
    session
        .send(EditorSessionCommand::Close {
            path: "a.ts".to_owned(),
        })
        .unwrap();
    session.shutdown();

    let entries = fs::read_to_string(sync_log)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .collect::<Vec<_>>();
    let methods = fs::read_to_string(methods_log)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let open = methods
        .iter()
        .position(|method| *method == "textDocument/didOpen")
        .unwrap();
    let initialized = methods
        .iter()
        .position(|method| *method == "initialized")
        .unwrap();
    assert!(
        initialized < open,
        "didOpen was sent before initialized: {methods:?}"
    );
    let change_entry = entries
        .iter()
        .find(|entry| entry["method"] == "textDocument/didChange")
        .unwrap();
    assert!(
        change_entry["params"]["contentChanges"][0]
            .get("range")
            .is_some()
    );
    assert_eq!(change_entry["params"]["textDocument"]["version"], 2);
    let save_entry = entries
        .iter()
        .find(|entry| entry["method"] == "textDocument/didSave")
        .unwrap();
    assert_eq!(save_entry["params"]["text"], "aXb");
    assert!(
        methods
            .iter()
            .any(|method| method == "textDocument/didClose")
    );
}

#[test]
fn editor_session_stops_after_idle_grace() {
    let root = tempdir().unwrap();
    let root_uri = url::Url::from_directory_path(root.path()).unwrap();
    let server = test_server();
    let methods_log = root.path().join("idle-methods.log");
    let mut start = EditorSessionStart::new(
        vec![
            server.to_string_lossy().into_owned(),
            "--log-methods".to_owned(),
            methods_log.to_string_lossy().into_owned(),
        ],
        root.path(),
    );
    start.timeouts.idle = Duration::from_millis(100);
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
        .send(EditorSessionCommand::Open {
            path: "a.ts".to_owned(),
            language_id: "typescript".to_owned(),
            version: 1,
            text: "a".to_owned(),
        })
        .unwrap();
    session
        .send(EditorSessionCommand::Notify {
            method: "initialized".to_owned(),
            params: json!({}),
        })
        .unwrap();
    session
        .send(EditorSessionCommand::Close {
            path: "a.ts".to_owned(),
        })
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        let methods = fs::read_to_string(&methods_log).unwrap_or_default();
        if methods.contains("shutdown") && methods.contains("exit") {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "idle shutdown did not finish: {methods}"
        );
        thread::sleep(Duration::from_millis(20));
    }
    session.shutdown();
}

#[test]
fn shutdown_waits_for_the_server_to_process_exit() {
    let root = tempdir().unwrap();
    let root_uri = url::Url::from_directory_path(root.path()).unwrap();
    let server = test_server();
    let methods_log = root.path().join("delayed-exit-methods.log");
    let (session, events) = EditorSession::start(EditorSessionStart::new(
        vec![
            server.to_string_lossy().into_owned(),
            "--mode".to_owned(),
            "delayed-exit".to_owned(),
            "--log-methods".to_owned(),
            methods_log.to_string_lossy().into_owned(),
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
    assert!(matches!(
        events.recv_timeout(Duration::from_secs(5)).unwrap(),
        EditorSessionEvent::Ready { .. }
    ));

    let started = std::time::Instant::now();
    session.shutdown();
    assert!(
        started.elapsed() >= Duration::from_millis(200),
        "shutdown killed the server before its delayed exit completed"
    );
    let methods = fs::read_to_string(methods_log).unwrap_or_default();
    assert!(methods.contains("shutdown"), "missing shutdown: {methods}");
    assert!(methods.contains("exit"), "missing exit: {methods}");
}

#[test]
fn editor_session_refuses_server_edit_requests() {
    let root = tempdir().unwrap();
    let root_uri = url::Url::from_directory_path(root.path()).unwrap();
    let server = test_server();
    let request_log = root.path().join("request-edit.log");
    let (session, events) = EditorSession::start(EditorSessionStart::new(
        vec![
            server.to_string_lossy().into_owned(),
            "--mode".to_owned(),
            "request-edit".to_owned(),
            "--request-edit-log".to_owned(),
            request_log.to_string_lossy().into_owned(),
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

    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let logged = fs::read_to_string(&request_log).unwrap_or_default();
        if logged.contains("workspace/applyEdit") {
            assert!(logged.contains("-32601"), "unexpected reply: {logged}");
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "server edit request was not answered: {logged}"
        );
        thread::sleep(Duration::from_millis(20));
    }
    session.shutdown();
}
