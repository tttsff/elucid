use engine_languages::lsp::{LspLimits, LspManager, LspServerSetting, LspSourceFile, LspTimeouts};
use engine_languages::{
    ProviderCapabilities, ProviderInfo, ProviderOutput, ProviderRegistry, SourceFile,
};
use engine_ucm::{UcmConfidence, UcmGraph, UcmNode, UcmNodeKind, UcmOrigin};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tempfile::tempdir;

const ORDERS: &str = include_str!("../../../fixtures/lsp-provider/web/src/orders.ts");
const SHIPPING: &str = include_str!("../../../fixtures/lsp-provider/web/src/shipping.ts");
const NOTES: &str = "plain text notes\n";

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

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/lsp-provider")
        .canonicalize()
        .unwrap()
}

fn command(mode: &str, log: &Path) -> String {
    format!(
        "'{}' --mode {mode} --log-methods '{}'",
        test_server().display(),
        log.display()
    )
}

fn source<'a>(path: &'a str, language: &'a str, text: &'a str, hash: &'a str) -> SourceFile<'a> {
    SourceFile {
        relative_path: path,
        language,
        text,
        file_hash: hash,
    }
}

fn stamp_attributes(attributes: &mut BTreeMap<String, Value>, provider: &ProviderInfo, hash: &str) {
    attributes.insert("provider.id".into(), json!(provider.id));
    attributes.insert("provider.version".into(), json!(provider.version));
    attributes.insert("file.hash".into(), json!(hash));
}

fn stamp_output(output: &mut ProviderOutput, provider: &ProviderInfo, hash: &str) {
    for node in &mut output.nodes {
        stamp_attributes(&mut node.attributes, provider, hash);
    }
    for edge in &mut output.edges {
        stamp_attributes(&mut edge.attributes, provider, hash);
    }
}

fn build_ucm(registry: &ProviderRegistry) -> UcmGraph {
    let mut graph = UcmGraph::default();
    let sources = [
        source("web/src/orders.ts", "typescript", ORDERS, "orders-hash"),
        source(
            "web/src/shipping.ts",
            "typescript",
            SHIPPING,
            "shipping-hash",
        ),
        source("notes/plain.notes", "text", NOTES, "notes-hash"),
    ];
    for source in sources {
        let run = registry.extract_all(&source);
        assert!(
            run.failures.is_empty(),
            "provider failures: {:?}",
            run.failures
        );
        for (provider, mut output) in run.outputs {
            stamp_output(&mut output, &provider, source.file_hash);
            for node in output.nodes {
                graph.insert_node(node);
            }
            for edge in output.edges {
                graph.insert_edge(edge);
            }
        }
    }
    graph
}

fn node<'a>(nodes: &'a [UcmNode], name: &str, kind: UcmNodeKind) -> &'a UcmNode {
    nodes
        .iter()
        .find(|node| node.name == name && node.kind == kind)
        .unwrap_or_else(|| panic!("missing {kind:?} {name}"))
}

fn has_conflict(node: &UcmNode, origin: &str) -> bool {
    node.attributes
        .get("ucm.conflicts")
        .and_then(Value::as_array)
        .is_some_and(|conflicts| {
            conflicts
                .iter()
                .any(|conflict| conflict.get("origin").and_then(Value::as_str) == Some(origin))
        })
}

