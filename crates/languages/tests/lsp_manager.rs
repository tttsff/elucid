use engine_languages::lsp::{
    LanguageServerState, LspLimits, LspManager, LspServerSetting, LspSourceFile, LspTimeouts,
};
use engine_ucm::{UcmConfidence, UcmGraph, UcmNode, UcmNodeId, UcmNodeKind, UcmOrigin};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tempfile::tempdir;

const ORDERS: &str = include_str!("../../../fixtures/lsp-provider/web/src/orders.ts");
const SHIPPING: &str = include_str!("../../../fixtures/lsp-provider/web/src/shipping.ts");

fn test_server() -> PathBuf {
    let executable = std::env::current_exe().unwrap();
    let name = format!("engine-lsp-test-server{}", std::env::consts::EXE_SUFFIX);
    executable
        .ancestors()
        .skip(1)
        .map(|directory| directory.join(&name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| {
            panic!("build the test server first: cargo build -p engine-lsp-test-server")
        })
}

fn write_fixture(root: &Path) {
    fs::create_dir_all(root.join("web/src")).unwrap();
    fs::write(root.join("web/src/orders.ts"), ORDERS).unwrap();
    fs::write(root.join("web/src/shipping.ts"), SHIPPING).unwrap();
}

fn source_files() -> [LspSourceFile<'static>; 2] {
    [
        LspSourceFile {
            relative_path: "web/src/orders.ts",
            language: "typescript",
            text: ORDERS,
            file_hash: "orders-hash",
        },
        LspSourceFile {
            relative_path: "web/src/shipping.ts",
            language: "typescript",
            text: SHIPPING,
            file_hash: "shipping-hash",
        },
    ]
}

fn setting(server: &Path, mode: &str, log: &Path) -> LspServerSetting {
    LspServerSetting {
        server_id: "typescript".into(),
        enabled: true,
        command: Some(format!(
            "'{}' --mode {mode} --log-methods '{}'",
            server.display(),
            log.display()
        )),
    }
}

fn manager(root: &Path, settings: Vec<LspServerSetting>, timeouts: LspTimeouts) -> LspManager {
    LspManager::new(root, settings, timeouts, LspLimits::default())
}

fn status(manager: &LspManager, id: &str) -> engine_languages::lsp::LanguageServerStatus {
    manager
        .statuses()
        .into_iter()
        .find(|status| status.id == id)
        .unwrap()
}

fn grammar_node(
    id: &str,
    name: &str,
    kind: UcmNodeKind,
    file: &str,
    start_line: u32,
    end_line: u32,
) -> UcmNode {
    let mut attributes = BTreeMap::new();
    attributes.insert("provider.id".into(), json!("tree-sitter"));
    attributes.insert("provider.version".into(), json!("0.1.0"));
    attributes.insert(
        "signature".into(),
        json!(format!("grammar signature for {name}")),
    );
    UcmNode {
        id: UcmNodeId(id.into()),
        kind,
        name: name.into(),
        qualified_name: Some(name.into()),
        file: file.into(),
        start_line,
        start_column: 1,
        end_line,
        end_column: 2,
        language: "typescript".into(),
        origin: UcmOrigin::Grammar,
        confidence: UcmConfidence::Syntactic,
        attributes,
    }
}

fn grammar_graph(with_order: bool) -> UcmGraph {
    let mut graph = UcmGraph::default();
    if with_order {
        graph.insert_node(grammar_node(
            "grammar:order",
            "Order",
            UcmNodeKind::Type,
            "web/src/orders.ts",
            1,
            3,
        ));
    }
    graph.insert_node(grammar_node(
        "grammar:sendOrder",
        "sendOrder",
        UcmNodeKind::Function,
        "web/src/orders.ts",
        5,
        7,
    ));
    graph.insert_node(grammar_node(
        "grammar:shipOrder",
        "shipOrder",
        UcmNodeKind::Function,
        "web/src/shipping.ts",
        3,
        5,
    ));
    graph
}

fn node<'a>(nodes: &'a [UcmNode], name: &str) -> &'a UcmNode {
    nodes
        .iter()
        .find(|node| node.name == name)
        .unwrap_or_else(|| panic!("missing node {name}"))
}

