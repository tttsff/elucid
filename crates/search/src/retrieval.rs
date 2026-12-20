use crate::tokens::{MAX_QUERY_CHARS, SearchError, code_tokens};
use crate::{SearchChunk, SearchMode, SearchResult, VectorRecord};
use regex::RegexBuilder;
use std::collections::{HashMap, HashSet};

const RRF_K: f64 = 60.0;
const LEXICAL_RRF_WEIGHT: f64 = 0.05;
const SEMANTIC_RRF_WEIGHT: f64 = 1.0;
const SNIPPET_BEFORE: usize = 160;
const SNIPPET_AFTER: usize = 280;

#[derive(Debug, Clone, PartialEq)]
pub struct LexicalCandidate {
    pub chunk: SearchChunk,
    pub score: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SemanticCandidate {
    pub chunk: SearchChunk,
    pub score: f32,
}

pub trait VectorIndex: Send {
    fn search(&self, query: &[f32], limit: usize) -> Vec<(String, f32)>;
}

struct NormalizedVector {
    chunk_id: String,
    vector: Vec<f32>,
}

/// Exact cosine search over the Task 3 vector records. In 0.1 this is the only
/// implementation; a future approximate implementation can replace it without
/// changing fusion semantics.
pub struct ExactVectorIndex {
    vectors: Vec<NormalizedVector>,
}

impl ExactVectorIndex {
    pub fn new(records: Vec<VectorRecord>) -> Self {
        Self {
            vectors: records
                .into_iter()
                .map(|record| NormalizedVector {
                    chunk_id: record.chunk_id,
                    vector: normalize(&record.vector),
                })
                .collect(),
        }
    }
}

impl VectorIndex for ExactVectorIndex {
    fn search(&self, query: &[f32], limit: usize) -> Vec<(String, f32)> {
        if limit == 0 {
            return Vec::new();
        }
        let query = normalize(query);
        let mut scored = self
            .vectors
            .iter()
            .filter(|vector| vector.vector.len() == query.len())
            .map(|vector| (vector.chunk_id.clone(), dot(&query, &vector.vector)))
            .collect::<Vec<_>>();
        scored.sort_by(|left, right| {
            right
                .1
                .total_cmp(&left.1)
                .then_with(|| left.0.cmp(&right.0))
        });
        scored.truncate(limit);
        scored
    }
}

pub trait Reranker: Send + Sync {
    fn rerank(&self, query: &str, results: Vec<SearchResult>) -> Vec<SearchResult>;
}

/// 0.1 explicitly enables no reranker. The interface exists so an evaluation-
/// gated reranker can be added later without changing retrieval contracts.
pub struct PassThroughReranker;

impl Reranker for PassThroughReranker {
    fn rerank(&self, _query: &str, results: Vec<SearchResult>) -> Vec<SearchResult> {
        results
    }
}

pub fn resolve_mode(
    query: &str,
    requested: SearchMode,
) -> Result<(SearchMode, String), SearchError> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err(SearchError::InvalidQuery("search query is empty".into()));
    }
    if trimmed.chars().count() > MAX_QUERY_CHARS {
        return Err(SearchError::InvalidQuery(format!(
            "search query is longer than {MAX_QUERY_CHARS} characters"
        )));
    }
    let quoted = strip_wrapper(trimmed, '"', '"');
    let slashed = strip_wrapper(trimmed, '/', '/');
    let mut effective = requested;
    let mut normalized = trimmed.to_owned();
    match requested {
        SearchMode::Hybrid => {
            if let Some(inner) = quoted {
                effective = SearchMode::Literal;
                normalized = inner.to_owned();
            } else if let Some(inner) = slashed {
                effective = SearchMode::Regex;
                normalized = inner.to_owned();
            }
        }
        SearchMode::Literal => {
            if let Some(inner) = quoted {
                normalized = inner.to_owned();
            }
        }
        SearchMode::Regex => {
            if let Some(inner) = slashed {
                normalized = inner.to_owned();
            }
        }
    }
    if normalized.trim().is_empty() {
        return Err(SearchError::InvalidQuery("search query is empty".into()));
    }
    Ok((effective, normalized))
}

