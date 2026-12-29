use engine::{
    AgentMode, AgentSendRequest, AgentSessionCreateRequest, AiProviderInput, Engine,
    MEMORY_CROSS_PROJECT_RECALL_SETTING_KEY, MEMORY_IMPORT_MAX_BYTES, MEMORY_TOKEN_TTL_MS,
    MemoryCategory, MemoryClear, MemoryEntryRecord, MemoryImportOptions,
    MemoryImportProjectMapping, MemoryImportService, MemoryImportUndoConflictKind, MemoryInput,
    MemoryOrigin, MemoryPatch, MemoryProfileDiffLineKind, MemoryProposalAction,
    MemoryProposalRecord, MemoryReviewAction, MemoryReviewDecision, MemoryScope, MemoryService,
    MemorySettingsUpdate, MemoryTarget, MemoryTokenRegistry, PathSelectionPurpose,
    SESSION_SNIPPET_MAX_CHARS, SkillImportDestination, SkillTokenRegistry, SkillsService,
};
use engine_ai::ProviderKind;
use engine_store::{
    AgentFileChangeRecord, AgentMessageRecord, AgentSessionRecord, AiProviderRecord,
    MemoryImportBatchItemRecord, MemoryImportBatchRecord, MemoryImportBatchStatus,
    SkillPreferenceRecord, SkillRootRecord, SkillRootScope, SkillScope, Store,
    profile_content_hash,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::timeout;
use uuid::Uuid;

fn current_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn open_service() -> (tempfile::TempDir, Arc<Store>, MemoryService) {
    let dir = tempdir().unwrap();
    let store = Arc::new(Store::open(dir.path()).unwrap());
    let service = MemoryService::new(Arc::clone(&store), dir.path().to_path_buf());
    (dir, store, service)
}

fn memory_input(
    scope: MemoryScope,
    category: MemoryCategory,
    title: &str,
    content: &str,
) -> MemoryInput {
    MemoryInput {
        scope,
        category,
        title: title.to_owned(),
        content: content.to_owned(),
        tags: Vec::new(),
        pinned: false,
    }
}

fn add_proposal(
    id: &str,
    target: &MemoryTarget,
    title: &str,
    content: &str,
    created_at_ms: i64,
    expires_at_ms: i64,
) -> MemoryProposalRecord {
    MemoryProposalRecord {
        id: id.to_owned(),
        action: MemoryProposalAction::Add,
        target_id: None,
        base_hash: None,
        scope: target.scope(),
        project_root: target.project_root().map(str::to_owned),
        category: Some(MemoryCategory::Fact),
        title: Some(title.to_owned()),
        content: Some(content.to_owned()),
        tags: Vec::new(),
        pinned: Some(false),
        origin: MemoryOrigin::Agent,
        source_session_id: None,
        source_label: None,
        created_at_ms,
        expires_at_ms,
    }
}

fn update_proposal(
    id: &str,
    entry: &MemoryEntryRecord,
    created_at_ms: i64,
    expires_at_ms: i64,
) -> MemoryProposalRecord {
    MemoryProposalRecord {
        id: id.to_owned(),
        action: MemoryProposalAction::Update,
        target_id: Some(entry.id.clone()),
        base_hash: Some(entry.content_hash.clone()),
        scope: entry.scope,
        project_root: entry.project_root.clone(),
        category: Some(MemoryCategory::Lesson),
        title: Some("Proposed update title".to_owned()),
        content: Some("proposed update content".to_owned()),
        tags: vec!["updated".to_owned()],
        pinned: Some(false),
        origin: MemoryOrigin::Agent,
        source_session_id: None,
        source_label: None,
        created_at_ms,
        expires_at_ms,
    }
}

fn remove_proposal(
    id: &str,
    entry: &MemoryEntryRecord,
    created_at_ms: i64,
    expires_at_ms: i64,
) -> MemoryProposalRecord {
    MemoryProposalRecord {
        id: id.to_owned(),
        action: MemoryProposalAction::Remove,
        target_id: Some(entry.id.clone()),
        base_hash: Some(entry.content_hash.clone()),
        scope: entry.scope,
        project_root: entry.project_root.clone(),
        category: None,
        title: None,
        content: None,
        tags: Vec::new(),
        pinned: None,
        origin: MemoryOrigin::Agent,
        source_session_id: None,
        source_label: None,
        created_at_ms,
        expires_at_ms,
    }
}

fn batch_item(batch_id: &str, entry: &MemoryEntryRecord) -> MemoryImportBatchItemRecord {
    MemoryImportBatchItemRecord {
        batch_id: batch_id.to_owned(),
        entry_id: entry.id.clone(),
        scope: entry.scope,
        project_root: entry.project_root.clone(),
        title: entry.title.clone(),
        initial_content_hash: entry.content_hash.clone(),
        initial_updated_at_ms: entry.updated_at_ms,
        initial_pinned: entry.pinned,
    }
}

fn import_batch(
    id: &str,
    imported_at_ms: i64,
    expires_at_ms: i64,
    profile_replaced: bool,
    items: &[MemoryImportBatchItemRecord],
) -> MemoryImportBatchRecord {
    MemoryImportBatchRecord {
        id: id.to_owned(),
        source_format: "elucid.agent-memory".to_owned(),
        source_version: 1,
        source_digest: "a".repeat(64),
        source_label: Some("test import".to_owned()),
        target_mapping: "{}".to_owned(),
        imported_at_ms,
        expires_at_ms,
        status: MemoryImportBatchStatus::Applied,
        profile_replaced,
        previous_profile_content: profile_replaced.then(|| "previous profile".to_owned()),
        profile_post_hash: profile_replaced.then(|| "b".repeat(64)),
        pins_applied: false,
        entry_count: items.len() as u64,
    }
}

fn approve(proposal_id: &str) -> MemoryReviewDecision {
    MemoryReviewDecision {
        proposal_id: proposal_id.to_owned(),
        action: MemoryReviewAction::Approve,
        category: None,
        title: None,
        content: None,
        tags: None,
        pinned: None,
    }
}

fn reject(proposal_id: &str) -> MemoryReviewDecision {
    MemoryReviewDecision {
        proposal_id: proposal_id.to_owned(),
        action: MemoryReviewAction::Reject,
        category: None,
        title: None,
        content: None,
        tags: None,
        pinned: None,
    }
}

/// Seeds valid rows directly so cap tests do not spend time through the capped
/// service path. These rows are still indexed by the real FTS triggers.
fn seed_rows(
    data_dir: &Path,
    scope: &str,
    project_root: Option<&str>,
    prefix: &str,
    count: usize,
    title: &str,
    content: &str,
) {
    let conn = Connection::open(data_dir.join("engine.db")).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    let hash = "a".repeat(64);
    for index in 0..count {
        tx.execute(
            "INSERT INTO memory_entries (
                id, scope, project_root, category, title, content, tags, pinned, origin,
                source_session_id, source_label, content_hash, import_batch_id,
                created_at_ms, updated_at_ms, last_used_at_ms
             ) VALUES (?1, ?2, ?3, 'fact', ?4, ?5, '[]', 0, 'user', NULL, NULL, ?6, NULL, 1000, 1000, NULL)",
            params![
                format!("{prefix}-{index}"),
                scope,
                project_root,
                title,
                content,
                &hash,
            ],
        )
        .unwrap();
    }
    tx.commit().unwrap();
}

fn age_directory(path: &Path, seconds: u64) {
    let modified = SystemTime::now() - Duration::from_secs(seconds);
    let file = std::fs::File::open(path).unwrap();
    file.set_times(std::fs::FileTimes::new().set_modified(modified))
        .unwrap();
}

#[test]
fn memory_direct_user_save_is_active_while_proposals_stay_pending() {
    let (_dir, store, service) = open_service();
    let target = MemoryTarget::global();
    let entry = service
        .create(
            &target,
            MemoryInput {
                scope: MemoryScope::Global,
                category: MemoryCategory::Preference,
                title: "Use tabs".to_owned(),
                content: "Prefer tabs in makefiles".to_owned(),
                tags: vec!["style".to_owned()],
                pinned: false,
            },
            1_000,
        )
        .unwrap();
    assert_eq!(entry.origin, MemoryOrigin::User);
    assert!(entry.import_batch_id.is_none());
    assert_eq!(store.memory_entries(&target, 10).unwrap().len(), 1);

    let proposal = add_proposal(
        "proposal-add",
        &target,
        "Proposal only title",
        "proposalonlytoken content",
        1_100,
        1_100 + 30 * 24 * 60 * 60 * 1_000,
    );
    store.insert_memory_proposal(&proposal).unwrap();
    assert_eq!(
        service
            .proposals(std::slice::from_ref(&target), 10)
            .unwrap()
            .len(),
        1
    );
    assert!(
        service
            .search(std::slice::from_ref(&target), "proposalonlytoken", 20)
            .unwrap()
            .is_empty(),
        "pending proposals are never in FTS"
    );
    let found = service.search(&[target], "tabs", 20).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].entry.id, entry.id);
}

#[test]
fn memory_review_approves_edits_rejects_stale_and_removes() {
    let (_dir, store, service) = open_service();
    let target = MemoryTarget::global();
    let now = 10_000_i64;
    let expires = now + 30 * 24 * 60 * 60 * 1_000;

    let mut add = add_proposal(
        "add-review",
        &target,
        "Proposed title",
        "proposed content",
        now,
        expires,
    );
    add.source_session_id = Some("source-session".to_owned());
    add.source_label = Some("Agent source label".to_owned());
    store.insert_memory_proposal(&add).unwrap();
    let outcome = service
        .review(
            std::slice::from_ref(&target),
            MemoryReviewDecision {
                proposal_id: "add-review".to_owned(),
                action: MemoryReviewAction::Approve,
                category: Some(MemoryCategory::Decision),
                title: Some("Edited title".to_owned()),
                content: Some("edited review content".to_owned()),
                tags: Some(vec!["tag".to_owned()]),
                pinned: Some(true),
            },
            now + 1,
        )
        .unwrap();
    assert_eq!(outcome.decision, MemoryReviewAction::Approve);
    assert_eq!(outcome.proposal_action, MemoryProposalAction::Add);
    let entry_id = outcome.entry_id.clone().expect("approved add entry id");
    assert!(store.memory_proposal("add-review").unwrap().is_none());
    let entry = store.memory_entry(&entry_id).unwrap().unwrap();
    assert_eq!(entry.title, "Edited title");
    assert_eq!(entry.content, "edited review content");
    assert_eq!(entry.category, MemoryCategory::Decision);
    assert_eq!(entry.tags, vec!["tag".to_owned()]);
    assert!(entry.pinned);
    assert_eq!(entry.origin, MemoryOrigin::Agent);
    assert_eq!(entry.source_session_id.as_deref(), Some("source-session"));
    assert_eq!(entry.source_label.as_deref(), Some("Agent source label"));

    let reject_proposal = add_proposal(
        "add-reject",
        &target,
        "Reject me",
        "reject content",
        now,
        expires,
    );
    store.insert_memory_proposal(&reject_proposal).unwrap();
    let rejected = service
        .review(std::slice::from_ref(&target), reject("add-reject"), now + 2)
        .unwrap();
    assert_eq!(rejected.decision, MemoryReviewAction::Reject);
    assert!(rejected.entry_id.is_none());
    assert!(store.memory_proposal("add-reject").unwrap().is_none());

    let stale_update = update_proposal("update-stale", &entry, now, expires);
    store.insert_memory_proposal(&stale_update).unwrap();
    let mut direct = entry.clone();
    direct.content = "changed after proposal".to_owned();
    direct.content_hash = engine_store::memory_content_hash(
        direct.category,
        &direct.title,
        &direct.content,
        &direct.tags,
    );
    assert!(store.update_memory_entry(&direct, &target).unwrap());
    let stale_error = service
        .review(
            std::slice::from_ref(&target),
            approve("update-stale"),
            now + 3,
        )
        .unwrap_err();
    assert!(stale_error.to_string().contains("stale"), "{stale_error}");
    assert!(
        store.memory_proposal("update-stale").unwrap().is_some(),
        "a stale proposal stays pending for refresh"
    );
    service
        .review(
            std::slice::from_ref(&target),
            reject("update-stale"),
            now + 4,
        )
        .unwrap();

    let entry_after_direct = store.memory_entry(&entry_id).unwrap().unwrap();
    let update = update_proposal("update-good", &entry_after_direct, now, expires);
    store.insert_memory_proposal(&update).unwrap();
    let outcome = service
        .review(
            std::slice::from_ref(&target),
            MemoryReviewDecision {
                proposal_id: "update-good".to_owned(),
                action: MemoryReviewAction::Approve,
                category: None,
                title: None,
                content: Some("review edited update".to_owned()),
                tags: None,
                pinned: Some(false),
            },
            now + 5,
        )
        .unwrap();
    assert_eq!(outcome.entry_id.as_deref(), Some(entry_id.as_str()));
    let updated = store.memory_entry(&entry_id).unwrap().unwrap();
    assert_eq!(updated.title, "Proposed update title");
    assert_eq!(updated.content, "review edited update");
    assert_eq!(updated.category, MemoryCategory::Lesson);
    assert!(!updated.pinned);
    assert_eq!(
        updated.origin,
        MemoryOrigin::Agent,
        "update preserves creation provenance"
    );

    let stale_remove = remove_proposal("remove-stale", &updated, now, expires);
    store.insert_memory_proposal(&stale_remove).unwrap();
    let mut direct = updated.clone();
    direct.content = "changed after remove proposal".to_owned();
    direct.content_hash = engine_store::memory_content_hash(
        direct.category,
        &direct.title,
        &direct.content,
        &direct.tags,
    );
    store.update_memory_entry(&direct, &target).unwrap();
    let stale_error = service
        .review(
            std::slice::from_ref(&target),
            approve("remove-stale"),
            now + 6,
        )
        .unwrap_err();
    assert!(stale_error.to_string().contains("stale"), "{stale_error}");
    service
        .review(
            std::slice::from_ref(&target),
            reject("remove-stale"),
            now + 7,
        )
        .unwrap();

    let current = store.memory_entry(&entry_id).unwrap().unwrap();
    let remove = remove_proposal("remove-good", &current, now, expires);
    store.insert_memory_proposal(&remove).unwrap();
    let collateral = update_proposal("remove-collateral", &current, now, expires);
    store.insert_memory_proposal(&collateral).unwrap();
    let outcome = service
        .review(
            std::slice::from_ref(&target),
            approve("remove-good"),
            now + 8,
        )
        .unwrap();
    assert_eq!(outcome.proposal_action, MemoryProposalAction::Remove);
    assert_eq!(outcome.entry_id.as_deref(), Some(entry_id.as_str()));
    assert!(
        store.memory_entry(&entry_id).unwrap().is_none(),
        "approved remove deletes the entry"
    );
    assert!(
        store.memory_proposal("remove-good").unwrap().is_none()
            && store
                .memory_proposal("remove-collateral")
                .unwrap()
                .is_none(),
        "targeting proposals are removed with the entry"
    );

    let expired = add_proposal(
        "add-expired",
        &target,
        "Expired",
        "expired content",
        now,
        now + 10,
    );
    store.insert_memory_proposal(&expired).unwrap();
    let error = service
        .review(
            std::slice::from_ref(&target),
            approve("add-expired"),
            now + 20,
        )
        .unwrap_err();
    assert!(error.to_string().contains("expired"), "{error}");
    assert!(
        store.memory_proposal("add-expired").unwrap().is_none(),
        "reviewing an expired proposal removes it"
    );
}

#[test]
fn memory_review_rescans_and_rechecks_budgets_without_mutation() {
    let (_dir, store, service) = open_service();
    let target = MemoryTarget::global();
    let now = 20_000_i64;
    let expires = now + 30 * 24 * 60 * 60 * 1_000;
    let secret = "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789";
    let secret_proposal = add_proposal(
        "add-secret",
        &target,
        "Secret proposal",
        &format!("prefix {secret} suffix"),
        now,
        expires,
    );
    store.insert_memory_proposal(&secret_proposal).unwrap();
    let error = service
        .review(
            std::slice::from_ref(&target),
            approve("add-secret"),
            now + 1,
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("secret scan"), "{error}");
    assert!(!error.contains(secret), "error must be value-free: {error}");
    assert!(
        store.memory_proposal("add-secret").unwrap().is_some(),
        "a blocked approval leaves the proposal pending"
    );
    assert!(store.memory_entries(&target, 10).unwrap().is_empty());

    let pinned = service
        .create(
            &target,
            MemoryInput {
                scope: MemoryScope::Global,
                category: MemoryCategory::Fact,
                title: "Pinned base".to_owned(),
                content: "a".repeat(3_000),
                tags: Vec::new(),
                pinned: true,
            },
            now,
        )
        .unwrap();
    let mut over_budget = add_proposal(
        "add-over-pinned",
        &target,
        "Too much pinned",
        &"b".repeat(1_100),
        now,
        expires,
    );
    over_budget.pinned = Some(true);
    store.insert_memory_proposal(&over_budget).unwrap();
    let error = service
        .review(
            std::slice::from_ref(&target),
            approve("add-over-pinned"),
            now + 2,
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("pinned memory budget"), "{error}");
    assert!(store.memory_proposal("add-over-pinned").unwrap().is_some());
    assert_eq!(store.memory_entries(&target, 10).unwrap().len(), 1);
    assert!(store.memory_entry(&pinned.id).unwrap().is_some());
}

#[test]
fn memory_caps_enforce_scalar_limits_and_pinned_budgets() {
    let (_dir, store, service) = open_service();
    let global = MemoryTarget::global();
    let astral = "😀";
    let profile = astral.repeat(engine_store::AGENT_PROFILE_MAX_CHARS);
    let record = service.set_profile(&profile, 100).unwrap().unwrap();
    assert_eq!(
        record.content.chars().count(),
        engine_store::AGENT_PROFILE_MAX_CHARS
    );
    let too_long = astral.repeat(engine_store::AGENT_PROFILE_MAX_CHARS + 1);
    assert!(service.set_profile(&too_long, 101).is_err());
    assert!(service.set_profile("", 102).unwrap().is_none());
    assert!(service.profile().unwrap().is_none());

    let boundary = MemoryInput {
        scope: MemoryScope::Global,
        category: MemoryCategory::Fact,
        title: astral.repeat(engine_store::MEMORY_TITLE_MAX_CHARS),
        content: astral.repeat(engine_store::MEMORY_CONTENT_MAX_CHARS),
        tags: (0..engine_store::MEMORY_TAGS_MAX)
            .map(|_| astral.repeat(engine_store::MEMORY_TAG_MAX_CHARS))
            .collect(),
        pinned: false,
    };
    service.create(&global, boundary, 200).unwrap();

    let mut bad_title = memory_input(MemoryScope::Global, MemoryCategory::Fact, "ok", "content");
    bad_title.title = astral.repeat(engine_store::MEMORY_TITLE_MAX_CHARS + 1);
    assert!(service.create(&global, bad_title, 201).is_err());

    let mut bad_content = memory_input(MemoryScope::Global, MemoryCategory::Fact, "ok", "content");
    bad_content.content = astral.repeat(engine_store::MEMORY_CONTENT_MAX_CHARS + 1);
    assert!(service.create(&global, bad_content, 202).is_err());

    let mut bad_tags = memory_input(MemoryScope::Global, MemoryCategory::Fact, "ok", "content");
    bad_tags.tags = (0..engine_store::MEMORY_TAGS_MAX + 1)
        .map(|_| "tag".to_owned())
        .collect();
    assert!(service.create(&global, bad_tags, 203).is_err());

    let mut long_tag = memory_input(MemoryScope::Global, MemoryCategory::Fact, "ok", "content");
    long_tag.tags = vec![astral.repeat(engine_store::MEMORY_TAG_MAX_CHARS + 1)];
    assert!(service.create(&global, long_tag, 204).is_err());

    let pinned_global = MemoryInput {
        scope: MemoryScope::Global,
        category: MemoryCategory::Fact,
        title: "Pinned global".to_owned(),
        content: "a".repeat(engine_store::MEMORY_PINNED_GLOBAL_MAX_CHARS),
        tags: Vec::new(),
        pinned: true,
    };
    service.create(&global, pinned_global, 300).unwrap();
    let mut over_global = memory_input(
        MemoryScope::Global,
        MemoryCategory::Fact,
        "Over pinned global",
        "a",
    );
    over_global.pinned = true;
    assert!(service.create(&global, over_global, 301).is_err());

    let project = MemoryTarget::project("/tmp/memory-pinned-project");
    let pinned_project = MemoryInput {
        scope: MemoryScope::Project,
        category: MemoryCategory::Fact,
        title: "Pinned project".to_owned(),
        content: astral.repeat(engine_store::MEMORY_PINNED_PROJECT_MAX_CHARS),
        tags: Vec::new(),
        pinned: true,
    };
    service.create(&project, pinned_project, 400).unwrap();
    let mut over_project = memory_input(
        MemoryScope::Project,
        MemoryCategory::Fact,
        "Over pinned project",
        astral,
    );
    over_project.pinned = true;
    assert!(service.create(&project, over_project, 401).is_err());
    assert_eq!(
        store
            .memory_entries(&global, 10)
            .unwrap()
            .iter()
            .filter(|entry| entry.pinned)
            .count(),
        1
    );
}

#[test]
fn memory_archives_enforce_entry_count_and_text_byte_caps() {
    let (dir, store, service) = open_service();
    let global = MemoryTarget::global();
    seed_rows(
        dir.path(),
        "global",
        None,
        "seed-global",
        1_999,
        "s",
        "seed",
    );
    let first = service
        .create(
            &global,
            memory_input(MemoryScope::Global, MemoryCategory::Fact, "s", "one"),
            500,
        )
        .unwrap();
    assert!(store.memory_entry(&first.id).unwrap().is_some());
    let error = service
        .create(
            &global,
            memory_input(MemoryScope::Global, MemoryCategory::Fact, "s", "two"),
            501,
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("memory archive cap"), "{error}");
    assert_eq!(store.memory_entries(&global, 3_000).unwrap().len(), 2_000);

    let project = MemoryTarget::project("/tmp/memory-project-count");
    seed_rows(
        dir.path(),
        "project",
        Some("/tmp/memory-project-count"),
        "seed-project",
        999,
        "s",
        "seed",
    );
    service
        .create(
            &project,
            memory_input(MemoryScope::Project, MemoryCategory::Fact, "s", "one"),
            600,
        )
        .unwrap();
    let error = service
        .create(
            &project,
            memory_input(MemoryScope::Project, MemoryCategory::Fact, "s", "two"),
            601,
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("project memory"), "{error}");

    let (dir, _store, service) = open_service();
    let global = MemoryTarget::global();
    let astral = "😀".repeat(8_000);
    seed_rows(dir.path(), "global", None, "seed-bytes", 262, "t", &astral);
    let overview = service.overview(None).unwrap();
    assert_eq!(overview.global.text_bytes, 262 * 32_001);
    assert!(overview.global.entries < overview.global.entries_limit);
    service
        .create(
            &global,
            memory_input(
                MemoryScope::Global,
                MemoryCategory::Fact,
                "t",
                &"a".repeat(4_000),
            ),
            700,
        )
        .unwrap();
    service
        .create(
            &global,
            MemoryInput {
                scope: MemoryScope::Global,
                category: MemoryCategory::Fact,
                title: "t".to_owned(),
                content: "a".repeat(344),
                tags: Vec::new(),
                pinned: false,
            },
            701,
        )
        .unwrap();
    assert_eq!(
        service.overview(None).unwrap().global.text_bytes,
        engine_store::MEMORY_ARCHIVE_GLOBAL_BYTES
    );
    let error = service
        .create(
            &global,
            memory_input(MemoryScope::Global, MemoryCategory::Fact, "t", "x"),
            702,
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("text budget"), "{error}");

    let (dir, _store, service) = open_service();
    for index in 0..9 {
        let root = format!("/tmp/memory-total-project-{index}");
        seed_rows(
            dir.path(),
            "project",
            Some(&root),
            &format!("seed-total-{index}"),
            1_000,
            "s",
            "seed",
        );
    }
    seed_rows(
        dir.path(),
        "project",
        Some("/tmp/memory-total-target"),
        "seed-total-target",
        900,
        "s",
        "seed",
    );
    seed_rows(
        dir.path(),
        "project",
        Some("/tmp/memory-total-extra"),
        "seed-total-extra",
        99,
        "s",
        "seed",
    );
    let target = MemoryTarget::project("/tmp/memory-total-target");
    service
        .create(
            &target,
            memory_input(MemoryScope::Project, MemoryCategory::Fact, "s", "one"),
            800,
        )
        .unwrap();
    let error = service
        .create(
            &target,
            memory_input(MemoryScope::Project, MemoryCategory::Fact, "s", "two"),
            801,
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("app-wide memory archive"), "{error}");
}

#[test]
fn memory_pending_queue_refuses_the_fifty_first_proposal_until_swept() {
    let (_dir, store, service) = open_service();
    let target = MemoryTarget::global();
    let expires = 20_000_i64;
    for index in 0..engine_store::MEMORY_PENDING_MAX {
        store
            .insert_memory_proposal(&add_proposal(
                &format!("pending-{index}"),
                &target,
                &format!("Pending {index}"),
                "pending content",
                10_000,
                expires,
            ))
            .unwrap();
    }
    let error = store
        .insert_memory_proposal(&add_proposal(
            "pending-over",
            &target,
            "Over",
            "over content",
            10_001,
            expires,
        ))
        .unwrap_err()
        .to_string();
    assert!(error.contains("pending proposal queue is full"), "{error}");
    assert_eq!(
        service
            .proposals(std::slice::from_ref(&target), 100)
            .unwrap()
            .len(),
        engine_store::MEMORY_PENDING_MAX
    );
    let report = service.sweep(30_000).unwrap();
    assert_eq!(report.proposals, engine_store::MEMORY_PENDING_MAX as u64);
    store
        .insert_memory_proposal(&add_proposal(
            "pending-after-sweep",
            &target,
            "After",
            "after content",
            30_000,
            40_000,
        ))
        .unwrap();
}

