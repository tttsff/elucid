//! Safe shell integration for the interactive terminal.
//!
//! The Engine ships app-managed helper assets for bash, zsh and fish. On
//! first use they are written (atomically) into a versioned subdirectory of
//! the app data dir — never into the project — and the shell is launched so
//! that it sources the user's normal startup files and then the helper. The
//! helpers emit OSC 7 and OSC 133 A/B/C/D around the prompt and commands
//! while chaining onto any pre-existing user hooks. If anything cannot be
//! prepared safely, the shell simply launches without integration.

use crate::error::EngineError;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

const BASH_HELPER: &str = include_str!("../assets/shell-integration/bash.sh");
const BASH_BOOTSTRAP: &str = include_str!("../assets/shell-integration/bash-bootstrap.sh");
const ZSH_HELPER: &str = include_str!("../assets/shell-integration/zsh.zsh");
const ZSH_BOOTSTRAP_ENV: &str = include_str!("../assets/shell-integration/zsh-bootstrap.zshenv");
const ZSH_BOOTSTRAP_RC: &str = include_str!("../assets/shell-integration/zsh-bootstrap.zshrc");
const FISH_HELPER: &str = include_str!("../assets/shell-integration/fish.fish");

/// Stable, versioned data-dir subpath so a newer app version never races a
/// running one over the same files.
const HELPER_SUBDIR: &str = "shell-integration";
const HELPER_VERSION: &str = "v1";

/// Placeholder replaced with the literal helper path in the bootstrap
/// templates; the path is written to disk, never interpolated by a shell.
const HELPER_PLACEHOLDER: &str = "__ENGINE_SI_HELPER_PATH__";

/// How to launch a shell with integration: extra arguments and environment
/// variables, plus whether integration was actually prepared.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PreparedShellIntegration {
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub active: bool,
}

/// Prepare launch args/env for `shell` when `enabled`; unsupported shells,
/// disabled integration and preparation failures all yield an inactive
/// result with no args and no env so the plain shell still launches.
pub fn prepare(shell: &str, data_dir: &Path, enabled: bool) -> PreparedShellIntegration {
    if !enabled {
        return PreparedShellIntegration::default();
    }
    let base = data_dir.join(HELPER_SUBDIR).join(HELPER_VERSION);
    let name = Path::new(shell)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    match name {
        "bash" => prepare_bash(&base),
        "zsh" => prepare_zsh(&base),
        "fish" => prepare_fish(&base),
        _ => PreparedShellIntegration::default(),
    }
}

fn prepare_bash(base: &Path) -> PreparedShellIntegration {
    let Ok(helper) = write_asset(base, "bash.sh", BASH_HELPER) else {
        return PreparedShellIntegration::default();
    };
    let bootstrap = BASH_BOOTSTRAP.replace(HELPER_PLACEHOLDER, &helper.display().to_string());
    let Ok(bootstrap_path) = write_asset(base, "bash-bootstrap.sh", &bootstrap) else {
        return PreparedShellIntegration::default();
    };
    PreparedShellIntegration {
        args: vec!["--rcfile".to_owned(), bootstrap_path.display().to_string()],
        env: integration_env(),
        active: true,
    }
}

fn prepare_zsh(base: &Path) -> PreparedShellIntegration {
    let zdotdir = base.join("zsh");
    let Ok(helper) = write_asset(base, "zsh.zsh", ZSH_HELPER) else {
        return PreparedShellIntegration::default();
    };
    if write_asset(&zdotdir, ".zshenv", ZSH_BOOTSTRAP_ENV).is_err()
        || write_asset(
            &zdotdir,
            ".zshrc",
            &ZSH_BOOTSTRAP_RC.replace(HELPER_PLACEHOLDER, &helper.display().to_string()),
        )
        .is_err()
    {
        return PreparedShellIntegration::default();
    }
    PreparedShellIntegration {
        args: Vec::new(),
        env: vec![
            ("ZDOTDIR".to_owned(), zdotdir.display().to_string()),
            ("ENGINE_TERMINAL_INTEGRATION".to_owned(), "1".to_owned()),
        ],
        active: true,
    }
}

fn prepare_fish(base: &Path) -> PreparedShellIntegration {
    let Ok(helper) = write_asset(base, "fish.fish", FISH_HELPER) else {
        return PreparedShellIntegration::default();
    };
    PreparedShellIntegration {
        args: vec![
            "--init-command".to_owned(),
            format!(
                "source '{}'",
                escape_single_quotes(&helper.display().to_string())
            ),
        ],
        env: integration_env(),
        active: true,
    }
}

fn integration_env() -> Vec<(String, String)> {
    vec![("ENGINE_TERMINAL_INTEGRATION".to_owned(), "1".to_owned())]
}

/// Write an embedded asset to `dir/name` atomically (temp file in the same
/// directory plus rename) so a concurrently starting shell never observes a
/// partially written helper.
fn write_asset(dir: &Path, name: &str, contents: &str) -> Result<PathBuf, EngineError> {
    fs::create_dir_all(dir)?;
    let path = dir.join(name);
    let temp = dir.join(format!("{name}.tmp-{}", Uuid::new_v4()));
    fs::write(&temp, contents)?;
    fs::rename(&temp, &path)?;
    Ok(path)
}

fn escape_single_quotes(value: &str) -> String {
    value.replace('\'', "'\\''")
}
