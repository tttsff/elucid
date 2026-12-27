use engine_workspace::snapshot::{
    SnapshotError, SnapshotId, SnapshotStore, WorkspaceSnapshotSummary, WorkspaceSnapshotV1,
};
use engine_workspace::write_guard::{
    ApplyCommitRequest, ApplyKind, DirtyProbe, DirtyProbeResponse, PathSet, ProjectGeneration,
    WorkspaceWriteGuard, WriteGuardCheck, WriteRefusal, WriteReservation,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast;

#[derive(Debug, thiserror::Error)]
pub enum WorkspaceError {
    #[error("snapshot error: {0}")]
    Snapshot(#[from] SnapshotError),
    #[error("write guard refused: {0:?}")]
    Guard(WriteRefusal),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid workspace JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("workspace generation does not match the active project")]
    Generation,
    #[error("snapshot belongs to a different project")]
    Project,
    #[error("workspace preference error: {0}")]
    Preference(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspacePreferences {
    pub remember_workspace: bool,
    pub remember_terminal_history: bool,
    pub keep_raw_file_checkpoints: bool,
}

impl Default for WorkspacePreferences {
    fn default() -> Self {
        Self {
            remember_workspace: true,
            remember_terminal_history: false,
            keep_raw_file_checkpoints: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspacePurgeReport {
    pub snapshots: usize,
    pub history: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoints: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WorkspaceEvent {
    DirtyProbeRequested(DirtyProbe),
    ApplyCommitRequested(ApplyCommitRequest),
    StreamOverflow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceEventEnvelope {
    pub event: WorkspaceEvent,
}

pub struct WorkspaceService {
    snapshots: SnapshotStore,
    guard: std::sync::Mutex<WorkspaceWriteGuard>,
    preferences_path: PathBuf,
    preferences: std::sync::Mutex<WorkspacePreferences>,
    events: broadcast::Sender<WorkspaceEventEnvelope>,
}

impl WorkspaceService {
    pub fn new(data_dir: &Path) -> Result<Self, WorkspaceError> {
        let (events, _) = broadcast::channel(256);
        Ok(Self {
            snapshots: SnapshotStore::new(data_dir),
            guard: std::sync::Mutex::new(WorkspaceWriteGuard::new(0)),
            preferences_path: data_dir.join("workspace-preferences.json"),
            preferences: std::sync::Mutex::new(Self::load_preferences(data_dir)?),
            events,
        })
    }

    pub fn switch_project(&self, generation: ProjectGeneration) {
        self.guard
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .switch_project(generation);
    }

    pub fn list_snapshots(
        &self,
        project_root: Option<&Path>,
    ) -> Result<Vec<WorkspaceSnapshotSummary>, WorkspaceError> {
        let expected = project_root.map(canonical_or_original);
        Ok(self
            .snapshots
            .list_metadata()?
            .into_iter()
            .filter(|summary| {
                expected
                    .as_ref()
                    .is_none_or(|root| canonical_or_original(&summary.project_root) == *root)
            })
            .collect())
    }

    pub fn load_snapshot(
        &self,
        project_root: &Path,
        generation: ProjectGeneration,
        id: &SnapshotId,
    ) -> Result<WorkspaceSnapshotV1, WorkspaceError> {
        self.require_generation(generation)?;
        let snapshot = self.snapshots.load(id)?;
        self.require_project(project_root, &snapshot.project_root)?;
        Ok(snapshot)
    }

    pub fn save_snapshot(
        &self,
        project_root: &Path,
        generation: ProjectGeneration,
        mut snapshot: WorkspaceSnapshotV1,
    ) -> Result<SnapshotId, WorkspaceError> {
        self.require_generation(generation)?;
        self.require_project(project_root, &snapshot.project_root)?;
        snapshot.saved_at_ms = now_ms();
        Ok(self.snapshots.save(&snapshot)?)
    }

    pub fn forget_snapshot(
        &self,
        project_root: &Path,
        generation: ProjectGeneration,
        id: &SnapshotId,
    ) -> Result<bool, WorkspaceError> {
        self.require_generation(generation)?;
        let snapshot = self.snapshots.load(id)?;
        self.require_project(project_root, &snapshot.project_root)?;
        Ok(self.snapshots.forget(id)?)
    }

    pub fn forget_snapshot_global(&self, id: &SnapshotId) -> Result<bool, WorkspaceError> {
        Ok(self.snapshots.forget(id)?)
    }

    pub fn purge_snapshots(
        &self,
        project_root: &Path,
        generation: ProjectGeneration,
    ) -> Result<usize, WorkspaceError> {
        self.require_generation(generation)?;
        let expected = canonical_or_original(project_root);
        let mut removed = 0;
        for summary in self.snapshots.list_metadata()? {
            if canonical_or_original(&summary.project_root) == expected
                && self.snapshots.forget(&summary.id)?
            {
                removed += 1;
            }
        }
        Ok(removed)
    }

    pub fn report_dirty(
        &self,
        generation: ProjectGeneration,
        dirty_paths: PathSet,
    ) -> Result<(), WorkspaceError> {
        self.require_generation(generation)?;
        self.guard
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .sync_dirty(engine_workspace::write_guard::DirtyReport {
                generation,
                dirty_paths,
            })
            .map_err(WorkspaceError::Guard)
    }

    pub fn begin_dirty_probe(
        &self,
        generation: ProjectGeneration,
        paths: PathSet,
    ) -> Result<DirtyProbe, WorkspaceError> {
        self.require_generation(generation)?;
        let probe = self
            .guard
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .begin_probe(paths);
        let _ = self.events.send(WorkspaceEventEnvelope {
            event: WorkspaceEvent::DirtyProbeRequested(probe.clone()),
        });
        Ok(probe)
    }

    pub fn answer_dirty_probe(&self, response: DirtyProbeResponse) -> Result<(), WorkspaceError> {
        self.guard
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .answer_probe(response)
            .map_err(WorkspaceError::Guard)
    }

    pub fn expire_dirty_probe(&self, request_id: &str) -> Result<(), WorkspaceError> {
        self.guard
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .expire_probe(request_id)
            .map_err(WorkspaceError::Guard)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<WorkspaceEventEnvelope> {
        self.events.subscribe()
    }

    pub fn preferences(&self) -> WorkspacePreferences {
        self.preferences
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    pub fn set_preferences(
        &self,
        updated: WorkspacePreferences,
    ) -> Result<WorkspacePurgeReport, WorkspaceError> {
        let mut report = WorkspacePurgeReport {
            snapshots: 0,
            history: 0,
            checkpoints: None,
        };
        if !updated.remember_terminal_history {
            report.history = self.clear_history()?;
        }
        if !updated.remember_workspace {
            report.snapshots = self.snapshots.purge_all()?;
        }
        let bytes = serde_json::to_vec(&updated)?;
        atomic_write_preferences(&self.preferences_path, &bytes)?;
        *self
            .preferences
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = updated;
        Ok(report)
    }

    pub fn request_apply_commit(
        &self,
        apply_id: String,
        kind: ApplyKind,
        paths: PathSet,
    ) -> Result<DirtyProbe, WorkspaceError> {
        let probe = self
            .guard
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .begin_probe(paths.clone());
        let _ = self.events.send(WorkspaceEventEnvelope {
            event: WorkspaceEvent::ApplyCommitRequested(ApplyCommitRequest {
                apply_id,
                kind,
                paths,
                probe: probe.clone(),
            }),
        });
        Ok(probe)
    }

    pub fn acquire_hold(
        &self,
        generation: ProjectGeneration,
        paths: &PathSet,
    ) -> Result<(), WorkspaceError> {
        self.guard
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .acquire_hold(generation, paths)
            .map_err(WorkspaceError::Guard)
    }

    pub fn reserve_write(&self, reservation: WriteReservation) -> Result<(), WorkspaceError> {
        self.guard
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .reserve(reservation)
            .map_err(WorkspaceError::Guard)
    }

    pub fn revalidate_write(
        &self,
        reservation_id: &str,
        current_hashes: &BTreeMap<String, String>,
    ) -> WriteGuardCheck {
        self.guard
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .revalidate(reservation_id, current_hashes)
    }

    pub fn release_write(&self, reservation_id: &str) -> bool {
        self.guard
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .release(reservation_id)
    }

    pub fn release_hold(&self, path: &str) -> bool {
        self.guard
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .release_hold(path)
    }

    pub fn begin_apply(
        &self,
        id: String,
        kind: ApplyKind,
        paths: PathSet,
    ) -> Result<(), WorkspaceError> {
        self.guard
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .begin_apply(id, kind, paths)
            .map_err(WorkspaceError::Guard)
    }

    pub fn confirm_apply(
        &self,
        id: &str,
        generation: ProjectGeneration,
    ) -> Result<(), WorkspaceError> {
        self.guard
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .confirm_apply(id, generation)
            .map_err(WorkspaceError::Guard)
    }

    pub fn begin_apply_write(&self, id: &str) -> Result<(), WorkspaceError> {
        self.guard
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .begin_apply_write(id)
            .map_err(WorkspaceError::Guard)
    }

    pub fn abort_apply(&self, id: &str, reason: WriteRefusal) -> Result<(), WorkspaceError> {
        self.guard
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .abort_apply(id, reason)
            .map_err(WorkspaceError::Guard)
    }

    fn require_generation(&self, generation: ProjectGeneration) -> Result<(), WorkspaceError> {
        if self
            .guard
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .generation()
            != generation
        {
            return Err(WorkspaceError::Generation);
        }
        Ok(())
    }

    fn require_project(&self, expected: &Path, actual: &Path) -> Result<(), WorkspaceError> {
        if canonical_or_original(expected) != canonical_or_original(actual) {
            return Err(WorkspaceError::Project);
        }
        Ok(())
    }

    fn clear_history(&self) -> Result<usize, WorkspaceError> {
        let mut removed = 0;
        for summary in self.snapshots.list_metadata()? {
            let mut snapshot = self.snapshots.load(&summary.id)?;
            let mut changed = false;
            for terminal in &mut snapshot.terminal_tabs {
                if terminal.history.take().is_some() {
                    removed += 1;
                    changed = true;
                }
            }
            if changed {
                self.snapshots.replace(&summary.id, &snapshot)?;
            }
        }
        Ok(removed)
    }

    fn load_preferences(data_dir: &Path) -> Result<WorkspacePreferences, WorkspaceError> {
        let path = data_dir.join("workspace-preferences.json");
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(WorkspacePreferences::default());
            }
            Err(error) => return Err(WorkspaceError::Io(error)),
        };
        Ok(serde_json::from_slice(&bytes)?)
    }
}

fn canonical_or_original(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn atomic_write_preferences(path: &Path, bytes: &[u8]) -> Result<(), WorkspaceError> {
    engine_workspace::snapshot::atomic_write(path, bytes)?;
    Ok(())
}

#[allow(dead_code)]
fn _assert_path_set(_: BTreeSet<String>) {}
