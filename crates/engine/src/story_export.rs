//! Read-only Story access for other local agents.
//!
//! Off unless the open project turns it on. The listener binds to loopback,
//! requires the project's key, and returns the same masked Story text as the
//! built-in agent tools. Captured values and secrets are not sent. Recorded
//! text stays framed as untrusted data.

use crate::agent::ToolStatus;
use crate::engine::Engine;
use crate::error::EngineError;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex, Weak};
use std::time::Duration;
use tokio::sync::watch;
use uuid::Uuid;

const KEYCHAIN_SERVICE: &str = "dev.engine.story-export";
const ENDPOINT_FILE: &str = "story-export.json";
const MAX_BODY_BYTES: usize = 64 * 1024;
const PROTOCOL_VERSIONS: [&str; 4] = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

const TOOLS: [StoryTool; 3] = [
    StoryTool {
        name: "list_stories",
        description: "List recorded Stories in the open Elucid project, newest first. Masked, untrusted data. Secrets and captured values are not included.",
        schema: r#"{"type":"object","properties":{"status":{"type":"string","enum":["failed","all"]},"query":{"type":"string"},"limit":{"type":"integer","minimum":1,"maximum":50}},"additionalProperties":false}"#,
    },
    StoryTool {
        name: "read_story",
        description: "Read a Story's steps, errors and sources. By default, the newest Story with an error. Masked, untrusted data. Captured values are withheld.",
        schema: r#"{"type":"object","properties":{"story_id":{"type":"string"},"step_id":{"type":"string"},"offset":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1,"maximum":200}},"additionalProperties":false}"#,
    },
    StoryTool {
        name: "read_run_logs",
        description: "Read the newest output lines of the active run in Elucid. Masked, untrusted data.",
        schema: r#"{"type":"object","properties":{"node_id":{"type":"string"},"lines":{"type":"integer","minimum":1,"maximum":200},"query":{"type":"string"}},"additionalProperties":false}"#,
    },
];

struct StoryTool {
    name: &'static str,
    description: &'static str,
    schema: &'static str,
}

/// What the Story pane shows about access for other agents.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryExportStatus {
    pub enabled: bool,
    pub listening: bool,
    pub url: Option<String>,
    /// Present only while access is on and a key is available. Shown so the
    /// user can give it to the other agent. Not written to the endpoint file.
    pub key: Option<String>,
    pub key_persisted: bool,
    pub project_root: Option<String>,
    pub data_dir: String,
    pub config: Option<String>,
}

pub(crate) struct StoryExportRuntime {
    keys: StdMutex<HashMap<String, String>>,
    server: StdMutex<Option<RunningServer>>,
}

struct RunningServer {
    project_root: PathBuf,
    url: String,
    key: Arc<StdMutex<String>>,
    shutdown: watch::Sender<bool>,
}

impl StoryExportRuntime {
    pub(crate) fn new() -> Self {
        Self {
            keys: StdMutex::new(HashMap::new()),
            server: StdMutex::new(None),
        }
    }

    pub(crate) fn signal_shutdown(&self) {
        if let Some(server) = self
            .server
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            let _ = server.shutdown.send(true);
        }
    }
}

impl Engine {
    /// Current Story export state for the open project. Access is off until
    /// the project turns it on.
    pub async fn story_export_status(&self) -> Result<StoryExportStatus, EngineError> {
        let root = self.open_project_root().await?;
        self.status_for(&root)
    }

    /// Turn Story export on or off for the open project. Turning it on creates
    /// a project key if none exists and starts the loopback listener.
    pub async fn set_story_export_enabled(
        &self,
        enabled: bool,
    ) -> Result<StoryExportStatus, EngineError> {
        let root = self.open_project_root().await?;
        if enabled {
            let _ = self.ensure_key(&root)?;
            self.inner
                .store
                .set_app_setting(&setting_key(&root), "on")?;
            self.start_story_export(&root).await?;
        } else {
            self.inner
                .store
                .set_app_setting(&setting_key(&root), "off")?;
            self.stop_story_export();
        }
        self.status_for(&root)
    }

    /// Replace the project key. The previous key stops working immediately.
    pub async fn rotate_story_export_key(&self) -> Result<StoryExportStatus, EngineError> {
        let root = self.open_project_root().await?;
        let key = new_key();
        self.store_key(&root, &key)?;
        if let Some(server) = self.running_server()
            && server.project_root == root
        {
            *server
                .key
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = key;
        }
        self.status_for(&root)
    }

