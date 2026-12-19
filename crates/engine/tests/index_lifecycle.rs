use engine::{Engine, EngineError, IndexReport, IndexRunState};
use engine_code::FileState;
use engine_ucm::{UcmConfidence, UcmEdgeKind, UcmNodeKind, UcmOrigin};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tempfile::tempdir;

const WAIT_LIMIT: Duration = Duration::from_secs(20);
const SETTLE_AFTER_DELETE: Duration = Duration::from_millis(800);

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/polyglot-code")
        .canonicalize()
        .expect("polyglot fixture should resolve")
}

fn copy_tree(source: &Path, destination: &Path) {
    fs::create_dir_all(destination).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let target = destination.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

fn write_file(root: &Path, relative: &str, bytes: &[u8]) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

fn state_of(report: &IndexReport, path: &str) -> FileState {
    report
        .files
        .iter()
        .find(|file| file.relative_path == path)
        .unwrap_or_else(|| panic!("missing file {path}"))
        .state
}

fn node_id<'a>(outline: &'a [engine_ucm::UcmNode], name: &str) -> &'a engine_ucm::UcmNode {
    outline
        .iter()
        .find(|node| node.name == name && node.kind == UcmNodeKind::Function)
        .unwrap_or_else(|| panic!("missing function {name}"))
}

