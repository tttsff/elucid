pub fn root_value() -> u32 {
    included::included_value() + excluded::excluded_value()
}

#[test]
fn root_test() {
    assert!(root_value() >= 2);
}
