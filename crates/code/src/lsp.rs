//! Safe LSP source reads and contribution merge for the blocking scan worker.

use crate::CodeError;
use crate::inventory::ProjectFileInfo;
use crate::scan::SecureRoot;
use crate::sources::{ValidatedSource, read_validated_source};
use engine_languages::lsp::{LspContribution, LspManager, LspSourceFile};
use engine_ucm::UcmGraph;
use std::collections::BTreeSet;

pub(crate) fn enrich_project(
    secure_root: &SecureRoot,
    files: &[ProjectFileInfo],
    ucm: &mut UcmGraph,
    providers: &mut Vec<engine_languages::ProviderInfo>,
    manager: &LspManager,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), CodeError> {
    if cancelled() {
        return Err(CodeError::Cancelled);
    }
    let documents = read_sources(secure_root, files, manager);
    let sources = documents
        .iter()
        .map(|document| LspSourceFile {
            relative_path: &document.source.relative_path,
            language: document.source.language.as_deref().unwrap_or("text"),
            text: &document.source.text,
            file_hash: &document.file_hash,
        })
        .collect::<Vec<_>>();
    if cancelled() {
        return Err(CodeError::Cancelled);
    }
    let contributions = manager.collect(ucm, &sources, cancelled);
    if cancelled() {
        return Err(CodeError::Cancelled);
    }
    for contribution in contributions {
        let LspContribution { provider, output } = contribution;
        if !providers.iter().any(|existing| existing.id == provider.id) {
            providers.push(provider);
        }
        for node in output.nodes {
            ucm.insert_node(node);
        }
        for edge in output.edges {
            ucm.insert_edge(edge);
        }
    }
    ucm.normalize();
    Ok(())
}

fn read_sources(
    secure_root: &SecureRoot,
    files: &[ProjectFileInfo],
    manager: &LspManager,
) -> Vec<ValidatedSource> {
    let wanted = manager.wanted_languages();
    files
        .iter()
        .filter_map(|file| read_source(secure_root, file, &wanted))
        .collect()
}

fn read_source(
    secure_root: &SecureRoot,
    file: &ProjectFileInfo,
    wanted: &BTreeSet<String>,
) -> Option<ValidatedSource> {
    if !file.is_content() {
        return None;
    }
    let language = file.language.as_deref()?;
    if !wanted.contains(language) {
        return None;
    }
    read_validated_source(secure_root, file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::{ScanPolicy, scan_project};
    use engine_languages::lsp::{LspLimits, LspServerSetting, LspTimeouts};
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn changed_files_fail_the_snapshot_hash_and_are_skipped() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            root.join("src/app.ts"),
            "export function stable(): void {}\n",
        )
        .unwrap();
        let files = scan_project(&root, &ScanPolicy::default()).unwrap();
        let secure = SecureRoot::open(&files.root).unwrap();
        let manager = LspManager::new(
            &files.root,
            vec![LspServerSetting {
                server_id: "typescript".into(),
                enabled: true,
                command: None,
            }],
            LspTimeouts::default(),
            LspLimits::default(),
        );
        assert_eq!(read_sources(&secure, &files.files, &manager).len(), 1);
        fs::write(
            root.join("src/app.ts"),
            "export function changed(): void {}\n",
        )
        .unwrap();
        assert!(read_sources(&secure, &files.files, &manager).is_empty());
        manager.close();
    }
}
