use engine::{Engine, IndexReport, IndexRunState, LanguageServerState, LanguageServerUpdate};
use engine_code::FileState;
use engine_ucm::{UcmConfidence, UcmNodeKind, UcmOrigin};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tempfile::tempdir;

const WAIT_LIMIT: Duration = Duration::from_secs(20);

fn test_server() -> PathBuf {
    let executable = std::env::current_exe().unwrap();
    let name = format!("engine-lsp-test-server{}", std::env::consts::EXE_SUFFIX);
    executable
        .ancestors()
        .skip(1)
        .map(|directory| directory.join(&name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| {
            panic!("build the test server first: cargo build -p engine-lsp-test-server")
        })
}

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/lsp-provider")
        .canonicalize()
        .unwrap()
}

fn command(mode: &str, log: &Path) -> String {
    format!(
        "'{}' --mode {mode} --log-methods '{}'",
        test_server().display(),
        log.display()
    )
}

fn update(enabled: bool, command: Option<String>) -> LanguageServerUpdate {
    LanguageServerUpdate {
        id: "typescript".into(),
        enabled,
        command,
    }
}

async fn wait_for_ready_report(
    engine: &Engine,
    label: &str,
    predicate: impl Fn(&IndexReport) -> bool,
) -> IndexReport {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        let status = engine.index_status();
        match status.state {
            IndexRunState::Ready => {
                let report = engine.index_report().await.unwrap();
                if predicate(&report) {
                    return report;
                }
            }
            IndexRunState::Error | IndexRunState::Cancelled => {
                panic!("{label}: index ended as {status:?}");
            }
            _ => {}
        }
        assert!(
            Instant::now() < deadline,
            "{label}: timed out waiting for a ready report; status={status:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn wait_for_ready(engine: &Engine, label: &str) -> IndexReport {
    wait_for_ready_report(engine, label, |_| true).await
}

fn log_len(log: &Path) -> usize {
    fs::read_to_string(log).map_or(0, |text| text.len())
}

async fn wait_for_log_after(log: &Path, start: usize, needle: &str) -> String {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        if let Ok(text) = fs::read_to_string(log)
            && let Some(tail) = text.get(start..)
            && tail.contains(needle)
        {
            return tail.to_owned();
        }
        assert!(
            Instant::now() < deadline,
            "test-server log {} never contained {needle:?} after byte {start}",
            log.display()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn node<'a>(nodes: &'a [engine_ucm::UcmNode], name: &str) -> &'a engine_ucm::UcmNode {
    nodes
        .iter()
        .find(|node| node.name == name && node.kind == UcmNodeKind::Function)
        .unwrap_or_else(|| panic!("missing function {name}"))
}

fn copy_tree(source: &Path, destination: &Path) {
    fs::create_dir_all(destination).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let target = destination.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

#[tokio::test]
async fn language_server_lifecycle_adds_removes_and_rebuilds_lsp_facts() {
    let temp = tempdir().unwrap();
    let data_dir = temp.path().join("data");
    let log = temp.path().join("methods.log");
    let engine = Engine::new(&data_dir).unwrap();
    engine.open_project(&fixture_root()).await.unwrap();

    let initial = engine.language_servers().await.unwrap();
    assert_eq!(initial.len(), 5);
    let typescript = initial
        .iter()
        .find(|status| status.id == "typescript")
        .unwrap();
    assert!(!typescript.enabled);
    assert_eq!(typescript.state, LanguageServerState::Disabled);
    assert!(
        initial
            .iter()
            .all(|status| status.state == LanguageServerState::Disabled)
    );

    let returned = engine
        .set_language_server(update(true, Some(command("full", &log))))
        .await
        .unwrap();
    let enabled = returned
        .iter()
        .find(|status| status.id == "typescript")
        .unwrap();
    assert!(enabled.enabled);
    assert!(matches!(
        enabled.state,
        LanguageServerState::Idle | LanguageServerState::Starting | LanguageServerState::Ready
    ));

    let report = wait_for_ready_report(&engine, "LSP enabled", |report| {
        report
            .providers
            .iter()
            .any(|provider| provider.id == "lsp:typescript")
    })
    .await;
    let provider = report
        .providers
        .iter()
        .find(|provider| provider.id == "lsp:typescript")
        .unwrap();
    assert_eq!(provider.origin, UcmOrigin::Lsp);
    assert_eq!(provider.version, "0.1.0");
    assert!(provider.nodes > 0);
    assert!(provider.edges > 0);

    let status = engine
        .language_servers()
        .await
        .unwrap()
        .into_iter()
        .find(|status| status.id == "typescript")
        .unwrap();
    assert_eq!(status.state, LanguageServerState::Ready);
    assert!(status.capabilities.is_some());

    let outline = engine.file_outline("web/src/orders.ts").await.unwrap();
    let send_order = node(&outline, "sendOrder");
    assert_eq!(send_order.origin, UcmOrigin::Lsp);
    assert_eq!(send_order.confidence, UcmConfidence::Resolved);
    assert_eq!(
        send_order
            .attributes
            .get("provider.id")
            .and_then(|v| v.as_str()),
        Some("lsp:typescript")
    );
    assert!(
        send_order
            .attributes
            .get("ucm.conflicts")
            .and_then(|value| value.as_array())
            .is_some_and(|conflicts| !conflicts.is_empty())
    );
    assert!(
        send_order
            .attributes
            .get("doc")
            .and_then(|value| value.as_str())
            .is_some_and(|doc| doc.contains("Hover for sendOrder"))
    );
    let context = engine.symbol_context(&send_order.id.0).await.unwrap();
    let caller = context
        .callers
        .iter()
        .find(|related| related.node.name == "shipOrder")
        .expect("shipOrder should call sendOrder");
    assert!(caller.edge.as_ref().is_some_and(
        |edge| edge.origin == UcmOrigin::Lsp && edge.confidence == UcmConfidence::Resolved
    ));
    let logged = fs::read_to_string(&log).unwrap();
    assert!(logged.contains("textDocument/definition"), "{logged:?}");
    for forbidden in [
        "textDocument/rename",
        "textDocument/prepareRename",
        "textDocument/formatting",
        "textDocument/rangeFormatting",
        "workspace/executeCommand",
        "workspace/applyEdit",
        "textDocument/codeAction",
    ] {
        assert!(
            !logged.contains(forbidden),
            "unexpected mutating method {forbidden}: {logged:?}"
        );
    }

    engine.rebuild_index().await.unwrap();
    wait_for_ready_report(&engine, "LSP rebuild", |report| {
        report
            .providers
            .iter()
            .any(|provider| provider.id == "lsp:typescript")
    })
    .await;
    let logged = fs::read_to_string(&log).unwrap();
    assert!(
        logged.lines().filter(|line| *line == "initialize").count() >= 2,
        "rebuild should replace the LSP manager: {logged:?}"
    );
    wait_for_log_after(&log, 0, "shutdown").await;
    wait_for_log_after(&log, 0, "exit").await;
    let status = engine
        .language_servers()
        .await
        .unwrap()
        .into_iter()
        .find(|status| status.id == "typescript")
        .unwrap();
    assert_eq!(status.state, LanguageServerState::Ready);

    let disabled_at = log_len(&log);
    let returned = engine
        .set_language_server(update(false, Some(command("full", &log))))
        .await
        .unwrap();
    assert_eq!(
        returned
            .iter()
            .find(|status| status.id == "typescript")
            .unwrap()
            .state,
        LanguageServerState::Disabled
    );
    let report = wait_for_ready_report(&engine, "LSP disabled", |report| {
        report
            .providers
            .iter()
            .all(|provider| provider.id != "lsp:typescript")
    })
    .await;
    assert!(
        report
            .providers
            .iter()
            .all(|provider| provider.id != "lsp:typescript")
    );
    let outline = engine.file_outline("web/src/orders.ts").await.unwrap();
    assert!(outline.iter().all(|node| node.origin != UcmOrigin::Lsp));
    wait_for_log_after(&log, disabled_at, "shutdown").await;
    wait_for_log_after(&log, disabled_at, "exit").await;

    engine.rebuild_index().await.unwrap();
    let rebuilt = wait_for_ready(&engine, "rebuild without LSP").await;
    assert!(
        rebuilt
            .providers
            .iter()
            .all(|provider| provider.id != "lsp:typescript")
    );
    assert!(
        rebuilt
            .files
            .iter()
            .any(|file| file.relative_path == "web/src/orders.ts")
    );
    let status = engine
        .language_servers()
        .await
        .unwrap()
        .into_iter()
        .find(|status| status.id == "typescript")
        .unwrap();
    assert_eq!(status.state, LanguageServerState::Disabled);
}

#[tokio::test]
async fn missing_and_crashing_servers_fall_back_to_grammar() {
    let missing_temp = tempdir().unwrap();
    let missing_project = missing_temp.path().join("project");
    copy_tree(&fixture_root(), &missing_project);
    fs::create_dir_all(missing_project.join("notes")).unwrap();
    fs::write(missing_project.join("notes/plain.notes"), "plain text\n").unwrap();
    let missing_engine = Engine::new(&missing_temp.path().join("data")).unwrap();
    missing_engine.open_project(&missing_project).await.unwrap();
    missing_engine
        .set_language_server(update(
            true,
            Some("definitely-missing-language-server".into()),
        ))
        .await
        .unwrap();
    let missing_report = wait_for_ready(&missing_engine, "missing server").await;
    assert!(
        missing_report
            .providers
            .iter()
            .all(|provider| provider.id != "lsp:typescript")
    );
    assert!(
        missing_report
            .providers
            .iter()
            .any(|provider| provider.id == "tree-sitter")
    );
    let missing_status = missing_engine
        .language_servers()
        .await
        .unwrap()
        .into_iter()
        .find(|status| status.id == "typescript")
        .unwrap();
    assert_eq!(missing_status.state, LanguageServerState::Missing);
    assert!(missing_status.reason.is_some());
    let outline = missing_engine
        .file_outline("web/src/orders.ts")
        .await
        .unwrap();
    assert!(outline.iter().any(|node| node.origin == UcmOrigin::Grammar));
    let note = missing_report
        .files
        .iter()
        .find(|file| file.relative_path == "notes/plain.notes")
        .expect("text-only file should remain indexed");
    assert_eq!(note.state, FileState::IndexedText);
    assert!(
        missing_engine
            .structure_overview()
            .await
            .unwrap()
            .files
            .iter()
            .any(|file| file.path == "notes/plain.notes")
    );
    assert_eq!(
        missing_engine
            .read_source("notes/plain.notes")
            .await
            .unwrap()
            .content,
        "plain text\n"
    );

    let crash_temp = tempdir().unwrap();
    let crash_log = crash_temp.path().join("crash.log");
    let crash_project = crash_temp.path().join("project");
    copy_tree(&fixture_root(), &crash_project);
    fs::create_dir_all(crash_project.join("notes")).unwrap();
    fs::write(crash_project.join("notes/plain.notes"), "plain text\n").unwrap();
    let crash_engine = Engine::new(&crash_temp.path().join("data")).unwrap();
    crash_engine.open_project(&crash_project).await.unwrap();
    crash_engine
        .set_language_server(update(true, Some(command("crash", &crash_log))))
        .await
        .unwrap();
    let crash_report = wait_for_ready(&crash_engine, "crashing server").await;
    assert!(
        crash_report
            .providers
            .iter()
            .all(|provider| provider.id != "lsp:typescript")
    );
    let crash_status = crash_engine
        .language_servers()
        .await
        .unwrap()
        .into_iter()
        .find(|status| status.id == "typescript")
        .unwrap();
    assert_eq!(crash_status.state, LanguageServerState::Failed);
    assert!(crash_status.reason.is_some());
    assert!(
        crash_engine
            .file_outline("web/src/orders.ts")
            .await
            .unwrap()
            .iter()
            .any(|node| node.origin == UcmOrigin::Grammar)
    );
    let note = crash_report
        .files
        .iter()
        .find(|file| file.relative_path == "notes/plain.notes")
        .expect("text-only file should remain indexed");
    assert_eq!(note.state, FileState::IndexedText);
    assert_eq!(
        crash_engine
            .read_source("notes/plain.notes")
            .await
            .unwrap()
            .content,
        "plain text\n"
    );
}

#[tokio::test]
async fn language_server_settings_persist_across_engine_restarts() {
    let temp = tempdir().unwrap();
    let data_dir = temp.path().join("data");
    let log = temp.path().join("methods.log");
    let command = command("full", &log);
    {
        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&fixture_root()).await.unwrap();
        engine
            .set_language_server(update(true, Some(command.clone())))
            .await
            .unwrap();
        wait_for_ready_report(&engine, "first engine", |report| {
            report
                .providers
                .iter()
                .any(|provider| provider.id == "lsp:typescript")
        })
        .await;
    }

    let second = Engine::new(&data_dir).unwrap();
    second.open_project(&fixture_root()).await.unwrap();
    let statuses = second.language_servers().await.unwrap();
    let typescript = statuses
        .iter()
        .find(|status| status.id == "typescript")
        .unwrap();
    assert!(typescript.enabled);
    assert_eq!(
        typescript.configured_command.as_deref(),
        Some(command.as_str())
    );
    let report = wait_for_ready_report(&second, "second engine", |report| {
        report
            .providers
            .iter()
            .any(|provider| provider.id == "lsp:typescript")
    })
    .await;
    assert!(
        report
            .files
            .iter()
            .any(|file| file.relative_path == "web/src/orders.ts")
    );
    let status = second
        .language_servers()
        .await
        .unwrap()
        .into_iter()
        .find(|status| status.id == "typescript")
        .unwrap();
    assert_eq!(status.state, LanguageServerState::Ready);
}

#[cfg(unix)]
#[tokio::test]
async fn project_local_language_server_commands_are_never_started() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data_dir = temp.path().join("data");
    copy_tree(&fixture_root(), &project);
    let marker = temp.path().join("must-not-run");
    let script = project.join("tools/project-lsp.sh");
    fs::create_dir_all(script.parent().unwrap()).unwrap();
    fs::write(
        &script,
        format!("#!/bin/sh\ntouch '{}'\nexit 0\n", marker.display()),
    )
    .unwrap();
    let mut permissions = fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&script, permissions).unwrap();

    let engine = Engine::new(&data_dir).unwrap();
    engine.open_project(&project).await.unwrap();
    engine
        .set_language_server(update(true, Some(script.display().to_string())))
        .await
        .unwrap();
    let report = wait_for_ready(&engine, "project-local command").await;
    assert!(
        report
            .providers
            .iter()
            .all(|provider| provider.id != "lsp:typescript")
    );
    assert!(
        !marker.exists(),
        "a repository-local LSP command was executed"
    );
    let status = engine
        .language_servers()
        .await
        .unwrap()
        .into_iter()
        .find(|status| status.id == "typescript")
        .unwrap();
    assert_eq!(status.state, LanguageServerState::Missing);
    assert!(status.reason.is_some());
}

