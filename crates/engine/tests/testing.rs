//! Task 5 integration tests: project-scoped Engine Test Service, Actions and
//! evidence, watches, cancellation and Tauri-facing Engine APIs. Every project
//! and data directory is isolated in a tempdir.
#![cfg(unix)]

use engine::{
    Engine, ManualStart, TestItemKind, TestRunRequest, TestRunStatus, TestScope, TestServiceEvent,
    TestServiceEventKind, TestStatus, TestWatchState,
};
use engine_domain::{ActionKind, ActionStatus, StepKind, StepStatus};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tokio::sync::mpsc;

struct Project {
    _dir: TempDir,
    root: PathBuf,
    data: PathBuf,
}

const REPORT_TIME: u64 = 1_700_000_000_000;

fn ctrf_report(tests: &[(&str, &str)]) -> String {
    let tests: Vec<serde_json::Value> = tests
        .iter()
        .map(|(name, status)| {
            serde_json::json!({
                "name": name,
                "status": status,
                "duration": 5,
            })
        })
        .collect();
    let count = |status: &str| tests.iter().filter(|test| test["status"] == status).count();
    let passed = count("passed");
    let failed = count("failed");
    let skipped = count("skipped");
    let pending = count("pending");
    let other = count("other");
    serde_json::json!({
        "reportFormat": "CTRF",
        "specVersion": "0.3.0",
        "results": {
            "tool": {"name": "fake"},
            "summary": {
                "tests": tests.len(),
                "passed": passed,
                "failed": failed,
                "skipped": skipped,
                "pending": pending,
                "other": other,
                "start": REPORT_TIME,
                "stop": REPORT_TIME + 50
            },
            "tests": tests
        }
    })
    .to_string()
}

fn config(report_path: &str) -> String {
    serde_json::json!({
        "version": 1,
        "commands": [{
            "id": "browser",
            "label": "Browser tests",
            "program": "sh",
            "args": ["scripts/run.sh"],
            "cwd": ".",
            "report": {"format": "ctrf", "path": report_path}
        }]
    })
    .to_string()
}

fn project_with_script(report: &str, script: &str) -> Project {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    let data = dir.path().join("data");
    fs::create_dir_all(root.join(".engine/test-reports")).unwrap();
    fs::create_dir_all(root.join("scripts")).unwrap();
    fs::write(
        root.join(".engine/tests.json"),
        config(".engine/test-reports/browser.json"),
    )
    .unwrap();
    let report = report
        .replace(&REPORT_TIME.to_string(), "$now")
        .replace(&(REPORT_TIME + 50).to_string(), "$((now + 50))");
    let script_body = format!(
        "#!/bin/sh\nnow=$(( $(date +%s) * 1000 ))\ncat > .engine/test-reports/browser.json <<ELUCID_EOF\n{report}\nELUCID_EOF\n{script}\n"
    );
    fs::write(root.join("scripts/run.sh"), script_body).unwrap();
    Project {
        _dir: dir,
        root,
        data,
    }
}

fn report_writing_project(tests: &[(&str, &str)]) -> Project {
    project_with_script(&ctrf_report(tests), "")
}

async fn open(project: &Project) -> Engine {
    let engine = Engine::new(&project.data).unwrap();
    engine.open_project(&project.root).await.unwrap();
    engine
}

fn ctrf_request(report: &engine::TestCatalogReport) -> TestRunRequest {
    let root = report
        .catalog
        .roots
        .iter()
        .find(|root| root.id.starts_with("ctrf:"))
        .expect("ctrf root discovered");
    TestRunRequest {
        provider_id: "ctrf".to_owned(),
        root_id: root.id.clone(),
        profile_id: "run".to_owned(),
        scope: TestScope::All,
    }
}

async fn discover(engine: &Engine) -> engine::TestCatalogReport {
    engine.discover_tests(false).await.unwrap()
}

async fn run_to_finish(
    engine: &Engine,
    request: TestRunRequest,
) -> (engine::TestRunInfo, Vec<TestServiceEvent>) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let info = engine
        .start_test_run(request, move |event| {
            let _ = tx.send(event);
        })
        .await
        .unwrap();
    let mut events = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            panic!("test run did not finish in time; events: {events:?}");
        }
        let event = tokio::time::timeout(remaining, rx.recv())
            .await
            .expect("run event before deadline")
            .expect("run channel remains open");
        let finished = matches!(event.event, TestServiceEventKind::Finished { .. });
        events.push(event);
        if finished {
            break;
        }
    }
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, TestServiceEventKind::Finished { .. }))
            .count(),
        1,
        "a run emits exactly one terminal Finished event: {events:?}"
    );
    let extra = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .expect("explicit run event channel closes after Finished");
    assert!(
        extra.is_none(),
        "Finished must be the last event; got {extra:?}"
    );
    (info, events)
}

async fn next_watch_event(rx: &mut mpsc::UnboundedReceiver<TestServiceEvent>) -> TestServiceEvent {
    tokio::time::timeout(Duration::from_secs(15), rx.recv())
        .await
        .expect("watch event before deadline")
        .expect("watch channel open")
}

async fn collect_initial_watch(
    rx: &mut mpsc::UnboundedReceiver<TestServiceEvent>,
) -> engine::TestRunInfo {
    let mut finished_run = None;
    loop {
        let event = next_watch_event(rx).await;
        match &event.event {
            TestServiceEventKind::Finished { run, .. } => finished_run = Some(run.clone()),
            TestServiceEventKind::Watch {
                state: TestWatchState::Watching,
                ..
            } => break,
            _ => {}
        }
    }
    finished_run.expect("initial watch run finished before Watching")
}

fn finished(events: &[TestServiceEvent]) -> &TestServiceEventKind {
    events
        .iter()
        .find_map(|event| match &event.event {
            TestServiceEventKind::Finished { .. } => Some(&event.event),
            _ => None,
        })
        .expect("finished event")
}

async fn action_story(
    engine: &Engine,
    action_id: &engine_domain::ActionId,
) -> engine_domain::Story {
    engine.story(action_id).unwrap().expect("test action story")
}

#[tokio::test]
async fn ctrf_run_passes_writes_action_evidence_and_creates_no_session_rows() {
    let project = report_writing_project(&[("adds numbers", "passed"), ("skips one", "skipped")]);
    let engine = open(&project).await;
    let before = engine.session_status().await.unwrap();
    assert!(before.is_none(), "a test run needs no active session");
    let report = discover(&engine).await;
    let request = ctrf_request(&report);
    let (initial, events) = run_to_finish(&engine, request).await;
    assert_eq!(initial.state, TestRunStatus::Running);
    let finished_event = finished(&events);
    let TestServiceEventKind::Finished { run, .. } = finished_event else {
        unreachable!()
    };
    assert_eq!(run.state, TestRunStatus::Passed, "{events:?}");
    assert_eq!(run.run_id, initial.run_id);
    assert_eq!(run.action_id, initial.action_id);
    assert_eq!(run.start_sequence, initial.start_sequence);
    let summary = run.summary.expect("summary");
    assert_eq!(summary.total, 2);
    assert_eq!(summary.passed, 1);
    assert_eq!(summary.skipped, 1);
    assert_eq!(run.error, None);
    assert_eq!(run.result_error, None);
    assert!(engine.session_status().await.unwrap().is_none());

    let story = action_story(&engine, &run.action_id).await;
    assert_eq!(story.action.kind, ActionKind::Command);
    assert_eq!(story.action.status, ActionStatus::Completed);
    assert_eq!(story.action.session_id.0.len(), 26);
    assert_eq!(story.action.trigger.as_deref(), Some("test-service"));
    assert!(story.action.label.starts_with("Tests: CTRF ·"));
    let process_steps: Vec<_> = story
        .steps
        .iter()
        .filter(|step| step.step.kind == StepKind::Process)
        .collect();
    assert_eq!(process_steps.len(), 1);
    let step = &process_steps[0].step;
    assert_eq!(step.status, StepStatus::Ok);
    assert_eq!(step.attributes["engine.testRun"], true);
    assert_eq!(step.attributes["test.providerId"], "ctrf");
    assert_eq!(step.attributes["test.runId"], run.run_id.0);
    assert_eq!(step.attributes["test.actionId"], run.action_id.0);
    let evidence = step.raw_evidence.as_ref().expect("raw evidence");
    assert_eq!(evidence.payload["schema"], "engine.test-run.v1");
    assert_eq!(evidence.payload["state"], "passed");
    assert_eq!(evidence.payload["providerId"], "ctrf");
    assert!(evidence.payload.get("output").is_none());
    let action = engine
        .project_actions()
        .await
        .unwrap()
        .into_iter()
        .find(|action| action.id == run.action_id)
        .expect("project action listed");
    assert_eq!(action.trigger.as_deref(), Some("test-service"));

    let conn = rusqlite::Connection::open(project.data.join("engine.db")).unwrap();
    let sessions: i64 = conn
        .query_row("SELECT COUNT(*) FROM run_sessions", [], |row| row.get(0))
        .unwrap();
    assert_eq!(sessions, 0, "test service must not write run_sessions");
    let actions: i64 = conn
        .query_row("SELECT COUNT(*) FROM actions", [], |row| row.get(0))
        .unwrap();
    assert_eq!(actions, 1);
}

