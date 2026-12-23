use engine_skills::{
    ManifestFile, SKILL_KEY_BASE_HEX_DIGITS, SKILL_KEY_PREFIX, SKILL_KEY_PREFIX_HEX_LENGTHS,
    SkillKeyInput, SkillManifest, canonical_base_digest, is_skill_key, sha256_hex, skill_key,
    skill_key_matches_identity, skill_keys, skill_keys_with_reserved,
};

#[test]
fn sha256_hex_matches_known_vectors() {
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

#[test]
fn manifest_sorts_files_and_binds_tree_and_base() {
    let files = vec![
        ManifestFile {
            path: "references/b.md".to_owned(),
            size: 2,
            sha256: sha256_hex(b"hi"),
        },
        ManifestFile {
            path: "SKILL.md".to_owned(),
            size: 1,
            sha256: sha256_hex(b"x"),
        },
    ];
    let manifest = SkillManifest::new("/project/.agents/skills/demo", files.clone());
    assert_eq!(
        manifest
            .files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>(),
        vec!["SKILL.md", "references/b.md"]
    );
    assert_eq!(manifest.file_count, 2);
    assert_eq!(manifest.total_bytes, 3);
    assert_eq!(manifest.tree_digest.len(), 64);
    assert_eq!(manifest.canonical_base_digest.len(), 64);
    assert_eq!(manifest.manifest_digest.len(), 64);
    assert_eq!(manifest.canonical_base, "/project/.agents/skills/demo");
    assert_eq!(
        manifest.canonical_base_digest,
        canonical_base_digest("/project/.agents/skills/demo")
    );
    assert_ne!(manifest.tree_digest, manifest.manifest_digest);
    assert_ne!(manifest.canonical_base_digest, manifest.manifest_digest);

    let reversed = SkillManifest::new(
        "/project/.agents/skills/demo",
        files.into_iter().rev().collect(),
    );
    assert_eq!(reversed, manifest);

    let json = serde_json::to_string(&manifest).expect("serialize");
    let round_trip: SkillManifest = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(round_trip, manifest);

    let mut changed_contents = manifest.clone();
    changed_contents.files[0].sha256 = sha256_hex(b"y");
    let changed = SkillManifest::new(manifest.canonical_base.clone(), changed_contents.files);
    assert_ne!(changed.tree_digest, manifest.tree_digest);
    assert_ne!(changed.manifest_digest, manifest.manifest_digest);
    assert_eq!(
        changed.canonical_base_digest,
        manifest.canonical_base_digest
    );

    let moved = SkillManifest::new("/project/.agents/skills/moved", manifest.files.clone());
    assert_eq!(moved.tree_digest, manifest.tree_digest);
    assert_ne!(moved.canonical_base_digest, manifest.canonical_base_digest);
    assert_ne!(moved.manifest_digest, manifest.manifest_digest);
}

#[test]
fn base_digest_is_domain_separated_and_stable() {
    let first = canonical_base_digest("/project/demo");
    let second = canonical_base_digest("/project/demo");
    let other = canonical_base_digest("/project/other");
    assert_eq!(first, second);
    assert_ne!(first, other);
    assert_eq!(first.len(), 64);
}

#[test]
fn skill_keys_include_scope_project_root_and_relative_path() {
    let base = SkillKeyInput::new("user-native", None, "/root/.agents/skills", "demo");
    let key = skill_key(&base);
    assert!(key.starts_with(SKILL_KEY_PREFIX));
    assert_eq!(
        key.len(),
        SKILL_KEY_PREFIX.len() + SKILL_KEY_BASE_HEX_DIGITS
    );
    assert!(is_skill_key(&key));
    assert_eq!(skill_key(&base), key);

    let different_scope =
        SkillKeyInput::new("project-agents", None, "/root/.agents/skills", "demo");
    let different_project = SkillKeyInput::new(
        "user-native",
        Some("/project"),
        "/root/.agents/skills",
        "demo",
    );
    let different_root = SkillKeyInput::new("user-native", None, "/other/.agents/skills", "demo");
    let different_path = SkillKeyInput::new("user-native", None, "/root/.agents/skills", "demo-2");
    for variant in [
        different_scope,
        different_project,
        different_root,
        different_path,
    ] {
        assert_ne!(skill_key(&variant), key);
    }

    let duplicates = skill_keys(&[base.clone(), base.clone()]);
    assert_eq!(duplicates, vec![key.clone(), key.clone()]);

    let other = SkillKeyInput::new("user-native", None, "/root/.agents/skills", "other");
    let forward = skill_keys(&[base.clone(), other.clone()]);
    let backward = skill_keys(&[other, base]);
    assert_eq!(forward, vec![backward[1].clone(), backward[0].clone()]);
}

#[test]
fn skill_keys_use_16_hex_baseline_and_stable_identity_hashes() {
    let first = SkillKeyInput::new("user-native", None, "/root/.agents/skills", "skill-88761");
    let second = SkillKeyInput::new("user-native", None, "/root/.agents/skills", "skill-106029");
    assert_eq!(skill_key(&first), "sk_9ddd47c25352d2e8");
    assert_eq!(skill_key(&second), "sk_9ddd47c2259b7993");

    let keys = skill_keys(&[first.clone(), second.clone()]);
    assert_eq!(keys, vec!["sk_9ddd47c25352d2e8", "sk_9ddd47c2259b7993"]);
    assert!(keys.iter().all(|key| is_skill_key(key)));
    assert_ne!(keys[0], keys[1]);
    assert_eq!(keys[0].len(), SKILL_KEY_PREFIX.len() + 16);

    let reversed = skill_keys(&[second, first]);
    assert_eq!(reversed, vec!["sk_9ddd47c2259b7993", "sk_9ddd47c25352d2e8"]);
}

#[test]
fn skill_keys_with_reserved_extends_colliding_global_keys() {
    let identity = SkillKeyInput::new(
        "project-agents",
        Some("/project-a"),
        "/project-a/.agents/skills",
        "demo",
    );
    let base = skill_key(&identity);
    assert_eq!(base.len(), SKILL_KEY_PREFIX.len() + 16);

    let extended =
        skill_keys_with_reserved(std::slice::from_ref(&identity), std::slice::from_ref(&base));
    assert_eq!(extended.len(), 1);
    assert_ne!(extended[0], base);
    assert_eq!(extended[0].len(), SKILL_KEY_PREFIX.len() + 24);
    assert!(is_skill_key(&extended[0]));

    let chained = skill_keys_with_reserved(
        std::slice::from_ref(&identity),
        &[base.clone(), extended[0].clone()],
    );
    assert_eq!(chained[0].len(), SKILL_KEY_PREFIX.len() + 32);
    assert_ne!(chained[0], extended[0]);

    let duplicated =
        skill_keys_with_reserved(&[identity.clone(), identity], std::slice::from_ref(&base));
    assert_eq!(duplicated[0], duplicated[1]);
    assert_eq!(duplicated[0], extended[0]);

    assert_eq!(
        skill_keys_with_reserved(
            &[SkillKeyInput::new(
                "user-native",
                None,
                "/root/.agents/skills",
                "demo"
            )],
            &[]
        ),
        skill_keys(&[SkillKeyInput::new(
            "user-native",
            None,
            "/root/.agents/skills",
            "demo"
        )])
    );
}

#[test]
fn skill_keys_with_reserved_global_row_collision_extends_only_that_identity() {
    let project = SkillKeyInput::new(
        "project-agents",
        Some("/project-a"),
        "/project-a/.agents/skills",
        "demo",
    );
    let user = SkillKeyInput::new("user-native", None, "/root/.agents/skills", "demo");
    let project_base = skill_key(&project);
    let user_base = skill_key(&user);
    assert_ne!(project_base, user_base);
    // Simulate an existing global preference row from another scope owning
    // `user_base`; only the colliding identity extends.
    let assigned =
        skill_keys_with_reserved(&[project.clone(), user], std::slice::from_ref(&user_base));
    assert_eq!(assigned[0], project_base);
    assert_ne!(assigned[1], user_base);
    assert_eq!(assigned[1].len(), SKILL_KEY_PREFIX.len() + 24);
}

#[test]
fn skill_keys_with_reserved_leaves_unrelated_scopes_unchanged() {
    let scoped = SkillKeyInput::new(
        "project-agents",
        Some("/project-a"),
        "/project-a/.agents/skills",
        "demo",
    );
    let user = SkillKeyInput::new("user-native", None, "/root/.agents/skills", "demo");
    let scoped_base = skill_key(&scoped);
    let user_base = skill_key(&user);
    assert_ne!(scoped_base, user_base);
    assert_eq!(
        skill_keys_with_reserved(std::slice::from_ref(&user), &[scoped_base]),
        vec![user_base]
    );
}

#[test]
fn skill_key_matches_identity_checks_only_the_hash_prefix() {
    let identity = SkillKeyInput::new(
        "project-agents",
        Some("/project-a"),
        "/project-a/.agents/skills",
        "demo",
    );
    let base = skill_key(&identity);
    let extended =
        skill_keys_with_reserved(std::slice::from_ref(&identity), std::slice::from_ref(&base));
    assert!(skill_key_matches_identity(&identity, &base));
    assert!(skill_key_matches_identity(&identity, &extended[0]));

    let other = SkillKeyInput::new(
        "project-agents",
        Some("/project-b"),
        "/project-b/.agents/skills",
        "demo",
    );
    assert!(!skill_key_matches_identity(&other, &base));
    assert!(!skill_key_matches_identity(&identity, "not-a-key"));
    assert!(!skill_key_matches_identity(
        &identity,
        &format!("{}{}", SKILL_KEY_PREFIX, "a".repeat(8))
    ));
}

#[test]
fn skill_key_shape_validation() {
    for length in SKILL_KEY_PREFIX_HEX_LENGTHS {
        let key = format!("{}{}", SKILL_KEY_PREFIX, "a".repeat(*length));
        assert!(is_skill_key(&key));
    }
    for invalid in [
        "sk_",
        "sk_1234567",
        "sk_12345678",
        "sk_123456789",
        "sk_1234567890123456789012345678901234567890",
        "sk_ABCDEF12",
        "sk_1234567g",
        "xx_12345678",
        "",
    ] {
        assert!(!is_skill_key(invalid), "{invalid}");
    }
}
