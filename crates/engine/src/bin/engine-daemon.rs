#[cfg(not(unix))]
fn main() {}

#[cfg(unix)]
mod unix_main {
    use engine::SessionDaemon;
    use signal_hook::consts::signal::{SIGINT, SIGTERM};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::Duration;

    pub(super) fn main() {
        if let Err(error) = run() {
            eprintln!("engine-daemon: {error}");
            std::process::exit(1);
        }
    }

    fn run() -> Result<(), Box<dyn std::error::Error>> {
        let stop = Arc::new(AtomicBool::new(false));
        for signal in [SIGINT, SIGTERM] {
            signal_hook::flag::register(signal, Arc::clone(&stop))?;
        }
        let data_dir = std::env::args_os()
            .nth(1)
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(|home| PathBuf::from(home).join(".local/share/dev.engine.desktop"))
            })
            .ok_or("could not resolve the Elucid data directory")?;
        let daemon = SessionDaemon::start(&data_dir)?;
        eprintln!(
            "engine-daemon listening on {}",
            daemon.socket_path().display()
        );
        while !stop.load(Ordering::SeqCst) && !daemon.shutdown_requested() {
            thread::sleep(Duration::from_millis(100));
        }
        daemon.stop()?;
        Ok(())
    }
}

#[cfg(unix)]
fn main() {
    unix_main::main();
}
