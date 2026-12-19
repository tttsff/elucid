use crate::ids::{ActionId, SessionId, SpanId, TraceId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    Ui,
    InboundRequest,
    Command,
    Background,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionStatus {
    Running,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    UiEvent,
    HttpClient,
    HttpServer,
    Method,
    DbQuery,
    Process,
    WebSocket,
    Navigation,
    Console,
    Error,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Ui,
    Network,
    Backend,
    Data,
    External,
    Process,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Unset,
    Ok,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceResolution {
    Direct,
    Mapped,
    Inferred,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceRef {
    pub path: String,
    pub start_line: u32,
    pub start_column: u32,
    pub end_line: Option<u32>,
    pub end_column: Option<u32>,
    pub symbol: Option<String>,
    pub language: Option<String>,
    pub resolution: SourceResolution,
    pub resolved_by: Option<String>,
    pub file_hash: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    pub function: Option<String>,
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub is_application: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Action {
    pub id: ActionId,
    pub session_id: SessionId,
    pub kind: ActionKind,
    pub label: String,
    pub trigger: Option<String>,
    pub root_trace_ids: Vec<TraceId>,
    pub started_at_ms: i64,
    pub ended_at_ms: Option<i64>,
    pub duration_ms: Option<u64>,
    pub status: ActionStatus,
    pub source_refs: Vec<SourceRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub id: SpanId,
    pub trace_id: TraceId,
    pub action_id: Option<ActionId>,
    pub parent_id: Option<SpanId>,
    pub kind: StepKind,
    pub stage: Stage,
    pub name: String,
    pub service: Option<String>,
    pub status: StepStatus,
    pub error: Option<String>,
    pub started_at_ms: i64,
    pub duration_ms: u64,
    pub attributes: Value,
    pub source: Option<SourceRef>,
    pub source_resolution: SourceResolution,
    pub call_site: Option<SourceRef>,
    pub frames: Vec<Frame>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Story {
    pub action: Action,
    pub steps: Vec<StoryStep>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryStep {
    pub step: Step,
    pub title: String,
    pub depth: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn action_and_step_use_camel_case_and_snake_case() {
        let trace: TraceId = "0123456789abcdef0123456789abcdef".parse().unwrap();
        let action = Action {
            id: ActionId::generate(),
            session_id: SessionId::generate(),
            kind: ActionKind::Ui,
            label: "Click \"Load order\"".into(),
            trigger: Some("button#load-order".into()),
            root_trace_ids: vec![trace.clone()],
            started_at_ms: 1_800_000_000_000,
            ended_at_ms: None,
            duration_ms: None,
            status: ActionStatus::Running,
            source_refs: vec![],
        };

        let action_json = serde_json::to_value(&action).unwrap();
        assert!(action_json.get("sessionId").is_some());
        assert!(action_json.get("rootTraceIds").is_some());
        assert_eq!(action_json["kind"].as_str(), Some("ui"));
        let roundtrip: Action = serde_json::from_value(action_json).unwrap();
        assert_eq!(roundtrip, action);

        let source = SourceRef {
            path: "web/src/App.tsx".into(),
            start_line: 14,
            start_column: 5,
            end_line: None,
            end_column: None,
            symbol: None,
            language: Some("tsx".into()),
            resolution: SourceResolution::Mapped,
            resolved_by: Some("sourcemap".into()),
            file_hash: None,
        };
        let step = Step {
            id: "0123456789abcdef".parse().unwrap(),
            trace_id: trace,
            action_id: Some(action.id.clone()),
            parent_id: None,
            kind: StepKind::HttpClient,
            stage: Stage::Network,
            name: "GET /api/orders/1".into(),
            service: Some("browser".into()),
            status: StepStatus::Ok,
            error: None,
            started_at_ms: 1_800_000_000_100,
            duration_ms: 12,
            attributes: json!({"http.method": "GET"}),
            source: None,
            source_resolution: SourceResolution::Mapped,
            call_site: Some(source.clone()),
            frames: vec![Frame {
                function: Some("loadOrder".into()),
                file: "web/src/App.tsx".into(),
                line: 14,
                column: 5,
                is_application: true,
            }],
        };

        let step_json = serde_json::to_value(&step).unwrap();
        assert!(step_json.get("sourceResolution").is_some());
        assert_eq!(step_json["kind"].as_str(), Some("http_client"));
        assert_eq!(step_json["sourceResolution"].as_str(), Some("mapped"));
        let roundtrip: Step = serde_json::from_value(step_json).unwrap();
        assert_eq!(roundtrip, step);
    }
}