fn strip_wrapper(value: &str, open: char, close: char) -> Option<&str> {
    let mut characters = value.chars();
    if characters.next()? != open || characters.next_back()? != close {
        return None;
    }
    let end = value.len().saturating_sub(close.len_utf8());
    Some(&value[open.len_utf8()..end])
}

pub fn fuse_hybrid(
    query: &str,
    lexical: &[LexicalCandidate],
    semantic: &[SemanticCandidate],
    limit: usize,
) -> Vec<SearchResult> {
    if limit == 0 {
        return Vec::new();
    }
    struct Merged {
        chunk: SearchChunk,
        rrf: f64,
        lexical_score: Option<f32>,
        semantic_score: Option<f32>,
        matched_by: Vec<String>,
    }
    let mut merged: HashMap<String, Merged> = HashMap::new();
    let mut seen = HashSet::new();
    for (index, candidate) in lexical.iter().enumerate() {
        if candidate.score <= 0.0 {
            continue;
        }
        if !seen.insert(candidate.chunk.id.clone()) {
            continue;
        }
        let entry = merged
            .entry(candidate.chunk.id.clone())
            .or_insert_with(|| Merged {
                chunk: candidate.chunk.clone(),
                rrf: 0.0,
                lexical_score: None,
                semantic_score: None,
                matched_by: Vec::new(),
            });
        entry.rrf += LEXICAL_RRF_WEIGHT / (RRF_K + (index + 1) as f64);
        entry.lexical_score = Some(candidate.score);
        entry.matched_by.push("lexical".into());
    }
    let mut seen = HashSet::new();
    for (index, candidate) in semantic.iter().enumerate() {
        if !seen.insert(candidate.chunk.id.clone()) {
            continue;
        }
        let entry = merged
            .entry(candidate.chunk.id.clone())
            .or_insert_with(|| Merged {
                chunk: candidate.chunk.clone(),
                rrf: 0.0,
                lexical_score: None,
                semantic_score: None,
                matched_by: Vec::new(),
            });
        entry.rrf += SEMANTIC_RRF_WEIGHT / (RRF_K + (index + 1) as f64);
        entry.semantic_score = Some(candidate.score);
        entry.matched_by.push("semantic".into());
    }
    let mut results = merged
        .into_values()
        .map(|entry| SearchResult {
            score: (entry.rrf + query_boost(query, &entry.chunk) as f64) as f32,
            snippet: {
                let snippet = hybrid_snippet(&entry.chunk.body, query);
                if snippet.trim().is_empty() {
                    empty_body_snippet(&entry.chunk)
                } else {
                    snippet
                }
            },
            chunk_id: entry.chunk.id,
            path: entry.chunk.path,
            language: entry.chunk.language,
            kind: entry.chunk.kind,
            symbol: entry.chunk.symbol_name,
            qualified_name: entry.chunk.qualified_name,
            origin: entry.chunk.origin,
            confidence: entry.chunk.confidence,
            file_hash: None,
            start_line: entry.chunk.start_line,
            end_line: entry.chunk.end_line,
            title: entry.chunk.title,
            matched_by: entry.matched_by,
            lexical_score: entry.lexical_score,
            semantic_score: entry.semantic_score,
            exact: false,
        })
        .collect::<Vec<_>>();
    results.sort_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| left.path.cmp(&right.path))
            .then_with(|| left.start_line.cmp(&right.start_line))
            .then_with(|| left.chunk_id.cmp(&right.chunk_id))
    });
    group_results(results, limit, false)
}

