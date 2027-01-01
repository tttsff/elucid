use engine::Engine;
use engine_domain::{
    Action, ActionId, ActionKind, ActionStatus, SessionId, SourceResolution, SpanId, Stage, Step,
    StepKind, StepStatus, TraceId,
};
use engine_store::Store;
use serde_json::json;
use tempfile::tempdir;

fn record(store: &Store, number: u8, queries: usize) -> ActionId {
    let trace_id = TraceId::parse(&format!("{number:032x}")).unwrap();
    let action = Action {
        id: ActionId::generate(),
        session_id: SessionId::generate(),
        kind: ActionKind::InboundRequest,
        label: "GET /api/orders".into(),
        trigger: None,
        root_trace_ids: vec![trace_id.clone()],
        started_at_ms: i64::from(number) * 1_000,
        ended_at_ms: Some(i64::from(number) * 1_000 + 20),
        duration_ms: Some(20),
        status: ActionStatus::Completed,
        source_refs: Vec::new(),
        root_provenance: None,
    };
    store.insert_action(&action).unwrap();
    for index in 0..queries {
        store
            .insert_step(&Step {
                id: SpanId::parse(&format!("{:016x}", index + 1)).unwrap(),
                trace_id: trace_id.clone(),
                action_id: Some(action.id.clone()),
                parent_id: None,
                kind: StepKind::DbQuery,
                stage: Stage::Data,
                name: "SELECT".into(),
                service: None,
                status: StepStatus::Ok,
                error: None,
                started_at_ms: action.started_at_ms,
                duration_ms: 1,
                attributes: json!({"db.statement": "SELECT name FROM customers WHERE id = ?"}),
                source: None,
                source_resolution: SourceResolution::Unknown,
                call_site: None,
                frames: Vec::new(),
                links: Vec::new(),
                language: None,
                process_id: None,
                adapter: None,
                raw_evidence: None,
                values: Vec::new(),
            })
            .unwrap();
    }
    action.id
}

#[tokio::test]
async fn stored_stories_can_be_checked_and_compared_without_changing_them() {
    let dir = tempdir().unwrap();
    let engine = Engine::new(dir.path()).unwrap();
    let store = Store::open(dir.path()).unwrap();
    let before = record(&store, 1, 1);
    let after = record(&store, 2, 6);
    let original = engine.story(&after).unwrap();

    assert!(engine.repeated_queries(&before).await.unwrap().is_empty());
    let repeated = engine.repeated_queries(&after).await.unwrap();
    assert_eq!(repeated.len(), 1);
    assert_eq!(repeated[0].count, 6);

    let comparison = engine
        .compare_stories(&before, &after)
        .await
        .unwrap()
        .expect("both Stories are stored");
    assert_eq!(
        (comparison.before.queries, comparison.after.queries),
        (1, 6)
    );
    assert_eq!(engine.story(&after).unwrap(), original);

    let unknown = ActionId::generate();
    assert!(engine.repeated_queries(&unknown).await.unwrap().is_empty());
    assert!(
        engine
            .compare_stories(&before, &unknown)
            .await
            .unwrap()
            .is_none()
    );
}
