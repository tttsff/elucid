use engine::Engine;
use engine_adapter_api::{
    AdapterDetection, AdapterError, AdapterRegistry, BrowserAdapter, BrowserDetection,
    BrowserScript, CapabilityContext, DetectionConfidence, DetectionContext, InstrumentContext,
    Instrumentation, MapContext, MapOutcome, RuntimeAdapter, RuntimeCapability,
};
use engine_code::load_project;
use engine_domain::{SourceResolution, SpanId, Step, StepKind, StepStatus, TraceId};
use engine_launch::{
    NodeKind, Ownership, PlanEvidence, PlanSource, ReadinessCheck, RunCommand, RunNode, RunPlan,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::tempdir;
use tokio::time::sleep;

fn project(root: &Path) {
    fs::create_dir_all(root).unwrap();
    fs::write(root.join("README.md"), "Demo\n").unwrap();
    fs::write(
        root.join("package.json"),
        r#"{"scripts":{"start":"node server.mjs"}}"#,
    )
    .unwrap();
}

async fn wait_for_index(engine: &Engine) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let status = engine.index_status();
        if status.state != engine::IndexRunState::Running {
            assert_eq!(status.state, engine::IndexRunState::Ready, "{status:?}");
            return;
        }
        assert!(Instant::now() < deadline, "index timed out");
        sleep(Duration::from_millis(10)).await;
    }
}

struct FakeAdapter;

impl RuntimeAdapter for FakeAdapter {
    fn id(&self) -> &'static str {
        "fake"
    }

    fn version(&self) -> &'static str {
        "0.1.0"
    }

    fn detect(&self, _context: &DetectionContext<'_>) -> Vec<AdapterDetection> {
        vec![AdapterDetection {
            adapter_id: "fake".to_owned(),
            framework: Some("Fake".to_owned()),
            confidence: DetectionConfidence::High,
            evidence: vec![PlanEvidence {
                path: "fake.toml".to_owned(),
                line: Some(1),
                summary: "fake project".to_owned(),
            }],
        }]
    }

    fn plan(
        &self,
        _detection: &AdapterDetection,
        _context: &engine_adapter_api::PlanContext<'_>,
    ) -> Vec<RunPlan> {
        vec![RunPlan {
            schema_version: 1,
            title: "fake adapter plan".to_owned(),
            source: PlanSource::Adapter,
            preview: None,
            prep: Vec::new(),
            nodes: vec![RunNode {
                id: "app".to_owned(),
                label: "Fake app".to_owned(),
                kind: NodeKind::App,
                command: RunCommand {
                    program: "sh".to_owned(),
                    args: vec!["-c".to_owned(), "echo ready; sleep 30".to_owned()],
                },
                cwd: ".".to_owned(),
                env: BTreeMap::new(),
                ports: Vec::new(),
                readiness: vec![ReadinessCheck::Log {
                    pattern: "ready".to_owned(),
                    timeout_ms: 8_000,
                }],
                depends_on: Vec::new(),
                ownership: Ownership::EngineOwned,
                evidence: vec![PlanEvidence {
                    path: "fake.toml".to_owned(),
                    line: Some(1),
                    summary: "fake node".to_owned(),
                }],
            }],
            detected_fingerprint: None,
            confirmed_fingerprint: None,
            created_at_ms: 1,
            updated_at_ms: 2,
        }]
    }

    fn instrument(
        &self,
        _node: &RunNode,
        _context: &InstrumentContext<'_>,
    ) -> Result<Instrumentation, AdapterError> {
        Ok(Instrumentation::default())
    }

    fn map(&self, _step: &mut Step, _context: &MapContext<'_>) -> MapOutcome {
        MapOutcome::default()
    }

    fn capabilities(&self, _context: &CapabilityContext<'_>) -> Vec<RuntimeCapability> {
        vec![RuntimeCapability {
            adapter_id: "fake".to_owned(),
            version: Some("0.1.0".to_owned()),
            state: "available".to_owned(),
            reason: Some("fake runtime adapter".to_owned()),
        }]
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
            adapter_id: "fake-browser".to_owned(),
            evidence: Vec::new(),
        })
    }
    fn script(&self) -> BrowserScript {
        BrowserScript {
            id: "fake-browser".to_owned(),
            version: "0.1.0".to_owned(),
            source: "",
        }
    }
    fn map(&self, _step: &mut Step, _context: &MapContext<'_>) -> MapOutcome {
        MapOutcome::default()
    }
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

