use engine::{Engine, EngineError, FileWriteRequest, MAX_EDITABLE_FILE_BYTES};
use std::fs;
use std::path::PathBuf;
use tempfile::tempdir;

async fn start() -> (tempfile::TempDir, Engine, PathBuf) {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("README.md"), "Demo\n").unwrap();
    fs::write(root.join("src/app.ts"), "export const value = 1\n").unwrap();
    let engine = Engine::new(&dir.path().join("data")).unwrap();
    engine.open_project(&root).await.unwrap();
    (dir, engine, root)
}

fn write(path: &str, content: &str, expected_hash: Option<&str>, create: bool) -> FileWriteRequest {
    FileWriteRequest {
        path: path.to_owned(),
        content: content.to_owned(),
        expected_hash: expected_hash.map(str::to_owned),
        create,
    }
}

#[tokio::test]
async fn reads_and_saves_an_existing_file_with_a_matching_hash() {
    let (_dir, engine, root) = start().await;
    let original = engine.read_file("src/app.ts").await.unwrap();
    assert_eq!(original.path, "src/app.ts");
    assert_eq!(original.content, "export const value = 1\n");
    assert_eq!(original.file_hash.len(), 64);

    let saved = engine
        .write_file(write(
            "src/app.ts",
            "export const value = 2\n",
            Some(&original.file_hash),
            false,
        ))
        .await
        .unwrap();
    assert_eq!(saved.path, "src/app.ts");
    assert_eq!(saved.file_hash.len(), 64);
    assert_eq!(
        fs::read_to_string(root.join("src/app.ts")).unwrap(),
        "export const value = 2\n"
    );
    assert_eq!(
        engine.read_file("src/app.ts").await.unwrap().content,
        "export const value = 2\n"
    );
}

#[tokio::test]
async fn stale_overwrite_is_rejected_without_changing_the_file() {
    let (_dir, engine, root) = start().await;
    let original = engine.read_file("src/app.ts").await.unwrap();
    fs::write(root.join("src/app.ts"), "external change\n").unwrap();

    let result = engine
        .write_file(write(
            "src/app.ts",
            "overwrite\n",
            Some(&original.file_hash),
            false,
        ))
        .await;
    assert!(matches!(result, Err(EngineError::FileChanged(_))));
    assert_eq!(
        fs::read_to_string(root.join("src/app.ts")).unwrap(),
        "external change\n"
    );

    let result = engine
        .write_file(write("src/app.ts", "overwrite\n", None, false))
        .await;
    assert!(matches!(
        result,
        Err(EngineError::FileExpectedHashRequired(_))
    ));
    assert_eq!(
        fs::read_to_string(root.join("src/app.ts")).unwrap(),
        "external change\n"
    );
}

#[tokio::test]
async fn creates_new_files_and_rejects_duplicate_or_missing_overwrites() {
    let (_dir, engine, root) = start().await;
    let saved = engine
        .write_file(write(
            "src/new.ts",
            "export const fresh = true\n",
            None,
            true,
        ))
        .await
        .unwrap();
    assert_eq!(saved.path, "src/new.ts");
    assert_eq!(
        fs::read_to_string(root.join("src/new.ts")).unwrap(),
        "export const fresh = true\n"
    );
    assert!(matches!(
        engine
            .write_file(write("src/new.ts", "again\n", None, true))
            .await,
        Err(EngineError::FileAlreadyExists(_))
    ));
    assert!(matches!(
        engine
            .write_file(write("src/missing.ts", "new\n", None, false))
            .await,
        Err(EngineError::FileNotFound(_))
    ));
}

#[tokio::test]
async fn deletes_an_existing_file_only_with_the_current_hash() {
    let (_dir, engine, root) = start().await;
    let original = engine.read_file("src/app.ts").await.unwrap();
    let stale = engine.read_file("README.md").await.unwrap();

    let result = engine.delete_file("src/app.ts", &stale.file_hash).await;
    assert!(matches!(result, Err(EngineError::FileChanged(_))));
    assert!(root.join("src/app.ts").exists());

    engine
        .delete_file("src/app.ts", &original.file_hash)
        .await
        .unwrap();
    assert!(!root.join("src/app.ts").exists());
    assert!(matches!(
        engine.read_file("src/app.ts").await,
        Err(EngineError::FileNotFound(_))
    ));
    assert!(matches!(
        engine.delete_file(".git/config", "anything").await,
        Err(EngineError::FilePathProtected(_))
    ));
}