#[tokio::test]
async fn delete_index_stops_the_language_server_and_clears_lsp_facts() {
    let temp = tempdir().unwrap();
    let log = temp.path().join("methods.log");
    let engine = Engine::new(&temp.path().join("data")).unwrap();
    engine.open_project(&fixture_root()).await.unwrap();
    engine
        .set_language_server(update(true, Some(command("full", &log))))
        .await
        .unwrap();
    wait_for_ready_report(&engine, "LSP before delete", |report| {
        report
            .providers
            .iter()
            .any(|provider| provider.id == "lsp:typescript")
    })
    .await;

    let deleted_at = log_len(&log);
    engine.delete_index().await.unwrap();
    assert_eq!(engine.index_status().state, IndexRunState::Idle);
    let report = engine.index_report().await.unwrap();
    assert!(report.files.is_empty());
    assert!(
        report
            .providers
            .iter()
            .all(|provider| provider.id != "lsp:typescript")
    );
    let status = engine
        .language_servers()
        .await
        .unwrap()
        .into_iter()
        .find(|status| status.id == "typescript")
        .unwrap();
    assert!(status.enabled);
    assert_eq!(status.state, LanguageServerState::Idle);
    wait_for_log_after(&log, deleted_at, "shutdown").await;
    wait_for_log_after(&log, deleted_at, "exit").await;
}

