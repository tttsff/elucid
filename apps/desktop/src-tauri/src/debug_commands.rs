use engine::{
    AdapterInfo, DebugBreakpoint, DebugFrame, DebugLaunch, DebugScope, DebugServiceEvent,
    DebugSnapshot, DebugStep, DebugVariable, Engine,
};
use tauri::State;
use tauri::ipc::Channel;

#[tauri::command]
pub fn debug_adapter(engine: State<'_, Engine>) -> AdapterInfo {
    engine.debug_adapter()
}

#[tauri::command]
pub async fn debug_install_adapter(engine: State<'_, Engine>) -> Result<AdapterInfo, String> {
    engine
        .debug_install_adapter()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn debug_snapshot(engine: State<'_, Engine>) -> Option<DebugSnapshot> {
    engine.debug_snapshot()
}

#[tauri::command]
pub fn debug_output(engine: State<'_, Engine>) -> Vec<String> {
    engine.debug_output()
}

#[tauri::command]
pub async fn debug_start(
    engine: State<'_, Engine>,
    launch: DebugLaunch,
    breakpoints: Vec<DebugBreakpoint>,
) -> Result<DebugSnapshot, String> {
    engine
        .debug_start(launch, breakpoints)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn debug_set_breakpoints(
    engine: State<'_, Engine>,
    breakpoints: Vec<DebugBreakpoint>,
) -> Result<(), String> {
    engine
        .debug_set_breakpoints(breakpoints)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn debug_continue(engine: State<'_, Engine>) -> Result<(), String> {
    engine
        .debug_continue()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn debug_pause(engine: State<'_, Engine>) -> Result<(), String> {
    engine
        .debug_pause()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn debug_step(engine: State<'_, Engine>, step: DebugStep) -> Result<(), String> {
    engine
        .debug_step(step)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn debug_stack(
    engine: State<'_, Engine>,
    thread_id: String,
) -> Result<Vec<DebugFrame>, String> {
    engine
        .debug_stack(thread_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn debug_scopes(
    engine: State<'_, Engine>,
    frame_id: String,
) -> Result<Vec<DebugScope>, String> {
    engine
        .debug_scopes(frame_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn debug_variables(
    engine: State<'_, Engine>,
    reference: String,
) -> Result<Vec<DebugVariable>, String> {
    engine
        .debug_variables(reference)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn debug_stop(engine: State<'_, Engine>) -> Result<(), String> {
    engine.debug_stop().await.map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn debug_subscribe(
    engine: State<'_, Engine>,
    channel: Channel<DebugServiceEvent>,
) -> Result<(), String> {
    let mut events = engine.debug_subscribe();
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(event) => {
                    if channel.send(event).is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    Ok(())
}
