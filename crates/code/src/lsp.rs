//! Safe LSP source reads and contribution merge for the blocking scan worker.

use crate::CodeError;
use crate::accounting::{binary_reason, decode_text};
use crate::inventory::ProjectFileInfo;
use crate::scan::{SecureRoot, sha256_hex};
use engine_languages::lsp::{LspContribution, LspManager, LspSourceFile};
use engine_ucm::UcmGraph;
use std::collections::BTreeSet;
use std::io::Read;
use std::path::Path;

struct SourceDocument {
    relative_path: String,
    language: String,
    text: String,
    file_hash: String,
}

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
            relative_path: &document.relative_path,
            language: &document.language,
            text: &document.text,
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
) -> Vec<SourceDocument> {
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
) -> Option<SourceDocument> {
    if !file.is_content() {
        return None;
    }
    let language = file.language.as_deref()?;
    if !wanted.contains(language) {
        return None;
    }
    let file_hash = file.file_hash.as_deref()?;
    let encoding = file.encoding.as_deref()?;
    let mut handle = secure_root.open_file(Path::new(&file.relative_path)).ok()?;
    if handle.metadata().ok()?.len() != file.size {
        return None;
    }
    let mut bytes = Vec::new();
    handle
        .by_ref()
        .take(file.size.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 != file.size || binary_reason(&bytes).is_some() {
        return None;
    }
    if sha256_hex(&bytes) != file_hash {
        return None;
    }
    let decoded = decode_text(&bytes);
    if decoded.encoding != encoding || decoded.had_errors {
        return None;
    }
    Some(SourceDocument {
        relative_path: file.relative_path.clone(),
        language: language.to_owned(),
        text: decoded.text,
        file_hash: file_hash.to_owned(),
    })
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
