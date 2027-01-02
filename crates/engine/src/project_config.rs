//! Per-project configuration in `elucid.json`: named actions and the default
//! agent permission mode. Inspired by the project-config idea in T3 Code (MIT),
//! with an Elucid-native file name, schema and implementation.

use crate::agent::AgentPermissionMode;
use crate::engine::Engine;
use crate::error::EngineError;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;

pub const PROJECT_CONFIG_FILE: &str = "elucid.json";
const MAX_CONFIG_BYTES: usize = 256 * 1024;
const MAX_ACTIONS: usize = 50;
const MAX_ACTION_NAME_CHARS: usize = 80;
const MAX_ACTION_COMMAND_CHARS: usize = 2_000;
const MAX_ACTION_ID_CHARS: usize = 64;
const MAX_PREVIEW_URL_CHARS: usize = 2_048;
const ACTION_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_OUTPUT_BYTES: usize = 64 * 1024;

const ACTION_ICONS: &[&str] = &["play", "test", "lint", "configure", "build", "debug"];

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectConfigView {
    pub path: String,
    pub exists: bool,
    pub error: Option<String>,
    pub actions: Vec<ProjectActionView>,
    pub default_permission_mode: Option<AgentPermissionMode>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectActionView {
    pub id: String,
    pub name: String,
    pub command: String,
    pub icon: String,
    pub preview_url: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectActionRunView {
    pub action_id: String,
    pub name: String,
    pub success: bool,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    pub duration_ms: u64,
    pub preview_url: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawConfig {
    #[serde(default)]
    actions: Vec<RawAction>,
    #[serde(default)]
    default_permission_mode: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAction {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    command: String,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    preview_url: Option<String>,
}

pub fn read_project_config(root: &Path) -> ProjectConfigView {
    let path = root.join(PROJECT_CONFIG_FILE);
    let path_text = path.to_string_lossy().into_owned();
    if !path.is_file() {
        return ProjectConfigView {
            path: path_text,
            exists: false,
            error: None,
            actions: Vec::new(),
            default_permission_mode: None,
        };
    }
    let empty = |error: String| ProjectConfigView {
        path: path_text.clone(),
        exists: true,
        error: Some(error),
        actions: Vec::new(),
        default_permission_mode: None,
    };
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) => return empty(format!("could not read {PROJECT_CONFIG_FILE}: {error}")),
    };
    if content.len() > MAX_CONFIG_BYTES {
        return empty(format!(
            "{PROJECT_CONFIG_FILE} is larger than {MAX_CONFIG_BYTES} bytes"
        ));
    }
    let raw: RawConfig = match serde_json::from_str(&content) {
        Ok(raw) => raw,
        Err(error) => return empty(format!("invalid {PROJECT_CONFIG_FILE}: {error}")),
    };
    match validate_config(raw) {
        Ok((actions, mode)) => ProjectConfigView {
            path: path_text,
            exists: true,
            error: None,
            actions,
            default_permission_mode: mode,
        },
        Err(error) => empty(error),
    }
}

fn validate_config(
    raw: RawConfig,
) -> Result<(Vec<ProjectActionView>, Option<AgentPermissionMode>), String> {
    if raw.actions.len() > MAX_ACTIONS {
        return Err(format!(
            "elucid.json declares {} actions; the maximum is {MAX_ACTIONS}",
            raw.actions.len()
        ));
    }
    let default_mode = match raw.default_permission_mode.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(value) => Some(parse_permission_mode(value).ok_or_else(|| {
            format!(
                "defaultPermissionMode must be supervised, auto_accept_edits or full_access (got {value})"
            )
        })?),
    };
    let mut actions: Vec<ProjectActionView> = Vec::new();
    let mut used_ids = std::collections::BTreeSet::new();
    for raw_action in raw.actions {
        let name = raw_action.name.trim().to_owned();
        if name.is_empty() {
            return Err("every action needs a non-empty name".to_owned());
        }
        if name.chars().count() > MAX_ACTION_NAME_CHARS {
            return Err(format!(
                "action name is longer than {MAX_ACTION_NAME_CHARS} characters"
            ));
        }
        let command = raw_action.command.trim().to_owned();
        if command.is_empty() {
            return Err(format!("action {name} needs a non-empty command"));
        }
        if command.chars().count() > MAX_ACTION_COMMAND_CHARS || command.contains('\0') {
            return Err(format!(
                "action {name} command is empty, contains NUL or is longer than {MAX_ACTION_COMMAND_CHARS} characters"
            ));
        }
        let requested_id = match raw_action.id.as_deref().map(str::trim) {
            Some(id) if !id.is_empty() => {
                if id.chars().count() > MAX_ACTION_ID_CHARS
                    || !id
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
                {
                    return Err(format!(
                        "action id {id:?} must use only letters, digits, '-' and '_' (max {MAX_ACTION_ID_CHARS})"
                    ));
                }
                id.to_ascii_lowercase()
            }
            _ => slugify(&name),
        };
        let mut id = requested_id;
        if id.is_empty() {
            id = "action".to_owned();
        }
        let mut suffix = 2;
        let base = id.clone();
        while used_ids.contains(&id) {
            id = format!("{base}-{suffix}");
            suffix += 1;
        }
        used_ids.insert(id.clone());
        let icon = match raw_action.icon.as_deref().map(str::trim) {
            Some(icon) if ACTION_ICONS.contains(&icon) => icon.to_owned(),
            Some(other) => {
                return Err(format!(
                    "action {name} has unknown icon {other:?}; use one of {}",
                    ACTION_ICONS.join(", ")
                ));
            }
            None => "play".to_owned(),
        };
        let preview_url = match raw_action.preview_url.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(url) => {
                if url.chars().count() > MAX_PREVIEW_URL_CHARS {
                    return Err(format!("action {name} previewUrl is too long"));
                }
                let parsed = url::Url::parse(url)
                    .map_err(|error| format!("action {name} previewUrl is invalid: {error}"))?;
                if !matches!(parsed.scheme(), "http" | "https") {
                    return Err(format!("action {name} previewUrl must use http or https"));
                }
                Some(parsed.to_string())
            }
        };
        actions.push(ProjectActionView {
            id,
            name,
            command,
            icon,
            preview_url,
        });
    }
    Ok((actions, default_mode))
}

fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
        if out.len() >= MAX_ACTION_ID_CHARS {
            break;
        }
    }
    out.trim_matches('-').to_owned()
}

pub(crate) fn parse_permission_mode(value: &str) -> Option<AgentPermissionMode> {
    match value.trim().to_ascii_lowercase().as_str() {
        "supervised" | "ask" => Some(AgentPermissionMode::Supervised),
        "auto_accept_edits" | "auto-accept-edits" | "edits" => {
            Some(AgentPermissionMode::AutoAcceptEdits)
        }
        "full_access" | "full-access" | "full" => Some(AgentPermissionMode::FullAccess),
        _ => None,
    }
}

pub(crate) fn default_permission_mode(root: &Path) -> AgentPermissionMode {
    read_project_config(root)
        .default_permission_mode
        .unwrap_or(AgentPermissionMode::Supervised)
}

async fn read_limited<R: AsyncRead + Unpin>(
    mut reader: Option<R>,
    limit: usize,
) -> (Vec<u8>, bool) {
    let Some(reader) = reader.as_mut() else {
        return (Vec::new(), false);
    };
    let mut kept = Vec::new();
    let mut truncated = false;
    let mut buffer = [0_u8; 8 * 1024];
    loop {
        match reader.read(&mut buffer).await {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                if kept.len() < limit {
                    let remaining = limit - kept.len();
                    kept.extend_from_slice(&buffer[..read.min(remaining)]);
                    if read > remaining {
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
            }
        }
    }
    (kept, truncated)
}

fn shell_command(command: &str) -> Command {
    #[cfg(windows)]
    let mut std_command = {
        let mut c = engine_env::command("cmd");
        c.arg("/C").arg(command);
        c
    };
    #[cfg(not(windows))]
    let mut std_command = {
        let mut c = engine_env::command("sh");
        c.arg("-lc").arg(command);
        c
    };
    std_command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    Command::from(std_command)
}

async fn run_action(
    root: PathBuf,
    action: ProjectActionView,
) -> Result<ProjectActionRunView, EngineError> {
    let started = Instant::now();
    let mut command = shell_command(&action.command);
    command.current_dir(&root).kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command.spawn().map_err(|error| {
        EngineError::ProjectConfig(format!("could not start action {}: {error}", action.name))
    })?;
    let child_id = child.id();
    let stdout_task = tokio::spawn(read_limited(child.stdout.take(), MAX_OUTPUT_BYTES));
    let stderr_task = tokio::spawn(read_limited(child.stderr.take(), MAX_OUTPUT_BYTES));
    let status = match tokio::time::timeout(ACTION_TIMEOUT, child.wait()).await {
        Ok(Ok(status)) => Some(status),
        Ok(Err(error)) => {
            return Err(EngineError::ProjectConfig(format!(
                "action {} failed to wait: {error}",
                action.name
            )));
        }
        Err(_) => {
            #[cfg(unix)]
            if let Some(id) = child_id {
                use nix::sys::signal::{Signal, killpg};
                use nix::unistd::Pid;
                let _ = killpg(Pid::from_raw(id as i32), Signal::SIGKILL);
            }
            let _ = child.kill().await;
            let _ = child.wait().await;
            None
        }
    };
    let (stdout_bytes, stdout_truncated) = stdout_task.await.unwrap_or_default();
    let (stderr_bytes, stderr_truncated) = stderr_task.await.unwrap_or_default();
    let timed_out = status.is_none();
    let exit_code = status.and_then(|status| status.code());
    let mut stderr = String::from_utf8_lossy(&stderr_bytes).into_owned();
    if timed_out {
        if !stderr.is_empty() && !stderr.ends_with('\n') {
            stderr.push('\n');
        }
        stderr.push_str(&format!(
            "[timed out after {} seconds]",
            ACTION_TIMEOUT.as_secs()
        ));
    }
    Ok(ProjectActionRunView {
        action_id: action.id,
        name: action.name,
        success: !timed_out && exit_code == Some(0),
        exit_code,
        timed_out,
        stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
        stderr,
        stdout_truncated,
        stderr_truncated,
        duration_ms: started.elapsed().as_millis().min(u64::MAX as u128) as u64,
        preview_url: action.preview_url,
    })
}

impl Engine {
    pub async fn project_config(&self) -> Result<ProjectConfigView, EngineError> {
        let root = self
            .active_project_root()
            .await
            .ok_or(EngineError::ProjectNotOpen)?;
        Ok(read_project_config(&root))
    }

    pub async fn run_project_action(
        &self,
        action_id: &str,
    ) -> Result<ProjectActionRunView, EngineError> {
        let root = self
            .active_project_root()
            .await
            .ok_or(EngineError::ProjectNotOpen)?;
        let config = read_project_config(&root);
        if let Some(error) = config.error {
            return Err(EngineError::ProjectConfig(error));
        }
        let action = config
            .actions
            .into_iter()
            .find(|action| action.id == action_id)
            .ok_or_else(|| {
                EngineError::ProjectConfig(format!("unknown project action: {action_id}"))
            })?;
        run_action(root, action).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_actions_and_slugs_ids_deterministically() {
        let raw: RawConfig = serde_json::from_str(
            r#"{
              "actions": [
                {"name": "Run tests", "command": "cargo test", "icon": "test"},
                {"name": "Run tests", "command": "echo again"},
                {"id": "dev_server", "name": "Dev", "command": "npm run dev", "previewUrl": "http://localhost:5173"}
              ],
              "defaultPermissionMode": "edits"
            }"#,
        )
        .unwrap();
        let (actions, mode) = validate_config(raw).unwrap();
        assert_eq!(mode, Some(AgentPermissionMode::AutoAcceptEdits));
        assert_eq!(actions[0].id, "run-tests");
        assert_eq!(actions[1].id, "run-tests-2");
        assert_eq!(actions[2].id, "dev_server");
        assert_eq!(actions[2].icon, "play");
        assert_eq!(
            actions[2].preview_url.as_deref(),
            Some("http://localhost:5173/")
        );
    }

    #[test]
    fn rejects_unsafe_or_invalid_actions() {
        let too_many = format!(
            r#"{{"actions": [{}]}}"#,
            (0..51)
                .map(|i| format!(r#"{{"name":"A{i}","command":"true"}}"#))
                .collect::<Vec<_>>()
                .join(",")
        );
        let raw: RawConfig = serde_json::from_str(&too_many).unwrap();
        assert!(validate_config(raw).unwrap_err().contains("maximum"));
        let raw: RawConfig = serde_json::from_str(
            r#"{"actions":[{"name":"Bad","command":"x","previewUrl":"file:///etc/passwd"}]}"#,
        )
        .unwrap();
        assert!(validate_config(raw).unwrap_err().contains("http"));
        let raw: RawConfig =
            serde_json::from_str(r#"{"actions":[{"name":"Bad","command":"x","icon":"evil"}]}"#)
                .unwrap();
        assert!(validate_config(raw).unwrap_err().contains("icon"));
        let raw: RawConfig =
            serde_json::from_str(r#"{"actions":[{"name":"Bad","command":""}]}"#).unwrap();
        assert!(validate_config(raw).unwrap_err().contains("command"));
    }

    #[test]
    fn missing_file_is_an_empty_config() {
        let directory = tempfile::tempdir().unwrap();
        let view = read_project_config(directory.path());
        assert!(!view.exists);
        assert!(view.error.is_none());
        assert!(view.actions.is_empty());
    }
}
