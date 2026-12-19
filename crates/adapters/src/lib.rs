//! Built-in runtime adapters. The Engine core does not depend on this crate.

pub mod jvm;
pub mod react;
pub mod spring;

pub use jvm::{JvmAdapter, JvmAgentPaths};
pub use react::ReactAdapter;
pub use spring::SpringBootAdapter;