#[tokio::test]
async fn failed_and_missing_report_runs_are_not_passes() {
    let project = report_writing_project(&[("fails assertion", "failed")]);
    let engine = open(&project).await;
    let request = ctrf_request(&discover(&engine).await);
    let (_, events) = run_to_finish(&engine, request).await;
    let TestServiceEventKind::Finished { run, .. } = finished(&events) else {
        unreachable!()
    };
    assert_eq!(run.state, TestRunStatus::Failed);
    assert_eq!(run.summary.unwrap().failed, 1);
    let story = action_story(&engine, &run.action_id).await;
    assert_eq!(story.action.status, ActionStatus::Failed);
    assert!(
        story.steps.iter().any(
            |step| step.step.kind == StepKind::Process && step.step.status == StepStatus::Error
        )
    );
    let record = engine
        .get_test_results(Some(&run.run_id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.results[0].status, TestStatus::Failed);
    assert_eq!(record.result_items[0].label, "fails assertion");

    // A command that exits non-zero without a report is a runner error, not a
    // pass and not NoTests.
    let broken = project_with_script("", "exit 7");
    let engine = open(&broken).await;
    let request = ctrf_request(&discover(&engine).await);
    let (_, events) = run_to_finish(&engine, request).await;
    let TestServiceEventKind::Finished { run, .. } = finished(&events) else {
        unreachable!()
    };
    assert_eq!(run.state, TestRunStatus::Errored, "{events:?}");
    assert!(run.result_error.is_some());
    let story = action_story(&engine, &run.action_id).await;
    assert_eq!(story.action.status, ActionStatus::Failed);
}

#[tokio::test]
async fn zero_test_report_is_an_errored_run_not_a_pass() {
    let project = report_writing_project(&[]);
    let engine = open(&project).await;
    let request = ctrf_request(&discover(&engine).await);
    let (_, events) = run_to_finish(&engine, request).await;
    let TestServiceEventKind::Finished { run, .. } = finished(&events) else {
        unreachable!()
    };
    // The frozen CTRF parser rejects a zero-test report; result_error overrides
    // what would otherwise look like a successful empty execution.
    assert_eq!(run.state, TestRunStatus::Errored, "{events:?}");
    assert!(run.result_error.is_some());
    let story = action_story(&engine, &run.action_id).await;
    assert_eq!(story.action.status, ActionStatus::Failed);
}

fn project_dir() -> Project {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    let data = dir.path().join("data");
    fs::create_dir_all(root.join(".engine/test-reports")).unwrap();
    fs::create_dir_all(root.join("scripts")).unwrap();
    Project {
        _dir: dir,
        root,
        data,
    }
}

fn write_report_script_with_tail(
    project: &Project,
    script_relative: &str,
    report_relative: &str,
    report: &str,
    sleep_ms: u64,
    tail: &str,
) {
    let report = report
        .replace(&REPORT_TIME.to_string(), "$now")
        .replace(&(REPORT_TIME + 50).to_string(), "$((now + 50))");
    let sleep = if sleep_ms > 0 {
        format!("sleep {:.3}\n", sleep_ms as f64 / 1000.0)
    } else {
        String::new()
    };
    let body = format!(
        "#!/bin/sh\n{sleep}now=$(( $(date +%s) * 1000 ))\ncat > {report_relative} <<ELUCID_EOF\n{report}\nELUCID_EOF\n{tail}"
    );
    let path = project.root.join(script_relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

fn write_report_script(
    project: &Project,
    script_relative: &str,
    report_relative: &str,
    report: &str,
    sleep_ms: u64,
) {
    write_report_script_with_tail(
        project,
        script_relative,
        report_relative,
        report,
        sleep_ms,
        "",
    );
}

fn write_script(project: &Project, script_relative: &str, body: &str) {
    let path = project.root.join(script_relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

fn write_config(project: &Project, contents: &str) {
    fs::write(project.root.join(".engine/tests.json"), contents).unwrap();
}

fn one_command_config(script_relative: &str, report_relative: &str) -> String {
    serde_json::json!({
        "version": 1,
        "commands": [{
            "id": "browser",
            "label": "Browser tests",
            "program": "sh",
            "args": [script_relative],
            "cwd": ".",
            "report": {"format": "ctrf", "path": report_relative}
        }]
    })
    .to_string()
}

fn pid_alive(pid: u32) -> bool {
    nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(pid as i32),
        None::<nix::sys::signal::Signal>,
    )
    .is_ok()
}

async fn wait_for_file(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !path.exists() {
        assert!(
            Instant::now() < deadline,
            "file {} was not created in time",
            path.display()
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn wait_for_pid_gone(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while pid_alive(pid) {
        assert!(
            Instant::now() < deadline,
            "process {pid} stayed alive after cancellation"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn collect_finished(
    rx: &mut mpsc::UnboundedReceiver<TestServiceEvent>,
) -> Vec<TestServiceEvent> {
    let mut events = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            panic!("no finished event before deadline; events: {events:?}");
        }
        let event = tokio::time::timeout(remaining, rx.recv())
            .await
            .expect("event before deadline")
            .expect("event channel open");
        let finished = matches!(event.event, TestServiceEventKind::Finished { .. });
        events.push(event);
        if finished {
            break;
        }
    }
    events
}

#[tokio::test]
async fn cancellation_kills_the_process_group_and_records_cancelled_evidence() {
    let project = project_dir();
    write_config(
        &project,
        &one_command_config("scripts/run.sh", ".engine/test-reports/browser.json"),
    );
    write_script(
        &project,
        "scripts/run.sh",
        "#!/bin/sh\nsleep 300 &\necho $! > .engine/child.pid\nwait\n",
    );
    let engine = open(&project).await;
    let request = ctrf_request(&discover(&engine).await);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let info = engine
        .start_test_run(request, move |event| {
            let _ = tx.send(event);
        })
        .await
        .unwrap();
    let pid_file = project.root.join(".engine/child.pid");
    wait_for_file(&pid_file).await;
    let child: u32 = fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(pid_alive(child), "grandchild should be alive before cancel");

    let cancel = engine.cancel_test_run(&info.run_id).await.unwrap();
    assert!(cancel.accepted);
    assert_eq!(cancel.state, TestRunStatus::Cancelling);
    let events = collect_finished(&mut rx).await;
    let TestServiceEventKind::Finished { run, .. } = finished(&events) else {
        unreachable!()
    };
    assert_eq!(run.state, TestRunStatus::Cancelled, "{events:?}");
    assert_eq!(
        run.result_error, None,
        "cancelled runs skip report collection"
    );
    let story = action_story(&engine, &run.action_id).await;
    assert_eq!(story.action.status, ActionStatus::Failed);
    assert_eq!(story.steps[0].step.attributes["test.state"], "cancelled");
    wait_for_pid_gone(child).await;
    let again = engine.cancel_test_run(&run.run_id).await.unwrap();
    assert!(!again.accepted);
    assert_eq!(again.state, TestRunStatus::Cancelled);
    let unknown = engine
        .cancel_test_run(&engine::TestRunId("run_doesnotexist".to_owned()))
        .await
        .unwrap_err();
    assert!(unknown.to_string().contains("unknown test run"));
}

#[tokio::test]
async fn project_switch_cancels_reaps_and_clears_the_test_service() {
    let project = project_dir();
    write_config(
        &project,
        &one_command_config("scripts/run.sh", ".engine/test-reports/browser.json"),
    );
    write_script(
        &project,
        "scripts/run.sh",
        "#!/bin/sh\nsleep 300 &\necho $! > .engine/child.pid\nwait\n",
    );
    let engine = open(&project).await;
    let request = ctrf_request(&discover(&engine).await);
    engine
        .start_test_run(request, move |_event| {})
        .await
        .unwrap();
    let pid_file = project.root.join(".engine/child.pid");
    wait_for_file(&pid_file).await;
    let child: u32 = fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();

    let other_root = project._dir.path().join("other");
    fs::create_dir_all(&other_root).unwrap();
    fs::write(other_root.join("README.md"), "other\n").unwrap();
    engine.open_project(&other_root).await.unwrap();
    wait_for_pid_gone(child).await;
    assert!(
        engine.recent_test_runs().await.unwrap().is_empty(),
        "project switch clears recent test runs"
    );
    assert!(
        engine.get_test_results(None).await.unwrap().is_none(),
        "project switch clears live results"
    );
    assert!(engine.project_actions().await.unwrap().is_empty());
}

#[tokio::test]
async fn shutdown_test_service_reaps_active_runs() {
    let project = project_dir();
    write_config(
        &project,
        &one_command_config("scripts/run.sh", ".engine/test-reports/browser.json"),
    );
    write_script(
        &project,
        "scripts/run.sh",
        "#!/bin/sh\nsleep 300 &\necho $! > .engine/child.pid\nwait\n",
    );
    let engine = open(&project).await;
    let request = ctrf_request(&discover(&engine).await);
    engine
        .start_test_run(request, move |_event| {})
        .await
        .unwrap();
    let pid_file = project.root.join(".engine/child.pid");
    wait_for_file(&pid_file).await;
    let child: u32 = fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    engine.shutdown_test_service().await.unwrap();
    wait_for_pid_gone(child).await;
    assert!(
        engine.recent_test_runs().await.is_err(),
        "service state is cleared after shutdown"
    );
}

#[tokio::test]
async fn previews_are_exact_single_use_and_create_no_action() {
    let project = report_writing_project(&[("adds numbers", "passed")]);
    let engine = open(&project).await;
    let request = ctrf_request(&discover(&engine).await);
    assert!(engine.project_actions().await.unwrap().is_empty());
    let preview = engine.preview_test_run(&request).await.unwrap();
    assert_eq!(preview.commands.len(), 1);
    assert_eq!(preview.commands[0].program, "sh");
    assert_eq!(preview.commands[0].args, vec!["scripts/run.sh".to_owned()]);
    assert!(preview.commands[0].env_keys.is_empty());
    assert_eq!(
        preview.commands[0].cwd,
        project.root.canonicalize().unwrap()
    );
    assert!(engine.project_actions().await.unwrap().is_empty());
    assert!(
        !project
            .root
            .join(".engine/test-reports/browser.json")
            .exists(),
        "creating a preview must not spawn a command or write a report"
    );
    let released_other = engine
        .release_test_preview("preview_missing")
        .await
        .unwrap();
    assert!(!released_other.released);

    let (tx, mut rx) = mpsc::unbounded_channel();
    let info = engine
        .start_previewed_test_run(&preview.preview_id, move |event| {
            let _ = tx.send(event);
        })
        .await
        .unwrap();
    let events = collect_finished(&mut rx).await;
    let TestServiceEventKind::Finished { run, .. } = finished(&events) else {
        unreachable!()
    };
    assert_eq!(run.state, TestRunStatus::Passed, "{events:?}");
    assert_eq!(run.run_id, preview.run_id);
    assert_eq!(run.run_id, info.run_id);
    let actions = engine.project_actions().await.unwrap();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].id, run.action_id);
    let reused = engine
        .start_previewed_test_run(&preview.preview_id, |_| {})
        .await
        .unwrap_err();
    assert!(reused.to_string().contains("already consumed"));
    let release = engine
        .release_test_preview(&preview.preview_id)
        .await
        .unwrap();
    assert!(!release.released);
}

#[tokio::test]
async fn active_preview_session_remains_isolated_from_a_test_run() {
    const MANUAL_HTTP_SCRIPT: &str = r#"const http=require("node:http");http.createServer((request,response)=>{response.writeHead(200,{"content-type":"text/html"});response.end("<!doctype html><html><head></head><body>ok</body></html>");}).listen(Number(process.env.PORT),"127.0.0.1");"#;
    let project = project_dir();
    write_config(
        &project,
        &one_command_config("scripts/run.sh", ".engine/test-reports/browser.json"),
    );
    let report = ctrf_report(&[("adds numbers", "passed")]);
    let report = report
        .replace(&REPORT_TIME.to_string(), "$now")
        .replace(&(REPORT_TIME + 50).to_string(), "$((now + 50))");
    write_script(
        &project,
        "scripts/run.sh",
        &format!(
            "#!/bin/sh\nprintf '%s|%s' \"${{ENGINE_SESSION_ID:-}}\" \"${{OTEL_EXPORTER_OTLP_HEADERS:-}}\" > .engine/test-env.txt\nnow=$(( $(date +%s) * 1000 ))\ncat > .engine/test-reports/browser.json <<ELUCID_EOF\n{report}\nELUCID_EOF\n"
        ),
    );
    let engine = open(&project).await;
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let session = engine
        .start_manual(ManualStart {
            program: "node".into(),
            args: vec!["-e".into(), MANUAL_HTTP_SCRIPT.into()],
            port,
        })
        .await
        .unwrap();
    let before = engine.session_status().await.unwrap().unwrap();
    let request = ctrf_request(&discover(&engine).await);
    let (_, events) = run_to_finish(&engine, request).await;
    let TestServiceEventKind::Finished { run, .. } = finished(&events) else {
        unreachable!()
    };
    assert_eq!(run.state, TestRunStatus::Passed);
    let after = engine.session_status().await.unwrap().unwrap();
    assert_eq!(after.session_id, before.session_id);
    assert_eq!(after.preview_url, before.preview_url);
    assert_eq!(after.nodes.len(), before.nodes.len());
    let env = fs::read_to_string(project.root.join(".engine/test-env.txt")).unwrap();
    assert!(
        !env.contains(&session.session_id.0),
        "test command must not receive the active session id"
    );
    assert!(!env.contains("OTEL"));
    let story = action_story(&engine, &run.action_id).await;
    assert_ne!(story.action.session_id, session.session_id);
    let session_actions: Vec<_> = engine
        .project_actions()
        .await
        .unwrap()
        .into_iter()
        .filter(|action| action.session_id == session.session_id)
        .collect();
    assert!(session_actions.is_empty(), "tests are not session actions");
    engine.stop_session().await.unwrap();
}

#[tokio::test]
async fn provider_availability_and_root_discovery_errors_are_visible() {
    let project = project_dir();
    write_config(&project, "{\"version\": 999, \"commands\": []}");
    let engine = open(&project).await;
    let snapshot = engine.test_catalog_snapshot().await.unwrap();
    assert!(snapshot.report.is_none());
    let ctrf = snapshot
        .discovery_providers
        .iter()
        .find(|provider| provider.provider_id == "ctrf")
        .expect("ctrf provider status available before discovery");
    assert!(!ctrf.available);
    assert!(ctrf.reason.is_some());
    assert!(snapshot.discovery_may_execute_tooling);
    let report = discover(&engine).await;
    let ctrf = report
        .providers
        .iter()
        .find(|provider| provider.provider_id == "ctrf")
        .unwrap();
    assert!(
        !ctrf.available,
        "provider errors are never an empty catalog"
    );
    assert!(ctrf.reason.is_some());

    let broken = project_dir();
    write_config(
        &broken,
        &one_command_config("scripts/run.sh", ".engine/test-reports/browser.json"),
    );
    write_script(&broken, "scripts/run.sh", "#!/bin/sh\nexit 0\n");
    fs::write(
        broken.root.join(".engine/test-reports/browser.json"),
        "not json",
    )
    .unwrap();
    let engine = open(&broken).await;
    let report = discover(&engine).await;
    let ctrf = report
        .providers
        .iter()
        .find(|provider| provider.provider_id == "ctrf")
        .unwrap();
    assert!(ctrf.available);
    assert!(
        report.errors.iter().any(|error| {
            error.provider_id == "ctrf" && error.root_id.as_deref() == Some("ctrf:browser")
        }),
        "per-root discovery error survives: {:?}",
        report.errors
    );
    assert!(
        report
            .catalog
            .roots
            .iter()
            .any(|root| root.id == "ctrf:browser")
    );
}

#[tokio::test]
async fn catalog_pages_are_bounded_and_report_omissions() {
    let project = project_dir();
    write_config(
        &project,
        &one_command_config("scripts/run.sh", ".engine/test-reports/browser.json"),
    );
    write_script(&project, "scripts/run.sh", "#!/bin/sh\nexit 0\n");
    fs::write(
        project.root.join(".engine/test-reports/browser.json"),
        ctrf_report(&[("one", "passed"), ("two", "passed"), ("three", "failed")]),
    )
    .unwrap();
    let engine = open(&project).await;
    let report = discover(&engine).await;
    let total = report.catalog.items.len();
    assert!(total >= 4, "root + report items expected, got {total}");
    let first = engine.test_catalog_page(0, 2).await.unwrap();
    assert_eq!(first.limit, 2);
    assert_eq!(first.total_items, total);
    assert_eq!(first.items.len(), 2);
    assert_eq!(first.items_omitted, total - 2);
    assert_eq!(first.next_offset, Some(2));
    assert!(!first.providers.is_empty());
    let second = engine.test_catalog_page(2, 2).await.unwrap();
    assert_eq!(second.offset, 2);
    assert_eq!(second.items.len(), 2.min(total - 2));
    let past = engine.test_catalog_page(total + 5, 2).await.unwrap();
    assert!(past.items.is_empty());
    assert_eq!(past.next_offset, None);
    assert_eq!(past.items_omitted, total);
    let snapshot = engine.test_catalog_snapshot().await.unwrap();
    assert_eq!(first.revision, snapshot.revision);
    assert!(snapshot.report.is_some());
    let second_report = engine.discover_tests(true).await.unwrap();
    assert!(!second_report.catalog.items.is_empty());
}

fn request_for_root(
    report: &engine::TestCatalogReport,
    root_id: &str,
    profile: &str,
) -> TestRunRequest {
    assert!(
        report.catalog.roots.iter().any(|root| root.id == root_id),
        "root {root_id} discovered: {:?}",
        report.catalog.roots
    );
    TestRunRequest {
        provider_id: "ctrf".to_owned(),
        root_id: root_id.to_owned(),
        profile_id: profile.to_owned(),
        scope: TestScope::All,
    }
}

#[tokio::test]
async fn concurrent_runs_keep_start_sequence_ownership_and_distinct_records() {
    let project = project_dir();
    write_config(
        &project,
        &serde_json::json!({
            "version": 1,
            "commands": [
                {
                    "id": "browser",
                    "label": "Browser tests",
                    "program": "sh",
                    "args": ["scripts/browser.sh"],
                    "cwd": ".",
                    "report": {"format": "ctrf", "path": ".engine/test-reports/browser.json"}
                },
                {
                    "id": "api",
                    "label": "API tests",
                    "program": "sh",
                    "args": ["scripts/api.sh"],
                    "cwd": ".",
                    "report": {"format": "ctrf", "path": ".engine/test-reports/api.json"}
                }
            ]
        })
        .to_string(),
    );
    write_report_script(
        &project,
        "scripts/browser.sh",
        ".engine/test-reports/browser.json",
        &ctrf_report(&[("browser passes", "passed")]),
        400,
    );
    write_report_script(
        &project,
        "scripts/api.sh",
        ".engine/test-reports/api.json",
        &ctrf_report(&[("api fails", "failed")]),
        50,
    );
    let engine = open(&project).await;
    let report = discover(&engine).await;
    let browser_request = request_for_root(&report, "ctrf:browser", "run");
    let api_request = request_for_root(&report, "ctrf:api", "run");

    let (browser_tx, mut browser_rx) = mpsc::unbounded_channel();
    let browser_info = engine
        .start_test_run(browser_request.clone(), move |event| {
            let _ = browser_tx.send(event);
        })
        .await
        .unwrap();
    let busy = engine
        .start_test_run(browser_request, |_| {})
        .await
        .unwrap_err();
    assert!(
        busy.to_string().contains("report path is already in use"),
        "overlapping report path must be refused: {busy}"
    );
    let (api_tx, mut api_rx) = mpsc::unbounded_channel();
    let api_info = engine
        .start_test_run(api_request, move |event| {
            let _ = api_tx.send(event);
        })
        .await
        .unwrap();
    assert!(api_info.start_sequence > browser_info.start_sequence);
    assert_ne!(api_info.run_id, browser_info.run_id);

    let api_events = collect_finished(&mut api_rx).await;
    let api_finished = finished(&api_events);
    let TestServiceEventKind::Finished { run: api_run, .. } = api_finished else {
        unreachable!()
    };
    assert_eq!(api_run.state, TestRunStatus::Failed);
    assert_eq!(api_run.start_sequence, api_info.start_sequence);
    let browser_events = collect_finished(&mut browser_rx).await;
    let browser_finished = finished(&browser_events);
    let TestServiceEventKind::Finished {
        run: browser_run, ..
    } = browser_finished
    else {
        unreachable!()
    };
    assert_eq!(browser_run.state, TestRunStatus::Passed);
    assert!(browser_run.ended_at_ms >= api_run.ended_at_ms);
    assert_ne!(browser_run.action_id, api_run.action_id);

    for events in [&api_events, &browser_events] {
        let sequences: Vec<u64> = events.iter().map(|event| event.sequence).collect();
        assert!(sequences.windows(2).all(|pair| pair[0] < pair[1]));
    }
    let recent = engine.recent_test_runs().await.unwrap();
    assert_eq!(recent[0].run_id, api_run.run_id);
    assert_eq!(recent[1].run_id, browser_run.run_id);
    let api_record = engine
        .get_test_results(Some(&api_run.run_id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(api_record.results[0].status, TestStatus::Failed);
    assert_eq!(api_record.result_items[0].label, "api fails");
    let browser_record = engine
        .get_test_results(Some(&browser_run.run_id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(browser_record.results[0].status, TestStatus::Passed);
    assert_eq!(browser_record.result_items[0].label, "browser passes");
    let latest = engine
        .get_test_results(None)
        .await
        .unwrap()
        .expect("latest record");
    assert_eq!(
        latest.info.run_id, api_run.run_id,
        "latest-started run owns get_test_results(None)"
    );
    assert_eq!(engine.project_actions().await.unwrap().len(), 2);
}

#[tokio::test]
async fn watch_runs_coalesce_ignore_report_writes_and_stop_on_config_change() {
    let project = project_dir();
    fs::create_dir_all(project.root.join("src")).unwrap();
    fs::write(project.root.join("src/example.txt"), "before\n").unwrap();
    write_config(
        &project,
        &one_command_config("scripts/run.sh", ".engine/test-reports/browser.json"),
    );
    write_report_script(
        &project,
        "scripts/run.sh",
        ".engine/test-reports/browser.json",
        &ctrf_report(&[("adds numbers", "passed")]),
        0,
    );
    let engine = open(&project).await;
    let report = discover(&engine).await;
    let request = request_for_root(&report, "ctrf:browser", "watch");
    let (tx, mut rx) = mpsc::unbounded_channel();
    let watch = engine
        .start_test_watch(request, move |event| {
            let _ = tx.send(event);
        })
        .await
        .unwrap();
    assert_eq!(watch.state, TestWatchState::Running);
    assert!(watch.active_run_id.is_some());

    let mut events = Vec::new();
    let mut initial_finished = false;
    let mut watching = 0usize;
    let deadline = Instant::now() + Duration::from_secs(15);
    while !(initial_finished && watching >= 1) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "watch did not settle: {events:?}");
        let event = tokio::time::timeout(remaining, rx.recv())
            .await
            .expect("watch event before deadline")
            .expect("watch channel open");
        match &event.event {
            TestServiceEventKind::Finished { run, .. } => {
                assert_eq!(run.watch_id.as_ref(), Some(&watch.watch_id));
                initial_finished = true;
            }
            TestServiceEventKind::Watch { state, .. } if *state == TestWatchState::Watching => {
                watching += 1;
            }
            _ => {}
        }
        events.push(event);
    }
    let first_started = events
        .iter()
        .position(|event| matches!(event.event, TestServiceEventKind::Started { .. }))
        .unwrap();
    let initial_watch = events
        .iter()
        .position(|event| {
            matches!(
                &event.event,
                TestServiceEventKind::Watch {
                    state: TestWatchState::Running,
                    trigger: Some(engine::TestWatchTrigger::Initial),
                    ..
                }
            )
        })
        .unwrap();
    assert!(
        initial_watch < first_started,
        "initial watch event precedes Started"
    );

    // A report write inside .engine/test-reports must not trigger a rerun.
    fs::write(
        project.root.join(".engine/test-reports/browser.json"),
        ctrf_report(&[("manual write", "passed")]),
    )
    .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(500), rx.recv())
            .await
            .is_err(),
        "report writes must not trigger the watch"
    );

    // Rapid source writes coalesce into one debounced rerun.
    for index in 0..5 {
        fs::write(
            project.root.join("src/example.txt"),
            format!("change {index}\n"),
        )
        .unwrap();
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let mut rerun_started = 0usize;
    let mut rerun_finished = false;
    let mut rerun_watching = false;
    let mut changed_files = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !(rerun_finished && rerun_watching) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "watch rerun did not finish");
        let event = tokio::time::timeout(remaining, rx.recv())
            .await
            .expect("rerun event before deadline")
            .expect("watch channel open");
        match &event.event {
            TestServiceEventKind::Started { .. } => rerun_started += 1,
            TestServiceEventKind::Finished { .. } => rerun_finished = true,
            TestServiceEventKind::Watch {
                state: TestWatchState::Running,
                trigger: Some(engine::TestWatchTrigger::ProjectChange),
                changed_files: files,
                ..
            } => changed_files = files.clone(),
            TestServiceEventKind::Watch {
                state: TestWatchState::Watching,
                ..
            } => rerun_watching = true,
            _ => {}
        }
        events.push(event);
    }
    assert_eq!(rerun_started, 1, "rapid writes must coalesce into one run");
    assert!(
        changed_files.iter().any(|file| file == "src/example.txt"),
        "changed files should be project-relative: {changed_files:?}"
    );
    // Ignore any trailing status events (e.g. Watching) and assert no *new* Started/rerun fires.
    let quiet_until = Instant::now() + Duration::from_millis(500);
    while let Some(remaining) = quiet_until.checked_duration_since(Instant::now()) {
        match tokio::time::timeout(remaining, rx.recv()).await {
            Ok(Some(ev)) => {
                assert!(
                    !matches!(ev.event, TestServiceEventKind::Started { .. }),
                    "no extra rerun after the coalesced run"
                );
            }
            _ => break,
        }
    }

    // A .engine/tests.json change refreshes roots (including new ones),
    // invalidates the catalog and stops active watches without auto-executing
    // the new configuration.
    write_script(&project, "scripts/api.sh", "#!/bin/sh\nexit 0\n");
    let config = serde_json::json!({
        "version": 1,
        "commands": [
            {
                "id": "browser",
                "label": "Browser tests",
                "program": "sh",
                "args": ["scripts/run.sh"],
                "cwd": ".",
                "report": {"format": "ctrf", "path": ".engine/test-reports/browser.json"}
            },
            {
                "id": "api",
                "label": "API tests",
                "program": "sh",
                "args": ["scripts/api.sh"],
                "cwd": ".",
                "report": {"format": "ctrf", "path": ".engine/test-reports/api.json"}
            }
        ]
    })
    .to_string();
    write_config(&project, &config);
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut stopped = false;
    while !stopped {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            !remaining.is_zero(),
            "watch did not stop after config change"
        );
        let event = tokio::time::timeout(remaining, rx.recv())
            .await
            .expect("stop event before deadline")
            .expect("watch channel open");
        match &event.event {
            TestServiceEventKind::Watch {
                state: TestWatchState::Stopped,
                ..
            } => stopped = true,
            TestServiceEventKind::Started { .. } => {
                panic!("config change must not auto-execute a test run")
            }
            _ => {}
        }
    }
    let snapshot = engine.test_catalog_snapshot().await.unwrap();
    assert!(
        snapshot.report.is_none(),
        "config change invalidates the catalog"
    );
    assert!(
        snapshot.discovered_at_ms.is_none(),
        "invalidating the catalog clears its discovery timestamp"
    );
    let roots: Vec<String> = snapshot
        .discovery_roots
        .iter()
        .map(|root| root.id.clone())
        .collect();
    assert!(
        roots.iter().any(|root| root == "ctrf:browser")
            && roots.iter().any(|root| root == "ctrf:api"),
        "config refresh exposes the newly configured root: {roots:?}"
    );
    let refreshed = engine.discover_tests(false).await.unwrap();
    assert!(
        refreshed
            .catalog
            .roots
            .iter()
            .any(|root| root.id == "ctrf:api"),
        "a subsequent discovery uses the refreshed roots"
    );
    assert!(
        engine.stop_test_watch(&watch.watch_id).await.is_err(),
        "the stopped watch is gone"
    );
}

#[tokio::test]
async fn stopping_a_watch_cancels_its_active_run_and_emits_ordered_stop_events() {
    let project = project_dir();
    write_config(
        &project,
        &one_command_config("scripts/run.sh", ".engine/test-reports/browser.json"),
    );
    write_script(
        &project,
        "scripts/run.sh",
        "#!/bin/sh\nsleep 300 &\necho $! > .engine/child.pid\nwait\n",
    );
    let engine = open(&project).await;
    let report = discover(&engine).await;
    let request = request_for_root(&report, "ctrf:browser", "watch");
    let (tx, mut rx) = mpsc::unbounded_channel();
    let watch = engine
        .start_test_watch(request, move |event| {
            let _ = tx.send(event);
        })
        .await
        .unwrap();
    let pid_file = project.root.join(".engine/child.pid");
    wait_for_file(&pid_file).await;
    let child: u32 = fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let active_run = watch.active_run_id.clone().expect("initial run active");
    let stop = engine.stop_test_watch(&watch.watch_id).await.unwrap();
    assert!(stop.accepted);
    assert_eq!(stop.state, TestWatchState::Stopped);
    assert_eq!(stop.cancelled_run_id, Some(active_run.clone()));
    let mut events = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "no watch stopped event: {events:?}");
        let event = tokio::time::timeout(remaining, rx.recv())
            .await
            .expect("watch event before deadline")
            .expect("watch channel open");
        let is_stopped = matches!(
            &event.event,
            TestServiceEventKind::Watch {
                state: TestWatchState::Stopped,
                ..
            }
        );
        events.push(event);
        if is_stopped {
            break;
        }
    }
    let positions: Vec<(&str, usize)> = events
        .iter()
        .enumerate()
        .filter_map(|(index, event)| match &event.event {
            TestServiceEventKind::Watch {
                state: TestWatchState::Stopping,
                ..
            } => Some(("stopping", index)),
            TestServiceEventKind::Finished { run, .. } if run.run_id == active_run => {
                Some(("finished", index))
            }
            TestServiceEventKind::Watch {
                state: TestWatchState::Stopped,
                ..
            } => Some(("stopped", index)),
            _ => None,
        })
        .collect();
    assert_eq!(
        positions.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
        vec!["stopping", "finished", "stopped"],
        "stop ordering: {events:?}"
    );
    wait_for_pid_gone(child).await;
    assert!(engine.stop_test_watch(&watch.watch_id).await.is_err());
}

#[tokio::test]
async fn project_switch_stops_active_watches_and_reaps_their_runs() {
    let project = project_dir();
    write_config(
        &project,
        &one_command_config("scripts/run.sh", ".engine/test-reports/browser.json"),
    );
    write_script(
        &project,
        "scripts/run.sh",
        "#!/bin/sh\nsleep 300 &\necho $! > .engine/child.pid\nwait\n",
    );
    let engine = open(&project).await;
    let report = discover(&engine).await;
    let request = request_for_root(&report, "ctrf:browser", "watch");
    engine
        .start_test_watch(request, move |_event| {})
        .await
        .unwrap();
    let pid_file = project.root.join(".engine/child.pid");
    wait_for_file(&pid_file).await;
    let child: u32 = fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let other_root = project._dir.path().join("other");
    fs::create_dir_all(&other_root).unwrap();
    fs::write(other_root.join("README.md"), "other\n").unwrap();
    engine.open_project(&other_root).await.unwrap();
    wait_for_pid_gone(child).await;
    assert!(engine.recent_test_runs().await.unwrap().is_empty());
}

#[tokio::test]
async fn ctrf_non_runnable_scopes_fail_before_acceptance_but_root_only_items_run() {
    let project = project_dir();
    write_config(
        &project,
        &one_command_config("scripts/run.sh", ".engine/test-reports/browser.json"),
    );
    write_report_script_with_tail(
        &project,
        "scripts/run.sh",
        ".engine/test-reports/browser.json",
        &ctrf_report(&[("one", "passed"), ("two", "passed")]),
        0,
        "echo ran > .engine/ran.marker\n",
    );
    fs::write(
        project.root.join(".engine/test-reports/browser.json"),
        ctrf_report(&[("one", "passed"), ("two", "passed")]),
    )
    .unwrap();
    let engine = open(&project).await;
    let report = discover(&engine).await;
    let test_item = report
        .catalog
        .items
        .iter()
        .find(|item| item.kind == TestItemKind::Test && !item.runnable)
        .expect("CTRF report items are non-runnable");
    let file_item = report
        .catalog
        .items
        .iter()
        .find(|item| item.kind == TestItemKind::File)
        .expect("file item");
    let root_id = "ctrf:browser".to_owned();
    let leaf_request = TestRunRequest {
        provider_id: "ctrf".to_owned(),
        root_id: root_id.clone(),
        profile_id: "run".to_owned(),
        scope: TestScope::Items {
            root_id: root_id.clone(),
            item_ids: vec![test_item.id.clone()],
        },
    };
    let error = engine
        .start_test_run(leaf_request, |_| {})
        .await
        .unwrap_err();
    assert!(error.to_string().contains("not runnable"), "{error}");
    assert!(engine.project_actions().await.unwrap().is_empty());
    assert!(
        !project.root.join(".engine/ran.marker").exists(),
        "a rejected scope must not spawn a test process"
    );
    let file_request = TestRunRequest {
        provider_id: "ctrf".to_owned(),
        root_id: root_id.clone(),
        profile_id: "run".to_owned(),
        scope: TestScope::File {
            root_id: root_id.clone(),
            file: file_item
                .location
                .as_ref()
                .map(|location| location.file.clone())
                .unwrap_or_else(|| "src/a.test.ts".into()),
        },
    };
    let error = engine
        .start_test_run(file_request, |_| {})
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("CTRF provider can only run the whole configured command"),
        "{error}"
    );
    let failed_request = TestRunRequest {
        provider_id: "ctrf".to_owned(),
        root_id: root_id.clone(),
        profile_id: "run".to_owned(),
        scope: TestScope::Failed {
            root_id: root_id.clone(),
            item_ids: vec![test_item.id.clone()],
        },
    };
    let error = engine
        .start_test_run(failed_request, |_| {})
        .await
        .unwrap_err();
    assert!(error.to_string().contains("not runnable"), "{error}");
    assert!(engine.project_actions().await.unwrap().is_empty());
    assert!(
        !project.root.join(".engine/ran.marker").exists(),
        "every rejected scope must fail before any process starts"
    );

    let root_only = TestRunRequest {
        provider_id: "ctrf".to_owned(),
        root_id: root_id.clone(),
        profile_id: "run".to_owned(),
        scope: TestScope::Items {
            root_id: root_id.clone(),
            item_ids: vec![root_id],
        },
    };
    let (_, events) = run_to_finish(&engine, root_only).await;
    let TestServiceEventKind::Finished { run, .. } = finished(&events) else {
        unreachable!()
    };
    assert_eq!(run.state, TestRunStatus::Passed, "{events:?}");
    assert_eq!(engine.project_actions().await.unwrap().len(), 1);
    assert!(
        project.root.join(".engine/ran.marker").exists(),
        "the accepted root-only run starts its process"
    );
}

#[tokio::test]
async fn coverage_error_is_separate_from_test_status() {
    let project = project_dir();
    write_config(
        &project,
        &serde_json::json!({
            "version": 1,
            "commands": [{
                "id": "browser",
                "label": "Browser tests",
                "program": "sh",
                "args": ["scripts/run.sh"],
                "cwd": ".",
                "report": {"format": "ctrf", "path": ".engine/test-reports/browser.json"},
                "coverage": {
                    "format": "istanbul-json-summary",
                    "path": ".engine/test-reports/coverage.json"
                }
            }]
        })
        .to_string(),
    );
    write_report_script(
        &project,
        "scripts/run.sh",
        ".engine/test-reports/browser.json",
        &ctrf_report(&[("one", "passed")]),
        0,
    );
    let engine = open(&project).await;
    let report = discover(&engine).await;
    let request = request_for_root(&report, "ctrf:browser", "coverage");
    let (_, events) = run_to_finish(&engine, request).await;
    let TestServiceEventKind::Finished { run, .. } = finished(&events) else {
        unreachable!()
    };
    assert_eq!(run.state, TestRunStatus::Passed, "{events:?}");
    assert!(run.result_error.is_none());
    assert!(run.coverage_error.is_some(), "missing coverage is reported");
    assert!(run.coverage.is_none());
    assert_eq!(run.summary.unwrap().passed, 1);
    let story = action_story(&engine, &run.action_id).await;
    assert_eq!(story.action.status, ActionStatus::Completed);
    assert_eq!(story.steps[0].step.attributes["test.coverageError"], true);
    let evidence = story.steps[0].step.raw_evidence.as_ref().unwrap();
    assert!(evidence.payload["coverageError"].is_string());
    assert!(evidence.payload["resultError"].is_null());
    assert_eq!(evidence.payload["exitCode"], 0);
    assert_eq!(evidence.payload["commandsOmitted"], 0);
    assert_eq!(evidence.payload["commands"][0]["program"], "sh");
    assert_eq!(evidence.payload["commands"][0]["exitCode"], 0);
    assert_eq!(evidence.payload["summary"]["passed"], 1);
}

#[tokio::test]
async fn a_missing_program_is_an_errored_run_with_no_report_collection() {
    let project = project_dir();
    write_config(
        &project,
        &serde_json::json!({
            "version": 1,
            "commands": [{
                "id": "browser",
                "label": "Browser tests",
                "program": "elucid-definitely-not-installed",
                "args": [],
                "cwd": ".",
                "report": {"format": "ctrf", "path": ".engine/test-reports/browser.json"}
            }]
        })
        .to_string(),
    );
    write_script(&project, "scripts/run.sh", "#!/bin/sh\nexit 0\n");
    let engine = open(&project).await;
    let report = discover(&engine).await;
    let request = request_for_root(&report, "ctrf:browser", "run");
    let (_, events) = run_to_finish(&engine, request).await;
    let TestServiceEventKind::Finished { run, .. } = finished(&events) else {
        unreachable!()
    };
    assert_eq!(run.state, TestRunStatus::Errored);
    assert!(
        run.error
            .as_deref()
            .is_some_and(|error| error.contains("could not start test command")),
        "{run:?}"
    );
    assert!(
        run.result_error.is_none(),
        "a spawn failure skips artifact collection"
    );
    let story = action_story(&engine, &run.action_id).await;
    assert_eq!(story.action.status, ActionStatus::Failed);
}

#[tokio::test]
async fn a_report_writing_command_killed_by_signal_is_errored_not_passed() {
    let project = project_dir();
    write_config(
        &project,
        &one_command_config("scripts/run.sh", ".engine/test-reports/browser.json"),
    );
    write_report_script_with_tail(
        &project,
        "scripts/run.sh",
        ".engine/test-reports/browser.json",
        &ctrf_report(&[("passes before kill", "passed")]),
        0,
        "kill -KILL $$\n",
    );
    let engine = open(&project).await;
    let request = ctrf_request(&discover(&engine).await);
    let (_, events) = run_to_finish(&engine, request).await;
    let TestServiceEventKind::Finished { run, .. } = finished(&events) else {
        unreachable!()
    };
    assert_eq!(run.state, TestRunStatus::Errored, "{events:?}");
    assert_eq!(run.result_error, None, "the fresh report itself was valid");
    assert!(
        run.error
            .as_deref()
            .is_some_and(|error| error.contains("terminated abnormally")),
        "{run:?}"
    );
    assert_eq!(run.summary.unwrap().passed, 1);
    let story = action_story(&engine, &run.action_id).await;
    assert_eq!(story.action.status, ActionStatus::Failed);
    let evidence = story.steps[0].step.raw_evidence.as_ref().unwrap();
    assert_eq!(evidence.payload["state"], "errored");
}

#[tokio::test]
async fn running_action_insert_failure_rejects_without_any_process_or_action() {
    let project = project_dir();
    write_config(
        &project,
        &one_command_config("scripts/run.sh", ".engine/test-reports/browser.json"),
    );
    write_report_script_with_tail(
        &project,
        "scripts/run.sh",
        ".engine/test-reports/browser.json",
        &ctrf_report(&[("one", "passed")]),
        0,
        "echo ran > .engine/ran.marker\n",
    );
    let engine = open(&project).await;
    let request = ctrf_request(&discover(&engine).await);
    let conn = rusqlite::Connection::open(project.data.join("engine.db")).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER fail_action_insert BEFORE INSERT ON actions
         BEGIN SELECT RAISE(ABORT, 'injected action insert failure'); END;",
    )
    .unwrap();
    let error = engine.start_test_run(request, |_| {}).await.unwrap_err();
    assert!(
        error.to_string().contains("injected action insert failure"),
        "{error}"
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !project.root.join(".engine/ran.marker").exists(),
        "no test process may start when the Running Action cannot be stored"
    );
    assert!(
        !project
            .root
            .join(".engine/test-reports/browser.json")
            .exists(),
        "no report may be produced when acceptance is rejected"
    );
    let actions: i64 = conn
        .query_row("SELECT COUNT(*) FROM actions", [], |row| row.get(0))
        .unwrap();
    assert_eq!(actions, 0);
}

