//! Read validated content sources for search-document construction and other
//! post-scan derivations.

use crate::CodeError;
use crate::accounting::{binary_reason, decode_text};
use crate::inventory::{ProjectFileInfo, ProjectFiles};
use crate::scan::{SecureRoot, sha256_hex};
use std::fmt;
use std::io::Read;
use std::path::Path;

/// Decoded content of one accounted, content-eligible project file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedSource {
    pub relative_path: String,
    pub language: Option<String>,
    pub text: String,
}

/// A content file that passed scanning but could not be used for a derived
/// index (search chunks, LSP) at commit time. These are recorded instead of
/// silently disappearing from the derived index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceReadDiagnostic {
    pub relative_path: String,
    pub message: String,
}

/// Outcome of reading all content files for a post-scan derivation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceReadReport {
    pub sources: Vec<IndexedSource>,
    pub diagnostics: Vec<SourceReadDiagnostic>,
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
    Ok(read_indexed_sources_detailed(project)?.sources)
}

/// Detailed form of [`read_indexed_sources`] for diagnostics. Every content
/// file that cannot be read from the scan snapshot produces a diagnostic; the
/// remaining files are still returned.
pub fn read_indexed_sources_detailed(
    project: &ProjectFiles,
) -> Result<SourceReadReport, CodeError> {
    let secure_root = SecureRoot::open(&project.root)?;
    let mut sources = Vec::new();
    let mut diagnostics = Vec::new();
    for file in &project.files {
        if !file.is_content() {
            continue;
        }
        match read_validated_source_detailed(&secure_root, file) {
            Ok(validated) => sources.push(validated.source),
            Err(failure) => diagnostics.push(SourceReadDiagnostic {
                relative_path: file.relative_path.clone(),
                message: failure.to_string(),
            }),
        }
    }
    Ok(SourceReadReport {
        sources,
        diagnostics,
    })
}

pub(crate) fn read_validated_source(
    secure_root: &SecureRoot,
    file: &ProjectFileInfo,
) -> Option<ValidatedSource> {
    read_validated_source_detailed(secure_root, file).ok()
}

#[derive(Debug)]
enum ReadFailure {
    NotContent,
    MissingSnapshotMetadata,
    Open(std::io::Error),
    SizeChanged { expected: u64, found: u64 },
    Read(std::io::Error),
    Binary,
    HashChanged,
    EncodingChanged,
    DecodeErrors,
}

impl fmt::Display for ReadFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotContent => write!(formatter, "file is not a content file"),
            Self::MissingSnapshotMetadata => {
                write!(
                    formatter,
                    "scan snapshot has no hash or encoding for this file"
                )
            }
            Self::Open(error) => write!(formatter, "open failed: {error}"),
            Self::SizeChanged { expected, found } => write!(
                formatter,
                "size changed since scan (expected {expected}, found {found})"
            ),
            Self::Read(error) => write!(formatter, "read failed: {error}"),
            Self::Binary => write!(formatter, "file is binary at read time"),
            Self::HashChanged => write!(formatter, "content hash changed since scan"),
            Self::EncodingChanged => write!(formatter, "text encoding changed since scan"),
            Self::DecodeErrors => write!(formatter, "decoded text contains replacement errors"),
        }
    }
}

fn read_validated_source_detailed(
    secure_root: &SecureRoot,
    file: &ProjectFileInfo,
) -> Result<ValidatedSource, ReadFailure> {
    if !file.is_content() {
        return Err(ReadFailure::NotContent);
    }
    let file_hash = file
        .file_hash
        .as_deref()
        .ok_or(ReadFailure::MissingSnapshotMetadata)?;
    let encoding = file
        .encoding
        .as_deref()
        .ok_or(ReadFailure::MissingSnapshotMetadata)?;
    let mut handle = secure_root
        .open_file(Path::new(&file.relative_path))
        .map_err(ReadFailure::Open)?;
    let metadata = handle.metadata().map_err(ReadFailure::Open)?;
    if metadata.len() != file.size {
        return Err(ReadFailure::SizeChanged {
            expected: file.size,
            found: metadata.len(),
        });
    }
    let mut bytes = Vec::new();
    handle
        .by_ref()
        .take(file.size.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(ReadFailure::Read)?;
    if bytes.len() as u64 != file.size {
        return Err(ReadFailure::SizeChanged {
            expected: file.size,
            found: bytes.len() as u64,
        });
    }
    if binary_reason(&bytes).is_some() {
        return Err(ReadFailure::Binary);
    }
    if sha256_hex(&bytes) != file_hash {
        return Err(ReadFailure::HashChanged);
    }
    let decoded = decode_text(&bytes);
    if decoded.encoding != encoding {
        return Err(ReadFailure::EncodingChanged);
    }
    if decoded.had_errors {
        return Err(ReadFailure::DecodeErrors);
    }
    Ok(ValidatedSource {
        source: IndexedSource {
            relative_path: file.relative_path.clone(),
            language: file.language.clone(),
            text: decoded.text,
        },
        file_hash: file_hash.to_owned(),
    })
}
