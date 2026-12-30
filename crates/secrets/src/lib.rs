//! Value-free secret scanning and value-bearing redaction for Elucid agent
//! data.
//!
//! This crate is deliberately independent of the Store, the evidence display
//! redactor, the UI and the network. [`scan_text`] returns findings that never
//! contain the matched bytes; only [`redact_text`] and [`redact_json_value`]
//! return value-bearing copies. The rule families, labels and thresholds live
//! in `rules.rs`.
//!
//! Rules are heuristics over UTF-8 text. They cover known credential/token
//! prefixes (cloud, source-host, payment and model API providers), PEM/PGP/
//! OpenSSH private-key blocks, URL credentials, labelled assignments, JWT/JWE
//! shapes and context-gated high-entropy tokens. Placeholder, mask, UUID and
//! hash-looking values are filtered. Binary data is not text-scanned by this
//! crate, and novel or unlabelled secrets can still evade detection. Callers
//! must fail closed when a scan or redaction returns an error.
//!
//! Scanning always covers the complete input; there is no preview truncation.
//! Inputs above [`MAX_SCAN_BYTES`], scans with more than [`MAX_FINDINGS`]
//! merged findings, and scans that collect more than 65,536 raw rule matches
//! (16 x `MAX_FINDINGS`) fail closed. The failing budget is reported in
//! [`SecretError::TooManyFindings`]. Findings and errors never contain input
//! text.

#![forbid(unsafe_code)]

mod redact;
mod rules;

pub use redact::{RedactedText, redact_json_value, redact_text};
pub use rules::{
    MAX_FINDINGS, MAX_SCAN_BYTES, MIN_ENTROPY_BITS_PER_CHAR, MIN_ENTROPY_TOKEN_CHARS,
    SENSITIVE_CONTEXT_LINES, SecretFinding, SecretKind,
};

/// A fail-closed scanner error. Errors carry only sizes/limits and never input
/// text or a matched value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretError {
    /// The complete input exceeds the scan limit. It is not truncated.
    #[error("secret scan input is {bytes} bytes, exceeding the {limit}-byte limit")]
    TooLarge {
        /// Actual input size in bytes.
        bytes: usize,
        /// Configured maximum, [`MAX_SCAN_BYTES`].
        limit: usize,
    },
    /// A bounded scan budget was exceeded: either [`MAX_FINDINGS`] merged
    /// findings or 65,536 raw rule matches (16 x `MAX_FINDINGS`). `limit` is
    /// the budget that was exceeded; no partial result is returned.
    #[error("secret scan exceeded its {limit}-entry work limit; refusing an incomplete result")]
    TooManyFindings {
        /// The exceeded budget: [`MAX_FINDINGS`] or the 65,536 raw-match limit.
        limit: usize,
    },
}

/// Scan complete UTF-8 text and return value-free findings.
///
/// `path` is optional caller metadata copied into findings (for example a
/// relative file path or a field label); it is not read from disk and is never
/// replaced with matched input. Findings are sorted by byte offset and do not
/// overlap. `line` and `column` are 1-based, `column` counts Unicode scalar
/// values, and byte ranges are half-open into `text`. Overlapping rule matches
/// are merged; the finding kind comes from the widest contributing match, with
/// rule specificity breaking width ties.
///
/// Inputs above [`MAX_SCAN_BYTES`], scans above [`MAX_FINDINGS`] merged
/// findings, or scans that collect more than 65,536 raw rule matches return
/// `Err`. Callers must treat an error as a failed scan, never as clean text.
pub fn scan_text(path: Option<&str>, text: &str) -> Result<Vec<SecretFinding>, SecretError> {
    let matches = rules::collect_matches(text)?;
    let path = path.map(str::to_owned);
    let mut findings = Vec::with_capacity(matches.len());
    let mut cursor = 0usize;
    let mut line = 1u32;
    let mut column = 1u32;
    for matched in matches {
        advance_position(&text[cursor..matched.start], &mut line, &mut column);
        let start_line = line;
        let start_column = column;
        advance_position(&text[matched.start..matched.end], &mut line, &mut column);
        cursor = matched.end;
        findings.push(SecretFinding {
            kind: matched.kind,
            path: path.clone(),
            line: start_line,
            column: start_column,
            byte_start: matched.start,
            byte_end: matched.end,
        });
    }
    Ok(findings)
}

fn advance_position(segment: &str, line: &mut u32, column: &mut u32) {
    for character in segment.chars() {
        if character == '\n' {
            *line = line.saturating_add(1);
            *column = 1;
        } else {
            *column = column.saturating_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn findings_serialize_without_the_matched_value() {
        let secret = "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789";
        let findings =
            scan_text(Some("src/config.ts"), &format!("const key = \"{secret}\";")).expect("scan");
        assert!(!findings.is_empty());
        let json = serde_json::to_string(&findings).expect("serialize");
        assert!(!json.contains(secret));
        assert!(json.contains("known_token"));
        assert!(json.contains("byteStart"));
    }

    #[test]
    fn absolute_temporary_paths_with_a_sensitive_filename_are_not_high_entropy_secrets() {
        let path = "/private/var/folders/td/609dj45d7gl546wl1mn7dsbh0000gn/T/.tmp1oY2mw/profile-secret.json";
        let findings = scan_text(Some("memory-import.source-label"), path).expect("scan");
        assert!(findings.is_empty(), "{findings:?}");
        let labelled = format!("api_secret = \"{}\"", "A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6");
        assert!(
            !scan_text(Some("src/config.ts"), &labelled)
                .expect("scan")
                .is_empty()
        );
    }

    #[test]
    fn oversized_text_fails_closed() {
        let huge = "a".repeat(MAX_SCAN_BYTES + 1);
        assert!(matches!(
            scan_text(None, &huge),
            Err(SecretError::TooLarge { .. })
        ));
    }
}
