use engine_languages::lsp::editor::{
    EditorSession, EditorSessionCommand, EditorSessionEvent, EditorSessionStart,
    client_capabilities,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tempfile::tempdir;
use url::Url;

fn wait_ready(events: &std::sync::mpsc::Receiver<EditorSessionEvent>) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let event = events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("language server did not become ready");
        if matches!(event, EditorSessionEvent::Ready { .. }) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "language server did not become ready"
        );
    }
}

fn wait_diagnostic(events: &std::sync::mpsc::Receiver<EditorSessionEvent>, uri: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let event = events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("language server did not publish diagnostics");
        if let EditorSessionEvent::Notification(message) = event
            && message.get("method").and_then(Value::as_str)
                == Some("textDocument/publishDiagnostics")
            && message.pointer("/params/uri").and_then(Value::as_str) == Some(uri)
            && message
                .pointer("/params/diagnostics")
                .and_then(Value::as_array)
                .is_some_and(|diagnostics| !diagnostics.is_empty())
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "language server did not publish diagnostics"
        );
    }
}

fn wait_completion(
    events: &std::sync::mpsc::Receiver<EditorSessionEvent>,
    request_id: u64,
) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let event = events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("language server did not answer completion");
        if let EditorSessionEvent::Response {
            request_id: id,
            result,
            error,
        } = event
            && id == request_id
        {
            assert!(error.is_none(), "completion failed: {error:?}");
            return result.unwrap_or(Value::Null);
        }
        assert!(
            Instant::now() < deadline,
            "language server did not answer completion"
        );
    }
}

#[test]
fn live_typescript_diagnostics_and_completion() {
    if std::env::var("ELUCID_LIVE_TYPESCRIPT").as_deref() != Ok("1") {
        return;
    }
    let root = tempdir().unwrap();
    let source = root.path().join("src");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        root.path().join("package.json"),
        r#"{"name":"elucid-live-typescript","private":true}"#,
    )
    .unwrap();
    std::fs::write(
        root.path().join("tsconfig.json"),
        r#"{"compilerOptions":{"strict":true,"noEmit":true},"include":["src"]}"#,
    )
    .unwrap();
    let text = "const value: number = \"text\";\nvalue.\n";
    std::fs::write(source.join("app.ts"), text).unwrap();
    let server = std::env::var("ELUCID_TYPESCRIPT_LANGUAGE_SERVER")
        .unwrap_or_else(|_| "typescript-language-server".to_owned());
    let tsserver = std::env::var("ELUCID_TSSERVER_PATH").unwrap_or_else(|_| {
        "/home/elam/.local/share/elucid-lsp/node_modules/typescript/lib/tsserver.js".to_owned()
    });
    let (session, events) = EditorSession::start(EditorSessionStart::new(
        vec![server, "--stdio".to_owned()],
        root.path(),
    ))
    .unwrap();
    let uri = Url::from_file_path(source.join("app.ts")).unwrap();
    let root_uri = Url::from_directory_path(root.path()).unwrap();
    session
        .send(EditorSessionCommand::Initialize {
            params: json!({
                "processId": std::process::id(),
                "rootUri": root_uri.as_str(),
                "capabilities": client_capabilities(),
                "initializationOptions": {"tsserver": {"path": tsserver}},
                "workspaceFolders": [{"uri":root_uri.as_str(),"name":"live-typescript"}]
            }),
        })
        .unwrap();
    wait_ready(&events);
    session
        .send(EditorSessionCommand::Notify {
            method: "initialized".to_owned(),
            params: json!({}),
        })
        .unwrap();
    session
        .send(EditorSessionCommand::Open {
            path: "src/app.ts".to_owned(),
            language_id: "typescript".to_owned(),
            version: 1,
            text: text.to_owned(),
        })
        .unwrap();
    wait_diagnostic(&events, uri.as_str());
    session
        .send(EditorSessionCommand::Request {
            request_id: 42,
            method: "textDocument/completion".to_owned(),
            params: json!({
                "textDocument": {"uri": uri.as_str()},
                "position": {"line": 1, "character": 6}
            }),
        })
        .unwrap();
    let result = wait_completion(&events, 42);
    let items = result
        .as_array()
        .cloned()
        .or_else(|| result.get("items").and_then(Value::as_array).cloned())
        .unwrap_or_default();
    assert!(!items.is_empty(), "TypeScript returned no completion items");
    assert!(
        items
            .iter()
            .any(|item| item.get("label").and_then(Value::as_str) == Some("toString")),
        "expected number completion to include toString: {items:?}"
    );
    session.shutdown();
}
