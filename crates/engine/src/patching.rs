use crate::engine::{
    Engine, ensure_editable_location, has_multiple_hard_links, normalize_edit_relative_path,
    policy_data_dir,
};
use crate::error::EngineError;
use crate::workspace::WorkspaceError;
use engine_workspace::patch::{PatchError, ProposedChangeSet};
use engine_workspace::text::{TextFormat, detect_text_format, normalize_for_match};
use engine_workspace::write_guard::{
    ApplyCommitRequest, ApplyKind, DirtyProbe, PathSet, ProjectGeneration, WriteRefusal,
    WriteReservation,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextEditInput {
    pub old: String,
    pub new: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PatchFileRequest {
    pub path: String,
    pub base_hash: Option<String>,
    pub create: bool,
    pub edits: Vec<TextEditInput>,
    pub replacement: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeHunkView {
    pub id: String,
    pub old: String,
    pub new: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentChangeSetView {
    pub proposal_id: String,
    pub path: String,
    pub base_hash: String,
    pub create: bool,
    pub format: TextFormat,
    pub hunks: Vec<ChangeHunkView>,
    pub secret_warning: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentChangeSetDecision {
    Deny,
    Apply { hunk_ids: Vec<String> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentChangeSetResult {
    pub status: String,
    pub applied: usize,
    pub rejected: usize,
    pub file_hash: Option<String>,
    pub format: Option<TextFormat>,
    pub secret_warning: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentChangeSetDecisionOutcome {
    pub status: String,
    pub apply: Option<ApplyCommitRequest>,
    pub result: Option<AgentChangeSetResult>,
}

#[derive(Debug, Clone)]
pub struct PatchProposal {
    pub change_set: ProposedChangeSet,
    pub document: String,
    pub generation: ProjectGeneration,
    pub secret_warning: bool,
}

#[derive(Debug, Clone)]
pub struct PendingApply {
    pub proposal: PatchProposal,
    pub apply_id: String,
    pub probe: DirtyProbe,
    pub selected: BTreeSet<String>,
}

impl Engine {
    pub async fn patch_file(
        &self,
        request: PatchFileRequest,
    ) -> Result<AgentChangeSetView, EngineError> {
        let (root, generation) = self.workspace_active().await?;
        let (document, base_hash, format) = if request.create {
            let candidate = root.join(normalize_edit_relative_path(&request.path)?);
            if candidate.exists() {
                return Err(EngineError::FileAlreadyExists(request.path));
            }
            (String::new(), String::new(), detect_text_format(b"")?)
        } else {
            self.read_patch_document(&root, &request.path).await?
        };
        if let Some(expected) = &request.base_hash
            && expected != &base_hash
        {
            return Err(EngineError::FileChanged(request.path));
        }
        let edits = request
            .edits
            .into_iter()
            .map(|edit| {
                Ok((
                    normalize_for_match(edit.old.as_bytes())?,
                    normalize_for_match(edit.new.as_bytes())?,
                ))
            })
            .collect::<Result<Vec<_>, PatchError>>()?;
        let change_set = if let Some(ref replacement) = request.replacement {
            ProposedChangeSet::whole_replacement(
                request.path.clone(),
                base_hash.clone(),
                request.create,
                format.clone(),
                &document,
                &replacement,
            )?
        } else {
            ProposedChangeSet::new(
                request.path.clone(),
                base_hash.clone(),
                request.create,
                format.clone(),
                &document,
                edits,
            )?
        };
        let secret_warning = request.replacement.as_ref().is_some_and(|replacement| {
            engine_secrets::scan_text(Some(&request.path), replacement)
                .map(|findings| !findings.is_empty())
                .unwrap_or(false)
        }) || change_set.edits.iter().any(|edit| {
            engine_secrets::scan_text(Some(&request.path), &edit.new)
                .map(|findings| !findings.is_empty())
                .unwrap_or(false)
        });
        let proposal = PatchProposal {
            change_set,
            document,
            generation,
            secret_warning,
        };
        let id = self.next_patch_id(&request.path, &base_hash, generation);
        self.inner
            .patch_proposals
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(id.clone(), proposal.clone());
        Ok(AgentChangeSetView {
            proposal_id: id,
            path: request.path,
            base_hash,
            create: request.create,
            format,
            hunks: proposal
                .change_set
                .edits
                .iter()
                .map(|edit| ChangeHunkView {
                    id: edit.id.clone(),
                    old: edit.old.clone(),
                    new: edit.new.clone(),
                })
                .collect(),
            secret_warning,
        })
    }

    pub async fn agent_decide_change_set(
        &self,
        call_id: String,
        decision: AgentChangeSetDecision,
    ) -> Result<AgentChangeSetDecisionOutcome, EngineError> {
        let (_, generation) = self.workspace_active().await?;
        let proposal = self
            .inner
            .patch_proposals
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(&call_id)
            .cloned()
            .ok_or_else(|| EngineError::Agent("change set not found".into()))?;
        match decision {
            AgentChangeSetDecision::Deny => {
                self.inner
                    .patch_proposals
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .remove(&call_id);
                Ok(AgentChangeSetDecisionOutcome {
                    status: "denied".to_owned(),
                    apply: None,
                    result: Some(AgentChangeSetResult {
                        status: "denied".to_owned(),
                        applied: 0,
                        rejected: proposal.change_set.edits.len(),
                        file_hash: None,
                        format: Some(proposal.change_set.format.clone()),
                        secret_warning: proposal.secret_warning,
                    }),
                })
            }
            AgentChangeSetDecision::Apply { hunk_ids } => {
                let paths = PathSet::from([proposal.change_set.path.clone()]);
                self.inner
                    .workspace
                    .acquire_hold(generation, &paths)
                    .map_err(workspace_error)?;
                let apply_id = format!("apply-{call_id}");
                let kind = if proposal.change_set.edits.len() == 1 {
                    ApplyKind::Replace
                } else {
                    ApplyKind::Hunk
                };
                let probe = self
                    .inner
                    .workspace
                    .request_apply_commit(apply_id.clone(), kind, paths.clone())
                    .map_err(workspace_error)?;
                self.inner
                    .workspace
                    .begin_apply(apply_id.clone(), kind, paths.clone())
                    .map_err(workspace_error)?;
                self.inner
                    .pending_applies
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .insert(
                        apply_id.clone(),
                        PendingApply {
                            proposal,
                            apply_id: apply_id.clone(),
                            probe: probe.clone(),
                            selected: hunk_ids.into_iter().collect(),
                        },
                    );
                Ok(AgentChangeSetDecisionOutcome {
                    status: "awaiting_confirmation".to_owned(),
                    apply: Some(ApplyCommitRequest {
                        apply_id,
                        kind,
                        paths,
                        probe,
                    }),
                    result: None,
                })
            }
        }
    }

    pub async fn workspace_confirm_apply(
        &self,
        apply_id: String,
        generation: ProjectGeneration,
        dirty_paths: PathSet,
    ) -> Result<AgentChangeSetResult, EngineError> {
        let (root, active_generation) = self.workspace_active().await?;
        if generation != active_generation {
            return Err(EngineError::Workspace("stale apply generation".into()));
        }
        let pending = self
            .inner
            .pending_applies
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(&apply_id)
            .cloned()
            .ok_or_else(|| EngineError::Agent("apply not found".into()))?;
        let result = self
            .apply_pending(&root, generation, &apply_id, &pending, &dirty_paths)
            .await;
        self.cleanup_apply(&apply_id);
        result
    }

    pub async fn workspace_cancel_apply(
        &self,
        apply_id: String,
    ) -> Result<AgentChangeSetResult, EngineError> {
        let pending = self
            .inner
            .pending_applies
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(&apply_id)
            .cloned()
            .ok_or_else(|| EngineError::Agent("apply not found".into()))?;
        self.inner
            .workspace
            .abort_apply(&apply_id, WriteRefusal::Cancelled)
            .map_err(workspace_error)?;
        self.cleanup_apply(&apply_id);
        Ok(AgentChangeSetResult {
            status: "cancelled".to_owned(),
            applied: 0,
            rejected: pending.proposal.change_set.edits.len(),
            file_hash: None,
            format: Some(pending.proposal.change_set.format),
            secret_warning: pending.proposal.secret_warning,
        })
    }

    async fn apply_pending(
        &self,
        root: &Path,
        generation: ProjectGeneration,
        apply_id: &str,
        pending: &PendingApply,
        dirty_paths: &PathSet,
    ) -> Result<AgentChangeSetResult, EngineError> {
        let proposal = &pending.proposal;
        if pending.apply_id != apply_id {
            return Err(EngineError::Agent("apply identity mismatch".into()));
        }
        if proposal.generation != generation || pending.probe.generation != generation {
            return Err(EngineError::Workspace("stale apply probe".into()));
        }
        let paths = PathSet::from([proposal.change_set.path.clone()]);
        if dirty_paths.intersection(&paths).next().is_some() {
            return Err(EngineError::Workspace("dirty apply target".into()));
        }
        let mut current_hashes = BTreeMap::new();
        for path in &paths {
            let hash = if proposal.change_set.create && !root.join(path).exists() {
                String::new()
            } else {
                self.read_file(path).await?.file_hash
            };
            current_hashes.insert(path.clone(), hash);
        }
        let reservation = WriteReservation {
            id: apply_id.to_owned(),
            generation,
            paths: paths.clone(),
            base_hashes: BTreeMap::from([(
                proposal.change_set.path.clone(),
                proposal.change_set.base_hash.clone(),
            )]),
            base_read_only: PathSet::new(),
        };
        self.inner
            .workspace
            .reserve_write(reservation)
            .map_err(workspace_error)?;
        match self
            .inner
            .workspace
            .revalidate_write(apply_id, &current_hashes)
        {
            engine_workspace::write_guard::WriteGuardCheck::Allowed => {}
            engine_workspace::write_guard::WriteGuardCheck::Refused(reason) => {
                self.inner.workspace.release_write(apply_id);
                return Err(EngineError::Workspace(format!("apply refused: {reason:?}")));
            }
        }
        self.inner
            .workspace
            .confirm_apply(apply_id, generation)
            .map_err(workspace_error)?;
        self.inner
            .workspace
            .begin_apply_write(apply_id)
            .map_err(workspace_error)?;
        let patched = proposal
            .change_set
            .apply_selected(&proposal.document, &pending.selected)?;
        let Some(patched) = patched else {
            self.inner.workspace.release_write(apply_id);
            return Ok(AgentChangeSetResult {
                status: "rejected".to_owned(),
                applied: 0,
                rejected: proposal.change_set.edits.len(),
                file_hash: None,
                format: Some(proposal.change_set.format.clone()),
                secret_warning: proposal.secret_warning,
            });
        };
        let content = String::from_utf8(patched.bytes)
            .map_err(|error| EngineError::Workspace(error.to_string()))?;
        let saved = self
            .write_file(crate::engine::FileWriteRequest {
                path: proposal.change_set.path.clone(),
                content,
                expected_hash: Some(proposal.change_set.base_hash.clone()),
                create: proposal.change_set.create,
            })
            .await?;
        self.inner.workspace.release_write(apply_id);
        for path in paths {
            self.inner.workspace.release_hold(&path);
        }
        Ok(AgentChangeSetResult {
            status: "applied".to_owned(),
            applied: patched.applied,
            rejected: patched.rejected,
            file_hash: Some(saved.file_hash),
            format: Some(proposal.change_set.format.clone()),
            secret_warning: proposal.secret_warning,
        })
    }

    fn cleanup_apply(&self, apply_id: &str) {
        if let Some(pending) = self
            .inner
            .pending_applies
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(apply_id)
        {
            self.inner.workspace.release_write(apply_id);
            self.inner
                .workspace
                .release_hold(&pending.proposal.change_set.path);
            let _ = self
                .inner
                .workspace
                .abort_apply(apply_id, WriteRefusal::Cancelled);
            let call_id = apply_id.strip_prefix("apply-").unwrap_or(apply_id);
            self.inner
                .patch_proposals
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .remove(call_id);
        }
    }

    fn next_patch_id(&self, path: &str, base_hash: &str, generation: ProjectGeneration) -> String {
        let sequence = self.inner.patch_sequence.fetch_add(1, Ordering::Relaxed) + 1;
        let mut hash = Sha256::new();
        hash.update(path.as_bytes());
        hash.update(base_hash.as_bytes());
        hash.update(generation.to_le_bytes());
        hash.update(sequence.to_le_bytes());
        format!(
            "patch-{}",
            hash.finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        )
    }

    async fn read_patch_document(
        &self,
        root: &Path,
        path: &str,
    ) -> Result<(String, String, TextFormat), EngineError> {
        let data_dir = policy_data_dir(&self.inner);
        let relative = normalize_edit_relative_path(path)?;
        let candidate = root.join(relative);
        if std::fs::symlink_metadata(&candidate)
            .is_ok_and(|metadata| metadata.file_type().is_symlink())
        {
            return Err(EngineError::FilePathSymlink(path.to_owned()));
        }
        let canonical = candidate.canonicalize()?;
        ensure_editable_location(&canonical, root, &data_dir, path)?;
        let metadata = std::fs::metadata(&canonical)?;
        if !metadata.is_file() {
            return Err(EngineError::FileNotRegular(path.to_owned()));
        }
        if has_multiple_hard_links(&metadata) {
            return Err(EngineError::FileHardLinked(path.to_owned()));
        }
        let bytes = std::fs::read(&canonical)?;
        let format = detect_text_format(&bytes)?;
        let hash = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let document = normalize_for_match(&bytes)?;
        Ok((document, hash, format))
    }
}

fn workspace_error(error: WorkspaceError) -> EngineError {
    EngineError::Workspace(error.to_string())
}

impl From<PatchError> for EngineError {
    fn from(error: PatchError) -> Self {
        EngineError::Workspace(error.to_string())
    }
}

impl From<engine_workspace::text::TextError> for EngineError {
    fn from(error: engine_workspace::text::TextError) -> Self {
        EngineError::Workspace(error.to_string())
    }
}

#[allow(dead_code)]
fn _assert_path(_: PathBuf) {}
