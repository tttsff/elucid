#[test]
fn lib_pass() {}

#[test]
fn shared_failure() {
    println!("error: child process exited abnormally");
    println!("failures:");
    println!("test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s");
    panic!("lib failure from shared_failure");
}

#[test]
#[ignore = "requires network"]
fn ignored_test() {}