    /// Start the listener when the open project has Story export turned on.
    pub(crate) async fn sync_story_export(&self) -> Result<(), EngineError> {
        let root = {
            let state = self.inner.state.lock().await;
            state
                .project
                .as_ref()
                .map(|project| project.files.root.clone())
        };
        let Some(root) = root else {
            self.stop_story_export();
            return Ok(());
        };
        if self.export_enabled(&root)? && self.load_key(&root).is_some() {
            self.start_story_export(&root).await
        } else {
            self.stop_story_export();
            Ok(())
        }
    }

    async fn open_project_root(&self) -> Result<PathBuf, EngineError> {
        let state = self.inner.state.lock().await;
        state
            .project
            .as_ref()
            .map(|project| project.files.root.clone())
            .ok_or(EngineError::ProjectNotOpen)
    }

    fn export_enabled(&self, root: &Path) -> Result<bool, EngineError> {
        Ok(self.inner.store.app_setting(&setting_key(root))?.as_deref() == Some("on"))
    }

    fn status_for(&self, root: &Path) -> Result<StoryExportStatus, EngineError> {
        let enabled = self.export_enabled(root)?;
        let running = self
            .running_server()
            .filter(|server| server.project_root == root);
        let key = if enabled { self.load_key(root) } else { None };
        let url = running.as_ref().map(|server| server.url.clone());
        let config = match (&url, &key) {
            (Some(_), Some(key)) => Some(client_config(root, key, &self.inner.data_dir)),
            _ => None,
        };
        Ok(StoryExportStatus {
            enabled,
            listening: running.is_some(),
            url,
            key,
            key_persisted: enabled && self.key_persisted(root),
            project_root: Some(root.display().to_string()),
            data_dir: self.inner.data_dir.display().to_string(),
            config,
        })
    }

    fn running_server(&self) -> Option<RunningServerView> {
        self.inner
            .story_export
            .server
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_ref()
            .map(|server| RunningServerView {
                project_root: server.project_root.clone(),
                url: server.url.clone(),
                key: Arc::clone(&server.key),
            })
    }

    async fn start_story_export(&self, root: &Path) -> Result<(), EngineError> {
        if let Some(server) = self.running_server()
            && server.project_root == root
        {
            return Ok(());
        }
        self.stop_story_export();
        let key = self.load_key(root).ok_or_else(|| {
            EngineError::StoryExport("no key is available for this project".into())
        })?;
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|error| EngineError::StoryExport(error.to_string()))?;
        let address = listener
            .local_addr()
            .map_err(|error| EngineError::StoryExport(error.to_string()))?;
        let url = format!("http://127.0.0.1:{}/mcp", address.port());
        let (shutdown, shutdown_rx) = watch::channel(false);
        let key_slot = Arc::new(StdMutex::new(key));
        let state = ServerState {
            engine: Arc::downgrade(&self.inner),
            project_root: root.to_path_buf(),
            key: Arc::clone(&key_slot),
            port: address.port(),
        };
        let app = Router::new()
            .route("/mcp", post(handle_mcp))
            .with_state(state);
        tokio::spawn(serve(listener, app, shutdown_rx));
        write_endpoint(&self.inner.data_dir, &url, root)?;
        *self
            .inner
            .story_export
            .server
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(RunningServer {
            project_root: root.to_path_buf(),
            url,
            key: key_slot,
            shutdown,
        });
        let _ = address;
        Ok(())
    }

    fn stop_story_export(&self) {
        self.inner.story_export.signal_shutdown();
        let _ = fs::remove_file(self.inner.data_dir.join(ENDPOINT_FILE));
    }

    fn ensure_key(&self, root: &Path) -> Result<String, EngineError> {
        if let Some(key) = self.load_key(root) {
            return Ok(key);
        }
        let key = new_key();
        self.store_key(root, &key)?;
        Ok(key)
    }

    fn load_key(&self, root: &Path) -> Option<String> {
        let account = key_account(root);
        if let Some(key) = self
            .inner
            .story_export
            .keys
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&account)
            .cloned()
        {
            return Some(key);
        }
        let key = keyring::Entry::new(KEYCHAIN_SERVICE, &account)
            .ok()
            .and_then(|entry| entry.get_password().ok())?;
        self.inner
            .story_export
            .keys
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(account, key.clone());
        Some(key)
    }

    fn store_key(&self, root: &Path, key: &str) -> Result<(), EngineError> {
        let account = key_account(root);
        self.inner
            .story_export
            .keys
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(account.clone(), key.to_owned());
        if let Ok(entry) = keyring::Entry::new(KEYCHAIN_SERVICE, &account) {
            let _ = entry.set_password(key);
        }
        Ok(())
    }

    fn key_persisted(&self, root: &Path) -> bool {
        let account = key_account(root);
        keyring::Entry::new(KEYCHAIN_SERVICE, &account)
            .ok()
            .and_then(|entry| entry.get_password().ok())
            .is_some()
    }
}

