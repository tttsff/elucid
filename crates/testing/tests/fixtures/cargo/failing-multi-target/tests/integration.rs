#[test]
fn integration_after_lib_failure() {
    assert_eq!(failing_multi_target::add(2, 2), 4);
}
