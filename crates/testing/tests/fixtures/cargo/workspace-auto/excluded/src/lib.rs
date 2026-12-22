pub fn excluded_value() -> u32 {
    1
}

#[test]
fn excluded_test() {
    assert_eq!(excluded_value(), 1);
}