struct RunningServerView {
    project_root: PathBuf,
    url: String,
    key: Arc<StdMutex<String>>,
}

#[derive(Clone)]
struct ServerState {
    engine: Weak<crate::engine::EngineInner>,
    project_root: PathBuf,
    key: Arc<StdMutex<String>>,
    port: u16,
}

async fn serve(
    listener: tokio::net::TcpListener,
    app: Router,
    mut shutdown: watch::Receiver<bool>,
) {
    let _ = axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let _ = shutdown.wait_for(|stopped| *stopped).await;
        })
        .await;
}

async fn handle_mcp(State(state): State<ServerState>, headers: HeaderMap, body: Bytes) -> Response {
    if !request_allowed(&headers, state.port) {
        return (StatusCode::FORBIDDEN, "forbidden").into_response();
    }
    if body.len() > MAX_BODY_BYTES {
        return (StatusCode::PAYLOAD_TOO_LARGE, "request too large").into_response();
    }
    let expected = state
        .key
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    if !authorized(&headers, &expected) {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
            "unauthorized",
        )
            .into_response();
    }
    let request: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => {
            return Json(rpc_error(Value::Null, -32700, "Parse error")).into_response();
        }
    };
    if request.is_array() {
        return Json(rpc_error(
            Value::Null,
            -32600,
            "Batch requests are not supported",
        ))
        .into_response();
    }
    let Some(method) = request.get("method").and_then(Value::as_str) else {
        return Json(rpc_error(
            request.get("id").cloned().unwrap_or(Value::Null),
            -32600,
            "Invalid request",
        ))
        .into_response();
    };
    let id = request.get("id").cloned();
    if id.is_none() {
        // Notifications, including notifications/initialized, have no response.
        return StatusCode::ACCEPTED.into_response();
    }
    let id = id.unwrap_or(Value::Null);
    let response = match method {
        "initialize" => initialize_result(&id, request.get("params")),
        "ping" => json!({"jsonrpc":"2.0","id": id, "result": {}}),
        "tools/list" => json!({
            "jsonrpc":"2.0",
            "id": id,
            "result": { "tools": tool_list() }
        }),
        "tools/call" => call_tool(&state, &id, request.get("params")).await,
        _ => rpc_error(id, -32601, "Method not found"),
    };
    let wants_sse = headers
        .get(header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|accept| accept.contains("text/event-stream"));
    if wants_sse {
        let payload = format!("event: message\ndata: {response}\n\n");
        (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/event-stream")],
            payload,
        )
            .into_response()
    } else {
        Json(response).into_response()
    }
}

fn initialize_result(id: &Value, params: Option<&Value>) -> Value {
    let requested = params
        .and_then(|params| params.get("protocolVersion"))
        .and_then(Value::as_str)
        .unwrap_or(PROTOCOL_VERSIONS[0]);
    let protocol = if PROTOCOL_VERSIONS.contains(&requested) {
        requested
    } else {
        PROTOCOL_VERSIONS[0]
    };
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "protocolVersion": protocol,
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "elucid-stories", "version": SERVER_VERSION }
        }
    })
}

fn tool_list() -> Vec<Value> {
    TOOLS
        .iter()
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "inputSchema": serde_json::from_str::<Value>(tool.schema).unwrap_or(json!({"type":"object"})),
                "annotations": { "readOnlyHint": true, "destructiveHint": false, "openWorldHint": false }
            })
        })
        .collect()
}