#[test]
fn memory_entry_delete_removes_targeting_proposals_and_fts() {
    let (_dir, store, service) = open_service();
    let target = MemoryTarget::global();
    let entry = service
        .create(
            &target,
            memory_input(
                MemoryScope::Global,
                MemoryCategory::Fact,
                "Delete target",
                "delete-target-token",
            ),
            1_000,
        )
        .unwrap();
    store
        .insert_memory_proposal(&update_proposal("delete-proposal", &entry, 1_100, 50_000))
        .unwrap();
    assert_eq!(
        service
            .search(std::slice::from_ref(&target), "delete-target-token", 20)
            .unwrap()
            .len(),
        1
    );
    let report = service
        .delete(std::slice::from_ref(&target), &entry.id)
        .unwrap();
    assert!(report.removed);
    assert_eq!(report.proposals_removed, 1);
    assert!(store.memory_entry(&entry.id).unwrap().is_none());
    assert!(store.memory_proposal("delete-proposal").unwrap().is_none());
    assert!(
        service
            .search(&[target], "delete-target-token", 20)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn memory_profile_and_scope_clear_update_batches_and_fts() {
    let (_dir, store, service) = open_service();
    let global = MemoryTarget::global();
    let project_a = MemoryTarget::project("/tmp/memory-clear-a");
    let project_b = MemoryTarget::project("/tmp/memory-clear-b");
    service.set_profile("profile content", 100).unwrap();

    let entry_global = service
        .create(
            &global,
            memory_input(
                MemoryScope::Global,
                MemoryCategory::Fact,
                "Global clear",
                "globalcleartoken",
            ),
            100,
        )
        .unwrap();
    let entry_a = service
        .create(
            &project_a,
            memory_input(
                MemoryScope::Project,
                MemoryCategory::Fact,
                "Project A clear",
                "projectacleartoken",
            ),
            100,
        )
        .unwrap();
    let entry_b = service
        .create(
            &project_b,
            memory_input(
                MemoryScope::Project,
                MemoryCategory::Fact,
                "Project B keep",
                "projectbcleartoken",
            ),
            100,
        )
        .unwrap();

    store
        .insert_memory_proposal(&add_proposal(
            "clear-global-proposal",
            &global,
            "Global proposal",
            "global proposal content",
            200,
            50_000,
        ))
        .unwrap();
    store
        .insert_memory_proposal(&add_proposal(
            "clear-a-proposal",
            &project_a,
            "A proposal",
            "a proposal content",
            200,
            50_000,
        ))
        .unwrap();
    store
        .insert_memory_proposal(&add_proposal(
            "clear-b-proposal",
            &project_b,
            "B proposal",
            "b proposal content",
            200,
            50_000,
        ))
        .unwrap();

    let batch_mixed_items = vec![
        batch_item("batch-mixed", &entry_global),
        batch_item("batch-mixed", &entry_a),
        batch_item("batch-mixed", &entry_b),
    ];
    store
        .insert_import_batch(
            &import_batch("batch-mixed", 100, 50_000, false, &batch_mixed_items),
            &batch_mixed_items,
        )
        .unwrap();
    let batch_profile_items = vec![batch_item("batch-profile", &entry_global)];
    store
        .insert_import_batch(
            &import_batch("batch-profile", 100, 50_000, true, &batch_profile_items),
            &batch_profile_items,
        )
        .unwrap();
    let batch_a_items = vec![batch_item("batch-a-only", &entry_a)];
    store
        .insert_import_batch(
            &import_batch("batch-a-only", 100, 50_000, false, &batch_a_items),
            &batch_a_items,
        )
        .unwrap();
    let batch_b_items = vec![batch_item("batch-b-only", &entry_b)];
    store
        .insert_import_batch(
            &import_batch("batch-b-only", 100, 50_000, false, &batch_b_items),
            &batch_b_items,
        )
        .unwrap();

    let report = service.clear(MemoryClear::Global, None).unwrap();
    assert_eq!(report.entries, 1);
    assert_eq!(report.proposals, 1);
    assert_eq!(report.import_batch_items, 2);
    assert_eq!(report.import_batches, 0);
    assert!(
        service
            .search(std::slice::from_ref(&global), "globalcleartoken", 20)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .memory_proposal("clear-global-proposal")
            .unwrap()
            .is_none()
    );
    assert!(store.memory_proposal("clear-a-proposal").unwrap().is_some());
    assert!(store.memory_proposal("clear-b-proposal").unwrap().is_some());
    assert_eq!(store.import_batch_items("batch-mixed").unwrap().len(), 2);
    assert_eq!(
        store
            .import_batch("batch-mixed")
            .unwrap()
            .unwrap()
            .entry_count,
        2
    );
    assert_eq!(store.import_batch_items("batch-profile").unwrap().len(), 0);
    let profile_batch = store.import_batch("batch-profile").unwrap().unwrap();
    assert!(profile_batch.profile_replaced);
    assert!(profile_batch.previous_profile_content.is_some());
    assert!(service.profile().unwrap().is_some());

    let report = service
        .clear(MemoryClear::Project, Some("/tmp/memory-clear-a"))
        .unwrap();
    assert_eq!(report.entries, 1);
    assert_eq!(report.proposals, 1);
    assert_eq!(report.import_batch_items, 2);
    assert_eq!(report.import_batches, 1);
    assert!(
        service
            .search(std::slice::from_ref(&project_a), "projectacleartoken", 20)
            .unwrap()
            .is_empty()
    );
    assert!(
        service
            .search(std::slice::from_ref(&project_b), "projectbcleartoken", 20)
            .unwrap()
            .len()
            == 1
    );
    assert!(store.memory_proposal("clear-a-proposal").unwrap().is_none());
    assert!(store.memory_proposal("clear-b-proposal").unwrap().is_some());
    assert!(store.import_batch("batch-a-only").unwrap().is_none());
    assert_eq!(store.import_batch_items("batch-mixed").unwrap().len(), 1);
    assert_eq!(
        store
            .import_batch("batch-mixed")
            .unwrap()
            .unwrap()
            .entry_count,
        1
    );
    assert!(store.import_batch("batch-b-only").unwrap().is_some());

    let report = service.clear(MemoryClear::Profile, None).unwrap();
    assert!(report.profile_cleared);
    assert!(service.profile().unwrap().is_none());
    let profile_batch = store.import_batch("batch-profile").unwrap().unwrap();
    assert!(!profile_batch.profile_replaced);
    assert!(profile_batch.previous_profile_content.is_none());
    assert!(profile_batch.profile_post_hash.is_none());
    assert_eq!(
        service
            .search(std::slice::from_ref(&project_b), "projectbcleartoken", 20)
            .unwrap()
            .len(),
        1,
        "clearing the profile does not clear entries"
    );
    assert_eq!(store.import_batch_items("batch-b-only").unwrap().len(), 1);
}

#[test]
fn memory_source_session_availability_follows_session_deletion() {
    let (_dir, store, service) = open_service();
    let target = MemoryTarget::global();
    store
        .insert_agent_session(&AgentSessionRecord {
            id: "memory-source-session".to_owned(),
            project_root: "/tmp/memory-source-project".to_owned(),
            title: "Memory source".to_owned(),
            mode: "build".to_owned(),
            provider_id: None,
            model: None,
            created_at_ms: 100,
            updated_at_ms: 100,
        })
        .unwrap();
    let mut proposal = add_proposal(
        "add-source",
        &target,
        "Sourced memory",
        "sourced content",
        200,
        50_000,
    );
    proposal.source_session_id = Some("memory-source-session".to_owned());
    proposal.source_label = Some("Memory source".to_owned());
    store.insert_memory_proposal(&proposal).unwrap();
    service
        .review(std::slice::from_ref(&target), approve("add-source"), 300)
        .unwrap();
    let views = service.list(std::slice::from_ref(&target), 10).unwrap();
    assert_eq!(views.len(), 1);
    assert_eq!(views[0].source_session_available, Some(true));
    assert_eq!(
        views[0].entry.source_session_id.as_deref(),
        Some("memory-source-session")
    );
    assert!(store.delete_agent_session("memory-source-session").unwrap());
    let views = service.list(&[target], 10).unwrap();
    assert_eq!(views[0].source_session_available, Some(false));
    assert_eq!(
        views[0].entry.source_label.as_deref(),
        Some("Memory source")
    );
}

#[test]
fn memory_manager_search_is_redacted_bounded_and_ignores_last_used() {
    let (_dir, store, service) = open_service();
    let target = MemoryTarget::global();
    let mut entries = Vec::new();
    for index in 0..25 {
        let entry = MemoryEntryRecord {
            id: format!("search-{index}"),
            scope: MemoryScope::Global,
            project_root: None,
            category: MemoryCategory::Fact,
            title: format!("Search title {index}"),
            content: if index == 0 {
                "searchtoken redactiontoken Bearer abcdefghijklmnop".to_owned()
            } else {
                "searchtoken ordinary content".to_owned()
            },
            tags: Vec::new(),
            pinned: false,
            origin: MemoryOrigin::User,
            source_session_id: None,
            source_label: None,
            content_hash: "c".repeat(64),
            import_batch_id: None,
            created_at_ms: 100 + index as i64,
            updated_at_ms: 100 + index as i64,
            last_used_at_ms: None,
        };
        store.insert_memory_entry(&entry).unwrap();
        entries.push(entry);
    }
    let listed = service.list(std::slice::from_ref(&target), 100).unwrap();
    assert_eq!(listed.len(), 25);
    assert!(
        listed
            .iter()
            .all(|view| view.entry.last_used_at_ms.is_none())
    );

    let found = service
        .search(std::slice::from_ref(&target), "searchtoken", 1_000)
        .unwrap();
    assert_eq!(found.len(), 20, "search limit is capped at 20");
    assert!(
        found
            .iter()
            .all(|view| view.entry.last_used_at_ms.is_none())
    );
    let redacted = service
        .search(std::slice::from_ref(&target), "redactiontoken", 20)
        .unwrap();
    assert_eq!(redacted.len(), 1);
    assert!(redacted[0].redacted);
    assert!(redacted[0].entry.content.contains("[redacted]"));
    assert!(!redacted[0].entry.content.contains("abcdefghijklmnop"));
    let after_manager_search = store.memory_entry("search-0").unwrap().unwrap();
    assert!(after_manager_search.last_used_at_ms.is_none());

    let escaped = service
        .search(std::slice::from_ref(&target), "searchtoken OR (", 20)
        .unwrap();
    assert!(!escaped.is_empty());
    assert!(service.search(&[target], &"x".repeat(513), 20).is_err());

    let agent_found = service
        .search_agent(&[MemoryTarget::global()], "searchtoken", 20, 5_000)
        .unwrap();
    let returned = agent_found
        .iter()
        .map(|view| view.entry.id.clone())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(returned.len(), 20);
    let tracked_id = returned.iter().next().unwrap().clone();
    for entry in &entries {
        let current = store.memory_entry(&entry.id).unwrap().unwrap();
        if returned.contains(&entry.id) {
            assert_eq!(current.last_used_at_ms, Some(5_000));
        } else {
            assert!(current.last_used_at_ms.is_none());
        }
    }
    service
        .search(&[MemoryTarget::global()], "searchtoken", 20)
        .unwrap();
    let unchanged = store.memory_entry(&tracked_id).unwrap().unwrap();
    assert_eq!(unchanged.last_used_at_ms, Some(5_000));
}

#[test]
fn memory_pinned_injection_marks_only_injected_entries_and_manager_does_not() {
    let (_dir, store, service) = open_service();
    let project = MemoryTarget::project("/tmp/memory-inject-project");
    let mut global = service
        .create(
            &MemoryTarget::global(),
            memory_input(
                MemoryScope::Global,
                MemoryCategory::Fact,
                "Inject global",
                "injecttoken global",
            ),
            100,
        )
        .unwrap();
    global.pinned = true;
    store
        .set_memory_pinned(&global.id, &MemoryTarget::global(), true, 100)
        .unwrap();

    let mut project_entry = service
        .create(
            &project,
            memory_input(
                MemoryScope::Project,
                MemoryCategory::Fact,
                "Inject project",
                "injecttoken project",
            ),
            100,
        )
        .unwrap();
    project_entry.pinned = true;
    store
        .set_memory_pinned(&project_entry.id, &project, true, 100)
        .unwrap();

    let unpinned = service
        .create(
            &project,
            memory_input(
                MemoryScope::Project,
                MemoryCategory::Fact,
                "Unpinned",
                "injecttoken unpinned",
            ),
            100,
        )
        .unwrap();

    let _ = service
        .list(&[MemoryTarget::global(), project.clone()], 20)
        .unwrap();
    let _ = service
        .search(
            &[MemoryTarget::global(), project.clone()],
            "injecttoken",
            20,
        )
        .unwrap();
    assert!(
        store
            .memory_entry(&global.id)
            .unwrap()
            .unwrap()
            .last_used_at_ms
            .is_none()
    );
    let injected = service
        .pinned_for_injection(Some("/tmp/memory-inject-project"), 6_000)
        .unwrap();
    let injected_ids = injected
        .iter()
        .map(|entry| entry.id.clone())
        .collect::<Vec<_>>();
    assert!(injected_ids.contains(&global.id));
    assert!(injected_ids.contains(&project_entry.id));
    assert!(!injected_ids.contains(&unpinned.id));
    assert_eq!(
        store
            .memory_entry(&global.id)
            .unwrap()
            .unwrap()
            .last_used_at_ms,
        Some(6_000)
    );
    assert_eq!(
        store
            .memory_entry(&project_entry.id)
            .unwrap()
            .unwrap()
            .last_used_at_ms,
        Some(6_000)
    );
    assert!(
        store
            .memory_entry(&unpinned.id)
            .unwrap()
            .unwrap()
            .last_used_at_ms
            .is_none()
    );
    let _ = service
        .search(&[MemoryTarget::global(), project], "injecttoken", 20)
        .unwrap();
    assert_eq!(
        store
            .memory_entry(&global.id)
            .unwrap()
            .unwrap()
            .last_used_at_ms,
        Some(6_000),
        "manager search after injection does not change last-used"
    );
}

#[test]
fn memory_manager_and_injection_redact_legacy_secrets_without_rewriting_store() {
    let (dir, store, service) = open_service();
    let secret = "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789";
    seed_rows(
        dir.path(),
        "global",
        None,
        "legacy",
        1,
        "Legacy title",
        &format!("content {secret}"),
    );
    let conn = Connection::open(dir.path().join("engine.db")).unwrap();
    conn.execute(
        "UPDATE memory_entries SET pinned = 1 WHERE id = 'legacy-0'",
        [],
    )
    .unwrap();
    drop(conn);
    store
        .set_agent_profile(&format!("profile {secret}"), 100)
        .unwrap();

    let listed = service.list(&[MemoryTarget::global()], 20).unwrap();
    assert_eq!(listed.len(), 1);
    assert!(
        !listed[0].entry.content.contains(secret),
        "manager list exposed raw secret"
    );
    assert!(listed[0].redacted);

    let injected = service.pinned_for_injection(None, 100).unwrap();
    assert_eq!(injected.len(), 1);
    assert!(
        !injected[0].content.contains(secret),
        "agent injection exposed raw secret"
    );

    let profile = service.profile_for_injection().unwrap().unwrap();
    assert!(
        !profile.content.contains(secret),
        "profile injection exposed raw secret"
    );
    assert_eq!(
        profile.content_hash,
        store.agent_profile().unwrap().unwrap().content_hash,
        "redaction must preserve the stored profile hash"
    );

    let stored = store.memory_entry("legacy-0").unwrap().unwrap();
    assert!(
        stored.content.contains(secret),
        "redaction must not rewrite stored data"
    );
}

#[test]
fn memory_overview_counts_only_global_and_current_project() {
    let (_dir, store, service) = open_service();
    let a = MemoryTarget::project("/tmp/memory-overview-a");
    let b = MemoryTarget::project("/tmp/memory-overview-b");
    service.set_profile("abcd", 100).unwrap();
    service
        .create(
            &MemoryTarget::global(),
            memory_input(
                MemoryScope::Global,
                MemoryCategory::Fact,
                "Global one",
                "global one",
            ),
            100,
        )
        .unwrap();
    service
        .create(
            &MemoryTarget::global(),
            memory_input(
                MemoryScope::Global,
                MemoryCategory::Fact,
                "Global two",
                "global two",
            ),
            100,
        )
        .unwrap();
    service
        .create(
            &a,
            memory_input(MemoryScope::Project, MemoryCategory::Fact, "A one", "a one"),
            100,
        )
        .unwrap();
    service
        .create(
            &a,
            memory_input(MemoryScope::Project, MemoryCategory::Fact, "A two", "a two"),
            100,
        )
        .unwrap();
    service
        .create(
            &a,
            memory_input(
                MemoryScope::Project,
                MemoryCategory::Fact,
                "A three",
                "a three",
            ),
            100,
        )
        .unwrap();
    service
        .create(
            &b,
            memory_input(MemoryScope::Project, MemoryCategory::Fact, "B one", "b one"),
            100,
        )
        .unwrap();
    service
        .create(
            &b,
            memory_input(MemoryScope::Project, MemoryCategory::Fact, "B two", "b two"),
            100,
        )
        .unwrap();
    service
        .create(
            &b,
            memory_input(
                MemoryScope::Project,
                MemoryCategory::Fact,
                "B three",
                "b three",
            ),
            100,
        )
        .unwrap();
    service
        .create(
            &b,
            memory_input(
                MemoryScope::Project,
                MemoryCategory::Fact,
                "B four",
                "b four",
            ),
            100,
        )
        .unwrap();
    for (id, target) in [
        ("overview-global-proposal", MemoryTarget::global()),
        ("overview-a-proposal-one", a.clone()),
        ("overview-a-proposal-two", a.clone()),
        ("overview-b-proposal-one", b.clone()),
        ("overview-b-proposal-two", b.clone()),
        ("overview-b-proposal-three", b.clone()),
    ] {
        store
            .insert_memory_proposal(&add_proposal(
                id,
                &target,
                id,
                "overview proposal",
                200,
                50_000,
            ))
            .unwrap();
    }
    let overview = service.overview(Some("/tmp/memory-overview-a")).unwrap();
    assert_eq!(overview.profile_chars, 4);
    assert_eq!(overview.global.entries, 2);
    assert_eq!(overview.global.pending, 1);
    let project = overview.project.clone().expect("current project overview");
    assert_eq!(project.entries, 3);
    assert_eq!(project.pending, 2);
    assert_eq!(overview.pending, 3);
    let global_only = service.overview(None).unwrap();
    assert!(global_only.project.is_none());
    assert_eq!(global_only.pending, 1);
    let overview_b = service.overview(Some("/tmp/memory-overview-b")).unwrap();
    assert_eq!(overview_b.project.unwrap().entries, 4);
    assert_eq!(overview_b.pending, 4);
}

#[test]
fn memory_cross_project_by_id_actions_are_denied() {
    let (_dir, store, service) = open_service();
    let a = MemoryTarget::project("/tmp/memory-cross-a");
    let b = MemoryTarget::project("/tmp/memory-cross-b");
    let entry = service
        .create(
            &a,
            memory_input(
                MemoryScope::Project,
                MemoryCategory::Fact,
                "A memory",
                "memory crossed token",
            ),
            100,
        )
        .unwrap();
    let allowed = vec![MemoryTarget::global(), b.clone()];
    assert!(
        service
            .update(
                &allowed,
                MemoryPatch {
                    id: entry.id.clone(),
                    expected_content_hash: None,
                    category: None,
                    title: Some("Cross-project edit".to_owned()),
                    content: None,
                    tags: None,
                    pinned: None,
                },
                200,
            )
            .is_err()
    );
    assert!(service.set_pinned(&allowed, &entry.id, true, 201).is_err());
    assert!(service.delete(&allowed, &entry.id).is_err());
    assert_eq!(
        store.memory_entry(&entry.id).unwrap().unwrap().title,
        "A memory"
    );

    store
        .insert_memory_proposal(&add_proposal(
            "cross-proposal",
            &a,
            "A proposal",
            "cross proposal content",
            200,
            50_000,
        ))
        .unwrap();
    assert!(
        service
            .review(&allowed, approve("cross-proposal"), 300)
            .is_err()
    );
    assert!(store.memory_proposal("cross-proposal").unwrap().is_some());

    let global = service
        .create(
            &MemoryTarget::global(),
            memory_input(
                MemoryScope::Global,
                MemoryCategory::Fact,
                "Global memory",
                "global cross content",
            ),
            400,
        )
        .unwrap();
    assert!(
        service
            .update(
                &allowed,
                MemoryPatch {
                    id: global.id.clone(),
                    expected_content_hash: None,
                    category: None,
                    title: Some("Global edit allowed".to_owned()),
                    content: None,
                    tags: None,
                    pinned: None,
                },
                400,
            )
            .is_ok(),
        "global memory is allowed from project B"
    );
}

#[test]
fn memory_sweep_expires_only_pending_rows_and_staging() {
    let (dir, store, service) = open_service();
    let now = current_ms();
    let active = service
        .create(
            &MemoryTarget::global(),
            memory_input(
                MemoryScope::Global,
                MemoryCategory::Fact,
                "Active",
                "active token",
            ),
            now - 100_000,
        )
        .unwrap();
    let expired_proposal = add_proposal(
        "sweep-expired-proposal",
        &MemoryTarget::global(),
        "Expired proposal",
        "expired proposal",
        now - 1_000,
        now - 500,
    );
    let live_proposal = add_proposal(
        "sweep-live-proposal",
        &MemoryTarget::global(),
        "Live proposal",
        "live proposal",
        now,
        now + 50_000,
    );
    store.insert_memory_proposal(&expired_proposal).unwrap();
    store.insert_memory_proposal(&live_proposal).unwrap();
    let expired_entry = EntrySeed {
        id: "sweep-expired-entry".to_owned(),
        scope: MemoryScope::Global,
        project_root: None,
    };
    let live_entry = EntrySeed {
        id: "sweep-live-entry".to_owned(),
        scope: MemoryScope::Global,
        project_root: None,
    };
    let expired_items = vec![MemoryImportBatchItemRecord {
        batch_id: "sweep-expired-batch".to_owned(),
        entry_id: expired_entry.id.clone(),
        scope: expired_entry.scope,
        project_root: expired_entry.project_root.clone(),
        title: "Expired batch".to_owned(),
        initial_content_hash: "d".repeat(64),
        initial_updated_at_ms: now - 1_000,
        initial_pinned: false,
    }];
    let expired_batch = import_batch(
        "sweep-expired-batch",
        now - 1_000,
        now - 500,
        false,
        &expired_items,
    );
    store
        .insert_import_batch(&expired_batch, &expired_items)
        .unwrap();
    let live_items = vec![MemoryImportBatchItemRecord {
        batch_id: "sweep-live-batch".to_owned(),
        entry_id: live_entry.id.clone(),
        scope: live_entry.scope,
        project_root: live_entry.project_root.clone(),
        title: "Live batch".to_owned(),
        initial_content_hash: "e".repeat(64),
        initial_updated_at_ms: now,
        initial_pinned: false,
    }];
    let live_batch = import_batch("sweep-live-batch", now, now + 50_000, false, &live_items);
    store.insert_import_batch(&live_batch, &live_items).unwrap();

    let staging = dir.path().join("import-staging");
    for (kind, token) in [
        ("memory", "old-memory-token"),
        ("memory", "fresh-memory-token"),
        ("skills", "old-skill-token"),
        ("skills", "fresh-skill-token"),
    ] {
        let path = staging.join(kind).join(token);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("payload.txt"), "staged").unwrap();
        if token.starts_with("old") {
            age_directory(&path, 16 * 60);
        }
    }

    let report = service.sweep(now).unwrap();
    assert_eq!(report.proposals, 1);
    assert_eq!(report.import_batches, 1);
    assert_eq!(report.import_batch_items, 1);
    assert_eq!(report.staged_previews, 2);
    assert!(store.memory_entry(&active.id).unwrap().is_some());
    assert!(
        store
            .memory_proposal("sweep-expired-proposal")
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .memory_proposal("sweep-live-proposal")
            .unwrap()
            .is_some()
    );
    assert!(store.import_batch("sweep-expired-batch").unwrap().is_none());
    assert!(store.import_batch("sweep-live-batch").unwrap().is_some());
    assert!(!staging.join("memory/old-memory-token").exists());
    assert!(staging.join("memory/fresh-memory-token").exists());
    assert!(!staging.join("skills/old-skill-token").exists());
    assert!(staging.join("skills/fresh-skill-token").exists());
}

struct EntrySeed {
    id: String,
    scope: MemoryScope,
    project_root: Option<String>,
}

#[test]
fn memory_scanner_failures_fail_closed_without_value_retention() {
    let (dir, store, service) = open_service();
    let target = MemoryTarget::global();
    let secret = "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789";
    let error = service
        .create(
            &target,
            memory_input(
                MemoryScope::Global,
                MemoryCategory::Fact,
                "Secret title",
                &format!("content {secret}"),
            ),
            100,
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("secret scan"), "{error}");
    assert!(
        !error.contains(secret),
        "error must not echo the value: {error}"
    );
    assert!(store.memory_entries(&target, 10).unwrap().is_empty());

    let error = service
        .set_profile(&format!("profile {secret}"), 200)
        .unwrap_err()
        .to_string();
    assert!(error.contains("secret scan"), "{error}");
    assert!(!error.contains(secret), "{error}");
    assert!(service.profile().unwrap().is_none());

    let huge = "a".repeat(engine_secrets::MAX_SCAN_BYTES + 1);
    let error = service
        .create(
            &target,
            memory_input(MemoryScope::Global, MemoryCategory::Fact, "Huge", &huge),
            300,
        )
        .unwrap_err();
    assert!(
        matches!(error, engine::MemoryError::Scanner(_)),
        "scanner failure must be distinguished: {error:?}"
    );
    assert!(
        store.memory_entries(&target, 10).unwrap().is_empty(),
        "oversized scanner input must not be stored"
    );
    assert!(store.memory_entries(&target, 10).unwrap().is_empty());
    drop(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn memory_engine_wrappers_derive_current_project_and_deny_cross_project_ids() {
    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let project_a = root.path().join("project-a");
    let project_b = root.path().join("project-b");
    std::fs::create_dir_all(&project_a).unwrap();
    std::fs::create_dir_all(&project_b).unwrap();
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&project_a).await.unwrap();
    let global = engine
        .memory_create(memory_input(
            MemoryScope::Global,
            MemoryCategory::Fact,
            "Global entry",
            "global entry",
        ))
        .await
        .unwrap();
    let project_entry = engine
        .memory_create(memory_input(
            MemoryScope::Project,
            MemoryCategory::Fact,
            "A entry",
            "a entry",
        ))
        .await
        .unwrap();
    assert_eq!(engine.memory_entries(None, None).await.unwrap().len(), 2);
    assert_eq!(
        engine
            .memory_entries(Some(MemoryScope::Project), None)
            .await
            .unwrap()
            .len(),
        1
    );
    let overview = engine.memory_overview().await.unwrap();
    assert_eq!(overview.global.entries, 1);
    assert_eq!(overview.project.unwrap().entries, 1);
    let agent_hits = engine
        .memory_search_agent("global", None, None)
        .await
        .unwrap();
    assert_eq!(agent_hits.len(), 1);
    assert_eq!(agent_hits[0].entry.id, global.id);
    let pinned = engine.memory_set_pinned(&global.id, true).await.unwrap();
    assert!(pinned.entry.pinned);
    let injected = engine.memory_pinned_for_injection().await.unwrap();
    assert!(injected.iter().any(|entry| entry.id == global.id));

    engine.open_project(&project_b).await.unwrap();
    assert!(
        engine
            .memory_entries(Some(MemoryScope::Project), None)
            .await
            .unwrap()
            .is_empty()
    );
    let all = engine.memory_entries(None, None).await.unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].entry.id, global.id);
    let error = engine
        .memory_update(MemoryPatch {
            id: project_entry.id.clone(),
            expected_content_hash: None,
            category: None,
            title: Some("cross project".to_owned()),
            content: None,
            tags: None,
            pinned: None,
        })
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("not found"), "{error}");
    assert!(engine.memory_delete(&project_entry.id).await.is_err());
    assert!(
        engine
            .memory_set_pinned(&project_entry.id, true)
            .await
            .is_err()
    );
    assert!(
        engine
            .memory_update(MemoryPatch {
                id: global.id.clone(),
                expected_content_hash: None,
                category: None,
                title: Some("Global from B".to_owned()),
                content: None,
                tags: None,
                pinned: None,
            })
            .await
            .is_ok()
    );
    let overview = engine.memory_overview().await.unwrap();
    assert!(overview.project.unwrap().entries == 0);
}

