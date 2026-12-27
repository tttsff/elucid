//! A controlled, test-only LSP peer for the Engine language-provider tests.
//!
//! It speaks Content-Length framed JSON-RPC over stdin/stdout and implements
//! only the behavior needed by the deterministic fixture. It is never part of
//! the product or linked into the Tauri application.

use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio, exit};
use std::thread;
use std::time::Duration;
use url::Url;

const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Full,
    Incremental,
    Crash,
    Hang,
    NoReferences,
    OutsideDefinition,
    DefinitionsOnly,
    TypeDefinitionsOnly,
    RequestEdit,
    NoRead,
    OverlongHeader,
    FloodIdle,
    FloodEvents,
    FloodRequest,
    DelayedExit,
    Helper,
    HelperChild,
}

#[derive(Debug, Default)]
struct Config {
    mode: Option<Mode>,
    log_methods: Option<PathBuf>,
    sync_log: Option<PathBuf>,
    root_log: Option<PathBuf>,
    request_edit_log: Option<PathBuf>,
    helper_pid_file: Option<PathBuf>,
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
                    "Usage: engine-lsp-test-server [--mode full|incremental|crash|hang|no-references|outside-definition|definitions-only|type-definitions-only|request-edit|no-read|overlong-header|flood-idle|flood-events|flood-request|delayed-exit|helper|helper-child] [--log-methods PATH] [--sync-log PATH] [--root-log PATH] [--request-edit-log PATH] [--helper-pid-file PATH]"
                );
                return Ok(None);
            }
            "--mode" => {
                let value = args.next().ok_or("--mode requires a value")?;
                config.mode = Some(match value.as_str() {
                    "full" => Mode::Full,
                    "incremental" => Mode::Incremental,
                    "crash" => Mode::Crash,
                    "hang" => Mode::Hang,
                    "no-references" => Mode::NoReferences,
                    "outside-definition" => Mode::OutsideDefinition,
                    "definitions-only" => Mode::DefinitionsOnly,
                    "type-definitions-only" => Mode::TypeDefinitionsOnly,
                    "request-edit" => Mode::RequestEdit,
                    "no-read" => Mode::NoRead,
                    "overlong-header" => Mode::OverlongHeader,
                    "flood-idle" => Mode::FloodIdle,
                    "flood-events" => Mode::FloodEvents,
                    "flood-request" => Mode::FloodRequest,
                    "delayed-exit" => Mode::DelayedExit,
                    "helper" => Mode::Helper,
                    "helper-child" => Mode::HelperChild,
                    other => return Err(format!("unknown mode: {other}")),
                });
            }
            "--log-methods" => {
                config.log_methods = Some(PathBuf::from(
                    args.next().ok_or("--log-methods requires a path")?,
                ));
            }
            "--sync-log" => {
                let value = args.next().ok_or("--sync-log requires a path")?;
                config.sync_log = Some(PathBuf::from(value));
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
            "--helper-pid-file" => {
                config.helper_pid_file = Some(PathBuf::from(
                    args.next().ok_or("--helper-pid-file requires a path")?,
                ));
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(Some(config))
}

fn spawn_helper(config: &Config) -> Result<(), String> {
    let pid_file = config
        .helper_pid_file
        .as_ref()
        .ok_or("--mode helper requires --helper-pid-file")?;
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let child = Command::new(executable)
        .arg("--mode")
        .arg("helper-child")
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|error| format!("could not spawn helper: {error}"))?;
    fs::write(pid_file, child.id().to_string())
        .map_err(|error| format!("could not write helper pid file: {error}"))?;
    drop(child);
    Ok(())
}

