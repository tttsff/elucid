#![cfg(unix)]

//! Safe shell integration for the interactive terminal: bash, zsh and fish
//! helpers are app-managed data-dir assets that emit OSC 7/133 while
//! preserving the user's own prompt hooks. Unsupported shells and disabled
//! integration fall back to a plain shell.
//!
//! The workspace forbids `unsafe`, and edition-2024 makes `set_var` unsafe,
//! so each test re-executes the test binary as a child process with an
//! isolated `HOME` (the parent keeps the temp home alive while waiting).

use engine::{Engine, TerminalEvent, TerminalInfo, TerminalOpenRequest};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tempfile::tempdir;

const OSC: char = '\u{1b}';
const ST: char = '\u{7}';

/// Set in the re-executed child so it runs the real body instead of
/// spawning itself again.
const CHILD_MARKER: &str = "ENGINE_SI_TEST_CHILD";

fn osc(payload: &str) -> String {
    format!("{OSC}]{payload}{ST}")
}

fn find_shell(name: &str) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = ["/bin", "/usr/bin", "/usr/local/bin"]
        .iter()
        .map(|dir| Path::new(dir).join(name))
        .collect();
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|dir| dir.join(name)));
    }
    candidates
        .into_iter()
        .find(|candidate| candidate.is_file() && candidate.canonicalize().is_ok())
}

fn skip_unless_installed(name: &str) -> Option<PathBuf> {
    match find_shell(name) {
        Some(path) => Some(path.canonicalize().unwrap_or(path)),
        None => {
            eprintln!("SKIP: {name} is not installed in this environment");
            None
        }
    }
}

/// Creates the isolated home with an rc file whose custom prompt hook
/// writes a sentinel file, and returns the home plus its sentinel path.
fn prepare_home(shell: &str) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let home_dir = tempdir().unwrap();
    let home = home_dir.path().canonicalize().unwrap();
    let sentinel = home.join("user-hook-sentinel");
    match shell {
        "bash" => {
            fs::write(
                home.join(".bashrc"),
                format!("PROMPT_COMMAND='echo hook > {}'\n", sentinel.display()),
            )
            .unwrap();
        }
        "zsh" => {
            fs::write(
                home.join(".zshrc"),
                format!("precmd() {{ echo hook > {}; }}\n", sentinel.display()),
            )
            .unwrap();
        }
        "fish" => {
            let config = home.join(".config").join("fish");
            fs::create_dir_all(&config).unwrap();
            fs::write(
                config.join("config.fish"),
                format!(
                    "function fish_prompt; echo hook > {}; end\n",
                    sentinel.display()
                ),
            )
            .unwrap();
        }
        _ => {}
    }
    (home_dir, home, sentinel)
}

/// When not already re-executed, spawns this test binary for `test_name`
/// with `HOME` repointed at `home` and asserts the child succeeded. The
/// parent blocks until the child exits, keeping its temp home alive, and
/// returns false so the caller stops; only the child returns true and runs
/// the real body.
fn relaunch_with_home(test_name: &str, home: &Path) -> bool {
    if std::env::var_os(CHILD_MARKER).is_some() {
        return true;
    }
    let exe = std::env::current_exe().expect("test executable path");
    let status = std::process::Command::new(exe)
        .args(["--exact", test_name])
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env(CHILD_MARKER, "1")
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .expect("re-execute the test with an isolated HOME");
    assert!(status.success(), "child test {test_name} failed: {status}");
    false
}

fn child_home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").expect("HOME is set for the child test"))
}

fn open_request(
    shell: &Path,
    cwd: Option<PathBuf>,
    shell_integration: bool,
) -> TerminalOpenRequest {
    TerminalOpenRequest {
        cols: Some(80),
        rows: Some(24),
        shell: Some(shell.to_string_lossy().into_owned()),
        cwd,
        shell_integration,
    }
}

struct Fixture {
    data_dir: PathBuf,
    sentinel: PathBuf,
    project: PathBuf,
    engine: Engine,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
}

/// Builds an isolated data dir and project dir for the running process's
/// HOME (the parent-provided temp home).
async fn fixture() -> Fixture {
    let data_dir = tempdir().unwrap();
    let project_dir = tempdir().unwrap();
    let project = project_dir.path().canonicalize().unwrap();
    let home = child_home();
    let engine = Engine::new(&data_dir.path().join("data")).unwrap();
    engine.open_project(&project).await.unwrap();
    Fixture {
        data_dir: data_dir.path().join("data"),
        sentinel: home.join("user-hook-sentinel"),
        project,
        engine,
        _dirs: (data_dir, project_dir),
    }
}

