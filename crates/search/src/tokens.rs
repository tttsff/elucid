use std::collections::HashSet;
use thiserror::Error;

pub const DEFAULT_SEARCH_LIMIT: usize = 12;
pub const MAX_SEARCH_LIMIT: usize = 50;
/// Upper bound for a user query in characters. Bounds tokenization, literal
/// matching and the response payload; larger input is a clear InvalidQuery.
pub const MAX_QUERY_CHARS: usize = 4096;
/// Version tag for the document-title text layout used by the model prompt.
pub const DOCUMENT_PREFIX_VERSION: &str = "title-text-v1";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SearchError {
    #[error("{0}")]
    InvalidQuery(String),
    #[error("invalid regular expression: {0}")]
    InvalidRegex(String),
    #[error("embedding failed: {0}")]
    Embedding(String),
}

/// Split code-like text into retrieval terms.
///
/// The full lowercased identifier is kept, then separator and camel/acronym
/// parts are added. Occurrences are not deduplicated: frequency is useful to
/// BM25. Alphanumeric Unicode is preserved for Swedish and other languages.
pub fn code_tokens(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    visit_code_tokens(text, |token| {
        tokens.push(token);
        true
    });
    tokens
}

/// Tokenize until the visitor returns false. Used by FTS query construction so
/// a long query stops at the term cap instead of tokenizing all input first.
fn visit_code_tokens(text: &str, mut visit: impl FnMut(String) -> bool) {
    let mut raw = String::new();
    for character in text.chars() {
        if character.is_alphanumeric() || character == '_' || character == '-' {
            raw.push(character);
        } else if !flush(&mut raw, &mut visit) {
            return;
        }
    }
    let _ = flush(&mut raw, &mut visit);
}

fn flush(raw: &mut String, visit: &mut impl FnMut(String) -> bool) -> bool {
    if raw.is_empty() {
        return true;
    }
    let full = raw.to_lowercase();
    if !visit(full.clone()) {
        raw.clear();
        return false;
    }
    let mut parts = Vec::new();
    for segment in raw.split(['_', '-']) {
        if segment.is_empty() {
            continue;
        }
        split_camel(segment, &mut parts);
    }
    for part in parts {
        if part != full && !visit(part) {
            raw.clear();
            return false;
        }
    }
    raw.clear();
    true
}

fn split_camel(segment: &str, parts: &mut Vec<String>) {
    let characters = segment.chars().collect::<Vec<_>>();
    let mut current = String::new();
    for (index, character) in characters.iter().enumerate() {
        let boundary = index > 0
            && character.is_uppercase()
            && (characters[index - 1].is_lowercase()
                || characters[index - 1].is_numeric()
                || (characters[index - 1].is_uppercase()
                    && characters
                        .get(index + 1)
                        .is_some_and(|next| next.is_lowercase())));
        if boundary && !current.is_empty() {
            parts.push(current.to_lowercase());
            current.clear();
        }
        current.push(*character);
    }
    if !current.is_empty() {
        parts.push(current.to_lowercase());
    }
}

/// Build a safe FTS5 MATCH expression for natural-language queries.
///
/// Only code-tokenized terms are emitted, each as a quoted OR branch, so FTS
/// operators and quote characters in the raw user text cannot alter the
/// expression. Query-only stop words are removed; this is never applied to
/// indexed code tokens.
pub fn fts_query(query: &str) -> Option<String> {
    const STOP_WORDS: &[&str] = &[
        "a", "an", "and", "are", "as", "at", "be", "been", "being", "but", "by", "can", "could",
        "did", "do", "does", "for", "from", "had", "has", "have", "he", "her", "here", "him",
        "his", "how", "i", "if", "in", "into", "is", "it", "its", "me", "my", "no", "not", "of",
        "on", "or", "our", "should", "so", "some", "such", "than", "that", "the", "their", "them",
        "then", "there", "these", "they", "this", "those", "to", "too", "us", "was", "we", "were",
        "what", "when", "where", "which", "who", "why", "will", "with", "would", "you", "your",
        "alla", "allt", "att", "av", "blev", "bli", "blir", "det", "den", "denna", "deras", "dess",
        "detta", "du", "där", "då", "efter", "eller", "en", "ett", "era", "ert", "från", "för",
        "ha", "hade", "han", "har", "hon", "hur", "här", "i", "in", "inte", "jag", "kan", "man",
        "med", "men", "mig", "min", "mitt", "mot", "mycket", "många", "ni", "nu", "när", "och",
        "om", "oss", "på", "sig", "sin", "sina", "sitt", "som", "så", "säger", "till", "under",
        "upp", "ur", "vad", "var", "vara", "varför", "vem", "vi", "vid", "vilka", "vilken",
        "vilket", "vår", "våra", "vårt", "å", "över",
    ];
    let mut seen = HashSet::new();
    let mut terms = Vec::new();
    visit_code_tokens(query, |token| {
        if STOP_WORDS.contains(&token.as_str()) || !seen.insert(token.clone()) {
            return true;
        }
        terms.push(format!("\"{}\"", token.replace('"', "\"\"")));
        terms.len() < 32
    });
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" OR "))
    }
}

/// Query-side tokenization used by the deterministic reference embedder.
/// Keeps the same code-aware splits but, unlike FTS query construction, must
/// not remove terms the model may need.
pub fn query_terms(query: &str) -> Vec<String> {
    code_tokens(query)
}
