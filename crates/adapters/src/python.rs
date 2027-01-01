//! Automatic Python tracing adapter.
//!
//! When Elucid starts a Python application it prepends a bootstrap directory
//! to `PYTHONPATH`. The bootstrap restores the original `PYTHONPATH` before
//! application code runs, then loads the bundled, pinned OpenTelemetry
//! packages into that process only. Nothing is written to the user's project
//! or virtualenv, child processes do not inherit the agent path, and every
//! failure leaves the application running untraced.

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

const ADAPTER_ID: &str = "python";
const ADAPTER_VERSION: &str = "0.1.0";
const AGENT_ID: &str = "engine-python";
const AGENT_VERSION: &str = "0.1.0";
const PROTOCOL_VERSION: u32 = 1;

/// Oldest CPython release the pinned agent supports.
pub const MINIMUM_PYTHON_VERSION: &str = "3.9";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PythonAgentPaths {
    /// Directory holding `bootstrap/`, `elucid_python_register.py`,
    /// `requirements.txt` and the prepared `packages`.
    pub agent_dir: PathBuf,
    /// Interpreter used only to check the runtime version. `None` skips the check.
    pub python: Option<PathBuf>,
}

impl PythonAgentPaths {
    pub fn new(agent_dir: impl Into<PathBuf>) -> Self {
        Self {
            agent_dir: agent_dir.into(),
            python: find_on_path("python3").or_else(|| find_on_path("python")),
        }
    }

