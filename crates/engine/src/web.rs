//! Opt-in agent web access.
//!
//! The browser is a separate, user-selected Obscura binary. Engine talks to
//! Obscura's newline-delimited MCP stdio interface directly; it does not grant
//! the model arbitrary MCP tool names. The allowlisted tools are wrapped by
//! the typed helpers below.

use crate::engine::Engine;
use crate::error::EngineError;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex as StdMutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;
use url::Url;
use uuid::Uuid;

const WEB_ENABLED_KEY: &str = "agent.web.enabled";
const WEB_SEARCH_KEY: &str = "agent.web.search_enabled";
const WEB_OBSCURA_PATH_KEY: &str = "agent.web.obscura_path";

const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(20);
const TOOL_TIMEOUT: Duration = Duration::from_secs(50);
const SNAPSHOT_CHARS: usize = 6000;
const WEB_SEARCH_PROVIDER: &str = "Keenable via Obscura MCP";

/// Settings persisted for agent web access.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebSettings {
    pub enabled: bool,
    pub search_enabled: bool,
    #[serde(default)]
    pub obscura_path: Option<String>,
}

/// UI-facing status of the optional web integration.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WebStatus {
    pub enabled: bool,
    pub search_enabled: bool,
    pub obscura_path: Option<String>,
    pub resolved_path: Option<String>,
    pub version: Option<String>,
    pub available: bool,
    pub error: Option<String>,
    pub search_provider: String,
}

#[derive(Debug, Clone)]
pub(crate) struct WebRuntime {
    pub(crate) enabled: bool,
    pub(crate) search_enabled: bool,
    pub(crate) binary: Option<PathBuf>,
    pub(crate) error: Option<String>,
}

impl WebRuntime {
    pub(crate) fn web_tools_available(&self) -> bool {
        self.enabled && self.binary.is_some()
    }

    pub(crate) fn search_available(&self) -> bool {
        self.web_tools_available() && self.search_enabled
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PageInfo {
    pub(crate) url: String,
    pub(crate) title: String,
}

#[derive(Debug, Clone)]
pub(crate) enum WebPageAction {
    Click { reference: String },
    Fill { reference: String, value: String },
    Select { reference: String, value: String },
    Check { reference: String },
    Uncheck { reference: String },
    Press { key: String },
}

impl Engine {
    pub fn web_settings(&self) -> Result<WebSettings, EngineError> {
        let store = self.retention_store();
        Ok(WebSettings {
            enabled: bool_setting(&store, WEB_ENABLED_KEY)?,
            search_enabled: bool_setting(&store, WEB_SEARCH_KEY)?,
            obscura_path: store
                .app_setting(WEB_OBSCURA_PATH_KEY)?
                .filter(|value| !value.trim().is_empty()),
        })
    }

    pub async fn web_status(&self) -> Result<WebStatus, EngineError> {
        let settings = self.web_settings()?;
        let runtime = self.web_runtime_for(&settings);
        let mut version = None;
        let mut error = runtime.error.clone();
        if let Some(binary) = &runtime.binary {
            match obscura_version(binary).await {
                Ok(value) => version = Some(value),
                Err(message) => {
                    if error.is_none() {
                        error = Some(message);
                    }
                }
            }
        }
        if runtime.binary.is_none() && error.is_none() {
            error = Some(
                "Obscura was not found. Choose an Obscura binary or add obscura to PATH."
                    .to_owned(),
            );
        }
        let available = runtime.binary.is_some() && version.is_some();
        Ok(WebStatus {
            enabled: settings.enabled,
            search_enabled: settings.search_enabled,
            obscura_path: settings.obscura_path,
            resolved_path: runtime
                .binary
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned()),
            version,
            available,
            error,
            search_provider: WEB_SEARCH_PROVIDER.to_owned(),
        })
    }

    pub async fn set_web_settings(&self, settings: WebSettings) -> Result<WebStatus, EngineError> {
        let raw_path = settings.obscura_path.unwrap_or_default().trim().to_owned();
        if !raw_path.is_empty() && resolve_binary_spec(&raw_path).is_none() {
            return Err(EngineError::Web(format!(
                "the Obscura binary was not found or is not executable: {raw_path}"
            )));
        }
        let store = self.retention_store();
        store.set_app_setting(WEB_ENABLED_KEY, bool_word(settings.enabled))?;
        store.set_app_setting(WEB_SEARCH_KEY, bool_word(settings.search_enabled))?;
        store.set_app_setting(WEB_OBSCURA_PATH_KEY, &raw_path)?;
        self.web_status().await
    }

    pub(crate) fn web_runtime(&self) -> WebRuntime {
        match self.web_settings() {
            Ok(settings) => self.web_runtime_for(&settings),
            Err(error) => WebRuntime {
                enabled: false,
                search_enabled: false,
                binary: None,
                error: Some(error.to_string()),
            },
        }
    }

    fn web_runtime_for(&self, settings: &WebSettings) -> WebRuntime {
        let (binary, error) = resolve_obscura_binary(settings.obscura_path.as_deref());
        WebRuntime {
            enabled: settings.enabled,
            search_enabled: settings.search_enabled,
            binary,
            error,
        }
    }
}

fn bool_setting(store: &engine_store::Store, key: &str) -> Result<bool, EngineError> {
    let value = store.app_setting(key)?;
    Ok(value
        .as_deref()
        .is_some_and(|value| matches!(value.trim(), "true" | "1" | "yes" | "on")))
}

fn bool_word(value: bool) -> &'static str {
    if value { "true" } else { "false" }
}

