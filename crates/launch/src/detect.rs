use crate::plan::{
    NodeKind, Ownership, PlanEvidence, PlanSource, PortSpec, PrepStep, PreviewSpec,
    RUN_PLAN_SCHEMA_VERSION, ReadinessCheck, RunCommand, RunNode, RunPlan, validate_plan,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectionInput {
    pub files: BTreeMap<String, String>,
    pub has_node_modules: bool,
    pub has_dist: bool,
    /// Kiri is Engine's Docker-compatible container engine. Docker itself is
    /// never selected or executed for Compose plans.
    pub kiri_available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectionOutcome {
    pub fingerprint: String,
    pub candidates: Vec<RunPlan>,
    pub warnings: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FingerprintInput<'a> {
    files: &'a BTreeMap<String, String>,
    has_node_modules: bool,
    has_dist: bool,
    kiri_available: bool,
}

/// Detect runnable commands from repository files. This function is read-only,
/// deterministic and never executes a proposed command. Every field that a
/// plan proposes carries file/line evidence.
pub fn detect_run_plans(input: &DetectionInput) -> DetectionOutcome {
    let fingerprint = fingerprint(input);
    let now = now_ms();
    let mut candidates = Vec::new();
    let mut warnings = Vec::new();
    let readme = input
        .files
        .get("README.md")
        .map(String::as_str)
        .unwrap_or("");
    if !input.kiri_available && readme_compose_requested(readme) {
        warnings.push(
            "A README Compose command was found, but the Kiri CLI is unavailable; no Compose plan was proposed."
                .to_owned(),
        );
    }
    let readme_port = readme_port(readme);
    let dockerfile_port = input
        .files
        .get("Dockerfile")
        .and_then(|text| expose_port(text));

    candidates.extend(package_plans(
        input,
        &fingerprint,
        readme_port.as_ref(),
        dockerfile_port.as_ref(),
        now,
    ));

    if let Some(compose) = input
        .files
        .get("compose.yaml")
        .or_else(|| input.files.get("compose.yml"))
        .or_else(|| input.files.get("docker-compose.yml"))
        .or_else(|| input.files.get("docker-compose.yaml"))
    {
        if input.kiri_available {
            if let Some(plan) = compose_plan(compose, &fingerprint, now) {
                candidates.push(plan);
            }
        } else {
            warnings.push(
                "A Compose file was found, but the Kiri CLI is unavailable; no Compose plan was proposed."
                    .to_owned(),
            );
        }
    }

    if let Some(makefile) = input
        .files
        .get("Makefile")
        .or_else(|| input.files.get("makefile"))
        && let Some(plan) = makefile_plan(
            makefile,
            &fingerprint,
            readme_port.as_ref().or(dockerfile_port.as_ref()),
            now,
        )
    {
        candidates.push(plan);
    }

    // The README is evidence for ports above. It becomes a runnable candidate
    // only when no package script already supplies the same kind of command,
    // so package + README do not duplicate the same proposal.
    if candidates
        .iter()
        .all(|plan| plan.source != PlanSource::GenericLauncher || !has_package_command(plan))
        && let Some(plan) = readme_plan(readme, &fingerprint, input.kiri_available, now)
    {
        // A Compose-file candidate already owns the Compose lifecycle. A
        // README "docker compose up" is evidence, not a second ownership path.
        let readme_is_compose = plan.nodes.iter().all(|node| node.kind == NodeKind::Compose);
        let has_compose_candidate = candidates
            .iter()
            .any(|plan| plan.source == PlanSource::Compose);
        if !(readme_is_compose && has_compose_candidate) {
            candidates.push(plan);
        }
    }

    if candidates.is_empty() {
        warnings.push(
            "No runnable launch command was detected; enter a manual command or add a supported project manifest."
                .to_owned(),
        );
    }
    for plan in &candidates {
        if validate_plan(plan).is_err() {
            warnings.push(format!(
                "Detected plan {:?} was rejected by plan validation.",
                plan.title
            ));
        }
    }
    candidates.retain(|plan| validate_plan(plan).is_ok());
    DetectionOutcome {
        fingerprint,
        candidates,
        warnings,
    }
}

fn fingerprint(input: &DetectionInput) -> String {
    let payload = FingerprintInput {
        files: &input.files,
        has_node_modules: input.has_node_modules,
        has_dist: input.has_dist,
        kiri_available: input.kiri_available,
    };
    let bytes = serde_json::to_vec(&payload).unwrap_or_default();
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn line_of(text: &str, needle: &str) -> Option<u32> {
    text.lines()
        .position(|line| line.contains(needle))
        .and_then(|line| u32::try_from(line + 1).ok())
}

fn evidence(path: &str, line: Option<u32>, summary: &str) -> PlanEvidence {
    PlanEvidence {
        path: path.to_owned(),
        line,
        summary: summary.to_owned(),
    }
}

fn plan(
    title: &str,
    source: PlanSource,
    nodes: Vec<RunNode>,
    preview: Option<PreviewSpec>,
    prep: Vec<PrepStep>,
    fingerprint: &str,
    now: i64,
) -> RunPlan {
    RunPlan {
        schema_version: RUN_PLAN_SCHEMA_VERSION,
        title: title.to_owned(),
        source,
        preview,
        prep,
        nodes,
        detected_fingerprint: Some(fingerprint.to_owned()),
        confirmed_fingerprint: None,
        created_at_ms: now,
        updated_at_ms: now,
    }
}

fn package_manager(files: &BTreeMap<String, String>) -> (&'static str, &'static str) {
    if files.contains_key("pnpm-lock.yaml") {
        ("pnpm", "run")
    } else if files.contains_key("yarn.lock") {
        ("yarn", "run")
    } else if files.contains_key("bun.lock") || files.contains_key("bun.lockb") {
        ("bun", "run")
    } else {
        ("npm", "run")
    }
}

fn package_plans(
    input: &DetectionInput,
    fingerprint: &str,
    readme_port: Option<&PortFinding>,
    dockerfile_port: Option<&PortFinding>,
    now: i64,
) -> Vec<RunPlan> {
    let Some(package) = input.files.get("package.json") else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(package) else {
        return Vec::new();
    };
    let Some(scripts) = value.get("scripts").and_then(Value::as_object) else {
        return Vec::new();
    };
    let (manager, run_word) = package_manager(&input.files);
    let has_lock = input.files.contains_key("package-lock.json")
        || input.files.contains_key("pnpm-lock.yaml")
        || input.files.contains_key("yarn.lock")
        || input.files.contains_key("bun.lock")
        || input.files.contains_key("bun.lockb");
    let mut prep = Vec::new();
    if !input.has_node_modules {
        let args = match manager {
            "npm" if has_lock => vec!["ci".to_owned()],
            "npm" => vec!["install".to_owned()],
            "pnpm" if input.files.contains_key("pnpm-lock.yaml") => {
                vec!["install".to_owned(), "--frozen-lockfile".to_owned()]
            }
            "bun"
                if input.files.contains_key("bun.lock")
                    || input.files.contains_key("bun.lockb") =>
            {
                vec!["install".to_owned(), "--frozen-lockfile".to_owned()]
            }
            // yarn classic rejects --frozen-lockfile; other managers install normally.
            _ => vec!["install".to_owned()],
        };
        prep.push(PrepStep {
            label: format!("Install dependencies ({manager})"),
            command: RunCommand {
                program: manager.to_owned(),
                args,
            },
            cwd: ".".into(),
            env: BTreeMap::new(),
        });
    }
    let has_build = scripts.contains_key("build");

    let mut candidates = Vec::new();
    for script in ["dev", "start", "serve"] {
        let Some(body) = scripts.get(script).and_then(|value| value.as_str()) else {
            continue;
        };
        let framework_port = framework_port(&value);
        let script_port = script_port(body);
        let (port, port_evidence) = if let Some(port) = script_port {
            (
                port,
                evidence(
                    "package.json",
                    line_of(package, &format!("\"{script}\"")),
                    &format!("script {script} uses port {port}"),
                ),
            )
        } else if let Some(found) = readme_port {
            (
                found.port,
                evidence(
                    found.source,
                    found.line,
                    &format!("port {} from {}", found.port, found.source),
                ),
            )
        } else if let Some(found) = dockerfile_port {
            (
                found.port,
                evidence(
                    found.source,
                    found.line,
                    &format!("Dockerfile EXPOSE {}", found.port),
                ),
            )
        } else if let Some(port) = framework_port {
            (
                port,
                evidence(
                    "package.json",
                    line_of(package, "\"dependencies\""),
                    &format!("framework default port {port}"),
                ),
            )
        } else {
            (
                3000,
                evidence(
                    "package.json",
                    line_of(package, &format!("\"{script}\"")),
                    "generic web port default 3000",
                ),
            )
        };
        let command = RunCommand {
            program: manager.to_owned(),
            args: vec![run_word.to_owned(), script.to_owned()],
        };
        let node_id = "app".to_owned();
        let ports = vec![PortSpec {
            name: "http".into(),
            preferred: port,
            env: "PORT".into(),
        }];
        let readiness = vec![ReadinessCheck::Http {
            port: "http".into(),
            path: "/".into(),
            want_status: None,
            timeout_ms: 20_000,
        }];
        let node_evidence = vec![
            evidence(
                "package.json",
                line_of(package, &format!("\"{script}\"")),
                &format!("scripts.{script}: {body}"),
            ),
            port_evidence,
        ];
        let node = RunNode {
            id: node_id.clone(),
            label: format!("{script} ({manager})"),
            kind: NodeKind::App,
            command,
            cwd: ".".into(),
            env: BTreeMap::new(),
            ports,
            readiness,
            depends_on: Vec::new(),
            ownership: Ownership::EngineOwned,
            evidence: node_evidence,
        };
        let mut candidate_prep = prep.clone();
        if script != "dev" && has_build && !input.has_dist {
            candidate_prep.push(PrepStep {
                label: format!("Build ({manager} run build)"),
                command: RunCommand {
                    program: manager.to_owned(),
                    args: vec![run_word.to_owned(), "build".to_owned()],
                },
                cwd: ".".into(),
                env: BTreeMap::new(),
            });
        }
        let plan = plan(
            &format!("Run package script {script} with {manager}"),
            PlanSource::GenericLauncher,
            vec![node],
            Some(PreviewSpec {
                node_id,
                port: "http".into(),
                path: "/".into(),
            }),
            candidate_prep,
            fingerprint,
            now,
        );
        if validate_plan(&plan).is_ok() {
            candidates.push(plan);
        }
    }
    candidates
}

fn framework_port(value: &Value) -> Option<u16> {
    let deps = ["dependencies", "devDependencies"]
        .iter()
        .filter_map(|key| value.get(key)?.as_object());
    for dep in deps {
        if dep.contains_key("vite") {
            return Some(5173);
        }
        if dep.contains_key("next") || dep.contains_key("react-scripts") {
            return Some(3000);
        }
    }
    None
}

fn script_port(body: &str) -> Option<u16> {
    let tokens = body.split_whitespace().collect::<Vec<_>>();
    for window in tokens.windows(2) {
        if matches!(window[0], "--port" | "-p")
            && let Ok(port) = window[1].trim_matches('"').parse::<u16>()
            && port > 0
        {
            return Some(port);
        }
        if let Some(port) = window[1]
            .strip_prefix("--port=")
            .and_then(|value| value.parse::<u16>().ok())
            && port > 0
        {
            return Some(port);
        }
    }
    None
}

#[derive(Debug, Clone)]
struct PortFinding {
    port: u16,
    line: Option<u32>,
    source: &'static str,
}

fn readme_port(text: &str) -> Option<PortFinding> {
    for (index, line) in text.lines().enumerate() {
        for marker in ["127.0.0.1:", "localhost:"] {
            if let Some(start) = line.find(marker) {
                let tail = &line[start + marker.len()..];
                let digits = tail
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>();
                if let Ok(port) = digits.parse::<u16>()
                    && port > 0
                {
                    return Some(PortFinding {
                        port,
                        line: u32::try_from(index + 1).ok(),
                        source: "README.md",
                    });
                }
            }
        }
    }
    None
}

fn expose_port(text: &str) -> Option<PortFinding> {
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("EXPOSE ") {
            let digits = rest
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>();
            if let Ok(port) = digits.parse::<u16>()
                && port > 0
            {
                return Some(PortFinding {
                    port,
                    line: u32::try_from(index + 1).ok(),
                    source: "Dockerfile",
                });
            }
        }
    }
    None
}

fn compose_plan(text: &str, fingerprint: &str, now: i64) -> Option<RunPlan> {
    let value: serde_yaml::Value = serde_yaml::from_str(text).ok()?;
    let services = value.get("services")?.as_mapping()?;
    let mut ports = Vec::new();
    let mut preview = None;
    for (name, service) in services {
        let Some(service_name) = name.as_str() else {
            continue;
        };
        let Some(service_ports) = service
            .get("ports")
            .and_then(serde_yaml::Value::as_sequence)
        else {
            continue;
        };
        for port in service_ports {
            let Some(host) = compose_host_port(port) else {
                continue;
            };
            let port_name = service_name.to_owned();
            if ports
                .iter()
                .any(|existing: &PortSpec| existing.name == port_name)
            {
                continue;
            }
            ports.push(PortSpec {
                name: port_name.clone(),
                preferred: host,
                env: String::new(),
            });
            if preview.is_none() {
                preview = Some(PreviewSpec {
                    node_id: "compose".into(),
                    port: port_name,
                    path: "/".into(),
                });
            }
        }
    }
    let readiness = ports
        .iter()
        .map(|port| ReadinessCheck::Tcp {
            port: port.name.clone(),
            timeout_ms: 20_000,
        })
        .collect::<Vec<_>>();
    let node = RunNode {
        id: "compose".into(),
        label: "Kiri Compose services".into(),
        kind: NodeKind::Compose,
        command: RunCommand {
            program: "kiri".into(),
            args: vec!["compose".into(), "up".into()],
        },
        cwd: ".".into(),
        env: BTreeMap::new(),
        ports,
        readiness,
        depends_on: Vec::new(),
        ownership: Ownership::EngineOwned,
        evidence: vec![evidence(
            "compose.yaml",
            None,
            "Compose services and published ports (run with Kiri)",
        )],
    };
    let plan = plan(
        "Run Kiri Compose services",
        PlanSource::Compose,
        vec![node],
        preview,
        Vec::new(),
        fingerprint,
        now,
    );
    validate_plan(&plan).ok().map(|_| plan)
}

fn compose_host_port(value: &serde_yaml::Value) -> Option<u16> {
    let port = match value {
        serde_yaml::Value::String(text) => text
            .split(':')
            .next()
            .and_then(|host| host.parse::<u16>().ok())?,
        serde_yaml::Value::Mapping(mapping) => {
            let published = mapping.get("published")?;
            match published {
                serde_yaml::Value::String(text) => text.parse::<u16>().ok()?,
                serde_yaml::Value::Number(number) => number
                    .as_u64()
                    .and_then(|value| u16::try_from(value).ok())?,
                _ => return None,
            }
        }
        _ => return None,
    };
    (port > 0).then_some(port)
}

fn makefile_plan(
    text: &str,
    fingerprint: &str,
    port: Option<&PortFinding>,
    now: i64,
) -> Option<RunPlan> {
    let mut targets = HashSet::new();
    let mut target_line = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        if line.starts_with(char::is_whitespace) {
            continue;
        }
        if let Some((name, _)) = line.split_once(':') {
            let name = name.trim();
            if !name.is_empty() && !name.starts_with('.') {
                targets.insert(name.to_owned());
                target_line
                    .entry(name.to_owned())
                    .or_insert(u32::try_from(index + 1).ok());
            }
        }
    }
    let target = ["dev", "start", "run", "serve"]
        .into_iter()
        .find(|candidate| targets.contains(*candidate))?;
    let resolved_port = port.map(|found| found.port).unwrap_or(3000);
    let mut evidence_list = vec![evidence(
        "Makefile",
        target_line.get(target).copied().flatten(),
        &format!("Makefile target {target}"),
    )];
    if let Some(found) = port {
        let summary = if found.source == "Dockerfile" {
            format!("Dockerfile EXPOSE {}", found.port)
        } else {
            format!("README port {}", found.port)
        };
        evidence_list.push(evidence(found.source, found.line, &summary));
    }
    let node = RunNode {
        id: "app".into(),
        label: format!("make {target}"),
        kind: NodeKind::App,
        command: RunCommand {
            program: "make".into(),
            args: vec![target.to_owned()],
        },
        cwd: ".".into(),
        env: BTreeMap::new(),
        ports: vec![PortSpec {
            name: "http".into(),
            preferred: resolved_port,
            env: "PORT".into(),
        }],
        readiness: vec![ReadinessCheck::Http {
            port: "http".into(),
            path: "/".into(),
            want_status: None,
            timeout_ms: 20_000,
        }],
        depends_on: Vec::new(),
        ownership: Ownership::EngineOwned,
        evidence: evidence_list,
    };
    let plan = plan(
        &format!("Run make {target}"),
        PlanSource::GenericLauncher,
        vec![node],
        Some(PreviewSpec {
            node_id: "app".into(),
            port: "http".into(),
            path: "/".into(),
        }),
        Vec::new(),
        fingerprint,
        now,
    );
    validate_plan(&plan).ok().map(|_| plan)
}

fn readme_compose_requested(text: &str) -> bool {
    let mut in_fence = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if !in_fence || trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let tokens = trimmed.split_whitespace().collect::<Vec<_>>();
        if matches!(tokens.first().copied(), Some("docker" | "kiri"))
            && tokens.get(1).copied() == Some("compose")
            && tokens.get(2).copied() == Some("up")
        {
            return true;
        }
    }
    false
}