#[tokio::test]
async fn step_insert_failure_ends_the_action_failed_and_surfaces_evidence_error() {
    let project = report_writing_project(&[("one", "passed")]);
    let engine = open(&project).await;
    let request = ctrf_request(&discover(&engine).await);
    let conn = rusqlite::Connection::open(project.data.join("engine.db")).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER fail_step_insert BEFORE INSERT ON steps
         BEGIN SELECT RAISE(ABORT, 'injected step insert failure'); END;",
    )
    .unwrap();
    let (_, events) = run_to_finish(&engine, request).await;
    let TestServiceEventKind::Finished {
        run,
        evidence_error,
        ..
    } = finished(&events)
    else {
        unreachable!()
    };
    assert_eq!(
        run.state,
        TestRunStatus::Passed,
        "the run's true test state is preserved"
    );
    let evidence_error = evidence_error.as_ref().expect("evidence error surfaced");
    assert!(
        evidence_error.contains("injected step insert failure"),
        "{evidence_error}"
    );
    let record = engine
        .get_test_results(Some(&run.run_id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        record.evidence_error.as_deref(),
        Some(evidence_error.as_str())
    );
    let story = action_story(&engine, &run.action_id).await;
    assert_eq!(
        story.action.status,
        ActionStatus::Failed,
        "a failed evidence write must never leave the Action Completed"
    );
    assert!(story.steps.is_empty());
}

