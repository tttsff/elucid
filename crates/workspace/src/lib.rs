//! Phase-5 workspace snapshot contracts and app-data persistence.
//!
//! The store deliberately knows nothing about project files. It persists only
//! validated descriptors and optional terminal history, never editor buffers,
//! prompts, composer drafts or arbitrary project content.

pub mod git;
pub mod git_trust;
pub mod git_write;
pub mod media;
pub mod patch;
pub mod replace;
pub mod snapshot;
pub mod text;
pub mod write_guard;

pub use snapshot::{
    HISTORY_RETENTION_MS, LiveTerminalRef, MAX_HISTORY_BYTES_PER_PROJECT,
    MAX_HISTORY_BYTES_PER_TAB, MAX_METADATA_BYTES, MAX_PROJECTS, MAX_RECORD_BYTES,
    MAX_WORKSPACE_TABS, PROJECT_RETENTION_MS, SNAPSHOT_SCHEMA, SavedDocumentPosition,
    SnapshotError, SnapshotId, SnapshotStore, TabId, TabKind, TerminalHistorySnapshot,
    TerminalTabSnapshot, WorkspacePosition, WorkspaceSelection, WorkspaceSnapshotSummary,
    WorkspaceSnapshotV1, WorkspaceTab,
};
