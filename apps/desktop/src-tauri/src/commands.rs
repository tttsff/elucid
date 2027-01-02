use engine::{
    AgentApprovalDecision, AgentAttachmentRequest, AgentChangeSetDecision,
    AgentChangeSetDecisionOutcome, AgentChangeSetResult, AgentChangeSetView, AgentContextItem,
    AgentContextPreview, AgentDataUsage, AgentDeleteCounts, AgentFileChangeView, AgentMode,
    AgentPermissionMode, AgentProfileRecord, AgentSendRequest, AgentSessionCreateRequest,
    AgentSessionDetail, AgentSessionView, AgentStreamEvent, AiExplainRequest, AiPreview,
    AiPreviewRequest, AiProviderInput, AiProviderView, AiStreamEvent, ApiHttpResponse,
    ApiOpenApiImport, ApiOriginGrant, ApiPrepareInput, ApiPreparedView, ApiRequestImport,
    ApiRunInput, ApiRunResult, ApiSecretStatus, ApiSpecView, ApiWorkspaceSaveInput,
    ApiWorkspaceView, BackgroundRead, Capabilities, DaemonClient, DaemonResponse,
    EditorLspDiagnosticSnapshot, EditorLspEventEnvelope, EditorSessionCommand, EditorSessionEvent,
    Engine, FastVoiceStatus, FileWriteRequest, GitCommandOutput, GitCommitResult, GitGutterView,
    GitIdentity, GitTrustPreview, GitTrustRecord, GitWriteState, IndexReport, IndexStatus,
    LanguageServerStatus, LanguageServerUpdate, LocalDataStatus, LocalModelsStatusView,
    LspTrustDecision, ManualStart, McpServerInput, McpServerView, McpTestResult, MediaOpenResult,
    MemoryClear, MemoryClearReport, MemoryDeleteReport, MemoryEntryRecord, MemoryEntryView,
    MemoryExportResult, MemoryImportBatchView, MemoryImportOptions, MemoryImportPreview,
    MemoryImportResult, MemoryImportUndoOutcome, MemoryInput, MemoryOverview, MemoryPatch,
    MemoryProposalRecord, MemoryReviewDecision, MemoryReviewOutcome, MemoryScope, MemorySettings,
    MemorySettingsUpdate, MessagingPlatformInput, MessagingStatusView, OmniModelStatus,
    OmniRuntimeSettings, OmniRuntimeStatus, PatchFileRequest, PathSelectionToken, Payload,
    ProjectActionRunView, ProjectConfigView, ProjectSummary, RepeatedQuery, ReplacePrepareRequest,
    RetentionPolicy, RunPlan, RunPlanView, SavedFile, Schedule, ScreenCapture, SearchRequest,
    SearchResponse, SearchStatus, SessionInfo, SessionRead, SessionSearchResponse,
    SkillCreateRequest, SkillCreateScope, SkillDeleteRequest, SkillDetail, SkillExportRequest,
    SkillExportResult, SkillImportDestination, SkillImportPreview, SkillPreview, SkillRootRecord,
    SkillRootScope, SkillRootsUpdateRequest, SkillTrustCurrentEntry, SkillUpdateRequest,
    SkillsOverview, SourceContent, StoryComparison, StoryExportStatus, StructureOverview,
    SymbolContext, TerminalCommand, TerminalEvent, TerminalInfo, TerminalOpenRequest,
    TerminalResult, TestCancelResult, TestCatalogReport, TestRunId, TestRunInfo, TestRunRecord,
    TestRunRequest, TestServiceEvent, TestWatchId, TestWatchInfo, TestWatchStopResult,
    TinyAsrStatus, UcmNode, VoiceAudio, VoiceCaptureInfo, VoiceIdEnrollment, VoiceIdStatus,
    VoiceInputDevice, VoiceLiveEvent, VoiceOutcome, VoicePhase, VoiceRecordingLevel, VoiceSettings,
    VoiceSpeakRequest, VoiceStatus, VoiceTranscript, WebSettings, WebStatus, WorkspaceEvent,
    WorkspaceEventEnvelope, WorkspacePreferences, WorkspacePurgeReport,
};
use engine_domain::{Action, ActionId, SpanId, Story};
use engine_elucid::{
    ElucidApproval, ElucidAuditEntry, ElucidTarget, ElucidTargetProvider, ElucidTask,
};
use engine_plugin::{PluginCapability, PluginManifest, PluginRegistration};
use engine_workspace::snapshot::{SnapshotId, WorkspaceSnapshotSummary, WorkspaceSnapshotV1};
use engine_workspace::write_guard::{
    ApplyCommitRequest, DirtyProbe, DirtyProbeResponse, PathSet, ProjectGeneration,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;
use std::sync::Mutex;
use tauri::ipc::Channel;
use tauri::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize, State};
use tauri_plugin_dialog::DialogExt;
use url::Url;

pub struct DaemonTerminalState {
    pub engine: Engine,
    pub daemon: Option<DaemonClient>,
}

fn daemon_error(response: DaemonResponse) -> String {
    response
        .error
        .unwrap_or_else(|| "daemon request failed".into())
}

fn plugin_client(state: &DaemonTerminalState) -> Result<DaemonClient, String> {
    state
        .daemon
        .clone()
        .ok_or_else(|| "session daemon is not configured".to_owned())
}

fn plugin_unit_response(response: DaemonResponse) -> Result<(), String> {
    if response.ok {
        Ok(())
    } else {
        Err(daemon_error(response))
    }
}

fn validate_preview_url(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw).map_err(|error| format!("invalid preview URL: {error}"))?;
    let allowed = url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && url.port().is_some_and(|port| port != 0)
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none();

    if !allowed {
        return Err(
            "only the local session preview URL (http://127.0.0.1:<port>/) may be opened".into(),
        );
    }
    Ok(url)
}

fn open_preview_url_with<F>(raw: &str, open: F) -> Result<(), String>
where
    F: FnOnce(&str) -> io::Result<()>,
{
    let url = validate_preview_url(raw)?;
    open(url.as_str()).map_err(|error| format!("could not open the preview in a browser: {error}"))
}