pub fn exact_results(
    query: &str,
    mode: SearchMode,
    chunks: &[SearchChunk],
    limit: usize,
) -> Result<Vec<SearchResult>, SearchError> {
    let (effective, normalized) = resolve_mode(query, mode)?;
    if effective == SearchMode::Hybrid {
        return Err(SearchError::InvalidQuery(
            "exact search requires literal or regex mode".into(),
        ));
    }
    if limit == 0 {
        return Ok(Vec::new());
    }
    let regex = if effective == SearchMode::Regex {
        Some(
            RegexBuilder::new(&normalized)
                .size_limit(1_000_000)
                .dfa_size_limit(1_000_000)
                .build()
                .map_err(|error| SearchError::InvalidRegex(error.to_string()))?,
        )
    } else {
        None
    };
    let marker = match effective {
        SearchMode::Literal => "literal",
        SearchMode::Regex => "regex",
        SearchMode::Hybrid => unreachable!(),
    };
    let mut results = Vec::new();
    for chunk in chunks {
        let (matches, snippet) = if let Some(regex) = &regex {
            let matches =
                regex.find_iter(&chunk.path).count() + regex.find_iter(&chunk.document).count();
            if matches == 0 {
                continue;
            }
            let found = regex
                .find(&chunk.body)
                .map(|found| snippet_window(&chunk.body, found.start(), found.end()))
                .unwrap_or_else(|| snippet_start(&chunk.body));
            (matches, found)
        } else {
            let matches = chunk.path.matches(&normalized).count()
                + chunk.document.matches(&normalized).count();
            if matches == 0 {
                continue;
            }
            let found = chunk
                .body
                .find(&normalized)
                .map(|start| snippet_window(&chunk.body, start, start + normalized.len()))
                .unwrap_or_else(|| snippet_start(&chunk.body));
            (matches, found)
        };
        let snippet = if snippet.trim().is_empty() {
            empty_body_snippet(chunk)
        } else {
            snippet
        };
        let score = 1.0 + (matches.min(5) as f32) * 0.01 + query_boost(&normalized, chunk);
        results.push(SearchResult {
            chunk_id: chunk.id.clone(),
            path: chunk.path.clone(),
            language: chunk.language.clone(),
            kind: chunk.kind.clone(),
            symbol: chunk.symbol_name.clone(),
            qualified_name: chunk.qualified_name.clone(),
            origin: chunk.origin.clone(),
            confidence: chunk.confidence.clone(),
            file_hash: None,
            start_line: chunk.start_line,
            end_line: chunk.end_line,
            title: chunk.title.clone(),
            snippet,
            score,
            matched_by: vec![marker.into()],
            lexical_score: None,
            semantic_score: None,
            exact: true,
        });
    }
    results.sort_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| left.path.cmp(&right.path))
            .then_with(|| left.start_line.cmp(&right.start_line))
            .then_with(|| left.chunk_id.cmp(&right.chunk_id))
    });
    Ok(group_results(results, limit, true))
}

fn group_results(
    results: Vec<SearchResult>,
    limit: usize,
    dedupe_ranges: bool,
) -> Vec<SearchResult> {
    let mut seen_groups = HashSet::new();
    let mut seen_ranges = HashSet::new();
    let mut selected = Vec::new();
    for result in results {
        if selected.len() >= limit {
            break;
        }
        let group = group_key(
            &result.path,
            result.qualified_name.as_deref(),
            result.symbol.as_deref(),
        );
        if !seen_groups.insert(group) {
            continue;
        }
        if dedupe_ranges
            && !seen_ranges.insert((result.path.clone(), result.start_line, result.end_line))
        {
            continue;
        }
        selected.push(result);
    }
    selected
}

fn group_key(path: &str, qualified: Option<&str>, symbol: Option<&str>) -> String {
    let label = qualified.or(symbol).unwrap_or(path);
    format!("{path}\0{label}")
}

