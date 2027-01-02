//! Sandboxed execution for agent commands that a session rule allowed.
//!
//! Linux uses bubblewrap (`bwrap`), macOS uses Seatbelt (`sandbox-exec`).
//! A sandboxed command can read the system and the project, write only inside
//! the project and a private temporary directory, and has no network. When no
//! working sandbox is found, session rules do not apply and every command
//! keeps asking. Windows has no sandbox in this version.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// What the sandbox can do on this computer.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxStatus {
    /// `bubblewrap`, `seatbelt` or `none`.
    pub backend: String,
    pub available: bool,
    /// Plain explanation shown in the Agent panel.
    pub detail: String,
}

/// A command rewritten to run inside the sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SandboxedCommand {
    pub program: String,
    pub args: Vec<String>,
    /// Private temporary directory removed after the command ends.
    pub temp_dir: PathBuf,
}

const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

#[cfg(target_os = "linux")]
fn find_on_path(name: &str, fallbacks: &[&str]) -> Option<PathBuf> {
    if let Some(paths) = std::env::var_os("PATH") {
        for directory in std::env::split_paths(&paths) {
            let candidate = directory.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    fallbacks
        .iter()
        .map(PathBuf::from)
        .find(|candidate| candidate.is_file())
}

/// Runs `program args` with a timeout and returns whether it exited with 0.
fn probe(program: &Path, args: &[String]) -> bool {
    let Ok(mut child) = engine_env::command(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if started.elapsed() < PROBE_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn bwrap_path() -> Option<PathBuf> {
    find_on_path(
        "bwrap",
        &["/usr/bin/bwrap", "/bin/bwrap", "/usr/local/bin/bwrap"],
    )
}

#[cfg(target_os = "macos")]
fn seatbelt_path() -> Option<PathBuf> {
    let path = PathBuf::from("/usr/bin/sandbox-exec");
    path.is_file().then_some(path)
}

/// System directories bound read-only on Linux when they exist.
#[cfg(target_os = "linux")]
const LINUX_READ_ONLY: &[&str] = &[
    "/usr",
    "/usr/local",
    "/bin",
    "/sbin",
    "/lib",
    "/lib32",
    "/lib64",
    "/libx32",
    "/etc",
    "/opt",
    "/nix",
    "/run/current-system",
];

#[cfg(target_os = "linux")]
fn linux_args(project: &Path, temp: &Path, program: &str, args: &[String]) -> Vec<String> {
    let mut out: Vec<String> = [
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--cap-drop",
        "ALL",
        "--clearenv",
    ]
    .iter()
    .map(|value| (*value).to_owned())
    .collect();
    for directory in LINUX_READ_ONLY {
        out.push("--ro-bind-try".to_owned());
        out.push((*directory).to_owned());
        out.push((*directory).to_owned());
    }
    // Installed toolchains (rustup, cargo, nvm, pip --user) stay readable,
    // including custom CARGO_HOME and RUSTUP_HOME locations.
    let mut toolchain_dirs: Vec<PathBuf> = ["CARGO_HOME", "RUSTUP_HOME"]
        .iter()
        .filter_map(|key| std::env::var_os(key).map(PathBuf::from))
        .collect();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        for name in [
            ".cargo", ".rustup", ".nvm", ".local", ".npm", ".cache", "go", ".gradle", ".m2",
        ] {
            toolchain_dirs.push(home.join(name));
        }
    }
    {
        for path in toolchain_dirs {
            if path.is_absolute() && path.is_dir() && !path.starts_with("/tmp") {
                out.push("--ro-bind-try".to_owned());
                out.push(path.to_string_lossy().into_owned());
                out.push(path.to_string_lossy().into_owned());
            }
        }
    }
    out.push("--dev".to_owned());
    out.push("/dev".to_owned());
    out.push("--proc".to_owned());
    out.push("/proc".to_owned());
    // The private /tmp comes first: a project stored under /tmp must be bound
    // afterwards, or the tmp mount would hide it.
    out.push("--bind".to_owned());
    out.push(temp.to_string_lossy().into_owned());
    out.push("/tmp".to_owned());
    let project_text = project.to_string_lossy().into_owned();
    if project.starts_with("/tmp/") {
        let mut current = PathBuf::from("/tmp");
        for part in project
            .strip_prefix("/tmp")
            .map(|rest| rest.components().collect::<Vec<_>>())
            .unwrap_or_default()
        {
            current.push(part);
            if current != project {
                out.push("--dir".to_owned());
                out.push(current.to_string_lossy().into_owned());
            }
        }
    }
    out.push("--bind".to_owned());
    out.push(project_text.clone());
    out.push(project_text.clone());
    for (key, value) in [
        (
            "PATH",
            std::env::var("PATH").unwrap_or_else(|_| "/usr/local/bin:/usr/bin:/bin".to_owned()),
        ),
        ("HOME", "/tmp".to_owned()),
        ("TMPDIR", "/tmp".to_owned()),
        (
            "LANG",
            std::env::var("LANG").unwrap_or_else(|_| "C.UTF-8".to_owned()),
        ),
        ("CARGO_HOME", toolchain_home("CARGO_HOME", ".cargo")),
        ("RUSTUP_HOME", toolchain_home("RUSTUP_HOME", ".rustup")),
    ] {
        if !value.is_empty() {
            out.push("--setenv".to_owned());
            out.push(key.to_owned());
            out.push(value);
        }
    }
    out.push("--chdir".to_owned());
    out.push(project_text);
    out.push("--".to_owned());
    out.push(program.to_owned());
    out.extend(args.iter().cloned());
    out
}

#[cfg(target_os = "linux")]
fn toolchain_home(variable: &str, fallback: &str) -> String {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(fallback)))
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Seatbelt profile: read almost everything, write only the project and the
/// private temporary directory, no network, no process inspection outside.
#[cfg(target_os = "macos")]
fn seatbelt_profile(project: &Path, temp: &Path) -> String {
    fn quote(path: &Path) -> String {
        path.to_string_lossy()
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
    }
    format!(
        "(version 1)\n\
         (deny default)\n\
         (allow process-exec process-fork signal sysctl-read mach-lookup ipc-posix-shm)\n\
         (allow file-read*)\n\
         (allow file-write-data (literal \"/dev/null\") (literal \"/dev/stdout\") (literal \"/dev/stderr\") (literal \"/dev/tty\"))\n\
         (allow file-write* (subpath \"{}\") (subpath \"{}\"))\n\
         (deny network*)\n",
        quote(project),
        quote(temp)
    )
}

fn detect() -> SandboxStatus {
    #[cfg(target_os = "linux")]
    {
        let Some(bwrap) = bwrap_path() else {
            return SandboxStatus {
                backend: "none".to_owned(),
                available: false,
                detail: "bubblewrap (bwrap) is not installed, so commands keep asking for approval. Install the bubblewrap package to allow commands for a session.".to_owned(),
            };
        };
        let temp =
            std::env::temp_dir().join(format!("elucid-sandbox-probe-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp);
        let args = linux_args(&temp, &temp, "/bin/true", &[]);
        let works = Path::new("/bin/true").is_file() && probe(&bwrap, &args);
        let _ = std::fs::remove_dir_all(&temp);
        if works {
            SandboxStatus {
                backend: "bubblewrap".to_owned(),
                available: true,
                detail: "Commands allowed for a session run in a bubblewrap sandbox: read-only system, writes only in the project, no network.".to_owned(),
            }
        } else {
            SandboxStatus {
                backend: "none".to_owned(),
                available: false,
                detail: "bubblewrap is installed but could not start a sandbox on this system, so commands keep asking for approval.".to_owned(),
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        let Some(seatbelt) = seatbelt_path() else {
            return SandboxStatus {
                backend: "none".to_owned(),
                available: false,
                detail: "sandbox-exec is not available, so commands keep asking for approval."
                    .to_owned(),
            };
        };
        let temp = std::env::temp_dir();
        let args = vec![
            "-p".to_owned(),
            seatbelt_profile(&temp, &temp),
            "/usr/bin/true".to_owned(),
        ];
        if probe(&seatbelt, &args) {
            SandboxStatus {
                backend: "seatbelt".to_owned(),
                available: true,
                detail: "Commands allowed for a session run in a Seatbelt sandbox: writes only in the project, no network.".to_owned(),
            }
        } else {
            SandboxStatus {
                backend: "none".to_owned(),
                available: false,
                detail: "Seatbelt could not start a sandbox, so commands keep asking for approval."
                    .to_owned(),
            }
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        SandboxStatus {
            backend: "none".to_owned(),
            available: false,
            detail: "This system has no command sandbox in this version. Session rules apply, and commands allowed for a session run without a sandbox.".to_owned(),
        }
    }
}

/// Sandbox status, probed once per app run.
pub fn sandbox_status() -> SandboxStatus {
    static STATUS: OnceLock<SandboxStatus> = OnceLock::new();
    STATUS.get_or_init(detect).clone()
}

/// Whether session rules may skip an approval on this platform. Linux and
/// macOS require a working sandbox; other systems (Windows) use rules alone.
pub fn rules_can_skip_approval() -> bool {
    if cfg!(any(target_os = "linux", target_os = "macos")) {
        sandbox_status().available
    } else {
        true
    }
}

/// Rewrites a command to run inside the sandbox. Returns `None` when the
/// platform has no sandbox backend.
pub(crate) fn sandbox_command(
    project: &Path,
    program: &str,
    args: &[String],
) -> Result<Option<SandboxedCommand>, String> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        if !sandbox_status().available {
            return Err("no working sandbox is available".to_owned());
        }
        let project = project
            .canonicalize()
            .map_err(|error| format!("the project folder could not be resolved: {error}"))?;
        let temp = std::env::temp_dir().join(format!("elucid-sandbox-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp)
            .map_err(|error| format!("a private temporary folder could not be created: {error}"))?;
        #[cfg(target_os = "linux")]
        {
            let bwrap = bwrap_path().ok_or_else(|| "bwrap disappeared".to_owned())?;
            Ok(Some(SandboxedCommand {
                program: bwrap.to_string_lossy().into_owned(),
                args: linux_args(&project, &temp, program, args),
                temp_dir: temp,
            }))
        }
        #[cfg(target_os = "macos")]
        {
            let mut wrapped = vec![
                "-p".to_owned(),
                seatbelt_profile(&project, &temp),
                program.to_owned(),
            ];
            wrapped.extend(args.iter().cloned());
            Ok(Some(SandboxedCommand {
                program: "/usr/bin/sandbox-exec".to_owned(),
                args: wrapped,
                temp_dir: temp,
            }))
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (project, program, args);
        Ok(None)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    fn run_sandboxed(project: &Path, script: &str) -> (Option<i32>, String) {
        let sandboxed = sandbox_command(project, "/bin/sh", &["-c".to_owned(), script.to_owned()])
            .expect("sandbox")
            .expect("linux has a sandbox backend");
        let output = engine_env::command(&sandboxed.program)
            .args(&sandboxed.args)
            .current_dir(project)
            .output()
            .expect("run bwrap");
        let _ = std::fs::remove_dir_all(&sandboxed.temp_dir);
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        (output.status.code(), text)
    }

    #[test]
    fn sandbox_allows_project_writes_and_blocks_escape_and_network() {
        if !sandbox_status().available {
            eprintln!("bubblewrap unavailable: {}", sandbox_status().detail);
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        // Outside the project and outside /tmp, which the sandbox replaces.
        let outside_dir = tempfile::Builder::new()
            .prefix("elucid-sandbox-outside-")
            .tempdir_in(std::env::var("HOME").unwrap_or_else(|_| "/var/tmp".to_owned()))
            .unwrap();
        let outside = outside_dir.path().join("outside.txt");

        let (code, text) = run_sandboxed(&project, "echo inside > created.txt && cat created.txt");
        assert_eq!(code, Some(0), "{text}");
        assert!(project.join("created.txt").is_file());

        let script = format!("echo leak > '{}'", outside.display());
        let (code, text) = run_sandboxed(&project, &script);
        assert_ne!(code, Some(0), "{text}");
        assert!(!outside.exists(), "sandbox wrote outside the project");

        let home = std::env::var("HOME").unwrap_or_default();
        if !home.is_empty() {
            let script = format!("ls -a '{home}'");
            let (_, text) = run_sandboxed(&project, &script);
            assert!(
                !text.contains(".ssh\n") || !Path::new(&home).join(".ssh").exists(),
                "{text}"
            );
        }

        if Path::new("/usr/bin/curl").exists() || Path::new("/bin/curl").exists() {
            let (code, text) = run_sandboxed(
                &project,
                "curl -sS -m 5 https://example.com >/dev/null && echo NETWORK_OK",
            );
            assert_ne!(code, Some(0), "{text}");
            assert!(!text.contains("NETWORK_OK"), "{text}");
        }
    }
}
