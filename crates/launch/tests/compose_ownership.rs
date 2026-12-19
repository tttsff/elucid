mod support;

use engine_domain::SessionId;
use engine_launch::{
    NodeKind, Ownership, PortSpec, RunCommand, RunNode, SupervisedSession, plan::PlanSource,
};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;
use support::{plan, session_files};
use tempfile::tempdir;

fn fake_docker(dir: &Path, log: &Path, stop_log: &Path) -> std::path::PathBuf {
    let path = dir.join("docker");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\ncase \"$1 $2\" in\n  'compose ps') printf 'pre-existing\\n'; exit 0;;\n  'compose up') echo compose-up; sleep 60;;\n  'compose stop') printf '%s\\n' \"$*\" >> {stop_log}; exit 0;;\nesac\n",
        log = log.display(),
        stop_log = stop_log.display()
    );
    fs::write(&path, script).unwrap();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions).unwrap();
    path
}

#[test]
fn compose_pre_existing_services_are_not_stopped_and_owned_services_are() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    let data = dir.path().join("data");
    let log = dir.path().join("docker.log");
    let stop_log = dir.path().join("docker-stop.log");
    let docker = fake_docker(dir.path(), &log, &stop_log);
    let node = RunNode {
        id: "compose".to_owned(),
        label: "Compose".to_owned(),
        kind: NodeKind::Compose,
        command: RunCommand {
            program: docker.to_string_lossy().into_owned(),
            args: vec!["compose".to_owned(), "up".to_owned()],
        },
        cwd: ".".to_owned(),
        env: BTreeMap::from([
            (
                "FAKE_DOCKER_LOG".to_owned(),
                log.to_string_lossy().into_owned(),
            ),
            (
                "FAKE_DOCKER_STOP".to_owned(),
                stop_log.to_string_lossy().into_owned(),
            ),
        ]),
        ports: vec![
            PortSpec {
                name: "pre-existing".to_owned(),
                preferred: 0,
                env: String::new(),
            },
            PortSpec {
                name: "owned".to_owned(),
                preferred: 0,
                env: String::new(),
            },
        ],
        readiness: vec![],
        depends_on: vec![],
        ownership: Ownership::EngineOwned,
        evidence: vec![],
    };
    let mut plan = plan(vec![node], Vec::new(), None);
    plan.source = PlanSource::Compose;
    let mut session = SupervisedSession::start(
        &plan,
        &project,
        &SessionId::generate(),
        &data,
        BTreeMap::new(),
    )
    .unwrap();
    let ownership = session.service_ownership("compose");
    assert_eq!(ownership.get("pre-existing"), Some(&Ownership::PreExisting));
    assert_eq!(ownership.get("owned"), Some(&Ownership::EngineOwned));
    session.stop(Duration::from_secs(2)).unwrap();
    let stopped = fs::read_to_string(&stop_log).unwrap_or_default();
    assert!(
        stopped.contains("owned"),
        "owned service should be stopped: {stopped:?}"
    );
    assert!(
        !stopped.contains("pre-existing"),
        "pre-existing service must not be stopped: {stopped:?}"
    );
    assert_eq!(session_files(&data), 0);
    let invocations = fs::read_to_string(&log).unwrap_or_default();
    assert!(
        invocations.contains("compose ps"),
        "ownership query must run: {invocations:?}"
    );
}
