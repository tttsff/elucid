//! Test-only stub used by the Cargo fixture packages.
//!
//! `#[tokio::test]` expands to a plain `#[test] fn` so the scanner's
//! async-test attribute handling can be exercised without an external
//! dependency or network access.

use proc_macro::TokenStream;

#[proc_macro_attribute]
pub fn test(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let item = item.to_string();
    let item = item.trim_start();
    let item = item.strip_prefix("async ").unwrap_or(item);
    format!("#[test] {item}").parse().expect("valid test item")
}