async fn delayed_provider() -> DelayedProvider {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (seen_tx, seen_rx) = oneshot::channel();
    let release = Arc::new(Notify::new());
    let release_task = Arc::clone(&release);
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 4096];
        let mut header_end = None;
        while let Ok(read) = socket.read(&mut chunk).await {
            if read == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..read]);
            if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                header_end = Some(position + 4);
                break;
            }
        }
        let header_end = header_end.expect("request headers");
        let headers = String::from_utf8_lossy(&buffer[..header_end]).to_string();
        let length = headers
            .lines()
            .find_map(|line| {
                line.to_ascii_lowercase()
                    .strip_prefix("content-length:")
                    .and_then(|value| value.trim().parse::<usize>().ok())
            })
            .unwrap_or(0);
        while buffer.len() < header_end + length {
            let Ok(read) = socket.read(&mut chunk).await else {
                break;
            };
            if read == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..read]);
        }
        let _ = seen_tx.send(());
        release_task.notified().await;
        let sse = format!(
            "data: {}\n\ndata: [DONE]\n\n",
            json!({"choices": [{"delta": {"content": "memory turn done"}}]})
        );
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{sse}",
            sse.len()
        );
        let _ = socket.write_all(response.as_bytes()).await;
        let _ = socket.shutdown().await;
    });
    DelayedProvider {
        base_url: format!("http://{address}"),
        seen: Some(seen_rx),
        release,
        task,
    }
}

struct DelayedProvider {
    base_url: String,
    seen: Option<oneshot::Receiver<()>>,
    release: Arc<Notify>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for DelayedProvider {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn memory_engine_blocks_destructive_calls_during_an_active_turn() {
    let root = tempdir().unwrap();
    let project = root.path().join("project");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::write(
        project.join("src/app.js"),
        "console.log('memory fixture')\n",
    )
    .unwrap();
    let data = root.path().join("data");
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&project).await.unwrap();
    let mut stub = delayed_provider().await;
    engine
        .ai_save_provider(AiProviderInput {
            id: Some("memory-test".to_owned()),
            name: "Memory test provider".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: stub.base_url.clone(),
            model: "memory-test-model".to_owned(),
            timeout_ms: 30_000,
            context_tokens: 32_000,
            is_default: true,
        })
        .unwrap();
    let session = engine
        .agent_create_session(AgentSessionCreateRequest {
            mode: AgentMode::Ask,
        })
        .await
        .unwrap();
    engine.set_agent_profile("profile content").await.unwrap();
    let entry = engine
        .memory_create(memory_input(
            MemoryScope::Global,
            MemoryCategory::Fact,
            "Active turn target",
            "active turn target",
        ))
        .await
        .unwrap();
    let side_store = Store::open(&data).unwrap();
    side_store
        .insert_memory_proposal(&add_proposal(
            "active-turn-proposal",
            &MemoryTarget::global(),
            "Active turn proposal",
            "active turn proposal content",
            current_ms(),
            current_ms() + 30 * 24 * 60 * 60 * 1_000,
        ))
        .unwrap();
    drop(side_store);

    let (sender, _receiver) = mpsc::unbounded_channel();
    let engine_for_send = engine.clone();
    let session_id = session.id.clone();
    let send_task = tokio::spawn(async move {
        engine_for_send
            .agent_send(
                AgentSendRequest {
                    session_id,
                    prompt: "Say hello.".to_owned(),
                    profile_id: None,
                    consent_remote: false,
                    skill_activations: Vec::new(),
                    context_items: Vec::new(),
                    images: Vec::new(),
                },
                sender,
            )
            .await
    });
    let seen = stub.seen.take().unwrap();
    timeout(Duration::from_secs(60), seen)
        .await
        .expect("provider request timed out")
        .expect("provider request was observed");
    let error = engine
        .memory_clear(MemoryClear::Global)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("agent turn"), "{error}");
    let error = engine
        .memory_delete(&entry.id)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("agent turn"), "{error}");
    let error = engine
        .memory_review(approve("active-turn-proposal"))
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("agent turn"), "{error}");
    let error = engine.set_agent_profile("").await.unwrap_err().to_string();
    assert!(error.contains("agent turn"), "{error}");
    let entries = engine
        .memory_entries(Some(MemoryScope::Global), None)
        .await
        .unwrap();
    assert!(entries.iter().any(|view| view.entry.id == entry.id));
    assert!(engine.agent_profile().await.unwrap().is_some());

    stub.release.notify_one();
    let result = timeout(Duration::from_secs(20), send_task)
        .await
        .expect("agent turn timed out")
        .expect("agent task panicked");
    result.unwrap();
    let rejected = engine
        .memory_review(reject("active-turn-proposal"))
        .await
        .unwrap();
    assert_eq!(rejected.decision, MemoryReviewAction::Reject);
    let report = engine.memory_clear(MemoryClear::Global).await.unwrap();
    assert!(report.entries >= 1);
    assert!(
        engine
            .memory_entries(Some(MemoryScope::Global), None)
            .await
            .unwrap()
            .is_empty()
    );
}

fn sha256_bytes(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn import_entry_json(
    scope: &str,
    category: &str,
    title: &str,
    content: &str,
    pinned: bool,
    tags: &[&str],
) -> Value {
    json!({
        "scope": scope,
        "category": category,
        "title": title,
        "content": content,
        "tags": tags,
        "pinned": pinned,
        "sourceLabel": null,
        "createdAtMs": 1_000,
        "updatedAtMs": 1_000
    })
}

fn import_document_json(
    entries: Vec<Value>,
    profile: Option<&str>,
    project: Option<(&str, &str)>,
) -> Value {
    json!({
        "format": "elucid.agent-memory",
        "version": 1,
        "exportedAtMs": 1_000,
        "project": project.map(|(label, root)| json!({"label": label, "root": root})),
        "profile": profile.map(|content| json!({"content": content, "updatedAtMs": 1_000})),
        "entries": entries
    })
}

fn write_import_file(data_dir: &Path, name: &str, document: &Value) -> PathBuf {
    std::fs::create_dir_all(data_dir).unwrap();
    let path = data_dir.join(name);
    std::fs::write(&path, serde_json::to_vec(document).unwrap()).unwrap();
    path
}

fn open_import_service() -> (
    tempfile::TempDir,
    PathBuf,
    Arc<Store>,
    Arc<MemoryTokenRegistry>,
    MemoryImportService,
) {
    let dir = tempdir().unwrap();
    let data = dir.path().join("data");
    let store = Arc::new(Store::open(&data).unwrap());
    let tokens = Arc::new(MemoryTokenRegistry::new(&data));
    let service = MemoryImportService::new(Arc::clone(&store), &data, Arc::clone(&tokens));
    (dir, data, store, tokens, service)
}

fn import_staging_dir(data_dir: &Path, review_token: &str) -> PathBuf {
    data_dir
        .join("import-staging")
        .join("memory")
        .join(review_token)
}

fn seed_live_batch(store: &Store, id: &str, now: i64) {
    let batch = MemoryImportBatchRecord {
        id: id.to_owned(),
        source_format: "elucid.agent-memory".to_owned(),
        source_version: 1,
        source_digest: "a".repeat(64),
        source_label: None,
        target_mapping: "{}".to_owned(),
        imported_at_ms: now,
        expires_at_ms: now + engine_store::MEMORY_IMPORT_BATCH_TTL_MS,
        status: MemoryImportBatchStatus::Applied,
        profile_replaced: false,
        previous_profile_content: None,
        profile_post_hash: None,
        pins_applied: false,
        entry_count: 0,
    };
    store.insert_import_batch(&batch, &[]).unwrap();
}

fn assert_plaintext_heuristic_warnings(warnings: &[String], canaries: &[&str]) {
    let joined = warnings.join("\n");
    assert!(
        warnings.iter().any(|warning| warning.contains("plaintext")),
        "expected a plaintext warning: {warnings:?}"
    );
    assert!(
        warnings.iter().any(|warning| warning.contains("heuristic")),
        "expected a heuristic/no-guarantee warning: {warnings:?}"
    );
    for canary in canaries {
        assert!(
            !joined.contains(canary),
            "warning text must not echo {canary}: {joined}"
        );
    }
}

fn direct_global_entry(id: &str, title: &str, content: &str) -> MemoryEntryRecord {
    let category = MemoryCategory::Fact;
    let tags: Vec<String> = Vec::new();
    MemoryEntryRecord {
        id: id.to_owned(),
        scope: MemoryScope::Global,
        project_root: None,
        category,
        title: title.to_owned(),
        content: content.to_owned(),
        content_hash: engine_store::memory_content_hash(category, title, content, &tags),
        tags,
        pinned: false,
        origin: MemoryOrigin::User,
        source_session_id: None,
        source_label: None,
        import_batch_id: None,
        created_at_ms: 1_000,
        updated_at_ms: 1_000,
        last_used_at_ms: None,
    }
}

#[test]
fn memory_import_tokens_are_opaque_one_use_purpose_bound_and_expire() {
    let (_dir, data, _store, tokens, service) = open_import_service();
    let now = 10_000;
    let source = write_import_file(
        &data,
        "valid.json",
        &import_document_json(
            vec![import_entry_json(
                "global",
                "fact",
                "Token entry",
                "token entry content",
                false,
                &[],
            )],
            None,
            None,
        ),
    );
    let source_token = service.issue_import_source(&source, now).unwrap();
    assert_eq!(source_token.purpose, PathSelectionPurpose::MemoryImport);
    assert_eq!(
        serde_json::to_value(PathSelectionPurpose::MemoryImport).unwrap(),
        json!("memory_import")
    );
    assert_eq!(
        serde_json::to_value(PathSelectionPurpose::MemoryExport).unwrap(),
        json!("memory_export")
    );
    assert_eq!(source_token.expires_at_ms, now + MEMORY_TOKEN_TTL_MS);
    assert!(source_token.token.starts_with("memsel_"));
    let export_path = data.join("out.json");
    let export_token = service.issue_export_destination(&export_path, now).unwrap();
    assert_eq!(export_token.purpose, PathSelectionPurpose::MemoryExport);
    assert_eq!(export_token.expires_at_ms, now + MEMORY_TOKEN_TTL_MS);

    let error = service
        .preview(&export_token.token, None, None, now)
        .unwrap_err()
        .to_string();
    assert!(error.contains("different operation"), "{error}");

    let preview = service
        .preview(&source_token.token, None, None, now)
        .unwrap();
    assert_eq!(preview.import_count, 1);
    let source_bytes = std::fs::read(&source).unwrap();
    assert_eq!(preview.source_digest, sha256_bytes(&source_bytes));
    assert_eq!(preview.source_bytes, source_bytes.len() as u64);
    assert_eq!(preview.expires_at_ms, now + MEMORY_TOKEN_TTL_MS);
    assert!(preview.review_token.starts_with("memimp_"));
    assert_eq!(tokens.counts().staged_previews, 1);

    let error = service
        .preview(&source_token.token, None, None, now)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("not valid") || error.contains("expired"),
        "{error}"
    );
    let error = service
        .preview(&preview.review_token, None, None, now)
        .unwrap_err()
        .to_string();
    assert!(error.contains("not a file selection token"), "{error}");

    let error = service
        .import(&preview.review_token, &"0".repeat(64), None, None, now)
        .unwrap_err()
        .to_string();
    assert!(error.contains("source digest"), "{error}");
    assert!(!import_staging_dir(&data, &preview.review_token).exists());
    assert_eq!(tokens.counts().staged_previews, 0);
    assert_eq!(
        tokens.counts().staged_tokens,
        0,
        "only import review tokens count as staged tokens"
    );

    let expired_source = service.issue_import_source(&source, now).unwrap();
    let error = service
        .preview(&expired_source.token, None, None, now + MEMORY_TOKEN_TTL_MS)
        .unwrap_err()
        .to_string();
    assert!(error.contains("expired"), "{error}");

    let source_token = service.issue_import_source(&source, now).unwrap();
    let preview = service
        .preview(&source_token.token, None, None, now)
        .unwrap();
    let error = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now + MEMORY_TOKEN_TTL_MS,
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("expired"), "{error}");
    assert!(!import_staging_dir(&data, &preview.review_token).exists());

    let source_token = service.issue_import_source(&source, now).unwrap();
    let preview = service
        .preview(&source_token.token, None, None, now)
        .unwrap();
    std::fs::write(
        import_staging_dir(&data, &preview.review_token).join("source.json"),
        b"{}",
    )
    .unwrap();
    let error = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now,
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("no longer matches"), "{error}");
    assert!(!import_staging_dir(&data, &preview.review_token).exists());

    let source_token = service.issue_import_source(&source, now).unwrap();
    let preview = service
        .preview(&source_token.token, None, None, now)
        .unwrap();
    let result = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now,
        )
        .unwrap();
    assert_eq!(result.imported_entries, 1);
    let error = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now,
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("not valid"), "{error}");
    assert_eq!(tokens.counts().staged_previews, 0);
    assert_eq!(tokens.counts().staged_tokens, 0);
}

#[test]
fn memory_import_preview_refuses_unknown_malformed_oversized_and_empty_inputs() {
    let (_dir, data, store, tokens, service) = open_import_service();
    let now = 10_000;
    let valid_entry =
        || import_entry_json("global", "fact", "Valid entry", "valid content", false, &[]);
    let cases = [
        (
            "bad-format.json",
            {
                let mut value = import_document_json(vec![valid_entry()], None, None);
                value["format"] = json!("hermes.memory");
                value
            },
            "format",
        ),
        (
            "bad-version.json",
            {
                let mut value = import_document_json(vec![valid_entry()], None, None);
                value["version"] = json!(2);
                value
            },
            "version",
        ),
        (
            "empty-title.json",
            import_document_json(
                vec![import_entry_json(
                    "global",
                    "fact",
                    "",
                    "content",
                    false,
                    &[],
                )],
                None,
                None,
            ),
            "title",
        ),
        (
            "empty-content.json",
            import_document_json(
                vec![import_entry_json("global", "fact", "Title", "", false, &[])],
                None,
                None,
            ),
            "content",
        ),
        (
            "project-without-binding.json",
            import_document_json(
                vec![import_entry_json(
                    "project",
                    "fact",
                    "Project entry",
                    "content",
                    false,
                    &[],
                )],
                None,
                None,
            ),
            "project",
        ),
    ];
    for (name, document, expected) in cases {
        let path = write_import_file(&data, name, &document);
        let token = service.issue_import_source(&path, now).unwrap();
        let error = service
            .preview(&token.token, None, None, now)
            .unwrap_err()
            .to_string();
        assert!(error.contains(expected), "{name}: {error}");
        assert_eq!(tokens.counts().staged_previews, 0, "{name}");
    }

    let malformed = data.join("malformed.json");
    std::fs::write(&malformed, b"{ not json").unwrap();
    let token = service.issue_import_source(&malformed, now).unwrap();
    let error = service
        .preview(&token.token, None, None, now)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("not valid") && error.contains("JSON"),
        "{error}"
    );

    let many_entries = (0..=1_000)
        .map(|index| {
            import_entry_json(
                "global",
                "fact",
                &format!("Entry {index}"),
                "entry content",
                false,
                &[],
            )
        })
        .collect::<Vec<_>>();
    let many = write_import_file(
        &data,
        "many.json",
        &import_document_json(many_entries, None, None),
    );
    let token = service.issue_import_source(&many, now).unwrap();
    let error = service
        .preview(&token.token, None, None, now)
        .unwrap_err()
        .to_string();
    assert!(error.contains("1001") && error.contains("limit"), "{error}");

    let large = data.join("large.json");
    std::fs::write(&large, vec![b'x'; MEMORY_IMPORT_MAX_BYTES + 1]).unwrap();
    let token = service.issue_import_source(&large, now).unwrap();
    let error = service
        .preview(&token.token, None, None, now)
        .unwrap_err()
        .to_string();
    assert!(error.contains("limit"), "{error}");
    assert!(
        store
            .memory_entries(&MemoryTarget::global(), 10)
            .unwrap()
            .is_empty()
    );

    let secret = "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789";
    let secret_doc = import_document_json(
        vec![import_entry_json(
            "global",
            "fact",
            "Secret entry",
            &format!("secret content {secret}"),
            false,
            &[],
        )],
        None,
        None,
    );
    let secret_path = write_import_file(&data, "secret.json", &secret_doc);
    let token = service.issue_import_source(&secret_path, now).unwrap();
    let error = service
        .preview(&token.token, None, None, now)
        .unwrap_err()
        .to_string();
    assert!(error.contains("secret scan"), "{error}");
    assert!(
        !error.contains(secret),
        "error must not carry the value: {error}"
    );
    assert!(
        store
            .memory_entries(&MemoryTarget::global(), 10)
            .unwrap()
            .is_empty()
    );
    assert!(store.import_batches(10).unwrap().is_empty());
    assert_eq!(tokens.counts().staged_previews, 0);

    // The raw file scan cannot see a JSON-escaped secret; the parsed-field
    // scan must still block it without storing or echoing the value.
    let escaped_path = data.join("escaped-secret.json");
    let escaped_document = serde_json::to_string(&import_document_json(
        vec![import_entry_json(
            "global",
            "fact",
            "Escaped secret",
            "__ESCAPED_SECRET__",
            false,
            &[],
        )],
        None,
        None,
    ))
    .unwrap()
    .replace(
        "__ESCAPED_SECRET__",
        "\\u0073k-proj-abcdefghijklmnopqrstuvwxyz0123456789",
    );
    std::fs::write(&escaped_path, escaped_document).unwrap();
    let token = service.issue_import_source(&escaped_path, now).unwrap();
    let error = service
        .preview(&token.token, None, None, now)
        .unwrap_err()
        .to_string();
    assert!(error.contains("secret scan"), "{error}");
    assert!(!error.contains(secret), "{error}");

    // A scanner work-budget failure also blocks before any storage.
    let many_secrets = (0..100)
        .map(|index| {
            import_entry_json(
                "global",
                "fact",
                &format!("Bulk secret {index}"),
                &vec![secret; 50].join("\n"),
                false,
                &[],
            )
        })
        .collect::<Vec<_>>();
    let bulk = write_import_file(
        &data,
        "bulk-secrets.json",
        &import_document_json(many_secrets, None, None),
    );
    let token = service.issue_import_source(&bulk, now).unwrap();
    let error = service
        .preview(&token.token, None, None, now)
        .unwrap_err()
        .to_string();
    assert!(error.contains("secret scan failed"), "{error}");
    assert!(!error.contains(secret), "{error}");
    assert!(
        store
            .memory_entries(&MemoryTarget::global(), 10)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn memory_import_preview_reports_duplicates_mapping_and_profile_diff() {
    let (_dir, data, store, _tokens, service) = open_import_service();
    let now = 10_000;
    let project_root = "/tmp/project-a";
    let memory = MemoryService::new(Arc::clone(&store), data.clone());
    memory.set_profile("current profile", now).unwrap();
    memory
        .create(
            &MemoryTarget::global(),
            memory_input(
                MemoryScope::Global,
                MemoryCategory::Fact,
                "Existing global",
                "existing global content",
            ),
            now,
        )
        .unwrap();
    memory
        .create(
            &MemoryTarget::project(project_root),
            memory_input(
                MemoryScope::Project,
                MemoryCategory::Fact,
                "Existing project",
                "existing project content",
            ),
            now,
        )
        .unwrap();
    let document = import_document_json(
        vec![
            import_entry_json(
                "global",
                "fact",
                "Existing global",
                "existing global content",
                false,
                &[],
            ),
            import_entry_json(
                "global",
                "fact",
                "New global",
                "new global content",
                false,
                &[],
            ),
            import_entry_json(
                "project",
                "fact",
                "Existing project",
                "existing project content",
                false,
                &[],
            ),
            import_entry_json(
                "project",
                "fact",
                "New project",
                "new project content",
                false,
                &[],
            ),
            import_entry_json(
                "global",
                "fact",
                "Same file",
                "same file content",
                false,
                &[],
            ),
            import_entry_json(
                "global",
                "fact",
                "Same file",
                "same file content",
                false,
                &[],
            ),
        ],
        Some("imported profile"),
        Some(("source-project", "/tmp/source-project")),
    );
    let source = write_import_file(&data, "mapping.json", &document);
    let current = MemoryImportOptions {
        project_mapping: MemoryImportProjectMapping::CurrentProject,
        replace_profile: false,
        preserve_pins: false,
    };
    let token = service.issue_import_source(&source, now).unwrap();
    let preview = service
        .preview(&token.token, Some(current.clone()), Some(project_root), now)
        .unwrap();
    assert_eq!(preview.entry_count, 6);
    assert_eq!(preview.duplicate_count, 3);
    assert_eq!(preview.import_count, 3);
    assert_eq!(preview.pinned_source_count, 0);
    assert_eq!(preview.pinned_import_count, 0);
    assert!(preview.profile_present);
    assert!(!preview.profile_replacement);
    assert!(preview.can_import);
    assert_eq!(preview.options, current);
    assert_eq!(
        preview.source_project.as_ref().unwrap().label,
        "source-project"
    );
    assert_eq!(
        preview.source_project.as_ref().unwrap().root,
        "/tmp/source-project"
    );
    assert_eq!(preview.current_project.as_ref().unwrap().root, project_root);
    assert!(preview.entries[0].duplicate);
    assert!(preview.entries[0].duplicate_of.is_none());
    assert_eq!(preview.entries[0].target, MemoryScope::Global);
    assert!(!preview.entries[1].duplicate);
    assert!(preview.entries[2].duplicate);
    assert_eq!(preview.entries[2].target, MemoryScope::Project);
    assert!(!preview.entries[3].duplicate);
    assert_eq!(preview.entries[3].target, MemoryScope::Project);
    assert!(!preview.entries[4].duplicate);
    assert!(preview.entries[5].duplicate);
    assert_eq!(preview.entries[5].duplicate_of, Some(4));
    assert_eq!(
        preview.entries[4].content_hash,
        preview.entries[5].content_hash
    );
    assert_eq!(preview.entries[0].content_hash.len(), 64);
    let diff = preview.profile_diff.as_ref().unwrap();
    assert!(diff.changed);
    assert!(diff.lines.iter().any(|line| {
        line.kind == MemoryProfileDiffLineKind::Removed && line.text == "current profile"
    }));
    assert!(diff.lines.iter().any(|line| {
        line.kind == MemoryProfileDiffLineKind::Added && line.text == "imported profile"
    }));
    assert_eq!(preview.effects.import_entries, 3);
    assert_eq!(preview.effects.duplicate_entries, 3);
    assert_eq!(preview.effects.global.entries_before, 1);
    assert_eq!(preview.effects.global.entries_after, 3);
    assert_eq!(preview.effects.project.as_ref().unwrap().entries_before, 1);
    assert_eq!(preview.effects.project.as_ref().unwrap().entries_after, 2);

    let token = service.issue_import_source(&source, now).unwrap();
    let global_options = MemoryImportOptions {
        project_mapping: MemoryImportProjectMapping::Global,
        replace_profile: false,
        preserve_pins: false,
    };
    let global_preview = service
        .preview(&token.token, Some(global_options), None, now)
        .unwrap();
    assert_eq!(global_preview.duplicate_count, 2);
    assert_eq!(global_preview.import_count, 4);
    assert!(!global_preview.entries[2].duplicate);
    assert_eq!(global_preview.entries[2].target, MemoryScope::Global);
    assert_eq!(
        global_preview.options.project_mapping,
        MemoryImportProjectMapping::Global
    );

    let token = service.issue_import_source(&source, now).unwrap();
    let error = service
        .preview(&token.token, Some(current.clone()), None, now)
        .unwrap_err()
        .to_string();
    assert!(error.contains("no project is open"), "{error}");

    let token = service.issue_import_source(&source, now).unwrap();
    let default_preview = service.preview(&token.token, None, None, now).unwrap();
    assert_eq!(
        default_preview.options.project_mapping,
        MemoryImportProjectMapping::Global
    );

    let token = service.issue_import_source(&source, now).unwrap();
    let preview = service
        .preview(&token.token, Some(current), Some(project_root), now)
        .unwrap();
    let result = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            Some(project_root),
            now,
        )
        .unwrap();
    assert_eq!(result.imported_entries, 3);
    assert_eq!(result.skipped_duplicates, 3);
    assert!(!result.profile_replaced);
    assert_eq!(
        store
            .memory_entries(&MemoryTarget::global(), 20)
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        store
            .memory_entries(&MemoryTarget::project(project_root), 20)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        store.agent_profile().unwrap().unwrap().content,
        "current profile",
        "the profile is left alone unless replacement is opted in"
    );
    let stored_batch = store.import_batch(&result.batch_id).unwrap().unwrap();
    assert_eq!(
        stored_batch.entry_count,
        u64::try_from(store.import_batch_items(&result.batch_id).unwrap().len()).unwrap()
    );
    assert_eq!(stored_batch.entry_count, 3);
    assert_eq!(
        store
            .memory_entries(&MemoryTarget::global(), 20)
            .unwrap()
            .iter()
            .filter(|entry| entry.title == "Existing global")
            .count(),
        1
    );
    assert_eq!(
        store
            .memory_entries(&MemoryTarget::project(project_root), 20)
            .unwrap()
            .iter()
            .filter(|entry| entry.title == "Existing project")
            .count(),
        1
    );
}

