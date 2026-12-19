use engine_domain::SessionId;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use thiserror::Error;

static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Error)]
pub(crate) enum RecordError {
    #[error("record i/o failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("record json failed: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionRecord {
    pub session_id: SessionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    pub pid: u32,
    pub pgid: u32,
    pub process_start_time: u64,
    pub program: String,
    pub cwd: String,
}

impl SessionRecord {
    pub(crate) fn write(&self, data_dir: &Path) -> Result<(), RecordError> {
        let sessions_dir = data_dir.join("sessions");
        fs::create_dir_all(&sessions_dir)?;
        let path = record_path_for(data_dir, &self.session_id, self.node_id.as_deref());
        // One temporary file per record path. Concurrent node/terminal starts
        // in the same session must never share a temporary name.
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| std::io::Error::other("session record path has no file name"))?;
        let temporary = sessions_dir.join(format!(
            "{file_name}.{}.{}.tmp",
            std::process::id(),
            TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let bytes = serde_json::to_vec_pretty(self)?;
        fs::write(&temporary, bytes)?;
        if let Err(error) = fs::rename(&temporary, &path) {
            let _ = fs::remove_file(&temporary);
            return Err(error.into());
        }
        Ok(())
    }

    pub(crate) fn read(path: &Path) -> Result<Self, RecordError> {
        let bytes = fs::read(path)?;
        Ok(serde_json::from_slice(&bytes)?)
    }
}

pub(crate) fn record_path_for(
    data_dir: &Path,
    session_id: &SessionId,
    node_id: Option<&str>,
) -> PathBuf {
    let name = match node_id {
        Some(node) => format!("{}-{}.json", session_id.0, sanitize_node(node)),
        None => format!("{}.json", session_id.0),
    };
    data_dir.join("sessions").join(name)
}

fn sanitize_node(node: &str) -> String {
    node.chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .collect()
}