fn run(mode: Mode, config: Config) -> Result<(), String> {
    if mode == Mode::HelperChild {
        loop {
            thread::sleep(Duration::from_secs(60));
        }
    }
    if mode == Mode::Helper {
        spawn_helper(&config)?;
    }
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();
    let mut edit_request_id: Option<Value> = None;
    let mut edit_request_sent = false;
    let mut project_root = std::env::current_dir().ok();
    let mut open_documents: HashMap<String, String> = HashMap::new();
    let mut idle_flood_sent = false;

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
            if let Some(path) = &config.sync_log
                && method.starts_with("textDocument/")
            {
                let entry = json!({
                    "method": method,
                    "params": message.get("params").cloned().unwrap_or(Value::Null)
                });
                append_line(path, &entry.to_string())?;
            }
            match method {
                "initialize" => {
                    let params = message.get("params").cloned().unwrap_or(Value::Null);
                    if let Some(root) = root_from_initialize(&params) {
                        project_root = Some(root);
                    }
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
                    let mut capabilities = match mode {
                        Mode::OutsideDefinition | Mode::DefinitionsOnly => json!({
                            "documentSymbolProvider": false,
                            "workspaceSymbolProvider": false,
                            "definitionProvider": true,
                            "referencesProvider": false,
                            "typeDefinitionProvider": false,
                            "hoverProvider": false,
                            "callHierarchyProvider": false,
                            "textDocumentSync": 1,
                        }),
                        Mode::TypeDefinitionsOnly => json!({
                            "documentSymbolProvider": true,
                            "workspaceSymbolProvider": true,
                            "definitionProvider": false,
                            "referencesProvider": false,
                            "typeDefinitionProvider": true,
                            "hoverProvider": false,
                            "callHierarchyProvider": false,
                            "textDocumentSync": 1,
                        }),
                        _ => json!({
                            "documentSymbolProvider": true,
                            "workspaceSymbolProvider": true,
                            "definitionProvider": true,
                            "referencesProvider": mode != Mode::NoReferences,
                            "typeDefinitionProvider": true,
                            "hoverProvider": true,
                            "callHierarchyProvider": true,
                            "textDocumentSync": 1,
                        }),
                    };
                    if mode == Mode::Incremental {
                        capabilities["textDocumentSync"] = json!({
                            "openClose": true,
                            "change": 2,
                            "save": {"includeText": true}
                        });
                    }
                    let result = json!({
                        "capabilities": capabilities,
                        "serverInfo": {
                            "name": "engine-lsp-test-server",
                            "version": "0.1.0",
                        },
                    });
                    respond(&mut writer, id, result)?;
                    if mode == Mode::NoRead {
                        loop {
                            thread::sleep(Duration::from_secs(60));
                        }
                    }
                }
                "initialized" => {
                    if mode == Mode::FloodIdle && !idle_flood_sent {
                        for index in 0..2_000 {
                            write_message(
                                &mut writer,
                                &json!({
                                    "jsonrpc": "2.0",
                                    "id": 7_000_000_i64 + index,
                                    "result": null,
                                }),
                            )?;
                        }
                        idle_flood_sent = true;
                    }
                    if mode == Mode::FloodEvents && !idle_flood_sent {
                        for index in 0..2_000 {
                            write_message(
                                &mut writer,
                                &json!({
                                    "jsonrpc": "2.0",
                                    "method": "test/event",
                                    "params": {"index": index},
                                }),
                            )?;
                        }
                        idle_flood_sent = true;
                    }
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
                "textDocument/didOpen" => {
                    if let Some(document) = message
                        .get("params")
                        .and_then(|params| params.get("textDocument"))
                        && let (Some(uri), Some(text)) = (
                            document.get("uri").and_then(Value::as_str),
                            document.get("text").and_then(Value::as_str),
                        )
                    {
                        open_documents.insert(uri.to_owned(), text.to_owned());
                    }
                }
                "textDocument/didChange" => {
                    if let Some(params) = message.get("params")
                        && let Some(uri) = params
                            .get("textDocument")
                            .and_then(|document| document.get("uri"))
                            .and_then(Value::as_str)
                        && let Some(text) = params
                            .get("contentChanges")
                            .and_then(Value::as_array)
                            .and_then(|changes| changes.first())
                            .and_then(|change| change.get("text"))
                            .and_then(Value::as_str)
                    {
                        open_documents.insert(uri.to_owned(), text.to_owned());
                    }
                }
                "textDocument/didClose" => {
                    if let Some(uri) = message
                        .get("params")
                        .and_then(|params| params.get("textDocument"))
                        .and_then(|document| document.get("uri"))
                        .and_then(Value::as_str)
                    {
                        open_documents.remove(uri);
                    }
                }
                "shutdown" if id.is_some() => {
                    respond(&mut writer, id, Value::Null)?;
                }
                "exit" => {
                    if mode == Mode::DelayedExit {
                        thread::sleep(Duration::from_millis(300));
                    }
                    return Ok(());
                }
                _ if id.is_some() => {
                    if mode == Mode::Crash {
                        exit(3);
                    }
                    if mode == Mode::Hang {
                        continue;
                    }
                    if mode == Mode::OverlongHeader {
                        let line = vec![b'X'; 16 * 1024];
                        writer.write_all(&line).map_err(|error| error.to_string())?;
                        writer.flush().map_err(|error| error.to_string())?;
                        loop {
                            thread::sleep(Duration::from_secs(60));
                        }
                    }
                    if mode == Mode::FloodRequest {
                        let request_id = id.and_then(|value| value.as_i64()).unwrap_or(0);
                        for index in 0..200 {
                            write_message(
                                &mut writer,
                                &json!({
                                    "jsonrpc": "2.0",
                                    "id": request_id.saturating_add(100_000) + index,
                                    "result": null,
                                }),
                            )?;
                            thread::sleep(Duration::from_millis(10));
                        }
                        loop {
                            thread::sleep(Duration::from_secs(60));
                        }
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
                    let params = message.get("params").cloned().unwrap_or(Value::Null);
                    let root = project_root.clone().unwrap_or_else(|| PathBuf::from("."));
                    let analyzed = analyzed_documents(&root, &open_documents);
                    let result = match method {
                        "textDocument/documentSymbol" => {
                            document_symbols_result(&analyzed, &params)
                        }
                        "workspace/symbol" => workspace_symbols_result(&analyzed, &params),
                        "textDocument/definition" => definition_result(&analyzed, &params, mode),
                        "textDocument/references" => references_result(&analyzed, &params),
                        "textDocument/typeDefinition" => type_definition_result(&analyzed, &params),
                        "textDocument/hover" => hover_result(&analyzed, &params),
                        "textDocument/prepareCallHierarchy" => {
                            prepare_call_hierarchy_result(&analyzed, &params)
                        }
                        "callHierarchy/incomingCalls" => incoming_calls_result(&analyzed, &params),
                        "callHierarchy/outgoingCalls" => outgoing_calls_result(&analyzed, &params),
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

#[derive(Debug, Clone)]
struct Document {
    uri: String,
    path: PathBuf,
    text: String,
}

#[derive(Debug, Clone)]
struct Declaration {
    name: String,
    kind: u32,
    line: u32,
    start_character: u32,
    end_character: u32,
    end_line: u32,
    end_line_character: u32,
    is_function: bool,
}

#[derive(Debug, Clone)]
struct AnalyzedDocument {
    document: Document,
    declarations: Vec<Declaration>,
}

const KIND_CLASS: u32 = 5;
const KIND_INTERFACE: u32 = 11;
const KIND_FUNCTION: u32 = 12;

fn root_from_initialize(params: &Value) -> Option<PathBuf> {
    let uri = params
        .get("workspaceFolders")
        .and_then(Value::as_array)
        .and_then(|folders| folders.first())
        .and_then(|folder| folder.get("uri"))
        .and_then(Value::as_str)
        .or_else(|| params.get("rootUri").and_then(Value::as_str))?;
    let path = Url::parse(uri).ok()?.to_file_path().ok()?;
    Some(fs::canonicalize(&path).unwrap_or(path))
}

fn uri_to_path(uri: &str) -> Option<PathBuf> {
    Url::parse(uri).ok()?.to_file_path().ok()
}

fn path_to_uri(path: &Path) -> Option<String> {
    Url::from_file_path(path).ok().map(|url| url.to_string())
}

fn collect_ts_files(directory: &Path, paths: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            collect_ts_files(&path, paths);
        } else if file_type.is_file() && path.extension().is_some_and(|ext| ext == "ts") {
            paths.push(path);
        }
    }
}

fn analyzed_documents(root: &Path, open: &HashMap<String, String>) -> Vec<AnalyzedDocument> {
    let mut paths = Vec::new();
    collect_ts_files(root, &mut paths);
    paths.sort();
    let mut documents = Vec::new();
    for path in paths {
        let Some(uri) = path_to_uri(&path) else {
            continue;
        };
        let text = open
            .get(&uri)
            .cloned()
            .or_else(|| fs::read_to_string(&path).ok());
        let Some(text) = text else {
            continue;
        };
        let declarations = analyze(&text);
        documents.push(AnalyzedDocument {
            document: Document { uri, path, text },
            declarations,
        });
    }
    documents
}

fn declaration_prefix(line: &str) -> Option<(&'static str, u32, bool)> {
    const PREFIXES: &[(&str, u32, bool)] = &[
        ("export interface ", KIND_INTERFACE, false),
        ("interface ", KIND_INTERFACE, false),
        ("export class ", KIND_CLASS, false),
        ("class ", KIND_CLASS, false),
        ("export function ", KIND_FUNCTION, true),
        ("function ", KIND_FUNCTION, true),
    ];
    PREFIXES
        .iter()
        .copied()
        .find(|(prefix, _, _)| line.starts_with(prefix))
}

fn find_block_end(lines: &[&str], start: usize) -> usize {
    let mut depth = 0_i32;
    let mut opened = false;
    let mut in_block_comment = false;
    for (index, line) in lines.iter().enumerate().skip(start) {
        let bytes = line.as_bytes();
        let mut quote = None;
        let mut position = 0;
        while position < bytes.len() {
            let byte = bytes[position];
            if in_block_comment {
                if byte == b'*' && bytes.get(position + 1) == Some(&b'/') {
                    in_block_comment = false;
                    position += 2;
                } else {
                    position += 1;
                }
                continue;
            }
            if let Some(open) = quote {
                if byte == b'\\' {
                    position += 2;
                    continue;
                }
                if byte == open {
                    quote = None;
                }
                position += 1;
                continue;
            }
            if byte == b'/' && bytes.get(position + 1) == Some(&b'/') {
                break;
            }
            if byte == b'/' && bytes.get(position + 1) == Some(&b'*') {
                in_block_comment = true;
                position += 2;
                continue;
            }
            if matches!(byte, b'"' | b'\'' | b'`') {
                quote = Some(byte);
                position += 1;
                continue;
            }
            if byte == b'{' {
                depth += 1;
                opened = true;
            } else if byte == b'}' && opened {
                depth -= 1;
                if depth == 0 {
                    return index;
                }
            }
            position += 1;
        }
    }
    lines.len().saturating_sub(1)
}

fn analyze(text: &str) -> Vec<Declaration> {
    let lines = text.lines().collect::<Vec<_>>();
    let mut declarations = Vec::new();
    for (line_index, line) in lines.iter().enumerate() {
        let Some((prefix, kind, is_function)) = declaration_prefix(line) else {
            continue;
        };
        let rest = &line[prefix.len()..];
        let name = rest
            .chars()
            .take_while(|character| is_identifier_char(*character))
            .collect::<String>();
        if name.is_empty() {
            continue;
        }
        let start_character = utf16_len(&line[..prefix.len()]);
        let end_character = start_character + utf16_len(&name);
        let end_line = find_block_end(&lines, line_index);
        let end_line_character = utf16_len(lines[end_line]);
        declarations.push(Declaration {
            name,
            kind,
            line: line_index as u32,
            start_character,
            end_character,
            end_line: end_line as u32,
            end_line_character,
            is_function,
        });
    }
    declarations
}

fn utf16_len(text: &str) -> u32 {
    u32::try_from(text.encode_utf16().count()).unwrap_or(u32::MAX)
}

fn is_identifier_char(character: char) -> bool {
    character.is_alphanumeric() || character == '_' || character == '$'
}

fn tokens_in_line(line: &str) -> Vec<(u32, u32, &str)> {
    let mut tokens = Vec::new();
    let mut units = 0_u32;
    let mut token_start: Option<(usize, u32)> = None;
    for (byte_index, character) in line.char_indices() {
        let character_units = character.len_utf16() as u32;
        if is_identifier_char(character) {
            token_start.get_or_insert((byte_index, units));
        } else if let Some((start_byte, start_units)) = token_start.take() {
            tokens.push((start_units, units, &line[start_byte..byte_index]));
        }
        units += character_units;
    }
    if let Some((start_byte, start_units)) = token_start {
        tokens.push((start_units, units, &line[start_byte..]));
    }
    tokens
}

fn word_at(text: &str, position: (u32, u32)) -> Option<String> {
    let line = text.lines().nth(position.0 as usize)?;
    tokens_in_line(line)
        .into_iter()
        .find(|(start, end, _)| position.1 >= *start && position.1 < *end)
        .map(|(_, _, token)| token.to_owned())
}

fn occurrences(text: &str, name: &str) -> Vec<(u32, u32, u32)> {
    let mut found = Vec::new();
    for (line_index, line) in text.lines().enumerate() {
        for (start, end, token) in tokens_in_line(line) {
            if token == name {
                found.push((line_index as u32, start, end));
            }
        }
    }
    found
}

fn body_occurrences(
    document: &AnalyzedDocument,
    declaration: &Declaration,
    name: &str,
) -> Vec<(u32, u32, u32)> {
    let lines = document.document.text.lines().collect::<Vec<_>>();
    let mut found = Vec::new();
    for line_index in (declaration.line as usize + 1)..(declaration.end_line as usize) {
        let Some(line) = lines.get(line_index) else {
            continue;
        };
        for (start, end, token) in tokens_in_line(line) {
            if token == name {
                found.push((line_index as u32, start, end));
            }
        }
    }
    found
}

fn find_document_by_uri<'a>(
    analyzed: &'a [AnalyzedDocument],
    uri: &str,
) -> Option<&'a AnalyzedDocument> {
    let path = uri_to_path(uri)?;
    analyzed
        .iter()
        .find(|document| document.document.path == path)
}

fn find_declaration_in_document<'a>(
    document: &'a AnalyzedDocument,
    name: &str,
) -> Option<&'a Declaration> {
    document
        .declarations
        .iter()
        .find(|declaration| declaration.name == name)
}

