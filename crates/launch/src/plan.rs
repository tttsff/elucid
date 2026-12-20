use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use thiserror::Error;

pub const RUN_PLAN_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunPlan {
    pub schema_version: u32,
    pub title: String,
    pub source: PlanSource,
    pub preview: Option<PreviewSpec>,
    pub prep: Vec<PrepStep>,
    pub nodes: Vec<RunNode>,
    pub detected_fingerprint: Option<String>,
    pub confirmed_fingerprint: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanSource {
    Manual,
    GenericLauncher,
    Compose,
    Adapter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    App,
    Service,
    Database,
    Compose,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ownership {
    EngineOwned,
    PreExisting,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunCommand {
    pub program: String,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunNode {
    pub id: String,
    pub label: String,
    pub kind: NodeKind,
    pub command: RunCommand,
    pub cwd: String,
    pub env: BTreeMap<String, String>,
    pub ports: Vec<PortSpec>,
    pub readiness: Vec<ReadinessCheck>,
    pub depends_on: Vec<String>,
    pub ownership: Ownership,
    pub evidence: Vec<PlanEvidence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortSpec {
    pub name: String,
    pub preferred: u16,
    pub env: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ReadinessCheck {
    Tcp {
        port: String,
        timeout_ms: u64,
    },
    Http {
        port: String,
        path: String,
        want_status: Option<u16>,
        timeout_ms: u64,
    },
    Log {
        pattern: String,
        timeout_ms: u64,
    },
    Process {
        timeout_ms: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanEvidence {
    pub path: String,
    pub line: Option<u32>,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepStep {
    pub label: String,
    pub command: RunCommand,
    pub cwd: String,
    pub env: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewSpec {
    pub node_id: String,
    pub port: String,
    pub path: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PlanError {
    #[error("run plan has no nodes or prep steps")]
    Empty,
    #[error("node id cannot be empty")]
    EmptyNodeId,
    #[error("duplicate node id: {0}")]
    DuplicateNode(String),
    #[error("node {node} has duplicate port name {port}")]
    DuplicatePortName { node: String, port: String },
    #[error("preferred port {0} is used by more than one node port")]
    DuplicatePreferredPort(u16),
    #[error("node {node} depends on unknown node {dependency}")]
    UnknownDependency { node: String, dependency: String },
    #[error("run plan contains a dependency cycle")]
    Cycle,
    #[error("node {0} has an empty command")]
    EmptyCommand(String),
    #[error("prep step {0} has an empty command")]
    EmptyPrep(String),
    #[error("preview references unknown node {0}")]
    UnknownPreviewNode(String),
    #[error("preview node {0} has no port named {1}")]
    UnknownPreviewPort(String, String),
    #[error(
        "preview path must be an absolute path without a query, fragment or control characters: {0}"
    )]
    InvalidPreviewPath(String),
    #[error("node {0} readiness references unknown port {1}")]
    UnknownReadinessPort(String, String),
    #[error("node {0} has an empty working directory")]
    EmptyCwd(String),
}

/// Validate the executable structure of a plan. URLs, evidence and presentation
/// fields are deliberately ignored.
pub fn validate_plan(plan: &RunPlan) -> Result<(), PlanError> {
    if plan.nodes.is_empty() && plan.prep.is_empty() {
        return Err(PlanError::Empty);
    }
    for (index, prep) in plan.prep.iter().enumerate() {
        if prep.command.program.trim().is_empty() {
            return Err(PlanError::EmptyPrep(format!("#{}", index + 1)));
        }
    }
    let mut ids = HashSet::new();
    let mut preferred_ports = HashSet::new();
    for node in &plan.nodes {
        if node.id.trim().is_empty() {
            return Err(PlanError::EmptyNodeId);
        }
        if !ids.insert(node.id.as_str()) {
            return Err(PlanError::DuplicateNode(node.id.clone()));
        }
        if node.command.program.trim().is_empty() {
            return Err(PlanError::EmptyCommand(node.id.clone()));
        }
        if node.cwd.trim().is_empty() {
            return Err(PlanError::EmptyCwd(node.id.clone()));
        }
        let mut ports = HashSet::new();
        for port in &node.ports {
            if !ports.insert(port.name.as_str()) {
                return Err(PlanError::DuplicatePortName {
                    node: node.id.clone(),
                    port: port.name.clone(),
                });
            }
            if port.preferred != 0 && !preferred_ports.insert(port.preferred) {
                return Err(PlanError::DuplicatePreferredPort(port.preferred));
            }
        }
        for check in &node.readiness {
            let port = match check {
                ReadinessCheck::Tcp { port, .. } | ReadinessCheck::Http { port, .. } => port,
                ReadinessCheck::Log { .. } | ReadinessCheck::Process { .. } => continue,
            };
            if !ports.contains(port.as_str()) {
                return Err(PlanError::UnknownReadinessPort(
                    node.id.clone(),
                    port.clone(),
                ));
            }
        }
        for dependency in &node.depends_on {
            if !ids.contains(dependency.as_str())
                && !plan.nodes.iter().any(|other| &other.id == dependency)
            {
                return Err(PlanError::UnknownDependency {
                    node: node.id.clone(),
                    dependency: dependency.clone(),
                });
            }
        }
    }
    if let Some(preview) = &plan.preview {
        let Some(node) = plan.nodes.iter().find(|node| node.id == preview.node_id) else {
            return Err(PlanError::UnknownPreviewNode(preview.node_id.clone()));
        };
        if !node.ports.iter().any(|port| port.name == preview.port) {
            return Err(PlanError::UnknownPreviewPort(
                preview.node_id.clone(),
                preview.port.clone(),
            ));
        }
        if !preview.path.starts_with('/')
            || preview.path.starts_with("//")
            || preview.path.contains('?')
            || preview.path.contains('#')
            || preview
                .path
                .chars()
                .any(|character| character.is_control() || character.is_whitespace())
        {
            return Err(PlanError::InvalidPreviewPath(preview.path.clone()));
        }
    }
    let mut visiting = HashSet::new();
    let mut visited = HashSet::new();
    for node in &plan.nodes {
        if has_cycle(node, plan, &mut visiting, &mut visited) {
            return Err(PlanError::Cycle);
        }
    }
    Ok(())
}

fn has_cycle<'a>(
    node: &'a RunNode,
    plan: &'a RunPlan,
    visiting: &mut HashSet<&'a str>,
    visited: &mut HashSet<&'a str>,
) -> bool {
    if visited.contains(node.id.as_str()) {
        return false;
    }
    if !visiting.insert(node.id.as_str()) {
        return true;
    }
    for dependency in &node.depends_on {
        if let Some(next) = plan
            .nodes
            .iter()
            .find(|candidate| &candidate.id == dependency)
            && has_cycle(next, plan, visiting, visited)
        {
            return true;
        }
    }
    visiting.remove(node.id.as_str());
    visited.insert(node.id.as_str());
    false
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExecutablePlan<'a> {
    preview: Option<&'a PreviewSpec>,
    prep: Vec<ExecutablePrep<'a>>,
    nodes: Vec<ExecutableNode<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExecutablePrep<'a> {
    command: &'a RunCommand,
    cwd: &'a str,
    env: &'a BTreeMap<String, String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExecutableNode<'a> {
    id: &'a str,
    kind: NodeKind,
    command: &'a RunCommand,
    cwd: &'a str,
    env: &'a BTreeMap<String, String>,
    ports: &'a [PortSpec],
    readiness: &'a [ReadinessCheck],
    depends_on: &'a [String],
    ownership: Ownership,
}

/// Fingerprint only the fields that change what will be executed. Editing a
/// command, port, env, readiness rule, dependency, ownership, preview or prep
/// command invalidates confirmation; renaming a plan or changing timestamps
/// does not.
pub fn plan_fingerprint(plan: &RunPlan) -> String {
    let executable = ExecutablePlan {
        preview: plan.preview.as_ref(),
        prep: plan
            .prep
            .iter()
            .map(|prep| ExecutablePrep {
                command: &prep.command,
                cwd: &prep.cwd,
                env: &prep.env,
            })
            .collect(),
        nodes: plan
            .nodes
            .iter()
            .map(|node| ExecutableNode {
                id: &node.id,
                kind: node.kind,
                command: &node.command,
                cwd: &node.cwd,
                env: &node.env,
                ports: &node.ports,
                readiness: &node.readiness,
                depends_on: &node.depends_on,
                ownership: node.ownership,
            })
            .collect(),
    };
    let bytes = serde_json::to_vec(&executable).unwrap_or_default();
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
