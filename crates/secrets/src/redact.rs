//! Value-bearing redaction APIs. These are the only APIs that return matched
//! bytes replaced; `scan_text` and every error remain value-free.

use crate::SecretError;
use crate::rules::{
    MAX_FINDINGS, MAX_SCAN_BYTES, REDACTED, SecretKind, collect_matches, is_sensitive_key,
};
use serde_json::{Map, Value};
use std::fmt;

/// A redacted copy of some text, together with the merged methods and the
/// number of replaced spans. It contains value-bearing bytes (the surroundings
/// of the redactions) and must not be logged as a whole. Its `Debug` output
/// deliberately omits the text.
#[derive(Clone, PartialEq, Eq)]
pub struct RedactedText {
    /// The redacted copy. Every matched span is replaced with `[redacted]`.
    pub text: String,
    /// Unique kinds of the merged findings, in order of first occurrence.
    pub methods: Vec<SecretKind>,
    /// Number of merged spans replaced in the copy.
    pub count: usize,
}

impl fmt::Debug for RedactedText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RedactedText")
            .field("methods", &self.methods)
            .field("count", &self.count)
            .field("text", &"<redacted copy>")
            .finish()
    }
}

/// Return a value-bearing redacted copy of `text`.
///
/// The complete input is scanned with the same rules as [`crate::scan_text`];
/// surrounding bytes are preserved and each merged match is replaced with
/// `[redacted]`. Inputs above `MAX_SCAN_BYTES`, scans with more than
/// `MAX_FINDINGS` merged findings, or scans over the 65,536 raw rule-match
/// budget return `Err` and no partial copy. Callers
/// must treat that error as a failed operation, never as clean text.
pub fn redact_text(input: &str) -> Result<RedactedText, SecretError> {
    let matches = collect_matches(input)?;
    let mut text = String::with_capacity(input.len());
    let mut methods = Vec::new();
    let mut cursor = 0usize;
    for matched in &matches {
        text.push_str(&input[cursor..matched.start]);
        text.push_str(REDACTED);
        if !methods.contains(&matched.kind) {
            methods.push(matched.kind);
        }
        cursor = matched.end;
    }
    text.push_str(&input[cursor..]);
    Ok(RedactedText {
        text,
        methods,
        count: matches.len(),
    })
}

/// Recursively return a value-bearing redacted copy of a JSON value.
///
/// String values and object keys are scanned with the same rules as
/// [`crate::scan_text`]. A non-empty value under a sensitive key (for example
/// `password`, `accessToken` or `client_secret`) is replaced whole with
/// `[redacted]` without scanning that value; empty values and `null` are left
/// alone. A key that itself matches a text rule is replaced with its redacted
/// form. When two keys collapse to the same redacted name, a `#n` suffix keeps
/// both entries. Overlapping text matches are merged using the same rule as
/// `redact_text`. The complete set of scanned string bytes must fit
/// `MAX_SCAN_BYTES` and the complete set of findings must fit `MAX_FINDINGS`;
/// otherwise the call fails closed with no output.
pub fn redact_json_value(value: &Value) -> Result<Value, SecretError> {
    let mut scanned_bytes = 0usize;
    let mut findings = 0usize;
    redact_json_value_inner(value, &mut scanned_bytes, &mut findings)
}

fn redact_json_value_inner(
    value: &Value,
    scanned_bytes: &mut usize,
    findings: &mut usize,
) -> Result<Value, SecretError> {
    match value {
        Value::String(text) => {
            add_scanned_bytes(scanned_bytes, text.len())?;
            let redacted = redact_text(text)?;
            add_findings(findings, redacted.count)?;
            Ok(Value::String(redacted.text))
        }
        Value::Array(items) => {
            let mut output = Vec::with_capacity(items.len());
            for item in items {
                output.push(redact_json_value_inner(item, scanned_bytes, findings)?);
            }
            Ok(Value::Array(output))
        }
        Value::Object(object) => {
            let mut output = Map::new();
            for (key, item) in object {
                add_scanned_bytes(scanned_bytes, key.len())?;
                let redacted_key = redact_text(key)?;
                add_findings(findings, redacted_key.count)?;
                let redacted_value = if is_sensitive_key(key) {
                    if is_empty_for_redaction(item) {
                        item.clone()
                    } else {
                        Value::String(REDACTED.to_owned())
                    }
                } else {
                    redact_json_value_inner(item, scanned_bytes, findings)?
                };
                insert_unique_key(&mut output, redacted_key.text, redacted_value);
            }
            Ok(Value::Object(output))
        }
        other => Ok(other.clone()),
    }
}

fn is_empty_for_redaction(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(object) => object.is_empty(),
        _ => false,
    }
}

fn add_scanned_bytes(scanned_bytes: &mut usize, additional: usize) -> Result<(), SecretError> {
    *scanned_bytes = scanned_bytes.saturating_add(additional);
    if *scanned_bytes > MAX_SCAN_BYTES {
        return Err(SecretError::TooLarge {
            bytes: *scanned_bytes,
            limit: MAX_SCAN_BYTES,
        });
    }
    Ok(())
}

fn add_findings(findings: &mut usize, additional: usize) -> Result<(), SecretError> {
    *findings = findings.saturating_add(additional);
    if *findings > MAX_FINDINGS {
        return Err(SecretError::TooManyFindings {
            limit: MAX_FINDINGS,
        });
    }
    Ok(())
}

fn insert_unique_key(output: &mut Map<String, Value>, key: String, value: Value) {
    if !output.contains_key(&key) {
        output.insert(key, value);
        return;
    }
    let base = key;
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base}#{suffix}");
        if !output.contains_key(&candidate) {
            output.insert(candidate, value);
            return;
        }
        suffix = suffix.saturating_add(1);
    }
}
