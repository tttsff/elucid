use engine_languages::lsp::rpc::{MessageClass, classify_message, is_response_for};
use serde_json::json;

#[test]
fn editor_protocol_classifies_mixed_batch_and_rejects_malformed_messages() {
    let batch = json!([
        {"jsonrpc":"2.0","id":"call-1","method":"textDocument/hover","params":{}},
        {"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{}},
        {"jsonrpc":"2.0","id":7,"result":{"capabilities":{}}}
    ]);
    let MessageClass::Batch(items) = classify_message(&batch).unwrap() else {
        panic!("expected batch")
    };
    assert_eq!(items.len(), 3);
    assert!(matches!(items[0], MessageClass::Request));
    assert!(matches!(items[1], MessageClass::Notification));
    assert!(matches!(items[2], MessageClass::Response));
    assert!(classify_message(&json!({"jsonrpc":"2.0","id":1,"result":null,"error":{}})).is_err());
    assert!(classify_message(&json!({"jsonrpc":"1.0","method":"x"})).is_err());
}

#[test]
fn editor_protocol_matches_ids_without_cross_type_aliasing() {
    let response = json!({"jsonrpc":"2.0","id":"42","result":null});
    assert!(is_response_for(&response, &json!("42")));
    assert!(!is_response_for(&response, &json!(42)));
    assert!(!is_response_for(
        &json!({"jsonrpc":"2.0","id":42,"method":"x"}),
        &json!(42)
    ));
}
