use engine_store::{SkillPreferenceRecord, SkillScope, Store};
use tempfile::tempdir;

fn key(hex: char, length: usize) -> String {
    format!("sk_{}", hex.to_string().repeat(length))
}

fn preference(
    key: &str,
    relative_path: &str,
    enabled: bool,
    pinned_at_ms: Option<i64>,
    updated_at_ms: i64,
) -> SkillPreferenceRecord {
    SkillPreferenceRecord {
        key: key.to_owned(),
        scope: SkillScope::UserNative,
        project_root: None,
        root_id: None,
        relative_path: relative_path.to_owned(),
        name: "Skill".to_owned(),
        enabled,
        manifest_digest: Some("a".repeat(64)),
        manifest: "{}".to_owned(),
        pinned_at_ms,
        reviewed_at_ms: Some(101),
        created_at_ms: 100,
        updated_at_ms,
    }
}

fn open_store() -> (tempfile::TempDir, Store) {
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    (dir, store)
}

#[test]
fn apply_skill_preferences_validates_and_rolls_back_batches() {
    let (_dir, store) = open_store();
    let key_a = key('a', 16);
    let key_b = key('b', 16);
    let key_c = key('c', 16);
    let row_a = preference(&key_a, "a", true, Some(100), 100);
    let row_b = preference(&key_b, "b", true, Some(100), 100);
    store
        .apply_skill_preferences(&[row_a.clone(), row_b.clone()], &[], 500)
        .unwrap();
    let rows = store.skill_preferences().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|row| row.key == key_a && row.enabled));
    assert!(rows.iter().any(|row| row.key == key_b && row.enabled));

    // An invalid preference rejects the whole batch before any write.
    let mut invalid = preference(&key_c, "c", true, None, 100);
    invalid.manifest_digest = None;
    let key_a24 = key('a', 24);
    assert!(
        store
            .apply_skill_preferences(&[invalid], &[(key_a.clone(), key_a24.clone())], 501)
            .is_err()
    );
    let rows = store.skill_preferences().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|row| row.key == key_a));
    assert!(!rows.iter().any(|row| row.key == key_a24));
    assert!(!rows.iter().any(|row| row.key == key_c));

    // Duplicate keys within a batch are rejected and leave existing rows alone.
    let mut duplicate = preference(&key_a, "different", false, None, 102);
    duplicate.updated_at_ms = 102;
    assert!(
        store
            .apply_skill_preferences(&[row_a.clone(), duplicate], &[], 502)
            .is_err()
    );
    let rows = store.skill_preferences().unwrap();
    assert!(
        rows.iter()
            .all(|row| row.updated_at_ms == 100 && row.relative_path != "different")
    );

    // A key-update conflict rolls back both the key movement and the upsert.
    let new_row = preference(&key_c, "c", false, None, 103);
    assert!(
        store
            .apply_skill_preferences(&[new_row], &[(key_a.clone(), key_b.clone())], 503)
            .is_err()
    );
    let rows = store.skill_preferences().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .any(|row| row.key == key_a && row.updated_at_ms == 100)
    );
    assert!(
        rows.iter()
            .any(|row| row.key == key_b && row.updated_at_ms == 100)
    );
    assert!(!rows.iter().any(|row| row.key == key_c));

    // Missing old keys and empty keys are full transaction errors.
    assert!(
        store
            .reassign_skill_preference_keys(&[(key('z', 16), key('z', 24))], 504)
            .is_err()
    );
    assert!(
        store
            .reassign_skill_preference_keys(&[(String::new(), key('y', 24))], 504)
            .is_err()
    );
    let rows = store.skill_preferences().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.updated_at_ms == 100));

    // A successful batch applies key movement and a new preference together.
    let new_row = preference(&key_c, "c", false, None, 105);
    store
        .apply_skill_preferences(&[new_row], &[(key_a.clone(), key_a24.clone())], 505)
        .unwrap();
    let rows = store.skill_preferences().unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().any(|row| row.key == key_a24 && row.enabled));
    assert!(rows.iter().any(|row| row.key == key_c && !row.enabled));
    assert!(!rows.iter().any(|row| row.key == key_a));
}