fn resolve_obscura_binary(configured: Option<&str>) -> (Option<PathBuf>, Option<String>) {
    if let Some(configured) = configured.map(str::trim).filter(|value| !value.is_empty()) {
        return match resolve_binary_spec(configured) {
            Some(path) => (Some(path), None),
            None => (
                None,
                Some(format!(
                    "the configured Obscura binary was not found or is not executable: {configured}"
                )),
            ),
        };
    }
    for variable in ["ENGINE_OBSCURA_BIN", "OBSCURA_BIN"] {
        if let Some(value) = std::env::var_os(variable) {
            let value = value.to_string_lossy();
            if let Some(path) = resolve_binary_spec(&value) {
                return (Some(path), None);
            }
        }
    }
    (find_on_path("obscura"), None)
}

fn resolve_binary_spec(raw: &str) -> Option<PathBuf> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let path = if let Some(rest) = raw.strip_prefix("~/") {
        home_dir().map(|home| home.join(rest))?
    } else {
        PathBuf::from(raw)
    };
    let has_separator = raw.contains('/') || raw.contains('\\');
    if has_separator {
        is_executable_file(&path).then_some(path)
    } else {
        find_on_path(raw)
    }
}

fn find_on_path(command: &str) -> Option<PathBuf> {
    if command.is_empty() {
        return None;
    }
    let path = std::env::var_os("PATH")?;
    let candidates = command_candidates(command);
    for directory in std::env::split_paths(&path) {
        for candidate in &candidates {
            let candidate = directory.join(candidate);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn command_candidates(command: &str) -> Vec<String> {
    #[cfg(windows)]
    {
        let mut names = vec![command.to_owned(), format!("{command}.exe")];
        if !command.to_ascii_lowercase().ends_with(".exe") {
            names.push(format!("{command}.cmd"));
        }
        names
    }
    #[cfg(not(windows))]
    {
        vec![command.to_owned()]
    }
}

fn home_dir() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("HOME") {
        return Some(PathBuf::from(home));
    }
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE").map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn is_executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn apply_safe_environment(command: &mut Command, workspace: Option<&Path>, search_enabled: bool) {
    for (name, value) in engine_env::appimage_cleanup() {
        match value {
            Some(value) => {
                command.env(name, value);
            }
            None => {
                command.env_remove(name);
            }
        }
    }
    command.env_clear();
    for key in ["PATH", "LANG", "LC_ALL", "SSL_CERT_FILE", "SSL_CERT_DIR"] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    if let Some(root) = workspace {
        command.env("HOME", root.join("home"));
        command.env("USERPROFILE", root.join("home"));
        command.env("TMPDIR", root.join("tmp"));
        command.env("TMP", root.join("tmp"));
        command.env("TEMP", root.join("tmp"));
        command.env("XDG_CONFIG_HOME", root.join("config"));
        command.env("XDG_CACHE_HOME", root.join("cache"));
        command.env("XDG_DATA_HOME", root.join("data"));
    }
    command.env("NO_COLOR", "1");
    if search_enabled {
        command.env("OBSCURA_WEB_SEARCH", "keenable");
        if let Some(key) = std::env::var_os("KEENABLE_API_KEY") {
            command.env("KEENABLE_API_KEY", key);
        }
    }
}

async fn obscura_version(binary: &Path) -> Result<String, String> {
    let mut command = Command::new(binary);
    command.arg("--version");
    command.stdin(Stdio::null());
    command.stdout(Stdio::piped());
    command.stderr(Stdio::null());
    command.kill_on_drop(true);
    apply_safe_environment(&mut command, None, false);
    let output = tokio::time::timeout(Duration::from_secs(8), command.output())
        .await
        .map_err(|_| "the Obscura version check timed out".to_owned())?
        .map_err(|error| format!("could not start the Obscura binary: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "the Obscura version check exited with {}",
            output.status
        ));
    }
    let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if version.is_empty() {
        return Err("the Obscura binary did not report a version".to_owned());
    }
    if !version.to_ascii_lowercase().contains("obscura") {
        return Err(format!(
            "the selected binary does not identify itself as Obscura: {version}"
        ));
    }
    Ok(version)
}

/// Validate the small URL surface accepted from the model. Obscura applies its
/// own DNS and redirect-level private-network checks; Engine rejects literal
/// private hosts, credentials, and non-HTTP(S) schemes before starting it.
pub(crate) fn validate_web_url(raw: &str) -> Result<Url, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("URL must not be empty.".to_owned());
    }
    if raw.chars().count() > 4096 {
        return Err("URL is longer than 4096 characters.".to_owned());
    }
    let url = Url::parse(raw).map_err(|error| format!("invalid URL: {error}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("only http and https URLs can be opened.".to_owned());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("URLs with embedded credentials are not allowed.".to_owned());
    }
    let Some(host) = url.host() else {
        return Err("URL must include a host.".to_owned());
    };
    match host {
        url::Host::Domain(domain) => {
            let lowered = domain.to_ascii_lowercase();
            if lowered == "localhost"
                || lowered.ends_with(".localhost")
                || lowered.ends_with(".local")
                || lowered.ends_with(".internal")
            {
                return Err("private and local network hosts are not allowed.".to_owned());
            }
        }
        url::Host::Ipv4(ip) => {
            if ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_broadcast()
                || ip.is_unspecified()
                || ip.is_multicast()
                || ip.is_documentation()
            {
                return Err("private and local network addresses are not allowed.".to_owned());
            }
        }
        url::Host::Ipv6(ip) => {
            if ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || ip.is_multicast()
            {
                return Err("private and local network addresses are not allowed.".to_owned());
            }
        }
    }
    Ok(url)
}

