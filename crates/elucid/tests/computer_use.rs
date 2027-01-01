use engine_elucid::computer_use::{
    ElucidOperation, ElucidOperationRequest, ElucidOperationResult, ElucidRuntime,
};
use engine_elucid::{ElucidControlPlane, ElucidTargetProvider};
use serde_json::json;

struct MockRuntime;

impl ElucidRuntime for MockRuntime {
    fn execute(
        &self,
        request: &ElucidOperationRequest,
    ) -> Result<ElucidOperationResult, engine_elucid::ElucidError> {
        Ok(ElucidOperationResult {
            ok: true,
            output: json!({ "operation": request.operation }),
            error: None,
        })
    }
}

#[test]
fn elucid_style_operations_require_approval_and_write_audit() {
    let mut control = ElucidControlPlane::new();
    control
        .register_target("isolated", ElucidTargetProvider::Ssh, true)
        .unwrap();
    let task = control.create_task("isolated", "inspect").unwrap();
    let look = ElucidOperationRequest {
        operation: ElucidOperation::Look,
        payload: json!({}),
    };
    assert!(
        control
            .execute_computer_use(&task.id, look, &MockRuntime)
            .is_ok()
    );

    let act = ElucidOperationRequest {
        operation: ElucidOperation::Act,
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

    let stop = ElucidOperationRequest {
        operation: ElucidOperation::Stop,
        payload: json!({}),
    };
    assert!(
        control
            .execute_computer_use(&task.id, stop, &MockRuntime)
            .is_ok()
    );
    assert_eq!(
        control.task(&task.id).unwrap().state,
        engine_elucid::ElucidTaskState::Cancelled
    );
    assert!(
        control
            .audit()
            .iter()
            .any(|entry| entry.kind == "computer_use_act")
    );
}
