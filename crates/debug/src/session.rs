//! A debug session: the adapter process, its connections and the state the
//! editor shows. Variable values are returned to the caller and not kept.

use crate::DebugError;
use crate::adapter::NodeRuntime;
use crate::connection::{Connection, Incoming};
use crate::guard::PrivateDir;
use crate::target::LaunchTarget;
use engine_domain::SessionId;
use engine_launch::{ProcessSpec, RunningProcess, start_process};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const START_TIMEOUT: Duration = Duration::from_secs(15);
const STOP_GRACE: Duration = Duration::from_secs(2);
const OUTPUT_LIMIT: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugBreakpoint {
    pub path: String,
    pub line: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DebugStep {
    Over,
    Into,
    Out,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DebugStatus {
    Starting,
    Running,
    Stopped,
    Ended,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugThread {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugStop {
    pub thread_id: String,
    pub reason: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugBreakpointState {
    pub path: String,
    pub line: u32,
    pub verified: bool,
    pub message: Option<String>,
}

/// Session state. It never contains variable values.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugSnapshot {
    pub status: DebugStatus,
    pub label: String,
    pub threads: Vec<DebugThread>,
    pub stop: Option<DebugStop>,
    pub breakpoints: Vec<DebugBreakpointState>,
    pub exit_code: Option<i64>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugOutput {
    pub category: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DebugEvent {
    State { snapshot: DebugSnapshot },
    Output { output: DebugOutput },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugFrame {
    pub id: String,
    pub name: String,
    pub path: Option<String>,
    pub line: u32,
    pub column: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugScope {
    pub name: String,
    pub reference: String,
    pub expensive: bool,
}

/// A variable as the adapter reported it. The engine returns this to the
/// caller of the request and does not store or broadcast it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugVariable {
    pub name: String,
    pub value: String,
    pub kind: Option<String>,
    pub reference: Option<String>,
}

pub struct SessionOptions {
    pub data_dir: PathBuf,
    pub adapter: PathBuf,
    pub node: NodeRuntime,
    pub target: LaunchTarget,
    pub breakpoints: Vec<DebugBreakpoint>,
    pub stop_on_entry: bool,
}

enum Command {
    Continue(Sender<Result<(), DebugError>>),
    Pause(Sender<Result<(), DebugError>>),
    Step(DebugStep, Sender<Result<(), DebugError>>),
    SetBreakpoints(Vec<DebugBreakpoint>, Sender<Result<(), DebugError>>),
    Stack(String, Sender<Result<Vec<DebugFrame>, DebugError>>),
    Scopes(String, Sender<Result<Vec<DebugScope>, DebugError>>),
    Variables(String, Sender<Result<Vec<DebugVariable>, DebugError>>),
    Stop(Sender<Result<(), DebugError>>),
}

pub struct DebugSession {
    commands: Sender<Command>,
    snapshot: Arc<Mutex<DebugSnapshot>>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl DebugSession {
    pub fn start(
        options: SessionOptions,
        on_event: impl Fn(DebugEvent) + Send + 'static,
    ) -> Result<Arc<Self>, DebugError> {
        let snapshot = Arc::new(Mutex::new(DebugSnapshot {
            status: DebugStatus::Starting,
            label: options.target.label.clone(),
            threads: Vec::new(),
            stop: None,
            breakpoints: options
                .breakpoints
                .iter()
                .map(|breakpoint| DebugBreakpointState {
                    path: breakpoint.path.clone(),
                    line: breakpoint.line,
                    verified: false,
                    message: None,
                })
                .collect(),
            exit_code: None,
            message: None,
        }));
        let (commands, command_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let worker_snapshot = Arc::clone(&snapshot);
        let worker = thread::spawn(move || {
            run_session(options, command_rx, ready_tx, worker_snapshot, on_event);
        });
        match ready_rx.recv_timeout(START_TIMEOUT + Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Arc::new(Self {
                commands,
                snapshot,
                worker: Mutex::new(Some(worker)),
            })),
            Ok(Err(error)) => {
                let _ = worker.join();
                Err(error)
            }
            Err(_) => {
                let _ = commands.send(Command::Stop(mpsc::channel().0));
                let _ = worker.join();
                Err(DebugError::Start(
                    "the debugger did not start in time".to_owned(),
                ))
            }
        }
    }

    pub fn snapshot(&self) -> DebugSnapshot {
        self.snapshot
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn continue_(&self) -> Result<(), DebugError> {
        self.call_value(Command::Continue)
    }

    pub fn pause(&self) -> Result<(), DebugError> {
        self.call_value(Command::Pause)
    }

    pub fn step(&self, step: DebugStep) -> Result<(), DebugError> {
        self.call_value(|reply| Command::Step(step, reply))
    }

    pub fn set_breakpoints(&self, breakpoints: Vec<DebugBreakpoint>) -> Result<(), DebugError> {
        self.call_value(|reply| Command::SetBreakpoints(breakpoints, reply))
    }

    pub fn stack_trace(&self, thread_id: &str) -> Result<Vec<DebugFrame>, DebugError> {
        self.call_value(|reply| Command::Stack(thread_id.to_owned(), reply))
    }

    pub fn scopes(&self, frame_id: &str) -> Result<Vec<DebugScope>, DebugError> {
        self.call_value(|reply| Command::Scopes(frame_id.to_owned(), reply))
    }

    pub fn variables(&self, reference: &str) -> Result<Vec<DebugVariable>, DebugError> {
        self.call_value(|reply| Command::Variables(reference.to_owned(), reply))
    }

    pub fn stop(&self) -> Result<(), DebugError> {
        let result = self.call_value(Command::Stop);
        if let Some(worker) = self
            .worker
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            let _ = worker.join();
        }
        result
    }

    fn call_value<T>(
        &self,
        make: impl FnOnce(Sender<Result<T, DebugError>>) -> Command,
    ) -> Result<T, DebugError> {
        let (reply, answer) = mpsc::channel();
        self.commands
            .send(make(reply))
            .map_err(|_| DebugError::Ended)?;
        answer
            .recv_timeout(REQUEST_TIMEOUT + Duration::from_secs(5))
            .map_err(|_| DebugError::Timeout("session".to_owned()))?
    }
}

impl Drop for DebugSession {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

struct Live {
    process: RunningProcess,
    _private: PrivateDir,
    connections: HashMap<u32, Arc<Connection>>,
    next_connection: u32,
    port: u16,
    incoming_tx: Sender<Incoming>,
    incoming: Receiver<Incoming>,
    breakpoints: Vec<DebugBreakpoint>,
    /// Breakpoint ids the adapter assigned, per connection and path.
    verified: BTreeMap<(u32, String, u32), (bool, Option<String>)>,
    threads: BTreeMap<String, String>,
    stop: Option<DebugStop>,
    status: DebugStatus,
    exit_code: Option<i64>,
    message: Option<String>,
    label: String,
    configured: HashMap<u32, bool>,
    root: u32,
}

fn run_session(
    options: SessionOptions,
    commands: Receiver<Command>,
    ready: Sender<Result<(), DebugError>>,
    snapshot: Arc<Mutex<DebugSnapshot>>,
    on_event: impl Fn(DebugEvent) + Send + 'static,
) {
    let mut live = match start_adapter(&options) {
        Ok(live) => live,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    if let Err(error) = configure_root(&mut live, &options, &on_event) {
        let _ = live.process.stop(STOP_GRACE);
        let _ = ready.send(Err(error));
        return;
    }
    let _ = ready.send(Ok(()));
    publish(&live, &snapshot, &on_event);

    loop {
        match commands.recv_timeout(Duration::from_millis(50)) {
            Ok(command) => {
                let stop = matches!(command, Command::Stop(_));
                handle_command(&mut live, command);
                publish(&live, &snapshot, &on_event);
                if stop {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                let (reply, _) = mpsc::channel();
                handle_command(&mut live, Command::Stop(reply));
                break;
            }
        }
        while let Ok(message) = live.incoming.try_recv() {
            handle_incoming(&mut live, message, &on_event);
            publish(&live, &snapshot, &on_event);
        }
        if live.status != DebugStatus::Ended && live.process.is_running().ok() == Some(false) {
            live.status = DebugStatus::Ended;
            live.message = Some("The debugger exited.".to_owned());
            publish(&live, &snapshot, &on_event);
        }
        if live.status == DebugStatus::Ended {
            // The program finished on its own. Stop the adapter group so it
            // does not stay behind after the session ends.
            let _ = live.process.stop(STOP_GRACE);
            break;
        }
    }
    if live.status != DebugStatus::Ended {
        let _ = live.process.stop(STOP_GRACE);
    }
}

fn start_adapter(options: &SessionOptions) -> Result<Live, DebugError> {
    let private = PrivateDir::create()?;
    let session_id = SessionId::generate();
    let mut env = BTreeMap::new();
    env.insert("TMPDIR".to_owned(), private.path().display().to_string());
    env.insert("TMP".to_owned(), private.path().display().to_string());
    env.insert("TEMP".to_owned(), private.path().display().to_string());
    let require = format!(
        "--require {}",
        shell_quote(&private.guard_script().display().to_string())
    );
    let existing = std::env::var("NODE_OPTIONS").unwrap_or_default();
    env.insert(
        "NODE_OPTIONS".to_owned(),
        if existing.is_empty() {
            require
        } else {
            format!("{existing} {require}")
        },
    );
    // The adapter must not inherit a debugger flag meant for Elucid itself.
    env.insert("NODE_DEBUG".to_owned(), String::new());

    let spec = ProcessSpec {
        program: options.node.program.display().to_string(),
        args: vec![
            options.adapter.display().to_string(),
            "0".to_owned(),
            "127.0.0.1".to_owned(),
        ],
        cwd: options.target.cwd.clone(),
        env,
    };
    let mut process = start_process(&spec, &session_id, &options.data_dir)
        .map_err(|error| DebugError::Start(error.to_string()))?;
    let port = match wait_for_port(&mut process) {
        Ok(port) => port,
        Err(error) => {
            let _ = process.stop(STOP_GRACE);
            return Err(error);
        }
    };
    let (incoming_tx, incoming_rx) = mpsc::channel();
    let connection = connect(0, port, incoming_tx.clone())?;
    let mut connections = HashMap::new();
    connections.insert(0, connection);
    Ok(Live {
        process,
        _private: private,
        connections,
        next_connection: 1,
        port,
        incoming_tx,
        incoming: incoming_rx,
        breakpoints: options.breakpoints.clone(),
        verified: BTreeMap::new(),
        threads: BTreeMap::new(),
        stop: None,
        status: DebugStatus::Starting,
        exit_code: None,
        message: None,
        label: options.target.label.clone(),
        configured: HashMap::new(),
        root: 0,
    })
}

fn wait_for_port(process: &mut RunningProcess) -> Result<u16, DebugError> {
    let deadline = Instant::now() + START_TIMEOUT;
    while Instant::now() < deadline {
        for line in process.logs() {
            if let Some(port) = parse_listen_line(&line) {
                return Ok(port);
            }
        }
        if process.is_running().ok() == Some(false) {
            let tail = process.logs().join("\n");
            return Err(DebugError::Start(format!(
                "the debug adapter exited before it started listening. {tail}"
            )));
        }
        thread::sleep(Duration::from_millis(20));
    }
    let tail = process.logs().join("\n");
    Err(DebugError::Start(format!(
        "the debug adapter did not start listening. {tail}"
    )))
}

fn parse_listen_line(line: &str) -> Option<u16> {
    let marker = "listening at ";
    let rest = line.split(marker).nth(1)?;
    let address = rest.trim();
    let (host, port) = address.rsplit_once(':')?;
    if host != "127.0.0.1" && host != "localhost" {
        return None;
    }
    port.parse().ok()
}

fn connect(id: u32, port: u16, incoming: Sender<Incoming>) -> Result<Arc<Connection>, DebugError> {
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
    let stream = TcpStream::connect_timeout(&address.into(), Duration::from_secs(5))?;
    stream.set_nodelay(true)?;
    let reader = stream.try_clone()?;
    Ok(Connection::from_halves(id, reader, stream, incoming))
}

fn configure_root(
    live: &mut Live,
    options: &SessionOptions,
    on_event: &dyn Fn(DebugEvent),
) -> Result<(), DebugError> {
    let root = live
        .connections
        .get(&live.root)
        .cloned()
        .ok_or(DebugError::Ended)?;
    initialize(&root)?;
    let mut configuration = options.target.configuration.clone();
    configuration["type"] = json!("pwa-node");
    configuration["request"] = json!("launch");
    if options.stop_on_entry {
        configuration["stopOnEntry"] = json!(true);
    }
    // js-debug answers launch only after configurationDone, so the request
    // is sent and the answer is collected by the reader later. Waiting here
    // would deadlock. The reader completes it; a failure shows up as the
    // session ending.
    let launch = Arc::clone(&root);
    thread::spawn(move || {
        let _ = launch.request("launch", configuration, Duration::from_secs(60));
    });
    wait_until_configured(live, live.root, on_event)
}

fn initialize(connection: &Connection) -> Result<(), DebugError> {
    connection.request(
        "initialize",
        json!({
            "clientID": "elucid",
            "clientName": "Elucid",
            "adapterID": "pwa-node",
            "pathFormat": "path",
            "linesStartAt1": true,
            "columnsStartAt1": true,
            "supportsVariableType": true,
            "supportsStartDebuggingRequest": true,
            "supportsRunInTerminalRequest": false,
        }),
        REQUEST_TIMEOUT,
    )?;
    Ok(())
}

fn wait_until_configured(
    live: &mut Live,
    connection: u32,
    on_event: &dyn Fn(DebugEvent),
) -> Result<(), DebugError> {
    let deadline = Instant::now() + START_TIMEOUT;
    while Instant::now() < deadline {
        match live.incoming.recv_timeout(Duration::from_millis(50)) {
            Ok(message) => {
                handle_incoming(live, message, on_event);
                if live.configured.get(&connection) == Some(&true) {
                    return Ok(());
                }
                if live.status == DebugStatus::Ended {
                    return Err(DebugError::Start(live.message.clone().unwrap_or_else(
                        || "the debug session ended while starting".to_owned(),
                    )));
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(DebugError::Ended),
        }
    }
    Err(DebugError::Start(
        "the debugger did not finish starting".to_owned(),
    ))
}

fn handle_incoming(live: &mut Live, message: Incoming, on_event: &dyn Fn(DebugEvent)) {
    match message {
        Incoming::Event {
            connection,
            event,
            body,
        } => handle_event(live, connection, &event, &body, on_event),
        Incoming::ReverseRequest {
            connection,
            seq,
            command,
            arguments,
        } => handle_reverse(live, connection, seq, &command, arguments),
        Incoming::Closed { connection } => {
            live.connections.remove(&connection);
            if connection == live.root && live.status != DebugStatus::Ended {
                live.status = DebugStatus::Ended;
                if live.message.is_none() {
                    live.message = Some("The debug session ended.".to_owned());
                }
            }
        }
    }
}

fn handle_event(
    live: &mut Live,
    connection: u32,
    event: &str,
    body: &Value,
    on_event: &dyn Fn(DebugEvent),
) {
    match event {
        "initialized" => {
            if let Err(error) = send_configuration(live, connection) {
                live.message = Some(error.to_string());
            }
        }
        "output" => {
            let category = body
                .get("category")
                .and_then(Value::as_str)
                .unwrap_or("console");
            if category == "telemetry" {
                return;
            }
            let mut text = body
                .get("output")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            if text.len() > OUTPUT_LIMIT {
                text.truncate(OUTPUT_LIMIT);
                text.push_str("\n… output truncated\n");
            }
            if !text.is_empty() {
                on_event(DebugEvent::Output {
                    output: DebugOutput {
                        category: category.to_owned(),
                        text,
                    },
                });
            }
        }
        "thread" => {
            let Some(thread_id) = body.get("threadId").and_then(Value::as_i64) else {
                return;
            };
            let id = qualify(connection, thread_id);
            match body.get("reason").and_then(Value::as_str) {
                Some("exited") => {
                    live.threads.remove(&id);
                }
                _ => {
                    live.threads
                        .entry(id)
                        .or_insert_with(|| format!("Thread {thread_id}"));
                }
            }
        }
        "stopped" => {
            let thread_id = body.get("threadId").and_then(Value::as_i64).unwrap_or(0);
            let id = qualify(connection, thread_id);
            live.threads
                .entry(id.clone())
                .or_insert_with(|| format!("Thread {thread_id}"));
            live.status = DebugStatus::Stopped;
            live.stop = Some(DebugStop {
                thread_id: id,
                reason: body
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("stopped")
                    .to_owned(),
                description: body
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            });
        }
        "continued" => {
            if live.status == DebugStatus::Stopped {
                live.status = DebugStatus::Running;
                live.stop = None;
            }
        }
        "breakpoint" => {
            if let Some(breakpoint) = body.get("breakpoint") {
                note_breakpoint(live, connection, breakpoint);
            }
        }
        "exited" => {
            live.exit_code = body.get("exitCode").and_then(Value::as_i64);
        }
        "terminated" if connection == live.root || live.connections.len() <= 1 => {
            live.status = DebugStatus::Ended;
            live.stop = None;
        }
        _ => {}
    }
}

fn send_configuration(live: &mut Live, connection: u32) -> Result<(), DebugError> {
    let client = live
        .connections
        .get(&connection)
        .cloned()
        .ok_or(DebugError::Ended)?;
    let mut by_path: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    for breakpoint in &live.breakpoints {
        by_path
            .entry(breakpoint.path.clone())
            .or_default()
            .push(breakpoint.line);
    }
    for (path, lines) in by_path {
        let response = client.request(
            "setBreakpoints",
            json!({
                "source": { "path": path },
                "breakpoints": lines.iter().map(|line| json!({ "line": line })).collect::<Vec<_>>(),
            }),
            REQUEST_TIMEOUT,
        )?;
        if let Some(items) = response.get("breakpoints").and_then(Value::as_array) {
            for (line, item) in lines.iter().zip(items) {
                let verified = item
                    .get("verified")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let message = item
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                live.verified
                    .insert((connection, path.clone(), *line), (verified, message));
            }
        }
    }
    client.request(
        "setExceptionBreakpoints",
        json!({ "filters": [] }),
        REQUEST_TIMEOUT,
    )?;
    client.request("configurationDone", json!({}), REQUEST_TIMEOUT)?;
    live.configured.insert(connection, true);
    if live.status == DebugStatus::Starting {
        live.status = DebugStatus::Running;
    }
    Ok(())
}

fn note_breakpoint(live: &mut Live, connection: u32, breakpoint: &Value) {
    let Some(path) = breakpoint
        .get("source")
        .and_then(|source| source.get("path"))
        .and_then(Value::as_str)
    else {
        return;
    };
    let Some(line) = breakpoint.get("line").and_then(Value::as_u64) else {
        return;
    };
    let verified = breakpoint
        .get("verified")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let message = breakpoint
        .get("message")
        .and_then(Value::as_str)
        .map(str::to_owned);
    live.verified.insert(
        (connection, path.to_owned(), line as u32),
        (verified, message),
    );
}

fn handle_reverse(live: &mut Live, connection: u32, seq: i64, command: &str, arguments: Value) {
    let Some(parent) = live.connections.get(&connection).cloned() else {
        return;
    };
    if command != "startDebugging" {
        parent.respond(
            seq,
            command,
            false,
            Some("Elucid does not support this request."),
        );
        return;
    }
    let configuration = arguments
        .get("configuration")
        .cloned()
        .unwrap_or(Value::Null);
    match open_child(live, configuration) {
        Ok(()) => parent.respond(seq, command, true, None),
        Err(error) => parent.respond(seq, command, false, Some(&error.to_string())),
    }
}

fn open_child(live: &mut Live, mut configuration: Value) -> Result<(), DebugError> {
    let id = live.next_connection;
    live.next_connection += 1;
    let connection = connect(id, live.port, live.incoming_tx.clone())?;
    live.connections.insert(id, Arc::clone(&connection));
    initialize(&connection)?;
    if configuration.get("type").is_none() {
        configuration["type"] = json!("pwa-node");
    }
    let request = configuration
        .get("request")
        .and_then(Value::as_str)
        .unwrap_or("launch")
        .to_owned();
    configuration["request"] = json!(request);
    // The child answers launch only after its own configurationDone, which
    // the session sends when the child's `initialized` event arrives.
    thread::spawn(move || {
        let _ = connection.request(&request, configuration, Duration::from_secs(60));
    });
    Ok(())
}

fn handle_command(live: &mut Live, command: Command) {
    match command {
        Command::Continue(reply) => {
            let _ = reply.send(control(live, "continue"));
        }
        Command::Pause(reply) => {
            let _ = reply.send(control(live, "pause"));
        }
        Command::Step(step, reply) => {
            let command = match step {
                DebugStep::Over => "next",
                DebugStep::Into => "stepIn",
                DebugStep::Out => "stepOut",
            };
            let _ = reply.send(control(live, command));
        }
        Command::SetBreakpoints(breakpoints, reply) => {
            let _ = reply.send(replace_breakpoints(live, breakpoints));
        }
        Command::Stack(thread_id, reply) => {
            let _ = reply.send(stack_trace(live, &thread_id));
        }
        Command::Scopes(frame_id, reply) => {
            let _ = reply.send(scopes(live, &frame_id));
        }
        Command::Variables(reference, reply) => {
            let _ = reply.send(variables(live, &reference));
        }
        Command::Stop(reply) => {
            let _ = reply.send(stop_live(live));
        }
    }
}

fn control(live: &mut Live, command: &str) -> Result<(), DebugError> {
    let thread = live
        .stop
        .as_ref()
        .map(|stop| stop.thread_id.clone())
        .or_else(|| live.threads.keys().next().cloned())
        .ok_or_else(|| DebugError::Unsupported("No thread is available to control.".to_owned()))?;
    let (connection, thread_id) = split_id(&thread)?;
    let client = live
        .connections
        .get(&connection)
        .cloned()
        .ok_or(DebugError::Ended)?;
    client.request(command, json!({ "threadId": thread_id }), REQUEST_TIMEOUT)?;
    if command != "pause" {
        live.status = DebugStatus::Running;
        live.stop = None;
    }
    Ok(())
}

fn replace_breakpoints(
    live: &mut Live,
    breakpoints: Vec<DebugBreakpoint>,
) -> Result<(), DebugError> {
    live.breakpoints = breakpoints;
    live.verified.clear();
    let ids: Vec<u32> = live.connections.keys().copied().collect();
    for id in ids {
        if live.configured.get(&id) == Some(&true) {
            send_configuration_breakpoints(live, id)?;
        }
    }
    Ok(())
}

fn send_configuration_breakpoints(live: &mut Live, connection: u32) -> Result<(), DebugError> {
    let client = live
        .connections
        .get(&connection)
        .cloned()
        .ok_or(DebugError::Ended)?;
    let mut by_path: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    for breakpoint in &live.breakpoints {
        by_path
            .entry(breakpoint.path.clone())
            .or_default()
            .push(breakpoint.line);
    }
    // Paths that lost their last breakpoint still need an empty list, or the
    // adapter keeps the old ones.
    for path in live
        .verified
        .keys()
        .filter(|(id, _, _)| *id == connection)
        .map(|(_, path, _)| path.clone())
        .collect::<Vec<_>>()
    {
        by_path.entry(path).or_default();
    }
    for (path, lines) in by_path {
        let response = client.request(
            "setBreakpoints",
            json!({
                "source": { "path": path },
                "breakpoints": lines.iter().map(|line| json!({ "line": line })).collect::<Vec<_>>(),
            }),
            REQUEST_TIMEOUT,
        )?;
        if let Some(items) = response.get("breakpoints").and_then(Value::as_array) {
            for (line, item) in lines.iter().zip(items) {
                live.verified.insert(
                    (connection, path.clone(), *line),
                    (
                        item.get("verified")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        item.get("message")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                    ),
                );
            }
        }
    }
    Ok(())
}

fn stack_trace(live: &Live, thread_id: &str) -> Result<Vec<DebugFrame>, DebugError> {
    let (connection, thread) = split_id(thread_id)?;
    let client = live
        .connections
        .get(&connection)
        .cloned()
        .ok_or(DebugError::Ended)?;
    let body = client.request(
        "stackTrace",
        json!({ "threadId": thread, "startFrame": 0, "levels": 40 }),
        REQUEST_TIMEOUT,
    )?;
    let frames = body
        .get("stackFrames")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(frames
        .iter()
        .filter_map(|frame| {
            let id = frame.get("id").and_then(Value::as_i64)?;
            Some(DebugFrame {
                id: qualify(connection, id),
                name: frame
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                path: frame
                    .get("source")
                    .and_then(|source| source.get("path"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                line: frame.get("line").and_then(Value::as_u64).unwrap_or(0) as u32,
                column: frame.get("column").and_then(Value::as_u64).unwrap_or(0) as u32,
            })
        })
        .collect())
}

fn scopes(live: &Live, frame_id: &str) -> Result<Vec<DebugScope>, DebugError> {
    let (connection, frame) = split_id(frame_id)?;
    let client = live
        .connections
        .get(&connection)
        .cloned()
        .ok_or(DebugError::Ended)?;
    let body = client.request("scopes", json!({ "frameId": frame }), REQUEST_TIMEOUT)?;
    let scopes = body
        .get("scopes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(scopes
        .iter()
        .filter_map(|scope| {
            let reference = scope.get("variablesReference").and_then(Value::as_i64)?;
            if reference == 0 {
                return None;
            }
            Some(DebugScope {
                name: scope
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                reference: qualify(connection, reference),
                expensive: scope
                    .get("expensive")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            })
        })
        .collect())
}

fn variables(live: &Live, reference: &str) -> Result<Vec<DebugVariable>, DebugError> {
    let (connection, reference) = split_id(reference)?;
    let client = live
        .connections
        .get(&connection)
        .cloned()
        .ok_or(DebugError::Ended)?;
    let body = client.request(
        "variables",
        json!({ "variablesReference": reference }),
        REQUEST_TIMEOUT,
    )?;
    let variables = body
        .get("variables")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(variables
        .iter()
        .map(|variable| {
            let child = variable
                .get("variablesReference")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            DebugVariable {
                name: variable
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                value: variable
                    .get("value")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                kind: variable
                    .get("type")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                reference: (child != 0).then(|| qualify(connection, child)),
            }
        })
        .collect())
}

fn stop_live(live: &mut Live) -> Result<(), DebugError> {
    if let Some(root) = live.connections.get(&live.root).cloned() {
        let disconnect = Arc::clone(&root);
        thread::spawn(move || {
            let _ = disconnect.request(
                "disconnect",
                json!({ "terminateDebuggee": true }),
                Duration::from_secs(3),
            );
        });
    }
    let deadline = Instant::now() + STOP_GRACE;
    while Instant::now() < deadline {
        if live.process.is_running().ok() == Some(false) {
            break;
        }
        let _ = live.incoming.recv_timeout(Duration::from_millis(50));
    }
    live.process
        .stop(STOP_GRACE)
        .map_err(|error| DebugError::Start(error.to_string()))?;
    live.status = DebugStatus::Ended;
    live.stop = None;
    live.connections.clear();
    Ok(())
}

fn publish(live: &Live, snapshot: &Arc<Mutex<DebugSnapshot>>, on_event: &dyn Fn(DebugEvent)) {
    let next = snapshot_of(live);
    let mut current = snapshot.lock().unwrap_or_else(|error| error.into_inner());
    let changed = serde_json::to_value(&*current).ok() != serde_json::to_value(&next).ok();
    *current = next.clone();
    drop(current);
    if changed {
        on_event(DebugEvent::State { snapshot: next });
    }
}

fn snapshot_of(live: &Live) -> DebugSnapshot {
    let mut breakpoints: BTreeMap<(String, u32), DebugBreakpointState> = BTreeMap::new();
    for breakpoint in &live.breakpoints {
        breakpoints.insert(
            (breakpoint.path.clone(), breakpoint.line),
            DebugBreakpointState {
                path: breakpoint.path.clone(),
                line: breakpoint.line,
                verified: false,
                message: None,
            },
        );
    }
    for ((_, path, line), (verified, message)) in &live.verified {
        let entry = breakpoints
            .entry((path.clone(), *line))
            .or_insert(DebugBreakpointState {
                path: path.clone(),
                line: *line,
                verified: false,
                message: None,
            });
        if *verified {
            entry.verified = true;
            entry.message = None;
        } else if entry.message.is_none() {
            entry.message = message.clone();
        }
    }
    DebugSnapshot {
        status: live.status,
        label: live.label.clone(),
        threads: live
            .threads
            .iter()
            .map(|(id, name)| DebugThread {
                id: id.clone(),
                name: name.clone(),
            })
            .collect(),
        stop: live.stop.clone(),
        breakpoints: breakpoints.into_values().collect(),
        exit_code: live.exit_code,
        message: live.message.clone(),
    }
}

fn qualify(connection: u32, id: i64) -> String {
    format!("{connection}:{id}")
}

fn split_id(value: &str) -> Result<(u32, i64), DebugError> {
    let (connection, id) = value.split_once(':').ok_or_else(|| {
        DebugError::Unsupported("The debugger reference is not valid.".to_owned())
    })?;
    let connection = connection
        .parse()
        .map_err(|_| DebugError::Unsupported("The debugger reference is not valid.".to_owned()))?;
    let id = id
        .parse()
        .map_err(|_| DebugError::Unsupported("The debugger reference is not valid.".to_owned()))?;
    Ok((connection, id))
}

fn shell_quote(value: &str) -> String {
    if value
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || "/._-:\\".contains(character))
    {
        value.to_owned()
    } else {
        format!("\"{}\"", value.replace('"', ""))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_adapter_must_report_a_loopback_listener() {
        assert_eq!(
            parse_listen_line("Debug server listening at 127.0.0.1:8123"),
            Some(8123)
        );
        assert_eq!(
            parse_listen_line("Debug server listening at 0.0.0.0:8123"),
            None
        );
        assert_eq!(parse_listen_line("something else"), None);
    }

    #[test]
    fn references_carry_the_connection_they_belong_to() {
        assert_eq!(split_id("2:15").unwrap(), (2, 15));
        assert!(split_id("15").is_err());
    }
}
