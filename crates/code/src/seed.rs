use crate::inventory::{CodeError, ProjectFileInfo, ProjectFiles};
use engine_languages::{GrammarProvider, LanguageProvider, SourceFile, detect_language};
use engine_ucm::{
    UcmConfidence, UcmEdge, UcmEdgeKind, UcmGraph, UcmNode, UcmNodeId, UcmNodeKind, UcmOrigin,
};
use ignore::WalkBuilder;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;

pub fn load_project(root: &Path) -> Result<ProjectFiles, CodeError> {
    let root = root.canonicalize()?;
    if !root.is_dir() {
        return Err(CodeError::NotDirectory(root));
    }

    let provider = GrammarProvider::new()?;
    let skip_directories = [
        ".git",
        "node_modules",
        ".engine",
        ".worktrees",
        ".superpowers",
    ];
    let mut builder = WalkBuilder::new(&root);
    builder
        .hidden(false)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .parents(true)
        .require_git(false)
        .sort_by_file_path(|left, right| left.cmp(right));
    builder.filter_entry(move |entry| {
        if entry.depth() == 0 {
            return true;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.as_str() == ".git" {
            return false;
        }
        if entry
            .file_type()
            .is_some_and(|file_type| file_type.is_dir())
            && skip_directories.contains(&name.as_str())
        {
            return false;
        }
        true
    });

    let mut paths = Vec::new();
    for entry in builder.build() {
        if let Ok(entry) = entry
            && entry
                .file_type()
                .is_some_and(|file_type| file_type.is_file())
        {
            paths.push(entry.into_path());
        }
    }
    paths.sort();

    let mut files = Vec::new();
    let mut ucm = UcmGraph::default();
    for path in paths {
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(relative) = path.strip_prefix(&root) else {
            continue;
        };
        let relative_path = relative.to_string_lossy().replace('\\', "/");
        let is_binary = bytes.contains(&0);
        let language = if is_binary {
            None
        } else {
            detect_language(&relative_path)
        };

        let file_hash = sha256_hex(&bytes);
        files.push(ProjectFileInfo {
            relative_path: relative_path.clone(),
            language: language.map(str::to_owned),
            file_hash: file_hash.clone(),
            size: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
            is_binary,
        });
        if is_binary {
            continue;
        }

        let text = String::from_utf8_lossy(&bytes).into_owned();
        let file_node_id = UcmNodeId(format!("file:{relative_path}"));
        let line_count = u32::try_from(text.lines().count().max(1)).unwrap_or(u32::MAX);
        ucm.nodes.push(UcmNode {
            id: file_node_id.clone(),
            kind: UcmNodeKind::File,
            name: relative_path.clone(),
            qualified_name: None,
            file: relative_path.clone(),
            start_line: 1,
            start_column: 1,
            end_line: line_count,
            end_column: 1,
            language: language.unwrap_or("text").to_owned(),
            origin: UcmOrigin::Text,
            confidence: UcmConfidence::Syntactic,
            attributes: Default::default(),
        });

        if let Some(language) = language {
            let source = SourceFile {
                relative_path: &relative_path,
                language,
                text: &text,
                file_hash: &file_hash,
            };
            if provider.supports(&source)
                && let Ok(output) = provider.extract(&source)
            {
                for edge in output.edges {
                    ucm.edges.push(edge);
                }
                for node in &output.nodes {
                    ucm.edges.push(UcmEdge {
                        from: file_node_id.clone(),
                        to: node.id.clone(),
                        kind: UcmEdgeKind::Contains,
                        origin: UcmOrigin::Grammar,
                        confidence: UcmConfidence::Syntactic,
                        attributes: Default::default(),
                    });
                }
                ucm.nodes.extend(output.nodes);
            }
        }
    }

    files.sort_by(|left, right| left.relative_path.cmp(&right.relative_path));
    Ok(ProjectFiles { root, files, ucm })
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