#[tokio::test]
async fn renames_a_file_without_creating_or_overwriting_destinations() {
    let (_dir, engine, root) = start().await;
    let original = engine.read_file("src/app.ts").await.unwrap();

    let result = engine
        .rename_file("src/app.ts", "src/other.ts", "wrong-hash")
        .await;
    assert!(matches!(result, Err(EngineError::FileChanged(_))));

    let result = engine
        .rename_file("src/app.ts", "README.md", &original.file_hash)
        .await;
    assert!(matches!(result, Err(EngineError::FileAlreadyExists(_))));

    let result = engine
        .rename_file("src/app.ts", "../outside.ts", &original.file_hash)
        .await;
    assert!(matches!(result, Err(EngineError::FilePathNotRelative(_))));

    let saved = engine
        .rename_file("src/app.ts", "src/renamed.ts", &original.file_hash)
        .await
        .unwrap();
    assert_eq!(saved.path, "src/renamed.ts");
    assert_eq!(saved.file_hash, original.file_hash);
    assert!(!root.join("src/app.ts").exists());
    assert_eq!(
        fs::read_to_string(root.join("src/renamed.ts")).unwrap(),
        "export const value = 1\n"
    );
    assert!(matches!(
        engine
            .rename_file("src/renamed.ts", ".git/config", &original.file_hash)
            .await,
        Err(EngineError::FilePathProtected(_))
    ));
}

#[cfg(unix)]
#[tokio::test]
async fn non_regular_files_are_rejected_before_reading() {
    let (_dir, engine, root) = start().await;
    let fifo = root.join("pipe.txt");
    let status = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("mkfifo should be available");
    assert!(status.success());

    assert!(matches!(
        engine.read_file("pipe.txt").await,
        Err(EngineError::FileNotRegular(_))
    ));
    assert!(matches!(
        engine
            .write_file(write("pipe.txt", "replacement\n", Some("hash"), false))
            .await,
        Err(EngineError::FileNotRegular(_))
    ));
    assert!(matches!(
        engine.delete_file("pipe.txt", "hash").await,
        Err(EngineError::FileNotRegular(_))
    ));
    assert!(matches!(
        engine
            .rename_file("pipe.txt", "src/moved.txt", "hash")
            .await,
        Err(EngineError::FileNotRegular(_))
    ));
}

#[cfg(unix)]
#[tokio::test]
async fn file_links_cannot_be_deleted_or_renamed_as_their_target() {
    use std::os::unix::fs::symlink;

    let (_dir, engine, root) = start().await;
    symlink("app.ts", root.join("src/link.ts")).unwrap();
    let target = engine.read_file("src/app.ts").await.unwrap();
    let through_link = engine.read_file("src/link.ts").await.unwrap();
    assert_eq!(through_link.content, target.content);

    let error = engine
        .delete_file("src/link.ts", &through_link.file_hash)
        .await
        .unwrap_err();
    assert!(matches!(error, EngineError::FilePathSymlink(_)));
    assert!(root.join("src/app.ts").exists());
    assert!(
        root.join("src/link.ts")
            .symlink_metadata()
            .unwrap()
            .is_symlink()
    );

    let error = engine
        .rename_file("src/link.ts", "src/moved.ts", &through_link.file_hash)
        .await
        .unwrap_err();
    assert!(matches!(error, EngineError::FilePathSymlink(_)));
    assert!(root.join("src/app.ts").exists());
    assert!(
        root.join("src/link.ts")
            .symlink_metadata()
            .unwrap()
            .is_symlink()
    );
    assert!(!root.join("src/moved.ts").exists());
}