fn find_declaration<'a>(
    analyzed: &'a [AnalyzedDocument],
    name: &str,
) -> Option<(&'a AnalyzedDocument, &'a Declaration)> {
    for document in analyzed {
        if let Some(declaration) = find_declaration_in_document(document, name) {
            return Some((document, declaration));
        }
    }
    None
}

fn find_item_declaration<'a>(
    analyzed: &'a [AnalyzedDocument],
    item: &Value,
) -> Option<(&'a AnalyzedDocument, &'a Declaration)> {
    let uri = item.get("uri").and_then(Value::as_str)?;
    let name = item.get("name").and_then(Value::as_str)?;
    let document = find_document_by_uri(analyzed, uri)?;
    let declaration = find_declaration_in_document(document, name)?;
    Some((document, declaration))
}

fn range_json(start_line: u32, start_character: u32, end_line: u32, end_character: u32) -> Value {
    json!({
        "start": {"line": start_line, "character": start_character},
        "end": {"line": end_line, "character": end_character},
    })
}

fn full_range_json(declaration: &Declaration) -> Value {
    range_json(
        declaration.line,
        0,
        declaration.end_line,
        declaration.end_line_character,
    )
}

fn selection_range_json(declaration: &Declaration) -> Value {
    range_json(
        declaration.line,
        declaration.start_character,
        declaration.line,
        declaration.end_character,
    )
}

