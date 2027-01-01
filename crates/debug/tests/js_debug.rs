//! Sessions against the real js-debug adapter. Skipped when the adapter is
//! not installed, unless ENGINE_REQUIRE_ADAPTER_TESTS=1.

use engine_debug::{
    DebugBreakpoint, DebugSession, DebugStatus, DebugStep, SessionOptions, file_target,
    find_adapter, find_node,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn adapter() -> Option<PathBuf> {
    let data = std::env::temp_dir().join("elucid-debug-test-data");
    match find_adapter(&data) {
        Ok(path) => Some(path),
        Err(error) => {
            if std::env::var("ENGINE_REQUIRE_ADAPTER_TESTS").as_deref() == Ok("1") {
                panic!("js-debug is required: {error}");
            }
            eprintln!("skipping js-debug test: {error}");
            None
        }
    }
}

fn write_program(dir: &Path, name: &str, source: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, source).unwrap();
    path
}

fn wait_for(session: &DebugSession, status: DebugStatus) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if session.snapshot().status == status {
            return;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    panic!("session did not reach {status:?}: {:?}", session.snapshot());
}

fn start(dir: &Path, file: &str, line: u32) -> Arc<DebugSession> {
    let adapter = adapter().expect("adapter");
    let node = find_node().expect("node");
    let target = file_target(dir, file, &node).expect("target");
    let path = dir.join(file).canonicalize().unwrap();
    let output = Arc::new(Mutex::new(String::new()));
    let captured = Arc::clone(&output);
    let session = DebugSession::start(
        SessionOptions {
            data_dir: dir.join("data"),
            adapter,
            node,
            target,
            breakpoints: vec![DebugBreakpoint {
                path: path.display().to_string(),
                line,
            }],
            stop_on_entry: false,
        },
        move |event| {
            if let engine_debug::DebugEvent::Output { output } = event {
                captured.lock().unwrap().push_str(&output.text);
            }
        },
    )
    .expect("session starts");
    let _ = output;
    session
}

#[test]
fn a_typescript_breakpoint_shows_the_stack_and_locals_then_steps() {
    if adapter().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("data")).unwrap();
    write_program(
        dir.path(),
        "app.ts",
        "type Item = { name: string; price: number }\n\
         function total(items: Item[]): number {\n\
         \x20 let sum = 0\n\
         \x20 for (const item of items) {\n\
         \x20   sum += item.price\n\
         \x20 }\n\
         \x20 return sum\n\
         }\n\
         const result = total([{ name: 'a', price: 2 }, { name: 'b', price: 3 }])\n\
         console.log('total', result)\n\
         setInterval(() => {}, 1000)\n",
    );
    let session = start(dir.path(), "app.ts", 5);
    wait_for(&session, DebugStatus::Stopped);
    let stop = session.snapshot().stop.expect("stopped");
    let frames = session.stack_trace(&stop.thread_id).expect("stack");
    assert!(
        frames
            .iter()
            .any(|frame| frame.name.contains("total") && frame.line == 5),
        "{frames:?}"
    );
    let scopes = session.scopes(&frames[0].id).expect("scopes");
    let locals = scopes
        .iter()
        .find(|scope| scope.name.to_lowercase().contains("local") || scope.name.contains("Block"))
        .unwrap_or(&scopes[0]);
    let variables = session.variables(&locals.reference).expect("variables");
    assert!(
        variables
            .iter()
            .any(|variable| variable.name == "sum" || variable.name == "item"),
        "{variables:?}"
    );
    // The snapshot is what gets broadcast. It must not carry variable values.
    let encoded = serde_json::to_string(&session.snapshot()).unwrap();
    assert!(!encoded.contains("price"), "{encoded}");

    session.step(DebugStep::Over).expect("step");
    wait_for(&session, DebugStatus::Stopped);
    session.continue_().expect("continue");
    // The second item hits the same breakpoint.
    wait_for(&session, DebugStatus::Stopped);
    session.stop().expect("stop");
    assert_eq!(session.snapshot().status, DebugStatus::Ended);
    assert_no_leftovers(dir.path());
}

#[test]
fn stopping_leaves_no_debuggee_and_only_loopback_listeners() {
    if adapter().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("data")).unwrap();
    let marker = dir.path().join("alive.txt");
    write_program(
        dir.path(),
        "server.js",
        &format!(
            "const fs = require('fs')\n\
             fs.writeFileSync({marker:?}, 'up')\n\
             setInterval(() => {{}}, 1000)\n",
            marker = marker.display().to_string()
        ),
    );
    let before = listening_ports();
    let session = start(dir.path(), "server.js", 2);
    wait_for(&session, DebugStatus::Stopped);
    let opened: Vec<String> = listening_ports()
        .into_iter()
        .filter(|address| !before.contains(address))
        .collect();
    assert!(
        opened.iter().all(|address| loopback(address)),
        "a listener opened by the debug session is not on loopback: {opened:?}"
    );
    session.stop().expect("stop");
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !process_running("server.js"),
        "the debugged program is still running"
    );
}

fn assert_no_leftovers(dir: &Path) {
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        !process_running("app.ts"),
        "the debugged program is still running"
    );
    let _ = dir;
}

fn process_running(needle: &str) -> bool {
    let output = std::process::Command::new("ps")
        .args(["-eo", "args"])
        .output()
        .expect("ps");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .any(|line| line.contains(needle) && !line.contains("ps -eo"))
}

/// Listening addresses, from /proc on Linux. Other platforms return nothing;
/// the adapter is always started with an explicit loopback host.
fn listening_ports() -> Vec<String> {
    let mut found = Vec::new();
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let Ok(text) = std::fs::read_to_string(table) else {
            continue;
        };
        for line in text.lines().skip(1) {
            let columns: Vec<&str> = line.split_whitespace().collect();
            if columns.len() < 4 || columns[3] != "0A" {
                continue;
            }
            found.push(columns[1].to_owned());
        }
    }
    found
}

fn loopback(address: &str) -> bool {
    let host = address.split(':').next().unwrap_or("");
    // /proc stores the address as little-endian hex. 127.0.0.0/8 ends in 7F.
    host.ends_with("7F") || host == "00000000000000000000000001000000"
}
