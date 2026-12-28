//! TerpPilot-inspired look/act/check/stop computer-use operations.

use crate::journal::NocaJournalEntry;
use crate::privacy::NocaPrivacyRedactor;
use crate::safety::NocaSafetyGate;
use crate::{NocaError, NocaTaskState};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NocaOperation {
    Look,
    Act,
    Check,
    Task,
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NocaOperationRequest {
    pub operation: NocaOperation,
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NocaOperationResult {
    pub ok: bool,
    pub output: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub trait NocaRuntime: Send + Sync {
    fn execute(&self, request: &NocaOperationRequest) -> Result<NocaOperationResult, NocaError>;
}

#[derive(Debug, Clone)]
pub struct TerpPilotRuntime {
    binary: PathBuf,
}

impl TerpPilotRuntime {
    pub fn new(binary: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
        }
    }

    pub fn from_env() -> Self {
        Self::new(
            std::env::var_os("TERPPILOT_BIN")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("terppilot")),
        )
    }
}

impl NocaRuntime for TerpPilotRuntime {
    fn execute(&self, request: &NocaOperationRequest) -> Result<NocaOperationResult, NocaError> {
        let payload = serde_json::to_string(request)
            .map_err(|error| NocaError::InvalidResponse(error.to_string()))?;
        let output = Command::new(&self.binary)
            .arg(payload)
            .output()
            .map_err(|error| NocaError::Runtime(error.to_string()))?;
        if !output.status.success() {
            return Err(NocaError::Runtime(format!(
                "TerpPilot exited with status {}",
                output.status
            )));
        }
        serde_json::from_slice(&output.stdout)
            .map_err(|error| NocaError::InvalidResponse(error.to_string()))
    }
}

impl crate::NocaControlPlane {
    pub fn execute_computer_use(
        &mut self,
        task_id: &str,
        request: NocaOperationRequest,
        runtime: &dyn NocaRuntime,
    ) -> Result<NocaOperationResult, NocaError> {
        let task = self
            .tasks
            .get(task_id)
            .ok_or_else(|| NocaError::NotFound(task_id.to_owned()))?;
        let risk = NocaSafetyGate::evaluate(request.operation, &request.payload);
        if risk.hard_blocked {
            return Err(NocaError::SafetyBlocked(risk.reason));
        }
        if request.operation != NocaOperation::Stop
            && risk.approval_required
            && task.state != NocaTaskState::Running
        {
            return Err(NocaError::InvalidState(
                "computer-use action requires an approved task".into(),
            ));
        }
        let mut result = runtime.execute(&request)?;
        result.output = NocaPrivacyRedactor::redact_value(result.output);
        if result.ok && matches!(request.operation, NocaOperation::Act | NocaOperation::Task) {
            self.journal.record(NocaJournalEntry::ComputerUse {
                operation: request.operation,
                payload: request.payload.clone(),
            });
        }
        let operation = match request.operation {
            NocaOperation::Look => "look",
            NocaOperation::Act => "act",
            NocaOperation::Check => "check",
            NocaOperation::Task => "task",
            NocaOperation::Stop => "stop",
        };
        self.audit.push(crate::NocaAuditEntry {
            sequence: self.audit.len() as u64 + 1,
            kind: format!("computer_use_{operation}"),
            task_id: Some(task_id.to_owned()),
            detail: if result.ok { "completed" } else { "failed" }.into(),
        });
        if request.operation == NocaOperation::Stop {
            let _ = self.journal.finish_task();
            if let Some(task) = self.tasks.get_mut(task_id) {
                task.state = NocaTaskState::Cancelled;
            }
        } else if !result.ok
            && matches!(request.operation, NocaOperation::Act | NocaOperation::Task)
            && let Some(task) = self.tasks.get_mut(task_id)
        {
            task.state = NocaTaskState::Failed;
        }
        Ok(result)
    }
}
