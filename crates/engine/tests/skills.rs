use engine::{
    Engine, PathSelectionPurpose, SkillDeleteRequest, SkillExportRequest, SkillExportStatus,
    SkillImportDestination, SkillImportPreview, SkillRootScope, SkillRootsUpdateRequest,
    SkillTrustCurrentEntry, SkillUpdateRequest, SkillsOverview, SkillsService,
};
use engine_skills::{MAX_TREE_BYTES, SkillKeyInput, skill_key, skill_keys_with_reserved};
use engine_store::{
    SkillPreferenceRecord, SkillRootRecord as StoreSkillRootRecord,
    SkillRootScope as StoreRootScope, SkillScope as StoreScope, Store,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tempfile::tempdir;

const NOW: i64 = 1_700_000_000_000;

fn actual_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn set_old_mtime(path: &Path) {
    let old = SystemTime::now() - Duration::from_secs(3_600);
    let file = fs::File::open(path).unwrap();
    file.set_times(fs::FileTimes::new().set_modified(old))
        .unwrap();
}

struct Harness {
    dir: tempfile::TempDir,
    data: PathBuf,
    home: PathBuf,
    store: Arc<Store>,
    service: SkillsService,
}

impl Harness {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        let data = dir.path().join("data");
        let home = dir.path().join("home");
        fs::create_dir_all(&data).unwrap();
        fs::create_dir_all(&home).unwrap();
        let store = Arc::new(Store::open(&data).unwrap());
        let service = SkillsService::new_with_home(
            Arc::clone(&store),
            data.clone(),
            None,
            Some(home.clone()),
        );
        Self {
            dir,
            data,
            home,
            store,
            service,
        }
    }

    fn new_bundled(bundled: PathBuf) -> Self {
        let dir = tempdir().unwrap();
        let data = dir.path().join("data");
        let home = dir.path().join("home");
        fs::create_dir_all(&data).unwrap();
        fs::create_dir_all(&home).unwrap();
        let store = Arc::new(Store::open(&data).unwrap());
        let service = SkillsService::new_with_home(
            Arc::clone(&store),
            data.clone(),
            Some(bundled),
            Some(home.clone()),
        );
        Self {
            dir,
            data,
            home,
            store,
            service,
        }
    }

    fn project(&self, name: &str) -> PathBuf {
        let project = self.dir.path().join(name);
        fs::create_dir_all(&project).unwrap();
        project.canonicalize().unwrap()
    }

    fn user_skills(&self) -> PathBuf {
        let root = self.data.join("skills");
        fs::create_dir_all(&root).unwrap();
        root
    }
}

fn skill_md(name: &str, description: &str, body: &str) -> String {
    format!("---\nname: {name}\ndescription: {description}\n---\n{body}")
}

fn write_skill(root: &Path, name: &str, description: &str, body: &str) -> PathBuf {
    let directory = root.join(name);
    fs::create_dir_all(&directory).unwrap();
    fs::write(
        directory.join("SKILL.md"),
        skill_md(name, description, body),
    )
    .unwrap();
    directory
}

fn candidate_by_scope(
    overview: &SkillsOverview,
    scope: engine::SkillScope,
) -> &engine::SkillCandidate {
    overview
        .candidates
        .iter()
        .find(|candidate| candidate.scope == scope)
        .unwrap_or_else(|| panic!("candidate for scope {scope:?} not found"))
}

fn candidate<'a>(overview: &'a SkillsOverview, key: &str) -> &'a engine::SkillCandidate {
    overview
        .candidates
        .iter()
        .find(|candidate| candidate.key == key)
        .unwrap_or_else(|| {
            panic!(
                "candidate {key} not found in {:?}",
                overview
                    .candidates
                    .iter()
                    .map(|c| (&c.key, &c.name))
                    .collect::<Vec<_>>()
            )
        })
}

fn project_str(project: &Path) -> String {
    project.to_string_lossy().into_owned()
}

fn enable_skill(h: &Harness, project: Option<&str>, key: &str) -> SkillsOverview {
    let digest = h
        .service
        .preview(project, key, NOW)
        .unwrap()
        .manifest_digest;
    h.service
        .set_enabled(project, key, true, Some(&digest), NOW)
        .unwrap()
}

fn select_source(h: &Harness, source: &Path) -> String {
    h.service
        .path_selection()
        .issue_at(PathSelectionPurpose::SkillImport, source, NOW)
        .unwrap()
        .token
}

fn preview_import(
    h: &Harness,
    project: Option<&str>,
    source: &Path,
    destination: SkillImportDestination,
) -> SkillImportPreview {
    let token = h
        .service
        .path_selection()
        .issue_at(PathSelectionPurpose::SkillImport, source, NOW)
        .unwrap()
        .token;
    h.service
        .import_preview(project, &token, destination, NOW)
        .unwrap()
}

#[test]
fn overview_synthesizes_defaults_and_ignores_unadded_client_roots() {
    let h = Harness::new();
    let project = h.project("project");
    let native = project.join(".engine/skills");
    write_skill(&native, "project-skill", "Project skill", "Project body.");
    write_skill(
        &project.join(".claude/skills"),
        "hidden",
        "Hidden root",
        "Hidden body.",
    );
    write_skill(
        &project.join(".dsh/skills"),
        "hidden-project-dsh",
        "Hidden project dsh",
        "Hidden body.",
    );
    for (directory, name) in [
        (".dsh", "hidden-user-dsh"),
        (".codex", "hidden-user-codex"),
        (".hermes", "hidden-user-hermes"),
    ] {
        write_skill(
            &h.home.join(directory).join("skills"),
            name,
            "Hidden client skill",
            "Hidden body.",
        );
    }
    write_skill(
        &native.join("nested/deeper"),
        "deeper",
        "Nested",
        "Nested body.",
    );
    let project_text = project_str(&project);
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();

    assert!(overview.master);
    assert_eq!(
        overview.project_root.as_deref(),
        Some(project_text.as_str())
    );
    assert!(
        overview
            .candidates
            .iter()
            .any(|c| c.name == "project-skill")
    );
    assert!(!overview.candidates.iter().any(|c| c.name == "hidden"));
    for name in [
        "hidden-project-dsh",
        "hidden-user-dsh",
        "hidden-user-codex",
        "hidden-user-hermes",
    ] {
        assert!(
            !overview
                .candidates
                .iter()
                .any(|candidate| candidate.name == name),
            "unadded client root skill was scanned: {name}"
        );
    }
    assert!(!overview.candidates.iter().any(|c| c.name == "deeper"));
    let project_root = overview
        .roots
        .iter()
        .find(|root| root.id == "default-project-native")
        .unwrap();
    assert_eq!(project_root.path, ".engine/skills");
    assert!(project_root.available);
    assert!(project_root.read_only);
    assert_eq!(project_root.skill_count, 1);
    assert_eq!(project_root.trusted_skill_count, 0);
    assert!(
        overview
            .roots
            .iter()
            .any(|root| root.id == "default-user-native")
    );
    assert!(
        overview
            .warnings
            .iter()
            .any(|warning| warning.contains("not a read barrier"))
    );
    assert_eq!(overview.limits.max_catalog_skills, 64);
    assert_eq!(overview.limits.max_envelope_characters, 20_000);
    for (scope, suffix) in [
        (SkillRootScope::Project, ".claude/skills"),
        (SkillRootScope::Project, ".dsh/skills"),
        (SkillRootScope::User, ".dsh/skills"),
        (SkillRootScope::User, ".codex/skills"),
        (SkillRootScope::User, ".hermes/skills"),
    ] {
        let suggestion = overview
            .root_suggestions
            .iter()
            .find(|suggestion| suggestion.scope == scope && suggestion.path.ends_with(suffix))
            .unwrap_or_else(|| panic!("missing suggestion {scope:?} {suffix}"));
        assert!(
            suggestion.available,
            "unavailable suggestion {scope:?} {suffix}"
        );
        assert!(!suggestion.added, "added suggestion {scope:?} {suffix}");
        assert!(!suggestion.id.contains("claude"));
        assert!(!suggestion.id.contains(".dsh"));
    }
}

#[test]
fn project_optional_root_is_bound_and_user_optional_root_applies_globally() {
    let h = Harness::new();
    let project_a = h.project("a");
    let project_b = h.project("b");
    let root = project_a.join("custom/skills");
    write_skill(&root, "bound-skill", "Bound skill", "Body.");
    let token = h
        .service
        .path_selection()
        .issue_scoped_at(
            PathSelectionPurpose::SkillRoot,
            &root,
            SkillRootScope::Project,
            NOW,
        )
        .unwrap()
        .token;
    let after_add = h
        .service
        .roots_update(
            Some(&project_str(&project_a)),
            SkillRootsUpdateRequest::Add {
                scope: SkillRootScope::Project,
                selection_token: Some(token.clone()),
                suggestion_id: None,
            },
            NOW,
        )
        .unwrap();
    let added_root = after_add
        .roots
        .iter()
        .find(|root| root.path == "custom/skills")
        .expect("optional project root");
    assert!(added_root.optional);
    assert!(added_root.read_only);
    assert_eq!(
        added_root.project_root.as_deref(),
        Some(project_str(&project_a).as_str())
    );
    assert!(
        after_add
            .candidates
            .iter()
            .any(|c| c.name == "bound-skill" && c.scope == engine::SkillScope::ProjectOptional)
    );
    // The same token cannot be consumed twice.
    assert!(
        h.service
            .roots_update(
                Some(&project_str(&project_a)),
                SkillRootsUpdateRequest::Add {
                    scope: SkillRootScope::Project,
                    selection_token: Some(token),
                    suggestion_id: None,
                },
                NOW,
            )
            .is_err()
    );

    // The project-bound root is not visible in another project.
    let other = h
        .service
        .overview(Some(&project_str(&project_b)), NOW)
        .unwrap();
    assert!(!other.candidates.iter().any(|c| c.name == "bound-skill"));
    assert!(!other.roots.iter().any(|root| root.path == "custom/skills"));

    // A user-global optional root applies to every project.
    let user_root = h.home.join(".claude/skills");
    write_skill(&user_root, "global-skill", "Global skill", "Body.");
    let token = h
        .service
        .path_selection()
        .issue_scoped_at(
            PathSelectionPurpose::SkillRoot,
            &user_root,
            SkillRootScope::User,
            NOW,
        )
        .unwrap()
        .token;
    let after_user_add = h
        .service
        .roots_update(
            Some(&project_str(&project_a)),
            SkillRootsUpdateRequest::Add {
                scope: SkillRootScope::User,
                selection_token: Some(token),
                suggestion_id: None,
            },
            NOW,
        )
        .unwrap();
    assert!(
        after_user_add
            .candidates
            .iter()
            .any(|c| c.name == "global-skill" && c.scope == engine::SkillScope::UserOptional)
    );
    let b = h
        .service
        .overview(Some(&project_str(&project_b)), NOW)
        .unwrap();
    assert!(
        b.candidates
            .iter()
            .any(|c| c.name == "global-skill" && c.scope == engine::SkillScope::UserOptional)
    );
}

#[test]
fn precedence_shadowing_and_disabled_higher_candidate_falls_through() {
    let h = Harness::new();
    let project = h.project("project");
    let project_text = project_str(&project);
    write_skill(
        &project.join(".engine/skills"),
        "shared",
        "Project shared",
        "Project body.",
    );
    write_skill(&h.user_skills(), "shared", "User shared", "User body.");
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    let project_key = overview
        .candidates
        .iter()
        .find(|c| c.scope == engine::SkillScope::ProjectNative)
        .unwrap()
        .key
        .clone();
    let user_key = overview
        .candidates
        .iter()
        .find(|c| c.scope == engine::SkillScope::UserNative)
        .unwrap()
        .key
        .clone();
    enable_skill(&h, Some(&project_text), &project_key);
    let overview = enable_skill(&h, Some(&project_text), &user_key);
    let project_candidate = candidate(&overview, &project_key);
    let user_candidate = candidate(&overview, &user_key);
    assert!(project_candidate.winner);
    assert_eq!(
        project_candidate.status,
        engine::SkillCandidateStatus::Active
    );
    assert!(user_candidate.shadowed);
    assert_eq!(
        user_candidate.shadowed_by_key.as_deref(),
        Some(project_key.as_str())
    );
    assert_eq!(
        user_candidate.status,
        engine::SkillCandidateStatus::Shadowed
    );
    assert_eq!(overview.model_catalog.len(), 1);
    assert_eq!(overview.model_catalog[0].key, project_key);
    assert_eq!(overview.user_choices.len(), 1);

    let digest = h
        .service
        .preview(Some(&project_text), &project_key, NOW)
        .unwrap()
        .manifest_digest;
    let overview = h
        .service
        .set_enabled(Some(&project_text), &project_key, false, Some(&digest), NOW)
        .unwrap();
    let user_candidate = candidate(&overview, &user_key);
    assert!(user_candidate.winner);
    assert_eq!(user_candidate.status, engine::SkillCandidateStatus::Active);
    assert_eq!(overview.model_catalog.len(), 1);
    assert_eq!(overview.model_catalog[0].key, user_key);
}

#[test]
fn digest_bound_enable_and_source_change_require_review() {
    let h = Harness::new();
    let project = h.project("project");
    let project_text = project_str(&project);
    let directory = write_skill(
        &project.join(".engine/skills"),
        "alpha",
        "Alpha skill",
        "Alpha body.",
    );
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    let key = overview.candidates[0].key.clone();
    assert!(
        h.service
            .set_enabled(Some(&project_text), &key, true, Some("not-a-digest"), NOW)
            .is_err()
    );
    let digest = h
        .service
        .preview(Some(&project_text), &key, NOW)
        .unwrap()
        .manifest_digest;
    h.service
        .set_enabled(Some(&project_text), &key, true, Some(&digest), NOW)
        .unwrap();
    fs::write(
        directory.join("SKILL.md"),
        skill_md("alpha", "Alpha skill", "Changed body."),
    )
    .unwrap();
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    let changed = candidate(&overview, &key);
    assert!(changed.needs_review);
    assert!(!changed.enabled);
    assert!(!changed.trusted);
    assert_eq!(changed.status, engine::SkillCandidateStatus::NeedsReview);
    assert!(overview.model_catalog.is_empty());
    let raw = h.store.skill_preferences().unwrap();
    assert_eq!(raw.len(), 1);
    assert!(raw[0].enabled);
    assert!(raw[0].pinned_at_ms.is_some());

    // Trusting the exact current digest re-pins and restores the enabled state.
    let new_digest = h
        .service
        .preview(Some(&project_text), &key, NOW)
        .unwrap()
        .manifest_digest;
    let overview = h
        .service
        .trust_current(
            Some(&project_text),
            &[SkillTrustCurrentEntry {
                key: key.clone(),
                manifest_digest: new_digest,
            }],
            NOW,
        )
        .unwrap();
    let trusted = candidate(&overview, &key);
    assert!(trusted.enabled);
    assert!(trusted.trusted);
    assert_eq!(trusted.status, engine::SkillCandidateStatus::Active);
}

#[test]
fn roots_update_remove_revokes_pins_and_readd_starts_disabled() {
    let h = Harness::new();
    let project = h.project("project");
    let project_text = project_str(&project);
    let optional = project.join(".claude/skills");
    write_skill(&optional, "optional-skill", "Optional skill", "Body.");
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    let suggestion = overview
        .root_suggestions
        .iter()
        .find(|suggestion| suggestion.path == ".claude/skills")
        .unwrap()
        .id
        .clone();
    let overview = h
        .service
        .roots_update(
            Some(&project_text),
            SkillRootsUpdateRequest::Add {
                scope: SkillRootScope::Project,
                selection_token: None,
                suggestion_id: Some(suggestion.clone()),
            },
            NOW,
        )
        .unwrap();
    let root = overview
        .roots
        .iter()
        .find(|root| root.path == ".claude/skills")
        .unwrap();
    let root_id = root.id.clone();
    let key = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "optional-skill")
        .unwrap()
        .key
        .clone();
    let overview = enable_skill(&h, Some(&project_text), &key);
    assert!(candidate(&overview, &key).enabled);
    assert_eq!(h.store.skill_preferences().unwrap().len(), 1);
    let overview = h
        .service
        .roots_update(
            Some(&project_text),
            SkillRootsUpdateRequest::Remove { root_id },
            NOW,
        )
        .unwrap();
    assert!(
        !overview
            .candidates
            .iter()
            .any(|candidate| candidate.key == key)
    );
    assert!(h.store.skill_preferences().unwrap().is_empty());
    let suggestion_id = overview
        .root_suggestions
        .iter()
        .find(|suggestion| suggestion.path == ".claude/skills")
        .unwrap()
        .id
        .clone();
    let overview = h
        .service
        .roots_update(
            Some(&project_text),
            SkillRootsUpdateRequest::Add {
                scope: SkillRootScope::Project,
                selection_token: None,
                suggestion_id: Some(suggestion_id),
            },
            NOW,
        )
        .unwrap();
    let candidate_after = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "optional-skill")
        .unwrap();
    assert!(!candidate_after.enabled);
    assert!(!candidate_after.trusted);
    assert_eq!(
        candidate_after.status,
        engine::SkillCandidateStatus::Disabled
    );
}

#[test]
fn picker_tokens_are_exact_one_use_purpose_bound_and_expire() {
    let h = Harness::new();
    let dir_a = h.dir.path().join("picker-a");
    let dir_b = h.dir.path().join("picker-b");
    fs::create_dir_all(&dir_a).unwrap();
    fs::create_dir_all(&dir_b).unwrap();
    let selection = h.service.path_selection();
    let token = selection
        .issue_at(PathSelectionPurpose::SkillImport, &dir_a, NOW)
        .unwrap();
    assert!(matches!(
        selection.consume_at(&token.token, PathSelectionPurpose::SkillExport, NOW),
        Err(engine::SelectionError::WrongPurpose)
    ));
    let consumed = selection
        .consume_at(&token.token, PathSelectionPurpose::SkillImport, NOW)
        .unwrap();
    assert_eq!(consumed.path, dir_a.canonicalize().unwrap());
    assert!(matches!(
        selection.consume_at(&token.token, PathSelectionPurpose::SkillImport, NOW),
        Err(engine::SelectionError::NotFound)
    ));
    let expiring = selection
        .issue_at(PathSelectionPurpose::SkillExport, &dir_b, NOW)
        .unwrap();
    assert!(matches!(
        selection.consume_at(
            &expiring.token,
            PathSelectionPurpose::SkillExport,
            NOW + engine::SKILL_TOKEN_TTL_MS
        ),
        Err(engine::SelectionError::Expired)
    ));
    let scoped = selection
        .issue_scoped_at(
            PathSelectionPurpose::SkillRoot,
            &dir_a,
            SkillRootScope::Project,
            NOW,
        )
        .unwrap();
    assert!(matches!(
        selection.consume_scoped(
            &scoped.token,
            PathSelectionPurpose::SkillRoot,
            SkillRootScope::User,
            NOW
        ),
        Err(engine::SelectionError::WrongScope)
    ));
    assert!(
        selection
            .consume_scoped(
                &scoped.token,
                PathSelectionPurpose::SkillRoot,
                SkillRootScope::Project,
                NOW
            )
            .is_ok()
    );

    // A symlink retarget changes the exact canonical folder and is refused.
    let retarget = h.dir.path().join("retarget");
    fs::create_dir_all(&retarget).unwrap();
    let token = selection
        .issue_at(PathSelectionPurpose::SkillImport, &retarget, NOW)
        .unwrap();
    fs::remove_dir_all(&retarget).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&dir_a, &retarget).unwrap();
    #[cfg(unix)]
    assert!(
        selection
            .consume_at(&token.token, PathSelectionPurpose::SkillImport, NOW)
            .is_err()
    );
}

