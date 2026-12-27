mod support;

use engine_workspace::{
    HISTORY_RETENTION_MS, MAX_HISTORY_BYTES_PER_TAB, MAX_PROJECTS, MAX_RECORD_BYTES,
    MAX_WORKSPACE_TABS, PROJECT_RETENTION_MS, SnapshotError, SnapshotId, SnapshotStore, TabId,
};
use std::fs;
use std::path::Path;
use support::{NOW, snapshot};
use tempfile::tempdir;

#[test]
fn round_trip_preserves_every_field_and_writes_private_atomic_files() {
    let directory = tempdir().unwrap();
    let store = SnapshotStore::with_clock(directory.path(), || NOW);
    let snapshot = snapshot(directory.path(), NOW);
    let id = store.save(&snapshot).unwrap();
    assert_eq!(store.load(&id).unwrap(), snapshot);

    let metadata = store.list_metadata().unwrap();
    assert_eq!(metadata.len(), 1);
    assert_eq!(metadata[0].id, id);
    assert_eq!(metadata[0].tab_count, 3);
    assert!(metadata[0].has_history);
    assert_eq!(metadata[0].project_root, directory.path());

    let path = directory
        .path()
        .join("workspace-snapshots")
        .join(format!("{}.json", id.as_str()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let before = fs::metadata(&path).unwrap().modified().unwrap();
    assert_eq!(store.save(&snapshot).unwrap(), id);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
}

#[test]
fn rejects_corrupt_newer_invalid_and_oversized_records() {
    let directory = tempdir().unwrap();
    let store = SnapshotStore::with_clock(directory.path(), || NOW);
    let initial = snapshot(directory.path(), NOW);
    let id = store.save(&initial).unwrap();
    let path = directory
        .path()
        .join("workspace-snapshots")
        .join(format!("{}.json", id.as_str()));

    let mut newer = initial.clone();
    newer.schema = 2;
    fs::write(&path, serde_json::to_vec(&newer).unwrap()).unwrap();
    assert!(matches!(
        store.load(&id),
        Err(SnapshotError::UnknownSchema(2))
    ));
    fs::write(&path, b"not json").unwrap();
    assert!(store.load(&id).is_err());

    let mut invalid = snapshot(directory.path(), NOW);
    invalid.tabs[0].path = "../escape".to_owned();
    assert!(matches!(
        store.save(&invalid),
        Err(SnapshotError::Validation(_))
    ));
    invalid = snapshot(directory.path(), NOW);
    invalid.tabs[1].id = invalid.tabs[0].id.clone();
    assert!(matches!(
        store.save(&invalid),
        Err(SnapshotError::Validation(_))
    ));
    invalid = snapshot(directory.path(), NOW);
    invalid.active_resource_id = Some(TabId("missing".to_owned()));
    assert!(matches!(
        store.save(&invalid),
        Err(SnapshotError::Validation(_))
    ));
    invalid = snapshot(directory.path(), NOW);
    invalid.terminal_tabs[0].cwd = Path::new("relative").to_path_buf();
    assert!(matches!(
        store.save(&invalid),
        Err(SnapshotError::Validation(_))
    ));

    invalid = snapshot(directory.path(), NOW);
    invalid.terminal_tabs[0].history.as_mut().unwrap().data =
        "x".repeat(MAX_HISTORY_BYTES_PER_TAB + 1);
    assert!(matches!(
        store.save(&invalid),
        Err(SnapshotError::TooLarge(_))
    ));
    invalid = snapshot(directory.path(), NOW);
    invalid.tabs = (0..MAX_WORKSPACE_TABS)
        .map(|index| engine_workspace::WorkspaceTab {
            id: TabId(format!("tab-{index}")),
            kind: engine_workspace::TabKind::Text,
            path: format!("src/{index}.ts"),
        })
        .collect();
    assert!(matches!(
        store.save(&invalid),
        Err(SnapshotError::TooLarge(_))
    ));

    invalid = snapshot(directory.path(), NOW);
    invalid.expanded_folders = vec!["x".repeat(MAX_RECORD_BYTES + 1)];
    assert!(matches!(
        store.save(&invalid),
        Err(SnapshotError::TooLarge(_))
    ));
}

#[test]
fn temporary_files_never_replace_the_committed_snapshot() {
    let directory = tempdir().unwrap();
    let store = SnapshotStore::with_clock(directory.path(), || NOW);
    let snapshot = snapshot(directory.path(), NOW);
    let id = store.save(&snapshot).unwrap();
    let path = directory
        .path()
        .join("workspace-snapshots")
        .join(format!("{}.json", id.as_str()));
    let committed = fs::read(&path).unwrap();
    let temporary = path.with_file_name(".crash.tmp");
    fs::write(&temporary, b"partial new snapshot").unwrap();
    assert_eq!(store.load(&id).unwrap(), snapshot);
    assert_eq!(fs::read(&path).unwrap(), committed);
    fs::remove_file(temporary).unwrap();
}

#[test]
fn prunes_project_age_count_and_history_without_visiting_projects() {
    let directory = tempdir().unwrap();
    let store = SnapshotStore::with_clock(directory.path(), || NOW);
    for index in 0..=MAX_PROJECTS {
        let root = directory.path().join(format!("project-{index}"));
        let snapshot = snapshot(&root, NOW - index as i64 * 1000);
        store.save(&snapshot).unwrap();
    }
    assert_eq!(store.list_metadata().unwrap().len(), MAX_PROJECTS);
    assert!(
        !store
            .list_metadata()
            .unwrap()
            .iter()
            .any(|summary| summary.project_root.ends_with("project-25"))
    );

    let old_directory = tempdir().unwrap();
    let old_root = old_directory.path().join("old-project");
    let old = snapshot(&old_root, NOW - PROJECT_RETENTION_MS - 1);
    let old_store = SnapshotStore::with_clock(old_directory.path(), || NOW);
    let old_id = old_store.save(&old).unwrap();
    let report = old_store.prune(NOW).unwrap();
    assert!(report.removed_projects >= 1);
    assert!(matches!(
        old_store.load(&old_id),
        Err(SnapshotError::NotFound(_))
    ));
    assert!(!old_store.forget(&old_id).unwrap());

    let mut expiring = snapshot(directory.path(), NOW);
    expiring.terminal_tabs[0]
        .history
        .as_mut()
        .unwrap()
        .saved_at_ms = NOW - HISTORY_RETENTION_MS - 1;
    let expiring_id = store.save(&expiring).unwrap();
    let report = store.prune(NOW).unwrap();
    assert!(report.removed_history >= 1);
    assert!(
        store.load(&expiring_id).unwrap().terminal_tabs[0]
            .history
            .is_none()
    );

    assert!(store.purge_all().unwrap() >= 1);
    assert!(store.list_metadata().unwrap().is_empty());
}

#[test]
fn metadata_is_bounded_and_ids_cannot_escape_the_store() {
    let directory = tempdir().unwrap();
    let store = SnapshotStore::with_clock(directory.path(), || NOW);
    let mut snapshot = snapshot(directory.path(), NOW);
    snapshot.expanded_folders = vec!["x".repeat(1024 * 1024)];
    assert!(matches!(
        store.save(&snapshot),
        Err(SnapshotError::TooLarge(_))
    ));
    assert!(matches!(
        store.load(&SnapshotId("../escape".to_owned())),
        Err(SnapshotError::Validation(_))
    ));
    assert!(matches!(
        store.forget(&SnapshotId("missing".to_owned())),
        Ok(false)
    ));
}