#[tokio::test]
async fn project_switch_stops_the_old_language_server() {
    let temp = tempdir().unwrap();
    let log = temp.path().join("old-methods.log");
    let second_project = temp.path().join("second");
    fs::create_dir_all(&second_project).unwrap();
    let engine = Engine::new(&temp.path().join("data")).unwrap();
    engine.open_project(&fixture_root()).await.unwrap();
    engine
        .set_language_server(update(true, Some(command("full", &log))))
        .await
        .unwrap();
    wait_for_ready_report(&engine, "old project", |report| {
        report
            .providers
            .iter()
            .any(|provider| provider.id == "lsp:typescript")
    })
    .await;

    let switched_at = log_len(&log);
    engine.open_project(&second_project).await.unwrap();
    let report = wait_for_ready(&engine, "new project").await;
    assert_eq!(
        report.root,
        second_project.canonicalize().unwrap().to_string_lossy()
    );
    assert!(report.files.is_empty());
    assert!(
        report
            .providers
            .iter()
            .all(|provider| provider.id != "lsp:typescript")
    );
    wait_for_log_after(&log, switched_at, "shutdown").await;
    wait_for_log_after(&log, switched_at, "exit").await;
    let status = engine
        .language_servers()
        .await
        .unwrap()
        .into_iter()
        .find(|status| status.id == "typescript")
        .unwrap();
    assert!(status.enabled);
    assert_eq!(status.state, LanguageServerState::Idle);
}

