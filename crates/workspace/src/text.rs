use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineEnding {
    Lf,
    Crlf,
    Cr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextFormat {
    pub bom: bool,
    pub line_ending: LineEnding,
    pub final_newline: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum TextError {
    #[error("text is not valid UTF-8")]
    InvalidUtf8,
    #[error("mixed line endings are not supported")]
    MixedLineEndings,
    #[error("text exceeds 2 MiB")]
    TooLarge,
}

pub fn detect_text_format(bytes: &[u8]) -> Result<TextFormat, TextError> {
    if bytes.len() > 2 * 1024 * 1024 {
        return Err(TextError::TooLarge);
    }
    let bom = bytes.starts_with(&[0xef, 0xbb, 0xbf]);
    let content = if bom { &bytes[3..] } else { bytes };
    let text = std::str::from_utf8(content).map_err(|_| TextError::InvalidUtf8)?;
    let mut ending = None;
    let mut index = 0;
    while index < text.len() {
        let character = text[index..].chars().next().unwrap();
        if character == '\r' {
            let next = text[index + 1..].chars().next();
            let current = if next == Some('\n') {
                index += 2;
                LineEnding::Crlf
            } else {
                index += 1;
                LineEnding::Cr
            };
            if ending.is_some_and(|previous| previous != current) {
                return Err(TextError::MixedLineEndings);
            }
            ending = Some(current);
        } else if character == '\n' {
            index += 1;
            if ending.is_some_and(|previous| previous != LineEnding::Lf) {
                return Err(TextError::MixedLineEndings);
            }
            ending = Some(LineEnding::Lf);
        } else {
            index += character.len_utf8();
        }
    }
    Ok(TextFormat {
        bom,
        line_ending: ending.unwrap_or(LineEnding::Lf),
        final_newline: text.ends_with('\n') || text.ends_with('\r'),
    })
}

pub fn normalize_for_match(bytes: &[u8]) -> Result<String, TextError> {
    let format = detect_text_format(bytes)?;
    let content = if format.bom { &bytes[3..] } else { bytes };
    let text = std::str::from_utf8(content).map_err(|_| TextError::InvalidUtf8)?;
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

pub fn encode_text(text: &str, format: &TextFormat) -> Vec<u8> {
    let mut normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    if !format.final_newline && normalized.ends_with('\n') {
        normalized.pop();
    } else if format.final_newline && !normalized.ends_with('\n') {
        normalized.push('\n');
    }
    let ending = match format.line_ending {
        LineEnding::Lf => "\n",
        LineEnding::Crlf => "\r\n",
        LineEnding::Cr => "\r",
    };
    let encoded = normalized.replace('\n', ending);
    let mut bytes = Vec::new();
    if format.bom {
        bytes.extend_from_slice(&[0xef, 0xbb, 0xbf]);
    }
    bytes.extend_from_slice(encoded.as_bytes());
    bytes
}
