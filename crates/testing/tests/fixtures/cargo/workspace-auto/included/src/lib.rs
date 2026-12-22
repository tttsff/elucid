pub fn included_value() -> u32 {
    nested::nested_value()
}

#[test]
fn included_test() {
    assert_eq!(included_value(), 1);
}
