use serde_json::Value;
use std::io::{BufRead, Read, Write};
use thiserror::Error;

const MAX_HEADERS: usize = 64;
const MAX_HEADER_LINE_BYTES: usize = 8 * 1024;

#[derive(Debug, Error)]
pub(crate) enum LspProtocolError {
    #[error("language server I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("language server sent invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("malformed LSP header: {0}")]
    Header(String),
    #[error("LSP frame declared {size} bytes, above the {limit} byte limit")]
    TooLarge { size: usize, limit: usize },
    #[error("unexpected end of LSP stream while reading {0}")]
    UnexpectedEof(&'static str),
}

/// Read one Content-Length framed JSON-RPC message.
///
/// EOF before any header returns `Ok(None)`. A missing, duplicate or malformed
/// Content-Length, an oversized announcement, a truncated body or invalid JSON
/// is an error. The message-size cap is applied before the body is allocated.
pub(crate) fn read_message<R: BufRead>(
    reader: &mut R,
    max_message_bytes: usize,
) -> Result<Option<Value>, LspProtocolError> {
    let mut content_length = None;
    let mut headers = 0_usize;

    loop {
        let Some(line) = read_header_line(reader)? else {
            if headers == 0 {
                return Ok(None);
            }
            return Err(LspProtocolError::UnexpectedEof("headers"));
        };
        let line = String::from_utf8(line)
            .map_err(|_| LspProtocolError::Header("header line is not valid UTF-8".into()))?;
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        headers += 1;
        if headers > MAX_HEADERS {
            return Err(LspProtocolError::Header("too many headers".into()));
        }
        let Some((name, value)) = trimmed.split_once(':') else {
            return Err(LspProtocolError::Header(format!(
                "header lacks a colon: {trimmed}"
            )));
        };
        let name = name.trim();
        if name.is_empty() {
            return Err(LspProtocolError::Header("empty header name".into()));
        }
        if name.eq_ignore_ascii_case("content-length") {
            let length = value.trim().parse::<usize>().map_err(|_| {
                LspProtocolError::Header(format!("invalid Content-Length: {}", value.trim()))
            })?;
            if content_length.replace(length).is_some() {
                return Err(LspProtocolError::Header(
                    "duplicate Content-Length header".into(),
                ));
            }
        }
    }

    let Some(length) = content_length else {
        return Err(LspProtocolError::Header(
            "missing Content-Length header".into(),
        ));
    };
    if length > max_message_bytes {
        return Err(LspProtocolError::TooLarge {
            size: length,
            limit: max_message_bytes,
        });
    }
    // Do not allocate the announced size up front: a misbehaving server could announce the
    // maximum and send only a few bytes. Grow the buffer only as body bytes actually arrive.
    let mut body = Vec::with_capacity(length.min(64 * 1024));
    let read = std::io::Read::take(&mut *reader, length as u64)
        .read_to_end(&mut body)
        .map_err(|_| LspProtocolError::UnexpectedEof("body"))?;
    if read != length {
        return Err(LspProtocolError::UnexpectedEof("body"));
    }
    let value = serde_json::from_slice(&body)?;
    Ok(Some(value))
}

/// Read one header line without letting a server grow the line without bound.
///
/// At most `MAX_HEADER_LINE_BYTES + 1` bytes are accumulated; an overlong line
/// is rejected before the rest of it is read. A line may end at EOF, matching
/// `BufRead::read_line` behavior for the final partial line.
fn read_header_line<R: BufRead>(reader: &mut R) -> Result<Option<Vec<u8>>, LspProtocolError> {
    let mut line = Vec::new();
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(if line.is_empty() { None } else { Some(line) });
        }
        let newline = available.iter().position(|byte| *byte == b'\n');
        let full_take = newline.map_or(available.len(), |index| index + 1);
        let remaining = MAX_HEADER_LINE_BYTES
            .saturating_add(1)
            .saturating_sub(line.len());
        let take = full_take.min(remaining);
        line.extend_from_slice(&available[..take]);
        reader.consume(take);
        if line.len() > MAX_HEADER_LINE_BYTES {
            return Err(LspProtocolError::Header("header line is too long".into()));
        }
        if newline.is_some() {
            return Ok(Some(line));
        }
    }
}

