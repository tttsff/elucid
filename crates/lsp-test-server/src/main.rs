//! A controlled, test-only LSP peer for the Engine language-provider tests.
//!
//! It speaks Content-Length framed JSON-RPC over stdin/stdout and implements
//! only the behavior needed by the deterministic fixture. It is never part of
//! the product or linked into the Tauri application.

use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::exit;

const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Full,
    Crash,
    Hang,
    NoReferences,
    OutsideDefinition,
    RequestEdit,
}

#[derive(Debug, Default)]
struct Config {
    mode: Option<Mode>,
    log_methods: Option<PathBuf>,
    root_log: Option<PathBuf>,
    request_edit_log: Option<PathBuf>,
}

fn main() {
    let config = match parse_args() {
        Ok(Some(config)) => config,
        Ok(None) => return,
        Err(message) => {
            eprintln!("{message}");
            exit(2);
        }
    };
    let mode = config.mode.unwrap_or(Mode::Full);
    if let Err(error) = run(mode, config) {
        eprintln!("engine-lsp-test-server: {error}");
        exit(1);
    }
}

fn parse_args() -> Result<Option<Config>, String> {
    let mut config = Config::default();
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--help" | "-h" => {
                println!(
                    "Usage: engine-lsp-test-server [--mode full|crash|hang|no-references|outside-definition|request-edit] [--log-methods PATH] [--root-log PATH] [--request-edit-log PATH]"
                );
                return Ok(None);
            }
            "--mode" => {
                let value = args.next().ok_or("--mode requires a value")?;
                config.mode = Some(match value.as_str() {
                    "full" => Mode::Full,
                    "crash" => Mode::Crash,
                    "hang" => Mode::Hang,
                    "no-references" => Mode::NoReferences,
                    "outside-definition" => Mode::OutsideDefinition,
                    "request-edit" => Mode::RequestEdit,
                    other => return Err(format!("unknown mode: {other}")),
                });
            }
            "--log-methods" => {
                config.log_methods = Some(PathBuf::from(
                    args.next().ok_or("--log-methods requires a path")?,
                ));
            }
            "--root-log" => {
                config.root_log = Some(PathBuf::from(
                    args.next().ok_or("--root-log requires a path")?,
                ));
            }
            "--request-edit-log" => {
                config.request_edit_log = Some(PathBuf::from(
                    args.next().ok_or("--request-edit-log requires a path")?,
                ));
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(Some(config))
}

fn run(mode: Mode, config: Config) -> Result<(), String> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();
    let mut edit_request_id: Option<Value> = None;
    let mut edit_request_sent = false;

    loop {
        let message = match read_message(&mut reader)? {
            Some(message) => message,
            None => return Ok(()),
        };
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let id = message.get("id").cloned();

        if let Some(method) = method.as_deref() {
            if let Some(path) = &config.log_methods {
                append_line(path, method)?;
            }
            match method {
                "initialize" => {
                    let params = message.get("params").cloned().unwrap_or(Value::Null);
                    if let Some(path) = &config.root_log {
                        let root_uri = params.get("rootUri").cloned().unwrap_or(Value::Null);
                        let workspace_folders = params
                            .get("workspaceFolders")
                            .cloned()
                            .unwrap_or(Value::Null);
                        let cwd = std::env::current_dir()
                            .map_err(|error| format!("could not read cwd: {error}"))?
                            .to_string_lossy()
                            .into_owned();
                        let payload = json!({
                            "rootUri": root_uri,
                            "workspaceFolders": workspace_folders,
                            "cwd": cwd,
                        });
                        fs::write(
                            path,
                            serde_json::to_vec(&payload).map_err(|e| e.to_string())?,
                        )
                        .map_err(|e| format!("could not write root log: {e}"))?;
                    }
                    let capabilities = json!({
                        "documentSymbolProvider": true,
                        "workspaceSymbolProvider": true,
                        "definitionProvider": true,
                        "referencesProvider": mode != Mode::NoReferences,
                        "typeDefinitionProvider": true,
                        "hoverProvider": true,
                        "callHierarchyProvider": true,
                        "textDocumentSync": 1,
                    });
                    let result = json!({
                        "capabilities": capabilities,
                        "serverInfo": {
                            "name": "engine-lsp-test-server",
                            "version": "0.1.0",
                        },
                    });
                    respond(&mut writer, id, result)?;
                }
                "initialized" => {
                    if mode == Mode::RequestEdit && !edit_request_sent {
                        let request_id = json!(9001);
                        let request = json!({
                            "jsonrpc": "2.0",
                            "id": request_id,
                            "method": "workspace/applyEdit",
                            "params": {"edit": {"changes": {}}},
                        });
                        write_message(&mut writer, &request)?;
                        edit_request_id = Some(request_id);
                        edit_request_sent = true;
                    }
                }
                "shutdown" if id.is_some() => {
                    respond(&mut writer, id, Value::Null)?;
                }
                "exit" => return Ok(()),
                _ if id.is_some() => {
                    if mode == Mode::Crash {
                        exit(3);
                    }
                    if mode == Mode::Hang {
                        continue;
                    }
                    if mode == Mode::NoReferences && method == "textDocument/references" {
                        respond_error(
                            &mut writer,
                            id,
                            -32601,
                            "references are disabled in no-references mode",
                        )?;
                        continue;
                    }
                    let result = match method {
                        "textDocument/documentSymbol" => json!([]),
                        "workspace/symbol" => json!([]),
                        "textDocument/references" => json!([]),
                        "textDocument/definition"
                        | "textDocument/typeDefinition"
                        | "textDocument/hover"
                        | "textDocument/prepareCallHierarchy"
                        | "callHierarchy/incomingCalls"
                        | "callHierarchy/outgoingCalls" => Value::Null,
                        _ => {
                            respond_error(
                                &mut writer,
                                id,
                                -32601,
                                &format!("method not implemented: {method}"),
                            )?;
                            continue;
                        }
                    };
                    respond(&mut writer, id, result)?;
                }
                _ => {}
            }
        } else if let Some(id) = id
            && edit_request_id.as_ref() == Some(&id)
        {
            if let Some(path) = &config.request_edit_log {
                let line = if let Some(error) = message.get("error") {
                    format!("workspace/applyEdit -> error {error}\n")
                } else {
                    format!(
                        "workspace/applyEdit -> result {}\n",
                        message.get("result").unwrap_or(&Value::Null)
                    )
                };
                append_text(path, &line)?;
            }
            edit_request_id = None;
        }
    }
}