#[test]
fn key_allocation_reserves_global_keys_and_extends_the_chain() {
    let h = Harness::new();
    h.user_skills();
    write_skill(&h.user_skills(), "alpha", "Alpha", "Body.");
    let app_root = h.data.canonicalize().unwrap();
    let root = app_root.join("skills");
    let alpha_identity = SkillKeyInput::new("user_native", None, root.to_str().unwrap(), "alpha");
    let base = skill_key(&alpha_identity);
    let reserved = SkillPreferenceRecord {
        key: base.clone(),
        scope: StoreScope::Bundled,
        project_root: None,
        root_id: None,
        relative_path: "reserved".to_owned(),
        name: "Reserved".to_owned(),
        enabled: false,
        manifest_digest: None,
        manifest: "{}".to_owned(),
        pinned_at_ms: None,
        reviewed_at_ms: None,
        created_at_ms: NOW,
        updated_at_ms: NOW,
    };
    h.store.set_skill_preference(&reserved).unwrap();
    let overview = h.service.overview(None, NOW).unwrap();
    let alpha = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "alpha")
        .unwrap();
    assert_ne!(
        alpha.key, base,
        "a reserved global key must extend the candidate key"
    );
    assert!(alpha.key.starts_with(&base));
    assert_eq!(alpha.key.len(), base.len() + 8);

    // 16 -> 24 -> 32 -> 48 -> 64 extension chain over reserved global keys.
    write_skill(&h.user_skills(), "chain", "Chain", "Body.");
    let chain_root = app_root.join("skills");
    let chain_identity =
        SkillKeyInput::new("user_native", None, chain_root.to_str().unwrap(), "chain");
    let mut current = skill_key(&chain_identity);
    let expected_lengths = [16usize, 24, 32, 48, 64];
    for (index, expected_length) in expected_lengths.iter().enumerate() {
        let overview = h.service.overview(None, NOW).unwrap();
        let chain = overview
            .candidates
            .iter()
            .find(|candidate| candidate.name == "chain")
            .unwrap();
        assert_eq!(chain.key.len(), 3 + *expected_length);
        current = chain.key.clone();
        if index + 1 < expected_lengths.len() {
            let reserve = SkillPreferenceRecord {
                key: current.clone(),
                scope: StoreScope::Bundled,
                project_root: None,
                root_id: None,
                relative_path: format!("reserve-{index}"),
                name: format!("Reserve {index}"),
                enabled: false,
                manifest_digest: None,
                manifest: "{}".to_owned(),
                pinned_at_ms: None,
                reviewed_at_ms: None,
                created_at_ms: NOW,
                updated_at_ms: NOW,
            };
            h.store.set_skill_preference(&reserve).unwrap();
        }
    }
    assert_eq!(current.len(), 3 + 64);
}

#[test]
fn master_switch_is_exposure_only_and_saving_does_not_force_disable() {
    let h = Harness::new();
    let project = h.project("project");
    let project_text = project_str(&project);
    write_skill(&h.user_skills(), "exposed", "Exposed", "Body.");
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    let key = overview.candidates[0].key.clone();
    let overview = enable_skill(&h, Some(&project_text), &key);
    assert!(overview.master);
    assert_eq!(overview.model_catalog.len(), 1);
    let overview = h
        .service
        .set_master(false, Some(&project_text), NOW)
        .unwrap();
    assert!(!overview.master);
    assert!(overview.model_catalog.is_empty());
    assert!(overview.user_choices.is_empty());
    let pinned = candidate(&overview, &key);
    assert!(pinned.enabled);
    assert!(pinned.trusted);
    assert!(pinned.pinned);
    assert_eq!(pinned.status, engine::SkillCandidateStatus::Unexposed);
    let rows = h.store.skill_preferences().unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].enabled);
    assert!(rows[0].pinned_at_ms.is_some());

    // Manager create/enable and update remain available while exposure is off.
    let create = h
        .service
        .create(
            Some(&project_text),
            &skill_md("created", "Created while off", "Body."),
            true,
            NOW,
        )
        .unwrap();
    let created = create
        .candidates
        .iter()
        .find(|candidate| candidate.name == "created")
        .unwrap();
    assert!(created.enabled);
    assert!(created.pinned);
    assert!(create.model_catalog.is_empty());
    let updated = h
        .service
        .update(
            Some(&project_text),
            &SkillUpdateRequest {
                key: created.key.clone(),
                content: skill_md("created", "Updated while off", "Changed body."),
                expected_manifest_digest: created.manifest_digest.clone().unwrap(),
                enable: true,
            },
            NOW,
        )
        .unwrap();
    let created_after = updated
        .candidates
        .iter()
        .find(|candidate| candidate.name == "created")
        .unwrap();
    assert!(created_after.enabled);
    let overview = h
        .service
        .set_master(true, Some(&project_text), NOW)
        .unwrap();
    assert!(overview.master);
    assert!(overview.model_catalog.iter().any(|entry| entry.key == key));
    assert!(
        overview
            .model_catalog
            .iter()
            .any(|entry| entry.key == created_after.key)
    );
}

#[test]
fn create_update_delete_only_touch_user_managed_app_data() {
    let h = Harness::new();
    let project = h.project("project");
    let project_text = project_str(&project);
    let project_skill = write_skill(
        &project.join(".engine/skills"),
        "project-skill",
        "Project",
        "Body.",
    );
    let project_skill_before = fs::read(project_skill.join("SKILL.md")).unwrap();
    assert!(
        h.service
            .create(
                Some(&project_text),
                &skill_md("bad", "Bad", "Body."),
                false,
                NOW,
            )
            .is_ok()
    );
    assert!(h.user_skills().join("bad/SKILL.md").is_file());
    assert!(
        h.service
            .create(
                Some(&project_text),
                "---\nname: Upper\n---\nbody\n",
                false,
                NOW,
            )
            .is_err()
    );
    assert!(!h.user_skills().join("Upper").exists());
    let secret_content = format!(
        "---\nname: secretive\ndescription: Secrets\n---\n{}",
        "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789"
    );
    let error = h
        .service
        .create(Some(&project_text), &secret_content, false, NOW)
        .unwrap_err();
    assert!(!format!("{error}").contains("sk-proj-abcdefghijklmnopqrstuvwxyz0123456789"));
    assert!(!h.user_skills().join("secretive").exists());

    // Update preserves resources and refuses stale or invalid content.
    let good = h
        .service
        .create(
            Some(&project_text),
            &skill_md("editable", "Editable", "Original body."),
            false,
            NOW,
        )
        .unwrap();
    let editable = good
        .candidates
        .iter()
        .find(|candidate| candidate.name == "editable")
        .unwrap();
    let editable_key = editable.key.clone();
    let editable_digest = editable.manifest_digest.clone().unwrap();
    let resource = h.user_skills().join("editable/references/note.txt");
    fs::create_dir_all(resource.parent().unwrap()).unwrap();
    fs::write(&resource, b"keep me").unwrap();
    let refreshed = h.service.overview(Some(&project_text), NOW).unwrap();
    let editable = refreshed
        .candidates
        .iter()
        .find(|candidate| candidate.key == editable_key)
        .unwrap();
    let digest_with_resource = editable.manifest_digest.clone().unwrap();
    assert!(
        h.service
            .update(
                Some(&project_text),
                &SkillUpdateRequest {
                    key: editable_key.clone(),
                    content: skill_md("editable", "Editable", "Stale."),
                    expected_manifest_digest: editable_digest,
                    enable: false,
                },
                NOW,
            )
            .is_err()
    );
    let old_bytes = fs::read(h.user_skills().join("editable/SKILL.md")).unwrap();
    assert!(
        h.service
            .update(
                Some(&project_text),
                &SkillUpdateRequest {
                    key: editable_key.clone(),
                    content: format!(
                        "---\nname: editable\ndescription: Editable\n---\n{}",
                        "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789"
                    ),
                    expected_manifest_digest: digest_with_resource.clone(),
                    enable: false,
                },
                NOW,
            )
            .is_err()
    );
    assert_eq!(
        fs::read(h.user_skills().join("editable/SKILL.md")).unwrap(),
        old_bytes
    );
    let updated = h
        .service
        .update(
            Some(&project_text),
            &SkillUpdateRequest {
                key: editable_key.clone(),
                content: skill_md("editable", "Editable", "New body."),
                expected_manifest_digest: digest_with_resource,
                enable: true,
            },
            NOW,
        )
        .unwrap();
    assert_eq!(fs::read_to_string(&resource).unwrap(), "keep me");
    let editable_after = updated
        .candidates
        .iter()
        .find(|candidate| candidate.key == editable_key)
        .unwrap();
    assert!(editable_after.enabled);
    assert!(editable_after.description == "Editable");

    // Project skills are read-only in the manager.
    let project_candidate = updated
        .candidates
        .iter()
        .find(|candidate| candidate.name == "project-skill")
        .unwrap();
    let project_key = project_candidate.key.clone();
    let project_digest = project_candidate.manifest_digest.clone().unwrap();
    assert!(
        h.service
            .update(
                Some(&project_text),
                &SkillUpdateRequest {
                    key: project_key.clone(),
                    content: skill_md("project-skill", "Project", "Changed."),
                    expected_manifest_digest: project_digest.clone(),
                    enable: false,
                },
                NOW,
            )
            .is_err()
    );
    assert!(
        h.service
            .delete(
                Some(&project_text),
                &SkillDeleteRequest {
                    key: project_key,
                    expected_manifest_digest: Some(project_digest),
                },
                NOW,
            )
            .is_err()
    );
    assert_eq!(
        fs::read(project_skill.join("SKILL.md")).unwrap(),
        project_skill_before
    );

    // A hard-failed user-managed skill remains deletable.
    let broken = h.user_skills().join("broken");
    fs::create_dir_all(&broken).unwrap();
    fs::write(
        broken.join("SKILL.md"),
        "---\nname: broken\ndescription: Broken\n---\n",
    )
    .unwrap();
    fs::write(broken.join("SKILL.md"), "---\nname: broken\n").unwrap();
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    let broken = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "broken")
        .unwrap();
    assert!(broken.hard_failure);
    let overview = h
        .service
        .delete(
            Some(&project_text),
            &SkillDeleteRequest {
                key: broken.key.clone(),
                expected_manifest_digest: broken.manifest_digest.clone(),
            },
            NOW,
        )
        .unwrap();
    assert!(!h.user_skills().join("broken").exists());
    assert!(
        !overview
            .candidates
            .iter()
            .any(|candidate| candidate.name == "broken")
    );

    // Delete the valid user skill.
    h.service
        .delete(
            Some(&project_text),
            &SkillDeleteRequest {
                key: editable_key,
                expected_manifest_digest: Some(
                    updated
                        .candidates
                        .iter()
                        .find(|candidate| candidate.name == "editable")
                        .unwrap()
                        .manifest_digest
                        .clone()
                        .unwrap(),
                ),
            },
            NOW,
        )
        .unwrap();
    assert!(!h.user_skills().join("editable").exists());
}

fn export_preflight(
    h: &Harness,
    project: Option<&str>,
    key: &str,
    destination: &Path,
) -> (engine::SkillExportResult, String) {
    fs::create_dir_all(destination).unwrap();
    let token = h
        .service
        .path_selection()
        .issue_at(PathSelectionPurpose::SkillExport, destination, NOW)
        .unwrap();
    let result = h
        .service
        .export(
            project,
            &SkillExportRequest {
                key: key.to_owned(),
                destination_token: Some(token.token.clone()),
                review_token: None,
                acknowledge: false,
            },
            NOW,
        )
        .unwrap();
    (result, token.token)
}

fn confirm_export(
    h: &Harness,
    project: Option<&str>,
    key: &str,
    review_token: &str,
) -> engine::SkillExportResult {
    h.service
        .export(
            project,
            &SkillExportRequest {
                key: key.to_owned(),
                destination_token: None,
                review_token: Some(review_token.to_owned()),
                acknowledge: true,
            },
            NOW,
        )
        .unwrap()
}

#[test]
fn import_preview_imports_exact_bytes_and_imports_start_disabled() {
    let h = Harness::new();
    let project = h.project("project");
    let project_text = project_str(&project);
    let source = h.dir.path().join("source");
    let imported_dir = write_skill(&source, "imported", "Imported skill", "Import body.");
    fs::create_dir_all(imported_dir.join("assets")).unwrap();
    fs::write(imported_dir.join("assets/blob.bin"), [0u8, 1, 2, 255]).unwrap();
    let source_token = select_source(&h, &source);
    let preview = h
        .service
        .import_preview(
            Some(&project_text),
            &source_token,
            SkillImportDestination::User,
            NOW,
        )
        .unwrap();
    assert!(preview.can_import);
    assert_eq!(preview.candidates.len(), 1);
    assert_eq!(preview.candidates[0].name, "imported");
    assert_eq!(preview.binary_count, 1);
    assert!(
        preview
            .findings
            .iter()
            .all(|finding| finding.kind != engine::SkillFindingKind::Secret)
    );
    let expected_digest = preview.manifest_digest.clone();
    let review_token = preview.review_token.clone();
    let counts = h.service.staging_counts();
    assert_eq!(counts.staged_previews, 1);
    assert_eq!(counts.staged_tokens, 1);
    // The source selection token is one-use.
    assert!(
        h.service
            .import_preview(
                Some(&project_text),
                &source_token,
                SkillImportDestination::User,
                NOW
            )
            .is_err()
    );
    let overview = h
        .service
        .import(
            Some(&project_text),
            &review_token,
            &expected_digest,
            SkillImportDestination::User,
            NOW,
        )
        .unwrap();
    let installed = h.user_skills().join("imported");
    assert_eq!(
        fs::read(installed.join("assets/blob.bin")).unwrap(),
        vec![0u8, 1, 2, 255]
    );
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "imported")
        .unwrap();
    assert_eq!(candidate.scope, engine::SkillScope::UserNative);
    assert!(!candidate.enabled);
    assert!(!candidate.trusted);
    assert_eq!(candidate.status, engine::SkillCandidateStatus::Disabled);
    assert_eq!(h.store.skill_preferences().unwrap().len(), 0);
    let counts = h.service.staging_counts();
    assert_eq!(counts.staged_previews, 0);
    assert_eq!(counts.staged_tokens, 0);
}

#[test]
fn import_destination_change_tamper_failure_and_expiry_discard_the_preview() {
    let h = Harness::new();
    let project = h.project("project");
    let project_text = project_str(&project);
    let source = h.dir.path().join("source");
    write_skill(&source, "candidate", "Candidate", "Body.");

    let preview = preview_import(
        &h,
        Some(&project_text),
        &source,
        SkillImportDestination::User,
    );
    let review_token = preview.review_token.clone();
    let digest = preview.manifest_digest.clone();
    assert!(
        h.service
            .import(
                Some(&project_text),
                &review_token,
                &digest,
                SkillImportDestination::Project,
                NOW,
            )
            .is_err()
    );
    assert!(
        h.service
            .import(
                Some(&project_text),
                &review_token,
                &digest,
                SkillImportDestination::User,
                NOW,
            )
            .is_err()
    );
    assert!(
        !h.data
            .join("import-staging")
            .join("skills")
            .join(&review_token)
            .exists()
    );

    let preview = preview_import(
        &h,
        Some(&project_text),
        &source,
        SkillImportDestination::User,
    );
    let review_token = preview.review_token.clone();
    let digest = preview.manifest_digest.clone();
    let staged_skill = h
        .data
        .join("import-staging")
        .join("skills")
        .join(&review_token)
        .join("tree/0/SKILL.md");
    assert!(staged_skill.is_file());
    fs::write(
        &staged_skill,
        skill_md("candidate", "Candidate", "Tampered."),
    )
    .unwrap();
    assert!(
        h.service
            .import(
                Some(&project_text),
                &review_token,
                &digest,
                SkillImportDestination::User,
                NOW,
            )
            .is_err()
    );
    assert!(
        !h.data
            .join("import-staging")
            .join("skills")
            .join(&review_token)
            .exists()
    );
    assert!(
        h.service
            .import(
                Some(&project_text),
                &review_token,
                &digest,
                SkillImportDestination::User,
                NOW,
            )
            .is_err()
    );

    let preview = preview_import(
        &h,
        Some(&project_text),
        &source,
        SkillImportDestination::User,
    );
    let digest = preview.manifest_digest.clone();
    h.service
        .sweep(NOW + engine::SKILL_TOKEN_TTL_MS + 1)
        .unwrap();
    assert!(
        h.service
            .import(
                Some(&project_text),
                &preview.review_token,
                &digest,
                SkillImportDestination::User,
                NOW + engine::SKILL_TOKEN_TTL_MS + 1,
            )
            .is_err()
    );
    assert!(
        !h.data
            .join("import-staging")
            .join("skills")
            .join(&preview.review_token)
            .exists()
    );
}

#[test]
fn import_refuses_occupied_destination_and_accepts_nested_layouts() {
    let h = Harness::new();
    let source = h.dir.path().join("source");
    write_skill(&source, "occupied", "Occupied", "Body.");
    write_skill(&h.user_skills(), "occupied", "Existing", "Existing body.");
    let preview = preview_import(&h, None, &source, SkillImportDestination::User);
    assert!(!preview.can_import);
    assert!(preview.occupied_destination);
    assert!(!preview.conflicts.is_empty());
    assert!(
        h.service
            .import(
                None,
                &preview.review_token,
                &preview.manifest_digest,
                SkillImportDestination::User,
                NOW,
            )
            .is_err()
    );
    assert_eq!(
        fs::read_to_string(h.user_skills().join("occupied/SKILL.md")).unwrap(),
        skill_md("occupied", "Existing", "Existing body.")
    );

    let nested_source = h.dir.path().join("nested-source");
    let nested = nested_source.join("skills/group/nested-skill");
    fs::create_dir_all(&nested).unwrap();
    fs::write(
        nested.join("SKILL.md"),
        skill_md("nested-skill", "Nested skill", "Nested body."),
    )
    .unwrap();
    let preview = preview_import(&h, None, &nested_source, SkillImportDestination::User);
    assert_eq!(preview.candidates.len(), 1);
    assert_eq!(
        preview.candidates[0].relative_path,
        "skills/group/nested-skill"
    );
    assert!(
        preview
            .nested_layouts
            .iter()
            .any(|layout| layout == "skills/group/nested-skill")
    );
    assert!(preview.can_import);
    let overview = h
        .service
        .import(
            None,
            &preview.review_token,
            &preview.manifest_digest,
            SkillImportDestination::User,
            NOW,
        )
        .unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "nested-skill")
        .unwrap();
    assert_eq!(candidate.scope, engine::SkillScope::UserNative);
    assert!(h.user_skills().join("nested-skill/SKILL.md").is_file());
}

#[test]
fn import_project_agents_is_import_only_and_does_not_write_client_dirs() {
    let h = Harness::new();
    let project = h.project("project");
    let project_text = project_str(&project);
    let client_root = project.join(".claude/skills");
    let source_skill = write_skill(&client_root, "project-import", "Project import", "Body.");
    let source_before = fs::read(source_skill.join("SKILL.md")).unwrap();
    let preview = preview_import(
        &h,
        Some(&project_text),
        &client_root,
        SkillImportDestination::Project,
    );
    assert!(preview.can_import);
    let overview = h
        .service
        .import(
            Some(&project_text),
            &preview.review_token,
            &preview.manifest_digest,
            SkillImportDestination::Project,
            NOW,
        )
        .unwrap();
    assert_eq!(
        fs::read(source_skill.join("SKILL.md")).unwrap(),
        source_before
    );
    assert!(!project.join(".engine").exists());
    let imported = project.join(".agents/skills/project-import/SKILL.md");
    assert!(imported.is_file());
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "project-import")
        .unwrap();
    assert_eq!(candidate.scope, engine::SkillScope::ProjectCrossClient);
    assert!(candidate.read_only);
    assert!(!candidate.editable);
    assert!(!candidate.deletable);
    assert!(!candidate.enabled);
    let digest = candidate.manifest_digest.clone().unwrap();
    assert!(
        h.service
            .update(
                Some(&project_text),
                &SkillUpdateRequest {
                    key: candidate.key.clone(),
                    content: skill_md("project-import", "Project import", "Changed."),
                    expected_manifest_digest: digest.clone(),
                    enable: true,
                },
                NOW,
            )
            .is_err()
    );
    assert!(
        h.service
            .delete(
                Some(&project_text),
                &SkillDeleteRequest {
                    key: candidate.key.clone(),
                    expected_manifest_digest: Some(digest),
                },
                NOW,
            )
            .is_err()
    );
    assert_eq!(
        fs::read(client_root.join("project-import/SKILL.md")).unwrap(),
        source_before
    );
}

#[test]
fn import_blocks_secret_findings_lowercase_and_does_not_execute_scripts() {
    let h = Harness::new();
    let source = h.dir.path().join("source");
    let secret_dir = write_skill(
        &source,
        "secret-skill",
        "Secret skill",
        "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789",
    );
    let secret = "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789";
    let preview = preview_import(&h, None, &source, SkillImportDestination::User);
    assert!(!preview.can_import);
    assert!(
        preview
            .blocking_reasons
            .iter()
            .any(|reason| reason.contains("secret"))
    );
    assert!(
        preview
            .findings
            .iter()
            .any(|finding| finding.kind == engine::SkillFindingKind::Secret)
    );
    assert!(!serde_json::to_string(&preview).unwrap().contains(secret));
    assert!(
        h.service
            .import(
                None,
                &preview.review_token,
                &preview.manifest_digest,
                SkillImportDestination::User,
                NOW
            )
            .is_err()
    );
    let _ = secret_dir;

    let lowercase_source = h.dir.path().join("lowercase-source");
    let lower = lowercase_source.join("lower-skill");
    fs::create_dir_all(&lower).unwrap();
    fs::write(
        lower.join("skill.md"),
        skill_md("lower-skill", "Lower", "Body."),
    )
    .unwrap();
    let preview = preview_import(&h, None, &lowercase_source, SkillImportDestination::User);
    assert!(!preview.can_import);
    assert!(
        preview
            .warnings
            .iter()
            .any(|warning| warning.contains("lowercase skill.md"))
    );

    let script_source = h.dir.path().join("script-source");
    let script_dir = write_skill(
        &script_source,
        "scripted",
        "Scripted",
        "Run scripts/no-script marker.",
    );
    let marker = h.dir.path().join("script-marker");
    fs::create_dir_all(script_dir.join("scripts")).unwrap();
    fs::write(
        script_dir.join("scripts/make-marker.sh"),
        format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    )
    .unwrap();
    let preview = preview_import(&h, None, &script_source, SkillImportDestination::User);
    assert!(preview.can_import);
    let overview = h
        .service
        .import(
            None,
            &preview.review_token,
            &preview.manifest_digest,
            SkillImportDestination::User,
            NOW,
        )
        .unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "scripted")
        .unwrap();
    let key = candidate.key.clone();
    let digest = candidate.manifest_digest.clone().unwrap();
    h.service
        .set_enabled(None, &key, true, Some(&digest), NOW)
        .unwrap();
    assert!(
        !marker.exists(),
        "import/enable must never execute skill scripts"
    );
    assert!(preview.candidates[0].resource_count == 1);
}

