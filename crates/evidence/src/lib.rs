mod assembler;
mod browser_event;
mod normalize;
mod project_handle;
mod redact;
mod sourcemaps;
mod story;
mod story_check;
mod story_test;

use engine_code::ProjectFiles;
use engine_domain::{IdError, SourceRef};
use thiserror::Error;

pub use assembler::ActionAssembler;
pub use browser_event::{
    BrowserEvent, BrowserValue, RawFrame, ResolvedBrowserEvent, ResolvedStack, parse_browser_event,
    resolve_browser_event,
};
pub use normalize::normalize_otlp_trace;
pub use project_handle::ProjectFilesHandle;
pub use redact::{
    mask_sql_literals, redact_action, redact_content, redact_step_evidence, redact_text,
    redact_value,
};
pub use sourcemaps::{ReqwestFetcher, ScriptFetcher, SourceMapResolver};
pub use story::build_story;
pub use story_check::{
    ComparedStep, QueryLocation, RepeatedQuery, StepRuns, StoryComparison, StoryTotals,
    TimingChange, compare_stories, repeated_queries,
};
pub use story_test::{
    GeneratedStoryTest, StoryTestError, StoryTestInput, StoryTestKind, StoryTestOptions,
    StoryTestPlaceholder, StoryTestRequestChoice, StoryTestRunner, StoryTestRunnerChoice,
    TestSetup, detect_test_setup, generate_story_test, next_free_relative_path,
};

/// Link a resolved source location to the most specific enclosing UCM node.
/// This is additive navigation metadata; static facts never become Steps.
pub(crate) fn link_source_to_ucm(projects: &ProjectFiles, source: &mut SourceRef) {
    source.ucm_node_id = engine_ucm::enclosing_node(&projects.ucm, &source.path, source.start_line)
        .map(|node| node.id.0.clone());
}

#[derive(Debug, Error)]
pub enum EvidenceError {
    #[error("invalid evidence JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid evidence id: {0}")]
    Id(#[from] IdError),
    #[error("invalid evidence field: {0}")]
    InvalidField(String),
    #[error("evidence fetch client could not start: {0}")]
    FetchClient(String),
    #[error("evidence store failed: {0}")]
    Store(#[from] engine_store::StoreError),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redact::mask_sql_literals;
    use async_trait::async_trait;
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use engine_code::{ProjectFiles, load_project};
    use engine_domain::{
        Action, ActionId, ActionKind, ActionSource, ActionStatus, Frame, LinkProvenance,
        RedactionState, SessionId, SourceRef, SourceResolution, SpanId, Stage, Step, StepKind,
        StepStatus, TraceId,
    };
    use engine_store::Store;
    use serde_json::{Value, json};
    use std::collections::HashMap;
    use std::fs;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use tempfile::{TempDir, tempdir};
    use url::Url;

    fn project(files: &[(&str, &str)]) -> (TempDir, ProjectFiles) {
        let dir = tempdir().unwrap();
        for (relative, contents) in files {
            let path = dir.path().join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(path, contents).unwrap();
        }
        let projects = load_project(dir.path()).unwrap();
        (dir, projects)
    }

    fn raw_frame(url: &str, line: u32, column: u32, function: Option<&str>) -> RawFrame {
        RawFrame {
            function: function.map(str::to_owned),
            url: url.to_owned(),
            line,
            column,
        }
    }

    fn empty_stack() -> ResolvedStack {
        ResolvedStack {
            frames: Vec::new(),
            best_source: None,
            source_resolution: SourceResolution::Unknown,
        }
    }

    fn mapped_stack() -> ResolvedStack {
        let source = SourceRef {
            path: "web/src/App.tsx".into(),
            start_line: 12,
            start_column: 5,
            end_line: None,
            end_column: None,
            symbol: Some("loadOrder".into()),
            language: Some("tsx".into()),
            resolution: SourceResolution::Mapped,
            resolved_by: Some("sourcemap".into()),
            file_hash: None,
            ucm_node_id: None,
        };
        ResolvedStack {
            frames: vec![Frame {
                function: Some("loadOrder".into()),
                file: "web/src/App.tsx".into(),
                line: 12,
                column: 5,
                module: None,
                is_application: true,
            }],
            best_source: Some(source),
            source_resolution: SourceResolution::Mapped,
        }
    }

    fn new_store() -> (TempDir, Arc<Store>) {
        let dir = tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path()).unwrap());
        (dir, store)
    }

