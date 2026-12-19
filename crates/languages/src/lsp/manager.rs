use super::catalog::{LspServerDescriptor, catalog};
use super::client::{
    LspCapabilities, LspClient, normalize_document_symbols, normalize_workspace_symbols,
};
use super::command::{parse_command_line, resolve_program};
use super::facts::{SymbolSource, symbol_node};
use super::settings::LspServerSetting;
use super::status::{LanguageServerState, LanguageServerStatus, detect_language_servers};
use super::uri::{file_uri, relative_from_uri};
use crate::{ProviderCapabilities, ProviderInfo, ProviderOutput};
use engine_ucm::{UcmGraph, UcmOrigin};
use lsp_types::{
    DidChangeTextDocumentParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams,
    TextDocumentContentChangeEvent, TextDocumentIdentifier, TextDocumentItem, Uri,
    VersionedTextDocumentIdentifier,
    notification::{DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument},
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};

#[derive(Debug, Clone, Copy)]
pub struct LspSourceFile<'a> {
    pub relative_path: &'a str,
    pub language: &'a str,
    pub text: &'a str,
    pub file_hash: &'a str,
}

#[derive(Debug, Clone)]
pub struct LspContribution {
    pub provider: ProviderInfo,
    pub output: ProviderOutput,
}

#[derive(Default)]
struct ManagerState {
    sessions: BTreeMap<String, Session>,
    failures: BTreeMap<String, String>,
    closed: bool,
}

struct Session {
    client: LspClient,
    provider: ProviderInfo,
    capabilities: LspCapabilities,
    open_documents: BTreeMap<String, OpenDocument>,
}

struct OpenDocument {
    uri: Uri,
    language_id: String,
    version: i32,
    text: String,
}

struct Target<'a> {
    uri: Uri,
    language_id: String,
    file: LspSourceFile<'a>,
}

pub struct LspManager {
    root: PathBuf,
    settings: Vec<LspServerSetting>,
    timeouts: super::client::LspTimeouts,
    limits: super::client::LspLimits,
    state: Mutex<ManagerState>,
    statuses: RwLock<Vec<LanguageServerStatus>>,
    wanted_languages: BTreeSet<String>,
}

impl LspManager {
    pub fn new(
        root: &Path,
        settings: Vec<LspServerSetting>,
        timeouts: super::client::LspTimeouts,
        limits: super::client::LspLimits,
    ) -> Self {
        let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let statuses = detect_language_servers(Some(&root), &settings, None);
        let mut wanted_languages = BTreeSet::new();
        for descriptor in catalog() {
            if settings
                .iter()
                .any(|setting| setting.server_id == descriptor.id && setting.enabled)
            {
                wanted_languages.extend(
                    descriptor
                        .languages
                        .iter()
                        .map(|language| (*language).to_owned()),
                );
            }
        }
        Self {
            root,
            settings,
            timeouts,
            limits,
            state: Mutex::new(ManagerState::default()),
            statuses: RwLock::new(statuses),
            wanted_languages,
        }
    }

