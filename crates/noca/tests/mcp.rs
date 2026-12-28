use engine_noca::computer_use::{NocaOperationResult, NocaRuntime};
use engine_noca::{NocaControlPlane, NocaError, NocaMcpServer, NocaTargetProvider};
use serde_json::json;

struct MockRuntime;

impl NocaRuntime for MockRuntime {
    fn execute(
        &self,
        _request: &engine_noca::NocaOperationRequest,
    ) -> Result<NocaOperationResult, NocaError> {
        Ok(NocaOperationResult {
            ok: true,
            output: json!({ "echo": true }),
            error: None,
        })
    }
}

fn approved_task() -> (NocaControlPlane, String) {
    let mut control = NocaControlPlane::new();
    control
        .register_target("isolated", NocaTargetProvider::Ssh, true)
        .unwrap();
    let task = control.create_task("isolated", "demo").unwrap();
    control.request_approval(&task.id, "screen").unwrap();
    control.decide_approval(&task.id, "screen", true).unwrap();
    (control, task.id)
}

#[test]
fn mcp_initialize_and_tools_list() {
    let (mut control, _) = approved_task();
    let response = NocaMcpServer::handle_json_rpc(
        &json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        &mut control,
        &MockRuntime,
    );
    assert_eq!(response["result"]["protocolVersion"], "2024-11-05");
    let response = NocaMcpServer::handle_json_rpc(
        &json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        &mut control,
        &MockRuntime,
    );
    assert!(response["result"]["tools"].as_array().unwrap().len() >= 5);
}

#[test]
fn mcp_act_returns_observation_after_action() {
    let (mut control, task_id) = approved_task();
    let response = NocaMcpServer::handle_json_rpc(
        &json!({
            "jsonrpc":"2.0", "id":3, "method":"tools/call",
            "params": {"name":"noca_act", "arguments":{"taskId":task_id,"payload":{"action":"screen"}}}
        }),
        &mut control,
        &MockRuntime,
    );
    assert_eq!(response["result"]["ok"], true);
    assert!(
        response["result"]["observation"]
            .as_str()
            .unwrap()
            .contains("AFTER THE ACTION")
    );
}
