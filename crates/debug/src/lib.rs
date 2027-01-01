#![forbid(unsafe_code)]
//! Debugger core: a Debug Adapter Protocol (DAP) client and the sessions on
//! top of it. Microsoft's js-debug is the only adapter so far (Node.js and
//! TypeScript).
//!
//! Variable values only ever travel as the answer to a direct request. They
//! are not part of events or snapshots, and nothing here logs or stores them.

mod adapter;
mod connection;
mod guard;
mod protocol;
mod session;
mod target;

pub use adapter::{
    ADAPTER_BYTES, ADAPTER_ENV, ADAPTER_ID, ADAPTER_NAME, ADAPTER_URL, ADAPTER_VERSION,
    AdapterInfo, NodeRuntime, adapter_info, find_adapter, find_node, find_program, install_adapter,
};
pub use session::{
    DebugBreakpoint, DebugEvent, DebugFrame, DebugOutput, DebugScope, DebugSession, DebugSnapshot,
    DebugStatus, DebugStep, DebugStop, DebugThread, DebugVariable, SessionOptions,
};
pub use target::{LaunchTarget, command_target, file_support, file_target, script_target};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum DebugError {
    #[error(
        "The JavaScript debugger (js-debug) is not installed. Install it from the Debug panel, or point {ADAPTER_ENV} at an existing dapDebugServer.js."
    )]
    AdapterMissing,
    #[error("{0}")]
    AdapterInvalid(String),
    #[error("Could not install the debugger: {0}")]
    Install(String),
    #[error(
        "Node.js was not found. Install Node.js 18 or newer and start Elucid from an environment where `node` is on PATH."
    )]
    NodeMissing,
    #[error("{0}")]
    Unsupported(String),
    #[error("Could not start the debugger: {0}")]
    Start(String),
    #[error("The debugger did not answer '{0}' in time")]
    Timeout(String),
    #[error("The debug session has ended")]
    Ended,
    #[error("The debugger refused '{command}': {message}")]
    Refused { command: String, message: String },
    #[error("Debugger connection failed: {0}")]
    Io(#[from] std::io::Error),
}
