use super::*;
use crate::story_test::setup::detect_test_setup;
use engine_domain::{
    Action, ActionId, ActionKind, ActionStatus, Payload, RedactionState, SessionId, SpanId, Stage,
    Step, StepKind, StepStatus, Story, StoryStep, TraceId, ValueRef,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use tempfile::tempdir;

fn ids() -> (ActionId, SessionId, TraceId) {
    (
        ActionId("01TESTACTION000000000000001".to_owned()),
        SessionId("01TESTSESSION00000000000001".to_owned()),
        TraceId("0123456789abcdef0123456789abcdef".to_owned()),
    )
}

fn action(label: &str, started: i64) -> Action {
    let (id, session, trace) = ids();
    Action {
        id,
        session_id: session,
        kind: ActionKind::Ui,
        label: label.to_owned(),
        trigger: Some(label.to_owned()),
        root_trace_ids: vec![trace],
        started_at_ms: started,
        ended_at_ms: Some(started + 10),
        duration_ms: Some(10),
        status: ActionStatus::Completed,
        source_refs: Vec::new(),
        root_provenance: None,
    }
}

fn step(id: &str, parent: Option<&str>, kind: StepKind, name: &str, attributes: Value) -> Step {
    let (_, _, trace) = ids();
    Step {
        id: SpanId(id.to_owned()),
        trace_id: trace,
        action_id: Some(ids().0),
        parent_id: parent.map(|parent| SpanId(parent.to_owned())),
        kind,
        stage: Stage::Ui,
        name: name.to_owned(),
        service: None,
        status: StepStatus::Ok,
        error: None,
        started_at_ms: 1,
        duration_ms: 1,
        attributes,
        source: None,
        source_resolution: engine_domain::SourceResolution::Unknown,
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

fn story(action: Action, steps: Vec<Step>) -> Story {
    Story {
        action,
        steps: steps
            .into_iter()
            .map(|step| StoryStep {
                title: step.name.clone(),
                step,
                depth: 0,
            })
            .collect(),
    }
}

fn element(control: &str, locators: Value) -> Value {
    json!({
        "tag": if control == "text" { "input" } else { "button" },
        "control": control,
        "form": 1,
        "locators": locators,
    })
}

fn setup_for(root: &std::path::Path) -> TestSetup {
    detect_test_setup(root, &[], Some(8788))
}

fn generate(
    selected: &Story,
    earlier: &[Story],
    setup: &TestSetup,
    options: StoryTestOptions,
    payloads: &dyn Fn(&str) -> Option<Payload>,
) -> GeneratedStoryTest {
    generate_story_test(StoryTestInput {
        selected,
        earlier,
        setup,
        options: &options,
        payloads,
    })
    .unwrap()
}

fn no_payload(_: &str) -> Option<Payload> {
    None
}

#[test]
fn browser_test_uses_recorded_locators_and_placeholders() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("package.json"),
        r#"{"devDependencies":{"@playwright/test":"1.66.1"}}"#,
    )
    .unwrap();
    fs::create_dir(dir.path().join("tests")).unwrap();
    let selected = story(
        action("Click \"Save\"", 20),
        vec![
            step(
                "root",
                None,
                StepKind::UiEvent,
                "Click \"Save\"",
                json!({
                    "page.id": "page-1",
                    "page.url": "http://127.0.0.1:9/form",
                    "ui.sequence": 1,
                    "ui.element": element("click", json!([{
                        "by": "role", "role": "button", "text": "Save", "exact": false, "count": 1, "index": 0
                    }])),
                }),
            ),
            step(
                "http",
                Some("root"),
                StepKind::HttpClient,
                "POST /api/customer",
                json!({
                    "http.request.method": "POST",
                    "url.full": "http://127.0.0.1:9/api/customer",
                    "http.response.status_code": 200,
                    "engine.trace.injected": true,
                }),
            ),
        ],
    );
    let earlier = story(
        action("Type into \"Customer name\"", 10),
        vec![
            step(
                "root2",
                None,
                StepKind::UiEvent,
                "Type into \"Customer name\"",
                json!({
                    "page.id": "page-1",
                    "page.url": "http://127.0.0.1:9/form",
                    "ui.sequence": 1,
                    "ui.element": element("text", json!([{
                        "by": "label", "text": "Customer name", "exact": false, "count": 1, "index": 0
                    }])),
                }),
            ),
            step(
                "input",
                Some("root2"),
                StepKind::UiEvent,
                "input \"Customer name\"",
                json!({
                    "engine.event": "input",
                    "ui.target": "Customer name",
                    "ui.sequence": 2,
                    "ui.element": element("text", json!([{
                        "by": "label", "text": "Customer name", "exact": false, "count": 1, "index": 0
                    }])),
                }),
            ),
        ],
    );
    let generated = generate(
        &selected,
        &[earlier],
        &setup_for(dir.path()),
        StoryTestOptions {
            kind: StoryTestKind::Browser,
            runner: None,
            include_earlier: true,
            values: BTreeMap::new(),
            request_step_id: None,
        },
        &no_payload,
    );
    assert!(
        generated
            .content
            .contains("page.getByLabel(\"Customer name\")")
    );
    assert!(generated.content.contains("todo(\"Customer name\")"));
    assert!(
        generated
            .content
            .contains("page.getByRole(\"button\", { name: \"Save\" })")
    );
    assert!(generated.content.contains("waitForResponse"));
    assert!(generated.path.starts_with("tests/"));
    assert!(!generated.content.contains("secret-value"));
    assert_eq!(generated.earlier_count, 1);
}

#[test]
fn confidential_fields_use_environment_variables_not_recorded_values() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("package.json"), "{}").unwrap();
    let selected = story(
        action("Type into \"Password\"", 10),
        vec![step(
            "root",
            None,
            StepKind::UiEvent,
            "Type into \"Password\"",
            json!({
                "page.url": "http://localhost/login",
                "ui.element": {
                    "tag": "input",
                    "type": "password",
                    "control": "text",
                    "confidential": true,
                    "locators": [{ "by": "label", "text": "Password", "count": 1, "index": 0 }],
                },
            }),
        )],
    );
    let generated = generate(
        &selected,
        &[],
        &setup_for(dir.path()),
        StoryTestOptions {
            kind: StoryTestKind::Browser,
            runner: None,
            include_earlier: true,
            values: BTreeMap::from([("password-1".to_owned(), "hunter2".to_owned())]),
            request_step_id: None,
        },
        &no_payload,
    );
    assert!(
        generated
            .content
            .contains("requiredEnv(\"STORY_TEST_PASSWORD\")")
    );
    assert!(!generated.content.contains("hunter2"));
    assert!(
        generated
            .placeholders
            .iter()
            .any(|placeholder| placeholder.confidential)
    );
}

