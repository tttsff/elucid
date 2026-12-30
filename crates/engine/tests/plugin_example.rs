// These tests drive the session daemon over its local Unix socket; like the daemon
// suite they are scoped to Linux until the macOS runner socket flake is understood.
#![cfg(target_os = "linux")]

use engine::SessionDaemon;
use engine_plugin::parse_manifest;
use serde_json::json;
use std::path::PathBuf;
use tempfile::tempdir;

/// Serialize daemon tests: each starts its own listener, threads and child
/// processes, and parallel runs on loaded CI runners can starve the 2 s socket
/// timeouts or fork while another daemon is stopping.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[test]
fn example_plugin_runs_through_the_daemon_catalog() {
    let _serial = serial();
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

#[test]
fn plugin_registry_state_survives_a_daemon_restart() {
    let _serial = serial();
    let dir = tempdir().unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/plugin-example");
    let manifest = parse_manifest(include_bytes!(
        "../../../fixtures/plugin-example/plugin.json"
    ))
    .unwrap();
    {
        let daemon = SessionDaemon::start(dir.path()).unwrap();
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
        daemon.stop().unwrap();
    }
    let daemon = SessionDaemon::start(dir.path()).unwrap();
    let listed = daemon.request_payload("listPlugins", json!({})).unwrap();
    assert!(listed.ok, "listPlugins failed: {:?}", listed.error);
    let plugins = listed.result.as_array().unwrap();
    assert_eq!(plugins.len(), 1);
    assert_eq!(plugins[0]["manifest"]["id"], "example.hello");
    assert_eq!(plugins[0]["state"], "enabled");
    let result = daemon
        .request_payload(
            "executePluginCommand",
            json!({ "id": "example.hello", "command": "hello" }),
        )
        .unwrap();
    assert!(result.ok, "restored plugin failed: {:?}", result.error);
    assert_eq!(result.result["stdout"], "hello-from-plugin");
    daemon.stop().unwrap();
}

#[test]
fn remote_host_pins_survive_a_daemon_restart() {
    let _serial = serial();
    let dir = tempdir().unwrap();
    {
        let daemon = SessionDaemon::start(dir.path()).unwrap();
        let pinned = daemon
            .request_payload(
                "pinRemoteHost",
                json!({ "host": "build.example.test", "algorithm": "ssh-ed25519", "key": "AAAA" }),
            )
            .unwrap();
        assert!(pinned.ok, "pin failed: {:?}", pinned.error);
        daemon.stop().unwrap();
    }
    let daemon = SessionDaemon::start(dir.path()).unwrap();
    let status = daemon
        .request_payload("remoteStatus", json!({ "host": "build.example.test" }))
        .unwrap();
    assert!(status.ok);
    assert_eq!(status.result["paired"], true);
    let hosts = daemon
        .request_payload("listRemoteHosts", json!({}))
        .unwrap();
    assert!(hosts.ok);
    assert_eq!(hosts.result[0]["host"], "build.example.test");
    assert_eq!(hosts.result[0]["paired"], true);
    let revoked = daemon
        .request_payload("revokeRemoteHost", json!({ "host": "build.example.test" }))
        .unwrap();
    assert!(revoked.ok);
    let after = daemon
        .request_payload("remoteStatus", json!({ "host": "build.example.test" }))
        .unwrap();
    assert_eq!(after.result["paired"], false);
    daemon.stop().unwrap();
}