    /// Explicit `ENGINE_PYTHON_AGENT_DIR` wins; otherwise the repository's
    /// prepared `agents/python` directory is used.
    pub fn from_environment(repo_root: &Path) -> Self {
        let agent_dir = std::env::var_os("ENGINE_PYTHON_AGENT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| repo_root.join("agents").join("python"));
        Self::new(agent_dir)
    }

    pub fn bootstrap(&self) -> PathBuf {
        self.agent_dir.join("bootstrap")
    }

    pub fn packages(&self) -> PathBuf {
        self.agent_dir.join("packages")
    }

    pub fn missing(&self) -> Vec<String> {
        let mut missing = Vec::new();
        for file in [
            "bootstrap/sitecustomize.py",
            "elucid_python_register.py",
            "requirements.txt",
        ] {
            if !self.agent_dir.join(file).is_file() {
                missing.push(format!(
                    "Python agent {file} ({})",
                    self.agent_dir.display()
                ));
            }
        }
        let marker = self
            .packages()
            .join("opentelemetry")
            .join("sdk")
            .join("trace")
            .join("__init__.py");
        if !marker.is_file() {
            missing.push(format!(
                "prepared Python agent packages ({}); run scripts/prepare-python-agent.sh",
                marker.display()
            ));
        }
        missing
    }
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let names = if cfg!(windows) {
        vec![format!("{name}.exe"), name.to_owned()]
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
    format!("tracing.python:{}", project_root.display())
}

pub fn tracing_enabled(setting: Option<&str>) -> bool {
    !matches!(setting, Some("off"))
}

#[derive(Debug, Clone)]
pub struct PythonAdapter {
    paths: PythonAgentPaths,
    enabled: Arc<AtomicBool>,
}

impl PythonAdapter {
    pub fn new(paths: PythonAgentPaths) -> Self {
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

    pub fn paths(&self) -> &PythonAgentPaths {
        &self.paths
    }

    fn python_version(&self) -> Option<(u64, u64, u64)> {
        let python = self.paths.python.as_ref()?;
        let output = std::process::Command::new(python)
            .args(["-c", "import sys; print('%d.%d.%d' % sys.version_info[:3])"])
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
        if self.paths.python.is_some() {
            match self.python_version() {
                Some(version) if version < (3, 9, 0) => {
                    return Some(format!(
                        "Python {}.{}.{} is older than the minimum {MINIMUM_PYTHON_VERSION}",
                        version.0, version.1, version.2
                    ));
                }
                Some(_) => {}
                None => return Some("python is not runnable".to_owned()),
            }
        }
        None
    }
}

fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.split(['.', '-', ' ']);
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
    name.strip_suffix(".exe").unwrap_or(&name).to_owned()
}

/// Commands that start a Python application directly or through a common
/// launcher. The bootstrap decides per process whether tracing applies, so
/// `pip` itself is never traced.
pub fn is_python_command(node: &RunNode) -> bool {
    let name = program_name(&node.command.program);
    name == "python"
        || name == "python3"
        || name == "py"
        || name.starts_with("python3.")
        || matches!(
            name.as_str(),
            "flask" | "uvicorn" | "gunicorn" | "django-admin"
        )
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

fn project_evidence(root: &Path) -> Option<PlanEvidence> {
    for (file, summary) in [
        ("pyproject.toml", "Python project manifest"),
        ("requirements.txt", "Python requirements"),
        ("setup.py", "Python setup script"),
        ("setup.cfg", "Python setup configuration"),
        ("Pipfile", "Python Pipfile"),
        ("manage.py", "Django management script"),
    ] {
        if root.join(file).is_file() {
            return Some(PlanEvidence {
                path: file.to_owned(),
                line: Some(1),
                summary: summary.to_owned(),
            });
        }
    }
    None
}

fn framework(root: &Path) -> Option<String> {
    let mut text = String::new();
    for file in ["requirements.txt", "pyproject.toml", "Pipfile"] {
        if let Ok(contents) = fs::read_to_string(root.join(file)) {
            text.push_str(&contents);
            text.push('\n');
        }
    }
    let lowered = text.to_ascii_lowercase();
    ["django", "fastapi", "flask"]
        .into_iter()
        .find(|name| lowered.contains(name))
        .map(str::to_owned)
}

fn original_pythonpath(node: &RunNode) -> String {
    node.env
        .get("PYTHONPATH")
        .cloned()
        .or_else(|| std::env::var("PYTHONPATH").ok())
        .unwrap_or_default()
}

fn prepend_pythonpath(bootstrap: &Path, original: &str) -> Result<String, String> {
    let boot = bootstrap.to_string_lossy();
    if boot
        .chars()
        .any(|character| matches!(character, '\n' | '\r' | '\0'))
    {
        return Err(
            "Python agent paths containing control characters are not supported".to_owned(),
        );
    }
    if original.is_empty() {
        Ok(boot.into_owned())
    } else {
        let separator = if cfg!(windows) { ';' } else { ':' };
        Ok(format!("{boot}{separator}{original}"))
    }
}

impl RuntimeAdapter for PythonAdapter {
    fn id(&self) -> &'static str {
        ADAPTER_ID
    }

    fn version(&self) -> &'static str {
        ADAPTER_VERSION
    }

    fn detect(&self, context: &DetectionContext<'_>) -> Vec<AdapterDetection> {
        let Some(evidence) = project_evidence(context.root) else {
            return Vec::new();
        };
        vec![AdapterDetection {
            adapter_id: ADAPTER_ID.to_owned(),
            framework: framework(context.root),
            confidence: DetectionConfidence::Medium,
            evidence: vec![evidence],
        }]
    }

    /// Python projects are launched by the generic detection; the adapter only
    /// adds tracing to whatever plan the user confirmed.
    fn plan(&self, _detection: &AdapterDetection, _context: &PlanContext<'_>) -> Vec<RunPlan> {
        Vec::new()
    }

    fn instrument(
        &self,
        node: &RunNode,
        context: &InstrumentContext<'_>,
    ) -> Result<Instrumentation, AdapterError> {
        if !is_python_command(node) {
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
            return skipped("Python tracing is turned off for this project".to_owned());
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
        let original = original_pythonpath(node);
        let pythonpath =
            prepend_pythonpath(&self.paths.bootstrap(), &original).map_err(instrument_error)?;
        let mut env = BTreeMap::new();
        env.insert("PYTHONPATH".to_owned(), pythonpath);
        env.insert("ENGINE_PYTHONPATH".to_owned(), original);
        env.insert(
            "ENGINE_PYTHON_AGENT".to_owned(),
            self.paths.agent_dir.to_string_lossy().into_owned(),
        );
        env.insert(
            "ENGINE_PYTHON_PACKAGES".to_owned(),
            self.paths.packages().to_string_lossy().into_owned(),
        );
        env.insert(
            "ENGINE_PROJECT_ROOT".to_owned(),
            context.project_root.to_string_lossy().into_owned(),
        );
        env.insert(
            "ENGINE_PYTHON_SERVICE_NAME".to_owned(),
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
                reason: Some("Python agent instrumentation configured for this node".to_owned()),
            }],
        })
    }

    fn map(&self, step: &mut Step, _context: &MapContext<'_>) -> MapOutcome {
        if step.adapter.is_none() && step.language.as_deref() == Some("python") {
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
        let python_project = context
            .root
            .is_some_and(|root| project_evidence(root).is_some());
        if !python_project && context.root.is_some() {
            return Vec::new();
        }
        if !self.enabled() {
            return vec![RuntimeCapability {
                adapter_id: ADAPTER_ID.to_owned(),
                version: Some(ADAPTER_VERSION.to_owned()),
                state: "disabled".to_owned(),
                reason: Some("Python tracing is turned off for this project".to_owned()),
            }];
        }
        match self.unavailable_reason() {
            None => vec![RuntimeCapability {
                adapter_id: ADAPTER_ID.to_owned(),
                version: Some(ADAPTER_VERSION.to_owned()),
                state: "available".to_owned(),
                reason: Some("Python agent and OpenTelemetry packages are available".to_owned()),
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

    fn prepared(root: &Path) -> PythonAgentPaths {
        fs::create_dir_all(root.join("bootstrap")).unwrap();
        fs::create_dir_all(root.join("packages/opentelemetry/sdk/trace")).unwrap();
        fs::write(root.join("bootstrap/sitecustomize.py"), "# test").unwrap();
        fs::write(root.join("elucid_python_register.py"), "# test").unwrap();
        fs::write(root.join("requirements.txt"), "# test").unwrap();
        fs::write(
            root.join("packages/opentelemetry/sdk/trace/__init__.py"),
            "",
        )
        .unwrap();
        PythonAgentPaths {
            agent_dir: root.to_path_buf(),
            python: None,
        }
    }

    fn node(program: &str, env: BTreeMap<String, String>) -> RunNode {
        RunNode {
            id: "app".to_owned(),
            label: "orders api".to_owned(),
            kind: NodeKind::App,
            command: RunCommand {
                program: program.to_owned(),
                args: vec!["app.py".to_owned()],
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
    fn python_commands_receive_a_bootstrap_path_and_keep_the_original_pythonpath() {
        let dir = tempdir().unwrap();
        let adapter = PythonAdapter::new(prepared(dir.path()));
        let session = SessionId::generate();
        let mut env = BTreeMap::new();
        env.insert("PYTHONPATH".to_owned(), "/project/lib".to_owned());
        let instrumentation = adapter
            .instrument(&node("python3", env), &context(dir.path(), &session))
            .unwrap();
        let pythonpath = &instrumentation.env["PYTHONPATH"];
        assert!(pythonpath.ends_with("/project/lib"), "{pythonpath}");
        assert!(pythonpath.contains("bootstrap"), "{pythonpath}");
        assert_eq!(instrumentation.env["ENGINE_PYTHONPATH"], "/project/lib");
        assert!(instrumentation.env["ENGINE_PYTHON_PACKAGES"].ends_with("packages"));
        assert_eq!(instrumentation.env["ENGINE_OTLP_TOKEN"], "token");
        assert!(!instrumentation.env["PYTHONPATH"].contains("packages"));
    }

    #[test]
    fn non_python_commands_are_left_alone() {
        let dir = tempdir().unwrap();
        let adapter = PythonAdapter::new(prepared(dir.path()));
        let session = SessionId::generate();
        let instrumentation = adapter
            .instrument(
                &node("npm", BTreeMap::new()),
                &context(dir.path(), &session),
            )
            .unwrap();
        assert!(instrumentation.env.is_empty());
    }

    #[test]
    fn missing_agent_and_disabled_tracing_do_not_change_the_launch() {
        let dir = tempdir().unwrap();
        let session = SessionId::generate();
        let missing = PythonAdapter::new(PythonAgentPaths {
            agent_dir: dir.path().join("missing"),
            python: None,
        });
        let skipped = missing
            .instrument(
                &node("python3", BTreeMap::new()),
                &context(dir.path(), &session),
            )
            .unwrap();
        assert!(skipped.env.is_empty());
        assert_eq!(skipped.capabilities[0].state, "unavailable");

        let disabled = PythonAdapter::new(prepared(dir.path()));
        disabled
            .tracing_switch()
            .store(false, std::sync::atomic::Ordering::Relaxed);
        let skipped = disabled
            .instrument(
                &node("python3", BTreeMap::new()),
                &context(dir.path(), &session),
            )
            .unwrap();
        assert!(skipped.env.is_empty());
        assert_eq!(
            skipped.capabilities[0].reason.as_deref(),
            Some("Python tracing is turned off for this project")
        );
    }

    #[test]
    fn detects_a_flask_requirements_file() {
        let dir = tempdir().unwrap();
        let adapter = PythonAdapter::new(prepared(dir.path()));
        fs::write(dir.path().join("requirements.txt"), "flask==3.1.3\n").unwrap();
        let files = engine_code::load_project(dir.path()).unwrap();
        let detections = adapter.detect(&DetectionContext {
            root: dir.path(),
            files: &files,
        });
        assert_eq!(detections.len(), 1);
        assert_eq!(detections[0].framework.as_deref(), Some("flask"));
    }
}
