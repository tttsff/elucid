use crate::tokens::code_tokens;
use engine_ucm::{
    RelatedNode, UcmConfidence, UcmGraph, UcmNode, UcmNodeId, UcmNodeKind, UcmOrigin, dependencies,
    neighborhood,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

/// Maximum characters in one embedded/indexed chunk. This is roughly the
/// 200-1,000 token target from the design spec without requiring the model's
/// tokenizer during indexing.
pub const CHUNK_MAX_CHARS: usize = 4000;
/// Character overlap when a UCM unit or file gap must be split.
pub const CHUNK_OVERLAP_CHARS: usize = 400;
const MAX_CONTEXT_ITEMS: usize = 12;
const MAX_ATTRIBUTE_CHARS: usize = 2000;

#[derive(Debug, Clone, Copy)]
pub struct SearchFile<'a> {
    pub relative_path: &'a str,
    pub language: Option<&'a str>,
    pub text: &'a str,
}

/// One UCM-derived search document. `body` is the original source text used
/// for snippets; `document` adds stable UCM context for embedding and BM25.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchChunk {
    pub id: String,
    pub path: String,
    pub language: Option<String>,
    pub kind: String,
    pub symbol_name: Option<String>,
    pub qualified_name: Option<String>,
    pub origin: Option<String>,
    pub confidence: Option<String>,
    pub start_line: u32,
    pub end_line: u32,
    pub title: String,
    pub body: String,
    pub document: String,
    pub content_hash: String,
    pub tokens: String,
}

struct ChunkIdentity<'a> {
    path: &'a str,
    language: Option<&'a str>,
    kind: &'a str,
    symbol_name: Option<&'a str>,
    qualified_name: Option<&'a str>,
    origin: Option<&'a str>,
    confidence: Option<&'a str>,
    title: &'a str,
}

pub fn build_chunks(ucm: &UcmGraph, files: &[SearchFile<'_>]) -> Vec<SearchChunk> {
    let mut chunks = Vec::new();
    for file in files {
        chunks.extend(build_file_chunks(ucm, file));
    }
    chunks.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then_with(|| left.start_line.cmp(&right.start_line))
            .then_with(|| left.end_line.cmp(&right.end_line))
            .then_with(|| left.kind.cmp(&right.kind))
            .then_with(|| left.id.cmp(&right.id))
    });
    chunks
}

fn build_file_chunks(ucm: &UcmGraph, file: &SearchFile<'_>) -> Vec<SearchChunk> {
    let lines: Vec<&str> = if file.text.is_empty() {
        vec![""]
    } else {
        file.text.lines().collect()
    };
    let line_count = u32::try_from(lines.len().max(1)).unwrap_or(u32::MAX);
    let document_language = file.language.unwrap_or("text");
    let file_id = UcmNodeId(format!("file:{}", file.relative_path));
    let file_imports = dependencies(ucm, &file_id);

    let mut units = ucm
        .nodes
        .iter()
        .filter(|node| {
            node.file == file.relative_path
                && node.kind != UcmNodeKind::File
                && !is_unresolved(node)
        })
        .collect::<Vec<_>>();
    units.sort_by(|left, right| {
        left.start_line
            .cmp(&right.start_line)
            .then_with(|| left.end_line.cmp(&right.end_line))
            .then_with(|| left.start_column.cmp(&right.start_column))
            .then_with(|| left.end_column.cmp(&right.end_column))
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.id.cmp(&right.id))
    });

    let mut covered = vec![false; (line_count as usize).saturating_add(1)];
    let mut chunks = Vec::new();
    for node in units {
        let start = node.start_line.max(1);
        let end = node.end_line.min(line_count);
        if start > line_count || end < start {
            continue;
        }
        for line in start..=end {
            covered[line as usize] = true;
        }
        let text = slice_lines(&lines, start, end);
        let header = symbol_header(ucm, node, file.relative_path, document_language);
        let label = node.qualified_name.as_deref().unwrap_or(&node.name);
        let title = format!("{} · {label}", file.relative_path);
        let identity = ChunkIdentity {
            path: file.relative_path,
            language: file.language,
            kind: node_kind(node.kind),
            symbol_name: Some(&node.name),
            qualified_name: node.qualified_name.as_deref(),
            origin: Some(origin_text(node.origin)),
            confidence: Some(confidence_text(node.confidence)),
            title: &title,
        };
        append_pieces(
            &mut chunks,
            &identity,
            &header,
            &text,
            start,
            end - start + 1,
        );
    }

    let import_labels = context_labels(&file_imports);
    let mut line = 1_u32;
    while line <= line_count {
        if covered[line as usize] {
            line += 1;
            continue;
        }
        let start = line;
        while line <= line_count && !covered[line as usize] {
            line += 1;
        }
        let end = line - 1;
        let text = slice_lines(&lines, start, end);
        let title = file.relative_path.to_owned();
        let header = format!(
            "Path: {}\nLanguage: {document_language}\nKind: file\nImports: {import_labels}\n\n",
            file.relative_path
        );
        let identity = ChunkIdentity {
            path: file.relative_path,
            language: file.language,
            kind: "file",
            symbol_name: None,
            qualified_name: None,
            origin: None,
            confidence: None,
            title: &title,
        };
        append_pieces(
            &mut chunks,
            &identity,
            &header,
            &text,
            start,
            end - start + 1,
        );
    }
    chunks
}

