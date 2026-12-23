pub fn value() -> i32 {
    42
}

macro_rules! generated_test {
    ($name:ident) => {
        #[test]
        fn $name() {
            assert_eq!(value(), 42);
        }
    };
}

generated_test!(macro_generated_only);