async fn open(
    fixture: &Fixture,
    request: TerminalOpenRequest,
) -> (TerminalInfo, mpsc::Receiver<TerminalEvent>) {
    let (sender, receiver) = mpsc::channel();
    let info = fixture
        .engine
        .open_terminal(request, move |event| {
            let _ = sender.send(event);
        })
        .await
        .unwrap();
    (info, receiver)
}

fn collect_until(
    receiver: &mpsc::Receiver<TerminalEvent>,
    marker: &str,
    timeout: Duration,
) -> String {
    let mut output = String::new();
    collect_into(receiver, marker, timeout, &mut output);
    output
}

/// Appends output chunks to `output` until `marker` appears, panicking on
/// timeout or unexpected exit.
fn collect_into(
    receiver: &mpsc::Receiver<TerminalEvent>,
    marker: &str,
    timeout: Duration,
    output: &mut String,
) {
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            remaining > Duration::ZERO,
            "timed out waiting for {marker:?} in terminal output: {output:?}"
        );
        match receiver.recv_timeout(remaining).unwrap() {
            TerminalEvent::Output { data } => {
                output.push_str(&data);
                if output.contains(marker) {
                    return;
                }
            }
            TerminalEvent::Exit { code, signal } => {
                panic!("terminal exited before {marker:?}: code={code:?} signal={signal:?}")
            }
        }
    }
}

fn wait_for_file(path: &Path, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while !path.is_file() {
        assert!(
            Instant::now() < deadline,
            "file {} was never created",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Percent-decodes the minimal escapes the helpers emit inside OSC 7
/// (`%20`, `%23`, `%3F`, `%25`), mirroring the UI's `decodeURIComponent`.
fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && bytes[index + 1].is_ascii_hexdigit()
            && bytes[index + 2].is_ascii_hexdigit()
        {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap();
            decoded.push(u8::from_str_radix(hex, 16).unwrap());
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).unwrap()
}

/// Extracts the path component of every OSC 7 `file://host/path`
/// sequence in `output`, mirroring the UI's `new URL(data).pathname`
/// (a raw `#` or `?` starts the fragment/query and truncates the path)
/// followed by percent-decoding. Each frame's payload between `ESC ] 7;`
/// and `BEL` must be a single well-formed string without control
/// characters (a doubled end-of-options marker would slip `--\n` in).
fn osc7_paths(output: &str) -> Vec<String> {
    let marker = format!("{OSC}]7;file://");
    let mut paths = Vec::new();
    let mut offset = 0;
    while let Some(rel) = output[offset..].find(&marker) {
        let start = offset + rel + marker.len() - "file://".len();
        let end = output[start..]
            .find(ST)
            .map(|rel_end| start + rel_end)
            .expect("OSC 7 terminated");
        let uri = &output[start..end];
        assert!(
            uri.bytes()
                .all(|byte| (0x20..0x7f).contains(&byte) || byte >= 0x80),
            "OSC 7 payload contains control characters: {uri:?}"
        );
        let authority_end = uri["file://".len()..]
            .find('/')
            .expect("OSC 7 host separator");
        let path = &uri["file://".len() + authority_end..];
        let path_end = path.find(['#', '?']).unwrap_or(path.len());
        paths.push(percent_decode(&path[..path_end]));
        offset = end;
    }
    paths
}

fn snapshot(root: &Path) -> BTreeMap<PathBuf, (u64, i64)> {
    let mut entries = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let metadata = fs::metadata(&path).unwrap();
            if metadata.is_dir() {
                pending.push(path.clone());
            } else {
                let modified = match metadata.modified() {
                    Ok(time) => time
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|elapsed| elapsed.as_secs() as i64)
                        .unwrap_or(0),
                    Err(_) => 0,
                };
                entries.insert(path, (metadata.len(), modified));
            }
        }
    }
    entries
}

/// Opens an integrated session for `shell`, runs a command and returns the
/// fixture, the accumulated output and the reported info.
async fn integrated_session(shell: &str) -> Option<(Fixture, String, TerminalInfo)> {
    let path = skip_unless_installed(shell)?;
    let fixture = fixture().await;
    let (info, receiver) = open(&fixture, open_request(&path, None, true)).await;
    fixture
        .engine
        .write_terminal(&info.id, "echo ENGIN\"\"E_SI_READY\n")
        .await
        .unwrap();
    let output = collect_until(&receiver, "ENGINE_SI_READY", Duration::from_secs(30));
    Some((fixture, output, info))
}