#[allow(clippy::too_many_arguments)]
fn append_pieces(
    chunks: &mut Vec<SearchChunk>,
    identity: &ChunkIdentity<'_>,
    header: &str,
    text: &str,
    start_line: u32,
    unit_line_count: u32,
) {
    for (piece_start, piece_end, body) in split_unit_text(text, start_line, unit_line_count) {
        chunks.push(make_chunk(identity, header, &body, piece_start, piece_end));
    }
}

fn make_chunk(
    identity: &ChunkIdentity<'_>,
    header: &str,
    body: &str,
    start_line: u32,
    end_line: u32,
) -> SearchChunk {
    let document = format!("{header}{body}");
    let content_hash = sha256_hex(document.as_bytes());
    let id = sha256_hex(
        format!(
            "1\0{}\0{start_line}\0{end_line}\0{content_hash}",
            identity.path
        )
        .as_bytes(),
    );
    let mut tokens = code_tokens(identity.title);
    tokens.extend(code_tokens(&document));
    SearchChunk {
        id,
        path: identity.path.to_owned(),
        language: identity.language.map(str::to_owned),
        kind: identity.kind.to_owned(),
        symbol_name: identity.symbol_name.map(str::to_owned),
        qualified_name: identity.qualified_name.map(str::to_owned),
        origin: identity.origin.map(str::to_owned),
        confidence: identity.confidence.map(str::to_owned),
        start_line,
        end_line,
        title: identity.title.to_owned(),
        body: body.to_owned(),
        document,
        content_hash,
        tokens: tokens.join(" "),
    }
}

fn split_unit_text(text: &str, start_line: u32, unit_line_count: u32) -> Vec<(u32, u32, String)> {
    let total_chars = text.chars().count();
    if total_chars <= CHUNK_MAX_CHARS {
        return vec![(
            start_line,
            start_line.saturating_add(unit_line_count).saturating_sub(1),
            text.to_owned(),
        )];
    }
    let mut char_starts = text
        .char_indices()
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    let total = char_starts.len();
    char_starts.push(text.len());
    let mut line_starts = vec![0_usize];
    for (index, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            line_starts.push(index + 1);
        }
    }
    let mut pieces = Vec::new();
    let mut start = 0_usize;
    while start < total {
        let end = (start + CHUNK_MAX_CHARS).min(total);
        let byte_start = char_starts[start];
        let byte_end = char_starts[end];
        if byte_end > byte_start {
            let local_start = line_at(&line_starts, byte_start);
            let local_end = line_at(&line_starts, byte_end.saturating_sub(1));
            pieces.push((
                start_line.saturating_add(local_start).saturating_sub(1),
                start_line.saturating_add(local_end).saturating_sub(1),
                text[byte_start..byte_end].to_owned(),
            ));
        }
        if end == total {
            break;
        }
        start = end.saturating_sub(CHUNK_OVERLAP_CHARS).max(start + 1);
    }
    pieces
}

