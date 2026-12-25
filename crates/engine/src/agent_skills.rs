//! Read-only Agent Skills tool and user activation delivery.

use crate::agent::{
    AgentToolContext, ToolOutcome, ToolStatus, optional_usize_argument, tool_error,
};
use crate::engine::Engine;
use crate::error::EngineError;
use crate::skills::{AgentSkillDelivery, AgentSkillResourceDelivery};
use engine_store::AgentMessageRecord;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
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

fn record_metadata(record: &AgentMessageRecord) -> Value {
    serde_json::from_str::<Value>(record.metadata.as_deref().unwrap_or("null"))
        .unwrap_or(Value::Null)
}

fn active_prior_block_metadata(
    metadata: &Value,
    key: &str,
    body_digest: &str,
    manifest_digest: &str,
) -> bool {
    let Some(block) = metadata.get("skillBlock") else {
        return false;
    };
    let active = match block.get("contextStatus").and_then(Value::as_str) {
        Some("active") => true,
        Some(_) => false,
        None => metadata.get("contextStatus").and_then(Value::as_str) == Some("active"),
    };
    active
        && block.get("resourceRead").is_none()
        && block.get("key").and_then(Value::as_str) == Some(key)
        && block.get("bodyDigest").and_then(Value::as_str) == Some(body_digest)
        && block.get("manifestDigest").and_then(Value::as_str) == Some(manifest_digest)
}

fn active_prior_block(
    record: &AgentMessageRecord,
    key: &str,
    body_digest: &str,
    manifest_digest: &str,
) -> bool {
    active_prior_block_metadata(&record_metadata(record), key, body_digest, manifest_digest)
}

fn metadata_block_id(record: &AgentMessageRecord) -> Option<String> {
    let metadata =
        serde_json::from_str::<Value>(record.metadata.as_deref().unwrap_or("null")).ok()?;
    metadata
        .pointer("/skillBlock/blockId")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn duplicate_skill_reference(
    delivery: &AgentSkillDelivery,
    existing: &AgentMessageRecord,
) -> Value {
    let metadata = serde_json::from_str::<Value>(existing.metadata.as_deref().unwrap_or("null"))
        .unwrap_or(Value::Null);
    let block_id = metadata
        .pointer("/skillBlock/blockId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    json!({
        "skillReference": {
            "blockId": block_id,
            "key": delivery.key,
            "name": delivery.name,
            "actor": "model",
            "manifestDigest": delivery.manifest_digest,
            "bodyDigest": delivery.body_digest,
            "baseDirectory": delivery.base_directory,
            "specSnapshot": engine_skills::SPEC_SNAPSHOT_COMMIT,
            "contextStatus": "active",
            "duplicateOf": block_id,
        }
    })
}

fn evidence_status_and_reason(metadata: &Value, block: &Value) -> (String, Option<String>) {
    let status = block
        .get("contextStatus")
        .and_then(Value::as_str)
        .or_else(|| metadata.get("contextStatus").and_then(Value::as_str))
        .unwrap_or("active")
        .to_owned();
    let reason = block
        .get("inactiveReason")
        .and_then(Value::as_str)
        .or_else(|| metadata.get("inactiveReason").and_then(Value::as_str))
        .or_else(|| metadata.get("budgetReason").and_then(Value::as_str))
        .map(str::to_owned);
    (status, reason)
}

fn evidence_entry(
    record: &AgentMessageRecord,
    metadata: &Value,
    block: &Value,
    resource_reads: Vec<Value>,
    deduplicated: bool,
) -> Value {
    let (status, reason) = evidence_status_and_reason(metadata, block);
    json!({
        "recordId": record.id,
        "role": record.role,
        "turnId": metadata.get("turnId"),
        "blockId": block.get("blockId"),
        "key": block.get("key"),
        "name": block.get("name"),
        "actor": block.get("actor"),
        "manifestDigest": block.get("manifestDigest"),
        "bodyDigest": block.get("bodyDigest"),
        "baseDirectory": block.get("baseDirectory"),
        "specSnapshot": block.get("specSnapshot").cloned().unwrap_or_else(|| json!(engine_skills::SPEC_SNAPSHOT_COMMIT)),
        "resourceReads": resource_reads,
        "status": status,
        "reason": reason,
        "deduplicated": deduplicated,
        "duplicateOf": block.get("duplicateOf"),
    })
}

