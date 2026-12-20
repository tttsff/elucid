use engine_adapter_api::{
    AdapterDetection, AdapterError, AgentDeclaration, CapabilityContext, DetectionConfidence,
    DetectionContext, InstrumentContext, Instrumentation, MapContext, MapOutcome, PlanContext,
    RuntimeAdapter, RuntimeCapability,
};
use engine_domain::{AdapterProvenance, Step};
use engine_launch::{
    NodeKind, Ownership, PlanEvidence, PlanSource, PortSpec, PrepStep, PreviewSpec,
    RUN_PLAN_SCHEMA_VERSION, ReadinessCheck, RunCommand, RunNode, RunPlan,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const ADAPTER_ID: &str = "jvm";
const ADAPTER_VERSION: &str = "0.1.0";
const AGENT_ID: &str = "engine-jvm";
const AGENT_VERSION: &str = "0.1.0";
const PROTOCOL_VERSION: u32 = 1;
const DEFAULT_PORT: u16 = 8080;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JvmAgentPaths {
    pub java: PathBuf,
    pub maven: PathBuf,
    pub otel_agent: PathBuf,
    pub extension: PathBuf,
}

impl JvmAgentPaths {
    pub fn new(
        java: impl Into<PathBuf>,
        maven: impl Into<PathBuf>,
        otel_agent: impl Into<PathBuf>,
        extension: impl Into<PathBuf>,
    ) -> Self {
        Self {
            java: java.into(),
            maven: maven.into(),
            otel_agent: otel_agent.into(),
            extension: extension.into(),
        }
    }

    /// Resolve the built-in artifact locations. Explicit environment overrides
    /// win; otherwise the repository's prepared artifacts and PATH tools are
    /// used. Missing files are reported by the adapter, never assumed.
    pub fn from_environment(repo_root: &Path) -> Self {
        let java = std::env::var_os("ENGINE_JVM_JAVA")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("JAVA_HOME")
                    .map(PathBuf::from)
                    .map(|home| home.join("bin").join("java"))
            })
            .or_else(|| find_on_path("java"))
            .unwrap_or_else(|| PathBuf::from("java"));
        let maven = std::env::var_os("ENGINE_JVM_MAVEN")
            .map(PathBuf::from)
            .or_else(|| find_on_path("mvn"))
            .unwrap_or_else(|| PathBuf::from("mvn"));
        let otel_agent = std::env::var_os("ENGINE_JVM_OTEL_AGENT_JAR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                repo_root
                    .join("agents")
                    .join("jvm")
                    .join("target")
                    .join("otel")
                    .join("opentelemetry-javaagent.jar")
            });
        let extension = std::env::var_os("ENGINE_JVM_AGENT_JAR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                repo_root
                    .join("agents")
                    .join("jvm")
                    .join("target")
                    .join("engine-jvm-agent.jar")
            });
        Self {
            java,
            maven,
            otel_agent,
            extension,
        }
    }

    pub fn missing(&self) -> Vec<String> {
        let mut missing = Vec::new();
        if !self.java.is_file() {
            missing.push(format!("JDK ({})", self.java.display()));
        }
        if !self.otel_agent.is_file() {
            missing.push(format!("OTel Java agent ({})", self.otel_agent.display()));
        }
        if !self.extension.is_file() {
            missing.push(format!(
                "Elucid JVM extension ({})",
                self.extension.display()
            ));
        }
        missing
    }
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

#[derive(Debug, Clone)]
pub struct JvmAdapter {
    paths: JvmAgentPaths,
}

impl JvmAdapter {
    pub fn new(paths: JvmAgentPaths) -> Self {
        Self { paths }
    }

    pub fn paths(&self) -> &JvmAgentPaths {
        &self.paths
    }

    fn maven_project(&self, context: &PlanContext<'_>) -> Option<MavenProject> {
        let text = fs::read_to_string(context.root.join("pom.xml")).ok()?;
        parse_maven(&text, context.root)
    }

