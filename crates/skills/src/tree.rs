use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::delivery::ResourceSummaryEntry;
use crate::manifest::{ManifestFile, SkillManifest, sha256_hex};
use crate::{MAX_RESOURCE_TEXT_BYTES, MAX_TREE_BYTES, MAX_TREE_DEPTH, MAX_TREE_FILES};

const VALIDATION_CHUNK_BYTES: usize = 64 * 1024;

/// Directory/file names excluded from manifests, trust digests and exports.
pub const DEFAULT_EXCLUDED_NAMES: &[&str] = &[".git", ".hg", ".svn", "node_modules", "target"];

/// Reserved prefix for crash-residue temporary files and folders. Names with
/// this prefix are never included in manifests, trust digests or exports.
pub const RESERVED_TEMP_PREFIX: &str = ".elucid-";

fn is_reserved_temp(name: &str) -> bool {
    name.starts_with(RESERVED_TEMP_PREFIX)
}

/// Tree-scan options.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScanOptions {
    /// Extra names to exclude at any depth.
    pub extra_excluded_names: Vec<String>,
    /// Extra manifest-relative paths (files or directories) to exclude.
    pub extra_excluded_paths: Vec<String>,
}

/// Classification of a regular file found in a skill tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind {
    /// Fully UTF-8-valid, NUL-free text within the 1 MiB readable-resource limit.
    Text,
    /// Binary, invalid UTF-8, NUL-containing, or otherwise not text.
    Binary,
    /// Fully UTF-8-valid, NUL-free text over the 1 MiB readable limit; listed
    /// but not readable.
    TextTooLarge,
}

impl ResourceKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Binary => "binary",
            Self::TextTooLarge => "text too large",
        }
    }

    pub const fn is_readable_text(self) -> bool {
        matches!(self, Self::Text)
    }
}

/// One file in a scanned skill tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeFile {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub kind: ResourceKind,
}

impl TreeFile {
    pub fn manifest_file(&self) -> ManifestFile {
        ManifestFile {
            path: self.path.clone(),
            size: self.size,
            sha256: self.sha256.clone(),
        }
    }
}

/// A scanned skill-tree snapshot with its manifest and file classifications.
///
/// The manifest binds the exact scanned bytes and canonical base. Use the
/// manifest-bound readers on this snapshot so activation reads the same bytes
/// that were pinned; a manifest or key alone is not a lookup identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillTree {
    /// Canonical base directory after resolving a top-level directory symlink.
    pub base: PathBuf,
    /// Selected skill file: `SKILL.md` or the lowercase fallback `skill.md`.
    pub skill_file: String,
    /// All included files, sorted by manifest-relative path.
    pub files: Vec<TreeFile>,
    /// Content-bound manifest for the same files and canonical base.
    pub manifest: SkillManifest,
}

impl SkillTree {
    /// The selected skill file entry.
    pub fn skill_md(&self) -> Option<&TreeFile> {
        self.files.iter().find(|file| file.path == self.skill_file)
    }

    /// Resource files excluding the selected skill file.
    pub fn resources(&self) -> impl Iterator<Item = &TreeFile> {
        self.files
            .iter()
            .filter(|file| file.path != self.skill_file)
    }

    /// Find a file by exact manifest-relative path.
    pub fn find(&self, path: &str) -> Option<&TreeFile> {
        self.files.iter().find(|file| file.path == path)
    }

    /// Resource-summary inputs for activation, excluding the skill file.
    pub fn resource_summary_entries(&self) -> Vec<ResourceSummaryEntry> {
        self.resources().map(ResourceSummaryEntry::from).collect()
    }

    /// Read and verify the selected skill file against this tree's manifest.
    pub fn read_skill_file(&self) -> Result<VerifiedFile, TreeError> {
        let expected = self
            .skill_md()
            .ok_or_else(|| TreeError::new(TreeErrorKind::MissingSkillFile, None))?
            .manifest_file();
        read_verified_file(&self.base, &self.skill_file, Some(&expected))
    }

