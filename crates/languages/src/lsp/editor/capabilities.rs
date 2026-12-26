use serde_json::{Value, json};

/// The exact client capabilities advertised by the phase-4 editor. Keep this
/// object in sync with the capability matrix in the approved design; do not
/// advertise a feature before its parser/application owner exists.
pub fn client_capabilities() -> Value {
    json!({
        "workspace": {
            "applyEdit": false,
            "workspaceFolders": true,
            "configuration": true,
            "workspaceEdit": {
                "documentChanges": true,
                "resourceOperations": [],
                "failureHandling": "abort"
            },
            "symbol": {"dynamicRegistration": false}
        },
        "textDocument": {
            "synchronization": {
                "dynamicRegistration": false,
                "willSave": false,
                "willSaveWaitUntil": false,
                "didSave": true
            },
            "publishDiagnostics": {
                "relatedInformation": true,
                "tagSupport": {"valueSet": [1, 2]},
                "versionSupport": true
            },
            "completion": {
                "dynamicRegistration": false,
                "completionItem": {
                    "snippetSupport": false,
                    "documentationFormat": ["markdown", "plaintext"],
                    "insertReplaceSupport": false,
                    "resolveSupport": {
                        "properties": ["additionalTextEdits", "documentation", "detail"]
                    }
                }
            },
            "hover": {
                "dynamicRegistration": false,
                "contentFormat": ["markdown", "plaintext"]
            },
            "definition": {"dynamicRegistration": false, "linkSupport": true},
            "typeDefinition": {"dynamicRegistration": false, "linkSupport": true},
            "references": {"dynamicRegistration": false},
            "rename": {"dynamicRegistration": false, "prepareSupport": true},
            "documentSymbol": {
                "dynamicRegistration": false,
                "hierarchicalDocumentSymbolSupport": true
            },
            "formatting": {"dynamicRegistration": false},
            "rangeFormatting": {"dynamicRegistration": false},
            "codeAction": {
                "dynamicRegistration": false,
                "disabledSupport": true,
                "dataSupport": false,
                "codeActionLiteralSupport": {
                    "codeActionKind": {
                        "valueSet": [
                            "quickfix",
                            "refactor",
                            "refactor.extract",
                            "refactor.inline",
                            "refactor.rewrite",
                            "source"
                        ]
                    }
                }
            }
        },
        "general": {"positionEncodings": ["utf-16"]},
        "window": {"workDoneProgress": true}
    })
}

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

/// Reject servers that cannot participate in the editor's UTF-16, push-based
/// editing contract. `TextDocumentSyncKind::None` is deliberately unsupported.
pub fn validate_server_capabilities(capabilities: &Value) -> Result<(), String> {
    if let Some(encoding) = capabilities.get("positionEncoding").and_then(Value::as_str)
        && encoding != "utf-16"
    {
        return Err(format!("unsupported LSP position encoding {encoding}"));
    }
    if let Some(encodings) = capabilities
        .pointer("/general/positionEncodings")
        .and_then(Value::as_array)
        && encodings
            .iter()
            .any(|encoding| encoding.as_str() != Some("utf-16"))
    {
        return Err("server does not support UTF-16 positions".to_owned());
    }
    let sync = capabilities.get("textDocumentSync");
    let change = match sync {
        Some(Value::Number(kind)) => kind.as_u64(),
        Some(Value::Object(options)) => options.get("change").and_then(Value::as_u64),
        _ => None,
    };
    match change {
        Some(1 | 2) => Ok(()),
        Some(0) => Err("server advertises TextDocumentSyncKind.None".to_owned()),
        Some(kind) => Err(format!("unsupported LSP text document sync kind {kind}")),
        None => Err("server does not advertise text document synchronization".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_capabilities_preserve_server_and_capability_objects() {
        let (server, capabilities) = initialize_capabilities(&json!({
            "serverInfo": {"name":"peer"},
            "capabilities": {"hoverProvider":true}
        }));
        assert_eq!(server["name"], "peer");
        assert_eq!(capabilities["hoverProvider"], true);
    }

    #[test]
    fn editor_capabilities_are_utf16_push_and_resolve_bounded() {
        let capabilities = client_capabilities();
        assert_eq!(
            capabilities["general"]["positionEncodings"],
            json!(["utf-16"])
        );
        assert_eq!(capabilities["workspace"]["configuration"], true);
        assert_eq!(capabilities["workspace"]["applyEdit"], false);
        assert_eq!(
            capabilities["textDocument"]["completion"]["completionItem"]["resolveSupport"]["properties"],
            json!(["additionalTextEdits", "documentation", "detail"])
        );
        assert_eq!(
            capabilities["textDocument"]["synchronization"]["didSave"],
            true
        );
        assert_eq!(
            capabilities["textDocument"]["codeAction"]["disabledSupport"],
            true
        );
    }

    #[test]
    fn editor_rejects_non_utf16_and_no_sync_servers() {
        assert!(
            validate_server_capabilities(&json!({"positionEncoding":"utf-8","textDocumentSync":1}))
                .is_err()
        );
        assert!(validate_server_capabilities(&json!({"textDocumentSync":0})).is_err());
        assert!(validate_server_capabilities(&json!({"textDocumentSync":2})).is_ok());
        assert!(validate_server_capabilities(&json!({"textDocumentSync":{"change":1}})).is_ok());
    }
}
