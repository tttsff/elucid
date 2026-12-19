use engine_adapter_api::{
    AdapterDetection, AdapterError, CapabilityContext, DetectionConfidence, DetectionContext,
    InstrumentContext, Instrumentation, MapContext, MapOutcome, PlanContext, RuntimeAdapter,
    RuntimeCapability,
};
use engine_domain::{Step, StepKind};
use engine_launch::{PlanEvidence, RunNode, RunPlan};
use regex::Regex;
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

const ADAPTER_ID: &str = "spring-boot";
const ADAPTER_VERSION: &str = "0.1.0";

/// Optional Spring Boot enrichment. It only annotates observed Steps; it
/// never manufactures Steps from static files or annotations.
#[derive(Debug, Clone, Default)]
pub struct SpringBootAdapter;

impl SpringBootAdapter {
    pub fn new() -> Self {
        Self
    }

    fn evidence(&self, root: &Path) -> Vec<PlanEvidence> {
        let mut evidence = Vec::new();
        for file in ["pom.xml", "build.gradle", "build.gradle.kts"] {
            let Ok(text) = fs::read_to_string(root.join(file)) else {
                continue;
            };
            if text.contains("spring-boot") {
                evidence.push(PlanEvidence {
                    path: file.to_owned(),
                    line: None,
                    summary: "Spring Boot dependency or plugin marker".to_owned(),
                });
            }
            if text.contains("spring-boot-starter-actuator") {
                evidence.push(PlanEvidence {
                    path: file.to_owned(),
                    line: None,
                    summary: "Spring Boot actuator readiness marker".to_owned(),
                });
            }
        }
        evidence
    }
}

fn attribute<'a>(step: &'a Step, key: &str) -> Option<&'a str> {
    step.attributes.get(key).and_then(Value::as_str)
}

fn set_attribute(step: &mut Step, key: &str, value: impl Into<String>) -> bool {
    let Some(object) = step.attributes.as_object_mut() else {
        return false;
    };
    let value = Value::String(value.into());
    if object.get(key) == Some(&value) {
        return false;
    }
    object.insert(key.to_owned(), value);
    true
}

fn annotation_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r#"@(RestController|Controller|Service|Repository|Component|RequestMapping|GetMapping|PostMapping|PutMapping|DeleteMapping|PatchMapping)\b(?:\s*\(([^)]*)\))?"#)
            .expect("spring annotation regex is valid")
    })
}

fn quoted_path(arguments: Option<&str>) -> Option<String> {
    let arguments = arguments?;
    let start = arguments.find('"')?;
    let rest = &arguments[start + 1..];
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}

#[derive(Debug, Default)]
struct SpringSource {
    component: Option<String>,
    class_route: Option<String>,
    method_route: Option<String>,
}

fn spring_source(step: &Step, context: &MapContext<'_>) -> Option<SpringSource> {
    let namespace = attribute(step, "code.namespace")?;
    let method_name = attribute(step, "code.function")?;
    let file = step
        .source
        .as_ref()
        .and_then(|source| context.files.find_exact(&source.path))
        .or_else(|| {
            attribute(step, "code.filepath").and_then(|path| context.files.match_source_path(path))
        })?;
    let text = fs::read_to_string(context.root.join(&file.relative_path)).ok()?;
    let simple = namespace.rsplit('.').next().unwrap_or(namespace);
    let class_index = text.find(&format!("class {simple}"))?;
    let mut result = SpringSource::default();
    let class_part = &text[..class_index];
    for capture in annotation_regex().captures_iter(class_part) {
        let name = capture
            .get(1)
            .map(|value| value.as_str())
            .unwrap_or_default();
        match name {
            "RestController" | "Controller" => result.component = Some("controller".to_owned()),
            "Service" => result.component = Some("service".to_owned()),
            "Repository" => result.component = Some("repository".to_owned()),
            "Component" => result.component = Some("component".to_owned()),
            "RequestMapping" => {
                result.class_route = quoted_path(capture.get(2).map(|value| value.as_str()));
            }
            _ => {}
        }
    }
    let method_index = find_method(&text, method_name, class_index + 1)?;
    let method_part = &text[class_index..method_index];
    for capture in annotation_regex().captures_iter(method_part) {
        let name = capture
            .get(1)
            .map(|value| value.as_str())
            .unwrap_or_default();
        if matches!(
            name,
            "RequestMapping"
                | "GetMapping"
                | "PostMapping"
                | "PutMapping"
                | "DeleteMapping"
                | "PatchMapping"
        ) {
            result.method_route = quoted_path(capture.get(2).map(|value| value.as_str()));
        }
    }
    Some(result)
}

fn find_method(text: &str, method: &str, from: usize) -> Option<usize> {
    let needle = format!("{method}(");
    text[from..].find(&needle).map(|index| from + index)
}

