//! DAP framing: `Content-Length` headers followed by one JSON message.

use serde_json::Value;
use std::io::{self, BufRead, Write};

const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;
const MAX_HEADER_BYTES: u64 = 8 * 1024;

/// Read one message. `Ok(None)` is a clean end of stream between messages.
pub fn read_message(reader: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut length = None;
    let mut seen_header = false;
    loop {
        let mut line = Vec::new();
        let read = io::Read::take(&mut *reader, MAX_HEADER_BYTES).read_until(b'\n', &mut line)?;
        if read == 0 {
            return if seen_header {
                Err(io::ErrorKind::UnexpectedEof.into())
            } else {
                Ok(None)
            };
        }
        if line.last() != Some(&b'\n') {
            return Err(invalid("unterminated header"));
        }
        seen_header = true;
        let line = std::str::from_utf8(&line)
            .map_err(|_| invalid("header is not UTF-8"))?
            .trim();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = Some(
                value
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| invalid("invalid Content-Length"))?,
            );
        }
    }
    let length = length.ok_or_else(|| invalid("missing Content-Length"))?;
    if length > MAX_MESSAGE_BYTES {
        return Err(invalid("message is too large"));
    }
    let mut body = vec![0_u8; length];
    reader.read_exact(&mut body)?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|_| invalid("message is not valid JSON"))
}

pub fn write_message(writer: &mut impl Write, message: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    let mut frame = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    frame.extend_from_slice(&body);
    writer.write_all(&frame)?;
    writer.flush()
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Cursor;

    #[test]
    fn messages_survive_a_round_trip_back_to_back() {
        let first = json!({"seq": 1, "type": "event", "event": "åäö"});
        let second = json!({"seq": 2});
        let mut bytes = Vec::new();
        write_message(&mut bytes, &first).unwrap();
        write_message(&mut bytes, &second).unwrap();
        let mut reader = Cursor::new(bytes);
        assert_eq!(read_message(&mut reader).unwrap(), Some(first));
        assert_eq!(read_message(&mut reader).unwrap(), Some(second));
        assert_eq!(read_message(&mut reader).unwrap(), None);
    }

    #[test]
    fn extra_headers_are_ignored_and_names_are_case_insensitive() {
        let mut reader = Cursor::new(b"X-Other: 1\r\ncontent-length: 2\r\n\r\n{}".to_vec());
        assert_eq!(read_message(&mut reader).unwrap(), Some(json!({})));
    }

    #[test]
    fn broken_frames_are_errors_without_echoing_their_content() {
        for frame in [
            "X: 1\r\n\r\n{}",
            "Content-Length: nope\r\n\r\n{}",
            "Content-Length: 99999999999\r\n\r\n{}",
            "Content-Length: 10\r\n\r\n{}",
            "Content-Length: 8\r\n\r\nsecret!!",
            "Content-Length: 2",
        ] {
            let error = read_message(&mut Cursor::new(frame.as_bytes().to_vec())).unwrap_err();
            assert!(!error.to_string().contains("secret"), "{error}");
        }
    }
}
