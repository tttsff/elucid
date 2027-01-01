//! Read-only project accounting, provider assembly and deterministic UCM resolution.

use crate::EDITOR_SCRATCH_PREFIX;
use crate::accounting::{
    DEFAULT_MAX_TEXT_BYTES, FileReason, FileReasonCode, FileState, binary_reason,
    catalogued_reason, decode_text,
};
use crate::inventory::{CodeError, ProjectFileInfo, ProjectFiles, ScanError};
use engine_languages::lsp::LspManager;
use engine_languages::{
    ProviderFailure, ProviderInfo, ProviderReference, ProviderRegistry, ProviderRun, SourceFile,
    detect_language, detect_language_with_content,
};
use engine_ucm::{
    UcmConfidence, UcmEdge, UcmEdgeKind, UcmGraph, UcmNode, UcmNodeId, UcmNodeKind, UcmOrigin,
};
use ignore::WalkBuilder;
use percent_encoding::{NON_ALPHANUMERIC, percent_encode};
#[cfg(unix)]
use rustix::fs::{CWD, Mode, OFlags, openat};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

const VENDOR_DIRECTORIES: &[&str] = &[
    "node_modules",
    "bower_components",
    "vendor",
    "site-packages",
    "__pycache__",
    ".venv",
    "venv",
    ".tox",
    ".mypy_cache",
    ".pytest_cache",
    ".ruff_cache",
    "target",
    "build",
    "dist",
    "out",
    "coverage",
    ".next",
    ".nuxt",
    ".cache",
    ".gradle",
    ".terraform",
    "Pods",
];

/// Policy for one project scan.
///
/// `include_excluded` makes VCS/vendor/user-excluded files content-eligible as
/// well; when it is false, explicit `user_excluded` entries take precedence over
/// VCS and built-in vendor exclusions. Every excluded file remains catalogued.
/// `excluded_roots` are canonicalized and pruned entirely (for example, the
/// application's own data directory); they are never accounted even when
/// `include_excluded` is true.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanPolicy {
    pub include_excluded: bool,
    pub max_text_bytes: u64,
    pub user_excluded: BTreeSet<String>,
    pub excluded_roots: Vec<PathBuf>,
}

impl Default for ScanPolicy {
    fn default() -> Self {
        Self {
            include_excluded: false,
            max_text_bytes: DEFAULT_MAX_TEXT_BYTES,
            user_excluded: BTreeSet::new(),
            excluded_roots: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanStage {
    Discovering,
    Extracting,
    Resolving,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub stage: ScanStage,
    pub completed: usize,
    pub total: usize,
}

pub trait ScanObserver: Send + Sync {
    fn progress(&self, progress: ScanProgress);
    fn cancelled(&self) -> bool {
        false
    }
}

struct NoopObserver;

impl ScanObserver for NoopObserver {
    fn progress(&self, _progress: ScanProgress) {}
}

/// In-memory cache of raw provider extractions for one project's repeated scans.
#[derive(Default)]
pub struct ScanCache {
    entries: BTreeMap<String, CachedExtraction>,
}

struct CachedExtraction {
    file_hash: String,
    provider_language: String,
    registry_key: String,
    outputs: Vec<(ProviderInfo, engine_languages::ProviderOutput)>,
    failures: Vec<ProviderFailure>,
}

/// Scan `root` under `policy`, returning the full file accounting and normalized UCM.
pub fn scan_project(root: &Path, policy: &ScanPolicy) -> Result<ProjectFiles, CodeError> {
    let registry = ProviderRegistry::new()?;
    scan_project_with_registry(root, policy, &registry)
}

/// Scan `root` while reporting progress and checking cancellation.
pub fn scan_project_with_observer(
    root: &Path,
    policy: &ScanPolicy,
    observer: &dyn ScanObserver,
) -> Result<ProjectFiles, CodeError> {
    let registry = ProviderRegistry::new()?;
    let mut cache = ScanCache::default();
    scan_project_with_registry_cached(root, policy, &registry, observer, &mut cache)
}

/// Scan `root` while reusing unchanged provider extractions from `cache`.
pub fn scan_project_cached(
    root: &Path,
    policy: &ScanPolicy,
    observer: &dyn ScanObserver,
    cache: &mut ScanCache,
) -> Result<ProjectFiles, CodeError> {
    let registry = ProviderRegistry::new()?;
    scan_project_with_registry_cached(root, policy, &registry, observer, cache)
}

/// Scan and merge optional LSP contributions when a manager is supplied.
///
/// Passing `None` is equivalent to the existing cached scan. LSP source reads
/// repeat the secure descriptor-relative read and skip changed, unreadable,
/// binary or non-content files; failures never alter the file inventory.
pub fn scan_project_cached_with_lsp(
    root: &Path,
    policy: &ScanPolicy,
    observer: &dyn ScanObserver,
    cache: &mut ScanCache,
    lsp_manager: Option<&LspManager>,
) -> Result<ProjectFiles, CodeError> {
    let registry = ProviderRegistry::new()?;
    scan_project_with_registry_cached_with_lsp(
        root,
        policy,
        &registry,
        observer,
        cache,
        lsp_manager,
    )
}

pub(crate) fn scan_project_with_registry(
    root: &Path,
    policy: &ScanPolicy,
    registry: &ProviderRegistry,
) -> Result<ProjectFiles, CodeError> {
    let mut cache = ScanCache::default();
    scan_project_with_registry_cached(root, policy, registry, &NoopObserver, &mut cache)
}

fn scan_project_with_registry_cached(
    root: &Path,
    policy: &ScanPolicy,
    registry: &ProviderRegistry,
    observer: &dyn ScanObserver,
    cache: &mut ScanCache,
) -> Result<ProjectFiles, CodeError> {
    scan_project_with_registry_cached_with_lsp(root, policy, registry, observer, cache, None)
}

fn scan_project_with_registry_cached_with_lsp(
    root: &Path,
    policy: &ScanPolicy,
    registry: &ProviderRegistry,
    observer: &dyn ScanObserver,
    cache: &mut ScanCache,
    lsp_manager: Option<&LspManager>,
) -> Result<ProjectFiles, CodeError> {
    let root = root.canonicalize()?;
    if !root.is_dir() {
        return Err(CodeError::NotDirectory(root));
    }
    let excluded_roots = canonical_excluded_roots(&root, policy);
    let secure_root = SecureRoot::open(&root)?;
    let mut provider_infos = registry.providers();
    let registry_key = provider_registry_key(&provider_infos);
    let mut cached_paths = BTreeSet::new();
    observer.progress(ScanProgress {
        stage: ScanStage::Discovering,
        completed: 0,
        total: 0,
    });
    if observer.cancelled() {
        return Err(CodeError::Cancelled);
    }
    let (all_files, included_files, walk_errors) = enumerate_files(&root, &excluded_roots);
    let total = all_files.len();
    let mut files = Vec::new();
    let mut errors = walk_errors;
    let mut ucm = UcmGraph::default();
    let mut pending_references = Vec::new();

    for (processed, path) in all_files.into_iter().enumerate() {
        if observer.cancelled() {
            return Err(CodeError::Cancelled);
        }
        observer.progress(ScanProgress {
            stage: ScanStage::Extracting,
            completed: processed,
            total,
        });
        if observer.cancelled() {
            return Err(CodeError::Cancelled);
        }
        let Ok(relative) = path.strip_prefix(&root) else {
            errors.push(ScanError {
                path: None,
                message: format!(
                    "walker returned a path outside the project root: {}",
                    path.display()
                ),
            });
            continue;
        };
        let relative = relative.to_path_buf();
        let display = relative_display(&relative);
        let (relative_path, encoded) = match display {
            RelativeDisplay::Utf8(path) => (path, false),
            RelativeDisplay::NonUtf8(path) => (path, true),
        };
        let path_language = if encoded {
            None
        } else {
            detect_language(&relative_path).map(str::to_owned)
        };
        if encoded {
            files.push(ProjectFileInfo {
                relative_path,
                language: None,
                state: FileState::Error,
                reason: Some(file_reason(
                    FileReasonCode::ReadError,
                    "file name is not valid UTF-8; listed under a percent-encoded synthetic path",
                )),
                size: 0,
                file_hash: None,
                encoding: None,
            });
            continue;
        }

        let file = match secure_root.open_file(&relative) {
            Ok(file) => file,
            Err(error) => {
                files.push(ProjectFileInfo {
                    relative_path,
                    language: path_language,
                    state: FileState::Error,
                    reason: Some(file_reason(FileReasonCode::ReadError, error.to_string())),
                    size: 0,
                    file_hash: None,
                    encoding: None,
                });
                continue;
            }
        };
        let metadata = match file.metadata() {
            Ok(metadata) => metadata,
            Err(error) => {
                files.push(ProjectFileInfo {
                    relative_path,
                    language: path_language,
                    state: FileState::Error,
                    reason: Some(file_reason(FileReasonCode::ReadError, error.to_string())),
                    size: 0,
                    file_hash: None,
                    encoding: None,
                });
                continue;
            }
        };
        if !metadata.is_file() {
            files.push(ProjectFileInfo {
                relative_path,
                language: path_language,
                state: FileState::Error,
                reason: Some(file_reason(
                    FileReasonCode::ReadError,
                    "path is no longer a regular file",
                )),
                size: 0,
                file_hash: None,
                encoding: None,
            });
            continue;
        }
        let size = metadata.len();

        if let Some(reason) = exclusion_reason(&relative_path, &path, &included_files, policy) {
            files.push(ProjectFileInfo {
                relative_path,
                language: path_language,
                state: FileState::Excluded,
                reason: Some(reason),
                size,
                file_hash: None,
                encoding: None,
            });
            continue;
        }

        if let Some(reason) = catalogued_reason(&relative_path, size, policy.max_text_bytes) {
            files.push(ProjectFileInfo {
                relative_path,
                language: path_language,
                state: FileState::Catalogued,
                reason: Some(reason),
                size,
                file_hash: None,
                encoding: None,
            });
            continue;
        }

        let mut file = file;
        let limit = policy.max_text_bytes.saturating_add(1);
        let mut bytes = Vec::new();
        let read_result = {
            let mut limited = (&mut file).take(limit);
            limited.read_to_end(&mut bytes)
        };
        if let Err(error) = read_result {
            files.push(ProjectFileInfo {
                relative_path,
                language: path_language,
                state: FileState::Error,
                reason: Some(file_reason(FileReasonCode::ReadError, error.to_string())),
                size,
                file_hash: None,
                encoding: None,
            });
            continue;
        }
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > policy.max_text_bytes {
            let observed = file
                .metadata()
                .map(|metadata| metadata.len())
                .unwrap_or(limit)
                .max(limit);
            let reason = catalogued_reason(&relative_path, observed, policy.max_text_bytes)
                .unwrap_or_else(|| {
                    file_reason(
                        FileReasonCode::Oversized,
                        format!(
                            "size {observed} exceeds the {} byte text limit",
                            policy.max_text_bytes
                        ),
                    )
                });
            files.push(ProjectFileInfo {
                relative_path,
                language: path_language,
                state: FileState::Catalogued,
                reason: Some(reason),
                size: observed,
                file_hash: None,
                encoding: None,
            });
            continue;
        }
        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let file_hash = sha256_hex(&bytes);

        if let Some(reason) = binary_reason(&bytes) {
            files.push(ProjectFileInfo {
                relative_path,
                language: path_language,
                state: FileState::Catalogued,
                reason: Some(reason),
                size,
                file_hash: Some(file_hash),
                encoding: None,
            });
            continue;
        }

        let decoded = decode_text(&bytes);
        let detected = detect_language_with_content(&relative_path, &decoded.text);
        let language = detected.map(str::to_owned);
        let provider_language = detected.unwrap_or("text");
        let grammar_supported = provider_infos.iter().any(|info| {
            info.origin == UcmOrigin::Grammar
                && info
                    .languages
                    .iter()
                    .any(|language| language == provider_language)
        });

        let cached_run = cache.entries.get(&relative_path).and_then(|cached| {
            (cached.file_hash == file_hash
                && cached.provider_language.as_str() == provider_language
                && cached.registry_key == registry_key)
                .then(|| ProviderRun {
                    outputs: cached.outputs.clone(),
                    failures: cached.failures.clone(),
                })
        });
        let ProviderRun { outputs, failures } = match cached_run {
            Some(run) => run,
            None => {
                let source = SourceFile {
                    relative_path: &relative_path,
                    language: provider_language,
                    text: &decoded.text,
                    file_hash: &file_hash,
                };
                let run = registry.extract_all(&source);
                cache.entries.insert(
                    relative_path.clone(),
                    CachedExtraction {
                        file_hash: file_hash.clone(),
                        provider_language: provider_language.to_owned(),
                        registry_key: registry_key.clone(),
                        outputs: run.outputs.clone(),
                        failures: run.failures.clone(),
                    },
                );
                run
            }
        };
        cached_paths.insert(relative_path.clone());
        let failure_detail = provider_failure_detail(&failures);
        let mut grammar_output = false;
        let mut text_output = false;
        let mut partial_parse = false;

        for (info, mut output) in outputs {
            partial_parse |= output.partial_parse;
            if info.origin == UcmOrigin::Grammar {
                grammar_output = true;
            }
            if info.origin == UcmOrigin::Text {
                text_output = true;
            }
            for node in &mut output.nodes {
                stamp_attributes(&mut node.attributes, &info, &file_hash);
            }
            for edge in &mut output.edges {
                stamp_attributes(&mut edge.attributes, &info, &file_hash);
            }
            for reference in std::mem::take(&mut output.references) {
                pending_references.push(PendingReference {
                    reference,
                    provider: info.clone(),
                    file_hash: file_hash.clone(),
                    language: provider_language.to_owned(),
                });
            }
            for node in output.nodes {
                ucm.insert_node(node);
            }
            for edge in output.edges {
                ucm.insert_edge(edge);
            }
        }

        let (state, reason) = if !failures.is_empty() {
            (
                FileState::Error,
                Some(file_reason(FileReasonCode::ParseError, failure_detail)),
            )
        } else if partial_parse {
            (
                FileState::Error,
                Some(file_reason(
                    FileReasonCode::ParseError,
                    "grammar recovered partial structure from syntax errors",
                )),
            )
        } else if grammar_output {
            (FileState::Parsed, None)
        } else if grammar_supported {
            (
                FileState::Error,
                Some(file_reason(
                    FileReasonCode::ParseError,
                    format!("grammar provider returned no facts for {provider_language}"),
                )),
            )
        } else if text_output {
            (FileState::IndexedText, None)
        } else {
            (
                FileState::Error,
                Some(file_reason(
                    FileReasonCode::ParseError,
                    "no provider produced facts",
                )),
            )
        };

        files.push(ProjectFileInfo {
            relative_path,
            language,
            state,
            reason,
            size,
            file_hash: Some(file_hash),
            encoding: Some(decoded.encoding.to_owned()),
        });
    }

    cache.entries.retain(|path, _| cached_paths.contains(path));
    if observer.cancelled() {
        return Err(CodeError::Cancelled);
    }
    observer.progress(ScanProgress {
        stage: ScanStage::Extracting,
        completed: total,
        total,
    });
    if observer.cancelled() {
        return Err(CodeError::Cancelled);
    }
    files.sort_by(|left, right| left.relative_path.cmp(&right.relative_path));
    errors.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then_with(|| left.message.cmp(&right.message))
    });
    errors.dedup();
    observer.progress(ScanProgress {
        stage: ScanStage::Resolving,
        completed: 0,
        total: 1,
    });
    if observer.cancelled() {
        return Err(CodeError::Cancelled);
    }
    resolve_references(&mut ucm, &mut pending_references);
    ucm.normalize();
    if let Some(manager) = lsp_manager {
        crate::lsp::enrich_project(
            &secure_root,
            &files,
            &mut ucm,
            &mut provider_infos,
            manager,
            &|| observer.cancelled(),
        )?;
    }
    observer.progress(ScanProgress {
        stage: ScanStage::Resolving,
        completed: 1,
        total: 1,
    });

    Ok(ProjectFiles {
        root,
        files,
        ucm,
        providers: provider_infos,
        errors,
    })
}

#[cfg(unix)]
pub(crate) struct SecureRoot {
    dir: File,
}

#[cfg(not(unix))]
pub(crate) struct SecureRoot {
    root: PathBuf,
}

#[cfg(not(unix))]
impl SecureRoot {
    pub(crate) fn open(root: &Path) -> io::Result<Self> {
        let meta = std::fs::symlink_metadata(root)?;
        if !meta.is_dir() || meta.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "project root is not a directory",
            ));
        }
        Ok(Self {
            root: root.to_path_buf(),
        })
    }

    pub(crate) fn open_file(&self, relative: &Path) -> io::Result<File> {
        let mut current = self.root.clone();
        let components = relative.components().collect::<Vec<_>>();
        if components.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "empty relative file path",
            ));
        }
        for component in components {
            let Component::Normal(name) = component else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "path contains a non-normal component",
                ));
            };
            current.push(name);
            let meta = std::fs::symlink_metadata(&current)?;
            if meta.file_type().is_symlink() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "refusing to follow symlink",
                ));
            }
        }
        File::open(&current)
    }
}

