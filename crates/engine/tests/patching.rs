use engine::{AgentChangeSetDecision, Engine, PatchFileRequest, TextEditInput};
use engine_workspace::write_guard::PathSet;
use tempfile::tempdir;

fn request(path: &str, edits: &[(&str, &str)]) -> PatchFileRequest {
    PatchFileRequest {
        path: path.to_owned(),
        base_hash: None,
        create: false,
        edits: edits
            .iter()
            .map(|(old, new)| TextEditInput {
                old: (*old).to_owned(),
                new: (*new).to_owned(),
            })
            .collect(),
        replacement: None,
    }
}

#[tokio::test]
async fn patch_apply_confirm_and_deny_preserve_file_safety() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    let summary = engine.open_project(project.path()).await.unwrap();
    let generation = summary.workspace_generation;
    std::fs::create_dir(project.path().join("src")).unwrap();
    let path = project.path().join("src/a.ts");
    std::fs::write(&path, "one two three\n").unwrap();

    let view = engine
        .patch_file(request("src/a.ts", &[("two", "TWO"), ("three", "THREE")]))
        .await
        .unwrap();
    assert_eq!(view.hunks.len(), 2);
    let first = view.hunks[0].id.clone();
    let outcome = engine
        .agent_decide_change_set(
            view.proposal_id.clone(),
            AgentChangeSetDecision::Apply {
                hunk_ids: vec![first],
            },
        )
        .await
        .unwrap();
    let apply = outcome.apply.unwrap();
    assert_eq!(apply.kind, engine_workspace::write_guard::ApplyKind::Hunk);
    engine
        .workspace_dirty_probe_response(engine_workspace::write_guard::DirtyProbeResponse {
            request_id: apply.probe.request_id,
            generation,
            dirty_paths: PathSet::new(),
        })
        .await
        .unwrap();
    let result = engine
        .workspace_confirm_apply(apply.apply_id, generation, PathSet::new())
        .await
        .unwrap();
    assert_eq!(result.applied, 1);
    assert_eq!(result.rejected, 1);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "one TWO three\n");

    let view = engine
        .patch_file(request("src/a.ts", &[("TWO", "2")]))
        .await
        .unwrap();
    let denied = engine
        .agent_decide_change_set(view.proposal_id.clone(), AgentChangeSetDecision::Deny)
        .await
        .unwrap();
    assert_eq!(denied.status, "denied");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "one TWO three\n");
}

#[tokio::test]
async fn dirty_and_base_drift_abort_without_writing() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    let summary = engine.open_project(project.path()).await.unwrap();
    let generation = summary.workspace_generation;
    std::fs::create_dir(project.path().join("src")).unwrap();
    let path = project.path().join("src/a.ts");
    std::fs::write(&path, "one two\n").unwrap();
    let view = engine
        .patch_file(request("src/a.ts", &[("two", "TWO")]))
        .await
        .unwrap();
    let outcome = engine
        .agent_decide_change_set(
            view.proposal_id.clone(),
            AgentChangeSetDecision::Apply {
                hunk_ids: vec![view.hunks[0].id.clone()],
            },
        )
        .await
        .unwrap();
    let apply = outcome.apply.unwrap();
    engine
        .workspace_dirty_probe_response(engine_workspace::write_guard::DirtyProbeResponse {
            request_id: apply.probe.request_id,
            generation,
            dirty_paths: PathSet::from(["src/a.ts".to_owned()]),
        })
        .await
        .unwrap();
    assert!(
        engine
            .workspace_confirm_apply(
                apply.apply_id.clone(),
                generation,
                PathSet::from(["src/a.ts".to_owned()])
            )
            .await
            .is_err()
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "one two\n");

    let view = engine
        .patch_file(request("src/a.ts", &[("two", "TWO")]))
        .await
        .unwrap();
    let outcome = engine
        .agent_decide_change_set(
            view.proposal_id.clone(),
            AgentChangeSetDecision::Apply {
                hunk_ids: vec![view.hunks[0].id.clone()],
            },
        )
        .await
        .unwrap();
    let apply = outcome.apply.unwrap();
    std::fs::write(&path, "external edit\n").unwrap();
    engine
        .workspace_dirty_probe_response(engine_workspace::write_guard::DirtyProbeResponse {
            request_id: apply.probe.request_id,
            generation,
            dirty_paths: PathSet::new(),
        })
        .await
        .unwrap();
    assert!(
        engine
            .workspace_confirm_apply(apply.apply_id, generation, PathSet::new())
            .await
            .is_err()
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "external edit\n");
}

#[tokio::test]
async fn create_and_cancel_are_atomic() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    let summary = engine.open_project(project.path()).await.unwrap();
    let generation = summary.workspace_generation;
    std::fs::create_dir(project.path().join("src")).unwrap();
    let mut create = request("src/new.ts", &[]);
    create.create = true;
    create.replacement = Some("created\n".to_owned());
    let view = engine.patch_file(create).await.unwrap();
    let outcome = engine
        .agent_decide_change_set(
            view.proposal_id.clone(),
            AgentChangeSetDecision::Apply {
                hunk_ids: vec![view.hunks[0].id.clone()],
            },
        )
        .await
        .unwrap();
    let apply = outcome.apply.unwrap();
    engine
        .workspace_dirty_probe_response(engine_workspace::write_guard::DirtyProbeResponse {
            request_id: apply.probe.request_id,
            generation,
            dirty_paths: PathSet::new(),
        })
        .await
        .unwrap();
    let result = engine
        .workspace_confirm_apply(apply.apply_id, generation, PathSet::new())
        .await
        .unwrap();
    assert_eq!(result.status, "applied");
    assert!(project.path().join("src/new.ts").exists());

    let view = engine
        .patch_file(request("src/new.ts", &[("created", "changed")]))
        .await
        .unwrap();
    let outcome = engine
        .agent_decide_change_set(
            view.proposal_id.clone(),
            AgentChangeSetDecision::Apply {
                hunk_ids: vec![view.hunks[0].id.clone()],
            },
        )
        .await
        .unwrap();
    let apply = outcome.apply.unwrap();
    let cancelled = engine.workspace_cancel_apply(apply.apply_id).await.unwrap();
    assert_eq!(cancelled.status, "cancelled");
    assert_eq!(
        std::fs::read_to_string(project.path().join("src/new.ts")).unwrap(),
        "created"
    );
}