#[test]
fn memory_import_pin_preservation_is_opt_in_and_prechecks_the_budget() {
    let (_dir, data, store, _tokens, service) = open_import_service();
    let now = 10_000;
    let memory = MemoryService::new(Arc::clone(&store), data.clone());
    let existing = memory
        .create(
            &MemoryTarget::global(),
            MemoryInput {
                scope: MemoryScope::Global,
                category: MemoryCategory::Fact,
                title: "Pinned existing".to_owned(),
                content: "p".repeat(3_990),
                tags: Vec::new(),
                pinned: true,
            },
            now,
        )
        .unwrap();
    let document = import_document_json(
        vec![import_entry_json(
            "global",
            "fact",
            "Pinned import",
            "pinned imported content",
            true,
            &[],
        )],
        None,
        None,
    );
    let source = write_import_file(&data, "pinned.json", &document);
    let preserve = MemoryImportOptions {
        project_mapping: MemoryImportProjectMapping::Global,
        replace_profile: false,
        preserve_pins: true,
    };
    let token = service.issue_import_source(&source, now).unwrap();
    let refused = service
        .preview(&token.token, Some(preserve.clone()), None, now)
        .unwrap();
    assert!(!refused.can_import);
    assert_eq!(refused.pinned_source_count, 1);
    assert_eq!(refused.pinned_import_count, 1);
    assert_eq!(refused.effects.pinned_import, 1);
    assert!(
        refused
            .blocking_reasons
            .iter()
            .any(|reason| reason.contains("pinned memory budget")),
        "{:?}",
        refused.blocking_reasons
    );

    let token = service.issue_import_source(&source, now).unwrap();
    let preview = service.preview(&token.token, None, None, now).unwrap();
    assert!(preview.can_import);
    assert_eq!(preview.pinned_import_count, 0);
    let result = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now,
        )
        .unwrap();
    assert_eq!(result.pinned_entries, 0);
    assert!(!result.pins_applied);
    let imported = store
        .memory_entries(&MemoryTarget::global(), 20)
        .unwrap()
        .into_iter()
        .find(|entry| entry.title == "Pinned import")
        .unwrap();
    assert!(!imported.pinned);
    assert!(
        !store
            .import_batch(&result.batch_id)
            .unwrap()
            .unwrap()
            .pins_applied
    );

    memory
        .set_pinned(&[MemoryTarget::global()], &existing.id, false, now + 1)
        .unwrap();
    let second_document = import_document_json(
        vec![import_entry_json(
            "global",
            "fact",
            "Pinned import two",
            "pinned imported content two",
            true,
            &[],
        )],
        None,
        None,
    );
    let second_source = write_import_file(&data, "pinned-two.json", &second_document);
    let token = service.issue_import_source(&second_source, now).unwrap();
    let preview = service
        .preview(&token.token, Some(preserve), None, now)
        .unwrap();
    assert!(preview.can_import);
    assert_eq!(preview.pinned_import_count, 1);
    assert_eq!(preview.effects.pinned_import, 1);
    let result = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now,
        )
        .unwrap();
    assert_eq!(result.pinned_entries, 1);
    assert!(result.pins_applied);
    let imported = store
        .memory_entries(&MemoryTarget::global(), 20)
        .unwrap()
        .into_iter()
        .find(|entry| entry.title == "Pinned import two")
        .unwrap();
    assert!(imported.pinned);
    assert!(
        store
            .import_batch(&result.batch_id)
            .unwrap()
            .unwrap()
            .pins_applied
    );
}

#[test]
fn memory_import_profile_is_left_alone_or_replaced_and_restored_on_undo() {
    let (_dir, data, store, _tokens, service) = open_import_service();
    let now = 10_000;
    let memory = MemoryService::new(Arc::clone(&store), data.clone());
    memory.set_profile("old profile", now).unwrap();

    let with_profile = import_document_json(
        vec![import_entry_json(
            "global",
            "fact",
            "Profile entry",
            "profile entry content",
            false,
            &[],
        )],
        Some("new profile"),
        None,
    );
    let path = write_import_file(&data, "with-profile.json", &with_profile);
    let token = service.issue_import_source(&path, now).unwrap();
    let preview = service.preview(&token.token, None, None, now).unwrap();
    assert!(preview.profile_present);
    assert!(!preview.profile_replacement);
    assert!(preview.profile_diff.as_ref().unwrap().changed);
    let result = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now,
        )
        .unwrap();
    assert!(!result.profile_replaced);
    assert_eq!(
        store.agent_profile().unwrap().unwrap().content,
        "old profile"
    );
    assert!(
        !store
            .import_batch(&result.batch_id)
            .unwrap()
            .unwrap()
            .profile_replaced
    );

    let profile_only = import_document_json(vec![], Some("only profile"), None);
    let path = write_import_file(&data, "profile-only.json", &profile_only);
    let replace = MemoryImportOptions {
        project_mapping: MemoryImportProjectMapping::Global,
        replace_profile: true,
        preserve_pins: false,
    };
    let token = service.issue_import_source(&path, now).unwrap();
    let preview = service
        .preview(&token.token, Some(replace.clone()), None, now)
        .unwrap();
    assert_eq!(preview.entry_count, 0);
    assert_eq!(preview.import_count, 0);
    assert!(preview.profile_replacement);
    assert!(preview.can_import);
    let result = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now,
        )
        .unwrap();
    assert_eq!(result.imported_entries, 0);
    assert!(result.profile_replaced);
    assert!(result.profile_previously_present);
    assert_eq!(
        store.agent_profile().unwrap().unwrap().content,
        "only profile"
    );
    let batch = store.import_batch(&result.batch_id).unwrap().unwrap();
    assert_eq!(batch.entry_count, 0);
    assert!(batch.profile_replaced);
    assert_eq!(
        batch.previous_profile_content.as_deref(),
        Some("old profile")
    );
    assert_eq!(
        batch.profile_post_hash.as_deref(),
        Some(profile_content_hash("only profile").as_str())
    );
    assert_eq!(batch.expires_at_ms - batch.imported_at_ms, 7_776_000_000);
    assert!(
        store
            .import_batch_items(&result.batch_id)
            .unwrap()
            .is_empty()
    );
    let batches = service.batches(None, now).unwrap();
    let listed = batches
        .iter()
        .find(|view| view.id == result.batch_id)
        .unwrap();
    assert!(listed.profile_restore_available);
    assert!(listed.profile_previous_present);
    assert_eq!(listed.entry_count, 0);

    let outcome = service.undo(&result.batch_id, None, now + 1).unwrap();
    assert!(outcome.profile_restored);
    assert!(!outcome.profile_cleared);
    assert!(!outcome.profile_conflict);
    assert!(outcome.profile_snapshot_dropped);
    assert_eq!(outcome.entries_removed, 0);
    assert_eq!(outcome.items_remaining, 0);
    assert!(outcome.batch_deleted);
    assert_eq!(
        store.agent_profile().unwrap().unwrap().content,
        "old profile"
    );
    assert!(store.import_batch(&result.batch_id).unwrap().is_none());

    let skipped_profile = import_document_json(vec![], Some("unused profile"), None);
    let path = write_import_file(&data, "skipped-profile.json", &skipped_profile);
    let token = service.issue_import_source(&path, now).unwrap();
    let preview = service
        .preview(
            &token.token,
            Some(MemoryImportOptions {
                project_mapping: MemoryImportProjectMapping::Global,
                replace_profile: false,
                preserve_pins: false,
            }),
            None,
            now,
        )
        .unwrap();
    assert!(!preview.profile_replacement);
    assert!(!preview.can_import);
    assert!(
        preview
            .blocking_reasons
            .iter()
            .any(|reason| reason.contains("nothing to import")),
        "{:?}",
        preview.blocking_reasons
    );
}