pub(crate) fn write_message<W: Write>(
    writer: &mut W,
    value: &Value,
) -> Result<(), LspProtocolError> {
    let body = serde_json::to_vec(value)?;
    write!(writer, "Content-Length: {}\r\n\r\n", body.len())?;
    writer.write_all(&body)?;
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{BufReader, Cursor};

    #[test]
    fn writes_and_reads_a_content_length_frame() {
        let value = json!({"jsonrpc":"2.0","id":1,"result":null});
        let mut bytes = Vec::new();
        write_message(&mut bytes, &value).unwrap();
        let mut reader = BufReader::new(Cursor::new(bytes));
        assert_eq!(read_message(&mut reader, 1024).unwrap(), Some(value));
        assert_eq!(read_message(&mut reader, 1024).unwrap(), None);
    }

    #[test]
    fn headers_are_case_insensitive_and_extra_headers_are_ignored() {
        let body = r#"{"jsonrpc":"2.0"}"#;
        let frame = format!(
            "content-length: {}\r\nContent-Type: application/vscode-jsonrpc; charset=utf-8\r\n\r\n{}",
            body.len(),
            body
        );
        let mut reader = BufReader::new(Cursor::new(frame.into_bytes()));
        let value = read_message(&mut reader, 1024).unwrap().unwrap();
        assert_eq!(value["jsonrpc"], "2.0");
    }

    #[test]
    fn malformed_and_incomplete_headers_are_rejected() {
        let malformed = b"Content-Length 12\r\n\r\n{}".to_vec();
        assert!(read_message(&mut BufReader::new(Cursor::new(malformed)), 1024).is_err());

        let missing = b"Content-Type: application/json\r\n\r\n{}".to_vec();
        assert!(read_message(&mut BufReader::new(Cursor::new(missing)), 1024).is_err());

        let truncated_headers = b"Content-Length: 2\r\n".to_vec();
        assert!(read_message(&mut BufReader::new(Cursor::new(truncated_headers)), 1024).is_err());
    }

    #[test]
    fn oversized_announced_and_truncated_bodies_are_rejected() {
        let oversized = b"Content-Length: 1024\r\n\r\n{}".to_vec();
        assert!(read_message(&mut BufReader::new(Cursor::new(oversized)), 8).is_err());

        let truncated = b"Content-Length: 10\r\n\r\n{}".to_vec();
        assert!(read_message(&mut BufReader::new(Cursor::new(truncated)), 1024).is_err());

        let invalid_json = b"Content-Length: 1\r\n\r\nx".to_vec();
        assert!(read_message(&mut BufReader::new(Cursor::new(invalid_json)), 1024).is_err());
    }
    struct EndlessHeader {
        consumed: usize,
    }

    const HEADER_BYTES: [u8; 1024] = [b'A'; 1024];

    impl std::io::Read for EndlessHeader {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let take = buffer.len().min(HEADER_BYTES.len());
            buffer[..take].copy_from_slice(&HEADER_BYTES[..take]);
            self.consumed += take;
            Ok(take)
        }
    }

    impl BufRead for EndlessHeader {
        fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
            Ok(&HEADER_BYTES)
        }

        fn consume(&mut self, amount: usize) {
            self.consumed += amount;
        }
    }

    #[test]
    fn overlong_header_is_rejected_with_a_bounded_read() {
        let mut reader = EndlessHeader { consumed: 0 };
        let error = read_message(&mut reader, 1024).unwrap_err();
        assert!(
            matches!(&error, LspProtocolError::Header(message) if message.contains("too long")),
            "unexpected error: {error:?}"
        );
        assert!(
            reader.consumed <= MAX_HEADER_LINE_BYTES + 1,
            "read {} bytes for a bounded header",
            reader.consumed
        );
    }
}
