//! Rich target/kind/location fixture for the Cargo provider.

pub fn triple(x: i32) -> i32 {
    x * 3
}

/// Returns one.
///
/// ```
/// assert_eq!(targets::documented(), 1);
/// ```
pub fn documented() -> i32 {
    1
}

#[test]
fn lib_top_test() {
    assert_eq!(triple(2), 6);
}

#[test]
fn shared_name() {
    assert!(true);
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(self) mod private_mod {
    #[test]
    fn private_test() {}
}

#[cfg(test)]
mod outer {
    mod inner;
}
