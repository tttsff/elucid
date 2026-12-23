use engine::{
    AgentMode, AgentSendRequest, AgentSessionCreateRequest, AiProviderInput, Engine,
    MemoryCategory, MemoryClear, MemoryEntryRecord, MemoryInput, MemoryOrigin, MemoryPatch,
    MemoryProposalAction, MemoryProposalRecord, MemoryReviewAction, MemoryReviewDecision,
    MemoryScope, MemoryService, MemoryTarget,
};
use engine_ai::ProviderKind;
use engine_store::{
    AgentSessionRecord, MemoryImportBatchItemRecord, MemoryImportBatchRecord,
    MemoryImportBatchStatus, Store,
};
use rusqlite::{Connection, params};
use serde_json::json;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::timeout;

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
            timeout_ms: 5_000,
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
                },
                sender,
            )
            .await
    });
    let seen = stub.seen.take().unwrap();
    timeout(Duration::from_secs(20), seen)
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
