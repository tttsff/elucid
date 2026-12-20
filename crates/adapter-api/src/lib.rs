//! Optional runtime and browser adapter contract for Engine.
//!
//! The Engine core depends only on this crate, never on a concrete adapter.
//! Adapters propose plans, add instrumentation and inspect/mapping behaviour,
//! but a failure or absence must always degrade to the generic path.

use engine_code::ProjectFiles;
use engine_domain::{SessionId, Step};
use engine_launch::{PlanEvidence, RunNode, RunPlan};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use thiserror::Error;

#[derive(Debug, Clone)]
pub struct DetectionContext<'a> {
    pub root: &'a Path,
    pub files: &'a ProjectFiles,
}

#[derive(Debug, Clone)]
pub struct PlanContext<'a> {
    pub root: &'a Path,
    pub files: &'a ProjectFiles,
}

#[derive(Debug, Clone, Default)]
pub struct CapabilityContext<'a> {
    pub root: Option<&'a Path>,
    pub files: Option<&'a ProjectFiles>,
    pub active_agents: &'a [AgentSummary],
}

#[derive(Debug, Clone)]
pub struct MapContext<'a> {
    pub root: &'a Path,
    pub files: &'a ProjectFiles,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatewayEndpoints {
    pub otlp_http_endpoint: String,
    pub otlp_grpc_endpoint: String,
    pub ingest_token: String,
    pub agent_endpoint: String,
}

