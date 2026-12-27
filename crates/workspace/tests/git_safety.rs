mod support;

use engine_workspace::git::{GitError, GitService};
use engine_workspace::git_trust::GitTrustStore;
use std::fs;
use support::git_fixtures::FakeGit;
use tempfile::tempdir;

#[test]
fn trust_is_required_and_fixed_argv_environment_is_isolated() {
    let project = tempdir().unwrap();
    let app_data = tempdir().unwrap();
    let fake = FakeGit::new(project.path(), app_data.path());
    let empty = app_data.path().join("empty");
    fs::create_dir(&empty).unwrap();
    let trust = GitTrustStore::new(app_data.path());
    let service = GitService::new(
        GitTrustStore::new(app_data.path()),
        fake.executable.clone(),
        &empty,
    );
    assert!(matches!(
        service.status(project.path()),
        Err(GitError::NotTrusted)
    ));
    assert!(!fake.argv_log.exists());

    let preview = trust.preview(project.path(), &fake.executable).unwrap();
    trust.grant(&preview).unwrap();
    let original_path = std::env::var("PATH").unwrap();
    let output = service.status(project.path()).unwrap();
    assert!(output.stdout.contains("1 change"));
    let environment = fs::read_to_string(&fake.env_log).unwrap();
    assert!(!environment.contains(&original_path));
    assert!(environment.contains("PATH=/usr/bin:/bin"));
    assert!(environment.contains("GIT_CONFIG_NOSYSTEM=1"));
    let argv = fs::read_to_string(&fake.argv_log).unwrap();
    assert!(argv.contains("--no-optional-locks"));
    assert!(argv.contains("core.hooksPath="));
    assert!(!argv.contains("commit"));
}

#[test]
fn project_executable_and_top_level_mismatch_are_refused() {
    let project = tempdir().unwrap();
    let app_data = tempdir().unwrap();
    let project_git = project.path().join("git");
    fs::write(&project_git, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&project_git, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let trust = GitTrustStore::new(app_data.path());
    assert!(trust.preview(project.path(), &project_git).is_err());

    let other = tempdir().unwrap();
    let fake = FakeGit::with_reported_root(project.path(), other.path(), app_data.path(), true);
    let preview = trust.preview(project.path(), &fake.executable).unwrap();
    trust.grant(&preview).unwrap();
    let empty = app_data.path().join("empty");
    fs::create_dir(&empty).unwrap();
    let service = GitService::new(trust, fake.executable, &empty);
    assert!(matches!(
        service.status(project.path()),
        Err(GitError::TopLevelMismatch)
    ));
}

#[test]
fn no_head_gutter_is_empty_and_invalid_paths_are_refused() {
    let project = tempdir().unwrap();
    let app_data = tempdir().unwrap();
    let fake = FakeGit::with_reported_root(project.path(), project.path(), app_data.path(), false);
    let trust = GitTrustStore::new(app_data.path());
    let preview = trust.preview(project.path(), &fake.executable).unwrap();
    trust.grant(&preview).unwrap();
    let empty = app_data.path().join("empty");
    fs::create_dir(&empty).unwrap();
    let service = GitService::new(trust, fake.executable, &empty);
    let output = service.gutter(project.path(), "src/a.ts").unwrap();
    assert_eq!(output.code, 0);
    assert!(output.stdout.is_empty());
    assert!(matches!(
        service.diff(project.path(), "../escape", false),
        Err(GitError::InvalidPath(_))
    ));
}
