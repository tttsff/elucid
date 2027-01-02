mod commands;
mod debug_commands;
mod instance;
mod story_test;
mod url_guard;

use engine::{AdapterRegistry, DaemonClient, Engine};
use engine_adapters::{
    JvmAdapter, JvmAgentPaths, NodeAdapter, NodeAgentPaths, PythonAdapter, PythonAgentPaths,
    ReactAdapter, SpringBootAdapter,
};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{Manager, RunEvent};

static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);

/// First positional directory argument, or `--project <dir>`: lets people run
/// `elucid /path/to/project` (and the macOS app delegate open a folder).
fn launch_path_from_args() -> Option<String> {
    pick_launch_path(std::env::args_os().skip(1))
}

fn pick_launch_path<I, S>(args: I) -> Option<String>
where
    I: IntoIterator<Item = S>,
    S: Into<std::ffi::OsString>,
{
    let mut args = args.into_iter().map(Into::into);
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy();
        if text == "--project" {
            let next = args.next()?;
            let path = PathBuf::from(next);
            return path.is_dir().then(|| path.to_string_lossy().into_owned());
        }
        if text.starts_with('-') {
            continue;
        }
        let path = PathBuf::from(&arg);
        if path.is_dir() {
            return Some(path.to_string_lossy().into_owned());
        }
    }
    None
}

/// `elucid --voice`: straight to voice mode, no project needed.
fn wants_voice<S: AsRef<std::ffi::OsStr>>(args: impl IntoIterator<Item = S>) -> bool {
    args.into_iter().any(|arg| arg.as_ref() == "--voice")
}

