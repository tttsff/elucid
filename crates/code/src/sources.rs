//! Read validated content sources for search-document construction and other
//! post-scan derivations.

use crate::CodeError;
use crate::accounting::{binary_reason, decode_text};
use crate::inventory::{ProjectFileInfo, ProjectFiles};
use crate::scan::{SecureRoot, sha256_hex};
use std::io::Read;
use std::path::Path;

/// Decoded content of one accounted, content-eligible project file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedSource {
    pub relative_path: String,
    pub language: Option<String>,
    pub text: String,
}

/// Internal form that also carries the hash the scan recorded, for callers
/// such as the LSP provider that need the same provenance.
pub(crate) struct ValidatedSource {
    pub(crate) source: IndexedSource,
    pub(crate) file_hash: String,
}

/// Read every content file through the descriptor-relative secure root.
///
/// Excluded/catalogued/error records, unreadable files and files whose size,
/// hash, binary detection or encoding no longer match the scan snapshot are
/// skipped. A changed file will be picked up by the next index/scan job.
pub fn read_indexed_sources(project: &ProjectFiles) -> Result<Vec<IndexedSource>, CodeError> {
    let secure_root = SecureRoot::open(&project.root)?;
    Ok(project
        .files
        .iter()
        .filter_map(|file| read_validated_source(&secure_root, file))
        .map(|validated| validated.source)
        .collect())
}

pub(crate) fn read_validated_source(
    secure_root: &SecureRoot,
    file: &ProjectFileInfo,
) -> Option<ValidatedSource> {
    if !file.is_content() {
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
    Some(ValidatedSource {
        source: IndexedSource {
            relative_path: file.relative_path.clone(),
            language: file.language.clone(),
            text: decoded.text,
        },
        file_hash: file_hash.to_owned(),
    })
}
