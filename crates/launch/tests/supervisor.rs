mod support;

use engine_domain::SessionId;
use engine_launch::{
    LaunchError, NodeState, PortSpec, PreviewSpec, ReadinessCheck, RunCommand, SupervisedSession,
};
use std::collections::BTreeMap;
use std::fs;
use std::net::TcpListener;
use std::time::Duration;
use support::{http_node, log_readiness, node, plan, session_files, wait_until};
use tempfile::tempdir;

fn start_env() -> BTreeMap<String, String> {
    BTreeMap::from([("ENGINE_TEST_MARKER".to_owned(), "1".to_owned())])
}

#[test]
fn starts_dependencies_in_order_waits_for_readiness_and_injects_allocated_ports() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    let data = dir.path().join("data");
    let mut frontend = http_node("frontend", 0);
    frontend.depends_on = vec!["backend".to_owned()];
    let backend = http_node("backend", 0);
    let mut plan = plan(
        vec![frontend, backend],
        Vec::new(),
        Some(PreviewSpec {
            node_id: "frontend".to_owned(),
            port: "http".to_owned(),
            path: "/".to_owned(),
        }),
    );
    plan.title = "two web nodes".to_owned();
    let session_id = SessionId::generate();
    let mut session =
        SupervisedSession::start(&plan, &project, &session_id, &data, start_env()).unwrap();
    let snapshots = session.snapshots();
    assert_eq!(snapshots.len(), 2);
    assert!(snapshots.iter().all(|node| node.state == NodeState::Ready));
    let backend = snapshots.iter().find(|node| node.id == "backend").unwrap();
    assert_ne!(backend.ports.get("http"), Some(&0));
    assert!(backend.pid.is_some());
    assert_eq!(backend.pid, backend.pgid);
    let preview = session.preview_target().unwrap();
    let frontend = snapshots.iter().find(|node| node.id == "frontend").unwrap();
    assert_eq!(Some(preview.0), frontend.ports.get("http").copied());
    assert_eq!(preview.1, "/");
    let port = backend.ports["http"];
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());
    assert!(
        session
            .logs("backend")
            .iter()
            .any(|line| line.contains("ready"))
    );
    session.stop(Duration::from_secs(2)).unwrap();
    assert_eq!(session_files(&data), 0);
}

#[test]
fn tcp_readiness_waits_for_a_listening_node() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    let data = dir.path().join("data");
    let mut app = http_node("tcp", 0);
    app.readiness = vec![ReadinessCheck::Tcp {
        port: "http".to_owned(),
        timeout_ms: 8_000,
    }];
    let plan = plan(vec![app], Vec::new(), None);
    let mut session =
        SupervisedSession::start(&plan, &project, &SessionId::generate(), &data, start_env())
            .unwrap();
    assert_eq!(session.snapshots()[0].state, NodeState::Ready);
    session.stop(Duration::from_secs(2)).unwrap();
}

#[test]
fn preferred_port_conflict_chooses_alternative_and_one_process_group_per_node() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    let data = dir.path().join("data");
    let occupied = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let preferred = occupied.local_addr().unwrap().port();
    let mut app = log_readiness(
        node(
            "app",
            "sh",
            &["-c", "echo PORT=$PORT; echo ready; sleep 60"],
        ),
        "ready",
    );
    app.ports = vec![PortSpec {
        name: "http".to_owned(),
        preferred,
        env: "PORT".to_owned(),
    }];
    let plan = plan(vec![app], Vec::new(), None);
    let mut session =
        SupervisedSession::start(&plan, &project, &SessionId::generate(), &data, start_env())
            .unwrap();
    let snapshot = &session.snapshots()[0];
    let chosen = snapshot.ports["http"];
    assert_ne!(chosen, preferred);
    assert!(
        session
            .logs("app")
            .iter()
            .any(|line| line.contains(&format!("PORT={chosen}")))
    );
    assert_eq!(snapshot.pid, snapshot.pgid);
    assert!(snapshot.pid.is_some());
    drop(occupied);
    session.stop(Duration::from_secs(2)).unwrap();
}

