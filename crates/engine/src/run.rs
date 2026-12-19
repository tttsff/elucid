use engine_code::ProjectFiles;
use engine_launch::{
    DetectionInput, DetectionOutcome, NodeKind, NodeSnapshot, NodeState, Ownership, ReadinessCheck,
    RunPlan, detect_run_plans, plan_fingerprint,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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
    pub fn available(reason: impl Into<String>) -> Self {
        Self {
            state: "available".to_owned(),
            reason: Some(reason.into()),
        }
    }

    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self {
            state: "unavailable".to_owned(),
            reason: Some(reason.into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub launch: Capability,
    pub preview: Capability,
    pub recorder: Capability,
    pub otlp: Capability,
    pub runtime_adapters: Vec<Capability>,
    pub correlation: Capability,
    pub ai: Capability,
}

impl Capabilities {
    pub fn session(preview: bool) -> Self {
        Self {
            launch: Capability::available("confirmed run plan"),
            preview: if preview {
                Capability::available("loopback preview proxy")
            } else {
                Capability::unavailable("the plan has no preview target")
            },
            recorder: Capability::available("injected into HTML preview responses"),
            otlp: Capability::available("loopback OTLP JSON endpoint"),
            correlation: Capability::available("OTLP/HTTP and browser evidence"),
            runtime_adapters: Vec::new(),
            ai: Capability::unavailable("configure an AI provider in the AI panel"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunPlanView {
    pub saved: Option<RunPlan>,
    pub detected: Option<DetectionOutcome>,
    pub changed: bool,
    pub confirmation_required: bool,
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
        docker_available: docker_on_path(),
    })
}

fn docker_on_path() -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|directory| {
        let candidate = directory.join("docker");
        candidate.is_file()
    })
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
            readiness: Vec::<ReadinessCheck>::new(),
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
