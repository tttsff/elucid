use crate::engine::Engine;
use crate::error::EngineError;
use crate::workspace::WorkspaceError;
use engine_workspace::replace::{
    ReplaceError, ReplaceOutcome, ReplacePlan, ReplaceQuery, apply_replace, prepare_replace,
    undo_replace,
};
use engine_workspace::write_guard::{
    ApplyCommitRequest, ApplyKind, DirtyProbe, PathSet, ProjectGeneration,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReplacePrepareRequest {
    pub paths: Vec<String>,
    pub query: ReplaceQuery,
    pub replacement: String,
}

#[derive(Debug, Clone)]
pub struct EngineReplacePlan {
    pub plan: ReplacePlan,
    pub generation: ProjectGeneration,
    pub root: PathBuf,
}

#[derive(Debug, Clone)]
pub struct PendingReplace {
    pub plan: EngineReplacePlan,
    pub apply_id: String,
    pub probe: DirtyProbe,
}

impl Engine {
    pub async fn replace_prepare(
        &self,
        request: ReplacePrepareRequest,
    ) -> Result<ReplacePlan, EngineError> {
        let (root, generation) = self.workspace_active().await?;
        let mut documents = BTreeMap::new();
        for path in &request.paths {
            let source = self.read_file(path).await?;
            documents.insert(path.clone(), source.content);
        }
        let id = self.next_replace_id(&request, generation);
        let plan = prepare_replace(id, request.query, request.replacement, &documents)?;
        self.inner
            .replace_plans
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(
                plan.id.clone(),
                EngineReplacePlan {
                    plan: plan.clone(),
                    generation,
                    root: root.clone(),
                },
            );
        Ok(plan)
    }

    pub async fn replace_apply(&self, plan_id: String) -> Result<ApplyCommitRequest, EngineError> {
        let (root, generation) = self.workspace_active().await?;
        let plan = self
            .inner
            .replace_plans
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(&plan_id)
            .cloned()
            .ok_or_else(|| EngineError::Workspace("replace plan not found".into()))?;
        if plan.generation != generation || plan.root != root {
            return Err(EngineError::Workspace("stale replace plan".into()));
        }
        let paths = plan
            .plan
            .matches
            .iter()
            .map(|item| item.path.clone())
            .collect::<PathSet>();
        self.inner
            .workspace
            .acquire_hold(generation, &paths)
            .map_err(workspace_error)?;
        let apply_id = format!("replace-{plan_id}");
        let probe = self
            .inner
            .workspace
            .request_apply_commit(apply_id.clone(), ApplyKind::Replace, paths.clone())
            .map_err(workspace_error)?;
        self.inner
            .workspace
            .begin_apply(apply_id.clone(), ApplyKind::Replace, paths.clone())
            .map_err(workspace_error)?;
        self.inner
            .pending_replaces
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(
                apply_id.clone(),
                PendingReplace {
                    plan: plan.clone(),
                    apply_id: apply_id.clone(),
                    probe: probe.clone(),
                },
            );
        Ok(ApplyCommitRequest {
            apply_id,
            kind: ApplyKind::Replace,
            paths,
            probe,
        })
    }

    pub async fn workspace_confirm_replace(
        &self,
        apply_id: String,
        generation: ProjectGeneration,
        dirty_paths: PathSet,
    ) -> Result<ReplaceOutcome, EngineError> {
        let (root, active_generation) = self.workspace_active().await?;
        if generation != active_generation || !dirty_paths.is_empty() {
            return Err(EngineError::Workspace("replace target is dirty".into()));
        }
        let pending = self
            .inner
            .pending_replaces
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(&apply_id)
            .cloned()
            .ok_or_else(|| EngineError::Workspace("replace apply not found".into()))?;
        if pending.apply_id != apply_id || pending.probe.generation != generation {
            return Err(EngineError::Workspace("stale replace probe".into()));
        }
        if pending.plan.generation != generation || pending.plan.root != root {
            return Err(EngineError::Workspace("stale replace apply".into()));
        }
        let mut documents = BTreeMap::new();
        for path in pending.plan.plan.base_documents.keys() {
            documents.insert(path.clone(), self.read_file(path).await?.content);
        }
        let outcome = apply_replace(&pending.plan.plan, &documents)?;
        for (path, content) in &outcome.documents {
            if documents.get(path) == Some(content) {
                continue;
            }
            self.write_file(crate::engine::FileWriteRequest {
                path: path.clone(),
                content: content.clone(),
                expected_hash: pending.plan.plan.base_hashes.get(path).cloned(),
                create: false,
            })
            .await?;
        }
        self.inner.workspace.release_write(&apply_id);
        for path in pending.plan.plan.base_documents.keys() {
            self.inner.workspace.release_hold(path);
        }
        self.inner
            .pending_replaces
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(&apply_id);
        Ok(outcome)
    }

    pub async fn replace_cancel(&self, apply_id: String) -> Result<(), EngineError> {
        self.inner
            .workspace
            .abort_apply(
                &apply_id,
                engine_workspace::write_guard::WriteRefusal::Cancelled,
            )
            .map_err(workspace_error)?;
        self.inner
            .pending_replaces
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(&apply_id);
        Ok(())
    }

    pub async fn replace_undo(
        &self,
        plan_id: String,
    ) -> Result<BTreeMap<String, String>, EngineError> {
        let (root, generation) = self.workspace_active().await?;
        let plan = self
            .inner
            .replace_plans
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(&plan_id)
            .cloned()
            .ok_or_else(|| EngineError::Workspace("replace plan not found".into()))?;
        if plan.generation != generation || plan.root != root {
            return Err(EngineError::Workspace("stale replace plan".into()));
        }
        let mut current = BTreeMap::new();
        for path in plan.plan.base_documents.keys() {
            current.insert(path.clone(), self.read_file(path).await?.content);
        }
        let restored = undo_replace(&plan.plan, &current)?;
        for (path, content) in &restored {
            self.write_file(crate::engine::FileWriteRequest {
                path: path.clone(),
                content: content.clone(),
                expected_hash: plan.plan.after_hashes.get(path).cloned(),
                create: false,
            })
            .await?;
        }
        self.inner
            .replace_plans
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(&plan_id);
        Ok(restored)
    }

    fn next_replace_id(
        &self,
        request: &ReplacePrepareRequest,
        generation: ProjectGeneration,
    ) -> String {
        let sequence = self.inner.replace_sequence.fetch_add(1, Ordering::Relaxed) + 1;
        let mut hash = Sha256::new();
        hash.update(request.paths.join("\n").as_bytes());
        hash.update(request.query.query.as_bytes());
        hash.update(request.replacement.as_bytes());
        hash.update(generation.to_le_bytes());
        hash.update(sequence.to_le_bytes());
        format!(
            "replace-{}",
            hash.finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        )
    }
}

fn workspace_error(error: WorkspaceError) -> EngineError {
    EngineError::Workspace(error.to_string())
}

impl From<ReplaceError> for EngineError {
    fn from(error: ReplaceError) -> Self {
        EngineError::Workspace(error.to_string())
    }
}