#[test]
fn prep_failure_aborts_start_and_nothing_remains_running() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    let data = dir.path().join("data");
    let prep = engine_launch::PrepStep {
        label: "failing prep".to_owned(),
        command: RunCommand {
            program: "sh".to_owned(),
            args: vec!["-c".to_owned(), "echo prep-failure >&2; exit 3".to_owned()],
        },
        cwd: ".".to_owned(),
        env: BTreeMap::new(),
    };
    let plan = plan(vec![http_node("app", 0)], vec![prep], None);
    let error =
        SupervisedSession::start(&plan, &project, &SessionId::generate(), &data, start_env())
            .unwrap_err();
    match error {
        LaunchError::PrepFailed { tail, .. } => {
            assert!(tail.iter().any(|line| line.contains("prep-failure")))
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(session_files(&data), 0);
}

#[test]
fn readiness_timeout_surfaces_log_tail_and_does_not_start_dependents() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    let data = dir.path().join("data");
    let mut slow = log_readiness(
        node("slow", "sh", &["-c", "echo slow-starting; sleep 60"]),
        "never",
    );
    slow.readiness = vec![ReadinessCheck::Http {
        port: "http".to_owned(),
        path: "/".to_owned(),
        want_status: Some(200),
        timeout_ms: 250,
    }];
    slow.ports = vec![PortSpec {
        name: "http".to_owned(),
        preferred: 0,
        env: "PORT".to_owned(),
    }];
    let mut dependent = node(
        "dependent",
        "sh",
        &["-c", "echo dependent-started; sleep 60"],
    );
    dependent.depends_on = vec!["slow".to_owned()];
    let plan = plan(vec![slow, dependent], Vec::new(), None);
    let error =
        SupervisedSession::start(&plan, &project, &SessionId::generate(), &data, start_env())
            .unwrap_err();
    match error {
        LaunchError::Readiness { tail, .. } => {
            assert!(tail.iter().any(|line| line.contains("slow-starting")))
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(session_files(&data), 0);
}

#[test]
fn crashed_node_is_reported_stops_dependents_and_can_restart_alone() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    let data = dir.path().join("data");
    let app = log_readiness(
        node("app", "sh", &["-c", "echo ready; sleep 0.4; exit 7"]),
        "ready",
    );
    let mut dep = log_readiness(
        node("dep", "sh", &["-c", "echo dep-ready; sleep 60"]),
        "dep-ready",
    );
    dep.depends_on = vec!["app".to_owned()];
    let plan = plan(vec![app, dep], Vec::new(), None);
    let mut session =
        SupervisedSession::start(&plan, &project, &SessionId::generate(), &data, start_env())
            .unwrap();
    wait_until(
        || {
            session
                .refresh()
                .iter()
                .any(|node| node.id == "app" && node.state == NodeState::Crashed)
        },
        Duration::from_secs(5),
        "app did not crash",
    );
    let snapshots = session.refresh();
    let app = snapshots.iter().find(|node| node.id == "app").unwrap();
    assert_eq!(app.state, NodeState::Crashed);
    assert_eq!(app.exit_code, Some(7));
    let dep = snapshots.iter().find(|node| node.id == "dep").unwrap();
    assert_ne!(dep.state, NodeState::Ready);
    assert!(dep.pgid.is_none() || !process_exists(dep.pgid.unwrap()));
    session.restart_node("app").unwrap();
    let snapshots = session.snapshots();
    assert_eq!(
        snapshots
            .iter()
            .find(|node| node.id == "app")
            .unwrap()
            .state,
        NodeState::Ready
    );
    session.stop(Duration::from_secs(2)).unwrap();
}

#[test]
fn restart_node_restarts_exactly_one_node_without_duplicating_others() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    let data = dir.path().join("data");
    let counter = project.join("launches.txt");
    let app = log_readiness(
        node(
            "app",
            "sh",
            &[
                "-c",
                &format!("echo launch >> {}; echo ready; sleep 60", counter.display()),
            ],
        ),
        "ready",
    );
    let other = log_readiness(
        node("other", "sh", &["-c", "echo ready; sleep 60"]),
        "ready",
    );
    let plan = plan(vec![app, other], Vec::new(), None);
    let mut session =
        SupervisedSession::start(&plan, &project, &SessionId::generate(), &data, start_env())
            .unwrap();
    let before = session.snapshots();
    let other_pid = before.iter().find(|node| node.id == "other").unwrap().pid;
    let app_pid = before.iter().find(|node| node.id == "app").unwrap().pid;
    wait_until(
        || {
            fs::read_to_string(&counter)
                .map(|text| text.lines().count() == 1)
                .unwrap_or(false)
        },
        Duration::from_secs(2),
        "first launch not recorded",
    );
    session.restart_node("app").unwrap();
    let after = session.snapshots();
    assert_ne!(
        after.iter().find(|node| node.id == "app").unwrap().pid,
        app_pid
    );
    assert_eq!(
        after.iter().find(|node| node.id == "other").unwrap().pid,
        other_pid
    );
    assert_eq!(fs::read_to_string(&counter).unwrap().lines().count(), 2);
    session.stop(Duration::from_secs(2)).unwrap();
}