async fn call_tool(state: &ServerState, id: &Value, params: Option<&Value>) -> Value {
    let name = params
        .and_then(|params| params.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if !TOOLS.iter().any(|tool| tool.name == name) {
        return rpc_error(id.clone(), -32602, "Unknown tool");
    }
    let arguments = params
        .and_then(|params| params.get("arguments"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let Some(inner) = state.engine.upgrade() else {
        return tool_result(id, true, "Elucid is no longer running.");
    };
    let engine = Engine { inner };
    let outcome = match engine.agent_project_guard(&state.project_root).await {
        Ok(_guard) => match name {
            "list_stories" => {
                engine
                    .agent_list_stories(&state.project_root, &arguments)
                    .await
            }
            "read_story" => {
                engine
                    .agent_read_story(&state.project_root, &arguments)
                    .await
            }
            _ => {
                engine
                    .agent_read_run_logs(&state.project_root, &arguments)
                    .await
            }
        },
        Err(_) => {
            return tool_result(
                id,
                true,
                "The open project changed. Open the same project in Elucid and try again.",
            );
        }
    };
    let is_error = outcome.status != ToolStatus::Ok;
    tool_result(id, is_error, &outcome.content)
}

fn tool_result(id: &Value, is_error: bool, text: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "content": [{ "type": "text", "text": text }],
            "isError": is_error
        }
    })
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id": id, "error": {"code": code, "message": message}})
}

fn request_allowed(headers: &HeaderMap, port: u16) -> bool {
    let Some(host) = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    let host = host.trim();
    let allowed = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    if !allowed
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(host))
    {
        return false;
    }
    // A browser page can reach loopback. MCP clients do not send Origin.
    headers.get(header::ORIGIN).is_none()
}

fn authorized(headers: &HeaderMap, expected: &str) -> bool {
    let Some(value) = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    let Some(token) = value.strip_prefix("Bearer ") else {
        return false;
    };
    keys_equal(token.trim(), expected)
}

fn keys_equal(left: &str, right: &str) -> bool {
    let left = left.as_bytes();
    let right = right.as_bytes();
    if left.len() != right.len() {
        return false;
    }
    left.iter()
        .zip(right)
        .fold(0u8, |diff, (a, b)| diff | (a ^ b))
        == 0
}

fn setting_key(root: &Path) -> String {
    format!("story.export:{}", root.display())
}

fn key_account(root: &Path) -> String {
    let digest = Sha256::digest(root.display().to_string().as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn new_key() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

fn client_config(root: &Path, key: &str, data_dir: &Path) -> String {
    let project = root.display().to_string();
    let data = data_dir.display().to_string();
    format!(
        "{{\n  \"mcpServers\": {{\n    \"elucid-stories\": {{\n      \"command\": \"elucid\",\n      \"args\": [\"stories-mcp\", \"--project\", {}],\n      \"env\": {{\n        \"ELUCID_STORY_KEY\": {},\n        \"ELUCID_DATA_DIR\": {}\n      }}\n    }}\n  }}\n}}",
        json_string(&project),
        json_string(key),
        json_string(&data)
    )
}

fn json_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned())
}

fn write_endpoint(data_dir: &Path, url: &str, root: &Path) -> Result<(), EngineError> {
    let path = data_dir.join(ENDPOINT_FILE);
    let body = json!({
        "url": url,
        "projectRoot": root.display().to_string(),
    });
    fs::write(&path, serde_json::to_vec_pretty(&body)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

impl From<serde_json::Error> for EngineError {
    fn from(error: serde_json::Error) -> Self {
        EngineError::StoryExport(error.to_string())
    }
}

/// Default Elucid data directory used by the desktop app.
pub fn default_story_data_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("ELUCID_DATA_DIR") {
        return Some(PathBuf::from(dir));
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("dev.engine.desktop")
        })
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map(|appdata| PathBuf::from(appdata).join("dev.engine.desktop"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            return Some(PathBuf::from(xdg).join("dev.engine.desktop"));
        }
        std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join(".local/share/dev.engine.desktop"))
    }
}

#[derive(Debug)]
struct Endpoint {
    url: String,
    project_root: String,
}

fn read_endpoint(data_dir: &Path, project: &Path) -> Result<Endpoint, String> {
    let path = data_dir.join(ENDPOINT_FILE);
    let text = fs::read_to_string(&path).map_err(|_| {
        "Story access is off, or Elucid is not running with this project open.".to_owned()
    })?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|_| "The Story access endpoint file is not valid.".to_owned())?;
    let url = value
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(|| "The Story access endpoint file is missing its URL.".to_owned())?
        .to_owned();
    let project_root = value
        .get("projectRoot")
        .and_then(Value::as_str)
        .ok_or_else(|| "The Story access endpoint file is missing its project.".to_owned())?
        .to_owned();
    let wanted = project
        .canonicalize()
        .unwrap_or_else(|_| project.to_path_buf());
    let stored = Path::new(&project_root)
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from(&project_root));
    if stored != wanted {
        return Err("Story access is on for a different project.".to_owned());
    }
    if !url.starts_with("http://127.0.0.1:") || !url.ends_with("/mcp") {
        return Err("The Story access URL is not a loopback address.".to_owned());
    }
    Ok(Endpoint { url, project_root })
}