#[test]
fn export_review_token_acknowledgement_and_byte_preservation() {
    let h = Harness::new();
    let project = h.project("project");
    let project_text = project_str(&project);
    let directory = write_skill(&h.user_skills(), "export-me", "Export me", "Body.");
    fs::create_dir_all(directory.join("assets")).unwrap();
    fs::write(directory.join("assets/keep.bin"), [0u8, 1, 2, 255]).unwrap();
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "export-me")
        .unwrap();
    let key = candidate.key.clone();
    let destination = h.dir.path().join("export-destination");
    let (review, destination_token) = export_preflight(&h, Some(&project_text), &key, &destination);
    assert_eq!(review.status, SkillExportStatus::Review);
    assert!(review.requires_acknowledgement);
    assert!(review.review_token.is_some());
    assert!(!destination.join("export-me").exists());
    let counts = h.service.staging_counts();
    assert_eq!(counts.staged_previews, 0);
    assert_eq!(counts.staged_tokens, 1);
    // The destination token is one-use.
    assert!(
        h.service
            .export(
                Some(&project_text),
                &SkillExportRequest {
                    key: key.clone(),
                    destination_token: Some(destination_token),
                    review_token: None,
                    acknowledge: false,
                },
                NOW,
            )
            .is_err()
    );
    // An unacknowledged review can be returned again without copying.
    let still_review = h
        .service
        .export(
            Some(&project_text),
            &SkillExportRequest {
                key: key.clone(),
                destination_token: None,
                review_token: review.review_token.clone(),
                acknowledge: false,
            },
            NOW,
        )
        .unwrap();
    assert_eq!(still_review.status, SkillExportStatus::Review);
    assert_eq!(still_review.review_token, review.review_token);
    assert!(!destination.join("export-me").exists());
    let exported = confirm_export(
        &h,
        Some(&project_text),
        &key,
        review.review_token.as_deref().unwrap(),
    );
    assert_eq!(exported.status, SkillExportStatus::Exported);
    assert_eq!(exported.exported_files, 2);
    assert_eq!(
        fs::read(destination.join("export-me/assets/keep.bin")).unwrap(),
        vec![0u8, 1, 2, 255]
    );
    assert_eq!(
        fs::read_to_string(destination.join("export-me/SKILL.md")).unwrap(),
        skill_md("export-me", "Export me", "Body.")
    );
    // Review tokens are one-use.
    assert!(
        h.service
            .export(
                Some(&project_text),
                &SkillExportRequest {
                    key: key.clone(),
                    destination_token: None,
                    review_token: review.review_token.clone(),
                    acknowledge: true,
                },
                NOW,
            )
            .is_err()
    );
    // No overwrite: the destination now contains the skill folder.
    let another_destination = h.dir.path().join("another-destination");
    fs::create_dir_all(another_destination.join("export-me")).unwrap();
    let token = h
        .service
        .path_selection()
        .issue_at(PathSelectionPurpose::SkillExport, &another_destination, NOW)
        .unwrap();
    assert!(
        h.service
            .export(
                Some(&project_text),
                &SkillExportRequest {
                    key,
                    destination_token: Some(token.token),
                    review_token: None,
                    acknowledge: false,
                },
                NOW,
            )
            .is_err()
    );
}

#[test]
fn hard_failure_and_secret_exports_require_acknowledgement_and_bytes_are_unchanged() {
    let h = Harness::new();
    let secret = "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789";
    let directory = write_skill(&h.user_skills(), "secret-export", "Secret export", secret);
    let bytes_before = fs::read(directory.join("SKILL.md")).unwrap();
    let overview = h.service.overview(None, NOW).unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "secret-export")
        .unwrap();
    assert!(candidate.hard_failure);
    assert!(candidate.secret_findings);
    let key = candidate.key.clone();
    let destination = h.dir.path().join("secret-export-destination");
    let (review, _) = export_preflight(&h, None, &key, &destination);
    assert_eq!(review.status, SkillExportStatus::Review);
    assert!(review.requires_acknowledgement);
    assert!(
        review
            .findings
            .iter()
            .any(|finding| finding.kind == engine::SkillFindingKind::Secret)
    );
    assert!(!serde_json::to_string(&review).unwrap().contains(secret));
    assert!(!destination.join("secret-export").exists());
    let exported = confirm_export(&h, None, &key, review.review_token.as_deref().unwrap());
    assert_eq!(exported.status, SkillExportStatus::Exported);
    assert_eq!(
        fs::read(destination.join("secret-export/SKILL.md")).unwrap(),
        bytes_before
    );
    // Secret user-managed skills remain deletable.
    h.service
        .delete(
            None,
            &SkillDeleteRequest {
                key,
                expected_manifest_digest: candidate.manifest_digest.clone(),
            },
            NOW,
        )
        .unwrap();
    assert!(!h.user_skills().join("secret-export").exists());
}

#[test]
fn export_allows_read_only_bundled_and_shadowed_skills() {
    let bundled_root = tempfile::tempdir().unwrap();
    let bundled = bundled_root.path().to_path_buf();
    let h = Harness::new_bundled(bundled.clone());
    write_skill(&bundled, "bundled-skill", "Bundled", "Bundled body.");
    let project = h.project("project");
    let project_text = project_str(&project);
    write_skill(
        &project.join(".engine/skills"),
        "shared",
        "Project",
        "Project body.",
    );
    write_skill(&h.user_skills(), "shared", "User", "User body.");
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    let bundled_candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "bundled-skill")
        .unwrap();
    assert!(bundled_candidate.enabled);
    assert!(bundled_candidate.trusted);
    assert!(!bundled_candidate.pinned);
    assert_eq!(bundled_candidate.scope, engine::SkillScope::Bundled);
    let project_key = overview
        .candidates
        .iter()
        .find(|candidate| candidate.scope == engine::SkillScope::ProjectNative)
        .unwrap()
        .key
        .clone();
    let user_key = overview
        .candidates
        .iter()
        .find(|candidate| candidate.scope == engine::SkillScope::UserNative)
        .unwrap()
        .key
        .clone();
    enable_skill(&h, Some(&project_text), &project_key);
    let overview = enable_skill(&h, Some(&project_text), &user_key);
    let user_candidate = candidate(&overview, &user_key);
    assert!(user_candidate.shadowed);
    for (key, name) in [
        (project_key.as_str(), "shared"),
        (user_key.as_str(), "shared"),
        (bundled_candidate.key.as_str(), "bundled-skill"),
    ] {
        let destination = h.dir.path().join(format!("export-{key}"));
        let (review, _) = export_preflight(&h, Some(&project_text), key, &destination);
        let result = confirm_export(
            &h,
            Some(&project_text),
            key,
            review.review_token.as_deref().unwrap(),
        );
        assert_eq!(result.status, SkillExportStatus::Exported);
        assert!(destination.join(name).is_dir(), "exported {name} for {key}");
    }
}

#[test]
fn trust_current_is_exact_all_or_nothing_and_bundled_is_idempotent() {
    let bundled_root = tempfile::tempdir().unwrap();
    let bundled = bundled_root.path().to_path_buf();
    let h = Harness::new_bundled(bundled.clone());
    write_skill(&bundled, "bundled-trust", "Bundled trust", "Body.");
    write_skill(&h.user_skills(), "trust-one", "Trust one", "Body.");
    write_skill(&h.user_skills(), "trust-two", "Trust two", "Body.");
    let overview = h.service.overview(None, NOW).unwrap();
    let bundled_candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "bundled-trust")
        .unwrap();
    let one = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "trust-one")
        .unwrap();
    let two = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "trust-two")
        .unwrap();
    let entries = vec![
        SkillTrustCurrentEntry {
            key: one.key.clone(),
            manifest_digest: one.manifest_digest.clone().unwrap(),
        },
        SkillTrustCurrentEntry {
            key: two.key.clone(),
            manifest_digest: "0".repeat(64),
        },
    ];
    assert!(h.service.trust_current(None, &entries, NOW).is_err());
    assert!(h.store.skill_preferences().unwrap().is_empty());

    let entries = vec![
        SkillTrustCurrentEntry {
            key: bundled_candidate.key.clone(),
            manifest_digest: bundled_candidate.manifest_digest.clone().unwrap(),
        },
        SkillTrustCurrentEntry {
            key: one.key.clone(),
            manifest_digest: one.manifest_digest.clone().unwrap(),
        },
        SkillTrustCurrentEntry {
            key: two.key.clone(),
            manifest_digest: two.manifest_digest.clone().unwrap(),
        },
    ];
    let overview = h.service.trust_current(None, &entries, NOW).unwrap();
    let rows = h.store.skill_preferences().unwrap();
    assert_eq!(rows.len(), 2, "bundled content is not individually pinned");
    assert!(!rows.iter().any(|row| row.relative_path == "bundled-trust"));
    assert!(candidate(&overview, &one.key).trusted);
    assert!(!candidate(&overview, &one.key).enabled);
    assert!(candidate(&overview, &two.key).trusted);
    // Bundled validation is idempotent and never creates a pin row.
    let bundled = candidate(&overview, &bundled_candidate.key);
    assert!(bundled.trusted);
    assert!(!bundled.pinned);
    assert!(bundled.enabled);
    let overview = h
        .service
        .trust_current(
            None,
            &[SkillTrustCurrentEntry {
                key: bundled_candidate.key.clone(),
                manifest_digest: bundled_candidate.manifest_digest.clone().unwrap(),
            }],
            NOW,
        )
        .unwrap();
    assert!(candidate(&overview, &bundled_candidate.key).enabled);
    assert_eq!(h.store.skill_preferences().unwrap().len(), 2);

    // Trusting an enabled skill preserves its enabled state and does not
    // create or modify preference rows for entries that were not supplied.
    let overview = enable_skill(&h, None, &one.key);
    assert!(candidate(&overview, &one.key).enabled);
    let rows_before_subset = h.store.skill_preferences().unwrap();
    let two_before_subset = rows_before_subset
        .iter()
        .find(|row| row.relative_path == "trust-two")
        .unwrap()
        .clone();
    let overview = h
        .service
        .trust_current(
            None,
            &[SkillTrustCurrentEntry {
                key: one.key.clone(),
                manifest_digest: one.manifest_digest.clone().unwrap(),
            }],
            NOW,
        )
        .unwrap();
    assert!(candidate(&overview, &one.key).enabled);
    assert!(candidate(&overview, &one.key).pinned);
    let rows_after_subset = h.store.skill_preferences().unwrap();
    assert_eq!(rows_after_subset.len(), 2);
    let two_after_subset = rows_after_subset
        .iter()
        .find(|row| row.relative_path == "trust-two")
        .unwrap();
    assert_eq!(two_after_subset.key, two_before_subset.key);
    assert_eq!(two_after_subset.enabled, two_before_subset.enabled);
    assert_eq!(
        two_after_subset.pinned_at_ms,
        two_before_subset.pinned_at_ms
    );
    assert_eq!(
        two_after_subset.updated_at_ms,
        two_before_subset.updated_at_ms
    );

    // Duplicate keys and keys that are not current candidates are refused
    // without changing any row.
    let rows_before_errors = h.store.skill_preferences().unwrap();
    let one_entry = SkillTrustCurrentEntry {
        key: one.key.clone(),
        manifest_digest: one.manifest_digest.clone().unwrap(),
    };
    assert!(
        h.service
            .trust_current(None, &[one_entry.clone(), one_entry], NOW)
            .is_err()
    );
    assert!(
        h.service
            .trust_current(
                None,
                &[
                    SkillTrustCurrentEntry {
                        key: one.key.clone(),
                        manifest_digest: one.manifest_digest.clone().unwrap(),
                    },
                    SkillTrustCurrentEntry {
                        key: format!("sk_{}", "f".repeat(16)),
                        manifest_digest: "0".repeat(64),
                    },
                ],
                NOW,
            )
            .is_err()
    );
    let rows_after_errors = h.store.skill_preferences().unwrap();
    assert_eq!(rows_after_errors.len(), rows_before_errors.len());
    for row in &rows_before_errors {
        let saved = rows_after_errors
            .iter()
            .find(|candidate| candidate.key == row.key)
            .unwrap();
        assert_eq!(saved.enabled, row.enabled);
        assert_eq!(saved.pinned_at_ms, row.pinned_at_ms);
        assert_eq!(saved.updated_at_ms, row.updated_at_ms);
    }
}

#[test]
fn master_off_still_allows_manager_trust_and_pins() {
    let h = Harness::new();
    write_skill(&h.user_skills(), "pinned", "Pinned", "Body.");
    let overview = h.service.overview(None, NOW).unwrap();
    let key = overview.candidates[0].key.clone();
    let digest = overview.candidates[0].manifest_digest.clone().unwrap();
    let overview = enable_skill(&h, None, &key);
    assert!(candidate(&overview, &key).enabled);
    h.service.set_master(false, None, NOW).unwrap();
    let overview = h
        .service
        .trust_current(
            None,
            &[SkillTrustCurrentEntry {
                key: key.clone(),
                manifest_digest: digest.clone(),
            }],
            NOW,
        )
        .unwrap();
    assert!(!overview.master);
    assert!(overview.model_catalog.is_empty());
    let pinned = candidate(&overview, &key);
    assert!(pinned.enabled);
    assert!(pinned.trusted);
    assert!(pinned.pinned);
    let rows = h.store.skill_preferences().unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].enabled);
    assert!(rows[0].pinned_at_ms.is_some());

    // Direct set_enabled calls remain available while exposure is off.
    let overview = h
        .service
        .set_enabled(None, &key, false, Some(&digest), NOW)
        .unwrap();
    assert!(!overview.master);
    assert!(overview.model_catalog.is_empty());
    let disabled = candidate(&overview, &key);
    assert!(!disabled.enabled);
    assert!(disabled.pinned);
    let overview = h
        .service
        .set_enabled(None, &key, true, Some(&digest), NOW)
        .unwrap();
    assert!(!overview.master);
    assert!(overview.model_catalog.is_empty());
    let enabled = candidate(&overview, &key);
    assert!(enabled.enabled);
    assert!(enabled.trusted);
    assert!(enabled.pinned);
}

#[test]
fn body_and_tree_limits_leave_hard_failed_read_only_candidates() {
    let h = Harness::new();
    let root = h.user_skills();
    let too_long_body = "x".repeat(12_001);
    write_skill(&root, "long-body", "Long body", &too_long_body);
    let overview = h.service.overview(None, NOW).unwrap();
    let long = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "long-body")
        .unwrap();
    assert!(long.hard_failure);
    assert!(!long.loadable);
    assert!(long.delivery_limit_exceeded);
    assert!(long.body_digest.is_some());
    let preview = h.service.preview(None, &long.key, NOW).unwrap();
    assert!(!preview.enableable);
    assert!(preview.delivery_limit_exceeded);
    assert!(
        h.service
            .set_enabled(None, &long.key, true, Some(&preview.manifest_digest), NOW)
            .is_err()
    );

    let too_many = write_skill(&root, "too-many", "Too many", "Body.");
    for index in 0..1_001 {
        fs::write(too_many.join(format!("file-{index}.txt")), b"x").unwrap();
    }
    let overview = h.service.overview(None, NOW).unwrap();
    let many = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "too-many")
        .unwrap();
    assert!(many.hard_failure);
    assert!(!many.loadable);
    assert!(many.manifest_digest.is_none());
    assert!(
        many.findings
            .iter()
            .any(|finding| finding.code == "too_many_files")
    );
    assert!(h.service.preview(None, &many.key, NOW).is_err());
}

#[test]
fn assembled_envelope_over_limit_blocks_preview_and_enable() {
    let h = Harness::new();
    let name = "a".repeat(10_000);
    let body = "x".repeat(10_000);
    let directory = h.user_skills().join("long-envelope");
    fs::create_dir_all(&directory).unwrap();
    fs::write(
        directory.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: Long envelope\n---\n{body}"),
    )
    .unwrap();
    let overview = h.service.overview(None, NOW).unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.relative_path == "long-envelope")
        .unwrap();
    assert_eq!(candidate.name, name);
    assert!(candidate.loadable);
    assert!(candidate.delivery_limit_exceeded);
    assert!(candidate.manifest_digest.is_some());
    assert!(candidate.body_digest.is_some());
    let preview = h.service.preview(None, &candidate.key, NOW).unwrap();
    assert!(preview.loadable);
    assert!(!preview.enableable);
    assert!(preview.delivery_limit_exceeded);
    assert_eq!(preview.body_characters, 10_000);
    assert!(preview.envelope_characters.is_none());
    assert!(
        preview
            .findings
            .iter()
            .any(|finding| finding.code == "delivery_limit_exceeded")
    );
    let digest = preview.manifest_digest.clone();
    assert!(
        h.service
            .set_enabled(None, &candidate.key, true, Some(&digest), NOW)
            .is_err()
    );
    assert_eq!(h.store.skill_preferences().unwrap().len(), 0);
}

#[test]
fn tree_over_sixty_four_mib_is_a_hard_failure_without_a_manifest() {
    let h = Harness::new();
    let directory = write_skill(&h.user_skills(), "huge-tree", "Huge tree", "Body.");
    let huge = directory.join("references/huge.bin");
    fs::create_dir_all(huge.parent().unwrap()).unwrap();
    let file = fs::File::create(&huge).unwrap();
    file.set_len(MAX_TREE_BYTES + 1).unwrap();
    drop(file);
    let overview = h.service.overview(None, NOW).unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "huge-tree")
        .unwrap();
    assert!(candidate.hard_failure);
    assert!(!candidate.loadable);
    assert!(candidate.manifest_digest.is_none());
    assert!(
        candidate
            .findings
            .iter()
            .any(|finding| finding.code == "tree_too_large")
    );
    assert!(h.service.preview(None, &candidate.key, NOW).is_err());
    assert!(
        h.service
            .set_enabled(
                None,
                &candidate.key,
                true,
                Some("0".repeat(64).as_str()),
                NOW
            )
            .is_err()
    );
}

#[test]
fn unavailable_roots_keep_pins_and_returning_content_is_revalidated() {
    let h = Harness::new();
    let optional = h.home.join(".claude/skills");
    write_skill(&optional, "unavailable-skill", "Unavailable", "Body.");
    let optional_path = optional
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let token = h
        .service
        .path_selection()
        .issue_scoped_at(
            PathSelectionPurpose::SkillRoot,
            &optional,
            SkillRootScope::User,
            NOW,
        )
        .unwrap();
    let overview = h
        .service
        .roots_update(
            None,
            SkillRootsUpdateRequest::Add {
                scope: SkillRootScope::User,
                selection_token: Some(token.token),
                suggestion_id: None,
            },
            NOW,
        )
        .unwrap();
    let key = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "unavailable-skill")
        .unwrap()
        .key
        .clone();
    let overview = enable_skill(&h, None, &key);
    assert!(candidate(&overview, &key).enabled);
    let moved = h.home.join(".claude/skills-moved");
    fs::rename(&optional, &moved).unwrap();
    let overview = h.service.overview(None, NOW).unwrap();
    assert!(
        !overview
            .candidates
            .iter()
            .any(|candidate| candidate.key == key)
    );
    assert!(
        overview
            .roots
            .iter()
            .any(|root| root.path == optional_path && !root.available)
    );
    assert_eq!(h.store.skill_preferences().unwrap().len(), 1);
    fs::rename(&moved, &optional).unwrap();
    let overview = h.service.overview(None, NOW).unwrap();
    let returned = candidate(&overview, &key);
    assert!(returned.enabled);
    assert!(returned.trusted);
    fs::rename(&optional, &moved).unwrap();
    fs::write(
        moved.join("unavailable-skill/SKILL.md"),
        skill_md("unavailable-skill", "Unavailable", "Changed while away."),
    )
    .unwrap();
    fs::rename(&moved, &optional).unwrap();
    let overview = h.service.overview(None, NOW).unwrap();
    let changed = candidate(&overview, &key);
    assert!(changed.needs_review);
    assert!(!changed.enabled);
    assert_eq!(h.store.skill_preferences().unwrap().len(), 1);
}