/// Open a URL or a folder with the desktop's default application. The `open`
/// crate provides the platform launchers; each one is sanitized first so a
/// browser or file manager started from the AppImage is not handed the
/// AppImage's bundled GTK/WebKit library paths.
fn open_detached(target: impl AsRef<std::ffi::OsStr>) -> io::Result<()> {
    let mut last_error = None;
    for mut command in open::commands(target) {
        engine_env::sanitize(&mut command);
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        match command.spawn() {
            Ok(mut child) => {
                let deadline = std::time::Instant::now() + std::time::Duration::from_millis(300);
                loop {
                    match child.try_wait() {
                        Ok(Some(status)) if status.success() => return Ok(()),
                        Ok(Some(status)) => {
                            last_error =
                                Some(io::Error::other(format!("launcher exited with {status}")));
                            break;
                        }
                        Ok(None) if std::time::Instant::now() >= deadline => {
                            std::thread::spawn(move || {
                                let _ = child.wait();
                            });
                            return Ok(());
                        }
                        Ok(None) => std::thread::sleep(std::time::Duration::from_millis(20)),
                        Err(error) => return Err(error),
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => last_error = Some(error),
            Err(error) => return Err(error),
        }
    }
    Err(last_error.unwrap_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no opener found")))
}

type VoiceWindowGeometry = Option<(PhysicalSize<u32>, PhysicalPosition<i32>, u8)>;

static VOICE_WINDOW_GEOMETRY: Mutex<VoiceWindowGeometry> = Mutex::new(None);

/// Run a Lua snippet in the running Hyprland instance.
fn hyprland_repl(script: &str) -> Option<String> {
    let output = engine_env::command("hyprctl")
        .arg("repl")
        .arg(script)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Ask Hyprland to turn this process' tiled window into a small floating
/// topbar. Returns whether the window was already floating.
fn hyprland_float_topbar(pid: u32) -> Option<bool> {
    let script = format!(
        "local pid = {pid}\n\
         local target = nil\n\
         for _, w in ipairs(hl.get_windows()) do\n\
           if w.pid == pid then target = w end\n\
         end\n\
         if not target then return 'NOTFOUND' end\n\
         local was = target.floating == true\n\
         if not was then hl.dispatch(hl.dsp.window.float({{ action = 'set', window = target }}) ) end\n\
         hl.dispatch(hl.dsp.window.resize({{ x = 680, y = 56, window = target }}))\n\
         local mon = target.workspace.monitor\n\
         local scale = mon.scale or 1\n\
         local mw = mon.width / scale\n\
         local x = (mon.x or 0) + math.max(0, math.floor((mw - 680) / 2))\n\
         hl.dispatch(hl.dsp.window.move({{ x = x, y = (mon.y or 0) + 16, window = target }}))\n\
         hl.dispatch(hl.dsp.window.set_prop({{ window = target, prop = 'border_size', value = 0 }}))\n\
         return 'OK ' .. tostring(was)"
    );
    let out = hyprland_repl(&script)?;
    if out.contains("OK true") {
        Some(true)
    } else if out.contains("OK false") {
        Some(false)
    } else {
        None
    }
}

/// Hand the floating topbar back to Hyprland tiling at its saved size.
fn hyprland_release_topbar(pid: u32, logical_width: f64, logical_height: f64) {
    let script = format!(
        "local pid = {pid}\n\
         local target = nil\n\
         for _, w in ipairs(hl.get_windows()) do\n\
           if w.pid == pid then target = w end\n\
         end\n\
         if not target then return 'NOTFOUND' end\n\
         local bs = hl.get_config('general:border_size') or 2\n\
         hl.dispatch(hl.dsp.window.set_prop({{ window = target, prop = 'border_size', value = bs }}))\n\
         hl.dispatch(hl.dsp.window.resize({{ x = {w}, y = {h}, window = target }}))\n\
         hl.dispatch(hl.dsp.window.float({{ action = 'unset', window = target }}))\n\
         return 'OK'",
        w = logical_width,
        h = logical_height,
    );
    let _ = hyprland_repl(&script);
}

/// Enter or leave compact voice mode.
///
/// Compact mode shrinks the native window to a 680x56 topbar with the desktop
/// visible around it. Tiling compositors (Hyprland) ignore client resize
/// requests for tiled windows, so the runtime first asks Hyprland to float and
/// place this window as a topbar. If no compositor helper applies, it falls
/// back to a borderless fullscreen overlay that still only shows the topbar.
///
/// The command runs on a blocking worker: window requests are queued to the
/// main loop, so sleeping on the main thread would stall the resize itself.
#[tauri::command]
pub async fn voice_window_mode(window: tauri::Window, active: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || voice_window_mode_blocking(window, active))
        .await
        .map_err(|error| error.to_string())?
}

/// Make room below the bar for a question or an answer, or take it back.
#[tauri::command]
pub async fn voice_window_height(window: tauri::Window, height: u32) -> Result<(), String> {
    let height = height.clamp(56, 360);
    tauri::async_runtime::spawn_blocking(move || {
        let mode = VOICE_WINDOW_GEOMETRY
            .lock()
            .map_err(|error| error.to_string())?
            .map(|(_, _, mode)| mode);
        match mode {
            // The overlay has the whole screen already.
            None | Some(3) => Ok(()),
            Some(1 | 2) => {
                let script = format!(
                    "local target = nil\n\
                     for _, w in ipairs(hl.get_windows()) do\n\
                       if w.pid == {pid} then target = w end\n\
                     end\n\
                     if not target then return 'NOTFOUND' end\n\
                     local x, y = target.at.x, target.at.y\n\
                     hl.dispatch(hl.dsp.window.resize({{ x = 680, y = {height}, window = target }}))\n\
                     hl.dispatch(hl.dsp.window.move({{ x = x, y = y, window = target }}))\n\
                     return 'OK'",
                    pid = std::process::id(),
                );
                hyprland_repl(&script)
                    .map(|_| ())
                    .ok_or_else(|| "the desktop did not resize the bar".to_owned())
            }
            Some(_) => window
                .set_size(LogicalSize::new(680.0, f64::from(height)))
                .map_err(|error| error.to_string()),
        }
    })
    .await
    .map_err(|error| error.to_string())?
}

fn voice_window_mode_blocking(window: tauri::Window, active: bool) -> Result<(), String> {
    // Modes stored with the saved geometry:
    // 0 = compact native resize, 1 = compact after Hyprland float,
    // 2 = compact while already floating, 3 = fullscreen overlay fallback.
    if active {
        let size = window.inner_size().map_err(|error| error.to_string())?;
        let position = window.outer_position().map_err(|error| error.to_string())?;
        let mut saved = VOICE_WINDOW_GEOMETRY
            .lock()
            .map_err(|error| error.to_string())?;
        if saved.is_none() {
            *saved = Some((size, position, 0));
        }
        drop(saved);

        window
            .set_min_size(Some(LogicalSize::new(360.0, 56.0)))
            .map_err(|error| error.to_string())?;
        window
            .set_size(LogicalSize::new(680.0, 56.0))
            .map_err(|error| error.to_string())?;
        let x = window
            .current_monitor()
            .ok()
            .flatten()
            .map(|monitor| {
                let scale = monitor.scale_factor();
                (monitor.position().x as f64 + (monitor.size().width as f64 - 680.0 * scale) / 2.0)
                    / scale
            })
            .unwrap_or(24.0);
        window
            .set_position(LogicalPosition::new(x, 16.0))
            .map_err(|error| error.to_string())?;
        window
            .set_always_on_top(true)
            .map_err(|error| error.to_string())?;
        window
            .set_decorations(false)
            .map_err(|error| error.to_string())?;
        window
            .set_skip_taskbar(true)
            .map_err(|error| error.to_string())?;

        let scale = window.scale_factor().unwrap_or(1.0).max(1.0);
        let max_width = (720.0 * scale) as u32;
        let max_height = (140.0 * scale) as u32;
        let is_compact = |window: &tauri::Window| -> bool {
            matches!(window.inner_size(), Ok(current) if current.height <= max_height && current.width <= max_width)
        };

        // Give the compositor a moment to acknowledge the resize; a tiling
        // layout keeps the old window size and is handled below.
        let mut mode = u8::MAX;
        for _ in 0..24 {
            std::thread::sleep(std::time::Duration::from_millis(25));
            if is_compact(&window) {
                mode = 0;
                break;
            }
        }

        if mode == u8::MAX
            && std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
            && let Some(was_floating) = hyprland_float_topbar(std::process::id())
        {
            for _ in 0..16 {
                std::thread::sleep(std::time::Duration::from_millis(25));
                if is_compact(&window) {
                    mode = if was_floating { 2 } else { 1 };
                    break;
                }
            }
        }

        if mode == u8::MAX {
            mode = 3;
            window
                .set_fullscreen(true)
                .map_err(|error| error.to_string())?;
            eprintln!("Elucid voice window: compact mode enabled (overlay fallback)");
        } else if mode == 1 || mode == 2 {
            eprintln!("Elucid voice window: compact mode enabled (floating topbar)");
        } else {
            eprintln!("Elucid voice window: compact mode enabled");
        }
        let mut saved = VOICE_WINDOW_GEOMETRY
            .lock()
            .map_err(|error| error.to_string())?;
        if let Some(entry) = saved.as_mut() {
            entry.2 = mode;
        }
        drop(saved);
        return Ok(());
    }

    let geometry = VOICE_WINDOW_GEOMETRY
        .lock()
        .map_err(|error| error.to_string())?
        .take();
    let Some((size, position, mode)) = geometry else {
        return Ok(());
    };
    let scale = window.scale_factor().unwrap_or(1.0).max(1.0);
    if mode == 3 {
        window
            .set_fullscreen(false)
            .map_err(|error| error.to_string())?;
        std::thread::sleep(std::time::Duration::from_millis(120));
    } else if mode == 1 && std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        hyprland_release_topbar(
            std::process::id(),
            size.width as f64 / scale,
            size.height as f64 / scale,
        );
        std::thread::sleep(std::time::Duration::from_millis(180));
    } else if mode == 2 && std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        let script = format!(
            "local pid = {pid}\n\
             local target = nil\n\
             for _, w in ipairs(hl.get_windows()) do\n\
               if w.pid == pid then target = w end\n\
             end\n\
             if not target then return 'NOTFOUND' end\n\
             local bs = hl.get_config('general:border_size') or 2\n\
             hl.dispatch(hl.dsp.window.set_prop({{ window = target, prop = 'border_size', value = bs }}))\n\
             return 'OK'",
            pid = std::process::id(),
        );
        let _ = hyprland_repl(&script);
        std::thread::sleep(std::time::Duration::from_millis(80));
    }
    window
        .set_min_size(Some(LogicalSize::new(900.0, 600.0)))
        .map_err(|error| error.to_string())?;
    window.set_size(size).map_err(|error| error.to_string())?;
    window
        .set_position(position)
        .map_err(|error| error.to_string())?;
    window
        .set_decorations(true)
        .map_err(|error| error.to_string())?;
    window
        .set_always_on_top(false)
        .map_err(|error| error.to_string())?;
    window
        .set_skip_taskbar(false)
        .map_err(|error| error.to_string())?;
    eprintln!("Elucid voice window: workspace geometry restored");
    Ok(())
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupStatus {
    pub error: Option<String>,
}

#[tauri::command]
pub fn startup_status(status: State<'_, StartupStatus>) -> StartupStatus {
    status.inner().clone()
}

/// Project path passed on the command line (or by macOS "Open with") that the
/// UI should open once it has mounted.
pub struct LaunchProjectState(pub std::sync::Mutex<Option<String>>);

#[tauri::command]
pub fn launch_project_path(state: tauri::State<'_, LaunchProjectState>) -> Option<String> {
    state.0.lock().ok().and_then(|slot| slot.clone())
}

/// Whether this start was `elucid --voice`. Answers yes once.
pub struct LaunchVoiceState(pub std::sync::atomic::AtomicBool);

#[tauri::command]
pub fn take_launch_voice(state: tauri::State<'_, LaunchVoiceState>) -> bool {
    state.0.swap(false, std::sync::atomic::Ordering::SeqCst)
}

#[tauri::command]
pub fn clear_launch_project_path(state: tauri::State<'_, LaunchProjectState>) {
    if let Ok(mut slot) = state.0.lock() {
        *slot = None;
    }
}

#[tauri::command]
pub async fn open_project(
    engine: State<'_, Engine>,
    path: String,
) -> Result<ProjectSummary, String> {
    open_project_core(engine.inner(), path).await
}

#[tauri::command]
pub async fn start_manual(
    engine: State<'_, Engine>,
    request: ManualStart,
) -> Result<SessionInfo, String> {
    start_manual_core(engine.inner(), request).await
}

#[tauri::command]
pub async fn stop_session(engine: State<'_, Engine>) -> Result<(), String> {
    stop_session_core(engine.inner()).await
}

#[tauri::command]
pub async fn get_run_plan(engine: State<'_, Engine>) -> Result<RunPlanView, String> {
    get_run_plan_core(engine.inner()).await
}

#[tauri::command]
pub async fn save_run_plan(
    engine: State<'_, Engine>,
    plan: RunPlan,
) -> Result<RunPlanView, String> {
    save_run_plan_core(engine.inner(), plan).await
}

#[tauri::command]
pub async fn confirm_run_plan(engine: State<'_, Engine>) -> Result<RunPlanView, String> {
    confirm_run_plan_core(engine.inner()).await
}

#[tauri::command]
pub async fn start_plan(engine: State<'_, Engine>) -> Result<SessionInfo, String> {
    start_plan_core(engine.inner()).await
}

#[tauri::command]
pub async fn session_status(engine: State<'_, Engine>) -> Result<Option<SessionInfo>, String> {
    session_status_core(engine.inner()).await
}

#[tauri::command]
pub async fn restart_node(engine: State<'_, Engine>, node_id: String) -> Result<(), String> {
    restart_node_core(engine.inner(), node_id).await
}

#[tauri::command]
pub async fn capabilities(engine: State<'_, Engine>) -> Result<Capabilities, String> {
    capabilities_core(engine.inner()).await
}

#[tauri::command]
pub async fn session_logs(
    engine: State<'_, Engine>,
    node_id: String,
) -> Result<Vec<String>, String> {
    session_logs_core(engine.inner(), node_id).await
}

#[tauri::command]
pub async fn run_terminal_command(
    engine: State<'_, Engine>,
    request: TerminalCommand,
) -> Result<TerminalResult, String> {
    run_terminal_command_core(engine.inner(), request).await
}

#[tauri::command]
pub async fn open_terminal(
    state: State<'_, DaemonTerminalState>,
    request: TerminalOpenRequest,
    channel: Channel<TerminalEvent>,
) -> Result<TerminalInfo, String> {
    if let Some(client) = state.daemon.clone() {
        let root = state
            .engine
            .active_project_root()
            .await
            .ok_or_else(|| "no project open".to_owned())?;
        let response = client
            .request(
                "openTerminal",
                Some(serde_json::json!({
                    "root": root,
                    "request": request.clone(),
                })),
            )
            .map_err(|error| error.to_string())?;
        if !response.ok {
            return Err(daemon_error(response));
        }
        let info: TerminalInfo =
            serde_json::from_value(response.result).map_err(|error| error.to_string())?;
        let subscription = client
            .subscribe_terminal(&info.id)
            .map_err(|error| error.to_string())?;
        for envelope in subscription.buffered {
            let _ = channel.send(envelope.event);
        }
        let channel = channel.clone();
        std::thread::Builder::new()
            .name("elucid-tauri-terminal-events".into())
            .spawn(move || {
                for envelope in subscription.receiver {
                    if channel.send(envelope.event).is_err() {
                        break;
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        return Ok(info);
    }

    let engine = state.engine.clone();
    engine
        .open_terminal(request, move |event| {
            let _ = channel.send(event);
        })
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn write_terminal(
    state: State<'_, DaemonTerminalState>,
    terminal_id: String,
    data: String,
) -> Result<(), String> {
    if let Some(client) = state.daemon.clone() {
        let response = client
            .request(
                "writeTerminal",
                Some(serde_json::json!({
                    "terminalId": terminal_id.clone(),
                    "data": data.clone(),
                })),
            )
            .map_err(|error| error.to_string())?;
        return if response.ok {
            Ok(())
        } else {
            Err(daemon_error(response))
        };
    }
    let engine = state.engine.clone();
    engine
        .write_terminal(&terminal_id, &data)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn resize_terminal(
    state: State<'_, DaemonTerminalState>,
    terminal_id: String,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    if let Some(client) = state.daemon.clone() {
        let response = client
            .request(
                "resizeTerminal",
                Some(serde_json::json!({
                    "terminalId": terminal_id.clone(),
                    "cols": cols,
                    "rows": rows,
                })),
            )
            .map_err(|error| error.to_string())?;
        return if response.ok {
            Ok(())
        } else {
            Err(daemon_error(response))
        };
    }
    let engine = state.engine.clone();
    engine
        .resize_terminal(&terminal_id, cols, rows)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn close_terminal(
    state: State<'_, DaemonTerminalState>,
    terminal_id: String,
) -> Result<(), String> {
    if let Some(client) = state.daemon.clone() {
        let response = client
            .request(
                "closeTerminal",
                Some(serde_json::json!({ "terminalId": terminal_id.clone() })),
            )
            .map_err(|error| error.to_string())?;
        return if response.ok {
            Ok(())
        } else {
            Err(daemon_error(response))
        };
    }
    let engine = state.engine.clone();
    engine
        .close_terminal(&terminal_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn pin_remote_host(
    state: State<'_, DaemonTerminalState>,
    host: String,
    algorithm: String,
    key: String,
) -> Result<(), String> {
    let client = plugin_client(&state)?;
    let response = client
        .request(
            "pinRemoteHost",
            Some(serde_json::json!({ "host": host, "algorithm": algorithm, "key": key })),
        )
        .map_err(|error| error.to_string())?;
    plugin_unit_response(response)
}

#[tauri::command]
pub async fn revoke_remote_host(
    state: State<'_, DaemonTerminalState>,
    host: String,
) -> Result<(), String> {
    let client = plugin_client(&state)?;
    let response = client
        .request(
            "revokeRemoteHost",
            Some(serde_json::json!({ "host": host })),
        )
        .map_err(|error| error.to_string())?;
    plugin_unit_response(response)
}

#[tauri::command]
pub async fn connect_remote_host(
    state: State<'_, DaemonTerminalState>,
    host: String,
) -> Result<(), String> {
    let client = plugin_client(&state)?;
    let response = client
        .request(
            "connectRemoteHost",
            Some(serde_json::json!({ "host": host })),
        )
        .map_err(|error| error.to_string())?;
    plugin_unit_response(response)
}

#[tauri::command]
pub async fn remote_status(
    state: State<'_, DaemonTerminalState>,
    host: String,
) -> Result<bool, String> {
    let client = plugin_client(&state)?;
    let response = client
        .request("remoteStatus", Some(serde_json::json!({ "host": host })))
        .map_err(|error| error.to_string())?;
    if !response.ok {
        return Err(daemon_error(response));
    }
    response
        .result
        .get("paired")
        .and_then(serde_json::Value::as_bool)
        .ok_or_else(|| "daemon returned an invalid remote status".to_owned())
}

#[tauri::command]
pub async fn elucid_computer_use(
    state: State<'_, DaemonTerminalState>,
    task_id: String,
    operation: String,
    payload: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let command = match operation.as_str() {
        "look" => "elucidLook",
        "act" => "elucidAct",
        "check" => "elucidCheck",
        "task" => "elucidTask",
        "stop" => "elucidStop",
        _ => return Err("unknown Elucid operation".into()),
    };
    let client = plugin_client(&state)?;
    let response = client
        .request(
            command,
            Some(serde_json::json!({ "taskId": task_id, "payload": payload })),
        )
        .map_err(|error| error.to_string())?;
    if !response.ok {
        return Err(daemon_error(response));
    }
    Ok(response.result)
}

#[tauri::command]
pub async fn elucid_undo(
    state: State<'_, DaemonTerminalState>,
) -> Result<serde_json::Value, String> {
    let client = plugin_client(&state)?;
    let response = client
        .request("elucidUndo", None)
        .map_err(|error| error.to_string())?;
    if !response.ok {
        return Err(daemon_error(response));
    }
    Ok(response.result)
}

#[tauri::command]
pub async fn elucid_complete(
    state: State<'_, DaemonTerminalState>,
    task_id: String,
) -> Result<serde_json::Value, String> {
    let client = plugin_client(&state)?;
    let response = client
        .request(
            "elucidComplete",
            Some(serde_json::json!({ "taskId": task_id })),
        )
        .map_err(|error| error.to_string())?;
    if !response.ok {
        return Err(daemon_error(response));
    }
    Ok(response.result)
}

#[tauri::command]
pub async fn elucid_mcp(
    state: State<'_, DaemonTerminalState>,
    request: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let client = plugin_client(&state)?;
    let response = client
        .request("elucidMcp", Some(serde_json::json!({ "request": request })))
        .map_err(|error| error.to_string())?;
    if !response.ok {
        return Err(daemon_error(response));
    }
    Ok(response.result)
}

#[tauri::command]
pub async fn register_elucid_target(
    state: State<'_, DaemonTerminalState>,
    id: String,
    provider: ElucidTargetProvider,
    isolated: bool,
) -> Result<ElucidTarget, String> {
    let client = plugin_client(&state)?;
    let response = client
        .request(
            "registerElucidTarget",
            Some(serde_json::json!({ "id": id, "provider": provider, "isolated": isolated })),
        )
        .map_err(|error| error.to_string())?;
    if !response.ok {
        return Err(daemon_error(response));
    }
    serde_json::from_value(response.result).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn create_elucid_task(
    state: State<'_, DaemonTerminalState>,
    target_id: String,
    prompt: String,
) -> Result<ElucidTask, String> {
    let client = plugin_client(&state)?;
    let response = client
        .request(
            "createElucidTask",
            Some(serde_json::json!({ "targetId": target_id, "prompt": prompt })),
        )
        .map_err(|error| error.to_string())?;
    if !response.ok {
        return Err(daemon_error(response));
    }
    serde_json::from_value(response.result).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn request_elucid_approval(
    state: State<'_, DaemonTerminalState>,
    task_id: String,
    action: String,
) -> Result<ElucidApproval, String> {
    let client = plugin_client(&state)?;
    let response = client
        .request(
            "requestElucidApproval",
            Some(serde_json::json!({ "taskId": task_id, "action": action })),
        )
        .map_err(|error| error.to_string())?;
    if !response.ok {
        return Err(daemon_error(response));
    }
    serde_json::from_value(response.result).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn decide_elucid_approval(
    state: State<'_, DaemonTerminalState>,
    task_id: String,
    action: String,
    approved: bool,
) -> Result<(), String> {
    let client = plugin_client(&state)?;
    let response = client
        .request(
            "decideElucidApproval",
            Some(serde_json::json!({
                "taskId": task_id,
                "action": action,
                "approved": approved,
            })),
        )
        .map_err(|error| error.to_string())?;
    plugin_unit_response(response)
}

#[tauri::command]
pub async fn cancel_elucid_task(
    state: State<'_, DaemonTerminalState>,
    task_id: String,
) -> Result<(), String> {
    let client = plugin_client(&state)?;
    let response = client
        .request(
            "cancelElucidTask",
            Some(serde_json::json!({ "taskId": task_id })),
        )
        .map_err(|error| error.to_string())?;
    plugin_unit_response(response)
}

#[tauri::command]
pub async fn list_elucid_targets(
    state: State<'_, DaemonTerminalState>,
) -> Result<Vec<ElucidTarget>, String> {
    elucid_list(state, "listElucidTargets").await
}

#[tauri::command]
pub async fn list_elucid_tasks(
    state: State<'_, DaemonTerminalState>,
) -> Result<Vec<ElucidTask>, String> {
    elucid_list(state, "listElucidTasks").await
}

#[tauri::command]
pub async fn list_elucid_approvals(
    state: State<'_, DaemonTerminalState>,
) -> Result<Vec<ElucidApproval>, String> {
    elucid_list(state, "listElucidApprovals").await
}

#[tauri::command]
pub async fn elucid_audit(
    state: State<'_, DaemonTerminalState>,
) -> Result<Vec<ElucidAuditEntry>, String> {
    elucid_list(state, "elucidAudit").await
}

async fn elucid_list<T: serde::de::DeserializeOwned>(
    state: State<'_, DaemonTerminalState>,
    command: &str,
) -> Result<Vec<T>, String> {
    let client = plugin_client(&state)?;
    let response = client
        .request(command, None)
        .map_err(|error| error.to_string())?;
    if !response.ok {
        return Err(daemon_error(response));
    }
    serde_json::from_value(response.result).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn execute_plugin_command(
    state: State<'_, DaemonTerminalState>,
    id: String,
    command: String,
) -> Result<serde_json::Value, String> {
    let client = plugin_client(&state)?;
    let response = client
        .request(
            "executePluginCommand",
            Some(serde_json::json!({ "id": id, "command": command })),
        )
        .map_err(|error| error.to_string())?;
    if !response.ok {
        return Err(daemon_error(response));
    }
    Ok(response.result)
}

#[tauri::command]
pub async fn list_plugins(
    state: State<'_, DaemonTerminalState>,
) -> Result<Vec<PluginRegistration>, String> {
    let client = plugin_client(&state)?;
    let response = client
        .request("listPlugins", None)
        .map_err(|error| error.to_string())?;
    if !response.ok {
        return Err(daemon_error(response));
    }
    serde_json::from_value(response.result).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn register_plugin(
    state: State<'_, DaemonTerminalState>,
    manifest: PluginManifest,
    root: Option<String>,
) -> Result<(), String> {
    let client = plugin_client(&state)?;
    let payload = match root {
        Some(root) if !root.trim().is_empty() => {
            serde_json::json!({ "manifest": manifest, "root": root })
        }
        _ => serde_json::json!({ "manifest": manifest }),
    };
    let response = client
        .request("registerPlugin", Some(payload))
        .map_err(|error| error.to_string())?;
    plugin_unit_response(response)
}

/// Register a plugin from a `plugin.json` file; the manifest's directory becomes the plugin root.
#[tauri::command]
pub async fn register_plugin_from_path(
    state: State<'_, DaemonTerminalState>,
    path: String,
) -> Result<(), String> {
    let manifest_path = std::path::PathBuf::from(&path);
    let metadata = std::fs::metadata(&manifest_path).map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err("plugin manifest path is not a file".to_owned());
    }
    if metadata.len() > engine_plugin::MAX_MANIFEST_BYTES as u64 {
        return Err("plugin manifest is too large".to_owned());
    }
    let bytes = std::fs::read(&manifest_path).map_err(|error| error.to_string())?;
    let manifest = engine_plugin::parse_manifest(&bytes).map_err(|error| error.to_string())?;
    let root = manifest_path
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned())
        .unwrap_or_default();
    let client = plugin_client(&state)?;
    let response = client
        .request(
            "registerPlugin",
            Some(serde_json::json!({ "manifest": manifest, "root": root })),
        )
        .map_err(|error| error.to_string())?;
    plugin_unit_response(response)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteHostView {
    pub host: String,
    pub paired: bool,
}

#[tauri::command]
pub async fn list_remote_hosts(
    state: State<'_, DaemonTerminalState>,
) -> Result<Vec<RemoteHostView>, String> {
    let client = plugin_client(&state)?;
    let response = client
        .request("listRemoteHosts", None)
        .map_err(|error| error.to_string())?;
    if !response.ok {
        return Err(daemon_error(response));
    }
    serde_json::from_value(response.result).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn trust_plugin(
    state: State<'_, DaemonTerminalState>,
    id: String,
    capabilities: BTreeSet<PluginCapability>,
) -> Result<(), String> {
    let client = plugin_client(&state)?;
    let response = client
        .request(
            "trustPlugin",
            Some(serde_json::json!({ "id": id, "capabilities": capabilities })),
        )
        .map_err(|error| error.to_string())?;
    plugin_unit_response(response)
}

#[tauri::command]
pub async fn enable_plugin(
    state: State<'_, DaemonTerminalState>,
    id: String,
) -> Result<(), String> {
    plugin_state_command(state, "enablePlugin", id).await
}

#[tauri::command]
pub async fn disable_plugin(
    state: State<'_, DaemonTerminalState>,
    id: String,
) -> Result<(), String> {
    plugin_state_command(state, "disablePlugin", id).await
}

#[tauri::command]
pub async fn revoke_plugin(
    state: State<'_, DaemonTerminalState>,
    id: String,
) -> Result<(), String> {
    plugin_state_command(state, "revokePlugin", id).await
}

async fn plugin_state_command(
    state: State<'_, DaemonTerminalState>,
    command: &str,
    id: String,
) -> Result<(), String> {
    let client = plugin_client(&state)?;
    let response = client
        .request(command, Some(serde_json::json!({ "id": id })))
        .map_err(|error| error.to_string())?;
    plugin_unit_response(response)
}

#[tauri::command]
pub async fn plugin_can(
    state: State<'_, DaemonTerminalState>,
    id: String,
    capability: PluginCapability,
) -> Result<bool, String> {
    let client = plugin_client(&state)?;
    let response = client
        .request(
            "pluginCan",
            Some(serde_json::json!({ "id": id, "capability": capability })),
        )
        .map_err(|error| error.to_string())?;
    if !response.ok {
        return Err(daemon_error(response));
    }
    response
        .result
        .get("allowed")
        .and_then(serde_json::Value::as_bool)
        .ok_or_else(|| "daemon returned an invalid capability response".to_owned())
}

#[tauri::command]
pub async fn list_actions(engine: State<'_, Engine>) -> Result<Vec<Action>, String> {
    list_actions_core(engine.inner()).await
}

#[tauri::command]
pub async fn get_story(
    engine: State<'_, Engine>,
    action_id: String,
) -> Result<Option<Story>, String> {
    get_story_core(engine.inner(), action_id).await
}

#[tauri::command]
pub async fn repeated_queries(
    engine: State<'_, Engine>,
    action_id: String,
) -> Result<Vec<RepeatedQuery>, String> {
    let action_id = ActionId::parse(&action_id).map_err(|error| error.to_string())?;
    engine
        .repeated_queries(&action_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn compare_stories(
    engine: State<'_, Engine>,
    before_id: String,
    after_id: String,
) -> Result<Option<StoryComparison>, String> {
    let before = ActionId::parse(&before_id).map_err(|error| error.to_string())?;
    let after = ActionId::parse(&after_id).map_err(|error| error.to_string())?;
    engine
        .compare_stories(&before, &after)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn read_source(engine: State<'_, Engine>, path: String) -> Result<SourceContent, String> {
    read_source_core(engine.inner(), path).await
}

#[tauri::command]
pub async fn read_file(engine: State<'_, Engine>, path: String) -> Result<SourceContent, String> {
    read_file_core(engine.inner(), path).await
}

#[tauri::command]
pub async fn write_file(
    engine: State<'_, Engine>,
    request: FileWriteRequest,
) -> Result<SavedFile, String> {
    write_file_core(engine.inner(), request).await
}

#[tauri::command]
pub async fn delete_file(
    engine: State<'_, Engine>,
    path: String,
    expected_hash: String,
) -> Result<(), String> {
    engine
        .delete_file(&path, &expected_hash)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn rename_file(
    engine: State<'_, Engine>,
    from: String,
    to: String,
    expected_hash: String,
) -> Result<SavedFile, String> {
    engine
        .rename_file(&from, &to, &expected_hash)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn create_folder(
    engine: State<'_, Engine>,
    path: String,
) -> Result<engine::SavedFolder, String> {
    engine
        .create_folder(&path)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn rename_folder(
    engine: State<'_, Engine>,
    from: String,
    to: String,
) -> Result<engine::SavedFolder, String> {
    engine
        .rename_folder(&from, &to)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn delete_folder(engine: State<'_, Engine>, path: String) -> Result<(), String> {
    engine
        .delete_folder(&path)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn node_tracing_enabled(engine: State<'_, Engine>) -> Result<bool, String> {
    engine
        .node_tracing_enabled()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn set_node_tracing_enabled(
    engine: State<'_, Engine>,
    enabled: bool,
) -> Result<bool, String> {
    engine
        .set_node_tracing_enabled(enabled)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn python_tracing_enabled(engine: State<'_, Engine>) -> Result<bool, String> {
    engine
        .python_tracing_enabled()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn set_python_tracing_enabled(
    engine: State<'_, Engine>,
    enabled: bool,
) -> Result<bool, String> {
    engine
        .set_python_tracing_enabled(enabled)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn story_export_status(engine: State<'_, Engine>) -> Result<StoryExportStatus, String> {
    engine
        .story_export_status()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn set_story_export_enabled(
    engine: State<'_, Engine>,
    enabled: bool,
) -> Result<StoryExportStatus, String> {
    engine
        .set_story_export_enabled(enabled)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn rotate_story_export_key(
    engine: State<'_, Engine>,
) -> Result<StoryExportStatus, String> {
    engine
        .rotate_story_export_key()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn set_values_mode(
    engine: State<'_, Engine>,
    enabled: bool,
) -> Result<SessionInfo, String> {
    set_values_mode_core(engine.inner(), enabled).await
}

#[tauri::command]
pub async fn read_payload(
    engine: State<'_, Engine>,
    hash: String,
) -> Result<Option<Payload>, String> {
    read_payload_core(engine.inner(), hash).await
}

#[tauri::command]
pub fn index_status(engine: State<'_, Engine>) -> IndexStatus {
    index_status_core(engine.inner())
}

#[tauri::command]
pub async fn search(
    engine: State<'_, Engine>,
    request: SearchRequest,
) -> Result<SearchResponse, String> {
    search_core(engine.inner(), request).await
}

#[tauri::command]
pub async fn search_status(engine: State<'_, Engine>) -> Result<SearchStatus, String> {
    search_status_core(engine.inner()).await
}

#[tauri::command]
pub async fn prepare_search_model(engine: State<'_, Engine>) -> Result<SearchStatus, String> {
    prepare_search_model_core(engine.inner()).await
}

#[tauri::command]
pub async fn use_search_model_directory(
    engine: State<'_, Engine>,
    path: String,
) -> Result<SearchStatus, String> {
    use_search_model_directory_core(engine.inner(), path).await
}

#[tauri::command]
pub async fn index_report(engine: State<'_, Engine>) -> Result<IndexReport, String> {
    index_report_core(engine.inner()).await
}

#[tauri::command]
pub async fn rebuild_index(engine: State<'_, Engine>) -> Result<(), String> {
    rebuild_index_core(engine.inner()).await
}

#[tauri::command]
pub async fn cancel_index(engine: State<'_, Engine>) -> Result<(), String> {
    cancel_index_core(engine.inner()).await
}

#[tauri::command]
pub async fn delete_index(engine: State<'_, Engine>) -> Result<(), String> {
    delete_index_core(engine.inner()).await
}

#[tauri::command]
pub async fn set_include_excluded(
    engine: State<'_, Engine>,
    include_excluded: bool,
) -> Result<(), String> {
    set_include_excluded_core(engine.inner(), include_excluded).await
}

#[tauri::command]
pub async fn language_servers(
    engine: State<'_, Engine>,
) -> Result<Vec<LanguageServerStatus>, String> {
    language_servers_core(engine.inner()).await
}

#[tauri::command]
pub async fn set_language_server(
    engine: State<'_, Engine>,
    update: LanguageServerUpdate,
) -> Result<Vec<LanguageServerStatus>, String> {
    set_language_server_core(engine.inner(), update).await
}

#[tauri::command]
pub async fn editor_lsp_start(engine: State<'_, Engine>, server_id: String) -> Result<(), String> {
    engine
        .editor_lsp_start(server_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn editor_lsp_set_trust(
    engine: State<'_, Engine>,
    server_id: String,
    decision: LspTrustDecision,
) -> Result<(), String> {
    engine
        .editor_lsp_set_trust(server_id, decision)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn editor_lsp_command(
    engine: State<'_, Engine>,
    server_id: String,
    command: EditorSessionCommand,
) -> Result<(), String> {
    engine
        .editor_lsp_send(server_id, command)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn editor_lsp_stop(engine: State<'_, Engine>, server_id: String) -> Result<(), String> {
    engine
        .editor_lsp_stop(server_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn editor_lsp_diagnostics(
    engine: State<'_, Engine>,
    server_id: Option<String>,
) -> Vec<EditorLspDiagnosticSnapshot> {
    engine.editor_lsp_diagnostics(server_id)
}

#[tauri::command]
pub async fn editor_lsp_subscribe(
    engine: State<'_, Engine>,
    channel: Channel<EditorLspEventEnvelope>,
) -> Result<(), String> {
    let mut events = engine.editor_lsp_subscribe();
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(event) => {
                    if channel.send(event).is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    let _ = channel.send(EditorLspEventEnvelope {
                        server_id: "engine".to_owned(),
                        event: EditorSessionEvent::Error(
                            "editor event stream overflowed; snapshot required".to_owned(),
                        ),
                    });
                    continue;
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn patch_file(
    engine: State<'_, Engine>,
    request: PatchFileRequest,
) -> Result<AgentChangeSetView, String> {
    engine
        .patch_file(request)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn agent_decide_change_set(
    engine: State<'_, Engine>,
    call_id: String,
    decision: AgentChangeSetDecision,
) -> Result<AgentChangeSetDecisionOutcome, String> {
    engine
        .agent_decide_change_set(call_id, decision)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn workspace_confirm_apply(
    engine: State<'_, Engine>,
    apply_id: String,
    generation: ProjectGeneration,
    dirty_paths: PathSet,
) -> Result<AgentChangeSetResult, String> {
    engine
        .workspace_confirm_apply(apply_id, generation, dirty_paths)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn workspace_cancel_apply(
    engine: State<'_, Engine>,
    apply_id: String,
) -> Result<AgentChangeSetResult, String> {
    engine
        .workspace_cancel_apply(apply_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn local_data_status(engine: State<'_, Engine>) -> Result<LocalDataStatus, String> {
    engine
        .local_data_status()
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn purge_raw_checkpoints(engine: State<'_, Engine>) -> Result<usize, String> {
    engine
        .purge_raw_checkpoints()
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn replace_prepare(
    engine: State<'_, Engine>,
    request: ReplacePrepareRequest,
) -> Result<engine_workspace::replace::ReplacePlan, String> {
    engine
        .replace_prepare(request)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn replace_apply(
    engine: State<'_, Engine>,
    plan_id: String,
) -> Result<ApplyCommitRequest, String> {
    engine
        .replace_apply(plan_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn workspace_confirm_replace(
    engine: State<'_, Engine>,
    apply_id: String,
    generation: ProjectGeneration,
    dirty_paths: PathSet,
) -> Result<engine_workspace::replace::ReplaceOutcome, String> {
    engine
        .workspace_confirm_replace(apply_id, generation, dirty_paths)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn replace_cancel(engine: State<'_, Engine>, apply_id: String) -> Result<(), String> {
    engine
        .replace_cancel(apply_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn replace_undo(
    engine: State<'_, Engine>,
    plan_id: String,
) -> Result<BTreeMap<String, String>, String> {
    engine
        .replace_undo(plan_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn git_trust_preview(engine: State<'_, Engine>) -> Result<GitTrustPreview, String> {
    engine
        .git_trust_preview()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn git_trust_grant(
    engine: State<'_, Engine>,
    preview: GitTrustPreview,
) -> Result<GitTrustRecord, String> {
    engine
        .git_trust_grant(preview)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn git_trust_revoke(engine: State<'_, Engine>) -> Result<bool, String> {
    engine
        .git_trust_revoke()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn git_status(engine: State<'_, Engine>) -> Result<GitCommandOutput, String> {
    engine.git_status().await.map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn git_diff(
    engine: State<'_, Engine>,
    path: String,
    cached: bool,
) -> Result<GitCommandOutput, String> {
    engine
        .git_diff(&path, cached)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn git_gutter(
    engine: State<'_, Engine>,
    path: String,
    document_version: u64,
    saved_hash: String,
) -> Result<GitGutterView, String> {
    engine
        .git_gutter(&path, document_version, &saved_hash)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn git_write_state(engine: State<'_, Engine>) -> Result<GitWriteState, String> {
    engine
        .git_write_state()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn git_write_grant(engine: State<'_, Engine>) -> Result<(), String> {
    engine
        .git_write_grant()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn git_stage(
    engine: State<'_, Engine>,
    token: String,
    paths: Vec<String>,
) -> Result<(), String> {
    engine
        .git_stage(token, paths)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn git_unstage(
    engine: State<'_, Engine>,
    token: String,
    paths: Vec<String>,
) -> Result<(), String> {
    engine
        .git_unstage(token, paths)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn git_apply_hunk(
    engine: State<'_, Engine>,
    token: String,
    path: String,
    hunk: String,
    staged: bool,
) -> Result<(), String> {
    engine
        .git_apply_hunk(token, path, hunk, staged)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn git_commit(
    engine: State<'_, Engine>,
    token: String,
    message: String,
    identity: GitIdentity,
) -> Result<GitCommitResult, String> {
    engine
        .git_commit(token, message, identity)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn media_open(
    engine: State<'_, Engine>,
    path: String,
) -> Result<MediaOpenResult, String> {
    engine
        .media_open(&path)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn media_read(engine: State<'_, Engine>, token: String) -> Result<Vec<u8>, String> {
    engine
        .media_read(&token)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn media_revoke(engine: State<'_, Engine>, token: String) -> Result<bool, String> {
    engine
        .media_revoke(&token)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn media_revoke_project(engine: State<'_, Engine>) -> Result<usize, String> {
    engine
        .media_revoke_project()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn workspace_snapshot_list(
    engine: State<'_, Engine>,
) -> Result<Vec<WorkspaceSnapshotSummary>, String> {
    engine
        .workspace_snapshot_list()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn workspace_snapshot_load(
    engine: State<'_, Engine>,
    snapshot_id: SnapshotId,
    generation: ProjectGeneration,
) -> Result<WorkspaceSnapshotV1, String> {
    engine
        .workspace_snapshot_load(snapshot_id, generation)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn workspace_snapshot_save(
    engine: State<'_, Engine>,
    generation: ProjectGeneration,
    snapshot: WorkspaceSnapshotV1,
) -> Result<SnapshotId, String> {
    engine
        .workspace_snapshot_save(generation, snapshot)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn workspace_snapshot_forget(
    engine: State<'_, Engine>,
    snapshot_id: SnapshotId,
    generation: ProjectGeneration,
) -> Result<bool, String> {
    engine
        .workspace_snapshot_forget(snapshot_id, generation)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn workspace_snapshot_forget_global(
    engine: State<'_, Engine>,
    snapshot_id: SnapshotId,
) -> Result<bool, String> {
    engine
        .workspace_snapshot_forget_global(snapshot_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn workspace_snapshot_purge(
    engine: State<'_, Engine>,
    generation: ProjectGeneration,
) -> Result<usize, String> {
    engine
        .workspace_snapshot_purge(generation)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn workspace_report_dirty(
    engine: State<'_, Engine>,
    generation: ProjectGeneration,
    dirty_paths: PathSet,
) -> Result<(), String> {
    engine
        .workspace_report_dirty(generation, dirty_paths)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn workspace_begin_dirty_probe(
    engine: State<'_, Engine>,
    generation: ProjectGeneration,
    paths: PathSet,
) -> Result<DirtyProbe, String> {
    engine
        .workspace_begin_dirty_probe(generation, paths)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn workspace_dirty_probe_response(
    engine: State<'_, Engine>,
    response: DirtyProbeResponse,
) -> Result<(), String> {
    engine
        .workspace_dirty_probe_response(response)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn workspace_expire_dirty_probe(
    engine: State<'_, Engine>,
    request_id: String,
) -> Result<(), String> {
    engine
        .workspace_expire_dirty_probe(request_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn workspace_preferences(engine: State<'_, Engine>) -> WorkspacePreferences {
    engine.workspace_preferences()
}

#[tauri::command]
pub fn workspace_set_preferences(
    engine: State<'_, Engine>,
    preferences: WorkspacePreferences,
) -> Result<WorkspacePurgeReport, String> {
    engine
        .workspace_set_preferences(preferences)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn workspace_subscribe(
    engine: State<'_, Engine>,
    channel: Channel<WorkspaceEventEnvelope>,
) -> Result<(), String> {
    let mut events = engine.workspace_subscribe();
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(event) => {
                    if channel.send(event).is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    let _ = channel.send(WorkspaceEventEnvelope {
                        event: WorkspaceEvent::StreamOverflow,
                    });
                    break;
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn structure_overview(engine: State<'_, Engine>) -> Result<StructureOverview, String> {
    structure_overview_core(engine.inner()).await
}

#[tauri::command]
pub async fn file_outline(engine: State<'_, Engine>, path: String) -> Result<Vec<UcmNode>, String> {
    file_outline_core(engine.inner(), path).await
}

#[tauri::command]
pub async fn symbol_context(
    engine: State<'_, Engine>,
    node_id: String,
) -> Result<SymbolContext, String> {
    symbol_context_core(engine.inner(), node_id).await
}

fn validate_documentation_url(raw: &str) -> Result<Url, String> {
    if raw.len() > 8192 {
        return Err("documentation URL is too long".to_owned());
    }
    let url = Url::parse(raw).map_err(|error| format!("invalid documentation URL: {error}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("documentation links must use http or https".to_owned());
    }
    if url.host_str().is_none() {
        return Err("documentation URL has no host".to_owned());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("documentation URL must not contain credentials".to_owned());
    }
    Ok(url)
}

#[tauri::command]
pub async fn open_documentation_url(url: String) -> Result<(), String> {
    let url = validate_documentation_url(&url)?;
    tauri::async_runtime::spawn_blocking(move || open_detached(url.as_str()))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("could not open the documentation link: {error}"))
}

#[tauri::command]
pub async fn open_validated_link(engine: State<'_, Engine>, url: String) -> Result<(), String> {
    let validated = crate::url_guard::validate_external_link(&url)?;
    open_external(engine, validated.to_string()).await
}

#[tauri::command]
pub async fn open_external(engine: State<'_, Engine>, url: String) -> Result<(), String> {
    let session = engine
        .inner()
        .session_status()
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "there is no active session preview to open".to_owned())?;
    if session.preview_url != url {
        return Err("only the current live session preview URL may be opened".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        open_preview_url_with(&url, |target| open_detached(target))
    })
    .await
    .map_err(|error| error.to_string())?
}

async fn open_project_core(engine: &Engine, path: String) -> Result<ProjectSummary, String> {
    engine
        .open_project(Path::new(&path))
        .await
        .map_err(|error| error.to_string())
}

async fn start_manual_core(engine: &Engine, request: ManualStart) -> Result<SessionInfo, String> {
    engine
        .start_manual(request)
        .await
        .map_err(|error| error.to_string())
}

async fn get_run_plan_core(engine: &Engine) -> Result<RunPlanView, String> {
    engine
        .run_plan_view()
        .await
        .map_err(|error| error.to_string())
}

async fn save_run_plan_core(engine: &Engine, plan: RunPlan) -> Result<RunPlanView, String> {
    engine
        .save_run_plan(plan)
        .await
        .map_err(|error| error.to_string())
}

async fn confirm_run_plan_core(engine: &Engine) -> Result<RunPlanView, String> {
    engine
        .confirm_run_plan()
        .await
        .map_err(|error| error.to_string())
}

async fn start_plan_core(engine: &Engine) -> Result<SessionInfo, String> {
    engine.start_plan().await.map_err(|error| error.to_string())
}

async fn session_status_core(engine: &Engine) -> Result<Option<SessionInfo>, String> {
    engine
        .session_status()
        .await
        .map_err(|error| error.to_string())
}

async fn restart_node_core(engine: &Engine, node_id: String) -> Result<(), String> {
    engine
        .restart_node(&node_id)
        .await
        .map_err(|error| error.to_string())
}

async fn capabilities_core(engine: &Engine) -> Result<Capabilities, String> {
    Ok(engine.capabilities().await)
}

async fn session_logs_core(engine: &Engine, node_id: String) -> Result<Vec<String>, String> {
    engine
        .session_logs(&node_id)
        .await
        .map_err(|error| error.to_string())
}

async fn run_terminal_command_core(
    engine: &Engine,
    request: TerminalCommand,
) -> Result<TerminalResult, String> {
    engine
        .run_terminal_command(request)
        .await
        .map_err(|error| error.to_string())
}

async fn stop_session_core(engine: &Engine) -> Result<(), String> {
    engine
        .stop_session()
        .await
        .map_err(|error| error.to_string())
}

async fn list_actions_core(engine: &Engine) -> Result<Vec<Action>, String> {
    engine
        .project_actions()
        .await
        .map_err(|error| error.to_string())
}

async fn get_story_core(engine: &Engine, action_id: String) -> Result<Option<Story>, String> {
    let action_id = ActionId::parse(&action_id).map_err(|error| error.to_string())?;
    engine
        .story_with_source_fallback(&action_id)
        .await
        .map_err(|error| error.to_string())
}

async fn set_values_mode_core(engine: &Engine, enabled: bool) -> Result<SessionInfo, String> {
    engine
        .set_values_mode(enabled)
        .await
        .map_err(|error| error.to_string())
}

async fn read_payload_core(engine: &Engine, hash: String) -> Result<Option<Payload>, String> {
    engine
        .read_payload(&hash)
        .await
        .map_err(|error| error.to_string())
}

async fn read_source_core(engine: &Engine, path: String) -> Result<SourceContent, String> {
    engine
        .read_source(&path)
        .await
        .map_err(|error| error.to_string())
}

async fn read_file_core(engine: &Engine, path: String) -> Result<SourceContent, String> {
    engine
        .read_file(&path)
        .await
        .map_err(|error| error.to_string())
}

async fn write_file_core(engine: &Engine, request: FileWriteRequest) -> Result<SavedFile, String> {
    engine
        .write_file(request)
        .await
        .map_err(|error| error.to_string())
}

fn index_status_core(engine: &Engine) -> IndexStatus {
    engine.index_status()
}

async fn search_core(engine: &Engine, request: SearchRequest) -> Result<SearchResponse, String> {
    engine
        .search(request)
        .await
        .map_err(|error| error.to_string())
}

async fn search_status_core(engine: &Engine) -> Result<SearchStatus, String> {
    engine
        .search_status()
        .await
        .map_err(|error| error.to_string())
}

async fn prepare_search_model_core(engine: &Engine) -> Result<SearchStatus, String> {
    engine
        .prepare_search_model()
        .await
        .map_err(|error| error.to_string())
}

async fn use_search_model_directory_core(
    engine: &Engine,
    path: String,
) -> Result<SearchStatus, String> {
    engine
        .use_search_model_directory(Path::new(&path))
        .await
        .map_err(|error| error.to_string())
}

async fn index_report_core(engine: &Engine) -> Result<IndexReport, String> {
    engine
        .index_report()
        .await
        .map_err(|error| error.to_string())
}

async fn rebuild_index_core(engine: &Engine) -> Result<(), String> {
    engine
        .rebuild_index()
        .await
        .map_err(|error| error.to_string())
}

async fn cancel_index_core(engine: &Engine) -> Result<(), String> {
    engine
        .cancel_index()
        .await
        .map_err(|error| error.to_string())
}

async fn delete_index_core(engine: &Engine) -> Result<(), String> {
    engine
        .delete_index()
        .await
        .map_err(|error| error.to_string())
}

async fn set_include_excluded_core(engine: &Engine, include_excluded: bool) -> Result<(), String> {
    engine
        .set_include_excluded(include_excluded)
        .await
        .map_err(|error| error.to_string())
}

async fn language_servers_core(engine: &Engine) -> Result<Vec<LanguageServerStatus>, String> {
    engine
        .language_servers()
        .await
        .map_err(|error| error.to_string())
}

async fn set_language_server_core(
    engine: &Engine,
    update: LanguageServerUpdate,
) -> Result<Vec<LanguageServerStatus>, String> {
    engine
        .set_language_server(update)
        .await
        .map_err(|error| error.to_string())
}

async fn structure_overview_core(engine: &Engine) -> Result<StructureOverview, String> {
    engine
        .structure_overview()
        .await
        .map_err(|error| error.to_string())
}

async fn file_outline_core(engine: &Engine, path: String) -> Result<Vec<UcmNode>, String> {
    engine
        .file_outline(&path)
        .await
        .map_err(|error| error.to_string())
}

async fn symbol_context_core(engine: &Engine, node_id: String) -> Result<SymbolContext, String> {
    engine
        .symbol_context(&node_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn voice_code_new_project(
    engine: State<'_, Engine>,
    name: String,
) -> Result<ProjectSummary, String> {
    engine
        .voice_code_new_project(&name)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn voice_code_preview(
    engine: State<'_, Engine>,
) -> Result<engine::VoiceCodePreview, String> {
    let root = engine
        .active_project_root()
        .await
        .ok_or_else(|| "Open or create a project first.".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || engine::preview_info(&root))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn voice_code_snapshot(
    engine: State<'_, Engine>,
    label: String,
) -> Result<engine::VoiceCodeSnapshot, String> {
    let root = engine
        .active_project_root()
        .await
        .ok_or_else(|| "Open or create a project first.".to_owned())?;
    let data_dir = engine.data_dir().to_path_buf();
    tauri::async_runtime::spawn_blocking(move || engine::create_snapshot(&data_dir, &root, &label))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn voice_code_snapshots(
    engine: State<'_, Engine>,
) -> Result<Vec<engine::VoiceCodeSnapshot>, String> {
    let Some(root) = engine.active_project_root().await else {
        return Ok(Vec::new());
    };
    let data_dir = engine.data_dir().to_path_buf();
    tauri::async_runtime::spawn_blocking(move || engine::snapshots(&data_dir, &root))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn voice_code_restore_snapshot(
    engine: State<'_, Engine>,
    id: String,
) -> Result<engine::VoiceCodeSnapshot, String> {
    let root = engine
        .active_project_root()
        .await
        .ok_or_else(|| "Open or create a project first.".to_owned())?;
    let data_dir = engine.data_dir().to_path_buf();
    tauri::async_runtime::spawn_blocking(move || engine::restore_snapshot(&data_dir, &root, &id))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn voice_code_file(
    engine: State<'_, Engine>,
    path: String,
) -> Result<engine::VoiceCodeFileContent, String> {
    let root = engine
        .active_project_root()
        .await
        .ok_or_else(|| "Open or create a project first.".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || engine::read_project_file(&root, &path))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn voice_code_write_form(
    engine: State<'_, Engine>,
    script: String,
) -> Result<engine::VoiceCodePreview, String> {
    let root = engine
        .active_project_root()
        .await
        .ok_or_else(|| "Open or create a project first.".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || engine::write_form_script(&root, &script))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn form_preview(
    script: String,
    view: Option<String>,
    size: Option<u32>,
    mode: Option<String>,
) -> Result<engine::FormPreview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        engine::form_preview(&script, view.as_deref(), size, mode.as_deref())
    })
    .await
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn form_export(
    engine: State<'_, Engine>,
    script: String,
    format: String,
    name: Option<String>,
) -> Result<engine::FormExport, String> {
    let root = engine
        .active_project_root()
        .await
        .ok_or_else(|| "Open or create a project first.".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        engine::form_export(&script, &root, &format, name.as_deref())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn form_spec() -> String {
    engine::form_reference()
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::{IndexRunState, IndexStatus, SearchMode, SearchRequest};
    use engine_search::{HashingEmbedder, ModelAssetState};
    use std::cell::{Cell, RefCell};
    use std::fs;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    const MANUAL_HTTP_SCRIPT: &str = r#"const http=require("node:http");http.createServer((request,response)=>{response.writeHead(200,{"content-type":"text/html"});response.end("<!doctype html><html><head></head><body>ok</body></html>");}).listen(Number(process.env.PORT),"127.0.0.1");"#;

    fn free_port() -> u16 {
        std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    async fn wait_for_index(engine: &Engine) -> IndexStatus {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let status = engine.index_status();
            if status.state != IndexRunState::Running {
                return status;
            }
            if Instant::now() >= deadline {
                panic!("command index did not finish before the deadline: {status:?}");
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[test]
    fn documentation_links_allow_only_web_urls_without_credentials() {
        for valid in [
            "https://example.com/docs",
            "http://127.0.0.1:8080/docs",
            "https://example.com/docs?path=/api#section",
        ] {
            validate_documentation_url(valid).unwrap();
        }
        for invalid in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "mailto:docs@example.com",
            "https://user:password@example.com/docs",
        ] {
            assert!(
                validate_documentation_url(invalid).is_err(),
                "unexpectedly accepted {invalid}"
            );
        }
        let too_long = format!("https://example.com/{}", "a".repeat(8_192));
        assert!(validate_documentation_url(&too_long).is_err());
    }

    #[test]
    fn opens_the_loopback_session_preview_origin() {
        let opened = RefCell::new(None);
        let result = open_preview_url_with("http://127.0.0.1:43123/", |url| {
            *opened.borrow_mut() = Some(url.to_owned());
            Ok(())
        });

        assert!(result.is_ok(), "unexpected error: {result:?}");
        assert_eq!(opened.borrow().as_deref(), Some("http://127.0.0.1:43123/"));
    }

    #[test]
    fn rejects_urls_that_are_not_the_loopback_preview_origin() {
        let invalid = [
            "https://127.0.0.1:43123/",
            "http://localhost:43123/",
            "http://127.0.0.1/",
            "http://127.0.0.1:0/",
            "http://user@127.0.0.1:43123/",
            "http://127.0.0.1:43123/orders",
            "http://127.0.0.1:43123/?x=1",
            "http://127.0.0.1:43123/#x",
            "http://127.0.0.1.evil:43123/",
            "http://[::1]:43123/",
            "file:///etc/passwd",
            "not a url",
        ];

        for raw in invalid {
            let opened = Cell::new(false);
            let result = open_preview_url_with(raw, |_| {
                opened.set(true);
                Ok(())
            });
            assert!(result.is_err(), "expected rejection: {raw}");
            assert!(!opened.get(), "opener was called for: {raw}");
        }
    }

    #[tokio::test]
    async fn command_core_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("web/src")).unwrap();
        fs::write(
            root.join("web/src/App.tsx"),
            "export function App() { return <button>Load order</button>; }\n",
        )
        .unwrap();
        let engine = Engine::new(&dir.path().join("data")).unwrap();

        let summary = open_project_core(&engine, root.to_string_lossy().into_owned())
            .await
            .unwrap();
        assert_eq!(summary.files, 0);
        assert_eq!(summary.root, root.canonicalize().unwrap().to_string_lossy());
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert_eq!(status.files, 1);

        let session = start_manual_core(
            &engine,
            ManualStart {
                program: "node".into(),
                args: vec!["-e".into(), MANUAL_HTTP_SCRIPT.into()],
                port: free_port(),
            },
        )
        .await
        .unwrap();
        assert!(session.preview_url.starts_with("http://127.0.0.1:"));
        assert!(list_actions_core(&engine).await.unwrap().is_empty());
        assert!(
            get_story_core(&engine, ActionId::generate().to_string())
                .await
                .unwrap()
                .is_none()
        );

        let source = read_source_core(&engine, "web/src/App.tsx".into())
            .await
            .unwrap();
        assert!(source.content.contains("Load order"));

        stop_session_core(&engine).await.unwrap();
        stop_session_core(&engine).await.unwrap();
    }

    #[tokio::test]
    async fn file_edit_command_cores_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/app.ts"), "old\n").unwrap();
        let engine = Engine::new(&dir.path().join("data")).unwrap();
        open_project_core(&engine, root.to_string_lossy().into_owned())
            .await
            .unwrap();

        let read = read_file_core(&engine, "src/app.ts".into()).await.unwrap();
        assert_eq!(read.content, "old\n");
        let saved = write_file_core(
            &engine,
            FileWriteRequest {
                path: "src/app.ts".into(),
                content: "new\n".into(),
                expected_hash: Some(read.file_hash),
                create: false,
            },
        )
        .await
        .unwrap();
        assert_eq!(saved.path, "src/app.ts");
        assert_eq!(
            fs::read_to_string(root.join("src/app.ts")).unwrap(),
            "new\n"
        );
    }

    #[tokio::test]
    async fn command_core_index_and_structure_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("web/src")).unwrap();
        fs::write(
            root.join("web/src/App.tsx"),
            "export function App() { return <button>Load order</button>; }\n",
        )
        .unwrap();
        let engine = Engine::new(&dir.path().join("data")).unwrap();

        let summary = open_project_core(&engine, root.to_string_lossy().into_owned())
            .await
            .unwrap();
        assert_eq!(summary.files, 0);
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert_eq!(status.files, 1);
        assert_eq!(index_status_core(&engine).state, IndexRunState::Ready);

        let report = index_report_core(&engine).await.unwrap();
        assert_eq!(report.files.len(), 1);
        assert!(
            report
                .providers
                .iter()
                .any(|provider| provider.id == "tree-sitter")
        );
        let overview = structure_overview_core(&engine).await.unwrap();
        assert_eq!(overview.files.len(), 1);
        assert!(overview.total_symbols > 0);
        let outline = file_outline_core(&engine, "web/src/App.tsx".into())
            .await
            .unwrap();
        let app = outline
            .iter()
            .find(|node| node.name == "App")
            .expect("App outline node");
        let context = symbol_context_core(&engine, app.id.0.clone())
            .await
            .unwrap();
        assert_eq!(context.node.name, "App");

        set_include_excluded_core(&engine, true).await.unwrap();
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert!(status.include_excluded);
        rebuild_index_core(&engine).await.unwrap();
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        cancel_index_core(&engine).await.unwrap();
        delete_index_core(&engine).await.unwrap();
        let status = index_status_core(&engine);
        assert_eq!(status.state, IndexRunState::Idle);
        assert_eq!(status.files, 0);
        assert!(index_report_core(&engine).await.unwrap().files.is_empty());
        let empty = structure_overview_core(&engine).await.unwrap();
        assert!(empty.files.is_empty());
        assert_eq!(empty.total_symbols, 0);
    }

    #[tokio::test]
    async fn command_core_reports_engine_errors_as_strings() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(&dir.path().join("data")).unwrap();
        assert_eq!(index_status_core(&engine).state, IndexRunState::Idle);
        assert!(index_report_core(&engine).await.is_err());
        assert!(structure_overview_core(&engine).await.is_err());
        assert!(file_outline_core(&engine, "x".into()).await.is_err());

        let start = start_manual_core(
            &engine,
            ManualStart {
                program: "sleep".into(),
                args: vec!["5".into()],
                port: 43123,
            },
        )
        .await
        .unwrap_err();
        assert_eq!(start, "no project is open");

        let source = read_source_core(&engine, "web/src/App.tsx".into())
            .await
            .unwrap_err();
        assert_eq!(source, "no project is open");

        let project = open_project_core(
            &engine,
            dir.path().join("missing").to_string_lossy().into_owned(),
        )
        .await
        .unwrap_err();
        assert!(!project.is_empty());
    }

    #[tokio::test]
    async fn get_story_rejects_invalid_action_ids() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(&dir.path().join("data")).unwrap();

        let error = get_story_core(&engine, "not-a-ulid".into())
            .await
            .unwrap_err();

        assert!(error.contains("ULID"), "unexpected error: {error}");
    }
    #[tokio::test]
    async fn language_server_command_cores_require_a_project_and_known_ids() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("web/src")).unwrap();
        fs::write(
            root.join("web/src/App.tsx"),
            "export function App() { return <button>Load order</button>; }\n",
        )
        .unwrap();
        let engine = Engine::new(&dir.path().join("data")).unwrap();

        assert_eq!(
            language_servers_core(&engine).await.unwrap_err(),
            "no project is open"
        );
        assert_eq!(
            set_language_server_core(
                &engine,
                engine::LanguageServerUpdate {
                    id: "typescript".into(),
                    enabled: true,
                    command: None,
                },
            )
            .await
            .unwrap_err(),
            "no project is open"
        );

        open_project_core(&engine, root.to_string_lossy().into_owned())
            .await
            .unwrap();
        let statuses = language_servers_core(&engine).await.unwrap();
        assert_eq!(statuses.len(), 5);
        assert!(
            statuses
                .iter()
                .all(|status| status.state == engine::LanguageServerState::Disabled)
        );
        let unknown = set_language_server_core(
            &engine,
            engine::LanguageServerUpdate {
                id: "not-a-language-server".into(),
                enabled: true,
                command: None,
            },
        )
        .await
        .unwrap_err();
        assert!(unknown.contains("unknown language server"), "{unknown}");
        wait_for_index(&engine).await;
    }

    #[tokio::test]
    async fn language_server_setting_round_trips_through_the_command_core() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("web/src")).unwrap();
        fs::write(
            root.join("web/src/App.tsx"),
            "export function App() { return <button>Load order</button>; }\n",
        )
        .unwrap();
        let engine = Engine::new(&dir.path().join("data")).unwrap();
        open_project_core(&engine, root.to_string_lossy().into_owned())
            .await
            .unwrap();
        wait_for_index(&engine).await;
        let statuses = set_language_server_core(
            &engine,
            engine::LanguageServerUpdate {
                id: "typescript".into(),
                enabled: true,
                command: Some("definitely-missing-typescript-lsp".into()),
            },
        )
        .await
        .unwrap();
        let typescript = statuses
            .iter()
            .find(|status| status.id == "typescript")
            .unwrap();
        assert!(typescript.enabled);
        assert_eq!(
            typescript.configured_command.as_deref(),
            Some("definitely-missing-typescript-lsp")
        );
        assert_eq!(typescript.state, engine::LanguageServerState::Missing);
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        let report = index_report_core(&engine).await.unwrap();
        assert!(
            report
                .providers
                .iter()
                .all(|provider| provider.id != "lsp:typescript")
        );
    }

    #[tokio::test]
    async fn search_command_cores_round_trip_and_serialize_camel_case() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("web/src")).unwrap();
        fs::write(
            root.join("web/src/cart.ts"),
            "export function getCart() { return loadCart(); }\nexport function checkoutCart() { return sendOrder(getCart()); }\n",
        )
        .unwrap();
        let engine =
            Engine::new_with_embedder(&dir.path().join("data"), Arc::new(HashingEmbedder::new()))
                .unwrap();

        let request = SearchRequest {
            query: "checkoutCart".into(),
            mode: SearchMode::Literal,
            limit: Some(5),
        };
        let error = search_core(&engine, request).await.unwrap_err();
        assert_eq!(error, "no project is open");
        let status = search_status_core(&engine).await.unwrap();
        assert!(status.project_root.is_none());
        assert_eq!(status.model.state, ModelAssetState::Ready);
        assert_eq!(status.model.model.id, "hash-test");
        assert!(status.model_loaded);

        open_project_core(&engine, root.to_string_lossy().into_owned())
            .await
            .unwrap();
        assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);
        let status = prepare_search_model_core(&engine).await.unwrap();
        assert!(status.model_loaded);
        assert!(status.chunks > 0);
        assert_eq!(status.embedded_chunks, status.chunks);
        assert_eq!(status.model.state, ModelAssetState::Ready);

        let response = search_core(
            &engine,
            SearchRequest {
                query: "checkoutCart".into(),
                mode: SearchMode::Hybrid,
                limit: None,
            },
        )
        .await
        .unwrap();
        assert!(response.semantic_used);
        assert!(!response.results.is_empty());
        let encoded = serde_json::to_value(&response).unwrap();
        for key in [
            "query",
            "requestedMode",
            "effectiveMode",
            "results",
            "total",
            "tookMs",
            "semanticUsed",
            "warnings",
        ] {
            assert!(encoded.get(key).is_some(), "missing {key} in {encoded}");
        }
        assert!(encoded["results"][0].get("chunkId").is_some());
        assert!(encoded["results"][0].get("matchedBy").is_some());

        let encoded_status = serde_json::to_value(&status).unwrap();
        for key in [
            "projectRoot",
            "indexed",
            "indexing",
            "revision",
            "chunks",
            "embeddedChunks",
            "model",
            "modelLoaded",
            "embedding",
            "message",
        ] {
            assert!(
                encoded_status.get(key).is_some(),
                "missing {key} in {encoded_status}"
            );
        }
        for key in [
            "bytesDownloaded",
            "totalBytes",
            "error",
            "directory",
            "model",
        ] {
            assert!(
                encoded_status["model"].get(key).is_some(),
                "missing model.{key} in {encoded_status}"
            );
        }
        assert!(encoded_status["embedding"].get("embedded").is_some());
        assert!(encoded_status["embedding"].get("total").is_some());

        let invalid_directory = use_search_model_directory_core(&engine, "/tmp/not-a-model".into())
            .await
            .unwrap_err();
        assert!(
            invalid_directory.contains("injected embedder"),
            "unexpected error: {invalid_directory}"
        );
        let empty = search_core(
            &engine,
            SearchRequest {
                query: "   ".into(),
                mode: SearchMode::Literal,
                limit: None,
            },
        )
        .await
        .unwrap_err();
        assert!(empty.contains("search query is empty"), "{empty}");
    }
    #[tokio::test]
    async fn tauri_run_plan_commands_require_project_and_round_trip_camel_case() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("README.md"), "Demo\n").unwrap();
        fs::write(root.join("main.rs"), "fn main() {}\n").unwrap();
        let engine = Engine::new(&dir.path().join("data")).unwrap();

        let missing = get_run_plan_core(&engine).await.unwrap_err();
        assert!(missing.contains("no project is open"), "{missing}");
        assert!(session_status_core(&engine).await.unwrap().is_none());

        open_project_core(&engine, root.to_string_lossy().into_owned())
            .await
            .unwrap();
        assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);

        let plan: RunPlan = serde_json::from_value(serde_json::json!({
            "schemaVersion": 1,
            "title": "command plan",
            "source": "generic_launcher",
            "preview": null,
            "prep": [],
            "nodes": [{
                "id": "app",
                "label": "app",
                "kind": "app",
                "command": { "program": "sleep", "args": ["30"] },
                "cwd": ".",
                "env": {},
                "ports": [],
                "readiness": [{ "kind": "process", "timeoutMs": 5000 }],
                "dependsOn": [],
                "ownership": "engine_owned",
                "evidence": []
            }],
            "detectedFingerprint": null,
            "confirmedFingerprint": null,
            "createdAtMs": 1,
            "updatedAtMs": 2
        }))
        .unwrap();
        let view = save_run_plan_core(&engine, plan).await.unwrap();
        let value = serde_json::to_value(&view).unwrap();
        assert_eq!(value["confirmationRequired"], serde_json::json!(true));
        assert!(value.get("saved").is_some());
        assert!(value.get("detected").is_some());
        assert!(
            start_plan_core(&engine)
                .await
                .unwrap_err()
                .contains("not been confirmed")
        );
        let confirmed = confirm_run_plan_core(&engine).await.unwrap();
        assert!(!confirmed.confirmation_required);
        let session = start_plan_core(&engine).await.unwrap();
        assert_eq!(session.nodes.len(), 1);
        let session_value = serde_json::to_value(&session).unwrap();
        assert!(session_value.get("sessionId").is_some());
        assert!(session_value.get("planFingerprint").is_some());
        assert!(session_value.get("nodes").is_some());
        assert!(session_value.get("capabilities").is_some());
        assert!(session_value.get("recorderInjection").is_some());
        assert!(session_value["nodes"][0].get("ports").is_some());
        assert!(session_value["nodes"][0].get("readiness").is_some());
        let status = session_status_core(&engine).await.unwrap().unwrap();
        assert_eq!(status.session_id, session.session_id);
        restart_node_core(&engine, "app".into()).await.unwrap();
        stop_session_core(&engine).await.unwrap();
    }
    #[tokio::test]
    async fn tauri_capability_log_and_terminal_cores_round_trip_without_secret_env() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("README.md"), "Demo\n").unwrap();
        fs::write(root.join("main.rs"), "fn main() {}\n").unwrap();
        let engine = Engine::new(&dir.path().join("data")).unwrap();
        let before = capabilities_core(&engine).await.unwrap();
        assert_eq!(before.reading.state, "unavailable");
        assert_eq!(before.otlp.state, "unavailable");

        open_project_core(&engine, root.to_string_lossy().into_owned())
            .await
            .unwrap();
        assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);
        assert!(session_logs_core(&engine, "app".into()).await.is_err());
        assert!(
            run_terminal_command_core(
                &engine,
                TerminalCommand {
                    program: "sh".into(),
                    args: vec!["-c".into(), "echo terminal".into()],
                },
            )
            .await
            .unwrap_err()
            .contains("no session")
        );

        let session = start_manual_core(
            &engine,
            ManualStart {
                program: "node".into(),
                args: vec!["-e".into(), MANUAL_HTTP_SCRIPT.into()],
                port: free_port(),
            },
        )
        .await
        .unwrap();
        let capabilities = capabilities_core(&engine).await.unwrap();
        assert_eq!(capabilities.launch.state, "manual");
        assert_eq!(capabilities.preview.state, "available");
        assert_eq!(capabilities.recorder.state, "pending");
        assert_eq!(capabilities.otlp.state, "available");
        assert_eq!(capabilities.ai.state, "not_configured");
        assert_eq!(capabilities.runtime_adapters[0].state, "unavailable");
        let capability_value = serde_json::to_value(&capabilities).unwrap();
        assert!(capability_value["reading"].get("ucmNodes").is_some());
        assert!(capability_value["search"].get("modelState").is_some());
        assert!(capability_value["languageServers"].get("total").is_some());
        assert!(
            !capability_value.to_string().contains("ENGINE_OTLP_TOKEN"),
            "capability payload must not expose session env"
        );

        let session_value = serde_json::to_value(&session).unwrap();
        assert!(
            !session_value.to_string().contains("ENGINE_OTLP_TOKEN"),
            "session payload must not expose session env"
        );
        assert!(session_value["capabilities"]["preview"].is_object());
        assert!(session_value["capabilities"]["runtimeAdapters"].is_array());
        let logs = session_logs_core(&engine, session.nodes[0].id.clone())
            .await
            .unwrap();
        assert!(logs.len() <= 200);

        let result = run_terminal_command_core(
            &engine,
            TerminalCommand {
                program: "sh".into(),
                args: vec![
                    "-c".into(),
                    "printf '%s' \"$ENGINE_SESSION_ID\"; printf '%s' terminal-core-ok".into(),
                ],
            },
        )
        .await
        .unwrap();
        assert_eq!(result.exit_code, Some(0));
        let output = result.output.join("\n");
        assert!(output.contains(&session.session_id.to_string()));
        assert!(output.contains("terminal-core-ok"));
        assert!(!output.contains("ENGINE_OTLP_TOKEN="));
        let actions = list_actions_core(&engine).await.unwrap();
        let action = actions
            .iter()
            .find(|action| action.id == result.action_id)
            .expect("terminal action must be listed");
        assert_eq!(action.kind, engine_domain::ActionKind::Command);
        let story = get_story_core(&engine, result.action_id.to_string())
            .await
            .unwrap()
            .unwrap();
        assert!(story.steps.iter().any(|step| {
            step.step.kind == engine_domain::StepKind::Process
                && step.step.attributes["engine.terminal"] == true
        }));
        stop_session_core(&engine).await.unwrap();
        let after = capabilities_core(&engine).await.unwrap();
        assert_eq!(after.preview.state, "unavailable");
        assert_eq!(after.otlp.state, "unavailable");
    }

    #[test]
    fn tauri_uses_the_elucid_product_name_and_window_title() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["productName"], "Elucid");
        assert_eq!(config["app"]["windows"][0]["title"], "Elucid");
        assert!(
            config["bundle"]["longDescription"]
                .as_str()
                .is_some_and(|description| description.starts_with("Elucid "))
        );
    }

    #[test]
    fn tauri_linux_desktop_entries_show_and_launch_elucid() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["productName"], "Elucid");
        for section in ["deb", "rpm", "pacman"] {
            let template = config["bundle"]["linux"][section]["desktopTemplate"]
                .as_str()
                .unwrap_or_else(|| panic!("{section} needs a desktop template"));
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(template);
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(
                text.contains("Name=Elucid"),
                "{section} template must show Elucid"
            );
            assert!(
                text.contains("StartupWMClass=elucid"),
                "{section} template must keep the Elucid launch identity"
            );
            assert!(
                text.contains("Exec={{exec}}"),
                "{section} template must still launch the app binary"
            );
        }
    }

    #[test]
    fn tauri_csp_allows_only_the_loopback_preview_surface() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let security = &config["app"]["security"];
        let csp = security["csp"].as_str().expect("a CSP is configured");
        assert!(csp.contains("frame-src http://127.0.0.1:*"));
        assert!(csp.contains("connect-src 'self' ipc: http://ipc.localhost http://127.0.0.1:*"));
        assert!(csp.contains("script-src 'self'"));
        assert!(!csp.contains("frame-src *"));
        assert!(!csp.contains("script-src 'unsafe-inline'"));
        assert!(security.get("dangerousRemoteDomainIpcAccess").is_none());
        assert!(security.get("dangerousUseHttpScheme").is_none());
    }
}

#[tauri::command]
pub async fn agent_sessions(engine: State<'_, Engine>) -> Result<Vec<AgentSessionView>, String> {
    engine
        .agent_sessions()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn agent_session(
    engine: State<'_, Engine>,
    session_id: String,
) -> Result<AgentSessionDetail, String> {
    engine
        .agent_session(&session_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn agent_create_session(
    engine: State<'_, Engine>,
    request: AgentSessionCreateRequest,
) -> Result<AgentSessionView, String> {
    engine
        .agent_create_session(request)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn agent_set_mode(
    engine: State<'_, Engine>,
    session_id: String,
    mode: AgentMode,
) -> Result<AgentSessionView, String> {
    engine
        .agent_set_mode(&session_id, mode)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn agent_set_permission_mode(
    engine: State<'_, Engine>,
    session_id: String,
    permission_mode: AgentPermissionMode,
) -> Result<AgentSessionView, String> {
    engine
        .agent_set_permission_mode(&session_id, permission_mode)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn project_config(engine: State<'_, Engine>) -> Result<ProjectConfigView, String> {
    engine
        .project_config()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn run_project_action(
    engine: State<'_, Engine>,
    action_id: String,
) -> Result<ProjectActionRunView, String> {
    engine
        .run_project_action(&action_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn agent_delete_session(
    engine: State<'_, Engine>,
    session_id: String,
) -> Result<bool, String> {
    engine
        .agent_delete_session(&session_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn agent_profile(
    engine: State<'_, Engine>,
) -> Result<Option<AgentProfileRecord>, String> {
    engine
        .agent_profile()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn set_agent_profile(
    engine: State<'_, Engine>,
    content: String,
) -> Result<Option<AgentProfileRecord>, String> {
    engine
        .set_agent_profile(&content)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn memory_entries(
    engine: State<'_, Engine>,
    scope: Option<MemoryScope>,
    limit: Option<u32>,
) -> Result<Vec<MemoryEntryView>, String> {
    engine
        .memory_entries(scope, limit)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn memory_search(
    engine: State<'_, Engine>,
    query: String,
    scope: Option<MemoryScope>,
    limit: Option<u32>,
) -> Result<Vec<MemoryEntryView>, String> {
    engine
        .memory_search(&query, scope, limit)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn memory_overview(engine: State<'_, Engine>) -> Result<MemoryOverview, String> {
    engine
        .memory_overview()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn memory_create(
    engine: State<'_, Engine>,
    input: MemoryInput,
) -> Result<MemoryEntryRecord, String> {
    engine
        .memory_create(input)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn memory_update(
    engine: State<'_, Engine>,
    patch: MemoryPatch,
) -> Result<MemoryEntryRecord, String> {
    engine
        .memory_update(patch)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn memory_delete(
    engine: State<'_, Engine>,
    id: String,
) -> Result<MemoryDeleteReport, String> {
    engine
        .memory_delete(&id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn memory_set_pinned(
    engine: State<'_, Engine>,
    id: String,
    pinned: bool,
) -> Result<MemoryEntryView, String> {
    engine
        .memory_set_pinned(&id, pinned)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn memory_proposals(
    engine: State<'_, Engine>,
    limit: Option<u32>,
) -> Result<Vec<MemoryProposalRecord>, String> {
    engine
        .memory_proposals(limit)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn memory_review(
    engine: State<'_, Engine>,
    decision: MemoryReviewDecision,
) -> Result<MemoryReviewOutcome, String> {
    engine
        .memory_review(decision)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn memory_clear(
    engine: State<'_, Engine>,
    clear: MemoryClear,
) -> Result<MemoryClearReport, String> {
    engine
        .memory_clear(clear)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn memory_export(
    engine: State<'_, Engine>,
    destination_token: String,
) -> Result<MemoryExportResult, String> {
    engine
        .memory_export(&destination_token)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn memory_import_preview(
    engine: State<'_, Engine>,
    source_token: String,
    options: Option<MemoryImportOptions>,
) -> Result<MemoryImportPreview, String> {
    engine
        .memory_import_preview(&source_token, options)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn memory_import(
    engine: State<'_, Engine>,
    review_token: String,
    expected_digest: String,
    options: Option<MemoryImportOptions>,
) -> Result<MemoryImportResult, String> {
    engine
        .memory_import(&review_token, &expected_digest, options)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn memory_import_batches(
    engine: State<'_, Engine>,
) -> Result<Vec<MemoryImportBatchView>, String> {
    engine
        .memory_import_batches()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn memory_import_undo(
    engine: State<'_, Engine>,
    batch_id: String,
) -> Result<MemoryImportUndoOutcome, String> {
    engine
        .memory_import_undo(&batch_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn session_search(
    engine: State<'_, Engine>,
    query: String,
    project_id: Option<String>,
    current_only: Option<bool>,
    limit: Option<u32>,
) -> Result<SessionSearchResponse, String> {
    engine
        .session_search(
            &query,
            project_id.as_deref(),
            current_only.unwrap_or(false),
            limit,
        )
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn session_read(
    engine: State<'_, Engine>,
    session_id: String,
    offset: Option<u32>,
    limit: Option<u32>,
) -> Result<SessionRead, String> {
    engine
        .session_read(&session_id, offset, limit)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn memory_settings(engine: State<'_, Engine>) -> Result<MemorySettings, String> {
    engine.memory_settings().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_memory_settings(
    engine: State<'_, Engine>,
    settings: MemorySettingsUpdate,
) -> Result<MemorySettings, String> {
    engine
        .set_memory_settings(settings)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn agent_data_usage(engine: State<'_, Engine>) -> Result<AgentDataUsage, String> {
    engine.agent_data_usage().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn delete_all_agent_memory(engine: State<'_, Engine>) -> Result<AgentDeleteCounts, String> {
    engine
        .delete_all_agent_memory()
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn delete_all_agent_data(engine: State<'_, Engine>) -> Result<AgentDeleteCounts, String> {
    engine
        .delete_all_agent_data()
        .map_err(|error| error.to_string())
}

/// Pass events on to the interface until the sender is done.
fn forward<T>(
    channel: Channel<T>,
) -> (
    tokio::sync::mpsc::UnboundedSender<T>,
    tauri::async_runtime::JoinHandle<()>,
)
where
    T: serde::Serialize + Clone + Send + Sync + 'static,
{
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let task = tauri::async_runtime::spawn(async move {
        while let Some(event) = receiver.recv().await {
            if channel.send(event).is_err() {
                break;
            }
        }
    });
    (sender, task)
}

#[tauri::command]
pub async fn agent_send(
    engine: State<'_, Engine>,
    request: AgentSendRequest,
    channel: Channel<AgentStreamEvent>,
) -> Result<(), String> {
    let (sender, forwarding) = forward(channel);
    let result = engine
        .agent_send(request, sender)
        .await
        .map_err(|error| error.to_string());
    let _ = forwarding.await;
    result
}

#[tauri::command]
pub async fn agent_create_voice_session(
    engine: State<'_, Engine>,
) -> Result<AgentSessionView, String> {
    engine
        .agent_create_voice_session()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn agent_send_voice_code(
    engine: State<'_, Engine>,
    request: AgentSendRequest,
    channel: Channel<AgentStreamEvent>,
) -> Result<(), String> {
    let (sender, forwarding) = forward(channel);
    let result = engine
        .agent_send_voice_code(request, sender)
        .await
        .map_err(|error| error.to_string());
    let _ = forwarding.await;
    result
}

#[tauri::command]
pub async fn agent_send_voice(
    engine: State<'_, Engine>,
    request: AgentSendRequest,
    channel: Channel<AgentStreamEvent>,
) -> Result<(), String> {
    let (sender, forwarding) = forward(channel);
    let result = engine
        .agent_send_voice(request, sender)
        .await
        .map_err(|error| error.to_string());
    let _ = forwarding.await;
    result
}

/// Start listening. Events come until the conversation is stopped.
#[tauri::command]
pub async fn voice_live_start(
    engine: State<'_, Engine>,
    consent_remote: bool,
    channel: Channel<VoiceLiveEvent>,
) -> Result<(), String> {
    let (sender, _) = forward(channel);
    engine
        .voice_live_start(consent_remote, sender)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn voice_live_stop(engine: State<'_, Engine>) -> Result<(), String> {
    engine
        .voice_live_stop()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn voice_live_phase(engine: State<'_, Engine>, phase: VoicePhase) {
    engine.voice_live_phase(phase);
}

#[tauri::command]
pub fn voice_live_mute(engine: State<'_, Engine>, muted: bool) {
    engine.voice_live_mute(muted);
}

#[tauri::command]
pub fn voice_live_say(
    engine: State<'_, Engine>,
    text: String,
    language: Option<String>,
    more: bool,
) {
    engine.voice_live_say(&text, language.as_deref(), more);
}

#[tauri::command]
pub async fn voice_typed(engine: State<'_, Engine>, text: String) -> Result<VoiceOutcome, String> {
    engine
        .voice_typed(text)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn voice_live_hush(engine: State<'_, Engine>) {
    engine.voice_live_hush();
}

#[tauri::command]
pub fn fast_voice_status(engine: State<'_, Engine>) -> FastVoiceStatus {
    engine.fast_voice_status()
}

#[tauri::command]
pub async fn prepare_fast_voice(engine: State<'_, Engine>) -> Result<FastVoiceStatus, String> {
    engine
        .prepare_fast_voice()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn use_fast_voice(engine: State<'_, Engine>, on: bool) -> Result<VoiceStatus, String> {
    engine.use_fast_voice(on).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn resolve_attachments(
    engine: State<'_, Engine>,
    session_id: String,
    requests: Vec<AgentAttachmentRequest>,
) -> Result<Vec<AgentContextItem>, String> {
    engine
        .resolve_attachments(&session_id, requests)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn agent_story_context(
    engine: State<'_, Engine>,
    action_id: String,
    step_id: Option<String>,
) -> Result<AgentContextItem, String> {
    let action_id = ActionId::parse(&action_id).map_err(|error| error.to_string())?;
    let step_id = step_id
        .map(|id| SpanId::parse(&id))
        .transpose()
        .map_err(|error| error.to_string())?;
    engine
        .agent_story_context(&action_id, step_id.as_ref())
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn preview_attachments(
    engine: State<'_, Engine>,
    session_id: String,
    requests: Vec<AgentAttachmentRequest>,
) -> Result<AgentContextPreview, String> {
    engine
        .preview_attachments(&session_id, requests)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn agent_preview_context(
    engine: State<'_, Engine>,
    session_id: String,
    profile_id: Option<String>,
    context_items: Vec<AgentContextItem>,
) -> Result<AgentContextPreview, String> {
    engine
        .agent_preview_context(&session_id, profile_id.as_deref(), context_items)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn agent_restore_file_change(
    engine: State<'_, Engine>,
    change_id: String,
) -> Result<AgentFileChangeView, String> {
    engine
        .agent_restore_file_change(&change_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn agent_restore_session_changes(
    engine: State<'_, Engine>,
    session_id: String,
) -> Result<Vec<AgentFileChangeView>, String> {
    engine
        .agent_restore_session_changes(&session_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn local_models_status(
    engine: State<'_, Engine>,
) -> Result<LocalModelsStatusView, String> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || engine.local_models_status())
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn local_model_download(
    engine: State<'_, Engine>,
    model_id: String,
    quant_id: String,
) -> Result<LocalModelsStatusView, String> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || engine.local_model_download(&model_id, &quant_id))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn local_model_set_binary_path(
    engine: State<'_, Engine>,
    path: String,
) -> Result<LocalModelsStatusView, String> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || engine.local_model_set_binary_path(&path))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn local_model_use(
    engine: State<'_, Engine>,
    model_id: String,
    quant_id: String,
) -> Result<LocalModelsStatusView, String> {
    engine
        .local_model_use(&model_id, &quant_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn local_model_stop(engine: State<'_, Engine>) -> Result<LocalModelsStatusView, String> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || engine.local_model_stop())
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn messaging_status(engine: State<'_, Engine>) -> MessagingStatusView {
    engine.messaging_status()
}

#[tauri::command]
pub fn messaging_decide_pairing(
    engine: State<'_, Engine>,
    code: String,
    approve: bool,
) -> Result<MessagingStatusView, String> {
    engine
        .messaging_decide_pairing(&code, approve)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn messaging_revoke_user(
    engine: State<'_, Engine>,
    platform: String,
    user_id: String,
) -> Result<MessagingStatusView, String> {
    engine
        .messaging_revoke_user(&platform, &user_id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn messaging_save_platform(
    engine: State<'_, Engine>,
    platform: String,
    input: MessagingPlatformInput,
) -> Result<MessagingStatusView, String> {
    engine
        .messaging_save_platform(&platform, input)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn messaging_set_enabled(
    engine: State<'_, Engine>,
    enabled: bool,
) -> Result<MessagingStatusView, String> {
    engine
        .messaging_set_enabled(enabled)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn messaging_restart(engine: State<'_, Engine>) -> Result<MessagingStatusView, String> {
    engine
        .messaging_restart()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn agent_approve(
    engine: State<'_, Engine>,
    call_id: String,
    decision: AgentApprovalDecision,
) -> Result<(), String> {
    engine
        .agent_approve(&call_id, decision)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn agent_allow_command_for_session(
    engine: State<'_, Engine>,
    call_id: String,
) -> Result<engine::SessionCommandRule, String> {
    engine
        .agent_allow_command_for_session(&call_id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn agent_session_command_rules(
    engine: State<'_, Engine>,
    session_id: String,
) -> Result<Vec<engine::SessionCommandRule>, String> {
    engine
        .agent_session_command_rules(&session_id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn agent_revoke_session_command_rule(
    engine: State<'_, Engine>,
    session_id: String,
    rule_id: String,
) -> Result<bool, String> {
    engine
        .agent_revoke_session_command_rule(&session_id, &rule_id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn agent_sandbox_status(engine: State<'_, Engine>) -> engine::SandboxStatus {
    engine.agent_sandbox_status()
}

#[tauri::command]
pub fn agent_cancel(engine: State<'_, Engine>, session_id: Option<String>) {
    match session_id.as_deref().filter(|id| !id.is_empty()) {
        Some(session_id) => engine.agent_cancel_session(session_id),
        None => engine.agent_cancel(),
    }
}

#[tauri::command]
pub async fn agent_apply_workspace(
    engine: State<'_, Engine>,
    session_id: String,
) -> Result<Vec<String>, String> {
    engine
        .agent_apply_workspace(&session_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn ai_providers(engine: State<'_, Engine>) -> Result<Vec<AiProviderView>, String> {
    engine.ai_providers().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn ai_save_provider(
    engine: State<'_, Engine>,
    input: AiProviderInput,
) -> Result<AiProviderView, String> {
    engine
        .ai_save_provider(input)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn ai_delete_provider(engine: State<'_, Engine>, id: String) -> Result<bool, String> {
    engine
        .ai_delete_provider(&id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn ai_set_default_provider(engine: State<'_, Engine>, id: String) -> Result<(), String> {
    engine
        .ai_set_default_provider(&id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn ai_set_key(
    engine: State<'_, Engine>,
    id: String,
    key: String,
) -> Result<engine::AiKeyStatus, String> {
    engine
        .ai_set_key(&id, &key)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn ai_clear_key(engine: State<'_, Engine>, id: String) -> Result<engine::AiKeyStatus, String> {
    engine.ai_clear_key(&id).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn ai_test_provider(engine: State<'_, Engine>, id: String) -> Result<String, String> {
    engine
        .ai_test_provider(&id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn ai_list_models(engine: State<'_, Engine>, id: String) -> Result<Vec<String>, String> {
    engine
        .ai_list_models(&id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn ai_preview(
    engine: State<'_, Engine>,
    request: AiPreviewRequest,
    profile_id: Option<String>,
) -> Result<AiPreview, String> {
    engine
        .ai_preview_for_provider(request, profile_id.as_deref())
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn ai_explain(
    engine: State<'_, Engine>,
    request: AiExplainRequest,
    channel: Channel<AiStreamEvent>,
) -> Result<(), String> {
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let forward = tauri::async_runtime::spawn(async move {
        while let Some(event) = receiver.recv().await {
            if channel.send(event).is_err() {
                break;
            }
        }
    });
    let result = engine
        .ai_explain(request, sender)
        .await
        .map_err(|error| error.to_string());
    let _ = forward.await;
    result
}

#[tauri::command]
pub fn ai_cancel(engine: State<'_, Engine>) {
    engine.ai_cancel();
}

#[tauri::command]
pub async fn code_completion_status(
    engine: State<'_, Engine>,
) -> Result<engine::CodeCompletionStatus, String> {
    Ok(engine.code_completion_status().await)
}

#[tauri::command]
pub async fn code_complete(
    engine: State<'_, Engine>,
    request_id: u64,
    request: engine::CodeCompletionRequest,
) -> Result<engine::CodeCompletionView, String> {
    engine
        .code_complete(request_id, request)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn code_completion_cancel(engine: State<'_, Engine>) {
    engine.code_completion_cancel();
}

#[tauri::command]
pub fn ai_history(engine: State<'_, Engine>) -> Result<Vec<engine::AiAnswerView>, String> {
    engine.ai_history().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn ai_delete_answer(engine: State<'_, Engine>, id: String) -> Result<bool, String> {
    engine
        .ai_delete_answer(&id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn ai_clear_history(engine: State<'_, Engine>) -> Result<usize, String> {
    engine.ai_clear_history().map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn api_workspace(engine: State<'_, Engine>) -> Result<ApiWorkspaceView, String> {
    engine
        .api_workspace()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn api_save_workspace(
    engine: State<'_, Engine>,
    input: ApiWorkspaceSaveInput,
) -> Result<ApiWorkspaceView, String> {
    engine
        .api_save_workspace(input)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn api_set_secret(
    engine: State<'_, Engine>,
    name: String,
    value: String,
) -> Result<ApiSecretStatus, String> {
    engine
        .api_set_secret(&name, &value)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn api_clear_secret(
    engine: State<'_, Engine>,
    name: String,
) -> Result<ApiSecretStatus, String> {
    engine
        .api_clear_secret(&name)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn api_prepare_request(
    engine: State<'_, Engine>,
    input: ApiPrepareInput,
) -> Result<ApiPreparedView, String> {
    engine
        .api_prepare_request(input)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn api_approve_prepared(
    engine: State<'_, Engine>,
    prepared_id: String,
) -> Result<ApiPreparedView, String> {
    engine
        .api_approve_prepared(&prepared_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn api_execute_prepared(
    engine: State<'_, Engine>,
    prepared_id: String,
) -> Result<ApiHttpResponse, String> {
    engine
        .api_execute_prepared(&prepared_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn api_spec_view(engine: State<'_, Engine>, path: String) -> Result<ApiSpecView, String> {
    engine
        .api_spec_view(&path)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn api_import_openapi(
    engine: State<'_, Engine>,
    path: String,
) -> Result<ApiOpenApiImport, String> {
    engine
        .api_import_openapi(&path)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn api_run_prepared(
    engine: State<'_, Engine>,
    input: ApiRunInput,
) -> Result<ApiRunResult, String> {
    engine
        .api_run_prepared(input)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn api_import_curl(
    engine: State<'_, Engine>,
    command: String,
) -> Result<ApiRequestImport, String> {
    engine
        .api_import_curl(&command)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn api_import_postman(
    engine: State<'_, Engine>,
    path: String,
) -> Result<ApiRequestImport, String> {
    engine
        .api_import_postman(&path)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn api_history(
    engine: State<'_, Engine>,
) -> Result<Vec<engine::ApiHistoryEntry>, String> {
    engine
        .api_history()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn api_clear_history(
    engine: State<'_, Engine>,
) -> Result<Vec<engine::ApiHistoryEntry>, String> {
    engine
        .api_clear_history()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn api_trusted_origins(engine: State<'_, Engine>) -> Result<Vec<ApiOriginGrant>, String> {
    engine
        .api_trusted_origins()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn api_revoke_origin(
    engine: State<'_, Engine>,
    origin: String,
) -> Result<Vec<ApiOriginGrant>, String> {
    engine
        .api_revoke_origin(&origin)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn voice_status(engine: State<'_, Engine>) -> Result<VoiceStatus, String> {
    engine.voice_status().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn voice_set_settings(
    engine: State<'_, Engine>,
    settings: VoiceSettings,
) -> Result<VoiceStatus, String> {
    engine
        .set_voice_settings(settings)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn voice_devices(
    engine: State<'_, Engine>,
    backend: Option<String>,
) -> Result<Vec<VoiceInputDevice>, String> {
    engine
        .voice_devices(backend)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn voice_start_recording(
    engine: State<'_, Engine>,
    consent_remote: bool,
) -> Result<VoiceCaptureInfo, String> {
    engine
        .voice_start_recording(consent_remote)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn voice_recording_level(
    engine: State<'_, Engine>,
) -> Result<VoiceRecordingLevel, String> {
    engine
        .voice_recording_level()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn voice_stop_recording(engine: State<'_, Engine>) -> Result<VoiceTranscript, String> {
    engine
        .voice_stop_recording()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn voice_cancel_recording(engine: State<'_, Engine>) -> Result<(), String> {
    engine
        .voice_cancel_recording()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn voice_speak(
    engine: State<'_, Engine>,
    request: VoiceSpeakRequest,
) -> Result<VoiceAudio, String> {
    engine
        .voice_speak(request)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn omni_model_status(engine: State<'_, Engine>) -> Result<OmniModelStatus, String> {
    Ok(engine.omni_model_status())
}

#[tauri::command]
pub async fn prepare_omni_model(engine: State<'_, Engine>) -> Result<OmniModelStatus, String> {
    engine
        .prepare_omni_model()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn use_omni_model_directory(
    engine: State<'_, Engine>,
    path: String,
) -> Result<OmniModelStatus, String> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        engine
            .use_omni_model_directory(std::path::Path::new(&path))
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn set_omni_quant(
    engine: State<'_, Engine>,
    quant: String,
) -> Result<OmniModelStatus, String> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        engine
            .set_omni_quant(&quant)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn system_hardware(engine: State<'_, Engine>) -> Result<engine::HardwareInfo, String> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || engine.system_hardware())
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn omni_runtime_settings(engine: State<'_, Engine>) -> Result<OmniRuntimeSettings, String> {
    Ok(engine.omni_runtime_settings())
}

#[tauri::command]
pub fn set_omni_runtime_settings(
    engine: State<'_, Engine>,
    settings: OmniRuntimeSettings,
) -> Result<OmniRuntimeSettings, String> {
    engine
        .set_omni_runtime_settings(settings)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn omni_runtime_status(engine: State<'_, Engine>) -> Result<OmniRuntimeStatus, String> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || engine.omni_runtime_status())
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn omni_runtime_start(engine: State<'_, Engine>) -> Result<OmniRuntimeStatus, String> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        engine
            .omni_runtime_start()
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn omni_runtime_stop(engine: State<'_, Engine>) -> Result<OmniRuntimeStatus, String> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        engine
            .omni_runtime_stop()
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn omni_use_for_voice(engine: State<'_, Engine>) -> Result<VoiceStatus, String> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        engine
            .omni_use_for_voice()
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn tinyasr_status(engine: State<'_, Engine>) -> Result<TinyAsrStatus, String> {
    Ok(engine.tinyasr_status())
}

#[tauri::command]
pub async fn prepare_tinyasr_model(
    engine: State<'_, Engine>,
    pack: Option<String>,
) -> Result<TinyAsrStatus, String> {
    engine
        .prepare_tinyasr_model(pack)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn tinyasr_use_for_voice(engine: State<'_, Engine>) -> Result<VoiceStatus, String> {
    engine
        .tinyasr_use_for_voice()
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn voice_id_status(engine: State<'_, Engine>) -> VoiceIdStatus {
    engine.voice_id_status()
}

#[tauri::command]
pub async fn prepare_voice_id_model(engine: State<'_, Engine>) -> Result<VoiceIdStatus, String> {
    engine
        .prepare_voice_id_model()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn voice_id_enroll_start(engine: State<'_, Engine>) -> Result<(), String> {
    engine
        .voice_id_enroll_start()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn voice_id_enroll_finish(
    engine: State<'_, Engine>,
) -> Result<VoiceIdEnrollment, String> {
    engine
        .voice_id_enroll_finish()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn voice_id_enroll_cancel(engine: State<'_, Engine>) -> Result<(), String> {
    engine
        .voice_id_enroll_cancel()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn voice_id_reset(engine: State<'_, Engine>) -> Result<VoiceIdStatus, String> {
    engine.voice_id_reset().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn voice_id_set_enabled(
    engine: State<'_, Engine>,
    enabled: bool,
) -> Result<VoiceIdStatus, String> {
    engine
        .voice_id_set_enabled(enabled)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn agent_tasks(engine: State<'_, Engine>) -> Result<Vec<engine::AgentTask>, String> {
    engine.list_agent_tasks().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn agent_task_runs(engine: State<'_, Engine>) -> Result<Vec<engine::AgentTaskRun>, String> {
    engine.agent_task_runs().map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn agent_task_add(
    engine: State<'_, Engine>,
    input: engine::AgentTaskInput,
) -> Result<engine::AgentTask, String> {
    let root = engine
        .active_project_root()
        .await
        .ok_or_else(|| "Open a project before scheduling an agent task.".to_owned())?;
    engine
        .add_agent_task(input, &root)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn agent_task_remove(engine: State<'_, Engine>, id: String) -> Result<bool, String> {
    engine
        .remove_agent_task(&id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn agent_task_run_now(
    engine: State<'_, Engine>,
    id: String,
) -> Result<engine::AgentTaskRun, String> {
    engine
        .agent_task_run_now(&id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn list_schedules(engine: State<'_, Engine>) -> Result<Vec<Schedule>, String> {
    engine.list_schedules().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn remove_schedule(engine: State<'_, Engine>, id: String) -> Result<bool, String> {
    engine
        .remove_schedule(&id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn list_routines(engine: State<'_, Engine>) -> Result<Vec<engine::VoiceRoutine>, String> {
    engine.list_routines().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn add_routine(
    engine: State<'_, Engine>,
    trigger: String,
    steps: Vec<String>,
) -> Result<engine::VoiceRoutine, String> {
    engine
        .add_routine(&trigger, steps)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn remove_routine(engine: State<'_, Engine>, id: String) -> Result<bool, String> {
    engine
        .remove_routine(&id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn list_cameras(engine: State<'_, Engine>) -> Vec<engine::CameraDevice> {
    engine.list_cameras()
}

#[tauri::command]
pub async fn capture_camera(
    engine: State<'_, Engine>,
    device: Option<String>,
) -> Result<engine::CameraCapture, String> {
    let engine = engine.inner().clone();
    tokio::task::spawn_blocking(move || engine.capture_camera(device.as_deref()))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn camera_live_start(
    engine: State<'_, Engine>,
    device: Option<String>,
    channel: Channel<engine::CameraLiveEvent>,
) -> Result<(), String> {
    let (sender, _) = forward(channel);
    engine.camera_live_start(device.as_deref(), sender)
}

#[tauri::command]
pub fn camera_live_stop(engine: State<'_, Engine>) {
    engine.camera_live_stop();
}

#[tauri::command]
pub fn computer_capabilities(engine: State<'_, Engine>) -> engine::ComputerCapabilities {
    engine.computer_capabilities()
}

#[tauri::command]
pub async fn voice_background_read(
    engine: State<'_, Engine>,
    request: String,
) -> Result<BackgroundRead, String> {
    engine
        .voice_background_read(request)
        .await
        .map_err(|error| error.to_string())
}

/// On a worker: taking the picture must not hold up the window.
#[tauri::command]
pub async fn voice_capture_screen(engine: State<'_, Engine>) -> Result<ScreenCapture, String> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || engine.capture_screen())
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn mcp_servers(engine: State<'_, Engine>) -> Result<Vec<McpServerView>, String> {
    engine.mcp_servers().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn mcp_save_server(
    engine: State<'_, Engine>,
    input: McpServerInput,
) -> Result<McpServerView, String> {
    engine
        .mcp_save_server(input)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn mcp_remove_server(
    engine: State<'_, Engine>,
    id: String,
) -> Result<Vec<McpServerView>, String> {
    engine
        .mcp_remove_server(&id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn mcp_set_enabled(
    engine: State<'_, Engine>,
    id: String,
    enabled: bool,
) -> Result<McpServerView, String> {
    engine
        .mcp_set_enabled(&id, enabled)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn mcp_test_server(
    engine: State<'_, Engine>,
    id: String,
) -> Result<McpTestResult, String> {
    engine
        .mcp_test_server(&id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn mcp_approve_server(
    engine: State<'_, Engine>,
    id: String,
) -> Result<McpServerView, String> {
    engine
        .mcp_approve_server(&id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn web_status(engine: State<'_, Engine>) -> Result<WebStatus, String> {
    engine.web_status().await.map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn set_web_settings(
    engine: State<'_, Engine>,
    settings: WebSettings,
) -> Result<WebStatus, String> {
    engine
        .set_web_settings(settings)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn retention_policy(engine: State<'_, Engine>) -> Result<RetentionPolicy, String> {
    engine.retention_policy().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_retention_policy(
    engine: State<'_, Engine>,
    policy: RetentionPolicy,
) -> Result<RetentionPolicy, String> {
    engine
        .set_retention_policy(policy)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn evidence_usage(engine: State<'_, Engine>) -> Result<engine::EvidenceUsage, String> {
    engine.evidence_usage().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn prune_evidence(engine: State<'_, Engine>) -> Result<engine::PruneReport, String> {
    engine.prune_evidence().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn delete_all_evidence(engine: State<'_, Engine>, include_pinned: bool) -> Result<(), String> {
    engine
        .delete_all_evidence(include_pinned)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn pin_action(
    engine: State<'_, Engine>,
    action_id: String,
    pinned: bool,
) -> Result<bool, String> {
    let action_id = action_id
        .parse::<engine_domain::ActionId>()
        .map_err(|error| error.to_string())?;
    engine
        .pin_action(&action_id, pinned)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn test_discover(
    engine: State<'_, Engine>,
    refresh: bool,
) -> Result<TestCatalogReport, String> {
    test_discover_core(engine.inner(), refresh).await
}

async fn test_discover_core(engine: &Engine, refresh: bool) -> Result<TestCatalogReport, String> {
    engine
        .discover_tests(refresh)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn test_start_run(
    engine: State<'_, Engine>,
    request: TestRunRequest,
    channel: Channel<TestServiceEvent>,
) -> Result<TestRunInfo, String> {
    test_start_run_core(engine.inner(), request, move |event| {
        let _ = channel.send(event);
    })
    .await
}

async fn test_start_run_core(
    engine: &Engine,
    request: TestRunRequest,
    on_event: impl Fn(TestServiceEvent) + Send + 'static,
) -> Result<TestRunInfo, String> {
    engine
        .start_test_run(request, on_event)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn test_cancel_run(
    engine: State<'_, Engine>,
    run_id: String,
) -> Result<TestCancelResult, String> {
    test_cancel_run_core(engine.inner(), run_id).await
}

async fn test_cancel_run_core(engine: &Engine, run_id: String) -> Result<TestCancelResult, String> {
    let run_id = TestRunId::parse(&run_id).map_err(|error| error.to_string())?;
    engine
        .cancel_test_run(&run_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn test_start_watch(
    engine: State<'_, Engine>,
    request: TestRunRequest,
    channel: Channel<TestServiceEvent>,
) -> Result<TestWatchInfo, String> {
    test_start_watch_core(engine.inner(), request, move |event| {
        let _ = channel.send(event);
    })
    .await
}

async fn test_start_watch_core(
    engine: &Engine,
    request: TestRunRequest,
    on_event: impl Fn(TestServiceEvent) + Send + 'static,
) -> Result<TestWatchInfo, String> {
    engine
        .start_test_watch(request, on_event)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn test_stop_watch(
    engine: State<'_, Engine>,
    watch_id: String,
) -> Result<TestWatchStopResult, String> {
    test_stop_watch_core(engine.inner(), watch_id).await
}

async fn test_stop_watch_core(
    engine: &Engine,
    watch_id: String,
) -> Result<TestWatchStopResult, String> {
    let watch_id = TestWatchId::parse(&watch_id).map_err(|error| error.to_string())?;
    engine
        .stop_test_watch(&watch_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn test_recent_runs(engine: State<'_, Engine>) -> Result<Vec<TestRunInfo>, String> {
    test_recent_runs_core(engine.inner()).await
}

async fn test_recent_runs_core(engine: &Engine) -> Result<Vec<TestRunInfo>, String> {
    engine
        .recent_test_runs()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn test_results(
    engine: State<'_, Engine>,
    run_id: Option<String>,
) -> Result<Option<TestRunRecord>, String> {
    test_results_core(engine.inner(), run_id).await
}

async fn test_results_core(
    engine: &Engine,
    run_id: Option<String>,
) -> Result<Option<TestRunRecord>, String> {
    let run_id = match run_id {
        Some(run_id) => Some(TestRunId::parse(&run_id).map_err(|error| error.to_string())?),
        None => None,
    };
    engine
        .get_test_results(run_id.as_ref())
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn diagnostics(engine: State<'_, Engine>) -> Result<serde_json::Value, String> {
    engine
        .diagnostics()
        .await
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod test_service_command_tests {
    use super::*;
    use engine::{
        TestItem, TestItemKind, TestOutputStream, TestResult, TestRunInfo, TestRunPhase,
        TestRunStatus, TestScope, TestServiceEvent, TestServiceEventKind, TestStatus,
        TestWatchState, TestWatchTrigger,
    };
    use std::fs;
    use std::path::PathBuf;
    use std::time::Duration;

    const UNKNOWN_RUN_ID: &str = "run_01ARZ3NDEKTSV4RRFFQ69G5FAX";
    const UNKNOWN_WATCH_ID: &str = "watch_01ARZ3NDEKTSV4RRFFQ69G5FAX";

    fn ctrf_report() -> String {
        serde_json::json!({
            "reportFormat": "CTRF",
            "specVersion": "0.3.0",
            "results": {
                "tool": {"name": "fake"},
                "summary": {
                    "tests": 1,
                    "passed": 1,
                    "failed": 0,
                    "skipped": 0,
                    "pending": 0,
                    "other": 0,
                    "start": 1700000000000u64,
                    "stop": 1700000000050u64
                },
                "tests": [
                    {"name": "core passes", "status": "passed", "duration": 3}
                ]
            }
        })
        .to_string()
    }

    fn project() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let data = dir.path().join("data");
        fs::create_dir_all(root.join(".engine/test-reports")).unwrap();
        fs::create_dir_all(root.join("scripts")).unwrap();
        fs::write(
            root.join(".engine/tests.json"),
            serde_json::json!({
                "version": 1,
                "commands": [{
                    "id": "browser",
                    "label": "Browser tests",
                    "program": "sh",
                    "args": ["scripts/run.sh"],
                    "cwd": ".",
                    "report": {"format": "ctrf", "path": ".engine/test-reports/report.json"}
                }]
            })
            .to_string(),
        )
        .unwrap();
        let report = ctrf_report()
            .replace("1700000000000", "$now")
            .replace("1700000000050", "$((now + 50))");
        fs::write(
            root.join("scripts/run.sh"),
            format!(
                "#!/bin/sh\nnow=$(( $(date +%s) * 1000 ))\ncat > .engine/test-reports/report.json <<ELUCID_EOF\n{report}\nELUCID_EOF\n"
            ),
        )
        .unwrap();
        (dir, root, data)
    }

    #[test]
    fn test_commands_are_registered_in_generate_handler() {
        let lib = include_str!("lib.rs");
        let start = lib
            .find("tauri::generate_handler![")
            .expect("generate_handler! exists");
        let relative_end = lib[start..]
            .find("])")
            .expect("generate_handler! terminates");
        let block = &lib[start..start + relative_end];
        for command in [
            "test_discover",
            "test_start_run",
            "test_cancel_run",
            "test_start_watch",
            "test_stop_watch",
            "test_recent_runs",
            "test_results",
        ] {
            let needle = format!("commands::{command}");
            assert!(
                block.contains(&needle),
                "{command} is missing from the generate_handler! block"
            );
            assert_eq!(
                lib.matches(&needle).count(),
                1,
                "{command} must be registered exactly once"
            );
        }
    }

    #[test]
    fn test_service_channel_event_json_is_camel_case_for_all_variants() {
        let run_id = TestRunId("run_01ARZ3NDEKTSV4RRFFQ69G5FAY".to_owned());
        let watch_id = TestWatchId("watch_01ARZ3NDEKTSV4RRFFQ69G5FAY".to_owned());
        let request = TestRunRequest {
            provider_id: "ctrf".to_owned(),
            root_id: "ctrf:browser".to_owned(),
            profile_id: "run".to_owned(),
            scope: TestScope::All,
        };
        let info = TestRunInfo {
            run_id: run_id.clone(),
            start_sequence: 3,
            project_root: PathBuf::from("/p"),
            request: request.clone(),
            label: "Tests: CTRF · all".to_owned(),
            watch_id: None,
            action_id: engine_domain::ActionId::generate(),
            state: TestRunStatus::Passed,
            started_at_ms: 1,
            ended_at_ms: Some(2),
            duration_ms: Some(1),
            summary: None,
            coverage: None,
            coverage_error: None,
            result_error: None,
            error: None,
            output_truncated: false,
            results_truncated: false,
        };
        let event = |sequence: u64,
                     run_id: Option<TestRunId>,
                     watch_id: Option<TestWatchId>,
                     start_sequence: Option<u64>,
                     kind: TestServiceEventKind| TestServiceEvent {
            sequence,
            project_root: PathBuf::from("/p"),
            run_id,
            watch_id,
            start_sequence,
            event: kind,
        };
        let started = serde_json::to_value(event(
            1,
            Some(run_id.clone()),
            None,
            Some(3),
            TestServiceEventKind::Started { run: info.clone() },
        ))
        .unwrap();
        assert_eq!(started["type"], "started");
        assert_eq!(started["sequence"], 1);
        assert_eq!(started["runId"], run_id.0);
        assert_eq!(started["startSequence"], 3);
        assert_eq!(started["projectRoot"], "/p");
        assert_eq!(started["run"]["label"], "Tests: CTRF · all");

        let progress = serde_json::to_value(event(
            2,
            Some(run_id.clone()),
            None,
            Some(3),
            TestServiceEventKind::Progress {
                phase: TestRunPhase::Starting,
                message: "starting".to_owned(),
                completed_commands: 0,
                total_commands: 1,
            },
        ))
        .unwrap();
        assert_eq!(progress["type"], "progress");
        assert_eq!(progress["phase"], "starting");
        assert_eq!(progress["completedCommands"], 0);
        assert_eq!(progress["totalCommands"], 1);

        let result = serde_json::to_value(event(
            3,
            Some(run_id.clone()),
            None,
            Some(3),
            TestServiceEventKind::Result {
                result: TestResult {
                    item_id: "ctrf:root:test:one".to_owned(),
                    parent_id: None,
                    suite_ids: Vec::new(),
                    status: TestStatus::Failed,
                    duration_ms: Some(3),
                    failure_message: Some("boom".to_owned()),
                    expected: None,
                    actual: None,
                    location: None,
                    output: None,
                },
                item: Some(TestItem {
                    id: "ctrf:root:test:one".to_owned(),
                    root_id: "ctrf:root".to_owned(),
                    parent_id: None,
                    kind: TestItemKind::Test,
                    label: "one".to_owned(),
                    location: None,
                    runnable: false,
                }),
            },
        ))
        .unwrap();
        assert_eq!(result["type"], "result");
        assert_eq!(result["result"]["itemId"], "ctrf:root:test:one");
        assert_eq!(result["result"]["durationMs"], 3);
        assert_eq!(result["item"]["label"], "one");

        let output = serde_json::to_value(event(
            4,
            Some(run_id.clone()),
            None,
            Some(3),
            TestServiceEventKind::Output {
                command_index: 0,
                stream: TestOutputStream::Stdout,
                chunk: "hello".to_owned(),
                offset_bytes: 7,
                truncated: false,
            },
        ))
        .unwrap();
        assert_eq!(output["type"], "output");
        assert_eq!(output["commandIndex"], 0);
        assert_eq!(output["stream"], "stdout");
        assert_eq!(output["offsetBytes"], 7);
        assert_eq!(output["truncated"], false);

        let finished = serde_json::to_value(event(
            5,
            Some(run_id.clone()),
            None,
            Some(3),
            TestServiceEventKind::Finished {
                run: info,
                incomplete_reason: None,
                evidence_error: Some("evidence failed".to_owned()),
                termination_errors: vec!["termination".to_owned()],
            },
        ))
        .unwrap();
        assert_eq!(finished["type"], "finished");
        assert_eq!(finished["evidenceError"], "evidence failed");
        assert_eq!(finished["terminationErrors"][0], "termination");
        assert_eq!(finished["run"]["state"], "passed");

        let watch = serde_json::to_value(event(
            6,
            None,
            Some(watch_id.clone()),
            None,
            TestServiceEventKind::Watch {
                state: TestWatchState::Watching,
                previous: Some(TestWatchState::Running),
                trigger: Some(TestWatchTrigger::ProjectChange),
                changed_files: vec!["src/a.rs".to_owned()],
                error: None,
            },
        ))
        .unwrap();
        assert_eq!(watch["type"], "watch");
        assert_eq!(watch["watchId"], watch_id.0);
        assert_eq!(watch["state"], "watching");
        assert_eq!(watch["previous"], "running");
        assert_eq!(watch["trigger"], "projectChange");
        assert_eq!(watch["changedFiles"][0], "src/a.rs");
    }

    #[tokio::test]
    async fn test_command_cores_forward_events_and_results() {
        let (_dir, root, data) = project();
        let engine = Engine::new(&data).unwrap();
        open_project_core(&engine, root.to_string_lossy().into_owned())
            .await
            .unwrap();
        let report = test_discover_core(&engine, false).await.unwrap();
        let root_info = report
            .catalog
            .roots
            .iter()
            .find(|root| root.id.starts_with("ctrf:"))
            .expect("ctrf root");
        assert_eq!(
            report
                .providers
                .iter()
                .find(|provider| provider.provider_id == "ctrf")
                .map(|provider| provider.available),
            Some(true)
        );
        let request = TestRunRequest {
            provider_id: "ctrf".to_owned(),
            root_id: root_info.id.clone(),
            profile_id: "run".to_owned(),
            scope: TestScope::All,
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let info = test_start_run_core(&engine, request, move |event| {
            let _ = tx.send(event);
        })
        .await
        .unwrap();
        assert_eq!(info.state, TestRunStatus::Running);
        assert_eq!(info.label, "Tests: CTRF · all");
        let mut events = Vec::new();
        loop {
            let event = tokio::time::timeout(Duration::from_secs(10), rx.recv())
                .await
                .expect("run event before timeout")
                .expect("run channel open");
            let finished = matches!(event.event, TestServiceEventKind::Finished { .. });
            events.push(event);
            if finished {
                break;
            }
        }
        let finished = events
            .iter()
            .find_map(|event| match &event.event {
                TestServiceEventKind::Finished { run, .. } => Some(run.clone()),
                _ => None,
            })
            .expect("finished");
        assert_eq!(finished.state, TestRunStatus::Passed, "{events:?}");
        let sequences: Vec<u64> = events.iter().map(|event| event.sequence).collect();
        assert!(sequences.windows(2).all(|pair| pair[0] < pair[1]));
        let json = serde_json::to_value(events.last().unwrap()).unwrap();
        assert_eq!(json["type"], "finished");
        assert_eq!(json["runId"], finished.run_id.0);
        assert_eq!(json["startSequence"], finished.start_sequence);
        assert_eq!(
            json["projectRoot"],
            root.canonicalize().unwrap().to_string_lossy().as_ref()
        );
        assert!(json["watchId"].is_null());
        assert!(json.get("run").is_some());

        let recent = test_recent_runs_core(&engine).await.unwrap();
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].run_id, finished.run_id);
        let record = test_results_core(&engine, Some(finished.run_id.0.clone()))
            .await
            .unwrap()
            .expect("record by id");
        assert_eq!(record.info.state, TestRunStatus::Passed);
        assert_eq!(record.results[0].status, TestStatus::Passed);
        let latest = test_results_core(&engine, None)
            .await
            .unwrap()
            .expect("latest record");
        assert_eq!(latest.info.run_id, finished.run_id);
        assert!(
            test_results_core(&engine, Some(UNKNOWN_RUN_ID.to_owned()))
                .await
                .unwrap()
                .is_none()
        );
        let missing = test_cancel_run_core(&engine, UNKNOWN_RUN_ID.to_owned())
            .await
            .unwrap_err();
        assert!(missing.contains("unknown test run"), "{missing}");
        let bad_id = test_cancel_run_core(&engine, "not-an-id".to_owned())
            .await
            .unwrap_err();
        assert!(bad_id.contains("invalid test run id"), "{bad_id}");
        let bad_ulid = test_cancel_run_core(&engine, "run_not-a-ulid".to_owned())
            .await
            .unwrap_err();
        assert!(bad_ulid.contains("invalid test run id"), "{bad_ulid}");
        assert!(
            test_stop_watch_core(&engine, UNKNOWN_WATCH_ID.to_owned())
                .await
                .unwrap_err()
                .contains("unknown test watch")
        );
        let actions = list_actions_core(&engine).await.unwrap();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].id, finished.action_id);
    }

    #[tokio::test]
    async fn test_watch_command_cores_forward_events_and_stop() {
        let (_dir, root, data) = project();
        let engine = Engine::new(&data).unwrap();
        open_project_core(&engine, root.to_string_lossy().into_owned())
            .await
            .unwrap();
        let report = test_discover_core(&engine, false).await.unwrap();
        let root_info = report
            .catalog
            .roots
            .iter()
            .find(|root| root.id.starts_with("ctrf:"))
            .expect("ctrf root");
        let request = TestRunRequest {
            provider_id: "ctrf".to_owned(),
            root_id: root_info.id.clone(),
            profile_id: "watch".to_owned(),
            scope: TestScope::All,
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let watch = test_start_watch_core(&engine, request, move |event| {
            let _ = tx.send(event);
        })
        .await
        .unwrap();
        assert_eq!(watch.state, engine::TestWatchState::Running);
        let mut events = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(!remaining.is_zero(), "watch did not settle: {events:?}");
            let event = tokio::time::timeout(remaining, rx.recv())
                .await
                .expect("watch event before deadline")
                .expect("watch channel open");
            let settled = matches!(
                event.event,
                TestServiceEventKind::Watch {
                    state: engine::TestWatchState::Watching,
                    ..
                }
            );
            events.push(event);
            if settled {
                break;
            }
        }
        assert!(events.iter().any(|event| matches!(
            &event.event,
            TestServiceEventKind::Watch {
                trigger: Some(engine::TestWatchTrigger::Initial),
                ..
            }
        )));
        assert!(events.iter().any(|event| matches!(
            &event.event,
            TestServiceEventKind::Finished { run, .. }
                if run.state == TestRunStatus::Passed
        )));
        let stopped = test_stop_watch_core(&engine, watch.watch_id.0.clone())
            .await
            .unwrap();
        assert!(stopped.accepted);
        assert_eq!(stopped.state, engine::TestWatchState::Stopped);
    }

    #[tokio::test]
    async fn test_discover_core_requires_an_open_project() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(&dir.path().join("data")).unwrap();
        let error = test_discover_core(&engine, false).await.unwrap_err();
        assert!(error.contains("no project is open"), "{error}");
        let requests = test_recent_runs_core(&engine).await.unwrap_err();
        assert!(requests.contains("no project is open"), "{requests}");
    }
}

#[tauri::command]
pub async fn skills_overview(engine: State<'_, Engine>) -> Result<SkillsOverview, String> {
    engine
        .skills_overview()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn skills_set_master(
    engine: State<'_, Engine>,
    enabled: bool,
) -> Result<SkillsOverview, String> {
    engine
        .skills_set_master(enabled)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn skill_detail(engine: State<'_, Engine>, key: String) -> Result<SkillDetail, String> {
    engine
        .skill_detail(&key)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn skill_preview(engine: State<'_, Engine>, key: String) -> Result<SkillPreview, String> {
    engine
        .skill_preview(&key)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn skill_set_enabled(
    engine: State<'_, Engine>,
    key: String,
    enabled: bool,
    expected_manifest_digest: Option<String>,
) -> Result<SkillsOverview, String> {
    engine
        .skill_set_enabled(&key, enabled, expected_manifest_digest.as_deref())
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn skill_reload(engine: State<'_, Engine>) -> Result<SkillsOverview, String> {
    engine
        .skill_reload()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn skill_import_preview(
    engine: State<'_, Engine>,
    source_token: String,
    destination: SkillImportDestination,
) -> Result<SkillImportPreview, String> {
    engine
        .skill_import_preview(&source_token, destination)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn skill_import(
    engine: State<'_, Engine>,
    review_token: String,
    expected_digest: String,
    destination: SkillImportDestination,
) -> Result<SkillsOverview, String> {
    engine
        .skill_import(&review_token, &expected_digest, destination)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn skill_export(
    engine: State<'_, Engine>,
    key: String,
    destination_token: Option<String>,
    review_token: Option<String>,
    acknowledge: bool,
) -> Result<SkillExportResult, String> {
    engine
        .skill_export(SkillExportRequest {
            key,
            destination_token,
            review_token,
            acknowledge,
        })
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn skill_create(
    engine: State<'_, Engine>,
    scope: SkillCreateScope,
    content: String,
    enable: bool,
) -> Result<SkillsOverview, String> {
    engine
        .skill_create(SkillCreateRequest {
            scope,
            content,
            enable,
        })
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn skill_update(
    engine: State<'_, Engine>,
    key: String,
    content: String,
    expected_manifest_digest: String,
    enable: bool,
) -> Result<SkillsOverview, String> {
    engine
        .skill_update(SkillUpdateRequest {
            key,
            content,
            expected_manifest_digest,
            enable,
        })
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn skill_delete(
    engine: State<'_, Engine>,
    key: String,
    expected_manifest_digest: Option<String>,
) -> Result<SkillsOverview, String> {
    engine
        .skill_delete(SkillDeleteRequest {
            key,
            expected_manifest_digest,
        })
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn skill_roots(engine: State<'_, Engine>) -> Result<Vec<SkillRootRecord>, String> {
    engine
        .skill_roots()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn skill_roots_update(
    engine: State<'_, Engine>,
    action: String,
    scope: Option<SkillRootScope>,
    selection_token: Option<String>,
    suggestion_id: Option<String>,
    root_id: Option<String>,
) -> Result<SkillsOverview, String> {
    let request = match action.as_str() {
        "add" => {
            if root_id.is_some() {
                return Err("adding a root must not include a root id".to_owned());
            }
            if selection_token.is_some() == suggestion_id.is_some() {
                return Err(
                    "adding a root requires exactly one selection token or suggestion id"
                        .to_owned(),
                );
            }
            let scope = scope.ok_or_else(|| "adding a root requires a scope".to_owned())?;
            SkillRootsUpdateRequest::Add {
                scope,
                selection_token,
                suggestion_id,
            }
        }
        "remove" => {
            if scope.is_some() || selection_token.is_some() || suggestion_id.is_some() {
                return Err("removing a root accepts only a root id".to_owned());
            }
            let root_id = root_id.ok_or_else(|| "removing a root requires a root id".to_owned())?;
            SkillRootsUpdateRequest::Remove { root_id }
        }
        _ => return Err("the root update action must be add or remove".to_owned()),
    };
    engine
        .skill_roots_update(request)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn skill_trust_current(
    engine: State<'_, Engine>,
    entries: Vec<SkillTrustCurrentEntry>,
) -> Result<SkillsOverview, String> {
    engine
        .skill_trust_current(entries)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn skill_reveal(engine: State<'_, Engine>, key: String) -> Result<(), String> {
    let path = engine
        .skill_reveal(&key)
        .await
        .map_err(|error| error.to_string())?;
    tauri::async_runtime::spawn_blocking(move || open_detached(path))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("could not reveal the skill folder: {error}"))
}

#[tauri::command]
pub async fn pick_skill_import_source(
    app: tauri::AppHandle,
    engine: State<'_, Engine>,
) -> Result<Option<PathSelectionToken>, String> {
    let Some(picked) = app.dialog().file().blocking_pick_folder() else {
        return Ok(None);
    };
    let path = picked
        .into_path()
        .map_err(|error| format!("could not resolve the selected folder: {error}"))?;
    engine
        .issue_skill_import_selection(path)
        .map(Some)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn pick_skill_export_destination(
    app: tauri::AppHandle,
    engine: State<'_, Engine>,
) -> Result<Option<PathSelectionToken>, String> {
    let Some(picked) = app.dialog().file().blocking_pick_folder() else {
        return Ok(None);
    };
    let path = picked
        .into_path()
        .map_err(|error| format!("could not resolve the selected folder: {error}"))?;
    engine
        .issue_skill_export_selection(path)
        .map(Some)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn pick_skill_root(
    app: tauri::AppHandle,
    engine: State<'_, Engine>,
    scope: SkillRootScope,
) -> Result<Option<PathSelectionToken>, String> {
    let Some(picked) = app.dialog().file().blocking_pick_folder() else {
        return Ok(None);
    };
    let path = picked
        .into_path()
        .map_err(|error| format!("could not resolve the selected folder: {error}"))?;
    engine
        .issue_skill_root_selection(scope, path)
        .await
        .map(Some)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn pick_memory_import_source(
    app: tauri::AppHandle,
    engine: State<'_, Engine>,
) -> Result<Option<PathSelectionToken>, String> {
    let Some(picked) = app
        .dialog()
        .file()
        .add_filter("JSON", &["json"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = picked
        .into_path()
        .map_err(|error| format!("could not resolve the selected file: {error}"))?;
    engine
        .issue_memory_import_selection(path)
        .map(Some)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn pick_memory_export_destination(
    app: tauri::AppHandle,
    engine: State<'_, Engine>,
) -> Result<Option<PathSelectionToken>, String> {
    let Some(picked) = app
        .dialog()
        .file()
        .add_filter("JSON", &["json"])
        .set_file_name("elucid-memory.json")
        .blocking_save_file()
    else {
        return Ok(None);
    };
    let path = picked
        .into_path()
        .map_err(|error| format!("could not resolve the selected file: {error}"))?;
    engine
        .issue_memory_export_selection(path)
        .map(Some)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod skill_command_registration_tests {
    #[test]
    fn skill_commands_are_registered_without_the_superseded_alias() {
        let source = include_str!("lib.rs");
        for command in [
            "skills_overview",
            "skills_set_master",
            "skill_detail",
            "skill_preview",
            "skill_set_enabled",
            "skill_reload",
            "skill_import_preview",
            "skill_import",
            "skill_export",
            "skill_create",
            "skill_update",
            "skill_delete",
            "skill_roots",
            "skill_roots_update",
            "skill_trust_current",
            "skill_reveal",
            "pick_skill_import_source",
            "pick_skill_export_destination",
            "pick_skill_root",
        ] {
            let registration = format!("commands::{command},");
            assert!(
                source.contains(&registration),
                "missing Tauri command registration: {registration}"
            );
        }
        assert!(!source.contains("commands::skills_set_enabled"));

        // A true IPC invocation needs Tauri's test runtime feature, which is
        // not enabled for this crate. These checks still pin the Rust parameter
        // names that Tauri maps from the frozen camelCase JS keys.
        let commands_source = include_str!("commands.rs");
        for (command, parameters) in [
            ("skills_set_master", &["enabled"][..]),
            ("skill_detail", &["key"][..]),
            ("skill_preview", &["key"][..]),
            (
                "skill_set_enabled",
                &["key", "enabled", "expected_manifest_digest"][..],
            ),
            ("skill_import_preview", &["source_token", "destination"][..]),
            (
                "skill_import",
                &["review_token", "expected_digest", "destination"][..],
            ),
            (
                "skill_export",
                &["key", "destination_token", "review_token", "acknowledge"][..],
            ),
            ("skill_create", &["scope", "content", "enable"][..]),
            (
                "skill_update",
                &["key", "content", "expected_manifest_digest", "enable"][..],
            ),
            ("skill_delete", &["key", "expected_manifest_digest"][..]),
            (
                "skill_roots_update",
                &[
                    "action",
                    "scope",
                    "selection_token",
                    "suggestion_id",
                    "root_id",
                ][..],
            ),
            ("skill_trust_current", &["entries"][..]),
            ("skill_reveal", &["key"][..]),
            ("pick_skill_root", &["scope"][..]),
        ] {
            let start = commands_source
                .find(&format!("pub async fn {command}("))
                .unwrap_or_else(|| panic!("missing command definition: {command}"));
            let signature = &commands_source[start..];
            let end = signature.find(") -> Result").unwrap();
            let signature = &signature[..end];
            for parameter in parameters {
                assert!(
                    signature.contains(&format!("{parameter}:")),
                    "command {command} is missing parameter {parameter}"
                );
            }
        }
    }

    #[test]
    fn memory_import_commands_are_registered() {
        let source = include_str!("lib.rs");
        for command in [
            "memory_export",
            "memory_import_preview",
            "memory_import",
            "memory_import_batches",
            "memory_import_undo",
            "pick_memory_import_source",
            "pick_memory_export_destination",
        ] {
            let registration = format!("commands::{command},");
            assert!(
                source.contains(&registration),
                "missing Tauri command registration: {registration}"
            );
        }
    }
}

#[cfg(test)]
mod recall_admin_command_tests {
    fn function_parameters<'a>(source: &'a str, signature: &str) -> &'a str {
        let start = source
            .find(signature)
            .unwrap_or_else(|| panic!("missing function signature: {signature}"));
        let rest = &source[start..];
        let end = rest
            .find(") ->")
            .unwrap_or_else(|| rest.find(") {").unwrap_or(rest.len()));
        &rest[..end]
    }

    #[test]
    fn recall_and_admin_commands_are_registered_with_safe_parameter_names() {
        let registration = include_str!("lib.rs");
        for command in [
            "session_search",
            "session_read",
            "memory_settings",
            "set_memory_settings",
            "agent_data_usage",
            "delete_all_agent_memory",
            "delete_all_agent_data",
        ] {
            let entry = format!("commands::{command},");
            assert!(
                registration.contains(&entry),
                "missing Tauri command registration: {entry}"
            );
        }
        assert!(!registration.contains("commands::delete_agent_data"));

        let source = include_str!("commands.rs");
        // Tauri exposes Rust parameters in camelCase: project_id -> projectId,
        // current_only -> currentOnly, session_id -> sessionId.
        let search = function_parameters(source, "pub async fn session_search(");
        assert!(search.contains("query: String"));
        assert!(search.contains("project_id: Option<String>"));
        assert!(search.contains("current_only: Option<bool>"));
        assert!(search.contains("limit: Option<u32>"));
        assert!(!search.contains("path"));
        assert!(!search.contains("project_root"));
        assert!(
            !search.contains("all_projects"),
            "the user History command must not expose the agent cross-project gate"
        );
        let read = function_parameters(source, "pub async fn session_read(");
        assert!(read.contains("session_id: String"));
        assert!(read.contains("offset: Option<u32>"));
        assert!(read.contains("limit: Option<u32>"));
        assert!(!read.contains("path"));
        assert!(!read.contains("project_root"));
        let settings = function_parameters(source, "pub fn memory_settings(");
        assert!(settings.contains("engine: State<'_, Engine>"));
        assert!(!settings.contains("path"));
        let update = function_parameters(source, "pub fn set_memory_settings(");
        assert!(
            update.contains("settings: MemorySettingsUpdate"),
            "the nested settings object shape must match set_web_settings"
        );
        assert!(!update.contains("cross_project_recall_enabled"));
        assert!(!update.contains("crossProjectRecallEnabled"));
        assert!(!update.contains("path"));
        assert!(!update.contains("project_root"));
        // The Tauri argument is the nested `settings` object, matching
        // set_web_settings; Task 10/11 wrappers must send this shape.
        #[derive(serde::Deserialize)]
        struct SetMemorySettingsArgs {
            settings: engine::MemorySettingsUpdate,
        }
        let args: SetMemorySettingsArgs = serde_json::from_value(serde_json::json!({
            "settings": {"crossProjectRecallEnabled": true}
        }))
        .unwrap();
        assert!(args.settings.cross_project_recall_enabled);
        assert!(
            serde_json::from_value::<SetMemorySettingsArgs>(serde_json::json!({
                "crossProjectRecallEnabled": true
            }))
            .is_err()
        );
        let usage = function_parameters(source, "pub fn agent_data_usage(");
        assert!(!usage.contains("path"));
        let memory_wipe = function_parameters(source, "pub fn delete_all_agent_memory(");
        assert!(!memory_wipe.contains("path"));
        assert!(!memory_wipe.contains("include_pinned"));
        let full_wipe = function_parameters(source, "pub fn delete_all_agent_data(");
        assert!(!full_wipe.contains("path"));
        assert!(!full_wipe.contains("include_pinned"));
    }
}