fn readme_plan(text: &str, fingerprint: &str, kiri_available: bool, now: i64) -> Option<RunPlan> {
    let mut commands = Vec::new();
    let mut in_fence = false;
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if !in_fence || trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let tokens = trimmed.split_whitespace().collect::<Vec<_>>();
        let Some(command) = readme_command(&tokens, kiri_available) else {
            continue;
        };
        commands.push((command, u32::try_from(index + 1).ok(), trimmed.to_owned()));
    }
    let (command, line, raw) = commands.into_iter().next()?;
    let port = readme_port(text);
    let node_id = "app".to_owned();
    let mut evidence_list = vec![evidence(
        "README.md",
        line,
        &format!("README command: {raw}"),
    )];
    let (ports, readiness, preview) = if let Some(found) = port {
        evidence_list.push(evidence(
            "README.md",
            found.line,
            &format!("README port {}", found.port),
        ));
        (
            vec![PortSpec {
                name: "http".into(),
                preferred: found.port,
                env: "PORT".into(),
            }],
            vec![ReadinessCheck::Http {
                port: "http".into(),
                path: "/".into(),
                want_status: None,
                timeout_ms: 20_000,
            }],
            Some(PreviewSpec {
                node_id: node_id.clone(),
                port: "http".into(),
                path: "/".into(),
            }),
        )
    } else {
        (
            Vec::new(),
            vec![ReadinessCheck::Process { timeout_ms: 10_000 }],
            None,
        )
    };
    let node = RunNode {
        id: node_id,
        label: "README command".into(),
        kind: if command.program == "kiri" {
            NodeKind::Compose
        } else {
            NodeKind::App
        },
        command,
        cwd: ".".into(),
        env: BTreeMap::new(),
        ports,
        readiness,
        depends_on: Vec::new(),
        ownership: Ownership::EngineOwned,
        evidence: evidence_list,
    };
    let plan = plan(
        "Run README command",
        PlanSource::GenericLauncher,
        vec![node],
        preview,
        Vec::new(),
        fingerprint,
        now,
    );
    validate_plan(&plan).ok().map(|_| plan)
}

