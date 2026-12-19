use chardetng::EncodingDetector;
use encoding_rs::Encoding;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const DEFAULT_MAX_TEXT_BYTES: u64 = 2 * 1024 * 1024;

const MEDIA_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "tif", "tiff", "avif", "heic", "mp3", "wav",
    "ogg", "oga", "flac", "m4a", "aac", "mp4", "m4v", "mov", "webm", "mkv", "avi",
];

const ARCHIVE_EXTENSIONS: &[&str] = &[
    "zip", "tar", "gz", "tgz", "bz2", "xz", "zst", "7z", "rar", "jar", "war",
];

const UNSUPPORTED_EXTENSIONS: &[&str] = &[
    "pdf", "o", "a", "so", "dylib", "dll", "exe", "class", "wasm", "pyc", "pyo", "bin", "sqlite",
    "sqlite3", "db", "woff", "woff2", "ttf", "otf", "eot",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileState {
    Parsed,
    IndexedText,
    Catalogued,
    Excluded,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileReasonCode {
    Binary,
    Media,
    Archive,
    Oversized,
    Unsupported,
    VcsIgnore,
    Vendor,
    UserExclusion,
    ReadError,
    DecodeError,
    ParseError,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileReason {
    pub code: FileReasonCode,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedText {
    pub text: String,
    pub encoding: &'static str,
    pub had_errors: bool,
}

pub fn decode_text(bytes: &[u8]) -> DecodedText {
    if let Some((encoding, _)) = Encoding::for_bom(bytes) {
        let (text, had_errors) = encoding.decode_with_bom_removal(bytes);
        return DecodedText {
            text: text.into_owned(),
            encoding: encoding.name(),
            had_errors,
        };
    }

    if let Ok(text) = std::str::from_utf8(bytes) {
        return DecodedText {
            text: text.to_owned(),
            encoding: encoding_rs::UTF_8.name(),
            had_errors: false,
        };
    }

    let mut detector = EncodingDetector::new();
    detector.feed(bytes, true);
    let encoding = detector.guess(None, true);
    let (text, _, had_errors) = encoding.decode(bytes);
    DecodedText {
        text: text.into_owned(),
        encoding: encoding.name(),
        had_errors,
    }
}

pub fn catalogued_reason(
    relative_path: &str,
    size: u64,
    max_text_bytes: u64,
) -> Option<FileReason> {
    let extension = Path::new(relative_path)
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase);

    if let Some(extension) = extension.as_deref() {
        let classified = if MEDIA_EXTENSIONS.contains(&extension) {
            Some((FileReasonCode::Media, "media"))
        } else if ARCHIVE_EXTENSIONS.contains(&extension) {
            Some((FileReasonCode::Archive, "archive"))
        } else if UNSUPPORTED_EXTENSIONS.contains(&extension) {
            Some((FileReasonCode::Unsupported, "unsupported"))
        } else {
            None
        };
        if let Some((code, kind)) = classified {
            return Some(FileReason {
                code,
                detail: Some(format!("{kind} file: .{extension}")),
            });
        }
    }

    if size > max_text_bytes {
        return Some(FileReason {
            code: FileReasonCode::Oversized,
            detail: Some(format!(
                "size {size} exceeds the {max_text_bytes} byte text limit"
            )),
        });
    }

    None
}

pub fn binary_reason(bytes: &[u8]) -> Option<FileReason> {
    if bytes.is_empty() {
        return None;
    }
    if let Some((encoding, bom_len)) = Encoding::for_bom(bytes) {
        if encoding == encoding_rs::UTF_16LE || encoding == encoding_rs::UTF_16BE {
            let (text, _) = encoding.decode_with_bom_removal(bytes);
            return text_binary_reason(&text);
        }
        return byte_binary_reason(&bytes[bom_len..]);
    }
    byte_binary_reason(bytes)
}

fn byte_binary_reason(bytes: &[u8]) -> Option<FileReason> {
    if bytes.is_empty() {
        return None;
    }
    if bytes.contains(&0) {
        return Some(FileReason {
            code: FileReasonCode::Binary,
            detail: Some("contains NUL bytes".to_owned()),
        });
    }

    let controls = bytes
        .iter()
        .filter(|&&byte| byte == 0x7F || (byte < 0x20 && !matches!(byte, b'\t' | b'\n' | b'\r')))
        .count();
    if controls * 10 > bytes.len() {
        return Some(FileReason {
            code: FileReasonCode::Binary,
            detail: Some("control bytes exceed 10% of content".to_owned()),
        });
    }
    None
}

fn text_binary_reason(text: &str) -> Option<FileReason> {
    if text.is_empty() {
        return None;
    }
    if text.contains('\0') {
        return Some(FileReason {
            code: FileReasonCode::Binary,
            detail: Some("contains NUL characters".to_owned()),
        });
    }
    let chars = text.chars().count();
    let controls = text
        .chars()
        .filter(|character| character.is_control() && !matches!(character, '\t' | '\n' | '\r'))
        .count();
    if controls * 10 > chars {
        return Some(FileReason {
            code: FileReasonCode::Binary,
            detail: Some("control characters exceed 10% of content".to_owned()),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_text_strips_a_utf8_bom() {
        let decoded = decode_text(b"\xEF\xBB\xBFhi");
        assert_eq!(decoded.text, "hi");
        assert_eq!(decoded.encoding, "UTF-8");
        assert!(!decoded.had_errors);
    }

    #[test]
    fn decode_text_handles_utf16_boms() {
        let little_endian = decode_text(b"\xFF\xFEh\0i\0");
        assert_eq!(little_endian.text, "hi");
        assert_eq!(little_endian.encoding, "UTF-16LE");
        assert!(!little_endian.had_errors);

        let big_endian = decode_text(b"\xFE\xFF\0h\0i");
        assert_eq!(big_endian.text, "hi");
        assert_eq!(big_endian.encoding, "UTF-16BE");
        assert!(!big_endian.had_errors);
    }

    #[test]
    fn decode_text_replaces_invalid_utf8_bytes() {
        let decoded = decode_text(b"\xEF\xBB\xBFa\xFFb");
        assert_eq!(decoded.text, "a\u{FFFD}b");
        assert_eq!(decoded.encoding, "UTF-8");
        assert!(decoded.had_errors);
    }

    #[test]
    fn decode_text_detects_legacy_encoding() {
        let decoded = decode_text(b"caf\xe9");
        assert_eq!(decoded.text, "café");
        assert_ne!(decoded.encoding, "UTF-8");
        assert!(!decoded.had_errors);
    }

    #[test]
    fn decode_text_handles_empty_input() {
        let decoded = decode_text(b"");
        assert_eq!(decoded.text, "");
        assert_eq!(decoded.encoding, "UTF-8");
        assert!(!decoded.had_errors);
    }

    #[test]
    fn binary_reason_rejects_nul_and_control_heavy_content() {
        assert_eq!(
            binary_reason(b"a\0b").map(|reason| reason.code),
            Some(FileReasonCode::Binary)
        );
        assert_eq!(
            binary_reason(&[1_u8; 32]).map(|reason| reason.code),
            Some(FileReasonCode::Binary)
        );
        assert!(binary_reason(b"hello\tworld\n").is_none());
        assert!(binary_reason(b"\xFF\xFEh\0i\0").is_none());
        assert!(binary_reason(b"\xEF\xBB\xBFhello").is_none());
        assert_eq!(
            binary_reason(b"\xEF\xBB\xBFa\0b").map(|reason| reason.code),
            Some(FileReasonCode::Binary)
        );
        assert_eq!(
            binary_reason(&[
                0xEF, 0xBB, 0xBF, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
                1, 1, 1, 1, 1, 1, 1, 1, 1, 1
            ])
            .map(|reason| reason.code),
            Some(FileReasonCode::Binary)
        );
        assert!(binary_reason(b"\xFF\xFEa\0b\0").is_none());
    }

    #[test]
    fn catalogued_reason_reports_media_archives_compiled_files_and_size() {
        assert_eq!(DEFAULT_MAX_TEXT_BYTES, 2 * 1024 * 1024);
        assert_eq!(
            catalogued_reason("assets/logo.PNG", 100, DEFAULT_MAX_TEXT_BYTES)
                .map(|reason| reason.code),
            Some(FileReasonCode::Media)
        );
        assert_eq!(
            catalogued_reason("bundle.zip", 100, DEFAULT_MAX_TEXT_BYTES).map(|reason| reason.code),
            Some(FileReasonCode::Archive)
        );
        assert_eq!(
            catalogued_reason("app.wasm", 100, DEFAULT_MAX_TEXT_BYTES).map(|reason| reason.code),
            Some(FileReasonCode::Unsupported)
        );
        assert_eq!(
            catalogued_reason(
                "notes.txt",
                DEFAULT_MAX_TEXT_BYTES + 1,
                DEFAULT_MAX_TEXT_BYTES
            )
            .map(|reason| reason.code),
            Some(FileReasonCode::Oversized)
        );
        assert!(catalogued_reason("notes.unknown", 10, DEFAULT_MAX_TEXT_BYTES).is_none());
    }

    #[test]
    fn states_and_reasons_serialize_with_engine_naming() {
        assert_eq!(
            serde_json::to_string(&FileState::IndexedText).unwrap(),
            "\"indexed_text\""
        );
        let reason = FileReason {
            code: FileReasonCode::VcsIgnore,
            detail: None,
        };
        let value = serde_json::to_value(&reason).unwrap();
        assert_eq!(value["code"], "vcs_ignore");
        assert!(value.get("detail").is_some());
    }
}
