use engine_languages::lsp::{
    LanguageServerState, LspLimits, LspManager, LspServerSetting, LspSourceFile, LspTimeouts,
};
use engine_ucm::{
    UcmConfidence, UcmEdge, UcmEdgeKind, UcmGraph, UcmNode, UcmNodeId, UcmNodeKind, UcmOrigin,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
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

fn grammar_edge(
    from: &str,
    to: &str,
    kind: UcmEdgeKind,
    file_hash: &str,
    line: u32,
    column: u32,
) -> UcmEdge {
    let mut attributes = BTreeMap::new();
    attributes.insert("provider.id".into(), json!("tree-sitter"));
    attributes.insert("provider.version".into(), json!("0.1.0"));
    attributes.insert("file.hash".into(), json!(file_hash));
    attributes.insert("source.line".into(), json!(line));
    attributes.insert("source.column".into(), json!(column));
    attributes.insert(
        "source.sites".into(),
        json!([{"line": line, "column": column}]),
    );
    UcmEdge {
        from: UcmNodeId(from.into()),
        to: UcmNodeId(to.into()),
        kind,
        origin: UcmOrigin::Grammar,
        confidence: UcmConfidence::Heuristic,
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
    graph.insert_edge(grammar_edge(
        "grammar:shipOrder",
        "grammar:sendOrder",
        UcmEdgeKind::Calls,
        "shipping-hash",
        4,
        10,
    ));
    graph.insert_edge(grammar_edge(
        "grammar:sendOrder",
        "grammar:order",
        UcmEdgeKind::References,
        "orders-hash",
        5,
        40,
    ));
    graph.insert_edge(grammar_edge(
        "grammar:shipOrder",
        "grammar:order",
        UcmEdgeKind::References,
        "shipping-hash",
        3,
        40,
    ));
    graph
}

fn node<'a>(nodes: &'a [UcmNode], name: &str) -> &'a UcmNode {
    nodes
        .iter()
        .find(|node| node.name == name)
        .unwrap_or_else(|| panic!("missing node {name}"))
}

fn edge<'a>(edges: &'a [UcmEdge], from: &str, to: &str, kind: UcmEdgeKind) -> &'a UcmEdge {
    edges
        .iter()
        .find(|edge| edge.from.0 == from && edge.to.0 == to && edge.kind == kind)
        .unwrap_or_else(|| panic!("missing {kind:?} edge {from} -> {to}"))
}

