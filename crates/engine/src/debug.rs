//! The editor's debug session. State and program output are broadcast.
//! Stack frames and variables are answers to a request: they are not stored,
//! logged or broadcast, because variables can contain secrets.

use engine_debug::{
    AdapterInfo, DebugBreakpoint, DebugError, DebugEvent, DebugFrame, DebugScope, DebugSession,
    DebugSnapshot, DebugStatus, DebugStep, DebugVariable, LaunchTarget, SessionOptions,
    adapter_info, command_target, file_target, find_adapter, find_node, install_adapter,
    script_target,
};
use engine_testing::TestRunRequest;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

const EVENT_CAPACITY: usize = 256;
const OUTPUT_LINES: usize = 400;

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DebugLaunch {
    File { path: String },
    Script { script: String },
    Test { request: TestRunRequest },
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DebugServiceEvent {
    State { snapshot: Option<DebugSnapshot> },
    Output { category: String, text: String },
}

pub struct DebugSubscription {
    receiver: broadcast::Receiver<DebugServiceEvent>,
}

impl DebugSubscription {
    pub async fn recv(&mut self) -> Result<DebugServiceEvent, broadcast::error::RecvError> {
        self.receiver.recv().await
    }
}

struct Active {
    session: Arc<DebugSession>,
    output: VecDeque<String>,
}

pub struct DebugService {
    data_dir: PathBuf,
    active: Mutex<Option<Active>>,
    events: broadcast::Sender<DebugServiceEvent>,
}

impl DebugService {
    pub fn new(data_dir: PathBuf) -> Self {
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        Self {
            data_dir,
            active: Mutex::new(None),
            events,
        }
    }

    pub fn subscribe(&self) -> DebugSubscription {
        DebugSubscription {
            receiver: self.events.subscribe(),
        }
    }

    pub fn adapter(&self) -> AdapterInfo {
        adapter_info(&self.data_dir)
    }

    pub fn install(&self) -> Result<AdapterInfo, String> {
        install_adapter(&self.data_dir).map_err(|error| error.to_string())?;
        Ok(self.adapter())
    }

    pub fn snapshot(&self) -> Option<DebugSnapshot> {
        self.active().map(|active| active.session.snapshot())
    }

    pub fn output(&self) -> Vec<String> {
        self.lock()
            .as_ref()
            .map(|active| active.output.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn start(
        self: &Arc<Self>,
        project_root: &Path,
        launch: DebugLaunch,
        breakpoints: Vec<DebugBreakpoint>,
        test_command: Option<(PathBuf, Vec<String>, PathBuf, String)>,
    ) -> Result<DebugSnapshot, String> {
        self.stop()?;
        let node = find_node().map_err(|error| error.to_string())?;
        let adapter = find_adapter(&self.data_dir).map_err(|error| error.to_string())?;
        let target = resolve_target(project_root, &launch, &node, test_command)?;
        let breakpoints = absolute_breakpoints(project_root, breakpoints)?;
        let service = Arc::clone(self);
        let session = DebugSession::start(
            SessionOptions {
                data_dir: self.data_dir.clone(),
                adapter,
                node,
                target,
                breakpoints,
                stop_on_entry: false,
            },
            move |event| service.on_event(event),
        )
        .map_err(|error| error.to_string())?;
        let snapshot = session.snapshot();
        *self.lock() = Some(Active {
            session,
            output: VecDeque::new(),
        });
        let _ = self.events.send(DebugServiceEvent::State {
            snapshot: Some(snapshot.clone()),
        });
        Ok(snapshot)
    }

    pub fn set_breakpoints(
        &self,
        project_root: &Path,
        breakpoints: Vec<DebugBreakpoint>,
    ) -> Result<(), String> {
        let breakpoints = absolute_breakpoints(project_root, breakpoints)?;
        self.session()?.set_breakpoints(breakpoints).map_err(text)
    }

    pub fn continue_(&self) -> Result<(), String> {
        self.session()?.continue_().map_err(text)
    }

    pub fn pause(&self) -> Result<(), String> {
        self.session()?.pause().map_err(text)
    }

    pub fn step(&self, step: DebugStep) -> Result<(), String> {
        self.session()?.step(step).map_err(text)
    }

    pub fn stack(&self, thread_id: &str) -> Result<Vec<DebugFrame>, String> {
        self.session()?.stack_trace(thread_id).map_err(text)
    }

    pub fn scopes(&self, frame_id: &str) -> Result<Vec<DebugScope>, String> {
        self.session()?.scopes(frame_id).map_err(text)
    }

    pub fn variables(&self, reference: &str) -> Result<Vec<DebugVariable>, String> {
        self.session()?.variables(reference).map_err(text)
    }

    pub fn stop(&self) -> Result<(), String> {
        let active = self.lock().take();
        if let Some(active) = active {
            active.session.stop().map_err(text)?;
            let _ = self.events.send(DebugServiceEvent::State {
                snapshot: Some(active.session.snapshot()),
            });
        }
        Ok(())
    }

    fn on_event(&self, event: DebugEvent) {
        match event {
            DebugEvent::State { snapshot } => {
                let ended = snapshot.status == DebugStatus::Ended;
                let _ = self.events.send(DebugServiceEvent::State {
                    snapshot: Some(snapshot),
                });
                if ended {
                    // The session thread has finished. Dropping it here would
                    // join that thread from itself, so the finished session
                    // stays until the next start or an explicit stop.
                }
            }
            DebugEvent::Output { output } => {
                if let Some(active) = self.lock().as_mut() {
                    for line in output.text.split_inclusive('\n') {
                        if active.output.len() == OUTPUT_LINES {
                            active.output.pop_front();
                        }
                        active.output.push_back(line.to_owned());
                    }
                }
                let _ = self.events.send(DebugServiceEvent::Output {
                    category: output.category,
                    text: output.text,
                });
            }
        }
    }

    fn session(&self) -> Result<Arc<DebugSession>, String> {
        self.active()
            .map(|active| active.session)
            .ok_or_else(|| "No debug session is running.".to_owned())
    }

    fn active(&self) -> Option<ActiveView> {
        self.lock().as_ref().map(|active| ActiveView {
            session: Arc::clone(&active.session),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Active>> {
        self.active
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }
}

struct ActiveView {
    session: Arc<DebugSession>,
}

fn resolve_target(
    project_root: &Path,
    launch: &DebugLaunch,
    node: &engine_debug::NodeRuntime,
    test_command: Option<(PathBuf, Vec<String>, PathBuf, String)>,
) -> Result<LaunchTarget, String> {
    match launch {
        DebugLaunch::File { path } => file_target(project_root, path, node).map_err(text),
        DebugLaunch::Script { script } => script_target(project_root, script, node).map_err(text),
        DebugLaunch::Test { .. } => {
            let (program, args, cwd, label) =
                test_command.ok_or_else(|| "The test command could not be planned.".to_owned())?;
            command_target(&program, &args, &cwd, node, &label).map_err(text)
        }
    }
}

fn absolute_breakpoints(
    project_root: &Path,
    breakpoints: Vec<DebugBreakpoint>,
) -> Result<Vec<DebugBreakpoint>, String> {
    let root = project_root
        .canonicalize()
        .map_err(|error| error.to_string())?;
    breakpoints
        .into_iter()
        .map(|breakpoint| {
            let path = if Path::new(&breakpoint.path).is_absolute() {
                PathBuf::from(&breakpoint.path)
            } else {
                root.join(&breakpoint.path)
            };
            let path = path.canonicalize().unwrap_or(path);
            if !path.starts_with(&root) {
                return Err("A breakpoint must be inside the open project.".to_owned());
            }
            Ok(DebugBreakpoint {
                path: path.display().to_string(),
                line: breakpoint.line,
            })
        })
        .collect()
}

fn text(error: DebugError) -> String {
    error.to_string()
}
