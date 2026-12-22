//! Workspace root package used to exercise root-package discovery.

pub fn root_value() -> u32 {
    3
}

#[test]
fn root_test() {
    assert_eq!(root_value(), 3);
}
