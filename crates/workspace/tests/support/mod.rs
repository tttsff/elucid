#![allow(dead_code)]

use engine_workspace::{
    LiveTerminalRef, SavedDocumentPosition, TabId, TabKind, TerminalHistorySnapshot,
    TerminalTabSnapshot, WorkspaceSnapshotV1, WorkspaceTab,
};
use std::collections::BTreeMap;
use std::path::Path;

pub const NOW: i64 = 1_800_000_000_000;

pub fn snapshot(root: &Path, saved_at_ms: i64) -> WorkspaceSnapshotV1 {
    let text = TabId("text-1".to_owned());
    let preview = TabId("preview-1".to_owned());
    let terminal = TabId("terminal-1".to_owned());
    WorkspaceSnapshotV1 {
        schema: 1,
        project_root: root.to_path_buf(),
        saved_at_ms,
        tabs: vec![
            WorkspaceTab {
                id: text.clone(),
                kind: TabKind::Text,
                path: "src/a.ts".to_owned(),
            },
            WorkspaceTab {
                id: preview.clone(),
                kind: TabKind::Preview,
                path: "src/a.ts".to_owned(),
            },
        ],
        active_resource_id: Some(preview.clone()),
        positions: BTreeMap::from([(
            text,
            SavedDocumentPosition {
                line: 2,
                column: 3,
                scroll_top_line: 1,
                scroll_top_line_offset_px: 4,
                scroll_left_px: 5,
                selections: vec![engine_workspace::WorkspaceSelection {
                    anchor: engine_workspace::WorkspacePosition { line: 1, column: 1 },
                    head: engine_workspace::WorkspacePosition { line: 1, column: 2 },
                }],
            },
        )]),
        sidebar_view_id: "tests".to_owned(),
        expanded_folders: vec!["src".to_owned()],
        active_code_pane_tab: "editor".to_owned(),
        last_agent_session_id: Some("session-1".to_owned()),
        last_story_action_id: Some("action-1".to_owned()),
        terminal_tabs: vec![TerminalTabSnapshot {
            id: terminal,
            title: "Terminal 1".to_owned(),
            cwd: root.join("src"),
            history: Some(TerminalHistorySnapshot {
                data: "saved history".to_owned(),
                saved_at_ms,
            }),
            live: Some(LiveTerminalRef {
                daemon_id: "daemon-1".to_owned(),
                daemon_generation: 7,
                terminal_id: "terminal-live-1".to_owned(),
            }),
        }],
    }
}

pub mod git_fixtures;
