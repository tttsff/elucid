use engine_adapter_api::{
    BrowserAdapter, BrowserDetection, BrowserScript, DetectionContext, MapContext, MapOutcome,
};
use engine_domain::{AdapterProvenance, SourceRef, SourceResolution, Step, StepKind};
use engine_ucm::UcmNodeKind;
use serde_json::Value;
use std::fs;

const ADAPTER_ID: &str = "react";
const ADAPTER_VERSION: &str = "0.1.0";

/// Optional React mapping. The browser script reports the nearest component
/// stack and handler name; this adapter turns an unambiguous handler name into
/// an inferred source reference and never changes component behavior.
#[derive(Debug, Clone, Default)]
pub struct ReactAdapter;

impl ReactAdapter {
    pub fn new() -> Self {
        Self
    }
}

fn attribute<'a>(step: &'a Step, key: &str) -> Option<&'a str> {
    step.attributes.get(key).and_then(Value::as_str)
}

fn looks_generated(path: &str) -> bool {
    path.contains("node_modules/")
        || path.starts_with("dist/")
        || path.starts_with("build/")
        || path.contains("/target/")
        || path.starts_with("src/main/resources/static/")
        || path.ends_with(".min.js")
}

impl BrowserAdapter for ReactAdapter {
    fn id(&self) -> &'static str {
        ADAPTER_ID
    }

    fn version(&self) -> &'static str {
        ADAPTER_VERSION
    }

    fn detect(&self, context: &DetectionContext<'_>) -> Option<BrowserDetection> {
        let mut candidates = context
            .files
            .files
            .iter()
            .map(|file| file.relative_path.as_str())
            .filter(|path| {
                (path == &"package.json" || path.ends_with("/package.json"))
                    && !path.contains("node_modules/")
            })
            .map(str::to_owned)
            .collect::<Vec<_>>();
        candidates.sort();
        for path in candidates {
            let Ok(text) = fs::read_to_string(context.root.join(&path)) else {
                continue;
            };
            let Ok(package) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let has_dependency = |name: &str| {
                package
                    .get("dependencies")
                    .and_then(Value::as_object)
                    .is_some_and(|dependencies| dependencies.contains_key(name))
                    || package
                        .get("devDependencies")
                        .and_then(Value::as_object)
                        .is_some_and(|dependencies| dependencies.contains_key(name))
            };
            if !has_dependency("react") || !has_dependency("react-dom") {
                continue;
            }
            return Some(BrowserDetection {
                adapter_id: ADAPTER_ID.to_owned(),
                evidence: vec![engine_launch::PlanEvidence {
                    path,
                    line: None,
                    summary: "React and react-dom dependencies".to_owned(),
                }],
            });
        }
        None
    }

    fn script(&self) -> BrowserScript {
        BrowserScript {
            id: ADAPTER_ID.to_owned(),
            version: ADAPTER_VERSION.to_owned(),
            source: include_str!("../../../agents/browser/react.js"),
        }
    }

    fn map(&self, step: &mut Step, context: &MapContext<'_>) -> MapOutcome {
        if step.kind != StepKind::UiEvent {
            return MapOutcome::default();
        }
        let handler = attribute(step, "react.handler").map(str::to_owned);
        let component = attribute(step, "react.component").map(str::to_owned);
        if handler.is_none() && component.is_none() {
            return MapOutcome::default();
        }
        let mut changed = false;
        let mut inferred = false;
        if step.adapter.is_none() {
            step.adapter = Some(AdapterProvenance {
                adapter_id: ADAPTER_ID.to_owned(),
                version: ADAPTER_VERSION.to_owned(),
                agent_id: None,
                agent_version: None,
            });
            changed = true;
        }
        if let Some(handler) = handler {
            let mut matches: Vec<_> = context
                .files
                .ucm
                .nodes
                .iter()
                .filter(|node| {
                    matches!(node.kind, UcmNodeKind::Function | UcmNodeKind::Method)
                        && node.name == handler
                })
                .collect();
            if matches.len() > 1 {
                matches.retain(|node| !looks_generated(&node.file));
            }
            if matches.len() == 1 {
                let node = matches[0];
                let file_hash = context
                    .files
                    .find_exact(&node.file)
                    .and_then(|file| file.file_hash.clone());
                step.source = Some(SourceRef {
                    path: node.file.clone(),
                    start_line: node.start_line,
                    start_column: node.start_column,
                    end_line: Some(node.end_line),
                    end_column: Some(node.end_column),
                    symbol: node
                        .qualified_name
                        .clone()
                        .or_else(|| Some(node.name.clone())),
                    language: Some(node.language.clone()),
                    resolution: SourceResolution::Inferred,
                    resolved_by: Some(ADAPTER_ID.to_owned()),
                    file_hash,
                    ucm_node_id: Some(node.id.0.clone()),
                });
                step.source_resolution = SourceResolution::Inferred;
                changed = true;
                inferred = true;
            }
        }
        MapOutcome { changed, inferred }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_adapter_api::DetectionContext;
    use engine_code::load_project;
    use engine_domain::{SessionId, SpanId, StepKind, StepStatus, TraceId};
    use serde_json::json;
    use std::fs;
    use tempfile::tempdir;

    fn project() -> tempfile::TempDir {
        let dir = tempdir().unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{"dependencies":{"react":"19.0.0","react-dom":"19.0.0"}}"#,
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::write(
            dir.path().join("src/App.tsx"),
            "export function App() {\n  async function loadOrders() { return fetch('/api/orders'); }\n  return <button onClick={loadOrders}>Load</button>;\n}\n",
        )
        .unwrap();
        dir
    }

    fn ui_step(attributes: Value) -> Step {
        Step {
            id: SpanId::parse("1111111111111111").unwrap(),
            trace_id: TraceId::parse("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap(),
            action_id: None,
            parent_id: None,
            kind: StepKind::UiEvent,
            stage: engine_domain::Stage::Ui,
            name: "Click \"Load\"".to_owned(),
            service: None,
            status: StepStatus::Unset,
            error: None,
            started_at_ms: 1,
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

    #[test]
    fn detects_react_and_exposes_its_script() {
        let dir = project();
        let files = load_project(dir.path()).unwrap();
        let adapter = ReactAdapter::new();
        let detection = adapter
            .detect(&DetectionContext {
                root: dir.path(),
                files: &files,
            })
            .expect("react should be detected");
        assert_eq!(detection.adapter_id, "react");
        let script = adapter.script();
        assert_eq!(script.id, "react");
        assert!(script.source.contains("__ENGINE_RECORDER_ADAPTERS__"));
        assert!(script.source.contains("__reactFiber$"));
    }

    #[test]
    fn maps_the_handler_to_a_unique_inferred_source() {
        let dir = project();
        let files = load_project(dir.path()).unwrap();
        let adapter = ReactAdapter::new();
        let mut mapped = ui_step(json!({
            "ui.target": "button#load",
            "react.component": "App",
            "react.handler": "loadOrders",
            "react.stack": "App"
        }));
        let outcome = adapter.map(
            &mut mapped,
            &MapContext {
                root: dir.path(),
                files: &files,
            },
        );
        assert!(outcome.changed);
        assert!(outcome.inferred);
        assert_eq!(mapped.adapter.unwrap().adapter_id, "react");
        assert_eq!(mapped.source_resolution, SourceResolution::Inferred);
        let source = mapped.source.expect("handler source");
        assert_eq!(source.path, "src/App.tsx");
        assert!(
            source
                .symbol
                .as_deref()
                .is_some_and(|symbol| symbol.ends_with("loadOrders"))
        );
        assert_eq!(source.resolution, SourceResolution::Inferred);
        assert!(source.ucm_node_id.is_some());
    }

    #[test]
    fn ambiguous_or_missing_handlers_do_not_invent_a_source() {
        let dir = project();
        let files = load_project(dir.path()).unwrap();
        let adapter = ReactAdapter::new();
        let mut mapped =
            ui_step(json!({"react.component": "App", "react.handler": "unknownHandler"}));
        let outcome = adapter.map(
            &mut mapped,
            &MapContext {
                root: dir.path(),
                files: &files,
            },
        );
        assert!(outcome.changed);
        assert!(!outcome.inferred);
        assert!(mapped.source.is_none());
        assert_eq!(mapped.source_resolution, SourceResolution::Unknown);
        let _ = SessionId::generate();
    }
}
