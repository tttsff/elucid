//! Automatic Node.js tracing adapter.
//!
//! When Elucid starts a Node.js application it preloads a guard script through
//! `NODE_OPTIONS`. The guard loads the bundled, pinned OpenTelemetry agent,
//! which traces inbound HTTP, the supported frameworks and database drivers and
//! exports OTLP spans to the session gateway. Nothing is written to the user's
//! project, and every failure leaves the application running untraced.

use engine_adapter_api::{
    AdapterDetection, AdapterError, AgentDeclaration, CapabilityContext, DetectionConfidence,
    DetectionContext, InstrumentContext, Instrumentation, MapContext, MapOutcome, PlanContext,
    RuntimeAdapter, RuntimeCapability,
};
use engine_domain::{AdapterProvenance, Step};
use engine_launch::{PlanEvidence, RunNode, RunPlan};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const ADAPTER_ID: &str = "node";
const ADAPTER_VERSION: &str = "0.1.0";
const AGENT_ID: &str = "engine-node";
const AGENT_VERSION: &str = "0.1.0";
const PROTOCOL_VERSION: u32 = 1;

/// Oldest Node.js release line the pinned agent supports. Synchronous module
/// hooks need 22.22.3 / 24.11.1 or newer; older releases still run, untraced,
/// because the agent reports the failure and returns.
pub const MINIMUM_NODE_VERSION: &str = "22.22.3";

/// Environment variable Elucid reads to turn Node tracing off for one launch.
pub const TRACING_ENV: &str = "ENGINE_NODE_TRACING";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeAgentPaths {
    /// Directory holding `preload.cjs`, `register.cjs`, `package.json` and the
    /// prepared `node_modules`.
    pub agent_dir: PathBuf,
    /// `node` used only to check the runtime version. `None` skips the check.
    pub node: Option<PathBuf>,
}

impl NodeAgentPaths {
    pub fn new(agent_dir: impl Into<PathBuf>) -> Self {
        Self {
            agent_dir: agent_dir.into(),
            node: find_on_path("node"),
        }
    }

    /// Explicit `ENGINE_NODE_AGENT_DIR` wins; otherwise the repository's
    /// prepared `agents/node` directory is used.
    pub fn from_environment(repo_root: &Path) -> Self {
        let agent_dir = std::env::var_os("ENGINE_NODE_AGENT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| repo_root.join("agents").join("node"));
        Self::new(agent_dir)
    }

    pub fn preload(&self) -> PathBuf {
        self.agent_dir.join("preload.cjs")
    }

    pub fn register(&self) -> PathBuf {
        self.agent_dir.join("register.cjs")
    }

    pub fn missing(&self) -> Vec<String> {
        let mut missing = Vec::new();
        for file in ["preload.cjs", "register.cjs", "package.json"] {
            if !self.agent_dir.join(file).is_file() {
                missing.push(format!("Node agent {file} ({})", self.agent_dir.display()));
            }
        }
        let marker = self
            .agent_dir
            .join("node_modules")
            .join("@opentelemetry")
            .join("api")
            .join("package.json");
        if !marker.is_file() {
            missing.push(format!(
                "prepared Node agent packages ({}); run scripts/prepare-node-agent.sh",
                marker.display()
            ));
        }
        missing
    }
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let names = if cfg!(windows) {
        vec![
            format!("{name}.exe"),
            format!("{name}.cmd"),
            name.to_owned(),
        ]
    } else {
        vec![name.to_owned()]
    };
    std::env::split_paths(&path)
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|candidate| candidate.is_file())
}

/// Per-project tracing switch, stored by the engine. Tracing is on unless the
/// project turned it off.
pub fn tracing_setting_key(project_root: &Path) -> String {
    format!("tracing.node:{}", project_root.display())
}

pub fn tracing_enabled(setting: Option<&str>) -> bool {
    !matches!(setting, Some("off"))
}

#[derive(Debug, Clone)]
pub struct NodeAdapter {
    paths: NodeAgentPaths,
    enabled: Arc<AtomicBool>,
}

impl NodeAdapter {
    pub fn new(paths: NodeAgentPaths) -> Self {
        Self {
            paths,
            enabled: Arc::new(AtomicBool::new(true)),
        }
    }

