use engine::{Engine, EngineError, StoryTestSaveRequest};
use std::fs;
use tempfile::tempdir;

async fn open() -> (tempfile::TempDir, Engine, std::path::PathBuf) {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("package.json"), "{}\n").unwrap();
    let engine = Engine::new(&dir.path().join("data")).unwrap();
    engine.open_project(&root).await.unwrap();
    (dir, engine, root)
}

#[tokio::test]
async fn save_creates_missing_folders_and_refuses_to_overwrite() {
    let (_dir, engine, root) = open().await;
    let saved = engine
        .save_story_test(StoryTestSaveRequest {
            path: "tests/story.spec.js".to_owned(),
            content: "test('story', async () => {})\n".to_owned(),
        })
        .await
        .unwrap();
    assert_eq!(saved.path, "tests/story.spec.js");
    assert_eq!(
        fs::read_to_string(root.join("tests/story.spec.js")).unwrap(),
        "test('story', async () => {})\n"
    );

    let error = engine
        .save_story_test(StoryTestSaveRequest {
            path: "tests/story.spec.js".to_owned(),
            content: "changed\n".to_owned(),
        })
        .await
        .unwrap_err();
    assert!(matches!(error, EngineError::StoryTest(_)));
    assert_eq!(
        fs::read_to_string(root.join("tests/story.spec.js")).unwrap(),
        "test('story', async () => {})\n"
    );
}

#[tokio::test]
async fn save_refuses_a_draft_that_looks_like_a_secret() {
    let (_dir, engine, root) = open().await;
    let error = engine
        .save_story_test(StoryTestSaveRequest {
            path: "tests/secret.spec.js".to_owned(),
            content: "const key = \"sk-proj-abcdefghijklmnopqrstuvwxyz0123456789\"\n".to_owned(),
        })
        .await
        .unwrap_err();
    assert!(matches!(error, EngineError::StoryTest(_)));
    assert!(!root.join("tests/secret.spec.js").exists());
}