#[test]
fn providers_preserve_provenance_merge_disagreements_and_fall_back() {
    let registry = ProviderRegistry::new().unwrap();
    let infos = registry.providers();
    let grammar = infos
        .iter()
        .find(|info| info.id == "tree-sitter")
        .expect("grammar provider");
    assert_eq!(grammar.origin, UcmOrigin::Grammar);
    assert_eq!(
        grammar.capabilities,
        ProviderCapabilities {
            structure: true,
            symbols: true,
            references: true,
            calls: true,
            types: true,
            docs: true,
        }
    );
    let text = infos
        .iter()
        .find(|info| info.id == "text")
        .expect("text provider");
    assert_eq!(text.origin, UcmOrigin::Text);
    assert_eq!(text.capabilities, ProviderCapabilities::default());

    let graph = build_ucm(&registry);
    let grammar_send = node(&graph.nodes, "sendOrder", UcmNodeKind::Function);
    assert_eq!(grammar_send.origin, UcmOrigin::Grammar);
    assert_eq!(grammar_send.confidence, UcmConfidence::Syntactic);
    assert_eq!(grammar_send.attributes["provider.id"], "tree-sitter");
    assert_eq!(grammar_send.attributes["file.hash"], "orders-hash");
    let notes_file = graph
        .nodes
        .iter()
        .find(|node| node.file == "notes/plain.notes" && node.kind == UcmNodeKind::File)
        .expect("text provider file fact");
    assert_eq!(notes_file.origin, UcmOrigin::Text);
    assert_eq!(notes_file.attributes["provider.id"], "text");
    let orders_file = graph
        .nodes
        .iter()
        .find(|node| node.file == "web/src/orders.ts" && node.kind == UcmNodeKind::File)
        .expect("text fallback file fact");
    assert_eq!(orders_file.origin, UcmOrigin::Text);
    assert_eq!(orders_file.attributes["provider.id"], "text");

    let temp = tempdir().unwrap();
    let log = temp.path().join("methods.log");
    let manager = LspManager::new(
        &fixture_root(),
        vec![LspServerSetting {
            server_id: "typescript".into(),
            enabled: true,
            command: Some(command("full", &log)),
        }],
        LspTimeouts::default(),
        LspLimits::default(),
    );
    let files = [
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
    ];
    let contributions = manager.collect(&graph, &files, &|| false);
    assert_eq!(contributions.len(), 1);
    let contribution = &contributions[0];
    assert_eq!(contribution.provider.id, "lsp:typescript");
    assert_eq!(contribution.provider.version, "0.1.0");
    assert_eq!(contribution.provider.origin, UcmOrigin::Lsp);
    assert!(contribution.provider.capabilities.references);
    assert!(contribution.provider.capabilities.calls);
    assert!(contribution.provider.capabilities.types);
    assert!(contribution.provider.capabilities.docs);
    let lsp_send = node(
        &contribution.output.nodes,
        "sendOrder",
        UcmNodeKind::Function,
    );
    assert_eq!(lsp_send.origin, UcmOrigin::Lsp);
    assert_eq!(lsp_send.confidence, UcmConfidence::Resolved);
    assert_eq!(lsp_send.attributes["provider.id"], "lsp:typescript");
    assert_eq!(lsp_send.attributes["file.hash"], "orders-hash");
    assert!(
        contribution
            .output
            .edges
            .iter()
            .all(|edge| edge.origin == UcmOrigin::Lsp
                && edge.confidence == UcmConfidence::Resolved),
        "LSP edges must carry resolved LSP provenance"
    );
    assert!(
        !contribution.output.edges.is_empty(),
        "the LSP contribution should carry resolved relationships"
    );

    let mut merged = graph.clone();
    for node in contribution.output.nodes.clone() {
        merged.insert_node(node);
    }
    for edge in contribution.output.edges.clone() {
        merged.insert_edge(edge);
    }
    let merged_send = node(&merged.nodes, "sendOrder", UcmNodeKind::Function);
    assert_eq!(merged_send.origin, UcmOrigin::Lsp);
    assert!(
        has_conflict(merged_send, "grammar"),
        "grammar fact must remain in conflicts: {:?}",
        merged_send.attributes
    );
    let merged_notes = merged
        .nodes
        .iter()
        .find(|node| node.file == "notes/plain.notes" && node.kind == UcmNodeKind::File)
        .unwrap();
    assert_eq!(merged_notes.origin, UcmOrigin::Text);

    let missing = LspManager::new(
        &fixture_root(),
        vec![LspServerSetting {
            server_id: "typescript".into(),
            enabled: true,
            command: Some("definitely-missing-provider-contract-server".into()),
        }],
        LspTimeouts::default(),
        LspLimits::default(),
    );
    let missing_contributions = missing.collect(&graph, &files, &|| false);
    assert!(missing_contributions.is_empty());
    let status = missing
        .statuses()
        .into_iter()
        .find(|status| status.id == "typescript")
        .unwrap();
    assert_eq!(
        status.state,
        engine_languages::lsp::LanguageServerState::Missing
    );
    assert_eq!(
        node(&graph.nodes, "sendOrder", UcmNodeKind::Function).origin,
        UcmOrigin::Grammar
    );
    assert!(
        graph
            .nodes
            .iter()
            .any(|node| node.file == "notes/plain.notes" && node.origin == UcmOrigin::Text)
    );
    manager.close();
}
