use engine_code::{
    FileState, ProjectFiles, ScanCache, ScanObserver, ScanPolicy, ScanProgress, scan_project,
    scan_project_cached_with_lsp,
};
use engine_languages::lsp::{LspLimits, LspManager, LspServerSetting, LspTimeouts};
use engine_ucm::{UcmConfidence, UcmEdgeKind, UcmNodeKind, UcmOrigin};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::tempdir;

struct NoopObserver;

impl ScanObserver for NoopObserver {
    fn progress(&self, _progress: ScanProgress) {}
}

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

fn manager(root: &Path, mode: &str, log: &Path) -> LspManager {
    LspManager::new(
        root,
        vec![LspServerSetting {
            server_id: "typescript".into(),
            enabled: true,
            command: Some(format!(
                "'{}' --mode {mode} --log-methods '{}'",
                test_server().display(),
                log.display()
            )),
        }],
        LspTimeouts::default(),
        LspLimits::default(),
    )
}

fn node<'a>(files: &'a ProjectFiles, name: &str, kind: UcmNodeKind) -> &'a engine_ucm::UcmNode {
    files
        .ucm
        .nodes
        .iter()
        .find(|node| node.name == name && node.kind == kind)
        .unwrap_or_else(|| panic!("missing {kind:?} {name}"))
}