#[test]
fn adapter_contract_type_checks_at_compile_time() {
    let dir = tempdir().unwrap();
    let files = load_project(dir.path()).unwrap();
    let detection = AdapterDetection {
        adapter_id: "fake".to_owned(),
        framework: None,
        confidence: DetectionConfidence::High,
        evidence: Vec::new(),
    };
    let detection_context = DetectionContext {
        root: dir.path(),
        files: &files,
    };
    let map_context = MapContext {
        root: dir.path(),
        files: &files,
    };
    let mut registry = AdapterRegistry::new();
    registry.register_runtime(Arc::new(FakeAdapter));
    registry.register_browser(Arc::new(FakeBrowser));
    assert_eq!(registry.plan_candidates(&detection_context).len(), 1);
    let mut step = step();
    assert!(!registry.map(&mut step, &map_context).changed);
    assert_eq!(registry.browser_scripts(&detection_context).len(), 1);
    assert_eq!(detection.adapter_id, "fake");
}

#[tokio::test]
async fn engine_with_no_adapters_reports_honest_runtime_unavailability() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    project(&root);
    let engine = Engine::new(&dir.path().join("data")).unwrap();
    let capabilities = engine.capabilities().await;
    assert_eq!(capabilities.runtime_adapters.len(), 1);
    assert_eq!(capabilities.runtime_adapters[0].adapter_id, "none");
    assert_eq!(capabilities.runtime_adapters[0].state, "unavailable");
    assert!(
        capabilities.runtime_adapters[0]
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("no runtime adapter"))
    );
    engine.open_project(&root).await.unwrap();
    wait_for_index(&engine).await;
    let view = engine.run_plan_view().await.unwrap();
    assert!(view.detected.is_some());
    let error = engine.start_plan().await.expect_err("no saved plan exists");
    assert!(error.to_string().contains("no run plan"));
}

#[tokio::test]
async fn engine_with_an_adapter_includes_plans_capabilities_and_combined_fingerprint() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    project(&root);
    let mut registry = AdapterRegistry::new();
    registry.register_runtime(Arc::new(FakeAdapter));
    registry.register_browser(Arc::new(FakeBrowser));
    let engine = Engine::new_with_adapters(&dir.path().join("data"), Arc::new(registry)).unwrap();
    let capabilities = engine.capabilities().await;
    assert_eq!(capabilities.runtime_adapters.len(), 1);
    assert_eq!(capabilities.runtime_adapters[0].adapter_id, "fake");
    assert_eq!(capabilities.runtime_adapters[0].state, "available");
    assert_eq!(
        capabilities.runtime_adapters[0].version.as_deref(),
        Some("0.1.0")
    );

    engine.open_project(&root).await.unwrap();
    wait_for_index(&engine).await;
    let view = engine.run_plan_view().await.unwrap();
    let detected = view.detected.expect("detection should run");
    let fake = detected
        .candidates
        .iter()
        .find(|plan| plan.source == PlanSource::Adapter)
        .expect("adapter plan should be included");
    assert_eq!(fake.title, "fake adapter plan");
    assert_eq!(detected.fingerprint.len(), 64);
    assert!(
        detected
            .candidates
            .iter()
            .all(|plan| plan.detected_fingerprint.as_deref() == Some(detected.fingerprint.as_str())),
        "every candidate must share the combined detection fingerprint"
    );
    let capabilities = engine.capabilities().await;
    assert_eq!(capabilities.launch.state, "detected");

    let saved = engine.save_run_plan(fake.clone()).await.unwrap();
    assert!(saved.confirmation_required);
    let confirmed = engine.confirm_run_plan().await.unwrap();
    assert!(!confirmed.changed);
    assert!(!confirmed.confirmation_required);
    let session = engine.start_plan().await.unwrap();
    assert_eq!(session.nodes[0].state, engine_launch::NodeState::Ready);
    engine.stop_session().await.unwrap();
}