    fn instrument_env(
        &self,
        node: &RunNode,
        context: &InstrumentContext<'_>,
    ) -> Result<BTreeMap<String, String>, String> {
        let missing = self.paths.missing();
        if !missing.is_empty() {
            return Err(format!(
                "missing JVM tracing prerequisites: {}",
                missing.join(", ")
            ));
        }
        let (packages, source_root) = java_layout(context.project_root);
        let mut options = Vec::new();
        options.push(format!(
            "-javaagent:{}",
            quote_option(&self.paths.otel_agent.to_string_lossy())?
        ));
        options.push(format!(
            "-Dotel.javaagent.extensions={}",
            quote_option(&self.paths.extension.to_string_lossy())?
        ));
        if !packages.is_empty() {
            options.push(format!(
                "-Dengine.jvm.include={}",
                quote_option(&packages.join(","))?
            ));
        }
        options.push(format!(
            "-Dengine.jvm.sourceRoot={}",
            quote_option(&source_root.to_string_lossy())?
        ));
        let mut env = BTreeMap::new();
        let existing = node.env.get("JAVA_TOOL_OPTIONS").cloned();
        let mut java_tool_options = options.join(" ");
        if let Some(existing) = existing.filter(|value| !value.trim().is_empty()) {
            java_tool_options = format!("{existing} {java_tool_options}");
        }
        env.insert("JAVA_TOOL_OPTIONS".to_owned(), java_tool_options);
        env.insert(
            "OTEL_SERVICE_NAME".to_owned(),
            service_name(&node.label, &node.id),
        );
        env.insert(
            "OTEL_RESOURCE_ATTRIBUTES".to_owned(),
            format!("engine.session.id={}", context.session_id),
        );
        env.insert(
            "OTEL_EXPORTER_OTLP_TRACES_ENDPOINT".to_owned(),
            context.gateway.otlp_http_endpoint.clone(),
        );
        env.insert(
            "OTEL_EXPORTER_OTLP_TRACES_HEADERS".to_owned(),
            format!("Authorization=Bearer {}", context.gateway.ingest_token),
        );
        env.insert(
            "OTEL_EXPORTER_OTLP_PROTOCOL".to_owned(),
            "http/protobuf".to_owned(),
        );
        env.insert("OTEL_TRACES_EXPORTER".to_owned(), "otlp".to_owned());
        env.insert("OTEL_METRICS_EXPORTER".to_owned(), "none".to_owned());
        env.insert("OTEL_LOGS_EXPORTER".to_owned(), "none".to_owned());
        env.insert("OTEL_TRACES_SAMPLER".to_owned(), "always_on".to_owned());
        env.insert("OTEL_JAVAAGENT_ENABLED".to_owned(), "true".to_owned());
        env.insert("OTEL_BSP_SCHEDULE_DELAY".to_owned(), "200".to_owned());
        env.insert("OTEL_BSP_MAX_EXPORT_BATCH_SIZE".to_owned(), "1".to_owned());
        env.insert(
            "ENGINE_AGENT_ENDPOINT".to_owned(),
            context.gateway.agent_endpoint.clone(),
        );
        env.insert(
            "ENGINE_AGENT_TOKEN".to_owned(),
            context.gateway.ingest_token.clone(),
        );
        Ok(env)
    }

    fn available_capability(&self) -> RuntimeCapability {
        let missing = self.paths.missing();
        if missing.is_empty() {
            RuntimeCapability {
                adapter_id: ADAPTER_ID.to_owned(),
                version: Some(ADAPTER_VERSION.to_owned()),
                state: "available".to_owned(),
                reason: Some("JVM extension, OTel Java agent and JDK are available".to_owned()),
            }
        } else {
            RuntimeCapability {
                adapter_id: ADAPTER_ID.to_owned(),
                version: Some(ADAPTER_VERSION.to_owned()),
                state: "unavailable".to_owned(),
                reason: Some(format!("missing {}", missing.join(", "))),
            }
        }
    }
}

