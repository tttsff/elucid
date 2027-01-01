use engine::{Engine, GitIdentity};
use std::path::Path;
use std::process::Command;
use tempfile::tempdir;

fn git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?} failed");
}

fn repository(root: &Path) {
    git(root, &["init"]);
    git(root, &["config", "user.email", "test@example.com"]);
    git(root, &["config", "user.name", "Test"]);
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::write(root.join("src/a.txt"), "one\ntwo\n").unwrap();
    git(root, &["add", "src/a.txt"]);
    git(root, &["commit", "-m", "initial"]);
}

#[tokio::test]
async fn trust_status_diff_gutter_and_revoke() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    repository(project.path());
    let engine = Engine::new(data.path()).unwrap();
    engine.open_project(project.path()).await.unwrap();

    let preview = engine.git_trust_preview().await.unwrap();
    let _record = engine.git_trust_grant(preview).unwrap();
    let status = engine.git_status().await.unwrap();
    assert_eq!(status.code, 0);
    assert!(!status.stdout.is_empty());
    let diff = engine.git_diff("src/a.txt", false).await.unwrap();
    assert_eq!(diff.code, 0);

    let source = engine.read_file("src/a.txt").await.unwrap();
    let gutter = engine
        .git_gutter("src/a.txt", 1, &source.file_hash)
        .await
        .unwrap();
    assert!(!gutter.suppressed);
    let stale = engine
        .git_gutter("src/a.txt", 1, "wrong-hash")
        .await
        .unwrap();
    assert!(stale.suppressed);
    assert!(
        stale
            .reason
            .as_deref()
            .unwrap()
            .contains("save and Refresh Git")
    );

    assert!(engine.git_trust_revoke().await.unwrap());
    assert!(engine.git_status().await.is_err());
}

#[tokio::test]
async fn staging_and_committing_need_their_own_grant() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    repository(project.path());
    let engine = Engine::new(data.path()).unwrap();
    engine.open_project(project.path()).await.unwrap();
    assert!(engine.git_write_grant().await.is_err());

    let preview = engine.git_trust_preview().await.unwrap();
    engine.git_trust_grant(preview.clone()).unwrap();
    assert!(!engine.git_write_state().await.unwrap().allowed);
    engine.git_write_grant().await.unwrap();

    std::fs::write(project.path().join("src/a.txt"), "one\nthree\n").unwrap();
    let source = engine.read_file("src/a.txt").await.unwrap();
    let gutter = engine
        .git_gutter("src/a.txt", 1, &source.file_hash)
        .await
        .unwrap();
    assert!(gutter.output.stdout.contains("+three"));
    let token = engine.git_write_state().await.unwrap().token;
    engine
        .git_stage(token.clone(), vec!["src/a.txt".to_owned()])
        .await
        .unwrap();
    let state = engine.git_write_state().await.unwrap();
    assert_eq!(state.staged.len(), 1);
    let commit =
        |token: String| engine.git_commit(token, "three".to_owned(), GitIdentity::default());
    assert!(commit(token).await.is_err());
    let result = commit(state.token).await.unwrap();
    assert_eq!(result.branch, state.branch);
    let gutter = engine
        .git_gutter("src/a.txt", 1, &source.file_hash)
        .await
        .unwrap();
    assert!(gutter.output.stdout.is_empty());

    // Revoking Git access also takes back the right to write.
    engine.git_trust_revoke().await.unwrap();
    engine.git_trust_grant(preview).unwrap();
    assert!(!engine.git_write_state().await.unwrap().allowed);
}

#[tokio::test]
async fn gutter_cache_keeps_files_with_the_same_content_apart() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    repository(project.path());
    std::fs::write(project.path().join("src/b.txt"), "zero\n").unwrap();
    git(project.path(), &["add", "src/b.txt"]);
    git(project.path(), &["commit", "-m", "second"]);
    std::fs::write(project.path().join("src/a.txt"), "one\ntwo\nthree\n").unwrap();
    std::fs::write(project.path().join("src/b.txt"), "one\ntwo\nthree\n").unwrap();
    let engine = Engine::new(data.path()).unwrap();
    engine.open_project(project.path()).await.unwrap();
    let preview = engine.git_trust_preview().await.unwrap();
    engine.git_trust_grant(preview).unwrap();
    let hash = engine.read_file("src/a.txt").await.unwrap().file_hash;
    assert_eq!(engine.read_file("src/b.txt").await.unwrap().file_hash, hash);
    let first = engine.git_gutter("src/a.txt", 1, &hash).await.unwrap();
    let second = engine.git_gutter("src/b.txt", 1, &hash).await.unwrap();
    assert!(first.output.stdout.contains("+three"));
    assert!(
        second.output.stdout.contains("-zero"),
        "second file got the cached gutter of the first: {:?}",
        second.output.stdout
    );
}
