//! Minimal Cargo workspace member with `#[test]`, async test attributes and
//! plain non-test functions (deterministic line numbers for scanner tests).

pub fn helper() -> u32 {
    2
}

#[test]
fn top_level_test() {
    assert_eq!(helper(), 2);
}

#[cfg(test)]
mod tests {
    #[test]
    fn inner() {
        assert_eq!(super::helper(), 2);
    }

    #[tokio::test]
    async fn async_inner() {
        assert_eq!(super::helper(), 2);
    }
}

#[cfg(test)]
mod extra {
    #[test]
    fn nested_test() {
        assert!(true);
    }
}

pub mod nested {
    #[test]
    fn deep_test() {
        assert!(true);
    }
}
