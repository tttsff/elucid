pub fn nested_value() -> u32 {
    1
}

#[test]
fn nested_test() {
    assert_eq!(nested_value(), 1);
}