    pub fn statuses(&self) -> Vec<LanguageServerStatus> {
        self.statuses
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn wanted_languages(&self) -> BTreeSet<String> {
        self.wanted_languages.clone()
    }

    pub fn collect(
        &self,
        ucm: &UcmGraph,
        files: &[LspSourceFile<'_>],
        cancelled: &dyn Fn() -> bool,
    ) -> Vec<LspContribution> {
        if cancelled() {
            return Vec::new();
        }
        let mut deduped = files.to_vec();
        deduped.sort_by(|left, right| left.relative_path.cmp(right.relative_path));
        deduped.dedup_by(|left, right| left.relative_path == right.relative_path);
        let mut state = self.lock_state();
        if state.closed {
            return Vec::new();
        }
        let mut contributions = Vec::new();
        for descriptor in catalog() {
            if cancelled() {
                break;
            }
            let Some(setting) = self
                .settings
                .iter()
                .find(|setting| setting.server_id == descriptor.id)
            else {
                continue;
            };
            if !setting.enabled {
                continue;
            }
            let server_files = deduped
                .iter()
                .copied()
                .filter(|file| descriptor.languages.contains(&file.language))
                .collect::<Vec<_>>();
            if server_files.is_empty() || state.failures.contains_key(descriptor.id) {
                continue;
            }
            if !state.sessions.contains_key(descriptor.id) {
                let command = match self.resolve_command(descriptor) {
                    Ok(command) => command,
                    Err(reason) => {
                        self.mark_missing(descriptor.id, reason);
                        continue;
                    }
                };
                self.mark_starting(descriptor.id);
                match self.start_session(descriptor, command) {
                    Ok(session) => {
                        state.sessions.insert(descriptor.id.to_owned(), session);
                    }
                    Err(reason) => {
                        self.mark_failed(descriptor.id, reason.clone());
                        state.failures.insert(descriptor.id.to_owned(), reason);
                        continue;
                    }
                }
            }
            let (result, provider) = {
                let session = state
                    .sessions
                    .get_mut(descriptor.id)
                    .expect("session inserted above");
                let result = self.run_session(session, &server_files, ucm, cancelled);
                (result, session.provider.clone())
            };
            match result {
                Ok(Some(output)) => {
                    self.mark_ready(descriptor.id, provider.capabilities);
                    contributions.push(LspContribution { provider, output });
                }
                Ok(None) => {
                    self.mark_ready(descriptor.id, provider.capabilities);
                    break;
                }
                Err(reason) => {
                    state.sessions.remove(descriptor.id);
                    state
                        .failures
                        .insert(descriptor.id.to_owned(), reason.clone());
                    self.mark_failed(descriptor.id, reason);
                }
            }
        }
        contributions.sort_by(|left, right| left.provider.id.cmp(&right.provider.id));
        contributions
    }

    pub fn close(&self) {
        let mut state = self.lock_state();
        if state.closed {
            return;
        }
        state.closed = true;
        let sessions = std::mem::take(&mut state.sessions);
        drop(state);
        for (_, mut session) in sessions {
            let _ = session.client.shutdown();
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, ManagerState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn resolve_command(&self, descriptor: &LspServerDescriptor) -> Result<Vec<String>, String> {
        let setting = self
            .settings
            .iter()
            .find(|setting| setting.server_id == descriptor.id)
            .ok_or_else(|| format!("{} is not configured", descriptor.name))?;
        let effective = setting
            .command
            .clone()
            .unwrap_or_else(|| descriptor.default_command.to_owned());
        let tokens = parse_command_line(&effective)
            .map_err(|error| format!("{}: {error}", descriptor.name))?;
        let Some(program) = tokens.first() else {
            return Err(format!("{}: command line is empty", descriptor.name));
        };
        let executable = resolve_program(program, Some(&self.root), None)
            .map_err(|error| format!("{}: {error}", descriptor.name))?;
        let mut command = vec![executable.to_string_lossy().into_owned()];
        command.extend(tokens.into_iter().skip(1));
        Ok(command)
    }

    fn start_session(
        &self,
        descriptor: &LspServerDescriptor,
        command: Vec<String>,
    ) -> Result<Session, String> {
        let mut client = LspClient::start(
            &command,
            &self.root,
            self.timeouts,
            self.limits.max_message_bytes,
        )
        .map_err(|error| format!("{}: {error}", descriptor.name))?;
        let initialized = client
            .initialize()
            .map_err(|error| format!("{}: {error}", descriptor.name))?;
        let capabilities = LspCapabilities::from_server(&initialized.capabilities);
        let version = initialized
            .server_info
            .as_ref()
            .and_then(|info| info.version.clone())
            .unwrap_or_else(|| "unknown".to_owned());
        let provider = ProviderInfo {
            id: format!("lsp:{}", descriptor.id),
            version,
            origin: UcmOrigin::Lsp,
            languages: descriptor
                .languages
                .iter()
                .map(|language| (*language).to_owned())
                .collect(),
            capabilities: provider_capabilities(capabilities),
        };
        Ok(Session {
            client,
            provider,
            capabilities,
            open_documents: BTreeMap::new(),
        })
    }

    fn run_session<'a>(
        &self,
        session: &mut Session,
        files: &[LspSourceFile<'a>],
        ucm: &UcmGraph,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<ProviderOutput>, String> {
        let mut targets = BTreeMap::new();
        for file in files {
            let Some(language_id) = lsp_language_id(file.language) else {
                continue;
            };
            let Ok(uri) = file_uri(&self.root, file.relative_path) else {
                continue;
            };
            targets
                .entry(uri.as_str().to_owned())
                .or_insert_with(|| Target {
                    uri,
                    language_id: language_id.to_owned(),
                    file: *file,
                });
        }
        if cancelled() {
            return Ok(None);
        }
        sync_documents(session, &targets)?;
        if cancelled() {
            return Ok(None);
        }
        let mut symbols = Vec::new();
        let mut queries = 0_usize;
        if session.capabilities.document_symbols {
            for target in targets.values() {
                if queries >= self.limits.max_queries {
                    break;
                }
                if cancelled() {
                    return Ok(None);
                }
                queries += 1;
                let response = session
                    .client
                    .document_symbols(&target.uri)
                    .map_err(|error| error.to_string())?;
                symbols.extend(normalize_document_symbols(&target.uri, response));
            }
        }
        if session.capabilities.workspace_symbols && queries < self.limits.max_queries {
            if cancelled() {
                return Ok(None);
            }
            let response = session
                .client
                .workspace_symbols("")
                .map_err(|error| error.to_string())?;
            symbols.extend(normalize_workspace_symbols(response));
        }
        symbols.sort_by(|left, right| {
            left.uri
                .as_str()
                .cmp(right.uri.as_str())
                .then_with(|| left.range.start.line.cmp(&right.range.start.line))
                .then_with(|| left.range.start.character.cmp(&right.range.start.character))
                .then_with(|| left.range.end.line.cmp(&right.range.end.line))
                .then_with(|| left.range.end.character.cmp(&right.range.end.character))
                .then_with(|| left.name.cmp(&right.name))
                .then_with(|| left.container_name.cmp(&right.container_name))
        });
        symbols.dedup_by(|left, right| {
            left.uri == right.uri
                && left.name == right.name
                && left.kind == right.kind
                && left.range == right.range
                && left.container_name == right.container_name
        });
        symbols.truncate(self.limits.max_symbols);
        let files_by_path = targets
            .values()
            .map(|target| (target.file.relative_path, &target.file))
            .collect::<BTreeMap<_, _>>();
        let server_id = session
            .provider
            .id
            .strip_prefix("lsp:")
            .unwrap_or(&session.provider.id);
        let mut nodes = Vec::new();
        for symbol in symbols {
            let Some(relative) = relative_from_uri(&self.root, &symbol.uri) else {
                continue;
            };
            let Some(file) = files_by_path.get(relative.as_str()) else {
                continue;
            };
            let source = SymbolSource {
                relative_path: file.relative_path,
                language: file.language,
                text: file.text,
                file_hash: file.file_hash,
            };
            if let Some(node) = symbol_node(server_id, &session.provider, &source, &symbol, ucm) {
                nodes.push(node);
            }
        }
        nodes.sort_by(|left, right| left.id.cmp(&right.id));
        Ok(Some(ProviderOutput {
            nodes,
            ..ProviderOutput::default()
        }))
    }

    fn mark_starting(&self, id: &str) {
        self.update_status(id, |status| {
            status.state = LanguageServerState::Starting;
            status.reason = None;
            status.capabilities = None;
        });
    }

    fn mark_missing(&self, id: &str, reason: String) {
        self.update_status(id, |status| {
            status.state = LanguageServerState::Missing;
            status.reason = Some(reason);
            status.executable = None;
            status.capabilities = None;
        });
    }

    fn mark_ready(&self, id: &str, capabilities: ProviderCapabilities) {
        self.update_status(id, |status| {
            status.state = LanguageServerState::Ready;
            status.reason = None;
            status.capabilities = Some(capabilities);
        });
    }

    fn mark_failed(&self, id: &str, reason: String) {
        self.update_status(id, |status| {
            status.state = LanguageServerState::Failed;
            status.reason = Some(reason);
            status.capabilities = None;
        });
    }

    fn update_status(&self, id: &str, update: impl FnOnce(&mut LanguageServerStatus)) {
        let mut statuses = self
            .statuses
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(status) = statuses.iter_mut().find(|status| status.id == id) {
            update(status);
        }
    }
}

impl Drop for LspManager {
    fn drop(&mut self) {
        self.close();
    }
}

fn provider_capabilities(capabilities: LspCapabilities) -> ProviderCapabilities {
    let symbols = capabilities.document_symbols || capabilities.workspace_symbols;
    ProviderCapabilities {
        structure: symbols,
        symbols,
        references: capabilities.references,
        calls: capabilities.call_hierarchy,
        types: capabilities.type_definition,
        docs: capabilities.hover,
    }
}

fn lsp_language_id(language: &str) -> Option<&'static str> {
    match language {
        "typescript" => Some("typescript"),
        "tsx" => Some("typescriptreact"),
        "javascript" => Some("javascript"),
        "python" => Some("python"),
        "java" => Some("java"),
        "rust" => Some("rust"),
        "go" => Some("go"),
        _ => None,
    }
}

fn sync_documents(
    session: &mut Session,
    targets: &BTreeMap<String, Target<'_>>,
) -> Result<(), String> {
    let removed = session
        .open_documents
        .keys()
        .filter(|key| !targets.contains_key(*key))
        .cloned()
        .collect::<Vec<_>>();
    for key in removed {
        let Some(document) = session.open_documents.remove(&key) else {
            continue;
        };
        session
            .client
            .notify::<DidCloseTextDocument>(DidCloseTextDocumentParams {
                text_document: TextDocumentIdentifier { uri: document.uri },
            })
            .map_err(|error| error.to_string())?;
    }
    for (key, target) in targets {
        enum Action {
            Open,
            Change(i32),
            Reopen(i32),
            Unchanged,
        }
        let action = match session.open_documents.get(key) {
            Some(document) if document.language_id != target.language_id => {
                Action::Reopen(document.version + 1)
            }
            Some(document) if document.text != target.file.text => {
                Action::Change(document.version + 1)
            }
            Some(_) => Action::Unchanged,
            None => Action::Open,
        };
        match action {
            Action::Open => {
                session
                    .client
                    .notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
                        text_document: TextDocumentItem {
                            uri: target.uri.clone(),
                            language_id: target.language_id.clone(),
                            version: 1,
                            text: target.file.text.to_owned(),
                        },
                    })
                    .map_err(|error| error.to_string())?;
                session.open_documents.insert(
                    key.clone(),
                    OpenDocument {
                        uri: target.uri.clone(),
                        language_id: target.language_id.clone(),
                        version: 1,
                        text: target.file.text.to_owned(),
                    },
                );
            }
            Action::Change(version) => {
                session
                    .client
                    .notify::<DidChangeTextDocument>(DidChangeTextDocumentParams {
                        text_document: VersionedTextDocumentIdentifier {
                            uri: target.uri.clone(),
                            version,
                        },
                        content_changes: vec![TextDocumentContentChangeEvent {
                            range: None,
                            range_length: None,
                            text: target.file.text.to_owned(),
                        }],
                    })
                    .map_err(|error| error.to_string())?;
                if let Some(document) = session.open_documents.get_mut(key) {
                    document.version = version;
                    document.text = target.file.text.to_owned();
                }
            }
            Action::Reopen(version) => {
                session
                    .client
                    .notify::<DidCloseTextDocument>(DidCloseTextDocumentParams {
                        text_document: TextDocumentIdentifier {
                            uri: target.uri.clone(),
                        },
                    })
                    .map_err(|error| error.to_string())?;
                session
                    .client
                    .notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
                        text_document: TextDocumentItem {
                            uri: target.uri.clone(),
                            language_id: target.language_id.clone(),
                            version,
                            text: target.file.text.to_owned(),
                        },
                    })
                    .map_err(|error| error.to_string())?;
                session.open_documents.insert(
                    key.clone(),
                    OpenDocument {
                        uri: target.uri.clone(),
                        language_id: target.language_id.clone(),
                        version,
                        text: target.file.text.to_owned(),
                    },
                );
            }
            Action::Unchanged => {}
        }
    }
    Ok(())
}
