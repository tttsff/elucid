use engine_elucid::{ElucidControlPlane, ElucidTargetProvider};

#[test]
fn targets_require_isolation_and_tasks_require_approval() {
    let mut control = ElucidControlPlane::new();
    assert!(
        control
            .register_target("host", ElucidTargetProvider::Ssh, false)
            .is_err()
    );
    control
        .register_target("isolated", ElucidTargetProvider::Ssh, true)
        .unwrap();
    let task = control.create_task("isolated", "inspect").unwrap();
    assert!(control.decide_approval(&task.id, "screen", true).is_err());
    control.request_approval(&task.id, "screen").unwrap();
    control.decide_approval(&task.id, "screen", true).unwrap();
    assert!(control.audit().len() >= 3);
}