    /// Read and verify a manifest resource as text.
    ///
    /// Paths not present in this tree's manifest are refused. Binary or
    /// over-1-MiB text files are refused without exposing content.
    pub fn read_resource(&self, relative: &str) -> Result<TextResource, TreeError> {
        let expected = self
            .find(relative)
            .ok_or_else(|| TreeError::at(TreeErrorKind::ResourceNotFound, relative))?
            .manifest_file();
        read_text_resource(&self.base, relative, Some(&expected))
    }
}

/// A content-bearing text resource read that passed path, confinement and size checks.
///
/// This is not a value-free diagnostic; do not log or persist it wholesale.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextResource {
    pub path: String,
    pub text: String,
    pub size: u64,
    pub sha256: String,
    pub kind: ResourceKind,
}

/// A content-bearing file read with optional manifest verification.
///
/// The bytes may be binary; do not serve them as text or log this value wholesale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedFile {
    pub path: String,
    pub bytes: Vec<u8>,
    pub size: u64,
    pub sha256: String,
    pub kind: ResourceKind,
}

/// Tree-scan and resource-read error kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreeErrorKind {
    BaseUnavailable,
    NotADirectory,
    MissingSkillFile,
    NonUtf8Path,
    UnsafePath,
    InteriorSymlink,
    NotRegularFile,
    TooManyFiles,
    TreeTooLarge,
    TreeTooDeep,
    ReadFailed,
    InvalidRelativePath,
    ResourceNotFound,
    BinaryNotReadable,
    ResourceTooLarge,
    ContentChanged,
    ManifestPathMismatch,
}

/// A value-free tree error with an optional manifest-relative path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeError {
    pub kind: TreeErrorKind,
    pub path: Option<String>,
}

impl TreeError {
    pub fn new(kind: TreeErrorKind, path: Option<String>) -> Self {
        Self { kind, path }
    }

    pub fn at(kind: TreeErrorKind, path: impl Into<String>) -> Self {
        Self {
            kind,
            path: Some(path.into()),
        }
    }
}

impl fmt::Display for TreeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.path {
            Some(path) => write!(formatter, "{:?} at {:?}", self.kind, path),
            None => write!(formatter, "{:?}", self.kind),
        }
    }
}

impl std::error::Error for TreeError {}

/// Validate a manifest-relative resource path.
///
/// Absolute paths, `..`, `.` segments, empty segments, backslashes, drive-like
/// colons and control characters are rejected.
pub fn validate_relative_path(relative: &str) -> Result<(), TreeError> {
    if is_safe_relative_path(relative) {
        Ok(())
    } else {
        Err(TreeError::at(TreeErrorKind::InvalidRelativePath, relative))
    }
}

/// Resolve a manifest-relative resource path without following symlinks.
pub fn resolve_resource(base: &Path, relative: &str) -> Result<PathBuf, TreeError> {
    validate_relative_path(relative)?;
    let base = canonical_directory(base)?;
    resolve_regular_file(&base, relative)
}

/// Classify a regular file as text, binary or too-large text.
///
/// Text classification requires strict UTF-8 validity over the entire file plus
/// no NUL bytes. Files over 1 MiB are `TextTooLarge` only after full validation;
/// large reads in [`read_text_resource`] validate in bounded chunks instead of
/// treating an unvalidated prefix as text.
pub fn classify_resource(bytes: &[u8]) -> ResourceKind {
    if bytes.contains(&0) || std::str::from_utf8(bytes).is_err() {
        ResourceKind::Binary
    } else if bytes.len() as u64 > MAX_RESOURCE_TEXT_BYTES {
        ResourceKind::TextTooLarge
    } else {
        ResourceKind::Text
    }
}

