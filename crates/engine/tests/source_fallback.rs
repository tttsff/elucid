use engine::Engine;
use engine_domain::{
    Action, ActionId, ActionKind, ActionProvenance, ActionSource, ActionStatus, SessionId,
    SourceResolution, SpanId, Stage, Step, StepKind, StepStatus, TraceId,
};
use engine_store::{RunSessionRecord, Store};
use serde_json::json;
use std::fs;
use std::time::Duration;
use tempfile::tempdir;

const SESSION_ID: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAX";
const TRACE_ID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

async fn wait_for_index(engine: &Engine) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        let status = engine.index_status();
        if status.state != engine::IndexRunState::Running {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "project index did not finish before the deadline: {status:?}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn browser_action(id: &str, label: &str, trace_id: TraceId) -> Action {
    Action {
        id: ActionId::parse(id).unwrap(),
        session_id: SessionId::parse(SESSION_ID).unwrap(),
        kind: ActionKind::Ui,
        label: label.to_owned(),
        trigger: None,
        root_trace_ids: vec![trace_id],
        started_at_ms: 1_000,
        ended_at_ms: None,
        duration_ms: None,
        status: ActionStatus::Completed,
        source_refs: Vec::new(),
        root_provenance: Some(ActionProvenance {
            source: ActionSource::Browser,
            adapter: None,
        }),
    }
}

fn browser_step(
    action_id: ActionId,
    trace_id: TraceId,
    span_id: &str,
    kind: StepKind,
    name: &str,
    attributes: serde_json::Value,
) -> Step {
    Step {
        id: SpanId::parse(span_id).unwrap(),
        trace_id,
        action_id: Some(action_id),
        parent_id: None,
        kind,
        stage: Stage::Ui,
        name: name.to_owned(),
        service: None,
        status: StepStatus::Ok,
        error: None,
        started_at_ms: 1_000,
        duration_ms: 0,
        attributes,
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
    }
}

fn run_session(root: &str) -> RunSessionRecord {
    RunSessionRecord {
        session_id: SESSION_ID.to_owned(),
        project_root: root.to_owned(),
        plan_json: "{}".to_owned(),
        state: "stopped".to_owned(),
        started_at_ms: 1_000,
        finished_at_ms: None,
        error: None,
    }
}

#[tokio::test]
async fn story_fallback_maps_a_next_navigation_url_to_its_page_component() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(project.join("src/app/tjanster")).unwrap();
    fs::write(
        project.join("package.json"),
        r#"{"dependencies":{"next":"16.2.2"}}"#,
    )
    .unwrap();
    fs::write(project.join("next.config.js"), "module.exports = {}\n").unwrap();
    fs::write(
        project.join("src/app/page.tsx"),
        "export default function Page() {\n  return null\n}\n",
    )
    .unwrap();
    fs::write(
        project.join("src/app/tjanster/page.tsx"),
        "export default function Tjanster() {\n  return null\n}\n",
    )
    .unwrap();

    let data = dir.path().join("data");
    let engine = Engine::new(&data).unwrap();
    let summary = engine.open_project(&project).await.unwrap();
    wait_for_index(&engine).await;

    let trace_id = TraceId::parse(TRACE_ID).unwrap();
    let action = browser_action(
        "01ARZ3NDEKTSV4RRFFQ69G5FA1",
        "Load \"/tjanster/\"",
        trace_id.clone(),
    );
    let step = browser_step(
        action.id.clone(),
        trace_id,
        "1111111111111111",
        StepKind::Navigation,
        "Load /tjanster/",
        json!({"navigation.type": "load", "url.full": "http://127.0.0.1:3000/tjanster/"}),
    );

    let store = Store::open(&data).unwrap();
    store.save_run_session(&run_session(&summary.root)).unwrap();
    store.insert_action(&action).unwrap();
    store.insert_step(&step).unwrap();

    let story = engine
        .story_with_source_fallback(&action.id)
        .await
        .unwrap()
        .expect("story");
    let source = story
        .steps
        .iter()
        .find(|item| item.step.name == "Load /tjanster/")
        .and_then(|item| item.step.source.as_ref())
        .expect("the navigation step should get a route source");
    assert_eq!(source.path, "src/app/tjanster/page.tsx");
    assert_eq!(source.resolution, SourceResolution::Inferred);
    assert_eq!(source.resolved_by.as_deref(), Some("next-route"));
}