fn has_site(attributes: &BTreeMap<String, Value>, line: u32, column: u32) -> bool {
    attributes
        .get("source.sites")
        .and_then(Value::as_array)
        .is_some_and(|sites| {
            sites
                .iter()
                .any(|site| site["line"] == line && site["column"] == column)
        })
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
    assert!(languages.contains("typescriptreact"));
    assert!(languages.contains("javascriptreact"));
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
        [
            "typescript",
            "typescriptreact",
            "javascript",
            "javascriptreact"
        ]
    );
    assert!(contribution.provider.capabilities.structure);
    assert!(contribution.provider.capabilities.symbols);
    assert!(contribution.provider.capabilities.references);
    assert!(contribution.provider.capabilities.calls);
    assert!(contribution.provider.capabilities.types);
    assert!(contribution.provider.capabilities.docs);
    assert_eq!(contribution.output.nodes.len(), 3);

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
fn timeout_failures_are_retried_on_the_next_collect() {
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
    let graph = grammar_graph(true);
    let files = source_files();
    let first = manager.collect(&graph, &files, &|| false);
    assert!(first.is_empty());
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

    let second = manager.collect(&graph, &files, &|| false);
    assert!(second.is_empty());
    let logged = fs::read_to_string(&log).unwrap();
    assert_eq!(
        logged.lines().filter(|line| *line == "initialize").count(),
        2,
        "a transient timeout failure must be retried on the next collection"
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

#[test]
fn full_scan_emits_resolved_relationships_hover_and_only_read_only_requests() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    write_fixture(&root);
    let log = dir.path().join("methods.log");
    let manager = manager(
        &root,
        vec![setting(&test_server(), "full", &log)],
        LspTimeouts::default(),
    );
    let contribution = &manager.collect(&grammar_graph(true), &source_files(), &|| false)[0];
    let edges = &contribution.output.edges;

    let call = edge(
        edges,
        "grammar:shipOrder",
        "grammar:sendOrder",
        UcmEdgeKind::Calls,
    );
    assert_eq!(call.origin, UcmOrigin::Lsp);
    assert_eq!(call.confidence, UcmConfidence::Resolved);
    assert_eq!(call.attributes["provider.id"], "lsp:typescript");
    assert_eq!(call.attributes["provider.version"], "0.1.0");
    assert_eq!(call.attributes["file.hash"], "shipping-hash");
    assert!(has_site(&call.attributes, 4, 10), "{:?}", call.attributes);
    let call_reference = edge(
        edges,
        "grammar:shipOrder",
        "grammar:sendOrder",
        UcmEdgeKind::References,
    );
    assert_eq!(call_reference.origin, UcmOrigin::Lsp);
    assert_eq!(call_reference.confidence, UcmConfidence::Resolved);
    assert!(
        has_site(&call_reference.attributes, 4, 10),
        "{:?}",
        call_reference.attributes
    );

    for (from, line, column, file_hash) in [
        ("grammar:sendOrder", 5, 40, "orders-hash"),
        ("grammar:shipOrder", 3, 40, "shipping-hash"),
    ] {
        let reference = edge(edges, from, "grammar:order", UcmEdgeKind::References);
        assert_eq!(reference.origin, UcmOrigin::Lsp);
        assert_eq!(reference.confidence, UcmConfidence::Resolved);
        assert_eq!(reference.attributes["file.hash"], file_hash);
        assert!(
            has_site(&reference.attributes, line, column),
            "{:?}",
            reference.attributes
        );
    }

    let send_order = node(&contribution.output.nodes, "sendOrder");
    assert!(
        send_order.attributes["doc"]
            .as_str()
            .is_some_and(|doc| doc.contains("Hover for sendOrder")),
        "{:?}",
        send_order.attributes
    );

    let logged = fs::read_to_string(&log).unwrap();
    for method in [
        "textDocument/definition",
        "textDocument/references",
        "textDocument/typeDefinition",
        "textDocument/hover",
        "textDocument/prepareCallHierarchy",
        "callHierarchy/outgoingCalls",
        "callHierarchy/incomingCalls",
    ] {
        assert!(logged.contains(method), "{method} missing from {logged:?}");
    }
    for forbidden in [
        "textDocument/rename",
        "textDocument/formatting",
        "workspace/executeCommand",
        "workspace/applyEdit",
    ] {
        assert!(
            !logged.contains(forbidden),
            "unexpected method {forbidden}: {logged:?}"
        );
    }
    manager.close();
}

#[test]
fn outside_definitions_produce_no_lsp_symbols_or_edges() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    write_fixture(&root);
    let log = dir.path().join("methods.log");
    let manager = manager(
        &root,
        vec![setting(&test_server(), "outside-definition", &log)],
        LspTimeouts::default(),
    );
    let contributions = manager.collect(&grammar_graph(true), &source_files(), &|| false);
    assert_eq!(contributions.len(), 1);
    assert!(contributions[0].output.nodes.is_empty());
    assert!(contributions[0].output.edges.is_empty());
    let ready = status(&manager, "typescript");
    assert_eq!(ready.state, LanguageServerState::Ready);
    let logged = fs::read_to_string(&log).unwrap();
    assert!(logged.contains("textDocument/definition"), "{logged:?}");
    assert!(
        !logged.contains("textDocument/documentSymbol"),
        "{logged:?}"
    );
    manager.close();
}

