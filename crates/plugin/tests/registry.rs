use engine_plugin::{PluginCapability, PluginManifest, PluginRegistry};
use std::collections::BTreeSet;

fn manifest() -> PluginManifest {
    serde_json::from_str(
        r#"{
            "schemaVersion": 1,
            "id": "example.plugin",
            "version": "1.0.0",
            "entry": "src/main.js",
            "capabilities": ["commands", "customViews"],
            "commands": [{"id": "hello", "title": "Hello"}],
            "views": [{"id": "hello-view", "title": "Hello", "component": "src/view.js"}]
        }"#,
    )
    .unwrap()
}

#[test]
fn manifest_rejects_unsafe_entries_and_unknown_capabilities() {
    let mut unsafe_entry = manifest();
    unsafe_entry.entry = "../outside.js".into();
    assert!(unsafe_entry.validate().is_err());

    let mut unknown = manifest();
    unknown.capabilities.insert("shell".into());
    assert!(unknown.validate().is_err());
}

#[test]
fn registry_requires_trust_and_explicit_capability_grants() {
    let mut registry = PluginRegistry::new();
    registry.register(manifest()).unwrap();
    assert!(!registry.can("example.plugin", PluginCapability::Commands));
    assert!(registry.enable("example.plugin").is_err());

    registry
        .trust(
            "example.plugin",
            BTreeSet::from([PluginCapability::Commands]),
        )
        .unwrap();
    assert!(registry.enable("example.plugin").is_ok());
    assert!(registry.can("example.plugin", PluginCapability::Commands));
    assert!(!registry.can("example.plugin", PluginCapability::CustomViews));
}

#[test]
fn registry_refuses_grants_outside_the_manifest() {
    let mut registry = PluginRegistry::new();
    registry.register(manifest()).unwrap();
    assert!(
        registry
            .trust(
                "example.plugin",
                BTreeSet::from([PluginCapability::TerminalHooks])
            )
            .is_err()
    );
}