#[test]
fn old_recordings_fall_back_to_labels() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("package.json"), "{}").unwrap();
    let mut selected_action = action("Click \"Open details\"", 10);
    selected_action.trigger = Some("button#details".to_owned());
    let selected = story(
        selected_action,
        vec![step(
            "root",
            None,
            StepKind::UiEvent,
            "Click \"Open details\"",
            json!({}),
        )],
    );
    let generated = generate(
        &selected,
        &[],
        &setup_for(dir.path()),
        StoryTestOptions {
            kind: StoryTestKind::Browser,
            runner: None,
            include_earlier: false,
            values: BTreeMap::new(),
            request_step_id: None,
        },
        &no_payload,
    );
    assert!(generated.content.contains("page.locator(\"#details\")"));
    assert!(generated.content.contains("new URL(\"/\", baseURL)"));
    assert!(generated.content.contains("STORY_TEST_BASE_URL"));
    assert!(
        generated
            .notes
            .iter()
            .any(|note| note.contains("no element descriptors"))
    );
}

#[test]
fn api_test_masks_sensitive_body_fields_and_checks_shape_only() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("package.json"),
        r#"{"devDependencies":{"vitest":"3.0.0"}}"#,
    )
    .unwrap();
    let mut http = step(
        "http",
        None,
        StepKind::HttpClient,
        "POST /api/login",
        json!({
            "http.request.method": "POST",
            "url.full": "http://localhost:8788/api/login",
            "http.response.status_code": 200,
        }),
    );
    http.values = vec![
        ValueRef {
            hash: "req".to_owned(),
            media_type: Some("application/json".to_owned()),
            size: 10,
            truncated: false,
            redaction: RedactionState::Clean,
            label: Some("request body".to_owned()),
            binary: false,
        },
        ValueRef {
            hash: "res".to_owned(),
            media_type: Some("application/json".to_owned()),
            size: 10,
            truncated: false,
            redaction: RedactionState::Clean,
            label: Some("response body".to_owned()),
            binary: false,
        },
    ];
    let mut selected_action = action("POST /api/login", 10);
    selected_action.kind = ActionKind::InboundRequest;
    let selected = story(selected_action, vec![http]);
    let payloads = |hash: &str| match hash {
        "req" => Some(Payload {
            hash: "req".to_owned(),
            media_type: Some("application/json".to_owned()),
            content: br#"{"email":"ada@example.com","password":"hunter2","name":"Ada"}"#.to_vec(),
            truncated: false,
            redaction: RedactionState::Clean,
        }),
        "res" => Some(Payload {
            hash: "res".to_owned(),
            media_type: Some("application/json".to_owned()),
            content: br#"{"ok":true,"token":"abc"}"#.to_vec(),
            truncated: false,
            redaction: RedactionState::Clean,
        }),
        _ => None,
    };
    let generated = generate(
        &selected,
        &[],
        &setup_for(dir.path()),
        StoryTestOptions {
            kind: StoryTestKind::Api,
            runner: Some(StoryTestRunner::Vitest),
            include_earlier: false,
            values: BTreeMap::new(),
            request_step_id: None,
        },
        &payloads,
    );
    assert_eq!(generated.runner, Some(StoryTestRunner::Vitest));
    assert!(generated.content.contains("@vitest-environment node"));
    assert!(
        generated.content.contains("TODO:password") || generated.content.contains("TODO:email")
    );
    assert!(!generated.content.contains("hunter2"));
    assert!(!generated.content.contains("ada@example.com"));
    assert!(!generated.content.contains("\"abc\""));
    assert!(generated.content.contains("typeof payload"));
}

