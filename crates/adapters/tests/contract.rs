use engine_adapter_api::{
    AdapterRegistry, BrowserAdapter, CapabilityContext, DetectionContext, GatewayEndpoints,
    InstrumentContext, MapContext, PlanContext, RuntimeAdapter,
};
use engine_adapters::{JvmAdapter, JvmAgentPaths, ReactAdapter, SpringBootAdapter};
use engine_code::load_project;
use engine_domain::{
    AdapterProvenance, SessionId, SourceResolution, SpanId, Step, StepKind, StepStatus, TraceId,
};
use engine_launch::{NodeKind, Ownership, RunCommand, RunNode};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::tempdir;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn plain() -> PathBuf {
    repo().join("fixtures/jvm-plain")
}

fn spring() -> PathBuf {
    repo().join("fixtures/web-spring")
}

fn fake_paths(root: &Path) -> JvmAgentPaths {
    let java = root.join("java");
    let maven = root.join("mvn");
    let otel = root.join("otel.jar");
    let extension = root.join("extension.jar");
    for file in [&java, &maven, &otel, &extension] {
        fs::write(file, b"test").unwrap();
    }
    JvmAgentPaths::new(java, maven, otel, extension)
}

fn node() -> RunNode {
    RunNode {
        id: "app".to_owned(),
        label: "app".to_owned(),
        kind: NodeKind::App,
        command: RunCommand {
            program: "java".to_owned(),
            args: vec!["-jar".to_owned(), "app.jar".to_owned()],
        },
        cwd: ".".to_owned(),
        env: Default::default(),
        ports: Vec::new(),
        readiness: Vec::new(),
        depends_on: Vec::new(),
        ownership: Ownership::EngineOwned,
        evidence: Vec::new(),
    }
}