    /// Shared per-project switch. The engine sets it from the stored project
    /// setting before each launch and whenever the user changes it.
    pub fn tracing_switch(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.enabled)
    }

    fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn paths(&self) -> &NodeAgentPaths {
        &self.paths
    }

    fn node_version(&self) -> Option<(u64, u64, u64)> {
        let node = self.paths.node.as_ref()?;
        let output = std::process::Command::new(node)
            .arg("--version")
            .stdin(std::process::Stdio::null())
            .output()
            .ok()?;
        parse_version(String::from_utf8_lossy(&output.stdout).trim())
    }

    fn unavailable_reason(&self) -> Option<String> {
        let missing = self.paths.missing();
        if !missing.is_empty() {
            return Some(format!("missing {}", missing.join(", ")));
        }
        if self.paths.node.is_some() {
            match self.node_version() {
                Some(version) if version < (22, 15, 0) => {
                    return Some(format!(
                        "Node {}.{}.{} is older than the minimum 22.15 (recommended {MINIMUM_NODE_VERSION} or newer)",
                        version.0, version.1, version.2
                    ));
                }
                Some(_) => {}
                None => return Some("node is not runnable".to_owned()),
            }
        }
        None
    }
}

fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let text = text.strip_prefix('v').unwrap_or(text);
    let mut parts = text.split(['.', '-']);
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    Some((major, minor, patch))
}

fn program_name(program: &str) -> String {
    let name = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(program)
        .to_ascii_lowercase();
    name.strip_suffix(".exe")
        .or_else(|| name.strip_suffix(".cmd"))
        .unwrap_or(&name)
        .to_owned()
}

/// Commands that start a Node.js application directly or through a package
/// manager. The preload guard decides per process whether tracing applies, so
/// `npm` itself is never traced.
pub fn is_node_command(node: &RunNode) -> bool {
    matches!(
        program_name(&node.command.program).as_str(),
        "node" | "npm" | "pnpm" | "yarn" | "bun" | "npx" | "nodemon" | "tsx" | "ts-node"
    )
}