fn story_key() -> Result<String, String> {
    std::env::var("ELUCID_STORY_KEY")
        .ok()
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
        .ok_or_else(|| "Set ELUCID_STORY_KEY to the project key shown in Elucid.".to_owned())
}

fn post_rpc(url: &str, key: &str, body: &Value) -> Result<Option<Value>, String> {
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| error.to_string())?;
    let response = client
        .post(url)
        .header("authorization", format!("Bearer {key}"))
        .header("content-type", "application/json")
        .header("accept", "application/json")
        .json(body)
        .send()
        .map_err(|error| error.to_string())?;
    let status = response.status();
    if status.as_u16() == 202 {
        return Ok(None);
    }
    let text = response.text().map_err(|error| error.to_string())?;
    if !status.is_success() {
        return Err(format!("Story access failed ({status}): {text}"));
    }
    if text.trim().is_empty() {
        return Ok(None);
    }
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|_| "Elucid returned a response that was not JSON.".to_owned())
}

/// Speak MCP on stdin/stdout and forward each request to the running Elucid app.
pub fn run_story_mcp_stdio(project: &Path, data_dir: &Path) -> Result<(), String> {
    let key = story_key()?;
    let endpoint = read_endpoint(data_dir, project)?;
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line.map_err(|error| error.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(_) => {
                writeln!(stdout, "{}", rpc_error(Value::Null, -32700, "Parse error"))
                    .map_err(|error| error.to_string())?;
                stdout.flush().map_err(|error| error.to_string())?;
                continue;
            }
        };
        match post_rpc(&endpoint.url, &key, &request) {
            Ok(Some(response)) => {
                writeln!(stdout, "{response}").map_err(|error| error.to_string())?;
                stdout.flush().map_err(|error| error.to_string())?;
            }
            Ok(None) => {}
            Err(error) => {
                let id = request.get("id").cloned().unwrap_or(Value::Null);
                if request.get("id").is_some() {
                    writeln!(stdout, "{}", rpc_error(id, -32000, &error))
                        .map_err(|write_error| write_error.to_string())?;
                    stdout
                        .flush()
                        .map_err(|write_error| write_error.to_string())?;
                } else {
                    eprintln!("elucid stories-mcp: {error}");
                }
            }
        }
    }
    let _ = endpoint.project_root;
    Ok(())
}

/// Command-line reader for the same masked Story data. Prints JSON.
pub fn run_story_cli(args: &[String]) -> Result<(), String> {
    let mut project = std::env::current_dir().map_err(|error| error.to_string())?;
    let mut data_dir = default_story_data_dir().ok_or_else(|| {
        "Could not find the Elucid data directory. Set ELUCID_DATA_DIR.".to_owned()
    })?;
    let mut rest = Vec::new();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--project" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--project needs a directory".to_owned())?;
                project = PathBuf::from(value);
            }
            "--data-dir" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--data-dir needs a directory".to_owned())?;
                data_dir = PathBuf::from(value);
            }
            other => rest.push(other.to_owned()),
        }
        index += 1;
    }
    let command = rest.first().map(String::as_str).unwrap_or("list");
    let key = story_key()?;
    let endpoint = read_endpoint(&data_dir, &project)?;
    let (tool, arguments) = match command {
        "list" => ("list_stories", cli_list_args(&rest[1..])?),
        "read" => ("read_story", cli_read_args(&rest[1..])?),
        "logs" => ("read_run_logs", cli_log_args(&rest[1..])?),
        _ => {
            return Err(
                "Usage: elucid stories [list|read|logs] [--project DIR] [--data-dir DIR]"
                    .to_owned(),
            );
        }
    };
    let initialized = post_rpc(
        &endpoint.url,
        &key,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "elucid-stories-cli", "version": SERVER_VERSION }
            }
        }),
    )?;
    if initialized
        .as_ref()
        .and_then(|value| value.get("error"))
        .is_some()
    {
        return Err("Elucid refused the Story access handshake.".to_owned());
    }
    let _ = post_rpc(
        &endpoint.url,
        &key,
        &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    )?;
    let response = post_rpc(
        &endpoint.url,
        &key,
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": { "name": tool, "arguments": arguments }
        }),
    )?
    .ok_or_else(|| "Elucid returned no Story result.".to_owned())?;
    if let Some(error) = response.get("error") {
        return Err(error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Story read failed")
            .to_owned());
    }
    let result = response.get("result").cloned().unwrap_or(Value::Null);
    let text = result
        .get("content")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|item| item.get("text"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let is_error = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let output = json!({
        "ok": !is_error,
        "tool": tool,
        "text": text,
    });
    println!("{output}");
    if is_error {
        Err(text.to_owned())
    } else {
        Ok(())
    }
}