fn is_java_node(node: &RunNode) -> bool {
    Path::new(&node.command.program)
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.to_ascii_lowercase())
        .is_some_and(|name| {
            name == "java" || name == "java.exe" || name == "javaw" || name == "javaw.exe"
        })
}

fn safe_component(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && !value.contains("..")
        && !value.starts_with('.')
        && value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
        })
}

fn service_name(label: &str, id: &str) -> String {
    let candidate = if label.trim().is_empty() { id } else { label };
    candidate
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
                character
            } else {
                '-'
            }
        })
        .collect()
}

fn quote_option(value: &str) -> Result<String, String> {
    if value
        .chars()
        .any(|character| matches!(character, '"' | '\n' | '\r' | '\0'))
    {
        return Err(
            "JVM agent option values containing quotes or control characters are not supported"
                .to_owned(),
        );
    }
    if value.chars().any(char::is_whitespace) {
        Ok(format!("\"{value}\""))
    } else {
        Ok(value.to_owned())
    }
}

fn java_layout(root: &Path) -> (Vec<String>, PathBuf) {
    let source_root = root.join("src").join("main").join("java");
    let mut packages = Vec::new();
    collect_packages(&source_root, &mut packages);
    packages.sort();
    packages.dedup();
    (packages, source_root)
}

fn collect_packages(directory: &Path, packages: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_packages(&path, packages);
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("java")
            && let Ok(text) = fs::read_to_string(&path)
            && let Some(package) = text.lines().find_map(|line| {
                let line = line.trim();
                line.strip_prefix("package ")
                    .and_then(|rest| rest.strip_suffix(';'))
                    .map(str::trim)
                    .filter(|package| !package.is_empty())
            })
        {
            packages.push(package.to_owned());
        }
    }
}

