//! Locating Node.js and the js-debug adapter, and installing the pinned
//! adapter after the user asks for it.

use crate::DebugError;
use flate2::read::GzDecoder;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub const ADAPTER_ID: &str = "js-debug";
pub const ADAPTER_NAME: &str = "JavaScript debugger (js-debug)";
pub const ADAPTER_VERSION: &str = "1.151.0";
pub const ADAPTER_BYTES: u64 = 1_265_567;
pub const ADAPTER_SHA256: &str = "e106f4b93e28240a6d02587709c9b243b866f0fa4a2db3fc44d6e7f69bef27d4";
pub const ADAPTER_URL: &str = "https://github.com/microsoft/vscode-js-debug/releases/download/v1.151.0/js-debug-dap-v1.151.0.tar.gz";
/// Point this at an existing `dapDebugServer.js` to use an adapter Elucid did
/// not install.
pub const ADAPTER_ENV: &str = "ELUCID_JS_DEBUG";

const MAX_ARCHIVE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_UNPACKED_BYTES: u64 = 64 * 1024 * 1024;
const MIN_NODE_MAJOR: u32 = 18;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdapterInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub bytes: u64,
    pub source: String,
    pub installed: bool,
    pub path: Option<String>,
    pub node: Option<String>,
    pub node_version: Option<String>,
    pub problem: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NodeRuntime {
    pub program: PathBuf,
    pub version: String,
    pub major: u32,
    pub minor: u32,
}

impl NodeRuntime {
    /// Node runs TypeScript itself from 22.18 and 23.6 on. Older versions
    /// need the project's own `tsx`.
    pub fn runs_typescript(&self) -> bool {
        self.major > 23
            || (self.major == 23 && self.minor >= 6)
            || (self.major == 22 && self.minor >= 18)
    }
}

pub fn adapter_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("debug-adapters").join(ADAPTER_ID)
}

fn server_script(root: &Path) -> PathBuf {
    root.join("src").join("dapDebugServer.js")
}

/// The adapter Elucid may start: the environment override, then the copy it
/// installed, then a Mason install if one is already on disk.
pub fn find_adapter(data_dir: &Path) -> Result<PathBuf, DebugError> {
    if let Some(value) = std::env::var_os(ADAPTER_ENV) {
        let path = PathBuf::from(value);
        let script = if path.is_dir() {
            server_script(&path)
        } else {
            path
        };
        return if script.is_file() {
            Ok(script)
        } else {
            Err(DebugError::AdapterInvalid(format!(
                "{ADAPTER_ENV} points at {}, which is not a js-debug dapDebugServer.js.",
                script.display()
            )))
        };
    }
    let installed = server_script(&adapter_dir(data_dir));
    if installed.is_file() {
        return Ok(installed);
    }
    if let Some(mason) = mason_adapter() {
        return Ok(mason);
    }
    Err(DebugError::AdapterMissing)
}

fn mason_adapter() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    let home = PathBuf::from(home);
    let candidates = [
        home.join(".local/share/nvim/mason/packages/js-debug-adapter/js-debug/src/dapDebugServer.js"),
        home.join("AppData/Local/nvim-data/mason/packages/js-debug-adapter/js-debug/src/dapDebugServer.js"),
        home.join("Library/Application Support/nvim/mason/packages/js-debug-adapter/js-debug/src/dapDebugServer.js"),
    ];
    candidates.into_iter().find(|path| path.is_file())
}

pub fn find_node() -> Result<NodeRuntime, DebugError> {
    let program = find_program("node").ok_or(DebugError::NodeMissing)?;
    let output = Command::new(&program)
        .arg("--version")
        .output()
        .map_err(|_| DebugError::NodeMissing)?;
    let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let (major, minor) = parse_node_version(&version).ok_or_else(|| {
        DebugError::Unsupported(format!(
            "Could not read the Node.js version from `{version}`."
        ))
    })?;
    if major < MIN_NODE_MAJOR {
        return Err(DebugError::Unsupported(format!(
            "Node.js {version} is too old for the debugger. Node.js {MIN_NODE_MAJOR} or newer is required."
        )));
    }
    Ok(NodeRuntime {
        program,
        version,
        major,
        minor,
    })
}

fn parse_node_version(version: &str) -> Option<(u32, u32)> {
    let version = version.strip_prefix('v').unwrap_or(version);
    let mut parts = version.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor))
}

/// Find an executable on PATH. A path with a separator is used as given.
pub fn find_program(name: &str) -> Option<PathBuf> {
    let candidate = Path::new(name);
    if candidate.components().count() > 1 {
        return candidate.is_file().then(|| candidate.to_path_buf());
    }
    let path = std::env::var_os("PATH")?;
    let extensions: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    for directory in std::env::split_paths(&path) {
        for extension in extensions {
            let file = directory.join(format!("{name}{extension}"));
            if file.is_file() {
                return Some(file);
            }
        }
    }
    None
}

pub fn adapter_info(data_dir: &Path) -> AdapterInfo {
    let node = find_node().ok();
    let (installed, path, problem) = match find_adapter(data_dir) {
        Ok(path) => (true, Some(path.display().to_string()), None),
        Err(error) => (false, None, Some(error.to_string())),
    };
    let problem = problem.or_else(|| node.is_none().then(|| DebugError::NodeMissing.to_string()));
    AdapterInfo {
        id: ADAPTER_ID.to_owned(),
        name: ADAPTER_NAME.to_owned(),
        version: ADAPTER_VERSION.to_owned(),
        bytes: ADAPTER_BYTES,
        source: ADAPTER_URL.to_owned(),
        installed,
        path,
        node: node.as_ref().map(|node| node.program.display().to_string()),
        node_version: node.map(|node| node.version),
        problem,
    }
}

