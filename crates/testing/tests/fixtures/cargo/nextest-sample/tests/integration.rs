use nextest_sample::add;

#[test]
fn integration_pass() {
    assert_eq!(add(20, 22), 42);
}

#[test]
#[ignore = "deliberately ignored integration test"]
fn integration_ignored() {
    panic!("an ignored integration test must not run by default");
}