#[tokio::test]
async fn end_action_failure_falls_back_to_failed_and_surfaces_evidence_error() {
    let project = report_writing_project(&[("one", "passed")]);
    let engine = open(&project).await;
    let request = ctrf_request(&discover(&engine).await);
    let conn = rusqlite::Connection::open(project.data.join("engine.db")).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER fail_completed_action_update
         BEFORE UPDATE OF status ON actions
         WHEN NEW.status = 'completed'
         BEGIN SELECT RAISE(ABORT, 'injected action end failure'); END;",
    )
    .unwrap();
    let (_, events) = run_to_finish(&engine, request).await;
    let TestServiceEventKind::Finished {
        run,
        evidence_error,
        ..
    } = finished(&events)
    else {
        unreachable!()
    };
    assert_eq!(run.state, TestRunStatus::Passed);
    let evidence_error = evidence_error.as_ref().expect("evidence error surfaced");
    assert!(
        evidence_error.contains("injected action end failure"),
        "{evidence_error}"
    );
    let record = engine
        .get_test_results(Some(&run.run_id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        record.evidence_error.as_deref(),
        Some(evidence_error.as_str())
    );
    let story = action_story(&engine, &run.action_id).await;
    assert_eq!(story.action.status, ActionStatus::Failed);
    assert_eq!(story.steps.len(), 1);
}

