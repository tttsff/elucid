//! Look/act/check/stop computer-use operations.

use crate::journal::ElucidJournalEntry;
use crate::privacy::ElucidPrivacyRedactor;
use crate::safety::ElucidSafetyGate;
use crate::{ElucidError, ElucidTaskState};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElucidOperation {
    Look,
    Act,
    Check,
    Task,
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElucidOperationRequest {
    pub operation: ElucidOperation,
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElucidOperationResult {
    pub ok: bool,
    pub output: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub trait ElucidRuntime: Send + Sync {
    fn execute(
        &self,
        request: &ElucidOperationRequest,
    ) -> Result<ElucidOperationResult, ElucidError>;
}

#[derive(Debug, Clone)]
pub struct ElucidComputerRuntime {
    binary: PathBuf,
    fallback_binary: Option<PathBuf>,
}

impl ElucidComputerRuntime {
    pub fn new(binary: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
            fallback_binary: None,
        }
    }

    pub fn from_env() -> Self {
        if let Some(path) = std::env::var_os("ELUCID_COMPUTER_USE_BIN") {
            return Self::new(path);
        }
        // Keep the previous optional-runtime env var so existing setups still start.
        if let Some(path) = std::env::var_os("TERPPILOT_BIN") {
            return Self::new(path);
        }
        Self {
            binary: PathBuf::from("elucid-computer-use"),
            // Existing installs may still have the previous binary on PATH.
            fallback_binary: Some(PathBuf::from("terppilot")),
        }
    }

    fn run(&self, payload: &str) -> Result<std::process::Output, ElucidError> {
        match Command::new(&self.binary).arg(payload).output() {
            Ok(output) => Ok(output),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if let Some(fallback) = &self.fallback_binary {
                    Command::new(fallback)
                        .arg(payload)
                        .output()
                        .map_err(|fallback_error| ElucidError::Runtime(fallback_error.to_string()))
                } else {
                    Err(ElucidError::Runtime(error.to_string()))
                }
            }
            Err(error) => Err(ElucidError::Runtime(error.to_string())),
        }
    }
}

impl ElucidRuntime for ElucidComputerRuntime {
    fn execute(
        &self,
        request: &ElucidOperationRequest,
    ) -> Result<ElucidOperationResult, ElucidError> {
        let payload = serde_json::to_string(request)
            .map_err(|error| ElucidError::InvalidResponse(error.to_string()))?;
        let output = self.run(&payload)?;
        if !output.status.success() {
            return Err(ElucidError::Runtime(format!(
                "Elucid computer-use runtime exited with status {}",
                output.status
            )));
        }
        serde_json::from_slice(&output.stdout)
            .map_err(|error| ElucidError::InvalidResponse(error.to_string()))
    }
}

impl crate::ElucidControlPlane {
    pub fn execute_computer_use(
        &mut self,
        task_id: &str,
        request: ElucidOperationRequest,
        runtime: &dyn ElucidRuntime,
    ) -> Result<ElucidOperationResult, ElucidError> {
        let task = self
            .tasks
            .get(task_id)
            .ok_or_else(|| ElucidError::NotFound(task_id.to_owned()))?;
        let risk = ElucidSafetyGate::evaluate(request.operation, &request.payload);
        if risk.hard_blocked {
            return Err(ElucidError::SafetyBlocked(risk.reason));
        }
        if request.operation != ElucidOperation::Stop
            && risk.approval_required
            && task.state != ElucidTaskState::Running
        {
            return Err(ElucidError::InvalidState(
                "computer-use action requires an approved task".into(),
            ));
        }
        let mut result = runtime.execute(&request)?;
        result.output = ElucidPrivacyRedactor::redact_value(result.output);
        if result.ok
            && matches!(
                request.operation,
                ElucidOperation::Act | ElucidOperation::Task
            )
        {
            self.journal.record(ElucidJournalEntry::ComputerUse {
                operation: request.operation,
                payload: request.payload.clone(),
            });
        }
        let operation = match request.operation {
            ElucidOperation::Look => "look",
            ElucidOperation::Act => "act",
            ElucidOperation::Check => "check",
            ElucidOperation::Task => "task",
            ElucidOperation::Stop => "stop",
        };
        self.audit.push(crate::ElucidAuditEntry {
            sequence: self.audit.len() as u64 + 1,
            kind: format!("computer_use_{operation}"),
            task_id: Some(task_id.to_owned()),
            detail: if result.ok { "completed" } else { "failed" }.into(),
        });
        if request.operation == ElucidOperation::Stop {
            let _ = self.journal.finish_task();
            if let Some(task) = self.tasks.get_mut(task_id) {
                task.state = ElucidTaskState::Cancelled;
            }
        } else if !result.ok
            && matches!(
                request.operation,
                ElucidOperation::Act | ElucidOperation::Task
            )
            && let Some(task) = self.tasks.get_mut(task_id)
        {
            task.state = ElucidTaskState::Failed;
        }
        Ok(result)
    }
}
