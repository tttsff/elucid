use engine_languages::lsp::rpc::{ServerRequestPolicy, server_request_result};
use serde_json::json;

#[test]
fn read_only_and_editor_pools_share_registration_refusal() {
    for policy in [ServerRequestPolicy::ReadOnly, ServerRequestPolicy::Editor] {
        for method in ["client/registerCapability", "client/unregisterCapability"] {
            let error = server_request_result(method, &json!([]), policy).unwrap_err();
            assert_eq!(error.0, -32601);
            assert!(error.1.contains(method));
        }
        assert!(server_request_result("workspace/applyEdit", &json!([]), policy).is_err());
        assert!(
            server_request_result("window/workDoneProgress/create", &json!([]), policy).is_ok()
        );
    }
}

#[test]
fn workspace_folder_reply_is_bound_to_the_supplied_root() {
    let folders = json!([{"uri":"file:///tmp/project","name":"project"}]);
    let reply = server_request_result(
        "workspace/workspaceFolders",
        &folders,
        ServerRequestPolicy::ReadOnly,
    )
    .unwrap();
    assert_eq!(reply, folders);
}