async fn assert_osc_and_hooks(test_name: &str, shell: &str) {
    let (_home_dir, home, _sentinel) = prepare_home(shell);
    if !relaunch_with_home(test_name, &home) {
        return;
    }
    let Some((fixture, output, info)) = integrated_session(shell).await else {
        return;
    };
    assert!(info.shell_integration, "{shell} integration active");
    assert_eq!(PathBuf::from(&info.cwd), fixture.project);
    assert!(
        output.contains(&format!("{OSC}]7;file://")),
        "{shell} OSC 7 missing from {output:?}"
    );
    for marker in ["133;A", "133;B", "133;C"] {
        assert!(
            output.contains(&osc(marker)),
            "{shell} OSC {marker} missing from {output:?}"
        );
    }
    assert!(
        output.contains(&format!("{OSC}]133;D;")),
        "{shell} OSC 133;D; missing from {output:?}"
    );
    wait_for_file(&fixture.sentinel, Duration::from_secs(30));
}

#[tokio::test]
async fn bash_integration_emits_osc_and_preserves_prompt_hooks() {
    assert_osc_and_hooks(
        "bash_integration_emits_osc_and_preserves_prompt_hooks",
        "bash",
    )
    .await;
}

#[tokio::test]
async fn zsh_integration_emits_osc_and_preserves_prompt_hooks() {
    assert_osc_and_hooks(
        "zsh_integration_emits_osc_and_preserves_prompt_hooks",
        "zsh",
    )
    .await;
}

#[tokio::test]
async fn fish_integration_emits_osc_and_preserves_prompt_hooks() {
    assert_osc_and_hooks(
        "fish_integration_emits_osc_and_preserves_prompt_hooks",
        "fish",
    )
    .await;
}

#[tokio::test]
async fn integration_writes_helpers_under_the_data_dir_only() {
    let (_home_dir, home, _sentinel) = prepare_home("bash");
    if !relaunch_with_home("integration_writes_helpers_under_the_data_dir_only", &home) {
        return;
    }
    let Some((fixture, _output, _info)) = integrated_session("bash").await else {
        return;
    };
    let helpers = fixture.data_dir.join("shell-integration").join("v1");
    assert!(helpers.join("bash.sh").is_file());
    assert!(helpers.join("bash-bootstrap.sh").is_file());
    assert!(!fixture.project.join("shell-integration").exists());
}

#[tokio::test]
async fn integration_honors_a_cwd_outside_the_project() {
    let Some(path) = skip_unless_installed("bash") else {
        return;
    };
    let outside_dir = tempdir().unwrap();
    let outside = outside_dir.path().canonicalize().unwrap();
    let (_home_dir, home, _sentinel) = prepare_home("bash");
    if !relaunch_with_home("integration_honors_a_cwd_outside_the_project", &home) {
        return;
    }
    let fixture = fixture().await;
    let (info, receiver) = open(&fixture, open_request(&path, Some(outside.clone()), true)).await;
    assert_eq!(PathBuf::from(&info.cwd), outside);
    let output = collect_until(
        &receiver,
        &format!("{OSC}]7;file://"),
        Duration::from_secs(30),
    );
    assert!(
        output.contains(outside.to_string_lossy().as_ref()),
        "initial OSC 7 did not report the requested cwd: {output:?}"
    );
}

async fn assert_percent_round_trip(test_name: &str, shell: &str) {
    let Some(path) = skip_unless_installed(shell) else {
        return;
    };
    let tricky_dir = tempdir().unwrap();
    let tricky = tricky_dir.path().join("Engine SI #1? 2%3");
    fs::create_dir_all(&tricky).unwrap();
    let tricky = tricky.canonicalize().unwrap();
    let (_home_dir, home, _sentinel) = prepare_home(shell);
    if !relaunch_with_home(test_name, &home) {
        return;
    }
    let fixture = fixture().await;
    let (info, receiver) = open(&fixture, open_request(&path, Some(tricky.clone()), true)).await;
    assert_eq!(PathBuf::from(&info.cwd), tricky);
    let mut output = String::new();
    collect_into(
        &receiver,
        &format!("{OSC}]7;file://"),
        Duration::from_secs(30),
        &mut output,
    );
    // Drive one more prompt cycle so shells that emit OSC 7 repeatedly
    // (fish redraws) expose every frame before the command output.
    fixture
        .engine
        .write_terminal(&info.id, "echo ENGIN\"\"E_SI_READY\n")
        .await
        .unwrap();
    collect_into(
        &receiver,
        "ENGINE_SI_READY",
        Duration::from_secs(30),
        &mut output,
    );
    // The raw path contains ' ', '#', '?' and '%'; every OSC 7 frame the
    // helper emits must decode back to the exact directory so restarts
    // reuse the last-known cwd.
    let paths = osc7_paths(&output);
    assert!(!paths.is_empty(), "no OSC 7 frame in {output:?}");
    for path in paths {
        assert_eq!(PathBuf::from(&path), tricky);
    }
}