impl RuntimeAdapter for JvmAdapter {
    fn id(&self) -> &'static str {
        ADAPTER_ID
    }

    fn version(&self) -> &'static str {
        ADAPTER_VERSION
    }

    fn detect(&self, context: &DetectionContext<'_>) -> Vec<AdapterDetection> {
        let has_pom =
            context.files.find_any("pom.xml").is_some() || context.root.join("pom.xml").is_file();
        let has_gradle = context
            .files
            .find_any("build.gradle")
            .or_else(|| context.files.find_any("build.gradle.kts"))
            .is_some()
            || context.root.join("build.gradle").is_file()
            || context.root.join("build.gradle.kts").is_file();
        let java_count = context
            .files
            .files
            .iter()
            .filter(|file| file.relative_path.ends_with(".java"))
            .count();
        if !has_pom && !has_gradle && java_count == 0 {
            return Vec::new();
        }
        let mut evidence = Vec::new();
        let mut spring = false;
        if has_pom
            && let Ok(text) = fs::read_to_string(context.root.join("pom.xml"))
            && let Some(project) = parse_maven(&text, context.root)
        {
            spring = project.spring_boot;
            evidence.push(PlanEvidence {
                path: "pom.xml".to_owned(),
                line: Some(1),
                summary: format!(
                    "Maven project {} {} ({})",
                    project.artifact_id, project.version, project.packaging
                ),
            });
        } else if has_pom {
            evidence.push(PlanEvidence {
                path: "pom.xml".to_owned(),
                line: Some(1),
                summary: "Maven project marker".to_owned(),
            });
        }
        if has_gradle {
            evidence.push(PlanEvidence {
                path: if context.files.find_any("build.gradle").is_some()
                    || context.root.join("build.gradle").is_file()
                {
                    "build.gradle".to_owned()
                } else {
                    "build.gradle.kts".to_owned()
                },
                line: Some(1),
                summary: "Gradle project marker".to_owned(),
            });
        }
        if java_count > 0 {
            evidence.push(PlanEvidence {
                path: "src/main/java".to_owned(),
                line: None,
                summary: format!("{java_count} Java source files"),
            });
        }
        if spring {
            evidence.push(PlanEvidence {
                path: "pom.xml".to_owned(),
                line: None,
                summary: "Spring Boot dependency or plugin marker".to_owned(),
            });
        }
        let confidence = match (has_pom, has_gradle, java_count > 0) {
            (true, _, true) => DetectionConfidence::High,
            (true, _, false) => DetectionConfidence::Medium,
            // Gradle projects have no Maven-backed instrumentable plan yet.
            _ => DetectionConfidence::Low,
        };
        vec![AdapterDetection {
            adapter_id: ADAPTER_ID.to_owned(),
            framework: spring.then(|| "spring-boot".to_owned()),
            confidence,
            evidence,
        }]
    }

    fn plan(&self, _detection: &AdapterDetection, context: &PlanContext<'_>) -> Vec<RunPlan> {
        let Some(project) = self.maven_project(context) else {
            return Vec::new();
        };
        if project.packaging != "jar"
            || !safe_component(&project.artifact_id)
            || !safe_component(&project.version)
        {
            return Vec::new();
        }
        let port = project.server_port.unwrap_or(DEFAULT_PORT);
        let port_env = if project.spring_boot {
            "SERVER_PORT"
        } else {
            "PORT"
        };
        let readiness = if project.spring_boot && project.actuator {
            "/actuator/health"
        } else {
            "/health"
        };
        let jar_name = format!("target/{}-{}.jar", project.artifact_id, project.version);
        let mut node_evidence = Vec::new();
        node_evidence.push(PlanEvidence {
            path: "pom.xml".to_owned(),
            line: Some(1),
            summary: format!(
                "Runnable jar target/{}-{}.jar",
                project.artifact_id, project.version
            ),
        });
        node_evidence.push(PlanEvidence {
            path: "src/main/java".to_owned(),
            line: None,
            summary: "Java application sources".to_owned(),
        });
        node_evidence.push(PlanEvidence {
            path: format!("target/{}-{}.jar", project.artifact_id, project.version),
            line: None,
            summary: format!("HTTP readiness {readiness} on preferred port {port}"),
        });
        let java_home = self
            .paths
            .java
            .parent()
            .and_then(Path::parent)
            .map(|home| {
                BTreeMap::from([("JAVA_HOME".to_owned(), home.to_string_lossy().into_owned())])
            })
            .unwrap_or_default();
        vec![RunPlan {
            schema_version: RUN_PLAN_SCHEMA_VERSION,
            title: format!("JVM: {}", project.artifact_id),
            source: PlanSource::Adapter,
            preview: Some(PreviewSpec {
                node_id: "app".to_owned(),
                port: "http".to_owned(),
                path: "/".to_owned(),
            }),
            prep: vec![PrepStep {
                label: format!("Build {} with Maven", project.artifact_id),
                command: RunCommand {
                    program: self.paths.maven.to_string_lossy().into_owned(),
                    args: vec![
                        "-q".to_owned(),
                        "-DskipTests".to_owned(),
                        "package".to_owned(),
                    ],
                },
                cwd: ".".to_owned(),
                env: java_home.clone(),
            }],
            nodes: vec![RunNode {
                id: "app".to_owned(),
                label: project.artifact_id.clone(),
                kind: NodeKind::App,
                command: RunCommand {
                    program: self.paths.java.to_string_lossy().into_owned(),
                    args: vec!["-jar".to_owned(), jar_name],
                },
                cwd: ".".to_owned(),
                env: java_home,
                ports: vec![PortSpec {
                    name: "http".to_owned(),
                    preferred: port,
                    env: port_env.to_owned(),
                }],
                readiness: vec![ReadinessCheck::Http {
                    port: "http".to_owned(),
                    path: readiness.to_owned(),
                    want_status: Some(200),
                    timeout_ms: 30_000,
                }],
                depends_on: Vec::new(),
                ownership: Ownership::EngineOwned,
                evidence: node_evidence,
            }],
            detected_fingerprint: None,
            confirmed_fingerprint: None,
            created_at_ms: now_ms(),
            updated_at_ms: now_ms(),
        }]
    }

    fn instrument(
        &self,
        node: &RunNode,
        context: &InstrumentContext<'_>,
    ) -> Result<Instrumentation, AdapterError> {
        if !is_java_node(node) {
            return Ok(Instrumentation::default());
        }
        let env =
            self.instrument_env(node, context)
                .map_err(|message| AdapterError::Instrument {
                    adapter: ADAPTER_ID.to_owned(),
                    node: node.id.clone(),
                    message,
                })?;
        Ok(Instrumentation {
            env,
            args: Vec::new(),
            agents: vec![AgentDeclaration {
                adapter_id: ADAPTER_ID.to_owned(),
                agent_id: AGENT_ID.to_owned(),
                agent_version: AGENT_VERSION.to_owned(),
                protocol_version: PROTOCOL_VERSION,
            }],
            capabilities: vec![RuntimeCapability {
                adapter_id: ADAPTER_ID.to_owned(),
                version: Some(ADAPTER_VERSION.to_owned()),
                state: "available".to_owned(),
                reason: Some("JVM agent instrumentation configured for this node".to_owned()),
            }],
        })
    }

    fn map(&self, step: &mut Step, _context: &MapContext<'_>) -> MapOutcome {
        if step.adapter.is_none() && step.language.as_deref() == Some("java") {
            step.adapter = Some(AdapterProvenance {
                adapter_id: ADAPTER_ID.to_owned(),
                version: ADAPTER_VERSION.to_owned(),
                agent_id: Some(AGENT_ID.to_owned()),
                agent_version: Some(AGENT_VERSION.to_owned()),
            });
            return MapOutcome {
                changed: true,
                inferred: false,
            };
        }
        MapOutcome::default()
    }

    fn capabilities(&self, context: &CapabilityContext<'_>) -> Vec<RuntimeCapability> {
        if let Some(agent) = context
            .active_agents
            .iter()
            .find(|agent| agent.agent_id == AGENT_ID)
        {
            return vec![RuntimeCapability {
                adapter_id: ADAPTER_ID.to_owned(),
                version: Some(ADAPTER_VERSION.to_owned()),
                state: "attached".to_owned(),
                reason: Some(format!(
                    "{} {} attached (protocol {}, pid {:?})",
                    agent.agent_id, agent.agent_version, agent.protocol_version, agent.pid
                )),
            }];
        }
        vec![self.available_capability()]
    }
}

