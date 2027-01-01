//! One DAP connection to the adapter: a reader thread, pending requests and
//! a writer. Incoming events and reverse requests go to the session.

use crate::DebugError;
use crate::protocol::{read_message, write_message};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufReader, Read, Write};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub enum Incoming {
    Event {
        connection: u32,
        event: String,
        body: Value,
    },
    ReverseRequest {
        connection: u32,
        seq: i64,
        command: String,
        arguments: Value,
    },
    Closed {
        connection: u32,
    },
}

type Pending = Arc<Mutex<HashMap<i64, Sender<Result<Value, String>>>>>;

pub struct Connection {
    writer: Mutex<Box<dyn Write + Send>>,
    seq: AtomicI64,
    pending: Pending,
}

impl Connection {
    pub fn from_halves(
        id: u32,
        reader: impl Read + Send + 'static,
        writer: impl Write + Send + 'static,
        incoming: Sender<Incoming>,
    ) -> Arc<Self> {
        let connection = Arc::new(Self {
            writer: Mutex::new(Box::new(writer)),
            seq: AtomicI64::new(1),
            pending: Arc::new(Mutex::new(HashMap::new())),
        });
        let pending = Arc::clone(&connection.pending);
        thread::spawn(move || read_loop(id, reader, pending, incoming));
        connection
    }

    pub fn request(
        &self,
        command: &str,
        arguments: Value,
        timeout: Duration,
    ) -> Result<Value, DebugError> {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = mpsc::channel();
        self.pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(seq, reply);
        let message = json!({
            "seq": seq,
            "type": "request",
            "command": command,
            "arguments": arguments,
        });
        if let Err(error) = self.send(&message) {
            self.pending
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .remove(&seq);
            return Err(error.into());
        }
        match answer.recv_timeout(timeout) {
            Ok(Ok(body)) => Ok(body),
            Ok(Err(message)) => Err(DebugError::Refused {
                command: command.to_owned(),
                message,
            }),
            Err(RecvTimeoutError::Timeout) => {
                self.pending
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .remove(&seq);
                Err(DebugError::Timeout(command.to_owned()))
            }
            Err(RecvTimeoutError::Disconnected) => Err(DebugError::Ended),
        }
    }

    /// Answer a reverse request. Failures are ignored: the adapter closing
    /// the connection is handled by the reader.
    pub fn respond(&self, request_seq: i64, command: &str, success: bool, message: Option<&str>) {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let mut response = json!({
            "seq": seq,
            "type": "response",
            "request_seq": request_seq,
            "command": command,
            "success": success,
        });
        if let Some(message) = message {
            response["message"] = json!(message);
        }
        let _ = self.send(&response);
    }

    fn send(&self, message: &Value) -> std::io::Result<()> {
        let mut writer = self
            .writer
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        write_message(&mut *writer, message)
    }
}

fn read_loop(id: u32, reader: impl Read, pending: Pending, incoming: Sender<Incoming>) {
    let mut reader = BufReader::new(reader);
    loop {
        match read_message(&mut reader) {
            Ok(Some(message)) => dispatch(id, message, &pending, &incoming),
            Ok(None) | Err(_) => break,
        }
    }
    let waiting: Vec<_> = pending
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .drain()
        .map(|(_, reply)| reply)
        .collect();
    for reply in waiting {
        let _ = reply.send(Err("the debug session has ended".to_owned()));
    }
    let _ = incoming.send(Incoming::Closed { connection: id });
}

fn dispatch(id: u32, message: Value, pending: &Pending, incoming: &Sender<Incoming>) {
    match message.get("type").and_then(Value::as_str) {
        Some("response") => {
            let Some(request_seq) = message.get("request_seq").and_then(Value::as_i64) else {
                return;
            };
            let reply = pending
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .remove(&request_seq);
            let Some(reply) = reply else { return };
            if message.get("success").and_then(Value::as_bool) == Some(true) {
                let _ = reply.send(Ok(message.get("body").cloned().unwrap_or(Value::Null)));
            } else {
                let text = message
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("the request failed")
                    .to_owned();
                let _ = reply.send(Err(text));
            }
        }
        Some("event") => {
            let event = message
                .get("event")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let body = message.get("body").cloned().unwrap_or(Value::Null);
            let _ = incoming.send(Incoming::Event {
                connection: id,
                event,
                body,
            });
        }
        Some("request") => {
            let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
            let command = message
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let arguments = message.get("arguments").cloned().unwrap_or(Value::Null);
            let _ = incoming.send(Incoming::ReverseRequest {
                connection: id,
                seq,
                command,
                arguments,
            });
        }
        _ => {}
    }
}
