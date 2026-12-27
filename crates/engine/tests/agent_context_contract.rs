use engine::AgentContextItem;
use engine_secrets::{redact_text, scan_text};
use serde_json::json;

#[test]
fn phase5_context_contract_preserves_live_and_redacted_views() {
    let item = AgentContextItem {
        context_id: "attachment-1".to_owned(),
        source: "attachments".to_owned(),
        label: "Notes".to_owned(),
        descriptor: json!({"path":"src/a.ts"}),
        provider_text: "raw provider text".to_owned(),
        provider_digest: "provider-digest".to_owned(),
        retained_text: "redacted retained text".to_owned(),
        retained_digest: "retained-digest".to_owned(),
        truncated: false,
        omitted: false,
    };
    let wire = serde_json::to_value(&item).unwrap();
    assert_eq!(wire["contextId"], "attachment-1");
    assert_eq!(wire["providerText"], "raw provider text");
    assert_eq!(wire["retainedText"], "redacted retained text");
    assert!(wire.get("provider_text").is_none());

    let secret = "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789";
    let findings = scan_text(Some("src/a.ts"), secret).unwrap();
    assert!(!findings.is_empty());
    assert!(!serde_json::to_string(&findings).unwrap().contains(secret));
    let redacted = redact_text(secret).unwrap();
    assert!(redacted.text.contains("[redacted]"));
    assert!(!redacted.text.contains(secret));
}