#[tokio::test]
async fn watch_change_during_an_active_run_coalesces_into_one_pending_rerun() {
    let project = project_dir();
    fs::create_dir_all(project.root.join("src")).unwrap();
    fs::write(project.root.join("src/example.txt"), "before\n").unwrap();
    write_config(
        &project,
        &one_command_config("scripts/run.sh", ".engine/test-reports/browser.json"),
    );
    write_report_script(
        &project,
        "scripts/run.sh",
        ".engine/test-reports/browser.json",
        &ctrf_report(&[("one", "passed")]),
        500,
    );
    let engine = open(&project).await;
    let report = discover(&engine).await;
    let request = request_for_root(&report, "ctrf:browser", "watch");
    let (tx, mut rx) = mpsc::unbounded_channel();
    let watch = engine
        .start_test_watch(request, move |event| {
            let _ = tx.send(event);
        })
        .await
        .unwrap();
    let _initial = {
        let mut run = None;
        loop {
            let event = next_watch_event(&mut rx).await;
            match &event.event {
                TestServiceEventKind::Finished { run: finished, .. } => {
                    run = Some(finished.clone())
                }
                TestServiceEventKind::Watch {
                    state: TestWatchState::Watching,
                    ..
                } => break,
                _ => {}
            }
        }
        run.expect("initial watch run")
    };

    fs::write(project.root.join("src/example.txt"), "trigger\n").unwrap();
    // Consume the first rerun's trigger and Started event.
    loop {
        let event = next_watch_event(&mut rx).await;
        if matches!(event.event, TestServiceEventKind::Started { .. }) {
            break;
        }
    }
    // Change the source again while the rerun is still active. Multiple
    // writes must coalesce into one pending rerun after it finishes.
    for index in 0..3 {
        fs::write(
            project.root.join("src/example.txt"),
            format!("during run {index}\n"),
        )
        .unwrap();
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let mut rerun_finished = false;
    while !rerun_finished {
        let event = next_watch_event(&mut rx).await;
        if matches!(event.event, TestServiceEventKind::Started { .. }) {
            panic!("a watch rerun must never overlap itself: {event:?}");
        }
        rerun_finished = matches!(event.event, TestServiceEventKind::Finished { .. });
    }
    // The pending rerun starts only after the active one finished.
    let mut pending_started = false;
    let mut pending_trigger_before_start = false;
    while !pending_started {
        let event = next_watch_event(&mut rx).await;
        if matches!(
            &event.event,
            TestServiceEventKind::Watch {
                state: TestWatchState::Running,
                trigger: Some(engine::TestWatchTrigger::ProjectChange),
                ..
            }
        ) {
            pending_trigger_before_start = true;
        }
        pending_started = matches!(event.event, TestServiceEventKind::Started { .. });
    }
    assert!(
        pending_trigger_before_start,
        "the pending rerun must emit Watch(Running, ProjectChange) before Started"
    );
    loop {
        let event = next_watch_event(&mut rx).await;
        if matches!(
            &event.event,
            TestServiceEventKind::Watch {
                state: TestWatchState::Watching,
                ..
            }
        ) {
            break;
        }
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(700), rx.recv())
            .await
            .is_err(),
        "exactly one pending rerun is scheduled"
    );
    engine.stop_test_watch(&watch.watch_id).await.unwrap();
}