#[test]
fn root_removal_on_skill_deletion_and_uppercase_directory_fallback() {
    let h = Harness::new();
    let directory = write_skill(&h.user_skills(), "removed-skill", "Removed", "Body.");
    let overview = h.service.overview(None, NOW).unwrap();
    let key = overview.candidates[0].key.clone();
    enable_skill(&h, None, &key);
    assert_eq!(h.store.skill_preferences().unwrap().len(), 1);
    fs::remove_dir_all(&directory).unwrap();
    let overview = h.service.overview(None, NOW).unwrap();
    assert!(
        !overview
            .candidates
            .iter()
            .any(|candidate| candidate.key == key)
    );
    assert!(h.store.skill_preferences().unwrap().is_empty());

    let upper = h.user_skills().join("UpperSkill");
    fs::create_dir_all(&upper).unwrap();
    fs::write(
        upper.join("SKILL.md"),
        skill_md("upperskill", "Upper directory", "Body."),
    )
    .unwrap();
    let overview = h.service.overview(None, NOW).unwrap();
    let upper_candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.relative_path == "UpperSkill")
        .unwrap();
    assert_eq!(upper_candidate.name, "upperskill");
    assert!(upper_candidate.loadable);
    assert!(!upper_candidate.spec_valid);
    assert!(
        upper_candidate
            .findings
            .iter()
            .any(|finding| finding.code == "name_directory_mismatch")
    );
}

#[test]
fn no_ancestor_or_nested_monorepo_scan() {
    let h = Harness::new();
    let monorepo = h.dir.path().join("monorepo");
    fs::create_dir_all(monorepo.join(".engine/skills/ancestor-skill")).unwrap();
    fs::write(
        monorepo.join(".engine/skills/ancestor-skill/SKILL.md"),
        skill_md("ancestor-skill", "Ancestor", "Body."),
    )
    .unwrap();
    let project = monorepo.join("packages/app");
    fs::create_dir_all(&project).unwrap();
    let project = project.canonicalize().unwrap();
    let project_text = project_str(&project);
    fs::create_dir_all(project.join(".engine/skills/container/deeper")).unwrap();
    fs::write(
        project.join(".engine/skills/container/deeper/SKILL.md"),
        skill_md("deeper", "Deeper", "Body."),
    )
    .unwrap();
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    assert!(
        !overview
            .candidates
            .iter()
            .any(|candidate| candidate.name == "ancestor-skill")
    );
    assert!(
        !overview
            .candidates
            .iter()
            .any(|candidate| candidate.name == "deeper")
    );
}

#[test]
fn scanner_failure_blocks_enable_export_and_import() {
    let h = Harness::new();
    let directory = write_skill(&h.user_skills(), "bulk", "Bulk", "Body.");
    let bulk = directory.join("references/bulk.txt");
    fs::create_dir_all(bulk.parent().unwrap()).unwrap();
    let mut text = String::new();
    for _ in 0..4_200 {
        text.push_str("sk-proj-abcdefghijklmnopqrstuvwxyz0123456789\n");
    }
    fs::write(&bulk, text).unwrap();
    let overview = h.service.overview(None, NOW).unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "bulk")
        .unwrap();
    assert!(candidate.hard_failure);
    assert!(!candidate.loadable);
    assert!(
        candidate
            .findings
            .iter()
            .any(|finding| finding.code == "scanner_failed")
    );
    let preview = h.service.preview(None, &candidate.key, NOW).unwrap();
    assert!(!preview.enableable);
    assert!(!preview.delivery_limit_exceeded);
    assert!(
        h.service
            .set_enabled(
                None,
                &candidate.key,
                true,
                Some(&preview.manifest_digest),
                NOW
            )
            .is_err()
    );
    let destination = h.dir.path().join("scanner-export");
    fs::create_dir_all(&destination).unwrap();
    let token = h
        .service
        .path_selection()
        .issue_at(PathSelectionPurpose::SkillExport, &destination, NOW)
        .unwrap();
    assert!(
        h.service
            .export(
                None,
                &SkillExportRequest {
                    key: candidate.key.clone(),
                    destination_token: Some(token.token),
                    review_token: None,
                    acknowledge: false,
                },
                NOW,
            )
            .is_err()
    );
    assert!(!destination.join("bulk").exists());

    let source = h.dir.path().join("scanner-source");
    let source_skill = write_skill(&source, "bulk", "Bulk", "Body.");
    let source_bulk = source_skill.join("references/bulk.txt");
    fs::create_dir_all(source_bulk.parent().unwrap()).unwrap();
    let mut text = String::new();
    for _ in 0..4_200 {
        text.push_str("sk-proj-abcdefghijklmnopqrstuvwxyz0123456789\n");
    }
    fs::write(&source_bulk, text).unwrap();
    let import_preview = preview_import(&h, None, &source, SkillImportDestination::User);
    assert!(!import_preview.can_import);
    assert!(
        import_preview
            .findings
            .iter()
            .any(|finding| finding.code == "scanner_failed")
    );
    assert!(
        h.service
            .import(
                None,
                &import_preview.review_token,
                &import_preview.manifest_digest,
                SkillImportDestination::User,
                NOW,
            )
            .is_err()
    );
}

#[test]
fn operation_log_is_bounded_and_value_free() {
    let h = Harness::new();
    let secret = "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789";
    write_skill(&h.user_skills(), "secret-log", "Secret log", secret);
    let overview = h.service.overview(None, NOW).unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "secret-log")
        .unwrap();
    let digest = candidate.manifest_digest.clone().unwrap();
    let error = h
        .service
        .set_enabled(None, &candidate.key, true, Some(&digest), NOW)
        .unwrap_err();
    assert!(!error.to_string().contains(secret));
    let overview = h.service.overview(None, NOW).unwrap();
    let json = serde_json::to_string(&overview).unwrap();
    assert!(!json.contains(secret));
    assert!(overview.operation_log.iter().any(|entry| {
        entry.action == "enable"
            && entry.outcome == engine::SkillOperationOutcome::Refused
            && entry.key.as_deref() == Some(candidate.key.as_str())
    }));
    assert!(
        overview
            .operation_log
            .iter()
            .all(|entry| !entry.summary.contains(secret) && !entry.action.contains(secret))
    );
    for index in 0..105 {
        h.service.reload(None, NOW + index).unwrap();
    }
    let overview = h.service.overview(None, NOW).unwrap();
    assert_eq!(overview.operation_log.len(), 100);
}

#[test]
fn stored_scope_is_verified_not_trusted_by_key_alone() {
    let h = Harness::new();
    let project = h.project("project");
    let project_text = project_str(&project);
    write_skill(&h.user_skills(), "scope-check", "Scope check", "Body.");
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "scope-check")
        .unwrap();
    let key = candidate.key.clone();
    enable_skill(&h, Some(&project_text), &key);
    let mut row = h.store.skill_preferences().unwrap().remove(0);
    row.scope = StoreScope::ProjectNative;
    row.project_root = Some(project_text.clone());
    row.root_id = None;
    h.store.set_skill_preference(&row).unwrap();
    // The row still carries the same key, but its scope now belongs to another
    // identity. The user skill must not be trusted by key alone.
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "scope-check")
        .unwrap();
    assert!(!candidate.trusted);
    assert!(!candidate.enabled);
    assert_ne!(candidate.key, key);
    assert!(h.service.preview(Some(&project_text), &key, NOW).is_err());
    assert!(
        h.service
            .set_enabled(Some(&project_text), &key, false, None, NOW)
            .is_err()
    );
    let rows = h.store.skill_preferences().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].key, key);
    assert_eq!(rows[0].scope, StoreScope::ProjectNative);
}

#[test]
fn stored_project_root_is_verified_not_trusted_by_key_alone() {
    let h = Harness::new();
    let project_a = h.project("project-a");
    let project_b = h.project("project-b");
    let project_a_text = project_str(&project_a);
    let project_b_text = project_str(&project_b);
    write_skill(
        &project_a.join(".engine/skills"),
        "project-root-check",
        "Project root check",
        "Body.",
    );
    let overview = h.service.overview(Some(&project_a_text), NOW).unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "project-root-check")
        .unwrap();
    let key = candidate.key.clone();
    enable_skill(&h, Some(&project_a_text), &key);
    let mut row = h.store.skill_preferences().unwrap().remove(0);
    row.project_root = Some(project_b_text.clone());
    h.store.set_skill_preference(&row).unwrap();
    let overview = h.service.overview(Some(&project_a_text), NOW).unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "project-root-check")
        .unwrap();
    assert!(!candidate.trusted);
    assert!(!candidate.enabled);
    assert_ne!(candidate.key, key);
    assert!(h.service.preview(Some(&project_a_text), &key, NOW).is_err());
    let rows = h.store.skill_preferences().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].key, key);
    assert_eq!(
        rows[0].project_root.as_deref(),
        Some(project_b_text.as_str())
    );
}

#[test]
fn stored_root_id_is_verified_not_trusted_by_key_alone() {
    let h = Harness::new();
    let project = h.project("project");
    let project_text = project_str(&project);
    let optional = project.join("custom/root-one");
    write_skill(&optional, "root-one", "Root one", "Body.");
    let token = h
        .service
        .path_selection()
        .issue_scoped_at(
            PathSelectionPurpose::SkillRoot,
            &optional,
            SkillRootScope::Project,
            NOW,
        )
        .unwrap();
    let overview = h
        .service
        .roots_update(
            Some(&project_text),
            SkillRootsUpdateRequest::Add {
                scope: SkillRootScope::Project,
                selection_token: Some(token.token),
                suggestion_id: None,
            },
            NOW,
        )
        .unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "root-one")
        .unwrap();
    let key = candidate.key.clone();
    enable_skill(&h, Some(&project_text), &key);
    h.store
        .add_skill_root(&StoreSkillRootRecord {
            id: "root_two".to_owned(),
            scope: StoreRootScope::Project,
            project_root: Some(project_text.clone()),
            kind: "custom".to_owned(),
            path: "custom/unavailable".to_owned(),
            read_only: true,
            added_at_ms: NOW,
            updated_at_ms: NOW,
        })
        .unwrap();
    let mut row = h.store.skill_preferences().unwrap().remove(0);
    row.root_id = Some("root_two".to_owned());
    h.store.set_skill_preference(&row).unwrap();
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "root-one")
        .unwrap();
    assert!(!candidate.trusted);
    assert!(!candidate.enabled);
    assert_ne!(candidate.key, key);
    assert!(h.service.preview(Some(&project_text), &key, NOW).is_err());
    let rows = h.store.skill_preferences().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].key, key);
    assert_eq!(rows[0].root_id.as_deref(), Some("root_two"));
}

#[test]
fn preference_identity_and_manifest_are_verified_not_trusted_by_key_alone() {
    let h = Harness::new();
    write_skill(&h.user_skills(), "verified", "Verified", "Body.");
    let overview = h.service.overview(None, NOW).unwrap();
    let key = overview.candidates[0].key.clone();
    let digest = overview.candidates[0].manifest_digest.clone().unwrap();
    enable_skill(&h, None, &key);
    let mut row = h.store.skill_preferences().unwrap().remove(0);
    row.manifest_digest = Some("f".repeat(64));
    row.pinned_at_ms = Some(NOW);
    h.store.set_skill_preference(&row).unwrap();
    let overview = h.service.overview(None, NOW).unwrap();
    let changed = candidate(&overview, &key);
    assert!(!changed.trusted);
    assert!(!changed.enabled);
    assert!(changed.needs_review);
    assert_eq!(changed.status, engine::SkillCandidateStatus::NeedsReview);

    write_skill(&h.user_skills(), "elsewhere", "Elsewhere", "Body.");
    let mut row = h.store.skill_preferences().unwrap().remove(0);
    row.manifest_digest = Some(digest);
    row.pinned_at_ms = Some(NOW);
    row.enabled = true;
    row.relative_path = "elsewhere".to_owned();
    h.store.set_skill_preference(&row).unwrap();
    let overview = h.service.overview(None, NOW).unwrap();
    let verified = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "verified")
        .unwrap();
    assert!(!verified.trusted);
    assert!(!verified.enabled);
    assert_ne!(
        verified.key, key,
        "an inconsistent stored key is not trusted"
    );
    assert!(h.service.preview(None, &key, NOW).is_err());
    assert!(!overview.model_catalog.iter().any(|entry| entry.key == key));
}

#[test]
fn export_review_token_expires_before_acknowledgement() {
    let h = Harness::new();
    write_skill(&h.user_skills(), "expiring-export", "Expiring", "Body.");
    let overview = h.service.overview(None, NOW).unwrap();
    let key = overview.candidates[0].key.clone();
    let destination = h.dir.path().join("expiring-destination");
    let (review, _) = export_preflight(&h, None, &key, &destination);
    assert!(review.review_token.is_some());
    let review_token = review.review_token.unwrap();
    assert!(
        h.service
            .export(
                None,
                &SkillExportRequest {
                    key,
                    destination_token: None,
                    review_token: Some(review_token),
                    acknowledge: true,
                },
                NOW + engine::SKILL_TOKEN_TTL_MS + 1,
            )
            .is_err()
    );
    assert!(!destination.join("expiring-export").exists());
}

fn object_keys(value: &serde_json::Value) -> std::collections::BTreeSet<String> {
    value
        .as_object()
        .unwrap_or_else(|| panic!("expected object, got {value}"))
        .keys()
        .cloned()
        .collect()
}

fn expect_keys(value: &serde_json::Value, expected: &[&str]) {
    let expected: std::collections::BTreeSet<String> =
        expected.iter().map(|key| (*key).to_owned()).collect();
    let actual = object_keys(value);
    assert_eq!(actual, expected, "unexpected DTO shape: {value}");
}

#[test]
fn dto_serde_fixture_matches_frozen_task9_camel_case_shapes() {
    let h = Harness::new();
    let project = h.project("project");
    let project_text = project_str(&project);
    let skill_dir = write_skill(
        &project.join(".engine/skills"),
        "fixture",
        "Fixture skill",
        "Fixture body.",
    );
    fs::create_dir_all(skill_dir.join("references")).unwrap();
    fs::write(skill_dir.join("references/note.txt"), b"note").unwrap();
    write_skill(&h.user_skills(), "fixture", "User fixture", "Body.");
    let initial = h.service.overview(Some(&project_text), NOW).unwrap();
    let project_candidate = initial
        .candidates
        .iter()
        .find(|candidate| {
            candidate.name == "fixture" && candidate.scope == engine::SkillScope::ProjectNative
        })
        .unwrap();
    let key = project_candidate.key.clone();
    let overview = enable_skill(&h, Some(&project_text), &key);
    assert!(!overview.model_catalog.is_empty());
    assert!(!overview.user_choices.is_empty());
    assert!(!overview.operation_log.is_empty());
    let overview_json = serde_json::to_value(&overview).unwrap();
    expect_keys(
        &overview_json,
        &[
            "master",
            "projectRoot",
            "roots",
            "rootSuggestions",
            "candidates",
            "modelCatalog",
            "userChoices",
            "warnings",
            "operationLog",
            "limits",
        ],
    );
    expect_keys(
        &overview_json["limits"],
        &[
            "maxCatalogSkills",
            "maxCatalogCharacters",
            "maxBodyCharacters",
            "maxEnvelopeCharacters",
            "maxResourceEntries",
        ],
    );
    let candidate_json = overview_json["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|candidate| candidate["scope"] == "project_native")
        .unwrap();
    expect_keys(
        candidate_json,
        &[
            "key",
            "name",
            "description",
            "scope",
            "source",
            "rootId",
            "relativePath",
            "baseDirectory",
            "status",
            "winner",
            "enabled",
            "trusted",
            "pinned",
            "hardFailure",
            "secretFindings",
            "needsReview",
            "specValid",
            "loadable",
            "readOnly",
            "editable",
            "deletable",
            "modelExposed",
            "userSelectable",
            "deliveryLimitExceeded",
            "shadowed",
            "shadowedByKey",
            "manifestDigest",
            "bodyDigest",
            "license",
            "compatibility",
            "invocation",
            "risks",
            "findings",
            "resources",
            "resourceCount",
            "binaryResourceCount",
        ],
    );
    expect_keys(
        &candidate_json["invocation"],
        &["modelInvocable", "userInvocable", "restrictions"],
    );
    expect_keys(
        &candidate_json["risks"],
        &[
            "scripts",
            "externalUrls",
            "commands",
            "toolReferences",
            "unknownExtensions",
            "invocationRestrictions",
            "allowedTools",
            "secretFindingCount",
            "binaryAssets",
        ],
    );
    expect_keys(
        &overview_json["roots"][0],
        &[
            "id",
            "scope",
            "projectRoot",
            "kind",
            "label",
            "path",
            "readOnly",
            "optional",
            "available",
            "skillCount",
            "trustedSkillCount",
            "error",
        ],
    );
    expect_keys(
        &overview_json["rootSuggestions"][0],
        &["id", "scope", "kind", "label", "path", "available", "added"],
    );

    let detail = h.service.detail(Some(&project_text), &key, NOW).unwrap();
    let detail_json = serde_json::to_value(&detail).unwrap();
    expect_keys(
        &detail_json,
        &[
            "candidate",
            "skillMd",
            "manifest",
            "resources",
            "findings",
            "bodyCharacters",
            "envelopeCharacters",
        ],
    );
    expect_keys(&detail_json["manifest"], &["digest", "files", "totalBytes"]);
    expect_keys(
        &detail_json["manifest"]["files"][0],
        &["path", "size", "sha256", "kind"],
    );
    expect_keys(
        &detail_json["resources"][0],
        &["path", "name", "kind", "size", "children"],
    );
    expect_keys(
        &detail_json["resources"][0]["children"][0],
        &["path", "name", "kind", "size", "children"],
    );
    let preview = h.service.preview(Some(&project_text), &key, NOW).unwrap();
    let preview_json = serde_json::to_value(&preview).unwrap();
    expect_keys(
        &preview_json,
        &[
            "key",
            "name",
            "scope",
            "source",
            "baseDirectory",
            "manifestDigest",
            "bodyDigest",
            "manifest",
            "findings",
            "risks",
            "specValid",
            "loadable",
            "enableable",
            "deliveryLimitExceeded",
            "bodyCharacters",
            "envelopeCharacters",
        ],
    );
    let token = h
        .service
        .path_selection()
        .issue_at(PathSelectionPurpose::SkillImport, h.dir.path(), NOW)
        .unwrap();
    expect_keys(
        &serde_json::to_value(&token).unwrap(),
        &["token", "label", "purpose", "expiresAtMs"],
    );
    let finding = engine::SkillFinding {
        kind: engine::SkillFindingKind::Spec,
        severity: engine::SkillFindingSeverity::Warning,
        code: "code".to_owned(),
        message: "message".to_owned(),
        path: Some("SKILL.md".to_owned()),
        line: Some(1),
        column: None,
    };
    expect_keys(
        &serde_json::to_value(&finding).unwrap(),
        &[
            "kind", "severity", "code", "message", "path", "line", "column",
        ],
    );

    let source = h.dir.path().join("fixture-source");
    write_skill(&source, "fixture", "Fixture skill", "Fixture body.");
    let import_preview = preview_import(
        &h,
        Some(&project_text),
        &source,
        SkillImportDestination::User,
    );
    let import_json = serde_json::to_value(&import_preview).unwrap();
    expect_keys(
        &import_json,
        &[
            "reviewToken",
            "expiresAtMs",
            "sourceLabel",
            "sourceDigest",
            "manifestDigest",
            "destination",
            "candidates",
            "findings",
            "resources",
            "resourceCount",
            "binaryCount",
            "conflicts",
            "occupiedDestination",
            "canImport",
            "blockingReasons",
            "warnings",
            "nestedLayouts",
        ],
    );
    expect_keys(
        &import_json["candidates"][0],
        &[
            "name",
            "relativePath",
            "manifestDigest",
            "specValid",
            "loadable",
            "findings",
            "resourceCount",
        ],
    );
    assert!(!import_preview.conflicts.is_empty());
    expect_keys(
        &import_json["conflicts"][0],
        &["name", "path", "existingKey", "reason"],
    );
    expect_keys(
        &overview_json["modelCatalog"][0],
        &[
            "key",
            "name",
            "description",
            "scope",
            "descriptionTruncated",
        ],
    );
    expect_keys(&overview_json["userChoices"][0], &["key", "name", "scope"]);
    expect_keys(
        &overview_json["operationLog"][0],
        &["atMs", "action", "outcome", "summary", "key"],
    );

    let destination = h.dir.path().join("fixture-export");
    let (review, _) = export_preflight(&h, Some(&project_text), &key, &destination);
    expect_keys(
        &serde_json::to_value(&review).unwrap(),
        &[
            "status",
            "key",
            "destinationLabel",
            "findings",
            "binaryAssets",
            "binaryCount",
            "requiresAcknowledgement",
            "reviewToken",
            "expiresAtMs",
            "exportedFiles",
            "exportedBytes",
            "message",
        ],
    );
    // Wire enum spellings frozen by Task 9.
    for (value, expected) in [
        (engine::SkillScope::ProjectNative, "project_native"),
        (
            engine::SkillScope::ProjectCrossClient,
            "project_cross_client",
        ),
        (engine::SkillScope::ProjectOptional, "project_optional"),
        (engine::SkillScope::UserNative, "user_native"),
        (engine::SkillScope::UserCrossClient, "user_cross_client"),
        (engine::SkillScope::UserOptional, "user_optional"),
        (engine::SkillScope::Bundled, "bundled"),
    ] {
        assert_eq!(
            serde_json::to_value(value).unwrap(),
            serde_json::json!(expected)
        );
    }
    for (value, expected) in [
        (engine::SkillCandidateStatus::Active, "active"),
        (engine::SkillCandidateStatus::Shadowed, "shadowed"),
        (engine::SkillCandidateStatus::Disabled, "disabled"),
        (engine::SkillCandidateStatus::NeedsReview, "needs_review"),
        (engine::SkillCandidateStatus::HardFailure, "hard_failure"),
        (engine::SkillCandidateStatus::Unexposed, "unexposed"),
    ] {
        assert_eq!(
            serde_json::to_value(value).unwrap(),
            serde_json::json!(expected)
        );
    }
    for (value, expected) in [
        (engine::SkillFindingKind::Spec, "spec"),
        (engine::SkillFindingKind::Extension, "extension"),
        (engine::SkillFindingKind::Secret, "secret"),
        (engine::SkillFindingKind::Delivery, "delivery"),
        (engine::SkillFindingKind::Tree, "tree"),
        (engine::SkillFindingKind::Path, "path"),
        (engine::SkillFindingKind::Symlink, "symlink"),
        (engine::SkillFindingKind::Scanner, "scanner"),
        (engine::SkillFindingKind::Import, "import"),
        (engine::SkillFindingKind::Export, "export"),
        (engine::SkillFindingKind::Other, "other"),
    ] {
        assert_eq!(
            serde_json::to_value(value).unwrap(),
            serde_json::json!(expected)
        );
    }
    for (value, expected) in [
        (engine::SkillFindingSeverity::Info, "info"),
        (engine::SkillFindingSeverity::Warning, "warning"),
        (engine::SkillFindingSeverity::Error, "error"),
    ] {
        assert_eq!(
            serde_json::to_value(value).unwrap(),
            serde_json::json!(expected)
        );
    }
    for (value, expected) in [
        (engine::SkillResourceKind::Directory, "directory"),
        (engine::SkillResourceKind::Text, "text"),
        (engine::SkillResourceKind::Binary, "binary"),
        (engine::SkillResourceKind::TooLarge, "too_large"),
        (engine::SkillResourceKind::Unreadable, "unreadable"),
    ] {
        assert_eq!(
            serde_json::to_value(value).unwrap(),
            serde_json::json!(expected)
        );
    }
    for (value, expected) in [
        (engine::SkillOperationOutcome::Ok, "ok"),
        (engine::SkillOperationOutcome::Refused, "refused"),
        (engine::SkillOperationOutcome::Error, "error"),
    ] {
        assert_eq!(
            serde_json::to_value(value).unwrap(),
            serde_json::json!(expected)
        );
    }
    for (value, expected) in [
        (engine::SkillManifestFileKind::Text, "text"),
        (engine::SkillManifestFileKind::Binary, "binary"),
    ] {
        assert_eq!(
            serde_json::to_value(value).unwrap(),
            serde_json::json!(expected)
        );
    }
    assert_eq!(
        serde_json::to_value(engine::SkillCreateScope::User).unwrap(),
        serde_json::json!("user")
    );
    for (value, expected) in [
        (engine::SkillImportDestination::User, "user"),
        (engine::SkillImportDestination::Project, "project"),
    ] {
        assert_eq!(
            serde_json::to_value(value).unwrap(),
            serde_json::json!(expected)
        );
    }
    for (value, expected) in [
        (engine::SkillRootScope::Project, "project"),
        (engine::SkillRootScope::User, "user"),
    ] {
        assert_eq!(
            serde_json::to_value(value).unwrap(),
            serde_json::json!(expected)
        );
    }
    for (value, expected) in [
        (engine::SkillExportStatus::Review, "review"),
        (engine::SkillExportStatus::Exported, "exported"),
    ] {
        assert_eq!(
            serde_json::to_value(value).unwrap(),
            serde_json::json!(expected)
        );
    }
    for (value, expected) in [
        (PathSelectionPurpose::SkillImport, "skill_import"),
        (PathSelectionPurpose::SkillExport, "skill_export"),
        (PathSelectionPurpose::SkillRoot, "skill_root"),
    ] {
        assert_eq!(
            serde_json::to_value(value).unwrap(),
            serde_json::json!(expected)
        );
    }
}

#[test]
fn bundled_root_seam_is_empty_and_synthetic_content_is_package_trusted() {
    let empty = tempfile::tempdir()
        .unwrap()
        .path()
        .join("synthetic-bundled");
    fs::create_dir_all(&empty).unwrap();
    let h = Harness::new_bundled(empty.clone());
    let overview = h.service.overview(None, NOW).unwrap();
    let root = overview
        .roots
        .iter()
        .find(|root| root.id == "default-bundled")
        .unwrap();
    assert!(root.available);
    assert_eq!(root.skill_count, 0);
    assert!(
        overview
            .candidates
            .iter()
            .all(|candidate| candidate.scope != engine::SkillScope::Bundled)
    );

    write_skill(&empty, "synthetic", "Synthetic bundled", "Bundled body.");
    let overview = h.service.overview(None, NOW).unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "synthetic")
        .unwrap();
    assert_eq!(candidate.scope, engine::SkillScope::Bundled);
    assert!(candidate.trusted);
    assert!(candidate.enabled);
    assert!(!candidate.pinned);
    assert_eq!(candidate.status, engine::SkillCandidateStatus::Active);
}

