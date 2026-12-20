use engine::{Engine, RetentionPolicy};
use std::fs;
use tempfile::tempdir;

#[tokio::test]
async fn retention_defaults_validate_and_diagnostics_exclude_credentials() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("lib.rs"), "pub fn answer() -> i32 { 42 }\n").unwrap();
    let data = dir.path().join("data");
    let engine = Engine::new(&data).unwrap();
    assert_eq!(
        engine.retention_policy().unwrap(),
        RetentionPolicy {
            days: 30,
            max_bytes: 2 * 1024 * 1024 * 1024,
        }
    );
    assert!(
        engine
            .set_retention_policy(RetentionPolicy {
                days: 0,
                max_bytes: 2 * 1024 * 1024 * 1024,
            })
            .is_err()
    );
    let updated = engine
        .set_retention_policy(RetentionPolicy {
            days: 7,
            max_bytes: 128 * 1024 * 1024,
        })
        .unwrap();
    assert_eq!(updated.days, 7);
    assert_eq!(engine.retention_policy().unwrap().days, 7);
    let usage = engine.evidence_usage().unwrap();
    assert_eq!((usage.actions, usage.steps, usage.payloads), (0, 0, 0));
    let diagnostics = engine.diagnostics().await.unwrap();
    assert_eq!(diagnostics["schemaVersion"], engine_store::SCHEMA_VERSION);
    assert_eq!(diagnostics["retention"]["days"], 7);
    assert!(!diagnostics.to_string().contains("sk-"));
    assert_eq!(diagnostics["providers"].as_array().unwrap().len(), 0);
    engine.delete_all_evidence(true).unwrap();
    assert_eq!(
        engine.evidence_usage().unwrap().evidence_bytes,
        0,
        "empty evidence should have no evidence bytes"
    );
}
