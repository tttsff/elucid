use super::catalog::catalog;
use super::command::{parse_command_line, resolve_program};
use super::settings::LspServerSetting;
use crate::ProviderCapabilities;
use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LanguageServerState {
    Disabled,
    Missing,
    Idle,
    Starting,
    Ready,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanguageServerStatus {
    pub id: String,
    pub name: String,
    pub languages: Vec<String>,
    pub enabled: bool,
    pub default_command: String,
    pub configured_command: Option<String>,
    pub effective_command: String,
    pub executable: Option<String>,
    pub state: LanguageServerState,
    pub reason: Option<String>,
    pub capabilities: Option<ProviderCapabilities>,
}

/// Detect known server commands without starting anything.
///
/// Detection is intentionally useful for disabled entries too, so the user can
/// see whether a server is installed before enabling it. Only enabled entries
/// without a resolvable command become `Missing`; a disabled entry remains
/// `Disabled` and carries the detection reason alongside it.
pub fn detect_language_servers(
    root: Option<&Path>,
    settings: &[LspServerSetting],
    path_env: Option<&OsStr>,
) -> Vec<LanguageServerStatus> {
    catalog()
        .iter()
        .map(|descriptor| {
            let setting = settings
                .iter()
                .find(|setting| setting.server_id == descriptor.id);
            let enabled = setting.is_some_and(|setting| setting.enabled);
            let configured_command = setting.and_then(|setting| setting.command.clone());
            let effective_command = configured_command
                .clone()
                .unwrap_or_else(|| descriptor.default_command.to_owned());
            let resolved = parse_command_line(&effective_command)
                .and_then(|tokens| resolve_program(&tokens[0], root, path_env));
            let (executable, state, reason) = match resolved {
                Ok(path) => (
                    Some(path.to_string_lossy().into_owned()),
                    if enabled {
                        LanguageServerState::Idle
                    } else {
                        LanguageServerState::Disabled
                    },
                    None,
                ),
                Err(error) => (
                    None,
                    if enabled {
                        LanguageServerState::Missing
                    } else {
                        LanguageServerState::Disabled
                    },
                    Some(error.to_string()),
                ),
            };
            LanguageServerStatus {
                id: descriptor.id.to_owned(),
                name: descriptor.name.to_owned(),
                languages: descriptor
                    .languages
                    .iter()
                    .map(|language| (*language).to_owned())
                    .collect(),
                enabled,
                default_command: descriptor.default_command.to_owned(),
                configured_command,
                effective_command,
                executable,
                state,
                reason,
                capabilities: None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProviderCapabilities;
    use crate::lsp::LspServerSetting;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use tempfile::tempdir;

    fn executable(path: &Path) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, b"#!/bin/sh\nexit 0\n").unwrap();
        let mut permissions = fs::metadata(path).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(path, permissions).unwrap();
    }

    #[test]
    fn serializes_status_fields_and_states() {
        let status = LanguageServerStatus {
            id: "typescript".into(),
            name: "TypeScript language server".into(),
            languages: vec!["typescript".into(), "tsx".into(), "javascript".into()],
            enabled: true,
            default_command: "typescript-language-server --stdio".into(),
            configured_command: Some("custom-server --stdio".into()),
            effective_command: "custom-server --stdio".into(),
            executable: Some("/opt/custom-server".into()),
            state: LanguageServerState::Ready,
            reason: None,
            capabilities: Some(ProviderCapabilities::default()),
        };
        let encoded = serde_json::to_value(&status).unwrap();
        for key in [
            "id",
            "name",
            "languages",
            "enabled",
            "defaultCommand",
            "configuredCommand",
            "effectiveCommand",
            "executable",
            "state",
            "reason",
            "capabilities",
        ] {
            assert!(encoded.get(key).is_some(), "missing status field {key}");
        }
        assert_eq!(encoded["state"], "ready");
        assert_eq!(encoded["languages"][0], "typescript");
        assert_eq!(
            serde_json::to_value(LanguageServerState::Disabled).unwrap(),
            "disabled"
        );
        assert_eq!(
            serde_json::to_value(LanguageServerState::Missing).unwrap(),
            "missing"
        );
        assert_eq!(
            serde_json::to_value(LanguageServerState::Idle).unwrap(),
            "idle"
        );
        assert_eq!(
            serde_json::to_value(LanguageServerState::Starting).unwrap(),
            "starting"
        );
        assert_eq!(
            serde_json::to_value(LanguageServerState::Failed).unwrap(),
            "failed"
        );
    }

    #[test]
    fn detection_reports_disabled_missing_and_idle_without_spawning() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(&root).unwrap();
        let safe_bin = dir.path().join("tools");
        executable(&safe_bin.join("typescript-language-server"));
        executable(&safe_bin.join("pyright-langserver"));
        let path_env = safe_bin.as_os_str().to_owned();
        let settings = vec![
            LspServerSetting {
                server_id: "typescript".into(),
                enabled: true,
                command: None,
            },
            LspServerSetting {
                server_id: "python".into(),
                enabled: false,
                command: None,
            },
            LspServerSetting {
                server_id: "rust".into(),
                enabled: true,
                command: Some("definitely-missing-rust-lsp".into()),
            },
        ];

        let statuses = detect_language_servers(Some(&root), &settings, Some(&path_env));
        assert_eq!(statuses.len(), 5);
        let typescript = statuses
            .iter()
            .find(|status| status.id == "typescript")
            .unwrap();
        assert!(typescript.enabled);
        assert_eq!(typescript.state, LanguageServerState::Idle);
        assert_eq!(typescript.configured_command, None);
        assert_eq!(
            typescript.effective_command,
            "typescript-language-server --stdio"
        );
        assert!(
            typescript
                .executable
                .as_deref()
                .is_some_and(|path| { path.ends_with("tools/typescript-language-server") })
        );

        let python = statuses
            .iter()
            .find(|status| status.id == "python")
            .unwrap();
        assert!(!python.enabled);
        assert_eq!(python.state, LanguageServerState::Disabled);
        assert!(python.executable.is_some());
        assert!(python.reason.is_none());

        let rust = statuses.iter().find(|status| status.id == "rust").unwrap();
        assert!(rust.enabled);
        assert_eq!(rust.state, LanguageServerState::Missing);
        assert!(
            rust.reason
                .as_deref()
                .is_some_and(|reason| reason.contains("not found"))
        );
        assert!(rust.executable.is_none());
    }
}
