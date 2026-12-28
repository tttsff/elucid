//! Native NOCA target, task, approval and audit control plane.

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
    NocaOperation, NocaOperationRequest, NocaOperationResult, NocaRuntime, TerpPilotRuntime,
};
pub use journal::{NocaActionJournal, NocaJournalEntry, NocaTaskSnapshot};
pub use mcp::NocaMcpServer;
pub use privacy::NocaPrivacyRedactor;
pub use safety::{NocaSafetyGate, NocaSafetyRisk};

#[derive(Debug, Error)]
pub enum NocaError {
    #[error("computer-use targets must be isolated")]
    IsolationRequired,
    #[error("NOCA object not found: {0}")]
    NotFound(String),
    #[error("invalid NOCA state: {0}")]
    InvalidState(String),
    #[error("NOCA object already exists: {0}")]
    Duplicate(String),
    #[error("NOCA runtime failed: {0}")]
    Runtime(String),
    #[error("invalid NOCA runtime response: {0}")]
    InvalidResponse(String),
    #[error("NOCA i/o failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("NOCA safety gate blocked the action: {0}")]
    SafetyBlocked(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NocaTargetProvider {
    Ssh,
    Multipass,
    External,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NocaTarget {
    pub id: String,
    pub provider: NocaTargetProvider,
    pub isolated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NocaTaskState {
    Pending,
    Running,
    AwaitingApproval,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NocaTask {
    pub id: String,
    pub target_id: String,
    pub prompt: String,
    pub state: NocaTaskState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NocaApprovalDecision {
    Pending,
    Approved,
    Denied,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NocaApproval {
    pub task_id: String,
    pub action: String,
    pub decision: NocaApprovalDecision,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NocaAuditEntry {
    pub sequence: u64,
    pub kind: String,
    pub task_id: Option<String>,
    pub detail: String,
}

#[derive(Debug, Default)]
pub struct NocaControlPlane {
    targets: BTreeMap<String, NocaTarget>,
    tasks: BTreeMap<String, NocaTask>,
    approvals: BTreeMap<(String, String), NocaApproval>,
    audit: Vec<NocaAuditEntry>,
    journal: NocaActionJournal,
}

impl NocaControlPlane {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_target(
        &mut self,
        id: impl Into<String>,
        provider: NocaTargetProvider,
        isolated: bool,
    ) -> Result<NocaTarget, NocaError> {
        let id = id.into();
        if !isolated {
            return Err(NocaError::IsolationRequired);
        }
        if self.targets.contains_key(&id) {
            return Err(NocaError::Duplicate(id));
        }
        let target = NocaTarget {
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
    ) -> Result<NocaTask, NocaError> {
        let target = self
            .targets
            .get(target_id)
            .ok_or_else(|| NocaError::NotFound(target_id.to_owned()))?;
        if !target.isolated {
            return Err(NocaError::IsolationRequired);
        }
        let prompt = prompt.into();
        self.journal.begin_task(prompt.clone());
        let task = NocaTask {
            id: Uuid::new_v4().simple().to_string(),
            target_id: target_id.to_owned(),
            prompt,
            state: NocaTaskState::Pending,
        };
        self.audit.push(NocaAuditEntry {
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
    ) -> Result<NocaApproval, NocaError> {
        let task = self
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| NocaError::NotFound(task_id.to_owned()))?;
        let action = action.into();
        let key = (task_id.to_owned(), action.clone());
        if self.approvals.contains_key(&key) {
            return Err(NocaError::InvalidState(format!(
                "approval already requested for {action}"
            )));
        }
        let approval = NocaApproval {
            task_id: task_id.to_owned(),
            action: action.clone(),
            decision: NocaApprovalDecision::Pending,
        };
        self.approvals.insert(key, approval.clone());
        task.state = NocaTaskState::AwaitingApproval;
        self.audit.push(NocaAuditEntry {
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
    ) -> Result<(), NocaError> {
        let key = (task_id.to_owned(), action.to_owned());
        let approval = self
            .approvals
            .get_mut(&key)
            .ok_or_else(|| NocaError::NotFound(format!("approval {action}")))?;
        if approval.decision != NocaApprovalDecision::Pending {
            return Err(NocaError::InvalidState("approval already decided".into()));
        }
        approval.decision = if approved {
            NocaApprovalDecision::Approved
        } else {
            NocaApprovalDecision::Denied
        };
        let task = self
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| NocaError::NotFound(task_id.to_owned()))?;
        task.state = if approved {
            NocaTaskState::Running
        } else {
            NocaTaskState::Failed
        };
        self.audit.push(NocaAuditEntry {
            sequence: self.audit.len() as u64 + 1,
            kind: "approval_decided".into(),
            task_id: Some(task_id.to_owned()),
            detail: if approved { "approved" } else { "denied" }.into(),
        });
        Ok(())
    }

    pub fn cancel_task(&mut self, task_id: &str) -> Result<(), NocaError> {
        let task = self
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| NocaError::NotFound(task_id.to_owned()))?;
        task.state = NocaTaskState::Cancelled;
        self.audit.push(NocaAuditEntry {
            sequence: self.audit.len() as u64 + 1,
            kind: "task_cancelled".into(),
            task_id: Some(task_id.to_owned()),
            detail: "cancelled by user".into(),
        });
        Ok(())
    }

    pub fn task(&self, task_id: &str) -> Option<&NocaTask> {
        self.tasks.get(task_id)
    }

    pub fn approval(&self, task_id: &str, action: &str) -> Option<&NocaApproval> {
        self.approvals.get(&(task_id.to_owned(), action.to_owned()))
    }

    pub fn targets(&self) -> Vec<NocaTarget> {
        self.targets.values().cloned().collect()
    }

    pub fn tasks(&self) -> Vec<NocaTask> {
        self.tasks.values().cloned().collect()
    }

    pub fn approvals(&self) -> Vec<NocaApproval> {
        self.approvals.values().cloned().collect()
    }

    pub fn audit(&self) -> &[NocaAuditEntry] {
        &self.audit
    }
}