#[test]
fn detects_playwright_setup_and_existing_suffix() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("package.json"),
        r#"{"devDependencies":{"@playwright/test":"1.66.1","vitest":"3.0.0"}}"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("playwright.config.ts"),
        "export default { testDir: './e2e', use: { baseURL: 'http://localhost:4173' }, testIdAttribute: 'data-qa' }\n",
    )
    .unwrap();
    fs::create_dir(dir.path().join("e2e")).unwrap();
    fs::write(dir.path().join("e2e/home.spec.ts"), "").unwrap();
    fs::write(dir.path().join("tsconfig.json"), "{}").unwrap();
    let setup = detect_test_setup(dir.path(), &[], Some(3000));
    assert_eq!(setup.default_runner, StoryTestRunner::Playwright);
    assert_eq!(setup.test_dir, "e2e");
    assert_eq!(setup.suffix, ".spec");
    assert_eq!(setup.language, "ts");
    assert_eq!(setup.base_url.as_deref(), Some("http://localhost:4173"));
    assert_eq!(setup.test_id_attribute, "data-qa");
}

#[test]
fn next_free_path_does_not_reuse_an_existing_file() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("story.spec.js"), "old").unwrap();
    assert_eq!(
        next_free_relative_path(dir.path(), "story.spec.js"),
        "story-2.spec.js"
    );
}
