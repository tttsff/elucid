#[cfg(not(unix))]
compile_error!("engine-launch currently supports Unix targets only (Linux and macOS)");

mod session_record;
mod supervisor;

pub use supervisor::{
    CleanupReport, LaunchError, ProcessSpec, RunningProcess, cleanup_stale_sessions, start_process,
};

#[cfg(test)]
mod tests {
    use super::*;
    use engine_domain::SessionId;
    use nix::sys::signal::{Signal, kill as nix_kill};
    use nix::unistd::Pid;
    use serde_json::{Value, json};
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::thread;
    use std::time::{Duration, Instant};
    use tempfile::tempdir;

    fn spec(program: &str, args: &[&str], cwd: &Path) -> ProcessSpec {
        ProcessSpec {
            program: program.to_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            cwd: cwd.to_path_buf(),
            env: BTreeMap::new(),
        }
    }

    fn record_path(data_dir: &Path, session_id: &SessionId) -> PathBuf {
        data_dir.join("sessions").join(format!("{session_id}.json"))
    }

    fn process_exists(pid: u32) -> bool {
        let Ok(raw) = i32::try_from(pid) else {
            return false;
        };
        nix_kill(Pid::from_raw(raw), None::<Signal>).is_ok()
    }

    #[test]
    fn start_writes_record_and_stop_removes_it() {
        let dir = tempdir().unwrap();
        let sid = SessionId::generate();
        let sid_text = sid.to_string();
        let mut running = start_process(
            &spec("sh", &["-c", "sleep 60"], dir.path()),
            &sid,
            dir.path(),
        )
        .unwrap();

        let path = record_path(dir.path(), &sid);
        assert!(path.exists());
        assert!(running.is_running().unwrap());

        let record: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(record["sessionId"].as_str(), Some(sid_text.as_str()));
        assert_eq!(record["pid"].as_u64(), Some(u64::from(running.pid())));
        assert_eq!(record["pgid"].as_u64(), Some(u64::from(running.pid())));
        assert!(record["processStartTime"].as_u64().unwrap_or(0) > 0);
        assert_eq!(record["program"].as_str(), Some("sh"));
        assert!(record["cwd"].as_str().is_some_and(|cwd| !cwd.is_empty()));

        running.stop(Duration::from_secs(2)).unwrap();
        assert!(!path.exists());
        assert!(!running.is_running().unwrap());
    }

    #[test]
    fn stop_is_idempotent() {
        let dir = tempdir().unwrap();
        let sid = SessionId::generate();
        let mut running = start_process(
            &spec("sh", &["-c", "sleep 60"], dir.path()),
            &sid,
            dir.path(),
        )
        .unwrap();
        let path = record_path(dir.path(), &sid);

        running.stop(Duration::from_secs(2)).unwrap();
        running.stop(Duration::from_secs(2)).unwrap();
        assert!(!path.exists());
        assert!(!running.is_running().unwrap());
    }

    #[test]
    fn output_flood_does_not_block_stop() {
        let dir = tempdir().unwrap();
        let sid = SessionId::generate();
        let mut running = start_process(
            &spec(
                "sh",
                &["-c", "yes x | head -n 600000; sleep 60"],
                dir.path(),
            ),
            &sid,
            dir.path(),
        )
        .unwrap();

        let deadline = Instant::now() + Duration::from_secs(3);
        while running.logs().len() < 200 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(running.logs().len(), 200);

        let started = Instant::now();
        running.stop(Duration::from_secs(2)).unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "stop took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn stale_record_cleanup_kills_only_verified_owned_process() {
        let dir = tempdir().unwrap();
        let sid = SessionId::generate();
        let running = start_process(&spec("sleep", &["60"], dir.path()), &sid, dir.path()).unwrap();
        let pid = running.pid();
        let path = record_path(dir.path(), &sid);
        drop(running);

        assert!(process_exists(pid));
        let report = cleanup_stale_sessions(dir.path());
        assert!(report.removed.contains(&sid), "{report:?}");
        assert!(!report.skipped.contains(&sid));
        assert!(!path.exists());
        assert!(!process_exists(pid), "child {pid} survived cleanup");
    }

    #[test]
    fn stale_record_cleanup_skips_pid_mismatch() {
        let dir = tempdir().unwrap();
        let sid = SessionId::generate();
        let mut running =
            start_process(&spec("sleep", &["60"], dir.path()), &sid, dir.path()).unwrap();
        let pid = running.pid();
        let path = record_path(dir.path(), &sid);

        let mut record: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        record["program"] = json!("not-the-sleep-program");
        fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();

        let report = cleanup_stale_sessions(dir.path());
        assert!(report.skipped.contains(&sid), "{report:?}");
        assert!(!report.removed.contains(&sid));
        assert!(!path.exists());
        assert!(running.is_running().unwrap());

        running.stop(Duration::from_secs(2)).unwrap();
        assert!(!process_exists(pid));
    }
}