/// A later start of Elucid asked for something.
fn handle_request<R: tauri::Runtime>(app: &tauri::AppHandle<R>, request: instance::Request) {
    use tauri::Emitter;
    match request {
        // The bar floats where the user works: nothing else has to move.
        instance::Request::Voice => {
            let _ = app.emit("voice-mode-request", ());
            return;
        }
        instance::Request::Project(path) => {
            let _ = app.emit("project-open-request", path.to_string_lossy());
        }
        instance::Request::Show => {}
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

pub fn run() -> tauri::Result<()> {
    let voice = wants_voice(std::env::args_os().skip(1));
    let project = launch_path_from_args();
    if instance::hand_over(&instance::Request::from_args(voice, project.as_deref())) {
        return Ok(());
    }
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            app.manage(commands::LaunchProjectState(std::sync::Mutex::new(project)));
            app.manage(commands::LaunchVoiceState(AtomicBool::new(voice)));
            let handle = app.handle().clone();
            instance::serve(move |request| handle_request(&handle, request));
            match initialize_engine(app) {
                Ok(engine) => {
                    if let Ok(data_dir) = app.path().app_data_dir() {
                        let daemon = configure_daemon(app, &data_dir);
                        engine.set_daemon_client(daemon.clone());
                        app.manage(commands::DaemonTerminalState {
                            engine: engine.clone(),
                            daemon,
                        });
                    }
                    let messaging = engine.clone();
                    tauri::async_runtime::spawn(async move {
                        messaging.messaging_autostart().await;
                    });
                    let local_models = engine.clone();
                    tauri::async_runtime::spawn(async move {
                        local_models.local_models_autostart().await;
                    });
                    // Things said for later run while the window is open.
                    let schedules = engine.clone();
                    let schedule_app = app.handle().clone();
                    tauri::async_runtime::spawn(async move {
                        loop {
                            tokio::time::sleep(Duration::from_secs(5)).await;
                            let fired = schedules.run_due_schedules();
                            for event in fired {
                                let _ = tauri::Emitter::emit(
                                    &schedule_app,
                                    "voice-schedule-fired",
                                    event,
                                );
                            }
                        }
                    });
                    // Scheduled agent tasks run on their own while the app is open.
                    let task_engine = engine.clone();
                    let task_app = app.handle().clone();
                    tauri::async_runtime::spawn(async move {
                        loop {
                            tokio::time::sleep(Duration::from_secs(5)).await;
                            let engine = task_engine.clone();
                            let handle = task_app.clone();
                            tauri::async_runtime::spawn(async move {
                                let fired = engine.run_due_agent_tasks().await;
                                for event in fired {
                                    let _ =
                                        tauri::Emitter::emit(&handle, "agent-task-fired", event);
                                }
                            });
                        }
                    });
                    app.manage(engine);
                    app.manage(commands::StartupStatus { error: None });
                }
                Err(error) => {
                    app.manage(commands::StartupStatus {
                        error: Some(error.to_string()),
                    });
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::open_project,
            commands::launch_project_path,
            commands::clear_launch_project_path,
            commands::take_launch_voice,
            commands::start_manual,
            commands::stop_session,
            commands::get_run_plan,
            commands::save_run_plan,
            commands::confirm_run_plan,
            commands::start_plan,
            commands::session_status,
            commands::restart_node,
            commands::capabilities,
            commands::session_logs,
            commands::run_terminal_command,
            commands::test_discover,
            commands::test_start_run,
            commands::test_cancel_run,
            commands::test_start_watch,
            commands::test_stop_watch,
            commands::test_recent_runs,
            commands::test_results,
            commands::agent_sessions,
            commands::agent_session,
            commands::agent_create_session,
            commands::agent_set_mode,
            commands::agent_set_permission_mode,
            commands::project_config,
            commands::run_project_action,
            commands::agent_delete_session,
            commands::agent_profile,
            commands::set_agent_profile,
            commands::skills_overview,
            commands::skills_set_master,
            commands::skill_detail,
            commands::skill_preview,
            commands::skill_set_enabled,
            commands::skill_reload,
            commands::skill_import_preview,
            commands::skill_import,
            commands::skill_export,
            commands::skill_create,
            commands::skill_update,
            commands::skill_delete,
            commands::skill_roots,
            commands::skill_roots_update,
            commands::skill_trust_current,
            commands::skill_reveal,
            commands::pick_skill_import_source,
            commands::pick_skill_export_destination,
            commands::pick_skill_root,
            commands::memory_entries,
            commands::memory_search,
            commands::memory_overview,
            commands::memory_create,
            commands::memory_update,
            commands::memory_delete,
            commands::memory_set_pinned,
            commands::memory_proposals,
            commands::memory_review,
            commands::memory_clear,
            commands::memory_export,
            commands::memory_import_preview,
            commands::memory_import,
            commands::memory_import_batches,
            commands::memory_import_undo,
            commands::session_search,
            commands::session_read,
            commands::memory_settings,
            commands::set_memory_settings,
            commands::agent_data_usage,
            commands::delete_all_agent_memory,
            commands::delete_all_agent_data,
            commands::pick_memory_import_source,
            commands::pick_memory_export_destination,
            commands::agent_send,
            commands::local_models_status,
            commands::local_model_download,
            commands::local_model_set_binary_path,
            commands::local_model_use,
            commands::local_model_stop,
            commands::messaging_status,
            commands::messaging_decide_pairing,
            commands::messaging_revoke_user,
            commands::messaging_save_platform,
            commands::messaging_set_enabled,
            commands::messaging_restart,
            commands::resolve_attachments,
            commands::agent_story_context,
            commands::preview_attachments,
            commands::agent_preview_context,
            commands::agent_approve,
            commands::agent_allow_command_for_session,
            commands::agent_session_command_rules,
            commands::agent_revoke_session_command_rule,
            commands::agent_sandbox_status,
            commands::agent_restore_file_change,
            commands::agent_restore_session_changes,
            commands::agent_cancel,
            commands::agent_apply_workspace,
            commands::pin_remote_host,
            commands::revoke_remote_host,
            commands::connect_remote_host,
            commands::remote_status,
            commands::elucid_computer_use,
            commands::elucid_undo,
            commands::elucid_complete,
            commands::elucid_mcp,
            commands::register_elucid_target,
            commands::create_elucid_task,
            commands::request_elucid_approval,
            commands::decide_elucid_approval,
            commands::cancel_elucid_task,
            commands::list_elucid_targets,
            commands::list_elucid_tasks,
            commands::list_elucid_approvals,
            commands::elucid_audit,
            commands::execute_plugin_command,
            commands::list_plugins,
            commands::register_plugin,
            commands::register_plugin_from_path,
            commands::list_remote_hosts,
            commands::trust_plugin,
            commands::enable_plugin,
            commands::disable_plugin,
            commands::revoke_plugin,
            commands::plugin_can,
            commands::open_terminal,
            commands::write_terminal,
            commands::resize_terminal,
            commands::close_terminal,
            commands::startup_status,
            commands::voice_window_mode,
            commands::voice_window_height,
            commands::list_actions,
            commands::get_story,
            commands::repeated_queries,
            commands::compare_stories,
            story_test::preview_story_test,
            story_test::save_story_test,
            commands::read_source,
            commands::read_file,
            commands::write_file,
            commands::delete_file,
            commands::rename_file,
            commands::create_folder,
            commands::rename_folder,
            commands::delete_folder,
            commands::set_values_mode,
            commands::node_tracing_enabled,
            commands::set_node_tracing_enabled,
            commands::python_tracing_enabled,
            commands::set_python_tracing_enabled,
            commands::story_export_status,
            commands::set_story_export_enabled,
            commands::rotate_story_export_key,
            commands::read_payload,
            commands::index_status,
            commands::index_report,
            commands::search,
            commands::search_status,
            commands::prepare_search_model,
            commands::use_search_model_directory,
            commands::rebuild_index,
            commands::cancel_index,
            commands::delete_index,
            commands::set_include_excluded,
            commands::language_servers,
            commands::set_language_server,
            commands::editor_lsp_start,
            commands::editor_lsp_command,
            commands::editor_lsp_set_trust,
            commands::editor_lsp_stop,
            commands::editor_lsp_subscribe,
            debug_commands::debug_adapter,
            debug_commands::debug_install_adapter,
            debug_commands::debug_snapshot,
            debug_commands::debug_output,
            debug_commands::debug_start,
            debug_commands::debug_set_breakpoints,
            debug_commands::debug_continue,
            debug_commands::debug_pause,
            debug_commands::debug_step,
            debug_commands::debug_stack,
            debug_commands::debug_scopes,
            debug_commands::debug_variables,
            debug_commands::debug_stop,
            debug_commands::debug_subscribe,
            commands::editor_lsp_diagnostics,
            commands::patch_file,
            commands::agent_decide_change_set,
            commands::workspace_confirm_apply,
            commands::workspace_cancel_apply,
            commands::local_data_status,
            commands::purge_raw_checkpoints,
            commands::replace_prepare,
            commands::replace_apply,
            commands::workspace_confirm_replace,
            commands::replace_cancel,
            commands::replace_undo,
            commands::git_trust_preview,
            commands::git_trust_grant,
            commands::git_trust_revoke,
            commands::git_status,
            commands::git_diff,
            commands::git_gutter,
            commands::git_write_state,
            commands::git_write_grant,
            commands::git_stage,
            commands::git_unstage,
            commands::git_apply_hunk,
            commands::git_commit,
            commands::media_open,
            commands::media_read,
            commands::media_revoke,
            commands::media_revoke_project,
            commands::workspace_snapshot_list,
            commands::workspace_snapshot_load,
            commands::workspace_snapshot_save,
            commands::workspace_snapshot_forget,
            commands::workspace_snapshot_forget_global,
            commands::workspace_snapshot_purge,
            commands::workspace_report_dirty,
            commands::workspace_begin_dirty_probe,
            commands::workspace_dirty_probe_response,
            commands::workspace_expire_dirty_probe,
            commands::workspace_preferences,
            commands::workspace_set_preferences,
            commands::workspace_subscribe,
            commands::structure_overview,
            commands::file_outline,
            commands::symbol_context,
            commands::open_external,
            commands::open_validated_link,
            commands::open_documentation_url,
            commands::ai_providers,
            commands::ai_save_provider,
            commands::ai_delete_provider,
            commands::ai_set_default_provider,
            commands::ai_set_key,
            commands::ai_clear_key,
            commands::ai_test_provider,
            commands::ai_list_models,
            commands::ai_preview,
            commands::ai_explain,
            commands::ai_cancel,
            commands::code_completion_status,
            commands::code_complete,
            commands::code_completion_cancel,
            commands::ai_history,
            commands::ai_delete_answer,
            commands::ai_clear_history,
            commands::api_workspace,
            commands::api_save_workspace,
            commands::api_set_secret,
            commands::api_clear_secret,
            commands::api_prepare_request,
            commands::api_approve_prepared,
            commands::api_execute_prepared,
            commands::api_spec_view,
            commands::api_import_openapi,
            commands::api_run_prepared,
            commands::api_import_curl,
            commands::api_import_postman,
            commands::api_history,
            commands::api_clear_history,
            commands::api_trusted_origins,
            commands::api_revoke_origin,
            commands::voice_status,
            commands::voice_set_settings,
            commands::voice_devices,
            commands::voice_start_recording,
            commands::voice_recording_level,
            commands::voice_stop_recording,
            commands::voice_cancel_recording,
            commands::voice_speak,
            commands::voice_live_start,
            commands::voice_code_new_project,
            commands::voice_code_preview,
            commands::voice_code_snapshot,
            commands::voice_code_snapshots,
            commands::voice_code_restore_snapshot,
            commands::voice_code_file,
            commands::voice_code_write_form,
            commands::form_preview,
            commands::form_export,
            commands::form_spec,
            commands::voice_live_stop,
            commands::voice_live_phase,
            commands::voice_live_mute,
            commands::voice_live_say,
            commands::voice_live_hush,
            commands::voice_typed,
            commands::fast_voice_status,
            commands::prepare_fast_voice,
            commands::use_fast_voice,
            commands::agent_create_voice_session,
            commands::agent_send_voice,
            commands::agent_send_voice_code,
            commands::omni_model_status,
            commands::prepare_omni_model,
            commands::use_omni_model_directory,
            commands::set_omni_quant,
            commands::system_hardware,
            commands::omni_runtime_settings,
            commands::set_omni_runtime_settings,
            commands::omni_runtime_status,
            commands::omni_runtime_start,
            commands::omni_runtime_stop,
            commands::omni_use_for_voice,
            commands::tinyasr_status,
            commands::prepare_tinyasr_model,
            commands::tinyasr_use_for_voice,
            commands::voice_capture_screen,
            commands::voice_id_status,
            commands::prepare_voice_id_model,
            commands::voice_id_enroll_start,
            commands::voice_id_enroll_finish,
            commands::voice_id_enroll_cancel,
            commands::voice_id_reset,
            commands::voice_id_set_enabled,
            commands::list_schedules,
            commands::remove_schedule,
            commands::agent_tasks,
            commands::agent_task_runs,
            commands::agent_task_add,
            commands::agent_task_remove,
            commands::agent_task_run_now,
            commands::list_routines,
            commands::add_routine,
            commands::remove_routine,
            commands::list_cameras,
            commands::capture_camera,
            commands::camera_live_start,
            commands::camera_live_stop,
            commands::computer_capabilities,
            commands::voice_background_read,
            commands::web_status,
            commands::set_web_settings,
            commands::mcp_servers,
            commands::mcp_save_server,
            commands::mcp_remove_server,
            commands::mcp_set_enabled,
            commands::mcp_test_server,
            commands::mcp_approve_server,
            commands::retention_policy,
            commands::set_retention_policy,
            commands::evidence_usage,
            commands::prune_evidence,
            commands::delete_all_evidence,
            commands::pin_action,
            commands::diagnostics,
        ])
        .build(tauri::generate_context!())?;

    app.run(handle_run_event);
    Ok(())
}

fn initialize_engine<R: tauri::Runtime>(app: &tauri::App<R>) -> io::Result<Engine> {
    let data_dir = app.path().app_data_dir().map_err(|error| {
        io::Error::other(format!(
            "could not resolve the Elucid application data directory: {error}"
        ))
    })?;
    let mut adapters = AdapterRegistry::new();
    let mut paths = JvmAgentPaths::from_environment(&workspace_root());
    if let Ok(resource_dir) = app.path().resource_dir() {
        let bundled_agent = resource_dir
            .join("agents")
            .join("opentelemetry-javaagent.jar");
        let bundled_extension = resource_dir.join("agents").join("engine-jvm-agent.jar");
        if std::env::var_os("ENGINE_JVM_OTEL_AGENT_JAR").is_none() && bundled_agent.is_file() {
            paths.otel_agent = bundled_agent;
        }
        if std::env::var_os("ENGINE_JVM_AGENT_JAR").is_none() && bundled_extension.is_file() {
            paths.extension = bundled_extension;
        }
    }
    adapters.register_runtime(Arc::new(JvmAdapter::new(paths)));
    adapters.register_runtime(Arc::new(SpringBootAdapter::new()));
    let mut node_paths = NodeAgentPaths::from_environment(&workspace_root());
    if let Ok(resource_dir) = app.path().resource_dir() {
        let bundled_node_agent = resource_dir.join("agents").join("node");
        if std::env::var_os("ENGINE_NODE_AGENT_DIR").is_none()
            && bundled_node_agent.join("register.cjs").is_file()
        {
            node_paths.agent_dir = bundled_node_agent;
        }
    }
    let node_adapter = NodeAdapter::new(node_paths);
    let node_tracing = node_adapter.tracing_switch();
    adapters.register_runtime(Arc::new(node_adapter));
    let mut python_paths = PythonAgentPaths::from_environment(&workspace_root());
    if let Ok(resource_dir) = app.path().resource_dir() {
        let bundled_python_agent = resource_dir.join("agents").join("python");
        if std::env::var_os("ENGINE_PYTHON_AGENT_DIR").is_none()
            && bundled_python_agent
                .join("elucid_python_register.py")
                .is_file()
        {
            python_paths.agent_dir = bundled_python_agent;
        }
    }
    let python_adapter = PythonAdapter::new(python_paths);
    let python_tracing = python_adapter.tracing_switch();
    adapters.register_runtime(Arc::new(python_adapter));
    adapters.register_browser(Arc::new(ReactAdapter::new()));
    let engine = Engine::new_with_adapters(&data_dir, Arc::new(adapters)).map_err(|error| {
        io::Error::other(format!(
            "could not initialize Elucid at {}: {error}",
            data_dir.display()
        ))
    })?;
    engine.set_node_tracing_switch(node_tracing);
    engine.set_python_tracing_switch(python_tracing);
    if let Ok(resource_dir) = app.path().resource_dir() {
        engine.set_bundled_skills_root(Some(resource_dir.join("skills")));
    }
    Ok(engine)
}

fn configure_daemon<R: tauri::Runtime>(
    app: &tauri::App<R>,
    data_dir: &Path,
) -> Option<DaemonClient> {
    #[cfg(unix)]
    {
        let binary = std::env::var_os("ELUCID_DAEMON_BIN")
            .map(PathBuf::from)
            .or_else(|| {
                app.path()
                    .resource_dir()
                    .ok()
                    .map(|directory| directory.join("bin/engine-daemon"))
                    .filter(|path| path.is_file())
            })
            .or_else(|| {
                std::env::current_exe()
                    .ok()
                    .and_then(|executable| {
                        executable
                            .parent()
                            .map(|directory| directory.join("engine-daemon"))
                    })
                    .filter(|path| path.is_file())
            })?;
        if let Ok(client) = DaemonClient::connect(data_dir)
            && let Ok(response) = client.request("ping", None)
            && response.ok
        {
            let running = response
                .result
                .get("executable")
                .and_then(|value| value.as_str())
                .unwrap_or_default();
            let version = response
                .result
                .get("version")
                .and_then(|value| value.as_str())
                .unwrap_or_default();
            if daemon_executable_matches(running, &binary) && version == env!("CARGO_PKG_VERSION") {
                return Some(client);
            }
            // The daemon outlives app restarts, but an updated app must not keep
            // a daemon from an earlier version (typically an old AppImage mount
            // with its library and Python environment still attached).
            stop_mismatched_daemon(data_dir, &client);
        }
        let mut command = Command::new(binary);
        command
            .arg(data_dir)
            .env("ELUCID_APP_VERSION", env!("CARGO_PKG_VERSION"))
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        engine_env::sanitize(&mut command);
        let mut child = command.spawn().ok()?;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Ok(client) = DaemonClient::connect(data_dir)
                && client
                    .request("ping", None)
                    .map(|response| response.ok)
                    .unwrap_or(false)
            {
                return Some(client);
            }
            if child.try_wait().ok().flatten().is_some() {
                return None;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        None
    }
    #[cfg(not(unix))]
    {
        let _ = (app, data_dir);
        None
    }
}

#[cfg(unix)]
fn daemon_executable_matches(running: &str, binary: &Path) -> bool {
    let running = running.trim();
    if running.is_empty() {
        return false;
    }
    let running = Path::new(running);
    if running == binary {
        return true;
    }
    match (running.canonicalize(), binary.canonicalize()) {
        (Ok(running), Ok(binary)) => running == binary,
        _ => false,
    }
}

#[cfg(unix)]
fn daemon_ping_ok(data_dir: &Path) -> bool {
    DaemonClient::connect(data_dir)
        .and_then(|client| client.request("ping", None))
        .map(|response| response.ok)
        .unwrap_or(false)
}

#[cfg(unix)]
fn stop_mismatched_daemon(data_dir: &Path, client: &DaemonClient) {
    if let Ok(response) = client.request("shutdown", None)
        && response.ok
    {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if !daemon_ping_ok(data_dir) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    // Daemons from versions before the shutdown command only answer ping.
    // Find the process by its exact data-directory argument and ask it to
    // stop; never match a daemon serving another data directory.
    #[cfg(unix)]
    if let Some(pid) = daemon_pid_for_data_dir(data_dir) {
        let _ = engine_env::command("kill")
            .arg("-TERM")
            .arg(pid.to_string())
            .status();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if daemon_pid_for_data_dir(data_dir).is_none() && !daemon_ping_ok(data_dir) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[cfg(unix)]
fn daemon_pid_for_data_dir(data_dir: &Path) -> Option<u32> {
    let output = engine_env::command("ps")
        .args(["-axo", "pid=,args="])
        .output()
        .ok()?;
    let wanted = format!("engine-daemon {}", data_dir.display());
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let line = line.trim();
        if !line.ends_with(&wanted) {
            continue;
        }
        let Some(pid) = line
            .split_whitespace()
            .next()
            .and_then(|value| value.parse::<u32>().ok())
        else {
            continue;
        };
        if pid != std::process::id() {
            return Some(pid);
        }
    }
    None
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn handle_run_event<R: tauri::Runtime>(app_handle: &tauri::AppHandle<R>, event: RunEvent) {
    #[cfg(target_os = "macos")]
    if let RunEvent::Opened { urls } = &event {
        for url in urls {
            if let Ok(path) = url.to_file_path()
                && path.is_dir()
            {
                let path = path.to_string_lossy().into_owned();
                if let Some(state) = app_handle.try_state::<commands::LaunchProjectState>()
                    && let Ok(mut slot) = state.0.lock()
                {
                    *slot = Some(path.clone());
                }
                let _ = tauri::Emitter::emit(app_handle, "project-open-request", path);
                break;
            }
        }
        return;
    }
    let RunEvent::ExitRequested { api, .. } = event else {
        return;
    };
    let Some(engine) = app_handle.try_state::<Engine>() else {
        return;
    };
    if SHUTDOWN_REQUESTED.swap(true, Ordering::SeqCst) {
        // The shutdown task's app.exit() emits a second ExitRequested; let it through.
        return;
    }
    api.prevent_exit();
    let engine = engine.inner().clone();
    let app_handle = app_handle.clone();
    tauri::async_runtime::spawn(async move {
        // Everything that blocks (daemon socket, blocking HTTP health checks,
        // process shutdown) runs on the blocking pool: dropping a blocking HTTP
        // client inside an async task panics and would leave Elucid alive
        // without a window.
        let closing = engine.clone();
        let _ = tauri::async_runtime::spawn_blocking(move || closing.close_all_terminals()).await;
        engine.agent_cancel();
        if !engine.wait_for_agent_idle(Duration::from_secs(5)).await {
            eprintln!("elucid: the active agent turn did not stop within 5s during shutdown");
        }
        if let Err(error) = engine.shutdown_test_service().await {
            eprintln!("elucid: failed to stop the test service during shutdown: {error}");
        }
        if let Err(error) = engine.debug_stop().await {
            eprintln!("elucid: failed to stop the debug session during shutdown: {error}");
        }
        if let Err(error) = engine.stop_session().await {
            eprintln!("elucid: failed to stop the active session during shutdown: {error}");
        }
        let stopping = engine.clone();
        let _ = tauri::async_runtime::spawn_blocking(move || {
            stopping.camera_live_stop();
            let _ = stopping.omni_runtime_stop();
        })
        .await;
        let _ = engine.voice_live_stop().await;
        app_handle.exit(0);
    });
}

#[cfg(test)]
mod tests {
    use super::{pick_launch_path, wants_voice};

    #[test]
    fn the_voice_flag_is_found_anywhere() {
        assert!(wants_voice(["--project", "/tmp", "--voice"]));
        assert!(!wants_voice(["voice"]));
    }

    #[test]
    fn launch_path_accepts_a_positional_directory_or_project_flag() {
        let temp = std::env::temp_dir();
        let temp = temp.to_string_lossy().into_owned();
        assert_eq!(
            pick_launch_path(["--flag".into(), temp.clone()]),
            Some(temp.clone())
        );
        assert_eq!(
            pick_launch_path(["--project".into(), temp.clone()]),
            Some(temp)
        );
        assert_eq!(
            pick_launch_path(["/definitely/not/a/real/project/path"]),
            None
        );
        assert_eq!(pick_launch_path(["--project".to_string()]), None);
    }
}
