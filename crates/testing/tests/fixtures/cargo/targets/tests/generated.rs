macro_rules! declare_generated {
    ($name:ident) => {
        #[test]
        fn $name() {}
    };
}

declare_generated!(generated_test);