fn respond(writer: &mut impl Write, id: Option<Value>, result: Value) -> Result<(), String> {
    let response = json!({
        "jsonrpc": "2.0",
        "id": id.unwrap_or(Value::Null),
        "result": result,
    });
    write_message(writer, &response)
}

fn respond_error(
    writer: &mut impl Write,
    id: Option<Value>,
    code: i64,
    message: &str,
) -> Result<(), String> {
    let response = json!({
        "jsonrpc": "2.0",
        "id": id.unwrap_or(Value::Null),
        "error": {"code": code, "message": message},
    });
    write_message(writer, &response)
}

fn append_line(path: &Path, line: &str) -> Result<(), String> {
    append_text(path, &format!("{line}\n"))
}

fn append_text(path: &Path, text: &str) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| format!("could not open {}: {error}", path.display()))?;
    file.write_all(text.as_bytes())
        .map_err(|error| format!("could not write {}: {error}", path.display()))?;
    file.flush()
        .map_err(|error| format!("could not flush {}: {error}", path.display()))
}

fn read_message(reader: &mut impl BufRead) -> Result<Option<Value>, String> {
    let mut content_length = None;
    loop {
        let mut line = String::new();
        let read = reader
            .read_line(&mut line)
            .map_err(|error| format!("could not read headers: {error}"))?;
        if read == 0 {
            if content_length.is_none() {
                return Ok(None);
            }
            return Err("unexpected end of stream while reading headers".into());
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        let Some((name, value)) = trimmed.split_once(':') else {
            return Err(format!("malformed header: {trimmed}"));
        };
        if name.eq_ignore_ascii_case("content-length") {
            let parsed = value
                .trim()
                .parse::<usize>()
                .map_err(|_| format!("invalid Content-Length: {}", value.trim()))?;
            if parsed > MAX_MESSAGE_BYTES {
                return Err("message exceeds test peer limit".into());
            }
            content_length = Some(parsed);
        }
    }
    let Some(length) = content_length else {
        return Err("missing Content-Length".into());
    };
    let mut body = vec![0_u8; length];
    reader
        .read_exact(&mut body)
        .map_err(|error| format!("could not read body: {error}"))?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|error| error.to_string())
}

fn write_message(writer: &mut impl Write, message: &Value) -> Result<(), String> {
    let body = serde_json::to_vec(message).map_err(|error| error.to_string())?;
    write!(writer, "Content-Length: {}\r\n\r\n", body.len()).map_err(|error| error.to_string())?;
    writer.write_all(&body).map_err(|error| error.to_string())?;
    writer.flush().map_err(|error| error.to_string())
}