#[test]
fn top_level_skill_symlink_is_resolved_displayed_and_retarget_requires_review() {
    #[cfg(unix)]
    {
        let h = Harness::new();
        let target_a = h.dir.path().join("external-a");
        let target_b = h.dir.path().join("external-b");
        fs::create_dir_all(&target_a).unwrap();
        fs::create_dir_all(&target_b).unwrap();
        fs::write(
            target_a.join("SKILL.md"),
            skill_md("linked", "Linked skill", "A body."),
        )
        .unwrap();
        fs::write(
            target_b.join("SKILL.md"),
            skill_md("linked", "Linked skill", "B body."),
        )
        .unwrap();
        let root = h.user_skills();
        let link = root.join("linked");
        std::os::unix::fs::symlink(&target_a, &link).unwrap();
        let overview = h.service.overview(None, NOW).unwrap();
        let linked = overview
            .candidates
            .iter()
            .find(|candidate| candidate.name == "linked")
            .unwrap();
        assert_eq!(
            PathBuf::from(&linked.base_directory),
            target_a.canonicalize().unwrap()
        );
        let key = linked.key.clone();
        let digest = linked.manifest_digest.clone().unwrap();
        h.service
            .set_enabled(None, &key, true, Some(&digest), NOW)
            .unwrap();
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&target_b, &link).unwrap();
        let overview = h.service.overview(None, NOW).unwrap();
        let retargeted = candidate(&overview, &key);
        assert!(retargeted.needs_review);
        assert!(!retargeted.enabled);
        assert_eq!(
            PathBuf::from(&retargeted.base_directory),
            target_b.canonicalize().unwrap()
        );
        // A manager write through a symlinked user skill is refused.
        let digest = retargeted.manifest_digest.clone().unwrap();
        assert!(
            h.service
                .update(
                    None,
                    &SkillUpdateRequest {
                        key,
                        content: skill_md("linked", "Linked skill", "Changed."),
                        expected_manifest_digest: digest,
                        enable: true,
                    },
                    NOW,
                )
                .is_err()
        );
    }
}

#[test]
fn parser_and_tree_hard_failed_user_skills_remain_exportable() {
    let h = Harness::new();
    let broken = h.user_skills().join("broken-export");
    fs::create_dir_all(&broken).unwrap();
    let broken_bytes = b"---\nname: broken-export\n".to_vec();
    fs::write(broken.join("SKILL.md"), &broken_bytes).unwrap();
    let overview = h.service.overview(None, NOW).unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "broken-export")
        .unwrap();
    assert!(candidate.hard_failure);
    assert!(candidate.manifest_digest.is_some());
    let destination = h.dir.path().join("broken-export-destination");
    let (review, _) = export_preflight(&h, None, &candidate.key, &destination);
    assert!(review.requires_acknowledgement);
    let exported = confirm_export(
        &h,
        None,
        &candidate.key,
        review.review_token.as_deref().unwrap(),
    );
    assert_eq!(exported.status, SkillExportStatus::Exported);
    assert_eq!(
        fs::read(destination.join("broken-export/SKILL.md")).unwrap(),
        broken_bytes
    );

    #[cfg(unix)]
    {
        let tree_broken = h.user_skills().join("tree-broken");
        fs::create_dir_all(&tree_broken).unwrap();
        fs::write(
            tree_broken.join("SKILL.md"),
            skill_md("tree-broken", "Tree broken", "Body."),
        )
        .unwrap();
        let outside = h.dir.path().join("outside-file");
        fs::write(&outside, b"outside").unwrap();
        std::os::unix::fs::symlink(&outside, tree_broken.join("link.txt")).unwrap();
        let overview = h.service.overview(None, NOW).unwrap();
        let tree_candidate = overview
            .candidates
            .iter()
            .find(|candidate| candidate.name == "tree-broken")
            .unwrap();
        assert!(tree_candidate.hard_failure);
        assert!(tree_candidate.manifest_digest.is_none());
        let destination = h.dir.path().join("tree-broken-destination");
        let (review, _) = export_preflight(&h, None, &tree_candidate.key, &destination);
        assert!(review.requires_acknowledgement);
        assert!(!serde_json::to_string(&review).unwrap().contains("outside"));
        let exported = confirm_export(
            &h,
            None,
            &tree_candidate.key,
            review.review_token.as_deref().unwrap(),
        );
        assert_eq!(exported.status, SkillExportStatus::Exported);
        assert!(destination.join("tree-broken/SKILL.md").is_file());
        assert!(!destination.join("tree-broken/link.txt").exists());
        // Tree-broken user skills are still deletable with the null digest.
        assert!(
            h.service
                .delete(
                    None,
                    &SkillDeleteRequest {
                        key: tree_candidate.key.clone(),
                        expected_manifest_digest: None,
                    },
                    NOW,
                )
                .is_ok()
        );
    }
}

#[test]
fn negative_project_scope_checks_refuse_without_project() {
    let h = Harness::new();
    let source = h.dir.path().join("source");
    write_skill(&source, "project-import", "Project import", "Body.");
    let token = h
        .service
        .path_selection()
        .issue_at(PathSelectionPurpose::SkillImport, &source, NOW)
        .unwrap();
    assert!(
        h.service
            .import_preview(None, &token.token, SkillImportDestination::Project, NOW)
            .is_err()
    );
    let optional = h.dir.path().join("optional");
    fs::create_dir_all(&optional).unwrap();
    let token = h
        .service
        .path_selection()
        .issue_scoped_at(
            PathSelectionPurpose::SkillRoot,
            &optional,
            SkillRootScope::Project,
            NOW,
        )
        .unwrap();
    assert!(
        h.service
            .roots_update(
                None,
                SkillRootsUpdateRequest::Add {
                    scope: SkillRootScope::Project,
                    selection_token: Some(token.token),
                    suggestion_id: None,
                },
                NOW,
            )
            .is_err()
    );
    assert!(
        h.service
            .roots_update(
                None,
                SkillRootsUpdateRequest::Add {
                    scope: SkillRootScope::Project,
                    selection_token: None,
                    suggestion_id: Some("sug_missing".to_owned()),
                },
                NOW,
            )
            .is_err()
    );
    assert!(h.store.skill_roots().unwrap().is_empty());
}

fn drop_skill_preference_table(h: &Harness) {
    let connection = rusqlite::Connection::open(h.data.join("engine.db")).unwrap();
    connection
        .execute_batch("DROP TABLE skill_preferences")
        .unwrap();
}

#[test]
fn preference_store_failure_rolls_back_the_root_add() {
    let h = Harness::new();
    let project = h.project("project");
    let optional = project.join("custom/skills");
    write_skill(&optional, "root-skill", "Root skill", "Body.");
    let token = h
        .service
        .path_selection()
        .issue_scoped_at(
            PathSelectionPurpose::SkillRoot,
            &optional,
            SkillRootScope::Project,
            NOW,
        )
        .unwrap();
    drop_skill_preference_table(&h);
    assert!(
        h.service
            .roots_update(
                Some(&project_str(&project)),
                SkillRootsUpdateRequest::Add {
                    scope: SkillRootScope::Project,
                    selection_token: Some(token.token),
                    suggestion_id: None,
                },
                NOW,
            )
            .is_err()
    );
    assert!(h.store.skill_roots().unwrap().is_empty());
}

#[test]
fn project_symlink_outside_is_listed_read_only_without_reading_or_exporting() {
    #[cfg(unix)]
    {
        let h = Harness::new();
        let project = h.project("project");
        let project_text = project_str(&project);
        let outside = h.dir.path().join("outside-skill");
        fs::create_dir_all(&outside).unwrap();
        fs::write(
            outside.join("SKILL.md"),
            skill_md("escape", "Escape", "outside secret content"),
        )
        .unwrap();
        let escape = project.join(".engine/skills/escape");
        fs::create_dir_all(escape.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&outside, &escape).unwrap();
        let overview = h.service.overview(Some(&project_text), NOW).unwrap();
        let candidate = overview
            .candidates
            .iter()
            .find(|candidate| candidate.name == "escape")
            .unwrap();
        assert!(candidate.hard_failure);
        assert!(candidate.manifest_digest.is_none());
        assert_eq!(candidate.resource_count, 0);
        assert!(
            candidate
                .findings
                .iter()
                .any(|finding| finding.code == "skill_directory_outside_project")
        );
        assert_eq!(
            candidate.base_directory,
            outside.canonicalize().unwrap().to_string_lossy()
        );
        assert!(
            h.service
                .detail(Some(&project_text), &candidate.key, NOW)
                .is_err()
        );
        assert!(
            h.service
                .preview(Some(&project_text), &candidate.key, NOW)
                .is_err()
        );
        assert!(
            h.service
                .reveal(Some(&project_text), &candidate.key, NOW)
                .is_err()
        );
        let destination = h.dir.path().join("outside-export");
        fs::create_dir_all(&destination).unwrap();
        let token = h
            .service
            .path_selection()
            .issue_at(PathSelectionPurpose::SkillExport, &destination, NOW)
            .unwrap();
        assert!(
            h.service
                .export(
                    Some(&project_text),
                    &SkillExportRequest {
                        key: candidate.key.clone(),
                        destination_token: Some(token.token),
                        review_token: None,
                        acknowledge: false,
                    },
                    NOW,
                )
                .is_err()
        );
        assert!(!destination.join("escape").exists());
    }
}

#[test]
fn tree_less_export_fallback_enforces_scope_and_caps() {
    #[cfg(unix)]
    {
        let h = Harness::new();
        let broken = h.user_skills().join("big-broken");
        fs::create_dir_all(&broken).unwrap();
        fs::write(
            broken.join("SKILL.md"),
            skill_md("big-broken", "Big broken", "Body."),
        )
        .unwrap();
        let outside = h.dir.path().join("outside");
        fs::write(&outside, b"outside").unwrap();
        std::os::unix::fs::symlink(&outside, broken.join("link.txt")).unwrap();
        for index in 0..1_001 {
            fs::write(broken.join(format!("file-{index}.txt")), b"x").unwrap();
        }
        let overview = h.service.overview(None, NOW).unwrap();
        let candidate = overview
            .candidates
            .iter()
            .find(|candidate| candidate.name == "big-broken")
            .unwrap();
        assert!(candidate.hard_failure);
        assert!(candidate.manifest_digest.is_none());
        let destination = h.dir.path().join("big-broken-export");
        fs::create_dir_all(&destination).unwrap();
        let token = h
            .service
            .path_selection()
            .issue_at(PathSelectionPurpose::SkillExport, &destination, NOW)
            .unwrap();
        assert!(
            h.service
                .export(
                    None,
                    &SkillExportRequest {
                        key: candidate.key.clone(),
                        destination_token: Some(token.token),
                        review_token: None,
                        acknowledge: false,
                    },
                    NOW,
                )
                .is_err()
        );
        assert!(!destination.join("big-broken").exists());

        let cross = h.home.join(".agents/skills/broken-cross");
        fs::create_dir_all(&cross).unwrap();
        fs::write(
            cross.join("SKILL.md"),
            skill_md("broken-cross", "Broken cross", "Body."),
        )
        .unwrap();
        std::os::unix::fs::symlink(&outside, cross.join("link.txt")).unwrap();
        let overview = h.service.overview(None, NOW).unwrap();
        let cross_candidate = overview
            .candidates
            .iter()
            .find(|candidate| candidate.name == "broken-cross")
            .unwrap();
        assert_eq!(cross_candidate.scope, engine::SkillScope::UserCrossClient);
        assert!(cross_candidate.manifest_digest.is_none());
        let destination = h.dir.path().join("cross-export");
        fs::create_dir_all(&destination).unwrap();
        let token = h
            .service
            .path_selection()
            .issue_at(PathSelectionPurpose::SkillExport, &destination, NOW)
            .unwrap();
        assert!(
            h.service
                .export(
                    None,
                    &SkillExportRequest {
                        key: cross_candidate.key.clone(),
                        destination_token: Some(token.token),
                        review_token: None,
                        acknowledge: false,
                    },
                    NOW,
                )
                .is_err()
        );

        // Tree-less fallback is limited to user-managed app-data skills. A
        // project-scope skill that failed its tree scan is refused even though
        // its canonical folder is inside the active project.
        let project = h.project("project");
        let project_text = project_str(&project);
        let project_broken = project.join(".engine/skills/broken-project");
        fs::create_dir_all(&project_broken).unwrap();
        fs::write(
            project_broken.join("SKILL.md"),
            skill_md("broken-project", "Broken project", "Body."),
        )
        .unwrap();
        std::os::unix::fs::symlink(&outside, project_broken.join("link.txt")).unwrap();
        let overview = h.service.overview(Some(&project_text), NOW).unwrap();
        let project_candidate = overview
            .candidates
            .iter()
            .find(|candidate| candidate.name == "broken-project")
            .unwrap();
        assert_eq!(project_candidate.scope, engine::SkillScope::ProjectNative);
        assert!(project_candidate.manifest_digest.is_none());
        let destination = h.dir.path().join("project-broken-export");
        fs::create_dir_all(&destination).unwrap();
        let token = h
            .service
            .path_selection()
            .issue_at(PathSelectionPurpose::SkillExport, &destination, NOW)
            .unwrap();
        assert!(
            h.service
                .export(
                    Some(&project_text),
                    &SkillExportRequest {
                        key: project_candidate.key.clone(),
                        destination_token: Some(token.token),
                        review_token: None,
                        acknowledge: false,
                    },
                    NOW,
                )
                .is_err()
        );
        assert!(!destination.join("broken-project").exists());
    }
}

#[test]
fn project_base_directory_is_relative_and_user_base_directory_is_absolute() {
    let h = Harness::new();
    let project = h.project("project");
    let project_text = project_str(&project);
    let project_skill = write_skill(
        &project.join(".engine/skills"),
        "relative",
        "Relative",
        "Body.",
    );
    let user_skill = write_skill(&h.user_skills(), "absolute", "Absolute", "Body.");
    std::fs::write(project_skill.join("note.txt"), b"note").unwrap();
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    let relative = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "relative")
        .unwrap();
    assert_eq!(relative.base_directory, ".engine/skills/relative");
    let preview = h
        .service
        .preview(Some(&project_text), &relative.key, NOW)
        .unwrap();
    assert_eq!(preview.base_directory, ".engine/skills/relative");
    let detail = h
        .service
        .detail(Some(&project_text), &relative.key, NOW)
        .unwrap();
    assert_eq!(detail.candidate.base_directory, ".engine/skills/relative");
    let revealed = h
        .service
        .reveal(Some(&project_text), &relative.key, NOW)
        .unwrap();
    assert_eq!(revealed, project_skill.canonicalize().unwrap());
    let absolute = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "absolute")
        .unwrap();
    assert_eq!(
        PathBuf::from(&absolute.base_directory),
        user_skill.canonicalize().unwrap()
    );

    #[cfg(unix)]
    {
        let broken = project.join(".engine/skills/broken-tree");
        fs::create_dir_all(&broken).unwrap();
        fs::write(
            broken.join("SKILL.md"),
            skill_md("broken-tree", "Broken tree", "Body."),
        )
        .unwrap();
        let outside = h.dir.path().join("outside-note");
        fs::write(&outside, b"outside").unwrap();
        std::os::unix::fs::symlink(&outside, broken.join("link.txt")).unwrap();
        let overview = h.service.overview(Some(&project_text), NOW).unwrap();
        let broken = overview
            .candidates
            .iter()
            .find(|candidate| candidate.name == "broken-tree")
            .unwrap();
        assert!(broken.manifest_digest.is_none());
        assert_eq!(broken.base_directory, ".engine/skills/broken-tree");
    }
}