    #[allow(clippy::too_many_arguments)]
    fn sample_step(
        trace: &TraceId,
        action_id: Option<ActionId>,
        span: &str,
        parent: Option<&str>,
        started_at_ms: i64,
        kind: StepKind,
        stage: Stage,
        name: &str,
    ) -> Step {
        Step {
            id: SpanId::parse(span).unwrap(),
            trace_id: trace.clone(),
            action_id,
            parent_id: parent.map(|parent| SpanId::parse(parent).unwrap()),
            kind,
            stage,
            name: name.to_owned(),
            service: None,
            status: StepStatus::Ok,
            error: None,
            started_at_ms,
            duration_ms: 0,
            attributes: serde_json::Value::Null,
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

    fn source_map(sources: &[&str], mappings: &str) -> String {
        json!({
            "version": 3,
            "sources": sources,
            "names": [],
            "mappings": mappings
        })
        .to_string()
    }

    struct FakeFetcher {
        responses: HashMap<String, String>,
        requested: Mutex<Vec<String>>,
    }

    impl FakeFetcher {
        fn new(responses: Vec<(String, String)>) -> Self {
            Self {
                responses: responses.into_iter().collect(),
                requested: Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait]
    impl ScriptFetcher for FakeFetcher {
        async fn fetch(&self, url: &Url) -> Result<String, String> {
            self.requested.lock().unwrap().push(url.to_string());
            self.responses
                .get(url.as_str())
                .cloned()
                .ok_or_else(|| format!("no fake response for {url}"))
        }
    }

    #[test]
    fn normalize_otlp_maps_server_db_spans_and_source() {
        let (_dir, projects) =
            project(&[("server.mjs", "export function start() { return true; }\n")]);
        let file_hash = projects
            .find_exact("server.mjs")
            .unwrap()
            .file_hash
            .clone()
            .unwrap();
        let trace = "0123456789abcdef0123456789abcdef";
        let server_span = "1111111111111111";
        let parent_span = "2222222222222222";
        let db_span = "3333333333333333";
        let value = json!({
            "resourceSpans": [{
                "resource": {
                    "attributes": [{
                        "key": "service.name",
                        "value": {"stringValue": "fixture-web-sql"}
                    }]
                },
                "scopeSpans": [{
                    "spans": [
                        {
                            "traceId": trace,
                            "spanId": server_span,
                            "parentSpanId": parent_span,
                            "name": "GET /api/orders/1",
                            "kind": 2,
                            "startTimeUnixNano": "1700000000000000000",
                            "endTimeUnixNano": "1700000000005000000",
                            "attributes": [
                                {"key": "http.request.method", "value": {"stringValue": "GET"}},
                                {"key": "http.response.status_code", "value": {"intValue": "200"}},
                                {"key": "code.filepath", "value": {"stringValue": "server.mjs"}},
                                {"key": "code.lineno", "value": {"intValue": "12"}}
                            ],
                            "status": {"code": 1}
                        },
                        {
                            "traceId": trace,
                            "spanId": db_span,
                            "parentSpanId": server_span,
                            "name": "SELECT order",
                            "kind": 1,
                            "startTimeUnixNano": "1700000000001000000",
                            "endTimeUnixNano": "1700000000002000000",
                            "attributes": [
                                {"key": "db.system", "value": {"stringValue": "sqlite"}},
                                {"key": "db.statement", "value": {"stringValue": "SELECT * FROM orders WHERE id = ?"}},
                                {"key": "code.filepath", "value": {"stringValue": "server.mjs"}},
                                {"key": "code.lineno", "value": {"intValue": 13}}
                            ],
                            "status": {"code": 1}
                        }
                    ]
                }]
            }]
        });

        let steps = normalize_otlp_trace(&value, &projects).unwrap();
        assert_eq!(steps.len(), 2);

        let server = &steps[0];
        assert_eq!(server.id, SpanId::parse(server_span).unwrap());
        assert_eq!(server.trace_id, TraceId::parse(trace).unwrap());
        assert_eq!(server.parent_id, Some(SpanId::parse(parent_span).unwrap()));
        assert_eq!(server.kind, StepKind::HttpServer);
        assert_eq!(server.stage, Stage::Backend);
        assert_eq!(server.name, "GET /api/orders/1");
        assert_eq!(server.service.as_deref(), Some("fixture-web-sql"));
        assert_eq!(server.status, StepStatus::Ok);
        assert_eq!(server.error, None);
        assert_eq!(server.started_at_ms, 1_700_000_000_000);
        assert_eq!(server.duration_ms, 5);
        assert_eq!(
            server.attributes["http.request.method"].as_str(),
            Some("GET")
        );
        assert_eq!(server.attributes["http.response.status_code"], 200);
        assert!(server.action_id.is_none());
        assert!(server.call_site.is_none());
        assert!(server.frames.is_empty());
        let source = server.source.as_ref().expect("server source");
        assert_eq!(source.path, "server.mjs");
        assert_eq!(source.start_line, 12);
        assert_eq!(source.start_column, 1);
        assert_eq!(source.resolution, SourceResolution::Direct);
        assert_eq!(source.resolved_by.as_deref(), Some("otlp"));
        assert_eq!(source.file_hash.as_deref(), Some(file_hash.as_str()));
        assert_eq!(source.language.as_deref(), Some("javascript"));
        assert_eq!(server.source_resolution, SourceResolution::Direct);

        let db = &steps[1];
        assert_eq!(db.id, SpanId::parse(db_span).unwrap());
        assert_eq!(db.parent_id, Some(SpanId::parse(server_span).unwrap()));
        assert_eq!(db.kind, StepKind::DbQuery);
        assert_eq!(db.stage, Stage::Data);
        assert_eq!(db.service.as_deref(), Some("fixture-web-sql"));
        assert_eq!(db.started_at_ms, 1_700_000_000_001);
        assert_eq!(db.duration_ms, 1);
        assert_eq!(db.attributes["db.system"].as_str(), Some("sqlite"));
        let source = db.source.as_ref().expect("db source");
        assert_eq!(source.start_line, 13);
        assert_eq!(source.file_hash.as_deref(), Some(file_hash.as_str()));
        assert_eq!(db.source_resolution, SourceResolution::Direct);
    }

    #[test]
    fn normalize_otlp_maps_an_absolute_project_source() {
        let (_dir, projects) =
            project(&[("server.mjs", "export function start() { return true; }\n")]);
        let file_hash = projects
            .find_exact("server.mjs")
            .unwrap()
            .file_hash
            .clone()
            .unwrap();
        let absolute = projects
            .root
            .join("server.mjs")
            .to_string_lossy()
            .into_owned();
        let value = json!({
            "resourceSpans": [{
                "resource": {
                    "attributes": [{
                        "key": "service.name",
                        "value": {"stringValue": "fixture-web-sql"}
                    }]
                },
                "scopeSpans": [{
                    "spans": [{
                        "traceId": "0123456789abcdef0123456789abcdef",
                        "spanId": "1111111111111111",
                        "name": "GET /api/orders/1",
                        "kind": 2,
                        "startTimeUnixNano": "1700000000000000000",
                        "endTimeUnixNano": "1700000000005000000",
                        "attributes": [
                            {"key": "code.filepath", "value": {"stringValue": absolute}},
                            {"key": "code.lineno", "value": {"intValue": "7"}}
                        ],
                        "status": {"code": 1}
                    }]
                }]
            }]
        });

        let steps = normalize_otlp_trace(&value, &projects).unwrap();
        let step = &steps[0];
        let source = step.source.as_ref().expect("absolute source");
        assert_eq!(source.path, "server.mjs");
        assert_eq!(source.start_line, 7);
        assert_eq!(source.resolution, SourceResolution::Direct);
        assert_eq!(source.file_hash.as_deref(), Some(file_hash.as_str()));
        assert_eq!(step.source_resolution, SourceResolution::Direct);
    }

    #[test]
    fn normalize_otlp_rejects_bad_ids_and_missing_spans() {
        let (_dir, projects) =
            project(&[("server.mjs", "export function start() { return true; }\n")]);
        let trace = "0123456789abcdef0123456789abcdef";
        let invalid = vec![
            json!({"resourceSpans": [{"scopeSpans": [{"spans": [{
                "traceId": "not-hex",
                "spanId": "1111111111111111",
                "name": "bad trace",
                "startTimeUnixNano": "1",
                "endTimeUnixNano": "2"
            }]}]}]}),
            json!({"resourceSpans": [{"scopeSpans": [{"spans": [{
                "traceId": trace,
                "spanId": "not-hex",
                "name": "bad span",
                "startTimeUnixNano": "1",
                "endTimeUnixNano": "2"
            }]}]}]}),
            json!({"resourceSpans": [{"scopeSpans": [{"spans": [{
                "traceId": trace,
                "spanId": "1111111111111111",
                "name": "missing end",
                "startTimeUnixNano": "1"
            }]}]}]}),
            json!({"resourceSpans": [{"scopeSpans": [{}]}]}),
            json!({"resourceSpans": [{}]}),
            json!({}),
            json!([1, 2, 3]),
        ];

        for value in invalid {
            assert!(
                normalize_otlp_trace(&value, &projects).is_err(),
                "expected error for {value:?}"
            );
        }
    }

    #[test]
    fn parse_browser_event_accepts_documented_shapes() {
        let trace = "0123456789abcdef0123456789abcdef";
        let started = json!({
            "type": "action_started",
            "trace_id": trace,
            "root_span_id": "1111111111111111",
            "label": "Click \"Load order\"",
            "trigger": "button#load-order",
            "timestamp_ms": 1_700_000_000_000i64,
            "frames": [{
                "function": "App",
                "url": "http://127.0.0.1:5173/assets/app.js",
                "line": 10,
                "column": 5
            }]
        });
        match parse_browser_event(&started).unwrap() {
            BrowserEvent::ActionStarted {
                trace_id,
                root_span_id,
                label,
                trigger,
                timestamp_ms,
                raw_frames,
                attributes: _,
            } => {
                assert_eq!(trace_id, TraceId::parse(trace).unwrap());
                assert_eq!(root_span_id, SpanId::parse("1111111111111111").unwrap());
                assert_eq!(label, "Click \"Load order\"");
                assert_eq!(trigger.as_deref(), Some("button#load-order"));
                assert_eq!(timestamp_ms, 1_700_000_000_000);
                assert_eq!(raw_frames.len(), 1);
                assert_eq!(raw_frames[0].url, "http://127.0.0.1:5173/assets/app.js");
                assert_eq!(raw_frames[0].line, 10);
                assert_eq!(raw_frames[0].column, 5);
            }
            other => panic!("unexpected event: {other:?}"),
        }

        let step = json!({
            "type": "step",
            "trace_id": trace,
            "span_id": "3333333333333333",
            "parent_span_id": "1111111111111111",
            "kind": "http.client",
            "name": "GET /api/orders/1",
            "started_at_ms": 1_700_000_000_005i64,
            "duration_ms": 12u64,
            "status": "ok",
            "error": null,
            "attributes": {"http.status_code": 200},
            "frames": []
        });
        match parse_browser_event(&step).unwrap() {
            BrowserEvent::Step {
                trace_id,
                span_id,
                parent_span_id,
                kind,
                name,
                started_at_ms,
                duration_ms,
                status,
                error,
                attributes,
                raw_frames,
            } => {
                assert_eq!(trace_id, TraceId::parse(trace).unwrap());
                assert_eq!(span_id, SpanId::parse("3333333333333333").unwrap());
                assert_eq!(
                    parent_span_id,
                    Some(SpanId::parse("1111111111111111").unwrap())
                );
                assert_eq!(kind, StepKind::HttpClient);
                assert_eq!(name, "GET /api/orders/1");
                assert_eq!(started_at_ms, 1_700_000_000_005);
                assert_eq!(duration_ms, 12);
                assert_eq!(status, StepStatus::Ok);
                assert_eq!(error, None);
                assert_eq!(attributes, json!({"http.status_code": 200}));
                assert!(raw_frames.is_empty());
            }
            other => panic!("unexpected event: {other:?}"),
        }

        let ended = json!({
            "type": "action_ended",
            "trace_id": trace,
            "root_span_id": "1111111111111111",
            "timestamp_ms": 1_700_000_000_100i64,
            "status": "completed"
        });
        match parse_browser_event(&ended).unwrap() {
            BrowserEvent::ActionEnded {
                trace_id,
                root_span_id,
                timestamp_ms,
                status,
            } => {
                assert_eq!(trace_id, TraceId::parse(trace).unwrap());
                assert_eq!(root_span_id, SpanId::parse("1111111111111111").unwrap());
                assert_eq!(timestamp_ms, 1_700_000_000_100);
                assert_eq!(status, ActionStatus::Completed);
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn parse_browser_event_rejects_unknown_type_or_bad_trace() {
        let unknown_type = json!({"type": "mystery"});
        assert!(parse_browser_event(&unknown_type).is_err());

        let bad_trace = json!({
            "type": "action_started",
            "trace_id": "zz",
            "root_span_id": "1111111111111111",
            "label": "Click",
            "timestamp_ms": 1i64,
            "frames": []
        });
        assert!(parse_browser_event(&bad_trace).is_err());

        let unknown_kind = json!({
            "type": "step",
            "trace_id": "0123456789abcdef0123456789abcdef",
            "span_id": "1111111111111111",
            "kind": "stream.open",
            "name": "open stream",
            "started_at_ms": 1i64,
            "duration_ms": 1u64,
            "status": "ok",
            "attributes": {},
            "frames": []
        });
        assert!(parse_browser_event(&unknown_kind).is_err());
    }

    #[tokio::test]
    async fn sourcemap_maps_app_frame_and_skips_other_origins() {
        let (_dir, projects) = project(&[(
            "web/src/App.tsx",
            "export function App() { return null; }\n",
        )]);
        let projects = Arc::new(projects);
        let origin = Url::parse("http://127.0.0.1:5173/").unwrap();
        let script_url = "http://127.0.0.1:5173/assets/app.js";
        let map_url = "http://127.0.0.1:5173/assets/app.js.map";
        let script = "console.log('app');\n//# sourceMappingURL=app.js.map\n".to_owned();
        let map = source_map(&["../src/App.tsx"], "AAAA");
        let fetcher = Arc::new(FakeFetcher::new(vec![
            (script_url.to_owned(), script),
            (map_url.to_owned(), map),
        ]));
        let resolver = SourceMapResolver::new(origin, Arc::clone(&projects), fetcher.clone());

        let stack = resolver
            .resolve(&[
                raw_frame(script_url, 1, 1, Some("loadOrder")),
                raw_frame("https://cdn.example.com/assets/app.js", 1, 1, Some("other")),
                raw_frame("http://127.0.0.1:5173/api/orders/1", 1, 1, None),
            ])
            .await;

        assert_eq!(stack.frames.len(), 3);
        let app = &stack.frames[0];
        assert!(app.is_application);
        assert_eq!(app.file, "web/src/App.tsx");
        assert_eq!(app.line, 1);
        assert_eq!(app.column, 1);
        assert_eq!(app.function.as_deref(), Some("loadOrder"));
        assert_eq!(stack.source_resolution, SourceResolution::Mapped);

        let best = stack.best_source.as_ref().expect("best source is absent");
        assert_eq!(best.path, "web/src/App.tsx");
        assert_eq!(best.start_line, 1);
        assert_eq!(best.start_column, 1);
        assert_eq!(best.resolution, SourceResolution::Mapped);
        assert_eq!(best.resolved_by.as_deref(), Some("sourcemap"));
        assert_eq!(best.language.as_deref(), Some("tsx"));
        assert!(
            best.ucm_node_id.is_some(),
            "browser source map evidence should link to a UCM node"
        );
        let expected_hash = projects
            .find_exact("web/src/App.tsx")
            .unwrap()
            .file_hash
            .clone()
            .unwrap();
        assert_eq!(best.file_hash.as_deref(), Some(expected_hash.as_str()));

        assert!(!stack.frames[1].is_application);
        assert!(!stack.frames[2].is_application);
        let mut requested = fetcher.requested.lock().unwrap().clone();
        requested.sort();
        let mut expected_urls = vec![script_url.to_owned(), map_url.to_owned()];
        expected_urls.sort();
        assert_eq!(requested, expected_urls);
    }

    #[tokio::test]
    async fn sourcemap_resolver_reads_the_live_project_snapshot() {
        let (_dir, projects) = project(&[(
            "web/src/App.tsx",
            "export function App() { return null; }\n",
        )]);
        let handle = ProjectFilesHandle::default();
        let origin = Url::parse("http://127.0.0.1:5173/").unwrap();
        let script_url = "http://127.0.0.1:5173/assets/app.js";
        let map_url = "http://127.0.0.1:5173/assets/app.js.map";
        let script = "console.log('app');\n//# sourceMappingURL=app.js.map\n".to_owned();
        let map = source_map(&["../src/App.tsx"], "AAAA");
        let fetcher = Arc::new(FakeFetcher::new(vec![
            (script_url.to_owned(), script),
            (map_url.to_owned(), map),
        ]));
        let resolver = SourceMapResolver::with_handle(origin, handle.clone(), fetcher);

        let before = resolver
            .resolve(&[raw_frame(script_url, 1, 1, Some("App"))])
            .await;
        assert_eq!(before.source_resolution, SourceResolution::Unknown);

        handle.replace(Arc::new(projects));
        let after = resolver
            .resolve(&[raw_frame(script_url, 1, 1, Some("App"))])
            .await;
        assert_eq!(after.source_resolution, SourceResolution::Mapped);
        assert_eq!(after.frames[0].file, "web/src/App.tsx");
        assert_eq!(
            after
                .best_source
                .as_ref()
                .map(|source| source.path.as_str()),
            Some("web/src/App.tsx")
        );
        assert_eq!(
            after.best_source.as_ref().map(|source| source.start_line),
            Some(1)
        );
    }

    #[tokio::test]
    async fn sourcemap_maps_inline_data_url_and_1_based_lines() {
        let (_dir, projects) = project(&[(
            "web/src/App.tsx",
            "export function App() { return null; }\n",
        )]);
        let projects = Arc::new(projects);
        let origin = Url::parse("http://127.0.0.1:5173/").unwrap();
        let script_url = "http://127.0.0.1:5173/assets/inline.js";
        let map = source_map(&["../src/App.tsx"], ";AAAA");
        let encoded = STANDARD.encode(map.as_bytes());
        let script = format!("//# sourceMappingURL=data:application/json;base64,{encoded}\n");
        let fetcher = Arc::new(FakeFetcher::new(vec![(script_url.to_owned(), script)]));
        let resolver = SourceMapResolver::new(origin, Arc::clone(&projects), fetcher.clone());

        let stack = resolver
            .resolve(&[raw_frame(script_url, 2, 1, Some("App"))])
            .await;
        let app = &stack.frames[0];
        assert!(app.is_application);
        assert_eq!(app.file, "web/src/App.tsx");
        assert_eq!(app.line, 1);
        assert_eq!(app.column, 1);
        assert_eq!(stack.source_resolution, SourceResolution::Mapped);
        let requested = fetcher.requested.lock().unwrap().clone();
        assert_eq!(requested, vec![script_url.to_owned()]);
    }

    #[tokio::test]
    async fn sourcemap_rejects_path_traversal_sources_and_ambiguous_suffixes() {
        let (_dir, projects) = project(&[
            ("web/src/shared.ts", "export function a() {}\n"),
            ("api/src/shared.ts", "export function b() {}\n"),
        ]);
        let projects = Arc::new(projects);
        let origin = Url::parse("http://127.0.0.1:5173/").unwrap();
        let traversal_script_url = "http://127.0.0.1:5173/assets/traversal.js";
        let traversal_map_url = "http://127.0.0.1:5173/assets/traversal.js.map";
        let ambiguous_script_url = "http://127.0.0.1:5173/assets/ambiguous.js";
        let ambiguous_map_url = "http://127.0.0.1:5173/assets/ambiguous.js.map";
        let fetcher = Arc::new(FakeFetcher::new(vec![
            (
                traversal_script_url.to_owned(),
                "//# sourceMappingURL=traversal.js.map\n".to_owned(),
            ),
            (
                traversal_map_url.to_owned(),
                source_map(&["../../../../etc/passwd"], "AAAA"),
            ),
            (
                ambiguous_script_url.to_owned(),
                "//# sourceMappingURL=ambiguous.js.map\n".to_owned(),
            ),
            (
                ambiguous_map_url.to_owned(),
                source_map(&["../src/shared.ts"], "AAAA"),
            ),
        ]));
        let resolver = SourceMapResolver::new(origin, Arc::clone(&projects), fetcher.clone());

        let stack = resolver
            .resolve(&[
                raw_frame(traversal_script_url, 1, 1, None),
                raw_frame(ambiguous_script_url, 1, 1, None),
            ])
            .await;
        assert!(stack.frames.iter().all(|frame| !frame.is_application));
        assert!(stack.best_source.is_none());
        assert_eq!(stack.source_resolution, SourceResolution::Unknown);
    }

    #[tokio::test]
    async fn missing_or_broken_sourcemap_is_unknown() {
        let (_dir, projects) = project(&[(
            "web/src/App.tsx",
            "export function App() { return null; }\n",
        )]);
        let projects = Arc::new(projects);
        let origin = Url::parse("http://127.0.0.1:5173/").unwrap();
        let no_map_url = "http://127.0.0.1:5173/assets/no-map.js";
        let missing_script_url = "http://127.0.0.1:5173/assets/missing.js";
        let broken_script_url = "http://127.0.0.1:5173/assets/broken.js";
        let broken_map_url = "http://127.0.0.1:5173/assets/broken.js.map";
        let off_origin_script_url = "http://127.0.0.1:5173/assets/off-origin.js";
        let off_origin_map_url = "https://cdn.example.com/app.js.map";
        let fetcher = Arc::new(FakeFetcher::new(vec![
            (no_map_url.to_owned(), "console.log('no map');\n".to_owned()),
            (
                missing_script_url.to_owned(),
                "//# sourceMappingURL=missing.js.map\n".to_owned(),
            ),
            (
                broken_script_url.to_owned(),
                "//# sourceMappingURL=broken.js.map\n".to_owned(),
            ),
            (broken_map_url.to_owned(), "not valid JSON".to_owned()),
            (
                off_origin_script_url.to_owned(),
                format!("//# sourceMappingURL={off_origin_map_url}\n"),
            ),
        ]));
        let resolver = SourceMapResolver::new(origin, Arc::clone(&projects), fetcher.clone());

        let stack = resolver
            .resolve(&[
                raw_frame(no_map_url, 1, 1, None),
                raw_frame(missing_script_url, 1, 1, None),
                raw_frame(broken_script_url, 1, 1, None),
                raw_frame(off_origin_script_url, 1, 1, None),
            ])
            .await;
        assert!(stack.frames.iter().all(|frame| !frame.is_application));
        assert!(stack.best_source.is_none());
        assert_eq!(stack.source_resolution, SourceResolution::Unknown);
        let requested = fetcher.requested.lock().unwrap().clone();
        assert!(
            requested
                .iter()
                .all(|url| !url.starts_with("https://cdn.example.com"))
        );
    }

    #[tokio::test]
    async fn resolve_browser_event_attaches_resolved_stack() {
        let (_dir, projects) = project(&[(
            "web/src/App.tsx",
            "export function App() { return null; }\n",
        )]);
        let projects = Arc::new(projects);
        let origin = Url::parse("http://127.0.0.1:5173/").unwrap();
        let script_url = "http://127.0.0.1:5173/assets/app.js";
        let map_url = "http://127.0.0.1:5173/assets/app.js.map";
        let fetcher = Arc::new(FakeFetcher::new(vec![
            (
                script_url.to_owned(),
                "//# sourceMappingURL=app.js.map\n".to_owned(),
            ),
            (map_url.to_owned(), source_map(&["../src/App.tsx"], "AAAA")),
        ]));
        let resolver = SourceMapResolver::new(origin, Arc::clone(&projects), fetcher);

        let raw = json!({
            "type": "step",
            "trace_id": "0123456789abcdef0123456789abcdef",
            "span_id": "1111111111111111",
            "kind": "http.client",
            "name": "GET /api/orders/1",
            "started_at_ms": 1i64,
            "duration_ms": 2u64,
            "status": "ok",
            "attributes": {},
            "frames": [{
                "function": "loadOrder",
                "url": script_url,
                "line": 1,
                "column": 1
            }]
        });
        let event = parse_browser_event(&raw).unwrap();
        let resolved = resolve_browser_event(event, &resolver).await;
        match resolved {
            ResolvedBrowserEvent::Step { stack, .. } => {
                let best = stack.best_source.expect("best source is absent");
                assert_eq!(best.path, "web/src/App.tsx");
                assert_eq!(stack.source_resolution, SourceResolution::Mapped);
            }
            other => panic!("unexpected resolved event: {other:?}"),
        }
    }

    #[tokio::test]
    async fn reqwest_fetcher_reads_http_text() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 512];
            let _ = stream.read(&mut request);
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\ncontent-length: 6\r\nconnection: close\r\n\r\nmapped",
                )
                .unwrap();
        });

        let fetcher = ReqwestFetcher::new().unwrap();
        let url = Url::parse(&format!("http://{address}/assets/app.js")).unwrap();
        let text = fetcher.fetch(&url).await.unwrap();
        assert_eq!(text, "mapped");
        server.join().unwrap();
    }

    #[test]
    fn action_start_and_end_produce_one_action_and_ui_step() {
        let (_dir, store) = new_store();
        let session_id = SessionId::generate();
        let assembler = ActionAssembler::new(Arc::clone(&store), session_id.clone());
        let trace = TraceId::parse("0123456789abcdef0123456789abcdef").unwrap();
        let root = SpanId::parse("1111111111111111").unwrap();
        let stack = mapped_stack();
        let expected_source = stack.best_source.clone().unwrap();
        let expected_frames = stack.frames.clone();
        let start = 1_700_000_000_000i64;

        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionStarted {
                trace_id: trace.clone(),
                root_span_id: root.clone(),
                label: "Click \"Load order\"".into(),
                trigger: Some("button#load-order".into()),
                timestamp_ms: start,
                stack,
                attributes: serde_json::Value::Null,
            })
            .unwrap();
        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionEnded {
                trace_id: trace.clone(),
                root_span_id: root.clone(),
                timestamp_ms: start + 50,
                status: ActionStatus::Completed,
            })
            .unwrap();

        let action_id = store.find_action_by_trace(&trace).unwrap().unwrap();
        let actions = store.list_actions().unwrap();
        assert_eq!(actions.len(), 1);
        let action = &actions[0];
        assert_eq!(action.id, action_id);
        assert_eq!(action.session_id, session_id);
        assert_eq!(action.kind, ActionKind::Ui);
        assert_eq!(action.label, "Click \"Load order\"");
        assert_eq!(action.trigger.as_deref(), Some("button#load-order"));
        assert_eq!(action.root_trace_ids, vec![trace.clone()]);
        assert_eq!(action.started_at_ms, start);
        assert_eq!(action.ended_at_ms, Some(start + 50));
        assert_eq!(action.duration_ms, Some(50));
        assert_eq!(action.status, ActionStatus::Completed);
        assert_eq!(action.source_refs, vec![expected_source.clone()]);

        let steps = store.steps_for_action(&action.id).unwrap();
        assert_eq!(steps.len(), 1);
        let ui = &steps[0];
        assert_eq!(ui.id, root);
        assert_eq!(ui.trace_id, trace);
        assert_eq!(ui.action_id, Some(action.id.clone()));
        assert_eq!(ui.parent_id, None);
        assert_eq!(ui.kind, StepKind::UiEvent);
        assert_eq!(ui.stage, Stage::Ui);
        assert_eq!(ui.name, "Click \"Load order\"");
        assert_eq!(ui.status, StepStatus::Ok);
        assert_eq!(ui.started_at_ms, start);
        assert_eq!(ui.duration_ms, 50);
        assert_eq!(ui.source, None);
        assert_eq!(ui.call_site, Some(expected_source));
        assert_eq!(ui.source_resolution, SourceResolution::Mapped);
        assert_eq!(ui.frames, expected_frames);
    }

