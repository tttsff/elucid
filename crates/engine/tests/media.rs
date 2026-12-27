use engine::Engine;
use tempfile::tempdir;

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(&[0; 8]);
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes
}

#[tokio::test]
async fn media_open_read_scope_and_revoke() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    let other = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    engine.open_project(project.path()).await.unwrap();
    std::fs::create_dir(project.path().join("src")).unwrap();
    let bytes = png(64, 32);
    std::fs::write(project.path().join("src/a.png"), &bytes).unwrap();

    let opened = engine.media_open("src/a.png").await.unwrap();
    assert_eq!(opened.mime, "image/png");
    assert_eq!((opened.width, opened.height, opened.frames), (64, 32, 1));
    assert_eq!(engine.media_read(&opened.token).await.unwrap(), bytes);

    assert!(engine.media_revoke(&opened.token).unwrap());
    assert!(!engine.media_revoke(&opened.token).unwrap());
    engine.open_project(other.path()).await.unwrap();
    assert!(engine.media_read(&opened.token).await.is_err());
}

#[tokio::test]
async fn media_path_guards_and_project_revoke() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    engine.open_project(project.path()).await.unwrap();
    std::fs::create_dir(project.path().join("src")).unwrap();
    std::fs::write(project.path().join("src/safe.png"), png(1, 1)).unwrap();
    std::fs::write(project.path().join("src/original.png"), png(1, 1)).unwrap();
    std::fs::hard_link(
        project.path().join("src/original.png"),
        project.path().join("src/hard.png"),
    )
    .unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        project.path().join("src/original.png"),
        project.path().join("src/link.png"),
    )
    .unwrap();
    std::fs::write(project.path().join("src/not-image.txt"), b"not an image").unwrap();

    assert!(engine.media_open("src/hard.png").await.is_err());
    assert!(engine.media_open("src/link.png").await.is_err());
    assert!(engine.media_open("src/not-image.txt").await.is_err());
    assert!(engine.media_open("../outside.png").await.is_err());

    let opened = engine.media_open("src/safe.png").await.unwrap();
    assert_eq!(engine.media_revoke_project().await.unwrap(), 1);
    assert!(engine.media_read(&opened.token).await.is_err());
}
