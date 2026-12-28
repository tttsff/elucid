use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex as StdMutex;
use std::sync::atomic::{AtomicU64, Ordering};

pub const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_IMAGE_PIXELS: u64 = 64_000_000;
pub const MAX_IMAGE_FRAMES: u32 = 500;
pub const MAX_IMAGES: usize = 24;
pub const MAX_SERVE_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_DECODE_BYTES: usize = 256 * 1024 * 1024;

static TOKEN_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("image is too large")]
    TooLarge,
    #[error("image dimensions or frame count exceed limits")]
    Limits,
    #[error("unsupported image format")]
    Unsupported,
    #[error("media token not found or outside the project")]
    NotFound,
    #[error("media registry is full")]
    Full,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaEntry {
    pub token: String,
    pub project_root: PathBuf,
    pub path: PathBuf,
    pub mime: String,
    pub size: usize,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
}

#[derive(Default)]
pub struct MediaRegistry {
    entries: StdMutex<BTreeMap<String, MediaEntry>>,
}

impl MediaRegistry {
    #[allow(clippy::too_many_arguments)]
    pub fn insert(
        &self,
        project_root: &Path,
        path: &Path,
        mime: &str,
        size: usize,
        width: u32,
        height: u32,
        frames: u32,
    ) -> Result<String, MediaError> {
        if size > MAX_IMAGE_BYTES || size > MAX_SERVE_BYTES {
            return Err(MediaError::TooLarge);
        }
        if width as u64 * height as u64 > MAX_IMAGE_PIXELS || frames > MAX_IMAGE_FRAMES {
            return Err(MediaError::Limits);
        }
        let mut entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        if entries.len() >= MAX_IMAGES {
            return Err(MediaError::Full);
        }
        let token = format!(
            "media-{}",
            TOKEN_SEQUENCE.fetch_add(1, Ordering::Relaxed) + 1
        );
        entries.insert(
            token.clone(),
            MediaEntry {
                token: token.clone(),
                project_root: project_root.to_path_buf(),
                path: path.to_path_buf(),
                mime: mime.to_owned(),
                size,
                width,
                height,
                frames,
            },
        );
        Ok(token)
    }

    pub fn get(&self, token: &str, project_root: &Path) -> Result<MediaEntry, MediaError> {
        let entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        let entry = entries.get(token).ok_or(MediaError::NotFound)?;
        if entry.project_root != project_root {
            return Err(MediaError::NotFound);
        }
        Ok(entry.clone())
    }

    pub fn revoke(&self, token: &str) -> bool {
        self.entries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(token)
            .is_some()
    }

    pub fn revoke_project(&self, project_root: &Path) -> usize {
        let mut entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        let before = entries.len();
        entries.retain(|_, entry| entry.project_root != project_root);
        before - entries.len()
    }

    pub fn len(&self) -> usize {
        self.entries.lock().unwrap_or_else(|p| p.into_inner()).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub fn detect_image_mime(bytes: &[u8]) -> Option<(&'static str, u32, u32, u32)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() >= 24 {
        let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
        let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
        return Some(("image/png", width, height, 1));
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some(("image/jpeg", 1, 1, 1));
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        if bytes.len() < 10 {
            return None;
        }
        let width = u16::from_le_bytes([bytes[6], bytes[7]]) as u32;
        let height = u16::from_le_bytes([bytes[8], bytes[9]]) as u32;
        return Some(("image/gif", width, height, 1));
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return Some(("image/webp", 1, 1, 1));
    }
    if bytes.starts_with(b"BM") && bytes.len() >= 26 {
        let width = i32::from_le_bytes(bytes[18..22].try_into().ok()?).unsigned_abs();
        let height = i32::from_le_bytes(bytes[22..26].try_into().ok()?).unsigned_abs();
        return Some(("image/bmp", width, height, 1));
    }
    if bytes.starts_with(&[0, 0, 1, 0]) && bytes.len() >= 8 {
        return Some(("image/x-icon", 1, 1, 1));
    }
    if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        return Some(("image/tiff", 1, 1, 1));
    }
    None
}