#[test]
fn no_references_capability_suppresses_references_requests_from_the_manager() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    write_fixture(&root);
    let log = dir.path().join("methods.log");
    let manager = manager(
        &root,
        vec![setting(&test_server(), "no-references", &log)],
        LspTimeouts::default(),
    );
    let contributions = manager.collect(&grammar_graph(true), &source_files(), &|| false);
    assert_eq!(contributions[0].output.nodes.len(), 3);
    assert!(
        contributions[0]
            .output
            .edges
            .iter()
            .all(|edge| !(edge.from.0 == "grammar:shipOrder"
                && edge.to.0 == "grammar:sendOrder"
                && edge.kind == UcmEdgeKind::References))
    );
    let logged = fs::read_to_string(&log).unwrap();
    assert!(
        !logged.contains("textDocument/references"),
        "references should not be requested without the capability: {logged:?}"
    );
    assert!(logged.contains("textDocument/definition"), "{logged:?}");
    manager.close();
}

#[test]
fn grammar_reference_definitions_produce_resolved_edges_without_symbol_capabilities() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    write_fixture(&root);
    let log = dir.path().join("methods.log");
    let manager = manager(
        &root,
        vec![setting(&test_server(), "definitions-only", &log)],
        LspTimeouts::default(),
    );
    let contributions = manager.collect(&grammar_graph(true), &source_files(), &|| false);
    assert_eq!(contributions.len(), 1);
    assert!(contributions[0].output.nodes.is_empty());
    let provider_capabilities = contributions[0].provider.capabilities;
    assert_eq!(contributions[0].provider.origin, UcmOrigin::Lsp);
    assert!(
        provider_capabilities.references && provider_capabilities.calls,
        "definition-only servers supply resolved call/reference edges: {provider_capabilities:?}"
    );
    assert!(!provider_capabilities.symbols && !provider_capabilities.structure);
    let edges = &contributions[0].output.edges;
    let call = edge(
        edges,
        "grammar:shipOrder",
        "grammar:sendOrder",
        UcmEdgeKind::Calls,
    );
    assert_eq!(call.origin, UcmOrigin::Lsp);
    assert_eq!(call.confidence, UcmConfidence::Resolved);
    assert!(has_site(&call.attributes, 4, 10), "{:?}", call.attributes);
    let type_reference = edge(
        edges,
        "grammar:sendOrder",
        "grammar:order",
        UcmEdgeKind::References,
    );
    assert!(has_site(&type_reference.attributes, 5, 40));
    let logged = fs::read_to_string(&log).unwrap();
    assert!(logged.contains("textDocument/definition"), "{logged:?}");
    assert!(
        !logged.contains("textDocument/documentSymbol"),
        "{logged:?}"
    );
    assert!(!logged.contains("textDocument/references"), "{logged:?}");
    manager.close();
}

#[test]
fn type_definitions_produce_resolved_type_edges_at_grammar_reference_sites() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    write_fixture(&root);
    let log = dir.path().join("methods.log");
    let manager = manager(
        &root,
        vec![setting(&test_server(), "type-definitions-only", &log)],
        LspTimeouts::default(),
    );
    let contribution = &manager.collect(&grammar_graph(true), &source_files(), &|| false)[0];
    assert_eq!(contribution.output.nodes.len(), 3);
    for (from, line) in [("grammar:sendOrder", 5), ("grammar:shipOrder", 3)] {
        let type_edge = edge(
            &contribution.output.edges,
            from,
            "grammar:order",
            UcmEdgeKind::References,
        );
        assert_eq!(type_edge.origin, UcmOrigin::Lsp);
        assert_eq!(type_edge.confidence, UcmConfidence::Resolved);
        assert!(
            has_site(&type_edge.attributes, line, 40),
            "{:?}",
            type_edge.attributes
        );
    }
    assert!(
        contribution
            .output
            .edges
            .iter()
            .all(|edge| edge.kind != UcmEdgeKind::Calls),
        "type-definition mode must not fabricate calls"
    );
    let logged = fs::read_to_string(&log).unwrap();
    assert!(logged.contains("textDocument/typeDefinition"), "{logged:?}");
    for absent in [
        "textDocument/definition",
        "textDocument/references",
        "textDocument/hover",
        "textDocument/prepareCallHierarchy",
    ] {
        assert!(!logged.contains(absent), "{absent} in {logged:?}");
    }
    manager.close();
}