#[derive(Debug)]
enum McpFailure {
    Tool(String),
    Fatal(String),
}

struct ObscuraWorkspace {
    root: PathBuf,
}

impl ObscuraWorkspace {
    fn create() -> Result<Self, String> {
        let root = std::env::temp_dir().join(format!("engine-obscura-{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root)
            .map_err(|error| format!("could not create the Obscura workspace: {error}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700));
        }
        for directory in ["home", "tmp", "config", "cache", "data", "storage"] {
            std::fs::create_dir_all(root.join(directory)).map_err(|error| {
                format!("could not create the Obscura workspace directory: {error}")
            })?;
        }
        Ok(Self { root })
    }

    fn root(&self) -> &Path {
        &self.root
    }
}

impl Drop for ObscuraWorkspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct ObscuraSession {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    #[allow(dead_code)]
    workspace: ObscuraWorkspace,
    next_id: u64,
}

impl Drop for ObscuraSession {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

impl ObscuraSession {
    async fn start(
        binary: &Path,
        search_enabled: bool,
        cancel: Option<&AtomicBool>,
    ) -> Result<Self, McpFailure> {
        let workspace = ObscuraWorkspace::create().map_err(McpFailure::Fatal)?;
        let mut command = Command::new(binary);
        command
            .arg("--storage-dir")
            .arg(workspace.root().join("storage"))
            .arg("mcp");
        command.current_dir(workspace.root());
        command.stdin(Stdio::piped());
        command.stdout(Stdio::piped());
        command.stderr(Stdio::null());
        command.kill_on_drop(true);
        apply_safe_environment(&mut command, Some(workspace.root()), search_enabled);
        let mut child = command
            .spawn()
            .map_err(|error| McpFailure::Fatal(format!("could not start Obscura: {error}")))?;
        let stdin = child.stdin.take().ok_or_else(|| {
            McpFailure::Fatal("Obscura did not provide a standard input pipe".to_owned())
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            McpFailure::Fatal("Obscura did not provide a standard output pipe".to_owned())
        })?;
        let mut session = Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            workspace,
            next_id: 0,
        };
        session
            .request(
                "initialize",
                json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": { "name": "Elucid", "version": env!("CARGO_PKG_VERSION") },
                }),
                INITIALIZE_TIMEOUT,
                cancel,
            )
            .await?;
        let _ = session
            .write_message(&json!({
                "jsonrpc": "2.0",
                "method": "notifications/initialized",
                "params": {},
            }))
            .await;
        Ok(session)
    }

    async fn write_message(&mut self, message: &Value) -> Result<(), McpFailure> {
        let mut line =
            serde_json::to_string(message).map_err(|error| McpFailure::Fatal(error.to_string()))?;
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|error| McpFailure::Fatal(format!("could not write to Obscura: {error}")))?;
        self.stdin
            .flush()
            .await
            .map_err(|error| McpFailure::Fatal(format!("could not flush Obscura input: {error}")))
    }

