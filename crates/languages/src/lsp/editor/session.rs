use super::capabilities::initialize_capabilities;
use super::limits::{EditorLimits, EditorTimeouts};
use crate::lsp::protocol::{read_message, write_message};
use crate::lsp::rpc::{MessageClass, ServerRequestPolicy, classify_message, server_request_result};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct EditorSessionStart {
    pub command: Vec<String>,
    pub root: PathBuf,
    pub limits: EditorLimits,
    pub timeouts: EditorTimeouts,
}

impl EditorSessionStart {
    pub fn new(command: Vec<String>, root: impl Into<PathBuf>) -> Self {
        Self {
            command,
            root: root.into(),
            limits: EditorLimits::default(),
            timeouts: EditorTimeouts::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum EditorSessionCommand {
    Initialize {
        params: Value,
    },
    Notify {
        method: String,
        params: Value,
    },
    Request {
        request_id: u64,
        method: String,
        params: Value,
    },
    Cancel {
        request_id: u64,
    },
    Shutdown,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EditorSessionEvent {
    Ready {
        server_info: Value,
        capabilities: Value,
    },
    Response {
        request_id: u64,
        result: Option<Value>,
        error: Option<Value>,
    },
    Notification(Value),
    Error(String),
    Closed,
}

enum ReaderEvent {
    Message(Value),
    Protocol(String),
    Closed,
}

struct Pending {
    request_id: u64,
    method: String,
    deadline: Instant,
}

pub struct EditorSession {
    child: Child,
    process_group: u32,
    command_tx: SyncSender<EditorSessionCommand>,
    reader_thread: Option<JoinHandle<()>>,
    writer_thread: Option<JoinHandle<()>>,
    actor_thread: Option<JoinHandle<()>>,
}

impl EditorSession {
    pub fn start(
        start: EditorSessionStart,
    ) -> Result<(Self, Receiver<EditorSessionEvent>), String> {
        if start.command.is_empty() {
            return Err("editor session command must not be empty".to_owned());
        }
        if start.limits.command_queue == 0
            || start.limits.event_queue == 0
            || start.limits.io_queue == 0
            || start.limits.max_pending_requests == 0
        {
            return Err("editor session queue limits must be non-zero".to_owned());
        }
        let root = start.root.canonicalize().map_err(|error| {
            format!(
                "could not resolve editor root {}: {error}",
                start.root.display()
            )
        })?;
        let program = &start.command[0];
        let mut process = Command::new(program);
        process
            .args(&start.command[1..])
            .current_dir(&root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            process.process_group(0);
        }
        let mut child = process.spawn().map_err(|error| {
            format!("could not start editor language server {program}: {error}")
        })?;
        let process_group = child.id();
        let stdin = child.stdin.take().ok_or_else(|| {
            terminate_child(&mut child, process_group);
            "editor language server stdin is unavailable".to_owned()
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            terminate_child(&mut child, process_group);
            "editor language server stdout is unavailable".to_owned()
        })?;
        // Drain stderr so a noisy server cannot block on a full pipe.
        if let Some(stderr) = child.stderr.take() {
            thread::spawn(move || {
                let mut buffer = [0_u8; 8192];
                let mut reader = stderr;
                while std::io::Read::read(&mut reader, &mut buffer).unwrap_or(0) > 0 {}
            });
        }

        let (command_tx, command_rx) = sync_channel(start.limits.command_queue);
        let (event_tx, event_rx) = sync_channel(start.limits.event_queue);
        let (outgoing_tx, outgoing_rx) = sync_channel(start.limits.io_queue);
        let (reader_tx, reader_rx) = sync_channel(start.limits.io_queue);
        let reader_thread = spawn_reader(stdout, reader_tx.clone(), start.limits.max_message_bytes);
        let writer_thread = spawn_writer(stdin, outgoing_rx, reader_tx.clone());
        let actor_thread = spawn_actor(
            command_rx,
            reader_rx,
            outgoing_tx,
            event_tx,
            start.limits,
            start.timeouts,
        );
        Ok((
            Self {
                child,
                process_group,
                command_tx,
                reader_thread: Some(reader_thread),
                writer_thread: Some(writer_thread),
                actor_thread: Some(actor_thread),
            },
            event_rx,
        ))
    }

    pub fn send(&self, command: EditorSessionCommand) -> Result<(), String> {
        self.command_tx
            .try_send(command)
            .map_err(|error| match error {
                TrySendError::Full(_) => "editor session command queue is full".to_owned(),
                TrySendError::Disconnected(_) => "editor session is closed".to_owned(),
            })
    }

    pub fn shutdown(mut self) {
        let _ = self.send(EditorSessionCommand::Shutdown);
        self.terminate();
    }

    fn terminate(&mut self) {
        terminate_child(&mut self.child, self.process_group);
        if let Some(handle) = self.reader_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.writer_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.actor_thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for EditorSession {
    fn drop(&mut self) {
        self.terminate();
    }
}

fn spawn_reader(
    stdout: ChildStdout,
    sender: SyncSender<ReaderEvent>,
    max_message_bytes: usize,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut reader = std::io::BufReader::new(stdout);
        loop {
            match read_message(&mut reader, max_message_bytes) {
                Ok(Some(message)) => {
                    if sender.send(ReaderEvent::Message(message)).is_err() {
                        return;
                    }
                }
                Ok(None) => {
                    let _ = sender.send(ReaderEvent::Closed);
                    return;
                }
                Err(error) => {
                    let _ = sender.send(ReaderEvent::Protocol(error.to_string()));
                    return;
                }
            }
        }
    })
}

fn spawn_writer(
    stdin: ChildStdin,
    receiver: Receiver<Value>,
    events: SyncSender<ReaderEvent>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut writer = stdin;
        while let Ok(message) = receiver.recv() {
            if let Err(error) = write_message(&mut writer, &message) {
                let _ = events.send(ReaderEvent::Protocol(error.to_string()));
                return;
            }
        }
    })
}

fn spawn_actor(
    commands: Receiver<EditorSessionCommand>,
    reader: Receiver<ReaderEvent>,
    outgoing: SyncSender<Value>,
    events: SyncSender<EditorSessionEvent>,
    limits: EditorLimits,
    timeouts: EditorTimeouts,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut actor = Actor {
            commands,
            reader,
            outgoing,
            events,
            limits,
            timeouts,
            next_id: 1_i64,
            pending: BTreeMap::new(),
            notifications: 0,
            closed: false,
        };
        actor.run();
    })
}

