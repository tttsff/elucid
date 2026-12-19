use engine_code::{ScanPolicy, read_indexed_sources, read_indexed_sources_detailed, scan_project};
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

fn project_fixture(root: &Path) {
    write(
        root,
        "src/app.ts",
        b"export function stable(): string { return 'ok'; }\n",
    );
    write(
        root,
        "notes/guide.unknown",
        b"alpha\nbeta\nSwedish: kundvagnen\n",
    );
    write(root, "assets/logo.bin", &[0, 255, 1, 2, 3]);
    write(root, "node_modules/ignored/index.js", b"ignored();\n");
    write(root, "src/broken.ts", b"export function broken( {\n");
}

#[test]
fn reads_only_content_files_and_skips_changed_hashes() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    project_fixture(&root);
    let project = scan_project(&root, &ScanPolicy::default()).unwrap();
    let sources = read_indexed_sources(&project).unwrap();
    let paths = sources
        .iter()
        .map(|source| source.relative_path.as_str())
        .collect::<BTreeSet<_>>();
    assert_eq!(paths, BTreeSet::from(["notes/guide.unknown", "src/app.ts"]));
    let app = sources
        .iter()
        .find(|source| source.relative_path == "src/app.ts")
        .unwrap();
    assert_eq!(app.language.as_deref(), Some("typescript"));
    assert!(app.text.contains("stable"));
    let guide = sources
        .iter()
        .find(|source| source.relative_path == "notes/guide.unknown")
        .unwrap();
    assert_eq!(guide.language, None);
    assert!(guide.text.contains("kundvagnen"));

    write(
        &root,
        "src/app.ts",
        b"export function changed(): string { return 'changed'; }\n",
    );
    let report = read_indexed_sources_detailed(&project).unwrap();
    assert_eq!(
        report
            .sources
            .iter()
            .map(|source| source.relative_path.as_str())
            .collect::<Vec<_>>(),
        vec!["notes/guide.unknown"]
    );
    assert!(report.diagnostics.iter().any(|diagnostic| {
        diagnostic.relative_path == "src/app.ts"
            && diagnostic.message.contains("changed since scan")
    }));
    let sources = read_indexed_sources(&project).unwrap();
    assert_eq!(sources.len(), 1);
}
