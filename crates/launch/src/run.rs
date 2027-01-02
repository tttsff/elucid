use crate::plan::{
    NodeKind, Ownership, PreviewSpec, ReadinessCheck, RunNode, RunPlan, validate_plan,
};
use crate::supervisor::{LaunchError, ProcessSpec, RunningProcess, start_node_process};
use engine_domain::SessionId;
#[cfg(unix)]
use nix::unistd::Uid;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
#[cfg(unix)]
use std::fs::Permissions;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::net::{TcpListener, TcpStream};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const READINESS_POLL: Duration = Duration::from_millis(40);
const CONNECT_TIMEOUT: Duration = Duration::from_millis(150);
const HTTP_READ_TIMEOUT: Duration = Duration::from_millis(750);
const PREP_TIMEOUT: Duration = Duration::from_secs(600);
const COMPOSE_TIMEOUT: Duration = Duration::from_secs(30);
const LOG_TAIL_LINES: usize = 40;
const PORT_ALLOCATION_ATTEMPTS: usize = 3;
const PORT_RESERVATION_PROBES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeState {
    Pending,
    Starting,
    Ready,
    Failed,
    Crashed,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeSnapshot {
    pub id: String,
    pub label: String,
    pub kind: NodeKind,
    pub state: NodeState,
    pub pid: Option<u32>,
    pub pgid: Option<u32>,
    pub ports: BTreeMap<String, u16>,
    pub readiness: Vec<ReadinessCheck>,
    pub exit_code: Option<i32>,
    pub error: Option<String>,
    pub restartable: bool,
}

#[derive(Debug, Clone, Default)]
struct ComposeOwnership {
    pre_existing: BTreeSet<String>,
    owned: BTreeSet<String>,
}

struct NodeRuntime {
    node: RunNode,
    state: NodeState,
    process: Option<RunningProcess>,
    ports: BTreeMap<String, u16>,
    port_reservations: Vec<PortReservation>,
    exit_code: Option<i32>,
    error: Option<String>,
    compose: Option<ComposeOwnership>,
}

/// A pre-spawn port reservation. The probe socket blocks other processes from
/// binding the port until the child is launched; the advisory file lock keeps
/// other Engine processes from choosing the same port after that. Neither is
/// a substitute for verifying the child actually bound the port, which is why
/// the supervisor also retries on bind-conflict evidence.
struct PortReservation {
    port: u16,
    probe: Option<TcpListener>,
    _lock: File,
}

pub struct SupervisedSession {
    project_root: PathBuf,
    session_id: SessionId,
    data_dir: PathBuf,
    extra_env: BTreeMap<String, String>,
    nodes: Vec<NodeRuntime>,
    prep_logs: Vec<String>,
    preview: Option<PreviewSpec>,
    preview_target: Option<(u16, String)>,
}

impl fmt::Debug for SupervisedSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SupervisedSession")
            .field("session_id", &self.session_id)
            .field("nodes", &self.snapshots())
            .field("preview_target", &self.preview_target)
            .finish()
    }
}

impl SupervisedSession {
    pub fn start(
        plan: &RunPlan,
        project_root: &Path,
        session_id: &SessionId,
        data_dir: &Path,
        extra_env: BTreeMap<String, String>,
    ) -> Result<Self, LaunchError> {
        validate_plan(plan).map_err(|error| LaunchError::Plan(error.to_string()))?;
        let project_root = project_root.canonicalize()?;
        let mut nodes = Vec::with_capacity(plan.nodes.len());
        for node in &plan.nodes {
            // Compose publishes its configured host ports outside Engine's
            // process group. A preferred port cannot be remapped without
            // editing the Compose file, so never report a different port
            // that the container does not actually bind.
            let (ports, port_reservations) = reserve_node_ports(node)?;
            nodes.push(NodeRuntime {
                node: node.clone(),
                state: NodeState::Pending,
                process: None,
                ports,
                port_reservations,
                exit_code: None,
                error: None,
                compose: None,
            });
        }

        let mut prep_logs = Vec::new();
        for prep in &plan.prep {
            let exit = run_prep(
                prep,
                &project_root,
                session_id,
                data_dir,
                &extra_env,
                &mut prep_logs,
            )?;
            if exit != Some(0) {
                return Err(LaunchError::PrepFailed {
                    step: prep.label.clone(),
                    message: format!("prep command exited with status {exit:?}"),
                    tail: tail_of(&prep_logs),
                });
            }
        }

        let mut session = Self {
            project_root,
            session_id: session_id.clone(),
            data_dir: data_dir.to_path_buf(),
            extra_env,
            nodes,
            prep_logs,
            preview: plan.preview.clone(),
            preview_target: None,
        };
        session.refresh_preview_target();
        let order = session.start_order()?;
        for index in order {
            if let Err(error) = session.start_node(index) {
                let _ = session.stop(Duration::from_secs(2));
                return Err(error);
            }
        }
        Ok(session)
    }

