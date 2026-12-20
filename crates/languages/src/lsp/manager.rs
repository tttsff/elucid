use super::catalog::{LspServerDescriptor, catalog};
use super::client::{
    LspCapabilities, LspClient, LspSymbol, normalize_definition_response,
    normalize_document_symbols, normalize_workspace_symbols,
};
use super::command::{parse_command_line, resolve_program};
use super::facts::{
    SymbolSource, edge_kind_allows_node, hover_documentation, is_unresolved, node_kind,
    symbol_node, symbol_query_position, word_at_lsp,
};
use super::position::{lsp_position_to_ucm, ucm_position_to_lsp};
use super::settings::LspServerSetting;
use super::status::{LanguageServerState, LanguageServerStatus, detect_language_servers};
use super::uri::{file_uri, relative_from_uri};
use crate::{ProviderCapabilities, ProviderInfo, ProviderOutput};
use engine_ucm::{
    UcmConfidence, UcmEdge, UcmEdgeKind, UcmGraph, UcmNode, UcmNodeId, UcmNodeKind, UcmOrigin,
};
use lsp_types::{
    CallHierarchyItem, DidChangeTextDocumentParams, DidCloseTextDocumentParams,
    DidOpenTextDocumentParams, Location, Position, TextDocumentContentChangeEvent,
    TextDocumentIdentifier, TextDocumentItem, Uri, VersionedTextDocumentIdentifier,
    notification::{DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument},
};
use serde_json::{Value, json};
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

struct QueryBudget {
    used: usize,
    limit: usize,
}

impl QueryBudget {
    fn new(limit: usize) -> Self {
        Self { used: 0, limit }
    }

    fn take(&mut self) -> bool {
        if self.used >= self.limit {
            false
        } else {
            self.used += 1;
            true
        }
    }
}

struct SymbolFact {
    symbol: LspSymbol,
    node_index: usize,
    position: Option<Position>,
}

struct GrammarSite {
    uri: Uri,
    position: Position,
    line: u32,
    column: u32,
    joins: BTreeSet<(UcmNodeId, UcmEdgeKind)>,
}

#[derive(Default)]
struct EdgeSet {
    sites: BTreeMap<(UcmNodeId, UcmNodeId, UcmEdgeKind), BTreeSet<(u32, u32)>>,
}

impl EdgeSet {
    fn add(&mut self, from: UcmNodeId, to: UcmNodeId, kind: UcmEdgeKind, site: (u32, u32)) {
        self.sites.entry((from, to, kind)).or_default().insert(site);
    }

    fn contains(&self, from: &UcmNodeId, to: &UcmNodeId, kind: UcmEdgeKind) -> bool {
        self.sites.contains_key(&(from.clone(), to.clone(), kind))
    }
}