async fn wait_for_ready_report(
    engine: &Engine,
    label: &str,
    predicate: impl Fn(&IndexReport) -> bool,
) -> IndexReport {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        let status = engine.index_status();
        match status.state {
            IndexRunState::Ready => {
                let report = engine.index_report().await.unwrap();
                if predicate(&report) {
                    return report;
                }
            }
            IndexRunState::Error | IndexRunState::Cancelled => {
                panic!("{label}: index ended as {status:?}");
            }
            _ => {}
        }
        if Instant::now() >= deadline {
            panic!("{label}: timed out waiting for a ready report; status={status:?}");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn index_lifecycle_refreshes_persists_and_stops_after_delete() {
    let temp = tempdir().unwrap();
    let project_root = temp.path().join("polyglot");
    let data_dir = temp.path().join("engine-data");
    copy_tree(&fixture_root(), &project_root);
    write_file(
        &project_root,
        "web/src/broken.ts",
        b"export function broken( {",
    );
    write_file(&project_root, "assets/pixel.png", &[0, 1, 2, 3]);
    write_file(
        &project_root,
        "node_modules/vendor.js",
        b"export function vendor() { return 1; }\n",
    );

    let engine = Engine::new(&data_dir).unwrap();
    let summary = engine.open_project(&project_root).await.unwrap();
    assert_eq!(
        summary.files, 0,
        "open_project must return before the first scan commits"
    );
    let initial =
        wait_for_ready_report(&engine, "initial index", |report| report.files.len() == 11).await;
    assert!(initial.indexed_at_ms.is_some());
    assert!(!initial.include_excluded);
    assert!(initial.ucm_nodes > 0);
    assert!(initial.ucm_edges > 0);
    for state in [
        FileState::Parsed,
        FileState::IndexedText,
        FileState::Catalogued,
        FileState::Excluded,
        FileState::Error,
    ] {
        assert!(
            initial.files.iter().any(|file| file.state == state),
            "initial report is missing the {state:?} state"
        );
    }
    assert_eq!(
        state_of(&initial, "web/src/api.ts"),
        FileState::Parsed,
        "typescript source"
    );
    assert_eq!(
        state_of(&initial, "notes/unknown.notes"),
        FileState::IndexedText,
        "unknown text"
    );
    assert_eq!(
        state_of(&initial, "assets/pixel.png"),
        FileState::Catalogued,
        "media"
    );
    assert_eq!(
        state_of(&initial, "node_modules/vendor.js"),
        FileState::Excluded,
        "vendor file"
    );
    assert_eq!(
        state_of(&initial, "web/src/broken.ts"),
        FileState::Error,
        "malformed grammar input"
    );
    assert!(engine.index_status().watcher_error.is_none());

    let tree_sitter = initial
        .providers
        .iter()
        .find(|provider| provider.id == "tree-sitter")
        .expect("tree-sitter provider status");
    assert_eq!(tree_sitter.origin, UcmOrigin::Grammar);
    assert!(
        tree_sitter
            .languages
            .iter()
            .any(|language| language == "typescript")
    );
    assert!(tree_sitter.capabilities.symbols);
    assert!(tree_sitter.nodes > 0);
    assert!(tree_sitter.edges > 0);
    let text = initial
        .providers
        .iter()
        .find(|provider| provider.id == "text")
        .expect("text provider status");
    assert_eq!(text.origin, UcmOrigin::Text);
    assert!(text.nodes > 0);
    assert!(!text.capabilities.symbols);

    let overview = engine.structure_overview().await.unwrap();
    assert_eq!(
        overview.root,
        project_root
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    );
    assert!(overview.total_symbols > 0);
    assert!(overview.architecture.iter().any(|group| group.key == "web"));
    assert!(
        overview
            .files
            .iter()
            .any(|file| file.path == "web/src/api.ts")
    );
    assert!(overview.files.iter().any(|file| {
        file.path == "notes/unknown.notes" && file.state == FileState::IndexedText
    }));
    assert!(overview.files.iter().any(|file| {
        file.path == "web/src/broken.ts" && file.state == FileState::Error && file.symbols == 0
    }));
    assert!(
        overview
            .files
            .iter()
            .all(|file| file.path != "assets/pixel.png" && file.path != "node_modules/vendor.js")
    );

    let api_outline = engine.file_outline("web/src/api.ts").await.unwrap();
    let fetch_order = node_id(&api_outline, "fetchOrder");
    assert_eq!(fetch_order.origin, UcmOrigin::Grammar);
    assert_eq!(fetch_order.confidence, UcmConfidence::Syntactic);
    assert_eq!(
        fetch_order
            .attributes
            .get("provider.id")
            .and_then(Value::as_str),
        Some("tree-sitter")
    );
    let context = engine.symbol_context(&fetch_order.id.0).await.unwrap();
    assert!(context.node.id == fetch_order.id);
    assert!(
        context
            .definitions
            .iter()
            .any(|definition| definition.id == fetch_order.id)
    );
    let caller = context
        .callers
        .iter()
        .find(|related| related.node.name == "loadOrder")
        .expect("loadOrder calls fetchOrder");
    let caller_edge = caller.edge.as_ref().expect("caller edge is preserved");
    assert_eq!(caller.node.file, "web/src/app.ts");
    assert_eq!(caller_edge.kind, UcmEdgeKind::Calls);
    assert_eq!(caller_edge.origin, UcmOrigin::Grammar);
    assert_eq!(caller_edge.confidence, UcmConfidence::Heuristic);
    assert_eq!(
        caller_edge
            .attributes
            .get("provider.id")
            .and_then(Value::as_str),
        Some("tree-sitter")
    );
    assert!(
        context
            .callees
            .iter()
            .any(|related| related.node.name == "helper")
    );
    let source = engine.read_source("web/src/api.ts").await.unwrap();
    assert!(source.content.contains("fetchOrder"));

    let previous_api_hash = initial
        .files
        .iter()
        .find(|file| file.relative_path == "web/src/api.ts")
        .and_then(|file| file.file_hash.clone());
    write_file(
        &project_root,
        "web/src/api.ts",
        br#"export class Client {
  sendOrder(orderId: string): string {
    return `order:${orderId}`;
  }
}

export function fetchOrder(orderId: string): string {
  return orderId;
}

export function addedAfterChange(): string {
  return "fresh";
}
"#,
    );
    let changed = wait_for_ready_report(&engine, "changed file refresh", |report| {
        report.files.iter().any(|file| {
            file.relative_path == "web/src/api.ts" && file.file_hash != previous_api_hash
        })
    })
    .await;
    assert_eq!(changed.files.len(), 11);
    let changed_outline = engine.file_outline("web/src/api.ts").await.unwrap();
    assert!(
        changed_outline
            .iter()
            .any(|node| node.name == "addedAfterChange")
    );
    assert!(changed_outline.iter().all(|node| node.name != "helper"));

    fs::remove_file(project_root.join("notes/unknown.notes")).unwrap();
    let removed = wait_for_ready_report(&engine, "deleted file refresh", |report| {
        report
            .files
            .iter()
            .all(|file| file.relative_path != "notes/unknown.notes")
    })
    .await;
    assert_eq!(removed.files.len(), 10);
    assert!(matches!(
        engine.file_outline("notes/unknown.notes").await,
        Err(EngineError::ProjectFileNotFound(_))
    ));

    write_file(
        &project_root,
        "web/src/added.ts",
        b"export function addedFile(): number { return 7; }\n",
    );
    let added = wait_for_ready_report(&engine, "added file refresh", |report| {
        report
            .files
            .iter()
            .any(|file| file.relative_path == "web/src/added.ts")
    })
    .await;
    assert_eq!(added.files.len(), 11);
    assert_eq!(state_of(&added, "web/src/added.ts"), FileState::Parsed);
    let added_outline = engine.file_outline("web/src/added.ts").await.unwrap();
    assert!(
        added_outline
            .iter()
            .any(|node| node.name == "addedFile" && node.kind == UcmNodeKind::Function)
    );

    engine.delete_index().await.unwrap();
    assert_eq!(engine.index_status().state, IndexRunState::Idle);
    assert!(engine.index_report().await.unwrap().files.is_empty());
    assert!(engine.structure_overview().await.unwrap().files.is_empty());
    write_file(
        &project_root,
        "web/src/after-delete.ts",
        b"export function afterDelete(): number { return 9; }\n",
    );
    tokio::time::sleep(SETTLE_AFTER_DELETE).await;
    assert_eq!(engine.index_status().state, IndexRunState::Idle);
    assert!(engine.index_report().await.unwrap().files.is_empty());

    engine.rebuild_index().await.unwrap();
    let rebuilt = wait_for_ready_report(&engine, "rebuild after delete", |report| {
        report
            .files
            .iter()
            .any(|file| file.relative_path == "web/src/after-delete.ts")
    })
    .await;
    assert_eq!(rebuilt.files.len(), 12);
    assert!(
        rebuilt
            .files
            .iter()
            .any(|file| file.relative_path == "web/src/added.ts")
    );
    assert!(
        rebuilt
            .files
            .iter()
            .all(|file| file.relative_path != "notes/unknown.notes")
    );

    let committed = engine.index_report().await.unwrap();
    let committed_files = committed.files.len();
    drop(engine);

    let reopened = Engine::new(&data_dir).unwrap();
    let reopened_summary = reopened.open_project(&project_root).await.unwrap();
    assert_eq!(reopened_summary.files, committed_files);
    assert_eq!(reopened_summary.ucm_nodes, committed.ucm_nodes);
    assert_eq!(reopened_summary.ucm_edges, committed.ucm_edges);
    let reopened_report = wait_for_ready_report(&reopened, "reopened index", |report| {
        report.files.len() == committed_files
    })
    .await;
    assert_eq!(reopened_report.files.len(), 12);
    assert!(
        reopened_report
            .files
            .iter()
            .any(|file| file.relative_path == "web/src/after-delete.ts")
    );
    assert!(
        reopened_report
            .files
            .iter()
            .all(|file| file.relative_path != "notes/unknown.notes")
    );
    assert!(reopened.index_status().watcher_error.is_none());
}
