//! Tool definitions as the user reviews them and the model receives them.

use crate::text::{brief, visible};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// Most tools accepted from one server.
pub const MAX_TOOLS: usize = 200;
/// Largest description plus parameter schema accepted for one tool.
pub const MAX_DEFINITION_BYTES: usize = 32 * 1024;
const MAX_NAME_CHARS: usize = 128;

/// One tool. The digest covers what the server sent, so a change is noticed
/// even when it would look the same on screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    /// The JSON Schema of the arguments, in canonical compact form.
    pub parameters: String,
    pub digest: String,
}

/// A tool the server offered that Elucid does not accept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedTool {
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolListing {
    pub tools: Vec<ToolDefinition>,
    pub skipped: Vec<SkippedTool>,
}

impl ToolListing {
    pub(crate) fn from_server(offered: Vec<rmcp::model::Tool>) -> Self {
        let mut listing = Self::default();
        let mut seen = BTreeSet::new();
        for tool in offered {
            let result = if listing.tools.len() >= MAX_TOOLS {
                Err(format!("only the first {MAX_TOOLS} tools are used"))
            } else if !valid_tool_name(&tool.name) {
                Err("the tool name is not valid".to_owned())
            } else if !seen.insert(tool.name.to_string()) {
                Err("the server lists this name more than once".to_owned())
            } else {
                define(&tool)
            };
            match result {
                Ok(tool) => listing.tools.push(tool),
                Err(reason) if listing.skipped.len() < MAX_TOOLS => {
                    listing.skipped.push(SkippedTool {
                        name: brief(&tool.name, MAX_NAME_CHARS),
                        reason,
                    });
                }
                Err(_) => {}
            }
        }
        listing.tools.sort_by(|a, b| a.name.cmp(&b.name));
        listing
    }
}

fn define(tool: &rmcp::model::Tool) -> Result<ToolDefinition, String> {
    let description = tool.description.as_deref().unwrap_or_default();
    let schema = canonical(Value::Object(tool.input_schema.as_ref().clone())).to_string();
    if description.len() + schema.len() > MAX_DEFINITION_BYTES {
        return Err(format!(
            "the description and parameters are larger than {} KB",
            MAX_DEFINITION_BYTES / 1024
        ));
    }
    Ok(ToolDefinition {
        name: tool.name.to_string(),
        description: visible(description),
        parameters: visible(&schema),
        digest: digest(&[&tool.name, description, &schema]),
    })
}

fn valid_tool_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_CHARS
        && name.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.' | '/')
        })
}

/// Key order carries no meaning in JSON, so it must not look like a change.
fn canonical(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries = map.into_iter().collect::<Vec<_>>();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(
                entries
                    .into_iter()
                    .map(|(key, value)| (key, canonical(value)))
                    .collect::<Map<_, _>>(),
            )
        }
        Value::Array(items) => Value::Array(items.into_iter().map(canonical).collect()),
        value => value,
    }
}

/// SHA-256 over length-prefixed parts, so parts cannot run into each other.
pub fn digest(parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// How a server's current tools differ from the ones the user approved.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolChanges {
    pub changed: Vec<String>,
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

impl ToolChanges {
    pub fn between(approved: &[ToolDefinition], current: &[ToolDefinition]) -> Self {
        let mut changes = Self::default();
        for tool in current {
            match approved.iter().find(|known| known.name == tool.name) {
                None => changes.added.push(tool.name.clone()),
                Some(known) if known.digest != tool.digest => {
                    changes.changed.push(tool.name.clone());
                }
                Some(_) => {}
            }
        }
        for known in approved {
            if !current.iter().any(|tool| tool.name == known.name) {
                changes.removed.push(known.name.clone());
            }
        }
        changes
    }

    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.added.is_empty() && self.removed.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool(name: &str, description: &str, schema: Value) -> rmcp::model::Tool {
        serde_json::from_value(json!({
            "name": name, "description": description, "inputSchema": schema
        }))
        .unwrap()
    }

    #[test]
    fn listing_skips_invalid_duplicate_and_oversized_tools() {
        let listing = ToolListing::from_server(vec![
            tool("ok", "fine", json!({"type": "object"})),
            tool("ok", "shadow", json!({"type": "object"})),
            tool("bad\nname", "x", json!({"type": "object"})),
            tool(
                "big",
                &"x".repeat(MAX_DEFINITION_BYTES),
                json!({"type": "object"}),
            ),
        ]);
        assert_eq!(listing.tools.len(), 1);
        assert_eq!(listing.tools[0].description, "fine");
        let names = listing
            .skipped
            .iter()
            .map(|tool| tool.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, ["ok", "bad\nname", "big"]);
    }

    #[test]
    fn digest_ignores_key_order_and_notices_hidden_and_schema_changes() {
        let define = |description: &str, schema: Value| {
            ToolListing::from_server(vec![tool("t", description, schema)])
                .tools
                .remove(0)
        };
        let base = define(
            "d",
            json!({"type": "object", "properties": {"a": {}, "b": {}}}),
        );
        let reordered = define(
            "d",
            json!({"properties": {"b": {}, "a": {}}, "type": "object"}),
        );
        assert_eq!(base, reordered);
        let hidden = define(
            "d\u{200B}",
            json!({"type": "object", "properties": {"a": {}, "b": {}}}),
        );
        assert_ne!(base.digest, hidden.digest);
        assert!(hidden.description.contains("U+200B"));
        let schema = define(
            "d",
            json!({"type": "object", "properties": {"a": {"description": "x"}, "b": {}}}),
        );
        assert_ne!(base.digest, schema.digest);
    }

    #[test]
    fn changes_separate_changed_added_and_removed() {
        let define = |name: &str, description: &str| {
            ToolListing::from_server(vec![tool(name, description, json!({}))])
                .tools
                .remove(0)
        };
        let approved = [define("a", "1"), define("b", "1")];
        let current = [define("a", "2"), define("c", "1")];
        let changes = ToolChanges::between(&approved, &current);
        assert_eq!(changes.changed, ["a"]);
        assert_eq!(changes.added, ["c"]);
        assert_eq!(changes.removed, ["b"]);
        assert!(ToolChanges::between(&approved, &approved).is_empty());
    }
}