#[tokio::test]
async fn rejects_unsafe_paths_and_protected_project_locations() {
    let (_dir, engine, root) = start().await;
    let outside = root.parent().unwrap().join("outside.txt");
    fs::write(&outside, "outside\n").unwrap();

    for path in [
        "",
        ".",
        "../outside.txt",
        "src/../../outside.txt",
        outside.to_str().unwrap(),
    ] {
        assert!(
            matches!(
                engine.read_file(path).await,
                Err(EngineError::FilePathNotRelative(_))
            ),
            "path should be rejected: {path:?}"
        );
    }

    fs::create_dir_all(root.join(".git")).unwrap();
    fs::write(root.join(".git/config"), "[core]\n").unwrap();
    assert!(matches!(
        engine.read_file(".git/config").await,
        Err(EngineError::FilePathProtected(_))
    ));
    assert!(matches!(
        engine
            .write_file(write(".git/config", "[core]\nchanged\n", None, true))
            .await,
        Err(EngineError::FilePathProtected(_))
    ));

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, root.join("leak.txt")).unwrap();
        assert!(matches!(
            engine.read_file("leak.txt").await,
            Err(EngineError::FileOutsideProject(_))
        ));
        assert!(matches!(
            engine
                .write_file(write("leak.txt", "updated\n", None, true))
                .await,
            Err(EngineError::FileAlreadyExists(_))
        ));
        let stale = "0".repeat(64);
        assert!(matches!(
            engine
                .write_file(write("leak.txt", "updated\n", Some(&stale), false))
                .await,
            Err(EngineError::FileOutsideProject(_))
        ));
        assert_eq!(fs::read_to_string(&outside).unwrap(), "outside\n");
    }
}

#[tokio::test]
async fn rejects_non_utf8_nul_and_oversized_files_and_writes() {
    let (_dir, engine, root) = start().await;
    fs::write(root.join("binary.bin"), [0xff, 0xfe, 0xfd]).unwrap();
    assert!(matches!(
        engine.read_file("binary.bin").await,
        Err(EngineError::FileNotText(_))
    ));

    fs::write(root.join("nul.txt"), [b'a', 0, b'b']).unwrap();
    assert!(matches!(
        engine.read_file("nul.txt").await,
        Err(EngineError::FileNotText(_))
    ));

    let oversized = vec![b'a'; usize::try_from(MAX_EDITABLE_FILE_BYTES + 1).unwrap()];
    fs::write(root.join("large.txt"), &oversized).unwrap();
    assert!(matches!(
        engine.read_file("large.txt").await,
        Err(EngineError::FileTooLarge(_))
    ));

    let original = engine.read_file("src/app.ts").await.unwrap();
    let request = write(
        "src/app.ts",
        &"x".repeat(usize::try_from(MAX_EDITABLE_FILE_BYTES + 1).unwrap()),
        Some(&original.file_hash),
        false,
    );
    assert!(matches!(
        engine.write_file(request).await,
        Err(EngineError::FileTooLarge(_))
    ));
    assert_eq!(
        fs::read_to_string(root.join("src/app.ts")).unwrap(),
        "export const value = 1\n"
    );
}

#[tokio::test]
async fn creates_lists_renames_and_deletes_folders() {
    let (_dir, engine, root) = start().await;

    assert_eq!(engine.create_folder("empty").await.unwrap().path, "empty");
    assert_eq!(
        engine.create_folder("empty/nested").await.unwrap().path,
        "empty/nested"
    );
    fs::write(root.join("empty/nested/note.ts"), "export const note = 1\n").unwrap();
    let report = engine.index_report().await.unwrap();
    assert!(report.directories.contains(&"empty".to_owned()));
    assert!(report.directories.contains(&"empty/nested".to_owned()));
    assert!(report.directories.contains(&"src".to_owned()));

    assert_eq!(
        engine.rename_folder("empty", "renamed").await.unwrap().path,
        "renamed"
    );
    assert!(!root.join("empty").exists());
    assert_eq!(
        fs::read_to_string(root.join("renamed/nested/note.ts")).unwrap(),
        "export const note = 1\n"
    );
    let report = engine.index_report().await.unwrap();
    assert!(report.directories.contains(&"renamed/nested".to_owned()));
    assert!(!report.directories.contains(&"empty".to_owned()));

    engine.delete_folder("renamed").await.unwrap();
    assert!(!root.join("renamed").exists());
    let report = engine.index_report().await.unwrap();
    assert!(!report.directories.contains(&"renamed".to_owned()));
}