    pub fn snapshots(&self) -> Vec<NodeSnapshot> {
        self.nodes.iter().map(snapshot).collect()
    }

    pub fn refresh(&mut self) -> Vec<NodeSnapshot> {
        let mut crashed = Vec::new();
        for (index, node) in self.nodes.iter_mut().enumerate() {
            if !matches!(node.state, NodeState::Ready | NodeState::Starting) {
                continue;
            }
            let alive = node
                .process
                .as_mut()
                .and_then(|process| process.is_running().ok())
                .unwrap_or(false);
            if !alive {
                let exit = node
                    .process
                    .as_mut()
                    .and_then(|process| process.exit_code().ok())
                    .flatten();
                node.state = NodeState::Crashed;
                node.exit_code = exit;
                node.error = Some(format!("process exited unexpectedly (status {exit:?})"));
                // Reap any remaining group members and drop the session record/readers
                // immediately; logs stay available on the stopped process handle.
                if let Some(process) = node.process.as_mut() {
                    let _ = process.stop(Duration::from_millis(100));
                }
                crashed.push(index);
            }
        }
        for index in crashed {
            self.stop_dependents(index, "dependency crashed");
        }
        self.snapshots()
    }

    pub fn logs(&self, node_id: &str) -> Vec<String> {
        self.nodes
            .iter()
            .find(|node| node.node.id == node_id)
            .and_then(|node| node.process.as_ref())
            .map(RunningProcess::logs)
            .unwrap_or_default()
    }

    pub fn prep_logs(&self) -> Vec<String> {
        tail_of(&self.prep_logs)
    }

    pub fn preview_target(&self) -> Option<(u16, String)> {
        self.preview_target.clone()
    }

    fn refresh_preview_target(&mut self) {
        self.preview_target = self.preview.as_ref().and_then(|preview| {
            let node = self
                .nodes
                .iter()
                .find(|node| node.node.id == preview.node_id)?;
            let port = node.ports.get(&preview.port)?;
            Some((*port, preview.path.clone()))
        });
    }

