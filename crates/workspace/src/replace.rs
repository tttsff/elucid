use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const MAX_REPLACE_FILES: usize = 200;
pub const MAX_REPLACE_MATCHES: usize = 5000;
pub const MAX_REPLACE_BYTES: usize = 20 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum ReplaceError {
    #[error("replace query is empty")]
    EmptyQuery,
    #[error("replace exceeds file/match/byte bounds")]
    Bound,
    #[error("replace plan not found")]
    NotFound,
    #[error("replace target changed")]
    Conflict,
    #[error("regex replace is not supported")]
    RegexUnsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReplaceQuery {
    pub query: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplaceMatch {
    pub path: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplacePlan {
    pub id: String,
    pub query: ReplaceQuery,
    pub replacement: String,
    pub matches: Vec<ReplaceMatch>,
    pub base_hashes: BTreeMap<String, String>,
    pub base_documents: BTreeMap<String, String>,
    pub after_hashes: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplaceOutcome {
    pub documents: BTreeMap<String, String>,
    pub applied: usize,
    pub skipped: usize,
}

pub fn literal_matches(document: &str, query: &ReplaceQuery) -> Vec<(usize, usize)> {
    if query.query.is_empty() {
        return Vec::new();
    }
    let mut matches = Vec::new();
    let mut start = 0;
    if query.case_sensitive {
        while let Some(index) = document[start..].find(&query.query) {
            let index = start + index;
            let end = index + query.query.len();
            start = end;
            if query.whole_word && !is_word_boundary(document, index, end) {
                continue;
            }
            matches.push((index, end));
        }
        return matches;
    }
    // Lowercasing can change byte lengths ('İ' grows, 'ẞ' shrinks), so the
    // search runs on chars and maps every hit back to original byte offsets.
    let chars: Vec<(usize, String)> = document
        .char_indices()
        .map(|(offset, character)| (offset, character.to_lowercase().collect()))
        .collect();
    let needle: Vec<char> = query.query.to_lowercase().chars().collect();
    let mut lowered: Vec<(char, usize)> = Vec::new();
    for (index, (_, lower)) in chars.iter().enumerate() {
        lowered.extend(lower.chars().map(|character| (character, index)));
    }
    let mut position = 0;
    while position + needle.len() <= lowered.len() {
        let hit = lowered[position..]
            .iter()
            .map(|(character, _)| *character)
            .take(needle.len())
            .eq(needle.iter().copied());
        if !hit {
            position += 1;
            continue;
        }
        let first = lowered[position].1;
        let last = lowered[position + needle.len() - 1].1;
        // A hit that starts or ends inside one char's lowercase form is not a match.
        let aligned = (position == 0 || lowered[position - 1].1 != first)
            && (position + needle.len() == lowered.len()
                || lowered[position + needle.len()].1 != last);
        let end = chars
            .get(last + 1)
            .map_or(document.len(), |(offset, _)| *offset);
        let range = (chars[first].0, end);
        position += needle.len();
        if !aligned || (query.whole_word && !is_word_boundary(document, range.0, range.1)) {
            continue;
        }
        matches.push(range);
    }
    matches
}

fn is_word_boundary(document: &str, start: usize, end: usize) -> bool {
    let before = document[..start].chars().next_back();
    let after = document[end..].chars().next();
    let word = |character: Option<char>| character.is_some_and(|c| c.is_alphanumeric() || c == '_');
    !word(before) && !word(after)
}

pub fn prepare_replace(
    id: String,
    query: ReplaceQuery,
    replacement: String,
    documents: &BTreeMap<String, String>,
) -> Result<ReplacePlan, ReplaceError> {
    if query.query.is_empty() {
        return Err(ReplaceError::EmptyQuery);
    }
    if documents.len() > MAX_REPLACE_FILES {
        return Err(ReplaceError::Bound);
    }
    let mut matches = Vec::new();
    let mut base_hashes = BTreeMap::new();
    let mut base_documents = BTreeMap::new();
    let mut after_hashes = BTreeMap::new();
    for (path, document) in documents {
        if document.len() > MAX_REPLACE_BYTES {
            return Err(ReplaceError::Bound);
        }
        base_hashes.insert(path.clone(), hash(document));
        base_documents.insert(path.clone(), document.clone());
        let mut file_matches = literal_matches(document, &query);
        if file_matches.len() > MAX_REPLACE_MATCHES - matches.len() {
            return Err(ReplaceError::Bound);
        }
        let mut updated = document.clone();
        for (start, end) in file_matches.drain(..).rev() {
            updated.replace_range(start..end, &replacement);
            matches.push(ReplaceMatch {
                path: path.clone(),
                start,
                end,
            });
        }
        after_hashes.insert(path.clone(), hash(&updated));
    }
    Ok(ReplacePlan {
        id,
        query,
        replacement,
        matches,
        base_hashes,
        base_documents,
        after_hashes,
    })
}

pub fn apply_replace(
    plan: &ReplacePlan,
    documents: &BTreeMap<String, String>,
) -> Result<ReplaceOutcome, ReplaceError> {
    for (path, expected) in &plan.base_hashes {
        if documents.get(path).map(|text| hash(text)) != Some(expected.clone()) {
            return Err(ReplaceError::Conflict);
        }
    }
    let mut output = documents.clone();
    let mut applied = 0;
    let mut skipped = 0;
    for path in output.keys().cloned().collect::<Vec<_>>() {
        let document = output.get(&path).cloned().unwrap_or_default();
        let matches = literal_matches(&document, &plan.query);
        if matches.is_empty() {
            skipped += 1;
            continue;
        }
        let mut updated = document;
        for (start, end) in matches.into_iter().rev() {
            updated.replace_range(start..end, &plan.replacement);
            applied += 1;
        }
        output.insert(path.clone(), updated);
    }
    Ok(ReplaceOutcome {
        documents: output,
        applied,
        skipped,
    })
}

pub fn undo_replace(
    plan: &ReplacePlan,
    current: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, ReplaceError> {
    for (path, expected) in &plan.after_hashes {
        if current.get(path).map(|text| hash(text)) != Some(expected.clone()) {
            return Err(ReplaceError::Conflict);
        }
    }
    Ok(plan.base_documents.clone())
}

fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