fn join_route(class: Option<&str>, method: Option<&str>) -> Option<String> {
    if class.is_none() && method.is_none() {
        return None;
    }
    let prefix = class.unwrap_or("").trim_end_matches('/');
    let method = method.unwrap_or("");
    if method.is_empty() || method == "/" {
        return Some(prefix.to_owned());
    }
    if prefix.is_empty() {
        return Some(method.to_owned());
    }
    Some(format!("{prefix}/{}", method.trim_start_matches('/')))
}

impl RuntimeAdapter for SpringBootAdapter {
    fn id(&self) -> &'static str {
        ADAPTER_ID
    }

    fn version(&self) -> &'static str {
        ADAPTER_VERSION
    }

    fn detect(&self, context: &DetectionContext<'_>) -> Vec<AdapterDetection> {
        let evidence = self.evidence(context.root);
        if evidence.is_empty() {
            return Vec::new();
        }
        vec![AdapterDetection {
            adapter_id: ADAPTER_ID.to_owned(),
            framework: Some("spring-boot".to_owned()),
            confidence: DetectionConfidence::High,
            evidence,
        }]
    }

    fn plan(&self, _detection: &AdapterDetection, _context: &PlanContext<'_>) -> Vec<RunPlan> {
        Vec::new()
    }

    fn instrument(
        &self,
        _node: &RunNode,
        _context: &InstrumentContext<'_>,
    ) -> Result<Instrumentation, AdapterError> {
        Ok(Instrumentation::default())
    }

    fn map(&self, step: &mut Step, context: &MapContext<'_>) -> MapOutcome {
        let mut changed = false;
        let mut inferred = false;
        if step.kind == StepKind::HttpServer
            && let Some(route) = attribute(step, "http.route").map(str::to_owned)
        {
            changed |= set_attribute(step, "spring.route", route);
        }
        if step.kind == StepKind::Method
            && let Some(source) = spring_source(step, context)
        {
            if let Some(component) = source.component {
                changed |= set_attribute(step, "spring.component", component);
                inferred = true;
            }
            if let Some(route) = join_route(
                source.class_route.as_deref(),
                source.method_route.as_deref(),
            ) {
                changed |= set_attribute(step, "spring.route", route);
                inferred = true;
            }
            if let (Some(namespace), Some(function)) = (
                attribute(step, "code.namespace"),
                attribute(step, "code.function"),
            ) {
                changed |= set_attribute(step, "spring.handler", format!("{namespace}.{function}"));
                inferred = true;
            }
        }
        if step.kind == StepKind::DbQuery && attribute(step, "db.system").is_some() {
            changed |= set_attribute(step, "spring.data_access", "true");
        }
        MapOutcome { changed, inferred }
    }

    fn capabilities(&self, context: &CapabilityContext<'_>) -> Vec<RuntimeCapability> {
        let available = context
            .root
            .is_some_and(|root| !self.evidence(root).is_empty());
        vec![RuntimeCapability {
            adapter_id: ADAPTER_ID.to_owned(),
            version: Some(ADAPTER_VERSION.to_owned()),
            state: if available {
                "available"
            } else {
                "unavailable"
            }
            .to_owned(),
            reason: Some(if available {
                "Spring Boot detected; route/controller/data-access enrichment is available"
                    .to_owned()
            } else {
                "no Spring Boot project detected".to_owned()
            }),
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jvm::{JvmAdapter, JvmAgentPaths};
    use engine_adapter_api::{
        AgentSummary, BrowserAdapter, CapabilityContext, DetectionContext, MapContext,
    };
    use engine_code::load_project;
    use engine_domain::{
        AdapterProvenance, SessionId, SourceResolution, SpanId, Step, StepStatus, TraceId,
    };
    use engine_launch::{NodeKind, Ownership, RunCommand, RunNode};
    use serde_json::json;
    use std::collections::BTreeMap;
    use tempfile::tempdir;

    fn project() -> tempfile::TempDir {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join("src/main/java/com/example")).unwrap();
        fs::write(
            dir.path().join("pom.xml"),
            "<project><artifactId>demo</artifactId><dependencies><dependency><artifactId>spring-boot-starter-web</artifactId></dependency></dependencies></project>",
        )
        .unwrap();
        fs::write(
            dir.path()
                .join("src/main/java/com/example/OrderController.java"),
            r#"
@RestController
@RequestMapping("/api/orders")
public class OrderController {
    @GetMapping("/{id}")
    public String find(String id) { return id; }

    @Service
    class Inner {}
}
"#,
        )
        .unwrap();
        dir
    }

    fn step(kind: StepKind, attributes: Value) -> Step {
        Step {
            id: SpanId::parse("1111111111111111").unwrap(),
            trace_id: TraceId::parse("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap(),
            action_id: None,
            parent_id: None,
            kind,
            stage: engine_domain::Stage::Backend,
            name: "OrderController.find".to_owned(),
            service: Some("orders".to_owned()),
            status: StepStatus::Ok,
            error: None,
            started_at_ms: 1,
            duration_ms: 2,
            attributes,
            source: Some(engine_domain::SourceRef {
                path: "src/main/java/com/example/OrderController.java".to_owned(),
                start_line: 1,
                start_column: 1,
                end_line: None,
                end_column: None,
                symbol: Some("find".to_owned()),
                language: Some("java".to_owned()),
                resolution: SourceResolution::Direct,
                resolved_by: Some("otlp".to_owned()),
                file_hash: None,
                ucm_node_id: None,
            }),
            source_resolution: SourceResolution::Direct,
            call_site: None,
            frames: Vec::new(),
            links: Vec::new(),
            language: Some("java".to_owned()),
            process_id: None,
            adapter: Some(AdapterProvenance {
                adapter_id: "jvm".to_owned(),
                version: "0.1.0".to_owned(),
                agent_id: None,
                agent_version: None,
            }),
            raw_evidence: None,
            values: Vec::new(),
        }
    }

    fn node() -> RunNode {
        RunNode {
            id: "app".to_owned(),
            label: "orders".to_owned(),
            kind: NodeKind::App,
            command: RunCommand {
                program: "java".to_owned(),
                args: vec!["-jar".to_owned(), "app.jar".to_owned()],
            },
            cwd: ".".to_owned(),
            env: BTreeMap::new(),
            ports: Vec::new(),
            readiness: Vec::new(),
            depends_on: Vec::new(),
            ownership: Ownership::EngineOwned,
            evidence: Vec::new(),
        }
    }

    #[test]
    fn detects_spring_and_reports_it_separately() {
        let dir = project();
        let files = load_project(dir.path()).unwrap();
        let adapter = SpringBootAdapter::new();
        let detections = adapter.detect(&DetectionContext {
            root: dir.path(),
            files: &files,
        });
        assert_eq!(detections.len(), 1);
        assert_eq!(detections[0].adapter_id, "spring-boot");
        assert_eq!(detections[0].framework.as_deref(), Some("spring-boot"));
        let capabilities = adapter.capabilities(&CapabilityContext {
            root: Some(dir.path()),
            files: Some(&files),
            active_agents: &[],
        });
        assert_eq!(capabilities[0].adapter_id, "spring-boot");
        assert_eq!(capabilities[0].state, "available");
        assert_eq!(adapter.version(), "0.1.0");
    }

    #[test]
    fn enriches_observed_steps_without_creating_steps() {
        let dir = project();
        let files = load_project(dir.path()).unwrap();
        let adapter = SpringBootAdapter::new();
        let context = MapContext {
            root: dir.path(),
            files: &files,
        };
        let mut controller = step(
            StepKind::Method,
            json!({
                "code.namespace": "com.example.OrderController",
                "code.function": "find",
                "engine.span.kind": "method"
            }),
        );
        let outcome = adapter.map(&mut controller, &context);
        assert!(outcome.changed);
        assert!(outcome.inferred);
        assert_eq!(controller.attributes["spring.component"], "controller");
        assert_eq!(controller.attributes["spring.route"], "/api/orders/{id}");
        assert_eq!(
            controller.attributes["spring.handler"],
            "com.example.OrderController.find"
        );

        let mut server = step(
            StepKind::HttpServer,
            json!({"http.route": "/api/orders/{id}"}),
        );
        assert!(adapter.map(&mut server, &context).changed);
        assert_eq!(server.attributes["spring.route"], "/api/orders/{id}");

        let mut database = step(StepKind::DbQuery, json!({"db.system": "h2"}));
        assert!(adapter.map(&mut database, &context).changed);
        assert_eq!(database.attributes["spring.data_access"], "true");

        let mut unrelated = step(
            StepKind::Method,
            json!({"code.namespace": "com.example.Other"}),
        );
        let outcome = adapter.map(&mut unrelated, &context);
        assert!(!outcome.changed);
    }

    #[test]
    fn web_spring_fixture_has_spring_jdbc_external_and_react_metadata() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/web-spring")
            .canonicalize()
            .expect("web-spring fixture");
        let pom = fs::read_to_string(root.join("pom.xml")).unwrap();
        for expected in [
            "4.2.1",
            "spring-boot-starter-web",
            "spring-boot-starter-jdbc",
            "spring-boot-starter-actuator",
            "com.h2database",
        ] {
            assert!(pom.contains(expected), "pom is missing {expected}");
        }
        let controller = fs::read_to_string(
            root.join("src/main/java/dev/engine/fixture/spring/OrderController.java"),
        )
        .unwrap();
        assert!(controller.contains("@RestController"));
        assert!(controller.contains("@RequestMapping(\"/api/orders\")"));
        assert!(controller.contains("@GetMapping"));
        let service = fs::read_to_string(
            root.join("src/main/java/dev/engine/fixture/spring/OrderService.java"),
        )
        .unwrap();
        assert!(service.contains("@Service"));
        let repository = fs::read_to_string(
            root.join("src/main/java/dev/engine/fixture/spring/OrderRepository.java"),
        )
        .unwrap();
        assert!(repository.contains("@Repository"));
        assert!(repository.contains("JdbcTemplate"));
        let external = fs::read_to_string(
            root.join("src/main/java/dev/engine/fixture/spring/ExternalClient.java"),
        )
        .unwrap();
        assert!(external.contains("java.net.http"));
        assert!(external.contains("192.0.2.1"));
        let package = fs::read_to_string(root.join("web/package.json")).unwrap();
        assert!(package.contains("\"react\""));
        assert!(package.contains("\"vite\""));
        let app = fs::read_to_string(root.join("web/src/App.tsx")).unwrap();
        assert!(app.contains("loadOrders"));
        assert!(app.contains("/api/orders"));
        assert!(root.join("src/main/resources/static/index.html").is_file());
        let static_dir = root.join("src/main/resources/static/assets");
        let assets = fs::read_dir(static_dir)
            .unwrap()
            .flatten()
            .collect::<Vec<_>>();
        assert!(
            assets
                .iter()
                .any(|entry| entry.path().to_string_lossy().ends_with(".js.map")),
            "source map missing from the committed React build"
        );
        assert!(
            assets
                .iter()
                .any(|entry| entry.path().to_string_lossy().ends_with(".js")),
            "React bundle missing"
        );
        let files = load_project(&root).unwrap();
        let paths = JvmAgentPaths::new("java", "mvn", "otel.jar", "extension.jar");
        let jvm = JvmAdapter::new(paths);
        let detections = jvm.detect(&DetectionContext {
            root: &root,
            files: &files,
        });
        assert_eq!(detections.len(), 1);
        let plans = jvm.plan(
            &detections[0],
            &PlanContext {
                root: &root,
                files: &files,
            },
        );
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].nodes[0].command.program, "java");
        assert_eq!(
            plans[0].nodes[0].command.args[1],
            "target/web-spring-0.1.0.jar"
        );
        assert_eq!(
            plans[0].nodes[0].readiness[0],
            engine_launch::ReadinessCheck::Http {
                port: "http".to_owned(),
                path: "/actuator/health".to_owned(),
                want_status: Some(200),
                timeout_ms: 30_000
            }
        );
        assert_eq!(plans[0].nodes[0].ports[0].env, "SERVER_PORT");
        let spring = SpringBootAdapter::new();
        let spring_detection = spring
            .detect(&DetectionContext {
                root: &root,
                files: &files,
            })
            .into_iter()
            .next()
            .expect("Spring detection");
        assert_eq!(spring_detection.framework.as_deref(), Some("spring-boot"));
        let react = crate::ReactAdapter::new();
        let react_detection = react
            .detect(&DetectionContext {
                root: &root,
                files: &files,
            })
            .expect("React detection in the web subproject");
        assert_eq!(react_detection.evidence[0].path, "web/package.json");
    }

    #[test]
    fn does_not_claim_spring_for_plain_projects_and_never_plans() {
        let dir = tempdir().unwrap();
        fs::write(
            dir.path().join("pom.xml"),
            "<project><artifactId>plain</artifactId></project>",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/main/java/com/example")).unwrap();
        fs::write(
            dir.path().join("src/main/java/com/example/App.java"),
            "package com.example; public class App {}",
        )
        .unwrap();
        let files = load_project(dir.path()).unwrap();
        let adapter = SpringBootAdapter::new();
        assert!(
            adapter
                .detect(&DetectionContext {
                    root: dir.path(),
                    files: &files
                })
                .is_empty()
        );
        let detection = AdapterDetection {
            adapter_id: "spring-boot".to_owned(),
            framework: None,
            confidence: DetectionConfidence::High,
            evidence: Vec::new(),
        };
        assert!(
            adapter
                .plan(
                    &detection,
                    &PlanContext {
                        root: dir.path(),
                        files: &files
                    }
                )
                .is_empty()
        );
        let capabilities = adapter.capabilities(&CapabilityContext {
            root: Some(dir.path()),
            files: Some(&files),
            active_agents: &[],
        });
        assert_eq!(capabilities[0].state, "unavailable");
        let _ = SessionId::generate();
        let _ = node();
        let _: Option<AgentSummary> = None;
    }
}