#[test]
fn fresh_manager_reports_disabled_missing_and_idle() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    write_fixture(&root);
    let log = dir.path().join("methods.log");
    let server = test_server();
    let settings = vec![
        setting(&server, "full", &log),
        LspServerSetting {
            server_id: "python".into(),
            enabled: false,
            command: None,
        },
        LspServerSetting {
            server_id: "rust".into(),
            enabled: true,
            command: Some("definitely-missing-rust-analyzer".into()),
        },
    ];
    let manager = manager(&root, settings, LspTimeouts::default());
    assert_eq!(
        status(&manager, "typescript").state,
        LanguageServerState::Idle
    );
    assert_eq!(
        status(&manager, "python").state,
        LanguageServerState::Disabled
    );
    assert_eq!(status(&manager, "rust").state, LanguageServerState::Missing);
    assert!(!log.exists(), "a fresh manager must not start a server");
}

#[test]
fn wanted_languages_include_only_enabled_catalog_entries() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    write_fixture(&root);
    let log = dir.path().join("methods.log");
    let settings = vec![
        setting(&test_server(), "full", &log),
        LspServerSetting {
            server_id: "python".into(),
            enabled: false,
            command: None,
        },
    ];
    let manager = manager(&root, settings, LspTimeouts::default());
    let languages = manager.wanted_languages();
    assert!(languages.contains("typescript"));
    assert!(languages.contains("tsx"));
    assert!(languages.contains("javascript"));
    assert!(!languages.contains("python"));
}

#[test]
fn full_scan_produces_matched_nodes_provider_metadata_and_ready_status() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    write_fixture(&root);
    let log = dir.path().join("methods.log");
    let manager = manager(
        &root,
        vec![setting(&test_server(), "full", &log)],
        LspTimeouts::default(),
    );
    let graph = grammar_graph(true);
    let files = source_files();
    let contributions = manager.collect(&graph, &files, &|| false);
    assert_eq!(contributions.len(), 1);
    let contribution = &contributions[0];
    assert_eq!(contribution.provider.id, "lsp:typescript");
    assert_eq!(contribution.provider.version, "0.1.0");
    assert_eq!(contribution.provider.origin, UcmOrigin::Lsp);
    assert_eq!(
        contribution.provider.languages,
        ["typescript", "tsx", "javascript"]
    );
    assert!(contribution.provider.capabilities.structure);
    assert!(contribution.provider.capabilities.symbols);
    assert!(contribution.provider.capabilities.references);
    assert!(contribution.provider.capabilities.calls);
    assert!(contribution.provider.capabilities.types);
    assert!(contribution.provider.capabilities.docs);
    assert_eq!(contribution.output.nodes.len(), 3);
    assert!(contribution.output.edges.is_empty());

    let ready = status(&manager, "typescript");
    assert_eq!(ready.state, LanguageServerState::Ready);
    assert!(ready.capabilities.is_some());
    assert!(ready.reason.is_none());

    for (name, expected_id) in [
        ("Order", "grammar:order"),
        ("sendOrder", "grammar:sendOrder"),
        ("shipOrder", "grammar:shipOrder"),
    ] {
        let node = node(&contribution.output.nodes, name);
        assert_eq!(node.id.0, expected_id);
        assert_eq!(node.origin, UcmOrigin::Lsp);
        assert_eq!(node.confidence, UcmConfidence::Resolved);
        assert_eq!(node.attributes["provider.id"], "lsp:typescript");
        assert_eq!(node.attributes["provider.version"], "0.1.0");
        assert_eq!(
            node.attributes["signature"],
            format!("grammar signature for {name}")
        );
    }
    assert_eq!(
        node(&contribution.output.nodes, "sendOrder").attributes["file.hash"],
        "orders-hash"
    );

    let mut merged = graph.clone();
    for node in contribution.output.nodes.clone() {
        merged.insert_node(node);
    }
    let merged_order = merged
        .nodes
        .iter()
        .find(|node| node.id.0 == "grammar:order")
        .unwrap();
    assert_eq!(merged_order.origin, UcmOrigin::Lsp);
    assert!(
        merged_order.attributes["ucm.conflicts"]
            .as_array()
            .is_some_and(|conflicts| !conflicts.is_empty()),
        "{:?}",
        merged_order.attributes
    );

    let logged = fs::read_to_string(&log).unwrap();
    for method in [
        "initialize",
        "initialized",
        "textDocument/didOpen",
        "textDocument/documentSymbol",
        "workspace/symbol",
    ] {
        assert!(logged.contains(method), "{method} missing from {logged:?}");
    }
    manager.close();
}