/// Scan a skill directory into a sorted, content-bound tree.
///
/// The base directory itself may be a top-level symlink and is resolved before
/// scanning. Any symlink inside the tree, any special file, any non-UTF-8 name
/// and any escaping/unsafe path is rejected.
pub fn scan_skill_tree(base: &Path, options: &ScanOptions) -> Result<SkillTree, TreeError> {
    let base = canonical_directory(base)?;
    let canonical_base = base
        .to_str()
        .ok_or_else(|| TreeError::new(TreeErrorKind::NonUtf8Path, None))?
        .to_owned();

    let mut excluded_names: BTreeSet<String> = DEFAULT_EXCLUDED_NAMES
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    excluded_names.extend(options.extra_excluded_names.iter().cloned());
    let extra_excluded_paths: Vec<&str> = options
        .extra_excluded_paths
        .iter()
        .map(String::as_str)
        .filter(|path| is_safe_relative_path(path))
        .collect();

    let mut raw_files = Vec::new();
    let mut total_size = 0u64;
    walk_directory(
        &base,
        "",
        0,
        &excluded_names,
        &extra_excluded_paths,
        &mut raw_files,
        &mut total_size,
    )?;

    let mut files = Vec::with_capacity(raw_files.len());
    let mut actual_total = 0u64;
    for raw in raw_files {
        let bytes = fs::read(&raw.absolute).map_err(|error| scan_error(&raw.relative, error))?;
        let size = bytes.len() as u64;
        actual_total = actual_total
            .checked_add(size)
            .ok_or_else(|| TreeError::at(TreeErrorKind::TreeTooLarge, raw.relative.clone()))?;
        if actual_total > MAX_TREE_BYTES {
            return Err(TreeError::at(TreeErrorKind::TreeTooLarge, raw.relative));
        }
        let sha256 = sha256_hex(&bytes);
        let kind = classify_resource(&bytes);
        files.push(TreeFile {
            path: raw.relative,
            size,
            sha256,
            kind,
        });
    }
    files.sort_by(|left, right| left.path.cmp(&right.path));

    let skill_file = if files.iter().any(|file| file.path == "SKILL.md") {
        "SKILL.md".to_owned()
    } else if files.iter().any(|file| file.path == "skill.md") {
        "skill.md".to_owned()
    } else {
        return Err(TreeError::new(TreeErrorKind::MissingSkillFile, None));
    };

    let manifest = SkillManifest::new(
        canonical_base,
        files.iter().map(TreeFile::manifest_file).collect(),
    );

    Ok(SkillTree {
        base,
        skill_file,
        files,
        manifest,
    })
}

/// Read a text resource within the 1 MiB limit and classify it.
///
/// Binary and too-large resources return an error without exposing content.
/// Files over 1 MiB are fully UTF-8 validated in bounded chunks before returning
/// `ResourceTooLarge`, so an invalid or NUL-containing large file is classified
/// as binary. When `expected` is supplied, the path, size and SHA-256 are
/// verified from the same bytes that are decoded.
pub fn read_text_resource(
    base: &Path,
    relative: &str,
    expected: Option<&ManifestFile>,
) -> Result<TextResource, TreeError> {
    validate_relative_path(relative)?;
    let base = canonical_directory(base)?;
    let path = resolve_regular_file(&base, relative)?;
    let metadata = fs::symlink_metadata(&path).map_err(|error| resource_error(relative, error))?;
    let metadata_size = metadata.len();

    if let Some(expected) = expected {
        if expected.path != relative {
            return Err(TreeError::at(TreeErrorKind::ManifestPathMismatch, relative));
        }
        if expected.size != metadata_size {
            return Err(TreeError::at(TreeErrorKind::ContentChanged, relative));
        }
    }

    if metadata_size > MAX_RESOURCE_TEXT_BYTES {
        let mut file = fs::File::open(&path).map_err(|error| resource_error(relative, error))?;
        if valid_utf8_stream(&mut file).map_err(|error| resource_error(relative, error))? {
            return Err(TreeError::at(TreeErrorKind::ResourceTooLarge, relative));
        }
        return Err(TreeError::at(TreeErrorKind::BinaryNotReadable, relative));
    }

    let bytes = fs::read(&path).map_err(|error| resource_error(relative, error))?;
    let size = bytes.len() as u64;
    let sha256 = sha256_hex(&bytes);
    if let Some(expected) = expected
        && (expected.size != size || expected.sha256 != sha256)
    {
        return Err(TreeError::at(TreeErrorKind::ContentChanged, relative));
    }

    match classify_resource(&bytes) {
        ResourceKind::Text => {
            let text = String::from_utf8(bytes)
                .map_err(|_| TreeError::at(TreeErrorKind::BinaryNotReadable, relative))?;
            Ok(TextResource {
                path: relative.to_owned(),
                text,
                size,
                sha256,
                kind: ResourceKind::Text,
            })
        }
        ResourceKind::Binary => Err(TreeError::at(TreeErrorKind::BinaryNotReadable, relative)),
        ResourceKind::TextTooLarge => Err(TreeError::at(TreeErrorKind::ResourceTooLarge, relative)),
    }
}