#[test]
fn configured_project_exclusions_are_used_for_scans_import_and_export() {
    let h = Harness::new();
    let project = h.project("project");
    let project_text = project_str(&project);
    h.store.ensure_project(&project, "project").unwrap();
    h.store
        .set_user_excluded(
            &project,
            &[
                "generated".to_owned(),
                ".engine/skills/excluded-skill/generated".to_owned(),
                ".engine/skills/excluded-skill/private".to_owned(),
                ".claude/skills/import-excluded/generated".to_owned(),
            ],
        )
        .unwrap();
    let seed = "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789";
    let excluded = write_skill(
        &project.join(".engine/skills"),
        "excluded-skill",
        "Excluded skill",
        "Body.",
    );
    fs::create_dir_all(excluded.join("generated")).unwrap();
    fs::write(excluded.join("generated/leak.txt"), seed).unwrap();
    fs::create_dir_all(excluded.join("private")).unwrap();
    fs::write(excluded.join("private/leak.txt"), seed).unwrap();
    fs::write(excluded.join("keep.txt"), b"keep").unwrap();
    // A single-component project-root exclusion ("generated") does not apply
    // at arbitrary depth inside a skill tree, matching the project index.
    let nested = write_skill(
        &project.join(".engine/skills"),
        "nested-generated",
        "Nested generated",
        "Body.",
    );
    fs::create_dir_all(nested.join("generated")).unwrap();
    fs::write(nested.join("generated/leak.txt"), seed).unwrap();
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "excluded-skill")
        .unwrap();
    assert!(!candidate.secret_findings);
    assert_eq!(candidate.resource_count, 1);
    let nested_candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "nested-generated")
        .unwrap();
    assert!(nested_candidate.secret_findings);
    let digest = candidate.manifest_digest.clone().unwrap();
    let preview = h
        .service
        .preview(Some(&project_text), &candidate.key, NOW)
        .unwrap();
    assert_eq!(preview.manifest_digest, digest);
    assert!(
        preview
            .findings
            .iter()
            .all(|finding| finding.kind != engine::SkillFindingKind::Secret)
    );
    h.service
        .set_enabled(
            Some(&project_text),
            &candidate.key,
            true,
            Some(&digest),
            NOW,
        )
        .unwrap();
    let destination = h.dir.path().join("excluded-export");
    let (review, _) = export_preflight(&h, Some(&project_text), &candidate.key, &destination);
    let exported = confirm_export(
        &h,
        Some(&project_text),
        &candidate.key,
        review.review_token.as_deref().unwrap(),
    );
    assert_eq!(exported.status, SkillExportStatus::Exported);
    assert!(destination.join("excluded-skill/SKILL.md").is_file());
    assert!(destination.join("excluded-skill/keep.txt").is_file());
    assert!(!destination.join("excluded-skill/generated").exists());
    assert!(!destination.join("excluded-skill/private").exists());

    let import_source = project.join(".claude/skills");
    let import_skill = write_skill(
        &import_source,
        "import-excluded",
        "Import excluded",
        "Body.",
    );
    fs::create_dir_all(import_skill.join("generated")).unwrap();
    fs::write(import_skill.join("generated/leak.txt"), seed).unwrap();
    fs::write(import_skill.join("keep.txt"), b"keep").unwrap();
    let preview = preview_import(
        &h,
        Some(&project_text),
        &import_source,
        SkillImportDestination::User,
    );
    assert!(preview.can_import);
    assert_eq!(preview.binary_count, 0);
    assert!(preview.candidates[0].resource_count == 1);
    let overview = h
        .service
        .import(
            Some(&project_text),
            &preview.review_token,
            &preview.manifest_digest,
            SkillImportDestination::User,
            NOW,
        )
        .unwrap();
    assert!(
        overview
            .candidates
            .iter()
            .any(|candidate| candidate.name == "import-excluded")
    );
    assert!(h.user_skills().join("import-excluded/SKILL.md").is_file());
    assert!(!h.user_skills().join("import-excluded/generated").exists());
    assert!(h.user_skills().join("import-excluded/keep.txt").is_file());

    #[cfg(unix)]
    {
        let outside = h.dir.path().join("fallback-outside");
        fs::write(&outside, b"outside").unwrap();
        // A user-global skill is outside the project, so project-relative
        // exclusions do not alter its tree or export.
        let user_fallback = h.user_skills().join("user-fallback");
        fs::create_dir_all(&user_fallback).unwrap();
        fs::write(
            user_fallback.join("SKILL.md"),
            skill_md("user-fallback", "User fallback", "Body."),
        )
        .unwrap();
        fs::create_dir_all(user_fallback.join("generated")).unwrap();
        fs::write(user_fallback.join("generated/keep.txt"), b"keep").unwrap();
        std::os::unix::fs::symlink(&outside, user_fallback.join("link.txt")).unwrap();
        let overview = h.service.overview(Some(&project_text), NOW).unwrap();
        let candidate = overview
            .candidates
            .iter()
            .find(|candidate| candidate.name == "user-fallback")
            .unwrap();
        assert!(candidate.manifest_digest.is_none());
        let destination = h.dir.path().join("user-fallback-export");
        let (review, _) = export_preflight(&h, Some(&project_text), &candidate.key, &destination);
        let exported = confirm_export(
            &h,
            Some(&project_text),
            &candidate.key,
            review.review_token.as_deref().unwrap(),
        );
        assert_eq!(exported.status, SkillExportStatus::Exported);
        assert!(
            destination
                .join("user-fallback/generated/keep.txt")
                .is_file()
        );
    }
}

#[test]
fn absent_bundled_root_is_not_registered_and_creates_no_content() {
    let missing = tempfile::tempdir()
        .unwrap()
        .path()
        .join("no-bundled-skills");
    assert!(!missing.exists());
    let h = Harness::new_bundled(missing.clone());
    let overview = h.service.overview(None, NOW).unwrap();
    assert!(
        !overview
            .roots
            .iter()
            .any(|root| root.id == "default-bundled")
    );
    assert!(
        overview
            .candidates
            .iter()
            .all(|candidate| candidate.scope != engine::SkillScope::Bundled)
    );
    assert!(
        !missing.exists(),
        "the seam must not create bundled content"
    );
}

#[test]
fn failed_import_preference_store_check_removes_staged_preview() {
    let h = Harness::new();
    let source = h.dir.path().join("source");
    write_skill(&source, "import-conflict", "Import conflict", "Body.");
    let token = h
        .service
        .path_selection()
        .issue_at(PathSelectionPurpose::SkillImport, &source, NOW)
        .unwrap();
    drop_skill_preference_table(&h);
    assert!(
        h.service
            .import_preview(None, &token.token, SkillImportDestination::User, NOW)
            .is_err()
    );
    assert_eq!(h.service.staging_counts().staged_previews, 0);
    assert_eq!(h.service.staging_counts().staged_tokens, 0);
}

#[test]
fn valid_extended_preference_keys_and_pins_are_preserved() {
    let h = Harness::new();
    let names = ["pin16", "pin24", "pin32", "pin48", "pin64"];
    let lengths = [16usize, 24, 32, 48, 64];
    for name in names {
        write_skill(&h.user_skills(), name, "Pinned skill", "Body.");
    }
    let overview = h.service.overview(None, NOW).unwrap();
    let app_root = h.data.canonicalize().unwrap();
    let root = app_root.join("skills");
    for (index, name) in names.iter().enumerate() {
        let candidate = overview
            .candidates
            .iter()
            .find(|candidate| candidate.name == *name)
            .unwrap();
        let identity = SkillKeyInput::new("user_native", None, root.to_str().unwrap(), name);
        let mut reserved = Vec::new();
        let mut candidate_keys = Vec::new();
        for _ in 0..lengths.len() {
            let key = if reserved.is_empty() {
                skill_key(&identity)
            } else {
                skill_keys_with_reserved(std::slice::from_ref(&identity), &reserved)
                    .into_iter()
                    .next()
                    .unwrap()
            };
            candidate_keys.push(key.clone());
            reserved.push(key);
        }
        let desired = candidate_keys[index].clone();
        assert_eq!(desired.len(), 3 + lengths[index]);
        h.store
            .set_skill_preference(&SkillPreferenceRecord {
                key: desired.clone(),
                scope: StoreScope::UserNative,
                project_root: None,
                root_id: None,
                relative_path: name.to_string(),
                name: name.to_string(),
                enabled: true,
                manifest_digest: candidate.manifest_digest.clone(),
                manifest: "{}".to_owned(),
                pinned_at_ms: Some(NOW + index as i64),
                reviewed_at_ms: Some(NOW),
                created_at_ms: NOW,
                updated_at_ms: NOW,
            })
            .unwrap();
        let overview = h.service.overview(None, NOW).unwrap();
        let saved = overview
            .candidates
            .iter()
            .find(|candidate| candidate.name == *name)
            .unwrap();
        assert_eq!(saved.key, desired, "valid extended key for {name}");
        assert!(saved.enabled);
        assert!(saved.trusted);
        assert!(saved.pinned);
        let rows = h.store.skill_preferences().unwrap();
        let row = rows.iter().find(|row| row.relative_path == *name).unwrap();
        assert_eq!(row.key, desired);
        assert!(row.enabled);
        assert_eq!(row.pinned_at_ms, Some(NOW + index as i64));
    }
}

#[test]
fn export_rejects_destination_equal_to_or_inside_source_and_other_skill_roots() {
    let h = Harness::new();
    let project = h.project("project");
    let project_text = project_str(&project);
    let user_skill = write_skill(&h.user_skills(), "export-source", "Export source", "Body.");
    fs::write(user_skill.join("keep.txt"), b"keep").unwrap();
    write_skill(
        &project.join(".engine/skills"),
        "project-export",
        "Project export",
        "Body.",
    );
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    let user_candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "export-source")
        .unwrap();
    let user_key = user_candidate.key.clone();
    let user_digest = user_candidate.manifest_digest.clone().unwrap();
    let project_candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "project-export")
        .unwrap();
    let project_key = project_candidate.key.clone();
    let project_digest = project_candidate.manifest_digest.clone().unwrap();

    // Destination == the skill's own base folder.
    let token = h
        .service
        .path_selection()
        .issue_at(PathSelectionPurpose::SkillExport, &user_skill, NOW)
        .unwrap();
    assert!(
        h.service
            .export(
                Some(&project_text),
                &SkillExportRequest {
                    key: user_key.clone(),
                    destination_token: Some(token.token),
                    review_token: None,
                    acknowledge: false,
                },
                NOW,
            )
            .is_err()
    );
    // Destination inside the skill's own base folder.
    let inside = user_skill.join("inside-destination");
    fs::create_dir_all(&inside).unwrap();
    let token = h
        .service
        .path_selection()
        .issue_at(PathSelectionPurpose::SkillExport, &inside, NOW)
        .unwrap();
    assert!(
        h.service
            .export(
                Some(&project_text),
                &SkillExportRequest {
                    key: user_key.clone(),
                    destination_token: Some(token.token),
                    review_token: None,
                    acknowledge: false,
                },
                NOW,
            )
            .is_err()
    );
    assert!(fs::read_dir(&inside).unwrap().next().is_none());
    assert!(user_skill.join("keep.txt").is_file());
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    assert_eq!(
        overview
            .candidates
            .iter()
            .find(|candidate| candidate.name == "export-source")
            .unwrap()
            .manifest_digest
            .as_deref(),
        Some(user_digest.as_str())
    );

    // Destination inside another configured (read-only) skill root.
    let token = h
        .service
        .path_selection()
        .issue_at(
            PathSelectionPurpose::SkillExport,
            &project.join(".engine/skills"),
            NOW,
        )
        .unwrap();
    assert!(
        h.service
            .export(
                Some(&project_text),
                &SkillExportRequest {
                    key: project_key.clone(),
                    destination_token: Some(token.token),
                    review_token: None,
                    acknowledge: false,
                },
                NOW,
            )
            .is_err()
    );
    assert!(
        !project
            .join(".engine/skills/project-export/export")
            .exists()
    );
    // The parent manager folders themselves are read-only too.
    for manager in [".engine", ".agents"] {
        let destination = project.join(manager).join("export");
        fs::create_dir_all(&destination).unwrap();
        let token = h
            .service
            .path_selection()
            .issue_at(PathSelectionPurpose::SkillExport, &destination, NOW)
            .unwrap();
        assert!(
            h.service
                .export(
                    Some(&project_text),
                    &SkillExportRequest {
                        key: project_key.clone(),
                        destination_token: Some(token.token),
                        review_token: None,
                        acknowledge: false,
                    },
                    NOW,
                )
                .is_err()
        );
        assert!(fs::read_dir(&destination).unwrap().next().is_none());
    }
    // A configured optional user root is also a read-only manager root.
    let optional = h.home.join(".claude/skills");
    write_skill(
        &optional,
        "optional-root-skill",
        "Optional root skill",
        "Body.",
    );
    let root_token = h
        .service
        .path_selection()
        .issue_scoped_at(
            PathSelectionPurpose::SkillRoot,
            &optional,
            SkillRootScope::User,
            NOW,
        )
        .unwrap();
    h.service
        .roots_update(
            Some(&project_text),
            SkillRootsUpdateRequest::Add {
                scope: SkillRootScope::User,
                selection_token: Some(root_token.token),
                suggestion_id: None,
            },
            NOW,
        )
        .unwrap();
    let destination = optional.join("export-inside-root");
    fs::create_dir_all(&destination).unwrap();
    let token = h
        .service
        .path_selection()
        .issue_at(PathSelectionPurpose::SkillExport, &destination, NOW)
        .unwrap();
    assert!(
        h.service
            .export(
                Some(&project_text),
                &SkillExportRequest {
                    key: user_key,
                    destination_token: Some(token.token),
                    review_token: None,
                    acknowledge: false,
                },
                NOW,
            )
            .is_err()
    );
    assert!(fs::read_dir(&destination).unwrap().next().is_none());
    assert_eq!(
        h.service
            .overview(Some(&project_text), NOW)
            .unwrap()
            .candidates
            .iter()
            .find(|candidate| candidate.name == "project-export")
            .unwrap()
            .manifest_digest
            .as_deref(),
        Some(project_digest.as_str())
    );
}

#[test]
fn export_rejects_destination_inside_tree_less_user_skill() {
    #[cfg(unix)]
    {
        let h = Harness::new();
        let broken = h.user_skills().join("tree-export");
        fs::create_dir_all(&broken).unwrap();
        fs::write(
            broken.join("SKILL.md"),
            skill_md("tree-export", "Tree export", "Body."),
        )
        .unwrap();
        fs::write(broken.join("keep.txt"), b"keep").unwrap();
        let outside = h.dir.path().join("outside-tree-export");
        fs::write(&outside, b"outside").unwrap();
        std::os::unix::fs::symlink(&outside, broken.join("link.txt")).unwrap();
        let overview = h.service.overview(None, NOW).unwrap();
        let candidate = overview
            .candidates
            .iter()
            .find(|candidate| candidate.name == "tree-export")
            .unwrap();
        assert!(candidate.manifest_digest.is_none());
        for destination in [broken.clone(), broken.join("inside-destination")] {
            if destination != broken {
                fs::create_dir_all(&destination).unwrap();
            }
            let token = h
                .service
                .path_selection()
                .issue_at(PathSelectionPurpose::SkillExport, &destination, NOW)
                .unwrap();
            assert!(
                h.service
                    .export(
                        None,
                        &SkillExportRequest {
                            key: candidate.key.clone(),
                            destination_token: Some(token.token),
                            review_token: None,
                            acknowledge: false,
                        },
                        NOW,
                    )
                    .is_err()
            );
            assert!(fs::read_dir(&destination).unwrap().all(|entry| {
                let entry = entry.unwrap();
                entry.file_name() == "keep.txt"
                    || entry.file_name() == "SKILL.md"
                    || entry.file_name() == "link.txt"
            }));
        }
        assert_eq!(fs::read(broken.join("keep.txt")).unwrap(), b"keep");
    }
}

#[test]
fn export_ack_rechecks_source_containment_after_symlink_retarget() {
    #[cfg(unix)]
    {
        let h = Harness::new();
        let target_a = h.dir.path().join("retarget-a");
        let target_b = h.dir.path().join("retarget-b");
        fs::create_dir_all(&target_a).unwrap();
        fs::create_dir_all(&target_b).unwrap();
        let content = skill_md("retarget-export", "Retarget export", "Body.");
        for target in [&target_a, &target_b] {
            fs::write(target.join("SKILL.md"), &content).unwrap();
            fs::write(target.join("keep.txt"), b"keep").unwrap();
        }
        let outside = h.dir.path().join("retarget-outside");
        fs::write(&outside, b"outside").unwrap();
        std::os::unix::fs::symlink(&outside, target_a.join("link.txt")).unwrap();
        std::os::unix::fs::symlink(&outside, target_b.join("link.txt")).unwrap();
        let destination = target_b.join("export-destination");
        fs::create_dir_all(&destination).unwrap();
        let link = h.user_skills().join("retarget-export");
        std::os::unix::fs::symlink(&target_a, &link).unwrap();
        let overview = h.service.overview(None, NOW).unwrap();
        let candidate = overview
            .candidates
            .iter()
            .find(|candidate| candidate.name == "retarget-export")
            .unwrap();
        assert!(candidate.manifest_digest.is_none());
        let token = h
            .service
            .path_selection()
            .issue_at(PathSelectionPurpose::SkillExport, &destination, NOW)
            .unwrap();
        let review = h
            .service
            .export(
                None,
                &SkillExportRequest {
                    key: candidate.key.clone(),
                    destination_token: Some(token.token),
                    review_token: None,
                    acknowledge: false,
                },
                NOW,
            )
            .unwrap();
        assert_eq!(review.status, SkillExportStatus::Review);
        let review_token = review.review_token.unwrap();
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&target_b, &link).unwrap();
        assert!(
            h.service
                .export(
                    None,
                    &SkillExportRequest {
                        key: candidate.key.clone(),
                        destination_token: None,
                        review_token: Some(review_token.clone()),
                        acknowledge: true,
                    },
                    NOW,
                )
                .is_err()
        );
        assert!(fs::read_dir(&destination).unwrap().next().is_none());
        assert!(!destination.join("retarget-export").exists());
        assert!(
            h.service
                .export(
                    None,
                    &SkillExportRequest {
                        key: candidate.key.clone(),
                        destination_token: None,
                        review_token: Some(review_token),
                        acknowledge: true,
                    },
                    NOW,
                )
                .is_err()
        );
    }
}

#[test]
fn overview_and_reload_sweep_expired_staging_and_selection_tokens() {
    let h = Harness::new();
    let source = h.dir.path().join("sweep-source");
    write_skill(&source, "sweep-skill", "Sweep skill", "Body.");
    for use_reload in [false, true] {
        let source_token = h
            .service
            .path_selection()
            .issue_at(PathSelectionPurpose::SkillImport, &source, NOW)
            .unwrap();
        let preview = h
            .service
            .import_preview(None, &source_token.token, SkillImportDestination::User, NOW)
            .unwrap();
        let selection = h
            .service
            .path_selection()
            .issue_at(PathSelectionPurpose::SkillExport, h.dir.path(), NOW)
            .unwrap();
        assert_eq!(h.service.staging_counts().staged_previews, 1);
        assert_eq!(h.service.staging_counts().staged_tokens, 1);
        assert_eq!(h.service.path_selection().token_count(), 1);
        let future = NOW + engine::SKILL_TOKEN_TTL_MS + 1;
        if use_reload {
            h.service.reload(None, future).unwrap();
        } else {
            h.service.overview(None, future).unwrap();
        }
        assert_eq!(h.service.staging_counts().staged_previews, 0);
        assert_eq!(h.service.staging_counts().staged_tokens, 0);
        assert_eq!(h.service.path_selection().token_count(), 0);
        assert!(
            h.service
                .import(
                    None,
                    &preview.review_token,
                    &preview.manifest_digest,
                    SkillImportDestination::User,
                    future,
                )
                .is_err()
        );
        assert!(
            h.service
                .path_selection()
                .consume_at(&selection.token, PathSelectionPurpose::SkillExport, future)
                .is_err()
        );
    }
}