    async fn request(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
        cancel: Option<&AtomicBool>,
    ) -> Result<Value, McpFailure> {
        if cancel.is_some_and(|cancel| cancel.load(Ordering::SeqCst)) {
            return Err(McpFailure::Fatal(
                "the web request was cancelled".to_owned(),
            ));
        }
        self.next_id = self.next_id.saturating_add(1);
        let id = self.next_id;
        self.write_message(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))
        .await?;
        let read = async {
            loop {
                let mut line = String::new();
                let read = self.stdout.read_line(&mut line).await.map_err(|error| {
                    McpFailure::Fatal(format!("could not read from Obscura: {error}"))
                })?;
                if read == 0 {
                    return Err(McpFailure::Fatal(
                        "the Obscura MCP process closed unexpectedly".to_owned(),
                    ));
                }
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let message: Value = serde_json::from_str(line).map_err(|error| {
                    McpFailure::Fatal(format!("Obscura returned invalid JSON: {error}"))
                })?;
                if message.get("id").and_then(Value::as_u64) == Some(id) {
                    return Ok(message);
                }
            }
        };
        let message = tokio::select! {
            result = tokio::time::timeout(timeout, read) => match result {
                Ok(result) => result?,
                Err(_) => return Err(McpFailure::Fatal(format!("Obscura {method} timed out"))),
            },
            _ = wait_for_cancel(cancel) => {
                return Err(McpFailure::Fatal("the web request was cancelled".to_owned()));
            }
        };
        if let Some(error) = message.get("error") {
            return Err(McpFailure::Fatal(format!(
                "Obscura MCP error: {}",
                error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown error")
            )));
        }
        message.get("result").cloned().ok_or_else(|| {
            McpFailure::Fatal("Obscura returned no result for the MCP request".to_owned())
        })
    }

    async fn call_tool(
        &mut self,
        name: &str,
        arguments: Value,
        cancel: Option<&AtomicBool>,
    ) -> Result<String, McpFailure> {
        let result = self
            .request(
                "tools/call",
                json!({ "name": name, "arguments": arguments }),
                TOOL_TIMEOUT,
                cancel,
            )
            .await?;
        if result
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            return Err(McpFailure::Tool(content_text(&result)));
        }
        Ok(content_text(&result))
    }
}