    #[test]
    fn step_before_action_is_attached_when_action_starts() {
        let (_dir, store) = new_store();
        let assembler = ActionAssembler::new(Arc::clone(&store), SessionId::generate());
        let trace = TraceId::parse("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
        let root = SpanId::parse("1111111111111111").unwrap();
        let fetch = SpanId::parse("2222222222222222").unwrap();

        assembler
            .handle_browser_event(ResolvedBrowserEvent::Step {
                trace_id: trace.clone(),
                span_id: fetch.clone(),
                parent_span_id: Some(root.clone()),
                kind: StepKind::HttpClient,
                name: "GET /api/orders/1".into(),
                started_at_ms: 1_010,
                duration_ms: 12,
                status: StepStatus::Ok,
                error: None,
                attributes: json!({}),
                stack: empty_stack(),
            })
            .unwrap();
        assert!(store.find_action_by_trace(&trace).unwrap().is_none());

        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionStarted {
                trace_id: trace.clone(),
                root_span_id: root.clone(),
                label: "Click".into(),
                trigger: None,
                timestamp_ms: 1_000,
                stack: empty_stack(),
                attributes: serde_json::Value::Null,
            })
            .unwrap();
        let action_id = store.find_action_by_trace(&trace).unwrap().unwrap();
        let steps = store.steps_for_action(&action_id).unwrap();
        assert_eq!(steps.len(), 2);
        assert!(
            steps
                .iter()
                .any(|step| step.id == root && step.kind == StepKind::UiEvent)
        );
        let fetch_step = steps.iter().find(|step| step.id == fetch).unwrap();
        assert_eq!(fetch_step.action_id, Some(action_id));

        let trace_two = TraceId::parse("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb").unwrap();
        let root_two = SpanId::parse("3333333333333333").unwrap();
        let server = SpanId::parse("4444444444444444").unwrap();
        assembler
            .handle_otlp_steps(vec![sample_step(
                &trace_two,
                None,
                "4444444444444444",
                Some("3333333333333333"),
                1_010,
                StepKind::HttpServer,
                Stage::Backend,
                "GET /api/orders/1",
            )])
            .unwrap();
        assert!(store.find_action_by_trace(&trace_two).unwrap().is_none());

        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionStarted {
                trace_id: trace_two.clone(),
                root_span_id: root_two.clone(),
                label: "Click OTLP".into(),
                trigger: None,
                timestamp_ms: 1_000,
                stack: empty_stack(),
                attributes: serde_json::Value::Null,
            })
            .unwrap();
        let action_two = store.find_action_by_trace(&trace_two).unwrap().unwrap();
        let steps_two = store.steps_for_action(&action_two).unwrap();
        assert_eq!(steps_two.len(), 2);
        assert!(steps_two.iter().any(|step| {
            step.id == server
                && step.kind == StepKind::HttpServer
                && step.action_id == Some(action_two.clone())
        }));
        assert!(
            steps_two
                .iter()
                .any(|step| step.id == root_two && step.kind == StepKind::UiEvent)
        );
    }

    #[test]
    fn duplicate_action_start_creates_one_action() {
        let (_dir, store) = new_store();
        let assembler = ActionAssembler::new(Arc::clone(&store), SessionId::generate());
        let trace = TraceId::parse("cccccccccccccccccccccccccccccccc").unwrap();
        let root = SpanId::parse("1111111111111111").unwrap();

        for label in ["First", "Second"] {
            assembler
                .handle_browser_event(ResolvedBrowserEvent::ActionStarted {
                    trace_id: trace.clone(),
                    root_span_id: root.clone(),
                    label: label.into(),
                    trigger: None,
                    timestamp_ms: 1_000,
                    stack: empty_stack(),
                    attributes: serde_json::Value::Null,
                })
                .unwrap();
        }

        let action_id = store.find_action_by_trace(&trace).unwrap().unwrap();
        let actions = store.list_actions().unwrap();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].id, action_id);
        assert_eq!(actions[0].label, "First");
        let steps = store.steps_for_action(&action_id).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].kind, StepKind::UiEvent);
    }

    #[test]
    fn later_otlp_span_attaches_to_existing_action() {
        let (_dir, store) = new_store();
        let assembler = ActionAssembler::new(Arc::clone(&store), SessionId::generate());
        let trace = TraceId::parse("dddddddddddddddddddddddddddddddd").unwrap();
        let root = SpanId::parse("1111111111111111").unwrap();

        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionStarted {
                trace_id: trace.clone(),
                root_span_id: root.clone(),
                label: "Click".into(),
                trigger: None,
                timestamp_ms: 1_000,
                stack: empty_stack(),
                attributes: serde_json::Value::Null,
            })
            .unwrap();
        assembler
            .handle_otlp_steps(vec![sample_step(
                &trace,
                None,
                "2222222222222222",
                Some("1111111111111111"),
                1_010,
                StepKind::HttpServer,
                Stage::Backend,
                "GET /api/orders/1",
            )])
            .unwrap();

        let action_id = store.find_action_by_trace(&trace).unwrap().unwrap();
        let steps = store.steps_for_action(&action_id).unwrap();
        assert_eq!(steps.len(), 2);
        let server = steps
            .iter()
            .find(|step| step.id == SpanId::parse("2222222222222222").unwrap())
            .unwrap();
        assert_eq!(server.action_id, Some(action_id));
    }

    #[test]
    fn unknown_action_end_is_ignored() {
        let (_dir, store) = new_store();
        let assembler = ActionAssembler::new(Arc::clone(&store), SessionId::generate());
        let trace = TraceId::parse("eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee").unwrap();
        let root = SpanId::parse("1111111111111111").unwrap();

        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionEnded {
                trace_id: trace,
                root_span_id: root,
                timestamp_ms: 1_000,
                status: ActionStatus::Completed,
            })
            .unwrap();
        assert!(store.list_actions().unwrap().is_empty());
    }

    #[test]
    fn duplicate_action_end_is_ignored() {
        let (_dir, store) = new_store();
        let assembler = ActionAssembler::new(Arc::clone(&store), SessionId::generate());
        let trace = TraceId::parse("ffffffffffffffffffffffffffffffff").unwrap();
        let root = SpanId::parse("1111111111111111").unwrap();

        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionStarted {
                trace_id: trace.clone(),
                root_span_id: root.clone(),
                label: "Click".into(),
                trigger: None,
                timestamp_ms: 1_000,
                stack: empty_stack(),
                attributes: serde_json::Value::Null,
            })
            .unwrap();
        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionEnded {
                trace_id: trace.clone(),
                root_span_id: root.clone(),
                timestamp_ms: 1_050,
                status: ActionStatus::Completed,
            })
            .unwrap();
        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionEnded {
                trace_id: trace.clone(),
                root_span_id: root,
                timestamp_ms: 1_090,
                status: ActionStatus::Failed,
            })
            .unwrap();

        let action_id = store.find_action_by_trace(&trace).unwrap().unwrap();
        let action = store.get_action(&action_id).unwrap().unwrap();
        assert_eq!(action.status, ActionStatus::Completed);
        assert_eq!(action.ended_at_ms, Some(1_050));
        assert_eq!(action.duration_ms, Some(50));
        let steps = store.steps_for_action(&action_id).unwrap();
        let ui = &steps[0];
        assert_eq!(ui.status, StepStatus::Ok);
        assert_eq!(ui.duration_ms, 50);
    }

    #[test]
    fn story_orders_tree_depth_and_handles_missing_parents() {
        let trace = TraceId::parse("0123456789abcdef0123456789abcdef").unwrap();
        let action = Action {
            id: ActionId::generate(),
            session_id: SessionId::generate(),
            kind: ActionKind::Ui,
            label: "Click".into(),
            trigger: None,
            root_trace_ids: vec![trace.clone()],
            started_at_ms: 0,
            ended_at_ms: None,
            duration_ms: None,
            status: ActionStatus::Running,
            source_refs: Vec::new(),
            root_provenance: None,
        };
        let step = |id: &str,
                    parent: Option<&str>,
                    started_at_ms: i64,
                    kind: StepKind,
                    stage: Stage,
                    name: &str| {
            sample_step(
                &trace,
                Some(action.id.clone()),
                id,
                parent,
                started_at_ms,
                kind,
                stage,
                name,
            )
        };
        let steps = vec![
            step(
                "4444444444444444",
                Some("3333333333333333"),
                30,
                StepKind::DbQuery,
                Stage::Data,
                "SELECT",
            ),
            step(
                "5555555555555555",
                Some("ffffffffffffffff"),
                5,
                StepKind::Process,
                Stage::Process,
                "Orphan A",
            ),
            step(
                "7777777777777777",
                Some("1111111111111111"),
                10,
                StepKind::HttpClient,
                Stage::Network,
                "Second child",
            ),
            step(
                "3333333333333333",
                Some("2222222222222222"),
                20,
                StepKind::HttpServer,
                Stage::Backend,
                "Server",
            ),
            step(
                "1111111111111111",
                None,
                0,
                StepKind::UiEvent,
                Stage::Ui,
                "Click",
            ),
            step(
                "6666666666666666",
                None,
                5,
                StepKind::Other,
                Stage::Unknown,
                "Orphan B",
            ),
            step(
                "2222222222222222",
                Some("1111111111111111"),
                10,
                StepKind::HttpClient,
                Stage::Network,
                "GET",
            ),
        ];

        let story = build_story(&action, &steps);
        assert_eq!(story.action, action);
        let ids: Vec<&str> = story
            .steps
            .iter()
            .map(|story_step| story_step.step.id.0.as_str())
            .collect();
        assert_eq!(
            ids,
            vec![
                "1111111111111111",
                "2222222222222222",
                "3333333333333333",
                "4444444444444444",
                "7777777777777777",
                "5555555555555555",
                "6666666666666666",
            ]
        );
        let depths: Vec<u32> = story.steps.iter().map(|step| step.depth).collect();
        assert_eq!(depths, vec![0, 1, 2, 3, 1, 0, 0]);
        let titles: Vec<&str> = story
            .steps
            .iter()
            .map(|story_step| story_step.title.as_str())
            .collect();
        assert_eq!(
            titles,
            vec![
                "Click",
                "GET",
                "Server",
                "SELECT",
                "Second child",
                "Orphan A",
                "Orphan B",
            ]
        );
    }
    #[test]
    fn parse_browser_event_accepts_generic_step_kinds() {
        for (kind, expected) in [
            ("web_socket", StepKind::WebSocket),
            ("navigation", StepKind::Navigation),
            ("console", StepKind::Console),
            ("error", StepKind::Error),
        ] {
            let raw = json!({
                "type": "step",
                "trace_id": "0123456789abcdef0123456789abcdef",
                "span_id": "1111111111111111",
                "kind": kind,
                "name": format!("{kind} step"),
                "started_at_ms": 1,
                "duration_ms": 0,
                "status": "ok",
                "attributes": {},
                "frames": []
            });
            match parse_browser_event(&raw).unwrap() {
                BrowserEvent::Step { kind: actual, .. } => assert_eq!(actual, expected),
                other => panic!("unexpected event: {other:?}"),
            }
        }
    }

    #[test]
    fn assembler_groups_generic_browser_steps_under_one_action() {
        let (_dir, store) = new_store();
        let assembler = ActionAssembler::new(Arc::clone(&store), SessionId::generate());
        let trace = TraceId::parse("0123456789abcdef0123456789abcdef").unwrap();
        let root = SpanId::parse("1111111111111111").unwrap();
        let start = 1_700_000_000_000i64;
        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionStarted {
                trace_id: trace.clone(),
                root_span_id: root.clone(),
                label: "Type into \"Customer name\"".into(),
                trigger: Some("input#customer".into()),
                timestamp_ms: start,
                stack: empty_stack(),
                attributes: serde_json::Value::Null,
            })
            .unwrap();
        let steps = [
            (
                "2222222222222222",
                StepKind::UiEvent,
                "focus \"Customer name\"",
                StepStatus::Unset,
            ),
            (
                "3333333333333333",
                StepKind::UiEvent,
                "input \"Customer name\"",
                StepStatus::Unset,
            ),
            (
                "4444444444444444",
                StepKind::UiEvent,
                "change \"Customer name\"",
                StepStatus::Unset,
            ),
            (
                "5555555555555555",
                StepKind::UiEvent,
                "submit \"Customer form\"",
                StepStatus::Unset,
            ),
            (
                "6666666666666666",
                StepKind::HttpClient,
                "POST /api/customer",
                StepStatus::Ok,
            ),
            (
                "7777777777777777",
                StepKind::Navigation,
                "Navigate to /details",
                StepStatus::Ok,
            ),
            (
                "8888888888888888",
                StepKind::WebSocket,
                "WebSocket open /socket",
                StepStatus::Ok,
            ),
            (
                "9999999999999999",
                StepKind::Console,
                "console.error: fixture",
                StepStatus::Error,
            ),
            (
                "aaaaaaaaaaaaaaaa",
                StepKind::Error,
                "Window error: fixture",
                StepStatus::Error,
            ),
        ];
        for (span, kind, name, status) in steps {
            assembler
                .handle_browser_event(ResolvedBrowserEvent::Step {
                    trace_id: trace.clone(),
                    span_id: SpanId::parse(span).unwrap(),
                    parent_span_id: Some(root.clone()),
                    kind,
                    name: name.into(),
                    started_at_ms: start + 10,
                    duration_ms: 1,
                    status,
                    error: None,
                    attributes: json!({"engine.event": name}),
                    stack: empty_stack(),
                })
                .unwrap();
        }
        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionEnded {
                trace_id: trace.clone(),
                root_span_id: root,
                timestamp_ms: start + 500,
                status: ActionStatus::Completed,
            })
            .unwrap();

        let action_id = store.find_action_by_trace(&trace).unwrap().unwrap();
        let actions = store.list_actions().unwrap();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].label, "Type into \"Customer name\"");
        assert_eq!(actions[0].status, ActionStatus::Completed);
        let stored = store.steps_for_action(&action_id).unwrap();
        let by_kind = |kind: StepKind| {
            stored
                .iter()
                .filter(|step| step.kind == kind)
                .collect::<Vec<_>>()
        };
        assert_eq!(by_kind(StepKind::UiEvent).len(), 5);
        assert_eq!(by_kind(StepKind::HttpClient).len(), 1);
        assert_eq!(by_kind(StepKind::Navigation).len(), 1);
        assert_eq!(by_kind(StepKind::WebSocket).len(), 1);
        assert_eq!(by_kind(StepKind::Console).len(), 1);
        assert_eq!(by_kind(StepKind::Error).len(), 1);
        assert_eq!(by_kind(StepKind::WebSocket)[0].stage, Stage::Network);
        assert_eq!(by_kind(StepKind::Navigation)[0].stage, Stage::Ui);
        assert_eq!(by_kind(StepKind::Console)[0].stage, Stage::Ui);
        assert_eq!(by_kind(StepKind::Error)[0].stage, Stage::Ui);
        assert_eq!(by_kind(StepKind::HttpClient)[0].stage, Stage::Network);
        assert_eq!(by_kind(StepKind::Console)[0].status, StepStatus::Error);
    }

    #[test]
    fn out_of_order_action_end_is_applied_when_the_action_starts() {
        let (_dir, store) = new_store();
        let assembler = ActionAssembler::new(Arc::clone(&store), SessionId::generate());
        let trace = TraceId::parse("0123456789abcdef0123456789abcdef").unwrap();
        let root = SpanId::parse("1111111111111111").unwrap();
        let socket = SpanId::parse("2222222222222222").unwrap();
        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionEnded {
                trace_id: trace.clone(),
                root_span_id: root.clone(),
                timestamp_ms: 2_000,
                status: ActionStatus::Completed,
            })
            .unwrap();
        assembler
            .handle_browser_event(ResolvedBrowserEvent::Step {
                trace_id: trace.clone(),
                span_id: socket.clone(),
                parent_span_id: Some(root.clone()),
                kind: StepKind::WebSocket,
                name: "WebSocket open /socket".into(),
                started_at_ms: 1_500,
                duration_ms: 0,
                status: StepStatus::Ok,
                error: None,
                attributes: json!({}),
                stack: empty_stack(),
            })
            .unwrap();
        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionStarted {
                trace_id: trace.clone(),
                root_span_id: root.clone(),
                label: "Click \"Socket\"".into(),
                trigger: None,
                timestamp_ms: 1_000,
                stack: empty_stack(),
                attributes: serde_json::Value::Null,
            })
            .unwrap();
        let action_id = store.find_action_by_trace(&trace).unwrap().unwrap();
        let action = store.get_action(&action_id).unwrap().unwrap();
        assert_eq!(action.ended_at_ms, Some(2_000));
        assert_eq!(action.status, ActionStatus::Completed);
        let steps = store.steps_for_action(&action_id).unwrap();
        assert_eq!(steps.len(), 2);
        let socket_step = steps.iter().find(|step| step.id == socket).unwrap();
        assert_eq!(socket_step.action_id, Some(action_id.clone()));
        let root_step = steps.iter().find(|step| step.id == root).unwrap();
        assert_eq!(root_step.status, StepStatus::Ok);
        assert_eq!(root_step.duration_ms, 1_000);

        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionEnded {
                trace_id: trace,
                root_span_id: root,
                timestamp_ms: 3_000,
                status: ActionStatus::Failed,
            })
            .unwrap();
        assert_eq!(
            store.get_action(&action_id).unwrap().unwrap().ended_at_ms,
            Some(2_000)
        );
    }

    #[tokio::test]
    async fn console_and_websocket_frames_resolve_through_source_maps() {
        let (_dir, projects) = project(&[("web/src/main.ts", "export function logError() {}\n")]);
        let projects = Arc::new(projects);
        let origin = Url::parse("http://127.0.0.1:5173/").unwrap();
        let script_url = "http://127.0.0.1:5173/assets/app.js";
        let map_url = "http://127.0.0.1:5173/assets/app.js.map";
        let fetcher = Arc::new(FakeFetcher::new(vec![
            (
                script_url.to_owned(),
                "//# sourceMappingURL=app.js.map\n".to_owned(),
            ),
            (map_url.to_owned(), source_map(&["../src/main.ts"], "AAAA")),
        ]));
        let resolver = SourceMapResolver::new(origin, Arc::clone(&projects), fetcher);
        for kind in ["console", "web_socket"] {
            let raw = json!({
                "type": "step",
                "trace_id": "0123456789abcdef0123456789abcdef",
                "span_id": "1111111111111111",
                "kind": kind,
                "name": format!("{kind} frame"),
                "started_at_ms": 1,
                "duration_ms": 0,
                "status": "error",
                "error": "fixture",
                "attributes": {},
                "frames": [{
                    "function": "logError",
                    "url": script_url,
                    "line": 1,
                    "column": 1
                }]
            });
            let event = parse_browser_event(&raw).unwrap();
            let resolved = resolve_browser_event(event, &resolver).await;
            match resolved {
                ResolvedBrowserEvent::Step { stack, .. } => {
                    let best = stack.best_source.expect("best source is absent");
                    assert_eq!(best.path, "web/src/main.ts");
                    assert_eq!(stack.source_resolution, SourceResolution::Mapped);
                }
                other => panic!("unexpected resolved event: {other:?}"),
            }
        }
    }

    #[test]
    fn normalize_otlp_preserves_links_agent_frames_raw_and_masks_sql() {
        let (_dir, projects) = project(&[
            (
                "src/OrderService.java",
                "class OrderService { void loadOrder() {} }\n",
            ),
            (
                "src/OrderController.java",
                "class OrderController { void get() {} }\n",
            ),
        ]);
        let trace = "0123456789abcdef0123456789abcdef";
        let span_id = "1111111111111111";
        let db_span = "2222222222222222";
        let link_trace = "abcdef0123456789abcdef0123456789";
        let link_span = "3333333333333333";
        let frames = json!([
            {
                "function": "get",
                "file": "src/OrderController.java",
                "line": 40,
                "column": 5,
                "module": "orders",
                "isApplication": true
            },
            {
                "function": "invoke",
                "file": "java/lang/reflect/Method.java",
                "line": 1,
                "column": 1,
                "module": "java.base",
                "isApplication": false
            }
        ])
        .to_string();
        let value = json!({
            "resourceSpans": [{
                "resource": {
                    "attributes": [
                        {"key": "service.name", "value": {"stringValue": "orders"}},
                        {"key": "process.pid", "value": {"intValue": "4242"}},
                        {"key": "telemetry.sdk.language", "value": {"stringValue": "java"}},
                        {"key": "engine.adapter.id", "value": {"stringValue": "jvm"}},
                        {"key": "engine.adapter.version", "value": {"stringValue": "0.1.0"}},
                        {"key": "engine.agent.id", "value": {"stringValue": "engine-jvm"}},
                        {"key": "engine.agent.version", "value": {"stringValue": "0.1.0"}}
                    ]
                },
                "scopeSpans": [{
                    "spans": [
                        {
                            "traceId": trace,
                            "spanId": span_id,
                            "name": "OrderService.loadOrder",
                            "kind": 1,
                            "startTimeUnixNano": "1700000000000000000",
                            "endTimeUnixNano": "1700000000005000000",
                            "attributes": [
                                {"key": "engine.span.kind", "value": {"stringValue": "method"}},
                                {"key": "code.filepath", "value": {"stringValue": "src/OrderService.java"}},
                                {"key": "code.lineno", "value": {"intValue": "12"}},
                                {"key": "code.function", "value": {"stringValue": "loadOrder"}},
                                {"key": "engine.frames", "value": {"stringValue": frames}},
                                {"key": "http.request.header.authorization", "value": {"stringValue": "Bearer abcdefghijklmnop"}},
                                {"key": "http.request.header.cookie", "value": {"stringValue": "session=topsecret"}}
                            ],
                            "status": {"code": 2, "message": "boom"},
                            "links": [{
                                "traceId": link_trace,
                                "spanId": link_span,
                                "attributes": [
                                    {"key": "engine.link.reason", "value": {"stringValue": "callback"}}
                                ]
                            }],
                            "events": [{
                                "name": "exception",
                                "attributes": [
                                    {"key": "exception.message", "value": {"stringValue": "boom"}}
                                ]
                            }]
                        },
                        {
                            "traceId": trace,
                            "spanId": db_span,
                            "parentSpanId": span_id,
                            "name": "SELECT orders",
                            "kind": 1,
                            "startTimeUnixNano": "1700000000001000000",
                            "endTimeUnixNano": "1700000000002000000",
                            "attributes": [
                                {"key": "db.system", "value": {"stringValue": "postgresql"}},
                                {"key": "db.statement", "value": {"stringValue": "SELECT * FROM orders WHERE id = 42 AND name = 'Ada'"}}
                            ],
                            "status": {"code": 1}
                        }
                    ]
                }]
            }]
        });
        let steps = normalize_otlp_trace(&value, &projects).unwrap();
        assert_eq!(steps.len(), 2);
        let method = steps
            .iter()
            .find(|step| step.kind == StepKind::Method)
            .unwrap();
        assert_eq!(method.stage, Stage::Backend);
        assert_eq!(method.service.as_deref(), Some("orders"));
        assert_eq!(method.language.as_deref(), Some("java"));
        assert_eq!(method.process_id.as_deref(), Some("4242"));
        let source = method.source.as_ref().unwrap();
        assert_eq!(source.path, "src/OrderService.java");
        assert_eq!(source.start_line, 12);
        assert_eq!(source.symbol.as_deref(), Some("loadOrder"));
        assert_eq!(source.resolution, SourceResolution::Direct);
        let adapter = method.adapter.as_ref().unwrap();
        assert_eq!(adapter.adapter_id, "jvm");
        assert_eq!(adapter.version, "0.1.0");
        assert_eq!(adapter.agent_id.as_deref(), Some("engine-jvm"));
        assert_eq!(method.frames.len(), 2);
        assert_eq!(method.frames[0].module.as_deref(), Some("orders"));
        assert_eq!(method.frames[1].module.as_deref(), Some("java.base"));
        assert!(!method.frames[1].is_application);
        let call_site = method.call_site.as_ref().unwrap();
        assert_eq!(call_site.path, "src/OrderController.java");
        assert_eq!(call_site.start_line, 40);
        assert_eq!(method.links.len(), 1);
        assert_eq!(method.links[0].provenance, LinkProvenance::Related);
        assert_eq!(method.links[0].reason.as_deref(), Some("callback"));
        assert_eq!(
            method.links[0].trace_id,
            TraceId::parse(link_trace).unwrap()
        );
        assert_eq!(method.status, StepStatus::Error);
        assert_eq!(method.error.as_deref(), Some("boom"));
        assert_eq!(
            method.attributes["http.request.header.authorization"],
            "[redacted]"
        );
        assert_eq!(
            method.attributes["http.request.header.cookie"],
            "[redacted]"
        );
        let raw_authorization = method.raw_evidence.as_ref().unwrap().payload["attributes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|attribute| attribute["key"] == "http.request.header.authorization")
            .unwrap();
        assert_eq!(raw_authorization["value"], "[redacted]");
        let raw = method.raw_evidence.as_ref().unwrap();
        assert_eq!(raw.source, "otlp");
        assert_eq!(raw.payload["name"], "OrderService.loadOrder");

        let db = steps
            .iter()
            .find(|step| step.kind == StepKind::DbQuery)
            .unwrap();
        assert_eq!(db.stage, Stage::Data);
        assert_eq!(
            db.attributes["db.statement"],
            "SELECT * FROM orders WHERE id = ? AND name = ?"
        );
        let raw_db = db.raw_evidence.as_ref().unwrap();
        let raw_statement = raw_db.payload["attributes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|attribute| attribute["key"] == "db.statement")
            .unwrap()["value"]["stringValue"]
            .as_str()
            .unwrap();
        assert_eq!(
            raw_statement,
            "SELECT * FROM orders WHERE id = ? AND name = ?"
        );
    }

    #[test]
    fn normalize_otlp_classifies_runtime_kinds_and_handles_external_hosts() {
        let (_dir, projects) =
            project(&[("server.mjs", "export function start() { return true; }\n")]);
        let trace = "0123456789abcdef0123456789abcdef";
        let start = "1700000000000000000";
        let end = "1700000000001000000";
        let span = |id: &str, name: &str, kind: i32, attributes: Value| {
            json!({
                "traceId": trace,
                "spanId": id,
                "name": name,
                "kind": kind,
                "startTimeUnixNano": start,
                "endTimeUnixNano": end,
                "attributes": attributes,
                "status": {"code": 1}
            })
        };
        let value = json!({
            "resourceSpans": [{
                "resource": {"attributes": [{"key": "service.name", "value": {"stringValue": "svc"}}]},
                "scopeSpans": [{
                    "spans": [
                        span("1111111111111111", "GET ext", 3, json!([
                            {"key": "http.request.method", "value": {"stringValue": "GET"}},
                            {"key": "server.address", "value": {"stringValue": "api.example.com"}}
                        ])),
                        span("2222222222222222", "GET local", 3, json!([
                            {"key": "http.request.method", "value": {"stringValue": "GET"}},
                            {"key": "server.address", "value": {"stringValue": "127.0.0.1"}}
                        ])),
                        span("3333333333333333", "GET cache", 1, json!([
                            {"key": "cache.system", "value": {"stringValue": "redis"}}
                        ])),
                        span("4444444444444444", "publish", 1, json!([
                            {"key": "messaging.system", "value": {"stringValue": "kafka"}},
                            {"key": "messaging.operation", "value": {"stringValue": "publish"}}
                        ])),
                        span("5555555555555555", "receive", 1, json!([
                            {"key": "messaging.system", "value": {"stringValue": "kafka"}},
                            {"key": "messaging.operation", "value": {"stringValue": "receive"}}
                        ])),
                        span("6666666666666666", "PutObject", 3, json!([
                            {"key": "cloud.provider", "value": {"stringValue": "aws"}},
                            {"key": "cloud.region", "value": {"stringValue": "eu-north-1"}}
                        ])),
                        span("7777777777777777", "Order exported", 1, json!([
                            {"key": "engine.span.kind", "value": {"stringValue": "log"}}
                        ])),
                        span("8888888888888888", "GET /api", 2, json!([
                            {"key": "http.request.method", "value": {"stringValue": "GET"}},
                            {"key": "url.path", "value": {"stringValue": "/api"}}
                        ]))
                    ]
                }]
            }]
        });
        let steps = normalize_otlp_trace(&value, &projects).unwrap();
        let by_name = |name: &str| {
            steps
                .iter()
                .find(|step| step.name == name)
                .unwrap_or_else(|| panic!("missing step {name}"))
        };
        assert_eq!(
            (by_name("GET ext").kind, by_name("GET ext").stage),
            (StepKind::HttpClient, Stage::External)
        );
        assert_eq!(
            (by_name("GET local").kind, by_name("GET local").stage),
            (StepKind::HttpClient, Stage::Network)
        );
        assert_eq!(
            (by_name("GET cache").kind, by_name("GET cache").stage),
            (StepKind::Cache, Stage::Data)
        );
        assert_eq!(
            (by_name("publish").kind, by_name("publish").stage),
            (StepKind::QueuePublish, Stage::External)
        );
        assert_eq!(
            (by_name("receive").kind, by_name("receive").stage),
            (StepKind::QueueConsume, Stage::External)
        );
        assert_eq!(
            (by_name("PutObject").kind, by_name("PutObject").stage),
            (StepKind::CloudCall, Stage::Cloud)
        );
        assert_eq!(
            (
                by_name("Order exported").kind,
                by_name("Order exported").stage
            ),
            (StepKind::Log, Stage::Unknown)
        );
        assert_eq!(
            (by_name("GET /api").kind, by_name("GET /api").stage),
            (StepKind::HttpServer, Stage::Backend)
        );
    }

    #[test]
    fn normalize_otlp_bounds_raw_evidence() {
        let (_dir, projects) =
            project(&[("server.mjs", "export function start() { return true; }\n")]);
        let value = json!({
            "resourceSpans": [{
                "scopeSpans": [{
                    "spans": [{
                        "traceId": "0123456789abcdef0123456789abcdef",
                        "spanId": "1111111111111111",
                        "name": "big",
                        "kind": 1,
                        "startTimeUnixNano": "1700000000000000000",
                        "endTimeUnixNano": "1700000000001000000",
                        "attributes": [
                            {"key": "note", "value": {"stringValue": "x".repeat(80_000)}}
                        ],
                        "status": {"code": 1}
                    }]
                }]
            }]
        });
        let steps = normalize_otlp_trace(&value, &projects).unwrap();
        let raw = steps[0].raw_evidence.as_ref().unwrap();
        assert!(raw.truncated);
        assert!(raw.serialized_len() <= engine_domain::RAW_EVIDENCE_MAX_BYTES);
    }

    #[test]
    fn sql_literal_masking_is_deterministic_and_keeps_identifiers_and_parameters() {
        assert_eq!(
            mask_sql_literals(
                "SELECT * FROM orders WHERE id = 42 AND name = 'Ada' AND x IN (1, 2.5) AND y = $1"
            ),
            "SELECT * FROM orders WHERE id = ? AND name = ? AND x IN (?, ?) AND y = $1"
        );
        assert_eq!(
            mask_sql_literals("SELECT \"col2\" FROM t2 WHERE t2.id = -7"),
            "SELECT \"col2\" FROM t2 WHERE t2.id = -?"
        );
        assert_eq!(
            mask_sql_literals("SELECT 'it''s' AS value"),
            "SELECT ? AS value"
        );
    }

    fn server_root(
        trace: &str,
        span: &str,
        started_at_ms: i64,
        duration_ms: u64,
        attributes: Value,
    ) -> Step {
        let trace = TraceId::parse(trace).unwrap();
        let mut step = sample_step(
            &trace,
            None,
            span,
            None,
            started_at_ms,
            StepKind::HttpServer,
            Stage::Backend,
            "GET /api/orders/1",
        );
        step.started_at_ms = started_at_ms;
        step.duration_ms = duration_ms;
        step.attributes = attributes;
        step.status = StepStatus::Ok;
        step.service = Some("orders".into());
        step
    }

    fn browser_client(
        assembler: &ActionAssembler,
        trace: &TraceId,
        parent: &SpanId,
        span: &str,
        started_at_ms: i64,
        duration_ms: u64,
    ) {
        assembler
            .handle_browser_event(ResolvedBrowserEvent::Step {
                trace_id: trace.clone(),
                span_id: SpanId::parse(span).unwrap(),
                parent_span_id: Some(parent.clone()),
                kind: StepKind::HttpClient,
                name: "GET /api/orders/1".into(),
                started_at_ms,
                duration_ms,
                status: StepStatus::Ok,
                error: None,
                attributes: json!({
                    "http.request.method": "GET",
                    "url.full": "http://127.0.0.1:8787/api/orders/1",
                    "engine.trace.injected": false
                }),
                stack: empty_stack(),
            })
            .unwrap();
    }

    #[test]
    fn otlp_server_root_becomes_an_inbound_action() {
        let (_dir, store) = new_store();
        let assembler = ActionAssembler::new(Arc::clone(&store), SessionId::generate());
        let trace = "0123456789abcdef0123456789abcdef";
        let root = server_root(
            trace,
            "1111111111111111",
            1_000,
            10,
            json!({
                "http.request.method": "GET",
                "url.path": "/api/orders/1"
            }),
        );
        assembler.handle_otlp_steps(vec![root.clone()]).unwrap();

        let action_id = store
            .find_action_by_trace(&root.trace_id)
            .unwrap()
            .expect("root should create an action");
        let action = store.get_action(&action_id).unwrap().unwrap();
        assert_eq!(action.kind, ActionKind::InboundRequest);
        assert_eq!(action.label, "GET /api/orders/1");
        assert_eq!(action.status, ActionStatus::Completed);
        assert_eq!(action.started_at_ms, 1_000);
        assert_eq!(action.ended_at_ms, Some(1_010));
        assert_eq!(action.duration_ms, Some(10));
        assert_eq!(
            action.root_provenance.as_ref().unwrap().source,
            ActionSource::Otlp
        );
        let steps = store.steps_for_action(&action.id).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].action_id, Some(action_id));

        let other = server_root(
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "2222222222222222",
            2_000,
            5,
            json!({"job": "nightly"}),
        );
        let mut other = other;
        other.kind = StepKind::Other;
        other.stage = Stage::Unknown;
        other.name = "nightly rollup".into();
        assembler.handle_otlp_steps(vec![other.clone()]).unwrap();
        let background_id = store
            .find_action_by_trace(&other.trace_id)
            .unwrap()
            .unwrap();
        let background = store.get_action(&background_id).unwrap().unwrap();
        assert_eq!(background.kind, ActionKind::Background);
        assert_eq!(background.label, "nightly rollup");
        assert_eq!(background.status, ActionStatus::Completed);
        assert_eq!(
            background.root_provenance.as_ref().unwrap().source,
            ActionSource::Otlp
        );
        assert_eq!(store.list_actions().unwrap().len(), 2);
    }

    #[test]
    fn otlp_root_first_then_browser_root_merges_without_duplicate() {
        let (_dir, store) = new_store();
        let assembler = ActionAssembler::new(Arc::clone(&store), SessionId::generate());
        let trace = TraceId::parse("0123456789abcdef0123456789abcdef").unwrap();
        let root = server_root(
            "0123456789abcdef0123456789abcdef",
            "1111111111111111",
            1_010,
            10,
            json!({"http.request.method": "GET", "url.path": "/api/orders/1"}),
        );
        assembler.handle_otlp_steps(vec![root]).unwrap();
        let inbound_id = store.find_action_by_trace(&trace).unwrap().unwrap();
        assert_eq!(
            store.get_action(&inbound_id).unwrap().unwrap().kind,
            ActionKind::InboundRequest
        );

        let ui_root = SpanId::parse("2222222222222222").unwrap();
        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionStarted {
                trace_id: trace.clone(),
                root_span_id: ui_root.clone(),
                label: "Click \"Load order\"".into(),
                trigger: Some("button#load-order".into()),
                timestamp_ms: 1_000,
                stack: mapped_stack(),
                attributes: serde_json::Value::Null,
            })
            .unwrap();
        let action_id = store.find_action_by_trace(&trace).unwrap().unwrap();
        assert_eq!(action_id, inbound_id);
        assert_eq!(store.list_actions().unwrap().len(), 1);
        let action = store.get_action(&action_id).unwrap().unwrap();
        assert_eq!(action.kind, ActionKind::Ui);
        assert_eq!(action.label, "Click \"Load order\"");
        assert_eq!(action.status, ActionStatus::Completed);
        assert!(action.ended_at_ms.is_some());
        assert!(action.duration_ms.is_some());
        assert_eq!(action.started_at_ms, 1_000);
        assert_eq!(
            action.root_provenance.as_ref().unwrap().source,
            ActionSource::Browser
        );
        let steps = store.steps_for_action(&action_id).unwrap();
        assert_eq!(steps.len(), 2);
        assert!(
            steps
                .iter()
                .any(|step| step.id == ui_root && step.kind == StepKind::UiEvent)
        );
        assert!(steps.iter().any(|step| step.kind == StepKind::HttpServer));
        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionEnded {
                trace_id: trace,
                root_span_id: ui_root,
                timestamp_ms: 1_080,
                status: ActionStatus::Completed,
            })
            .unwrap();
        assert_eq!(
            store.get_action(&action_id).unwrap().unwrap().status,
            ActionStatus::Completed
        );
    }

    #[test]
    fn duplicate_otlp_root_delivery_keeps_one_action_and_step() {
        let (_dir, store) = new_store();
        let assembler = ActionAssembler::new(Arc::clone(&store), SessionId::generate());
        let root = server_root(
            "0123456789abcdef0123456789abcdef",
            "1111111111111111",
            1_000,
            10,
            json!({"http.request.method": "GET", "url.path": "/api/orders/1"}),
        );
        assembler.handle_otlp_steps(vec![root.clone()]).unwrap();
        assembler.handle_otlp_steps(vec![root.clone()]).unwrap();
        let action_id = store.find_action_by_trace(&root.trace_id).unwrap().unwrap();
        assert_eq!(store.list_actions().unwrap().len(), 1);
        assert_eq!(store.steps_for_action(&action_id).unwrap().len(), 1);
    }

    #[test]
    fn browser_action_can_group_steps_from_another_trace_with_the_same_root() {
        let (_dir, store) = new_store();
        let assembler = ActionAssembler::new(Arc::clone(&store), SessionId::generate());
        let trace_one = TraceId::parse("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
        let trace_two = TraceId::parse("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb").unwrap();
        let root = SpanId::parse("1111111111111111").unwrap();
        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionStarted {
                trace_id: trace_one.clone(),
                root_span_id: root.clone(),
                label: "Click".into(),
                trigger: None,
                timestamp_ms: 1_000,
                stack: empty_stack(),
                attributes: serde_json::Value::Null,
            })
            .unwrap();
        browser_client(&assembler, &trace_two, &root, "2222222222222222", 1_010, 15);
        let action_id = store.find_action_by_trace(&trace_one).unwrap().unwrap();
        assert_eq!(
            store.find_action_by_trace(&trace_two).unwrap(),
            Some(action_id.clone())
        );
        let action = store.get_action(&action_id).unwrap().unwrap();
        assert_eq!(
            action.root_trace_ids,
            vec![trace_one.clone(), trace_two.clone()]
        );
        let steps = store.steps_for_action(&action_id).unwrap();
        assert_eq!(steps.len(), 2);
        assert!(
            steps
                .iter()
                .any(|step| step.kind == StepKind::HttpClient && step.trace_id == trace_two)
        );
    }

    #[test]
    fn browser_client_without_backend_is_unlinked_and_does_not_invent_a_server() {
        let (_dir, store) = new_store();
        let assembler = ActionAssembler::new(Arc::clone(&store), SessionId::generate());
        let trace = TraceId::parse("0123456789abcdef0123456789abcdef").unwrap();
        let root = SpanId::parse("1111111111111111").unwrap();
        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionStarted {
                trace_id: trace.clone(),
                root_span_id: root.clone(),
                label: "Click".into(),
                trigger: None,
                timestamp_ms: 1_000,
                stack: empty_stack(),
                attributes: serde_json::Value::Null,
            })
            .unwrap();
        browser_client(&assembler, &trace, &root, "2222222222222222", 1_010, 20);
        let action_id = store.find_action_by_trace(&trace).unwrap().unwrap();
        let steps = store.steps_for_action(&action_id).unwrap();
        assert_eq!(steps.len(), 2);
        assert!(steps.iter().all(|step| step.kind != StepKind::HttpServer));
        let client = steps
            .iter()
            .find(|step| step.kind == StepKind::HttpClient)
            .unwrap();
        assert!(client.links.is_empty());
    }

    #[test]
    fn unique_otlp_match_creates_an_inferred_link_without_attaching_the_server() {
        let (_dir, store) = new_store();
        let assembler = ActionAssembler::new(Arc::clone(&store), SessionId::generate());
        let browser_trace = TraceId::parse("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
        let server_trace = TraceId::parse("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb").unwrap();
        let root = SpanId::parse("1111111111111111").unwrap();
        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionStarted {
                trace_id: browser_trace.clone(),
                root_span_id: root.clone(),
                label: "Click".into(),
                trigger: None,
                timestamp_ms: 1_000,
                stack: empty_stack(),
                attributes: serde_json::Value::Null,
            })
            .unwrap();
        browser_client(
            &assembler,
            &browser_trace,
            &root,
            "2222222222222222",
            1_010,
            20,
        );
        let server = server_root(
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "3333333333333333",
            1_015,
            10,
            json!({"http.request.method": "GET", "url.path": "/api/orders/1"}),
        );
        assembler.handle_otlp_steps(vec![server.clone()]).unwrap();

        let browser_action_id = store.find_action_by_trace(&browser_trace).unwrap().unwrap();
        let server_action_id = store.find_action_by_trace(&server_trace).unwrap().unwrap();
        assert_ne!(browser_action_id, server_action_id);
        let browser_steps = store.steps_for_action(&browser_action_id).unwrap();
        let client = browser_steps
            .iter()
            .find(|step| step.kind == StepKind::HttpClient)
            .unwrap();
        assert_eq!(client.links.len(), 1);
        let link = &client.links[0];
        assert_eq!(link.provenance, LinkProvenance::Inferred);
        assert_eq!(link.trace_id, server_trace);
        assert_eq!(link.span_id, server.id);
        assert_eq!(link.confidence, Some(0.6));
        assert!(
            link.reason
                .as_deref()
                .is_some_and(|reason| reason.contains("unique OTLP HTTP server"))
        );
        let server_steps = store.steps_for_action(&server_action_id).unwrap();
        assert_eq!(server_steps.len(), 1);
        assert_eq!(server_steps[0].id, server.id);
        assert_eq!(
            store.get_action(&server_action_id).unwrap().unwrap().kind,
            ActionKind::InboundRequest
        );
    }

    #[test]
    fn ambiguous_otlp_matches_create_no_inferred_link() {
        let (_dir, store) = new_store();
        let assembler = ActionAssembler::new(Arc::clone(&store), SessionId::generate());
        let browser_trace = TraceId::parse("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
        let root = SpanId::parse("1111111111111111").unwrap();
        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionStarted {
                trace_id: browser_trace.clone(),
                root_span_id: root.clone(),
                label: "Click".into(),
                trigger: None,
                timestamp_ms: 1_000,
                stack: empty_stack(),
                attributes: serde_json::Value::Null,
            })
            .unwrap();
        browser_client(
            &assembler,
            &browser_trace,
            &root,
            "2222222222222222",
            1_010,
            20,
        );
        let attributes = json!({"http.request.method": "GET", "url.path": "/api/orders/1"});
        assembler
            .handle_otlp_steps(vec![
                server_root(
                    "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                    "3333333333333333",
                    1_015,
                    10,
                    attributes.clone(),
                ),
                server_root(
                    "cccccccccccccccccccccccccccccccc",
                    "4444444444444444",
                    1_018,
                    10,
                    attributes,
                ),
            ])
            .unwrap();
        let browser_action_id = store.find_action_by_trace(&browser_trace).unwrap().unwrap();
        let browser_steps = store.steps_for_action(&browser_action_id).unwrap();
        let client = browser_steps
            .iter()
            .find(|step| step.kind == StepKind::HttpClient)
            .unwrap();
        assert!(client.links.is_empty());
    }

    #[test]
    fn same_trace_backend_prevents_inferred_linking() {
        let (_dir, store) = new_store();
        let assembler = ActionAssembler::new(Arc::clone(&store), SessionId::generate());
        let trace = TraceId::parse("0123456789abcdef0123456789abcdef").unwrap();
        let root = SpanId::parse("1111111111111111").unwrap();
        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionStarted {
                trace_id: trace.clone(),
                root_span_id: root.clone(),
                label: "Click".into(),
                trigger: None,
                timestamp_ms: 1_000,
                stack: empty_stack(),
                attributes: serde_json::Value::Null,
            })
            .unwrap();
        browser_client(&assembler, &trace, &root, "2222222222222222", 1_010, 20);
        let mut server = sample_step(
            &trace,
            None,
            "3333333333333333",
            Some("2222222222222222"),
            1_015,
            StepKind::HttpServer,
            Stage::Backend,
            "GET /api/orders/1",
        );
        server.attributes = json!({"http.request.method": "GET", "url.path": "/api/orders/1"});
        assembler.handle_otlp_steps(vec![server]).unwrap();
        let action_id = store.find_action_by_trace(&trace).unwrap().unwrap();
        let steps = store.steps_for_action(&action_id).unwrap();
        let client = steps
            .iter()
            .find(|step| step.kind == StepKind::HttpClient)
            .unwrap();
        assert!(client.links.is_empty());
    }

    #[test]
    fn story_titles_and_depths_inbound_http_method_db_and_external() {
        let trace = TraceId::parse("0123456789abcdef0123456789abcdef").unwrap();
        let action = Action {
            id: ActionId::generate(),
            session_id: SessionId::generate(),
            kind: ActionKind::InboundRequest,
            label: "GET /api/orders/1".into(),
            trigger: None,
            root_trace_ids: vec![trace.clone()],
            started_at_ms: 1_000,
            ended_at_ms: Some(1_100),
            duration_ms: Some(100),
            status: ActionStatus::Completed,
            source_refs: Vec::new(),
            root_provenance: None,
        };
        let server = sample_step(
            &trace,
            Some(action.id.clone()),
            "1111111111111111",
            None,
            1_000,
            StepKind::HttpServer,
            Stage::Backend,
            "GET /api/orders/1",
        );
        let method = sample_step(
            &trace,
            Some(action.id.clone()),
            "2222222222222222",
            Some("1111111111111111"),
            1_010,
            StepKind::Method,
            Stage::Backend,
            "OrderController.get",
        );
        let db = sample_step(
            &trace,
            Some(action.id.clone()),
            "3333333333333333",
            Some("2222222222222222"),
            1_020,
            StepKind::DbQuery,
            Stage::Data,
            "SELECT orders",
        );
        let external = sample_step(
            &trace,
            Some(action.id.clone()),
            "4444444444444444",
            Some("2222222222222222"),
            1_030,
            StepKind::HttpClient,
            Stage::External,
            "GET https://api.example.com/rates",
        );
        let story = build_story(
            &action,
            &[external.clone(), db.clone(), method.clone(), server.clone()],
        );
        let summary: Vec<(&str, u32)> = story
            .steps
            .iter()
            .map(|step| (step.title.as_str(), step.depth))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("GET /api/orders/1", 0),
                ("OrderController.get", 1),
                ("SELECT orders", 2),
                ("GET https://api.example.com/rates", 2),
            ]
        );
    }

    #[test]
    fn normalize_otlp_links_source_and_call_site_to_enclosing_ucm_nodes() {
        let (_dir, projects) = project(&[
            (
                "src/OrderService.java",
                "class OrderService {\n    void loadOrder() {\n        int total = 42;\n    }\n}\n",
            ),
            (
                "src/OrderController.java",
                "class OrderController {\n    void get() {\n        service.loadOrder();\n    }\n}\n",
            ),
        ]);
        let frames = json!([{
            "function": "get",
            "file": "src/OrderController.java",
            "line": 3,
            "column": 5,
            "module": "orders",
            "isApplication": true
        }])
        .to_string();
        let value = json!({
            "resourceSpans": [{
                "scopeSpans": [{
                    "spans": [{
                        "traceId": "0123456789abcdef0123456789abcdef",
                        "spanId": "1111111111111111",
                        "name": "OrderService.loadOrder",
                        "kind": 1,
                        "startTimeUnixNano": "1700000000000000000",
                        "endTimeUnixNano": "1700000000005000000",
                        "attributes": [
                            {"key": "engine.span.kind", "value": {"stringValue": "method"}},
                            {"key": "code.filepath", "value": {"stringValue": "src/OrderService.java"}},
                            {"key": "code.lineno", "value": {"intValue": "3"}},
                            {"key": "code.function", "value": {"stringValue": "loadOrder"}},
                            {"key": "engine.frames", "value": {"stringValue": frames}}
                        ],
                        "status": {"code": 1}
                    }]
                }]
            }]
        });
        let steps = normalize_otlp_trace(&value, &projects).unwrap();
        let step = &steps[0];
        let source = step.source.as_ref().unwrap();
        let source_node_id = source.ucm_node_id.as_ref().expect("source UCM node");
        let source_node = projects
            .ucm
            .nodes
            .iter()
            .find(|node| &node.id.0 == source_node_id)
            .expect("linked source node exists");
        assert_eq!(source_node.file, "src/OrderService.java");
        assert!(source_node.start_line <= 3 && 3 <= source_node.end_line);
        let call_site = step.call_site.as_ref().expect("call-site source");
        let call_node_id = call_site.ucm_node_id.as_ref().expect("call-site UCM node");
        let call_node = projects
            .ucm
            .nodes
            .iter()
            .find(|node| &node.id.0 == call_node_id)
            .expect("linked call-site node exists");
        assert_eq!(call_node.file, "src/OrderController.java");
        assert!(call_node.start_line <= 3 && 3 <= call_node.end_line);
    }

    #[test]
    fn browser_values_are_captured_only_when_enabled_and_redacted() {
        let (_dir, store) = new_store();
        let values_mode = Arc::new(AtomicBool::new(true));
        let session_id = SessionId::generate();
        let assembler = ActionAssembler::with_values_mode(
            Arc::clone(&store),
            session_id,
            Arc::clone(&values_mode),
        );
        let trace = TraceId::parse("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
        let root = SpanId::parse("1111111111111111").unwrap();
        let fetch = SpanId::parse("2222222222222222").unwrap();
        assembler
            .handle_browser_event(ResolvedBrowserEvent::ActionStarted {
                trace_id: trace.clone(),
                root_span_id: root.clone(),
                label: "Click".into(),
                trigger: None,
                timestamp_ms: 1_000,
                stack: empty_stack(),
                attributes: serde_json::Value::Null,
            })
            .unwrap();
        assembler
            .handle_browser_event(ResolvedBrowserEvent::Step {
                trace_id: trace.clone(),
                span_id: fetch.clone(),
                parent_span_id: Some(root.clone()),
                kind: StepKind::HttpClient,
                name: "POST /api/login?token=abc123".into(),
                started_at_ms: 1_010,
                duration_ms: 20,
                status: StepStatus::Ok,
                error: None,
                attributes: json!({
                    "http.request.method": "POST",
                    "url.full": "http://127.0.0.1:8787/api/login?token=abc123"
                }),
                stack: empty_stack(),
            })
            .unwrap();
        assembler
            .handle_browser_event(ResolvedBrowserEvent::Values {
                trace_id: trace.clone(),
                span_id: fetch.clone(),
                values: vec![
                    BrowserValue {
                        label: Some("request body".into()),
                        media_type: Some("application/json".into()),
                        content: Some(
                            r#"{"password":"hunter2","note":"Bearer abcdefghijklmnop"}"#.into(),
                        ),
                        size: None,
                        truncated: false,
                        binary: false,
                    },
                    BrowserValue {
                        label: Some("response body".into()),
                        media_type: Some("application/json".into()),
                        content: Some(r#"{"token":"abc123","ok":true}"#.into()),
                        size: None,
                        truncated: false,
                        binary: false,
                    },
                    BrowserValue {
                        label: Some("screenshot".into()),
                        media_type: Some("image/png".into()),
                        content: None,
                        size: Some(4096),
                        truncated: false,
                        binary: true,
                    },
                    BrowserValue {
                        label: Some("oversized".into()),
                        media_type: Some("text/plain".into()),
                        content: Some("x".repeat(9_000)),
                        size: Some(9_000),
                        truncated: false,
                        binary: false,
                    },
                ],
            })
            .unwrap();

        let step = store.find_step(&trace, &fetch).unwrap().unwrap();
        assert_eq!(step.values.len(), 4);
        assert_eq!(step.name, "POST /api/login?token=[redacted]");
        assert_eq!(
            step.attributes["url.full"],
            "http://127.0.0.1:8787/api/login?token=[redacted]"
        );
        let request = step
            .values
            .iter()
            .find(|value| value.label.as_deref() == Some("request body"))
            .unwrap();
        assert_eq!(request.redaction, RedactionState::Redacted);
        let payload = store.load_payload(&request.hash).unwrap().unwrap();
        let content = String::from_utf8(payload.content.clone()).unwrap();
        assert!(!content.contains("hunter2"), "{content}");
        assert!(!content.contains("abcdefghijklmnop"), "{content}");
        assert!(content.contains("[redacted]"), "{content}");
        let binary = step.values.iter().find(|value| value.binary).unwrap();
        assert_eq!(binary.hash.len(), 64);
        assert!(
            binary
                .hash
                .chars()
                .all(|character| character.is_ascii_hexdigit())
        );
        assert!(store.load_payload(&binary.hash).unwrap().is_none());
        assert_eq!(binary.size, 4096);
        assert_eq!(binary.media_type.as_deref(), Some("image/png"));
        let oversized = step
            .values
            .iter()
            .find(|value| value.label.as_deref() == Some("oversized"))
            .unwrap();
        assert!(oversized.truncated);
        let oversized_payload = store.load_payload(&oversized.hash).unwrap().unwrap();
        assert!(oversized_payload.truncated);
        assert!(oversized_payload.content.len() <= 8192);

        values_mode.store(false, Ordering::SeqCst);
        let second = SpanId::parse("3333333333333333").unwrap();
        assembler
            .handle_browser_event(ResolvedBrowserEvent::Step {
                trace_id: trace.clone(),
                span_id: second.clone(),
                parent_span_id: Some(root),
                kind: StepKind::HttpClient,
                name: "POST /api/after".into(),
                started_at_ms: 1_020,
                duration_ms: 5,
                status: StepStatus::Ok,
                error: None,
                attributes: json!({"http.request.method": "POST"}),
                stack: empty_stack(),
            })
            .unwrap();
        assembler
            .handle_browser_event(ResolvedBrowserEvent::Values {
                trace_id: trace.clone(),
                span_id: second.clone(),
                values: vec![BrowserValue {
                    label: Some("request body".into()),
                    media_type: Some("text/plain".into()),
                    content: Some("after shutdown".into()),
                    size: None,
                    truncated: false,
                    binary: false,
                }],
            })
            .unwrap();
        let after = store.find_step(&trace, &second).unwrap().unwrap();
        assert!(after.values.is_empty());
    }

    #[test]
    fn otlp_sql_parameters_are_captured_only_in_values_mode() {
        let (_dir, store) = new_store();
        let values_mode = Arc::new(AtomicBool::new(true));
        let assembler = ActionAssembler::with_values_mode(
            Arc::clone(&store),
            SessionId::generate(),
            Arc::clone(&values_mode),
        );
        let trace = TraceId::parse("cccccccccccccccccccccccccccccccc").unwrap();
        let mut step = sample_step(
            &trace,
            None,
            "1111111111111111",
            None,
            1_000,
            StepKind::DbQuery,
            Stage::Data,
            "SELECT orders",
        );
        step.attributes = json!({
            "db.system": "sqlite",
            "db.statement": "SELECT * FROM orders WHERE id = 42",
            "db.query.parameter.id": "42",
            "db.query.parameter.name": "Ada"
        });
        assembler.handle_otlp_steps(vec![step.clone()]).unwrap();
        let stored = store.find_step(&trace, &step.id).unwrap().unwrap();
        assert_eq!(stored.values.len(), 2);
        assert!(
            stored
                .values
                .iter()
                .any(|value| value.label.as_deref() == Some("db.query.parameter.id"))
        );
        assert!(
            stored
                .values
                .iter()
                .any(|value| value.label.as_deref() == Some("db.query.parameter.name"))
        );
        assert_eq!(
            stored.attributes["db.statement"],
            "SELECT * FROM orders WHERE id = ?"
        );

        values_mode.store(false, Ordering::SeqCst);
        let trace_two = TraceId::parse("dddddddddddddddddddddddddddddddd").unwrap();
        let mut second = sample_step(
            &trace_two,
            None,
            "2222222222222222",
            None,
            2_000,
            StepKind::DbQuery,
            Stage::Data,
            "SELECT orders",
        );
        second.attributes = json!({
            "db.system": "sqlite",
            "db.query.parameter.id": "7"
        });
        assembler.handle_otlp_steps(vec![second.clone()]).unwrap();
        let stored = store.find_step(&trace_two, &second.id).unwrap().unwrap();
        assert!(stored.values.is_empty());
    }
}