#[tokio::test]
async fn watcher_refresh_reuses_the_current_language_server_manager() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data_dir = temp.path().join("data");
    let log = temp.path().join("methods.log");
    copy_tree(&fixture_root(), &project);
    let engine = Engine::new(&data_dir).unwrap();
    engine.open_project(&project).await.unwrap();
    engine
        .set_language_server(update(true, Some(command("full", &log))))
        .await
        .unwrap();
    let report = wait_for_ready_report(&engine, "initial LSP", |report| {
        report
            .providers
            .iter()
            .any(|provider| provider.id == "lsp:typescript")
    })
    .await;
    let previous_hash = report
        .files
        .iter()
        .find(|file| file.relative_path == "web/src/orders.ts")
        .unwrap()
        .file_hash
        .clone();
    let logged = fs::read_to_string(&log).unwrap();
    assert_eq!(
        logged.lines().filter(|line| *line == "initialize").count(),
        1
    );

    let mut orders = fs::read_to_string(project.join("web/src/orders.ts")).unwrap();
    orders.push_str("\nexport function lspOnly(): number {\n  return 1;\n}\n");
    fs::write(project.join("web/src/orders.ts"), orders).unwrap();
    let report = wait_for_ready_report(&engine, "watcher LSP refresh", |report| {
        report
            .files
            .iter()
            .find(|file| file.relative_path == "web/src/orders.ts")
            .is_some_and(|file| file.file_hash != previous_hash)
    })
    .await;
    assert!(
        report
            .providers
            .iter()
            .any(|provider| provider.id == "lsp:typescript")
    );
    let outline = engine.file_outline("web/src/orders.ts").await.unwrap();
    let added = node(&outline, "lspOnly");
    assert_eq!(added.origin, UcmOrigin::Lsp);
    assert_eq!(added.confidence, UcmConfidence::Resolved);
    let logged = fs::read_to_string(&log).unwrap();
    assert_eq!(
        logged.lines().filter(|line| *line == "initialize").count(),
        1,
        "watcher refresh must reuse the current manager: {logged:?}"
    );
    assert!(logged.contains("textDocument/didChange"), "{logged:?}");
    let status = engine
        .language_servers()
        .await
        .unwrap()
        .into_iter()
        .find(|status| status.id == "typescript")
        .unwrap();
    assert_eq!(status.state, LanguageServerState::Ready);
}
