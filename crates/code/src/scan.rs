//! Read-only project accounting, provider assembly and deterministic UCM resolution.

use crate::accounting::{
    DEFAULT_MAX_TEXT_BYTES, FileReason, FileReasonCode, FileState, binary_reason,
    catalogued_reason, decode_text,
};
use crate::inventory::{CodeError, ProjectFileInfo, ProjectFiles};
use engine_languages::{
    ProviderFailure, ProviderInfo, ProviderReference, ProviderRegistry, ProviderRun, SourceFile,
    detect_language, detect_language_with_content,
};
use engine_ucm::{
    UcmConfidence, UcmEdge, UcmEdgeKind, UcmGraph, UcmNode, UcmNodeId, UcmNodeKind, UcmOrigin,
};
use ignore::WalkBuilder;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanPolicy {
    pub include_excluded: bool,
    pub max_text_bytes: u64,
    pub user_excluded: BTreeSet<String>,
}

impl Default for ScanPolicy {
    fn default() -> Self {
        Self {
            include_excluded: false,
            max_text_bytes: DEFAULT_MAX_TEXT_BYTES,
            user_excluded: BTreeSet::new(),
        }
    }
}

/// Scan `root` under `policy`, returning the full file accounting and normalized UCM.
pub fn scan_project(root: &Path, policy: &ScanPolicy) -> Result<ProjectFiles, CodeError> {
    let registry = ProviderRegistry::new()?;
    scan_project_with_registry(root, policy, &registry)
}

pub(crate) fn scan_project_with_registry(
    root: &Path,
    policy: &ScanPolicy,
    registry: &ProviderRegistry,
) -> Result<ProjectFiles, CodeError> {
    let root = root.canonicalize()?;
    if !root.is_dir() {
        return Err(CodeError::NotDirectory(root));
    }

    let provider_infos = registry.providers();
    let (all_files, included_files) = enumerate_files(&root);
    let mut files = Vec::new();
    let mut ucm = UcmGraph::default();
    let mut pending_references = Vec::new();

    for (relative_path, path) in all_files {
        let path_language = detect_language(&relative_path).map(str::to_owned);
        let metadata = match fs::metadata(&path) {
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
        let size = metadata.len();

        if let Some(reason) = exclusion_reason(&relative_path, &included_files, policy) {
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

        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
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
        };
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
            info.origin == UcmOrigin::Grammar && info.languages.contains(&provider_language)
        });

        let source = SourceFile {
            relative_path: &relative_path,
            language: provider_language,
            text: &decoded.text,
            file_hash: &file_hash,
        };
        let ProviderRun { outputs, failures } = registry.extract_all(&source);
        let failure_detail = provider_failure_detail(&failures);
        let mut grammar_output = false;
        let mut text_output = false;

        for (info, mut output) in outputs {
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

    files.sort_by(|left, right| left.relative_path.cmp(&right.relative_path));
    resolve_references(&mut ucm, &mut pending_references);
    ucm.normalize();

    Ok(ProjectFiles {
        root,
        files,
        ucm,
        providers: provider_infos,
    })
}

fn enumerate_files(root: &Path) -> (BTreeMap<String, PathBuf>, BTreeSet<String>) {
    let all_files = walk_files(root, false);
    let included_files = walk_files(root, true).into_keys().collect::<BTreeSet<_>>();
    (all_files, included_files)
}

fn walk_files(root: &Path, apply_exclusions: bool) -> BTreeMap<String, PathBuf> {
    let mut builder = WalkBuilder::new(root);
    if apply_exclusions {
        builder
            .hidden(false)
            .ignore(true)
            .git_ignore(true)
            .git_global(true)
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
    builder.filter_entry(move |entry| {
        if entry.depth() == 0 {
            return true;
        }
        let name = entry.file_name().to_string_lossy();
        if name == ".git" {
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

    let mut files = BTreeMap::new();
    for entry in builder.build().flatten() {
        if !entry
            .file_type()
            .is_some_and(|file_type| file_type.is_file())
        {
            continue;
        }
        let path = entry.into_path();
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let relative = relative.to_string_lossy().replace('\\', "/");
        if !relative.is_empty() {
            files.insert(relative, path);
        }
    }
    files
}

fn exclusion_reason(
    relative_path: &str,
    included_files: &BTreeSet<String>,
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
    if included_files.contains(relative_path) {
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
        let normalized = entry.replace('\\', "/");
        let normalized = normalized.trim_start_matches("./").trim_end_matches('/');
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

fn sha256_hex(bytes: &[u8]) -> String {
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
            .then_with(|| left.provider.id.cmp(right.provider.id))
    });

    let definitions = build_definitions(ucm);
    for pending in pending.iter() {
        if pending.reference.kind == UcmEdgeKind::Imports {
            add_import(ucm, pending);
        } else {
            add_symbol_reference(ucm, &definitions, pending);
        }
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

fn add_import(ucm: &mut UcmGraph, pending: &PendingReference) {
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
    ucm.insert_edge(UcmEdge {
        from: reference.from.clone(),
        to: id,
        kind: UcmEdgeKind::Imports,
        origin: pending.provider.origin,
        confidence: UcmConfidence::Syntactic,
        attributes: reference_attributes(pending),
    });
}

fn add_symbol_reference(
    ucm: &mut UcmGraph,
    definitions: &BTreeMap<String, Vec<UcmNode>>,
    pending: &PendingReference,
) {
    let reference = &pending.reference;
    let candidates = definitions
        .get(&reference.name)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let same_file: Vec<&UcmNode> = candidates
        .iter()
        .filter(|node| node.file == reference.file)
        .collect();
    let target = if same_file.len() == 1 {
        Some(same_file[0])
    } else if same_file.is_empty() && candidates.len() == 1 {
        Some(&candidates[0])
    } else {
        None
    };

    if let Some(target) = target {
        ucm.insert_edge(UcmEdge {
            from: reference.from.clone(),
            to: target.id.clone(),
            kind: reference.kind,
            origin: pending.provider.origin,
            confidence: UcmConfidence::Heuristic,
            attributes: reference_attributes(pending),
        });
        return;
    }

    let (reason, candidate_details) = if candidates.is_empty() {
        ("missing", Vec::new())
    } else {
        let mut sorted = candidates.iter().collect::<Vec<_>>();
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
    ucm.insert_edge(UcmEdge {
        from: reference.from.clone(),
        to: id,
        kind: reference.kind,
        origin: pending.provider.origin,
        confidence: UcmConfidence::Heuristic,
        attributes: reference_attributes(pending),
    });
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
    attributes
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

        let provider_ids: Vec<_> = files.providers.iter().map(|info| info.id).collect();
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
                id: "failing",
                version: "test",
                origin: UcmOrigin::Grammar,
                languages: vec!["rust"],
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