#[test]
fn skill_staging_orphans_are_cleaned_by_lazy_and_startup_sweeps() {
    let h = Harness::new();
    let base = h.data.join("import-staging").join("skills");
    let old = base.join("orphan-old/tree");
    let fresh = base.join("orphan-fresh/tree");
    fs::create_dir_all(&old).unwrap();
    fs::create_dir_all(&fresh).unwrap();
    fs::write(old.join("file.txt"), b"old").unwrap();
    fs::write(fresh.join("file.txt"), b"fresh").unwrap();
    let now = actual_now_ms();
    set_old_mtime(&base.join("orphan-old"));
    let registry = engine::SkillTokenRegistry::new(&h.data);
    assert!(registry.sweep(now).unwrap() >= 1);
    assert!(!base.join("orphan-old").exists());
    assert!(base.join("orphan-fresh").exists());
    assert!(registry.sweep_startup(now).unwrap() >= 1);
    assert!(!base.join("orphan-fresh").exists());
}

#[test]
fn bundled_set_enabled_uses_package_trust_without_preference_or_pin() {
    let bundled = tempfile::tempdir().unwrap().path().join("bundled-nopin");
    fs::create_dir_all(&bundled).unwrap();
    write_skill(&bundled, "bundled-nopin", "Bundled nopin", "Body.");
    let h = Harness::new_bundled(bundled);
    let overview = h.service.overview(None, NOW).unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "bundled-nopin")
        .unwrap();
    assert!(candidate.enabled);
    assert!(candidate.trusted);
    assert!(!candidate.pinned);
    let key = candidate.key.clone();
    let digest = candidate.manifest_digest.clone().unwrap();
    assert!(h.store.skill_preferences().unwrap().is_empty());

    // Enabling an already package-trusted bundled skill is a no-op.
    let overview = h
        .service
        .set_enabled(None, &key, true, Some(&digest), NOW)
        .unwrap();
    assert!(
        overview
            .candidates
            .iter()
            .find(|candidate| candidate.key == key)
            .unwrap()
            .enabled
    );
    assert!(h.store.skill_preferences().unwrap().is_empty());

    let overview = h
        .service
        .set_enabled(None, &key, false, Some(&digest), NOW)
        .unwrap();
    let disabled = overview
        .candidates
        .iter()
        .find(|candidate| candidate.key == key)
        .unwrap();
    assert!(!disabled.enabled);
    assert!(disabled.trusted);
    assert!(!disabled.pinned);
    let rows = h.store.skill_preferences().unwrap();
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].enabled);
    assert!(rows[0].manifest_digest.is_none());
    assert!(rows[0].pinned_at_ms.is_none());

    let overview = h
        .service
        .set_enabled(None, &key, true, Some(&digest), NOW)
        .unwrap();
    let enabled = overview
        .candidates
        .iter()
        .find(|candidate| candidate.key == key)
        .unwrap();
    assert!(enabled.enabled);
    assert!(enabled.trusted);
    assert!(!enabled.pinned);
    assert!(h.store.skill_preferences().unwrap().is_empty());

    let overview = h
        .service
        .trust_current(
            None,
            &[SkillTrustCurrentEntry {
                key: key.clone(),
                manifest_digest: digest,
            }],
            NOW,
        )
        .unwrap();
    assert!(
        overview
            .candidates
            .iter()
            .find(|candidate| candidate.key == key)
            .unwrap()
            .trusted
    );
    assert!(h.store.skill_preferences().unwrap().is_empty());
}

#[test]
fn project_optional_root_outside_picker_is_refused() {
    let h = Harness::new();
    let project = h.project("project");
    let outside = h.dir.path().join("outside-root");
    fs::create_dir_all(&outside).unwrap();
    let token = h
        .service
        .path_selection()
        .issue_scoped_at(
            PathSelectionPurpose::SkillRoot,
            &outside,
            SkillRootScope::Project,
            NOW,
        )
        .unwrap();
    assert!(
        h.service
            .roots_update(
                Some(&project_str(&project)),
                SkillRootsUpdateRequest::Add {
                    scope: SkillRootScope::Project,
                    selection_token: Some(token.token),
                    suggestion_id: None,
                },
                NOW,
            )
            .is_err()
    );
    assert!(h.store.skill_roots().unwrap().is_empty());
}

#[test]
fn suggestion_ids_and_root_tokens_are_bound_to_project_and_scope() {
    let h = Harness::new();
    let project_a = h.project("a");
    let project_b = h.project("b");
    let project_a_text = project_str(&project_a);
    let project_b_text = project_str(&project_b);
    write_skill(
        &project_a.join(".claude/skills"),
        "suggest-a",
        "Suggest A",
        "Body.",
    );
    write_skill(
        &project_b.join(".claude/skills"),
        "suggest-b",
        "Suggest B",
        "Body.",
    );
    let overview_a = h.service.overview(Some(&project_a_text), NOW).unwrap();
    let overview_b = h.service.overview(Some(&project_b_text), NOW).unwrap();
    let suggestion_a = overview_a
        .root_suggestions
        .iter()
        .find(|suggestion| suggestion.path == ".claude/skills")
        .unwrap()
        .id
        .clone();
    let suggestion_b = overview_b
        .root_suggestions
        .iter()
        .find(|suggestion| suggestion.path == ".claude/skills")
        .unwrap()
        .id
        .clone();
    assert_ne!(suggestion_a, suggestion_b);
    assert!(
        h.service
            .roots_update(
                Some(&project_b_text),
                SkillRootsUpdateRequest::Add {
                    scope: SkillRootScope::Project,
                    selection_token: None,
                    suggestion_id: Some(suggestion_a.clone()),
                },
                NOW,
            )
            .is_err()
    );
    assert!(
        h.service
            .roots_update(
                Some(&project_a_text),
                SkillRootsUpdateRequest::Add {
                    scope: SkillRootScope::User,
                    selection_token: None,
                    suggestion_id: Some(suggestion_a.clone()),
                },
                NOW,
            )
            .is_err()
    );
    let added = h
        .service
        .roots_update(
            Some(&project_a_text),
            SkillRootsUpdateRequest::Add {
                scope: SkillRootScope::Project,
                selection_token: None,
                suggestion_id: Some(suggestion_a),
            },
            NOW,
        )
        .unwrap();
    assert!(added.roots.iter().any(|root| root.path == ".claude/skills"));

    let optional = project_b.join("custom/skills");
    write_skill(&optional, "scoped-root", "Scoped root", "Body.");
    let token = h
        .service
        .path_selection()
        .issue_scoped_at(
            PathSelectionPurpose::SkillRoot,
            &optional,
            SkillRootScope::Project,
            NOW,
        )
        .unwrap();
    assert!(
        h.service
            .roots_update(
                Some(&project_b_text),
                SkillRootsUpdateRequest::Add {
                    scope: SkillRootScope::User,
                    selection_token: Some(token.token.clone()),
                    suggestion_id: None,
                },
                NOW,
            )
            .is_err()
    );
    // The wrong-scope attempt did not consume the token.
    assert!(
        h.service
            .roots_update(
                Some(&project_b_text),
                SkillRootsUpdateRequest::Add {
                    scope: SkillRootScope::Project,
                    selection_token: Some(token.token),
                    suggestion_id: None,
                },
                NOW,
            )
            .is_ok()
    );
    // A token issued for a folder under project A cannot configure project B.
    let token = h
        .service
        .path_selection()
        .issue_scoped_at(
            PathSelectionPurpose::SkillRoot,
            &project_a.join(".claude/skills"),
            SkillRootScope::Project,
            NOW,
        )
        .unwrap();
    assert!(
        h.service
            .roots_update(
                Some(&project_b_text),
                SkillRootsUpdateRequest::Add {
                    scope: SkillRootScope::Project,
                    selection_token: Some(token.token),
                    suggestion_id: None,
                },
                NOW,
            )
            .is_err()
    );
}

#[test]
fn root_add_rejects_symlink_aliases_of_defaults_and_existing_roots() {
    #[cfg(unix)]
    {
        let h = Harness::new();
        let project = h.project("project");
        let project_text = project_str(&project);
        write_skill(
            &project.join(".engine/skills"),
            "default-skill",
            "Default skill",
            "Body.",
        );
        let claude = project.join(".claude/skills");
        fs::create_dir_all(claude.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(project.join(".engine/skills"), &claude).unwrap();
        let overview = h.service.overview(Some(&project_text), NOW).unwrap();
        let suggestion = overview
            .root_suggestions
            .iter()
            .find(|suggestion| suggestion.path == ".claude/skills")
            .unwrap()
            .id
            .clone();
        assert!(
            h.service
                .roots_update(
                    Some(&project_text),
                    SkillRootsUpdateRequest::Add {
                        scope: SkillRootScope::Project,
                        selection_token: None,
                        suggestion_id: Some(suggestion),
                    },
                    NOW,
                )
                .is_err()
        );
        assert!(h.store.skill_roots().unwrap().is_empty());
        let overview = h.service.overview(Some(&project_text), NOW).unwrap();
        assert_eq!(
            overview
                .candidates
                .iter()
                .filter(|candidate| candidate.name == "default-skill")
                .count(),
            1
        );

        let dsh = project.join(".dsh/skills");
        fs::create_dir_all(dsh.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(project.join(".engine/skills"), &dsh).unwrap();
        let token = h
            .service
            .path_selection()
            .issue_scoped_at(
                PathSelectionPurpose::SkillRoot,
                &dsh,
                SkillRootScope::Project,
                NOW,
            )
            .unwrap();
        assert!(
            h.service
                .roots_update(
                    Some(&project_text),
                    SkillRootsUpdateRequest::Add {
                        scope: SkillRootScope::Project,
                        selection_token: Some(token.token),
                        suggestion_id: None,
                    },
                    NOW,
                )
                .is_err()
        );
        assert!(h.store.skill_roots().unwrap().is_empty());

        let custom = project.join("custom/skills");
        write_skill(&custom, "custom-skill", "Custom skill", "Body.");
        let token = h
            .service
            .path_selection()
            .issue_scoped_at(
                PathSelectionPurpose::SkillRoot,
                &custom,
                SkillRootScope::Project,
                NOW,
            )
            .unwrap();
        h.service
            .roots_update(
                Some(&project_text),
                SkillRootsUpdateRequest::Add {
                    scope: SkillRootScope::Project,
                    selection_token: Some(token.token),
                    suggestion_id: None,
                },
                NOW,
            )
            .unwrap();
        let alias = project.join("custom2/skills");
        fs::create_dir_all(alias.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&custom, &alias).unwrap();
        let token = h
            .service
            .path_selection()
            .issue_scoped_at(
                PathSelectionPurpose::SkillRoot,
                &alias,
                SkillRootScope::Project,
                NOW,
            )
            .unwrap();
        assert!(
            h.service
                .roots_update(
                    Some(&project_text),
                    SkillRootsUpdateRequest::Add {
                        scope: SkillRootScope::Project,
                        selection_token: Some(token.token),
                        suggestion_id: None,
                    },
                    NOW,
                )
                .is_err()
        );
        assert_eq!(h.store.skill_roots().unwrap().len(), 1);

        fs::create_dir_all(h.user_skills()).unwrap();
        let user_alias = h.home.join(".claude/skills");
        fs::create_dir_all(user_alias.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(h.user_skills(), &user_alias).unwrap();
        let overview = h.service.overview(Some(&project_text), NOW).unwrap();
        let user_suggestion = overview
            .root_suggestions
            .iter()
            .find(|suggestion| {
                suggestion.scope == SkillRootScope::User
                    && suggestion.path.ends_with(".claude/skills")
            })
            .unwrap()
            .id
            .clone();
        assert!(
            h.service
                .roots_update(
                    Some(&project_text),
                    SkillRootsUpdateRequest::Add {
                        scope: SkillRootScope::User,
                        selection_token: None,
                        suggestion_id: Some(user_suggestion),
                    },
                    NOW,
                )
                .is_err()
        );
        let token = h
            .service
            .path_selection()
            .issue_scoped_at(
                PathSelectionPurpose::SkillRoot,
                &user_alias,
                SkillRootScope::User,
                NOW,
            )
            .unwrap();
        assert!(
            h.service
                .roots_update(
                    Some(&project_text),
                    SkillRootsUpdateRequest::Add {
                        scope: SkillRootScope::User,
                        selection_token: Some(token.token),
                        suggestion_id: None,
                    },
                    NOW,
                )
                .is_err()
        );
        assert_eq!(h.store.skill_roots().unwrap().len(), 1);
    }
}

#[test]
fn default_cross_client_roots_are_scanned() {
    let h = Harness::new();
    let project = h.project("project");
    let project_text = project_str(&project);
    write_skill(
        &project.join(".agents/skills"),
        "project-cross",
        "Project cross",
        "Body.",
    );
    write_skill(
        &h.home.join(".agents/skills"),
        "user-cross",
        "User cross",
        "Body.",
    );
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    let project_candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "project-cross")
        .unwrap();
    assert_eq!(
        project_candidate.scope,
        engine::SkillScope::ProjectCrossClient
    );
    let user_candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "user-cross")
        .unwrap();
    assert_eq!(user_candidate.scope, engine::SkillScope::UserCrossClient);
    let project_root = overview
        .roots
        .iter()
        .find(|root| root.id == "default-project-cross-client")
        .unwrap();
    assert!(project_root.available);
    assert_eq!(project_root.skill_count, 1);
    let user_root = overview
        .roots
        .iter()
        .find(|root| root.id == "default-user-cross-client")
        .unwrap();
    assert!(user_root.available);
    assert_eq!(user_root.skill_count, 1);
}

#[test]
fn explicit_all_scope_precedence_is_enforced_end_to_end() {
    let bundled_holder = tempfile::tempdir().unwrap();
    let bundled = bundled_holder.path().join("bundled-precedence");
    fs::create_dir_all(&bundled).unwrap();
    let h = Harness::new_bundled(bundled.clone());
    let project = h.project("project");
    let project_text = project_str(&project);
    for scope in [
        engine::SkillScope::ProjectNative,
        engine::SkillScope::ProjectCrossClient,
        engine::SkillScope::ProjectOptional,
        engine::SkillScope::UserNative,
        engine::SkillScope::UserCrossClient,
        engine::SkillScope::UserOptional,
        engine::SkillScope::Bundled,
    ] {
        let root = match scope {
            engine::SkillScope::ProjectNative => project.join(".engine/skills"),
            engine::SkillScope::ProjectCrossClient => project.join(".agents/skills"),
            engine::SkillScope::ProjectOptional => project.join("custom/skills"),
            engine::SkillScope::UserNative => h.user_skills(),
            engine::SkillScope::UserCrossClient => h.home.join(".agents/skills"),
            engine::SkillScope::UserOptional => h.home.join(".claude/skills"),
            engine::SkillScope::Bundled => bundled.clone(),
        };
        write_skill(&root, "precedence", "Precedence skill", "Body.");
    }
    let project_token = h
        .service
        .path_selection()
        .issue_scoped_at(
            PathSelectionPurpose::SkillRoot,
            &project.join("custom/skills"),
            SkillRootScope::Project,
            NOW,
        )
        .unwrap();
    h.service
        .roots_update(
            Some(&project_text),
            SkillRootsUpdateRequest::Add {
                scope: SkillRootScope::Project,
                selection_token: Some(project_token.token),
                suggestion_id: None,
            },
            NOW,
        )
        .unwrap();
    let user_token = h
        .service
        .path_selection()
        .issue_scoped_at(
            PathSelectionPurpose::SkillRoot,
            &h.home.join(".claude/skills"),
            SkillRootScope::User,
            NOW,
        )
        .unwrap();
    h.service
        .roots_update(
            Some(&project_text),
            SkillRootsUpdateRequest::Add {
                scope: SkillRootScope::User,
                selection_token: Some(user_token.token),
                suggestion_id: None,
            },
            NOW,
        )
        .unwrap();
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    let scopes = [
        engine::SkillScope::ProjectNative,
        engine::SkillScope::ProjectCrossClient,
        engine::SkillScope::ProjectOptional,
        engine::SkillScope::UserNative,
        engine::SkillScope::UserCrossClient,
        engine::SkillScope::UserOptional,
        engine::SkillScope::Bundled,
    ];
    let keys: Vec<String> = scopes
        .iter()
        .map(|scope| candidate_by_scope(&overview, *scope).key.clone())
        .collect();
    for scope in &scopes[..6] {
        let key = candidate_by_scope(&overview, *scope).key.clone();
        enable_skill(&h, Some(&project_text), &key);
    }
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    for (index, scope) in scopes.iter().enumerate() {
        let candidate = candidate_by_scope(&overview, *scope);
        assert_eq!(candidate.key, keys[index]);
        if index == 0 {
            assert!(candidate.winner);
            assert_eq!(candidate.status, engine::SkillCandidateStatus::Active);
        } else {
            assert!(candidate.shadowed);
            assert_eq!(candidate.shadowed_by_key.as_deref(), Some(keys[0].as_str()));
            assert_eq!(candidate.status, engine::SkillCandidateStatus::Shadowed);
        }
    }
    assert_eq!(overview.model_catalog.len(), 1);
    assert_eq!(overview.model_catalog[0].key, keys[0]);
    for winner_index in 0..scopes.len() - 1 {
        let winner = candidate_by_scope(&overview, scopes[winner_index]);
        let key = winner.key.clone();
        let digest = winner.manifest_digest.clone().unwrap();
        let overview = h
            .service
            .set_enabled(Some(&project_text), &key, false, Some(&digest), NOW)
            .unwrap();
        let next = candidate_by_scope(&overview, scopes[winner_index + 1]);
        assert!(
            next.winner,
            "{} should win after {} is disabled",
            scopes[winner_index + 1].as_str(),
            scopes[winner_index].as_str()
        );
        assert_eq!(next.status, engine::SkillCandidateStatus::Active);
        assert_eq!(overview.model_catalog.len(), 1);
        assert_eq!(overview.model_catalog[0].key, next.key);
    }
}

#[test]
fn restrictive_invocation_metadata_filters_without_fallthrough() {
    let h = Harness::new();
    let project = h.project("project");
    let project_text = project_str(&project);
    fs::create_dir_all(h.user_skills().join("model-hidden")).unwrap();
    fs::write(
        h.user_skills().join("model-hidden/SKILL.md"),
        "---\nname: model-hidden\ndescription: Model hidden\ndisable-model-invocation: true\n---\nBody.",
    )
    .unwrap();
    fs::create_dir_all(h.user_skills().join("user-hidden")).unwrap();
    fs::write(
        h.user_skills().join("user-hidden/SKILL.md"),
        "---\nname: user-hidden\ndescription: User hidden\nuser-invocable: false\n---\nBody.",
    )
    .unwrap();
    fs::create_dir_all(project.join(".engine/skills/hidden-model")).unwrap();
    fs::write(
        project.join(".engine/skills/hidden-model/SKILL.md"),
        "---\nname: hidden-model\ndescription: Hidden model\ndisable-model-invocation: true\n---\nBody.",
    )
    .unwrap();
    write_skill(&h.user_skills(), "hidden-model", "Visible lower", "Body.");
    fs::create_dir_all(project.join(".engine/skills/hidden-user")).unwrap();
    fs::write(
        project.join(".engine/skills/hidden-user/SKILL.md"),
        "---\nname: hidden-user\ndescription: Hidden user\nuser-invocable: false\n---\nBody.",
    )
    .unwrap();
    write_skill(&h.user_skills(), "hidden-user", "Visible lower", "Body.");
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    let keys: Vec<String> = overview
        .candidates
        .iter()
        .filter(|candidate| {
            matches!(
                candidate.name.as_str(),
                "model-hidden" | "user-hidden" | "hidden-model" | "hidden-user"
            )
        })
        .map(|candidate| candidate.key.clone())
        .collect();
    for key in keys {
        enable_skill(&h, Some(&project_text), &key);
    }
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    let model_hidden = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "model-hidden")
        .unwrap();
    assert!(!model_hidden.invocation.model_invocable);
    assert!(model_hidden.invocation.user_invocable);
    assert!(!model_hidden.model_exposed);
    assert!(model_hidden.user_selectable);
    assert!(
        !overview
            .model_catalog
            .iter()
            .any(|entry| entry.name == "model-hidden")
    );
    assert!(
        overview
            .user_choices
            .iter()
            .any(|choice| choice.name == "model-hidden")
    );

    let user_hidden = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "user-hidden")
        .unwrap();
    assert!(user_hidden.invocation.model_invocable);
    assert!(!user_hidden.invocation.user_invocable);
    assert!(user_hidden.model_exposed);
    assert!(!user_hidden.user_selectable);
    assert!(
        overview
            .model_catalog
            .iter()
            .any(|entry| entry.name == "user-hidden")
    );
    assert!(
        !overview
            .user_choices
            .iter()
            .any(|choice| choice.name == "user-hidden")
    );

    // The higher model-hidden winner does not fall through to the lower
    // normal user skill.
    let hidden_model_project = overview
        .candidates
        .iter()
        .find(|candidate| {
            candidate.name == "hidden-model" && candidate.scope == engine::SkillScope::ProjectNative
        })
        .unwrap();
    let hidden_model_user = overview
        .candidates
        .iter()
        .find(|candidate| {
            candidate.name == "hidden-model" && candidate.scope == engine::SkillScope::UserNative
        })
        .unwrap();
    assert!(hidden_model_project.winner);
    assert!(hidden_model_user.shadowed);
    assert!(!hidden_model_project.model_exposed);
    assert!(
        !overview
            .model_catalog
            .iter()
            .any(|entry| entry.name == "hidden-model")
    );
    assert!(
        overview
            .user_choices
            .iter()
            .any(|choice| choice.key == hidden_model_project.key)
    );

    // The higher user-hidden winner does not fall through to the lower normal
    // user skill's picker entry.
    let hidden_user_project = overview
        .candidates
        .iter()
        .find(|candidate| {
            candidate.name == "hidden-user" && candidate.scope == engine::SkillScope::ProjectNative
        })
        .unwrap();
    let hidden_user_user = overview
        .candidates
        .iter()
        .find(|candidate| {
            candidate.name == "hidden-user" && candidate.scope == engine::SkillScope::UserNative
        })
        .unwrap();
    assert!(hidden_user_project.winner);
    assert!(hidden_user_user.shadowed);
    assert!(hidden_user_project.model_exposed);
    assert!(
        overview
            .model_catalog
            .iter()
            .any(|entry| entry.key == hidden_user_project.key)
    );
    assert!(
        !overview
            .user_choices
            .iter()
            .any(|choice| choice.name == "hidden-user")
    );
}

