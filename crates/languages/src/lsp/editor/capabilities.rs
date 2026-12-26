use serde_json::Value;

/// Extract the two pieces of initialize data exposed by the editor actor.
/// The raw capability object is retained so later tasks can add typed feature
/// gates without changing the wire contract.
pub fn initialize_capabilities(result: &Value) -> (Value, Value) {
    (
        result.get("serverInfo").cloned().unwrap_or(Value::Null),
        result
            .get("capabilities")
            .cloned()
            .unwrap_or_else(|| Value::Object(Default::default())),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn initialize_capabilities_preserve_server_and_capability_objects() {
        let (server, capabilities) = initialize_capabilities(&json!({
            "serverInfo": {"name":"peer"},
            "capabilities": {"hoverProvider":true}
        }));
        assert_eq!(server["name"], "peer");
        assert_eq!(capabilities["hoverProvider"], true);
    }
}