fn location_json(uri: &str, line: u32, start: u32, end: u32) -> Value {
    json!({
        "uri": uri,
        "range": range_json(line, start, line, end),
    })
}

fn declaration_location_json(uri: &str, declaration: &Declaration) -> Value {
    location_json(
        uri,
        declaration.line,
        declaration.start_character,
        declaration.end_character,
    )
}

fn document_symbol_json(declaration: &Declaration) -> Value {
    json!({
        "name": declaration.name,
        "kind": declaration.kind,
        "range": full_range_json(declaration),
        "selectionRange": selection_range_json(declaration),
    })
}

fn symbol_information_json(uri: &str, declaration: &Declaration) -> Value {
    json!({
        "name": declaration.name,
        "kind": declaration.kind,
        "location": {
            "uri": uri,
            "range": full_range_json(declaration),
        },
    })
}

fn call_item_json(uri: &str, declaration: &Declaration) -> Value {
    json!({
        "name": declaration.name,
        "kind": declaration.kind,
        "uri": uri,
        "range": full_range_json(declaration),
        "selectionRange": selection_range_json(declaration),
    })
}

fn params_uri(params: &Value) -> Option<&str> {
    params
        .get("textDocument")
        .and_then(|document| document.get("uri"))
        .and_then(Value::as_str)
}