#[tokio::test]
async fn two_independent_watches_run_concurrently() {
    let project = project_dir();
    write_config(
        &project,
        &serde_json::json!({
            "version": 1,
            "commands": [
                {
                    "id": "browser",
                    "label": "Browser tests",
                    "program": "sh",
                    "args": ["scripts/browser.sh"],
                    "cwd": ".",
                    "report": {"format": "ctrf", "path": ".engine/test-reports/browser.json"}
                },
                {
                    "id": "api",
                    "label": "API tests",
                    "program": "sh",
                    "args": ["scripts/api.sh"],
                    "cwd": ".",
                    "report": {"format": "ctrf", "path": ".engine/test-reports/api.json"}
                }
            ]
        })
        .to_string(),
    );
    write_report_script(
        &project,
        "scripts/browser.sh",
        ".engine/test-reports/browser.json",
        &ctrf_report(&[("browser", "passed")]),
        500,
    );
    write_report_script(
        &project,
        "scripts/api.sh",
        ".engine/test-reports/api.json",
        &ctrf_report(&[("api", "passed")]),
        500,
    );
    let engine = open(&project).await;
    let report = discover(&engine).await;
    let (browser_tx, mut browser_rx) = mpsc::unbounded_channel();
    let browser_watch = engine
        .start_test_watch(
            request_for_root(&report, "ctrf:browser", "watch"),
            move |event| {
                let _ = browser_tx.send(event);
            },
        )
        .await
        .unwrap();
    let (api_tx, mut api_rx) = mpsc::unbounded_channel();
    let api_watch = engine
        .start_test_watch(
            request_for_root(&report, "ctrf:api", "watch"),
            move |event| {
                let _ = api_tx.send(event);
            },
        )
        .await
        .unwrap();
    let browser_run = collect_initial_watch(&mut browser_rx).await;
    let api_run = collect_initial_watch(&mut api_rx).await;
    assert_eq!(browser_run.state, TestRunStatus::Passed);
    assert_eq!(api_run.state, TestRunStatus::Passed);
    assert_ne!(browser_run.run_id, api_run.run_id);
    assert_ne!(browser_watch.watch_id, api_watch.watch_id);
    let browser_started = browser_run.started_at_ms;
    let browser_ended = browser_run.ended_at_ms.unwrap();
    let api_started = api_run.started_at_ms;
    let api_ended = api_run.ended_at_ms.unwrap();
    assert!(
        browser_started < api_ended && api_started < browser_ended,
        "independent watches should overlap: browser [{browser_started},{browser_ended}] api [{api_started},{api_ended}]"
    );
    engine
        .stop_test_watch(&browser_watch.watch_id)
        .await
        .unwrap();
    engine.stop_test_watch(&api_watch.watch_id).await.unwrap();
}

