use engine_adapter_api::{AgentSummary, RuntimeCapability};
use engine_code::ProjectFiles;
use engine_domain::{ActionId, ActionStatus};
use engine_launch::{
    DetectionInput, DetectionOutcome, NodeKind, NodeSnapshot, NodeState, Ownership, ReadinessCheck,
    RunPlan, detect_run_plans, plan_fingerprint,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub const RUN_SESSION_RUNNING: &str = "running";
pub const RUN_SESSION_STOPPED: &str = "stopped";
pub const RUN_SESSION_FAILED: &str = "failed";
pub const RUN_SESSION_INTERRUPTED: &str = "interrupted";

/// Files read by detection. Lockfiles are only read to keep the detection
/// fingerprint sensitive to package-manager changes; no lockfile content is
/// ever executed.
const DETECTION_FILES: &[&str] = &[
    "README.md",
    "package.json",
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lock",
    "bun.lockb",
    "compose.yaml",
    "compose.yml",
    "docker-compose.yml",
    "docker-compose.yaml",
    "Makefile",
    "makefile",
    "Dockerfile",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunSessionState {
    Running,
    Stopped,
    Failed,
    Interrupted,
}

impl RunSessionState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => RUN_SESSION_RUNNING,
            Self::Stopped => RUN_SESSION_STOPPED,
            Self::Failed => RUN_SESSION_FAILED,
            Self::Interrupted => RUN_SESSION_INTERRUPTED,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionNodeInfo {
    pub id: String,
    pub label: String,
    pub kind: NodeKind,
    pub state: NodeState,
    pub ports: BTreeMap<String, u16>,
    pub readiness: Vec<ReadinessCheck>,
    pub pid: Option<u32>,
    pub error: Option<String>,
    pub exit_code: Option<i32>,
    pub restartable: bool,
}

impl From<NodeSnapshot> for SessionNodeInfo {
    fn from(node: NodeSnapshot) -> Self {
        Self {
            id: node.id,
            label: node.label,
            kind: node.kind,
            state: node.state,
            ports: node.ports,
            readiness: node.readiness,
            pid: node.pid,
            error: node.error,
            exit_code: node.exit_code,
            restartable: node.restartable,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capability {
    pub state: String,
    pub reason: Option<String>,
}

impl Capability {
    pub fn state(state: impl Into<String>, reason: Option<String>) -> Self {
        Self {
            state: state.into(),
            reason,
        }
    }

    pub fn available(reason: impl Into<String>) -> Self {
        Self::state("available", Some(reason.into()))
    }

    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self::state("unavailable", Some(reason.into()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingCapability {
    pub state: String,
    pub reason: Option<String>,
    pub files: usize,
    pub ucm_nodes: usize,
    pub ucm_edges: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchCapability {
    pub state: String,
    pub reason: Option<String>,
    pub chunks: usize,
    pub embedded_chunks: usize,
    pub model_state: String,
    pub model_loaded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanguageServersCapability {
    pub state: String,
    pub reason: Option<String>,
    pub enabled: usize,
    pub ready: usize,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub reading: ReadingCapability,
    pub search: SearchCapability,
    pub language_servers: LanguageServersCapability,
    pub launch: Capability,
    pub preview: Capability,
    pub recorder: Capability,
    pub external_fallback: bool,
    pub otlp: Capability,
    pub runtime_adapters: Vec<RuntimeCapability>,
    pub browser_adapters: Vec<RuntimeCapability>,
    pub agents: Vec<AgentSummary>,
    pub correlation: Capability,
    pub ai: Capability,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalCommand {
    pub program: String,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalResult {
    pub action_id: ActionId,
    pub exit_code: Option<i32>,
    pub output: Vec<String>,
    pub duration_ms: u64,
    pub status: ActionStatus,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanDiffEntry {
    pub field: String,
    pub saved: Option<String>,
    pub detected: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunPlanView {
    pub saved: Option<RunPlan>,
    pub detected: Option<DetectionOutcome>,
    pub changed: bool,
    pub confirmation_required: bool,
    /// Concrete executable/evidence differences between the saved plan and
    /// the most similar current detection candidate. Empty when the detection
    /// inputs changed without changing any proposed command or evidence.
    pub diff: Vec<PlanDiffEntry>,
}

pub(crate) fn select_diff_candidate<'a>(
    saved: &RunPlan,
    outcome: &'a DetectionOutcome,
) -> Option<&'a RunPlan> {
    outcome.candidates.iter().max_by_key(|candidate| {
        let same_source = candidate.source == saved.source;
        let overlap = candidate
            .nodes
            .iter()
            .filter(|node| saved.nodes.iter().any(|saved| saved.id == node.id))
            .count();
        (same_source, overlap)
    })
}

fn plan_field(entries: &mut Vec<PlanDiffEntry>, field: &str, saved: String, detected: String) {
    if saved != detected {
        entries.push(PlanDiffEntry {
            field: field.to_owned(),
            saved: Some(saved),
            detected: Some(detected),
        });
    }
}

fn command_text(command: &engine_launch::RunCommand) -> String {
    if command.args.is_empty() {
        command.program.clone()
    } else {
        format!("{} {}", command.program, command.args.join(" "))
    }
}

fn env_text(env: &BTreeMap<String, String>) -> String {
    env.iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn ports_text(ports: &[engine_launch::PortSpec]) -> String {
    ports
        .iter()
        .map(|port| format!("{}={}:{}", port.name, port.preferred, port.env))
        .collect::<Vec<_>>()
        .join("\n")
}

fn readiness_text(readiness: &[engine_launch::ReadinessCheck]) -> String {
    serde_json::to_string(readiness).unwrap_or_else(|_| "[]".to_owned())
}

fn evidence_text(evidence: &[engine_launch::PlanEvidence]) -> String {
    evidence
        .iter()
        .map(|entry| {
            format!(
                "{}:{} {}",
                entry.path,
                entry.line.unwrap_or(0),
                entry.summary
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn node_summary(node: &engine_launch::RunNode) -> String {
    format!(
        "{}\ncwd: {}\nenv:\n{}\nports:\n{}\nreadiness: {}",
        command_text(&node.command),
        node.cwd,
        env_text(&node.env),
        ports_text(&node.ports),
        readiness_text(&node.readiness)
    )
}

/// Compare the saved plan with a current detection candidate. Only executable
/// fields and the detection evidence are compared; presentation fields such as
/// the user's title are deliberately excluded.
pub(crate) fn plan_diff(saved: &RunPlan, detected: &RunPlan) -> Vec<PlanDiffEntry> {
    let mut entries = Vec::new();
    let saved_preview = serde_json::to_string(&saved.preview).unwrap_or_default();
    let detected_preview = serde_json::to_string(&detected.preview).unwrap_or_default();
    plan_field(&mut entries, "Preview", saved_preview, detected_preview);
    let saved_prep = serde_json::to_string(&saved.prep).unwrap_or_default();
    let detected_prep = serde_json::to_string(&detected.prep).unwrap_or_default();
    plan_field(&mut entries, "Preparation", saved_prep, detected_prep);

    let mut ids = BTreeSet::new();
    for node in saved.nodes.iter().chain(detected.nodes.iter()) {
        ids.insert(node.id.as_str());
    }
    for id in ids {
        let saved_node = saved.nodes.iter().find(|node| node.id == id);
        let detected_node = detected.nodes.iter().find(|node| node.id == id);
        match (saved_node, detected_node) {
            (Some(saved_node), None) => entries.push(PlanDiffEntry {
                field: format!("Node {id}"),
                saved: Some(node_summary(saved_node)),
                detected: None,
            }),
            (None, Some(detected_node)) => entries.push(PlanDiffEntry {
                field: format!("Node {id}"),
                saved: None,
                detected: Some(node_summary(detected_node)),
            }),
            (Some(saved_node), Some(detected_node)) => {
                plan_field(
                    &mut entries,
                    &format!("Node {id} command"),
                    command_text(&saved_node.command),
                    command_text(&detected_node.command),
                );
                plan_field(
                    &mut entries,
                    &format!("Node {id} kind"),
                    serde_json::to_string(&saved_node.kind).unwrap_or_default(),
                    serde_json::to_string(&detected_node.kind).unwrap_or_default(),
                );
                plan_field(
                    &mut entries,
                    &format!("Node {id} cwd"),
                    saved_node.cwd.clone(),
                    detected_node.cwd.clone(),
                );
                plan_field(
                    &mut entries,
                    &format!("Node {id} environment"),
                    env_text(&saved_node.env),
                    env_text(&detected_node.env),
                );
                plan_field(
                    &mut entries,
                    &format!("Node {id} ports"),
                    ports_text(&saved_node.ports),
                    ports_text(&detected_node.ports),
                );
                plan_field(
                    &mut entries,
                    &format!("Node {id} readiness"),
                    readiness_text(&saved_node.readiness),
                    readiness_text(&detected_node.readiness),
                );
                plan_field(
                    &mut entries,
                    &format!("Node {id} dependencies"),
                    saved_node.depends_on.join(", "),
                    detected_node.depends_on.join(", "),
                );
                plan_field(
                    &mut entries,
                    &format!("Node {id} ownership"),
                    serde_json::to_string(&saved_node.ownership).unwrap_or_default(),
                    serde_json::to_string(&detected_node.ownership).unwrap_or_default(),
                );
                plan_field(
                    &mut entries,
                    &format!("Node {id} evidence"),
                    evidence_text(&saved_node.evidence),
                    evidence_text(&detected_node.evidence),
                );
            }
            (None, None) => {}
        }
    }
    entries
}

pub(crate) fn detect_project(files: &ProjectFiles, root: &Path) -> DetectionOutcome {
    let mut contents = BTreeMap::new();
    for name in DETECTION_FILES {
        if files.find_any(name).is_none() {
            continue;
        }
        let candidate = root.join(name);
        let Ok(canonical) = candidate.canonicalize() else {
            continue;
        };
        if !canonical.starts_with(root) {
            continue;
        }
        if let Ok(bytes) = std::fs::read(&canonical) {
            contents.insert(
                (*name).to_owned(),
                String::from_utf8_lossy(&bytes).into_owned(),
            );
        }
    }
    detect_run_plans(&DetectionInput {
        files: contents,
        has_node_modules: root.join("node_modules").is_dir(),
        has_dist: root.join("dist").is_dir(),
        kiri_available: kiri_on_path(),
    })
}

fn kiri_on_path() -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|directory| {
        let candidate = directory.join("kiri");
        candidate.is_file()
    })
}

/// Older manual plans saved before the Preview readiness fix have no check on
/// the target endpoint. Add the HTTP check and clear confirmation so the user
/// reconfirms the now-executable plan once. Returns true when the plan changed.
pub(crate) fn upgrade_legacy_manual_plan(plan: &mut RunPlan) -> bool {
    use engine_launch::PlanSource;
    if plan.source != PlanSource::Manual {
        return false;
    }
    let Some(preview) = plan.preview.as_ref() else {
        return false;
    };
    let Some(node) = plan
        .nodes
        .iter_mut()
        .find(|node| node.id == preview.node_id)
    else {
        return false;
    };
    if !node.ports.iter().any(|port| port.name == preview.port) {
        return false;
    }
    let already_checked = node.readiness.iter().any(|check| {
        matches!(
            check,
            ReadinessCheck::Http { port, path, .. }
                if port == &preview.port && path == &preview.path
        )
    });
    if already_checked {
        return false;
    }
    node.readiness.push(ReadinessCheck::Http {
        port: preview.port.clone(),
        path: preview.path.clone(),
        want_status: None,
        timeout_ms: 20_000,
    });
    plan.confirmed_fingerprint = None;
    true
}

pub(crate) fn plan_is_confirmed(plan: &RunPlan) -> bool {
    plan.confirmed_fingerprint.as_deref() == Some(plan_fingerprint(plan).as_str())
}

pub(crate) fn manual_plan(program: String, args: Vec<String>, port: u16, now_ms: i64) -> RunPlan {
    use engine_launch::{
        PlanSource, PortSpec, PreviewSpec, RUN_PLAN_SCHEMA_VERSION, ReadinessCheck, RunCommand,
        RunNode,
    };
    let mut plan = RunPlan {
        schema_version: RUN_PLAN_SCHEMA_VERSION,
        title: "Manual command".to_owned(),
        source: PlanSource::Manual,
        preview: Some(PreviewSpec {
            node_id: "app".to_owned(),
            port: "http".to_owned(),
            path: "/".to_owned(),
        }),
        prep: Vec::new(),
        nodes: vec![RunNode {
            id: "app".to_owned(),
            label: "Manual command".to_owned(),
            kind: NodeKind::App,
            command: RunCommand { program, args },
            cwd: ".".to_owned(),
            env: BTreeMap::new(),
            ports: vec![PortSpec {
                name: "http".to_owned(),
                preferred: port,
                env: "PORT".to_owned(),
            }],
            // A manual session is a preview-capable web process. Do not report
            // READY (and let the UI mount the preview iframe) until the target
            // endpoint answers; otherwise the first preview load can latch onto
            // the gateway's error page while the process is still starting.
            readiness: vec![ReadinessCheck::Http {
                port: "http".to_owned(),
                path: "/".to_owned(),
                want_status: None,
                timeout_ms: 20_000,
            }],
            depends_on: Vec::new(),
            ownership: Ownership::EngineOwned,
            evidence: Vec::new(),
        }],
        detected_fingerprint: None,
        confirmed_fingerprint: None,
        created_at_ms: now_ms,
        updated_at_ms: now_ms,
    };
    plan.confirmed_fingerprint = Some(plan_fingerprint(&plan));
    plan
}
