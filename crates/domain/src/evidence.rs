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
    Cache,
    QueuePublish,
    QueueConsume,
    CloudCall,
    Log,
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
    Cloud,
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
    #[serde(default)]
    pub ucm_node_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    pub function: Option<String>,
    pub file: String,
    pub line: u32,
    pub column: u32,
    #[serde(default)]
    pub module: Option<String>,
    pub is_application: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepLink {
    pub trace_id: TraceId,
    pub span_id: SpanId,
    pub provenance: LinkProvenance,
    pub reason: Option<String>,
    pub confidence: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkProvenance {
    Propagated,
    Inferred,
    Related,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdapterProvenance {
    pub adapter_id: String,
    pub version: String,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub agent_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawEvidence {
    pub source: String,
    pub received_at_ms: i64,
    #[serde(default)]
    pub payload: Value,
    #[serde(default)]
    pub truncated: bool,
}

pub const RAW_EVIDENCE_MAX_BYTES: usize = 32 * 1024;

impl RawEvidence {
    /// Build raw evidence that is guaranteed to stay within the stored bound.
    /// The payload is kept intact when it fits; otherwise a bounded textual
    /// preview is stored and the truncation is marked explicitly.
    pub fn bounded(source: impl Into<String>, received_at_ms: i64, payload: Value) -> Self {
        let mut source = source.into();
        let mut source_truncated = false;
        if source.len() > 64 {
            let mut end = 64;
            while end > 0 && !source.is_char_boundary(end) {
                end -= 1;
            }
            source.truncate(end);
            source.push('…');
            source_truncated = true;
        }
        let mut candidate = Self {
            source,
            received_at_ms,
            payload,
            truncated: source_truncated,
        };
        if candidate.serialized_len() <= RAW_EVIDENCE_MAX_BYTES {
            return candidate;
        }
        let preview = serde_json::to_string(&candidate.payload).unwrap_or_default();
        let mut budget = RAW_EVIDENCE_MAX_BYTES / 2;
        loop {
            let mut end = budget.min(preview.len());
            while end > 0 && !preview.is_char_boundary(end) {
                end -= 1;
            }
            let mut truncated = preview[..end].to_owned();
            truncated.push_str("\n…[truncated]");
            candidate.payload = Value::String(truncated);
            candidate.truncated = true;
            if candidate.serialized_len() <= RAW_EVIDENCE_MAX_BYTES {
                return candidate;
            }
            if budget == 0 {
                // Even the wrapper can exceed the bound with an enormous source;
                // drop the payload rather than emit an unbounded record.
                candidate.payload = Value::String("\n…[truncated]".to_owned());
                return candidate;
            }
            budget /= 2;
        }
    }

    pub fn serialized_len(&self) -> usize {
        serde_json::to_vec(self)
            .map(|value| value.len())
            .unwrap_or(usize::MAX)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValueRef {
    pub hash: String,
    #[serde(default)]
    pub media_type: Option<String>,
    pub size: u64,
    #[serde(default)]
    pub truncated: bool,
    pub redaction: RedactionState,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub binary: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RedactionState {
    Clean,
    Redacted,
    Partial,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Payload {
    pub hash: String,
    pub media_type: Option<String>,
    pub content: Vec<u8>,
    pub truncated: bool,
    pub redaction: RedactionState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionSource {
    Browser,
    Otlp,
    Command,
    Engine,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionProvenance {
    pub source: ActionSource,
    pub adapter: Option<AdapterProvenance>,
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
    #[serde(default)]
    pub root_provenance: Option<ActionProvenance>,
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
    #[serde(default)]
    pub links: Vec<StepLink>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub process_id: Option<String>,
    #[serde(default)]
    pub adapter: Option<AdapterProvenance>,
    #[serde(default)]
    pub raw_evidence: Option<RawEvidence>,
    #[serde(default)]
    pub values: Vec<ValueRef>,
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
            root_provenance: Some(ActionProvenance {
                source: ActionSource::Browser,
                adapter: None,
            }),
        };

        let action_json = serde_json::to_value(&action).unwrap();
        assert!(action_json.get("sessionId").is_some());
        assert!(action_json.get("rootTraceIds").is_some());
        assert_eq!(action_json["kind"].as_str(), Some("ui"));
        assert_eq!(action_json["rootProvenance"]["source"], "browser");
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
            ucm_node_id: None,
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
                module: Some("orders".into()),
                is_application: true,
            }],
            links: vec![StepLink {
                trace_id: "0123456789abcdef0123456789abcdef".parse().unwrap(),
                span_id: "0123456789abcdef".parse().unwrap(),
                provenance: LinkProvenance::Propagated,
                reason: Some("upstream context".into()),
                confidence: Some(0.9),
            }],
            language: Some("typescript".into()),
            process_id: Some("4242".into()),
            adapter: Some(AdapterProvenance {
                adapter_id: "jvm".into(),
                version: "0.1.0".into(),
                agent_id: Some("engine-jvm".into()),
                agent_version: Some("0.1.0".into()),
            }),
            raw_evidence: Some(RawEvidence::bounded(
                "otlp",
                1_800_000_000_100,
                json!({"span": "raw"}),
            )),
            values: vec![ValueRef {
                hash: "abc123".into(),
                media_type: Some("application/json".into()),
                size: 12,
                truncated: false,
                redaction: RedactionState::Redacted,
                label: Some("response body".into()),
                binary: false,
            }],
        };

        let step_json = serde_json::to_value(&step).unwrap();
        assert!(step_json.get("sourceResolution").is_some());
        assert_eq!(step_json["kind"].as_str(), Some("http_client"));
        assert_eq!(step_json["sourceResolution"].as_str(), Some("mapped"));
        assert_eq!(
            step_json["links"][0]["traceId"],
            "0123456789abcdef0123456789abcdef"
        );
        assert_eq!(step_json["links"][0]["provenance"], "propagated");
        assert_eq!(step_json["language"], "typescript");
        assert_eq!(step_json["processId"], "4242");
        assert_eq!(step_json["adapter"]["adapterId"], "jvm");
        assert_eq!(step_json["rawEvidence"]["source"], "otlp");
        assert_eq!(step_json["values"][0]["hash"], "abc123");
        assert_eq!(step_json["values"][0]["redaction"], "redacted");
        assert_eq!(step_json["frames"][0]["module"], "orders");
        let roundtrip: Step = serde_json::from_value(step_json).unwrap();
        assert_eq!(roundtrip, step);
    }

    #[test]
    fn old_step_json_without_evidence_fields_deserializes_with_defaults() {
        let mut legacy = json!({
            "id": "0123456789abcdef",
            "traceId": "0123456789abcdef0123456789abcdef",
            "actionId": null,
            "parentId": null,
            "kind": "http_client",
            "stage": "network",
            "name": "GET /api",
            "service": "browser",
            "status": "ok",
            "error": null,
            "startedAtMs": 1,
            "durationMs": 2,
            "attributes": {},
            "source": null,
            "sourceResolution": "unknown",
            "callSite": null,
            "frames": []
        });
        let parsed: Step = serde_json::from_value(legacy.clone()).unwrap();
        assert!(parsed.links.is_empty());
        assert_eq!(parsed.language, None);
        assert_eq!(parsed.process_id, None);
        assert_eq!(parsed.adapter, None);
        assert_eq!(parsed.raw_evidence, None);
        assert!(parsed.values.is_empty());
        assert!(legacy.as_object_mut().unwrap().remove("links").is_none());
    }

    #[test]
    fn raw_evidence_is_bounded_and_marks_truncation() {
        let small_payload = json!({"span": "small"});
        let small = RawEvidence::bounded("otlp", 10, small_payload.clone());
        assert!(!small.truncated);
        assert_eq!(small.payload, small_payload);
        assert!(small.serialized_len() < RAW_EVIDENCE_MAX_BYTES);

        let big = RawEvidence::bounded(
            "otlp",
            10,
            json!({"text": "x".repeat(RAW_EVIDENCE_MAX_BYTES * 2)}),
        );
        assert!(big.truncated);
        assert!(big.serialized_len() <= RAW_EVIDENCE_MAX_BYTES);
        assert!(
            big.payload
                .as_str()
                .is_some_and(|text| text.contains("truncated"))
        );

        let huge_source = RawEvidence::bounded(
            "s".repeat(RAW_EVIDENCE_MAX_BYTES * 2),
            10,
            json!({"span": "small"}),
        );
        assert!(huge_source.truncated);
        assert!(huge_source.serialized_len() <= RAW_EVIDENCE_MAX_BYTES);
    }

    #[test]
    fn new_step_kinds_and_cloud_stage_use_snake_case() {
        assert_eq!(
            serde_json::to_string(&StepKind::QueuePublish).unwrap(),
            "\"queue_publish\""
        );
        assert_eq!(
            serde_json::to_string(&StepKind::CloudCall).unwrap(),
            "\"cloud_call\""
        );
        assert_eq!(serde_json::to_string(&StepKind::Log).unwrap(), "\"log\"");
        assert_eq!(serde_json::to_string(&Stage::Cloud).unwrap(), "\"cloud\"");
    }
}