#[test]
fn memory_import_batch_limit_blocks_the_101st_preview_and_apply() {
    let (_dir, data, store, _tokens, service) = open_import_service();
    let now = 10_000;
    for index in 0..99 {
        seed_live_batch(&store, &format!("live-{index}"), now);
    }
    let document = import_document_json(
        vec![import_entry_json(
            "global",
            "fact",
            "Batch cap entry",
            "batch cap content",
            false,
            &[],
        )],
        None,
        None,
    );
    let source = write_import_file(&data, "cap.json", &document);
    let token = service.issue_import_source(&source, now).unwrap();
    let preview = service.preview(&token.token, None, None, now).unwrap();
    assert!(preview.can_import);
    assert_eq!(preview.effects.live_batches, 99);
    assert_eq!(preview.effects.live_batch_limit, 100);

    seed_live_batch(&store, "live-99", now);
    let error = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now,
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("batch limit"), "{error}");
    assert!(
        store
            .memory_entries(&MemoryTarget::global(), 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(store.import_batches(200).unwrap().len(), 100);
    for index in 0..100 {
        assert!(
            store
                .import_batch(&format!("live-{index}"))
                .unwrap()
                .is_some()
        );
    }
    assert!(!import_staging_dir(&data, &preview.review_token).exists());

    let token = service.issue_import_source(&source, now).unwrap();
    let blocked = service.preview(&token.token, None, None, now).unwrap();
    assert!(!blocked.can_import);
    assert!(
        blocked
            .blocking_reasons
            .iter()
            .any(|reason| reason.contains("batch limit")),
        "{:?}",
        blocked.blocking_reasons
    );
    assert_eq!(blocked.import_count, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn memory_import_export_is_versioned_scoped_and_refuses_overwrite() {
    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let project_a = root.path().join("project-a");
    let project_b = root.path().join("project-b");
    std::fs::create_dir_all(project_a.join("src")).unwrap();
    std::fs::create_dir_all(project_b.join("src")).unwrap();
    std::fs::write(project_a.join("src/app.js"), "console.log('a')\n").unwrap();
    std::fs::write(project_b.join("src/app.js"), "console.log('b')\n").unwrap();
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&project_a).await.unwrap();
    engine.set_agent_profile("profile content").await.unwrap();
    let mut global_input = memory_input(
        MemoryScope::Global,
        MemoryCategory::Fact,
        "Global pinned",
        "global pinned content",
    );
    global_input.pinned = true;
    engine.memory_create(global_input).await.unwrap();
    let mut project_input = memory_input(
        MemoryScope::Project,
        MemoryCategory::Fact,
        "Project A entry",
        "project a content",
    );
    project_input.pinned = true;
    engine.memory_create(project_input).await.unwrap();

    engine.open_project(&project_b).await.unwrap();
    engine
        .memory_create(memory_input(
            MemoryScope::Project,
            MemoryCategory::Fact,
            "Project B canary",
            "project b canary content",
        ))
        .await
        .unwrap();
    engine.open_project(&project_a).await.unwrap();

    let now = current_ms();
    let side_store = Store::open(&data).unwrap();
    let mut source_proposal = add_proposal(
        "source-label-proposal",
        &MemoryTarget::global(),
        "Source label entry",
        "source label content",
        now,
        now + 30 * 24 * 60 * 60 * 1_000,
    );
    source_proposal.source_label = Some("Source session label".to_owned());
    side_store.insert_memory_proposal(&source_proposal).unwrap();
    side_store
        .insert_memory_proposal(&add_proposal(
            "pending-proposal",
            &MemoryTarget::global(),
            "Pending export canary",
            "pending export canary content",
            now,
            now + 30 * 24 * 60 * 60 * 1_000,
        ))
        .unwrap();
    drop(side_store);
    engine
        .memory_review(approve("source-label-proposal"))
        .await
        .unwrap();

    let export_path = root.path().join("memory-export.json");
    let token = engine
        .issue_memory_export_selection(export_path.clone())
        .unwrap();
    assert_eq!(token.purpose, PathSelectionPurpose::MemoryExport);
    let result = engine.memory_export(&token.token).await.unwrap();
    assert_eq!(result.format, "elucid.agent-memory");
    assert_eq!(result.version, 1);
    assert_eq!(result.entries, 3);
    assert_eq!(result.pinned_entries, 2);
    assert!(result.profile_included);
    assert!(result.destination_label.ends_with("memory-export.json"));
    let bytes = std::fs::read(&export_path).unwrap();
    assert_eq!(result.bytes, bytes.len() as u64);
    assert_eq!(result.sha256, sha256_bytes(&bytes));
    let error = engine
        .memory_export(&token.token)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("not valid") || error.contains("expired"),
        "an export token is one-use: {error}"
    );

    let value: Value = serde_json::from_slice(&bytes).unwrap();
    let object = value.as_object().unwrap();
    let mut keys = object.keys().cloned().collect::<Vec<_>>();
    keys.sort();
    assert_eq!(
        keys,
        vec![
            "entries",
            "exportedAtMs",
            "format",
            "profile",
            "project",
            "version"
        ]
    );
    assert_eq!(value["format"], "elucid.agent-memory");
    assert_eq!(value["version"], 1);
    assert_eq!(value["profile"]["content"], "profile content");
    assert!(value["profile"]["updatedAtMs"].is_i64());
    let canonical_a = project_a.canonicalize().unwrap();
    assert_eq!(
        value["project"]["root"],
        canonical_a.to_string_lossy().as_ref()
    );
    assert_eq!(value["project"]["label"], "project-a");
    let entries = value["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 3);
    let mut entry_keys = entries[0]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    entry_keys.sort();
    assert_eq!(
        entry_keys,
        vec![
            "category",
            "content",
            "createdAtMs",
            "pinned",
            "scope",
            "sourceLabel",
            "tags",
            "title",
            "updatedAtMs"
        ]
    );
    let find_entry = |title: &str| {
        entries
            .iter()
            .find(|entry| entry["title"] == title)
            .unwrap_or_else(|| panic!("missing exported entry {title}"))
    };
    assert_eq!(find_entry("Global pinned")["scope"], "global");
    assert_eq!(find_entry("Global pinned")["pinned"], true);
    assert_eq!(find_entry("Project A entry")["scope"], "project");
    assert_eq!(find_entry("Project A entry")["pinned"], true);
    let source_label_entry = find_entry("Source label entry");
    assert_eq!(source_label_entry["sourceLabel"], "Source session label");
    assert!(
        entries
            .iter()
            .all(|entry| entry["title"] != "Project B canary")
    );
    assert!(
        entries
            .iter()
            .all(|entry| entry.get("id").is_none() && entry.get("sourceSessionId").is_none())
    );
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(
        !text.contains("Project B canary"),
        "other projects must not leak"
    );
    assert!(!text.contains("pending export canary"));
    assert!(!text.contains("proposals"));
    assert!(!text.contains("importBatches"));

    let error = engine
        .memory_export(
            &engine
                .issue_memory_export_selection(export_path.clone())
                .unwrap()
                .token,
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("already exists"), "{error}");
    assert_eq!(std::fs::read(&export_path).unwrap(), bytes);
}

#[test]
fn memory_import_export_rescans_and_refuses_retained_secrets_and_scanner_failure() {
    let (_dir, data, store, _tokens, service) = open_import_service();
    let now = 10_000;
    let secret = "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789";
    store
        .set_agent_profile(&format!("profile {secret}"), 500)
        .unwrap();
    let destination = data.join("profile-export.json");
    let token = service.issue_export_destination(&destination, now).unwrap();
    let error = service
        .export(&token.token, None, now)
        .unwrap_err()
        .to_string();
    assert!(error.contains("secret scan"), "{error}");
    assert!(
        !error.contains(secret),
        "the error must not echo the value: {error}"
    );
    assert!(!destination.exists());
    store.clear_agent_profile().unwrap();

    let entry = direct_global_entry(
        "secret-entry",
        "Secret entry",
        &format!("entry contains {secret}"),
    );
    store.insert_memory_entry(&entry).unwrap();
    let destination = data.join("entry-export.json");
    let token = service.issue_export_destination(&destination, now).unwrap();
    let error = service
        .export(&token.token, None, now)
        .unwrap_err()
        .to_string();
    assert!(error.contains("secret scan"), "{error}");
    assert!(!error.contains(secret), "{error}");
    assert!(!destination.exists());

    let (_bulk_dir, bulk_data, bulk_store, _bulk_tokens, bulk_service) = open_import_service();
    for index in 0..100 {
        let content = (0..50)
            .map(|occurrence| {
                format!("sk-proj-{index:04}{occurrence:04}abcdefghijklmnopqrstuvwxyz0123456789")
            })
            .collect::<Vec<_>>()
            .join(" ");
        bulk_store
            .insert_memory_entry(&direct_global_entry(
                &format!("bulk-{index}"),
                &format!("Bulk {index}"),
                &content,
            ))
            .unwrap();
    }
    let destination = bulk_data.join("bulk-export.json");
    let token = bulk_service
        .issue_export_destination(&destination, now)
        .unwrap();
    let error = bulk_service
        .export(&token.token, None, now)
        .unwrap_err()
        .to_string();
    assert!(error.contains("secret scan failed"), "{error}");
    assert!(!error.contains(secret), "{error}");
    assert!(!destination.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn memory_import_applies_previewed_file_and_undo_reports_exact_counts() {
    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let project = root.path().join("project");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::write(project.join("src/app.js"), "console.log('import')\n").unwrap();
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&project).await.unwrap();
    engine.set_agent_profile("old profile").await.unwrap();
    let document = import_document_json(
        vec![
            import_entry_json(
                "global",
                "fact",
                "Import remove",
                "remove content",
                false,
                &[],
            ),
            import_entry_json(
                "global",
                "fact",
                "Import change",
                "change content",
                false,
                &[],
            ),
            import_entry_json(
                "global",
                "fact",
                "Import delete",
                "delete content",
                false,
                &[],
            ),
            import_entry_json(
                "project",
                "fact",
                "Import project keep",
                "project keep content",
                false,
                &[],
            ),
        ],
        Some("new profile"),
        Some(("source-project", "/tmp/source-project")),
    );
    let source = write_import_file(&data, "undo.json", &document);
    let options = MemoryImportOptions {
        project_mapping: MemoryImportProjectMapping::CurrentProject,
        replace_profile: true,
        preserve_pins: false,
    };
    let token = engine.issue_memory_import_selection(source).unwrap();
    let preview = engine
        .memory_import_preview(&token.token, Some(options.clone()))
        .await
        .unwrap();
    assert!(preview.can_import);
    assert!(preview.profile_replacement);
    assert!(preview.profile_diff.as_ref().unwrap().changed);
    assert_eq!(preview.import_count, 4);
    assert_eq!(preview.duplicate_count, 0);
    let counts = engine.memory_staging_counts();
    assert_eq!(counts.staged_previews, 1);
    assert_eq!(counts.staged_tokens, 1);
    let result = engine
        .memory_import(&preview.review_token, &preview.source_digest, None)
        .await
        .unwrap();
    assert_eq!(result.imported_entries, 4);
    assert_eq!(result.skipped_duplicates, 0);
    assert_eq!(result.entry_ids.len(), 4);
    assert!(result.profile_replaced);
    assert!(result.profile_previously_present);
    assert_eq!(result.target_mapping.global_entries, 3);
    assert_eq!(result.target_mapping.project_entries, 1);
    assert_eq!(
        result.target_mapping.project_mapping,
        MemoryImportProjectMapping::CurrentProject
    );
    let counts = engine.memory_staging_counts();
    assert_eq!(counts.staged_previews, 0);
    assert_eq!(counts.staged_tokens, 0);
    assert_eq!(
        engine.agent_profile().await.unwrap().unwrap().content,
        "new profile"
    );
    let side_store = Store::open(&data).unwrap();
    let batch = side_store.import_batch(&result.batch_id).unwrap().unwrap();
    assert_eq!(batch.entry_count, 4);
    assert_eq!(
        side_store
            .import_batch_items(&result.batch_id)
            .unwrap()
            .len(),
        4,
        "entry_count must match the items"
    );
    assert_eq!(
        batch.previous_profile_content.as_deref(),
        Some("old profile")
    );
    assert_eq!(
        batch.profile_post_hash.as_deref(),
        Some(profile_content_hash("new profile").as_str())
    );
    let batches = engine.memory_import_batches().await.unwrap();
    assert_eq!(batches.len(), 1);
    assert_eq!(
        batches[0].expires_at_ms - batches[0].imported_at_ms,
        7_776_000_000
    );
    assert_eq!(batches[0].entry_count, 4);
    assert!(batches[0].profile_restore_available);
    assert_eq!(batches[0].status, MemoryImportBatchStatus::Applied);
    assert_eq!(
        batches[0].target_mapping["projectMapping"],
        "currentProject"
    );
    assert_eq!(batches[0].target_mapping["globalEntries"], 3);
    assert_eq!(batches[0].target_mapping["projectEntries"], 1);
    assert_eq!(
        batches[0].source_project.as_ref().unwrap().label,
        "source-project"
    );

    let entries = engine.memory_entries(None, None).await.unwrap();
    let entry = |title: &str| {
        entries
            .iter()
            .find(|view| view.entry.title == title)
            .unwrap_or_else(|| panic!("missing entry {title}"))
            .entry
            .clone()
    };
    let remove = entry("Import remove");
    let change = entry("Import change");
    let delete = entry("Import delete");
    let pin = entry("Import project keep");
    engine
        .memory_update(MemoryPatch {
            id: change.id.clone(),
            expected_content_hash: Some(change.content_hash.clone()),
            category: None,
            title: Some("Edited after import".to_owned()),
            content: Some("edited after import".to_owned()),
            tags: None,
            pinned: None,
        })
        .await
        .unwrap();
    engine.memory_delete(&delete.id).await.unwrap();
    engine.memory_set_pinned(&pin.id, true).await.unwrap();
    engine
        .set_agent_profile("user changed profile")
        .await
        .unwrap();

    let outcome = engine.memory_import_undo(&result.batch_id).await.unwrap();
    assert_eq!(outcome.entries_removed, 1);
    assert_eq!(outcome.entries_changed, 1);
    assert_eq!(outcome.entries_deleted, 1);
    assert_eq!(outcome.entries_pin_changed, 1);
    assert!(!outcome.profile_restored);
    assert!(outcome.profile_conflict);
    assert!(outcome.profile_snapshot_dropped);
    assert_eq!(outcome.items_removed, 1);
    assert_eq!(outcome.items_remaining, 3);
    assert!(!outcome.batch_deleted);
    assert_eq!(outcome.conflicts.len(), 4);
    assert!(
        outcome
            .conflicts
            .iter()
            .any(|conflict| { conflict.kind == MemoryImportUndoConflictKind::Profile })
    );
    assert!(outcome.conflicts.iter().any(|conflict| {
        conflict.kind == MemoryImportUndoConflictKind::PinChanged
            && conflict.entry_id.as_deref() == Some(pin.id.as_str())
    }));
    assert_eq!(
        engine.agent_profile().await.unwrap().unwrap().content,
        "user changed profile"
    );
    let entries = engine.memory_entries(None, None).await.unwrap();
    assert!(entries.iter().all(|view| view.entry.id != remove.id));
    assert!(
        entries.iter().any(|view| {
            view.entry.title == "Edited after import" && view.entry.id == change.id
        })
    );
    assert!(entries.iter().all(|view| view.entry.id != delete.id));
    assert!(
        entries
            .iter()
            .any(|view| { view.entry.id == pin.id && view.entry.pinned })
    );
    let batches = engine.memory_import_batches().await.unwrap();
    let listed = batches
        .iter()
        .find(|view| view.id == result.batch_id)
        .unwrap();
    assert!(!listed.profile_restore_available);
    assert_eq!(listed.entry_count, 3);
    let stored = side_store.import_batch(&result.batch_id).unwrap().unwrap();
    assert!(!stored.profile_replaced);
    assert_eq!(stored.entry_count, 3);
    assert_eq!(
        side_store
            .import_batch_items(&result.batch_id)
            .unwrap()
            .len(),
        3
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn memory_import_batches_and_undo_are_scoped_to_the_current_project() {
    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let project_a = root.path().join("project-a");
    let project_b = root.path().join("project-b");
    std::fs::create_dir_all(project_a.join("src")).unwrap();
    std::fs::create_dir_all(project_b.join("src")).unwrap();
    std::fs::write(project_a.join("src/app.js"), "console.log('a')\n").unwrap();
    std::fs::write(project_b.join("src/app.js"), "console.log('b')\n").unwrap();
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&project_a).await.unwrap();
    let document = import_document_json(
        vec![
            import_entry_json(
                "global",
                "fact",
                "Scoped global",
                "scoped global content",
                false,
                &[],
            ),
            import_entry_json(
                "project",
                "fact",
                "Scoped project",
                "scoped project content",
                false,
                &[],
            ),
        ],
        None,
        Some(("source", "/tmp/source")),
    );
    let source = write_import_file(&data, "scoped.json", &document);
    let token = engine.issue_memory_import_selection(source).unwrap();
    let preview = engine
        .memory_import_preview(&token.token, None)
        .await
        .unwrap();
    let result = engine
        .memory_import(&preview.review_token, &preview.source_digest, None)
        .await
        .unwrap();
    assert_eq!(result.imported_entries, 2);
    let ids = result.entry_ids.clone();
    let side_store = Store::open(&data).unwrap();

    engine.open_project(&project_b).await.unwrap();
    assert!(
        engine.memory_import_batches().await.unwrap().is_empty(),
        "a batch with project-A items is not visible in project B"
    );
    let error = engine
        .memory_import_undo(&result.batch_id)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("not found") || error.contains("current memory view"),
        "{error}"
    );
    for id in &ids {
        assert!(side_store.memory_entry(id).unwrap().is_some());
    }

    let global_document = import_document_json(
        vec![import_entry_json(
            "global",
            "fact",
            "Global cross batch",
            "global cross batch content",
            false,
            &[],
        )],
        None,
        None,
    );
    let global_source = write_import_file(&data, "global-cross.json", &global_document);
    let options = Some(MemoryImportOptions {
        project_mapping: MemoryImportProjectMapping::Global,
        replace_profile: false,
        preserve_pins: false,
    });
    let token = engine.issue_memory_import_selection(global_source).unwrap();
    let preview = engine
        .memory_import_preview(&token.token, options.clone())
        .await
        .unwrap();
    let global_result = engine
        .memory_import(&preview.review_token, &preview.source_digest, options)
        .await
        .unwrap();
    let batches = engine.memory_import_batches().await.unwrap();
    assert!(batches.iter().any(|view| view.id == global_result.batch_id));
    let global_outcome = engine
        .memory_import_undo(&global_result.batch_id)
        .await
        .unwrap();
    assert_eq!(global_outcome.entries_removed, 1);
    assert!(global_outcome.batch_deleted);

    engine.open_project(&project_a).await.unwrap();
    let batches = engine.memory_import_batches().await.unwrap();
    assert!(batches.iter().any(|view| view.id == result.batch_id));
    let outcome = engine.memory_import_undo(&result.batch_id).await.unwrap();
    assert_eq!(outcome.entries_removed, 2);
    assert!(outcome.batch_deleted);
    for id in &ids {
        assert!(side_store.memory_entry(id).unwrap().is_none());
    }
}

#[test]
fn memory_import_staging_counts_sweep_startup_and_namespace_ownership() {
    let (_dir, data, _store, tokens, service) = open_import_service();
    let now = 10_000;
    let source = write_import_file(
        &data,
        "staging.json",
        &import_document_json(
            vec![import_entry_json(
                "global",
                "fact",
                "Staging entry",
                "staging content",
                false,
                &[],
            )],
            None,
            None,
        ),
    );
    let counts = tokens.counts();
    assert_eq!(counts.staged_previews, 0);
    assert_eq!(counts.staged_tokens, 0);

    let token = service.issue_import_source(&source, now).unwrap();
    let counts = tokens.counts();
    assert_eq!(counts.staged_previews, 0);
    assert_eq!(counts.staged_tokens, 0);
    let preview = service.preview(&token.token, None, None, now).unwrap();
    let counts = tokens.counts();
    assert_eq!(counts.staged_previews, 1);
    assert_eq!(counts.staged_tokens, 1);
    assert!(import_staging_dir(&data, &preview.review_token).is_dir());
    assert_eq!(tokens.sweep(now).unwrap(), 0);
    let counts = tokens.counts();
    assert_eq!(counts.staged_previews, 1);
    assert_eq!(counts.staged_tokens, 1);
    assert!(tokens.sweep(now + MEMORY_TOKEN_TTL_MS).unwrap() >= 2);
    let counts = tokens.counts();
    assert_eq!(counts.staged_previews, 0);
    assert_eq!(counts.staged_tokens, 0);
    assert!(!import_staging_dir(&data, &preview.review_token).exists());

    // A fresh-process startup sweep removes leftover memory staging even when
    // it is fresh, but never the skills namespace owned by Task 4.
    let memory_leftover = data.join("import-staging/memory/manual-memory-token");
    let skill_leftover = data.join("import-staging/skills/manual-skill-token");
    std::fs::create_dir_all(&memory_leftover).unwrap();
    std::fs::create_dir_all(&skill_leftover).unwrap();
    std::fs::write(memory_leftover.join("source.json"), b"memory").unwrap();
    std::fs::write(skill_leftover.join("skill.md"), b"skill").unwrap();
    let fresh = MemoryTokenRegistry::new(&data);
    let removed = fresh.sweep_startup(now).unwrap();
    assert!(removed >= 1);
    assert!(!memory_leftover.exists());
    assert!(skill_leftover.exists());

    let token = service.issue_import_source(&source, now).unwrap();
    let _preview = service.preview(&token.token, None, None, now).unwrap();
    let counts = tokens.counts();
    assert_eq!(counts.staged_previews, 1);
    assert_eq!(counts.staged_tokens, 1);
    service.wipe_staging().unwrap();
    let counts = tokens.counts();
    assert_eq!(counts.staged_previews, 0);
    assert_eq!(counts.staged_tokens, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn memory_import_engine_exposes_staging_counts_and_wipe_hook() {
    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let project = root.path().join("project");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::write(project.join("src/app.js"), "console.log('staging')\n").unwrap();
    let startup_leftover = data.join("import-staging/memory/startup-leftover");
    std::fs::create_dir_all(&startup_leftover).unwrap();
    std::fs::write(startup_leftover.join("source.json"), b"leftover").unwrap();
    let engine = Engine::new(&data).unwrap();
    assert!(
        !startup_leftover.exists(),
        "Engine startup must sweep leftover memory staging"
    );
    engine.open_project(&project).await.unwrap();
    let source = write_import_file(
        &data,
        "engine-staging.json",
        &import_document_json(
            vec![import_entry_json(
                "global",
                "fact",
                "Engine staging entry",
                "engine staging content",
                false,
                &[],
            )],
            None,
            None,
        ),
    );
    let token = engine.issue_memory_import_selection(source).unwrap();
    let preview = engine
        .memory_import_preview(&token.token, None)
        .await
        .unwrap();
    let counts = engine.memory_staging_counts();
    assert_eq!(counts.staged_previews, 1);
    assert_eq!(counts.staged_tokens, 1);
    let staging = import_staging_dir(&data, &preview.review_token);
    assert!(staging.is_dir());
    let removed = engine.wipe_memory_import_staging().unwrap();
    assert!(removed >= 1);
    let counts = engine.memory_staging_counts();
    assert_eq!(counts.staged_previews, 0);
    assert_eq!(counts.staged_tokens, 0);
    assert!(!staging.exists());

    let destination = root.path().join("engine-export.json");
    let export_token = engine.issue_memory_export_selection(destination).unwrap();
    let counts = engine.memory_staging_counts();
    assert_eq!(counts.staged_previews, 0);
    assert_eq!(counts.staged_tokens, 0);
    engine.wipe_memory_import_staging().unwrap();
    let error = engine
        .memory_export(&export_token.token)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("not valid") || error.contains("expired"),
        "the wipe hook must also invalidate picker tokens: {error}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn memory_import_and_undo_respect_the_active_turn_guard() {
    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let project = root.path().join("project");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::write(project.join("src/app.js"), "console.log('turn')\n").unwrap();
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&project).await.unwrap();

    let first_source = write_import_file(
        &data,
        "first-turn.json",
        &import_document_json(
            vec![import_entry_json(
                "global",
                "fact",
                "Before the turn",
                "before the turn content",
                false,
                &[],
            )],
            None,
            None,
        ),
    );
    let token = engine.issue_memory_import_selection(first_source).unwrap();
    let preview = engine
        .memory_import_preview(&token.token, None)
        .await
        .unwrap();
    let first = engine
        .memory_import(&preview.review_token, &preview.source_digest, None)
        .await
        .unwrap();
    let first_batch = first.batch_id;

    let second_source = write_import_file(
        &data,
        "second-turn.json",
        &import_document_json(
            vec![import_entry_json(
                "global",
                "fact",
                "After the turn",
                "after the turn content",
                false,
                &[],
            )],
            None,
            None,
        ),
    );
    let token = engine.issue_memory_import_selection(second_source).unwrap();
    let second = engine
        .memory_import_preview(&token.token, None)
        .await
        .unwrap();
    let second_staging = import_staging_dir(&data, &second.review_token);
    assert!(second_staging.is_dir());

    let mut stub = delayed_provider().await;
    engine
        .ai_save_provider(AiProviderInput {
            id: Some("memory-import-turn".to_owned()),
            name: "Memory import turn provider".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: stub.base_url.clone(),
            model: "memory-import-turn-model".to_owned(),
            timeout_ms: 30_000,
            context_tokens: 32_000,
            is_default: true,
        })
        .unwrap();
    let session = engine
        .agent_create_session(AgentSessionCreateRequest {
            mode: AgentMode::Ask,
        })
        .await
        .unwrap();
    let (sender, _receiver) = mpsc::unbounded_channel();
    let engine_for_send = engine.clone();
    let session_id = session.id.clone();
    let send_task = tokio::spawn(async move {
        engine_for_send
            .agent_send(
                AgentSendRequest {
                    session_id,
                    prompt: "Say hello.".to_owned(),
                    profile_id: None,
                    consent_remote: false,
                    skill_activations: Vec::new(),
                    context_items: Vec::new(),
                    images: Vec::new(),
                },
                sender,
            )
            .await
    });
    let seen = stub.seen.take().unwrap();
    timeout(Duration::from_secs(60), seen)
        .await
        .expect("provider request timed out")
        .expect("provider request was observed");

    let error = engine
        .memory_import(&second.review_token, &second.source_digest, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("agent turn"), "{error}");
    assert!(
        second_staging.is_dir(),
        "a blocked import must not discard the preview"
    );
    let error = engine
        .memory_import_undo(&first_batch)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("agent turn"), "{error}");
    assert_eq!(engine.memory_import_batches().await.unwrap().len(), 1);

    stub.release.notify_one();
    let result = timeout(Duration::from_secs(20), send_task)
        .await
        .expect("agent turn timed out")
        .expect("agent task panicked");
    result.unwrap();

    let second_result = engine
        .memory_import(&second.review_token, &second.source_digest, None)
        .await
        .unwrap();
    assert_eq!(second_result.imported_entries, 1);
    assert!(!second_staging.exists());
    let outcome = engine.memory_import_undo(&first_batch).await.unwrap();
    assert_eq!(outcome.entries_removed, 1);
    assert!(outcome.batch_deleted);
}

#[test]
fn memory_import_omits_profile_diff_and_blocks_snapshot_for_retained_profile_secret() {
    let (_dir, data, store, _tokens, service) = open_import_service();
    let now = 10_000;
    let secret = "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789";
    store
        .set_agent_profile(&format!("current profile {secret}"), 500)
        .unwrap();
    let document = import_document_json(
        vec![import_entry_json(
            "global",
            "fact",
            "Profile snapshot entry",
            "profile snapshot content",
            false,
            &[],
        )],
        Some("clean replacement profile"),
        None,
    );
    let source = write_import_file(&data, "profile-secret.json", &document);
    let replace = MemoryImportOptions {
        project_mapping: MemoryImportProjectMapping::Global,
        replace_profile: true,
        preserve_pins: false,
    };
    let token = service.issue_import_source(&source, now).unwrap();
    let preview = service
        .preview(&token.token, Some(replace.clone()), None, now)
        .unwrap();
    assert!(!preview.can_import);
    assert!(
        preview.profile_diff.is_none(),
        "the diff must not echo the retained current profile value"
    );
    assert!(
        preview
            .blocking_reasons
            .iter()
            .any(|reason| reason.contains("current profile")),
        "{:?}",
        preview.blocking_reasons
    );
    assert!(
        preview
            .blocking_reasons
            .iter()
            .all(|reason| !reason.contains(secret))
    );
    let error = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now,
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("secret scan"), "{error}");
    assert!(!error.contains(secret), "{error}");
    assert!(store.import_batches(10).unwrap().is_empty());
    assert!(
        store
            .memory_entries(&MemoryTarget::global(), 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store.agent_profile().unwrap().unwrap().content,
        format!("current profile {secret}")
    );
    assert!(!import_staging_dir(&data, &preview.review_token).exists());

    let token = service.issue_import_source(&source, now).unwrap();
    let preview = service
        .preview(
            &token.token,
            Some(MemoryImportOptions {
                project_mapping: MemoryImportProjectMapping::Global,
                replace_profile: false,
                preserve_pins: false,
            }),
            None,
            now,
        )
        .unwrap();
    assert!(preview.can_import);
    assert!(!preview.profile_replacement);
    assert!(preview.profile_diff.is_none());
    let result = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now,
        )
        .unwrap();
    assert_eq!(result.imported_entries, 1);
    assert!(!result.profile_replaced);
    assert_eq!(
        store.agent_profile().unwrap().unwrap().content,
        format!("current profile {secret}")
    );
}

#[test]
fn memory_import_export_without_a_project_is_global_only() {
    let (_dir, _data, store, _tokens, service) = open_import_service();
    let now = 10_000;
    store
        .insert_memory_entry(&direct_global_entry(
            "global-only",
            "Global only",
            "global only content",
        ))
        .unwrap();
    let destination = _data.join("global-only.json");
    let token = service.issue_export_destination(&destination, now).unwrap();
    let result = service.export(&token.token, None, now).unwrap();
    assert_eq!(result.entries, 1);
    assert!(!result.profile_included);
    let value: Value = serde_json::from_slice(&std::fs::read(&destination).unwrap()).unwrap();
    assert!(value["project"].is_null());
    assert!(value["profile"].is_null());
    let entries = value["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["scope"], "global");
    assert_eq!(entries[0]["title"], "Global only");
}

#[cfg(unix)]
#[test]
fn memory_import_staging_does_not_follow_a_symlinked_namespace() {
    let dir = tempdir().unwrap();
    let data = dir.path().join("data");
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(data.join("import-staging")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let sentinel = outside.join("keep.txt");
    std::fs::write(&sentinel, "keep").unwrap();
    std::os::unix::fs::symlink(&outside, data.join("import-staging/memory")).unwrap();
    let tokens = MemoryTokenRegistry::new(&data);
    assert_eq!(tokens.wipe_all().unwrap(), 0);
    assert!(
        sentinel.is_file(),
        "a symlinked staging base must not be followed"
    );
    let counts = tokens.counts();
    assert_eq!(counts.staged_previews, 0);
    assert_eq!(counts.staged_tokens, 0);

    // Task 5's shared sweep hands the skills namespace to its Task 4 owner
    // only when it is a real private directory, never through a symlink.
    let dir2 = tempdir().unwrap();
    let data2 = dir2.path().join("data");
    let outside2 = dir2.path().join("outside");
    std::fs::create_dir_all(data2.join("import-staging")).unwrap();
    std::fs::create_dir_all(&outside2).unwrap();
    let skill_sentinel = outside2.join("keep-skill.txt");
    std::fs::write(&skill_sentinel, "keep").unwrap();
    std::os::unix::fs::symlink(&outside2, data2.join("import-staging/skills")).unwrap();
    let store = Arc::new(Store::open(&data2).unwrap());
    let memory_service = MemoryService::new(store, data2.clone());
    memory_service.sweep(10_000).unwrap();
    assert!(
        skill_sentinel.is_file(),
        "the skills staging namespace must not be followed through a symlink"
    );
}

// ---------------------------------------------------------------------------
// Task 7: session recall, History data, settings, usage and admin wipes.
// ---------------------------------------------------------------------------

/// Count truly indexed FTS documents through fts5vocab. A plain COUNT over an
/// external-content FTS5 table scans the content table and includes rows that
/// the role-filtering triggers deliberately did not index.
fn fts_indexed_rows(conn: &Connection, table: &str) -> i64 {
    conn.execute_batch(&format!(
        "CREATE VIRTUAL TABLE IF NOT EXISTS temp.{table}_vocab
         USING fts5vocab(main, {table}, 'instance');"
    ))
    .unwrap();
    conn.query_row(
        &format!("SELECT COUNT(DISTINCT doc) FROM temp.{table}_vocab"),
        [],
        |row| row.get(0),
    )
    .unwrap()
}

fn recall_insert_session(
    store: &Store,
    id: &str,
    project_root: &str,
    title: &str,
    updated_at_ms: i64,
) {
    store
        .insert_agent_session(&AgentSessionRecord {
            id: id.to_owned(),
            project_root: project_root.to_owned(),
            title: title.to_owned(),
            mode: "ask".to_owned(),
            provider_id: None,
            model: None,
            created_at_ms: updated_at_ms,
            updated_at_ms,
        })
        .unwrap();
}

fn recall_insert_message(
    store: &Store,
    id: &str,
    session_id: &str,
    role: &str,
    content: &str,
    created_at_ms: i64,
) {
    store
        .insert_agent_message(&AgentMessageRecord {
            id: id.to_owned(),
            session_id: session_id.to_owned(),
            role: role.to_owned(),
            content: content.to_owned(),
            metadata: None,
            created_at_ms,
        })
        .unwrap();
}

fn direct_project_entry(
    id: &str,
    project_root: &str,
    title: &str,
    content: &str,
) -> MemoryEntryRecord {
    let category = MemoryCategory::Fact;
    let tags: Vec<String> = Vec::new();
    MemoryEntryRecord {
        id: id.to_owned(),
        scope: MemoryScope::Project,
        project_root: Some(project_root.to_owned()),
        category,
        title: title.to_owned(),
        content: content.to_owned(),
        content_hash: engine_store::memory_content_hash(category, title, content, &tags),
        tags,
        pinned: false,
        origin: MemoryOrigin::User,
        source_session_id: None,
        source_label: None,
        import_batch_id: None,
        created_at_ms: 1_000,
        updated_at_ms: 1_000,
        last_used_at_ms: None,
    }
}

fn engine_skill_root(
    id: &str,
    scope: SkillRootScope,
    project_root: Option<&str>,
    path: &str,
) -> SkillRootRecord {
    SkillRootRecord {
        id: id.to_owned(),
        scope,
        project_root: project_root.map(str::to_owned),
        kind: "custom".to_owned(),
        path: path.to_owned(),
        read_only: true,
        added_at_ms: 1_000,
        updated_at_ms: 1_000,
    }
}

fn engine_skill_preference(
    key: &str,
    scope: SkillScope,
    project_root: Option<&str>,
    root_id: Option<&str>,
    enabled: bool,
    pinned: bool,
) -> SkillPreferenceRecord {
    SkillPreferenceRecord {
        key: key.to_owned(),
        scope,
        project_root: project_root.map(str::to_owned),
        root_id: root_id.map(str::to_owned),
        relative_path: format!("skills/{key}"),
        name: key.to_owned(),
        enabled,
        manifest_digest: pinned.then(|| "c".repeat(64)),
        manifest: "{}".to_owned(),
        pinned_at_ms: pinned.then_some(2_000),
        reviewed_at_ms: pinned.then_some(2_000),
        created_at_ms: 1_000,
        updated_at_ms: 2_000,
    }
}

/// One row of every P3-17 category plus files/settings that the wipes must
/// preserve. Both the usage and the admin engine tests use this fixture.
fn seed_engine_admin_fixture(store: &Store, data: &Path, project_root: &str) {
    store
        .set_agent_profile("engine profile body", 1_000)
        .unwrap();
    store
        .insert_memory_entry(&direct_global_entry(
            "engine-global",
            "Engine global entry",
            "engine global body",
        ))
        .unwrap();
    store
        .insert_memory_entry(&direct_project_entry(
            "engine-project",
            project_root,
            "Engine project entry",
            "engine project body",
        ))
        .unwrap();
    store
        .insert_memory_proposal(&add_proposal(
            "engine-proposal",
            &MemoryTarget::global(),
            "Engine proposal",
            "engine proposal body",
            current_ms(),
            current_ms() + 30 * 24 * 60 * 60 * 1_000,
        ))
        .unwrap();
    let batch_entry = direct_global_entry(
        "engine-batch-entry",
        "Engine batch entry",
        "engine batch body",
    );
    let batch = import_batch(
        "engine-batch",
        current_ms(),
        current_ms() + 90 * 24 * 60 * 60 * 1_000,
        false,
        &[batch_item("engine-batch", &batch_entry)],
    );
    store
        .insert_import_batch(&batch, &[batch_item("engine-batch", &batch_entry)])
        .unwrap();

    store
        .add_skill_root(&engine_skill_root(
            "engine-root",
            SkillRootScope::User,
            None,
            "/tmp/engine-root",
        ))
        .unwrap();
    store
        .set_skill_preference(&engine_skill_preference(
            "engine-optional",
            SkillScope::UserOptional,
            None,
            Some("engine-root"),
            true,
            true,
        ))
        .unwrap();
    store
        .set_skill_preference(&engine_skill_preference(
            "engine-bundled",
            SkillScope::Bundled,
            None,
            None,
            true,
            false,
        ))
        .unwrap();

    recall_insert_session(
        store,
        "engine-session",
        project_root,
        "Engine session",
        1_000,
    );
    recall_insert_message(
        store,
        "engine-user-message",
        "engine-session",
        "user",
        "engineusertoken",
        1_000,
    );
    recall_insert_message(
        store,
        "engine-tool-message",
        "engine-session",
        "tool",
        "enginetooltoken",
        1_001,
    );
    store
        .insert_agent_file_change(&AgentFileChangeRecord {
            id: "engine-change".to_owned(),
            session_id: "engine-session".to_owned(),
            tool_call_id: "engine-call".to_owned(),
            path: "src/a.js".to_owned(),
            action: "write".to_owned(),
            before_hash: None,
            after_hash: None,
            before_content: None,
            after_content: Some("changed".to_owned()),
            created_at_ms: 1_000,
        })
        .unwrap();
    store
        .upsert_ai_provider(&AiProviderRecord {
            id: "engine-provider".to_owned(),
            name: "Engine provider".to_owned(),
            kind: "openai_compatible".to_owned(),
            base_url: "http://127.0.0.1:1".to_owned(),
            model: "engine-model".to_owned(),
            timeout_ms: 1_000,
            context_tokens: 4_000,
            is_default: true,
        })
        .unwrap();
    store
        .set_app_setting(MEMORY_CROSS_PROJECT_RECALL_SETTING_KEY, "true")
        .unwrap();
    store
        .set_app_setting("skills.master.enabled.v1", "false")
        .unwrap();

    let conn = Connection::open(data.join("engine.db")).unwrap();
    conn.execute(
        "INSERT INTO run_sessions (session_id, project_root, plan_json, state, started_at_ms)
         VALUES ('engine-run', ?1, '{}', 'completed', 1000)",
        params![project_root],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO actions (id, session_id, kind, label, root_trace_ids, started_at_ms, status,
             source_refs, project_root)
         VALUES ('engine-action', 'engine-run', 'ui', 'Engine action', '[]', 1000,
             'completed', '[]', ?1)",
        params![project_root],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO steps (trace_id, span_id, action_id, kind, stage, name, status,
             started_at_ms, duration_ms, attributes, source, source_resolution, call_site,
             frames, links, value_refs)
         VALUES ('engine-trace', 'engine-span', 'engine-action', 'span', 'service',
             'Engine step', 'ok', 1000, 0, '{}', '{}', 'local', '{}', '[]', '[]', '[]')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO payloads (hash, media_type, content, truncated, redaction)
         VALUES ('engine-payload', 'text/plain', X'656E67696E65', 0, 'none')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO ai_answers (id, target_kind, target_id, question, answer, provider_id,
             provider_name, model, citations, sources, created_at_ms)
         VALUES ('engine-answer', 'file', NULL, 'q', 'a', 'engine-provider',
             'Engine provider', 'engine-model', '[]', '{}', 1000)",
        [],
    )
    .unwrap();

    let user_skill = data.join("skills/engine-skill");
    std::fs::create_dir_all(&user_skill).unwrap();
    std::fs::write(
        user_skill.join("SKILL.md"),
        "---\nname: engine-skill\ndescription: Keep me\n---\nBody.\n",
    )
    .unwrap();
    let project_skill = Path::new(project_root).join(".agents/skills/engine-project-skill");
    std::fs::create_dir_all(&project_skill).unwrap();
    std::fs::write(
        project_skill.join("SKILL.md"),
        "---\nname: engine-project-skill\ndescription: Keep me too\n---\nBody.\n",
    )
    .unwrap();
    std::fs::write(data.join("engine-admin-export.json"), b"export bytes").unwrap();
    std::fs::write(
        data.join("engine.db.pre-migration-v12-to-v13-1700000000000"),
        b"backup bytes",
    )
    .unwrap();
}

struct StagingFixtures {
    skill_review_token: String,
    skill_manifest_digest: String,
    memory_review_token: String,
    memory_source_digest: String,
    skill_source: PathBuf,
    memory_export_destination: PathBuf,
}

async fn create_engine_staging(engine: &Engine, root: &Path, data: &Path) -> StagingFixtures {
    let skill_source = root.join("engine-skill-source");
    std::fs::create_dir_all(&skill_source).unwrap();
    std::fs::write(
        skill_source.join("SKILL.md"),
        "---\nname: staged-skill\ndescription: Staged skill\n---\nStaged body.\n",
    )
    .unwrap();
    let token = engine
        .issue_skill_import_selection(skill_source.clone())
        .unwrap();
    let preview = engine
        .skill_import_preview(&token.token, SkillImportDestination::User)
        .await
        .unwrap();
    let memory_source = write_import_file(
        data,
        "engine-staging.json",
        &import_document_json(
            vec![import_entry_json(
                "global",
                "fact",
                "Staged usage entry",
                "staged usage content",
                false,
                &[],
            )],
            None,
            None,
        ),
    );
    let token = engine.issue_memory_import_selection(memory_source).unwrap();
    let memory_preview = engine
        .memory_import_preview(&token.token, None)
        .await
        .unwrap();
    StagingFixtures {
        skill_review_token: preview.review_token,
        skill_manifest_digest: preview.manifest_digest,
        memory_review_token: memory_preview.review_token,
        memory_source_digest: memory_preview.source_digest,
        skill_source,
        memory_export_destination: root.join("engine-export-destination.json"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn recall_history_searches_all_projects_while_agent_recall_is_default_off_and_gated() {
    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let project_a = root.path().join("project-a");
    let project_b = root.path().join("project-b");
    std::fs::create_dir_all(&project_a).unwrap();
    std::fs::create_dir_all(&project_b).unwrap();
    let project_a = project_a.canonicalize().unwrap();
    let project_b = project_b.canonicalize().unwrap();
    let project_a_text = project_a.to_string_lossy().into_owned();
    let project_b_text = project_b.to_string_lossy().into_owned();
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&project_a).await.unwrap();
    let store = Store::open(&data).unwrap();
    recall_insert_session(
        &store,
        "scope-a",
        &project_a_text,
        "Project A session",
        2_000,
    );
    recall_insert_session(
        &store,
        "scope-b",
        &project_b_text,
        "Project B session",
        2_000,
    );
    recall_insert_message(
        &store,
        "scope-a-user",
        "scope-a",
        "user",
        "scopealpha common",
        1_000,
    );
    recall_insert_message(
        &store,
        "scope-a-assistant",
        "scope-a",
        "assistant",
        "scopebeta",
        1_001,
    );
    recall_insert_message(
        &store,
        "scope-a-tool",
        "scope-a",
        "tool",
        "scopealpha toolpayload",
        1_002,
    );
    recall_insert_message(
        &store,
        "scope-b-user",
        "scope-b",
        "user",
        "scopealpha from b",
        1_003,
    );
    recall_insert_message(
        &store,
        "scope-b-context",
        "scope-b",
        "context",
        "scopealpha context",
        1_004,
    );
    recall_insert_message(
        &store,
        "scope-b-assistant",
        "scope-b",
        "assistant",
        "scopegamma",
        1_005,
    );

    let history = engine
        .session_search("scopealpha", None, false, None)
        .await
        .unwrap();
    assert_eq!(history.hits.len(), 2, "tool/context rows are excluded");
    assert_eq!(history.redaction_count, 0);
    let mut labels = history
        .hits
        .iter()
        .map(|hit| hit.project_label.clone())
        .collect::<Vec<_>>();
    labels.sort();
    assert_eq!(labels, vec!["project-a", "project-b"]);
    assert!(history.hits.iter().all(|hit| hit.project_root.is_some()));
    for hit in &history.hits {
        assert_eq!(hit.role, "user");
        match hit.project_label.as_str() {
            "project-a" => {
                assert_eq!(hit.session_title, "Project A session");
                assert_eq!(hit.message_id, "scope-a-user");
                assert_eq!(hit.created_at_ms, 1_000);
            }
            "project-b" => {
                assert_eq!(hit.session_title, "Project B session");
                assert_eq!(hit.message_id, "scope-b-user");
                assert_eq!(hit.created_at_ms, 1_003);
            }
            other => panic!("unexpected project label: {other}"),
        }
    }
    let project_b_id = history
        .hits
        .iter()
        .find(|hit| hit.project_label == "project-b")
        .unwrap()
        .project_id
        .clone();

    let current = engine
        .session_search("scopealpha", None, true, None)
        .await
        .unwrap();
    assert_eq!(current.hits.len(), 1);
    assert_eq!(current.hits[0].project_label, "project-a");
    let filtered = engine
        .session_search("scopealpha", Some(&project_b_id), false, None)
        .await
        .unwrap();
    assert_eq!(filtered.hits.len(), 1);
    assert_eq!(filtered.hits[0].project_label, "project-b");
    let unknown = engine
        .session_search("scopealpha", Some("prj_unknown"), false, None)
        .await
        .unwrap();
    assert!(unknown.hits.is_empty());
    let or_terms = engine
        .session_search("scopealpha scopebeta", None, false, None)
        .await
        .unwrap();
    assert_eq!(
        or_terms.hits.len(),
        3,
        "quoted-OR semantics, not AND/phrase"
    );

    let settings = engine.memory_settings().unwrap();
    assert!(!settings.cross_project_recall_enabled);
    assert!(!settings.cross_project_recall_default);
    assert_eq!(
        settings.cross_project_recall_setting_key,
        MEMORY_CROSS_PROJECT_RECALL_SETTING_KEY
    );
    assert!(settings.cross_project_recall_requires_explicit_all_projects);
    assert!(
        settings
            .cross_project_recall_warning
            .contains("remote model")
    );
    assert!(settings.cross_project_recall_warning.contains("History"));
    assert!(!settings.history_search_gated);
    assert_eq!(
        store
            .app_setting(MEMORY_CROSS_PROJECT_RECALL_SETTING_KEY)
            .unwrap(),
        None
    );

    let error = engine
        .session_search_agent("scopealpha", true, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("cross-project session recall is not enabled"),
        "{error}"
    );
    let agent_current = engine
        .session_search_agent("scopealpha", false, None)
        .await
        .unwrap();
    assert_eq!(agent_current.hits.len(), 1);
    assert_eq!(agent_current.hits[0].project_label, "project-a");
    assert!(
        agent_current
            .hits
            .iter()
            .all(|hit| hit.project_root.is_none()),
        "agent recall must not expose project roots"
    );

    let enabled = engine
        .set_memory_settings(MemorySettingsUpdate {
            cross_project_recall_enabled: true,
        })
        .unwrap();
    assert!(enabled.cross_project_recall_enabled);
    assert_eq!(
        store
            .app_setting(MEMORY_CROSS_PROJECT_RECALL_SETTING_KEY)
            .unwrap()
            .as_deref(),
        Some("true")
    );
    let setting_only = engine
        .session_search_agent("scopealpha", false, None)
        .await
        .unwrap();
    assert_eq!(
        setting_only.hits.len(),
        1,
        "all_projects must still be explicit"
    );
    let all = engine
        .session_search_agent("scopealpha", true, None)
        .await
        .unwrap();
    assert_eq!(all.hits.len(), 2);
    assert!(all.hits.iter().all(|hit| hit.project_root.is_none()));
    let history_on = engine
        .session_search("scopealpha", None, false, None)
        .await
        .unwrap();
    assert_eq!(
        history_on.hits.len(),
        2,
        "History is not gated by the setting"
    );

    engine
        .set_memory_settings(MemorySettingsUpdate {
            cross_project_recall_enabled: false,
        })
        .unwrap();
    assert!(
        !engine
            .memory_settings()
            .unwrap()
            .cross_project_recall_enabled
    );
    store
        .set_app_setting(MEMORY_CROSS_PROJECT_RECALL_SETTING_KEY, "not-a-bool")
        .unwrap();
    assert!(
        !engine
            .memory_settings()
            .unwrap()
            .cross_project_recall_enabled
    );
    assert_eq!(
        store
            .app_setting(MEMORY_CROSS_PROJECT_RECALL_SETTING_KEY)
            .unwrap()
            .as_deref(),
        Some("not-a-bool")
    );
}

#[test]
fn memory_settings_persist_across_engine_restart_and_reject_unknown_fields() {
    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let engine = Engine::new(&data).unwrap();
    assert!(
        !engine
            .memory_settings()
            .unwrap()
            .cross_project_recall_enabled
    );
    engine
        .set_memory_settings(MemorySettingsUpdate {
            cross_project_recall_enabled: true,
        })
        .unwrap();
    drop(engine);
    let engine = Engine::new(&data).unwrap();
    assert!(
        engine
            .memory_settings()
            .unwrap()
            .cross_project_recall_enabled
    );
    assert!(
        serde_json::from_value::<MemorySettingsUpdate>(json!({
            "crossProjectRecallEnabled": true,
            "projectRoot": "/tmp/not-accepted"
        }))
        .is_err()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn recall_redacts_full_messages_and_scanner_failure_blocks_both_search_and_read() {
    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let project = root.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let project = project.canonicalize().unwrap();
    let project_text = project.to_string_lossy().into_owned();
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&project).await.unwrap();
    let store = Store::open(&data).unwrap();
    let secret = "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789";
    recall_insert_session(
        &store,
        "redact-session",
        &project_text,
        "Redaction session",
        2_000,
    );
    recall_insert_message(
        &store,
        "redact-near",
        "redact-session",
        "user",
        &format!("redactme key {secret} end"),
        1_000,
    );
    recall_insert_message(
        &store,
        "redact-far",
        "redact-session",
        "assistant",
        &format!("redactme {} {secret}", "x".repeat(400)),
        1_001,
    );
    recall_insert_message(
        &store,
        "redact-tool",
        "redact-session",
        "tool",
        &format!("redactme tool {secret}"),
        1_002,
    );

    let response = engine
        .session_search("redactme", None, false, None)
        .await
        .unwrap();
    assert_eq!(response.hits.len(), 2, "tool payloads are never returned");
    assert_eq!(response.redaction_count, 2);
    for hit in &response.hits {
        assert!(!hit.snippet.contains(secret));
        assert_eq!(hit.redaction_count, 1);
        assert!(
            hit.snippet.chars().count() <= SESSION_SNIPPET_MAX_CHARS,
            "snippets must honor SESSION_SNIPPET_MAX_CHARS"
        );
    }
    let far = response
        .hits
        .iter()
        .find(|hit| hit.message_id == "redact-far")
        .unwrap();
    assert!(
        far.snippet.contains('…'),
        "a long message must be windowed with an ellipsis"
    );
    assert!(
        response
            .hits
            .iter()
            .any(|hit| hit.snippet.contains("[redacted]"))
    );
    let read = engine
        .session_read("redact-session", None, None)
        .await
        .unwrap();
    assert_eq!(read.messages.len(), 2);
    assert_eq!(read.redaction_count, 2);
    for message in &read.messages {
        assert!(!message.content.contains(secret));
        assert_eq!(message.redaction_count, 1);
        assert!(message.content.contains("[redacted]"));
    }
    let serialized = serde_json::to_string(&read).unwrap();
    assert!(!serialized.contains(secret));
    assert!(!serialized.contains("redactme tool"));

    // A scanner work-budget failure blocks the entire search and read; no raw
    // content or matched value is returned in the error.
    recall_insert_session(
        &store,
        "scanner-session",
        &project_text,
        "Scanner session",
        2_000,
    );
    let many = vec![secret; 5_000].join(" ");
    recall_insert_message(
        &store,
        "scanner-message",
        "scanner-session",
        "user",
        &format!("recallblock {many}"),
        1_000,
    );
    store
        .delete_agent_session("redact-session")
        .unwrap_or(false);
    let error = engine
        .session_search("recallblock", None, false, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("secret scanning failed"), "{error}");
    assert!(!error.contains(secret), "{error}");
    let error = engine
        .session_read("scanner-session", None, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("secret scanning failed"), "{error}");
    assert!(!error.contains(secret), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn recall_redacts_prompt_derived_session_titles_in_history_and_agent_paths() {
    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let project_a = root.path().join("project-a");
    let project_b = root.path().join("project-b");
    std::fs::create_dir_all(&project_a).unwrap();
    std::fs::create_dir_all(&project_b).unwrap();
    let project_a = project_a.canonicalize().unwrap();
    let project_b = project_b.canonicalize().unwrap();
    let project_a_text = project_a.to_string_lossy().into_owned();
    let project_b_text = project_b.to_string_lossy().into_owned();
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&project_a).await.unwrap();
    let store = Store::open(&data).unwrap();
    let secret = "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789";
    // The stored title is derived from the first user prompt, exactly as the
    // agent runtime does for a new session.
    let prompt = format!("{secret} deploy release");
    let title = prompt.chars().take(60).collect::<String>();
    assert!(title.contains(secret));
    recall_insert_session(
        &store,
        "title-secret-session",
        &project_b_text,
        &title,
        2_000,
    );
    recall_insert_message(
        &store,
        "title-secret-message",
        "title-secret-session",
        "user",
        &prompt,
        1_000,
    );

    let history = engine
        .session_search("deploy", None, false, None)
        .await
        .unwrap();
    assert_eq!(history.hits.len(), 1);
    let hit = &history.hits[0];
    assert!(!hit.session_title.contains(secret));
    assert!(hit.session_title.contains("[redacted]"));
    assert!(!hit.snippet.contains(secret));
    assert!(hit.snippet.contains("[redacted]"));
    assert_eq!(hit.redaction_count, 2, "title plus message redactions");
    assert_eq!(history.redaction_count, 2);

    let read = engine
        .session_read("title-secret-session", None, None)
        .await
        .unwrap();
    assert!(!read.session_title.contains(secret));
    assert!(read.session_title.contains("[redacted]"));
    assert!(!read.messages[0].content.contains(secret));
    assert_eq!(read.messages[0].redaction_count, 1);
    assert_eq!(read.redaction_count, 2, "title plus message redactions");

    assert!(
        engine
            .session_search_agent("deploy", true, None)
            .await
            .is_err()
    );
    engine
        .set_memory_settings(MemorySettingsUpdate {
            cross_project_recall_enabled: true,
        })
        .unwrap();
    let agent_current = engine
        .session_search_agent("deploy", false, None)
        .await
        .unwrap();
    assert!(agent_current.hits.is_empty());
    let agent = engine
        .session_search_agent("deploy", true, None)
        .await
        .unwrap();
    assert_eq!(agent.hits.len(), 1);
    let agent_hit = &agent.hits[0];
    assert!(!agent_hit.session_title.contains(secret));
    assert!(agent_hit.session_title.contains("[redacted]"));
    assert!(!agent_hit.snippet.contains(secret));
    assert_eq!(agent_hit.redaction_count, 2);
    assert!(agent_hit.project_root.is_none());
    let agent_read = engine
        .session_read_agent("title-secret-session", true, None, None)
        .await
        .unwrap();
    assert!(!agent_read.session_title.contains(secret));
    assert!(agent_read.session_title.contains("[redacted]"));
    assert!(!agent_read.messages[0].content.contains(secret));
    assert_eq!(agent_read.redaction_count, 2);
    assert!(agent_read.project_root.is_none());

    // A title scan failure must fail the whole call closed, never return a
    // partially redacted hit/read.
    let bad_title = vec![secret; 5_000].join(" ");
    recall_insert_session(
        &store,
        "title-scanner-session",
        &project_a_text,
        &bad_title,
        2_000,
    );
    recall_insert_message(
        &store,
        "title-scanner-message",
        "title-scanner-session",
        "user",
        "titlescannerblock",
        1_000,
    );
    let error = engine
        .session_search("titlescannerblock", None, false, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("secret scanning failed"), "{error}");
    assert!(!error.contains(secret), "{error}");
    let error = engine
        .session_read("title-scanner-session", None, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("secret scanning failed"), "{error}");
    assert!(!error.contains(secret), "{error}");
    let error = engine
        .session_search_agent("titlescannerblock", true, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("secret scanning failed"), "{error}");
    assert!(!error.contains(secret), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn recall_snippets_are_windowed_and_bounded_with_ellipses() {
    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let project = root.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let project = project.canonicalize().unwrap();
    let project_text = project.to_string_lossy().into_owned();
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&project).await.unwrap();
    let store = Store::open(&data).unwrap();
    let content = format!("{} snippetwindowtoken {}", "p".repeat(300), "s".repeat(300));
    recall_insert_session(
        &store,
        "snippet-session",
        &project_text,
        "Snippet session",
        2_000,
    );
    recall_insert_message(
        &store,
        "snippet-message",
        "snippet-session",
        "user",
        &content,
        1_000,
    );
    let response = engine
        .session_search("snippetwindowtoken", None, false, None)
        .await
        .unwrap();
    assert_eq!(response.hits.len(), 1);
    let hit = &response.hits[0];
    assert_eq!(hit.message_id, "snippet-message");
    assert_eq!(hit.session_title, "Snippet session");
    assert_eq!(hit.created_at_ms, 1_000);
    let snippet = &hit.snippet;
    assert_eq!(
        snippet.chars().count(),
        SESSION_SNIPPET_MAX_CHARS,
        "the window plus both ellipses must fit the documented bound"
    );
    assert!(snippet.starts_with('…'));
    assert!(snippet.ends_with('…'));
    assert!(snippet.contains("snippetwindowtoken"));
    assert_ne!(snippet, &content);
    assert!(content.chars().count() > SESSION_SNIPPET_MAX_CHARS);
}

#[tokio::test(flavor = "multi_thread")]
async fn recall_reads_are_bounded_role_filtered_and_report_unavailable_projects() {
    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let project = root.path().join("project");
    let missing = root.path().join("missing-project");
    std::fs::create_dir_all(&project).unwrap();
    let project = project.canonicalize().unwrap();
    let project_text = project.to_string_lossy().into_owned();
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&project).await.unwrap();
    let store = Store::open(&data).unwrap();
    recall_insert_session(&store, "bounded", &project_text, "Bounded session", 3_000);
    for index in 0..30 {
        recall_insert_message(
            &store,
            &format!("bounded-{index}"),
            "bounded",
            if index % 2 == 0 { "user" } else { "assistant" },
            &format!("boundedmessage {index}"),
            1_000 + index,
        );
    }
    for index in 0..5 {
        recall_insert_message(
            &store,
            &format!("bounded-tool-{index}"),
            "bounded",
            "tool",
            "boundedtoolpayload",
            2_000 + index,
        );
    }
    let first = engine
        .session_read("bounded", Some(0), Some(5))
        .await
        .unwrap();
    assert_eq!(first.total, 30);
    assert_eq!(first.messages.len(), 5);
    assert_eq!(first.session_title, "Bounded session");
    assert_eq!(first.session_created_at_ms, 3_000);
    assert_eq!(first.session_updated_at_ms, 3_000);
    assert_eq!(first.messages[0].message_id, "bounded-0");
    assert_eq!(first.messages[0].created_at_ms, 1_000);
    assert!(first.has_more);
    assert!(
        first
            .messages
            .iter()
            .all(|m| m.role == "user" || m.role == "assistant")
    );
    assert!(first.limit == 5 && first.offset == 0);
    let last = engine
        .session_read("bounded", Some(25), Some(10))
        .await
        .unwrap();
    assert_eq!(last.messages.len(), 5);
    assert!(!last.has_more);
    let clamped = engine
        .session_read("bounded", None, Some(9_999))
        .await
        .unwrap();
    assert_eq!(clamped.limit as usize, engine::SESSION_READ_LIMIT_MAX);

    let long_secret = "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789";
    recall_insert_session(&store, "long-session", &project_text, "Long session", 2_000);
    recall_insert_message(
        &store,
        "long-message",
        "long-session",
        "user",
        &format!("truncatetoken {} {long_secret}", "x".repeat(9_000)),
        1_000,
    );
    let long = engine
        .session_read("long-session", None, None)
        .await
        .unwrap();
    assert_eq!(long.messages.len(), 1);
    assert!(long.messages[0].truncated);
    assert_eq!(
        long.messages[0].content.chars().count(),
        engine::SESSION_READ_MESSAGE_MAX_CHARS
    );
    assert!(!long.messages[0].content.contains(long_secret));
    assert_eq!(long.redaction_count, 1);

    recall_insert_session(
        &store,
        "missing-session",
        &missing.to_string_lossy(),
        "Missing project session",
        2_000,
    );
    recall_insert_message(
        &store,
        "missing-message",
        "missing-session",
        "user",
        "unavailabletoken",
        1_000,
    );
    let unavailable = engine
        .session_search("unavailabletoken", None, false, None)
        .await
        .unwrap();
    assert_eq!(unavailable.hits.len(), 1);
    assert!(!unavailable.hits[0].project_available);
    assert_eq!(unavailable.hits[0].project_label, "missing-project");
    assert!(unavailable.hits[0].project_root.is_some());
    let still_readable = engine
        .session_read("missing-session", None, None)
        .await
        .unwrap();
    assert_eq!(still_readable.messages.len(), 1);
    assert!(!still_readable.project_available);

    // Query length and the 32-term cap: terms after the cap are not searched.
    assert!(
        engine
            .session_search(&"x".repeat(513), None, false, None)
            .await
            .is_err()
    );
    let terms = (0..40)
        .map(|index| format!("t{index:02}"))
        .collect::<Vec<_>>();
    recall_insert_message(&store, "term-message", "bounded", "user", "t39", 2_500);
    let capped = engine
        .session_search(&terms.join(" "), None, false, None)
        .await
        .unwrap();
    assert!(
        capped.hits.is_empty(),
        "only the first 32 terms are searched"
    );
    assert_eq!(
        engine
            .session_search("t39", None, false, None)
            .await
            .unwrap()
            .hits
            .len(),
        1
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn recall_agent_by_id_authorization_and_pruned_sessions_are_reported() {
    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let project_a = root.path().join("project-a");
    let project_b = root.path().join("project-b");
    std::fs::create_dir_all(&project_a).unwrap();
    std::fs::create_dir_all(&project_b).unwrap();
    let project_a = project_a.canonicalize().unwrap();
    let project_b = project_b.canonicalize().unwrap();
    let project_a_text = project_a.to_string_lossy().into_owned();
    let project_b_text = project_b.to_string_lossy().into_owned();
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&project_a).await.unwrap();
    let store = Store::open(&data).unwrap();
    recall_insert_session(&store, "byid-a", &project_a_text, "A session", 2_000);
    recall_insert_message(
        &store,
        "byid-a-message",
        "byid-a",
        "user",
        "currentprojecttoken",
        1_000,
    );
    recall_insert_session(&store, "byid-b", &project_b_text, "B session", 2_000);
    recall_insert_message(
        &store,
        "byid-b-message",
        "byid-b",
        "user",
        "otherprojecttoken",
        1_000,
    );

    assert!(
        engine
            .session_read_agent("byid-b", false, None, None)
            .await
            .unwrap_err()
            .to_string()
            .contains("not found in the current project")
    );
    assert_eq!(
        engine
            .session_read_agent("byid-a", false, None, None)
            .await
            .unwrap()
            .messages
            .len(),
        1
    );
    assert!(
        engine
            .session_read_agent("byid-b", true, None, None)
            .await
            .unwrap_err()
            .to_string()
            .contains("cross-project session recall is not enabled")
    );
    engine
        .set_memory_settings(MemorySettingsUpdate {
            cross_project_recall_enabled: true,
        })
        .unwrap();
    assert!(
        engine
            .session_read_agent("byid-b", false, None, None)
            .await
            .unwrap_err()
            .to_string()
            .contains("not found in the current project")
    );
    let cross = engine
        .session_read_agent("byid-b", true, None, None)
        .await
        .unwrap();
    assert_eq!(cross.session_title, "B session");
    assert!(cross.project_root.is_none());
    let history = engine.session_read("byid-b", None, None).await.unwrap();
    assert!(
        history.project_root.is_some(),
        "History keeps its navigation locator"
    );

    engine
        .set_memory_settings(MemorySettingsUpdate {
            cross_project_recall_enabled: false,
        })
        .unwrap();
    assert!(
        engine
            .session_read_agent("byid-b", true, None, None)
            .await
            .is_err()
    );
    let error = engine
        .session_read("byid-missing", None, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("no longer available"), "{error}");

    recall_insert_session(
        &store,
        "pruned-session",
        &project_a_text,
        "Pruned session",
        1_000,
    );
    recall_insert_message(
        &store,
        "pruned-message",
        "pruned-session",
        "user",
        "prunedtoken",
        1_000,
    );
    let report = store.prune_evidence(2_000, u64::MAX).unwrap();
    assert!(report.agent_sessions >= 1);
    assert!(
        engine
            .session_search("prunedtoken", None, false, None)
            .await
            .unwrap()
            .hits
            .is_empty()
    );
    let error = engine
        .session_read("pruned-session", None, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("no longer available"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_data_usage_reports_exact_counts_and_file_layer_staging_without_content() {
    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let project = root.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let project = project.canonicalize().unwrap();
    let project_text = project.to_string_lossy().into_owned();
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&project).await.unwrap();
    let store = Store::open(&data).unwrap();
    seed_engine_admin_fixture(&store, &data, &project_text);
    let staging = create_engine_staging(&engine, root.path(), &data).await;

    let mut expected = store.agent_data_usage().unwrap();
    assert_eq!(expected.staged_previews, 0);
    assert_eq!(expected.staged_tokens, 0);
    expected.staged_previews = 2;
    expected.staged_tokens = 2;
    let usage = engine.agent_data_usage().unwrap();
    assert_eq!(usage, expected);
    assert_eq!(usage.actions, 1);
    assert_eq!(usage.steps, 1);
    assert_eq!(usage.payloads, 1);
    assert_eq!(usage.run_sessions, 1);
    assert_eq!(usage.answers, 1);
    assert_eq!(usage.agent_sessions, 1);
    assert_eq!(usage.agent_messages, 2);
    assert_eq!(usage.agent_file_changes, 1);
    assert_eq!(usage.memory_profiles, 1);
    assert_eq!(usage.memory_entries, 2);
    assert_eq!(usage.memory_proposals, 1);
    assert_eq!(usage.import_batches, 1);
    assert_eq!(usage.import_batch_items, 1);
    assert_eq!(usage.memory_index_rows, 2);
    assert_eq!(usage.session_index_rows, 1);
    assert_eq!(usage.skill_preferences, 2);
    assert_eq!(usage.skill_pins, 1);
    assert_eq!(usage.skill_roots, 1);
    assert_eq!(usage.staged_previews, 2);
    assert_eq!(usage.staged_tokens, 2);
    let conn = Connection::open(data.join("engine.db")).unwrap();
    let memory_fts_rows = fts_indexed_rows(&conn, "memory_entries_fts");
    let session_fts_rows = fts_indexed_rows(&conn, "agent_messages_fts");
    assert_eq!(usage.memory_index_rows, memory_fts_rows as u64);
    assert_eq!(usage.session_index_rows, session_fts_rows as u64);
    assert!(!staging.skill_review_token.is_empty());
    let json = serde_json::to_string(&usage).unwrap();
    for content in [
        "engineusertoken",
        "Engine global entry",
        "engine global body",
        "engine-project-skill",
        "enginetooltoken",
        "engine-skill",
    ] {
        assert!(
            !json.contains(content),
            "usage must be counts only: {content}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn admin_memory_wipe_leaves_evidence_sessions_skills_settings_and_staging() {
    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let project = root.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let project = project.canonicalize().unwrap();
    let project_text = project.to_string_lossy().into_owned();
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&project).await.unwrap();
    let store = Store::open(&data).unwrap();
    seed_engine_admin_fixture(&store, &data, &project_text);
    let _staging = create_engine_staging(&engine, root.path(), &data).await;

    let counts = engine.delete_all_agent_memory().unwrap();
    assert_eq!(counts.memory_profiles, Some(1));
    assert_eq!(counts.memory_entries, Some(2));
    assert_eq!(counts.memory_proposals, Some(1));
    assert_eq!(counts.import_batches, Some(1));
    assert_eq!(counts.import_batch_items, Some(1));
    assert_eq!(counts.memory_index_rows, Some(2));
    assert_eq!(counts.actions, None);
    assert_eq!(counts.agent_sessions, None);
    assert_eq!(counts.skill_preferences, None);
    assert_eq!(
        counts.staged_previews, None,
        "the memory-only wipe does not remove staged previews"
    );
    assert_eq!(counts.staged_tokens, None);
    assert!(engine.agent_profile().await.unwrap().is_none());
    assert!(engine.memory_entries(None, None).await.unwrap().is_empty());
    assert!(engine.memory_proposals(None).await.unwrap().is_empty());
    assert!(engine.memory_import_batches().await.unwrap().is_empty());

    let usage = store.agent_data_usage().unwrap();
    assert_eq!(usage.actions, 1);
    assert_eq!(usage.steps, 1);
    assert_eq!(usage.payloads, 1);
    assert_eq!(usage.run_sessions, 1);
    assert_eq!(usage.answers, 1);
    assert_eq!(usage.agent_sessions, 1);
    assert_eq!(usage.agent_messages, 2);
    assert_eq!(usage.agent_file_changes, 1);
    assert_eq!(usage.memory_profiles, 0);
    assert_eq!(usage.memory_entries, 0);
    assert_eq!(usage.memory_proposals, 0);
    assert_eq!(usage.import_batches, 0);
    assert_eq!(usage.import_batch_items, 0);
    assert_eq!(usage.memory_index_rows, 0);
    assert_eq!(usage.session_index_rows, 1);
    assert_eq!(usage.skill_preferences, 2);
    assert_eq!(usage.skill_pins, 1);
    assert_eq!(usage.skill_roots, 1);
    assert_eq!(engine.skill_staging_counts().staged_previews, 1);
    assert_eq!(engine.skill_staging_counts().staged_tokens, 1);
    assert_eq!(engine.memory_staging_counts().staged_previews, 1);
    assert_eq!(engine.memory_staging_counts().staged_tokens, 1);
    assert_eq!(store.skill_roots().unwrap().len(), 1);
    assert_eq!(store.ai_providers().unwrap().len(), 1);
    assert!(data.join("engine-admin-export.json").is_file());
    assert!(
        data.join("engine.db.pre-migration-v12-to-v13-1700000000000")
            .is_file(),
        "pre-migration backups survive the memory wipe"
    );
    assert!(data.join("skills/engine-skill/SKILL.md").is_file());
    assert!(
        project
            .join(".agents/skills/engine-project-skill/SKILL.md")
            .is_file()
    );
    assert_eq!(
        store
            .app_setting("skills.master.enabled.v1")
            .unwrap()
            .as_deref(),
        Some("false")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn admin_full_wipe_removes_every_p3_17_category_and_preserves_files_roots_settings() {
    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let project = root.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let project = project.canonicalize().unwrap();
    let project_text = project.to_string_lossy().into_owned();
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&project).await.unwrap();
    let store = Store::open(&data).unwrap();
    seed_engine_admin_fixture(&store, &data, &project_text);
    let staging = create_engine_staging(&engine, root.path(), &data).await;
    let skill_picker = engine
        .issue_skill_import_selection(staging.skill_source.clone())
        .unwrap();
    let memory_picker = engine
        .issue_memory_export_selection(staging.memory_export_destination.clone())
        .unwrap();
    let (memory_fts_before, session_fts_before) = {
        let conn = Connection::open(data.join("engine.db")).unwrap();
        (
            fts_indexed_rows(&conn, "memory_entries_fts"),
            fts_indexed_rows(&conn, "agent_messages_fts"),
        )
    };
    assert_eq!(memory_fts_before, 2);
    assert_eq!(session_fts_before, 1);

    let counts = engine.delete_all_agent_data().unwrap();
    assert_eq!(counts.actions, Some(1));
    assert_eq!(counts.steps, Some(1));
    assert_eq!(counts.payloads, Some(1));
    assert_eq!(counts.run_sessions, Some(1));
    assert_eq!(counts.answers, Some(1));
    assert_eq!(counts.agent_sessions, Some(1));
    assert_eq!(counts.agent_messages, Some(2));
    assert_eq!(counts.agent_file_changes, Some(1));
    assert_eq!(counts.memory_profiles, Some(1));
    assert_eq!(counts.memory_entries, Some(2));
    assert_eq!(counts.memory_proposals, Some(1));
    assert_eq!(counts.import_batches, Some(1));
    assert_eq!(counts.import_batch_items, Some(1));
    assert_eq!(
        counts.memory_index_rows,
        Some(u64::try_from(memory_fts_before).unwrap()),
        "memory index count must equal the FTS row count"
    );
    assert_eq!(
        counts.session_index_rows,
        Some(u64::try_from(session_fts_before).unwrap()),
        "session index count must equal the FTS row count"
    );
    assert_eq!(counts.skill_preferences, Some(2));
    assert_eq!(counts.skill_pins, Some(1));
    assert_eq!(counts.staged_previews, Some(2));
    assert_eq!(counts.staged_tokens, Some(2));
    let serialized = serde_json::to_string(&counts).unwrap();
    assert!(!serialized.contains("engineusertoken"));
    assert!(!serialized.contains("Engine global entry"));
    assert!(!serialized.contains("/tmp/engine-root"));

    let usage = store.agent_data_usage().unwrap();
    assert_eq!(usage.actions, 0);
    assert_eq!(usage.steps, 0);
    assert_eq!(usage.payloads, 0);
    assert_eq!(usage.run_sessions, 0);
    assert_eq!(usage.answers, 0);
    assert_eq!(usage.agent_sessions, 0);
    assert_eq!(usage.agent_messages, 0);
    assert_eq!(usage.agent_file_changes, 0);
    assert_eq!(usage.memory_profiles, 0);
    assert_eq!(usage.memory_entries, 0);
    assert_eq!(usage.memory_proposals, 0);
    assert_eq!(usage.import_batches, 0);
    assert_eq!(usage.import_batch_items, 0);
    assert_eq!(usage.memory_index_rows, 0);
    assert_eq!(usage.session_index_rows, 0);
    assert_eq!(usage.skill_preferences, 0);
    assert_eq!(usage.skill_pins, 0);
    assert_eq!(usage.skill_roots, 1, "optional-root records survive");
    assert_eq!(engine.skill_staging_counts().staged_previews, 0);
    assert_eq!(engine.skill_staging_counts().staged_tokens, 0);
    assert_eq!(engine.memory_staging_counts().staged_previews, 0);
    assert_eq!(engine.memory_staging_counts().staged_tokens, 0);
    let usage_after = engine.agent_data_usage().unwrap();
    assert_eq!(usage_after.staged_previews, 0);
    assert_eq!(usage_after.staged_tokens, 0);
    assert_eq!(store.skill_roots().unwrap().len(), 1);
    assert_eq!(store.ai_providers().unwrap().len(), 1);
    assert!(
        engine
            .memory_settings()
            .unwrap()
            .cross_project_recall_enabled
    );
    assert_eq!(
        store
            .app_setting("skills.master.enabled.v1")
            .unwrap()
            .as_deref(),
        Some("false")
    );
    assert!(data.join("engine-admin-export.json").is_file());
    assert!(
        data.join("engine.db.pre-migration-v12-to-v13-1700000000000")
            .is_file(),
        "pre-migration backups survive the full wipe"
    );
    assert!(data.join("skills/engine-skill/SKILL.md").is_file());
    assert!(
        project
            .join(".agents/skills/engine-project-skill/SKILL.md")
            .is_file()
    );
    for base in ["skills", "memory"] {
        let path = data.join("import-staging").join(base);
        assert!(
            path.is_dir(),
            "staging namespace {base} must remain a directory"
        );
        assert_eq!(
            std::fs::read_dir(&path).unwrap().count(),
            0,
            "staging namespace {base} must be empty"
        );
    }
    let conn = Connection::open(data.join("engine.db")).unwrap();
    let session_fts = fts_indexed_rows(&conn, "agent_messages_fts");
    let memory_fts = fts_indexed_rows(&conn, "memory_entries_fts");
    assert_eq!(session_fts, 0);
    assert_eq!(memory_fts, 0);
    drop(conn);
    recall_insert_session(
        &store,
        "post-wipe-session",
        &project_text,
        "Post wipe session",
        4_000,
    );
    recall_insert_message(
        &store,
        "post-wipe-message",
        "post-wipe-session",
        "user",
        "postwipetoken",
        4_000,
    );
    assert_eq!(
        store
            .search_agent_messages("postwipetoken", Some(Path::new(&project_text)), 20)
            .unwrap()
            .len(),
        1,
        "the session FTS triggers must keep working after the wipe"
    );
    store
        .insert_memory_entry(&direct_global_entry(
            "post-wipe-entry",
            "Post wipe entry",
            "postwipeentrytoken",
        ))
        .unwrap();
    assert_eq!(
        store
            .search_memory("postwipeentrytoken", &MemoryTarget::global(), 20)
            .unwrap()
            .len(),
        1,
        "the memory FTS triggers must keep working after the wipe"
    );

    let error = engine
        .skill_import_preview(&skill_picker.token, SkillImportDestination::User)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("not valid") || error.contains("expired"),
        "the full wipe must invalidate skill picker tokens: {error}"
    );
    let error = engine
        .memory_export(&memory_picker.token)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("not valid") || error.contains("expired"),
        "the full wipe must invalidate memory picker tokens: {error}"
    );
    let error = engine
        .skill_import(
            &staging.skill_review_token,
            &staging.skill_manifest_digest,
            SkillImportDestination::User,
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("not valid") || error.contains("expired"),
        "the full wipe must invalidate skill review tokens: {error}"
    );
    let error = engine
        .memory_import(
            &staging.memory_review_token,
            &staging.memory_source_digest,
            None,
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("not valid") || error.contains("expired"),
        "the full wipe must invalidate memory review tokens: {error}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn admin_wipes_refuse_during_an_active_turn_and_leave_data_and_staging() {
    let root = tempdir().unwrap();
    let project = root.path().join("project");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::write(project.join("src/app.js"), "console.log('admin guard')\n").unwrap();
    let data = root.path().join("data");
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&project).await.unwrap();
    let store = Store::open(&data).unwrap();
    let project = project.canonicalize().unwrap();
    seed_engine_admin_fixture(&store, &data, &project.to_string_lossy());

    let skill_leftover = data.join("import-staging/skills/active-turn-leftover");
    let memory_leftover = data.join("import-staging/memory/active-turn-leftover");
    std::fs::create_dir_all(&skill_leftover).unwrap();
    std::fs::create_dir_all(&memory_leftover).unwrap();
    std::fs::write(skill_leftover.join("SKILL.md"), "leftover").unwrap();
    std::fs::write(memory_leftover.join("source.json"), "leftover").unwrap();

    let mut stub = delayed_provider().await;
    engine
        .ai_save_provider(AiProviderInput {
            id: Some("admin-guard".to_owned()),
            name: "Admin guard provider".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: stub.base_url.clone(),
            model: "admin-guard-model".to_owned(),
            timeout_ms: 30_000,
            context_tokens: 32_000,
            is_default: true,
        })
        .unwrap();
    let session = engine
        .agent_create_session(AgentSessionCreateRequest {
            mode: AgentMode::Ask,
        })
        .await
        .unwrap();
    let (sender, _receiver) = mpsc::unbounded_channel();
    let engine_for_send = engine.clone();
    let session_id = session.id.clone();
    let send_task = tokio::spawn(async move {
        engine_for_send
            .agent_send(
                AgentSendRequest {
                    session_id,
                    prompt: "Say hello.".to_owned(),
                    profile_id: None,
                    consent_remote: false,
                    skill_activations: Vec::new(),
                    context_items: Vec::new(),
                    images: Vec::new(),
                },
                sender,
            )
            .await
    });
    let seen = stub.seen.take().unwrap();
    timeout(Duration::from_secs(60), seen)
        .await
        .expect("provider request timed out")
        .expect("provider request was observed");

    for error in [
        engine.delete_all_agent_memory().unwrap_err().to_string(),
        engine.delete_all_agent_data().unwrap_err().to_string(),
    ] {
        assert!(error.contains("agent turn"), "{error}");
    }
    assert!(engine.agent_profile().await.unwrap().is_some());
    assert_eq!(
        engine
            .memory_entries(Some(MemoryScope::Global), None)
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        engine
            .memory_entries(Some(MemoryScope::Project), None)
            .await
            .unwrap()
            .len(),
        1
    );
    let usage = store.agent_data_usage().unwrap();
    assert_eq!(usage.actions, 1);
    assert_eq!(usage.steps, 1);
    assert_eq!(usage.payloads, 1);
    assert_eq!(usage.run_sessions, 1);
    assert_eq!(usage.answers, 1);
    assert_eq!(usage.agent_sessions, 2);
    assert!(usage.agent_messages >= 2);
    assert_eq!(usage.agent_file_changes, 1);
    assert_eq!(usage.memory_profiles, 1);
    assert_eq!(usage.memory_entries, 2);
    assert_eq!(usage.memory_proposals, 1);
    assert_eq!(usage.import_batches, 1);
    assert_eq!(usage.import_batch_items, 1);
    assert_eq!(usage.memory_index_rows, 2);
    assert!(usage.session_index_rows >= 1);
    assert_eq!(usage.skill_preferences, 2);
    assert_eq!(usage.skill_pins, 1);
    assert_eq!(usage.skill_roots, 1);
    let engine_usage = engine.agent_data_usage().unwrap();
    assert_eq!(engine_usage.actions, 1);
    assert_eq!(engine_usage.agent_sessions, 2);
    assert_eq!(engine_usage.memory_entries, 2);
    assert_eq!(engine_usage.skill_preferences, 2);
    assert_eq!(engine_usage.skill_roots, 1);
    assert_eq!(engine_usage.staged_previews, 2);
    assert_eq!(engine_usage.staged_tokens, 0);
    assert!(skill_leftover.exists());
    assert!(memory_leftover.exists());
    assert_eq!(engine.skill_staging_counts().staged_previews, 1);
    assert_eq!(engine.memory_staging_counts().staged_previews, 1);

    stub.release.notify_one();
    let result = timeout(Duration::from_secs(20), send_task)
        .await
        .expect("agent turn timed out")
        .expect("agent task panicked");
    result.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_evidence_keeps_memory_and_skill_data_while_the_full_wipe_removes_it() {
    let root = tempdir().unwrap();
    let data_evidence = root.path().join("data-evidence");
    let project_evidence = root.path().join("project-evidence");
    std::fs::create_dir_all(&project_evidence).unwrap();
    let project_evidence = project_evidence.canonicalize().unwrap();
    let engine_evidence = Engine::new(&data_evidence).unwrap();
    engine_evidence
        .open_project(&project_evidence)
        .await
        .unwrap();
    let store_evidence = Store::open(&data_evidence).unwrap();
    seed_engine_admin_fixture(
        &store_evidence,
        &data_evidence,
        &project_evidence.to_string_lossy(),
    );
    engine_evidence.delete_all_evidence(true).unwrap();

    let evidence_usage = store_evidence.agent_data_usage().unwrap();
    assert_eq!(evidence_usage.actions, 0);
    assert_eq!(evidence_usage.steps, 0);
    assert_eq!(evidence_usage.payloads, 0);
    assert_eq!(evidence_usage.run_sessions, 0);
    assert_eq!(evidence_usage.answers, 0);
    assert_eq!(evidence_usage.agent_sessions, 0);
    assert_eq!(evidence_usage.agent_messages, 0);
    assert_eq!(evidence_usage.agent_file_changes, 0);
    assert_eq!(
        evidence_usage.session_index_rows, 0,
        "delete_evidence removes session FTS rows too"
    );
    assert_eq!(evidence_usage.memory_profiles, 1);
    assert_eq!(evidence_usage.memory_entries, 2);
    assert_eq!(evidence_usage.memory_proposals, 1);
    assert_eq!(evidence_usage.import_batches, 1);
    assert_eq!(evidence_usage.import_batch_items, 1);
    assert_eq!(evidence_usage.memory_index_rows, 2);
    assert_eq!(evidence_usage.skill_preferences, 2);
    assert_eq!(evidence_usage.skill_pins, 1);
    assert_eq!(evidence_usage.skill_roots, 1);

    let data_full = root.path().join("data-full");
    let project_full = root.path().join("project-full");
    std::fs::create_dir_all(&project_full).unwrap();
    let project_full = project_full.canonicalize().unwrap();
    let engine_full = Engine::new(&data_full).unwrap();
    engine_full.open_project(&project_full).await.unwrap();
    let store_full = Store::open(&data_full).unwrap();
    seed_engine_admin_fixture(&store_full, &data_full, &project_full.to_string_lossy());
    let counts = engine_full.delete_all_agent_data().unwrap();
    assert_eq!(
        counts.agent_sessions,
        Some(1),
        "full wipe removes sessions directly"
    );
    assert_eq!(counts.memory_profiles, Some(1));
    assert_eq!(counts.memory_entries, Some(2));
    assert_eq!(counts.skill_preferences, Some(2));
    let full_usage = store_full.agent_data_usage().unwrap();
    assert_eq!(full_usage.agent_sessions, 0);
    assert_eq!(full_usage.agent_messages, 0);
    assert_eq!(full_usage.memory_profiles, 0);
    assert_eq!(full_usage.memory_entries, 0);
    assert_eq!(full_usage.memory_proposals, 0);
    assert_eq!(full_usage.import_batches, 0);
    assert_eq!(full_usage.import_batch_items, 0);
    assert_eq!(full_usage.skill_preferences, 0);
    assert_eq!(full_usage.skill_pins, 0);
    assert_eq!(full_usage.skill_roots, 1);
}

#[test]
fn recall_and_memory_settings_dtos_serialize_camel_case() {
    let hit = engine::SessionSearchHit {
        message_id: "message-1".to_owned(),
        session_id: "session-1".to_owned(),
        session_title: "Session".to_owned(),
        project_id: "prj_1".to_owned(),
        project_label: "project".to_owned(),
        project_root: None,
        project_available: true,
        role: "user".to_owned(),
        snippet: "snippet".to_owned(),
        redaction_count: 1,
        created_at_ms: 1,
    };
    let value = serde_json::to_value(&hit).unwrap();
    for key in [
        "messageId",
        "sessionId",
        "sessionTitle",
        "projectId",
        "projectLabel",
        "projectAvailable",
        "role",
        "snippet",
        "redactionCount",
        "createdAtMs",
    ] {
        assert!(value.get(key).is_some(), "missing camelCase key {key}");
    }
    assert!(value.get("projectRoot").is_none());
    let response = engine::SessionSearchResponse {
        hits: vec![hit.clone()],
        redaction_count: 1,
    };
    let response_value = serde_json::to_value(&response).unwrap();
    assert!(response_value.get("hits").is_some());
    assert_eq!(response_value["redactionCount"], 1);

    let message = engine::SessionReadMessage {
        message_id: "message-1".to_owned(),
        role: "user".to_owned(),
        content: "redacted content".to_owned(),
        truncated: false,
        redaction_count: 2,
        created_at_ms: 1,
    };
    let read = engine::SessionRead {
        session_id: "session-1".to_owned(),
        session_title: "Session".to_owned(),
        project_id: "prj_1".to_owned(),
        project_label: "project".to_owned(),
        project_root: None,
        project_available: true,
        session_created_at_ms: 1,
        session_updated_at_ms: 2,
        offset: 0,
        limit: 20,
        total: 1,
        has_more: false,
        redaction_count: 2,
        messages: vec![message],
    };
    let read_value = serde_json::to_value(&read).unwrap();
    for key in [
        "sessionId",
        "sessionTitle",
        "projectId",
        "projectLabel",
        "projectAvailable",
        "sessionCreatedAtMs",
        "sessionUpdatedAtMs",
        "offset",
        "limit",
        "total",
        "hasMore",
        "redactionCount",
        "messages",
    ] {
        assert!(read_value.get(key).is_some(), "missing camelCase key {key}");
    }
    assert!(read_value.get("projectRoot").is_none());
    let message_value = &read_value["messages"][0];
    for key in [
        "messageId",
        "role",
        "content",
        "truncated",
        "redactionCount",
        "createdAtMs",
    ] {
        assert!(
            message_value.get(key).is_some(),
            "missing camelCase message key {key}"
        );
    }

    let usage = engine::AgentDataUsage {
        actions: 1,
        steps: 2,
        payloads: 3,
        run_sessions: 4,
        answers: 5,
        agent_sessions: 6,
        agent_messages: 7,
        agent_file_changes: 8,
        memory_profiles: 9,
        memory_entries: 10,
        memory_proposals: 11,
        import_batches: 12,
        import_batch_items: 13,
        memory_index_rows: 14,
        session_index_rows: 15,
        skill_preferences: 16,
        skill_pins: 17,
        skill_roots: 18,
        staged_previews: 19,
        staged_tokens: 20,
    };
    let usage_value = serde_json::to_value(&usage).unwrap();
    for key in [
        "actions",
        "steps",
        "payloads",
        "runSessions",
        "answers",
        "agentSessions",
        "agentMessages",
        "agentFileChanges",
        "memoryProfiles",
        "memoryEntries",
        "memoryProposals",
        "importBatches",
        "importBatchItems",
        "memoryIndexRows",
        "sessionIndexRows",
        "skillPreferences",
        "skillPins",
        "skillRoots",
        "stagedPreviews",
        "stagedTokens",
    ] {
        assert!(usage_value.get(key).is_some(), "missing usage key {key}");
    }
    assert_eq!(usage_value["stagedPreviews"], 19);
    assert_eq!(usage_value["importBatchItems"], 13);

    let counts = engine::AgentDeleteCounts {
        actions: Some(1),
        import_batch_items: Some(2),
        memory_index_rows: Some(3),
        session_index_rows: Some(4),
        skill_pins: Some(5),
        staged_previews: Some(6),
        staged_tokens: Some(7),
        ..engine::AgentDeleteCounts::default()
    };
    let counts_value = serde_json::to_value(&counts).unwrap();
    for key in [
        "actions",
        "importBatchItems",
        "memoryIndexRows",
        "sessionIndexRows",
        "skillPins",
        "stagedPreviews",
        "stagedTokens",
    ] {
        assert!(counts_value.get(key).is_some(), "missing count key {key}");
    }
    assert!(counts_value.get("steps").is_none());
    assert!(counts_value.get("import_batch_items").is_none());

    let update = serde_json::to_value(MemorySettingsUpdate {
        cross_project_recall_enabled: true,
    })
    .unwrap();
    assert_eq!(update["crossProjectRecallEnabled"], true);
    assert!(update.get("cross_project_recall_enabled").is_none());
}

#[test]
fn memory_settings_read_model_serializes_camel_case() {
    let root = tempdir().unwrap();
    let engine = Engine::new(&root.path().join("data")).unwrap();
    let value = serde_json::to_value(engine.memory_settings().unwrap()).unwrap();
    for key in [
        "crossProjectRecallEnabled",
        "crossProjectRecallDefault",
        "crossProjectRecallSettingKey",
        "crossProjectRecallRequiresExplicitAllProjects",
        "crossProjectRecallWarning",
        "historySearchGated",
    ] {
        assert!(
            value.get(key).is_some(),
            "missing camelCase MemorySettings key {key}"
        );
    }
    for key in [
        "cross_project_recall_enabled",
        "cross_project_recall_default",
        "cross_project_recall_setting_key",
        "cross_project_recall_requires_explicit_all_projects",
        "cross_project_recall_warning",
        "history_search_gated",
    ] {
        assert!(
            value.get(key).is_none(),
            "snake_case MemorySettings key must not be serialized: {key}"
        );
    }
    assert_eq!(
        value.as_object().unwrap().len(),
        6,
        "the read model must serialize exactly its six camelCase fields"
    );
    assert_eq!(value["crossProjectRecallEnabled"], false);
    assert_eq!(value["crossProjectRecallDefault"], false);
    assert_eq!(
        value["crossProjectRecallSettingKey"],
        MEMORY_CROSS_PROJECT_RECALL_SETTING_KEY
    );
    assert_eq!(value["crossProjectRecallRequiresExplicitAllProjects"], true);
    assert!(
        value["crossProjectRecallWarning"]
            .as_str()
            .unwrap()
            .contains("remote model")
    );
    assert_eq!(value["historySearchGated"], false);
}

#[test]
fn admin_wipes_are_idempotent_on_an_empty_database() {
    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let engine = Engine::new(&data).unwrap();
    let memory_first = engine.delete_all_agent_memory().unwrap();
    assert_eq!(memory_first.memory_profiles, Some(0));
    assert_eq!(memory_first.memory_entries, Some(0));
    assert_eq!(memory_first.memory_proposals, Some(0));
    assert_eq!(memory_first.import_batches, Some(0));
    assert_eq!(memory_first.import_batch_items, Some(0));
    assert_eq!(memory_first.memory_index_rows, Some(0));
    assert_eq!(memory_first.actions, None);
    assert_eq!(memory_first.agent_sessions, None);
    assert_eq!(memory_first.skill_preferences, None);
    assert_eq!(memory_first.staged_previews, None);
    assert_eq!(memory_first.staged_tokens, None);
    let memory_second = engine.delete_all_agent_memory().unwrap();
    assert_eq!(
        memory_first, memory_second,
        "memory wipe must be idempotent"
    );

    let full_first = engine.delete_all_agent_data().unwrap();
    for value in [
        full_first.actions,
        full_first.steps,
        full_first.payloads,
        full_first.run_sessions,
        full_first.answers,
        full_first.agent_sessions,
        full_first.agent_messages,
        full_first.agent_file_changes,
        full_first.memory_profiles,
        full_first.memory_entries,
        full_first.memory_proposals,
        full_first.import_batches,
        full_first.import_batch_items,
        full_first.memory_index_rows,
        full_first.session_index_rows,
        full_first.skill_preferences,
        full_first.skill_pins,
        full_first.staged_previews,
        full_first.staged_tokens,
    ] {
        assert_eq!(value, Some(0), "an empty full wipe must enumerate zero");
    }
    let full_second = engine.delete_all_agent_data().unwrap();
    assert_eq!(full_first, full_second, "full wipe must be idempotent");
    assert_eq!(engine.skill_staging_counts().staged_previews, 0);
    assert_eq!(engine.skill_staging_counts().staged_tokens, 0);
    assert_eq!(engine.memory_staging_counts().staged_previews, 0);
    assert_eq!(engine.memory_staging_counts().staged_tokens, 0);
    let usage = engine.agent_data_usage().unwrap();
    assert_eq!(usage.actions, 0);
    assert_eq!(usage.agent_sessions, 0);
    assert_eq!(usage.memory_entries, 0);
    assert_eq!(usage.skill_preferences, 0);
    assert_eq!(usage.skill_roots, 0);
    assert_eq!(usage.staged_previews, 0);
    assert_eq!(usage.staged_tokens, 0);
}

#[cfg(unix)]
#[test]
fn skill_staging_wipe_removes_a_symlinked_namespace_without_following_it() {
    let dir = tempdir().unwrap();
    let data = dir.path().join("data");
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(data.join("import-staging")).unwrap();
    std::fs::create_dir_all(outside.join("tree")).unwrap();
    std::fs::write(outside.join("keep.txt"), "keep").unwrap();
    std::fs::write(outside.join("tree/SKILL.md"), "keep").unwrap();
    let sentinel = outside.join("keep.txt");
    let base = data.join("import-staging/skills");
    std::os::unix::fs::symlink(&outside, &base).unwrap();
    let tokens = SkillTokenRegistry::new(&data);
    assert_eq!(tokens.wipe_all().unwrap(), 1);
    assert!(sentinel.is_file(), "the symlink target must be preserved");
    assert!(
        outside.join("tree/SKILL.md").is_file(),
        "entries inside the symlink target must be preserved"
    );
    assert!(
        std::fs::symlink_metadata(&base).is_err(),
        "the symlink entry itself must be removed, not followed"
    );
    assert_eq!(tokens.counts(), (0, 0));

    let store = Arc::new(Store::open(&data).unwrap());
    let service = SkillsService::new(Arc::clone(&store), &data, None);
    std::os::unix::fs::symlink(&outside, &base).unwrap();
    assert_eq!(service.wipe_staging().unwrap(), 1);
    assert!(sentinel.is_file());
    assert!(outside.join("tree/SKILL.md").is_file());
    assert!(
        std::fs::symlink_metadata(&base).is_err(),
        "SkillsService::wipe_staging must also remove the symlink entry"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn full_wipe_clears_all_tokens_before_commit_and_surfaces_staging_cleanup_failure() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let project = root.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let project = project.canonicalize().unwrap();
    let project_text = project.to_string_lossy().into_owned();
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&project).await.unwrap();
    let store = Store::open(&data).unwrap();
    seed_engine_admin_fixture(&store, &data, &project_text);
    let staging = create_engine_staging(&engine, root.path(), &data).await;
    let skill_picker = engine
        .issue_skill_import_selection(staging.skill_source.clone())
        .unwrap();
    let memory_picker = engine
        .issue_memory_export_selection(staging.memory_export_destination.clone())
        .unwrap();
    let usage_before = store.agent_data_usage().unwrap();

    let skills_base = data.join("import-staging/skills");
    let original = std::fs::metadata(&skills_base).unwrap().permissions();
    let mut read_only = original.clone();
    read_only.set_mode(0o500);
    std::fs::set_permissions(&skills_base, read_only).unwrap();
    let error = engine.delete_all_agent_data().unwrap_err().to_string();
    std::fs::set_permissions(&skills_base, original).unwrap();
    assert!(error.contains("staging cleanup failed"), "{error}");

    // Every token was invalidated before the Store commit was refused, and the
    // memory cleanup was still attempted even though skill cleanup failed.
    assert_eq!(engine.skill_staging_counts().staged_tokens, 0);
    assert_eq!(engine.memory_staging_counts().staged_tokens, 0);
    assert_eq!(engine.memory_staging_counts().staged_previews, 0);
    assert_eq!(
        engine.skill_staging_counts().staged_previews,
        1,
        "the failed skill namespace cleanup left its preview in place"
    );
    for error in [
        engine
            .skill_import_preview(&skill_picker.token, SkillImportDestination::User)
            .await
            .unwrap_err()
            .to_string(),
        engine
            .memory_export(&memory_picker.token)
            .await
            .unwrap_err()
            .to_string(),
        engine
            .skill_import(
                &staging.skill_review_token,
                &staging.skill_manifest_digest,
                SkillImportDestination::User,
            )
            .await
            .unwrap_err()
            .to_string(),
        engine
            .memory_import(
                &staging.memory_review_token,
                &staging.memory_source_digest,
                None,
            )
            .await
            .unwrap_err()
            .to_string(),
    ] {
        assert!(
            error.contains("not valid") || error.contains("expired"),
            "every picker/review token must be dead after the failed wipe: {error}"
        );
    }
    assert_eq!(
        store.agent_data_usage().unwrap(),
        usage_before,
        "the Store wipe must not commit when namespace cleanup fails"
    );

    let counts = engine.delete_all_agent_data().unwrap();
    assert_eq!(counts.agent_sessions, Some(1));
    assert_eq!(counts.memory_entries, Some(2));
    assert_eq!(counts.skill_preferences, Some(2));
    assert_eq!(engine.skill_staging_counts().staged_previews, 0);
    assert_eq!(engine.memory_staging_counts().staged_previews, 0);
    assert_eq!(engine.skill_staging_counts().staged_tokens, 0);
    assert_eq!(engine.memory_staging_counts().staged_tokens, 0);
}

#[test]
fn memory_import_rejects_changed_options_and_discards_the_preview() {
    let (_dir, data, store, tokens, service) = open_import_service();
    let now = 10_000;
    let source = write_import_file(
        &data,
        "options-mismatch.json",
        &import_document_json(
            vec![import_entry_json(
                "global",
                "fact",
                "Options entry",
                "options content",
                false,
                &[],
            )],
            None,
            None,
        ),
    );
    let preview_options = MemoryImportOptions {
        project_mapping: MemoryImportProjectMapping::Global,
        replace_profile: false,
        preserve_pins: false,
    };
    let token = service.issue_import_source(&source, now).unwrap();
    let preview = service
        .preview(&token.token, Some(preview_options.clone()), None, now)
        .unwrap();
    assert_eq!(preview.options, preview_options);
    assert!(preview.can_import);
    let changed = MemoryImportOptions {
        project_mapping: MemoryImportProjectMapping::Global,
        replace_profile: true,
        preserve_pins: false,
    };
    let error = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            Some(changed),
            None,
            now,
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("options changed"), "{error}");
    assert!(!import_staging_dir(&data, &preview.review_token).exists());
    let counts = tokens.counts();
    assert_eq!(counts.staged_previews, 0);
    assert_eq!(counts.staged_tokens, 0);
    let error = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            Some(preview_options),
            None,
            now,
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("not valid"), "{error}");
    assert!(
        store
            .memory_entries(&MemoryTarget::global(), 10)
            .unwrap()
            .is_empty()
    );
    assert!(store.import_batches(10).unwrap().is_empty());
}

#[test]
fn memory_import_uses_the_staged_bytes_after_the_source_is_deleted_or_changed() {
    let (_dir, data, store, _tokens, service) = open_import_service();
    let now = 10_000;
    let deleted_source = write_import_file(
        &data,
        "source-deleted.json",
        &import_document_json(
            vec![import_entry_json(
                "global",
                "fact",
                "Staged after delete",
                "staged delete content",
                false,
                &[],
            )],
            None,
            None,
        ),
    );
    let token = service.issue_import_source(&deleted_source, now).unwrap();
    let preview = service.preview(&token.token, None, None, now).unwrap();
    std::fs::remove_file(&deleted_source).unwrap();
    let result = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now,
        )
        .unwrap();
    assert_eq!(result.imported_entries, 1);
    assert!(!deleted_source.exists());
    assert!(
        store
            .memory_entries(&MemoryTarget::global(), 10)
            .unwrap()
            .iter()
            .any(|entry| entry.title == "Staged after delete")
    );

    let changed_source = write_import_file(
        &data,
        "source-changed.json",
        &import_document_json(
            vec![import_entry_json(
                "global",
                "fact",
                "Staged after change",
                "staged change content",
                false,
                &[],
            )],
            None,
            None,
        ),
    );
    let token = service.issue_import_source(&changed_source, now).unwrap();
    let preview = service.preview(&token.token, None, None, now).unwrap();
    std::fs::write(
        &changed_source,
        serde_json::to_vec(&import_document_json(
            vec![import_entry_json(
                "global",
                "fact",
                "Changed source ignored",
                "changed source content",
                false,
                &[],
            )],
            None,
            None,
        ))
        .unwrap(),
    )
    .unwrap();
    let result = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now,
        )
        .unwrap();
    assert_eq!(result.imported_entries, 1);
    let entries = store.memory_entries(&MemoryTarget::global(), 10).unwrap();
    assert!(
        entries
            .iter()
            .any(|entry| entry.title == "Staged after change")
    );
    assert!(
        entries
            .iter()
            .all(|entry| entry.title != "Changed source ignored")
    );
}

#[test]
fn memory_import_export_tokens_expire_at_the_boundary() {
    let (_dir, data, _store, tokens, service) = open_import_service();
    let now = 20_000;
    let expired_destination = data.join("expired-export.json");
    let token = service
        .issue_export_destination(&expired_destination, now)
        .unwrap();
    assert_eq!(token.expires_at_ms, now + MEMORY_TOKEN_TTL_MS);
    let error = service
        .export(&token.token, None, now + MEMORY_TOKEN_TTL_MS)
        .unwrap_err()
        .to_string();
    assert!(error.contains("expired"), "{error}");
    assert!(!expired_destination.exists());
    assert_eq!(tokens.counts().staged_tokens, 0);

    let fresh_destination = data.join("fresh-export.json");
    let token = service
        .issue_export_destination(&fresh_destination, now)
        .unwrap();
    let result = service
        .export(&token.token, None, now + MEMORY_TOKEN_TTL_MS - 1)
        .unwrap();
    assert_eq!(result.entries, 0);
    assert!(fresh_destination.is_file());
}

#[test]
fn memory_import_warnings_are_plaintext_heuristic_and_value_free() {
    let (_dir, data, _store, _tokens, service) = open_import_service();
    let now = 10_000;
    let title_canary = "WARNING_TITLE_CANARY_5c1f";
    let content_canary = "WARNING_CONTENT_CANARY_7a2d";
    let profile_canary = "WARNING_PROFILE_CANARY_9b3e";
    let source = write_import_file(
        &data,
        "warnings.json",
        &import_document_json(
            vec![import_entry_json(
                "global",
                "fact",
                title_canary,
                content_canary,
                false,
                &[],
            )],
            Some(profile_canary),
            None,
        ),
    );
    let canaries = [title_canary, content_canary, profile_canary];
    let token = service.issue_import_source(&source, now).unwrap();
    let preview = service.preview(&token.token, None, None, now).unwrap();
    assert_plaintext_heuristic_warnings(&preview.warnings, &canaries);
    let result = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now,
        )
        .unwrap();
    assert_plaintext_heuristic_warnings(&result.warnings, &canaries);
    let destination = data.join("warnings-export.json");
    let token = service.issue_export_destination(&destination, now).unwrap();
    let export = service.export(&token.token, None, now).unwrap();
    assert_plaintext_heuristic_warnings(&export.warnings, &canaries);
}

#[test]
fn memory_import_preview_does_not_echo_entry_content_and_confines_profile_text_to_the_diff() {
    let (_dir, data, _store, _tokens, service) = open_import_service();
    let now = 10_000;
    let entry_content = "ENTRY_CONTENT_CANARY_4d8a";
    let profile_content = "PROFILE_CANARY_ALPHA\nPROFILE_CANARY_BETA";
    let source_label = "ENTRY_SOURCE_LABEL_CANARY_6e0b";
    let mut entry = import_entry_json("global", "fact", "Preview title", entry_content, false, &[]);
    entry["sourceLabel"] = json!(source_label);
    let source = write_import_file(
        &data,
        "preview-echo.json",
        &import_document_json(vec![entry], Some(profile_content), None),
    );
    let token = service.issue_import_source(&source, now).unwrap();
    let preview = service.preview(&token.token, None, None, now).unwrap();
    let value = serde_json::to_value(&preview).unwrap();
    let serialized = value.to_string();
    assert!(
        !serialized.contains(entry_content),
        "entry content must not be echoed in the preview"
    );
    assert!(!serialized.contains(source_label));
    let mut without_diff = value.as_object().unwrap().clone();
    without_diff.remove("profileDiff");
    assert!(
        !Value::Object(without_diff)
            .to_string()
            .contains("PROFILE_CANARY_ALPHA"),
        "profile text is only echoed inside the deliberate profile diff"
    );
    assert!(serialized.contains("PROFILE_CANARY_ALPHA"));
    let diff = preview.profile_diff.as_ref().unwrap();
    assert!(
        diff.lines
            .iter()
            .any(|line| line.text == "PROFILE_CANARY_ALPHA")
    );
    assert!(
        diff.lines
            .iter()
            .any(|line| line.text == "PROFILE_CANARY_BETA")
    );
}

#[test]
fn memory_import_preview_refuses_bom_invalid_utf8_and_unknown_fields() {
    let (_dir, data, store, tokens, service) = open_import_service();
    let now = 10_000;
    let valid_document = import_document_json(
        vec![import_entry_json(
            "global",
            "fact",
            "Parser entry",
            "parser content",
            false,
            &[],
        )],
        None,
        None,
    );

    let mut bom = vec![0xEF, 0xBB, 0xBF];
    bom.extend(serde_json::to_vec(&valid_document).unwrap());
    let bom_path = data.join("bom.json");
    std::fs::write(&bom_path, bom).unwrap();
    let token = service.issue_import_source(&bom_path, now).unwrap();
    let error = service
        .preview(&token.token, None, None, now)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("not valid") && error.contains("JSON"),
        "{error}"
    );

    let invalid_utf8 = data.join("invalid-utf8.json");
    std::fs::write(&invalid_utf8, [0xFF, 0xFE, 0xFD]).unwrap();
    let token = service.issue_import_source(&invalid_utf8, now).unwrap();
    let error = service
        .preview(&token.token, None, None, now)
        .unwrap_err()
        .to_string();
    assert!(error.contains("UTF-8"), "{error}");

    let unknown_top_field = "UNKNOWN_TOP_LEVEL_FIELD_CANARY";
    let mut unknown_top = valid_document.clone();
    unknown_top[unknown_top_field] = json!(true);
    let path = write_import_file(&data, "unknown-top.json", &unknown_top);
    let token = service.issue_import_source(&path, now).unwrap();
    let error = service
        .preview(&token.token, None, None, now)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("not valid") && error.contains("JSON"),
        "{error}"
    );
    assert!(!error.contains(unknown_top_field), "{error}");

    let unknown_entry_field = "UNKNOWN_ENTRY_FIELD_CANARY";
    let mut unknown_entry = valid_document.clone();
    unknown_entry["entries"][0][unknown_entry_field] = json!(1);
    let path = write_import_file(&data, "unknown-entry.json", &unknown_entry);
    let token = service.issue_import_source(&path, now).unwrap();
    let error = service
        .preview(&token.token, None, None, now)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("not valid") && error.contains("JSON"),
        "{error}"
    );
    assert!(!error.contains(unknown_entry_field), "{error}");

    let supplied_id = "00000000-0000-4000-8000-000000000000";
    let mut with_id = valid_document;
    with_id["entries"][0]["id"] = json!(supplied_id);
    let path = write_import_file(&data, "entry-id.json", &with_id);
    let token = service.issue_import_source(&path, now).unwrap();
    let error = service
        .preview(&token.token, None, None, now)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("not valid") && error.contains("JSON"),
        "{error}"
    );
    assert!(!error.contains(supplied_id), "{error}");

    assert_eq!(tokens.counts().staged_previews, 0);
    assert!(
        store
            .memory_entries(&MemoryTarget::global(), 10)
            .unwrap()
            .is_empty()
    );
    assert!(store.import_batches(10).unwrap().is_empty());
}

#[test]
fn memory_import_preserves_source_labels_regenerates_ids_and_marks_import_origin() {
    let (_dir, data, store, _tokens, service) = open_import_service();
    let now = 10_000;
    let mut first = import_entry_json(
        "global",
        "fact",
        "Labeled import A",
        "labeled import content A",
        false,
        &[],
    );
    first["sourceLabel"] = json!("Captured source label A");
    let mut second = import_entry_json(
        "global",
        "fact",
        "Labeled import B",
        "labeled import content B",
        false,
        &[],
    );
    second["sourceLabel"] = json!("Captured source label B");
    let source = write_import_file(
        &data,
        "source-labels.json",
        &import_document_json(vec![first, second], None, None),
    );
    let token = service.issue_import_source(&source, now).unwrap();
    let preview = service.preview(&token.token, None, None, now).unwrap();
    let result = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now,
        )
        .unwrap();
    assert_eq!(result.imported_entries, 2);
    let entries = store.memory_entries(&MemoryTarget::global(), 10).unwrap();
    assert_eq!(entries.len(), 2);
    let first_entry = entries
        .iter()
        .find(|entry| entry.title == "Labeled import A")
        .unwrap();
    let second_entry = entries
        .iter()
        .find(|entry| entry.title == "Labeled import B")
        .unwrap();
    assert_eq!(
        first_entry.source_label.as_deref(),
        Some("Captured source label A")
    );
    assert_eq!(
        second_entry.source_label.as_deref(),
        Some("Captured source label B")
    );
    for entry in [first_entry, second_entry] {
        assert_eq!(entry.origin, MemoryOrigin::Import);
        assert_eq!(
            entry.import_batch_id.as_deref(),
            Some(result.batch_id.as_str())
        );
        let parsed = Uuid::parse_str(&entry.id).unwrap();
        assert_eq!(parsed.get_version_num(), 4);
        assert!(result.entry_ids.contains(&entry.id));
    }
    assert_ne!(first_entry.id, second_entry.id);
}

#[test]
fn memory_import_accepts_exactly_one_thousand_entries_and_four_mib_files() {
    let (_dir, data, store, _tokens, service) = open_import_service();
    let now = 10_000;
    let entries = (0..1_000)
        .map(|index| {
            import_entry_json(
                "global",
                "fact",
                &format!("Exact entry {index}"),
                "exact entry content",
                false,
                &[],
            )
        })
        .collect::<Vec<_>>();
    let source = write_import_file(
        &data,
        "exactly-1000.json",
        &import_document_json(entries, None, None),
    );
    let token = service.issue_import_source(&source, now).unwrap();
    let preview = service.preview(&token.token, None, None, now).unwrap();
    assert_eq!(preview.entry_count, 1_000);
    assert_eq!(preview.import_count, 1_000);
    assert!(preview.can_import);
    let result = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now,
        )
        .unwrap();
    assert_eq!(result.imported_entries, 1_000);
    assert_eq!(result.entry_ids.len(), 1_000);
    assert_eq!(
        store
            .memory_entries(&MemoryTarget::global(), 2_000)
            .unwrap()
            .len(),
        1_000
    );
    let batch = store.import_batch(&result.batch_id).unwrap().unwrap();
    assert_eq!(batch.entry_count, 1_000);
    assert_eq!(
        store.import_batch_items(&result.batch_id).unwrap().len(),
        1_000
    );

    let (_size_dir, size_data, size_store, _size_tokens, size_service) = open_import_service();
    let document = import_document_json(
        vec![import_entry_json(
            "global",
            "fact",
            "Exact size entry",
            "exact size content",
            false,
            &[],
        )],
        None,
        None,
    );
    let mut bytes = serde_json::to_vec(&document).unwrap();
    assert!(bytes.len() < MEMORY_IMPORT_MAX_BYTES);
    bytes.resize(MEMORY_IMPORT_MAX_BYTES, b' ');
    let source = size_data.join("exactly-4mib.json");
    std::fs::write(&source, &bytes).unwrap();
    assert_eq!(
        std::fs::metadata(&source).unwrap().len(),
        MEMORY_IMPORT_MAX_BYTES as u64
    );
    let token = size_service.issue_import_source(&source, now).unwrap();
    let preview = size_service.preview(&token.token, None, None, now).unwrap();
    assert_eq!(preview.source_bytes, MEMORY_IMPORT_MAX_BYTES as u64);
    assert_eq!(preview.import_count, 1);
    assert!(preview.can_import);
    let result = size_service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now,
        )
        .unwrap();
    assert_eq!(result.imported_entries, 1);
    assert_eq!(
        size_store
            .memory_entries(&MemoryTarget::global(), 10)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn memory_import_staging_is_removed_when_the_profile_changes_before_apply() {
    let (_dir, data, store, tokens, service) = open_import_service();
    let now = 10_000;
    store.set_agent_profile("previewed profile", now).unwrap();
    let source = write_import_file(
        &data,
        "profile-change.json",
        &import_document_json(
            vec![import_entry_json(
                "global",
                "fact",
                "Profile change entry",
                "profile change content",
                false,
                &[],
            )],
            Some("replacement profile"),
            None,
        ),
    );
    let replace = MemoryImportOptions {
        project_mapping: MemoryImportProjectMapping::Global,
        replace_profile: true,
        preserve_pins: false,
    };
    let token = service.issue_import_source(&source, now).unwrap();
    let preview = service
        .preview(&token.token, Some(replace), None, now)
        .unwrap();
    assert!(preview.profile_replacement);
    store.set_agent_profile("changed profile", now + 1).unwrap();
    let error = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now + 2,
        )
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("profile changed since the preview"),
        "{error}"
    );
    assert!(!import_staging_dir(&data, &preview.review_token).exists());
    let counts = tokens.counts();
    assert_eq!(counts.staged_previews, 0);
    assert_eq!(counts.staged_tokens, 0);
    let error = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now + 2,
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("not valid"), "{error}");
    assert!(store.import_batches(10).unwrap().is_empty());
    assert!(
        store
            .memory_entries(&MemoryTarget::global(), 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store.agent_profile().unwrap().unwrap().content,
        "changed profile"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn memory_import_preview_is_bound_to_its_project_across_a_switch() {
    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let project_a = root.path().join("project-a");
    let project_b = root.path().join("project-b");
    std::fs::create_dir_all(project_a.join("src")).unwrap();
    std::fs::create_dir_all(project_b.join("src")).unwrap();
    std::fs::write(project_a.join("src/app.js"), "console.log('a')\n").unwrap();
    std::fs::write(project_b.join("src/app.js"), "console.log('b')\n").unwrap();
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&project_a).await.unwrap();
    let source = write_import_file(
        &data,
        "project-bound.json",
        &import_document_json(
            vec![import_entry_json(
                "project",
                "fact",
                "Project-bound entry",
                "project-bound content",
                false,
                &[],
            )],
            None,
            Some(("source-project", "/tmp/source-project")),
        ),
    );
    let canonical_a = project_a
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let canonical_b = project_b
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let token = engine.issue_memory_import_selection(source).unwrap();
    let preview = engine
        .memory_import_preview(&token.token, None)
        .await
        .unwrap();
    assert_eq!(
        preview.options.project_mapping,
        MemoryImportProjectMapping::CurrentProject
    );
    assert_eq!(preview.current_project.as_ref().unwrap().root, canonical_a);
    assert!(preview.can_import);
    let review_token = preview.review_token.clone();
    let digest = preview.source_digest.clone();

    engine.open_project(&project_b).await.unwrap();
    let error = engine
        .memory_import(&review_token, &digest, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("current project changed"), "{error}");
    let side_store = Store::open(&data).unwrap();
    assert!(
        side_store
            .memory_entries(&MemoryTarget::project(canonical_a.clone()), 10)
            .unwrap()
            .is_empty()
    );
    assert!(
        side_store
            .memory_entries(&MemoryTarget::project(canonical_b), 10)
            .unwrap()
            .is_empty(),
        "a project-A preview must not rebind its project entries to project B"
    );
    assert!(
        side_store
            .memory_entries(&MemoryTarget::global(), 10)
            .unwrap()
            .is_empty()
    );
    assert!(side_store.import_batches(10).unwrap().is_empty());
    assert!(!import_staging_dir(&data, &review_token).exists());
    let counts = engine.memory_staging_counts();
    assert_eq!(counts.staged_previews, 0);
    assert_eq!(counts.staged_tokens, 0);

    engine.open_project(&project_a).await.unwrap();
    let error = engine
        .memory_import(&review_token, &digest, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("not valid"), "{error}");
}

#[cfg(unix)]
#[test]
fn memory_import_picker_tokens_are_bound_to_the_selected_paths() {
    let (root, data, store, tokens, service) = open_import_service();
    let now = 10_000;
    let document = |title: &str| {
        import_document_json(
            vec![import_entry_json(
                "global",
                "fact",
                title,
                "picker path content",
                false,
                &[],
            )],
            None,
            None,
        )
    };

    let deleted = write_import_file(&data, "picker-deleted.json", &document("Picker deleted"));
    let token = service.issue_import_source(&deleted, now).unwrap();
    std::fs::remove_file(&deleted).unwrap();
    let error = service
        .preview(&token.token, None, None, now)
        .unwrap_err()
        .to_string();
    assert!(error.contains("no longer available"), "{error}");

    let original = write_import_file(&data, "picker-original.json", &document("Picker original"));
    let other = write_import_file(&data, "picker-other.json", &document("Picker other"));
    let token = service.issue_import_source(&original, now).unwrap();
    std::fs::remove_file(&original).unwrap();
    std::os::unix::fs::symlink(&other, &original).unwrap();
    let error = service
        .preview(&token.token, None, None, now)
        .unwrap_err()
        .to_string();
    assert!(error.contains("changed since it was selected"), "{error}");

    let export_parent = root.path().join("picker-export-parent");
    std::fs::create_dir_all(&export_parent).unwrap();
    let destination = export_parent.join("out.json");
    let token = service.issue_export_destination(&destination, now).unwrap();
    std::fs::remove_dir(&export_parent).unwrap();
    let error = service
        .export(&token.token, None, now)
        .unwrap_err()
        .to_string();
    assert!(error.contains("no longer available"), "{error}");
    assert!(!destination.exists());

    let export_parent = root.path().join("picker-export-retarget");
    std::fs::create_dir_all(&export_parent).unwrap();
    let outside = root.path().join("picker-export-outside");
    std::fs::create_dir_all(&outside).unwrap();
    let destination = export_parent.join("out.json");
    let token = service.issue_export_destination(&destination, now).unwrap();
    std::fs::remove_dir(&export_parent).unwrap();
    std::os::unix::fs::symlink(&outside, &export_parent).unwrap();
    let error = service
        .export(&token.token, None, now)
        .unwrap_err()
        .to_string();
    assert!(error.contains("changed since it was selected"), "{error}");
    assert!(!outside.join("out.json").exists());

    let raced_destination = root.path().join("picker-raced.json");
    let token = service
        .issue_export_destination(&raced_destination, now)
        .unwrap();
    std::fs::write(&raced_destination, b"keep-existing").unwrap();
    let error = service
        .export(&token.token, None, now)
        .unwrap_err()
        .to_string();
    assert!(error.contains("already exists"), "{error}");
    assert_eq!(std::fs::read(&raced_destination).unwrap(), b"keep-existing");

    let counts = tokens.counts();
    assert_eq!(counts.staged_previews, 0);
    assert_eq!(counts.staged_tokens, 0);
    assert!(
        store
            .memory_entries(&MemoryTarget::global(), 10)
            .unwrap()
            .is_empty()
    );
    assert!(store.import_batches(10).unwrap().is_empty());
}

#[test]
fn memory_import_export_file_is_private_and_never_partially_overwrites() {
    let (root, _data, _store, _tokens, service) = open_import_service();
    let now = 10_000;
    let export_dir = root.path().join("private-export");
    std::fs::create_dir_all(&export_dir).unwrap();
    let list_names = || {
        let mut names = std::fs::read_dir(&export_dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect::<Vec<_>>();
        names.sort();
        names
    };

    let existing = export_dir.join("existing.json");
    std::fs::write(&existing, b"keep-existing").unwrap();
    let token = service.issue_export_destination(&existing, now).unwrap();
    let error = service
        .export(&token.token, None, now)
        .unwrap_err()
        .to_string();
    assert!(error.contains("already exists"), "{error}");
    assert_eq!(std::fs::read(&existing).unwrap(), b"keep-existing");
    assert_eq!(list_names(), vec!["existing.json"]);

    let destination = export_dir.join("memory.json");
    let token = service.issue_export_destination(&destination, now).unwrap();
    let result = service.export(&token.token, None, now).unwrap();
    assert_eq!(result.entries, 0);
    assert!(destination.is_file());
    assert_eq!(list_names(), vec!["existing.json", "memory.json"]);
    let value: Value = serde_json::from_slice(&std::fs::read(&destination).unwrap()).unwrap();
    assert_eq!(value["format"], "elucid.agent-memory");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&destination)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
}

#[test]
fn memory_import_export_truncates_long_project_labels_for_a_round_trip() {
    let (root, data, store, _tokens, service) = open_import_service();
    let now = 10_000;
    let long_name = "p".repeat(220);
    let project_root = root.path().join(&long_name);
    std::fs::create_dir_all(&project_root).unwrap();
    let project_root = project_root
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let memory = MemoryService::new(Arc::clone(&store), data.clone());
    memory
        .create(
            &MemoryTarget::project(&project_root),
            memory_input(
                MemoryScope::Project,
                MemoryCategory::Fact,
                "Long label entry",
                "long label content",
            ),
            now,
        )
        .unwrap();
    let destination = data.join("long-label-export.json");
    let token = service.issue_export_destination(&destination, now).unwrap();
    let exported = service
        .export(&token.token, Some(&project_root), now)
        .unwrap();
    assert_eq!(exported.entries, 1);
    let value: Value = serde_json::from_slice(&std::fs::read(&destination).unwrap()).unwrap();
    let label = value["project"]["label"].as_str().unwrap();
    assert_eq!(label.chars().count(), 200);
    assert_eq!(value["project"]["root"], project_root.as_str());

    let (_import_dir, import_data, import_store, _import_tokens, import_service) =
        open_import_service();
    let token = import_service
        .issue_import_source(&destination, now)
        .unwrap();
    let preview = import_service
        .preview(&token.token, None, Some(&project_root), now)
        .unwrap();
    assert!(preview.can_import);
    assert_eq!(preview.entry_count, 1);
    assert_eq!(
        preview
            .source_project
            .as_ref()
            .unwrap()
            .label
            .chars()
            .count(),
        200
    );
    assert_eq!(
        preview
            .current_project
            .as_ref()
            .unwrap()
            .label
            .chars()
            .count(),
        200
    );
    let result = import_service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            Some(&project_root),
            now,
        )
        .unwrap();
    assert_eq!(result.imported_entries, 1);
    assert_eq!(
        import_store
            .memory_entries(&MemoryTarget::project(&project_root), 10)
            .unwrap()
            .len(),
        1
    );
    let _ = import_data;
}