fn params_position(params: &Value) -> Option<(u32, u32)> {
    let position = params.get("position")?;
    Some((
        u32::try_from(position.get("line")?.as_u64()?).ok()?,
        u32::try_from(position.get("character")?.as_u64()?).ok()?,
    ))
}

fn document_for_position<'a>(
    analyzed: &'a [AnalyzedDocument],
    params: &Value,
) -> Option<(&'a AnalyzedDocument, (u32, u32))> {
    let document = find_document_by_uri(analyzed, params_uri(params)?)?;
    let position = params_position(params)?;
    Some((document, position))
}

fn document_symbols_result(analyzed: &[AnalyzedDocument], params: &Value) -> Value {
    let Some(document) = params_uri(params).and_then(|uri| find_document_by_uri(analyzed, uri))
    else {
        return json!([]);
    };
    Value::Array(
        document
            .declarations
            .iter()
            .map(document_symbol_json)
            .collect(),
    )
}

fn workspace_symbols_result(analyzed: &[AnalyzedDocument], params: &Value) -> Value {
    let query = params
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_lowercase();
    let mut symbols = Vec::new();
    for document in analyzed {
        for declaration in &document.declarations {
            if query.is_empty() || declaration.name.to_lowercase().contains(&query) {
                symbols.push(symbol_information_json(&document.document.uri, declaration));
            }
        }
    }
    Value::Array(symbols)
}