fn readme_command(tokens: &[&str], kiri_available: bool) -> Option<RunCommand> {
    let program = *tokens.first()?;
    let args = &tokens[1..];
    if !matches!(
        program,
        "npm" | "pnpm" | "yarn" | "bun" | "make" | "node" | "docker" | "kiri"
    ) {
        return None;
    }
    // The Engine's container engine is Kiri. A README that invokes Docker
    // Compose is translated to Kiri Compose; Docker itself is never run.
    if matches!(program, "docker" | "kiri")
        && (!kiri_available
            || args.first().copied() != Some("compose")
            || args.get(1).copied() != Some("up"))
    {
        return None;
    }
    if matches!(program, "npm" | "pnpm" | "yarn" | "bun") {
        let script = match args {
            ["start"] => "start",
            ["run", script] => *script,
            [script] => *script,
            _ => return None,
        };
        if matches!(script, "ci" | "install" | "build" | "test" | "lint")
            || script.starts_with("test:")
        {
            return None;
        }
        if args.len() > 2 {
            return None;
        }
    }
    if program == "make" && args.is_empty() {
        return None;
    }
    Some(RunCommand {
        program: if program == "docker" {
            "kiri".to_owned()
        } else {
            program.to_owned()
        },
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
    })
}

fn has_package_command(plan: &RunPlan) -> bool {
    plan.nodes.iter().any(|node| {
        matches!(
            node.command.program.as_str(),
            "npm" | "pnpm" | "yarn" | "bun"
        ) && node
            .evidence
            .iter()
            .any(|evidence| evidence.path == "package.json")
    })
}
