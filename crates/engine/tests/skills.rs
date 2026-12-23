use engine::{
    PathSelectionPurpose, SkillDeleteRequest, SkillExportRequest, SkillExportStatus,
    SkillImportDestination, SkillImportPreview, SkillRootScope, SkillRootsUpdateRequest,
    SkillTrustCurrentEntry, SkillUpdateRequest, SkillsOverview, SkillsService,
};
use engine_skills::{SkillKeyInput, skill_key};
use engine_store::{SkillPreferenceRecord, SkillScope as StoreScope, Store};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::tempdir;

const NOW: i64 = 1_700_000_000_000;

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
    let suggestion = overview
        .root_suggestions
        .iter()
        .find(|suggestion| suggestion.path == ".claude/skills")
        .expect("project suggestion");
    assert!(suggestion.available);
    assert!(!suggestion.added);
    assert!(!suggestion.id.contains("claude"));
    assert!(!suggestion.id.contains(".claude"));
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
fn key_allocation_reserves_global_keys_and_updates_pinned_rows() {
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

    // Row key extension preserves the pin and enabled flag.
    write_skill(&h.user_skills(), "beta", "Beta", "Body.");
    let overview = h.service.overview(None, NOW).unwrap();
    let beta = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "beta")
        .unwrap();
    let beta_key = beta.key.clone();
    let beta_digest = beta.manifest_digest.clone().unwrap();
    let short_key = format!("sk_{}", &beta_key[3..15]);
    let row = SkillPreferenceRecord {
        key: short_key.clone(),
        scope: StoreScope::UserNative,
        project_root: None,
        root_id: None,
        relative_path: "beta".to_owned(),
        name: "beta".to_owned(),
        enabled: true,
        manifest_digest: Some(beta_digest),
        manifest: "{}".to_owned(),
        pinned_at_ms: Some(NOW),
        reviewed_at_ms: Some(NOW),
        created_at_ms: NOW,
        updated_at_ms: NOW,
    };
    h.store.set_skill_preference(&row).unwrap();
    let overview = h.service.overview(None, NOW).unwrap();
    let beta = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "beta")
        .unwrap();
    assert_eq!(beta.key, beta_key);
    assert!(beta.enabled);
    assert!(beta.trusted);
    assert!(beta.pinned);
    let rows = h.store.skill_preferences().unwrap();
    let updated = rows.iter().find(|row| row.relative_path == "beta").unwrap();
    assert_eq!(updated.key, beta_key);
    assert!(updated.enabled);
    assert_eq!(updated.pinned_at_ms, Some(NOW));
    assert!(!rows.iter().any(|row| row.key == short_key));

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

    // Trusting an enabled skill preserves its enabled state.
    let overview = enable_skill(&h, None, &one.key);
    assert!(candidate(&overview, &one.key).enabled);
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
                manifest_digest: digest,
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
    assert!(!long.delivery_limit_exceeded || long.body_digest.is_some());
    let preview = h.service.preview(None, &long.key, NOW).unwrap();
    assert!(!preview.enableable);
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
    assert!(
        many.findings
            .iter()
            .any(|finding| finding.code.contains("too_many_files"))
    );
    let preview = h.service.preview(None, &many.key, NOW);
    assert!(preview.is_err() || !preview.unwrap().enableable);
}