#[test]
fn no_read_server_fails_within_the_bounded_write_deadline() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(root.join("web/src")).unwrap();
    let log = dir.path().join("methods.log");
    let manager = LspManager::new(
        &root,
        vec![setting(&test_server(), "no-read", &log)],
        LspTimeouts {
            request: Duration::from_millis(150),
            initialize: Duration::from_secs(2),
            shutdown: Duration::from_millis(250),
        },
        LspLimits::default(),
    );
    let large = "export const generated = 1;\n".repeat(80_000);
    let files = [LspSourceFile {
        relative_path: "web/src/large.ts",
        language: "typescript",
        text: &large,
        file_hash: "large-hash",
    }];
    let started = Instant::now();
    let contributions = manager.collect(&UcmGraph::default(), &files, &|| false);
    assert!(contributions.is_empty());
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "a stalled stdin reader blocked collection for {:?}",
        started.elapsed()
    );
    let failed = status(&manager, "typescript");
    assert_eq!(failed.state, LanguageServerState::Failed);
    assert!(failed.reason.is_some());
    manager.close();
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn missing_command_is_rechecked_on_a_later_collection() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    write_fixture(&root);
    let script = dir.path().join("delayed-language-server");
    let manager = LspManager::new(
        &root,
        vec![LspServerSetting {
            server_id: "typescript".into(),
            enabled: true,
            command: Some(script.to_string_lossy().into_owned()),
        }],
        LspTimeouts::default(),
        LspLimits::default(),
    );
    let first = manager.collect(&grammar_graph(true), &source_files(), &|| false);
    assert!(first.is_empty());
    assert_eq!(
        status(&manager, "typescript").state,
        LanguageServerState::Missing
    );

    fs::write(
        &script,
        format!(
            "#!/bin/sh\nexec '{}' --mode full\n",
            test_server().display()
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = fs::metadata(&script).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&script, permissions).unwrap();
    }
    let second = manager.collect(&grammar_graph(true), &source_files(), &|| false);
    assert_eq!(second.len(), 1);
    assert_eq!(
        status(&manager, "typescript").state,
        LanguageServerState::Ready
    );
    manager.close();
}

#[cfg(unix)]
#[test]
fn close_terminates_helper_processes_and_returns_bounded() {
    use nix::sys::signal::{Signal, kill};
    use nix::unistd::Pid;

    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    write_fixture(&root);
    let helper_pid_file = dir.path().join("helper.pid");
    let manager = LspManager::new(
        &root,
        vec![LspServerSetting {
            server_id: "typescript".into(),
            enabled: true,
            command: Some(format!(
                "'{}' --mode helper --helper-pid-file '{}'",
                test_server().display(),
                helper_pid_file.display()
            )),
        }],
        LspTimeouts::default(),
        LspLimits::default(),
    );
    let contributions = manager.collect(&grammar_graph(true), &source_files(), &|| false);
    assert_eq!(contributions.len(), 1);
    let helper_pid: i32 = fs::read_to_string(&helper_pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let started = Instant::now();
    manager.close();
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "close blocked for {:?}",
        started.elapsed()
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match kill(Pid::from_raw(helper_pid), None::<Signal>) {
            Err(nix::errno::Errno::ESRCH) => break,
            _ if Instant::now() >= deadline => {
                panic!("helper process {helper_pid} survived manager close")
            }
            _ => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}