async fn wait_for_cancel(cancel: Option<&AtomicBool>) {
    match cancel {
        Some(cancel) => {
            while !cancel.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        None => std::future::pending::<()>().await,
    }
}

fn content_text(result: &Value) -> String {
    result
        .get("content")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "Obscura returned no text content.".to_owned())
}

/// Per-agent-turn browser process. It starts lazily and is killed when the
/// manager (and its Obscura session) are dropped.
pub(crate) struct ObscuraBrowser {
    binary: Option<PathBuf>,
    search_enabled: bool,
    setup_error: Option<String>,
    session: Mutex<Option<ObscuraSession>>,
    page: StdMutex<Option<PageInfo>>,
}

impl ObscuraBrowser {
    pub(crate) fn new(runtime: &WebRuntime) -> Self {
        Self {
            binary: runtime.binary.clone(),
            search_enabled: runtime.search_enabled,
            setup_error: runtime.error.clone(),
            session: Mutex::new(None),
            page: StdMutex::new(None),
        }
    }

    pub(crate) fn web_available(&self) -> bool {
        self.binary.is_some()
    }

    pub(crate) fn search_available(&self) -> bool {
        self.search_enabled && self.binary.is_some()
    }

    pub(crate) fn page_info(&self) -> Option<PageInfo> {
        self.page.lock().ok().and_then(|page| page.clone())
    }

    fn clear_page(&self) {
        if let Ok(mut page) = self.page.lock() {
            *page = None;
        }
    }

    async fn call(
        &self,
        tool: &str,
        arguments: Value,
        cancel: Option<&AtomicBool>,
    ) -> Result<String, String> {
        let Some(binary) = &self.binary else {
            return Err(self.setup_error.clone().unwrap_or_else(|| {
                "Obscura is not configured. Choose an Obscura binary in web access settings."
                    .to_owned()
            }));
        };
        let mut session = self.session.lock().await;
        if session.is_none() {
            match ObscuraSession::start(binary, self.search_enabled, cancel).await {
                Ok(started) => {
                    *session = Some(started);
                    self.clear_page();
                }
                Err(McpFailure::Tool(message)) | Err(McpFailure::Fatal(message)) => {
                    return Err(message);
                }
            }
        }
        let result = session
            .as_mut()
            .expect("session was just initialized")
            .call_tool(tool, arguments, cancel)
            .await;
        match result {
            Ok(text) => Ok(text),
            Err(McpFailure::Tool(message)) => Err(message),
            Err(McpFailure::Fatal(message)) => {
                session.take();
                self.clear_page();
                Err(message)
            }
        }
    }

    pub(crate) async fn search(
        &self,
        query: &str,
        limit: usize,
        cancel: Option<&AtomicBool>,
    ) -> Result<String, String> {
        self.call(
            "web_search",
            json!({ "query": query, "limit": limit }),
            cancel,
        )
        .await
    }

    pub(crate) async fn open_page(
        &self,
        url: &str,
        cancel: Option<&AtomicBool>,
    ) -> Result<String, String> {
        let navigation = self
            .call("browser_navigate", json!({ "url": url }), cancel)
            .await?;
        let snapshot = self
            .call(
                "browser_snapshot",
                json!({ "max_chars": SNAPSHOT_CHARS }),
                cancel,
            )
            .await?;
        if let Some(page) = page_info_from_snapshot(&snapshot)
            && let Ok(mut current) = self.page.lock()
        {
            *current = Some(page);
        }
        Ok(format!("{navigation}\n\n{snapshot}"))
    }