#[tokio::test]
async fn bash_percent_encodes_the_cwd_for_osc7() {
    assert_percent_round_trip("bash_percent_encodes_the_cwd_for_osc7", "bash").await;
}

#[tokio::test]
async fn zsh_percent_encodes_the_cwd_for_osc7() {
    assert_percent_round_trip("zsh_percent_encodes_the_cwd_for_osc7", "zsh").await;
}

#[tokio::test]
async fn fish_percent_encodes_the_cwd_for_osc7() {
    assert_percent_round_trip("fish_percent_encodes_the_cwd_for_osc7", "fish").await;
}

#[tokio::test]
async fn integration_falls_back_to_the_project_root_for_invalid_cwd() {
    let Some(path) = skip_unless_installed("bash") else {
        return;
    };
    let missing_dir = tempdir().unwrap();
    let missing = missing_dir.path().join("does-not-exist");
    let (_home_dir, home, _sentinel) = prepare_home("bash");
    if !relaunch_with_home(
        "integration_falls_back_to_the_project_root_for_invalid_cwd",
        &home,
    ) {
        return;
    }
    let fixture = fixture().await;
    let (info, _receiver) = open(&fixture, open_request(&path, Some(missing), true)).await;
    assert_eq!(PathBuf::from(&info.cwd), fixture.project);
}

#[tokio::test]
async fn integration_leaves_the_project_untouched() {
    let Some(path) = skip_unless_installed("bash") else {
        return;
    };
    let (_home_dir, home, _sentinel) = prepare_home("bash");
    if !relaunch_with_home("integration_leaves_the_project_untouched", &home) {
        return;
    }
    let fixture = fixture().await;
    let before = snapshot(&fixture.project);
    let (info, receiver) = open(&fixture, open_request(&path, None, true)).await;
    fixture
        .engine
        .write_terminal(&info.id, "echo ENGIN\"\"E_SI_READY\n")
        .await
        .unwrap();
    collect_until(&receiver, "ENGINE_SI_READY", Duration::from_secs(30));
    wait_for_file(&fixture.sentinel, Duration::from_secs(30));
    assert_eq!(snapshot(&fixture.project), before);
}

#[tokio::test]
async fn disabled_integration_launches_a_plain_inactive_shell() {
    let Some(path) = skip_unless_installed("bash") else {
        return;
    };
    let (_home_dir, home, _sentinel) = prepare_home("bash");
    if !relaunch_with_home(
        "disabled_integration_launches_a_plain_inactive_shell",
        &home,
    ) {
        return;
    }
    let fixture = fixture().await;
    let (info, receiver) = open(&fixture, open_request(&path, None, false)).await;
    assert!(!info.shell_integration);
    assert_eq!(PathBuf::from(&info.cwd), fixture.project);
    fixture
        .engine
        .write_terminal(&info.id, "echo ENGIN\"\"E_SI_READY\n")
        .await
        .unwrap();
    let output = collect_until(&receiver, "ENGINE_SI_READY", Duration::from_secs(30));
    assert!(
        !output.contains(&osc("133;A")),
        "inactive shell emitted OSC 133: {output:?}"
    );
}

#[tokio::test]
async fn unsupported_shells_report_inactive_integration() {
    let sh = PathBuf::from("/bin/sh");
    if !sh.is_file() {
        eprintln!("SKIP: /bin/sh is not available in this environment");
        return;
    }
    let (_home_dir, home, _sentinel) = prepare_home("sh");
    if !relaunch_with_home("unsupported_shells_report_inactive_integration", &home) {
        return;
    }
    let fixture = fixture().await;
    let (info, receiver) = open(&fixture, open_request(&sh, None, true)).await;
    assert!(!info.shell_integration);
    assert_eq!(PathBuf::from(&info.cwd), fixture.project);
    fixture
        .engine
        .write_terminal(&info.id, "echo ENGIN\"\"E_SI_READY\n")
        .await
        .unwrap();
    let output = collect_until(&receiver, "ENGINE_SI_READY", Duration::from_secs(30));
    assert!(
        !output.contains(&osc("133;A")),
        "unsupported shell emitted OSC 133: {output:?}"
    );
}