#[test]
fn unavailable_roots_keep_pins_and_returning_content_is_revalidated() {
    let h = Harness::new();
    let optional = h.home.join(".claude/skills");
    write_skill(&optional, "unavailable-skill", "Unavailable", "Body.");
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
            .any(|root| root.path == optional.to_string_lossy() && !root.available)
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
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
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
    let candidate_json = &overview_json["candidates"][0];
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

    let key = overview.candidates[0].key.clone();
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
    assert_eq!(
        serde_json::to_value(engine::SkillImportDestination::Project).unwrap(),
        serde_json::json!("project")
    );
    assert_eq!(
        serde_json::to_value(engine::SkillRootScope::User).unwrap(),
        serde_json::json!("user")
    );
    assert_eq!(
        serde_json::to_value(PathSelectionPurpose::SkillExport).unwrap(),
        serde_json::json!("skill_export")
    );
    assert_eq!(
        serde_json::to_value(engine::SkillExportStatus::Review).unwrap(),
        serde_json::json!("review")
    );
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

#[test]
fn late_preference_key_conflict_rolls_back_the_root_add() {
    let h = Harness::new();
    write_skill(&h.user_skills(), "conflict", "Conflict", "Body.");
    let app_root = h.data.canonicalize().unwrap();
    let root = app_root.join("skills");
    let identity = SkillKeyInput::new("user_native", None, root.to_str().unwrap(), "conflict");
    let base = skill_key(&identity);
    for key in [
        format!("sk_{}", &base[3..15]),
        format!("sk_{}", &base[3..16]),
    ] {
        h.store
            .set_skill_preference(&SkillPreferenceRecord {
                key,
                scope: StoreScope::UserNative,
                project_root: None,
                root_id: None,
                relative_path: "conflict".to_owned(),
                name: "conflict".to_owned(),
                enabled: false,
                manifest_digest: None,
                manifest: "{}".to_owned(),
                pinned_at_ms: None,
                reviewed_at_ms: None,
                created_at_ms: NOW,
                updated_at_ms: NOW,
            })
            .unwrap();
    }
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
    assert_eq!(h.store.skill_preferences().unwrap().len(), 2);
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
fn tree_less_export_fallback_is_limited_to_user_managed_and_enforces_caps() {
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
                ".engine/skills/excluded-skill/private".to_owned(),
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
    let overview = h.service.overview(Some(&project_text), NOW).unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "excluded-skill")
        .unwrap();
    assert!(!candidate.secret_findings);
    assert_eq!(candidate.resource_count, 1);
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
        let fallback = h.user_skills().join("fallback-excluded");
        fs::create_dir_all(&fallback).unwrap();
        fs::write(
            fallback.join("SKILL.md"),
            skill_md("fallback-excluded", "Fallback excluded", "Body."),
        )
        .unwrap();
        fs::create_dir_all(fallback.join("generated")).unwrap();
        fs::write(fallback.join("generated/leak.txt"), "skip me").unwrap();
        let outside = h.dir.path().join("fallback-outside");
        fs::write(&outside, b"outside").unwrap();
        std::os::unix::fs::symlink(&outside, fallback.join("link.txt")).unwrap();
        let overview = h.service.overview(Some(&project_text), NOW).unwrap();
        let candidate = overview
            .candidates
            .iter()
            .find(|candidate| candidate.name == "fallback-excluded")
            .unwrap();
        assert!(candidate.manifest_digest.is_none());
        let destination = h.dir.path().join("fallback-export");
        let (review, _) = export_preflight(&h, Some(&project_text), &candidate.key, &destination);
        let exported = confirm_export(
            &h,
            Some(&project_text),
            &candidate.key,
            review.review_token.as_deref().unwrap(),
        );
        assert_eq!(exported.status, SkillExportStatus::Exported);
        assert!(!destination.join("fallback-excluded/generated").exists());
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
fn failed_import_destination_check_removes_staged_preview() {
    let h = Harness::new();
    write_skill(&h.user_skills(), "conflict", "Conflict", "Body.");
    let app_root = h.data.canonicalize().unwrap();
    let root = app_root.join("skills");
    let identity = SkillKeyInput::new("user_native", None, root.to_str().unwrap(), "conflict");
    let base = skill_key(&identity);
    for key in [
        format!("sk_{}", &base[3..15]),
        format!("sk_{}", &base[3..16]),
    ] {
        h.store
            .set_skill_preference(&SkillPreferenceRecord {
                key,
                scope: StoreScope::UserNative,
                project_root: None,
                root_id: None,
                relative_path: "conflict".to_owned(),
                name: "conflict".to_owned(),
                enabled: false,
                manifest_digest: None,
                manifest: "{}".to_owned(),
                pinned_at_ms: None,
                reviewed_at_ms: None,
                created_at_ms: NOW,
                updated_at_ms: NOW,
            })
            .unwrap();
    }
    let source = h.dir.path().join("source");
    write_skill(&source, "import-conflict", "Import conflict", "Body.");
    let token = h
        .service
        .path_selection()
        .issue_at(PathSelectionPurpose::SkillImport, &source, NOW)
        .unwrap();
    assert!(
        h.service
            .import_preview(None, &token.token, SkillImportDestination::User, NOW)
            .is_err()
    );
    assert_eq!(h.service.staging_counts().staged_previews, 0);
    assert_eq!(h.service.staging_counts().staged_tokens, 0);
}