#[test]
fn unmatched_lsp_symbols_get_an_lsp_only_id() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    write_fixture(&root);
    let log = dir.path().join("methods.log");
    let manager = manager(
        &root,
        vec![setting(&test_server(), "full", &log)],
        LspTimeouts::default(),
    );
    let files = source_files();
    let contributions = manager.collect(&grammar_graph(false), &files, &|| false);
    let order = node(&contributions[0].output.nodes, "Order");
    assert!(order.id.0.starts_with("lsp:typescript:"), "{}", order.id.0);
    assert_eq!(order.origin, UcmOrigin::Lsp);
    manager.close();
}

#[test]
fn no_matching_files_leaves_the_server_idle_and_unstarted() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    write_fixture(&root);
    let log = dir.path().join("methods.log");
    let manager = manager(
        &root,
        vec![setting(&test_server(), "full", &log)],
        LspTimeouts::default(),
    );
    let contributions = manager.collect(&grammar_graph(true), &[], &|| false);
    assert!(contributions.is_empty());
    assert_eq!(
        status(&manager, "typescript").state,
        LanguageServerState::Idle
    );
    assert!(!log.exists(), "an idle server must not be launched");
}

#[test]
fn crash_marks_the_provider_failed_and_does_not_retry_on_the_next_collect() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    write_fixture(&root);
    let log = dir.path().join("methods.log");
    let manager = manager(
        &root,
        vec![setting(&test_server(), "crash", &log)],
        LspTimeouts::default(),
    );
    let graph = grammar_graph(true);
    let files = source_files();
    let contributions = manager.collect(&graph, &files, &|| false);
    assert!(contributions.is_empty());
    let failed = status(&manager, "typescript");
    assert_eq!(failed.state, LanguageServerState::Failed);
    assert!(failed.reason.is_some());

    let second = manager.collect(&graph, &files, &|| false);
    assert!(second.is_empty());
    let logged = fs::read_to_string(&log).unwrap();
    assert_eq!(
        logged.lines().filter(|line| *line == "initialize").count(),
        1
    );
    manager.close();
}

#[test]
fn hang_mode_fails_quickly_with_a_timeout_reason() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    write_fixture(&root);
    let log = dir.path().join("methods.log");
    let manager = manager(
        &root,
        vec![setting(&test_server(), "hang", &log)],
        LspTimeouts {
            request: Duration::from_millis(150),
            ..LspTimeouts::default()
        },
    );
    let contributions = manager.collect(&grammar_graph(true), &source_files(), &|| false);
    assert!(contributions.is_empty());
    let failed = status(&manager, "typescript");
    assert_eq!(failed.state, LanguageServerState::Failed);
    assert!(
        failed
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("timed out")),
        "{:?}",
        failed.reason
    );
    manager.close();
}

