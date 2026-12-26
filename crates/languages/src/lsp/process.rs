use super::ledger::{ProcessOwnerLedger, ProcessOwnerRecord};
use process_wrap::std::ChildWrapper;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread;

type SpawnResult = Result<(Box<dyn ChildWrapper>, u32), String>;
type SpawnSender = SyncSender<SpawnResult>;
type SpawnReceiver = Receiver<SpawnResult>;

/// Keeps the process-wrap spawning thread alive for the child's lifetime.
/// Dropping this guard without an explicit stop also releases the owner thread,
/// allowing Linux PDEATHSIG to clean up an orphaned child.
pub struct ProcessLifetime {
    stop: Option<SyncSender<()>>,
}

impl ProcessLifetime {
    pub fn stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

impl Drop for ProcessLifetime {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Spawn with the shared process policy. The caller keeps the wrapped child and
/// lifetime guard so process-group cleanup and parent-death hooks remain active.
pub(crate) fn spawn_process(
    command: Command,
    root: &Path,
    server_id: &str,
    argv: &[String],
) -> Result<(Box<dyn ChildWrapper>, u32, ProcessLifetime), String> {
    let (result_tx, result_rx) = sync_channel(1);
    let (stop_tx, stop_rx) = sync_channel(1);
    thread::spawn(move || spawn_owner(command, result_tx, stop_rx));
    let (mut child, process_group) = receive_spawn(result_rx)?;
    let lifetime = ProcessLifetime {
        stop: Some(stop_tx),
    };
    let record = ProcessOwnerRecord::capture(child.id(), process_group, root, server_id, argv)?;
    if let Err(error) = ProcessOwnerLedger::from_env().register(record) {
        let _ = child.kill();
        let _ = child.wait();
        let mut lifetime = lifetime;
        lifetime.stop();
        return Err(format!("could not register LSP process owner: {error}"));
    }
    Ok((child, process_group, lifetime))
}

fn spawn_owner(command: Command, result: SpawnSender, stop: Receiver<()>) {
    let mut wrapped = process_wrap::std::CommandWrap::from(command);
    #[cfg(unix)]
    wrapped.wrap(process_wrap::std::ProcessGroup::leader());
    #[cfg(target_os = "linux")]
    {
        let death = match process_wrap::std::PropagateThreadDeath::new(
            nix::sys::signal::Signal::SIGKILL as i32,
        ) {
            Ok(death) => death,
            Err(error) => {
                let _ = result.send(Err(format!(
                    "could not configure parent-death signal: {error}"
                )));
                return;
            }
        };
        wrapped.wrap(death);
    }
    let spawned = wrapped.spawn().map(|child| {
        let process_group = child.id();
        (child, process_group)
    });
    let Ok((child, process_group)) = spawned else {
        let _ = result.send(spawned.map_err(|error| error.to_string()));
        return;
    };
    if let Err(error) = result.send(Ok((child, process_group))) {
        if let Ok((mut child, _)) = error.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
        return;
    }
    // Keep this thread alive: Linux PDEATHSIG is tied to it.
    let _ = stop.recv();
}

fn receive_spawn(receiver: SpawnReceiver) -> Result<(Box<dyn ChildWrapper>, u32), String> {
    receiver
        .recv()
        .map_err(|error| format!("language server spawn owner stopped: {error}"))?
}