#[derive(Debug, Clone)]
struct MavenProject {
    artifact_id: String,
    version: String,
    packaging: String,
    spring_boot: bool,
    actuator: bool,
    server_port: Option<u16>,
}

fn parse_maven(text: &str, root: &Path) -> Option<MavenProject> {
    let document = roxmltree::Document::parse(text).ok()?;
    let project = document.root_element();
    let child_text = |node: roxmltree::Node<'_, '_>, name: &str| {
        node.children()
            .find(|child| child.is_element() && child.tag_name().name() == name)
            .and_then(|child| child.text())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    let properties = project
        .children()
        .find(|child| child.is_element() && child.tag_name().name() == "properties")
        .map(|properties| {
            properties
                .children()
                .filter(|child| child.is_element())
                .filter_map(|child| {
                    child
                        .text()
                        .map(|value| (child.tag_name().name().to_owned(), value.trim().to_owned()))
                })
                .collect::<BTreeMap<_, _>>()
        })
        .unwrap_or_default();
    let parent_version = project
        .children()
        .find(|child| child.is_element() && child.tag_name().name() == "parent")
        .and_then(|parent| child_text(parent, "version"));
    let artifact_id = child_text(project, "artifactId")?;
    let version = child_text(project, "version")
        .or(parent_version)
        .unwrap_or_else(|| "0.0.0".to_owned());
    let packaging = child_text(project, "packaging").unwrap_or_else(|| "jar".to_owned());
    let resolve = |value: String| {
        let mut resolved = value;
        for (key, property) in &properties {
            resolved = resolved.replace(&format!("${{{key}}}"), property);
        }
        resolved = resolved.replace("${project.version}", &version);
        resolved
    };
    let artifact_id = resolve(artifact_id);
    let version = resolve(version.clone());
    let artifact_ids = project
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "artifactId")
        .filter_map(|node| node.text())
        .map(str::trim)
        .collect::<Vec<_>>();
    let spring_boot = artifact_ids
        .iter()
        .any(|artifact| artifact.starts_with("spring-boot"));
    let actuator = artifact_ids.contains(&"spring-boot-starter-actuator");
    let server_port = read_server_port(root);
    Some(MavenProject {
        artifact_id,
        version,
        packaging,
        spring_boot,
        actuator,
        server_port,
    })
}

