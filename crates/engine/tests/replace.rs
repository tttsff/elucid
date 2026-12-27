use engine::{Engine, ReplacePrepareRequest};
use engine_workspace::replace::ReplaceQuery;
use engine_workspace::write_guard::{DirtyProbeResponse, PathSet};
use tempfile::tempdir;

fn query(text: &str) -> ReplaceQuery {
    ReplaceQuery {
        query: text.to_owned(),
        case_sensitive: false,
        whole_word: false,
    }
}

#[tokio::test]
async fn replace_apply_confirm_and_undo() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    let summary = engine.open_project(project.path()).await.unwrap();
    let generation = summary.workspace_generation;
    std::fs::create_dir(project.path().join("src")).unwrap();
    let path = project.path().join("src/a.ts");
    std::fs::write(&path, "one two one\n").unwrap();
    let plan = engine
        .replace_prepare(ReplacePrepareRequest {
            paths: vec!["src/a.ts".to_owned()],
            query: query("one"),
            replacement: "1".to_owned(),
        })
        .await
        .unwrap();
    assert_eq!(plan.matches.len(), 2);
    let apply = engine.replace_apply(plan.id.clone()).await.unwrap();
    assert_eq!(
        apply.kind,
        engine_workspace::write_guard::ApplyKind::Replace
    );
    engine
        .workspace_dirty_probe_response(DirtyProbeResponse {
            request_id: apply.probe.request_id,
            generation,
            dirty_paths: PathSet::new(),
        })
        .await
        .unwrap();
    let outcome = engine
        .workspace_confirm_replace(apply.apply_id, generation, PathSet::new())
        .await
        .unwrap();
    assert_eq!(outcome.applied, 2);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "1 two 1\n");
    let restored = engine.replace_undo(plan.id).await.unwrap();
    assert_eq!(restored["src/a.ts"], "one two one\n");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "one two one\n");
}

#[tokio::test]
async fn dirty_and_cancel_do_not_write() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    let summary = engine.open_project(project.path()).await.unwrap();
    let generation = summary.workspace_generation;
    std::fs::create_dir(project.path().join("src")).unwrap();
    let path = project.path().join("src/a.ts");
    std::fs::write(&path, "one two\n").unwrap();
    let plan = engine
        .replace_prepare(ReplacePrepareRequest {
            paths: vec!["src/a.ts".to_owned()],
            query: query("one"),
            replacement: "1".to_owned(),
        })
        .await
        .unwrap();
    let apply = engine.replace_apply(plan.id.clone()).await.unwrap();
    engine
        .workspace_dirty_probe_response(DirtyProbeResponse {
            request_id: apply.probe.request_id,
            generation,
            dirty_paths: PathSet::from(["src/a.ts".to_owned()]),
        })
        .await
        .unwrap();
    assert!(
        engine
            .workspace_confirm_replace(
                apply.apply_id.clone(),
                generation,
                PathSet::from(["src/a.ts".to_owned()])
            )
            .await
            .is_err()
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "one two\n");
    engine.replace_cancel(apply.apply_id).await.unwrap();
}