#[cfg(unix)]
impl SecureRoot {
    pub(crate) fn open(root: &Path) -> io::Result<Self> {
        let fd = openat(
            CWD,
            root,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(io::Error::from)?;
        let dir = File::from(fd);
        if !dir.metadata()?.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "project root is not a directory",
            ));
        }
        Ok(Self { dir })
    }

    pub(crate) fn open_file(&self, relative: &Path) -> io::Result<File> {
        let components = relative.components().collect::<Vec<_>>();
        if components.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "empty relative file path",
            ));
        }
        let last_index = components.len() - 1;
        let mut current = self.dir.try_clone()?;
        for (index, component) in components.into_iter().enumerate() {
            let Component::Normal(name) = component else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "path contains a non-normal component",
                ));
            };
            let last = index == last_index;
            let flags = if last {
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC
            } else {
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC
            };
            let fd = openat(&current, name, flags, Mode::empty()).map_err(io::Error::from)?;
            let file = File::from(fd);
            if last {
                return Ok(file);
            }
            current = file;
        }
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "empty relative file path",
        ))
    }
}

enum RelativeDisplay {
    Utf8(String),
    NonUtf8(String),
}

impl RelativeDisplay {
    fn into_path(self) -> String {
        match self {
            Self::Utf8(path) | Self::NonUtf8(path) => path,
        }
    }
}

fn relative_display(relative: &Path) -> RelativeDisplay {
    if let Some(text) = relative.to_str() {
        return RelativeDisplay::Utf8(display_text(text));
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let encoded = percent_encode(relative.as_os_str().as_bytes(), NON_ALPHANUMERIC).to_string();
        RelativeDisplay::NonUtf8(format!("/non-utf8/{encoded}"))
    }
    #[cfg(not(unix))]
    {
        let lossy = relative.to_string_lossy();
        let encoded = percent_encode(lossy.as_bytes(), NON_ALPHANUMERIC).to_string();
        RelativeDisplay::NonUtf8(format!("/non-utf8/{encoded}"))
    }
}

fn display_text(text: &str) -> String {
    #[cfg(windows)]
    {
        text.replace('\\', "/")
    }
    #[cfg(not(windows))]
    {
        text.to_owned()
    }
}

fn canonical_excluded_roots(root: &Path, policy: &ScanPolicy) -> Vec<PathBuf> {
    let mut roots = policy
        .excluded_roots
        .iter()
        .filter_map(|path| {
            let candidate = if path.is_absolute() {
                path.clone()
            } else {
                root.join(path)
            };
            candidate.canonicalize().ok()
        })
        .collect::<Vec<_>>();
    roots.sort();
    roots.dedup();
    roots
}

fn enumerate_files(
    root: &Path,
    excluded_roots: &[PathBuf],
) -> (BTreeSet<PathBuf>, BTreeSet<PathBuf>, Vec<ScanError>) {
    let mut errors = BTreeSet::new();
    let all_files = walk_files(root, false, excluded_roots, &mut errors);
    let included_files = walk_files(root, true, excluded_roots, &mut errors);
    let errors = errors
        .into_iter()
        .map(|(path, message)| ScanError { path, message })
        .collect();
    (all_files, included_files, errors)
}

