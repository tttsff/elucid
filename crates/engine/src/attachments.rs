use crate::agent_context::AgentContextItem;
use crate::engine::{
    Engine, ensure_editable_location, has_multiple_hard_links, normalize_edit_relative_path,
    policy_data_dir,
};
use crate::error::EngineError;
use engine_secrets::redact_text;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex as StdMutex;

pub const MAX_ATTACHMENTS_PER_TURN: usize = 8;
pub const MAX_ATTACHMENT_BYTES: usize = 64 * 1024;
pub const MAX_MANIFEST_PATHS: usize = 200;
pub const MAX_MANIFEST_BYTES: usize = 16 * 1024;
pub const MAX_CACHED_RAW_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AttachmentKind {
    File,
    Selection,
    Symbol,
    Directory,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AttachmentRange {
    pub start_line: u32,
    pub start_column: u32,
    pub end_line: u32,
    pub end_column: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentAttachmentRequest {
    pub kind: AttachmentKind,
    pub path: String,
    pub range: Option<AttachmentRange>,
    pub symbol: Option<String>,
    pub unsaved_content: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentLimits {
    pub max_items: usize,
    pub max_bytes: usize,
    pub max_manifest_paths: usize,
    pub max_manifest_bytes: usize,
}

impl Default for AttachmentLimits {
    fn default() -> Self {
        Self {
            max_items: MAX_ATTACHMENTS_PER_TURN,
            max_bytes: MAX_ATTACHMENT_BYTES,
            max_manifest_paths: MAX_MANIFEST_PATHS,
            max_manifest_bytes: MAX_MANIFEST_BYTES,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedAttachment {
    pub context: AgentContextItem,
    pub raw_reused: bool,
}

#[derive(Default)]
pub struct AttachmentCache {
    entries: StdMutex<BTreeMap<String, (String, String)>>,
    bytes: StdMutex<usize>,
}

impl AttachmentCache {
    pub fn clear(&self) {
        self.entries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        *self.bytes.lock().unwrap_or_else(|p| p.into_inner()) = 0;
    }

    fn get(&self, key: &str, digest: &str) -> Option<String> {
        self.entries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(key)
            .filter(|(candidate, _)| candidate == digest)
            .map(|(_, text)| text.clone())
    }

    fn put(&self, key: String, digest: String, text: String) {
        let mut entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        let mut bytes = self.bytes.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((_, previous)) = entries.insert(key, (digest, text.clone())) {
            *bytes = bytes.saturating_sub(previous.len());
        }
        *bytes += text.len();
        while *bytes > MAX_CACHED_RAW_BYTES && !entries.is_empty() {
            if let Some((_, (_, previous))) = entries.pop_first() {
                *bytes = bytes.saturating_sub(previous.len());
            }
        }
    }
}

impl Engine {
    pub async fn resolve_attachment_contexts(
        &self,
        session_id: &str,
        requests: Vec<AgentAttachmentRequest>,
        limits: AttachmentLimits,
    ) -> Result<Vec<ResolvedAttachment>, EngineError> {
        let mut resolved = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for request in requests {
            let context_id = attachment_context_id(session_id, &request)?;
            if !seen.insert(context_id.clone()) {
                continue;
            }
            if resolved.len() >= limits.max_items {
                resolved.push(ResolvedAttachment {
                    context: omitted_attachment(context_id, &request),
                    raw_reused: false,
                });
                continue;
            }
            let (source, kind_label, source_truncated) =
                self.read_attachment_source(&request, &limits).await?;
            let source_digest = digest(&source);
            let cached = self.inner.attachments.get(&context_id, &source_digest);
            let (provider_text, raw_reused) = match cached {
                Some(text) => (text, true),
                None => {
                    self.inner.attachments.put(
                        context_id.clone(),
                        source_digest.clone(),
                        source.clone(),
                    );
                    (source, false)
                }
            };
            let (provider_text, truncated) = truncate_utf8(&provider_text, limits.max_bytes);
            let truncated = truncated || source_truncated;
            let retained = redact_text(&provider_text).map_err(|error| {
                EngineError::Agent(format!("attachment redaction failed: {error}"))
            })?;
            let retained_text = retained.text;
            let retained_digest = digest(&retained_text);
            let descriptor = json!({
                "kind": request.kind,
                "path": request.path,
                "range": request.range,
                "symbol": request.symbol,
                "unsaved": request.unsaved_content.is_some(),
                "truncated": truncated,
                "sourceHash": source_digest,
            });
            resolved.push(ResolvedAttachment {
                context: AgentContextItem {
                    context_id,
                    source: "attachments".to_owned(),
                    label: kind_label,
                    descriptor,
                    provider_text,
                    provider_digest: source_digest,
                    retained_text,
                    retained_digest,
                    truncated,
                    omitted: false,
                },
                raw_reused,
            });
        }
        Ok(resolved)
    }

    pub async fn resolve_attachments(
        &self,
        session_id: &str,
        requests: Vec<AgentAttachmentRequest>,
    ) -> Result<Vec<AgentContextItem>, EngineError> {
        Ok(self
            .resolve_attachment_contexts(session_id, requests, AttachmentLimits::default())
            .await?
            .into_iter()
            .map(|resolved| resolved.context)
            .collect())
    }

    pub async fn preview_attachments(
        &self,
        session_id: &str,
        requests: Vec<AgentAttachmentRequest>,
    ) -> Result<crate::agent_context::AgentContextPreview, EngineError> {
        let items = self.resolve_attachments(session_id, requests).await?;
        self.agent_preview_context(session_id, None, items).await
    }

    async fn read_attachment_source(
        &self,
        request: &AgentAttachmentRequest,
        limits: &AttachmentLimits,
    ) -> Result<(String, String, bool), EngineError> {
        match request.kind {
            AttachmentKind::File => {
                let source = self.read_saved_attachment(&request.path).await?;
                Ok((source.content, request.path.clone(), false))
            }
            AttachmentKind::Selection => {
                let content = request.unsaved_content.clone().ok_or_else(|| {
                    EngineError::Agent("selection attachment requires unsaved content".into())
                })?;
                let text = match &request.range {
                    Some(range) => slice_utf16_range(&content, range)?,
                    None => content,
                };
                Ok((text, request.path.clone(), false))
            }
            AttachmentKind::Symbol => {
                let symbol = request.symbol.as_deref().ok_or_else(|| {
                    EngineError::Agent("symbol attachment requires a symbol name".into())
                })?;
                let nodes = self.file_outline(&request.path).await?;
                let node = nodes
                    .into_iter()
                    .find(|node| {
                        node.name == symbol || node.qualified_name.as_deref() == Some(symbol)
                    })
                    .ok_or_else(|| EngineError::Agent(format!("symbol not found: {symbol}")))?;
                let source = self.read_saved_attachment(&request.path).await?;
                let range = AttachmentRange {
                    start_line: node.start_line,
                    start_column: node.start_column,
                    end_line: node.end_line,
                    end_column: node.end_column,
                };
                Ok((
                    slice_ucm_range(&source.content, &range)?,
                    symbol.to_owned(),
                    false,
                ))
            }
            AttachmentKind::Directory => {
                let (manifest, truncated) = self.directory_manifest(&request.path, limits).await?;
                Ok((manifest, request.path.clone(), truncated))
            }
        }
    }

    async fn read_saved_attachment(
        &self,
        path: &str,
    ) -> Result<crate::engine::SourceContent, EngineError> {
        let state = self.inner.state.lock().await;
        let active = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
        let root = active.files.root.canonicalize()?;
        let data_dir = policy_data_dir(&self.inner);
        let relative = normalize_edit_relative_path(path)?;
        let candidate = root.join(relative);
        if std::fs::symlink_metadata(&candidate)
            .is_ok_and(|metadata| metadata.file_type().is_symlink())
        {
            return Err(EngineError::FilePathSymlink(path.to_owned()));
        }
        let canonical = candidate.canonicalize()?;
        ensure_editable_location(&canonical, &root, &data_dir, path)?;
        let metadata = std::fs::metadata(&canonical)?;
        if !metadata.is_file() {
            return Err(EngineError::FileNotRegular(path.to_owned()));
        }
        if has_multiple_hard_links(&metadata) {
            return Err(EngineError::FileHardLinked(path.to_owned()));
        }
        drop(state);
        self.read_file(path).await
    }

    async fn directory_manifest(
        &self,
        path: &str,
        limits: &AttachmentLimits,
    ) -> Result<(String, bool), EngineError> {
        let state = self.inner.state.lock().await;
        let active = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
        let root = active.files.root.canonicalize()?;
        let data_dir = policy_data_dir(&self.inner);
        let relative = normalize_edit_relative_path(path)?;
        let candidate = root.join(relative);
        if std::fs::symlink_metadata(&candidate)
            .is_ok_and(|metadata| metadata.file_type().is_symlink())
        {
            return Err(EngineError::FilePathSymlink(path.to_owned()));
        }
        let canonical = candidate.canonicalize()?;
        ensure_editable_location(&canonical, &root, &data_dir, path)?;
        if !canonical.is_dir() {
            return Err(EngineError::NotAFolder(path.to_owned()));
        }
        drop(state);
        let mut entries = Vec::new();
        let path_truncated =
            collect_manifest(&canonical, &root, &mut entries, limits.max_manifest_paths)?;
        entries.sort();
        let manifest = entries.join("\n");
        let (manifest, byte_truncated) = truncate_utf8(&manifest, limits.max_manifest_bytes);
        Ok((manifest, path_truncated || byte_truncated))
    }
}

fn attachment_context_id(
    session_id: &str,
    request: &AgentAttachmentRequest,
) -> Result<String, EngineError> {
    let mut hash = Sha256::new();
    hash.update(session_id.as_bytes());
    hash.update(
        serde_json::to_vec(request).map_err(|error| EngineError::Workspace(error.to_string()))?,
    );
    Ok(format!(
        "attachment-{}",
        hash.finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    ))
}

fn omitted_attachment(context_id: String, request: &AgentAttachmentRequest) -> AgentContextItem {
    AgentContextItem {
        context_id,
        source: "attachments".to_owned(),
        label: request.path.clone(),
        descriptor: json!({"kind":request.kind,"path":request.path,"omitted":true}),
        provider_text: String::new(),
        provider_digest: String::new(),
        retained_text: String::new(),
        retained_digest: String::new(),
        truncated: false,
        omitted: true,
    }
}

fn digest(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn truncate_utf8(text: &str, limit: usize) -> (String, bool) {
    if text.len() <= limit {
        return (text.to_owned(), false);
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (text[..end].to_owned(), true)
}

fn slice_utf16_range(text: &str, range: &AttachmentRange) -> Result<String, EngineError> {
    if range.start_line == 0
        || range.start_column == 0
        || range.end_line == 0
        || range.end_column == 0
        || (range.end_line, range.end_column) < (range.start_line, range.start_column)
    {
        return Err(EngineError::Agent("invalid attachment range".into()));
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let start = position_offset(&lines, range.start_line, range.start_column, true)?;
    let end = position_offset(&lines, range.end_line, range.end_column, true)?;
    if end < start {
        return Err(EngineError::Agent(
            "attachment range end precedes start".into(),
        ));
    }
    Ok(text[start..end].to_owned())
}

fn slice_ucm_range(text: &str, range: &AttachmentRange) -> Result<String, EngineError> {
    if range.start_line == 0
        || range.start_column == 0
        || range.end_line == 0
        || range.end_column == 0
        || (range.end_line, range.end_column) < (range.start_line, range.start_column)
    {
        return Err(EngineError::Agent("invalid symbol range".into()));
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let start = position_offset(&lines, range.start_line, range.start_column, false)?;
    let end = position_offset(&lines, range.end_line, range.end_column, false)?;
    if end < start {
        return Err(EngineError::Agent("symbol range end precedes start".into()));
    }
    Ok(text[start..end].to_owned())
}

fn position_offset(
    lines: &[&str],
    line: u32,
    column: u32,
    utf16: bool,
) -> Result<usize, EngineError> {
    let line_text = lines
        .get(line as usize - 1)
        .ok_or_else(|| EngineError::Agent("attachment line is outside the document".into()))?;
    let mut offset = lines
        .iter()
        .take(line as usize - 1)
        .map(|line| line.len() + 1)
        .sum::<usize>();
    if utf16 {
        let mut units = 0_u32;
        for character in line_text.chars() {
            if units == column - 1 {
                break;
            }
            units += character.len_utf16() as u32;
            if units > column - 1 {
                return Err(EngineError::Agent(
                    "attachment column splits a character".into(),
                ));
            }
            offset += character.len_utf8();
        }
        if units != column - 1 {
            return Err(EngineError::Agent(
                "attachment column is outside the line".into(),
            ));
        }
    } else {
        let byte_column = column as usize - 1;
        if byte_column > line_text.len() || !line_text.is_char_boundary(byte_column) {
            return Err(EngineError::Agent(
                "attachment column is outside the line".into(),
            ));
        }
        offset += byte_column;
    }
    Ok(offset)
}

fn collect_manifest(
    directory: &Path,
    root: &Path,
    entries: &mut Vec<String>,
    limit: usize,
) -> Result<bool, EngineError> {
    let mut truncated = false;
    let mut children = std::fs::read_dir(directory)?.collect::<Result<Vec<_>, _>>()?;
    children.sort_by_key(|entry| entry.file_name());
    for entry in children {
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            return Err(EngineError::FilePathSymlink(path.display().to_string()));
        }
        if file_type.is_dir() {
            truncated |= collect_manifest(&path, root, entries, limit)?;
        } else if file_type.is_file() {
            if entries.len() >= limit {
                truncated = true;
                continue;
            }
            entries.push(
                path.strip_prefix(root)
                    .map_err(|_| EngineError::FileOutsideProject(path.display().to_string()))?
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    Ok(truncated)
}
