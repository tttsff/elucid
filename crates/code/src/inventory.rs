use engine_ucm::UcmGraph;
use percent_encoding::percent_decode_str;
use std::path::PathBuf;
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
        let candidate = normalize_relative_path(decoded.as_ref(), true)?;
        let suffix = format!("/{candidate}");

        let mut matches = self.files.iter().filter(|file| {
            file.relative_path == candidate || file.relative_path.ends_with(&suffix)
        });
        let first = matches.next()?;
        if matches.next().is_some() {
            None
        } else {
            Some(first)
        }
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