fn step(language: Option<&str>, kind: StepKind, attributes: serde_json::Value) -> Step {
    Step {
        id: SpanId::parse("1111111111111111").unwrap(),
        trace_id: TraceId::parse("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap(),
        action_id: None,
        parent_id: None,
        kind,
        stage: engine_domain::Stage::Backend,
        name: "step".to_owned(),
        service: None,
        status: StepStatus::Ok,
        error: None,
        started_at_ms: 1,
        duration_ms: 1,
        attributes,
        source: None,
        source_resolution: SourceResolution::Unknown,
        call_site: None,
        frames: Vec::new(),
        links: Vec::new(),
        language: language.map(str::to_owned),
        process_id: None,
        adapter: None,
        raw_evidence: None,
        values: Vec::new(),
    }
}

fn assert_runtime_contract(
    adapter: Arc<dyn RuntimeAdapter>,
    root: &Path,
    expect_plan: bool,
    instrument: bool,
) {
    let files = load_project(root).unwrap();
    let detection = DetectionContext {
        root,
        files: &files,
    };
    assert!(!adapter.id().is_empty());
    assert!(!adapter.version().is_empty());
    let detections = adapter.detect(&detection);
    assert!(!detections.is_empty(), "{} did not detect", adapter.id());
    let plan_context = PlanContext {
        root,
        files: &files,
    };
    let plans = detections
        .iter()
        .flat_map(|detection| adapter.plan(detection, &plan_context))
        .collect::<Vec<_>>();
    assert_eq!(
        plans.is_empty(),
        !expect_plan,
        "{} plan presence",
        adapter.id()
    );
    let mut registry = AdapterRegistry::new();
    registry.register_runtime(Arc::clone(&adapter));
    assert_eq!(
        registry
            .plan_candidates(&DetectionContext {
                root,
                files: &files
            })
            .len(),
        usize::from(expect_plan),
        "{} registry plan candidates",
        adapter.id()
    );
    let capabilities = registry.runtime_capabilities(&CapabilityContext {
        root: Some(root),
        files: Some(&files),
        active_agents: &[],
    });
    assert!(
        capabilities
            .iter()
            .any(|capability| capability.adapter_id == adapter.id()),
        "{} capability missing",
        adapter.id()
    );
    let session = SessionId::generate();
    let instrument_context = InstrumentContext {
        project_root: root,
        session_id: &session,
        gateway: GatewayEndpoints {
            otlp_http_endpoint: "http://127.0.0.1:43124/v1/traces".to_owned(),
            otlp_grpc_endpoint: "http://127.0.0.1:43125".to_owned(),
            ingest_token: "token".to_owned(),
            agent_endpoint: "http://127.0.0.1:43124/v1/agent/hello".to_owned(),
        },
    };
    let result = adapter.instrument(&node(), &instrument_context);
    if instrument {
        assert!(
            result.is_ok(),
            "{} instrument: {:?}",
            adapter.id(),
            result.err()
        );
    } else {
        assert!(result.is_ok(), "{} instrument must fail open", adapter.id());
    }
    let mut mapped = step(
        Some("java"),
        StepKind::Method,
        json!({"code.namespace": "com.example.App", "code.function": "run", "engine.span.kind": "method"}),
    );
    let map_context = MapContext {
        root,
        files: &files,
    };
    let _ = registry.map(&mut mapped, &map_context);
    assert!(mapped.attributes.is_object());
}

#[test]
fn runtime_adapters_satisfy_the_shared_contract() {
    let artifacts = tempdir().unwrap();
    assert_runtime_contract(
        Arc::new(JvmAdapter::new(fake_paths(artifacts.path()))),
        &plain(),
        true,
        true,
    );
    assert_runtime_contract(Arc::new(SpringBootAdapter::new()), &spring(), false, false);
}

#[test]
fn browser_adapter_satisfies_the_shared_contract() {
    let root = spring();
    let files = load_project(&root).unwrap();
    let adapter = ReactAdapter::new();
    let detection = adapter
        .detect(&DetectionContext {
            root: &root,
            files: &files,
        })
        .expect("React detection");
    assert_eq!(detection.adapter_id, "react");
    let script = adapter.script();
    assert_eq!(script.id, "react");
    assert!(!script.version.is_empty());
    assert!(script.source.contains("__reactFiber$"));
    let mut registry = AdapterRegistry::new();
    registry.register_browser(Arc::new(adapter));
    let capabilities = registry.browser_capabilities(&DetectionContext {
        root: &root,
        files: &files,
    });
    assert_eq!(capabilities[0].adapter_id, "react");
    assert_eq!(capabilities[0].state, "available");
    let scripts = registry.browser_scripts(&DetectionContext {
        root: &root,
        files: &files,
    });
    assert_eq!(scripts.len(), 1);
    let mut mapped = step(
        None,
        StepKind::UiEvent,
        json!({
            "react.component": "App",
            "react.handler": "loadOrders",
            "react.stack": "App"
        }),
    );
    registry.map(
        &mut mapped,
        &MapContext {
            root: &root,
            files: &files,
        },
    );
    assert_eq!(mapped.adapter.unwrap().adapter_id, "react");
}

#[test]
fn removing_each_builtin_leaves_the_remaining_paths_honest() {
    let artifacts = tempdir().unwrap();
    let plain_root = plain();
    let spring_root = spring();
    let plain_files = load_project(&plain_root).unwrap();
    let spring_files = load_project(&spring_root).unwrap();
    let plain_context = DetectionContext {
        root: &plain_root,
        files: &plain_files,
    };
    let spring_context = DetectionContext {
        root: &spring_root,
        files: &spring_files,
    };
    let mut all = AdapterRegistry::new();
    all.register_runtime(Arc::new(JvmAdapter::new(fake_paths(artifacts.path()))));
    all.register_runtime(Arc::new(SpringBootAdapter::new()));
    all.register_browser(Arc::new(ReactAdapter::new()));
    assert_eq!(all.plan_candidates(&plain_context).len(), 1);
    assert_eq!(all.plan_candidates(&spring_context).len(), 1);
    assert_eq!(all.browser_scripts(&spring_context).len(), 1);
    assert_eq!(
        all.runtime_capabilities(&CapabilityContext {
            root: Some(&spring_root),
            files: Some(&spring_files),
            active_agents: &[],
        })
        .len(),
        2
    );

    let mut no_spring = AdapterRegistry::new();
    no_spring.register_runtime(Arc::new(JvmAdapter::new(fake_paths(artifacts.path()))));
    no_spring.register_browser(Arc::new(ReactAdapter::new()));
    assert_eq!(no_spring.plan_candidates(&spring_context).len(), 1);
    assert_eq!(no_spring.browser_scripts(&spring_context).len(), 1);
    assert_eq!(
        no_spring
            .runtime_capabilities(&CapabilityContext {
                root: Some(&spring_root),
                files: Some(&spring_files),
                active_agents: &[],
            })
            .len(),
        1
    );

    let mut no_react = AdapterRegistry::new();
    no_react.register_runtime(Arc::new(JvmAdapter::new(fake_paths(artifacts.path()))));
    no_react.register_runtime(Arc::new(SpringBootAdapter::new()));
    assert_eq!(no_react.plan_candidates(&spring_context).len(), 1);
    assert!(no_react.browser_scripts(&spring_context).is_empty());
    assert!(no_react.browser_capabilities(&spring_context).is_empty());

    let mut no_jvm = AdapterRegistry::new();
    no_jvm.register_runtime(Arc::new(SpringBootAdapter::new()));
    no_jvm.register_browser(Arc::new(ReactAdapter::new()));
    assert!(no_jvm.plan_candidates(&spring_context).is_empty());
    assert_eq!(no_jvm.browser_scripts(&spring_context).len(), 1);
    let empty = AdapterRegistry::new();
    assert!(empty.plan_candidates(&plain_context).is_empty());
    assert!(
        empty
            .runtime_capabilities(&CapabilityContext::default())
            .is_empty()
    );
    assert!(empty.browser_scripts(&plain_context).is_empty());
    let _ = AdapterProvenance {
        adapter_id: "test".to_owned(),
        version: "0.1.0".to_owned(),
        agent_id: None,
        agent_version: None,
    };
}
