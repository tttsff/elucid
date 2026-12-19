use lsp_types::{Position, Range};
use thiserror::Error;

pub type UcmPosition = (u32, u32);
pub type UcmRange = (UcmPosition, UcmPosition);

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PositionError {
    #[error("UCM line {line} is outside 1..={lines}")]
    UcmLine { line: u32, lines: usize },
    #[error("UCM column {column} is outside line {line}")]
    UcmColumn { line: u32, column: u32 },
    #[error("UCM column {column} on line {line} splits a character")]
    UcmBoundary { line: u32, column: u32 },
    #[error("LSP line {line} is outside 0..{lines}")]
    LspLine { line: u32, lines: usize },
    #[error("LSP character {character} on line {line} is outside the line")]
    LspCharacter { line: u32, character: u32 },
    #[error("LSP character {character} on line {line} splits a character")]
    LspBoundary { line: u32, character: u32 },
    #[error("range end precedes its start")]
    ReversedRange,
}

fn source_lines(text: &str) -> Vec<&str> {
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect()
}

/// Convert a one-based line/byte-column UCM position to a zero-based
/// line/UTF-16-character LSP position.
pub fn ucm_position_to_lsp(text: &str, line: u32, column: u32) -> Result<Position, PositionError> {
    let lines = source_lines(text);
    if line == 0 || line as usize > lines.len() {
        return Err(PositionError::UcmLine {
            line,
            lines: lines.len(),
        });
    }
    if column == 0 {
        return Err(PositionError::UcmColumn { line, column });
    }
    let line_text = lines[line as usize - 1];
    let byte_index =
        usize::try_from(column - 1).map_err(|_| PositionError::UcmColumn { line, column })?;
    if byte_index > line_text.len() {
        return Err(PositionError::UcmColumn { line, column });
    }
    if !line_text.is_char_boundary(byte_index) {
        return Err(PositionError::UcmBoundary { line, column });
    }
    let character = line_text[..byte_index].encode_utf16().count();
    let character =
        u32::try_from(character).map_err(|_| PositionError::UcmColumn { line, column })?;
    Ok(Position::new(line - 1, character))
}

/// Convert a zero-based line/UTF-16-character LSP position to a one-based
/// line/byte-column UCM position.
pub fn lsp_position_to_ucm(text: &str, position: Position) -> Result<UcmPosition, PositionError> {
    let lines = source_lines(text);
    let line_index = position.line as usize;
    if line_index >= lines.len() {
        return Err(PositionError::LspLine {
            line: position.line,
            lines: lines.len(),
        });
    }
    let line_text = lines[line_index];
    let mut units = 0_u32;
    let mut bytes = 0_usize;
    for character in line_text.chars() {
        if units == position.character {
            break;
        }
        let character_units = u32::try_from(character.len_utf16()).unwrap_or(2);
        if units + character_units > position.character {
            return Err(PositionError::LspBoundary {
                line: position.line,
                character: position.character,
            });
        }
        units += character_units;
        bytes += character.len_utf8();
    }
    if units != position.character {
        return Err(PositionError::LspCharacter {
            line: position.line,
            character: position.character,
        });
    }
    let column = u32::try_from(bytes + 1).map_err(|_| PositionError::LspCharacter {
        line: position.line,
        character: position.character,
    })?;
    Ok((position.line + 1, column))
}

pub fn ucm_range_to_lsp(
    text: &str,
    start_line: u32,
    start_column: u32,
    end_line: u32,
    end_column: u32,
) -> Result<Range, PositionError> {
    if (end_line, end_column) < (start_line, start_column) {
        return Err(PositionError::ReversedRange);
    }
    let start = ucm_position_to_lsp(text, start_line, start_column)?;
    let end = ucm_position_to_lsp(text, end_line, end_column)?;
    if (end.line, end.character) < (start.line, start.character) {
        return Err(PositionError::ReversedRange);
    }
    Ok(Range::new(start, end))
}

pub fn lsp_range_to_ucm(text: &str, range: Range) -> Result<UcmRange, PositionError> {
    if (range.end.line, range.end.character) < (range.start.line, range.start.character) {
        return Err(PositionError::ReversedRange);
    }
    let start = lsp_position_to_ucm(text, range.start)?;
    let end = lsp_position_to_ucm(text, range.end)?;
    if end < start {
        return Err(PositionError::ReversedRange);
    }
    Ok((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp_types::{Position, Range};

    #[test]
    fn ascii_positions_round_trip() {
        let text = "alpha\nbeta\ngamma";
        assert_eq!(
            ucm_position_to_lsp(text, 2, 3).unwrap(),
            Position::new(1, 2)
        );
        assert_eq!(
            lsp_position_to_ucm(text, Position::new(1, 2)).unwrap(),
            (2, 3)
        );
        assert_eq!(
            ucm_position_to_lsp(text, 3, 6).unwrap(),
            Position::new(2, 5)
        );
        assert_eq!(
            lsp_position_to_ucm(text, Position::new(2, 5)).unwrap(),
            (3, 6)
        );
    }

    #[test]
    fn lsp_positions_use_utf16_units_while_ucm_columns_are_bytes() {
        let text = "a😀b\ncafé";
        assert_eq!(
            ucm_position_to_lsp(text, 1, 2).unwrap(),
            Position::new(0, 1)
        );
        assert_eq!(
            ucm_position_to_lsp(text, 1, 6).unwrap(),
            Position::new(0, 3)
        );
        assert_eq!(
            lsp_position_to_ucm(text, Position::new(0, 3)).unwrap(),
            (1, 6)
        );
        assert_eq!(
            ucm_position_to_lsp(text, 2, 4).unwrap(),
            Position::new(1, 3)
        );
        assert_eq!(
            lsp_position_to_ucm(text, Position::new(1, 3)).unwrap(),
            (2, 4)
        );
    }

    #[test]
    fn invalid_positions_are_rejected() {
        let text = "a😀b\ncafé";
        assert!(ucm_position_to_lsp(text, 0, 1).is_err());
        assert!(ucm_position_to_lsp(text, 1, 0).is_err());
        assert!(ucm_position_to_lsp(text, 1, 3).is_err());
        assert!(ucm_position_to_lsp(text, 1, 9).is_err());
        assert!(ucm_position_to_lsp(text, 3, 1).is_err());
        assert!(lsp_position_to_ucm(text, Position::new(2, 0)).is_err());
        assert!(lsp_position_to_ucm(text, Position::new(0, 2)).is_err());
        assert!(lsp_position_to_ucm(text, Position::new(0, 9)).is_err());
    }

    #[test]
    fn ranges_round_trip_and_reject_reversed_ranges() {
        let text = "alpha\nbeta\ngamma";
        let range = ucm_range_to_lsp(text, 1, 1, 2, 4).unwrap();
        assert_eq!(range, Range::new(Position::new(0, 0), Position::new(1, 3)));
        assert_eq!(lsp_range_to_ucm(text, range).unwrap(), ((1, 1), (2, 4)));
        assert!(ucm_range_to_lsp(text, 2, 4, 1, 1).is_err());
        assert!(
            lsp_range_to_ucm(text, Range::new(Position::new(1, 3), Position::new(0, 0))).is_err()
        );
    }
}