#[tokio::test]
async fn story_fallback_maps_a_literal_click_label_to_its_component() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(project.join("src/components")).unwrap();
    fs::write(
        project.join("src/components/Menu.tsx"),
        "export function Menu() {\n  return <button aria-label=\"Open the frobnicator\">Open</button>\n}\n",
    )
    .unwrap();

    let data = dir.path().join("data");
    let engine = Engine::new(&data).unwrap();
    let summary = engine.open_project(&project).await.unwrap();
    wait_for_index(&engine).await;

    let trace_id = TraceId::parse(TRACE_ID).unwrap();
    let action = browser_action(
        "01ARZ3NDEKTSV4RRFFQ69G5FA2",
        "Click \"Open the frobnicator\"",
        trace_id.clone(),
    );
    let step = browser_step(
        action.id.clone(),
        trace_id,
        "2222222222222222",
        StepKind::UiEvent,
        "Click \"Open the frobnicator\"",
        json!({}),
    );

    let store = Store::open(&data).unwrap();
    store.save_run_session(&run_session(&summary.root)).unwrap();
    store.insert_action(&action).unwrap();
    store.insert_step(&step).unwrap();

    let story = engine
        .story_with_source_fallback(&action.id)
        .await
        .unwrap()
        .expect("story");
    let source = story
        .steps
        .iter()
        .find(|item| item.step.name == "Click \"Open the frobnicator\"")
        .and_then(|item| item.step.source.as_ref())
        .expect("the click step should get a static component source");
    assert_eq!(source.path, "src/components/Menu.tsx");
    assert_eq!(source.resolution, SourceResolution::Inferred);
    assert_eq!(source.resolved_by.as_deref(), Some("static-ui-label"));
}

#[tokio::test]
async fn story_fallback_handles_root_route_groups_dynamic_catch_all_and_optional_catch_all_routes()
{
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    for directory in [
        "src/app",
        "src/app/(marketing)/kontakt",
        "src/app/aktuellt/[slug]",
        "src/app/docs/[...rest]",
        "src/app/nyheter",
        "src/app/nyheter/[[...slug]]",
    ] {
        fs::create_dir_all(project.join(directory)).unwrap();
    }
    fs::write(project.join("next.config.js"), "module.exports = {}\n").unwrap();
    for file in [
        "src/app/page.tsx",
        "src/app/(marketing)/kontakt/page.tsx",
        "src/app/aktuellt/[slug]/page.tsx",
        "src/app/docs/[...rest]/page.tsx",
        "src/app/nyheter/page.tsx",
        "src/app/nyheter/[[...slug]]/page.tsx",
    ] {
        fs::write(
            project.join(file),
            "export default function Page() {\n  return null\n}\n",
        )
        .unwrap();
    }

    let data = dir.path().join("data");
    let engine = Engine::new(&data).unwrap();
    let summary = engine.open_project(&project).await.unwrap();
    wait_for_index(&engine).await;

    let store = Store::open(&data).unwrap();
    store.save_run_session(&run_session(&summary.root)).unwrap();
    let cases = [
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FA3",
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "/",
            "Load /",
            "src/app/page.tsx",
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FA4",
            "cccccccccccccccccccccccccccccccc",
            "/kontakt/",
            "Load /kontakt/",
            "src/app/(marketing)/kontakt/page.tsx",
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FA5",
            "dddddddddddddddddddddddddddddddd",
            "/aktuellt/hello/",
            "Load /aktuellt/hello/",
            "src/app/aktuellt/[slug]/page.tsx",
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FA6",
            "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee",
            "/docs/a/b",
            "Load /docs/a/b",
            "src/app/docs/[...rest]/page.tsx",
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FAC",
            "12121212121212121212121212121212",
            "/nyheter/",
            "Load /nyheter/",
            "src/app/nyheter/page.tsx",
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FAD",
            "34343434343434343434343434343434",
            "/nyheter/a/b",
            "Load /nyheter/a/b",
            "src/app/nyheter/[[...slug]]/page.tsx",
        ),
    ];
    for (action_id, trace_id, path, step_name, expected) in cases {
        let trace_id = TraceId::parse(trace_id).unwrap();
        let action = browser_action(action_id, &format!("Load \"{path}\""), trace_id.clone());
        let step = browser_step(
            action.id.clone(),
            trace_id,
            "3333333333333333",
            StepKind::Navigation,
            step_name,
            json!({"url.full": format!("http://127.0.0.1:3000{path}")}),
        );
        store.insert_action(&action).unwrap();
        store.insert_step(&step).unwrap();
        let story = engine
            .story_with_source_fallback(&action.id)
            .await
            .unwrap()
            .expect("story");
        let source = story
            .steps
            .iter()
            .find(|item| item.step.name == step_name)
            .and_then(|item| item.step.source.as_ref())
            .expect("route source");
        assert_eq!(source.path, expected, "unexpected route for {path}");
    }
}