    pub fn service_ownership(&self, node_id: &str) -> BTreeMap<String, Ownership> {
        self.nodes
            .iter()
            .find(|node| node.node.id == node_id)
            .and_then(|node| node.compose.as_ref())
            .map(|compose| {
                compose
                    .pre_existing
                    .iter()
                    .map(|service| (service.clone(), Ownership::PreExisting))
                    .chain(
                        compose
                            .owned
                            .iter()
                            .map(|service| (service.clone(), Ownership::EngineOwned)),
                    )
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn stop(&mut self, grace: Duration) -> Result<(), LaunchError> {
        let order = self
            .stop_order()
            .unwrap_or_else(|_| (0..self.nodes.len()).collect());
        let mut first_error = None;
        for index in order {
            if let Some(process) = self.nodes[index].process.as_mut()
                && let Err(error) = process.stop(grace)
                && first_error.is_none()
            {
                first_error = Some(error);
            }
            if let Err(error) = self.stop_compose(index)
                && first_error.is_none()
            {
                first_error = Some(error);
            }
            self.nodes[index].state = NodeState::Stopped;
            self.nodes[index].port_reservations.clear();
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    pub fn restart_node(&mut self, node_id: &str) -> Result<(), LaunchError> {
        let index = self
            .nodes
            .iter()
            .position(|node| node.node.id == node_id)
            .ok_or_else(|| LaunchError::UnknownNode(node_id.to_owned()))?;
        let compose = self.nodes[index].node.kind == NodeKind::Compose;
        if compose {
            // Stop only the services this session owns before preparing the
            // node again. Otherwise the still-running containers would be
            // reclassified as pre-existing and lost on the next stop.
            self.stop_compose(index)?;
            self.nodes[index].compose = None;
        }
        if let Some(process) = self.nodes[index].process.as_mut() {
            process.stop(Duration::from_secs(2))?;
        }
        self.nodes[index].process = None;
        self.nodes[index].exit_code = None;
        self.nodes[index].error = None;
        self.nodes[index].state = NodeState::Starting;
        self.start_node(index)
    }

    pub fn start_order(&self) -> Result<Vec<usize>, LaunchError> {
        let mut indegree = vec![0_usize; self.nodes.len()];
        let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); self.nodes.len()];
        for (index, node) in self.nodes.iter().enumerate() {
            for dependency in &node.node.depends_on {
                let Some(dep_index) = self
                    .nodes
                    .iter()
                    .position(|candidate| &candidate.node.id == dependency)
                else {
                    return Err(LaunchError::Plan(format!(
                        "node {} depends on unknown node {dependency}",
                        node.node.id
                    )));
                };
                indegree[index] += 1;
                dependents[dep_index].push(index);
            }
        }
        let mut queue = VecDeque::new();
        for (index, degree) in indegree.iter().enumerate() {
            if *degree == 0 {
                queue.push_back(index);
            }
        }
        let mut order = Vec::new();
        while let Some(index) = queue.pop_front() {
            order.push(index);
            for dependent in &dependents[index] {
                indegree[*dependent] -= 1;
                if indegree[*dependent] == 0 {
                    queue.push_back(*dependent);
                }
            }
        }
        if order.len() != self.nodes.len() {
            return Err(LaunchError::Plan(
                "run plan contains a dependency cycle".to_owned(),
            ));
        }
        Ok(order)
    }

    fn stop_order(&self) -> Result<Vec<usize>, LaunchError> {
        let mut order = self.start_order()?;
        order.reverse();
        Ok(order)
    }

    fn start_node(&mut self, index: usize) -> Result<(), LaunchError> {
        let node = self.nodes[index].node.clone();
        for dependency in &node.depends_on {
            let ready = self
                .nodes
                .iter()
                .find(|candidate| &candidate.node.id == dependency)
                .is_some_and(|candidate| matches!(candidate.state, NodeState::Ready));
            if !ready {
                let message = format!("dependency {dependency} is not ready");
                self.nodes[index].state = NodeState::Failed;
                self.nodes[index].error = Some(message.clone());
                return Err(LaunchError::Node {
                    node: node.id,
                    message,
                });
            }
        }
        if node.kind == NodeKind::Compose {
            self.prepare_compose(index)?;
        }
        let attempts = if node.ports.is_empty() || node.kind == NodeKind::Compose {
            1
        } else {
            PORT_ALLOCATION_ATTEMPTS
        };
        for attempt in 0..attempts {
            self.release_port_probes(index);
            let spec = self.process_spec(index);
            let process =
                start_node_process(&spec, &self.session_id, Some(&node.id), &self.data_dir)
                    .map_err(|error| LaunchError::Node {
                        node: node.id.clone(),
                        message: format!("could not start {}: {error}", node.command.program),
                    })?;
            self.nodes[index].state = NodeState::Starting;
            self.nodes[index].exit_code = None;
            self.nodes[index].error = None;
            self.nodes[index].process = Some(process);
            let ready = self.wait_ready(index);
            let bind_conflict = self.port_conflict_in_logs(index);
            if ready.is_ok() && !bind_conflict {
                self.nodes[index].state = NodeState::Ready;
                self.refresh_preview_target();
                return Ok(());
            }
            let error = match ready {
                Err(error) => error,
                Ok(()) => self.readiness_error(index, "process reported a port bind conflict"),
            };
            self.nodes[index].state = NodeState::Failed;
            self.nodes[index].error = Some(error.to_string());
            if attempt + 1 >= attempts {
                return Err(error);
            }
            if !self.release_ports_after_failure(index) {
                return Err(error);
            }
            // Keep the old reservation locks until the replacement allocation
            // succeeds. If allocation itself fails, a later restart still has
            // an exclusive claim on the old ports.
            let (ports, reservations) = reserve_node_ports(&node)?;
            self.nodes[index].ports = ports;
            self.nodes[index].port_reservations = reservations;
        }
        Err(LaunchError::Port(
            "no usable port attempt remained".to_owned(),
        ))
    }

    fn release_port_probes(&mut self, index: usize) {
        for reservation in &mut self.nodes[index].port_reservations {
            reservation.probe = None;
        }
    }

    /// After a failed attempt, stop the node and test whether one of its
    /// selected ports is still occupied. A still-occupied port means an
    /// external owner won the race and the node should be started on a fresh
    /// allocation. If the port is free, the failure was not a bind conflict
    /// and is returned unchanged.
    fn release_ports_after_failure(&mut self, index: usize) -> bool {
        if let Some(process) = self.nodes[index].process.as_mut() {
            let _ = process.stop(Duration::from_millis(500));
        }
        self.nodes[index].process = None;
        self.nodes[index].exit_code = None;
        self.nodes[index]
            .ports
            .values()
            .any(|port| TcpListener::bind(("127.0.0.1", *port)).is_err())
    }

    fn port_conflict_in_logs(&self, index: usize) -> bool {
        if self.nodes[index].node.ports.is_empty() {
            return false;
        }
        self.nodes[index]
            .process
            .as_ref()
            .is_some_and(|process| logs_show_port_conflict(&process.logs()))
    }

    fn wait_ready(&mut self, index: usize) -> Result<(), LaunchError> {
        let checks = self.nodes[index].node.readiness.clone();
        for check in checks {
            let timeout = Duration::from_millis(match &check {
                ReadinessCheck::Tcp { timeout_ms, .. }
                | ReadinessCheck::Http { timeout_ms, .. }
                | ReadinessCheck::Log { timeout_ms, .. }
                | ReadinessCheck::Process { timeout_ms } => *timeout_ms,
            });
            let deadline = Instant::now() + timeout;
            loop {
                let alive = self.nodes[index]
                    .process
                    .as_mut()
                    .and_then(|process| process.is_running().ok())
                    .unwrap_or(false);
                if !alive {
                    return Err(self.readiness_error(index, "process exited before readiness"));
                }
                if self.check_ready(index, &check) {
                    break;
                }
                if Instant::now() >= deadline {
                    return Err(self.readiness_error(
                        index,
                        &format!("readiness timed out after {} ms", timeout.as_millis()),
                    ));
                }
                thread::sleep(READINESS_POLL);
            }
        }
        Ok(())
    }

    fn check_ready(&mut self, index: usize, check: &ReadinessCheck) -> bool {
        let node = &self.nodes[index];
        match check {
            ReadinessCheck::Tcp { port, .. } => {
                let Some(port) = node.ports.get(port) else {
                    return false;
                };
                TcpStream::connect_timeout(
                    &std::net::SocketAddr::from(([127, 0, 0, 1], *port)),
                    CONNECT_TIMEOUT,
                )
                .is_ok()
            }
            ReadinessCheck::Http {
                port,
                path,
                want_status,
                ..
            } => {
                let Some(port) = node.ports.get(port) else {
                    return false;
                };
                let client = match Client::builder().timeout(HTTP_READ_TIMEOUT).build() {
                    Ok(client) => client,
                    Err(_) => return false,
                };
                let url = format!("http://127.0.0.1:{port}{path}");
                match client.get(url).send() {
                    Ok(response) => match want_status {
                        Some(expected) => response.status().as_u16() == *expected,
                        None => response.status().is_success(),
                    },
                    Err(_) => false,
                }
            }
            ReadinessCheck::Log { pattern, .. } => self.nodes[index]
                .process
                .as_ref()
                .is_some_and(|process| process.logs().iter().any(|line| line.contains(pattern))),
            ReadinessCheck::Process { .. } => self.nodes[index]
                .process
                .as_mut()
                .is_some_and(|process| process.is_running().unwrap_or(false)),
        }
    }

    fn readiness_error(&self, index: usize, message: &str) -> LaunchError {
        let node = &self.nodes[index];
        let tail = node
            .process
            .as_ref()
            .map(RunningProcess::logs)
            .map(|logs| tail_of(&logs))
            .unwrap_or_default();
        LaunchError::Readiness {
            node: node.node.id.clone(),
            message: message.to_owned(),
            tail,
        }
    }

    fn process_spec(&self, index: usize) -> ProcessSpec {
        let node = &self.nodes[index];
        let mut env = node.node.env.clone();
        filter_plan_loader_env(&mut env);
        env.extend(self.extra_env.clone());
        for port in &node.node.ports {
            if !port.env.is_empty()
                && let Some(resolved) = self.nodes[index].ports.get(&port.name)
            {
                env.insert(port.env.clone(), resolved.to_string());
            }
        }
        ProcessSpec {
            program: node.node.command.program.clone(),
            args: node.node.command.args.clone(),
            cwd: resolve_cwd(&self.project_root, &node.node.cwd),
            env,
        }
    }

    fn node_env(&self, index: usize) -> BTreeMap<String, String> {
        let node = &self.nodes[index];
        let mut env = node.node.env.clone();
        filter_plan_loader_env(&mut env);
        env.extend(self.extra_env.clone());
        for port in &node.node.ports {
            if !port.env.is_empty()
                && let Some(resolved) = self.nodes[index].ports.get(&port.name)
            {
                env.insert(port.env.clone(), resolved.to_string());
            }
        }
        env
    }

    fn stop_dependents(&mut self, failed: usize, reason: &str) {
        let failed_id = self.nodes[failed].node.id.clone();
        let order = self
            .stop_order()
            .unwrap_or_else(|_| (0..self.nodes.len()).rev().collect());
        for index in order {
            if index == failed {
                continue;
            }
            if !self.depends_transitively(index, &failed_id) {
                continue;
            }
            if let Some(process) = self.nodes[index].process.as_mut() {
                let _ = process.stop(Duration::from_secs(2));
            }
            self.nodes[index].state = NodeState::Stopped;
            self.nodes[index].error = Some(format!("{reason}: {failed_id}"));
        }
    }

    fn depends_transitively(&self, index: usize, target: &str) -> bool {
        let mut stack = self.nodes[index].node.depends_on.clone();
        let mut seen = BTreeSet::new();
        while let Some(dependency) = stack.pop() {
            if dependency == target {
                return true;
            }
            if !seen.insert(dependency.clone()) {
                continue;
            }
            if let Some(node) = self.nodes.iter().find(|node| node.node.id == dependency) {
                stack.extend(node.node.depends_on.iter().cloned());
            }
        }
        false
    }

    fn prepare_compose(&mut self, index: usize) -> Result<(), LaunchError> {
        let node = &self.nodes[index].node;
        let base_args = compose_base_args(&node.command.args);
        let env = self.node_env(index);
        let mut command = engine_env::command(&node.command.program);
        command
            .args(&base_args)
            .args(["ps", "--services", "--status", "running"])
            .current_dir(resolve_cwd(&self.project_root, &node.cwd))
            .envs(&env);
        let output = bounded_output(command, "compose ps", COMPOSE_TIMEOUT)?;
        if !output.status.success() {
            return Err(LaunchError::Compose(format!(
                "compose ps exited with status {:?}: {}",
                output.status.code(),
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        let pre_existing = String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect::<BTreeSet<_>>();

        // Published ports are not the service inventory. Compose starts every
        // service, including services without a host port, so ask the Compose
        // engine for the complete service list and track ownership for all of
        // them.
        let mut config_command = engine_env::command(&node.command.program);
        config_command
            .args(&base_args)
            .args(["config", "--services"])
            .current_dir(resolve_cwd(&self.project_root, &node.cwd))
            .envs(&env);
        let config = bounded_output(config_command, "compose config", COMPOSE_TIMEOUT)?;
        if !config.status.success() {
            return Err(LaunchError::Compose(format!(
                "compose config exited with status {:?}: {}",
                config.status.code(),
                String::from_utf8_lossy(&config.stderr).trim()
            )));
        }
        let services = String::from_utf8_lossy(&config.stdout)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect::<BTreeSet<_>>();
        if services.is_empty() {
            return Err(LaunchError::Compose(
                "compose config returned no services".to_owned(),
            ));
        }
        let owned = services
            .difference(&pre_existing)
            .cloned()
            .collect::<BTreeSet<_>>();
        self.nodes[index].compose = Some(ComposeOwnership {
            pre_existing,
            owned,
        });
        Ok(())
    }

    fn stop_compose(&mut self, index: usize) -> Result<(), LaunchError> {
        let Some(compose) = self.nodes[index].compose.clone() else {
            return Ok(());
        };
        if compose.owned.is_empty() {
            return Ok(());
        }
        let node = &self.nodes[index].node;
        let base_args = compose_base_args(&node.command.args);
        let env = self.node_env(index);
        let mut command = engine_env::command(&node.command.program);
        command
            .args(&base_args)
            .arg("stop")
            .args(&compose.owned)
            .current_dir(resolve_cwd(&self.project_root, &node.cwd))
            .envs(&env);
        let output = bounded_output(command, "compose stop", COMPOSE_TIMEOUT)?;
        if !output.status.success() {
            return Err(LaunchError::Compose(format!(
                "compose stop exited with status {:?}: {}",
                output.status.code(),
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        Ok(())
    }
}

fn snapshot(node: &NodeRuntime) -> NodeSnapshot {
    NodeSnapshot {
        id: node.node.id.clone(),
        label: node.node.label.clone(),
        kind: node.node.kind,
        state: node.state,
        pid: node.process.as_ref().map(RunningProcess::pid),
        pgid: node.process.as_ref().map(RunningProcess::pgid),
        ports: node.ports.clone(),
        readiness: node.node.readiness.clone(),
        exit_code: node.exit_code,
        error: node.error.clone(),
        restartable: matches!(
            node.state,
            NodeState::Ready | NodeState::Failed | NodeState::Crashed | NodeState::Stopped
        ),
    }
}

fn reserve_node_ports(
    node: &RunNode,
) -> Result<(BTreeMap<String, u16>, Vec<PortReservation>), LaunchError> {
    let mut ports = BTreeMap::new();
    let mut reservations = Vec::new();
    for port in &node.ports {
        let selected = if node.kind == NodeKind::Compose {
            port.preferred
        } else {
            let reservation = reserve_port(port.preferred)?;
            let selected = reservation.port;
            reservations.push(reservation);
            selected
        };
        if ports.insert(port.name.clone(), selected).is_some() {
            return Err(LaunchError::Plan(format!(
                "node {} has duplicate port name {}",
                node.id, port.name
            )));
        }
    }
    Ok((ports, reservations))
}

fn reserve_port(preferred: u16) -> Result<PortReservation, LaunchError> {
    if preferred > 0
        && let Ok(listener) = TcpListener::bind(("127.0.0.1", preferred))
        && let Some(lock) = try_lock_port(preferred)?
    {
        return Ok(PortReservation {
            port: preferred,
            probe: Some(listener),
            _lock: lock,
        });
    }
    for _ in 0..PORT_RESERVATION_PROBES {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .map_err(|error| LaunchError::Port(error.to_string()))?;
        let port = listener
            .local_addr()
            .map_err(|error| LaunchError::Port(error.to_string()))?
            .port();
        if let Some(lock) = try_lock_port(port)? {
            return Ok(PortReservation {
                port,
                probe: Some(listener),
                _lock: lock,
            });
        }
    }
    Err(LaunchError::Port(
        "could not reserve a loopback port after repeated attempts".to_owned(),
    ))
}

fn try_lock_port(port: u16) -> Result<Option<File>, LaunchError> {
    let directory = port_lock_dir()?;
    let path = directory.join(format!("port-{port}.lock"));
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|error| {
            LaunchError::Port(format!(
                "could not open port reservation for {port}: {error}"
            ))
        })?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(LaunchError::Port(format!(
            "could not reserve port {port}: {error}"
        ))),
    }
}

fn port_lock_dir() -> Result<PathBuf, LaunchError> {
    #[cfg(unix)]
    let uid = Uid::effective().as_raw();
    #[cfg(not(unix))]
    let uid: u32 = 0;
    let mut candidates = Vec::new();
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").filter(|value| !value.is_empty()) {
        candidates.push(PathBuf::from(runtime).join(format!("engine-port-locks-{uid}")));
    }
    candidates.push(std::env::temp_dir().join(format!("engine-port-locks-{uid}")));
    candidates.dedup();
    let mut last_error = None;
    for directory in candidates {
        match ensure_port_lock_dir(&directory, uid) {
            Ok(()) => return Ok(directory),
            Err(error) => last_error = Some(error),
        }
    }
    Err(LaunchError::Port(last_error.map_or_else(
        || "no port reservation directory was available".to_owned(),
        |error| error.to_string(),
    )))
}

fn ensure_port_lock_dir(directory: &Path, uid: u32) -> Result<(), LaunchError> {
    match fs::symlink_metadata(directory) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(LaunchError::Port(
                    "port reservation directory is not a directory".to_owned(),
                ));
            }
            #[cfg(unix)]
            {
                if metadata.uid() != uid {
                    return Err(LaunchError::Port(
                        "port reservation directory is owned by another user".to_owned(),
                    ));
                }
                let mut permissions = metadata.permissions();
                if permissions.mode() & 0o077 != 0 {
                    permissions.set_mode(0o700);
                    fs::set_permissions(directory, permissions).map_err(|error| {
                        LaunchError::Port(format!(
                            "could not secure the port reservation directory: {error}"
                        ))
                    })?;
                }
            }
            #[cfg(not(unix))]
            let _ = uid;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            match fs::create_dir(directory) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => {
                    return Err(LaunchError::Port(format!(
                        "could not create the port reservation directory: {error}"
                    )));
                }
            }
            #[cfg(unix)]
            fs::set_permissions(directory, Permissions::from_mode(0o700)).map_err(|error| {
                LaunchError::Port(format!(
                    "could not secure the port reservation directory: {error}"
                ))
            })?;
        }
        Err(error) => {
            return Err(LaunchError::Port(format!(
                "could not inspect the port reservation directory: {error}"
            )));
        }
    }
    Ok(())
}

fn logs_show_port_conflict(logs: &[String]) -> bool {
    logs.iter().any(|line| {
        let line = line.to_ascii_lowercase();
        line.contains("eaddrinuse")
            || line.contains("address already in use")
            || line.contains("port is already allocated")
            || line.contains("errno 98")
            || line.contains("errno 48")
    })
}

fn resolve_cwd(project_root: &Path, cwd: &str) -> PathBuf {
    let root = project_root
        .canonicalize()
        .unwrap_or_else(|_| project_root.to_path_buf());
    let path = Path::new(cwd);
    let candidate = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    let may_escape = path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir));
    if may_escape {
        return candidate
            .canonicalize()
            .ok()
            .filter(|resolved| resolved.starts_with(&root))
            .unwrap_or_else(|| root.clone());
    }
    match candidate.canonicalize() {
        Ok(resolved) if !resolved.starts_with(&root) => root,
        _ => candidate,
    }
}

fn filter_plan_loader_env(env: &mut BTreeMap<String, String>) {
    const BLOCKED: [&str; 6] = [
        "LD_PRELOAD",
        "LD_AUDIT",
        "DYLD_INSERT_LIBRARIES",
        "DYLD_LIBRARY_PATH",
        "DYLD_FRAMEWORK_PATH",
        "DYLD_FALLBACK_LIBRARY_PATH",
    ];
    env.retain(|key, _| {
        !BLOCKED
            .iter()
            .any(|blocked| key.eq_ignore_ascii_case(blocked))
    });
}

fn bounded_output(
    mut command: Command,
    label: &str,
    timeout: Duration,
) -> Result<std::process::Output, LaunchError> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .spawn()
        .map_err(|error| LaunchError::Compose(format!("{label} could not start: {error}")))?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() >= deadline => {
                #[cfg(unix)]
                if let Ok(raw) = i32::try_from(child.id())
                    && raw > 1
                {
                    let _ = nix::sys::signal::killpg(
                        nix::unistd::Pid::from_raw(raw),
                        nix::sys::signal::Signal::SIGKILL,
                    );
                }
                #[cfg(not(unix))]
                {
                    let _ = engine_env::command("taskkill")
                        .args(["/PID", &child.id().to_string(), "/T", "/F"])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err(LaunchError::Compose(format!(
                    "{label} timed out after {} seconds",
                    timeout.as_secs()
                )));
            }
            Ok(None) => thread::sleep(READINESS_POLL),
            Err(error) => {
                return Err(LaunchError::Compose(format!(
                    "{label} wait failed: {error}"
                )));
            }
        }
    }
    child
        .wait_with_output()
        .map_err(|error| LaunchError::Compose(format!("{label} output failed: {error}")))
}

