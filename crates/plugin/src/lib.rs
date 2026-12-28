//! Plugin manifest, trust registry and least-privilege capability grants.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};
use thiserror::Error;

pub const PLUGIN_MANIFEST_SCHEMA_VERSION: u32 = 1;
pub const MAX_MANIFEST_BYTES: usize = 64 * 1024;

#[derive(Debug, Error)]
pub enum PluginError {
    #[error("invalid plugin manifest: {0}")]
    InvalidManifest(String),
    #[error("plugin registry: {0}")]
    Registry(String),
    #[error("plugin capability: {0}")]
    Capability(String),
    #[error("plugin i/o failed: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PluginCapability {
    Commands,
    Keybindings,
    Status,
    CommandLenses,
    CustomViews,
    TerminalHooks,
    TestEditorExtensions,
}

impl PluginCapability {
    pub const ALL: [Self; 7] = [
        Self::Commands,
        Self::Keybindings,
        Self::Status,
        Self::CommandLenses,
        Self::CustomViews,
        Self::TerminalHooks,
        Self::TestEditorExtensions,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Commands => "commands",
            Self::Keybindings => "keybindings",
            Self::Status => "status",
            Self::CommandLenses => "commandLenses",
            Self::CustomViews => "customViews",
            Self::TerminalHooks => "terminalHooks",
            Self::TestEditorExtensions => "testEditorExtensions",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|capability| capability.as_str() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginCommand {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub program: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginKeybinding {
    pub command: String,
    pub keys: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginView {
    pub id: String,
    pub title: String,
    pub component: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginHook {
    pub event: String,
    pub handler: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginManifest {
    pub schema_version: u32,
    pub id: String,
    pub version: String,
    pub entry: String,
    #[serde(default)]
    pub capabilities: BTreeSet<String>,
    #[serde(default)]
    pub commands: Vec<PluginCommand>,
    #[serde(default)]
    pub keybindings: Vec<PluginKeybinding>,
    #[serde(default)]
    pub views: Vec<PluginView>,
    #[serde(default)]
    pub hooks: Vec<PluginHook>,
}

impl PluginManifest {
    pub fn validate(&self) -> Result<(), PluginError> {
        if self.schema_version != PLUGIN_MANIFEST_SCHEMA_VERSION {
            return Err(PluginError::InvalidManifest(format!(
                "unsupported schema version {}",
                self.schema_version
            )));
        }
        if !valid_id(&self.id) {
            return Err(PluginError::InvalidManifest(
                "plugin id must be 1–64 safe characters".into(),
            ));
        }
        if self.version.is_empty()
            || self.version.len() > 64
            || self.version.chars().any(char::is_control)
        {
            return Err(PluginError::InvalidManifest(
                "plugin version is invalid".into(),
            ));
        }
        validate_relative(&self.entry, "entry")?;
        for capability in &self.capabilities {
            if PluginCapability::from_name(capability).is_none() {
                return Err(PluginError::InvalidManifest(format!(
                    "unknown capability {capability}"
                )));
            }
        }
        let mut command_ids = BTreeSet::new();
        for command in &self.commands {
            if !valid_id(&command.id) || command.title.trim().is_empty() {
                return Err(PluginError::InvalidManifest(
                    "command id/title is invalid".into(),
                ));
            }
            if let Some(program) = &command.program {
                if program.trim().is_empty() || program.chars().any(char::is_control) {
                    return Err(PluginError::InvalidManifest(
                        "command program is invalid".into(),
                    ));
                }
            }
            if !command_ids.insert(command.id.clone()) {
                return Err(PluginError::InvalidManifest(format!(
                    "duplicate command {}",
                    command.id
                )));
            }
        }
        for binding in &self.keybindings {
            if !command_ids.contains(&binding.command)
                || binding.keys.trim().is_empty()
                || binding.keys.chars().any(char::is_control)
            {
                return Err(PluginError::InvalidManifest(
                    "keybinding refers to an unknown command or has invalid keys".into(),
                ));
            }
        }
        let mut view_ids = BTreeSet::new();
        for view in &self.views {
            if !valid_id(&view.id) || view.title.trim().is_empty() {
                return Err(PluginError::InvalidManifest(
                    "view id/title is invalid".into(),
                ));
            }
            validate_relative(&view.component, "view component")?;
            if !view_ids.insert(view.id.clone()) {
                return Err(PluginError::InvalidManifest(format!(
                    "duplicate view {}",
                    view.id
                )));
            }
        }
        for hook in &self.hooks {
            if hook.event.trim().is_empty() || hook.handler.trim().is_empty() {
                return Err(PluginError::InvalidManifest(
                    "hook event/handler is empty".into(),
                ));
            }
            validate_relative(&hook.handler, "hook handler")?;
        }
        Ok(())
    }
}

pub fn parse_manifest(bytes: &[u8]) -> Result<PluginManifest, PluginError> {
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(PluginError::InvalidManifest(format!(
            "manifest exceeds {MAX_MANIFEST_BYTES} bytes"
        )));
    }
    let manifest: PluginManifest = serde_json::from_slice(bytes)
        .map_err(|error| PluginError::InvalidManifest(error.to_string()))?;
    manifest.validate()?;
    Ok(manifest)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PluginState {
    Disabled,
    Trusted,
    Enabled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginRegistration {
    pub manifest: PluginManifest,
    pub state: PluginState,
    pub granted: BTreeSet<PluginCapability>,
    #[serde(default)]
    pub root: std::path::PathBuf,
}

#[derive(Debug, Default)]
pub struct PluginRegistry {
    plugins: BTreeMap<String, PluginRegistration>,
}

impl PluginRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, manifest: PluginManifest) -> Result<(), PluginError> {
        self.register_at(manifest, std::path::PathBuf::from("."))
    }

    pub fn register_at(
        &mut self,
        manifest: PluginManifest,
        root: std::path::PathBuf,
    ) -> Result<(), PluginError> {
        manifest.validate()?;
        if self.plugins.contains_key(&manifest.id) {
            return Err(PluginError::Registry(format!(
                "plugin {} is already registered",
                manifest.id
            )));
        }
        self.plugins.insert(
            manifest.id.clone(),
            PluginRegistration {
                manifest,
                state: PluginState::Disabled,
                granted: BTreeSet::new(),
                root,
            },
        );
        Ok(())
    }

    pub fn trust(
        &mut self,
        id: &str,
        granted: BTreeSet<PluginCapability>,
    ) -> Result<(), PluginError> {
        let registration = self
            .plugins
            .get_mut(id)
            .ok_or_else(|| PluginError::Registry(format!("unknown plugin {id}")))?;
        if registration.state == PluginState::Enabled {
            return Err(PluginError::Registry(format!(
                "plugin {id} must be disabled before changing trust"
            )));
        }
        for capability in &granted {
            if !registration
                .manifest
                .capabilities
                .contains(capability.as_str())
            {
                return Err(PluginError::Capability(format!(
                    "plugin {id} did not declare {}",
                    capability.as_str()
                )));
            }
        }
        registration.granted = granted;
        registration.state = PluginState::Trusted;
        Ok(())
    }

    pub fn enable(&mut self, id: &str) -> Result<(), PluginError> {
        let registration = self
            .plugins
            .get_mut(id)
            .ok_or_else(|| PluginError::Registry(format!("unknown plugin {id}")))?;
        if registration.state != PluginState::Trusted {
            return Err(PluginError::Registry(format!(
                "plugin {id} must be trusted before enablement"
            )));
        }
        registration.state = PluginState::Enabled;
        Ok(())
    }

    pub fn disable(&mut self, id: &str) -> Result<(), PluginError> {
        let registration = self
            .plugins
            .get_mut(id)
            .ok_or_else(|| PluginError::Registry(format!("unknown plugin {id}")))?;
        registration.state = PluginState::Disabled;
        registration.granted.clear();
        Ok(())
    }

    pub fn revoke(&mut self, id: &str) -> Result<(), PluginError> {
        self.disable(id)
    }

    pub fn can(&self, id: &str, capability: PluginCapability) -> bool {
        self.plugins.get(id).is_some_and(|registration| {
            registration.state == PluginState::Enabled
                && registration.granted.contains(&capability)
                && registration
                    .manifest
                    .capabilities
                    .contains(capability.as_str())
        })
    }

    pub fn get(&self, id: &str) -> Option<&PluginRegistration> {
        self.plugins.get(id)
    }

    pub fn list(&self) -> impl Iterator<Item = &PluginRegistration> {
        self.plugins.values()
    }
}

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .next()
            .is_some_and(|character| character.is_ascii_alphanumeric())
        && value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
        })
}

fn validate_relative(value: &str, label: &str) -> Result<(), PluginError> {
    let path = Path::new(value);
    if value.is_empty()
        || path.is_absolute()
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_) | Component::CurDir))
    {
        return Err(PluginError::InvalidManifest(format!(
            "{label} must be a safe relative path"
        )));
    }
    Ok(())
}