#[test]
fn reassign_skill_preference_keys_preserves_pins_across_real_key_lengths() {
    let (_dir, store) = open_store();
    let mut current = key('a', 16);
    let row = SkillPreferenceRecord {
        manifest: "{\"files\":[]}".to_owned(),
        pinned_at_ms: Some(1234),
        reviewed_at_ms: Some(2345),
        created_at_ms: 1000,
        updated_at_ms: 1000,
        ..preference(&current, "pinned", true, Some(1234), 1000)
    };
    store.set_skill_preference(&row).unwrap();
    for next_length in [24usize, 32, 48, 64] {
        let next = key('a', next_length);
        assert_eq!(
            store
                .reassign_skill_preference_keys(&[(current.clone(), next.clone())], 6000)
                .unwrap(),
            1
        );
        let rows = store.skill_preferences().unwrap();
        assert_eq!(rows.len(), 1);
        let saved = &rows[0];
        assert_eq!(saved.key, next);
        assert!(saved.enabled);
        assert_eq!(saved.manifest_digest, Some("a".repeat(64)));
        assert_eq!(saved.manifest, "{\"files\":[]}");
        assert_eq!(saved.pinned_at_ms, Some(1234));
        assert_eq!(saved.reviewed_at_ms, Some(2345));
        assert_eq!(saved.created_at_ms, 1000);
        assert_eq!(saved.updated_at_ms, 6000);
        assert!(!rows.iter().any(|row| row.key == current));
        current = next;
    }
    assert_eq!(current.len(), 3 + 64);
}

#[test]
fn reassign_skill_preference_keys_rolls_back_on_conflict_and_missing_rows() {
    let (_dir, store) = open_store();
    let key_a = key('a', 16);
    let key_b = key('b', 24);
    let target = key('c', 32);
    store
        .set_skill_preference(&preference(&key_a, "a", true, Some(111), 111))
        .unwrap();
    store
        .set_skill_preference(&preference(&key_b, "b", false, None, 222))
        .unwrap();

    assert!(
        store
            .reassign_skill_preference_keys(
                &[
                    (key_a.clone(), target.clone()),
                    (key_b.clone(), target.clone())
                ],
                7000,
            )
            .is_err()
    );
    let rows = store.skill_preferences().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|row| row.key == key_a
        && row.enabled
        && row.pinned_at_ms == Some(111)
        && row.updated_at_ms == 111));
    assert!(rows.iter().any(|row| row.key == key_b
        && !row.enabled
        && row.pinned_at_ms.is_none()
        && row.updated_at_ms == 222));
    assert!(!rows.iter().any(|row| row.key == target));

    assert!(
        store
            .reassign_skill_preference_keys(
                &[(key_a.clone(), key('d', 24)), (key('z', 16), key('e', 24))],
                7001,
            )
            .is_err()
    );
    let rows = store.skill_preferences().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .any(|row| row.key == key_a && row.updated_at_ms == 111)
    );
    assert!(
        rows.iter()
            .any(|row| row.key == key_b && row.updated_at_ms == 222)
    );
}

#[test]
fn skill_preferences_for_project_and_delete_are_scoped_and_immediate() {
    let (_dir, store) = open_store();
    let key_project = key('a', 16);
    let key_user = key('b', 16);
    let key_other = key('c', 16);
    let project_a = SkillPreferenceRecord {
        scope: SkillScope::ProjectNative,
        project_root: Some("/tmp/project-a".to_owned()),
        ..preference(&key_project, "project-a", true, Some(100), 100)
    };
    let project_b = SkillPreferenceRecord {
        scope: SkillScope::ProjectNative,
        project_root: Some("/tmp/project-b".to_owned()),
        ..preference(&key_other, "project-b", true, Some(100), 100)
    };
    let user = preference(&key_user, "user", true, Some(100), 100);
    store.set_skill_preference(&project_a).unwrap();
    store.set_skill_preference(&project_b).unwrap();
    store.set_skill_preference(&user).unwrap();

    let for_a = store
        .skill_preferences_for_project("/tmp/project-a")
        .unwrap();
    let keys_a: std::collections::BTreeSet<&str> =
        for_a.iter().map(|row| row.key.as_str()).collect();
    assert!(keys_a.contains(key_user.as_str()));
    assert!(keys_a.contains(key_project.as_str()));
    assert!(!keys_a.contains(key_other.as_str()));

    assert!(store.delete_skill_preference(&key_project).unwrap());
    assert!(!store.delete_skill_preference(&key_project).unwrap());
    let remaining: std::collections::BTreeSet<String> = store
        .skill_preferences()
        .unwrap()
        .into_iter()
        .map(|row| row.key)
        .collect();
    assert!(!remaining.contains(&key_project));
    assert!(remaining.contains(&key_other));
    assert!(remaining.contains(&key_user));
}
