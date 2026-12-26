use super::ledger::{ProcessOwnerLedger, ProcessOwnerRecord};
use process_wrap::std::ChildWrapper;
use std::path::Path;
use std::process::Command;

/// Spawn with the shared process policy. The caller keeps the wrapped child so
/// process-group cleanup and parent-death hooks remain in force.
pub(crate) fn spawn_process(
    command: Command,
    root: &Path,
    server_id: &str,
    argv: &[String],
) -> Result<(Box<dyn ChildWrapper>, u32), String> {
    let mut wrapped = process_wrap::std::CommandWrap::from(command);
    #[cfg(unix)]
    wrapped.wrap(process_wrap::std::ProcessGroup::leader());
    #[cfg(target_os = "linux")]
    wrapped.wrap(
        process_wrap::std::PropagateThreadDeath::new(nix::sys::signal::Signal::SIGKILL as i32)
            .map_err(|error| format!("could not configure parent-death signal: {error}"))?,
    );
    let (mut child, process_group) = wrapped
        .spawn()
        .map(|child| {
            let process_group = child.id();
            (child, process_group)
        })
        .map_err(|error| format!("could not spawn language server: {error}"))?;
    let record = ProcessOwnerRecord::capture(child.id(), process_group, root, server_id, argv)?;
    if let Err(error) = ProcessOwnerLedger::from_env().register(record) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("could not register LSP process owner: {error}"));
    }
    Ok((child, process_group))
}
