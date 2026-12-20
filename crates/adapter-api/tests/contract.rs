use engine_adapter_api::{
    AdapterDetection, AdapterError, AdapterRegistry, BrowserAdapter, BrowserDetection,
    BrowserScript, CapabilityContext, DetectionConfidence, DetectionContext, GatewayEndpoints,
    InstrumentContext, Instrumentation, MapContext, MapOutcome, RuntimeAdapter, RuntimeCapability,
};
use engine_code::load_project;
use engine_domain::{SessionId, SourceResolution, SpanId, Step, StepKind, StepStatus, TraceId};
use engine_launch::{
    NodeKind, Ownership, PlanEvidence, PlanSource, ReadinessCheck, RunCommand, RunNode, RunPlan,
};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use tempfile::tempdir;

fn project(root: &Path) -> engine_code::ProjectFiles {
    std::fs::create_dir_all(root).unwrap();
    std::fs::write(
        root.join("pom.xml"),
        "<project><modelVersion>4.0.0</modelVersion></project>",
    )
    .unwrap();
    load_project(root).unwrap()
}

fn step() -> Step {
    Step {
        id: SpanId::parse("0123456789abcdef").unwrap(),
        trace_id: TraceId::parse("0123456789abcdef0123456789abcdef").unwrap(),
        action_id: None,
        parent_id: None,
        kind: StepKind::Method,
        stage: engine_domain::Stage::Backend,
        name: "demo".to_owned(),
        service: None,
        status: StepStatus::Unset,
        error: None,
        started_at_ms: 1,
        duration_ms: 0,
        attributes: serde_json::json!({}),
        source: None,
        source_resolution: SourceResolution::Unknown,
        call_site: None,
        frames: Vec::new(),
        links: Vec::new(),
        language: None,
        process_id: None,
        adapter: None,
        raw_evidence: None,
        values: Vec::new(),
    }
}

fn candidate(adapter: &str) -> RunPlan {
    RunPlan {
        schema_version: 1,
        title: format!("{adapter} plan"),
        source: PlanSource::Adapter,
        preview: None,
        prep: Vec::new(),
        nodes: vec![RunNode {
            id: "app".to_owned(),
            label: "App".to_owned(),
            kind: NodeKind::App,
            command: RunCommand {
                program: "java".to_owned(),
                args: vec!["-jar".to_owned(), "app.jar".to_owned()],
            },
            cwd: ".".to_owned(),
            env: BTreeMap::new(),
            ports: Vec::new(),
            readiness: vec![ReadinessCheck::Process { timeout_ms: 5_000 }],
            depends_on: Vec::new(),
            ownership: Ownership::EngineOwned,
            evidence: vec![PlanEvidence {
                path: "pom.xml".to_owned(),
                line: Some(1),
                summary: format!("{adapter} detected"),
            }],
        }],
        detected_fingerprint: None,
        confirmed_fingerprint: None,
        created_at_ms: 1,
        updated_at_ms: 2,
    }
}

struct FakeRuntime {
    id: &'static str,
    panic_detect: bool,
    panic_capabilities: bool,
    args: &'static [&'static str],
}

impl RuntimeAdapter for FakeRuntime {
    fn id(&self) -> &'static str {
        self.id
    }

    fn version(&self) -> &'static str {
        "0.1.0"
    }

    fn detect(&self, _context: &DetectionContext<'_>) -> Vec<AdapterDetection> {
        if self.panic_detect {
            panic!("detect exploded");
        }
        vec![AdapterDetection {
            adapter_id: self.id.to_owned(),
            framework: None,
            confidence: DetectionConfidence::High,
            evidence: vec![PlanEvidence {
                path: "pom.xml".to_owned(),
                line: Some(1),
                summary: format!("{} fixture", self.id),
            }],
        }]
    }

    fn plan(&self, _detection: &AdapterDetection, _context: &PlanContext<'_>) -> Vec<RunPlan> {
        vec![candidate(self.id)]
    }

    fn instrument(
        &self,
        node: &RunNode,
        _context: &InstrumentContext<'_>,
    ) -> Result<Instrumentation, AdapterError> {
        if node.command.program != "java" {
            return Ok(Instrumentation::default());
        }
        Ok(Instrumentation {
            env: BTreeMap::from([("ADAPTER".to_owned(), self.id.to_owned())]),
            args: self.args.iter().map(|arg| (*arg).to_owned()).collect(),
            agents: Vec::new(),
            capabilities: vec![RuntimeCapability {
                adapter_id: self.id.to_owned(),
                version: Some("0.1.0".to_owned()),
                state: "available".to_owned(),
                reason: Some("fixture".to_owned()),
            }],
        })
    }

    fn map(&self, step: &mut Step, _context: &MapContext<'_>) -> MapOutcome {
        if let Some(object) = step.attributes.as_object_mut() {
            object.insert("adapter".to_owned(), serde_json::json!(self.id));
            return MapOutcome {
                changed: true,
                inferred: false,
            };
        }
        MapOutcome::default()
    }

    fn capabilities(&self, _context: &CapabilityContext<'_>) -> Vec<RuntimeCapability> {
        if self.panic_capabilities {
            panic!("capabilities exploded");
        }
        vec![RuntimeCapability {
            adapter_id: self.id.to_owned(),
            version: Some("0.1.0".to_owned()),
            state: "available".to_owned(),
            reason: Some("fixture".to_owned()),
        }]
    }
}