#[tokio::test]
async fn a_watch_rerun_waits_for_a_busy_report_path_and_then_runs() {
    let project = project_dir();
    fs::create_dir_all(project.root.join("src")).unwrap();
    fs::write(project.root.join("src/example.txt"), "before\n").unwrap();
    write_config(
        &project,
        &one_command_config("scripts/run.sh", ".engine/test-reports/browser.json"),
    );
    write_report_script(
        &project,
        "scripts/run.sh",
        ".engine/test-reports/browser.json",
        &ctrf_report(&[("one", "passed")]),
        700,
    );
    let engine = open(&project).await;
    let report = discover(&engine).await;
    let watch_request = request_for_root(&report, "ctrf:browser", "watch");
    let (watch_tx, mut watch_rx) = mpsc::unbounded_channel();
    let watch = engine
        .start_test_watch(watch_request, move |event| {
            let _ = watch_tx.send(event);
        })
        .await
        .unwrap();
    let _initial = {
        let mut run = None;
        loop {
            let event = next_watch_event(&mut watch_rx).await;
            match &event.event {
                TestServiceEventKind::Finished { run: finished, .. } => {
                    run = Some(finished.clone())
                }
                TestServiceEventKind::Watch {
                    state: TestWatchState::Watching,
                    ..
                } => break,
                _ => {}
            }
        }
        run.expect("watch initial run")
    };
    let (explicit_tx, mut explicit_rx) = mpsc::unbounded_channel();
    let explicit_info = engine
        .start_test_run(
            request_for_root(&report, "ctrf:browser", "run"),
            move |event| {
                let _ = explicit_tx.send(event);
            },
        )
        .await
        .unwrap();
    // Wait until the explicit run has actually acquired the report path before triggering.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline {
        if let Ok(Some(ev)) =
            tokio::time::timeout(Duration::from_millis(20), explicit_rx.recv()).await
        {
            if matches!(ev.event, TestServiceEventKind::Started { .. }) {
                break;
            }
        } else {
            break;
        }
    }
    tokio::time::sleep(Duration::from_millis(80)).await;
    fs::write(project.root.join("src/example.txt"), "trigger\n").unwrap();
    let explicit_events = collect_finished(&mut explicit_rx).await;
    let TestServiceEventKind::Finished {
        run: explicit_run, ..
    } = finished(&explicit_events)
    else {
        unreachable!()
    };
    assert_eq!(explicit_info.run_id, explicit_run.run_id);
    let mut saw_running = false;
    let mut watch_run = None;
    loop {
        let event = next_watch_event(&mut watch_rx).await;
        match &event.event {
            TestServiceEventKind::Watch {
                state: TestWatchState::Error,
                error,
                ..
            } => panic!("busy report path must defer, not error: {error:?}"),
            TestServiceEventKind::Watch {
                state: TestWatchState::Running,
                trigger: Some(engine::TestWatchTrigger::ProjectChange),
                ..
            } => saw_running = true,
            TestServiceEventKind::Finished { run, .. } => watch_run = Some(run.clone()),
            TestServiceEventKind::Watch {
                state: TestWatchState::Watching,
                ..
            } if watch_run.is_some() => break,
            _ => {}
        }
    }
    assert!(saw_running, "the deferred rerun eventually starts");
    let watch_run = watch_run.expect("deferred rerun finished");
    assert_eq!(watch_run.state, TestRunStatus::Passed);
    assert!(
        watch_run.started_at_ms >= explicit_run.ended_at_ms.unwrap(),
        "the watch rerun must not overlap the explicit run holding its report path"
    );
    engine.stop_test_watch(&watch.watch_id).await.unwrap();
}

