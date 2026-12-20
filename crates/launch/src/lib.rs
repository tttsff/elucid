#[cfg(not(unix))]
compile_error!("engine-launch currently supports Unix targets only (Linux and macOS)");

pub mod detect;
pub mod plan;
mod run;
mod session_record;
mod supervisor;

pub use detect::{DetectionInput, DetectionOutcome, detect_run_plans};
pub use plan::{
    NodeKind, Ownership, PlanError, PlanEvidence, PlanSource, PortSpec, PrepStep, PreviewSpec,
    RUN_PLAN_SCHEMA_VERSION, ReadinessCheck, RunCommand, RunNode, RunPlan, plan_fingerprint,
    validate_plan,
};
pub use run::{NodeSnapshot, NodeState, SupervisedSession};
pub use supervisor::{
    CleanupReport, LaunchError, ProcessSpec, RunningProcess, cleanup_stale_session,
    cleanup_stale_sessions, start_node_process, start_process,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_record::SessionRecord;
    use engine_domain::SessionId;
    use nix::sys::signal::{Signal, kill as nix_kill, killpg};
    use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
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

    fn group_exists(pgid: u32) -> bool {
        let Ok(raw) = i32::try_from(pgid) else {
            return false;
        };
        raw > 1 && killpg(Pid::from_raw(raw), None::<Signal>).is_ok()
    }

    struct GroupGuard(u32);

    impl Drop for GroupGuard {
        fn drop(&mut self) {
            if let Ok(raw) = i32::try_from(self.0)
                && raw > 1
            {
                let _ = killpg(Pid::from_raw(raw), Signal::SIGKILL);
            }
        }
    }

    fn wait_for_logged_child(running: &mut RunningProcess) -> u32 {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            for line in running.logs() {
                if let Ok(pid) = line.trim().parse::<u32>() {
                    return pid;
                }
            }
            assert!(
                Instant::now() < deadline,
                "background child PID was not written to the process logs"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn reap_process(pid: u32) {
        let raw = i32::try_from(pid).expect("test PID fits pid_t");
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match waitpid(Pid::from_raw(raw), Some(WaitPidFlag::WNOHANG)) {
                Ok(WaitStatus::StillAlive) => {
                    assert!(Instant::now() < deadline, "leader {pid} did not exit");
                    thread::sleep(Duration::from_millis(10));
                }
                Ok(_) | Err(nix::errno::Errno::ECHILD) => return,
                Err(error) => panic!("waitpid failed: {error}"),
            }
        }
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
    fn stop_cleans_descendants_after_the_group_leader_exits() {
        let dir = tempdir().unwrap();
        let sid = SessionId::generate();
        let mut running = start_process(
            &spec("sh", &["-c", "sleep 60 & echo $!; wait"], dir.path()),
            &sid,
            dir.path(),
        )
        .unwrap();
        let pgid = running.pid();
        let _guard = GroupGuard(pgid);
        wait_for_logged_child(&mut running);
        nix_kill(Pid::from_raw(pgid as i32), Signal::SIGKILL).unwrap();
        thread::sleep(Duration::from_millis(100));
        assert!(
            group_exists(pgid),
            "expected the background child to remain"
        );

        running.stop(Duration::from_millis(200)).unwrap();
        assert!(!group_exists(pgid), "background child survived stop");
        assert!(!record_path(dir.path(), &sid).exists());
    }

    #[test]
    fn stop_escalates_to_sigkill_for_a_descendant_that_ignores_sigterm() {
        let dir = tempdir().unwrap();
        let sid = SessionId::generate();
        let mut running = start_process(
            &spec(
                "sh",
                &["-c", "trap '' TERM; sleep 60 & echo $!; wait"],
                dir.path(),
            ),
            &sid,
            dir.path(),
        )
        .unwrap();
        let pgid = running.pid();
        let _guard = GroupGuard(pgid);
        wait_for_logged_child(&mut running);
        nix_kill(Pid::from_raw(pgid as i32), Signal::SIGKILL).unwrap();
        thread::sleep(Duration::from_millis(100));
        assert!(group_exists(pgid), "expected the child to remain");

        running.stop(Duration::from_millis(200)).unwrap();
        assert!(!group_exists(pgid), "TERM-ignoring child survived stop");
    }

    #[test]
    fn stale_cleanup_cleans_a_group_after_its_leader_exits() {
        let dir = tempdir().unwrap();
        let sid = SessionId::generate();
        let mut running = start_process(
            &spec("sh", &["-c", "sleep 60 & echo $!; wait"], dir.path()),
            &sid,
            dir.path(),
        )
        .unwrap();
        let pgid = running.pid();
        let _guard = GroupGuard(pgid);
        wait_for_logged_child(&mut running);
        nix_kill(Pid::from_raw(pgid as i32), Signal::SIGKILL).unwrap();
        reap_process(pgid);
        assert!(
            group_exists(pgid),
            "expected the background child to remain"
        );
        drop(running);

        let report = cleanup_stale_sessions(dir.path());
        assert!(report.removed.contains(&sid), "{report:?}");
        assert!(!report.skipped.contains(&sid));
        assert!(
            !group_exists(pgid),
            "background child survived stale cleanup"
        );
        assert!(!record_path(dir.path(), &sid).exists());
    }

    #[test]
    fn stale_cleanup_skips_a_group_it_cannot_verify() {
        let dir = tempdir().unwrap();
        let sid = SessionId::generate();
        let mut running = start_process(
            &spec(
                "sh",
                &["-c", "env -u ENGINE_SESSION_ID sleep 60 & echo $!; wait"],
                dir.path(),
            ),
            &sid,
            dir.path(),
        )
        .unwrap();
        let pgid = running.pid();
        let _guard = GroupGuard(pgid);
        wait_for_logged_child(&mut running);
        nix_kill(Pid::from_raw(pgid as i32), Signal::SIGKILL).unwrap();
        reap_process(pgid);
        drop(running);

        let report = cleanup_stale_sessions(dir.path());
        assert!(group_exists(pgid), "unverified group was killed");
        assert!(report.skipped.contains(&sid), "{report:?}");
        assert!(!record_path(dir.path(), &sid).exists());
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
    fn stale_record_cleanup_skips_session_identity_mismatch() {
        let dir = tempdir().unwrap();
        let sid = SessionId::generate();
        let mut running =
            start_process(&spec("sleep", &["60"], dir.path()), &sid, dir.path()).unwrap();
        let pid = running.pid();
        let path = record_path(dir.path(), &sid);

        let mut record: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let other = SessionId::generate();
        record["sessionId"] = json!(other.to_string());
        fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();

        let report = cleanup_stale_sessions(dir.path());
        assert!(report.skipped.contains(&other), "{report:?}");
        assert!(!report.removed.contains(&sid));
        assert!(!path.exists());
        assert!(running.is_running().unwrap());

        running.stop(Duration::from_secs(2)).unwrap();
        assert!(!process_exists(pid));
    }
    #[test]
    fn concurrent_node_records_do_not_share_a_temporary_file() {
        let dir = tempdir().unwrap();
        let data = dir.path().join("data");
        let session = SessionId::generate();
        let mut handles = Vec::new();
        for index in 0..24 {
            let data = data.clone();
            let session = session.clone();
            handles.push(std::thread::spawn(move || {
                SessionRecord {
                    session_id: session,
                    node_id: Some(format!("node-{index}")),
                    pid: 1000 + index,
                    pgid: 1000 + index,
                    process_start_time: 1,
                    program: "sh".to_owned(),
                    cwd: ".".to_owned(),
                }
                .write(&data)
                .unwrap();
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }
        let records = fs::read_dir(data.join("sessions"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().and_then(|ext| ext.to_str()) == Some("json"))
            .count();
        assert_eq!(records, 24, "all concurrent node records must survive");
        let leftovers = fs::read_dir(data.join("sessions"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(leftovers, 0, "temporary record files must be renamed away");
    }
}