#[test]
fn import_uses_staged_bytes_after_the_source_is_removed() {
    let h = Harness::new();
    let source = h.dir.path().join("staged-source");
    write_skill(&source, "staged-source", "Staged source", "Original body.");
    fs::write(source.join("staged-source/keep.txt"), b"staged keep").unwrap();
    let preview = preview_import(&h, None, &source, SkillImportDestination::User);
    assert!(preview.can_import);
    fs::remove_dir_all(&source).unwrap();
    let overview = h
        .service
        .import(
            None,
            &preview.review_token,
            &preview.manifest_digest,
            SkillImportDestination::User,
            NOW,
        )
        .unwrap();
    assert!(
        overview
            .candidates
            .iter()
            .any(|candidate| candidate.name == "staged-source")
    );
    let installed = h.user_skills().join("staged-source");
    assert_eq!(
        fs::read_to_string(installed.join("SKILL.md")).unwrap(),
        skill_md("staged-source", "Staged source", "Original body.")
    );
    assert_eq!(
        fs::read(installed.join("keep.txt")).unwrap(),
        b"staged keep"
    );
    assert!(!source.exists());
}

#[test]
fn import_preview_is_bound_to_its_project() {
    let h = Harness::new();
    let project_a = h.project("project-a");
    let project_b = h.project("project-b");
    let project_a_text = project_str(&project_a);
    let project_b_text = project_str(&project_b);
    let source = h.dir.path().join("bound-import");
    write_skill(&source, "bound-import", "Bound import", "Body.");
    let preview = preview_import(
        &h,
        Some(&project_a_text),
        &source,
        SkillImportDestination::Project,
    );
    assert!(preview.can_import);
    assert!(
        h.service
            .import(
                Some(&project_b_text),
                &preview.review_token,
                &preview.manifest_digest,
                SkillImportDestination::Project,
                NOW,
            )
            .is_err()
    );
    assert!(!project_b.join(".agents/skills/bound-import").exists());
    assert_eq!(h.service.staging_counts().staged_previews, 0);
    assert_eq!(h.service.staging_counts().staged_tokens, 0);
    // The failed attempt consumed the one-use review token.
    assert!(
        h.service
            .import(
                Some(&project_a_text),
                &preview.review_token,
                &preview.manifest_digest,
                SkillImportDestination::Project,
                NOW,
            )
            .is_err()
    );
    assert!(!project_a.join(".agents/skills/bound-import").exists());
}

#[test]
fn import_discovery_stops_at_depth_six() {
    let h = Harness::new();
    let source = h.dir.path().join("depth-source");
    write_skill(
        &source.join("d1/d2/d3/d4/d5"),
        "skill-six",
        "Depth six",
        "Body.",
    );
    write_skill(
        &source.join("e1/e2/e3/e4/e5/e6"),
        "skill-seven",
        "Depth seven",
        "Body.",
    );
    let preview = preview_import(&h, None, &source, SkillImportDestination::User);
    assert!(preview.can_import);
    assert_eq!(preview.candidates.len(), 1);
    assert_eq!(preview.candidates[0].name, "skill-six");
    assert_eq!(
        preview.candidates[0].relative_path,
        "d1/d2/d3/d4/d5/skill-six"
    );
}

#[test]
fn import_discovery_reports_the_directory_limit() {
    let h = Harness::new();
    let source = h.dir.path().join("many-source");
    fs::create_dir_all(&source).unwrap();
    for index in 0..2_001 {
        fs::create_dir(source.join(format!("dir-{index:04}"))).unwrap();
    }
    let preview = preview_import(&h, None, &source, SkillImportDestination::User);
    assert!(!preview.can_import);
    assert!(
        preview
            .findings
            .iter()
            .any(|finding| finding.code == "scan_limit")
    );
    assert!(preview.candidates.is_empty());
}

#[test]
fn import_blocks_interior_symlink_path_escape() {
    #[cfg(unix)]
    {
        let h = Harness::new();
        let source = h.dir.path().join("escape-source");
        let skill = write_skill(&source, "escape-import", "Escape import", "Body.");
        let outside = h.dir.path().join("escape-import-outside");
        fs::write(&outside, b"outside").unwrap();
        std::os::unix::fs::symlink(&outside, skill.join("link.txt")).unwrap();
        let preview = preview_import(&h, None, &source, SkillImportDestination::User);
        assert!(!preview.can_import);
        assert_eq!(preview.candidates.len(), 1);
        assert!(!preview.candidates[0].loadable);
        assert!(
            preview.candidates[0]
                .findings
                .iter()
                .any(|finding| finding.kind == engine::SkillFindingKind::Symlink)
        );
    }
}

#[test]
fn engine_skill_commands_derive_the_active_project_and_switch_overview() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        fs::create_dir_all(&data).unwrap();
        let project_a = dir.path().join("project-a");
        let project_b = dir.path().join("project-b");
        fs::create_dir_all(&project_a).unwrap();
        fs::create_dir_all(&project_b).unwrap();
        write_skill(
            &project_a.join(".engine/skills"),
            "engine-a",
            "Engine A",
            "Body.",
        );
        write_skill(
            &project_b.join(".engine/skills"),
            "engine-b",
            "Engine B",
            "Body.",
        );
        let outside = dir.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        let orphan = data.join("import-staging/skills/orphan-startup");
        fs::create_dir_all(orphan.join("tree")).unwrap();
        fs::write(orphan.join("tree/file.txt"), b"orphan").unwrap();
        let engine = Engine::new(&data).unwrap();
        assert!(
            !orphan.exists(),
            "Engine construction must sweep orphan skill staging"
        );
        engine.open_project(&project_a).await.unwrap();
        let overview = engine.skills_overview().await.unwrap();
        assert_eq!(
            overview.project_root.as_deref(),
            Some(project_a.canonicalize().unwrap().to_string_lossy().as_ref())
        );
        assert!(
            overview
                .candidates
                .iter()
                .any(|candidate| candidate.name == "engine-a")
        );
        assert!(
            !overview
                .candidates
                .iter()
                .any(|candidate| candidate.name == "engine-b")
        );
        assert!(
            engine
                .issue_skill_root_selection(SkillRootScope::Project, outside)
                .await
                .is_err()
        );
        let inside = project_a.join("custom/skills");
        fs::create_dir_all(&inside).unwrap();
        assert!(
            engine
                .issue_skill_root_selection(SkillRootScope::Project, inside)
                .await
                .is_ok()
        );

        engine.open_project(&project_b).await.unwrap();
        let overview = engine.skills_overview().await.unwrap();
        assert_eq!(
            overview.project_root.as_deref(),
            Some(project_b.canonicalize().unwrap().to_string_lossy().as_ref())
        );
        assert!(
            overview
                .candidates
                .iter()
                .any(|candidate| candidate.name == "engine-b")
        );
        assert!(
            !overview
                .candidates
                .iter()
                .any(|candidate| candidate.name == "engine-a")
        );
        drop(engine);
    });
    runtime.shutdown_timeout(Duration::from_secs(1));
}

#[test]
fn reserved_temp_prefix_is_not_a_candidate_resource_or_export() {
    let h = Harness::new();
    let phantom = h.user_skills().join(".elucid-create-phantom");
    fs::create_dir_all(&phantom).unwrap();
    fs::write(
        phantom.join("SKILL.md"),
        skill_md(".elucid-create-phantom", "Phantom", "Body."),
    )
    .unwrap();
    let phantom_import = h.user_skills().join(".elucid-import-phantom");
    fs::create_dir_all(&phantom_import).unwrap();
    fs::write(
        phantom_import.join("SKILL.md"),
        skill_md(".elucid-import-phantom", "Phantom import", "Body."),
    )
    .unwrap();
    let real = write_skill(&h.user_skills(), "temp-residue", "Temp residue", "Body.");
    fs::write(real.join("keep.txt"), b"keep").unwrap();
    fs::write(
        real.join(".elucid-skill-write-abc.tmp"),
        "sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789",
    )
    .unwrap();
    let overview = h.service.overview(None, NOW).unwrap();
    assert!(
        !overview
            .candidates
            .iter()
            .any(|candidate| candidate.name.contains(".elucid-create"))
    );
    assert!(
        !overview
            .candidates
            .iter()
            .any(|candidate| candidate.name.contains(".elucid-import"))
    );
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "temp-residue")
        .unwrap();
    assert_eq!(candidate.resource_count, 1);
    assert!(!candidate.secret_findings);
    let destination = h.dir.path().join("temp-residue-export");
    let (review, _) = export_preflight(&h, None, &candidate.key, &destination);
    let exported = confirm_export(
        &h,
        None,
        &candidate.key,
        review.review_token.as_deref().unwrap(),
    );
    assert_eq!(exported.status, SkillExportStatus::Exported);
    assert!(destination.join("temp-residue/SKILL.md").is_file());
    assert!(destination.join("temp-residue/keep.txt").is_file());
    assert!(
        !destination
            .join("temp-residue/.elucid-skill-write-abc.tmp")
            .exists()
    );
}

#[test]
#[cfg(unix)]
fn export_review_rejects_destination_inside_source_outside_configured_roots() {
    let h = Harness::new();
    let target = h.dir.path().join("isolated-target");
    fs::create_dir_all(&target).unwrap();
    fs::write(
        target.join("SKILL.md"),
        skill_md("linked-source", "Linked source", "Body."),
    )
    .unwrap();
    fs::write(target.join("keep.txt"), b"keep").unwrap();
    assert!(!target.starts_with(h.data.canonicalize().unwrap()));
    assert!(!target.starts_with(h.home.canonicalize().unwrap()));
    fs::create_dir_all(h.user_skills()).unwrap();
    std::os::unix::fs::symlink(&target, h.user_skills().join("linked-source")).unwrap();
    let overview = h.service.overview(None, NOW).unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "linked-source")
        .unwrap();
    assert!(candidate.manifest_digest.is_some());
    assert_eq!(
        candidate.base_directory,
        target.canonicalize().unwrap().to_string_lossy()
    );
    let destination = target.join("inside-source");
    fs::create_dir_all(&destination).unwrap();
    let token = h
        .service
        .path_selection()
        .issue_at(PathSelectionPurpose::SkillExport, &destination, NOW)
        .unwrap();
    let error = h
        .service
        .export(
            None,
            &SkillExportRequest {
                key: candidate.key.clone(),
                destination_token: Some(token.token),
                review_token: None,
                acknowledge: false,
            },
            NOW,
        )
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("skill folder or a folder inside it"),
        "{error}"
    );
    assert!(fs::read_dir(&destination).unwrap().next().is_none());
}

#[test]
fn export_ack_refuses_after_tree_backed_source_content_changes() {
    let h = Harness::new();
    let directory = write_skill(&h.user_skills(), "export-change", "Export change", "Body.");
    fs::write(directory.join("keep.txt"), b"keep").unwrap();
    let overview = h.service.overview(None, NOW).unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "export-change")
        .unwrap();
    assert!(candidate.manifest_digest.is_some());
    let key = candidate.key.clone();
    let destination = h.dir.path().join("export-change-destination");
    let (review, _) = export_preflight(&h, None, &key, &destination);
    assert_eq!(review.status, SkillExportStatus::Review);
    fs::write(
        directory.join("SKILL.md"),
        skill_md("export-change", "Export change", "Changed body."),
    )
    .unwrap();
    let error = h
        .service
        .export(
            None,
            &SkillExportRequest {
                key: key.clone(),
                destination_token: None,
                review_token: review.review_token.clone(),
                acknowledge: true,
            },
            NOW,
        )
        .unwrap_err();
    assert!(
        error.to_string().contains("changed after export review"),
        "{error}"
    );
    assert!(!destination.join("export-change").exists());
    // The acknowledgement consumed the one-use review token.
    assert!(
        h.service
            .export(
                None,
                &SkillExportRequest {
                    key,
                    destination_token: None,
                    review_token: review.review_token,
                    acknowledge: true,
                },
                NOW,
            )
            .is_err()
    );
}

#[test]
fn reserved_temp_prefix_is_excluded_from_import_discovery_and_optional_root_preallocation() {
    let h = Harness::new();
    let source = h.dir.path().join("temp-import-source");
    write_skill(&source, "temp-import-real", "Temp import real", "Body.");
    for phantom in [".elucid-create-phantom", ".elucid-import-phantom"] {
        let directory = source.join(phantom);
        fs::create_dir_all(&directory).unwrap();
        fs::write(
            directory.join("SKILL.md"),
            skill_md(phantom, "Phantom", "Body."),
        )
        .unwrap();
    }
    let preview = preview_import(&h, None, &source, SkillImportDestination::User);
    assert!(preview.can_import);
    assert_eq!(preview.candidates.len(), 1);
    assert_eq!(preview.candidates[0].name, "temp-import-real");
    assert!(
        !preview
            .candidates
            .iter()
            .any(|candidate| candidate.name.contains(".elucid"))
    );

    let optional = h.home.join(".claude/skills");
    write_skill(&optional, "temp-root-real", "Temp root real", "Body.");
    for phantom in [".elucid-create-phantom", ".elucid-import-phantom"] {
        let directory = optional.join(phantom);
        fs::create_dir_all(&directory).unwrap();
        fs::write(
            directory.join("SKILL.md"),
            skill_md(phantom, "Phantom", "Body."),
        )
        .unwrap();
    }
    let token = h
        .service
        .path_selection()
        .issue_scoped_at(
            PathSelectionPurpose::SkillRoot,
            &optional,
            SkillRootScope::User,
            NOW,
        )
        .unwrap();
    let overview = h
        .service
        .roots_update(
            None,
            SkillRootsUpdateRequest::Add {
                scope: SkillRootScope::User,
                selection_token: Some(token.token),
                suggestion_id: None,
            },
            NOW,
        )
        .unwrap();
    assert!(
        overview
            .candidates
            .iter()
            .any(|candidate| candidate.name == "temp-root-real")
    );
    assert!(
        !overview
            .candidates
            .iter()
            .any(|candidate| candidate.name.contains(".elucid"))
    );
    let root = overview
        .roots
        .iter()
        .find(|root| {
            root.optional && root.path == optional.canonicalize().unwrap().to_string_lossy()
        })
        .unwrap();
    assert_eq!(root.skill_count, 1);
}

#[test]
fn import_discovery_accepts_exactly_two_thousand_directories() {
    let h = Harness::new();
    let source = h.dir.path().join("limit-exact-source");
    fs::create_dir_all(&source).unwrap();
    write_skill(&source, "limit-edge", "Limit edge", "Body.");
    for index in 0..1_999 {
        fs::create_dir(source.join(format!("dir-{index:04}"))).unwrap();
    }
    let preview = preview_import(&h, None, &source, SkillImportDestination::User);
    assert!(preview.can_import);
    assert_eq!(preview.candidates.len(), 1);
    assert_eq!(preview.candidates[0].name, "limit-edge");
    assert!(
        !preview
            .findings
            .iter()
            .any(|finding| finding.code == "scan_limit")
    );
}

#[test]
fn root_add_requires_exactly_one_selector() {
    let h = Harness::new();
    let project = h.project("project");
    let optional = project.join("custom/skills");
    write_skill(&optional, "selector-skill", "Selector skill", "Body.");
    write_skill(
        &project.join(".claude/skills"),
        "suggested-skill",
        "Suggested skill",
        "Body.",
    );
    let overview = h
        .service
        .overview(Some(&project_str(&project)), NOW)
        .unwrap();
    let suggestion_id = overview
        .root_suggestions
        .iter()
        .find(|suggestion| suggestion.path == ".claude/skills")
        .unwrap()
        .id
        .clone();
    let token = h
        .service
        .path_selection()
        .issue_scoped_at(
            PathSelectionPurpose::SkillRoot,
            &optional,
            SkillRootScope::Project,
            NOW,
        )
        .unwrap();
    assert!(
        h.service
            .roots_update(
                Some(&project_str(&project)),
                SkillRootsUpdateRequest::Add {
                    scope: SkillRootScope::Project,
                    selection_token: None,
                    suggestion_id: None,
                },
                NOW,
            )
            .is_err()
    );
    assert!(
        h.service
            .roots_update(
                Some(&project_str(&project)),
                SkillRootsUpdateRequest::Add {
                    scope: SkillRootScope::Project,
                    selection_token: Some(token.token.clone()),
                    suggestion_id: Some(suggestion_id),
                },
                NOW,
            )
            .is_err()
    );
    assert!(h.store.skill_roots().unwrap().is_empty());
    // A rejected shape check does not consume the selection token.
    assert!(
        h.service
            .roots_update(
                Some(&project_str(&project)),
                SkillRootsUpdateRequest::Add {
                    scope: SkillRootScope::Project,
                    selection_token: Some(token.token),
                    suggestion_id: None,
                },
                NOW,
            )
            .is_ok()
    );
    assert_eq!(h.store.skill_roots().unwrap().len(), 1);
}

#[test]
#[cfg(unix)]
fn sweeps_and_counts_do_not_follow_a_symlinked_skill_staging_base() {
    let h = Harness::new();
    let target = h.dir.path().join("outside-staging-target");
    let old_preview = target.join("old-preview");
    fs::create_dir_all(old_preview.join("tree")).unwrap();
    fs::write(old_preview.join("tree/file.txt"), b"outside").unwrap();
    set_old_mtime(&old_preview);
    let staging_parent = h.data.join("import-staging");
    fs::create_dir_all(&staging_parent).unwrap();
    let base = staging_parent.join("skills");
    std::os::unix::fs::symlink(&target, &base).unwrap();
    let registry = engine::SkillTokenRegistry::new(&h.data);
    let now = actual_now_ms();

    assert_eq!(registry.sweep(now).unwrap(), 0);
    assert!(old_preview.join("tree/file.txt").is_file());
    let metadata = fs::symlink_metadata(&base).unwrap();
    assert!(
        metadata.file_type().is_symlink(),
        "the staging base symlink must not be followed or replaced"
    );

    assert_eq!(registry.sweep_startup(now).unwrap(), 0);
    assert!(old_preview.join("tree/file.txt").is_file());
    let (previews, tokens) = registry.counts();
    assert_eq!(previews, 0);
    assert_eq!(tokens, 0);
    assert!(
        fs::symlink_metadata(&base)
            .unwrap()
            .file_type()
            .is_symlink()
    );

    // A non-directory staging base is skipped too.
    fs::remove_file(&base).unwrap();
    fs::write(&base, b"not a directory").unwrap();
    assert_eq!(registry.sweep(now).unwrap(), 0);
    assert_eq!(registry.sweep_startup(now).unwrap(), 0);
    assert_eq!(registry.counts().0, 0);
    assert_eq!(fs::read(&base).unwrap(), b"not a directory");
    assert!(old_preview.join("tree/file.txt").is_file());
}

#[test]
fn package_has_no_bundled_skill_content_and_p3_4_gate_is_recorded() {
    // P3-4 decision: no bundled skill content or licence is approved. This
    // assertion must remain true; adding content requires a new explicit
    // user approval and a plan change, not a silent resource-map edit.
    let desktop = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/src-tauri");
    assert!(
        !desktop.join("skills").exists(),
        "the package must not contain a bundled skills directory"
    );
    let config: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(desktop.join("tauri.conf.json")).unwrap())
            .unwrap();
    let resources = config["bundle"]["resources"].as_object().unwrap();
    assert!(!resources.keys().any(|key| key.contains("skills")));
    assert!(
        !resources
            .values()
            .any(|value| value.as_str().is_some_and(|entry| entry.contains("skills")))
    );
}
