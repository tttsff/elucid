//! Read-only Agent Skills tool and user activation delivery.

use crate::agent::{
    AgentToolContext, ToolOutcome, ToolStatus, optional_usize_argument, tool_error,
};
use crate::engine::Engine;
use crate::error::EngineError;
use crate::skills::{AgentSkillDelivery, AgentSkillResourceDelivery};
use engine_store::AgentMessageRecord;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;
use uuid::Uuid;

pub(crate) struct AgentUserSkillActivation {
    pub delivery: AgentSkillDelivery,
    pub block_id: String,
}

pub(crate) fn skill_block_metadata(
    key: &str,
    name: &str,
    actor: &str,
    block_id: &str,
    manifest_digest: &str,
    body_digest: &str,
    base_directory: &str,
) -> Value {
    json!({
        "blockId": block_id,
        "key": key,
        "name": name,
        "actor": actor,
        "manifestDigest": manifest_digest,
        "bodyDigest": body_digest,
        "baseDirectory": base_directory,
        "specSnapshot": engine_skills::SPEC_SNAPSHOT_COMMIT,
        "contextStatus": "active",
    })
}

fn delivery_metadata(delivery: &AgentSkillDelivery, actor: &str, block_id: &str) -> Value {
    json!({"skillBlock": skill_block_metadata(
        &delivery.key,
        &delivery.name,
        actor,
        block_id,
        &delivery.manifest_digest,
        &delivery.body_digest,
        &delivery.base_directory,
    )})
}

fn resource_metadata(delivery: &AgentSkillResourceDelivery, block_id: &str) -> Value {
    let mut metadata = skill_block_metadata(
        &delivery.key,
        &delivery.name,
        "model",
        block_id,
        &delivery.manifest_digest,
        &delivery.body_digest,
        &delivery.base_directory,
    );
    metadata["resourceRead"] = json!({
        "path": delivery.resource_path,
        "size": delivery.size,
        "offset": delivery.page.offset,
        "digest": delivery.digest,
        "page": delivery.page.page.chars().count(),
        "totalScalars": delivery.page.total_scalars,
        "nextOffset": delivery.page.next_offset,
    });
    json!({"skillBlock": metadata})
}

fn active_prior_block(
    record: &AgentMessageRecord,
    key: &str,
    body_digest: &str,
    manifest_digest: &str,
) -> bool {
    let Ok(metadata) = serde_json::from_str::<Value>(record.metadata.as_deref().unwrap_or("null"))
    else {
        return false;
    };
    let Some(block) = metadata.get("skillBlock") else {
        return false;
    };
    let active = block.get("contextStatus").and_then(Value::as_str) == Some("active")
        || metadata.get("contextStatus").and_then(Value::as_str) == Some("active");
    active
        && block.get("key").and_then(Value::as_str) == Some(key)
        && block.get("bodyDigest").and_then(Value::as_str) == Some(body_digest)
        && block.get("manifestDigest").and_then(Value::as_str) == Some(manifest_digest)
}

impl Engine {
    /// Validate user selections against the immutable start-of-turn user
    /// choices, then revalidate and deliver the exact current bytes. A provider-
    /// visible block with the same key/body digest is not duplicated.
    pub(crate) fn agent_user_skill_activations(
        &self,
        root: &Path,
        keys: &[String],
        turn: &crate::agent_context::AgentTurnContext,
        records: &[AgentMessageRecord],
    ) -> Result<(Vec<AgentUserSkillActivation>, Vec<AgentSkillDelivery>), EngineError> {
        let mut seen = BTreeSet::new();
        let mut activations = Vec::new();
        let mut requested = Vec::new();
        for key in keys {
            if !seen.insert(key.clone()) {
                continue;
            }
            if !turn
                .skills
                .overview
                .user_choices
                .iter()
                .any(|choice| choice.key == *key)
            {
                return Err(EngineError::Agent(format!(
                    "skill selection {key} is stale, disabled, untrusted, changed, or not user-invocable; refresh the picker"
                )));
            }
            let delivery = self.activate_agent_skill(root, key)?;
            requested.push(delivery.clone());
            if records.iter().any(|record| {
                active_prior_block(
                    record,
                    &delivery.key,
                    &delivery.body_digest,
                    &delivery.manifest_digest,
                )
            }) {
                continue;
            }
            activations.push(AgentUserSkillActivation {
                delivery,
                block_id: Uuid::new_v4().to_string(),
            });
        }
        Ok((activations, requested))
    }

    pub(crate) async fn agent_skill_tool(
        &self,
        context: &AgentToolContext<'_>,
        _call_id: &str,
        arguments: &Value,
    ) -> ToolOutcome {
        let Some(key) = arguments
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
        else {
            return tool_error("Load skill", "skill requires a non-empty id string.");
        };
        if !context
            .turn
            .as_ref()
            .expect("skill tool turn context")
            .skills
            .overview
            .model_catalog
            .iter()
            .any(|entry| entry.key == key)
        {
            return tool_error(
                "Load skill",
                "the skill id is not in this turn's model catalog; refresh the catalog or select it from the picker",
            );
        }
        let block_id = Uuid::new_v4().to_string();
        if let Some(resource) = arguments.get("resource").and_then(Value::as_str) {
            let offset = match optional_usize_argument(arguments, "offset") {
                Ok(offset) => offset.unwrap_or(0),
                Err(message) => return tool_error("Load skill resource", message),
            };
            return match self.read_agent_skill_resource(context.project_root, key, resource, offset)
            {
                Ok(delivery) => ToolOutcome {
                    status: ToolStatus::Ok,
                    summary: format!("Read skill resource {resource}"),
                    content: delivery.envelope.text.clone(),
                    metadata: resource_metadata(&delivery, &block_id),
                },
                Err(error) => tool_error("Load skill resource failed", error.to_string()),
            };
        }
        match self.activate_agent_skill(context.project_root, key) {
            Ok(delivery) => ToolOutcome {
                status: ToolStatus::Ok,
                summary: format!("Load skill {}", delivery.name),
                content: delivery.envelope.text.clone(),
                metadata: delivery_metadata(&delivery, "model", &block_id),
            },
            Err(error) => tool_error("Load skill failed", error.to_string()),
        }
    }
}