fn line_at(line_starts: &[usize], byte: usize) -> u32 {
    u32::try_from(line_starts.partition_point(|start| *start <= byte)).unwrap_or(u32::MAX)
}

fn symbol_header(ucm: &UcmGraph, node: &UcmNode, file: &str, language: &str) -> String {
    let neighborhood = neighborhood(ucm, &node.id);
    let imports = neighborhood
        .as_ref()
        .map(|context| context_labels(&context.imports))
        .unwrap_or_else(|| "none".into());
    let callers = neighborhood
        .as_ref()
        .map(|context| context_labels(&context.callers))
        .unwrap_or_else(|| "none".into());
    let callees = neighborhood
        .as_ref()
        .map(|context| context_labels(&context.callees))
        .unwrap_or_else(|| "none".into());
    let references = neighborhood
        .as_ref()
        .map(|context| context_labels(&context.references))
        .unwrap_or_else(|| "none".into());
    let types = neighborhood
        .as_ref()
        .map(|context| context_labels(&context.types))
        .unwrap_or_else(|| "none".into());
    let signature = node
        .attributes
        .get("signature")
        .and_then(|value| value.as_str())
        .map(|value| truncate_chars(value, MAX_ATTRIBUTE_CHARS))
        .unwrap_or("");
    let documentation = node
        .attributes
        .get("doc")
        .and_then(|value| value.as_str())
        .map(|value| truncate_chars(value, MAX_ATTRIBUTE_CHARS))
        .unwrap_or("");
    let symbol = node.qualified_name.as_deref().unwrap_or(&node.name);
    format!(
        "Path: {file}\nLanguage: {language}\nKind: {}\nSymbol: {symbol}\nSignature: {signature}\nDocumentation: {documentation}\nImports: {imports}\nCallers: {callers}\nCallees: {callees}\nReferences: {references}\nTypes: {types}\n\n",
        node_kind(node.kind)
    )
}

fn context_labels(related: &[RelatedNode]) -> String {
    let mut seen = HashSet::new();
    let mut labels = Vec::new();
    for item in related {
        let label = item
            .node
            .qualified_name
            .as_deref()
            .unwrap_or(&item.node.name);
        if seen.insert(label.to_owned()) {
            labels.push(label.to_owned());
            if labels.len() == MAX_CONTEXT_ITEMS {
                break;
            }
        }
    }
    if labels.is_empty() {
        "none".into()
    } else {
        labels.join(", ")
    }
}

fn slice_lines(lines: &[&str], start: u32, end: u32) -> String {
    lines[start as usize - 1..end as usize].join("\n")
}

fn truncate_chars(value: &str, limit: usize) -> &str {
    match value.char_indices().nth(limit) {
        Some((byte, _)) => &value[..byte],
        None => value,
    }
}

fn is_unresolved(node: &UcmNode) -> bool {
    node.attributes
        .get("ucm.unresolved")
        .and_then(|value| value.as_bool())
        == Some(true)
}

fn node_kind(kind: UcmNodeKind) -> &'static str {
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

fn origin_text(origin: UcmOrigin) -> &'static str {
    match origin {
        UcmOrigin::Grammar => "grammar",
        UcmOrigin::Lsp => "lsp",
        UcmOrigin::Text => "text",
        UcmOrigin::Enrichment => "enrichment",
    }
}

fn confidence_text(confidence: UcmConfidence) -> &'static str {
    match confidence {
        UcmConfidence::Resolved => "resolved",
        UcmConfidence::Syntactic => "syntactic",
        UcmConfidence::Heuristic => "heuristic",
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