/// Download, verify and unpack the pinned adapter. Called only when the user
/// asks to install it.
pub fn install_adapter(data_dir: &Path) -> Result<PathBuf, DebugError> {
    let destination = adapter_dir(data_dir);
    if server_script(&destination).is_file() {
        return Ok(server_script(&destination));
    }
    let parent = destination
        .parent()
        .ok_or_else(|| DebugError::Install("the adapter directory has no parent".to_owned()))?;
    fs::create_dir_all(parent).map_err(|error| DebugError::Install(error.to_string()))?;

    let client = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::limited(5))
        .connect_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|error| DebugError::Install(error.to_string()))?;
    let mut response = client
        .get(ADAPTER_URL)
        .send()
        .map_err(|error| DebugError::Install(format!("download failed: {error}")))?;
    if !response.status().is_success() {
        return Err(DebugError::Install(format!(
            "download failed: HTTP {}",
            response.status()
        )));
    }
    let mut archive = Vec::new();
    response
        .by_ref()
        .take(MAX_ARCHIVE_BYTES + 1)
        .read_to_end(&mut archive)
        .map_err(|error| DebugError::Install(format!("download failed: {error}")))?;
    if archive.len() as u64 > MAX_ARCHIVE_BYTES {
        return Err(DebugError::Install(
            "the download is larger than expected".to_owned(),
        ));
    }
    let digest = hex(&Sha256::digest(&archive));
    if digest != ADAPTER_SHA256 {
        return Err(DebugError::Install(
            "the download did not match the pinned checksum and was discarded".to_owned(),
        ));
    }
    if archive.len() as u64 != ADAPTER_BYTES {
        return Err(DebugError::Install(
            "the download size did not match the pinned size and was discarded".to_owned(),
        ));
    }

    let staging = parent.join(format!(".{ADAPTER_ID}-install"));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|error| DebugError::Install(error.to_string()))?;
    let unpacked = unpack(&archive, &staging).and_then(|()| {
        let root = staging.join("js-debug");
        if server_script(&root).is_file() {
            Ok(root)
        } else {
            Err(DebugError::Install(
                "the archive did not contain dapDebugServer.js".to_owned(),
            ))
        }
    });
    let root = match unpacked {
        Ok(root) => root,
        Err(error) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(error);
        }
    };
    if destination.exists() {
        let _ = fs::remove_dir_all(&destination);
    }
    fs::rename(&root, &destination).map_err(|error| DebugError::Install(error.to_string()))?;
    let _ = fs::remove_dir_all(&staging);
    Ok(server_script(&destination))
}

fn unpack(archive: &[u8], destination: &Path) -> Result<(), DebugError> {
    let decoder = GzDecoder::new(archive);
    let mut tar = tar::Archive::new(decoder);
    let mut unpacked = 0_u64;
    let entries = tar
        .entries()
        .map_err(|error| DebugError::Install(error.to_string()))?;
    for entry in entries {
        let mut entry = entry.map_err(|error| DebugError::Install(error.to_string()))?;
        let path = entry
            .path()
            .map_err(|error| DebugError::Install(error.to_string()))?
            .into_owned();
        if path.components().any(|part| {
            matches!(
                part,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        }) {
            return Err(DebugError::Install(
                "the archive contains an unsafe path".to_owned(),
            ));
        }
        unpacked = unpacked.saturating_add(entry.size());
        if unpacked > MAX_UNPACKED_BYTES {
            return Err(DebugError::Install(
                "the archive unpacks to more than expected".to_owned(),
            ));
        }
        let target = destination.join(&path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| DebugError::Install(error.to_string()))?;
        }
        if entry.header().entry_type().is_dir() {
            fs::create_dir_all(&target).map_err(|error| DebugError::Install(error.to_string()))?;
            continue;
        }
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let mut file =
            File::create(&target).map_err(|error| DebugError::Install(error.to_string()))?;
        io::copy(&mut entry, &mut file).map_err(|error| DebugError::Install(error.to_string()))?;
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_versions_are_parsed_and_typescript_support_follows_the_release() {
        assert_eq!(parse_node_version("v24.24.0"), Some((24, 24)));
        assert_eq!(parse_node_version("22.18.1"), Some((22, 18)));
        assert!(parse_node_version("not a version").is_none());
        let runtime = |major, minor| NodeRuntime {
            program: PathBuf::from("node"),
            version: String::new(),
            major,
            minor,
        };
        assert!(runtime(24, 0).runs_typescript());
        assert!(runtime(22, 18).runs_typescript());
        assert!(!runtime(22, 17).runs_typescript());
        assert!(!runtime(20, 19).runs_typescript());
    }

    #[test]
    fn a_missing_adapter_names_the_install_step() {
        let dir = tempfile::tempdir().unwrap();
        // The environment override would hide the lookup; this test only
        // checks the message the product shows.
        let message = DebugError::AdapterMissing.to_string();
        assert!(message.contains("Install it from the Debug panel"));
        assert!(message.contains(ADAPTER_ENV));
        let _ = dir;
    }
}
