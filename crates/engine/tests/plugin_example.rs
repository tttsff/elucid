#![cfg(unix)]

use engine::SessionDaemon;
use engine_plugin::parse_manifest;
use serde_json::json;
use std::path::PathBuf;
use tempfile::tempdir;

#[test]
fn example_plugin_runs_through_the_daemon_catalog() {
    let dir = tempdir().unwrap();
    let daemon = SessionDaemon::start(dir.path()).unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/plugin-example");
    let manifest = parse_manifest(include_bytes!(
        "../../../fixtures/plugin-example/plugin.json"
    ))
    .unwrap();
    daemon
        .request_payload(
            "registerPlugin",
            json!({ "manifest": manifest, "root": root }),
        )
        .unwrap();
    daemon
        .request_payload(
            "trustPlugin",
            json!({ "id": "example.hello", "capabilities": ["commands"] }),
        )
        .unwrap();
    daemon
        .request_payload("enablePlugin", json!({ "id": "example.hello" }))
        .unwrap();
    let result = daemon
        .request_payload(
            "executePluginCommand",
            json!({ "id": "example.hello", "command": "hello" }),
        )
        .unwrap();
    assert!(result.ok, "example plugin failed: {:?}", result.error);
    assert_eq!(result.result["stdout"], "hello-from-plugin");
    daemon.stop().unwrap();
}