    pub(crate) async fn snapshot(&self, cancel: Option<&AtomicBool>) -> Result<String, String> {
        let snapshot = self
            .call(
                "browser_snapshot",
                json!({ "max_chars": SNAPSHOT_CHARS }),
                cancel,
            )
            .await?;
        if let Some(page) = page_info_from_snapshot(&snapshot)
            && let Ok(mut current) = self.page.lock()
        {
            *current = Some(page);
        }
        Ok(snapshot)
    }

    pub(crate) async fn perform_action(
        &self,
        action: WebPageAction,
        cancel: Option<&AtomicBool>,
    ) -> Result<String, String> {
        let (tool, arguments) = match action {
            WebPageAction::Click { reference } => ("browser_click", json!({ "ref": reference })),
            WebPageAction::Fill { reference, value } => (
                "browser_fill_form",
                json!({
                    "fields": [{ "ref": reference, "value": value, "type": "text" }]
                }),
            ),
            WebPageAction::Select { reference, value } => (
                "browser_fill_form",
                json!({
                    "fields": [{ "ref": reference, "value": value, "type": "select" }]
                }),
            ),
            WebPageAction::Check { reference } => (
                "browser_fill_form",
                json!({ "fields": [{ "ref": reference, "type": "check" }] }),
            ),
            WebPageAction::Uncheck { reference } => (
                "browser_fill_form",
                json!({ "fields": [{ "ref": reference, "type": "uncheck" }] }),
            ),
            WebPageAction::Press { key } => ("browser_press_key", json!({ "key": key })),
        };
        self.call(tool, arguments, cancel).await
    }
}

fn page_info_from_snapshot(snapshot: &str) -> Option<PageInfo> {
    let mut url = None;
    let mut title = None;
    for line in snapshot.lines().take(4) {
        if let Some(value) = line.strip_prefix("URL: ") {
            url = Some(value.trim().to_owned());
        } else if let Some(value) = line.strip_prefix("Title: ") {
            title = Some(value.trim().to_owned());
        }
    }
    url.map(|url| PageInfo {
        title: title.unwrap_or_default(),
        url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_url_validation_rejects_local_schemes_and_credentials() {
        assert!(validate_web_url("https://example.com/docs").is_ok());
        assert!(validate_web_url("http://example.com").is_ok());
        assert!(validate_web_url("file:///etc/passwd").is_err());
        assert!(validate_web_url("data:text/html,hello").is_err());
        assert!(validate_web_url("https://user:pass@example.com").is_err());
        assert!(validate_web_url("http://127.0.0.1:3000").is_err());
        assert!(validate_web_url("http://[::1]:3000").is_err());
        assert!(validate_web_url("http://localhost:3000").is_err());
        assert!(validate_web_url("http://metadata.google.internal").is_err());
        assert!(validate_web_url("http://10.0.0.2").is_err());
        assert!(validate_web_url("https://example.com").is_ok());
    }

    #[tokio::test]
    async fn settings_start_disabled_and_reject_missing_binaries() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(&dir.path().join("data")).unwrap();
        let settings = engine.web_settings().unwrap();
        assert!(!settings.enabled);
        assert!(!settings.search_enabled);
        assert!(settings.obscura_path.is_none());

        let error = engine
            .set_web_settings(WebSettings {
                enabled: true,
                search_enabled: true,
                obscura_path: Some("/engine-tests/definitely-missing-obscura".to_owned()),
            })
            .await
            .unwrap_err();
        assert!(matches!(error, EngineError::Web(_)), "{error:?}");

        let settings = engine.web_settings().unwrap();
        assert!(!settings.enabled);
        assert!(!settings.search_enabled);
        assert!(settings.obscura_path.is_none());
    }

    #[test]
    fn snapshot_header_is_parsed() {
        let page = page_info_from_snapshot(
            "URL: https://example.com/docs\nTitle: Example Docs\nref=e1-1 button \"Go\"",
        )
        .expect("page info");
        assert_eq!(page.url, "https://example.com/docs");
        assert_eq!(page.title, "Example Docs");
        assert!(page_info_from_snapshot("no page here").is_none());
    }
}