#[test]
fn logs_are_bounded_and_stop_order_is_reverse_dependency() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    let data = dir.path().join("data");
    let order = project.join("stop-order.txt");
    let app = log_readiness(
        node(
            "app",
            "sh",
            &[
                "-c",
                &format!(
                    "i=0; while [ $i -lt 250 ]; do echo line-$i; i=$((i+1)); done; trap 'echo app >> {}; exit 0' TERM; echo ready; sleep 60",
                    order.display()
                ),
            ],
        ),
        "ready",
    );
    let mut dep = log_readiness(
        node(
            "dep",
            "sh",
            &[
                "-c",
                &format!(
                    "trap 'echo dep >> {}; exit 0' TERM; echo ready; sleep 60",
                    order.display()
                ),
            ],
        ),
        "ready",
    );
    dep.depends_on = vec!["app".to_owned()];
    let plan = plan(vec![app, dep], Vec::new(), None);
    let mut session =
        SupervisedSession::start(&plan, &project, &SessionId::generate(), &data, start_env())
            .unwrap();
    assert!(session.logs("app").len() <= 200);
    session.stop(Duration::from_secs(2)).unwrap();
    let order = fs::read_to_string(&order).unwrap_or_default();
    let dep_pos = order.find("dep");
    let app_pos = order.find("app");
    assert!(
        dep_pos.is_some() && app_pos.is_some(),
        "missing stop order: {order:?}"
    );
    assert!(
        dep_pos.unwrap() < app_pos.unwrap(),
        "dependents must stop first: {order:?}"
    );
}

#[test]
fn wrong_identity_records_are_skipped_by_cleanup() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    let data = dir.path().join("data");
    let app = log_readiness(node("app", "sh", &["-c", "echo ready; sleep 60"]), "ready");
    let plan = plan(vec![app], Vec::new(), None);
    let mut session =
        SupervisedSession::start(&plan, &project, &SessionId::generate(), &data, start_env())
            .unwrap();
    let snapshot = &session.snapshots()[0];
    let pid = snapshot.pid.unwrap();
    let session_dir = data.join("sessions");
    let record = fs::read_dir(&session_dir)
        .unwrap()
        .filter_map(Result::ok)
        .find(|entry| entry.path().is_file())
        .unwrap();
    let path = record.path();
    let mut value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    value["processStartTime"] = serde_json::json!(1);
    fs::write(&path, serde_json::to_string(&value).unwrap()).unwrap();
    let report = engine_launch::cleanup_stale_sessions(&data);
    assert_eq!(
        report.removed.len(),
        0,
        "wrong start time must not be cleaned: {report:?}"
    );
    assert!(process_exists(pid), "process must still be alive");
    session.stop(Duration::from_secs(2)).unwrap();
}

fn process_exists(pid: u32) -> bool {
    let Ok(raw) = i32::try_from(pid) else {
        return false;
    };
    nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(raw),
        None::<nix::sys::signal::Signal>,
    )
    .is_ok()
}

