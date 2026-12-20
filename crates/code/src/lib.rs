/// Prefix reserved for Engine editor scratch files. Files with this prefix and
/// a `.tmp` suffix are never accounted or indexed, even when a scan temporarily
/// observes one during an atomic save.
pub const EDITOR_SCRATCH_PREFIX: &str = ".engine-write-";

pub mod accounting;
pub mod inventory;
mod lsp;
pub mod scan;
pub mod seed;
mod sources;
pub mod watch;

pub use accounting::{
    DEFAULT_MAX_TEXT_BYTES, DecodedText, FileReason, FileReasonCode, FileState, binary_reason,
    catalogued_reason, decode_text,
};
pub use inventory::{CodeError, ProjectFileInfo, ProjectFiles, ScanError};
pub use scan::{
    ScanCache, ScanObserver, ScanPolicy, ScanProgress, ScanStage, list_project_directories,
    scan_project, scan_project_cached, scan_project_cached_with_lsp, scan_project_with_observer,
};
pub use seed::load_project;
pub use sources::{
    IndexedSource, SourceReadDiagnostic, SourceReadReport, read_indexed_sources,
    read_indexed_sources_detailed,
};
pub use watch::{ProjectWatcher, WatchError};

#[cfg(test)]
mod tests {
    use super::*;
    use engine_ucm::{UcmEdgeKind, UcmNodeKind};
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::Path;
    use tempfile::tempdir;