impl FakeRuntime {
    fn new(id: &'static str) -> Self {
        Self {
            id,
            panic_detect: false,
            panic_capabilities: false,
            args: &[],
        }
    }
}

struct FakeBrowser;

impl BrowserAdapter for FakeBrowser {
    fn id(&self) -> &'static str {
        "fake-browser"
    }

    fn version(&self) -> &'static str {
        "0.1.0"
    }

    fn detect(&self, _context: &DetectionContext<'_>) -> Option<BrowserDetection> {
        Some(BrowserDetection {
            adapter_id: self.id().to_owned(),
            evidence: Vec::new(),
        })
    }

    fn script(&self) -> BrowserScript {
        BrowserScript {
            id: self.id().to_owned(),
            version: self.version().to_owned(),
            source: "window.__engineFakeBrowser = true;",
        }
    }

    fn map(&self, _step: &mut Step, _context: &MapContext<'_>) -> MapOutcome {
        MapOutcome {
            changed: false,
            inferred: true,
        }
    }
}

fn contexts<'a>(
    root: &'a Path,
    files: &'a engine_code::ProjectFiles,
) -> (DetectionContext<'a>, MapContext<'a>) {
    (DetectionContext { root, files }, MapContext { root, files })
}

#[test]
fn registry_preserves_registration_order_and_zero_registry_has_no_capabilities() {
    let dir = tempdir().unwrap();
    let files = project(dir.path());
    let (detection, _) = contexts(dir.path(), &files);
    let mut registry = AdapterRegistry::new();
    registry.register_runtime(Arc::new(FakeRuntime::new("first")));
    registry.register_runtime(Arc::new(FakeRuntime::new("second")));

    let plans = registry.plan_candidates(&detection);
    let titles = plans
        .iter()
        .map(|plan| plan.title.as_str())
        .collect::<Vec<_>>();
    assert_eq!(titles, vec!["first plan", "second plan"]);
    assert!(plans.iter().all(|plan| plan.source == PlanSource::Adapter));

    let capabilities = registry.runtime_capabilities(&CapabilityContext {
        root: Some(dir.path()),
        files: Some(&files),
        active_agents: &[],
    });
    assert_eq!(
        capabilities
            .iter()
            .map(|capability| capability.adapter_id.as_str())
            .collect::<Vec<_>>(),
        vec!["first", "second"]
    );
    assert!(
        AdapterRegistry::new()
            .runtime_capabilities(&CapabilityContext::default())
            .is_empty()
    );
}

#[test]
fn registry_isolates_panics_into_capability_and_skips_broken_plans() {
    let dir = tempdir().unwrap();
    let files = project(dir.path());
    let (detection, _) = contexts(dir.path(), &files);
    let mut registry = AdapterRegistry::new();
    registry.register_runtime(Arc::new(FakeRuntime {
        id: "broken",
        panic_detect: true,
        panic_capabilities: true,
        args: &[],
    }));
    registry.register_runtime(Arc::new(FakeRuntime::new("working")));

    let plans = registry.plan_candidates(&detection);
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].title, "working plan");
    let capabilities = registry.runtime_capabilities(&CapabilityContext::default());
    assert_eq!(capabilities.len(), 2);
    let broken = capabilities
        .iter()
        .find(|capability| capability.adapter_id == "broken")
        .expect("broken adapter must be reported");
    assert_eq!(broken.state, "failed");
    assert!(
        broken
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("panicked"))
    );
}

