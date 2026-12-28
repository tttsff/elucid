use engine_noca::computer_use::{
    NocaOperation, NocaOperationRequest, NocaOperationResult, NocaRuntime,
};
use engine_noca::{NocaControlPlane, NocaTargetProvider};
use serde_json::json;

struct MockRuntime;

impl NocaRuntime for MockRuntime {
    fn execute(
        &self,
        request: &NocaOperationRequest,
    ) -> Result<NocaOperationResult, engine_noca::NocaError> {
        Ok(NocaOperationResult {
            ok: true,
            output: json!({ "operation": request.operation }),
            error: None,
        })
    }
}

#[test]
fn terppilot_style_operations_require_approval_and_write_audit() {
    let mut control = NocaControlPlane::new();
    control
        .register_target("isolated", NocaTargetProvider::Ssh, true)
        .unwrap();
    let task = control.create_task("isolated", "inspect").unwrap();
    let look = NocaOperationRequest {
        operation: NocaOperation::Look,
        payload: json!({}),
    };
    assert!(
        control
            .execute_computer_use(&task.id, look, &MockRuntime)
            .is_ok()
    );

    let act = NocaOperationRequest {
        operation: NocaOperation::Act,
        payload: json!({ "action": "screen" }),
    };
    assert!(
        control
            .execute_computer_use(&task.id, act.clone(), &MockRuntime)
            .is_err()
    );
    control.request_approval(&task.id, "screen").unwrap();
    control.decide_approval(&task.id, "screen", true).unwrap();
    assert!(
        control
            .execute_computer_use(&task.id, act, &MockRuntime)
            .is_ok()
    );

    let stop = NocaOperationRequest {
        operation: NocaOperation::Stop,
        payload: json!({}),
    };
    assert!(
        control
            .execute_computer_use(&task.id, stop, &MockRuntime)
            .is_ok()
    );
    assert_eq!(
        control.task(&task.id).unwrap().state,
        engine_noca::NocaTaskState::Cancelled
    );
    assert!(
        control
            .audit()
            .iter()
            .any(|entry| entry.kind == "computer_use_act")
    );
}
