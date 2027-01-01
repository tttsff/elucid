use engine_elucid::computer_use::ElucidOperation;
use engine_elucid::journal::{ElucidActionJournal, ElucidJournalEntry};
use engine_elucid::privacy::ElucidPrivacyRedactor;
use engine_elucid::safety::ElucidSafetyGate;
use serde_json::json;

#[test]
fn safety_gate_blocks_credentials_and_requires_approval_for_actions() {
    let credential =
        ElucidSafetyGate::evaluate(ElucidOperation::Act, &json!({ "path": ".ssh/id_rsa" }));
    assert!(credential.hard_blocked);
    let unsafe_url = ElucidSafetyGate::evaluate(
        ElucidOperation::Act,
        &json!({ "url": "file:///etc/passwd" }),
    );
    assert!(unsafe_url.hard_blocked);
    let delete = ElucidSafetyGate::evaluate(ElucidOperation::Act, &json!({ "action": "delete" }));
    assert!(delete.approval_required);
    let look = ElucidSafetyGate::evaluate(ElucidOperation::Look, &json!({}));
    assert!(!look.approval_required);
}

#[test]
fn journal_rewinds_in_reverse_order() {
    let mut journal = ElucidActionJournal::new();
    journal.begin_task("demo".into());
    journal.record(ElucidJournalEntry::OpenedUrl {
        url: "https://example.test".into(),
    });
    journal.record(ElucidJournalEntry::TypedText { chars: 4 });
    journal.record(ElucidJournalEntry::ModifiedClipboard {
        previous: Some("old".into()),
    });
    journal.record(ElucidJournalEntry::SwitchedApp {
        app: "editor".into(),
    });
    assert!(journal.finish_task().is_some());
    let plan = journal.rewind_plan();
    assert_eq!(plan[0], "restore_clipboard:old");
    assert_eq!(plan[1], "cmd_z");
    assert!(plan.contains(&"restore_clipboard:old".to_owned()));
    assert!(plan.contains(&"activate_app:editor".to_owned()));
    assert!(plan.contains(&"close_tab:https://example.test".to_owned()));
    assert!(journal.undo_last().is_some());
}

#[test]
fn privacy_redactor_masks_secrets_and_preserves_structure() {
    let input =
        "sk-1234567890abcdef ghp_1234567890abcdefghij https://user:pass@example.com 123-45-6789";
    let redacted = ElucidPrivacyRedactor::redact_text(input);
    assert!(!redacted.contains("1234567890abcdef"));
    assert!(!redacted.contains("user:pass"));
    assert!(!redacted.contains("123-45-6789"));
    assert!(redacted.contains("[redacted]"));
    let value = ElucidPrivacyRedactor::redact_value(json!({"token":"sk-1234567890abcdef"}));
    assert_eq!(value["token"], "[redacted]");
}