/// Read a file once and optionally verify it against a manifest entry.
///
/// This is intended for the skill file and requested resources; a binary file's
/// bytes are returned for hash/digest work but must not be served as text.
pub fn read_verified_file(
    base: &Path,
    relative: &str,
    expected: Option<&ManifestFile>,
) -> Result<VerifiedFile, TreeError> {
    validate_relative_path(relative)?;
    let base = canonical_directory(base)?;
    let path = resolve_regular_file(&base, relative)?;
    let metadata = fs::symlink_metadata(&path).map_err(|error| resource_error(relative, error))?;
    if metadata.len() > MAX_TREE_BYTES {
        return Err(TreeError::at(TreeErrorKind::TreeTooLarge, relative));
    }

    let bytes = fs::read(&path).map_err(|error| resource_error(relative, error))?;
    let size = bytes.len() as u64;
    if size > MAX_TREE_BYTES {
        return Err(TreeError::at(TreeErrorKind::TreeTooLarge, relative));
    }
    let sha256 = sha256_hex(&bytes);
    if let Some(expected) = expected {
        if expected.path != relative {
            return Err(TreeError::at(TreeErrorKind::ManifestPathMismatch, relative));
        }
        if expected.size != size || expected.sha256 != sha256 {
            return Err(TreeError::at(TreeErrorKind::ContentChanged, relative));
        }
    }
    let kind = classify_resource(&bytes);
    Ok(VerifiedFile {
        path: relative.to_owned(),
        bytes,
        size,
        sha256,
        kind,
    })
}

struct RawFile {
    relative: String,
    absolute: PathBuf,
}

fn walk_directory(
    directory: &Path,
    prefix: &str,
    depth: usize,
    excluded_names: &BTreeSet<String>,
    extra_excluded_paths: &[&str],
    files: &mut Vec<RawFile>,
    total_size: &mut u64,
) -> Result<(), TreeError> {
    let read_dir = fs::read_dir(directory).map_err(|_error| {
        TreeError::new(
            TreeErrorKind::ReadFailed,
            (!prefix.is_empty()).then(|| prefix.to_owned()),
        )
    })?;
    let mut entries = Vec::new();
    for entry in read_dir {
        let entry = entry.map_err(|_error| {
            TreeError::new(
                TreeErrorKind::ReadFailed,
                (!prefix.is_empty()).then(|| prefix.to_owned()),
            )
        })?;
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            let lossy = file_name.to_string_lossy();
            return Err(TreeError::at(
                TreeErrorKind::NonUtf8Path,
                join_relative(prefix, &lossy),
            ));
        };
        entries.push((name.to_owned(), entry.path()));
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));

    for (name, absolute) in entries {
        let relative = join_relative(prefix, &name);
        if excluded_names.contains(&name)
            || is_reserved_temp(&name)
            || is_extra_excluded(&relative, extra_excluded_paths)
        {
            continue;
        }
        if !is_safe_relative_path(&relative) {
            return Err(TreeError::at(TreeErrorKind::UnsafePath, relative));
        }
        let metadata =
            fs::symlink_metadata(&absolute).map_err(|error| scan_error(&relative, error))?;
        let file_type = metadata.file_type();
        if file_type.is_symlink() {
            return Err(TreeError::at(TreeErrorKind::InteriorSymlink, relative));
        }
        if file_type.is_dir() {
            if depth + 1 > MAX_TREE_DEPTH {
                return Err(TreeError::at(TreeErrorKind::TreeTooDeep, relative));
            }
            walk_directory(
                &absolute,
                &relative,
                depth + 1,
                excluded_names,
                extra_excluded_paths,
                files,
                total_size,
            )?;
        } else if file_type.is_file() {
            if files.len() + 1 > MAX_TREE_FILES {
                return Err(TreeError::at(TreeErrorKind::TooManyFiles, relative));
            }
            let updated = total_size
                .checked_add(metadata.len())
                .ok_or_else(|| TreeError::at(TreeErrorKind::TreeTooLarge, relative.clone()))?;
            if updated > MAX_TREE_BYTES {
                return Err(TreeError::at(TreeErrorKind::TreeTooLarge, relative));
            }
            *total_size = updated;
            files.push(RawFile { relative, absolute });
        } else {
            return Err(TreeError::at(TreeErrorKind::NotRegularFile, relative));
        }
    }

    Ok(())
}

