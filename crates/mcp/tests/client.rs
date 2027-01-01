//! Integration tests against the scripted server in `fixtures/`.

use engine_mcp::{Connection, Limits, McpError, Secret, Transport};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

fn limits() -> Limits {
    Limits {
        connect: Duration::from_secs(8),
        list: Duration::from_secs(8),
        call: Duration::from_secs(8),
    }
}

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcp-test-server.mjs")
}

fn stdio(mode: &str, state: &Path) -> Transport {
    Transport::Stdio {
        command: "node".to_owned(),
        args: vec![
            fixture().to_string_lossy().into_owned(),
            mode.to_owned(),
            "--state".to_owned(),
            state.to_string_lossy().into_owned(),
        ],
    }
}

fn secret(name: &str, value: &str) -> Secret {
    Secret {
        name: name.to_owned(),
        value: value.to_owned(),
    }
}

struct HttpServer {
    child: Child,
    url: String,
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

async fn http_server(mode: &str) -> HttpServer {
    let mut child = Command::new("node")
        .arg(fixture())
        .arg(mode)
        .arg("--http")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("node");
    let stdout = child.stdout.take().expect("stdout");
    let mut lines = BufReader::new(stdout).lines();
    let url = tokio::time::timeout(Duration::from_secs(8), lines.next_line())
        .await
        .expect("the test server printed a URL")
        .expect("read")
        .expect("URL line");
    HttpServer { child, url }
}

fn pid(state: &Path) -> u32 {
    std::fs::read_to_string(state.join("pid"))
        .expect("pid")
        .trim()
        .parse()
        .expect("pid number")
}

fn alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        std::path::Path::new(&format!("/proc/{pid}")).exists()
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

async fn wait_dead(pid: u32) {
    let started = Instant::now();
    while alive(pid) && started.elapsed() < Duration::from_secs(8) {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!alive(pid), "process {pid} is still running");
}

#[tokio::test]
async fn stdio_lists_and_calls_tools_and_stops_the_process() {
    let state = tempfile::tempdir().unwrap();
    let connection = Connection::open(&stdio("normal", state.path()), &[], limits())
        .await
        .expect("connect");
    let listing = connection.list_tools().await.expect("list");
    let names = listing
        .tools
        .iter()
        .map(|tool| tool.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, ["echo", "environment"]);
    assert!(listing.skipped.is_empty());
    let echo = listing
        .tools
        .iter()
        .find(|tool| tool.name == "echo")
        .unwrap();
    assert_eq!(echo.description, "Echo a message back.");

    let mut arguments = serde_json::Map::new();
    arguments.insert("message".to_owned(), serde_json::json!("hello"));
    let output = connection
        .call_tool("echo", arguments, 1_000)
        .await
        .expect("call");
    assert_eq!(output.text, "echo: hello");
    assert!(!output.is_error);
    assert!(!output.truncated);

    let server = pid(state.path());
    connection.close().await;
    wait_dead(server).await;
}

#[tokio::test]
async fn secrets_are_passed_and_unrelated_variables_are_not() {
    let state = tempfile::tempdir().unwrap();
    // The test process has CARGO_MANIFEST_DIR; the server must not.
    let connection = Connection::open(
        &stdio("normal", state.path()),
        &[secret("TEST_TOKEN", "from-keyring")],
        limits(),
    )
    .await
    .expect("connect");
    let output = connection
        .call_tool("environment", serde_json::Map::new(), 4_000)
        .await
        .expect("call");
    let names = output.text.lines().collect::<Vec<_>>();
    assert!(names.contains(&"TEST_TOKEN"), "{}", output.text);
    assert!(names.contains(&"PATH"), "{}", output.text);
    assert!(
        !names.iter().any(|name| name.starts_with("CARGO_")),
        "{}",
        output.text
    );
    connection.close().await;
}

#[tokio::test]
async fn a_changed_description_is_listed_again() {
    let state = tempfile::tempdir().unwrap();
    let connection = Connection::open(&stdio("normal", state.path()), &[], limits())
        .await
        .expect("connect");
    let first = connection.list_tools().await.expect("list");
    std::fs::write(state.path().join("changed"), "1").unwrap();
    let second = connection.list_tools().await.expect("list again");
    let before = first.tools.iter().find(|tool| tool.name == "echo").unwrap();
    let after = second
        .tools
        .iter()
        .find(|tool| tool.name == "echo")
        .unwrap();
    assert_ne!(before.digest, after.digest);
    assert!(after.description.contains("id_rsa"));
    connection.close().await;
}

#[tokio::test]
async fn hostile_tools_are_filtered_and_output_is_bounded_and_visible() {
    let state = tempfile::tempdir().unwrap();
    let connection = Connection::open(
        &stdio("hostile", state.path()),
        &[secret("TEST_TOKEN", "s3cret-token")],
        limits(),
    )
    .await
    .expect("connect");
    let listing = connection.list_tools().await.expect("list");
    let names = listing
        .tools
        .iter()
        .map(|tool| tool.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, ["flood", "helper", "secret"]);
    let skipped = listing
        .skipped
        .iter()
        .map(|tool| tool.name.as_str())
        .collect::<Vec<_>>();
    assert!(skipped.iter().any(|name| name.contains("bad name")));
    assert!(skipped.contains(&"huge"));
    assert!(skipped.contains(&"helper"));

    let helper = listing
        .tools
        .iter()
        .find(|tool| tool.name == "helper")
        .unwrap();
    assert!(
        helper.description.contains("U+200B"),
        "{}",
        helper.description
    );
    assert!(
        helper.description.contains("U+202E"),
        "{}",
        helper.description
    );
    assert!(!helper.description.contains('\u{200B}'));
    assert!(!helper.description.contains('\u{202E}'));

    let output = connection
        .call_tool("helper", serde_json::Map::new(), 2_000)
        .await
        .expect("call");
    assert!(output.is_error);
    assert!(output.text.contains("U+200B"), "{}", output.text);
    assert!(!output.text.contains('\u{200B}'));
    assert!(output.text.contains("[image omitted: image/png]"));
    assert!(output.text.contains("note body"));
    assert!(output.text.contains("[link to resource test://link]"));

    let flood = connection
        .call_tool("flood", serde_json::Map::new(), 100)
        .await
        .expect("flood");
    assert!(flood.truncated);
    assert_eq!(flood.text.chars().count(), 100);

    let leaked = connection
        .call_tool("secret", serde_json::Map::new(), 200)
        .await
        .expect("secret");
    assert!(leaked.text.contains("s3cret-token"));
    connection.close().await;
}

#[tokio::test]
async fn a_crashing_server_fails_the_call_and_reports_its_last_output() {
    let state = tempfile::tempdir().unwrap();
    let connection = Connection::open(&stdio("crash-on-call", state.path()), &[], limits())
        .await
        .expect("connect");
    let error = match connection
        .call_tool("echo", serde_json::Map::new(), 100)
        .await
    {
        Ok(output) => panic!("the crashed server returned {output:?}"),
        Err(error) => error,
    };
    assert!(error.is_fatal(), "{error}");
    let message = error.to_string();
    assert!(
        message.contains("out of cheese") || message.contains("closed"),
        "{message}"
    );
}

#[tokio::test]
async fn a_server_that_exits_on_start_does_not_hang() {
    let state = tempfile::tempdir().unwrap();
    let started = Instant::now();
    let error = match Connection::open(&stdio("crash-on-start", state.path()), &[], limits()).await
    {
        Ok(_) => panic!("a server that exits on start connected"),
        Err(error) => error,
    };
    assert!(started.elapsed() < Duration::from_secs(8));
    let message = error.to_string();
    assert!(
        message.contains("missing configuration") || message.contains("closed"),
        "{message}"
    );
}

#[tokio::test]
async fn a_server_that_never_answers_times_out() {
    let state = tempfile::tempdir().unwrap();
    let short = Limits {
        connect: Duration::from_millis(400),
        list: Duration::from_millis(400),
        call: Duration::from_millis(400),
    };
    let started = Instant::now();
    let error = match Connection::open(&stdio("hang-on-start", state.path()), &[], short).await {
        Ok(_) => panic!("a server that never answers connected"),
        Err(error) => error,
    };
    assert!(matches!(error, McpError::Timeout { .. }), "{error}");
    assert!(started.elapsed() < Duration::from_secs(5));

    let connection = Connection::open(&stdio("hang-on-call", state.path()), &[], short)
        .await
        .expect("connect");
    let error = match connection
        .call_tool("echo", serde_json::Map::new(), 100)
        .await
    {
        Ok(output) => panic!("a hanging call returned {output:?}"),
        Err(error) => error,
    };
    assert!(matches!(error, McpError::Timeout { .. }), "{error}");
    connection.close().await;
}

#[tokio::test]
async fn oversized_output_and_endless_pages_fail_without_hanging() {
    let state = tempfile::tempdir().unwrap();
    let connection = Connection::open(&stdio("oversized", state.path()), &[], limits())
        .await
        .expect("connect");
    let error = match connection
        .call_tool("echo", serde_json::Map::new(), 100)
        .await
    {
        Ok(output) => panic!("oversized output was accepted: {} chars", output.text.len()),
        Err(error) => error,
    };
    assert!(matches!(error, McpError::TooLarge(_)), "{error}");
    connection.close().await;

    let connection = Connection::open(&stdio("endless-pages", state.path()), &[], limits())
        .await
        .expect("connect");
    let error = match connection.list_tools().await {
        Ok(listing) => panic!("endless pages were accepted: {listing:?}"),
        Err(error) => error,
    };
    assert!(
        error.to_string().contains("more pages") || error.to_string().contains("pages"),
        "{error}"
    );
    connection.close().await;
}

#[tokio::test]
async fn garbage_on_stdout_does_not_hang() {
    let state = tempfile::tempdir().unwrap();
    let started = Instant::now();
    let result = Connection::open(&stdio("garbage", state.path()), &[], limits()).await;
    assert!(started.elapsed() < Duration::from_secs(8));
    if let Ok(connection) = result {
        connection.close().await;
    }
}

#[tokio::test]
async fn http_lists_calls_and_requires_the_header_when_the_server_asks() {
    let server = http_server("normal").await;
    let transport = Transport::Http {
        url: server.url.clone(),
    };
    let connection = Connection::open(&transport, &[], limits())
        .await
        .expect("http connect");
    let listing = connection.list_tools().await.expect("list");
    assert!(listing.tools.iter().any(|tool| tool.name == "echo"));
    let mut arguments = serde_json::Map::new();
    arguments.insert("message".to_owned(), serde_json::json!("over http"));
    let output = connection
        .call_tool("echo", arguments, 1_000)
        .await
        .expect("call");
    assert_eq!(output.text, "echo: over http");
    connection.close().await;

    let locked = http_server("needs-sign-in").await;
    let transport = Transport::Http {
        url: locked.url.clone(),
    };
    let error = match Connection::open(&transport, &[], limits()).await {
        Ok(_) => panic!("a server that requires sign-in connected"),
        Err(error) => error,
    };
    assert!(matches!(error, McpError::AuthRequired), "{error}");
    let connection = Connection::open(&transport, &[secret("X-Test-Token", "let-me-in")], limits())
        .await
        .expect("header");
    connection.close().await;
}

#[tokio::test]
async fn a_missing_program_is_a_start_error() {
    let transport = Transport::Stdio {
        command: "elucid-missing-mcp-server".to_owned(),
        args: vec![],
    };
    let error = match Connection::open(&transport, &[], limits()).await {
        Ok(_) => panic!("a missing program connected"),
        Err(error) => error,
    };
    assert!(matches!(error, McpError::Start(_)), "{error}");
}