#[tokio::test]
async fn folder_operations_refuse_conflicts_traversal_and_protected_trees() {
    let (_dir, engine, root) = start().await;
    engine.create_folder("src/new").await.unwrap();
    assert!(matches!(
        engine.create_folder("src/new").await,
        Err(EngineError::PathAlreadyExists(_))
    ));
    assert!(matches!(
        engine.rename_folder("src", "src/new/inner").await,
        Err(EngineError::FolderMoveIntoSelf(_))
    ));
    engine.create_folder("other").await.unwrap();
    assert!(matches!(
        engine.rename_folder("src", "other").await,
        Err(EngineError::PathAlreadyExists(_))
    ));
    assert!(matches!(
        engine.delete_folder("missing").await,
        Err(EngineError::FolderNotFound(_))
    ));
    assert!(matches!(
        engine.rename_folder("README.md", "renamed.md").await,
        Err(EngineError::NotAFolder(_))
    ));
    assert!(matches!(
        engine.delete_folder("README.md").await,
        Err(EngineError::NotAFolder(_))
    ));
    assert!(matches!(
        engine.create_folder("../outside").await,
        Err(EngineError::FilePathNotRelative(_))
    ));

    fs::create_dir_all(root.join("protected/.git")).unwrap();
    assert!(matches!(
        engine.delete_folder("protected").await,
        Err(EngineError::FolderProtected(_))
    ));
    assert!(root.join("protected/.git").is_dir());

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("other"), root.join("linked")).unwrap();
        assert!(matches!(
            engine.delete_folder("linked").await,
            Err(EngineError::FilePathSymlink(_))
        ));
        assert!(matches!(
            engine.rename_folder("linked", "linked2").await,
            Err(EngineError::FilePathSymlink(_))
        ));
    }
}

#[tokio::test]
async fn protects_the_active_engine_data_directory_inside_the_project() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("README.md"), "Demo\n").unwrap();
    let data = root.join(".engine-data");
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&root).await.unwrap();
    let database = data.join("engine.db");
    assert!(database.is_file());

    assert!(
        matches!(
            engine.read_file(".engine-data/engine.db").await,
            Err(EngineError::FilePathProtected(_))
        ),
        "reading the active Engine database must be rejected"
    );
    assert!(matches!(
        engine
            .write_file(write(".engine-data/engine.db", "corrupt\n", None, false,))
            .await,
        Err(EngineError::FilePathProtected(_))
    ));
    assert!(database.is_file());
}

#[tokio::test]
async fn folder_operations_refuse_the_active_engine_data_directory_subtree() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(root.join("nested")).unwrap();
    fs::write(root.join("README.md"), "Demo\n").unwrap();
    let data = root.join("nested/.engine-data");
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&root).await.unwrap();
    let database = data.join("engine.db");
    assert!(database.is_file());

    assert!(matches!(
        engine.delete_folder("nested/.engine-data").await,
        Err(EngineError::FilePathProtected(_))
    ));
    assert!(matches!(
        engine.rename_folder("nested/.engine-data", "renamed").await,
        Err(EngineError::FilePathProtected(_))
    ));
    assert!(matches!(
        engine.delete_folder("nested").await,
        Err(EngineError::FolderProtected(_))
    ));
    assert!(matches!(
        engine.rename_folder("nested", "renamed").await,
        Err(EngineError::FolderProtected(_))
    ));
    assert!(database.is_file());
}