pub struct LspManager {
    root: PathBuf,
    settings: Vec<LspServerSetting>,
    timeouts: super::client::LspTimeouts,
    limits: super::client::LspLimits,
    state: Mutex<ManagerState>,
    collect_guard: Mutex<()>,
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
            collect_guard: Mutex::new(()),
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
        let _collect_guard = self
            .collect_guard
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if self.lock_state().closed {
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
            if server_files.is_empty() {
                continue;
            }
            // Only touch the session map under the lock; server startup, document sync and
            // all LSP requests run outside it so close() is never blocked by a slow server.
            let mut session = {
                let mut state = self.lock_state();
                if state.closed {
                    return contributions;
                }
                if state.failures.contains_key(descriptor.id) {
                    continue;
                }
                state.sessions.remove(descriptor.id)
            };
            if session.is_none() {
                let command = match self.resolve_command(descriptor) {
                    Ok(command) => command,
                    Err(reason) => {
                        self.mark_missing(descriptor.id, reason);
                        continue;
                    }
                };
                self.mark_starting(descriptor.id);
                match self.start_session(descriptor, command) {
                    Ok(started) => session = Some(started),
                    Err(reason) => {
                        self.mark_failed(descriptor.id, reason.clone());
                        let mut state = self.lock_state();
                        if state.closed {
                            return contributions;
                        }
                        if !transient_lsp_failure(&reason) {
                            state.failures.insert(descriptor.id.to_owned(), reason);
                        }
                        continue;
                    }
                }
            }
            let Some(mut session) = session else {
                continue;
            };
            let provider = session.provider.clone();
            let result = self.run_session(&mut session, &server_files, ucm, cancelled);
            let mut state = self.lock_state();
            if state.closed {
                drop(state);
                let _ = session.client.shutdown();
                return contributions;
            }
            match result {
                Ok(Some(output)) => {
                    state.sessions.insert(descriptor.id.to_owned(), session);
                    drop(state);
                    self.mark_ready(descriptor.id, provider.capabilities);
                    contributions.push(LspContribution { provider, output });
                }
                Ok(None) => {
                    state.sessions.insert(descriptor.id.to_owned(), session);
                    drop(state);
                    self.mark_ready(descriptor.id, provider.capabilities);
                    break;
                }
                Err(reason) => {
                    if !transient_lsp_failure(&reason) {
                        state
                            .failures
                            .insert(descriptor.id.to_owned(), reason.clone());
                    }
                    drop(state);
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
        let capabilities = client.capabilities().ok_or_else(|| {
            format!(
                "{} did not report capabilities after initialize",
                descriptor.name
            )
        })?;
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
        let files_by_path = targets
            .values()
            .map(|target| (target.file.relative_path, &target.file))
            .collect::<BTreeMap<_, _>>();
        let mut budget = QueryBudget::new(self.limits.max_queries);
        let mut symbols = Vec::new();
        if session.capabilities.document_symbols {
            for target in targets.values() {
                if cancelled() {
                    return Ok(None);
                }
                if !budget.take() {
                    break;
                }
                let response = session
                    .client
                    .document_symbols(&target.uri)
                    .map_err(|error| error.to_string())?;
                symbols.extend(normalize_document_symbols(&target.uri, response));
            }
        }
        if session.capabilities.workspace_symbols {
            if cancelled() {
                return Ok(None);
            }
            if budget.take() {
                let response = session
                    .client
                    .workspace_symbols("")
                    .map_err(|error| error.to_string())?;
                symbols.extend(normalize_workspace_symbols(response));
            }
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
        let server_id = session
            .provider
            .id
            .strip_prefix("lsp:")
            .unwrap_or(&session.provider.id);
        let mut facts = Vec::new();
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
            let Some(node) = symbol_node(server_id, &session.provider, &source, &symbol, ucm)
            else {
                continue;
            };
            let position = symbol_query_position(file.text, &symbol);
            let node_index = nodes.len();
            nodes.push(node);
            facts.push(SymbolFact {
                symbol,
                node_index,
                position,
            });
        }
        let mut effective_nodes = ucm.nodes.clone();
        for node in &nodes {
            if let Some(existing) = effective_nodes
                .iter_mut()
                .find(|candidate| candidate.id == node.id)
            {
                *existing = node.clone();
            } else {
                effective_nodes.push(node.clone());
            }
        }
        let mut edges = EdgeSet::default();
        let mut type_fallbacks: BTreeMap<(UcmNodeId, UcmNodeId), BTreeSet<(u32, u32)>> =
            BTreeMap::new();

        if session.capabilities.definition {
            let sites = grammar_reference_sites(&effective_nodes, &files_by_path, ucm, &self.root);
            for site in sites.values() {
                if cancelled() {
                    return Ok(None);
                }
                if !budget.take() {
                    break;
                }
                let response = session
                    .client
                    .definition(&site.uri, site.position)
                    .map_err(|error| error.to_string())?;
                for location in normalize_definition_response(response) {
                    for (from, kind) in &site.joins {
                        if let Some(target) = node_at_location(
                            &effective_nodes,
                            &files_by_path,
                            &self.root,
                            &location,
                            |node_kind| edge_kind_allows_node(*kind, node_kind),
                        ) {
                            edges.add(
                                from.clone(),
                                target.id.clone(),
                                *kind,
                                (site.line, site.column),
                            );
                        }
                    }
                }
            }
        }

        if session.capabilities.hover {
            for fact in &facts {
                let Some(position) = fact.position else {
                    continue;
                };
                let Some(relative) = relative_from_uri(&self.root, &fact.symbol.uri) else {
                    continue;
                };
                if !files_by_path.contains_key(relative.as_str()) {
                    continue;
                }
                if cancelled() {
                    return Ok(None);
                }
                if !budget.take() {
                    break;
                }
                let response = session
                    .client
                    .hover(&fact.symbol.uri, position)
                    .map_err(|error| error.to_string())?;
                if let Some(hover) = response
                    && let Some(doc) = hover_documentation(&hover)
                {
                    nodes[fact.node_index]
                        .attributes
                        .insert("doc".to_owned(), json!(doc));
                }
            }
        }

        if session.capabilities.references {
            for fact in &facts {
                let Some(position) = fact.position else {
                    continue;
                };
                let Some(relative) = relative_from_uri(&self.root, &fact.symbol.uri) else {
                    continue;
                };
                if !files_by_path.contains_key(relative.as_str()) {
                    continue;
                }
                if cancelled() {
                    return Ok(None);
                }
                if !budget.take() {
                    break;
                }
                let response = session
                    .client
                    .references(&fact.symbol.uri, position)
                    .map_err(|error| error.to_string())?;
                for location in response.unwrap_or_default() {
                    if location.uri == fact.symbol.uri
                        && location.range.start == fact.symbol.selection_range.start
                    {
                        continue;
                    }
                    let Some(location_relative) = relative_from_uri(&self.root, &location.uri)
                    else {
                        continue;
                    };
                    let Some(location_file) = files_by_path.get(location_relative.as_str()) else {
                        continue;
                    };
                    let Ok((line, column)) =
                        lsp_position_to_ucm(location_file.text, location.range.start)
                    else {
                        continue;
                    };
                    let Some(source_node) =
                        enclosing_node(&effective_nodes, location_file.relative_path, line, column)
                    else {
                        continue;
                    };
                    edges.add(
                        source_node.id.clone(),
                        nodes[fact.node_index].id.clone(),
                        UcmEdgeKind::References,
                        (line, column),
                    );
                }
            }
        }

        if session.capabilities.type_definition {
            for fact in &facts {
                let Some(position) = fact.position else {
                    continue;
                };
                let Some(relative) = relative_from_uri(&self.root, &fact.symbol.uri) else {
                    continue;
                };
                let Some(file) = files_by_path.get(relative.as_str()) else {
                    continue;
                };
                if cancelled() {
                    return Ok(None);
                }
                if !budget.take() {
                    break;
                }
                let response = session
                    .client
                    .type_definition(&fact.symbol.uri, position)
                    .map_err(|error| error.to_string())?;
                for location in normalize_definition_response(response) {
                    let Some(target) = node_at_location(
                        &effective_nodes,
                        &files_by_path,
                        &self.root,
                        &location,
                        |kind| kind == UcmNodeKind::Type,
                    ) else {
                        continue;
                    };
                    if target.id == nodes[fact.node_index].id {
                        continue;
                    }
                    let from = nodes[fact.node_index].id.clone();
                    let sites = grammar_type_reference_sites(ucm, &from, &target.id);
                    let fallback = lsp_position_to_ucm(file.text, position).ok();
                    if sites.is_empty() && fallback.is_none() {
                        continue;
                    }
                    let entry = type_fallbacks.entry((from, target.id.clone())).or_default();
                    if sites.is_empty() {
                        if let Some(site) = fallback {
                            entry.insert(site);
                        }
                    } else {
                        entry.extend(sites);
                    }
                }
            }
        }

        if session.capabilities.call_hierarchy {
            for fact in &facts {
                if !matches!(
                    nodes[fact.node_index].kind,
                    UcmNodeKind::Function | UcmNodeKind::Method
                ) {
                    continue;
                }
                let Some(position) = fact.position else {
                    continue;
                };
                let Some(relative) = relative_from_uri(&self.root, &fact.symbol.uri) else {
                    continue;
                };
                let Some(file) = files_by_path.get(relative.as_str()) else {
                    continue;
                };
                if cancelled() {
                    return Ok(None);
                }
                if !budget.take() {
                    break;
                }
                let response = session
                    .client
                    .prepare_call_hierarchy(&fact.symbol.uri, position)
                    .map_err(|error| error.to_string())?;
                let items = response.unwrap_or_default();
                let Some(item) = items
                    .iter()
                    .find(|item| item.name == fact.symbol.name && item.uri == fact.symbol.uri)
                    .or_else(|| items.first())
                    .cloned()
                else {
                    continue;
                };
                if cancelled() {
                    return Ok(None);
                }
                if budget.take() {
                    let outgoing = session
                        .client
                        .outgoing_calls(&item)
                        .map_err(|error| error.to_string())?;
                    for call in outgoing.unwrap_or_default() {
                        let Some(target) = node_for_call_item(
                            &effective_nodes,
                            &files_by_path,
                            &self.root,
                            &call.to,
                        ) else {
                            continue;
                        };
                        for range in call.from_ranges {
                            if let Ok(site) = lsp_position_to_ucm(file.text, range.start) {
                                edges.add(
                                    nodes[fact.node_index].id.clone(),
                                    target.id.clone(),
                                    UcmEdgeKind::Calls,
                                    site,
                                );
                            }
                        }
                    }
                }
                if cancelled() {
                    return Ok(None);
                }
                if budget.take() {
                    let incoming = session
                        .client
                        .incoming_calls(&item)
                        .map_err(|error| error.to_string())?;
                    for call in incoming.unwrap_or_default() {
                        let Some(caller) = node_for_call_item(
                            &effective_nodes,
                            &files_by_path,
                            &self.root,
                            &call.from,
                        ) else {
                            continue;
                        };
                        let Some(caller_file) = files_by_path.get(caller.file.as_str()) else {
                            continue;
                        };
                        for range in call.from_ranges {
                            if let Ok(site) = lsp_position_to_ucm(caller_file.text, range.start) {
                                edges.add(
                                    caller.id.clone(),
                                    nodes[fact.node_index].id.clone(),
                                    UcmEdgeKind::Calls,
                                    site,
                                );
                            }
                        }
                    }
                }
            }
        }

        for ((from, to), sites) in type_fallbacks {
            if edges.contains(&from, &to, UcmEdgeKind::References) {
                continue;
            }
            for site in sites {
                edges.add(from.clone(), to.clone(), UcmEdgeKind::References, site);
            }
        }

        let output_edges =
            finish_edges(&edges, &effective_nodes, &files_by_path, &session.provider);
        nodes.sort_by(|left, right| left.id.cmp(&right.id));
        Ok(Some(ProviderOutput {
            nodes,
            edges: output_edges,
            references: Vec::new(),
            partial_parse: false,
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

fn transient_lsp_failure(reason: &str) -> bool {
    // A request timeout is commonly load-induced; do not disable the provider
    // for the manager's whole lifetime. Hard spawn/protocol failures stay
    // sticky so a broken server cannot be restarted on every collection.
    reason.contains("timed out")
}

fn provider_capabilities(capabilities: LspCapabilities) -> ProviderCapabilities {
    let symbols = capabilities.document_symbols || capabilities.workspace_symbols;
    // `textDocument/definition` resolves grammar call and reference sites even
    // when the server exposes no symbol or reference capability. Those facts
    // are resolved call/reference edges, so advertise them rather than
    // publishing a provider that appears to contribute nothing.
    let definitions = capabilities.definition;
    ProviderCapabilities {
        structure: symbols,
        symbols,
        references: capabilities.references || definitions,
        calls: capabilities.call_hierarchy || definitions,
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

fn grammar_type_reference_sites(
    ucm: &UcmGraph,
    from: &UcmNodeId,
    to: &UcmNodeId,
) -> BTreeSet<(u32, u32)> {
    let mut sites = BTreeSet::new();
    for edge in &ucm.edges {
        if edge.origin != UcmOrigin::Grammar
            || edge.from != *from
            || edge.to != *to
            || edge.kind != UcmEdgeKind::References
        {
            continue;
        }
        let Some(source_sites) = edge
            .attributes
            .get("source.sites")
            .and_then(Value::as_array)
        else {
            continue;
        };
        for site in source_sites {
            let Some(line) = site
                .get("line")
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
            else {
                continue;
            };
            let Some(column) = site
                .get("column")
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
            else {
                continue;
            };
            sites.insert((line, column));
        }
    }
    sites
}

fn grammar_reference_sites(
    effective_nodes: &[UcmNode],
    files_by_path: &BTreeMap<&str, &LspSourceFile<'_>>,
    ucm: &UcmGraph,
    root: &Path,
) -> BTreeMap<(String, u32, u32), GrammarSite> {
    let mut sites = BTreeMap::new();
    for edge in &ucm.edges {
        if edge.origin != UcmOrigin::Grammar
            || !matches!(
                edge.kind,
                UcmEdgeKind::Calls | UcmEdgeKind::References | UcmEdgeKind::ConfigReference
            )
        {
            continue;
        }
        let Some(from_node) = effective_nodes.iter().find(|node| node.id == edge.from) else {
            continue;
        };
        if is_unresolved(from_node) {
            continue;
        }
        let Some(file) = files_by_path.get(from_node.file.as_str()) else {
            continue;
        };
        let Some(source_sites) = edge
            .attributes
            .get("source.sites")
            .and_then(Value::as_array)
        else {
            continue;
        };
        for source_site in source_sites {
            let Some(line) = source_site
                .get("line")
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
            else {
                continue;
            };
            let Some(column) = source_site
                .get("column")
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
            else {
                continue;
            };
            let Ok(position) = ucm_position_to_lsp(file.text, line, column) else {
                continue;
            };
            let Ok(uri) = file_uri(root, from_node.file.as_str()) else {
                continue;
            };
            let entry = sites
                .entry((from_node.file.clone(), line, column))
                .or_insert_with(|| GrammarSite {
                    uri,
                    position,
                    line,
                    column,
                    joins: BTreeSet::new(),
                });
            entry.joins.insert((edge.from.clone(), edge.kind));
        }
    }
    sites
}

fn node_at_location<'a>(
    nodes: &'a [UcmNode],
    files_by_path: &BTreeMap<&str, &LspSourceFile<'_>>,
    root: &Path,
    location: &Location,
    allowed: impl Fn(UcmNodeKind) -> bool,
) -> Option<&'a UcmNode> {
    let relative = relative_from_uri(root, &location.uri)?;
    let source = files_by_path.get(relative.as_str())?;
    let point = lsp_position_to_ucm(source.text, location.range.start).ok();
    let line = point
        .map(|(line, _)| line)
        .unwrap_or(location.range.start.line + 1);
    let column = point.map(|(_, column)| column);
    let token = word_at_lsp(source.text, location.range.start);
    let mut named = Vec::new();
    let mut any = Vec::new();
    for node in nodes {
        if node.file != relative
            || node.start_line != line
            || is_unresolved(node)
            || !allowed(node.kind)
        {
            continue;
        }
        let contains = column.is_some_and(|column| {
            (node.start_line, node.start_column) <= (line, column)
                && (line, column) <= (node.end_line, node.end_column)
        });
        if token.as_deref() == Some(node.name.as_str()) {
            named.push((node, contains));
        } else {
            any.push((node, contains));
        }
    }
    pick_node(named, column).or_else(|| pick_node(any, column))
}

fn pick_node(candidates: Vec<(&UcmNode, bool)>, column: Option<u32>) -> Option<&UcmNode> {
    candidates
        .into_iter()
        .min_by(|left, right| {
            (!left.1)
                .cmp(&(!right.1))
                .then_with(|| match column {
                    Some(column) => left
                        .0
                        .start_column
                        .abs_diff(column)
                        .cmp(&right.0.start_column.abs_diff(column)),
                    None => std::cmp::Ordering::Equal,
                })
                .then_with(|| left.0.id.cmp(&right.0.id))
        })
        .map(|(node, _)| node)
}

fn node_for_call_item<'a>(
    nodes: &'a [UcmNode],
    files_by_path: &BTreeMap<&str, &LspSourceFile<'_>>,
    root: &Path,
    item: &CallHierarchyItem,
) -> Option<&'a UcmNode> {
    let relative = relative_from_uri(root, &item.uri)?;
    files_by_path.get(relative.as_str())?;
    let line = item.selection_range.start.line + 1;
    let item_kind = node_kind(item.kind);
    nodes
        .iter()
        .filter(|node| {
            node.file == relative
                && node.start_line == line
                && node.name == item.name
                && !is_unresolved(node)
                && item_kind.is_none_or(|kind| node.kind == kind)
        })
        .min_by(|left, right| left.id.cmp(&right.id))
}

fn enclosing_node<'a>(
    nodes: &'a [UcmNode],
    file: &str,
    line: u32,
    column: u32,
) -> Option<&'a UcmNode> {
    let mut candidates = nodes
        .iter()
        .filter(|node| {
            node.file == file
                && !is_unresolved(node)
                && (node.start_line, node.start_column) <= (line, column)
                && (line, column) <= (node.end_line, node.end_column)
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|left, right| {
        right
            .start_line
            .cmp(&left.start_line)
            .then_with(|| right.start_column.cmp(&left.start_column))
            .then_with(|| left.end_line.cmp(&right.end_line))
            .then_with(|| left.end_column.cmp(&right.end_column))
            .then_with(|| left.id.cmp(&right.id))
    });
    candidates
        .iter()
        .copied()
        .find(|node| node.kind != UcmNodeKind::File)
        .or_else(|| candidates.first().copied())
}

fn finish_edges(
    edges: &EdgeSet,
    effective_nodes: &[UcmNode],
    files_by_path: &BTreeMap<&str, &LspSourceFile<'_>>,
    provider: &ProviderInfo,
) -> Vec<UcmEdge> {
    let mut finished = Vec::new();
    for ((from, to, kind), sites) in &edges.sites {
        let Some(from_node) = effective_nodes.iter().find(|node| node.id == *from) else {
            continue;
        };
        let Some(to_node) = effective_nodes.iter().find(|node| node.id == *to) else {
            continue;
        };
        if is_unresolved(from_node) || is_unresolved(to_node) {
            continue;
        }
        let Some(source_file) = files_by_path.get(from_node.file.as_str()) else {
            continue;
        };
        let Some(&(line, column)) = sites.iter().next() else {
            continue;
        };
        let mut attributes = BTreeMap::new();
        attributes.insert("provider.id".to_owned(), json!(provider.id));
        attributes.insert("provider.version".to_owned(), json!(provider.version));
        attributes.insert("file.hash".to_owned(), json!(source_file.file_hash));
        attributes.insert("source.line".to_owned(), json!(line));
        attributes.insert("source.column".to_owned(), json!(column));
        attributes.insert(
            "source.sites".to_owned(),
            Value::Array(
                sites
                    .iter()
                    .map(|(line, column)| json!({"line": line, "column": column}))
                    .collect(),
            ),
        );
        finished.push(UcmEdge {
            from: from.clone(),
            to: to.clone(),
            kind: *kind,
            origin: UcmOrigin::Lsp,
            confidence: UcmConfidence::Resolved,
            attributes,
        });
    }
    finished
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lsp::{LspLimits, LspTimeouts};
    use std::fs;
    use std::path::PathBuf;
    use tempfile::tempdir;

    fn test_server() -> PathBuf {
        let executable = std::env::current_exe().unwrap();
        let name = format!("engine-lsp-test-server{}", std::env::consts::EXE_SUFFIX);
        executable
            .ancestors()
            .skip(1)
            .map(|directory| directory.join(&name))
            .find(|candidate| candidate.is_file())
            .unwrap_or_else(|| {
                panic!("build the test server first: cargo build -p engine-lsp-test-server")
            })
    }

    fn request_method(line: &str) -> bool {
        matches!(
            line,
            "textDocument/documentSymbol"
                | "workspace/symbol"
                | "textDocument/definition"
                | "textDocument/references"
                | "textDocument/typeDefinition"
                | "textDocument/hover"
                | "textDocument/prepareCallHierarchy"
                | "callHierarchy/incomingCalls"
                | "callHierarchy/outgoingCalls"
        )
    }

    #[test]
    fn generated_fixture_respects_symbol_and_query_limits() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("web/src")).unwrap();
        let mut text = String::new();
        for index in 0..8 {
            text.push_str(&format!(
                "export function generated{index}(): string {{ return \"{index}\"; }}\n"
            ));
        }
        fs::write(root.join("web/src/many.ts"), &text).unwrap();
        let log = dir.path().join("methods.log");
        let manager = LspManager::new(
            &root,
            vec![LspServerSetting {
                server_id: "typescript".into(),
                enabled: true,
                command: Some(format!(
                    "'{}' --mode full --log-methods '{}'",
                    test_server().display(),
                    log.display()
                )),
            }],
            LspTimeouts::default(),
            LspLimits {
                max_symbols: 4,
                max_queries: 5,
                ..LspLimits::default()
            },
        );
        let files = [LspSourceFile {
            relative_path: "web/src/many.ts",
            language: "typescript",
            text: &text,
            file_hash: "many-hash",
        }];
        let contributions = manager.collect(&UcmGraph::default(), &files, &|| false);
        assert_eq!(contributions.len(), 1);
        assert_eq!(contributions[0].output.nodes.len(), 4);
        let logged = fs::read_to_string(&log).unwrap();
        let requests = logged.lines().filter(|line| request_method(line)).count();
        assert_eq!(requests, 5, "{logged:?}");
        manager.close();
    }
    #[test]
    fn grammar_reference_sites_dedupe_shared_positions() {
        let dir = tempdir().unwrap();
        let text = "export function shipOrder() {}\n";
        let file = LspSourceFile {
            relative_path: "web/src/shipping.ts",
            language: "typescript",
            text,
            file_hash: "shipping-hash",
        };
        let files = BTreeMap::from([("web/src/shipping.ts", &file)]);
        let mut node_attributes = BTreeMap::new();
        node_attributes.insert("signature".to_owned(), json!("grammar signature"));
        let from = UcmNode {
            id: UcmNodeId("grammar:shipOrder".into()),
            kind: UcmNodeKind::Function,
            name: "shipOrder".into(),
            qualified_name: Some("shipOrder".into()),
            file: "web/src/shipping.ts".into(),
            start_line: 1,
            start_column: 1,
            end_line: 1,
            end_column: 31,
            language: "typescript".into(),
            origin: UcmOrigin::Grammar,
            confidence: UcmConfidence::Syntactic,
            attributes: node_attributes,
        };
        let target = UcmNode {
            id: UcmNodeId("grammar:sendOrder".into()),
            kind: UcmNodeKind::Function,
            name: "sendOrder".into(),
            qualified_name: Some("sendOrder".into()),
            file: "web/src/orders.ts".into(),
            start_line: 1,
            start_column: 1,
            end_line: 1,
            end_column: 1,
            language: "typescript".into(),
            origin: UcmOrigin::Grammar,
            confidence: UcmConfidence::Syntactic,
            attributes: BTreeMap::new(),
        };
        let mut attributes = BTreeMap::new();
        attributes.insert("source.sites".to_owned(), json!([{"line":1,"column":1}]));
        let ucm = UcmGraph {
            nodes: vec![from.clone(), target.clone()],
            edges: vec![
                UcmEdge {
                    from: from.id.clone(),
                    to: target.id.clone(),
                    kind: UcmEdgeKind::Calls,
                    origin: UcmOrigin::Grammar,
                    confidence: UcmConfidence::Heuristic,
                    attributes: attributes.clone(),
                },
                UcmEdge {
                    from: from.id.clone(),
                    to: target.id.clone(),
                    kind: UcmEdgeKind::References,
                    origin: UcmOrigin::Grammar,
                    confidence: UcmConfidence::Heuristic,
                    attributes,
                },
            ],
        };
        let sites = grammar_reference_sites(&ucm.nodes, &files, &ucm, dir.path());
        assert_eq!(sites.len(), 1);
        assert_eq!(sites.values().next().unwrap().joins.len(), 2);
    }

    #[test]
    fn node_at_location_disambiguates_same_line_same_name_nodes_by_position() {
        let dir = tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("web/src")).unwrap();
        let text = "export function duplicate() {} export function duplicate() {}\n";
        fs::write(root.join("web/src/same.ts"), text).unwrap();
        let file = LspSourceFile {
            relative_path: "web/src/same.ts",
            language: "typescript",
            text,
            file_hash: "same-hash",
        };
        let files = BTreeMap::from([("web/src/same.ts", &file)]);
        let node = |id: &str, start_column: u32, end_column: u32| UcmNode {
            id: UcmNodeId(id.into()),
            kind: UcmNodeKind::Function,
            name: "duplicate".into(),
            qualified_name: Some("duplicate".into()),
            file: "web/src/same.ts".into(),
            start_line: 1,
            start_column,
            end_line: 1,
            end_column,
            language: "typescript".into(),
            origin: UcmOrigin::Grammar,
            confidence: UcmConfidence::Syntactic,
            attributes: BTreeMap::new(),
        };
        let nodes = vec![node("ucm:a", 17, 26), node("ucm:b", 48, 57)];
        let position = ucm_position_to_lsp(text, 1, 48).unwrap();
        let location = Location {
            uri: file_uri(&root, "web/src/same.ts").unwrap(),
            range: lsp_types::Range::new(position, position),
        };
        let target =
            node_at_location(&nodes, &files, &root, &location, |_| true).expect("target node");
        assert_eq!(target.id.0, "ucm:b");
    }
}