fn definition_result(analyzed: &[AnalyzedDocument], params: &Value, mode: Mode) -> Value {
    let Some((document, position)) = document_for_position(analyzed, params) else {
        return Value::Null;
    };
    let Some(word) = word_at(&document.document.text, position) else {
        return Value::Null;
    };
    let Some((target_document, target)) = find_declaration(analyzed, &word) else {
        return Value::Null;
    };
    if mode == Mode::OutsideDefinition {
        return json!({
            "uri": "file:///engine-lsp-test-outside/not-in-project.ts",
            "range": range_json(0, 0, 0, 1),
        });
    }
    declaration_location_json(&target_document.document.uri, target)
}

fn references_result(analyzed: &[AnalyzedDocument], params: &Value) -> Value {
    let Some((document, position)) = document_for_position(analyzed, params) else {
        return json!([]);
    };
    let Some(word) = word_at(&document.document.text, position) else {
        return json!([]);
    };
    let include_declaration = params
        .get("context")
        .and_then(|context| context.get("includeDeclaration"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut locations = Vec::new();
    for candidate in analyzed {
        for (line, start, end) in occurrences(&candidate.document.text, &word) {
            let is_declaration = candidate.declarations.iter().any(|declaration| {
                declaration.name == word
                    && declaration.line == line
                    && declaration.start_character == start
            });
            if !include_declaration && is_declaration {
                continue;
            }
            locations.push(location_json(&candidate.document.uri, line, start, end));
        }
    }
    Value::Array(locations)
}

fn function_return_type(line: &str) -> Option<String> {
    let close = line.rfind(')')?;
    let after = line[close + 1..].trim_start();
    let rest = after.strip_prefix(':')?.trim_start();
    let name = rest
        .chars()
        .take_while(|character| is_identifier_char(*character))
        .collect::<String>();
    if name.is_empty() { None } else { Some(name) }
}

fn type_definition_result(analyzed: &[AnalyzedDocument], params: &Value) -> Value {
    let Some((document, position)) = document_for_position(analyzed, params) else {
        return Value::Null;
    };
    let Some(word) = word_at(&document.document.text, position) else {
        return Value::Null;
    };
    let Some(declaration) = find_declaration_in_document(document, &word) else {
        return Value::Null;
    };
    let type_name = if declaration.is_function {
        let Some(line) = document
            .document
            .text
            .lines()
            .nth(declaration.line as usize)
        else {
            return Value::Null;
        };
        function_return_type(line)
    } else if matches!(declaration.kind, KIND_CLASS | KIND_INTERFACE) {
        Some(declaration.name.clone())
    } else {
        None
    };
    let Some(type_name) = type_name else {
        return Value::Null;
    };
    let Some((type_document, type_declaration)) = find_declaration(analyzed, &type_name) else {
        return Value::Null;
    };
    declaration_location_json(&type_document.document.uri, type_declaration)
}

fn hover_result(analyzed: &[AnalyzedDocument], params: &Value) -> Value {
    let Some((document, position)) = document_for_position(analyzed, params) else {
        return Value::Null;
    };
    let Some(word) = word_at(&document.document.text, position) else {
        return Value::Null;
    };
    json!({
        "contents": {
            "kind": "markdown",
            "value": format!("Hover for {word}"),
        }
    })
}

fn prepare_call_hierarchy_result(analyzed: &[AnalyzedDocument], params: &Value) -> Value {
    let Some((document, position)) = document_for_position(analyzed, params) else {
        return json!([]);
    };
    let Some(word) = word_at(&document.document.text, position) else {
        return json!([]);
    };
    let Some(declaration) = find_declaration_in_document(document, &word) else {
        return json!([]);
    };
    json!([call_item_json(&document.document.uri, declaration)])
}

fn incoming_calls_result(analyzed: &[AnalyzedDocument], params: &Value) -> Value {
    let Some(item) = params.get("item") else {
        return json!([]);
    };
    let Some(name) = item.get("name").and_then(Value::as_str) else {
        return json!([]);
    };
    let mut calls = Vec::new();
    for document in analyzed {
        for declaration in &document.declarations {
            if !declaration.is_function {
                continue;
            }
            let found = body_occurrences(document, declaration, name);
            if found.is_empty() {
                continue;
            }
            calls.push(json!({
                "from": call_item_json(&document.document.uri, declaration),
                "fromRanges": found.into_iter().map(|(line, start, end)| {
                    location_json(&document.document.uri, line, start, end)["range"].clone()
                }).collect::<Vec<_>>(),
            }));
        }
    }
    Value::Array(calls)
}

fn outgoing_calls_result(analyzed: &[AnalyzedDocument], params: &Value) -> Value {
    let Some(item) = params.get("item") else {
        return json!([]);
    };
    let Some((caller_document, caller)) = find_item_declaration(analyzed, item) else {
        return json!([]);
    };
    let mut calls = Vec::new();
    for document in analyzed {
        for declaration in &document.declarations {
            if !declaration.is_function {
                continue;
            }
            let found = body_occurrences(caller_document, caller, &declaration.name);
            if found.is_empty() {
                continue;
            }
            calls.push(json!({
                "to": call_item_json(&document.document.uri, declaration),
                "fromRanges": found.into_iter().map(|(line, start, end)| {
                    location_json(&caller_document.document.uri, line, start, end)["range"].clone()
                }).collect::<Vec<_>>(),
            }));
        }
    }
    Value::Array(calls)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_block_end_counts_nested_braces() {
        let lines = [
            "export function outer() {",
            "  if (ready) {",
            "    return 1;",
            "  }",
            "  return 0;",
            "}",
            "const after = true;",
        ];
        assert_eq!(find_block_end(&lines, 0), 5);
    }

    #[test]
    fn find_block_end_ignores_comments_and_strings() {
        let lines = [
            "export function braces() {",
            "  // } comment",
            "  /* { block */",
            "  return \"}\";",
            "}",
        ];
        assert_eq!(find_block_end(&lines, 0), 4);
    }

    #[test]
    fn root_from_initialize_prefers_workspace_folders() {
        let first = PathBuf::from("/tmp/engine-first");
        let second = PathBuf::from("/tmp/engine-second");
        let params = json!({
            "workspaceFolders": [{"uri": Url::from_file_path(&first).unwrap().to_string()}],
            "rootUri": Url::from_file_path(&second).unwrap().to_string(),
        });
        assert_eq!(root_from_initialize(&params), Some(first));
    }

    #[cfg(unix)]
    #[test]
    fn root_from_initialize_canonicalizes_symlinked_roots() {
        let dir = tempfile::tempdir().unwrap();
        let actual = dir.path().join("actual");
        fs::create_dir_all(&actual).unwrap();
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(&actual, &alias).unwrap();
        let root_uri = Url::from_directory_path(&alias).unwrap().to_string();
        let root = root_from_initialize(&json!({"rootUri": root_uri})).unwrap();
        assert_eq!(root, fs::canonicalize(&actual).unwrap());
    }
}