fn cli_list_args(args: &[String]) -> Result<Value, String> {
    let mut object = serde_json::Map::new();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--status" => {
                index += 1;
                object.insert(
                    "status".into(),
                    json!(args.get(index).ok_or("--status needs a value")?),
                );
            }
            "--query" => {
                index += 1;
                object.insert(
                    "query".into(),
                    json!(args.get(index).ok_or("--query needs a value")?),
                );
            }
            "--limit" => {
                index += 1;
                let limit: u64 = args
                    .get(index)
                    .ok_or("--limit needs a value")?
                    .parse()
                    .map_err(|_| "--limit must be a number")?;
                object.insert("limit".into(), json!(limit));
            }
            other => return Err(format!("Unknown list option: {other}")),
        }
        index += 1;
    }
    Ok(Value::Object(object))
}

fn cli_read_args(args: &[String]) -> Result<Value, String> {
    let mut object = serde_json::Map::new();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--story-id" => {
                index += 1;
                object.insert(
                    "story_id".into(),
                    json!(args.get(index).ok_or("--story-id needs a value")?),
                );
            }
            "--step-id" => {
                index += 1;
                object.insert(
                    "step_id".into(),
                    json!(args.get(index).ok_or("--step-id needs a value")?),
                );
            }
            other => return Err(format!("Unknown read option: {other}")),
        }
        index += 1;
    }
    Ok(Value::Object(object))
}

fn cli_log_args(args: &[String]) -> Result<Value, String> {
    let mut object = serde_json::Map::new();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--node-id" => {
                index += 1;
                object.insert(
                    "node_id".into(),
                    json!(args.get(index).ok_or("--node-id needs a value")?),
                );
            }
            "--query" => {
                index += 1;
                object.insert(
                    "query".into(),
                    json!(args.get(index).ok_or("--query needs a value")?),
                );
            }
            "--lines" => {
                index += 1;
                let lines: u64 = args
                    .get(index)
                    .ok_or("--lines needs a value")?
                    .parse()
                    .map_err(|_| "--lines must be a number")?;
                object.insert("lines".into(), json!(lines));
            }
            other => return Err(format!("Unknown logs option: {other}")),
        }
        index += 1;
    }
    Ok(Value::Object(object))
}

/// Data directory for `stories-mcp`, including an optional `--data-dir`.
pub fn story_mcp_data_dir(args: &[String]) -> Result<PathBuf, String> {
    let mut index = 0;
    while index < args.len() {
        if args[index] == "--data-dir" {
            let value = args
                .get(index + 1)
                .ok_or_else(|| "--data-dir needs a directory".to_owned())?;
            return Ok(PathBuf::from(value));
        }
        index += 1;
    }
    default_story_data_dir()
        .ok_or_else(|| "Could not find the Elucid data directory. Set ELUCID_DATA_DIR.".to_owned())
}

/// Parse `elucid stories-mcp` arguments.
pub fn story_mcp_project(args: &[String]) -> Result<PathBuf, String> {
    let mut project = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--project" => {
                index += 1;
                project = Some(PathBuf::from(
                    args.get(index)
                        .ok_or_else(|| "--project needs a directory".to_owned())?,
                ));
            }
            "--data-dir" => {
                index += 1;
                if args.get(index).is_none() {
                    return Err("--data-dir needs a directory".to_owned());
                }
            }
            other => return Err(format!("Unknown stories-mcp option: {other}")),
        }
        index += 1;
    }
    project.ok_or_else(|| "stories-mcp needs --project DIR".to_owned())
}
