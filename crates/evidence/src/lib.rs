mod browser_event;
mod normalize;
mod sourcemaps;

use engine_domain::IdError;
use thiserror::Error;

pub use browser_event::{
    BrowserEvent, RawFrame, ResolvedBrowserEvent, ResolvedStack, parse_browser_event,
    resolve_browser_event,
};
pub use normalize::normalize_otlp_trace;
pub use sourcemaps::{ReqwestFetcher, ScriptFetcher, SourceMapResolver};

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
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use engine_code::{ProjectFiles, load_project};
    use engine_domain::{
        ActionStatus, SourceResolution, SpanId, Stage, StepKind, StepStatus, TraceId,
    };
    use serde_json::json;
    use std::collections::HashMap;
    use std::fs;
    use std::io::{Read, Write};
    use std::net::TcpListener;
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
        let file_hash = projects.find_exact("server.mjs").unwrap().file_hash.clone();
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
        let expected_hash = &projects.find_exact("web/src/App.tsx").unwrap().file_hash;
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
}