/// Build the durable skill seam on the user row for this turn. Current-turn
/// rows are included directly; prior rows are included when assembly changed
/// their present/dropped state. A deduplicated user request is represented by
/// a synthetic reference to the existing active full-body block.
pub(crate) fn skill_turn_evidence(
    records: &[AgentMessageRecord],
    requested: &[AgentSkillDelivery],
    current_turn_id: &str,
    metadata_updates: &[(String, Value)],
) -> Value {
    let updates = metadata_updates
        .iter()
        .map(|(id, metadata)| (id.as_str(), metadata))
        .collect::<BTreeMap<_, _>>();
    let effective_metadata = |record: &AgentMessageRecord| -> Value {
        match updates.get(record.id.as_str()) {
            Some(metadata) => (*metadata).clone(),
            None => record_metadata(record),
        }
    };
    let mut entries = Vec::new();

    for record in records {
        let metadata = effective_metadata(record);
        let current = metadata.get("turnId").and_then(Value::as_str) == Some(current_turn_id);
        let changed = updates.contains_key(record.id.as_str());
        if !current && !changed {
            continue;
        }
        if let Some(block) = metadata.get("skillBlock") {
            let resource_reads = block
                .get("resourceRead")
                .filter(|read| read.is_object())
                .cloned()
                .into_iter()
                .collect();
            entries.push(evidence_entry(
                record,
                &metadata,
                block,
                resource_reads,
                false,
            ));
        } else if let Some(reference) = metadata.get("skillReference") {
            entries.push(evidence_entry(
                record,
                &metadata,
                reference,
                Vec::new(),
                true,
            ));
        }
    }

    for delivery in requested {
        let has_current_user_row = records.iter().any(|record| {
            let metadata = effective_metadata(record);
            if metadata.get("turnId").and_then(Value::as_str) != Some(current_turn_id) {
                return false;
            }
            let Some(block) = metadata.get("skillBlock") else {
                return false;
            };
            block.get("actor").and_then(Value::as_str) == Some("user")
                && block.get("resourceRead").is_none()
                && block.get("key").and_then(Value::as_str) == Some(delivery.key.as_str())
                && block.get("bodyDigest").and_then(Value::as_str)
                    == Some(delivery.body_digest.as_str())
                && block.get("manifestDigest").and_then(Value::as_str)
                    == Some(delivery.manifest_digest.as_str())
        });
        if has_current_user_row {
            continue;
        }
        let existing = records.iter().find(|record| {
            active_prior_block_metadata(
                &effective_metadata(record),
                &delivery.key,
                &delivery.body_digest,
                &delivery.manifest_digest,
            )
        });
        let existing_metadata = existing.map(&effective_metadata);
        let existing_block = existing_metadata
            .as_ref()
            .and_then(|metadata| metadata.get("skillBlock"));
        let (status, reason) = match (&existing_metadata, existing_block) {
            (Some(metadata), Some(block)) => evidence_status_and_reason(metadata, block),
            _ => ("active".to_owned(), None),
        };
        let block_id = existing_block
            .and_then(|block| block.get("blockId"))
            .cloned()
            .unwrap_or(Value::Null);
        entries.push(json!({
            "recordId": Value::Null,
            "role": "context",
            "turnId": current_turn_id,
            "blockId": block_id,
            "key": delivery.key,
            "name": delivery.name,
            "actor": "user",
            "manifestDigest": delivery.manifest_digest,
            "bodyDigest": delivery.body_digest,
            "baseDirectory": delivery.base_directory,
            "specSnapshot": engine_skills::SPEC_SNAPSHOT_COMMIT,
            "resourceReads": [],
            "status": status,
            "reason": reason,
            "deduplicated": existing.is_some(),
            "duplicateOf": block_id,
        }));
    }

    json!({
        "specSnapshot": engine_skills::SPEC_SNAPSHOT_COMMIT,
        "activations": entries,
    })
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
            Ok(delivery) => {
                let records = match self.agent_store().agent_messages(context.session_id) {
                    Ok(records) => records,
                    Err(error) => {
                        return tool_error("Load skill failed", error.to_string());
                    }
                };
                if let Some(existing) = records.iter().find(|record| {
                    active_prior_block(
                        record,
                        &delivery.key,
                        &delivery.body_digest,
                        &delivery.manifest_digest,
                    )
                }) {
                    let block_id = metadata_block_id(existing).unwrap_or_default();
                    return ToolOutcome {
                        status: ToolStatus::Ok,
                        summary: format!("Skill {} already loaded", delivery.name),
                        content: format!(
                            "Skill {} is already present in this conversation; no duplicate body was loaded. Reference block: {}",
                            delivery.name, block_id
                        ),
                        metadata: duplicate_skill_reference(&delivery, existing),
                    };
                }
                ToolOutcome {
                    status: ToolStatus::Ok,
                    summary: format!("Load skill {}", delivery.name),
                    content: delivery.envelope.text.clone(),
                    metadata: delivery_metadata(&delivery, "model", &block_id),
                }
            }
            Err(error) => tool_error("Load skill failed", error.to_string()),
        }
    }
}
