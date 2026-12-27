use crate::text::{TextFormat, encode_text, normalize_for_match};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub const MAX_PATCH_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_PATCH_HUNKS: usize = 200;

#[derive(Debug, thiserror::Error)]
pub enum PatchError {
    #[error("text error: {0}")]
    Text(#[from] crate::text::TextError),
    #[error("edit old text must occur exactly once")]
    NotUnique,
    #[error("edits overlap")]
    Overlap,
    #[error("patch exceeds 2 MiB")]
    TooLarge,
    #[error("patch exceeds 200 hunks")]
    TooManyHunks,
    #[error("selected hunk is unknown")]
    UnknownHunk,
    #[error("create target already exists")]
    CreateExists,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextEdit {
    pub id: String,
    pub old: String,
    pub new: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProposedChangeSet {
    pub path: String,
    pub base_hash: String,
    pub create: bool,
    pub format: TextFormat,
    pub edits: Vec<TextEdit>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchedText {
    pub bytes: Vec<u8>,
    pub applied: usize,
    pub rejected: usize,
}

impl ProposedChangeSet {
    pub fn new(
        path: String,
        base_hash: String,
        create: bool,
        format: TextFormat,
        document: &str,
        edits: Vec<(String, String)>,
    ) -> Result<Self, PatchError> {
        if document.len() > MAX_PATCH_BYTES {
            return Err(PatchError::TooLarge);
        }
        if edits.len() > MAX_PATCH_HUNKS {
            return Err(PatchError::TooManyHunks);
        }
        let edits = edits
            .into_iter()
            .enumerate()
            .map(|(index, (old, new))| TextEdit {
                id: hunk_id(&path, &base_hash, index, &old, &new),
                old,
                new,
            })
            .collect();
        let change = Self {
            path,
            base_hash,
            create,
            format,
            edits,
        };
        change.validate(document)?;
        Ok(change)
    }

    pub fn whole_replacement(
        path: String,
        base_hash: String,
        create: bool,
        format: TextFormat,
        document: &str,
        replacement: &str,
    ) -> Result<Self, PatchError> {
        Self::new(
            path,
            base_hash,
            create,
            format,
            document,
            vec![(document.to_owned(), replacement.to_owned())],
        )
    }

    pub fn validate(&self, document: &str) -> Result<(), PatchError> {
        let normalized = normalize_for_match(document.as_bytes())?;
        let mut ranges = Vec::new();
        for edit in &self.edits {
            let old = normalize_for_match(edit.old.as_bytes())?;
            let _new = normalize_for_match(edit.new.as_bytes())?;
            let count = if self.create && old.is_empty() {
                1
            } else {
                normalized.matches(&old).count()
            };
            if count != 1 {
                return Err(PatchError::NotUnique);
            }
            let start = if old.is_empty() {
                0
            } else {
                normalized.find(&old).unwrap()
            };
            ranges.push((start, start + old.len(), &edit.id));
        }
        ranges.sort_by_key(|(start, _, _)| *start);
        for pair in ranges.windows(2) {
            if pair[0].1 > pair[1].0 {
                return Err(PatchError::Overlap);
            }
        }
        Ok(())
    }

    pub fn apply_selected(
        &self,
        document: &str,
        selected: &BTreeSet<String>,
    ) -> Result<Option<PatchedText>, PatchError> {
        self.validate(document)?;
        if selected.is_empty() {
            return Ok(None);
        }
        if selected
            .iter()
            .any(|id| !self.edits.iter().any(|edit| &edit.id == id))
        {
            return Err(PatchError::UnknownHunk);
        }
        let normalized = normalize_for_match(document.as_bytes())?;
        let mut ranges = self
            .edits
            .iter()
            .map(|edit| {
                let old = normalize_for_match(edit.old.as_bytes())?;
                let start = if self.create && old.is_empty() {
                    0
                } else {
                    normalized.find(&old).unwrap()
                };
                Ok((start, start + old.len(), edit))
            })
            .collect::<Result<Vec<_>, PatchError>>()?;
        ranges.sort_by_key(|(start, _, _)| *start);
        let mut output = String::new();
        let mut cursor = 0;
        let mut applied = 0;
        for (start, end, edit) in ranges {
            output.push_str(&normalized[cursor..start]);
            if selected.contains(&edit.id) {
                output.push_str(&normalize_for_match(edit.new.as_bytes())?);
                applied += 1;
            } else {
                output.push_str(&normalized[start..end]);
            }
            cursor = end;
        }
        output.push_str(&normalized[cursor..]);
        let bytes = encode_text(&output, &self.format);
        Ok(Some(PatchedText {
            bytes,
            applied,
            rejected: self.edits.len() - applied,
        }))
    }
}

fn hunk_id(path: &str, base_hash: &str, index: usize, old: &str, new: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(path.as_bytes());
    hash.update(base_hash.as_bytes());
    hash.update(index.to_le_bytes());
    hash.update(old.as_bytes());
    hash.update(new.as_bytes());
    format!(
        "hunk-{}",
        hash.finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}