#[tokio::test]
async fn story_fallback_maps_pages_router_when_the_project_only_has_a_package_json() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(project.join("pages/blog")).unwrap();
    fs::write(
        project.join("package.json"),
        r#"{"dependencies":{"next":"16.2.2"}}"#,
    )
    .unwrap();
    fs::write(
        project.join("pages/index.tsx"),
        "export default function Home() { return null }\n",
    )
    .unwrap();
    fs::write(
        project.join("pages/blog/[slug].tsx"),
        "export default function Post() { return null }\n",
    )
    .unwrap();

    let data = dir.path().join("data");
    let engine = Engine::new(&data).unwrap();
    let summary = engine.open_project(&project).await.unwrap();
    wait_for_index(&engine).await;

    let store = Store::open(&data).unwrap();
    store.save_run_session(&run_session(&summary.root)).unwrap();
    let cases = [
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FA7",
            "ffffffffffffffffffffffffffffffff",
            "/",
            "Load /",
            "pages/index.tsx",
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FA8",
            "abababababababababababababababab",
            "/blog/hello/",
            "Load /blog/hello/",
            "pages/blog/[slug].tsx",
        ),
    ];
    for (action_id, trace_id, path, step_name, expected) in cases {
        let trace_id = TraceId::parse(trace_id).unwrap();
        let action = browser_action(action_id, &format!("Load \"{path}\""), trace_id.clone());
        let step = browser_step(
            action.id.clone(),
            trace_id,
            "4444444444444444",
            StepKind::Navigation,
            step_name,
            json!({"url.full": format!("http://127.0.0.1:3000{path}")}),
        );
        store.insert_action(&action).unwrap();
        store.insert_step(&step).unwrap();
        let story = engine
            .story_with_source_fallback(&action.id)
            .await
            .unwrap()
            .expect("story");
        let source = story
            .steps
            .iter()
            .find(|item| item.step.name == step_name)
            .and_then(|item| item.step.source.as_ref())
            .expect("page source");
        assert_eq!(source.path, expected);
    }
}

#[tokio::test]
async fn story_fallback_does_not_map_generic_or_ambiguous_click_labels() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(project.join("src/components")).unwrap();
    for (name, component) in [("A", "Alpha"), ("B", "Beta")] {
        fs::write(
            project.join(format!("src/components/{name}.tsx")),
            format!(
                "export function {component}() {{\n  return <button aria-label=\"Do the thing\">Go</button>\n}}\n"
            ),
        )
        .unwrap();
    }
    fs::write(
        project.join("src/components/Span.tsx"),
        "export function Span() {\n  return <span>span</span>\n}\n",
    )
    .unwrap();

    let data = dir.path().join("data");
    let engine = Engine::new(&data).unwrap();
    let summary = engine.open_project(&project).await.unwrap();
    wait_for_index(&engine).await;

    let store = Store::open(&data).unwrap();
    store.save_run_session(&run_session(&summary.root)).unwrap();
    let cases = [
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FA9",
            "12121212121212121212121212121212",
            "Click \"Do the thing\"",
            "Click \"Do the thing\"",
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FAA",
            "34343434343434343434343434343434",
            "Click \"span\"",
            "Click \"span\"",
        ),
    ];
    for (action_id, trace_id, step_name, _label) in cases {
        let trace_id = TraceId::parse(trace_id).unwrap();
        let action = browser_action(action_id, step_name, trace_id.clone());
        let step = browser_step(
            action.id.clone(),
            trace_id,
            "5555555555555555",
            StepKind::UiEvent,
            step_name,
            json!({}),
        );
        store.insert_action(&action).unwrap();
        store.insert_step(&step).unwrap();
        let story = engine
            .story_with_source_fallback(&action.id)
            .await
            .unwrap()
            .expect("story");
        let source = story
            .steps
            .iter()
            .find(|item| item.step.name == step_name)
            .and_then(|item| item.step.source.as_ref());
        assert!(
            source.is_none(),
            "unexpected fallback source for {step_name}"
        );
    }
}
