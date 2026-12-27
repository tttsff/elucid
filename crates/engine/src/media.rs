use crate::engine::{
    Engine, ensure_editable_location, has_multiple_hard_links, normalize_edit_relative_path,
    policy_data_dir,
};
use crate::error::EngineError;
use engine_workspace::media::{MAX_DECODE_BYTES, MAX_SERVE_BYTES, MediaError, detect_image_mime};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaOpenResult {
    pub token: String,
    pub mime: String,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub size: usize,
}

impl From<MediaError> for EngineError {
    fn from(error: MediaError) -> Self {
        EngineError::Workspace(error.to_string())
    }
}

impl Engine {
    pub async fn media_open(&self, path: &str) -> Result<MediaOpenResult, EngineError> {
        let (root, _) = self.workspace_active().await?;
        let data_dir = policy_data_dir(&self.inner);
        let relative = normalize_edit_relative_path(path)?;
        let candidate = root.join(relative);
        if std::fs::symlink_metadata(&candidate)
            .is_ok_and(|metadata| metadata.file_type().is_symlink())
        {
            return Err(EngineError::FilePathSymlink(path.to_owned()));
        }
        let canonical = candidate.canonicalize()?;
        ensure_editable_location(&canonical, &root, &data_dir, path)?;
        let metadata = std::fs::metadata(&canonical)?;
        if !metadata.is_file() {
            return Err(EngineError::FileNotRegular(path.to_owned()));
        }
        if has_multiple_hard_links(&metadata) {
            return Err(EngineError::FileHardLinked(path.to_owned()));
        }
        let bytes = std::fs::read(&canonical)?;
        let (mime, width, height, frames) = detect_image_mime(&bytes)
            .ok_or_else(|| EngineError::Workspace("unsupported image format".into()))?;
        let token =
            self.inner
                .media
                .insert(&root, &canonical, mime, bytes.len(), width, height, frames)?;
        Ok(MediaOpenResult {
            token,
            mime: mime.to_owned(),
            width,
            height,
            frames,
            size: bytes.len(),
        })
    }

    pub async fn media_read(&self, token: &str) -> Result<Vec<u8>, EngineError> {
        let (root, _) = self.workspace_active().await?;
        let entry = self.inner.media.get(token, &root)?;
        let bytes = std::fs::read(&entry.path)?;
        if bytes.len() > MAX_SERVE_BYTES || bytes.len() > MAX_DECODE_BYTES {
            return Err(EngineError::Workspace(
                "image decode/serve bound exceeded".into(),
            ));
        }
        Ok(bytes)
    }

    pub fn media_revoke(&self, token: &str) -> Result<bool, EngineError> {
        Ok(self.inner.media.revoke(token))
    }

    pub async fn media_revoke_project(&self) -> Result<usize, EngineError> {
        let (root, _) = self.workspace_active().await?;
        Ok(self.inner.media.revoke_project(&root))
    }
}