/// Quote one NODE_OPTIONS value the way Node parses them: whitespace needs
/// double quotes, and backslashes are escapes on every platform, so Windows
/// paths are written with forward slashes.
pub fn node_options_value(path: &Path) -> Result<String, String> {
    let text = path.to_string_lossy().replace('\\', "/");
    if text
        .chars()
        .any(|character| matches!(character, '"' | '\n' | '\r' | '\0'))
    {
        return Err(
            "Node agent paths containing quotes or control characters are not supported".to_owned(),
        );
    }
    if text.chars().any(char::is_whitespace) {
        Ok(format!("\"{text}\""))
    } else {
        Ok(text)
    }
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

fn package_evidence(root: &Path) -> Option<(PlanEvidence, Option<String>)> {
    let text = fs::read_to_string(root.join("package.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let framework = [
        "next",
        "nuxt",
        "@nestjs/core",
        "fastify",
        "express",
        "koa",
        "@hapi/hapi",
        "@remix-run/node",
        "hono",
    ]
    .into_iter()
    .find(|name| {
        ["dependencies", "devDependencies"]
            .iter()
            .any(|section| value.get(section).and_then(|deps| deps.get(name)).is_some())
    })
    .map(str::to_owned);
    Some((
        PlanEvidence {
            path: "package.json".to_owned(),
            line: Some(1),
            summary: "Node.js package manifest".to_owned(),
        },
        framework,
    ))
}

impl RuntimeAdapter for NodeAdapter {
    fn id(&self) -> &'static str {
        ADAPTER_ID
    }

    fn version(&self) -> &'static str {
        ADAPTER_VERSION
    }

    fn detect(&self, context: &DetectionContext<'_>) -> Vec<AdapterDetection> {
        let Some((evidence, framework)) = package_evidence(context.root) else {
            return Vec::new();
        };
        vec![AdapterDetection {
            adapter_id: ADAPTER_ID.to_owned(),
            framework,
            confidence: DetectionConfidence::Medium,
            evidence: vec![evidence],
        }]
    }

    /// Node projects are launched by the generic package-script detection; the
    /// adapter only adds tracing to whatever plan the user confirmed.
    fn plan(&self, _detection: &AdapterDetection, _context: &PlanContext<'_>) -> Vec<RunPlan> {
        Vec::new()
    }

    fn instrument(
        &self,
        node: &RunNode,
        context: &InstrumentContext<'_>,
    ) -> Result<Instrumentation, AdapterError> {
        if !is_node_command(node) {
            return Ok(Instrumentation::default());
        }
        let skipped = |reason: String| {
            Ok(Instrumentation {
                capabilities: vec![RuntimeCapability {
                    adapter_id: ADAPTER_ID.to_owned(),
                    version: Some(ADAPTER_VERSION.to_owned()),
                    state: "unavailable".to_owned(),
                    reason: Some(reason),
                }],
                ..Instrumentation::default()
            })
        };
        if !self.enabled() {
            return skipped("Node tracing is turned off for this project".to_owned());
        }
        if let Some(reason) = self.unavailable_reason() {
            // Never fail the launch: the application starts without tracing.
            return skipped(reason);
        }
        let instrument_error = |message: String| AdapterError::Instrument {
            adapter: ADAPTER_ID.to_owned(),
            node: node.id.clone(),
            message,
        };
        let preload = node_options_value(&self.paths.preload()).map_err(instrument_error)?;
        let require = format!("--require {preload}");
        let mut node_options = require.clone();
        if let Some(existing) = node
            .env
            .get("NODE_OPTIONS")
            .filter(|value| !value.trim().is_empty())
        {
            if existing.contains(&require) {
                node_options = existing.clone();
            } else {
                node_options = format!("{existing} {require}");
            }
        }
        let mut env = BTreeMap::new();
        env.insert("NODE_OPTIONS".to_owned(), node_options);
        env.insert(
            "ENGINE_NODE_REGISTER".to_owned(),
            self.paths.register().to_string_lossy().into_owned(),
        );
        env.insert(
            "ENGINE_PROJECT_ROOT".to_owned(),
            context.project_root.to_string_lossy().into_owned(),
        );
        env.insert(
            "ENGINE_NODE_SERVICE_NAME".to_owned(),
            service_name(&node.label, &node.id),
        );
        env.insert(
            "ENGINE_OTLP_ENDPOINT".to_owned(),
            context.gateway.otlp_http_endpoint.clone(),
        );
        env.insert(
            "ENGINE_OTLP_TOKEN".to_owned(),
            context.gateway.ingest_token.clone(),
        );
        env.insert(
            "ENGINE_AGENT_ENDPOINT".to_owned(),
            context.gateway.agent_endpoint.clone(),
        );
        env.insert(
            "ENGINE_AGENT_TOKEN".to_owned(),
            context.gateway.ingest_token.clone(),
        );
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
                reason: Some("Node agent instrumentation configured for this node".to_owned()),
            }],
        })
    }

    fn map(&self, step: &mut Step, _context: &MapContext<'_>) -> MapOutcome {
        if step.adapter.is_none() && step.language.as_deref() == Some("nodejs") {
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
        let node_project = context
            .root
            .is_some_and(|root| root.join("package.json").is_file());
        if !node_project && context.root.is_some() {
            return Vec::new();
        }
        if !self.enabled() {
            return vec![RuntimeCapability {
                adapter_id: ADAPTER_ID.to_owned(),
                version: Some(ADAPTER_VERSION.to_owned()),
                state: "disabled".to_owned(),
                reason: Some("Node tracing is turned off for this project".to_owned()),
            }];
        }
        match self.unavailable_reason() {
            None => vec![RuntimeCapability {
                adapter_id: ADAPTER_ID.to_owned(),
                version: Some(ADAPTER_VERSION.to_owned()),
                state: "available".to_owned(),
                reason: Some("Node agent and OpenTelemetry packages are available".to_owned()),
            }],
            Some(reason) => vec![RuntimeCapability {
                adapter_id: ADAPTER_ID.to_owned(),
                version: Some(ADAPTER_VERSION.to_owned()),
                state: "unavailable".to_owned(),
                reason: Some(reason),
            }],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_adapter_api::GatewayEndpoints;
    use engine_domain::SessionId;
    use engine_launch::{NodeKind, Ownership, RunCommand};
    use tempfile::tempdir;

    fn prepared(root: &Path) -> NodeAgentPaths {
        fs::create_dir_all(root.join("node_modules/@opentelemetry/api")).unwrap();
        for file in ["preload.cjs", "register.cjs", "package.json"] {
            fs::write(root.join(file), "// test").unwrap();
        }
        fs::write(
            root.join("node_modules/@opentelemetry/api/package.json"),
            "{}",
        )
        .unwrap();
        NodeAgentPaths {
            agent_dir: root.to_path_buf(),
            node: None,
        }
    }

    fn node(program: &str, env: BTreeMap<String, String>) -> RunNode {
        RunNode {
            id: "app".to_owned(),
            label: "orders api".to_owned(),
            kind: NodeKind::App,
            command: RunCommand {
                program: program.to_owned(),
                args: vec!["run".to_owned(), "start".to_owned()],
            },
            cwd: ".".to_owned(),
            env,
            ports: Vec::new(),
            readiness: Vec::new(),
            depends_on: Vec::new(),
            ownership: Ownership::EngineOwned,
            evidence: Vec::new(),
        }
    }

    fn context<'a>(root: &'a Path, session: &'a SessionId) -> InstrumentContext<'a> {
        InstrumentContext {
            project_root: root,
            session_id: session,
            gateway: GatewayEndpoints {
                otlp_http_endpoint: "http://127.0.0.1:43124/v1/traces".to_owned(),
                otlp_grpc_endpoint: "http://127.0.0.1:43125".to_owned(),
                ingest_token: "token".to_owned(),
                agent_endpoint: "http://127.0.0.1:43124/v1/agent/hello".to_owned(),
            },
        }
    }

    #[test]
    fn instruments_node_and_package_manager_commands_and_keeps_user_node_options() {
        let dir = tempdir().unwrap();
        let adapter = NodeAdapter::new(prepared(dir.path()));
        let session = SessionId::generate();
        let existing = BTreeMap::from([(
            "NODE_OPTIONS".to_owned(),
            "--max-old-space-size=512".to_owned(),
        )]);
        for program in ["node", "npm", "/usr/local/bin/node", "npm.cmd", "pnpm"] {
            let instrumentation = adapter
                .instrument(
                    &node(program, existing.clone()),
                    &context(dir.path(), &session),
                )
                .unwrap();
            let options = &instrumentation.env["NODE_OPTIONS"];
            assert!(
                options.starts_with("--max-old-space-size=512 --require "),
                "{options}"
            );
            assert!(options.contains("preload.cjs"), "{options}");
            assert!(instrumentation.env["ENGINE_NODE_REGISTER"].ends_with("register.cjs"));
            assert_eq!(instrumentation.env["ENGINE_OTLP_TOKEN"], "token");
            assert_eq!(
                instrumentation.env["ENGINE_NODE_SERVICE_NAME"],
                "orders-api"
            );
            assert_eq!(instrumentation.agents[0].agent_id, "engine-node");
            assert!(instrumentation.args.is_empty());
        }
        let other = adapter
            .instrument(
                &node("python3", BTreeMap::new()),
                &context(dir.path(), &session),
            )
            .unwrap();
        assert!(other.env.is_empty());
        assert!(other.agents.is_empty());
    }

    #[test]
    fn missing_agent_or_disabled_tracing_starts_the_app_untraced() {
        let dir = tempdir().unwrap();
        let session = SessionId::generate();
        let missing = NodeAdapter::new(NodeAgentPaths {
            agent_dir: dir.path().join("absent"),
            node: None,
        });
        let result = missing
            .instrument(
                &node("node", BTreeMap::new()),
                &context(dir.path(), &session),
            )
            .unwrap();
        assert!(result.env.is_empty());
        assert_eq!(result.capabilities[0].state, "unavailable");

        let disabled = NodeAdapter::new(prepared(dir.path()));
        disabled.tracing_switch().store(false, Ordering::Relaxed);
        let result = disabled
            .instrument(
                &node("npm", BTreeMap::new()),
                &context(dir.path(), &session),
            )
            .unwrap();
        assert!(result.env.is_empty());
        assert!(result.agents.is_empty());
        let capabilities = disabled.capabilities(&CapabilityContext {
            root: None,
            files: None,
            active_agents: &[],
        });
        assert_eq!(capabilities[0].state, "disabled");
    }

    #[test]
    fn node_options_quote_paths_with_spaces_and_normalize_windows_separators() {
        assert_eq!(
            node_options_value(Path::new("/opt/elucid/agents/node/preload.cjs")).unwrap(),
            "/opt/elucid/agents/node/preload.cjs"
        );
        assert_eq!(
            node_options_value(Path::new("/opt/My Apps/preload.cjs")).unwrap(),
            "\"/opt/My Apps/preload.cjs\""
        );
        assert_eq!(
            node_options_value(Path::new("C:\\Program Files\\Elucid\\preload.cjs")).unwrap(),
            "\"C:/Program Files/Elucid/preload.cjs\""
        );
        assert!(node_options_value(Path::new("/bad\"quote/preload.cjs")).is_err());
    }

    #[test]
    fn detects_node_packages_and_frameworks() {
        let dir = tempdir().unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{"dependencies":{"express":"5.0.0"}}"#,
        )
        .unwrap();
        let adapter = NodeAdapter::new(prepared(dir.path()));
        fs::write(
            dir.path().join("package.json"),
            r#"{"dependencies":{"express":"5.0.0"}}"#,
        )
        .unwrap();
        let files = engine_code::load_project(dir.path()).unwrap();
        let detections = adapter.detect(&DetectionContext {
            root: dir.path(),
            files: &files,
        });
        assert_eq!(detections.len(), 1);
        assert_eq!(detections[0].framework.as_deref(), Some("express"));
        assert!(
            adapter
                .plan(
                    &detections[0],
                    &PlanContext {
                        root: dir.path(),
                        files: &files
                    }
                )
                .is_empty()
        );
        assert!(tracing_enabled(None));
        assert!(!tracing_enabled(Some("off")));
        assert_eq!(parse_version("v24.11.1"), Some((24, 11, 1)));
    }
}