fn walk_files(
    root: &Path,
    apply_exclusions: bool,
    excluded_roots: &[PathBuf],
    errors: &mut BTreeSet<(Option<String>, String)>,
) -> BTreeSet<PathBuf> {
    let mut builder = WalkBuilder::new(root);
    if apply_exclusions {
        builder
            .hidden(false)
            .ignore(true)
            .git_ignore(true)
            .git_global(false)
            .git_exclude(true)
            .parents(true)
            .require_git(false);
    } else {
        builder
            .hidden(false)
            .ignore(false)
            .git_ignore(false)
            .git_global(false)
            .git_exclude(false)
            .parents(false)
            .require_git(false);
    }
    builder
        .follow_links(false)
        .sort_by_file_path(|left, right| left.cmp(right));
    let excluded = excluded_roots.to_vec();
    builder.filter_entry(move |entry| {
        if excluded
            .iter()
            .any(|excluded| entry.path().starts_with(excluded))
        {
            return false;
        }
        if entry.depth() == 0 {
            return true;
        }
        let name = entry.file_name().to_string_lossy();
        if name == ".git" {
            return false;
        }
        if entry
            .file_type()
            .is_some_and(|file_type| file_type.is_file())
            && is_editor_scratch_file(&name)
        {
            return false;
        }
        if apply_exclusions
            && entry
                .file_type()
                .is_some_and(|file_type| file_type.is_dir())
            && VENDOR_DIRECTORIES
                .iter()
                .any(|directory| name == *directory)
        {
            return false;
        }
        true
    });

    let mut files = BTreeSet::new();
    for result in builder.build() {
        match result {
            Ok(entry) => {
                if entry
                    .file_type()
                    .is_some_and(|file_type| file_type.is_file())
                {
                    files.insert(entry.into_path());
                }
            }
            Err(error) => {
                let path = walk_error_path(&error).map(|path| match path.strip_prefix(root) {
                    Ok(relative) if relative.as_os_str().is_empty() => ".".to_owned(),
                    Ok(relative) => relative_display(relative).into_path(),
                    Err(_) => path.to_string_lossy().into_owned(),
                });
                errors.insert((path, error.to_string()));
            }
        }
    }
    files
}

/// List project-relative directories under the same ignore, vendor and
/// user-exclusion rules as the content walk. `.git`, `.hg` and `.svn` are
/// always pruned; symlinked directories are never followed.
pub fn list_project_directories(
    root: &Path,
    policy: &ScanPolicy,
) -> Result<Vec<String>, CodeError> {
    let root = root.canonicalize()?;
    if !root.is_dir() {
        return Err(CodeError::NotDirectory(root));
    }
    let excluded_roots = canonical_excluded_roots(&root, policy);
    let apply_exclusions = !policy.include_excluded;
    let mut builder = WalkBuilder::new(&root);
    if apply_exclusions {
        builder
            .hidden(false)
            .ignore(true)
            .git_ignore(true)
            .git_global(false)
            .git_exclude(true)
            .parents(true)
            .require_git(false);
    } else {
        builder
            .hidden(false)
            .ignore(false)
            .git_ignore(false)
            .git_global(false)
            .git_exclude(false)
            .parents(false)
            .require_git(false);
    }
    builder
        .follow_links(false)
        .sort_by_file_path(|left, right| left.cmp(right));
    let excluded = excluded_roots;
    builder.filter_entry(move |entry| {
        if excluded
            .iter()
            .any(|excluded| entry.path().starts_with(excluded))
        {
            return false;
        }
        if entry.depth() == 0 {
            return true;
        }
        let name = entry.file_name().to_string_lossy();
        if matches!(name.as_ref(), ".git" | ".hg" | ".svn") {
            return false;
        }
        if entry
            .file_type()
            .is_some_and(|file_type| file_type.is_file())
            && is_editor_scratch_file(&name)
        {
            return false;
        }
        if apply_exclusions
            && entry
                .file_type()
                .is_some_and(|file_type| file_type.is_dir())
            && VENDOR_DIRECTORIES
                .iter()
                .any(|directory| name == *directory)
        {
            return false;
        }
        true
    });

    let mut directories = BTreeSet::new();
    for result in builder.build() {
        let Ok(entry) = result else {
            continue;
        };
        if entry.depth() == 0 || !entry.file_type().is_some_and(|kind| kind.is_dir()) {
            continue;
        }
        let Ok(relative) = entry.path().strip_prefix(&root) else {
            continue;
        };
        let Some(relative) = relative.to_str() else {
            continue;
        };
        let display = display_text(relative);
        if apply_exclusions && is_user_excluded(&display, &policy.user_excluded) {
            continue;
        }
        directories.insert(display);
    }
    Ok(directories.into_iter().collect())
}

fn is_editor_scratch_file(name: &str) -> bool {
    name.starts_with(EDITOR_SCRATCH_PREFIX) && name.ends_with(".tmp")
}

fn walk_error_path(error: &ignore::Error) -> Option<&Path> {
    match error {
        ignore::Error::Partial(errors) => errors.iter().find_map(walk_error_path),
        ignore::Error::WithLineNumber { err, .. } | ignore::Error::WithDepth { err, .. } => {
            walk_error_path(err)
        }
        ignore::Error::WithPath { path, .. } => Some(path),
        ignore::Error::Loop { child, .. } => Some(child),
        _ => None,
    }
}

fn exclusion_reason(
    relative_path: &str,
    path: &Path,
    included_files: &BTreeSet<PathBuf>,
    policy: &ScanPolicy,
) -> Option<FileReason> {
    if policy.include_excluded {
        return None;
    }
    if is_user_excluded(relative_path, &policy.user_excluded) {
        return Some(file_reason(
            FileReasonCode::UserExclusion,
            "excluded by scan policy",
        ));
    }
    if included_files.contains(path) {
        return None;
    }
    if has_vendor_directory(relative_path) {
        Some(file_reason(
            FileReasonCode::Vendor,
            "inside a vendor or generated directory",
        ))
    } else {
        Some(file_reason(
            FileReasonCode::VcsIgnore,
            "ignored by repository rules",
        ))
    }
}

fn is_user_excluded(relative_path: &str, entries: &BTreeSet<String>) -> bool {
    entries.iter().any(|entry| {
        let normalized = if cfg!(windows) {
            entry.replace('\\', "/")
        } else {
            entry.clone()
        };
        let normalized = normalized.strip_prefix("./").unwrap_or(&normalized);
        let normalized = normalized.strip_suffix('/').unwrap_or(normalized);
        !normalized.is_empty()
            && (relative_path == normalized || relative_path.starts_with(&format!("{normalized}/")))
    })
}

fn has_vendor_directory(relative_path: &str) -> bool {
    let mut segments: Vec<&str> = relative_path.split('/').collect();
    if segments.len() < 2 {
        return false;
    }
    segments.pop();
    segments
        .iter()
        .any(|segment| VENDOR_DIRECTORIES.contains(segment))
}

fn provider_registry_key(providers: &[ProviderInfo]) -> String {
    providers
        .iter()
        .map(|provider| format!("{}@{}", provider.id, provider.version))
        .collect::<Vec<_>>()
        .join("|")
}

fn provider_failure_detail(failures: &[ProviderFailure]) -> String {
    failures
        .iter()
        .map(|failure| format!("{}: {}", failure.provider_id, failure.error))
        .collect::<Vec<_>>()
        .join("; ")
}