#[test]
fn close_stops_the_process_and_blocks_further_collects() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    write_fixture(&root);
    let log = dir.path().join("methods.log");
    let manager = manager(
        &root,
        vec![setting(&test_server(), "full", &log)],
        LspTimeouts::default(),
    );
    let graph = grammar_graph(true);
    let files = source_files();
    assert_eq!(manager.collect(&graph, &files, &|| false).len(), 1);
    manager.close();
    let logged = fs::read_to_string(&log).unwrap();
    assert!(logged.contains("shutdown"), "{logged:?}");
    assert!(logged.contains("exit"), "{logged:?}");
    assert!(manager.collect(&graph, &files, &|| false).is_empty());
    let logged = fs::read_to_string(&log).unwrap();
    assert_eq!(
        logged.lines().filter(|line| *line == "initialize").count(),
        1
    );
}

#[test]
fn disabled_and_missing_settings_add_no_facts() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    write_fixture(&root);
    let log = dir.path().join("methods.log");
    let settings = vec![
        LspServerSetting {
            server_id: "typescript".into(),
            enabled: false,
            command: None,
        },
        LspServerSetting {
            server_id: "rust".into(),
            enabled: true,
            command: Some("definitely-missing-rust-analyzer".into()),
        },
    ];
    let manager = manager(&root, settings, LspTimeouts::default());
    let contributions = manager.collect(&grammar_graph(true), &source_files(), &|| false);
    assert!(contributions.is_empty());
    assert_eq!(
        status(&manager, "typescript").state,
        LanguageServerState::Disabled
    );
    assert_eq!(status(&manager, "rust").state, LanguageServerState::Missing);
    assert!(!log.exists());
}

#[test]
fn enabled_missing_commands_stay_missing_even_with_matching_files() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(&root).unwrap();
    let settings = vec![LspServerSetting {
        server_id: "rust".into(),
        enabled: true,
        command: Some("definitely-missing-rust-analyzer".into()),
    }];
    let manager = manager(&root, settings, LspTimeouts::default());
    let files = [LspSourceFile {
        relative_path: "src/main.rs",
        language: "rust",
        text: "fn main() {}\n",
        file_hash: "rust-hash",
    }];
    let contributions = manager.collect(&engine_ucm::UcmGraph::default(), &files, &|| false);
    assert!(contributions.is_empty());
    let missing = status(&manager, "rust");
    assert_eq!(missing.state, LanguageServerState::Missing);
    assert!(missing.reason.is_some());
}

#[test]
fn document_changes_and_closes_are_synchronized_between_collects() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    write_fixture(&root);
    let log = dir.path().join("methods.log");
    let manager = manager(
        &root,
        vec![setting(&test_server(), "full", &log)],
        LspTimeouts::default(),
    );
    let graph = grammar_graph(true);
    let files = source_files();
    assert_eq!(
        manager.collect(&graph, &files, &|| false)[0]
            .output
            .nodes
            .len(),
        3
    );

    let changed = format!(
        "{ORDERS}\nexport function cancelOrder(id: string): Order {{\n  return {{ id: id.trim() }};\n}}\n"
    );
    let changed_files = [
        LspSourceFile {
            relative_path: "web/src/orders.ts",
            language: "typescript",
            text: &changed,
            file_hash: "orders-hash-2",
        },
        source_files()[1],
    ];
    let contributions = manager.collect(&graph, &changed_files, &|| false);
    assert!(
        node(&contributions[0].output.nodes, "cancelOrder")
            .id
            .0
            .starts_with("lsp:typescript:")
    );
    assert_eq!(contributions[0].output.nodes.len(), 4);
    let logged = fs::read_to_string(&log).unwrap();
    assert!(logged.contains("textDocument/didChange"), "{logged:?}");

    let only_shipping = [source_files()[1]];
    let contributions = manager.collect(&graph, &only_shipping, &|| false);
    assert_eq!(contributions[0].output.nodes.len(), 1);
    assert_eq!(contributions[0].output.nodes[0].name, "shipOrder");
    let logged = fs::read_to_string(&log).unwrap();
    assert!(logged.contains("textDocument/didClose"), "{logged:?}");
    manager.close();
}

#[test]
fn manager_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<LspManager>();
}