#[tokio::test]
async fn shutdown_test_service_stops_an_active_watch() {
    let project = project_dir();
    write_config(
        &project,
        &one_command_config("scripts/run.sh", ".engine/test-reports/browser.json"),
    );
    write_script(
        &project,
        "scripts/run.sh",
        "#!/bin/sh\nsleep 300 &\necho $! > .engine/child.pid\nwait\n",
    );
    let engine = open(&project).await;
    let report = discover(&engine).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    engine
        .start_test_watch(
            request_for_root(&report, "ctrf:browser", "watch"),
            move |event| {
                let _ = tx.send(event);
            },
        )
        .await
        .unwrap();
    let pid_file = project.root.join(".engine/child.pid");
    wait_for_file(&pid_file).await;
    let child: u32 = fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    engine.shutdown_test_service().await.unwrap();
    wait_for_pid_gone(child).await;
    let mut saw_stopping = false;
    let mut saw_stopped = false;
    let deadline = Instant::now() + Duration::from_secs(10);
    while !saw_stopped {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "watch shutdown events missing");
        let event = tokio::time::timeout(remaining, rx.recv())
            .await
            .expect("watch event before deadline")
            .expect("watch channel open");
        match &event.event {
            TestServiceEventKind::Watch {
                state: TestWatchState::Stopping,
                ..
            } => saw_stopping = true,
            TestServiceEventKind::Watch {
                state: TestWatchState::Stopped,
                ..
            } => saw_stopped = true,
            _ => {}
        }
    }
    assert!(saw_stopping, "shutdown emits Stopping before Stopped");
    assert!(engine.recent_test_runs().await.is_err());
}

#[tokio::test]
async fn project_switch_reaps_a_leader_that_exited_leaving_a_surviving_child() {
    let project = project_dir();
    write_config(
        &project,
        &one_command_config("scripts/run.sh", ".engine/test-reports/browser.json"),
    );
    write_script(
        &project,
        "scripts/run.sh",
        "#!/bin/sh\nsleep 300 &\necho $! > .engine/child.pid\nexit 0\n",
    );
    let engine = open(&project).await;
    let report = discover(&engine).await;
    engine
        .start_test_run(request_for_root(&report, "ctrf:browser", "run"), |_| {})
        .await
        .unwrap();
    let pid_file = project.root.join(".engine/child.pid");
    wait_for_file(&pid_file).await;
    let child: u32 = fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let other_root = project._dir.path().join("other");
    fs::create_dir_all(&other_root).unwrap();
    fs::write(other_root.join("README.md"), "other\n").unwrap();
    tokio::time::timeout(Duration::from_secs(10), engine.open_project(&other_root))
        .await
        .expect("project switch must not hang on a surviving descendant")
        .unwrap();
    wait_for_pid_gone(child).await;
    assert!(engine.recent_test_runs().await.unwrap().is_empty());
}
