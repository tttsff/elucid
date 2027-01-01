//! Native Elucid target, task, approval and audit control plane.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;
use uuid::Uuid;

pub mod computer_use;
pub mod journal;
pub mod mcp;
pub mod privacy;
pub mod safety;
pub use computer_use::{
    ElucidComputerRuntime, ElucidOperation, ElucidOperationRequest, ElucidOperationResult,
    ElucidRuntime,
};
pub use journal::{ElucidActionJournal, ElucidJournalEntry, ElucidTaskSnapshot};
pub use mcp::ElucidMcpServer;
pub use privacy::ElucidPrivacyRedactor;
pub use safety::{ElucidSafetyGate, ElucidSafetyRisk};

#[derive(Debug, Error)]
pub enum ElucidError {
    #[error("computer-use targets must be isolated")]
    IsolationRequired,
    #[error("Elucid object not found: {0}")]
    NotFound(String),
    #[error("invalid Elucid state: {0}")]
    InvalidState(String),
    #[error("Elucid object already exists: {0}")]
    Duplicate(String),
    #[error("Elucid runtime failed: {0}")]
    Runtime(String),
    #[error("invalid Elucid runtime response: {0}")]
    InvalidResponse(String),
    #[error("Elucid i/o failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("Elucid safety gate blocked the action: {0}")]
    SafetyBlocked(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElucidTargetProvider {
    Ssh,
    Multipass,
    External,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElucidTarget {
    pub id: String,
    pub provider: ElucidTargetProvider,
    pub isolated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElucidTaskState {
    Pending,
    Running,
    AwaitingApproval,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElucidTask {
    pub id: String,
    pub target_id: String,
    pub prompt: String,
    pub state: ElucidTaskState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElucidApprovalDecision {
    Pending,
    Approved,
    Denied,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElucidApproval {
    pub task_id: String,
    pub action: String,
    pub decision: ElucidApprovalDecision,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElucidAuditEntry {
    pub sequence: u64,
    pub kind: String,
    pub task_id: Option<String>,
    pub detail: String,
}

#[derive(Debug, Default)]
pub struct ElucidControlPlane {
    targets: BTreeMap<String, ElucidTarget>,
    tasks: BTreeMap<String, ElucidTask>,
    approvals: BTreeMap<(String, String), ElucidApproval>,
    audit: Vec<ElucidAuditEntry>,
    journal: ElucidActionJournal,
}

impl ElucidControlPlane {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_target(
        &mut self,
        id: impl Into<String>,
        provider: ElucidTargetProvider,
        isolated: bool,
    ) -> Result<ElucidTarget, ElucidError> {
        let id = id.into();
        if !isolated {
            return Err(ElucidError::IsolationRequired);
        }
        if self.targets.contains_key(&id) {
            return Err(ElucidError::Duplicate(id));
        }
        let target = ElucidTarget {
            id: id.clone(),
            provider,
            isolated,
        };
        self.targets.insert(id, target.clone());
        Ok(target)
    }

    pub fn create_task(
        &mut self,
        target_id: &str,
        prompt: impl Into<String>,
    ) -> Result<ElucidTask, ElucidError> {
        let target = self
            .targets
            .get(target_id)
            .ok_or_else(|| ElucidError::NotFound(target_id.to_owned()))?;
        if !target.isolated {
            return Err(ElucidError::IsolationRequired);
        }
        let prompt = prompt.into();
        self.journal.begin_task(prompt.clone());
        let task = ElucidTask {
            id: Uuid::new_v4().simple().to_string(),
            target_id: target_id.to_owned(),
            prompt,
            state: ElucidTaskState::Pending,
        };
        self.audit.push(ElucidAuditEntry {
            sequence: self.audit.len() as u64 + 1,
            kind: "task_created".into(),
            task_id: Some(task.id.clone()),
            detail: "task created".into(),
        });
        self.tasks.insert(task.id.clone(), task.clone());
        Ok(task)
    }

    pub fn request_approval(
        &mut self,
        task_id: &str,
        action: impl Into<String>,
    ) -> Result<ElucidApproval, ElucidError> {
        let task = self
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| ElucidError::NotFound(task_id.to_owned()))?;
        let action = action.into();
        let key = (task_id.to_owned(), action.clone());
        if self.approvals.contains_key(&key) {
            return Err(ElucidError::InvalidState(format!(
                "approval already requested for {action}"
            )));
        }
        let approval = ElucidApproval {
            task_id: task_id.to_owned(),
            action: action.clone(),
            decision: ElucidApprovalDecision::Pending,
        };
        self.approvals.insert(key, approval.clone());
        task.state = ElucidTaskState::AwaitingApproval;
        self.audit.push(ElucidAuditEntry {
            sequence: self.audit.len() as u64 + 1,
            kind: "approval_requested".into(),
            task_id: Some(task_id.to_owned()),
            detail: action,
        });
        Ok(approval)
    }

    pub fn decide_approval(
        &mut self,
        task_id: &str,
        action: &str,
        approved: bool,
    ) -> Result<(), ElucidError> {
        let key = (task_id.to_owned(), action.to_owned());
        let approval = self
            .approvals
            .get_mut(&key)
            .ok_or_else(|| ElucidError::NotFound(format!("approval {action}")))?;
        if approval.decision != ElucidApprovalDecision::Pending {
            return Err(ElucidError::InvalidState("approval already decided".into()));
        }
        approval.decision = if approved {
            ElucidApprovalDecision::Approved
        } else {
            ElucidApprovalDecision::Denied
        };
        let task = self
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| ElucidError::NotFound(task_id.to_owned()))?;
        task.state = if approved {
            ElucidTaskState::Running
        } else {
            ElucidTaskState::Failed
        };
        self.audit.push(ElucidAuditEntry {
            sequence: self.audit.len() as u64 + 1,
            kind: "approval_decided".into(),
            task_id: Some(task_id.to_owned()),
            detail: if approved { "approved" } else { "denied" }.into(),
        });
        Ok(())
    }

    pub fn cancel_task(&mut self, task_id: &str) -> Result<(), ElucidError> {
        let task = self
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| ElucidError::NotFound(task_id.to_owned()))?;
        task.state = ElucidTaskState::Cancelled;
        self.audit.push(ElucidAuditEntry {
            sequence: self.audit.len() as u64 + 1,
            kind: "task_cancelled".into(),
            task_id: Some(task_id.to_owned()),
            detail: "cancelled by user".into(),
        });
        Ok(())
    }

    pub fn task(&self, task_id: &str) -> Option<&ElucidTask> {
        self.tasks.get(task_id)
    }

    pub fn approval(&self, task_id: &str, action: &str) -> Option<&ElucidApproval> {
        self.approvals.get(&(task_id.to_owned(), action.to_owned()))
    }

    pub fn targets(&self) -> Vec<ElucidTarget> {
        self.targets.values().cloned().collect()
    }

    pub fn tasks(&self) -> Vec<ElucidTask> {
        self.tasks.values().cloned().collect()
    }

    pub fn approvals(&self) -> Vec<ElucidApproval> {
        self.approvals.values().cloned().collect()
    }

    pub fn audit(&self) -> &[ElucidAuditEntry] {
        &self.audit
    }
}
