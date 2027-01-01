//! Client for external MCP servers, built on the official Rust SDK.
//!
//! Servers are untrusted: every wait has a deadline, every message a size
//! limit, and everything they return is data for a person or model to read.
//! This crate knows nothing about approvals or storage; `engine` owns those.

mod client;
mod target;
mod text;
mod tools;

pub use client::{CallOutput, Connection, Limits};
pub use target::{Secret, Transport};
pub use text::visible;
pub use tools::{
    MAX_DEFINITION_BYTES, MAX_TOOLS, SkippedTool, ToolChanges, ToolDefinition, ToolListing, digest,
};

use std::time::Duration;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum McpError {
    #[error("{0}")]
    Invalid(String),
    #[error("the server could not be started: {0}")]
    Start(String),
    #[error(
        "the server asks for sign-in. Add an access token as a header; signing in through the browser is not supported"
    )]
    AuthRequired,
    #[error("the server did not {what} within {} seconds", .after.as_secs())]
    Timeout { what: &'static str, after: Duration },
    #[error("the server stopped or closed the connection{0}")]
    Closed(String),
    #[error("the server sent more than {0} MB in one message")]
    TooLarge(usize),
    #[error("the server answered with an error: {0}")]
    Server(String),
}

impl McpError {
    /// Whether the connection can still be used after this error.
    pub fn is_fatal(&self) -> bool {
        !matches!(self, Self::Server(_) | Self::TooLarge(_))
    }
}