fn file_reason(code: FileReasonCode, detail: impl Into<String>) -> FileReason {
    FileReason {
        code,
        detail: Some(detail.into()),
    }
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn stamp_attributes(
    attributes: &mut BTreeMap<String, Value>,
    provider: &ProviderInfo,
    file_hash: &str,
) {
    attributes.insert(
        "provider.id".to_owned(),
        Value::String(provider.id.to_owned()),
    );
    attributes.insert(
        "provider.version".to_owned(),
        Value::String(provider.version.to_owned()),
    );
    attributes.insert("file.hash".to_owned(), Value::String(file_hash.to_owned()));
}

struct PendingReference {
    reference: ProviderReference,
    provider: ProviderInfo,
    file_hash: String,
    language: String,
}

fn resolve_references(ucm: &mut UcmGraph, pending: &mut [PendingReference]) {
    pending.sort_by(|left, right| {
        left.reference
            .file
            .cmp(&right.reference.file)
            .then_with(|| left.reference.line.cmp(&right.reference.line))
            .then_with(|| left.reference.column.cmp(&right.reference.column))
            .then_with(|| left.reference.kind.cmp(&right.reference.kind))
            .then_with(|| left.reference.name.cmp(&right.reference.name))
            .then_with(|| left.reference.from.cmp(&right.reference.from))
            .then_with(|| left.provider.id.cmp(&right.provider.id))
    });

    let definitions = build_definitions(ucm);
    let mut edges = Vec::new();
    for pending in pending.iter() {
        if pending.reference.kind == UcmEdgeKind::Imports {
            edges.push(add_import(ucm, pending));
        } else {
            edges.push(add_symbol_reference(ucm, &definitions, pending));
        }
    }
    let mut grouped: BTreeMap<ResolutionEdgeKey, UcmEdge> = BTreeMap::new();
    for edge in edges {
        let key = resolution_edge_key(&edge);
        match grouped.entry(key) {
            Entry::Vacant(entry) => {
                entry.insert(edge);
            }
            Entry::Occupied(mut entry) => {
                let sites = edge
                    .attributes
                    .get("source.sites")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let existing = entry.get_mut();
                let existing_sites = existing
                    .attributes
                    .entry("source.sites".to_owned())
                    .or_insert_with(|| Value::Array(Vec::new()));
                if let Value::Array(existing_sites) = existing_sites {
                    existing_sites.extend(sites);
                }
            }
        }
    }
    for edge in grouped.into_values() {
        ucm.insert_edge(edge);
    }
}

type ResolutionEdgeKey = (
    String,
    String,
    String,
    UcmNodeId,
    UcmNodeId,
    UcmEdgeKind,
    u8,
    &'static str,
);

fn resolution_edge_key(edge: &UcmEdge) -> ResolutionEdgeKey {
    (
        edge.attributes
            .get("provider.id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        edge.attributes
            .get("provider.version")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        edge.attributes
            .get("file.hash")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        edge.from.clone(),
        edge.to.clone(),
        edge.kind,
        edge.confidence.rank(),
        origin_label(edge.origin),
    )
}

fn origin_label(origin: UcmOrigin) -> &'static str {
    match origin {
        UcmOrigin::Grammar => "grammar",
        UcmOrigin::Lsp => "lsp",
        UcmOrigin::Text => "text",
        UcmOrigin::Enrichment => "enrichment",
    }
}

fn build_definitions(ucm: &UcmGraph) -> BTreeMap<String, Vec<UcmNode>> {
    let mut definitions: BTreeMap<String, Vec<UcmNode>> = BTreeMap::new();
    for node in &ucm.nodes {
        if matches!(node.kind, UcmNodeKind::File | UcmNodeKind::Module)
            || node.attributes.get("ucm.unresolved") == Some(&Value::Bool(true))
            || node.name.is_empty()
        {
            continue;
        }
        definitions
            .entry(node.name.clone())
            .or_default()
            .push(node.clone());
    }
    definitions
}

fn add_import(ucm: &mut UcmGraph, pending: &PendingReference) -> UcmEdge {
    let reference = &pending.reference;
    let id = UcmNodeId(format!(
        "module:{}:{}:{}:{}",
        reference.file, reference.line, reference.column, reference.name
    ));
    let mut attributes = BTreeMap::new();
    stamp_attributes(&mut attributes, &pending.provider, &pending.file_hash);
    attributes.insert("ucm.unresolved".to_owned(), Value::Bool(true));
    attributes.insert(
        "module.specifier".to_owned(),
        Value::String(reference.name.clone()),
    );
    ucm.insert_node(UcmNode {
        id: id.clone(),
        kind: UcmNodeKind::Module,
        name: reference.name.clone(),
        qualified_name: Some(reference.name.clone()),
        file: reference.file.clone(),
        start_line: reference.line,
        start_column: reference.column,
        end_line: reference.line,
        end_column: reference.column,
        language: pending.language.clone(),
        origin: pending.provider.origin,
        confidence: UcmConfidence::Syntactic,
        attributes,
    });
    UcmEdge {
        from: reference.from.clone(),
        to: id,
        kind: UcmEdgeKind::Imports,
        origin: pending.provider.origin,
        confidence: UcmConfidence::Syntactic,
        attributes: reference_attributes(pending),
    }
}

fn add_symbol_reference(
    ucm: &mut UcmGraph,
    definitions: &BTreeMap<String, Vec<UcmNode>>,
    pending: &PendingReference,
) -> UcmEdge {
    let reference = &pending.reference;
    let all_candidates = definitions
        .get(&reference.name)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let candidates = all_candidates
        .iter()
        .filter(|node| candidate_kind_allowed(reference.kind, node.kind))
        .collect::<Vec<_>>();
    let same_file: Vec<&UcmNode> = candidates
        .iter()
        .copied()
        .filter(|node| node.file == reference.file)
        .collect();
    let target = if same_file.len() == 1 {
        Some(same_file[0])
    } else if same_file.is_empty() && candidates.len() == 1 {
        Some(candidates[0])
    } else {
        None
    };

    if let Some(target) = target {
        return UcmEdge {
            from: reference.from.clone(),
            to: target.id.clone(),
            kind: reference.kind,
            origin: pending.provider.origin,
            confidence: UcmConfidence::Heuristic,
            attributes: reference_attributes(pending),
        };
    }

    let (reason, candidate_details) = if candidates.is_empty() {
        ("missing", Vec::new())
    } else {
        let mut sorted = candidates.clone();
        sorted.sort_by(|left, right| left.id.cmp(&right.id));
        let details = sorted
            .into_iter()
            .map(|node| {
                json!({
                    "id": node.id.0,
                    "name": node.name,
                    "qualifiedName": node.qualified_name,
                    "file": node.file,
                    "kind": node_kind_label(node.kind),
                })
            })
            .collect::<Vec<_>>();
        ("ambiguous", details)
    };
    let id = UcmNodeId(format!(
        "unresolved:{}:{}:{}:{}:{}",
        edge_kind_label(reference.kind),
        reference.file,
        reference.line,
        reference.column,
        reference.name
    ));
    let mut attributes = BTreeMap::new();
    stamp_attributes(&mut attributes, &pending.provider, &pending.file_hash);
    attributes.insert("ucm.unresolved".to_owned(), Value::Bool(true));
    attributes.insert(
        "ucm.unresolved.reason".to_owned(),
        Value::String(reason.to_owned()),
    );
    attributes.insert("candidates".to_owned(), Value::Array(candidate_details));
    ucm.insert_node(UcmNode {
        id: id.clone(),
        kind: UcmNodeKind::Other,
        name: reference.name.clone(),
        qualified_name: None,
        file: reference.file.clone(),
        start_line: reference.line,
        start_column: reference.column,
        end_line: reference.line,
        end_column: reference.column,
        language: pending.language.clone(),
        origin: pending.provider.origin,
        confidence: UcmConfidence::Heuristic,
        attributes,
    });
    UcmEdge {
        from: reference.from.clone(),
        to: id,
        kind: reference.kind,
        origin: pending.provider.origin,
        confidence: UcmConfidence::Heuristic,
        attributes: reference_attributes(pending),
    }
}

fn reference_attributes(pending: &PendingReference) -> BTreeMap<String, Value> {
    let mut attributes = BTreeMap::new();
    stamp_attributes(&mut attributes, &pending.provider, &pending.file_hash);
    attributes.insert(
        "source.line".to_owned(),
        Value::Number(pending.reference.line.into()),
    );
    attributes.insert(
        "source.column".to_owned(),
        Value::Number(pending.reference.column.into()),
    );
    attributes.insert(
        "source.sites".to_owned(),
        Value::Array(vec![json!({
            "line": pending.reference.line,
            "column": pending.reference.column,
        })]),
    );
    attributes
}

fn candidate_kind_allowed(reference_kind: UcmEdgeKind, candidate_kind: UcmNodeKind) -> bool {
    match reference_kind {
        UcmEdgeKind::Calls => matches!(
            candidate_kind,
            UcmNodeKind::Function | UcmNodeKind::Method | UcmNodeKind::Type
        ),
        UcmEdgeKind::ConfigReference => matches!(
            candidate_kind,
            UcmNodeKind::ConfigEntity
                | UcmNodeKind::Field
                | UcmNodeKind::Namespace
                | UcmNodeKind::Module
        ),
        _ => matches!(
            candidate_kind,
            UcmNodeKind::Type
                | UcmNodeKind::Function
                | UcmNodeKind::Method
                | UcmNodeKind::Field
                | UcmNodeKind::Namespace
                | UcmNodeKind::Module
        ),
    }
}

fn edge_kind_label(kind: UcmEdgeKind) -> &'static str {
    match kind {
        UcmEdgeKind::Contains => "contains",
        UcmEdgeKind::Defines => "defines",
        UcmEdgeKind::Imports => "imports",
        UcmEdgeKind::References => "references",
        UcmEdgeKind::Calls => "calls",
        UcmEdgeKind::Extends => "extends",
        UcmEdgeKind::Implements => "implements",
        UcmEdgeKind::Documents => "documents",
        UcmEdgeKind::ConfigReference => "config_reference",
        UcmEdgeKind::Other => "other",
    }
}

