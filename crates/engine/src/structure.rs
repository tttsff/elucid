//! Project structure and symbol-navigation views over the active UCM snapshot.

use crate::error::EngineError;
use engine_code::{FileState, ProjectFiles};
use engine_ucm::{
    ArchitectureGroup, SymbolContext, UcmNode, UcmNodeId, UcmNodeKind, architecture, outline,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructureFile {
    pub path: String,
    pub language: Option<String>,
    pub state: FileState,
    pub symbols: usize,
    pub file_hash: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructureOverview {
    pub root: String,
    pub architecture: Vec<ArchitectureGroup>,
    pub files: Vec<StructureFile>,
    pub total_symbols: usize,
}

pub(crate) fn build_structure_overview(files: &ProjectFiles) -> StructureOverview {
    let semantic_files = files
        .ucm
        .nodes
        .iter()
        .filter(|node| node.kind == UcmNodeKind::File)
        .map(|node| node.file.clone())
        .collect::<BTreeSet<_>>();
    let mut rows = files
        .files
        .iter()
        .filter(|file| semantic_files.contains(&file.relative_path))
        .map(|file| StructureFile {
            path: file.relative_path.clone(),
            language: file.language.clone(),
            state: file.state,
            symbols: outline(&files.ucm, &file.relative_path).len(),
            file_hash: file.file_hash.clone(),
        })
        .collect::<Vec<_>>();
    rows.sort_by(|left, right| left.path.cmp(&right.path));
    let total_symbols = rows.iter().map(|file| file.symbols).sum();
    StructureOverview {
        root: files.root.to_string_lossy().into_owned(),
        architecture: architecture(&files.ucm),
        files: rows,
        total_symbols,
    }
}

pub(crate) fn build_file_outline(
    files: &ProjectFiles,
    path: &str,
) -> Result<Vec<UcmNode>, EngineError> {
    let Some(file) = files.find_any(path) else {
        return Err(EngineError::ProjectFileNotFound(path.to_owned()));
    };
    let has_semantic_node = files
        .ucm
        .nodes
        .iter()
        .any(|node| node.kind == UcmNodeKind::File && node.file == file.relative_path);
    if !has_semantic_node {
        return Err(EngineError::ProjectFileNotFound(path.to_owned()));
    }
    Ok(outline(&files.ucm, &file.relative_path))
}

pub(crate) fn build_symbol_context(
    files: &ProjectFiles,
    node_id: &str,
) -> Result<SymbolContext, EngineError> {
    engine_ucm::symbol_context(&files.ucm, &UcmNodeId(node_id.to_owned()))
        .ok_or_else(|| EngineError::UcmNodeNotFound(node_id.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_ucm::ArchitectureGroup;

    #[test]
    fn structure_overview_uses_contract_field_names() {
        let overview = StructureOverview {
            root: "/repo".to_owned(),
            architecture: vec![ArchitectureGroup {
                key: "web".to_owned(),
                language: Some("tsx".to_owned()),
                nodes: 2,
                files: 1,
            }],
            files: vec![StructureFile {
                path: "web/src/App.tsx".to_owned(),
                language: Some("tsx".to_owned()),
                state: FileState::Parsed,
                symbols: 2,
                file_hash: Some("hash".to_owned()),
            }],
            total_symbols: 2,
        };
        let encoded = serde_json::to_value(&overview).unwrap();
        for key in ["root", "architecture", "files", "totalSymbols"] {
            assert!(encoded.get(key).is_some(), "missing overview field {key}");
        }
        for key in ["key", "language", "nodes", "files"] {
            assert!(
                encoded["architecture"][0].get(key).is_some(),
                "missing architecture field {key}"
            );
        }
        for key in ["path", "language", "state", "symbols", "fileHash"] {
            assert!(
                encoded["files"][0].get(key).is_some(),
                "missing structure file field {key}"
            );
        }
        assert_eq!(encoded["files"][0]["state"], "parsed");
        assert_eq!(encoded["files"][0]["fileHash"], "hash");
    }
}
