use crate::EvidenceError;
use crate::sourcemaps::SourceMapResolver;
use engine_domain::{
    ActionStatus, Frame, SourceRef, SourceResolution, SpanId, StepKind, StepStatus, TraceId,
};
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RawFrame {
    pub function: Option<String>,
    pub url: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BrowserEvent {
    ActionStarted {
        trace_id: TraceId,
        root_span_id: SpanId,
        label: String,
        trigger: Option<String>,
        timestamp_ms: i64,
        raw_frames: Vec<RawFrame>,
    },
    Step {
        trace_id: TraceId,
        span_id: SpanId,
        parent_span_id: Option<SpanId>,
        kind: StepKind,
        name: String,
        started_at_ms: i64,
        duration_ms: u64,
        status: StepStatus,
        error: Option<String>,
        attributes: Value,
        raw_frames: Vec<RawFrame>,
    },
    ActionEnded {
        trace_id: TraceId,
        root_span_id: SpanId,
        timestamp_ms: i64,
        status: ActionStatus,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedStack {
    pub frames: Vec<Frame>,
    pub best_source: Option<SourceRef>,
    pub source_resolution: SourceResolution,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ResolvedBrowserEvent {
    ActionStarted {
        trace_id: TraceId,
        root_span_id: SpanId,
        label: String,
        trigger: Option<String>,
        timestamp_ms: i64,
        stack: ResolvedStack,
    },
    Step {
        trace_id: TraceId,
        span_id: SpanId,
        parent_span_id: Option<SpanId>,
        kind: StepKind,
        name: String,
        started_at_ms: i64,
        duration_ms: u64,
        status: StepStatus,
        error: Option<String>,
        attributes: Value,
        stack: ResolvedStack,
    },
    ActionEnded {
        trace_id: TraceId,
        root_span_id: SpanId,
        timestamp_ms: i64,
        status: ActionStatus,
    },
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum IncomingBrowserEvent {
    ActionStarted {
        trace_id: String,
        root_span_id: String,
        label: String,
        #[serde(default)]
        trigger: Option<String>,
        timestamp_ms: i64,
        frames: Vec<RawFrame>,
    },
    Step {
        trace_id: String,
        span_id: String,
        #[serde(default)]
        parent_span_id: Option<String>,
        kind: String,
        name: String,
        started_at_ms: i64,
        duration_ms: u64,
        status: StepStatus,
        #[serde(default)]
        error: Option<String>,
        attributes: Value,
        frames: Vec<RawFrame>,
    },
    ActionEnded {
        trace_id: String,
        root_span_id: String,
        timestamp_ms: i64,
        status: ActionStatus,
    },
}

pub fn parse_browser_event(value: &Value) -> Result<BrowserEvent, EvidenceError> {
    let incoming: IncomingBrowserEvent = serde_json::from_value(value.clone())?;
    match incoming {
        IncomingBrowserEvent::ActionStarted {
            trace_id,
            root_span_id,
            label,
            trigger,
            timestamp_ms,
            frames,
        } => Ok(BrowserEvent::ActionStarted {
            trace_id: TraceId::parse(&trace_id)?,
            root_span_id: SpanId::parse(&root_span_id)?,
            label,
            trigger,
            timestamp_ms,
            raw_frames: frames,
        }),
        IncomingBrowserEvent::Step {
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
            frames,
        } => Ok(BrowserEvent::Step {
            trace_id: TraceId::parse(&trace_id)?,
            span_id: SpanId::parse(&span_id)?,
            parent_span_id: optional_span_id(parent_span_id)?,
            kind: parse_step_kind(&kind)?,
            name,
            started_at_ms,
            duration_ms,
            status,
            error,
            attributes,
            raw_frames: frames,
        }),
        IncomingBrowserEvent::ActionEnded {
            trace_id,
            root_span_id,
            timestamp_ms,
            status,
        } => Ok(BrowserEvent::ActionEnded {
            trace_id: TraceId::parse(&trace_id)?,
            root_span_id: SpanId::parse(&root_span_id)?,
            timestamp_ms,
            status,
        }),
    }
}

pub async fn resolve_browser_event(
    event: BrowserEvent,
    resolver: &SourceMapResolver,
) -> ResolvedBrowserEvent {
    match event {
        BrowserEvent::ActionStarted {
            trace_id,
            root_span_id,
            label,
            trigger,
            timestamp_ms,
            raw_frames,
        } => ResolvedBrowserEvent::ActionStarted {
            trace_id,
            root_span_id,
            label,
            trigger,
            timestamp_ms,
            stack: resolver.resolve(&raw_frames).await,
        },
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
        } => ResolvedBrowserEvent::Step {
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
            stack: resolver.resolve(&raw_frames).await,
        },
        BrowserEvent::ActionEnded {
            trace_id,
            root_span_id,
            timestamp_ms,
            status,
        } => ResolvedBrowserEvent::ActionEnded {
            trace_id,
            root_span_id,
            timestamp_ms,
            status,
        },
    }
}

fn optional_span_id(value: Option<String>) -> Result<Option<SpanId>, EvidenceError> {
    match value {
        Some(value) if !value.is_empty() => Ok(Some(SpanId::parse(&value)?)),
        _ => Ok(None),
    }
}

fn parse_step_kind(value: &str) -> Result<StepKind, EvidenceError> {
    match value {
        "ui.event" => Ok(StepKind::UiEvent),
        "http.client" => Ok(StepKind::HttpClient),
        "http.server" => Ok(StepKind::HttpServer),
        "method" => Ok(StepKind::Method),
        "db.query" => Ok(StepKind::DbQuery),
        "process" => Ok(StepKind::Process),
        "web_socket" => Ok(StepKind::WebSocket),
        "navigation" => Ok(StepKind::Navigation),
        "console" => Ok(StepKind::Console),
        "error" => Ok(StepKind::Error),
        "other" => Ok(StepKind::Other),
        _ => Err(EvidenceError::InvalidField(format!(
            "unknown browser step kind {value}"
        ))),
    }
}
