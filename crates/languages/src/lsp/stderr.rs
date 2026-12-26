use std::io::Read;
use std::sync::{Arc, Mutex};

pub const MAX_STDERR_BYTES: usize = 64 * 1024;
const MAX_ERROR_CHARS: usize = 4 * 1024;

pub fn capture_stderr<R: Read>(mut reader: R, buffer: Arc<Mutex<Vec<u8>>>) {
    let mut chunk = [0_u8; 8192];
    loop {
        let count = match reader.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(count) => count,
        };
        let mut buffer = buffer.lock().unwrap_or_else(|p| p.into_inner());
        buffer.extend_from_slice(&chunk[..count]);
        if buffer.len() > MAX_STDERR_BYTES {
            let excess = buffer.len() - MAX_STDERR_BYTES;
            buffer.drain(..excess);
        }
    }
}

pub fn error_detail(buffer: &[u8], reason: &str) -> String {
    let detail = sanitize_stderr(buffer);
    if detail.is_empty() {
        reason.to_owned()
    } else {
        format!("{reason}: {detail}")
    }
}

pub fn sanitize_stderr(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut clean = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\u{1b}' {
            // Skip ANSI CSI sequences, including their final letter.
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if ('@'..='~').contains(&next) {
                        break;
                    }
                }
            }
            continue;
        }
        if character == '\n' || character == '\t' || !character.is_control() {
            clean.push(character);
        }
    }
    let mut redacted = String::with_capacity(clean.len());
    for line in clean.lines() {
        let lower = line.to_ascii_lowercase();
        let sensitive = [
            "token",
            "secret",
            "password",
            "api_key",
            "apikey",
            "authorization",
            "credential",
        ]
        .iter()
        .any(|needle| lower.contains(needle));
        if sensitive && let Some(separator) = line.find('=') {
            redacted.push_str(&line[..=separator]);
            redacted.push_str("<redacted>");
        } else if let Some(index) = line.find("Bearer ") {
            redacted.push_str(&line[..index + 7]);
            redacted.push_str("<redacted>");
        } else if line.contains("-----BEGIN") && line.contains("PRIVATE KEY-----") {
            redacted.push_str("<redacted-private-key>");
        } else {
            redacted.push_str(line);
        }
        redacted.push('\n');
    }
    if redacted.len() > MAX_ERROR_CHARS {
        let ellipsis = "…";
        let mut end = MAX_ERROR_CHARS - ellipsis.len();
        while !redacted.is_char_boundary(end) {
            end -= 1;
        }
        redacted.truncate(end);
        redacted.push_str(ellipsis);
    }
    redacted.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_ansi_and_redacts_secrets() {
        let detail =
            sanitize_stderr(b"\x1b[31mTOKEN=canary\x1b[0m Bearer abcdef\nordinary output\n");
        assert!(!detail.contains("canary"));
        assert!(!detail.contains("abcdef"));
        assert!(!detail.contains("\u{1b}"));
        assert!(detail.contains("ordinary output"));
    }

    #[test]
    fn bounds_error_text() {
        let detail = sanitize_stderr(&vec![b'x'; MAX_ERROR_CHARS * 2]);
        assert!(detail.len() <= MAX_ERROR_CHARS + 1);
    }
}