fn query_boost(query: &str, chunk: &SearchChunk) -> f32 {
    let query = query.trim();
    if query.is_empty() {
        return 0.0;
    }
    let query_lower = query.to_lowercase();
    let symbol = chunk
        .qualified_name
        .as_deref()
        .or(chunk.symbol_name.as_deref())
        .unwrap_or("");
    let signature = chunk
        .document
        .lines()
        .find_map(|line| line.strip_prefix("Signature: "))
        .unwrap_or("");
    let query_tokens = code_tokens(query).into_iter().collect::<HashSet<_>>();
    let symbol_tokens = code_tokens(symbol).into_iter().collect::<HashSet<_>>();
    let path_tokens = code_tokens(&chunk.path).into_iter().collect::<HashSet<_>>();
    let signature_tokens = code_tokens(signature).into_iter().collect::<HashSet<_>>();

    let mut boost = 0.0_f32;
    if !symbol.is_empty() && query_lower == symbol.to_lowercase() {
        boost += 0.08;
    }
    if query_lower == chunk.path.to_lowercase() {
        boost += 0.06;
    }
    if !signature.is_empty() && query_lower == signature.to_lowercase() {
        boost += 0.03;
    }
    let symbol_hits = query_tokens
        .iter()
        .filter(|token| symbol_tokens.contains(*token))
        .count();
    let path_hits = query_tokens
        .iter()
        .filter(|token| path_tokens.contains(*token))
        .count();
    let signature_hits = query_tokens
        .iter()
        .filter(|token| signature_tokens.contains(*token))
        .count();
    // A single shared token is strong evidence for a short symbol/path query,
    // but weak evidence in a long natural-language question. Keep the exact
    // equality boosts above while scaling token-overlap boosts steeply by query size.
    let token_specificity = 1.0 / (query_tokens.len().max(1) as f32).powi(4);
    boost += (symbol_hits as f32 * 0.015).min(0.06) * token_specificity;
    boost += (path_hits as f32 * 0.01).min(0.03) * token_specificity;
    boost += (signature_hits as f32 * 0.005).min(0.02) * token_specificity;
    if chunk.origin.as_deref() == Some("lsp") {
        boost += 0.02;
    }
    if chunk.confidence.as_deref() == Some("resolved") {
        boost += 0.02;
    }
    boost
}

fn empty_body_snippet(chunk: &SearchChunk) -> String {
    format!("{} (no source body)", chunk.path)
}

fn hybrid_snippet(body: &str, query: &str) -> String {
    let mut best: Option<(usize, usize)> = None;
    for term in code_tokens(query) {
        if term.is_empty() {
            continue;
        }
        let Ok(regex) = RegexBuilder::new(&regex::escape(&term))
            .case_insensitive(true)
            .build()
        else {
            continue;
        };
        if let Some(found) = regex.find(body)
            && best.is_none_or(|(start, _)| found.start() < start)
        {
            best = Some((found.start(), found.end()));
        }
    }
    match best {
        Some((start, end)) => snippet_window(body, start, end),
        None => snippet_start(body),
    }
}

fn snippet_window(body: &str, start: usize, end: usize) -> String {
    let before = body[..start]
        .char_indices()
        .rev()
        .nth(SNIPPET_BEFORE)
        .map(|(index, _)| index)
        .unwrap_or(0);
    let after = body[end..]
        .char_indices()
        .nth(SNIPPET_AFTER)
        .map(|(index, _)| end + index)
        .unwrap_or(body.len());
    let mut snippet = String::new();
    if before > 0 {
        snippet.push('…');
    }
    snippet.push_str(body[before..after].trim());
    if after < body.len() {
        snippet.push('…');
    }
    snippet
}

fn snippet_start(body: &str) -> String {
    if body.is_empty() {
        return String::new();
    }
    let end = body
        .char_indices()
        .nth(SNIPPET_AFTER)
        .map(|(index, _)| index)
        .unwrap_or(body.len());
    let mut snippet = body[..end].trim().to_owned();
    if end < body.len() {
        snippet.push('…');
    }
    snippet
}

fn normalize(vector: &[f32]) -> Vec<f32> {
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm > 0.0 && norm.is_finite() {
        vector.iter().map(|value| value / norm).collect()
    } else {
        vec![0.0; vector.len()]
    }
}

fn dot(left: &[f32], right: &[f32]) -> f32 {
    left.iter()
        .zip(right)
        .map(|(left, right)| left * right)
        .sum()
}