    fn write(root: &Path, relative: &str, bytes: &[u8]) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, bytes).unwrap();
    }

    fn fixture_project(root: &Path) {
        write(
            root,
            "web/src/App.tsx",
            b"export function App() {\n  return <button>Load order</button>;\n}\n",
        );
        write(
            root,
            "server.mjs",
            b"export function start() {\n  return true;\n}\n",
        );
        write(
            root,
            "schema.sql",
            b"CREATE TABLE orders (id INTEGER PRIMARY KEY);\n",
        );
        write(root, "assets/logo.bin", &[0, 255, 1, 2]);
        write(
            root,
            "node_modules/ignored/index.js",
            b"export function ignored() {}\n",
        );
    }

    #[test]
    fn load_project_returns_inventory_and_ucm_seed() {
        let dir = tempdir().unwrap();
        fixture_project(dir.path());
        let projects = load_project(dir.path()).unwrap();

        assert_eq!(projects.files.len(), 5);
        assert!(
            projects
                .find_exact("node_modules/ignored/index.js")
                .is_none()
        );
        assert_eq!(
            projects
                .find_any("node_modules/ignored/index.js")
                .unwrap()
                .state,
            FileState::Excluded
        );

        let tsx = projects.find_exact("web/src/App.tsx").unwrap();
        assert_eq!(tsx.language.as_deref(), Some("tsx"));
        assert_eq!(tsx.state, FileState::Parsed);

        let sql = projects.find_exact("schema.sql").unwrap();
        assert_eq!(sql.language.as_deref(), Some("sql"));
        assert_eq!(sql.state, FileState::Parsed);

        let binary = projects.find_any("assets/logo.bin").unwrap();
        assert_eq!(binary.state, FileState::Catalogued);
        assert_eq!(
            binary.reason.as_ref().map(|reason| reason.code),
            Some(FileReasonCode::Unsupported)
        );
        assert_eq!(binary.language, None);
        assert!(projects.find_exact("assets/logo.bin").is_none());

        let file_nodes: Vec<_> = projects
            .ucm
            .nodes
            .iter()
            .filter(|node| node.kind == UcmNodeKind::File)
            .collect();
        assert_eq!(file_nodes.len(), 3);
        assert!(file_nodes.iter().any(|node| node.file == "web/src/App.tsx"));
        assert!(file_nodes.iter().any(|node| node.file == "schema.sql"));

        let app_file = file_nodes
            .iter()
            .find(|node| node.file == "web/src/App.tsx")
            .unwrap();
        let app = projects
            .ucm
            .nodes
            .iter()
            .find(|node| node.kind == UcmNodeKind::Function && node.name == "App")
            .unwrap();
        assert!(projects.ucm.edges.iter().any(|edge| {
            edge.from == app_file.id && edge.to == app.id && edge.kind == UcmEdgeKind::Defines
        }));
        assert!(projects.ucm.nodes.iter().any(|node| {
            node.kind == UcmNodeKind::Function && node.name == "start" && node.file == "server.mjs"
        }));
        assert!(
            projects
                .ucm
                .nodes
                .iter()
                .all(|node| node.file != "assets/logo.bin")
        );

        let first_ids: BTreeSet<_> = projects
            .ucm
            .nodes
            .iter()
            .map(|node| node.id.0.clone())
            .collect();
        let second = load_project(dir.path()).unwrap();
        let second_ids: BTreeSet<_> = second
            .ucm
            .nodes
            .iter()
            .map(|node| node.id.0.clone())
            .collect();
        assert_eq!(first_ids, second_ids);
    }

    #[test]
    fn match_source_path_requires_a_unique_project_suffix() {
        let dir = tempdir().unwrap();
        write(
            dir.path(),
            "web/src/App.tsx",
            b"export function App() { return null; }\n",
        );
        let projects = load_project(dir.path()).unwrap();

        assert_eq!(
            projects
                .match_source_path("src/App.tsx")
                .unwrap()
                .relative_path,
            "web/src/App.tsx"
        );
        assert_eq!(
            projects
                .match_source_path("web/src/App.tsx")
                .unwrap()
                .relative_path,
            "web/src/App.tsx"
        );
        assert_eq!(
            projects
                .match_source_path("src/%41pp.tsx?cache=1#frag")
                .unwrap()
                .relative_path,
            "web/src/App.tsx"
        );
        assert!(projects.match_source_path("../../etc/passwd").is_none());
        assert!(projects.match_source_path("src/../App.tsx").is_none());
        assert_eq!(
            projects
                .find_exact("./web/src/App.tsx")
                .unwrap()
                .relative_path,
            "web/src/App.tsx"
        );
        assert!(projects.find_exact("src/App.tsx").is_none());
        assert!(projects.find_exact("../web/src/App.tsx").is_none());

        let ambiguous = tempdir().unwrap();
        write(
            ambiguous.path(),
            "web/src/shared.ts",
            b"export function a() {}\n",
        );
        write(
            ambiguous.path(),
            "api/src/shared.ts",
            b"export function b() {}\n",
        );
        let projects = load_project(ambiguous.path()).unwrap();
        assert!(projects.match_source_path("src/shared.ts").is_none());
        assert_eq!(
            projects
                .match_source_path("web/src/shared.ts")
                .unwrap()
                .relative_path,
            "web/src/shared.ts"
        );
    }

    #[test]
    fn match_source_path_handles_absolute_and_repo_relative_paths() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        let project_root = repo.join("packages/api");
        write(&project_root, "server.mjs", b"export function start() {}\n");
        let projects = load_project(&project_root).unwrap();

        let absolute = projects.root.join("server.mjs");
        assert_eq!(
            projects
                .match_source_path(&absolute.to_string_lossy())
                .unwrap()
                .relative_path,
            "server.mjs"
        );
        assert_eq!(
            projects
                .match_source_path("packages/api/server.mjs")
                .unwrap()
                .relative_path,
            "server.mjs"
        );

        let outside = repo.join("other/server.mjs");
        assert!(
            projects
                .match_source_path(&outside.to_string_lossy())
                .is_none()
        );
        assert!(
            projects
                .match_source_path("/packages/api/server.mjs")
                .is_none()
        );
    }

    #[test]
    fn file_hashes_are_sha256_and_repeatable() {
        let dir = tempdir().unwrap();
        write(dir.path(), "hello.txt", b"hello");

        let first = load_project(dir.path()).unwrap();
        let info = first.find_exact("hello.txt").unwrap();
        assert_eq!(
            info.file_hash.as_deref(),
            Some("2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824")
        );

        let second = load_project(dir.path()).unwrap();
        assert_eq!(
            second.find_exact("hello.txt").unwrap().file_hash,
            info.file_hash
        );
    }
}