struct Actor {
    commands: Receiver<EditorSessionCommand>,
    reader: Receiver<ReaderEvent>,
    outgoing: SyncSender<Value>,
    events: SyncSender<EditorSessionEvent>,
    limits: EditorLimits,
    timeouts: EditorTimeouts,
    next_id: i64,
    pending: BTreeMap<i64, Pending>,
    notifications: usize,
    closed: bool,
}

impl Actor {
    fn run(&mut self) {
        while !self.closed {
            while let Ok(event) = self.reader.try_recv() {
                self.handle_reader(event);
                if self.closed {
                    return;
                }
            }
            self.expire_requests();
            match self.commands.recv_timeout(Duration::from_millis(20)) {
                Ok(command) => self.handle_command(command),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn handle_command(&mut self, command: EditorSessionCommand) {
        match command {
            EditorSessionCommand::Initialize { params } => {
                self.send_request(0, "initialize", params, self.timeouts.initialize);
            }
            EditorSessionCommand::Notify { method, params } => {
                if self.notifications >= self.limits.max_queued_notifications {
                    self.error("editor session notification queue is full");
                    return;
                }
                self.notifications += 1;
                if self
                    .outgoing
                    .try_send(json!({
                        "jsonrpc":"2.0", "method":method, "params":params
                    }))
                    .is_err()
                {
                    self.error("editor session I/O queue is full");
                }
            }
            EditorSessionCommand::Request {
                request_id,
                method,
                params,
            } => {
                if self
                    .pending
                    .values()
                    .any(|pending| pending.request_id == request_id)
                {
                    self.error(format!("editor request id {request_id} is already pending"));
                    return;
                }
                self.send_request(request_id, &method, params, self.timeouts.request);
            }
            EditorSessionCommand::Cancel { request_id } => {
                let Some((id, _)) = self
                    .pending
                    .iter()
                    .find(|(_, pending)| pending.request_id == request_id)
                    .map(|(id, pending)| (*id, pending.method.clone()))
                else {
                    return;
                };
                self.pending.remove(&id);
                let _ = self.outgoing.try_send(json!({
                    "jsonrpc":"2.0", "method":"$/cancelRequest", "params":{"id":id}
                }));
                let _ = self.events.try_send(EditorSessionEvent::Response {
                    request_id,
                    result: None,
                    error: Some(json!({"code":-32800,"message":"cancelled"})),
                });
            }
            EditorSessionCommand::Shutdown => {
                self.send_request(u64::MAX, "shutdown", Value::Null, self.timeouts.shutdown);
                let _ = self.outgoing.try_send(json!({
                    "jsonrpc":"2.0", "method":"exit", "params":Value::Null
                }));
                self.closed = true;
            }
        }
    }

    fn send_request(&mut self, request_id: u64, method: &str, params: Value, timeout: Duration) {
        if self.pending.len() >= self.limits.max_pending_requests {
            self.error("editor session pending request limit reached");
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.pending.insert(
            id,
            Pending {
                request_id,
                method: method.to_owned(),
                deadline: Instant::now() + timeout,
            },
        );
        if self
            .outgoing
            .try_send(json!({
                "jsonrpc":"2.0", "id":id, "method":method, "params":params
            }))
            .is_err()
        {
            self.pending.remove(&id);
            self.error("editor session I/O queue is full");
        }
    }

    fn handle_reader(&mut self, event: ReaderEvent) {
        match event {
            ReaderEvent::Protocol(error) => {
                self.error(error);
                self.closed = true;
            }
            ReaderEvent::Closed => {
                let _ = self.events.try_send(EditorSessionEvent::Closed);
                self.closed = true;
            }
            ReaderEvent::Message(message) => self.handle_message(message),
        }
    }

    fn handle_message(&mut self, message: Value) {
        match classify_message(&message) {
            Ok(MessageClass::Request) => {
                let method = message["method"].as_str().unwrap_or_default();
                let id = message["id"].clone();
                let response =
                    match server_request_result(method, &json!([]), ServerRequestPolicy::Editor) {
                        Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
                        Err((code, error)) => json!({
                            "jsonrpc":"2.0", "id":id,
                            "error":{"code":code,"message":error}
                        }),
                    };
                if self.outgoing.try_send(response).is_err() {
                    self.error("editor session I/O queue is full while answering a server request");
                }
            }
            Ok(MessageClass::Notification) => {
                let _ = self
                    .events
                    .try_send(EditorSessionEvent::Notification(message));
            }
            Ok(MessageClass::Response) => {
                let Some(id) = message["id"].as_i64() else {
                    return;
                };
                let Some(pending) = self.pending.remove(&id) else {
                    // Late, stale and unknown responses are harmless.
                    return;
                };
                let result = message.get("result").cloned();
                let error = message.get("error").cloned();
                if pending.method == "initialize" {
                    if let Some(error) = error {
                        self.error(format!("editor initialize failed: {error}"));
                        self.closed = true;
                        return;
                    }
                    let (server_info, capabilities) =
                        initialize_capabilities(result.as_ref().unwrap_or(&Value::Null));
                    let _ = self.events.try_send(EditorSessionEvent::Ready {
                        server_info,
                        capabilities,
                    });
                } else {
                    let _ = self.events.try_send(EditorSessionEvent::Response {
                        request_id: pending.request_id,
                        result,
                        error,
                    });
                }
            }
            Ok(MessageClass::Batch(items)) => {
                for item in items {
                    self.handle_message(item);
                }
            }
            Err(error) => self.error(error),
        }
    }

    fn expire_requests(&mut self) {
        let now = Instant::now();
        let expired = self
            .pending
            .iter()
            .filter(|(_, pending)| pending.deadline <= now)
            .map(|(id, pending)| (*id, pending.request_id, pending.method.clone()))
            .collect::<Vec<_>>();
        for (id, request_id, method) in expired {
            self.pending.remove(&id);
            if method == "initialize" {
                self.error("editor initialize timed out");
                self.closed = true;
            } else {
                let _ = self.events.try_send(EditorSessionEvent::Response {
                    request_id,
                    result: None,
                    error: Some(json!({"code":-32801,"message":"request timed out"})),
                });
            }
        }
    }

    fn error(&self, message: impl Into<String>) {
        let _ = self
            .events
            .try_send(EditorSessionEvent::Error(message.into()));
    }
}

fn terminate_child(child: &mut Child, process_group: u32) {
    #[cfg(unix)]
    {
        use nix::sys::signal::{Signal, killpg};
        use nix::unistd::Pid;
        let _ = killpg(Pid::from_raw(process_group as i32), Signal::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_start_validates_empty_commands_and_queues() {
        let error = EditorSession::start(EditorSessionStart::new(Vec::new(), std::env::temp_dir()))
            .err()
            .unwrap();
        assert!(error.contains("must not be empty"));
    }
}
