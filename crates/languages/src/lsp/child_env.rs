//! Explicit child-environment policy shared by editor and index LSP pools.
//!
//! The child does not inherit the application's environment. Only documented
//! discovery/locale variables survive; credentials and proxy variables are
//! absent even when present in the parent process.

use super::command::sanitized_path;
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::Command;

const ALLOWED: &[&str] = &[
    "HOME",
    "USERPROFILE",
    "TMPDIR",
    "TMP",
    "TEMP",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "LC_MESSAGES",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
    "JAVA_HOME",
    "RUSTUP_HOME",
    "CARGO_HOME",
    "RUSTUP_TOOLCHAIN",
    "GOPATH",
    "GOMODCACHE",
    "GOROOT",
    "NODE_PATH",
    "NPM_CONFIG_PREFIX",
    "VIRTUAL_ENV",
];

const DENIED: &[&str] = &[
    "ENGINE_AGENT_TOKEN",
    "ENGINE_OTLP_TOKEN",
    "ENGINE_SESSION_ID",
    "ENGINE_SPEECH_API_KEY",
    "ENGINE_TTS_API_KEY",
    "SSH_AUTH_SOCK",
    "SSH_AGENT_PID",
    "KEENABLE_API_KEY",
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "NODE_OPTIONS",
    "JAVA_TOOL_OPTIONS",
    "PYTHONPATH",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildEnvironment {
    values: Vec<(OsString, OsString)>,
}

impl ChildEnvironment {
    pub fn build(root: &Path, path_env: Option<&OsStr>) -> Self {
        Self::build_from(root, std::env::vars_os(), path_env)
    }

    /// Deterministic variant used by tests and callers that already captured
    /// the parent environment.
    pub fn build_from<I>(root: &Path, vars: I, path_env: Option<&OsStr>) -> Self
    where
        I: IntoIterator<Item = (OsString, OsString)>,
    {
        let vars = vars.into_iter().collect::<Vec<_>>();
        let inherited_path = path_env.map(OsStr::to_os_string).or_else(|| {
            vars.iter()
                .find(|(name, _)| name == OsStr::new("PATH"))
                .map(|(_, value)| value.clone())
        });
        let path = sanitized_path(root, inherited_path.as_deref());
        let values = vars
            .into_iter()
            .filter(|(name, _)| {
                let name = name.to_string_lossy();
                !is_denied(&name)
                    && (name == "PATH" || ALLOWED.iter().any(|allowed| *allowed == name))
            })
            .map(|(name, value)| {
                if name == OsStr::new("PATH") {
                    (name, path.clone())
                } else {
                    (name, value)
                }
            })
            .collect();
        Self { values }
    }

    pub fn apply(&self, command: &mut Command) {
        command.env_clear();
        for (name, value) in &self.values {
            command.env(name, value);
        }
    }

    pub fn values(&self) -> &[(OsString, OsString)] {
        &self.values
    }
}

fn is_denied(name: &str) -> bool {
    name.starts_with("ENGINE_")
        || name.starts_with("DYLD_")
        || DENIED.iter().any(|denied| *denied == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn allowlist_keeps_useful_values_and_drops_canaries() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(&root).unwrap();
        let vars = vec![
            (OsString::from("HOME"), OsString::from("/home/test")),
            (OsString::from("PATH"), OsString::from("/usr/bin")),
            (OsString::from("LC_ALL"), OsString::from("sv_SE.UTF-8")),
            (
                OsString::from("XDG_CACHE_HOME"),
                OsString::from("/tmp/cache"),
            ),
            (OsString::from("JAVA_HOME"), OsString::from("/opt/jdk")),
            (
                OsString::from("ENGINE_AGENT_TOKEN"),
                OsString::from("canary"),
            ),
            (OsString::from("SSH_AUTH_SOCK"), OsString::from("canary")),
            (OsString::from("HTTP_PROXY"), OsString::from("canary")),
            (OsString::from("NODE_OPTIONS"), OsString::from("canary")),
            (OsString::from("UNRELATED"), OsString::from("canary")),
        ];
        let environment = ChildEnvironment::build_from(&root, vars, None);
        let values = environment
            .values()
            .iter()
            .map(|(name, value)| {
                (
                    name.to_string_lossy().into_owned(),
                    value.to_string_lossy().into_owned(),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(values.get("HOME").map(String::as_str), Some("/home/test"));
        assert_eq!(
            values.get("LC_ALL").map(String::as_str),
            Some("sv_SE.UTF-8")
        );
        assert_eq!(
            values.get("XDG_CACHE_HOME").map(String::as_str),
            Some("/tmp/cache")
        );
        assert_eq!(
            values.get("JAVA_HOME").map(String::as_str),
            Some("/opt/jdk")
        );
        assert!(!values.contains_key("ENGINE_AGENT_TOKEN"));
        assert!(!values.contains_key("SSH_AUTH_SOCK"));
        assert!(!values.contains_key("HTTP_PROXY"));
        assert!(!values.contains_key("NODE_OPTIONS"));
        assert!(!values.contains_key("UNRELATED"));
    }
}