#[cfg(unix)]
#[test]
fn memory_import_staging_symlink_directory_is_refused_and_cleaned() {
    let (root, data, store, tokens, service) = open_import_service();
    let now = 10_000;
    let source = write_import_file(
        &data,
        "staging-symlink-source.json",
        &import_document_json(
            vec![import_entry_json(
                "global",
                "fact",
                "Staging symlink entry",
                "staging symlink content",
                false,
                &[],
            )],
            None,
            None,
        ),
    );
    let token = service.issue_import_source(&source, now).unwrap();
    let preview = service.preview(&token.token, None, None, now).unwrap();
    let staging = import_staging_dir(&data, &preview.review_token);
    let staged_bytes = std::fs::read(staging.join("source.json")).unwrap();
    let outside = root.path().join("staging-outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("source.json"), &staged_bytes).unwrap();
    std::fs::remove_dir_all(&staging).unwrap();
    std::os::unix::fs::symlink(&outside, &staging).unwrap();
    let error = service
        .import(
            &preview.review_token,
            &preview.source_digest,
            None,
            None,
            now,
        )
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("staging folder is not a real directory"),
        "{error}"
    );
    assert!(
        outside.join("source.json").is_file(),
        "the symlink target must not be removed"
    );
    assert!(
        std::fs::symlink_metadata(&staging).is_err(),
        "the invalid staging symlink must be cleaned"
    );
    let counts = tokens.counts();
    assert_eq!(counts.staged_previews, 0);
    assert_eq!(counts.staged_tokens, 0);
    assert!(
        store
            .memory_entries(&MemoryTarget::global(), 10)
            .unwrap()
            .is_empty()
    );
    assert!(store.import_batches(10).unwrap().is_empty());
}
