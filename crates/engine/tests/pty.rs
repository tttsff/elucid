#![cfg(unix)]

use engine::{Engine, EngineError, TerminalEvent, TerminalOpenRequest};
use nix::sys::signal::{Signal, kill as nix_kill};
use nix::unistd::Pid as NixPid;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tempfile::tempdir;

async fn setup() -> (tempfile::TempDir, Engine, PathBuf) {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("README.md"), "Demo\n").unwrap();
    let engine = Engine::new(&dir.path().join("data")).unwrap();
    engine.open_project(&root).await.unwrap();
    (dir, engine, root.canonicalize().unwrap())
}

fn open_request() -> TerminalOpenRequest {
    TerminalOpenRequest {
        cols: Some(80),
        rows: Some(24),
        shell: Some("/bin/sh".into()),
        cwd: None,
        shell_integration: false,
    }
}

#[tokio::test]
async fn terminal_reads_input_resizes_and_reports_exit_on_close() {
    let (_dir, engine, root) = setup().await;
    let (sender, receiver) = mpsc::channel();
    let info = engine
        .open_terminal(open_request(), move |event| {
            let _ = sender.send(event);
        })
        .await
        .unwrap();
    assert!(!info.id.is_empty());
    assert_eq!(info.shell, "/bin/sh");
    assert_eq!(PathBuf::from(&info.cwd), root);

    engine
        .write_terminal(&info.id, "printf 'ENGINE_PTY_READY\\n'\n")
        .await
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut output = String::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            remaining > Duration::ZERO,
            "terminal output timed out: {output:?}"
        );
        match receiver.recv_timeout(remaining).unwrap() {
            TerminalEvent::Output { data } => {
                output.push_str(&data);
                if output.contains("ENGINE_PTY_READY") {
                    break;
                }
            }
            TerminalEvent::Exit { code, signal } => {
                panic!("terminal exited before the marker: code={code:?} signal={signal:?}")
            }
        }
    }

    engine.resize_terminal(&info.id, 100, 30).await.unwrap();
    engine.close_terminal(&info.id).await.unwrap();
    assert!(matches!(
        engine.write_terminal(&info.id, "echo after-close\n").await,
        Err(EngineError::TerminalNotFound(_))
    ));

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            remaining > Duration::ZERO,
            "terminal exit event was not delivered"
        );
        if let TerminalEvent::Exit { .. } = receiver.recv_timeout(remaining).unwrap() {
            break;
        }
    }
}

fn process_exists(pid: u32) -> bool {
    let Ok(raw) = i32::try_from(pid) else {
        return false;
    };
    nix_kill(NixPid::from_raw(raw), None::<Signal>).is_ok()
}

fn background_pid(output: &str) -> Option<u32> {
    for (index, _) in output.match_indices("ENGINE_BG=") {
        let rest = &output[index + "ENGINE_BG=".len()..];
        let digits: String = rest
            .chars()
            .take_while(|character| character.is_ascii_digit())
            .collect();
        if let Ok(pid) = digits.parse() {
            return Some(pid);
        }
    }
    None
}

#[tokio::test]
async fn a_natural_shell_exit_removes_the_terminal_entry() {
    let (_dir, engine, _root) = setup().await;
    let (sender, receiver) = mpsc::channel();
    let info = engine
        .open_terminal(open_request(), move |event| {
            let _ = sender.send(event);
        })
        .await
        .unwrap();
    engine.write_terminal(&info.id, "exit\n").await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            remaining > Duration::ZERO,
            "terminal exit event was not delivered"
        );
        if let TerminalEvent::Exit { .. } = receiver.recv_timeout(remaining).unwrap() {
            break;
        }
    }
    assert!(matches!(
        engine.write_terminal(&info.id, "echo after-exit\n").await,
        Err(EngineError::TerminalNotFound(_))
    ));
    assert!(matches!(
        engine.close_terminal(&info.id).await,
        Err(EngineError::TerminalNotFound(_))
    ));
}