#[test]
fn preferred_port_reservations_are_exclusive_until_a_session_stops() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    let data = dir.path().join("data");
    for _ in 0..10 {
        // The probed port can be taken by another process on a busy machine between
        // dropping the probe listener and starting the session, so retry with a new one.
        let placeholder = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let preferred = placeholder.local_addr().unwrap().port();
        drop(placeholder);
        let make_plan = || {
            let app = log_readiness(node("app", "sh", &["-c", "echo ready; sleep 60"]), "ready");
            let mut app = app;
            app.ports = vec![PortSpec {
                name: "http".to_owned(),
                preferred,
                env: "PORT".to_owned(),
            }];
            plan(vec![app], Vec::new(), None)
        };

        let mut first = SupervisedSession::start(
            &make_plan(),
            &project,
            &SessionId::generate(),
            &data,
            start_env(),
        )
        .unwrap();
        let first_port = first.snapshots()[0].ports["http"];
        if first_port != preferred {
            first.stop(Duration::from_secs(2)).unwrap();
            continue;
        }

        // The first node never binds its port. Without a cross-process lock, the
        // second session would probe the same free port and also select it.
        let mut second = SupervisedSession::start(
            &make_plan(),
            &project,
            &SessionId::generate(),
            &data,
            start_env(),
        )
        .unwrap();
        let second_snapshot = &second.snapshots()[0];
        assert_ne!(second_snapshot.ports["http"], preferred);
        assert_ne!(second_snapshot.ports["http"], first_port);

        first.stop(Duration::from_secs(2)).unwrap();
        let mut third = SupervisedSession::start(
            &make_plan(),
            &project,
            &SessionId::generate(),
            &data,
            start_env(),
        )
        .unwrap();
        if third.snapshots()[0].ports["http"] != preferred {
            third.stop(Duration::from_secs(2)).unwrap();
            second.stop(Duration::from_secs(2)).unwrap();
            continue;
        }
        third.stop(Duration::from_secs(2)).unwrap();
        second.stop(Duration::from_secs(2)).unwrap();
        return;
    }
    panic!("no free preferred port could be reserved in 10 attempts");
}

#[test]
fn external_port_theft_retries_the_node_on_a_fresh_port() {
    const SERVER: &str = r#"
const fs = require('node:fs');
const port = Number(process.env.PORT);
fs.writeFileSync(process.env.MARKER, String(port));
setTimeout(() => {
  const http = require('node:http');
  const server = http.createServer((request, response) => {
    response.writeHead(200);
    response.end('ok');
  });
  server.listen(port, '127.0.0.1', () => console.log('ready ' + port));
}, 400);
"#;
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("server.js"), SERVER).unwrap();
    let marker = project.join("port-marker.txt");
    let data = dir.path().join("data");
    let mut app = log_readiness(node("app", "node", &["server.js"]), "ready");
    app.env
        .insert("MARKER".to_owned(), marker.to_string_lossy().into_owned());
    app.ports = vec![PortSpec {
        name: "http".to_owned(),
        preferred: 0,
        env: "PORT".to_owned(),
    }];
    let plan = plan(
        vec![app],
        Vec::new(),
        Some(PreviewSpec {
            node_id: "app".to_owned(),
            port: "http".to_owned(),
            path: "/".to_owned(),
        }),
    );
    let (sender, receiver) = std::sync::mpsc::channel();
    let marker_for_thread = marker.clone();
    let thief = std::thread::spawn(move || {
        wait_until(
            || {
                fs::read_to_string(&marker_for_thread)
                    .map(|text| !text.trim().is_empty())
                    .unwrap_or(false)
            },
            Duration::from_secs(3),
            "node did not announce its port",
        );
        let port: u16 = fs::read_to_string(&marker_for_thread)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
        sender.send((port, listener)).unwrap();
    });

    let mut session =
        SupervisedSession::start(&plan, &project, &SessionId::generate(), &data, start_env())
            .unwrap();
    let (stolen, _listener) = receiver.recv().unwrap();
    thief.join().unwrap();
    let snapshot = &session.snapshots()[0];
    assert_eq!(snapshot.state, NodeState::Ready);
    assert_ne!(snapshot.ports["http"], stolen);
    assert_eq!(
        fs::read_to_string(&marker).unwrap().trim(),
        snapshot.ports["http"].to_string()
    );
    assert!(
        session
            .logs("app")
            .iter()
            .any(|line| line.contains(&format!("ready {}", snapshot.ports["http"])))
    );
    let preview = session.preview_target().unwrap();
    assert_eq!(preview.0, snapshot.ports["http"]);
    assert_eq!(preview.1, "/");
    session.stop(Duration::from_secs(2)).unwrap();
}