fn read_server_port(root: &Path) -> Option<u16> {
    for relative in [
        "src/main/resources/application.properties",
        "src/main/resources/application.yml",
        "src/main/resources/application.yaml",
    ] {
        let Ok(text) = fs::read_to_string(root.join(relative)) else {
            continue;
        };
        if relative.ends_with(".yml") || relative.ends_with(".yaml") {
            let mut in_server = false;
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                let indent = line.len() - line.trim_start().len();
                if indent == 0 {
                    in_server = trimmed == "server:";
                    continue;
                }
                if !in_server {
                    continue;
                }
                let Some(value) = trimmed.strip_prefix("port:") else {
                    continue;
                };
                let value = value.trim().trim_matches(['"', '\'']);
                if let Ok(port) = value.parse::<u16>() {
                    return Some(port);
                }
            }
            continue;
        }
        for line in text.lines() {
            let line = line.trim();
            let Some(value) = line
                .strip_prefix("server.port=")
                .or_else(|| line.strip_prefix("server.port: "))
                .or_else(|| line.strip_prefix("server.port:"))
            else {
                continue;
            };
            let value = value.trim().trim_matches(['"', '\'']);
            if let Ok(port) = value.parse::<u16>() {
                return Some(port);
            }
        }
    }
    None
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_adapter_api::{
        AgentSummary, CapabilityContext, DetectionContext, GatewayEndpoints, InstrumentContext,
        MapContext, PlanContext,
    };
    use engine_code::load_project;
    use engine_domain::{SessionId, SpanId, StepKind, StepStatus, TraceId};
    use engine_launch::NodeKind;
    use serde_json::json;
    use std::collections::BTreeMap;
    use tempfile::tempdir;

    fn fixture_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/jvm-plain")
            .canonicalize()
            .expect("fixture exists")
    }

    fn fake_paths(root: &Path) -> JvmAgentPaths {
        let java = root.join("java");
        let maven = root.join("mvn");
        let otel = root.join("otel.jar");
        let extension = root.join("engine-jvm-agent.jar");
        for file in [&java, &maven, &otel, &extension] {
            fs::write(file, b"test").unwrap();
        }
        JvmAgentPaths::new(java, maven, otel, extension)
    }

    fn node(command: &str) -> RunNode {
        RunNode {
            id: "app".to_owned(),
            label: "Orders service".to_owned(),
            kind: NodeKind::App,
            command: RunCommand {
                program: command.to_owned(),
                args: vec!["-jar".to_owned(), "target/app-1.0.0.jar".to_owned()],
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

    fn step(language: Option<&str>, adapter: Option<AdapterProvenance>) -> Step {
        Step {
            id: SpanId::parse("1111111111111111").unwrap(),
            trace_id: TraceId::parse("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap(),
            action_id: None,
            parent_id: None,
            kind: StepKind::Method,
            stage: engine_domain::Stage::Backend,
            name: "OrderService.findOrder".to_owned(),
            service: Some("orders".to_owned()),
            status: StepStatus::Ok,
            error: None,
            started_at_ms: 1,
            duration_ms: 2,
            attributes: json!({"engine.span.kind": "method"}),
            source: None,
            source_resolution: engine_domain::SourceResolution::Unknown,
            call_site: None,
            frames: Vec::new(),
            links: Vec::new(),
            language: language.map(str::to_owned),
            process_id: None,
            adapter,
            raw_evidence: None,
            values: Vec::new(),
        }
    }

    #[test]
    fn detects_and_plans_the_framework_free_maven_fixture() {
        let root = fixture_root();
        let files = load_project(&root).unwrap();
        let adapter = JvmAdapter::new(JvmAgentPaths::new(
            "java",
            "mvn",
            "otel.jar",
            "extension.jar",
        ));
        let detections = adapter.detect(&DetectionContext {
            root: &root,
            files: &files,
        });
        assert_eq!(detections.len(), 1);
        let detection = &detections[0];
        assert_eq!(detection.adapter_id, "jvm");
        assert_eq!(detection.framework, None);
        assert_eq!(detection.confidence, DetectionConfidence::High);
        assert!(detection.evidence.iter().any(|item| item.path == "pom.xml"));
        let plans = adapter.plan(
            detection,
            &PlanContext {
                root: &root,
                files: &files,
            },
        );
        assert_eq!(plans.len(), 1);
        let plan = &plans[0];
        assert_eq!(plan.source, PlanSource::Adapter);
        assert_eq!(plan.title, "JVM: jvm-plain");
        assert_eq!(plan.prep.len(), 1);
        assert_eq!(plan.prep[0].command.args, ["-q", "-DskipTests", "package"]);
        assert_eq!(plan.nodes.len(), 1);
        let planned = &plan.nodes[0];
        assert_eq!(planned.command.program, "java");
        assert_eq!(planned.command.args, ["-jar", "target/jvm-plain-0.1.0.jar"]);
        assert_eq!(planned.ports[0].preferred, 8080);
        assert_eq!(planned.ports[0].env, "PORT");
        assert_eq!(
            planned.readiness[0],
            ReadinessCheck::Http {
                port: "http".to_owned(),
                path: "/health".to_owned(),
                want_status: Some(200),
                timeout_ms: 30_000
            }
        );
        assert_eq!(plan.preview.as_ref().unwrap().node_id, "app");
        engine_launch::validate_plan(plan).unwrap();
    }

    #[test]
    fn instruments_java_nodes_with_agent_options_and_otel_export() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let paths = fake_paths(root);
        let adapter = JvmAdapter::new(paths);
        let source_root = root.join("src/main/java/dev/engine/fixture");
        fs::create_dir_all(&source_root).unwrap();
        fs::write(
            source_root.join("App.java"),
            "package dev.engine.fixture;\npublic class App {}\n",
        )
        .unwrap();
        let session = SessionId::generate();
        let context = InstrumentContext {
            project_root: root,
            session_id: &session,
            gateway: GatewayEndpoints {
                otlp_http_endpoint: "http://127.0.0.1:43124/v1/traces".to_owned(),
                otlp_grpc_endpoint: "http://127.0.0.1:43125".to_owned(),
                ingest_token: "token".to_owned(),
                agent_endpoint: "http://127.0.0.1:43124/v1/agent/hello".to_owned(),
            },
        };
        let instrumentation = adapter.instrument(&node("java"), &context).unwrap();
        let tool_options = &instrumentation.env["JAVA_TOOL_OPTIONS"];
        assert!(tool_options.contains("-javaagent:"), "{tool_options}");
        assert!(
            tool_options.contains("-Dotel.javaagent.extensions="),
            "{tool_options}"
        );
        assert!(
            tool_options.contains("-Dengine.jvm.include=dev.engine.fixture"),
            "{tool_options}"
        );
        assert!(
            tool_options.contains("-Dengine.jvm.sourceRoot="),
            "{tool_options}"
        );
        assert_eq!(
            instrumentation.env["OTEL_EXPORTER_OTLP_TRACES_ENDPOINT"],
            "http://127.0.0.1:43124/v1/traces"
        );
        assert_eq!(
            instrumentation.env["OTEL_EXPORTER_OTLP_TRACES_HEADERS"],
            "Authorization=Bearer token"
        );
        assert_eq!(
            instrumentation.env["ENGINE_AGENT_ENDPOINT"],
            "http://127.0.0.1:43124/v1/agent/hello"
        );
        assert_eq!(instrumentation.agents[0].agent_id, "engine-jvm");
        assert_eq!(instrumentation.agents[0].protocol_version, 1);
        let non_java = adapter.instrument(&node("sh"), &context).unwrap();
        assert!(non_java.env.is_empty());
        assert!(non_java.agents.is_empty());
    }

    #[test]
    fn missing_artifacts_are_unavailable_and_do_not_block_the_node() {
        let dir = tempdir().unwrap();
        let adapter = JvmAdapter::new(JvmAgentPaths::new(
            dir.path().join("missing-java"),
            dir.path().join("missing-mvn"),
            dir.path().join("missing-otel.jar"),
            dir.path().join("missing-extension.jar"),
        ));
        let capabilities = adapter.capabilities(&CapabilityContext {
            root: Some(dir.path()),
            files: None,
            active_agents: &[],
        });
        assert_eq!(capabilities[0].state, "unavailable");
        assert!(
            capabilities[0]
                .reason
                .as_deref()
                .unwrap()
                .contains("missing")
        );
        let session = SessionId::generate();
        let error = adapter
            .instrument(
                &node("java"),
                &InstrumentContext {
                    project_root: dir.path(),
                    session_id: &session,
                    gateway: GatewayEndpoints {
                        otlp_http_endpoint: "http://127.0.0.1:43124/v1/traces".to_owned(),
                        otlp_grpc_endpoint: "http://127.0.0.1:43125".to_owned(),
                        ingest_token: "token".to_owned(),
                        agent_endpoint: "http://127.0.0.1:43124/v1/agent/hello".to_owned(),
                    },
                },
            )
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("missing JVM tracing prerequisites")
        );
    }

    #[test]
    fn attached_agent_capability_and_java_span_mapping() {
        let dir = tempdir().unwrap();
        let adapter = JvmAdapter::new(fake_paths(dir.path()));
        let agent = AgentSummary {
            agent_id: "engine-jvm".to_owned(),
            agent_version: "0.1.0".to_owned(),
            protocol_version: 1,
            pid: Some(42),
        };
        let capabilities = adapter.capabilities(&CapabilityContext {
            root: None,
            files: None,
            active_agents: &[agent],
        });
        assert_eq!(capabilities[0].state, "attached");
        let files = load_project(&fixture_root()).unwrap();
        let mut mapped = step(Some("java"), None);
        let outcome = adapter.map(
            &mut mapped,
            &MapContext {
                root: &fixture_root(),
                files: &files,
            },
        );
        assert!(outcome.changed);
        assert_eq!(mapped.adapter.unwrap().adapter_id, "jvm");
        let mut already = step(
            Some("java"),
            Some(AdapterProvenance {
                adapter_id: "jvm".to_owned(),
                version: "0.1.0".to_owned(),
                agent_id: None,
                agent_version: None,
            }),
        );
        assert!(
            !adapter
                .map(
                    &mut already,
                    &MapContext {
                        root: &fixture_root(),
                        files: &files
                    }
                )
                .changed
        );
    }
}