fn canonical_directory(base: &Path) -> Result<PathBuf, TreeError> {
    let canonical =
        fs::canonicalize(base).map_err(|_| TreeError::new(TreeErrorKind::BaseUnavailable, None))?;
    let metadata = fs::metadata(&canonical)
        .map_err(|_| TreeError::new(TreeErrorKind::BaseUnavailable, None))?;
    if metadata.is_dir() {
        Ok(canonical)
    } else {
        Err(TreeError::new(TreeErrorKind::NotADirectory, None))
    }
}

fn resolve_regular_file(base: &Path, relative: &str) -> Result<PathBuf, TreeError> {
    let segments: Vec<&str> = relative.split('/').collect();
    let mut current = base.to_path_buf();
    for (index, segment) in segments.iter().enumerate() {
        current.push(segment);
        let metadata =
            fs::symlink_metadata(&current).map_err(|error| resource_error(relative, error))?;
        let file_type = metadata.file_type();
        if file_type.is_symlink() {
            return Err(TreeError::at(TreeErrorKind::InteriorSymlink, relative));
        }
        let is_last = index + 1 == segments.len();
        if is_last {
            if !file_type.is_file() {
                return Err(TreeError::at(TreeErrorKind::NotRegularFile, relative));
            }
        } else if !file_type.is_dir() {
            return Err(TreeError::at(TreeErrorKind::NotRegularFile, relative));
        }
    }
    if !current.starts_with(base) {
        return Err(TreeError::at(TreeErrorKind::UnsafePath, relative));
    }
    Ok(current)
}

fn resource_error(path: &str, error: io::Error) -> TreeError {
    let kind = if error.kind() == io::ErrorKind::NotFound {
        TreeErrorKind::ResourceNotFound
    } else {
        TreeErrorKind::ReadFailed
    };
    TreeError::at(kind, path)
}

fn scan_error(path: &str, _error: io::Error) -> TreeError {
    TreeError::at(TreeErrorKind::ReadFailed, path)
}

fn valid_utf8_stream<R: Read>(mut reader: R) -> io::Result<bool> {
    let mut pending = Vec::new();
    let mut buffer = vec![0u8; VALIDATION_CHUNK_BYTES];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        let chunk = &buffer[..read];
        if chunk.contains(&0) {
            return Ok(false);
        }
        let mut data = Vec::with_capacity(pending.len() + chunk.len());
        data.extend_from_slice(&pending);
        data.extend_from_slice(chunk);
        match std::str::from_utf8(&data) {
            Ok(_) => pending.clear(),
            Err(error) => {
                if error.error_len().is_some() {
                    return Ok(false);
                }
                let valid_up_to = error.valid_up_to();
                pending.clear();
                pending.extend_from_slice(&data[valid_up_to..]);
            }
        }
    }
    Ok(pending.is_empty())
}

fn join_relative(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}/{name}")
    }
}

fn is_extra_excluded(path: &str, extra_excluded_paths: &[&str]) -> bool {
    extra_excluded_paths.iter().any(|excluded| {
        path == *excluded
            || path
                .strip_prefix(excluded)
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

fn is_safe_relative_path(path: &str) -> bool {
    if path.is_empty()
        || path.starts_with('/')
        || path.ends_with('/')
        || path.contains('\\')
        || path.contains(':')
        || path
            .chars()
            .any(|character| character.is_control() || matches!(character, '\u{2028}' | '\u{2029}'))
    {
        return false;
    }
    let mut any = false;
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return false;
        }
        any = true;
    }
    if !any {
        return false;
    }
    let mut components = Path::new(path).components();
    components.all(|component| matches!(component, Component::Normal(_)))
}