#[cfg(unix)]
#[tokio::test]
async fn atomic_save_replaces_the_inode_preserves_mode_and_cleans_scratch_files() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let (_dir, engine, root) = start().await;
    let path = root.join("src/app.ts");
    let before = fs::metadata(&path).unwrap();
    let (before_uid, before_gid) = (before.uid(), before.gid());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    let original = engine.read_file("src/app.ts").await.unwrap();
    let saved = engine
        .write_file(write(
            "src/app.ts",
            "export const value = 2\n",
            Some(&original.file_hash),
            false,
        ))
        .await
        .unwrap();
    assert_eq!(saved.path, "src/app.ts");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "export const value = 2\n"
    );
    let after = fs::metadata(&path).unwrap();
    assert_ne!(
        after.ino(),
        before.ino(),
        "an atomic overwrite must replace the file rather than truncate it"
    );
    assert_eq!(after.permissions().mode() & 0o777, 0o640);
    assert_eq!(after.uid(), before_uid);
    assert_eq!(after.gid(), before_gid);

    let created = engine
        .write_file(write(
            "src/atomic-new.ts",
            "export const fresh = true\n",
            None,
            true,
        ))
        .await
        .unwrap();
    assert_eq!(created.path, "src/atomic-new.ts");
    assert_eq!(
        fs::read_to_string(root.join("src/atomic-new.ts")).unwrap(),
        "export const fresh = true\n"
    );
    assert!(
        fs::read_dir(root.join("src"))
            .unwrap()
            .filter_map(Result::ok)
            .all(|entry| !entry
                .file_name()
                .to_string_lossy()
                .starts_with(".engine-write-")),
        "atomic saves must not leave scratch files behind"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn atomic_saves_reject_hard_links_and_read_only_parent_folders() {
    use std::os::unix::fs::PermissionsExt;

    let (_dir, engine, root) = start().await;
    let outside = root.parent().unwrap().join("outside-hardlink.txt");
    fs::write(&outside, "outside original\n").unwrap();
    fs::remove_file(root.join("src/app.ts")).unwrap();
    fs::hard_link(&outside, root.join("src/app.ts")).unwrap();
    let linked = engine.read_file("src/app.ts").await.unwrap();
    assert_eq!(linked.content, "outside original\n");
    let blocked = engine
        .write_file(write(
            "src/app.ts",
            "changed through the link\n",
            Some(&linked.file_hash),
            false,
        ))
        .await
        .unwrap_err();
    assert!(matches!(blocked, EngineError::FileHardLinked(_)));
    assert_eq!(fs::read_to_string(&outside).unwrap(), "outside original\n");
    assert_eq!(
        fs::read_to_string(root.join("src/app.ts")).unwrap(),
        "outside original\n"
    );

    let src = root.join("src");
    engine
        .write_file(write("src/read-only-target.ts", "before\n", None, true))
        .await
        .unwrap();
    let target = engine.read_file("src/read-only-target.ts").await.unwrap();
    fs::set_permissions(&src, fs::Permissions::from_mode(0o555)).unwrap();
    let blocked = engine
        .write_file(write(
            "src/read-only-target.ts",
            "changed in a read-only folder\n",
            Some(&target.file_hash),
            false,
        ))
        .await
        .unwrap_err();
    fs::set_permissions(&src, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(blocked, EngineError::DirectoryWriteRequired(_)));
    assert_eq!(
        fs::read_to_string(root.join("src/read-only-target.ts")).unwrap(),
        "before\n"
    );
}

#[tokio::test]
async fn write_paths_are_checked_against_traversal_and_absolute_locations() {
    let (_dir, engine, root) = start().await;
    let outside = root.parent().unwrap().join("outside-created.txt");
    for path in ["../outside-created.txt", outside.to_str().unwrap()] {
        assert!(
            matches!(
                engine
                    .write_file(write(path, "created\n", None, true))
                    .await,
                Err(EngineError::FilePathNotRelative(_))
            ),
            "write path should be rejected: {path:?}"
        );
    }
    assert!(!outside.exists());
}

#[tokio::test]
async fn new_files_need_an_existing_parent_directory_inside_the_project() {
    let (_dir, engine, root) = start().await;
    let result = engine
        .write_file(write("missing/new.txt", "new\n", None, true))
        .await;
    assert!(result.is_err());
    assert!(!root.join("missing/new.txt").exists());
}