fn has_site(
    attributes: &std::collections::BTreeMap<String, Value>,
    line: u32,
    column: u32,
) -> bool {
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
fn lsp_enrichment_adds_resolved_facts_without_changing_inventory() {
    let root = fixture_root();
    let policy = ScanPolicy::default();
    let baseline = scan_project(&root, &policy).unwrap();
    let mut none_cache = ScanCache::default();
    let without_manager =
        scan_project_cached_with_lsp(&root, &policy, &NoopObserver, &mut none_cache, None).unwrap();
    assert_eq!(without_manager.files, baseline.files);
    assert_eq!(without_manager.errors, baseline.errors);
    assert_eq!(without_manager.providers, baseline.providers);
    assert!(
        without_manager
            .ucm
            .nodes
            .iter()
            .all(|node| node.origin != UcmOrigin::Lsp)
    );
    assert!(
        without_manager
            .ucm
            .edges
            .iter()
            .all(|edge| edge.origin != UcmOrigin::Lsp)
    );

    let dir = tempdir().unwrap();
    let log = dir.path().join("methods.log");
    let manager = manager(&root, "full", &log);
    let mut cache = ScanCache::default();
    let enriched =
        scan_project_cached_with_lsp(&root, &policy, &NoopObserver, &mut cache, Some(&manager))
            .unwrap();

    assert_eq!(
        enriched.files, baseline.files,
        "LSP must not change file states"
    );
    assert_eq!(enriched.errors, baseline.errors);
    let lsp = enriched
        .providers
        .iter()
        .find(|provider| provider.id == "lsp:typescript")
        .expect("LSP provider in report");
    assert_eq!(lsp.version, "0.1.0");
    assert_eq!(lsp.origin, UcmOrigin::Lsp);
    assert!(lsp.capabilities.references);
    assert!(lsp.capabilities.calls);
    assert!(lsp.capabilities.types);
    assert!(lsp.capabilities.docs);
    assert!(
        baseline
            .providers
            .iter()
            .all(|provider| provider.id != "lsp:typescript")
    );

    let send_order = node(&enriched, "sendOrder", UcmNodeKind::Function);
    assert_eq!(send_order.origin, UcmOrigin::Lsp);
    assert_eq!(send_order.confidence, UcmConfidence::Resolved);
    assert_eq!(send_order.attributes["provider.id"], "lsp:typescript");
    assert!(
        send_order.attributes["ucm.conflicts"]
            .as_array()
            .is_some_and(|conflicts| conflicts
                .iter()
                .any(|conflict| conflict["origin"] == "grammar")),
        "{:?}",
        send_order.attributes
    );
    assert!(
        send_order.attributes["doc"]
            .as_str()
            .is_some_and(|doc| doc.contains("Hover for sendOrder")),
        "{:?}",
        send_order.attributes
    );

    let ship_order = node(&enriched, "shipOrder", UcmNodeKind::Function);
    let order = node(&enriched, "Order", UcmNodeKind::Type);
    let call = enriched
        .ucm
        .edges
        .iter()
        .find(|edge| {
            edge.from == ship_order.id
                && edge.to == send_order.id
                && edge.kind == UcmEdgeKind::Calls
        })
        .expect("resolved call edge");
    assert_eq!(call.origin, UcmOrigin::Lsp);
    assert_eq!(call.confidence, UcmConfidence::Resolved);
    assert!(has_site(&call.attributes, 4, 10), "{:?}", call.attributes);
    let send_type = enriched
        .ucm
        .edges
        .iter()
        .find(|edge| {
            edge.from == send_order.id
                && edge.to == order.id
                && edge.kind == UcmEdgeKind::References
        })
        .expect("resolved type reference edge");
    assert_eq!(send_type.origin, UcmOrigin::Lsp);
    assert_eq!(send_type.confidence, UcmConfidence::Resolved);
    assert!(
        has_site(&send_type.attributes, 5, 40),
        "{:?}",
        send_type.attributes
    );
    let ship_type = enriched
        .ucm
        .edges
        .iter()
        .find(|edge| {
            edge.from == ship_order.id
                && edge.to == order.id
                && edge.kind == UcmEdgeKind::References
        })
        .expect("resolved ship type edge");
    assert!(
        has_site(&ship_type.attributes, 3, 40),
        "{:?}",
        ship_type.attributes
    );
    manager.close();
}

#[test]
fn excluded_and_binary_files_are_not_sent_to_the_language_server() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join("node_modules/ignored")).unwrap();
    fs::write(
        root.join("src/app.ts"),
        "export function visible(): void {}\n",
    )
    .unwrap();
    fs::write(
        root.join("node_modules/ignored/index.ts"),
        "export function hidden(): void {}\n",
    )
    .unwrap();
    fs::write(
        root.join("src/binary.ts"),
        b"export function binaryHidden(): void {}\0\n",
    )
    .unwrap();
    let log = dir.path().join("methods.log");
    let manager = manager(&root, "full", &log);
    let mut cache = ScanCache::default();
    let files = scan_project_cached_with_lsp(
        &root,
        &ScanPolicy::default(),
        &NoopObserver,
        &mut cache,
        Some(&manager),
    )
    .unwrap();
    assert_eq!(
        files
            .find_any("node_modules/ignored/index.ts")
            .unwrap()
            .state,
        FileState::Excluded
    );
    assert_eq!(
        files.find_any("src/binary.ts").unwrap().state,
        FileState::Catalogued
    );
    assert!(files.ucm.nodes.iter().any(|node| node.name == "visible"));
    assert!(
        files
            .ucm
            .nodes
            .iter()
            .all(|node| node.name != "hidden" && node.name != "binaryHidden")
    );
    manager.close();
}

#[test]
fn language_server_failure_leaves_grammar_facts_and_inventory_untouched() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("src/app.ts"),
        "export function stable(): void {}\n",
    )
    .unwrap();
    let baseline = scan_project(&root, &ScanPolicy::default()).unwrap();
    let log = dir.path().join("methods.log");
    let manager = manager(&root, "crash", &log);
    let mut cache = ScanCache::default();
    let files = scan_project_cached_with_lsp(
        &root,
        &ScanPolicy::default(),
        &NoopObserver,
        &mut cache,
        Some(&manager),
    )
    .unwrap();
    assert_eq!(files.files, baseline.files);
    assert!(
        files
            .ucm
            .nodes
            .iter()
            .any(|node| node.name == "stable" && node.origin == UcmOrigin::Grammar)
    );
    assert!(
        files
            .ucm
            .nodes
            .iter()
            .all(|node| node.origin != UcmOrigin::Lsp)
    );
    assert!(
        files
            .providers
            .iter()
            .all(|provider| provider.id != "lsp:typescript")
    );
    manager.close();
}
