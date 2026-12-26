use process_wrap::std::ChildWrapper;
use std::process::Command;

/// Spawn with the shared process policy. The caller keeps the wrapped child so
/// process-group cleanup and parent-death hooks remain in force.
pub(crate) fn spawn_process(command: Command) -> Result<(Box<dyn ChildWrapper>, u32), String> {
    let mut wrapped = process_wrap::std::CommandWrap::from(command);
    #[cfg(unix)]
    wrapped.wrap(process_wrap::std::ProcessGroup::leader());
    #[cfg(target_os = "linux")]
    wrapped.wrap(
        process_wrap::std::PropagateThreadDeath::new(nix::sys::signal::Signal::SIGKILL as i32)
            .map_err(|error| format!("could not configure parent-death signal: {error}"))?,
    );
    let child = wrapped
        .spawn()
        .map_err(|error| format!("could not spawn language server: {error}"))?;
    let process_group = child.id();
    Ok((child, process_group))
}
