use lsp_types::{Position, Range};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextChange {
    pub range: Option<Range>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SyncError {
    #[error("change {index}: line {line} is out of range")]
    LineOutOfRange { index: usize, line: u32 },
    #[error("change {index}: UTF-16 column is out of range")]
    ColumnOutOfRange { index: usize },
    #[error("change {index}: range splits a UTF-16 surrogate pair")]
    SplitSurrogate { index: usize },
    #[error("change {index}: range start is after range end")]
    ReversedRange { index: usize },
}

/// Apply LSP changes in wire order. Every range is validated against the text
/// produced by preceding changes; an error returns no partial result.
pub fn apply_text_changes(text: &str, changes: &[TextChange]) -> Result<String, SyncError> {
    let mut current = text.to_owned();
    for (index, change) in changes.iter().enumerate() {
        let Some(range) = change.range else {
            current = change.text.clone();
            continue;
        };
        let start = position_to_offset(&current, range.start, index)?;
        let end = position_to_offset(&current, range.end, index)?;
        if start > end {
            return Err(SyncError::ReversedRange { index });
        }
        current.replace_range(start..end, &change.text);
    }
    Ok(current)
}

fn position_to_offset(text: &str, position: Position, index: usize) -> Result<usize, SyncError> {
    let lines = line_bounds(text);
    let Some(&(start, content_end, _)) = lines.get(position.line as usize) else {
        return Err(SyncError::LineOutOfRange {
            index,
            line: position.line,
        });
    };
    let target = position.character;
    let mut column = 0_u32;
    for (offset, character) in text[start..content_end].char_indices() {
        if column == target {
            return Ok(start + offset);
        }
        let width = character.len_utf16() as u32;
        if column + width > target {
            return Err(SyncError::SplitSurrogate { index });
        }
        column += width;
    }
    if column == target {
        Ok(content_end)
    } else {
        Err(SyncError::ColumnOutOfRange { index })
    }
}

/// Return `(line start, content end, next line start)` for LF, CRLF and CR.
fn line_bounds(text: &str) -> Vec<(usize, usize, usize)> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((index, character)) = chars.next() {
        if character != '\n' && character != '\r' {
            continue;
        }
        let content_end = index;
        let mut next = index + character.len_utf8();
        if character == '\r' && matches!(chars.peek(), Some((_, '\n'))) {
            let (newline, _) = chars.next().expect("peeked newline");
            next = newline + 1;
        }
        lines.push((start, content_end, next));
        start = next;
    }
    lines.push((start, text.len(), text.len()));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(start_line: u32, start_character: u32, end_line: u32, end_character: u32) -> Range {
        Range {
            start: Position::new(start_line, start_character),
            end: Position::new(end_line, end_character),
        }
    }

    #[test]
    fn applies_changes_sequentially_and_handles_utf16() {
        let changes = vec![
            TextChange {
                range: Some(range(0, 0, 0, 1)),
                text: "😀".to_owned(),
            },
            TextChange {
                range: Some(range(0, 2, 0, 2)),
                text: "!".to_owned(),
            },
        ];
        assert_eq!(apply_text_changes("ab", &changes).unwrap(), "😀!b");
        assert!(matches!(
            apply_text_changes(
                "😀",
                &[TextChange {
                    range: Some(range(0, 1, 0, 1)),
                    text: "x".to_owned()
                }]
            ),
            Err(SyncError::SplitSurrogate { .. })
        ));
    }

    #[test]
    fn handles_crlf_tabs_and_rejects_out_of_range() {
        let changes = vec![TextChange {
            range: Some(range(1, 0, 1, 1)),
            text: "X".to_owned(),
        }];
        assert_eq!(apply_text_changes("a\r\n\tb", &changes).unwrap(), "a\r\nXb");
        assert!(
            apply_text_changes(
                "a",
                &[TextChange {
                    range: Some(range(2, 0, 2, 0)),
                    text: "x".to_owned()
                }]
            )
            .is_err()
        );
        assert!(
            apply_text_changes(
                "a",
                &[TextChange {
                    range: Some(range(0, 2, 0, 2)),
                    text: "x".to_owned()
                }]
            )
            .is_err()
        );
    }
}
