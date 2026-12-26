//! Shared JSON-RPC message and server-request rules for editor and read-only
//! LSP clients. Framing stays in `protocol.rs`; this module owns semantics.

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerRequestPolicy {
    Editor,
    ReadOnly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageClass {
    Request,
    Notification,
    Response,
    Batch(Vec<Value>),
}

/// Classify one JSON-RPC value without trusting the webview or a server.
/// Requests and notifications must carry `jsonrpc: "2.0"` and a method;
/// responses must carry an id and exactly one of `result` or `error`.
pub fn classify_message(value: &Value) -> Result<MessageClass, String> {
    if let Value::Array(items) = value {
        if items.is_empty() {
            return Err("JSON-RPC batch must not be empty".to_owned());
        }
        for item in items {
            if item.is_array() {
                return Err("nested JSON-RPC batches are not allowed".to_owned());
            }
            classify_message(item)?;
        }
        return Ok(MessageClass::Batch(items.clone()));
    }
    let object = value
        .as_object()
        .ok_or_else(|| "JSON-RPC message must be an object or batch".to_owned())?;
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err("JSON-RPC version must be 2.0".to_owned());
    }
    if let Some(method) = object.get("method") {
        if !method.is_string() {
            return Err("JSON-RPC method must be a string".to_owned());
        }
        return if object.contains_key("id") {
            Ok(MessageClass::Request)
        } else {
            Ok(MessageClass::Notification)
        };
    }
    if !object.contains_key("id") {
        return Err("JSON-RPC response is missing id".to_owned());
    }
    let has_result = object.contains_key("result");
    let has_error = object.contains_key("error");
    if has_result == has_error {
        return Err("JSON-RPC response must contain exactly one of result/error".to_owned());
    }
    Ok(MessageClass::Response)
}

/// JSON-RPC ids are compared by their actual JSON value; numeric and string
/// ids are deliberately not coerced into one another.
pub fn ids_equal(left: &Value, right: &Value) -> bool {
    left == right
}

pub fn is_response_for(message: &Value, expected_id: &Value) -> bool {
    matches!(classify_message(message), Ok(MessageClass::Response))
        && message
            .get("id")
            .is_some_and(|id| ids_equal(id, expected_id))
}

/// The only server-initiated requests currently understood by either pool.
/// Capability registration is refused in both pools; editor-specific handling
/// can be added without changing the read-only method allowlist.
pub fn server_request_result(
    method: &str,
    workspace_folders: &Value,
    policy: ServerRequestPolicy,
) -> Result<Value, (i64, String)> {
    server_request_result_with_params(method, &Value::Null, workspace_folders, policy)
}

/// Handle a server-initiated request without trusting its params. Configuration
/// replies are safe nulls and are bounded by the same fixed item limit in both
/// editor and read-only pools.
pub fn server_request_result_with_params(
    method: &str,
    params: &Value,
    workspace_folders: &Value,
    _policy: ServerRequestPolicy,
) -> Result<Value, (i64, String)> {
    match method {
        "window/workDoneProgress/create" => Ok(Value::Null),
        "workspace/workspaceFolders" => Ok(workspace_folders.clone()),
        "workspace/configuration" => {
            let items = params.get("items").and_then(Value::as_array).ok_or((
                -32602,
                "workspace/configuration requires an items array".to_owned(),
            ))?;
            if items.len() > 64 {
                return Err((
                    -32602,
                    "workspace/configuration item limit exceeded".to_owned(),
                ));
            }
            Ok(Value::Array(vec![Value::Null; items.len()]))
        }
        "client/registerCapability" | "client/unregisterCapability" => Err((
            -32601,
            format!("Elucid refuses LSP capability registration {method}"),
        )),
        _ => Err((-32601, format!("Elucid refuses LSP request {method}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn classifies_requests_notifications_responses_and_batches() {
        assert_eq!(
            classify_message(&json!({"jsonrpc":"2.0","id":1,"method":"x"})).unwrap(),
            MessageClass::Request
        );
        assert_eq!(
            classify_message(&json!({"jsonrpc":"2.0","method":"x"})).unwrap(),
            MessageClass::Notification
        );
        assert_eq!(
            classify_message(&json!({"jsonrpc":"2.0","id":"a","result":null})).unwrap(),
            MessageClass::Response
        );
        assert!(matches!(
            classify_message(
                &json!([{"jsonrpc":"2.0","method":"x"}, {"jsonrpc":"2.0","id":2,"result":null}])
            )
            .unwrap(),
            MessageClass::Batch(_)
        ));
        assert!(classify_message(&json!([])).is_err());
        assert!(classify_message(&json!({"jsonrpc":"2.0","id":1})).is_err());
        assert!(classify_message(&json!([[{"jsonrpc":"2.0","method":"x"}]])).is_err());
    }

    #[test]
    fn response_ids_do_not_coerce_string_and_number() {
        let numeric = json!({"jsonrpc":"2.0","id":1,"result":null});
        let string = json!({"jsonrpc":"2.0","id":"1","result":null});
        assert!(is_response_for(&numeric, &json!(1)));
        assert!(!is_response_for(&numeric, &json!("1")));
        assert!(is_response_for(&string, &json!("1")));
        assert!(!is_response_for(&string, &json!(1)));
    }

    #[test]
    fn configuration_replies_are_safe_and_bounded() {
        let params = json!({"items":[{"section":"a"},{"section":"b"}]});
        assert_eq!(
            server_request_result_with_params(
                "workspace/configuration",
                &params,
                &json!([]),
                ServerRequestPolicy::Editor,
            )
            .unwrap(),
            json!([null, null])
        );
        assert!(
            server_request_result_with_params(
                "workspace/configuration",
                &json!({"items": []}),
                &json!([]),
                ServerRequestPolicy::ReadOnly,
            )
            .is_ok()
        );
        assert!(
            server_request_result_with_params(
                "workspace/configuration",
                &json!({"items": vec![Value::Null; 65]}),
                &json!([]),
                ServerRequestPolicy::Editor,
            )
            .is_err()
        );
    }

    #[test]
    fn registrations_are_refused_for_both_policies() {
        for policy in [ServerRequestPolicy::Editor, ServerRequestPolicy::ReadOnly] {
            assert!(
                server_request_result("client/registerCapability", &json!([]), policy).is_err()
            );
            assert!(
                server_request_result("client/unregisterCapability", &json!([]), policy).is_err()
            );
            assert!(
                server_request_result(
                    "workspace/workspaceFolders",
                    &json!([{"uri":"file:///tmp"}]),
                    policy
                )
                .is_ok()
            );
        }
    }
}
