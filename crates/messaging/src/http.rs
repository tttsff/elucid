use crate::{InboundAttachment, MAX_IMAGE_BYTES, data_url};

pub fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .user_agent("Elucid-Messaging/0.1")
        .build()
        .map_err(|error| error.without_url().to_string())
}

pub fn http_error(error: reqwest::Error) -> String {
    error.without_url().to_string()
}

pub async fn read_limited(
    response: reqwest::Response,
    max_bytes: usize,
) -> Result<(Vec<u8>, String), String> {
    if response
        .content_length()
        .is_some_and(|length| length > max_bytes as u64)
    {
        return Err("attachment is too large".to_owned());
    }
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let bytes = response.bytes().await.map_err(http_error)?;
    if bytes.len() > max_bytes {
        return Err("attachment is too large".to_owned());
    }
    Ok((bytes.to_vec(), content_type))
}

/// Sniff common image formats so a provider receives a valid data URL even
/// when the platform labels an attachment as octet-stream.
pub fn sniff_image_mime(bytes: &[u8], hinted: &str) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some("image/jpeg");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    let hinted = hinted.to_ascii_lowercase();
    if hinted.starts_with("image/") && hinted != "image/svg+xml" {
        return Some(match hinted.as_str() {
            "image/jpeg" | "image/jpg" => "image/jpeg",
            "image/png" => "image/png",
            "image/webp" => "image/webp",
            "image/gif" => "image/gif",
            _ => "image/png",
        });
    }
    None
}

pub fn attachment_from_bytes(
    name: &str,
    mime_hint: &str,
    bytes: &[u8],
) -> Option<InboundAttachment> {
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let mime = sniff_image_mime(bytes, mime_hint)?;
    Some(InboundAttachment {
        name: if name.trim().is_empty() {
            format!("image.{}", mime.rsplit('/').next().unwrap_or("png"))
        } else {
            name.to_owned()
        },
        mime: mime.to_owned(),
        data_url: data_url(mime, bytes),
    })
}

pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let mut out = text.chars().take(max_chars).collect::<String>();
    out.push('…');
    out
}

#[cfg(test)]
fn decode_data_url(data_url: &str) -> Option<(&str, Vec<u8>)> {
    use base64::Engine as _;
    let (header, body) = data_url.split_once(',')?;
    let mime = header.strip_prefix("data:")?.split(';').next()?;
    if !header.contains(";base64") {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(body)
        .ok()?;
    Some((mime, bytes))
}

/// Split a long reply into platform-sized chunks, preferring line and word
/// boundaries and closing/reopening fenced code blocks so Markdown survives.
pub fn split_message(text: &str, limit: usize) -> Vec<String> {
    let limit = limit.max(48);
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    if normalized.trim().is_empty() {
        return Vec::new();
    }
    if normalized.chars().count() <= limit {
        return vec![normalized];
    }
    let mut chunks = Vec::new();
    let mut remaining = normalized.as_str();
    let mut reopen_fence: Option<String> = None;
    while !remaining.is_empty() {
        let total_chars = remaining.chars().count();
        if total_chars <= limit {
            let mut last = remaining.to_owned();
            if let Some(fence) = &reopen_fence {
                last = format!("{fence}{last}");
            }
            chunks.push(last);
            break;
        }
        let effective_limit = if reopen_fence.is_some() {
            limit.saturating_sub(8).max(40)
        } else {
            limit
        };
        let mut prefix_len = 0usize;
        if let Some(fence) = &reopen_fence {
            prefix_len = fence.chars().count();
            // Reserve room for the closing fence appended below.
            prefix_len += 4;
        }
        let budget = effective_limit.saturating_sub(prefix_len);
        let mut byte_cut = remaining.len();
        let mut last_newline: Option<usize> = None;
        let mut last_space: Option<usize> = None;
        for (position, (index, ch)) in remaining.char_indices().enumerate() {
            if position >= budget {
                byte_cut = index;
                break;
            }
            if ch == '\n' {
                last_newline = Some(index + 1);
            } else if ch.is_whitespace() {
                last_space = Some(index + 1);
            }
        }
        let mut cut = byte_cut;
        if let Some(newline) = last_newline
            && newline > budget / 3
        {
            cut = newline;
        } else if let Some(space) = last_space
            && space > budget / 3
        {
            cut = space;
        }
        let raw_chunk = &remaining[..cut];
        let mut chunk = raw_chunk.trim_end().to_owned();
        if let Some(fence) = reopen_fence.take() {
            chunk = format!("{fence}{chunk}");
        }
        let fences = chunk.matches("```").count();
        let mut appended_close = false;
        if fences % 2 == 1 {
            chunk.push_str("\n```");
            appended_close = true;
        }
        chunks.push(chunk);
        remaining = &remaining[cut..];
        while remaining.starts_with('\n') || remaining.starts_with(' ') {
            remaining = &remaining[1..];
        }
        if appended_close {
            let opener = extract_fence_language(raw_chunk);
            reopen_fence = Some(opener.unwrap_or_else(|| "```\n".to_owned()));
        }
    }
    chunks
}

fn extract_fence_language(chunk: &str) -> Option<String> {
    let start = chunk.find("```")?;
    let rest = &chunk[start + 3..];
    let language = rest
        .split(['\n', '\r'])
        .next()
        .unwrap_or("")
        .trim()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '_' | '#'))
        .take(20)
        .collect::<String>();
    if language.is_empty() {
        Some("```\n".to_owned())
    } else {
        Some(format!("```{language}\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_respect_limits_and_keep_fences_balanced() {
        let body = format!(
            "intro\n```rust\n{}\n```\nending",
            (0..80)
                .map(|i| format!("let value_{i} = {i};"))
                .collect::<Vec<_>>()
                .join("\n")
        );
        let chunks = split_message(&body, 120);
        assert!(chunks.len() > 2);
        for chunk in &chunks {
            assert!(chunk.chars().count() <= 120, "{chunk}");
            assert_eq!(chunk.matches("```").count() % 2, 0, "{chunk}");
        }
        assert!(chunks.iter().all(|chunk| !chunk.trim().is_empty()));
    }

    #[test]
    fn short_text_is_a_single_chunk() {
        assert_eq!(split_message("hello", 100), vec!["hello".to_owned()]);
        assert!(split_message("   ", 100).is_empty());
    }

    #[test]
    fn images_are_sniffed_and_size_limited() {
        let png = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0];
        let attachment =
            attachment_from_bytes("photo", "application/octet-stream", &png).expect("png");
        assert_eq!(attachment.mime, "image/png");
        assert!(attachment.data_url.starts_with("data:image/png;base64,"));
        assert!(attachment_from_bytes("x", "text/plain", b"hello").is_none());
        assert!(
            attachment_from_bytes("big", "image/png", &vec![0u8; MAX_IMAGE_BYTES + 1]).is_none()
        );
    }

    #[test]
    fn _data_url_decoder_compiles() {
        let (mime, bytes) = decode_data_url("data:image/png;base64,AAEC").unwrap();
        assert_eq!(mime, "image/png");
        assert_eq!(bytes, vec![0, 1, 2]);
    }
}