fn node_kind_label(kind: UcmNodeKind) -> &'static str {
    match kind {
        UcmNodeKind::File => "file",
        UcmNodeKind::Module => "module",
        UcmNodeKind::Namespace => "namespace",
        UcmNodeKind::Type => "type",
        UcmNodeKind::Function => "function",
        UcmNodeKind::Method => "method",
        UcmNodeKind::Field => "field",
        UcmNodeKind::DocSection => "doc_section",
        UcmNodeKind::ConfigEntity => "config_entity",
        UcmNodeKind::Other => "other",
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounting::{FileReasonCode, FileState};
    use engine_languages::{
        LanguageProvider, ProviderCapabilities, ProviderError, ProviderInfo, ProviderOutput,
        ProviderRegistry, SourceFile, TextProvider,
    };
    use engine_ucm::{UcmConfidence, UcmEdgeKind, UcmNode, UcmNodeId, UcmNodeKind, UcmOrigin};
    use serde_json::Value;
    use std::fs;
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tempfile::tempdir;

    fn write(root: &Path, relative: &str, bytes: &[u8]) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, bytes).unwrap();
    }

    fn entry<'a>(files: &'a crate::ProjectFiles, path: &str) -> &'a crate::ProjectFileInfo {
        files
            .find_any(path)
            .unwrap_or_else(|| panic!("missing accounted file {path}"))
    }

    #[test]
    fn engine_editor_scratch_files_are_never_accounted() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        write(root, "src/app.ts", b"export const value = 1;\n");
        write(root, ".engine-write-deadbeef.tmp", b"partial save");

        let files = scan_project(root, &ScanPolicy::default()).unwrap();
        assert!(
            files
                .files
                .iter()
                .all(|file| !file.relative_path.starts_with(".engine-write-"))
        );
        assert!(files.find_any(".engine-write-deadbeef.tmp").is_none());
    }

    #[test]
    fn lists_visible_and_empty_directories_under_scan_policy() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        write(root, "src/app.ts", b"export const value = 1;\n");
        fs::create_dir_all(root.join("empty/nested")).unwrap();
        write(
            root,
            "node_modules/pkg/index.js",
            b"export const ignored = 1;\n",
        );
        write(root, ".git/config", b"[core]\n");
        write(root, "ignored/secret.txt", b"ignored\n");
        fs::write(root.join(".gitignore"), b"ignored/\n").unwrap();

        let visible = list_project_directories(root, &ScanPolicy::default()).unwrap();
        assert!(visible.contains(&"src".to_owned()));
        assert!(visible.contains(&"empty".to_owned()));
        assert!(visible.contains(&"empty/nested".to_owned()));
        assert!(!visible.contains(&"node_modules".to_owned()));
        assert!(!visible.contains(&".git".to_owned()));
        assert!(!visible.contains(&"ignored".to_owned()));

        let included = list_project_directories(
            root,
            &ScanPolicy {
                include_excluded: true,
                ..ScanPolicy::default()
            },
        )
        .unwrap();
        assert!(included.contains(&"node_modules".to_owned()));
        assert!(included.contains(&"node_modules/pkg".to_owned()));
        assert!(!included.contains(&".git".to_owned()));
    }

    struct RecordingObserver {
        progress: std::sync::Mutex<Vec<ScanProgress>>,
        cancel_after: Option<usize>,
        cancelled: std::sync::atomic::AtomicBool,
    }

    impl RecordingObserver {
        fn new(cancel_after: Option<usize>) -> Self {
            Self {
                progress: std::sync::Mutex::new(Vec::new()),
                cancel_after,
                cancelled: std::sync::atomic::AtomicBool::new(false),
            }
        }

        fn events(&self) -> Vec<ScanProgress> {
            self.progress.lock().unwrap().clone()
        }
    }

    impl ScanObserver for RecordingObserver {
        fn progress(&self, progress: ScanProgress) {
            self.progress.lock().unwrap().push(progress);
            if progress.stage == ScanStage::Extracting
                && self
                    .cancel_after
                    .is_some_and(|limit| progress.completed >= limit)
            {
                self.cancelled
                    .store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }

        fn cancelled(&self) -> bool {
            self.cancelled.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    #[derive(Clone)]
    struct CountingProvider {
        version: &'static str,
        counter: Arc<AtomicUsize>,
    }

    impl LanguageProvider for CountingProvider {
        fn info(&self) -> ProviderInfo {
            ProviderInfo {
                id: "counting".into(),
                version: self.version.into(),
                origin: UcmOrigin::Grammar,
                languages: vec!["text".into()],
                capabilities: ProviderCapabilities::default(),
            }
        }

        fn supports(&self, file: &SourceFile<'_>) -> bool {
            file.language == "text"
        }

        fn extract(&self, _file: &SourceFile<'_>) -> Result<ProviderOutput, ProviderError> {
            self.counter.fetch_add(1, Ordering::SeqCst);
            Ok(ProviderOutput::default())
        }
    }

    #[test]
    fn unchanged_files_reuse_provider_extractions_from_the_cache() {
        let dir = tempdir().unwrap();
        write(dir.path(), "a.txt", b"first\n");
        write(dir.path(), "b.txt", b"second\n");
        let counter = Arc::new(AtomicUsize::new(0));
        let provider = CountingProvider {
            version: "1",
            counter: Arc::clone(&counter),
        };
        let registry = ProviderRegistry::from_providers(vec![
            Box::new(provider.clone()),
            Box::new(TextProvider),
        ]);
        let mut cache = ScanCache::default();

        let first = scan_project_with_registry_cached(
            dir.path(),
            &ScanPolicy::default(),
            &registry,
            &NoopObserver,
            &mut cache,
        )
        .unwrap();
        assert_eq!(counter.load(Ordering::SeqCst), 2);
        let second = scan_project_with_registry_cached(
            dir.path(),
            &ScanPolicy::default(),
            &registry,
            &NoopObserver,
            &mut cache,
        )
        .unwrap();
        assert_eq!(counter.load(Ordering::SeqCst), 2);
        assert_eq!(first, second);

        write(dir.path(), "a.txt", b"changed\n");
        let third = scan_project_with_registry_cached(
            dir.path(),
            &ScanPolicy::default(),
            &registry,
            &NoopObserver,
            &mut cache,
        )
        .unwrap();
        assert_eq!(counter.load(Ordering::SeqCst), 3);
        assert_ne!(second.files, third.files);

        fs::remove_file(dir.path().join("b.txt")).unwrap();
        let fourth = scan_project_with_registry_cached(
            dir.path(),
            &ScanPolicy::default(),
            &registry,
            &NoopObserver,
            &mut cache,
        )
        .unwrap();
        assert_eq!(counter.load(Ordering::SeqCst), 3);
        assert!(
            fourth
                .files
                .iter()
                .all(|file| file.relative_path != "b.txt")
        );
    }

    #[test]
    fn cached_and_uncached_scans_produce_identical_facts() {
        let dir = tempdir().unwrap();
        write(dir.path(), "a.ts", b"export function A() {}\n");
        write(dir.path(), "b.py", b"def b():\n    pass\n");
        write(dir.path(), "c.txt", b"plain text\n");
        let plain = scan_project(dir.path(), &ScanPolicy::default()).unwrap();
        let mut cache = ScanCache::default();
        let first = scan_project_cached(
            dir.path(),
            &ScanPolicy::default(),
            &NoopObserver,
            &mut cache,
        )
        .unwrap();
        let second = scan_project_cached(
            dir.path(),
            &ScanPolicy::default(),
            &NoopObserver,
            &mut cache,
        )
        .unwrap();
        assert_eq!(plain, first);
        assert_eq!(first, second);
    }

    #[test]
    fn cached_scans_preserve_progress_and_cancellation() {
        let dir = tempdir().unwrap();
        write(dir.path(), "a.txt", b"first\n");
        write(dir.path(), "b.txt", b"second\n");
        let mut cache = ScanCache::default();
        let warm_observer = RecordingObserver::new(None);
        let warm = scan_project_cached(
            dir.path(),
            &ScanPolicy::default(),
            &warm_observer,
            &mut cache,
        )
        .unwrap();
        let warm_events = warm_observer.events();

        let repeated_observer = RecordingObserver::new(None);
        let repeated = scan_project_cached(
            dir.path(),
            &ScanPolicy::default(),
            &repeated_observer,
            &mut cache,
        )
        .unwrap();
        assert_eq!(warm, repeated);
        assert_eq!(warm_events, repeated_observer.events());

        let cancelling = RecordingObserver::new(Some(0));
        let result =
            scan_project_cached(dir.path(), &ScanPolicy::default(), &cancelling, &mut cache);
        assert!(matches!(
            result,
            Err(crate::inventory::CodeError::Cancelled)
        ));
    }

    #[test]
    fn provider_version_changes_invalidate_cached_extractions() {
        let dir = tempdir().unwrap();
        write(dir.path(), "a.txt", b"first\n");
        let counter = Arc::new(AtomicUsize::new(0));
        let provider_v1 = CountingProvider {
            version: "1",
            counter: Arc::clone(&counter),
        };
        let registry_v1 =
            ProviderRegistry::from_providers(vec![Box::new(provider_v1), Box::new(TextProvider)]);
        let mut cache = ScanCache::default();
        scan_project_with_registry_cached(
            dir.path(),
            &ScanPolicy::default(),
            &registry_v1,
            &NoopObserver,
            &mut cache,
        )
        .unwrap();
        assert_eq!(counter.load(Ordering::SeqCst), 1);

        let provider_v2 = CountingProvider {
            version: "2",
            counter: Arc::clone(&counter),
        };
        let registry_v2 =
            ProviderRegistry::from_providers(vec![Box::new(provider_v2), Box::new(TextProvider)]);
        scan_project_with_registry_cached(
            dir.path(),
            &ScanPolicy::default(),
            &registry_v2,
            &NoopObserver,
            &mut cache,
        )
        .unwrap();
        assert_eq!(counter.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn scan_progress_is_stage_ordered_and_reaches_every_file() {
        let dir = tempdir().unwrap();
        write(dir.path(), "a.ts", b"export function A() {}\n");
        write(dir.path(), "b.py", b"def b():\n    pass\n");
        write(dir.path(), "c.txt", b"plain text\n");
        let observer = RecordingObserver::new(None);

        let files = scan_project_with_observer(dir.path(), &ScanPolicy::default(), &observer)
            .expect("scan should complete");
        let events = observer.events();
        assert_eq!(
            events[0],
            ScanProgress {
                stage: ScanStage::Discovering,
                completed: 0,
                total: 0,
            }
        );
        let extracting: Vec<_> = events
            .iter()
            .filter(|progress| progress.stage == ScanStage::Extracting)
            .collect();
        assert_eq!(extracting.len(), 4);
        assert_eq!(
            extracting
                .iter()
                .map(|progress| progress.completed)
                .collect::<Vec<_>>(),
            vec![0, 1, 2, 3]
        );
        assert!(extracting.iter().all(|progress| progress.total == 3));
        assert_eq!(files.files.len(), 3);
        let resolving: Vec<_> = events
            .iter()
            .filter(|progress| progress.stage == ScanStage::Resolving)
            .collect();
        assert_eq!(
            resolving
                .iter()
                .map(|progress| (progress.completed, progress.total))
                .collect::<Vec<_>>(),
            vec![(0, 1), (1, 1)]
        );
        assert_eq!(events.last().unwrap().stage, ScanStage::Resolving);
    }

    #[test]
    fn cancellation_after_a_file_stops_before_the_next_and_skips_resolution() {
        let dir = tempdir().unwrap();
        write(dir.path(), "a.ts", b"export function A() {}\n");
        write(dir.path(), "b.py", b"def b():\n    pass\n");
        write(dir.path(), "c.txt", b"plain text\n");
        let observer = RecordingObserver::new(Some(1));

        let result = scan_project_with_observer(dir.path(), &ScanPolicy::default(), &observer);
        assert!(matches!(
            result,
            Err(crate::inventory::CodeError::Cancelled)
        ));
        let events = observer.events();
        assert!(
            events
                .iter()
                .all(|progress| progress.stage != ScanStage::Resolving)
        );
        let extracting: Vec<_> = events
            .iter()
            .filter(|progress| progress.stage == ScanStage::Extracting)
            .collect();
        assert_eq!(extracting.last().unwrap().completed, 1);
    }

    #[test]
    fn a_cancelled_observer_stops_before_enumeration() {
        let dir = tempdir().unwrap();
        write(dir.path(), "a.ts", b"export function A() {}\n");
        struct AlwaysCancelled;
        impl ScanObserver for AlwaysCancelled {
            fn progress(&self, _progress: ScanProgress) {}
            fn cancelled(&self) -> bool {
                true
            }
        }

        let result =
            scan_project_with_observer(dir.path(), &ScanPolicy::default(), &AlwaysCancelled);
        assert!(matches!(
            result,
            Err(crate::inventory::CodeError::Cancelled)
        ));
    }

    #[test]
    fn scan_progress_serializes_with_contract_names() {
        let progress = ScanProgress {
            stage: ScanStage::Extracting,
            completed: 2,
            total: 5,
        };
        let encoded = serde_json::to_value(progress).unwrap();
        assert_eq!(encoded["stage"], "extracting");
        assert_eq!(encoded["completed"], 2);
        assert_eq!(encoded["total"], 5);
    }

    #[test]
    fn full_accounting_records_every_file_state_and_prunes_git() {
        let dir = tempdir().unwrap();
        write(dir.path(), ".git/config", b"[core]\n");
        write(dir.path(), ".gitignore", b"ignored.txt\n");
        write(dir.path(), "ignored.txt", b"ignored file\n");
        write(
            dir.path(),
            "node_modules/pkg/index.js",
            b"export function ignored() {}\n",
        );
        write(
            dir.path(),
            "src/app.ts",
            b"export function App() { return 1; }\n",
        );
        write(dir.path(), "notes.unknown", b"plain notes\n");
        write(dir.path(), "empty.unknown", b"");
        write(dir.path(), "assets/logo.png", b"not really png\n");
        write(dir.path(), "bundle.zip", b"not really zip\n");
        write(dir.path(), "program.wasm", b"not really wasm\n");
        write(dir.path(), "blob.dat", &[0, 1, 2, 3]);
        write(dir.path(), "large.txt", &[b'x'; 128]);

        let policy = ScanPolicy {
            max_text_bytes: 64,
            ..ScanPolicy::default()
        };
        let files = scan_project(dir.path(), &policy).unwrap();

        let paths: Vec<_> = files
            .files
            .iter()
            .map(|file| file.relative_path.as_str())
            .collect();
        assert_eq!(paths.len(), 11);
        assert!(!paths.iter().any(|path| path.starts_with(".git/")));
        assert!(paths.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(paths.contains(&".gitignore"));
        assert!(paths.contains(&"ignored.txt"));

        let ignored = entry(&files, "ignored.txt");
        assert_eq!(ignored.state, FileState::Excluded);
        assert_eq!(
            ignored.reason.as_ref().map(|reason| reason.code),
            Some(FileReasonCode::VcsIgnore)
        );
        let vendor = entry(&files, "node_modules/pkg/index.js");
        assert_eq!(vendor.state, FileState::Excluded);
        assert_eq!(
            vendor.reason.as_ref().map(|reason| reason.code),
            Some(FileReasonCode::Vendor)
        );

        let app = entry(&files, "src/app.ts");
        assert_eq!(app.state, FileState::Parsed);
        assert_eq!(app.language.as_deref(), Some("typescript"));
        assert!(app.file_hash.is_some());
        assert!(app.encoding.is_some());

        let notes = entry(&files, "notes.unknown");
        assert_eq!(notes.state, FileState::IndexedText);
        assert_eq!(notes.language, None);
        let empty = entry(&files, "empty.unknown");
        assert_eq!(empty.state, FileState::IndexedText);
        assert_eq!(empty.size, 0);

        for (path, code) in [
            ("assets/logo.png", FileReasonCode::Media),
            ("bundle.zip", FileReasonCode::Archive),
            ("program.wasm", FileReasonCode::Unsupported),
            ("large.txt", FileReasonCode::Oversized),
        ] {
            let file = entry(&files, path);
            assert_eq!(file.state, FileState::Catalogued, "{path}");
            assert_eq!(
                file.reason.as_ref().map(|reason| reason.code),
                Some(code),
                "{path}"
            );
            assert_eq!(file.file_hash, None, "{path}");
        }
        let binary = entry(&files, "blob.dat");
        assert_eq!(binary.state, FileState::Catalogued);
        assert_eq!(
            binary.reason.as_ref().map(|reason| reason.code),
            Some(FileReasonCode::Binary)
        );
        assert!(binary.file_hash.is_some());

        assert!(files.find_exact("src/app.ts").is_some());
        assert!(files.find_exact("notes.unknown").is_some());
        assert!(files.find_exact("ignored.txt").is_none());
        assert!(files.find_exact("node_modules/pkg/index.js").is_none());
        assert!(files.find_exact("assets/logo.png").is_none());
        assert!(files.find_exact("blob.dat").is_none());
        assert!(files.find_exact("large.txt").is_none());
        assert!(files.match_source_path("ignored.txt").is_none());

        let provider_ids: Vec<_> = files
            .providers
            .iter()
            .map(|info| info.id.as_str())
            .collect();
        assert!(provider_ids.contains(&"text"));
        assert!(provider_ids.contains(&"tree-sitter"));
        assert!(files.ucm.nodes.iter().any(|node| {
            node.kind == engine_ucm::UcmNodeKind::File && node.file == "notes.unknown"
        }));
        for path in [
            "ignored.txt",
            "node_modules/pkg/index.js",
            "assets/logo.png",
            "bundle.zip",
            "program.wasm",
            "blob.dat",
            "large.txt",
        ] {
            assert!(
                files.ucm.nodes.iter().all(|node| node.file != path),
                "{path} should not have provider facts"
            );
        }

        let file_node = files
            .ucm
            .nodes
            .iter()
            .find(|node| node.kind == engine_ucm::UcmNodeKind::File && node.file == "src/app.ts")
            .unwrap();
        let app_node = files
            .ucm
            .nodes
            .iter()
            .find(|node| {
                node.kind == engine_ucm::UcmNodeKind::Function
                    && node.name == "App"
                    && node.file == "src/app.ts"
            })
            .unwrap();
        let app_hash = app.file_hash.as_deref().unwrap();
        assert_eq!(file_node.attributes["provider.id"], "text");
        assert_eq!(file_node.attributes["file.hash"], app_hash);
        assert_eq!(app_node.attributes["provider.id"], "tree-sitter");
        assert_eq!(app_node.attributes["file.hash"], app_hash);
        for node in [file_node, app_node] {
            assert!(
                node.attributes
                    .get("provider.version")
                    .and_then(Value::as_str)
                    .is_some_and(|version| !version.is_empty())
            );
        }
        assert!(
            files.ucm.edges.iter().any(|edge| {
                edge.from == file_node.id
                    && edge.to == app_node.id
                    && edge.kind == engine_ucm::UcmEdgeKind::Defines
                    && edge.attributes["provider.id"] == "tree-sitter"
                    && edge.attributes["file.hash"] == app_hash
            }),
            "top-level function should be defined with provider metadata"
        );
    }

    #[test]
    fn include_excluded_changes_vendor_vcs_and_user_exclusions() {
        let dir = tempdir().unwrap();
        write(dir.path(), ".gitignore", b"ignored.txt\n");
        write(dir.path(), "ignored.txt", b"ignored\n");
        write(
            dir.path(),
            "node_modules/x.js",
            b"export function fromVendor() {}\n",
        );
        write(dir.path(), "user.txt", b"user\n");
        write(dir.path(), "normal.txt", b"normal\n");
        let user_excluded = std::collections::BTreeSet::from(["user.txt".to_owned()]);
        let policy = ScanPolicy {
            user_excluded: user_excluded.clone(),
            ..ScanPolicy::default()
        };
        let excluded = scan_project(dir.path(), &policy).unwrap();
        assert_eq!(entry(&excluded, "ignored.txt").state, FileState::Excluded);
        assert_eq!(
            entry(&excluded, "node_modules/x.js")
                .reason
                .as_ref()
                .map(|reason| reason.code),
            Some(FileReasonCode::Vendor)
        );
        assert_eq!(
            entry(&excluded, "user.txt")
                .reason
                .as_ref()
                .map(|reason| reason.code),
            Some(FileReasonCode::UserExclusion)
        );
        assert!(excluded.find_exact("node_modules/x.js").is_none());
        assert!(
            excluded
                .ucm
                .nodes
                .iter()
                .all(|node| { node.name != "fromVendor" || node.file != "node_modules/x.js" })
        );

        let included_policy = ScanPolicy {
            include_excluded: true,
            user_excluded,
            ..ScanPolicy::default()
        };
        let included = scan_project(dir.path(), &included_policy).unwrap();
        assert_eq!(
            entry(&included, "ignored.txt").state,
            FileState::IndexedText
        );
        assert_eq!(entry(&included, "user.txt").state, FileState::IndexedText);
        let vendor = entry(&included, "node_modules/x.js");
        assert_eq!(vendor.state, FileState::Parsed);
        assert!(included.find_exact("node_modules/x.js").is_some());
        assert!(
            included
                .ucm
                .nodes
                .iter()
                .any(|node| node.name == "fromVendor")
        );
    }

    fn node<'a>(
        files: &'a crate::ProjectFiles,
        file: &str,
        name: &str,
        kind: UcmNodeKind,
    ) -> &'a UcmNode {
        files
            .ucm
            .nodes
            .iter()
            .find(|node| node.file == file && node.name == name && node.kind == kind)
            .unwrap_or_else(|| panic!("missing {kind:?} {name} in {file}"))
    }

    fn file_node<'a>(files: &'a crate::ProjectFiles, file: &str) -> &'a UcmNode {
        files
            .ucm
            .nodes
            .iter()
            .find(|node| node.kind == UcmNodeKind::File && node.file == file)
            .unwrap_or_else(|| panic!("missing file node {file}"))
    }

    fn unresolved_nodes<'a>(
        files: &'a crate::ProjectFiles,
        file: &str,
        name: &str,
    ) -> Vec<&'a UcmNode> {
        files
            .ucm
            .nodes
            .iter()
            .filter(|node| {
                node.file == file
                    && node.name == name
                    && node.attributes.get("ucm.unresolved") == Some(&Value::Bool(true))
            })
            .collect()
    }

    fn has_edge(
        files: &crate::ProjectFiles,
        from: &UcmNodeId,
        to: &UcmNodeId,
        kind: UcmEdgeKind,
    ) -> bool {
        files
            .ucm
            .edges
            .iter()
            .any(|edge| &edge.from == from && &edge.to == to && edge.kind == kind)
    }

    fn reference_fixture(root: &Path) {
        write(
            root,
            "src/a.ts",
            b"import { helper } from \"./b\";\n\nexport function callIt() {\n  helper();\n  missing();\n}\n",
        );
        write(root, "src/b.ts", b"export function helper() {}\n");
        write(root, "src/c.ts", b"export function dup() {}\n");
        write(root, "src/d.ts", b"export function dup() {}\n");
        write(
            root,
            "src/e.ts",
            b"export function caller() {\n  dup();\n}\n",
        );
        write(
            root,
            "src/f.ts",
            b"export function dup() {}\n\nexport function localCaller() {\n  dup();\n}\n",
        );
        write(
            root,
            "src/g.ts",
            b"export class Client {}\n\nexport function useClient() {\n  const client = new Client();\n  return client;\n}\n",
        );
    }

    #[test]
    fn provider_metadata_and_reference_resolution_are_recorded() {
        let dir = tempdir().unwrap();
        reference_fixture(dir.path());
        let files = scan_project(dir.path(), &ScanPolicy::default()).unwrap();

        let source_hash = entry(&files, "src/a.ts").file_hash.clone().unwrap();
        let file_a = file_node(&files, "src/a.ts");
        assert_eq!(file_a.attributes["provider.id"], "text");
        assert_eq!(file_a.attributes["file.hash"], source_hash);

        let module = files
            .ucm
            .nodes
            .iter()
            .find(|node| {
                node.kind == UcmNodeKind::Module && node.name == "./b" && node.file == "src/a.ts"
            })
            .unwrap();
        assert_eq!(module.start_line, 1);
        assert_eq!(module.attributes["provider.id"], "tree-sitter");
        assert_eq!(module.attributes["file.hash"], source_hash);
        assert!(
            module
                .attributes
                .get("provider.version")
                .and_then(Value::as_str)
                .is_some_and(|version| !version.is_empty())
        );
        assert_eq!(module.attributes["ucm.unresolved"], true);
        assert_eq!(module.confidence, UcmConfidence::Syntactic);
        let import_edge = files
            .ucm
            .edges
            .iter()
            .find(|edge| {
                edge.from == file_a.id && edge.to == module.id && edge.kind == UcmEdgeKind::Imports
            })
            .unwrap();
        assert_eq!(import_edge.origin, UcmOrigin::Grammar);
        assert_eq!(import_edge.confidence, UcmConfidence::Syntactic);
        assert_eq!(import_edge.attributes["provider.id"], "tree-sitter");
        assert_eq!(import_edge.attributes["file.hash"], source_hash);

        let call_it = node(&files, "src/a.ts", "callIt", UcmNodeKind::Function);
        let helper = node(&files, "src/b.ts", "helper", UcmNodeKind::Function);
        let resolved = files
            .ucm
            .edges
            .iter()
            .find(|edge| {
                edge.from == call_it.id && edge.to == helper.id && edge.kind == UcmEdgeKind::Calls
            })
            .unwrap();
        assert_eq!(resolved.origin, UcmOrigin::Grammar);
        assert_eq!(resolved.confidence, UcmConfidence::Heuristic);
        assert_eq!(resolved.attributes["provider.id"], "tree-sitter");
        assert_eq!(resolved.attributes["file.hash"], source_hash);

        let missing = unresolved_nodes(&files, "src/a.ts", "missing");
        assert_eq!(missing.len(), 1);
        let missing = missing[0];
        assert_eq!(missing.kind, UcmNodeKind::Other);
        assert_eq!(missing.confidence, UcmConfidence::Heuristic);
        assert_eq!(missing.attributes["provider.id"], "tree-sitter");
        assert_eq!(missing.attributes["file.hash"], source_hash);
        assert!(has_edge(
            &files,
            &call_it.id,
            &missing.id,
            UcmEdgeKind::Calls
        ));
        assert!(
            missing
                .attributes
                .get("candidates")
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty)
        );

        let caller = node(&files, "src/e.ts", "caller", UcmNodeKind::Function);
        let ambiguous = unresolved_nodes(&files, "src/e.ts", "dup");
        assert_eq!(ambiguous.len(), 1);
        let ambiguous = ambiguous[0];
        assert_eq!(ambiguous.kind, UcmNodeKind::Other);
        assert_eq!(
            ambiguous.attributes["file.hash"],
            entry(&files, "src/e.ts").file_hash.as_deref().unwrap()
        );
        assert_eq!(
            ambiguous.attributes["candidates"].as_array().unwrap().len(),
            3
        );
        assert!(has_edge(
            &files,
            &caller.id,
            &ambiguous.id,
            UcmEdgeKind::Calls
        ));

        let local_caller = node(&files, "src/f.ts", "localCaller", UcmNodeKind::Function);
        let local_dup = node(&files, "src/f.ts", "dup", UcmNodeKind::Function);
        assert!(has_edge(
            &files,
            &local_caller.id,
            &local_dup.id,
            UcmEdgeKind::Calls
        ));

        let client = node(&files, "src/g.ts", "Client", UcmNodeKind::Type);
        let use_client = node(&files, "src/g.ts", "useClient", UcmNodeKind::Function);
        let reference = files
            .ucm
            .edges
            .iter()
            .find(|edge| {
                edge.from == use_client.id
                    && edge.to == client.id
                    && edge.kind == UcmEdgeKind::References
            })
            .unwrap();
        assert_eq!(reference.confidence, UcmConfidence::Heuristic);
        assert_eq!(reference.attributes["provider.id"], "tree-sitter");
        assert_eq!(
            reference.attributes["file.hash"],
            entry(&files, "src/g.ts").file_hash.as_deref().unwrap()
        );
    }

    #[test]
    fn repeated_scans_are_deterministic() {
        let dir = tempdir().unwrap();
        reference_fixture(dir.path());
        let first = scan_project(dir.path(), &ScanPolicy::default()).unwrap();
        let second = scan_project(dir.path(), &ScanPolicy::default()).unwrap();
        assert_eq!(first.files, second.files);
        assert_eq!(first.ucm, second.ucm);
        assert_eq!(first.providers, second.providers);
    }

    struct FailingGrammar;

    impl LanguageProvider for FailingGrammar {
        fn info(&self) -> ProviderInfo {
            ProviderInfo {
                id: "failing".into(),
                version: "test".into(),
                origin: UcmOrigin::Grammar,
                languages: vec!["rust".into()],
                capabilities: ProviderCapabilities::default(),
            }
        }

        fn supports(&self, file: &SourceFile<'_>) -> bool {
            file.language == "rust"
        }

        fn extract(&self, _file: &SourceFile<'_>) -> Result<ProviderOutput, ProviderError> {
            Err(ProviderError::ParseFailed("simulated".to_owned()))
        }
    }

    #[test]
    fn provider_failure_is_a_file_error_and_other_files_still_scan() {
        let dir = tempdir().unwrap();
        write(dir.path(), "src/fail.rs", b"fn main() {}\n");
        write(dir.path(), "notes.txt", b"notes\n");
        let registry = ProviderRegistry::from_providers(vec![
            Box::new(FailingGrammar),
            Box::new(TextProvider),
        ]);
        let files =
            scan_project_with_registry(dir.path(), &ScanPolicy::default(), &registry).unwrap();
        let failed = entry(&files, "src/fail.rs");
        assert_eq!(failed.state, FileState::Error);
        assert_eq!(
            failed.reason.as_ref().map(|reason| reason.code),
            Some(FileReasonCode::ParseError)
        );
        assert!(
            failed
                .reason
                .as_ref()
                .and_then(|reason| reason.detail.as_deref())
                .is_some_and(|detail| detail.contains("simulated"))
        );
        assert_eq!(failed.language.as_deref(), Some("rust"));
        assert!(failed.file_hash.is_some());
        assert!(failed.encoding.is_some());
        assert_eq!(entry(&files, "notes.txt").state, FileState::IndexedText);
        assert_eq!(
            file_node(&files, "src/fail.rs").attributes["provider.id"],
            "text"
        );
        assert!(
            files
                .providers
                .iter()
                .any(|provider| provider.id == "failing")
        );
    }

    #[test]
    fn excluded_roots_are_pruned_even_when_excluded_files_are_included() {
        let dir = tempdir().unwrap();
        write(dir.path(), "src/app.ts", b"export function App() {}\n");
        write(dir.path(), "notes.txt", b"notes\n");
        write(dir.path(), ".engine-data/store.txt", b"engine state\n");
        write(
            dir.path(),
            ".engine-data/nested/session.json",
            b"engine session\n",
        );
        let policy = ScanPolicy {
            include_excluded: true,
            excluded_roots: vec![dir.path().join(".engine-data")],
            ..ScanPolicy::default()
        };

        let files = scan_project(dir.path(), &policy).unwrap();
        let paths: Vec<_> = files
            .files
            .iter()
            .map(|file| file.relative_path.as_str())
            .collect();
        assert_eq!(paths, ["notes.txt", "src/app.ts"]);
        assert!(files.errors.is_empty());
        assert!(
            files
                .ucm
                .nodes
                .iter()
                .all(|node| !node.file.starts_with(".engine-data/"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_directory_is_reported_as_a_walk_error() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempdir().unwrap();
        let locked = dir.path().join("locked");
        write(dir.path(), "locked/inner.txt", b"hidden\n");
        write(dir.path(), "ok.txt", b"ok\n");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let readable_as_root = fs::read_dir(&locked).is_ok();
        let result = scan_project(dir.path(), &ScanPolicy::default());
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();

        if readable_as_root {
            return;
        }
        let files = result.unwrap();
        assert!(
            files
                .files
                .iter()
                .all(|file| !file.relative_path.starts_with("locked/"))
        );
        assert!(
            files.errors.iter().any(|error| {
                error.path.as_deref() == Some("locked")
                    || error
                        .path
                        .as_deref()
                        .is_some_and(|path| path.starts_with("locked/"))
            }),
            "missing walk error in {:?}",
            files.errors
        );
        assert!(files.find_any("ok.txt").is_some());
    }

    #[cfg(unix)]
    #[test]
    fn backslash_and_slash_filenames_remain_distinct() {
        let dir = tempdir().unwrap();
        write(dir.path(), "a/b.txt", b"forward slash\n");
        write(dir.path(), "a\\b.txt", b"backslash\n");

        let files = scan_project(dir.path(), &ScanPolicy::default()).unwrap();
        assert_eq!(files.files.len(), 2);
        assert!(files.find_any("a/b.txt").is_some());
        assert!(files.find_any("a\\b.txt").is_some());
        assert!(
            files
                .files
                .iter()
                .any(|file| file.relative_path == "a/b.txt")
        );
        assert!(
            files
                .files
                .iter()
                .any(|file| file.relative_path == "a\\b.txt")
        );
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_filenames_are_distinct_error_entries() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;

        let dir = tempdir().unwrap();
        let first = dir.path().join(OsString::from_vec(b"bad\xFF.txt".to_vec()));
        if fs::write(&first, b"first\n").is_err() {
            // macOS APFS refuses non-UTF-8 file names.
            return;
        }
        let second = dir.path().join(OsString::from_vec(b"bad\xFE.txt".to_vec()));
        fs::write(&second, b"second\n").unwrap();

        let files = scan_project(dir.path(), &ScanPolicy::default()).unwrap();
        let errors: Vec<_> = files
            .files
            .iter()
            .filter(|file| file.state == FileState::Error)
            .collect();
        assert_eq!(errors.len(), 2);
        assert!(
            errors
                .iter()
                .all(|file| file.relative_path.starts_with("/non-utf8/"))
        );
        assert_ne!(errors[0].relative_path, errors[1].relative_path);
        assert!(
            errors
                .iter()
                .all(|file| file.reason.as_ref().is_some_and(|reason| {
                    reason.code == FileReasonCode::ReadError
                        && reason
                            .detail
                            .as_deref()
                            .is_some_and(|detail| detail.contains("UTF-8"))
                }))
        );
        assert!(
            files
                .ucm
                .nodes
                .iter()
                .all(|node| !node.file.starts_with("/non-utf8/"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn secure_open_refuses_symlinked_components() {
        let root = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let outside_file = outside.path().join("secret.txt");
        fs::write(&outside_file, b"secret\n").unwrap();
        write(root.path(), "normal.txt", b"normal\n");
        std::os::unix::fs::symlink(outside.path(), root.path().join("linkdir")).unwrap();
        std::os::unix::fs::symlink(&outside_file, root.path().join("linkfile")).unwrap();

        let secure = SecureRoot::open(&root.path().canonicalize().unwrap()).unwrap();
        assert!(secure.open_file(Path::new("linkdir/secret.txt")).is_err());
        assert!(secure.open_file(Path::new("linkfile")).is_err());
        assert!(secure.open_file(Path::new("normal.txt")).is_ok());
    }

    #[test]
    fn utf8_bom_binary_content_is_still_catalogued_as_binary() {
        let dir = tempdir().unwrap();
        write(dir.path(), "bom.txt", b"\xEF\xBB\xBFa\0b");

        let files = scan_project(dir.path(), &ScanPolicy::default()).unwrap();
        let file = entry(&files, "bom.txt");
        assert_eq!(file.state, FileState::Catalogued);
        assert_eq!(
            file.reason.as_ref().map(|reason| reason.code),
            Some(FileReasonCode::Binary)
        );
    }

    #[test]
    fn calls_and_references_do_not_resolve_to_docs_or_config() {
        let dir = tempdir().unwrap();
        write(dir.path(), "docs/API.md", b"# API\n");
        write(dir.path(), "config/app.yaml", b"ConfigKey: true\n");
        write(
            dir.path(),
            "src/app.ts",
            b"export function run() {\n  API();\n  ConfigKey;\n}\n",
        );

        let files = scan_project(dir.path(), &ScanPolicy::default()).unwrap();
        let run = files
            .ucm
            .nodes
            .iter()
            .find(|node| node.file == "src/app.ts" && node.name == "run")
            .unwrap();
        let doc = files
            .ucm
            .nodes
            .iter()
            .find(|node| node.file == "docs/API.md" && node.name == "API")
            .unwrap();
        let config = files
            .ucm
            .nodes
            .iter()
            .find(|node| node.file == "config/app.yaml" && node.name == "ConfigKey")
            .unwrap();
        assert!(!files.ucm.edges.iter().any(|edge| {
            edge.from == run.id && edge.to == doc.id && edge.kind == UcmEdgeKind::Calls
        }));
        assert!(!files.ucm.edges.iter().any(|edge| {
            edge.from == run.id && edge.to == config.id && edge.kind == UcmEdgeKind::References
        }));
        assert!(files.ucm.nodes.iter().any(|node| {
            node.file == "src/app.ts"
                && node.name == "API"
                && node.attributes.get("ucm.unresolved") == Some(&Value::Bool(true))
        }));
        assert!(files.ucm.nodes.iter().any(|node| {
            node.file == "src/app.ts"
                && node.name == "ConfigKey"
                && node.attributes.get("ucm.unresolved") == Some(&Value::Bool(true))
        }));
    }

    #[test]
    fn repeated_call_sites_share_one_edge_without_provider_conflicts() {
        let dir = tempdir().unwrap();
        write(
            dir.path(),
            "web/src/helpers.ts",
            b"export function helper() {}\n",
        );
        write(
            dir.path(),
            "web/src/app.ts",
            b"import { helper } from \"./helpers\";\n\nexport function run() {\n  helper();\n  helper();\n}\n",
        );

        let files = scan_project(dir.path(), &ScanPolicy::default()).unwrap();
        let run = files
            .ucm
            .nodes
            .iter()
            .find(|node| node.file == "web/src/app.ts" && node.name == "run")
            .unwrap();
        let helper = files
            .ucm
            .nodes
            .iter()
            .find(|node| node.file == "web/src/helpers.ts" && node.name == "helper")
            .unwrap();
        let edges: Vec<_> = files
            .ucm
            .edges
            .iter()
            .filter(|edge| {
                edge.from == run.id && edge.to == helper.id && edge.kind == UcmEdgeKind::Calls
            })
            .collect();
        assert_eq!(edges.len(), 1);
        let sites = edges[0]
            .attributes
            .get("source.sites")
            .and_then(Value::as_array)
            .expect("call site list");
        assert_eq!(sites.len(), 2);
        assert_ne!(sites[0], sites[1]);
        assert!(!edges[0].attributes.contains_key("ucm.conflicts"));
    }

    #[test]
    fn partial_grammar_recovery_retains_valid_symbols_and_marks_the_file_error() {
        let dir = tempdir().unwrap();
        write(
            dir.path(),
            "src/partial.ts",
            b"export function kept() { return 1; }\nexport function broken( {\n",
        );

        let files = scan_project(dir.path(), &ScanPolicy::default()).unwrap();
        let partial = entry(&files, "src/partial.ts");
        assert_eq!(partial.state, FileState::Error);
        assert_eq!(
            partial.reason.as_ref().map(|reason| reason.code),
            Some(FileReasonCode::ParseError)
        );
        assert!(
            files.ucm.nodes.iter().any(|node| {
                node.file == "src/partial.ts"
                    && node.kind == UcmNodeKind::Function
                    && node.name == "kept"
            }),
            "recovered facts should stay in the UCM"
        );
    }

    #[test]
    fn malformed_grammar_file_reports_a_parse_error_but_keeps_text_facts() {
        let dir = tempdir().unwrap();
        write(dir.path(), "src/broken.ts", b"export function broken( {");
        write(dir.path(), "src/ok.ts", b"export function ok() {}\n");

        let files = scan_project(dir.path(), &ScanPolicy::default()).unwrap();
        let broken = entry(&files, "src/broken.ts");
        assert_eq!(broken.state, FileState::Error);
        assert_eq!(
            broken.reason.as_ref().map(|reason| reason.code),
            Some(FileReasonCode::ParseError)
        );
        assert!(broken.file_hash.is_some());
        assert!(broken.encoding.is_some());
        assert_eq!(
            file_node(&files, "src/broken.ts").attributes["provider.id"],
            "text"
        );
        assert!(
            files
                .ucm
                .nodes
                .iter()
                .all(|node| { !(node.file == "src/broken.ts" && node.name == "broken") })
        );
        assert_eq!(entry(&files, "src/ok.ts").state, FileState::Parsed);
    }

    #[test]
    fn rescanning_reflects_changed_content_without_stale_facts() {
        let dir = tempdir().unwrap();
        write(
            dir.path(),
            "src/order.ts",
            b"export function oldOrder() {}\n",
        );
        let first = scan_project(dir.path(), &ScanPolicy::default()).unwrap();
        let first_hash = first.find_any("src/order.ts").unwrap().file_hash.clone();
        assert!(
            first
                .ucm
                .nodes
                .iter()
                .any(|node| node.file == "src/order.ts" && node.name == "oldOrder")
        );

        write(
            dir.path(),
            "src/order.ts",
            b"export function newOrder() {}\n\nexport function secondOrder() {}\n",
        );
        let second = scan_project(dir.path(), &ScanPolicy::default()).unwrap();
        assert_ne!(
            first_hash,
            second.find_any("src/order.ts").unwrap().file_hash
        );
        assert!(
            second
                .ucm
                .nodes
                .iter()
                .all(|node| !(node.file == "src/order.ts" && node.name == "oldOrder"))
        );
        assert!(
            second
                .ucm
                .nodes
                .iter()
                .any(|node| node.file == "src/order.ts" && node.name == "newOrder")
        );
        assert!(
            second
                .ucm
                .nodes
                .iter()
                .any(|node| node.file == "src/order.ts" && node.name == "secondOrder")
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_not_accounted_or_read() {
        let root = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let target = outside.path().join("secret.txt");
        fs::write(&target, b"secret\n").unwrap();
        write(root.path(), "inside.txt", b"inside\n");
        std::os::unix::fs::symlink(&target, root.path().join("link.txt")).unwrap();

        let files = scan_project(root.path(), &ScanPolicy::default()).unwrap();
        assert!(files.find_any("link.txt").is_none());
        assert!(files.find_any("inside.txt").is_some());
        assert!(
            files
                .files
                .iter()
                .all(|file| file.relative_path != "link.txt")
        );
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_file_is_reported_as_an_error_without_aborting_the_scan() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempdir().unwrap();
        let unreadable = dir.path().join("unreadable.txt");
        write(dir.path(), "unreadable.txt", b"secret\n");
        write(dir.path(), "ok.txt", b"ok\n");
        fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).unwrap();
        let readable_as_root = fs::read(&unreadable).is_ok();
        let result = scan_project(dir.path(), &ScanPolicy::default());
        fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o644)).unwrap();

        if readable_as_root {
            return;
        }
        let files = result.unwrap();
        let error = entry(&files, "unreadable.txt");
        assert_eq!(error.state, FileState::Error);
        assert_eq!(
            error.reason.as_ref().map(|reason| reason.code),
            Some(FileReasonCode::ReadError)
        );
        assert_eq!(entry(&files, "ok.txt").state, FileState::IndexedText);
    }
}