fn run_prep(
    prep: &crate::plan::PrepStep,
    project_root: &Path,
    session_id: &SessionId,
    data_dir: &Path,
    extra_env: &BTreeMap<String, String>,
    prep_logs: &mut Vec<String>,
) -> Result<Option<i32>, LaunchError> {
    let mut env = prep.env.clone();
    env.extend(extra_env.clone());
    let spec = ProcessSpec {
        program: prep.command.program.clone(),
        args: prep.command.args.clone(),
        cwd: resolve_cwd(project_root, &prep.cwd),
        env,
    };
    let node_id = format!("prep-{}", sanitize_label(&prep.label));
    let mut process =
        start_node_process(&spec, session_id, Some(&node_id), data_dir).map_err(|error| {
            LaunchError::PrepFailed {
                step: prep.label.clone(),
                message: format!("could not start {}: {error}", prep.command.program),
                tail: tail_of(prep_logs),
            }
        })?;
    let started = Instant::now();
    loop {
        if !process.is_running()? {
            break;
        }
        if started.elapsed() > PREP_TIMEOUT {
            let _ = process.stop(Duration::from_secs(1));
            let logs = process.logs();
            prep_logs.extend(logs.clone());
            return Err(LaunchError::PrepFailed {
                step: prep.label.clone(),
                message: format!("prep timed out after {} seconds", PREP_TIMEOUT.as_secs()),
                tail: tail_of(&logs),
            });
        }
        thread::sleep(READINESS_POLL);
    }
    let exit = process.exit_code()?;
    let _ = process.stop(Duration::from_millis(200));
    let logs = process.logs();
    prep_logs.extend(logs.clone());
    if exit != Some(0) {
        return Err(LaunchError::PrepFailed {
            step: prep.label.clone(),
            message: format!("prep exited with status {exit:?}"),
            tail: tail_of(&logs),
        });
    }
    Ok(exit)
}

fn sanitize_label(label: &str) -> String {
    label
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .take(40)
        .collect()
}

fn compose_base_args(args: &[String]) -> Vec<String> {
    let mut base = args.to_vec();
    if let Some(up) = base.iter().position(|arg| arg == "up") {
        base.truncate(up);
    }
    base
}

fn tail_of(logs: &[String]) -> Vec<String> {
    let start = logs.len().saturating_sub(LOG_TAIL_LINES);
    logs[start..].to_vec()
}