#[derive(Debug, Clone)]
pub struct InstrumentContext<'a> {
    pub project_root: &'a Path,
    pub session_id: &'a SessionId,
    pub gateway: GatewayEndpoints,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectionConfidence {
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterDetection {
    pub adapter_id: String,
    pub framework: Option<String>,
    pub confidence: DetectionConfidence,
    pub evidence: Vec<PlanEvidence>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserDetection {
    pub adapter_id: String,
    pub evidence: Vec<PlanEvidence>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserScript {
    pub id: String,
    pub version: String,
    pub source: &'static str,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Instrumentation {
    pub env: BTreeMap<String, String>,
    pub args: Vec<String>,
    pub agents: Vec<AgentDeclaration>,
    pub capabilities: Vec<RuntimeCapability>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentDeclaration {
    pub adapter_id: String,
    pub agent_id: String,
    pub agent_version: String,
    pub protocol_version: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstrumentReport {
    pub applied: bool,
    pub agents: Vec<AgentDeclaration>,
    pub capabilities: Vec<RuntimeCapability>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MapOutcome {
    pub changed: bool,
    pub inferred: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSummary {
    pub agent_id: String,
    pub agent_version: String,
    pub protocol_version: u32,
    pub pid: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeCapability {
    pub adapter_id: String,
    pub version: Option<String>,
    pub state: String,
    pub reason: Option<String>,
}

impl RuntimeCapability {
    pub fn unavailable(adapter_id: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            adapter_id: adapter_id.into(),
            version: None,
            state: "unavailable".to_owned(),
            reason: Some(reason.into()),
        }
    }
}

#[derive(Debug, Error)]
pub enum AdapterError {
    #[error("adapter {adapter} could not detect the project: {message}")]
    Detect { adapter: String, message: String },
    #[error("adapter {adapter} could not plan: {message}")]
    Plan { adapter: String, message: String },
    #[error("adapter {adapter} could not instrument node {node}: {message}")]
    Instrument {
        adapter: String,
        node: String,
        message: String,
    },
    #[error("adapter {adapter} could not map step: {message}")]
    Map { adapter: String, message: String },
    #[error("{0}")]
    Other(String),
}

pub trait RuntimeAdapter: Send + Sync {
    fn id(&self) -> &'static str;
    fn version(&self) -> &'static str;

    fn detect(&self, context: &DetectionContext<'_>) -> Vec<AdapterDetection>;

    fn plan(&self, detection: &AdapterDetection, context: &PlanContext<'_>) -> Vec<RunPlan>;

    fn instrument(
        &self,
        node: &RunNode,
        context: &InstrumentContext<'_>,
    ) -> Result<Instrumentation, AdapterError>;

    fn map(&self, step: &mut Step, context: &MapContext<'_>) -> MapOutcome;

    fn capabilities(&self, context: &CapabilityContext<'_>) -> Vec<RuntimeCapability>;
}

pub trait BrowserAdapter: Send + Sync {
    fn id(&self) -> &'static str;
    fn version(&self) -> &'static str;

    fn detect(&self, context: &DetectionContext<'_>) -> Option<BrowserDetection>;

    fn script(&self) -> BrowserScript;

    fn map(&self, step: &mut Step, context: &MapContext<'_>) -> MapOutcome;
}

#[derive(Default)]
pub struct AdapterRegistry {
    runtime: Vec<Arc<dyn RuntimeAdapter>>,
    browser: Vec<Arc<dyn BrowserAdapter>>,
}

impl AdapterRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_runtime(&mut self, adapter: Arc<dyn RuntimeAdapter>) {
        self.runtime.push(adapter);
    }

    pub fn register_browser(&mut self, adapter: Arc<dyn BrowserAdapter>) {
        self.browser.push(adapter);
    }

    pub fn is_empty(&self) -> bool {
        self.runtime.is_empty() && self.browser.is_empty()
    }

    pub fn plan_candidates(&self, context: &DetectionContext<'_>) -> Vec<RunPlan> {
        let plan_context = PlanContext {
            root: context.root,
            files: context.files,
        };
        let mut plans = Vec::new();
        for adapter in &self.runtime {
            let detections =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| adapter.detect(context)))
                    .unwrap_or_default();
            for detection in detections {
                if let Ok(mut candidate_plans) =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        adapter.plan(&detection, &plan_context)
                    }))
                {
                    plans.append(&mut candidate_plans);
                }
            }
        }
        plans
    }

    pub fn instrument(
        &self,
        plan: &mut RunPlan,
        context: &InstrumentContext<'_>,
    ) -> InstrumentReport {
        let mut report = InstrumentReport::default();
        for node in &mut plan.nodes {
            for adapter in &self.runtime {
                let id = adapter.id();
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    adapter.instrument(node, context)
                })) {
                    Ok(Ok(instrumentation)) => {
                        let mut applied = !instrumentation.agents.is_empty();
                        for (key, value) in instrumentation.env {
                            match node.env.get(&key) {
                                Some(existing) if existing == &value => applied = true,
                                Some(_) => report.errors.push(format!(
                                    "{id}: env key {key} conflicts with an existing value; keeping the existing value"
                                )),
                                None => {
                                    node.env.insert(key, value);
                                    applied = true;
                                }
                            }
                        }
                        for arg in instrumentation.args {
                            if node.command.args.contains(&arg) {
                                report.errors.push(format!(
                                    "{id}: argument {arg} is already present; skipping the duplicate"
                                ));
                            } else {
                                node.command.args.push(arg);
                                applied = true;
                            }
                        }
                        if applied {
                            report.applied = true;
                        }
                        report.agents.extend(instrumentation.agents);
                        report.capabilities.extend(instrumentation.capabilities);
                    }
                    Ok(Err(error)) => report.errors.push(format!("{id}: {error}")),
                    Err(_) => report.errors.push(format!(
                        "{id}: adapter panicked while instrumenting {}",
                        node.id
                    )),
                }
            }
        }
        report
    }

    pub fn map(&self, step: &mut Step, context: &MapContext<'_>) -> MapOutcome {
        let mut outcome = MapOutcome::default();
        for adapter in &self.runtime {
            let mut candidate = step.clone();
            if let Ok(result) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                adapter.map(&mut candidate, context)
            })) {
                *step = candidate;
                outcome.changed |= result.changed;
                outcome.inferred |= result.inferred;
            }
        }
        for adapter in &self.browser {
            let mut candidate = step.clone();
            if let Ok(result) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                adapter.map(&mut candidate, context)
            })) {
                *step = candidate;
                outcome.changed |= result.changed;
                outcome.inferred |= result.inferred;
            }
        }
        outcome
    }

    pub fn runtime_capabilities(&self, context: &CapabilityContext<'_>) -> Vec<RuntimeCapability> {
        let mut capabilities = Vec::new();
        for adapter in &self.runtime {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                adapter.capabilities(context)
            })) {
                Ok(adapter_capabilities) => capabilities.extend(adapter_capabilities),
                Err(_) => capabilities.push(RuntimeCapability {
                    adapter_id: adapter.id().to_owned(),
                    version: Some(adapter.version().to_owned()),
                    state: "failed".to_owned(),
                    reason: Some("adapter panicked while reporting capabilities".to_owned()),
                }),
            }
        }
        capabilities
    }

    pub fn browser_capabilities(&self, context: &DetectionContext<'_>) -> Vec<RuntimeCapability> {
        let mut capabilities = Vec::new();
        for adapter in &self.browser {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| adapter.detect(context)))
            {
                Ok(Some(_)) => capabilities.push(RuntimeCapability {
                    adapter_id: adapter.id().to_owned(),
                    version: Some(adapter.version().to_owned()),
                    state: "available".to_owned(),
                    reason: Some("browser adapter script is available".to_owned()),
                }),
                Ok(None) => {}
                Err(_) => capabilities.push(RuntimeCapability {
                    adapter_id: adapter.id().to_owned(),
                    version: Some(adapter.version().to_owned()),
                    state: "failed".to_owned(),
                    reason: Some(
                        "adapter panicked while detecting the browser framework".to_owned(),
                    ),
                }),
            }
        }
        capabilities
    }

    pub fn browser_scripts(&self, context: &DetectionContext<'_>) -> Vec<BrowserScript> {
        let mut scripts = Vec::new();
        for adapter in &self.browser {
            let detected =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| adapter.detect(context)))
                    .unwrap_or_default();
            if detected.is_some() {
                scripts.push(adapter.script());
            }
        }
        scripts
    }
}