#[test]
fn targeted_cleanup_leaves_other_sessions_running() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    let data = dir.path().join("data");
    let session_plan = plan(
        vec![log_readiness(
            node("app", "sh", &["-c", "echo ready; sleep 60"]),
            "ready",
        )],
        Vec::new(),
        None,
    );
    let first_id = SessionId::generate();
    let second_id = SessionId::generate();
    let mut first =
        SupervisedSession::start(&session_plan, &project, &first_id, &data, start_env()).unwrap();
    let mut second =
        SupervisedSession::start(&session_plan, &project, &second_id, &data, start_env()).unwrap();
    let first_pid = first.snapshots()[0].pid.unwrap();
    let second_pid = second.snapshots()[0].pid.unwrap();

    let report = engine_launch::cleanup_stale_session(&data, &first_id);
    assert_eq!(report.removed, vec![first_id.clone()], "{report:?}");
    assert!(!process_exists(first_pid));
    assert!(
        process_exists(second_pid),
        "an unrelated session-owned process must survive targeted cleanup"
    );

    let all = engine_launch::cleanup_stale_sessions(&data);
    assert!(all.removed.contains(&second_id), "{all:?}");
    assert!(!process_exists(second_pid));
    let _ = first.stop(Duration::from_secs(2));
    let _ = second.stop(Duration::from_secs(2));
}

#[test]
fn cleanup_verifies_a_process_that_changed_its_working_directory() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(project.join("subdir")).unwrap();
    let data = dir.path().join("data");
    let app = log_readiness(
        node("app", "sh", &["-c", "cd subdir; echo ready; sleep 60"]),
        "ready",
    );
    let plan = plan(vec![app], Vec::new(), None);
    let session_id = SessionId::generate();
    let mut session =
        SupervisedSession::start(&plan, &project, &session_id, &data, start_env()).unwrap();
    let pid = session.snapshots()[0].pid.unwrap();
    // The leader has changed directory since its session record was written.
    let report = engine_launch::cleanup_stale_sessions(&data);
    assert_eq!(
        report.removed,
        vec![session_id],
        "cleanup report: {report:?}"
    );
    assert!(
        !process_exists(pid),
        "session-owned process must be terminated"
    );
    let _ = session.stop(Duration::from_secs(2));
}

#[test]
fn missing_command_reports_the_node_and_program_without_orphans() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    let data = dir.path().join("data");
    let app = node("app", "engine-provider-does-not-exist", &["--serve"]);
    let plan = plan(vec![app], Vec::new(), None);
    let error =
        SupervisedSession::start(&plan, &project, &SessionId::generate(), &data, start_env())
            .expect_err("a missing executable must fail to start");
    let message = error.to_string();
    assert!(
        message.contains("app"),
        "error should name the node: {message}"
    );
    assert!(
        message.contains("engine-provider-does-not-exist"),
        "error should name the program: {message}"
    );
    assert_eq!(
        session_files(&data),
        0,
        "no record may remain for a failed spawn"
    );
}

#[test]
fn readiness_error_includes_the_bounded_log_tail() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    let data = dir.path().join("data");
    let mut app = node("app", "sh", &["-c", "echo marker-never-ready; sleep 60"]);
    app.readiness = vec![ReadinessCheck::Log {
        pattern: "never-printed".to_owned(),
        timeout_ms: 120,
    }];
    let plan = plan(vec![app], Vec::new(), None);
    let error =
        SupervisedSession::start(&plan, &project, &SessionId::generate(), &data, start_env())
            .expect_err("readiness must time out");
    let message = error.to_string();
    assert!(
        message.contains("log tail"),
        "tail heading missing: {message}"
    );
    assert!(
        message.contains("marker-never-ready"),
        "readiness error must carry the captured log marker: {message}"
    );
}
