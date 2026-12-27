use crate::agent::tool_writes_or_executes;
use crate::engine::Engine;
use crate::error::EngineError;
use engine_store::AgentFileChangeRecord;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalDataStatus {
    pub raw_checkpoint_count: usize,
    pub raw_checkpoint_bytes: usize,
    pub keep_raw_file_checkpoints: bool,
}

impl Engine {
    pub fn local_data_status(&self) -> Result<LocalDataStatus, EngineError> {
        let changes = self.agent_store().agent_file_changes_all()?;
        let raw = changes
            .iter()
            .filter(|change| change.before_content.is_some() || change.after_content.is_some())
            .collect::<Vec<_>>();
        let bytes = raw
            .iter()
            .map(|change| {
                change.before_content.as_ref().map_or(0, String::len)
                    + change.after_content.as_ref().map_or(0, String::len)
            })
            .sum();
        Ok(LocalDataStatus {
            raw_checkpoint_count: raw.len(),
            raw_checkpoint_bytes: bytes,
            keep_raw_file_checkpoints: self.inner.workspace.preferences().keep_raw_file_checkpoints,
        })
    }

    pub fn purge_raw_checkpoints(&self) -> Result<usize, EngineError> {
        Ok(self.agent_store().clear_agent_file_change_content()?)
    }
}

pub fn redact_mutating_arguments(tool_name: &str, arguments: &Value) -> Result<Value, EngineError> {
    if !tool_writes_or_executes(tool_name) {
        return Ok(arguments.clone());
    }
    engine_secrets::redact_json_value(arguments)
        .map_err(|error| EngineError::Agent(format!("argument redaction failed: {error}")))
}

pub fn redact_mutating_tool_metadata(metadata: &mut Value) -> Result<(), EngineError> {
    let Some(object) = metadata.as_object_mut() else {
        return Ok(());
    };
    if let Some(call) = object.get_mut("toolCall") {
        if let Some(name) = call.get("name").and_then(Value::as_str).map(str::to_owned) {
            if let Some(arguments) = call.get("arguments").cloned() {
                let redacted = redact_mutating_arguments(&name, &arguments)?;
                call["arguments"] = redacted;
            }
        }
    }
    if let Some(name) = object
        .get("toolName")
        .and_then(Value::as_str)
        .map(str::to_owned)
    {
        for key in ["arguments", "args", "input", "content"] {
            if let Some(value) = object.get(key).cloned() {
                object.insert(key.to_owned(), redact_mutating_arguments(&name, &value)?);
            }
        }
    }
    Ok(())
}

pub fn checkpoint_complete(change: &AgentFileChangeRecord) -> bool {
    match change.action.as_str() {
        "create" => true,
        "delete" => change.before_content.is_some(),
        _ => change.before_content.is_some(),
    }
}
