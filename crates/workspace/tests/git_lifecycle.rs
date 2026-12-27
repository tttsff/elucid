mod support;

use engine_workspace::git::GitService;
use engine_workspace::git_trust::GitTrustStore;
use std::fs;
use support::git_fixtures::FakeGit;
use tempfile::tempdir;

#[test]
fn grant_revoke_and_permissions_control_the_lifecycle() {
    let project = tempdir().unwrap();
    let app_data = tempdir().unwrap();
    let fake = FakeGit::new(project.path(), app_data.path());
    let trust = GitTrustStore::new(app_data.path());
    let preview = trust.preview(project.path(), &fake.executable).unwrap();
    let record = trust.grant(&preview).unwrap();
    assert_eq!(record.project_root, project.path());
    assert_eq!(record.executable, fake.executable);
    assert!(trust.is_trusted(project.path(), &fake.executable).unwrap());
    // The record filename is a digest, so locate it through the directory rather
    // than relying on the project name.
    let entries = fs::read_dir(app_data.path().join("git-trust")).unwrap();
    let path = entries
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().and_then(|value| value.to_str()) == Some("json"))
        .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert!(trust.revoke(project.path()).unwrap());
    assert!(!trust.is_trusted(project.path(), &fake.executable).unwrap());
    let empty = app_data.path().join("empty");
    fs::create_dir(&empty).unwrap();
    let service = GitService::new(trust, fake.executable, &empty);
    assert!(service.status(project.path()).is_err());
}
