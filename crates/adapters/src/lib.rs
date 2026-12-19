//! Built-in runtime adapters. The Engine core does not depend on this crate.

pub mod jvm;

pub use jvm::{JvmAdapter, JvmAgentPaths};
