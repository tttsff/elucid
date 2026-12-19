use engine_ucm::UcmGraph;
use percent_encoding::percent_decode_str;
use std::path::{Component, Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFileInfo {
    pub relative_path: String,
    pub language: Option<String>,
    pub file_hash: String,
    pub size: u64,
    pub is_binary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFiles {
    pub root: PathBuf,
    pub files: Vec<ProjectFileInfo>,
    pub ucm: UcmGraph,
}

impl ProjectFiles {
    pub fn find_exact(&self, relative_path: &str) -> Option<&ProjectFileInfo> {
        let candidate = normalize_relative_path(relative_path, false)?;
        self.files
            .iter()
            .find(|file| file.relative_path == candidate)
    }

    pub fn match_source_path(&self, source_path: &str) -> Option<&ProjectFileInfo> {
        let without_query = source_path.split(['?', '#']).next()?;
        let decoded = percent_decode_str(without_query).decode_utf8_lossy();
        let source = Path::new(decoded.as_ref());
        let is_absolute = source.is_absolute();
        let candidate = if is_absolute {
            if let Ok(relative) = source.strip_prefix(&self.root) {
                normalize_relative_path(&relative.to_string_lossy(), false)?
            } else {
                normalize_relative_path(decoded.as_ref(), true)?
            }
        } else {
            normalize_relative_path(decoded.as_ref(), true)?
        };

        let mut candidates = vec![candidate];
        if !is_absolute {
            // Toolchains in a monorepo may report paths relative to the repo
            // root (e.g. `packages/api/server.mjs` while the project root is
            // `packages/api`). Only relative paths get this prefix-stripping;
            // absolute paths must be under the actual project root.
            candidates.extend(self.root_suffix_candidates(&candidates[0]));
        }
        candidates.sort();
        candidates.dedup();

        let mut matches = self.files.iter().filter(|file| {
            candidates.iter().any(|candidate| {
                file.relative_path == *candidate
                    || file.relative_path.ends_with(&format!("/{candidate}"))
            })
        });
        let first = matches.next()?;
        if matches.next().is_some() {
            None
        } else {
            Some(first)
        }
    }

    fn root_suffix_candidates(&self, candidate: &str) -> Vec<String> {
        let root_parts: Vec<String> = self
            .root
            .components()
            .filter_map(|component| match component {
                Component::Normal(value) => Some(value.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect();
        let source_parts: Vec<&str> = candidate.split('/').collect();
        let mut variants = Vec::new();
        for prefix_len in 1..=root_parts.len() {
            if source_parts.len() <= prefix_len {
                continue;
            }
            let root_suffix_start = root_parts.len() - prefix_len;
            if source_parts[..prefix_len]
                .iter()
                .zip(root_parts[root_suffix_start..].iter())
                .all(|(source, root)| *source == root)
            {
                variants.push(source_parts[prefix_len..].join("/"));
            }
        }
        variants
    }
}

#[derive(Debug, Error)]
pub enum CodeError {
    #[error("project i/o failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("language provider failed: {0}")]
    Provider(#[from] engine_languages::ProviderError),
    #[error("project path is not a directory: {0:?}")]
    NotDirectory(PathBuf),
}

fn normalize_relative_path(path: &str, strip_leading_parents: bool) -> Option<String> {
    let normalized = path.replace('\\', "/");
    let mut segments = Vec::new();
    let mut at_start = true;

    for segment in normalized.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            if strip_leading_parents && at_start {
                continue;
            }
            return None;
        }
        at_start = false;
        segments.push(segment);
    }

    if segments.is_empty() {
        None
    } else {
        Some(segments.join("/"))
    }
}