#[tokio::test]
async fn a_shell_exit_cleans_background_jobs_even_when_they_hold_the_pty() {
    let (_dir, engine, _root) = setup().await;
    let (sender, receiver) = mpsc::channel();
    let info = engine
        .open_terminal(open_request(), move |event| {
            let _ = sender.send(event);
        })
        .await
        .unwrap();
    engine
        .write_terminal(
            &info.id,
            "exec /bin/sh -c 'sleep 60 & echo ENGINE_BG=$!; exit'\n",
        )
        .await
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut output = String::new();
    let mut exited = false;
    let mut pid = None;
    while !(exited && pid.is_some()) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            remaining > Duration::ZERO,
            "shell exit was not completed: {output:?}"
        );
        match receiver.recv_timeout(remaining).unwrap() {
            TerminalEvent::Output { data } => {
                output.push_str(&data);
                if pid.is_none() {
                    pid = background_pid(&output);
                }
            }
            TerminalEvent::Exit { .. } => exited = true,
        }
    }
    engine.close_terminal(&info.id).await.unwrap_err();
    let pid = pid.unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while process_exists(pid) {
        assert!(
            Instant::now() < deadline,
            "background process {pid} survived a natural shell exit"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[tokio::test]
async fn closing_a_terminal_stops_background_jobs_in_its_session() {
    let (_dir, engine, _root) = setup().await;
    let (sender, receiver) = mpsc::channel();
    let info = engine
        .open_terminal(open_request(), move |event| {
            let _ = sender.send(event);
        })
        .await
        .unwrap();
    engine
        .write_terminal(&info.id, "sleep 60 & echo ENGINE_BG=$!\n")
        .await
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut output = String::new();
    let pid = loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            remaining > Duration::ZERO,
            "background job PID was not printed: {output:?}"
        );
        match receiver.recv_timeout(remaining).unwrap() {
            TerminalEvent::Output { data } => {
                output.push_str(&data);
                if let Some(pid) = background_pid(&output) {
                    break pid;
                }
            }
            TerminalEvent::Exit { code, signal } => {
                panic!("shell exited before the background job was printed: {code:?} {signal:?}")
            }
        }
    };
    assert!(process_exists(pid));
    engine.close_terminal(&info.id).await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while process_exists(pid) {
        assert!(
            Instant::now() < deadline,
            "background terminal process {pid} survived closing the terminal"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[tokio::test]
async fn terminal_operations_require_a_project_and_a_live_terminal() {
    let dir = tempdir().unwrap();
    let engine = Engine::new(&dir.path().join("data")).unwrap();
    assert!(matches!(
        engine
            .open_terminal(
                TerminalOpenRequest {
                    cols: None,
                    rows: None,
                    shell: None,
                    cwd: None,
                    shell_integration: false,
                },
                |_| {},
            )
            .await,
        Err(EngineError::ProjectNotOpen)
    ));

    let root = dir.path().join("project");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("README.md"), "Demo\n").unwrap();
    engine.open_project(&root).await.unwrap();
    assert!(matches!(
        engine.write_terminal("missing", "echo no\n").await,
        Err(EngineError::TerminalNotFound(_))
    ));
    assert!(matches!(
        engine.resize_terminal("missing", 80, 24).await,
        Err(EngineError::TerminalNotFound(_))
    ));
    assert!(matches!(
        engine.close_terminal("missing").await,
        Err(EngineError::TerminalNotFound(_))
    ));
}

#[tokio::test]
async fn switching_projects_closes_open_terminals() {
    let dir = tempdir().unwrap();
    let root_a = dir.path().join("project-a");
    let root_b = dir.path().join("project-b");
    fs::create_dir_all(&root_a).unwrap();
    fs::create_dir_all(&root_b).unwrap();
    fs::write(root_a.join("README.md"), "Demo A\n").unwrap();
    fs::write(root_b.join("README.md"), "Demo B\n").unwrap();
    let engine = Engine::new(&dir.path().join("data")).unwrap();
    engine.open_project(&root_a).await.unwrap();
    let info = engine.open_terminal(open_request(), |_| {}).await.unwrap();

    engine.open_project(&root_b).await.unwrap();
    assert!(matches!(
        engine.write_terminal(&info.id, "echo after-switch\n").await,
        Err(EngineError::TerminalNotFound(_))
    ));
}

#[test]
fn terminal_events_serialize_with_a_type_tag() {
    let output = serde_json::to_value(TerminalEvent::Output {
        data: "hello".into(),
    })
    .unwrap();
    assert_eq!(output["type"], "output");
    assert_eq!(output["data"], "hello");

    let exit = serde_json::to_value(TerminalEvent::Exit {
        code: Some(2),
        signal: None,
    })
    .unwrap();
    assert_eq!(exit["type"], "exit");
    assert_eq!(exit["code"], 2);
}
