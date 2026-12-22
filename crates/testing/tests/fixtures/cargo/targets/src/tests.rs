pub fn helper() -> i32 {
    7
}

#[test]
fn tests_inner() {
    assert_eq!(helper(), 7);
}

#[tokio::test]
async fn async_inner() {
    assert_eq!(helper(), 7);
}

#[test]
#[ignore = "requires network"]
fn ignored_test() {}

macro_rules! declare_generated {
    ($name:ident) => {
        #[test]
        fn $name() {}
    };
}

declare_generated!(macro_generated);
