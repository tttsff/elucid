use crate::computer_use::NocaOperation;
use crate::{NocaError, NocaTaskState};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NocaJournalEntry {
    OpenedUrl {
        url: String,
    },
    TypedText {
        chars: usize,
    },
    ModifiedClipboard {
        previous: Option<String>,
    },
    SwitchedApp {
        app: String,
    },
    ComputerUse {
        operation: NocaOperation,
        payload: Value,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NocaTaskSnapshot {
    pub command: String,
    pub entries: Vec<NocaJournalEntry>,
}

#[derive(Debug, Default)]
pub struct NocaActionJournal {
    current_command: Option<String>,
    current_entries: Vec<NocaJournalEntry>,
    last_completed: Option<NocaTaskSnapshot>,
}

impl NocaActionJournal {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin_task(&mut self, command: String) {
        self.current_command = Some(command);
        self.current_entries.clear();
    }

    pub fn record(&mut self, entry: NocaJournalEntry) {
        if self.current_command.is_some() {
            self.current_entries.push(entry);
        }
    }

    pub fn finish_task(&mut self) -> Option<String> {
        let command = self.current_command.take()?;
        let entries = std::mem::take(&mut self.current_entries);
        if entries.is_empty() {
            return None;
        }
        let snapshot = NocaTaskSnapshot { command, entries };
        let summary = summarize(&snapshot.entries);
        self.last_completed = Some(snapshot);
        Some(summary)
    }

    pub fn rewind_plan(&self) -> Vec<String> {
        let Some(snapshot) = &self.last_completed else {
            return Vec::new();
        };
        rewind_plan(&snapshot.entries)
    }

    pub fn undo_last(&mut self) -> Option<NocaTaskSnapshot> {
        let snapshot = self.last_completed.take()?;
        let plan = rewind_plan(&snapshot.entries);
        if plan.is_empty() {
            return None;
        }
        Some(snapshot)
    }
}

fn summarize(entries: &[NocaJournalEntry]) -> String {
    let mut parts = Vec::new();
    let urls = entries
        .iter()
        .filter(|entry| matches!(entry, NocaJournalEntry::OpenedUrl { .. }))
        .count();
    if urls > 0 {
        parts.push(format!("{urls} tab(s)"));
    }
    if entries.iter().any(|entry| {
        matches!(
            entry,
            NocaJournalEntry::TypedText { .. } | NocaJournalEntry::ComputerUse { .. }
        )
    }) {
        parts.push("computer-use actions".into());
    }
    if entries
        .iter()
        .any(|entry| matches!(entry, NocaJournalEntry::ModifiedClipboard { .. }))
    {
        parts.push("clipboard".into());
    }
    if parts.is_empty() {
        "last action".into()
    } else {
        parts.join(", ")
    }
}

fn rewind_plan(entries: &[NocaJournalEntry]) -> Vec<String> {
    let mut steps = Vec::new();
    let mut prior_app = None;
    let mut restored_clipboard = false;
    for entry in entries.iter().rev() {
        match entry {
            NocaJournalEntry::OpenedUrl { url } => steps.push(format!("close_tab:{url}")),
            NocaJournalEntry::TypedText { .. } | NocaJournalEntry::ComputerUse { .. } => {
                steps.push("cmd_z".into());
            }
            NocaJournalEntry::ModifiedClipboard { previous } => {
                if !restored_clipboard {
                    restored_clipboard = true;
                    steps.push(format!(
                        "restore_clipboard:{}",
                        previous.clone().unwrap_or_default()
                    ));
                }
            }
            NocaJournalEntry::SwitchedApp { app } => prior_app = Some(app.clone()),
        }
    }
    if let Some(app) = prior_app {
        steps.push(format!("activate_app:{app}"));
    }
    steps
}

impl crate::NocaControlPlane {
    pub fn complete_task(&mut self, task_id: &str) -> Result<Option<String>, NocaError> {
        let task = self
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| NocaError::NotFound(task_id.to_owned()))?;
        task.state = NocaTaskState::Completed;
        let summary = self.journal.finish_task();
        self.audit.push(crate::NocaAuditEntry {
            sequence: self.audit.len() as u64 + 1,
            kind: "task_completed".into(),
            task_id: Some(task_id.to_owned()),
            detail: summary.clone().unwrap_or_else(|| "completed".into()),
        });
        Ok(summary)
    }

    pub fn undo_last(&mut self) -> Option<NocaTaskSnapshot> {
        let snapshot = self.journal.undo_last()?;
        self.audit.push(crate::NocaAuditEntry {
            sequence: self.audit.len() as u64 + 1,
            kind: "journal_undo".into(),
            task_id: None,
            detail: snapshot.command.clone(),
        });
        Some(snapshot)
    }
}