#[test]
fn registry_reports_conflicting_env_and_duplicate_args_from_later_adapters() {
    let dir = tempdir().unwrap();
    let mut registry = AdapterRegistry::new();
    registry.register_runtime(Arc::new(FakeRuntime {
        id: "first",
        panic_detect: false,
        panic_capabilities: false,
        args: &["-javaagent:same.jar"],
    }));
    registry.register_runtime(Arc::new(FakeRuntime {
        id: "second",
        panic_detect: false,
        panic_capabilities: false,
        args: &["-javaagent:same.jar"],
    }));
    let mut plan = candidate("ignore");
    let context = InstrumentContext {
        project_root: dir.path(),
        session_id: &SessionId::generate(),
        gateway: GatewayEndpoints {
            otlp_http_endpoint: "http://127.0.0.1:1/v1/traces".to_owned(),
            otlp_grpc_endpoint: "http://127.0.0.1:2".to_owned(),
            ingest_token: "token".to_owned(),
            agent_endpoint: "http://127.0.0.1:1/v1/agent/hello".to_owned(),
        },
    };
    let report = registry.instrument(&mut plan, &context);
    assert!(report.applied);
    assert_eq!(
        plan.nodes[0].env.get("ADAPTER").map(String::as_str),
        Some("first")
    );
    assert_eq!(
        plan.nodes[0]
            .command
            .args
            .iter()
            .filter(|arg| arg.as_str() == "-javaagent:same.jar")
            .count(),
        1
    );
    assert!(
        report
            .errors
            .iter()
            .any(|error| error.contains("second") && error.contains("ADAPTER")),
        "missing env conflict in {:?}",
        report.errors
    );
    assert!(
        report
            .errors
            .iter()
            .any(|error| { error.contains("second") && error.contains("-javaagent:same.jar") }),
        "missing duplicate-argument error in {:?}",
        report.errors
    );
}

#[test]
fn registry_keeps_explicit_plan_env_and_args_over_adapter_values() {
    let dir = tempdir().unwrap();
    let mut registry = AdapterRegistry::new();
    registry.register_runtime(Arc::new(FakeRuntime {
        id: "jvm",
        panic_detect: false,
        panic_capabilities: false,
        args: &["-javaagent:same.jar"],
    }));
    let mut plan = candidate("ignore");
    plan.nodes[0]
        .env
        .insert("ADAPTER".to_owned(), "explicit".to_owned());
    plan.nodes[0]
        .command
        .args
        .push("-javaagent:same.jar".to_owned());
    let context = InstrumentContext {
        project_root: dir.path(),
        session_id: &SessionId::generate(),
        gateway: GatewayEndpoints {
            otlp_http_endpoint: "http://127.0.0.1:1/v1/traces".to_owned(),
            otlp_grpc_endpoint: "http://127.0.0.1:2".to_owned(),
            ingest_token: "token".to_owned(),
            agent_endpoint: "http://127.0.0.1:1/v1/agent/hello".to_owned(),
        },
    };
    let report = registry.instrument(&mut plan, &context);
    assert_eq!(
        plan.nodes[0].env.get("ADAPTER").map(String::as_str),
        Some("explicit")
    );
    assert_eq!(
        plan.nodes[0]
            .command
            .args
            .iter()
            .filter(|arg| arg.as_str() == "-javaagent:same.jar")
            .count(),
        1
    );
    assert!(!report.applied);
    assert!(report.errors.iter().any(|error| error.contains("ADAPTER")));
    assert!(
        report
            .errors
            .iter()
            .any(|error| error.contains("-javaagent:same.jar"))
    );
}

#[test]
fn registry_applies_instrumentation_and_maps_runtime_and_browser_adapters() {
    let dir = tempdir().unwrap();
    let files = project(dir.path());
    let (_, map_context) = contexts(dir.path(), &files);
    let mut registry = AdapterRegistry::new();
    registry.register_runtime(Arc::new(FakeRuntime::new("jvm")));
    registry.register_browser(Arc::new(FakeBrowser));
    let plan = candidate("ignore");
    let context = InstrumentContext {
        project_root: dir.path(),
        session_id: &SessionId::generate(),
        gateway: GatewayEndpoints {
            otlp_http_endpoint: "http://127.0.0.1:1/v1/traces".to_owned(),
            otlp_grpc_endpoint: "http://127.0.0.1:2".to_owned(),
            ingest_token: "token".to_owned(),
            agent_endpoint: "http://127.0.0.1:1/v1/agent/hello".to_owned(),
        },
    };
    let mut plan = plan;
    let report = registry.instrument(&mut plan, &context);
    assert!(report.applied);
    assert_eq!(
        plan.nodes[0].env.get("ADAPTER").map(String::as_str),
        Some("jvm")
    );

    let mut step = step();
    let outcome = registry.map(&mut step, &map_context);
    assert!(outcome.changed);
    assert!(outcome.inferred);

    let scripts = registry.browser_scripts(&DetectionContext {
        root: dir.path(),
        files: &files,
    });
    assert_eq!(
        scripts,
        vec![BrowserScript {
            id: "fake-browser".to_owned(),
            version: "0.1.0".to_owned(),
            source: "window.__engineFakeBrowser = true;",
        }]
    );
}

#[test]
fn runtime_capability_serializes_with_camel_case_ids() {
    let value = serde_json::to_value(RuntimeCapability {
        adapter_id: "jvm".to_owned(),
        version: Some("0.1.0".to_owned()),
        state: "available".to_owned(),
        reason: None,
    })
    .unwrap();
    assert_eq!(value["adapterId"], "jvm");
    assert_eq!(value["version"], "0.1.0");
    assert!(value.get("adapter_id").is_none());
}

use engine_adapter_api::PlanContext;
