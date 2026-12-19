use crate::EvidenceError;
use engine_code::ProjectFiles;
use engine_domain::{
    AdapterProvenance, Frame, LinkProvenance, RawEvidence, SourceRef, SourceResolution, SpanId,
    Stage, Step, StepKind, StepLink, StepStatus, TraceId,
};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;

const SQL_TEMPLATE_KEYS: [&str; 2] = ["db.statement", "db.query.text"];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TraceRequest {
    resource_spans: Vec<ResourceSpansJson>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResourceSpansJson {
    #[serde(default)]
    resource: Option<ResourceJson>,
    scope_spans: Vec<ScopeSpansJson>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScopeSpansJson {
    spans: Vec<SpanJson>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResourceJson {
    #[serde(default)]
    attributes: Option<Vec<AttributeJson>>,
}

#[derive(Debug, Deserialize)]
struct AttributeJson {
    key: String,
    #[serde(default)]
    value: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpanJson {
    trace_id: String,
    span_id: String,
    #[serde(default)]
    parent_span_id: Option<String>,
    name: String,
    #[serde(default)]
    kind: Option<Value>,
    start_time_unix_nano: Value,
    end_time_unix_nano: Value,
    #[serde(default)]
    attributes: Option<Vec<AttributeJson>>,
    #[serde(default)]
    status: Option<StatusJson>,
    #[serde(default)]
    links: Option<Vec<LinkJson>>,
    #[serde(default)]
    events: Option<Vec<EventJson>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinkJson {
    trace_id: String,
    span_id: String,
    #[serde(default)]
    attributes: Option<Vec<AttributeJson>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EventJson {
    name: String,
    #[serde(default)]
    attributes: Option<Vec<AttributeJson>>,
}

#[derive(Debug, Deserialize)]
struct StatusJson {
    #[serde(default)]
    code: Option<Value>,
    #[serde(default)]
    message: Option<String>,
}

#[derive(Debug, Default)]
struct ResourceMetadata {
    service: Option<String>,
    process_id: Option<String>,
    language: Option<String>,
    adapter: Option<AdapterProvenance>,
}

pub fn normalize_otlp_trace(
    value: &Value,
    projects: &ProjectFiles,
) -> Result<Vec<Step>, EvidenceError> {
    let request: TraceRequest = serde_json::from_value(value.clone())?;
    let mut steps = Vec::new();
    let raw_resource_spans = value.get("resourceSpans").and_then(Value::as_array);

    for (resource_index, resource_spans) in request.resource_spans.into_iter().enumerate() {
        let metadata = resource_metadata(resource_spans.resource.as_ref());
        let raw_scopes = raw_resource_spans
            .and_then(|resources| resources.get(resource_index))
            .and_then(|resource| resource.get("scopeSpans"))
            .and_then(Value::as_array);
        for (scope_index, scope) in resource_spans.scope_spans.into_iter().enumerate() {
            let raw_spans = raw_scopes
                .and_then(|scopes| scopes.get(scope_index))
                .and_then(|scope| scope.get("spans"))
                .and_then(Value::as_array);
            for (span_index, span) in scope.spans.into_iter().enumerate() {
                let raw_span = raw_spans
                    .and_then(|spans| spans.get(span_index))
                    .cloned()
                    .unwrap_or(Value::Null);
                steps.push(span_to_step(span, &metadata, raw_span, projects)?);
            }
        }
    }

    Ok(steps)
}

fn span_to_step(
    span: SpanJson,
    metadata: &ResourceMetadata,
    raw_span: Value,
    projects: &ProjectFiles,
) -> Result<Step, EvidenceError> {
    let trace_id = TraceId::parse(&span.trace_id)?;
    let span_id = SpanId::parse(&span.span_id)?;
    let parent_id = match span.parent_span_id.as_deref() {
        Some(parent) if !parent.is_empty() => Some(SpanId::parse(parent)?),
        _ => None,
    };
    let kind_value = match span.kind.as_ref() {
        Some(value) => value_as_i64(value)
            .ok_or_else(|| EvidenceError::InvalidField("span kind is not an integer".into()))?,
        None => 0,
    };
    let (status_code, status_message) = match span.status {
        Some(status) => {
            let code = match status.code.as_ref() {
                Some(value) => value_as_i64(value).ok_or_else(|| {
                    EvidenceError::InvalidField("span status code is not an integer".into())
                })?,
                None => 0,
            };
            (code, status.message)
        }
        None => (0, None),
    };

    let start_nanos = parse_nanos(&span.start_time_unix_nano)?;
    let end_nanos = parse_nanos(&span.end_time_unix_nano)?;
    let start_ms = start_nanos / 1_000_000;
    let end_ms = end_nanos / 1_000_000;
    let started_at_ms = i64::try_from(start_ms).map_err(|_| {
        EvidenceError::InvalidField("span start time overflows i64 milliseconds".into())
    })?;
    let duration_ms = end_ms.saturating_sub(start_ms);

    let mut attributes = attribute_map(span.attributes.as_deref());
    mask_sql_attributes(&mut attributes);
    let (kind, stage) = classify_span(kind_value, &attributes);
    let status = match status_code {
        1 => StepStatus::Ok,
        2 => StepStatus::Error,
        _ => StepStatus::Unset,
    };
    let mut error = if status_code == 2 {
        status_message
    } else {
        None
    };
    let mut status = status;
    let exception = span
        .events
        .as_deref()
        .and_then(|events| events.iter().find(|event| event.name == "exception"));
    if let Some(exception) = exception {
        let exception_attributes = attribute_map(exception.attributes.as_deref());
        if status != StepStatus::Error {
            status = StepStatus::Error;
            error = error.or_else(|| {
                exception_attributes
                    .get("exception.message")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            });
        }
    }
    let source = source_ref(&attributes, projects);
    let frames = extract_frames(&attributes, projects);
    let call_site = call_site_from_frames(&frames, source.as_ref(), projects);
    let links = span
        .links
        .as_deref()
        .unwrap_or_default()
        .iter()
        .filter_map(span_link)
        .collect::<Vec<_>>();
    let adapter = adapter_provenance(&attributes).or_else(|| metadata.adapter.clone());
    let source_resolution = if source.is_some() {
        SourceResolution::Direct
    } else {
        SourceResolution::Unknown
    };
    let mut raw_span = raw_span;
    mask_sql_raw_span(&mut raw_span);
    let raw_evidence = Some(RawEvidence::bounded("otlp", now_ms(), raw_span));

    Ok(Step {
        id: span_id,
        trace_id,
        action_id: None,
        parent_id,
        kind,
        stage,
        name: span.name,
        service: metadata.service.clone(),
        status,
        error,
        started_at_ms,
        duration_ms,
        attributes,
        source,
        source_resolution,
        call_site,
        frames,
        links,
        language: metadata.language.clone(),
        process_id: metadata.process_id.clone(),
        adapter,
        raw_evidence,
        values: Vec::new(),
    })
}

fn resource_metadata(resource: Option<&ResourceJson>) -> ResourceMetadata {
    let attributes = resource
        .and_then(|resource| resource.attributes.as_deref())
        .map(|attributes| attribute_map(Some(attributes)))
        .unwrap_or_else(|| Value::Object(Map::new()));
    ResourceMetadata {
        service: attributes
            .get("service.name")
            .and_then(Value::as_str)
            .map(str::to_owned),
        process_id: attributes.get("process.pid").and_then(value_as_string),
        language: attributes
            .get("telemetry.sdk.language")
            .and_then(Value::as_str)
            .or_else(|| {
                attributes
                    .get("process.runtime.name")
                    .and_then(Value::as_str)
            })
            .map(str::to_owned),
        adapter: adapter_provenance(&attributes),
    }
}

fn classify_span(kind_value: i64, attributes: &Value) -> (StepKind, Stage) {
    if let Some(engine_kind) = attributes.get("engine.span.kind").and_then(Value::as_str) {
        match engine_kind {
            "method" => return (StepKind::Method, Stage::Backend),
            "cache" => return (StepKind::Cache, Stage::Data),
            "queue.publish" | "queue_publish" | "producer" => {
                return (StepKind::QueuePublish, Stage::External);
            }
            "queue.consume" | "queue_consume" | "consumer" => {
                return (StepKind::QueueConsume, Stage::External);
            }
            "cloud" | "cloud.call" | "cloud_call" => return (StepKind::CloudCall, Stage::Cloud),
            "log" => return (StepKind::Log, Stage::Unknown),
            "error" => return (StepKind::Error, Stage::Unknown),
            "http.server" | "http_server" => return (StepKind::HttpServer, Stage::Backend),
            "http.client" | "http_client" => {
                return (StepKind::HttpClient, http_client_stage(attributes));
            }
            _ => {}
        }
    }
    let has_db = attributes.get("db.system").is_some()
        || attributes.get("db.statement").is_some()
        || attributes.get("db.query.text").is_some();
    if has_db {
        return (StepKind::DbQuery, Stage::Data);
    }
    if attributes.get("cache.system").is_some() || attributes.get("cache.operation").is_some() {
        return (StepKind::Cache, Stage::Data);
    }
    if attributes.get("messaging.system").is_some()
        || attributes.get("messaging.operation").is_some()
    {
        let operation = attributes
            .get("messaging.operation")
            .or_else(|| attributes.get("messaging.operation.name"))
            .or_else(|| attributes.get("messaging.operation.type"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_lowercase();
        let kind = if operation.contains("publish")
            || operation.contains("send")
            || operation.contains("create")
        {
            StepKind::QueuePublish
        } else {
            StepKind::QueueConsume
        };
        return (kind, Stage::External);
    }
    if has_cloud_attributes(attributes) {
        return (StepKind::CloudCall, Stage::Cloud);
    }
    match kind_value {
        2 => (StepKind::HttpServer, Stage::Backend),
        3 => (StepKind::HttpClient, http_client_stage(attributes)),
        _ => (StepKind::Other, Stage::Unknown),
    }
}

fn has_cloud_attributes(attributes: &Value) -> bool {
    attributes
        .as_object()
        .is_some_and(|object| object.keys().any(|key| key.starts_with("cloud.")))
}

fn http_client_stage(attributes: &Value) -> Stage {
    let host = attributes
        .get("server.address")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| {
            attributes
                .get("url.full")
                .or_else(|| attributes.get("http.url"))
                .and_then(Value::as_str)
                .and_then(|url| Url::parse(url).ok())
                .and_then(|url| url.host_str().map(str::to_owned))
        });
    match host {
        Some(host) if !is_loopback_host(&host) => Stage::External,
        _ => Stage::Network,
    }
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1" | "[::1]")
}

fn adapter_provenance(attributes: &Value) -> Option<AdapterProvenance> {
    let adapter_id = attributes
        .get("engine.adapter.id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let adapter_version = attributes
        .get("engine.adapter.version")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let agent_id = attributes
        .get("engine.agent.id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let agent_version = attributes
        .get("engine.agent.version")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if adapter_id.is_none()
        && adapter_version.is_none()
        && agent_id.is_none()
        && agent_version.is_none()
    {
        return None;
    }
    let adapter_id = adapter_id
        .or_else(|| agent_id.clone())
        .unwrap_or_else(|| "engine".to_owned());
    let version = adapter_version
        .or_else(|| agent_version.clone())
        .unwrap_or_default();
    Some(AdapterProvenance {
        adapter_id,
        version,
        agent_id,
        agent_version,
    })
}

fn span_link(link: &LinkJson) -> Option<StepLink> {
    let attributes = attribute_map(link.attributes.as_deref());
    let reason = attributes
        .get("engine.link.reason")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| Some("otlp span link".to_owned()));
    Some(StepLink {
        trace_id: TraceId::parse(&link.trace_id).ok()?,
        span_id: SpanId::parse(&link.span_id).ok()?,
        provenance: LinkProvenance::Related,
        reason,
        confidence: None,
    })
}

fn source_ref(attributes: &Value, projects: &ProjectFiles) -> Option<SourceRef> {
    let path = attributes.get("code.filepath").and_then(Value::as_str)?;
    let line = attributes
        .get("code.lineno")
        .and_then(value_as_u32)
        .unwrap_or(1)
        .max(1);
    let symbol = attributes
        .get("code.function")
        .and_then(Value::as_str)
        .or_else(|| attributes.get("code.namespace").and_then(Value::as_str))
        .map(str::to_owned);
    let file = projects
        .find_exact(path)
        .or_else(|| projects.match_source_path(path))?;
    let mut source = SourceRef {
        path: file.relative_path.clone(),
        start_line: line,
        start_column: 1,
        end_line: None,
        end_column: None,
        symbol,
        language: file.language.clone(),
        resolution: SourceResolution::Direct,
        resolved_by: Some("otlp".to_owned()),
        file_hash: file.file_hash.clone(),
        ucm_node_id: None,
    };
    crate::link_source_to_ucm(projects, &mut source);
    Some(source)
}

fn extract_frames(attributes: &Value, projects: &ProjectFiles) -> Vec<Frame> {
    let raw = attributes
        .get("engine.frames")
        .or_else(|| attributes.get("code.stacktrace"));
    let Some(raw) = raw else {
        return Vec::new();
    };
    let parsed = match raw {
        Value::String(text) => serde_json::from_str::<Value>(text).ok(),
        value => Some(value.clone()),
    };
    let Some(Value::Array(frames)) = parsed else {
        return Vec::new();
    };
    frames
        .iter()
        .filter_map(|frame| {
            let object = frame.as_object()?;
            let file = object.get("file")?.as_str()?.trim().to_owned();
            if file.is_empty() {
                return None;
            }
            let relative = projects
                .find_exact(&file)
                .or_else(|| projects.match_source_path(&file))
                .map(|file| file.relative_path.clone())
                .unwrap_or(file);
            Some(Frame {
                function: object
                    .get("function")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                file: relative,
                line: object
                    .get("line")
                    .and_then(value_as_u32)
                    .unwrap_or(1)
                    .max(1),
                column: object
                    .get("column")
                    .and_then(value_as_u32)
                    .unwrap_or(1)
                    .max(1),
                module: object
                    .get("module")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                is_application: object
                    .get("isApplication")
                    .or_else(|| object.get("is_application"))
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
            })
        })
        .collect()
}

fn call_site_from_frames(
    frames: &[Frame],
    source: Option<&SourceRef>,
    projects: &ProjectFiles,
) -> Option<SourceRef> {
    let frame = frames.iter().find(|frame| {
        frame.is_application
            && source
                .is_none_or(|source| source.path != frame.file || source.start_line != frame.line)
    })?;
    let file = projects
        .find_exact(&frame.file)
        .or_else(|| projects.match_source_path(&frame.file))?;
    let mut source = SourceRef {
        path: file.relative_path.clone(),
        start_line: frame.line,
        start_column: frame.column,
        end_line: None,
        end_column: None,
        symbol: frame.function.clone(),
        language: file.language.clone(),
        resolution: SourceResolution::Direct,
        resolved_by: Some("otlp-frames".to_owned()),
        file_hash: file.file_hash.clone(),
        ucm_node_id: None,
    };
    crate::link_source_to_ucm(projects, &mut source);
    Some(source)
}

fn mask_sql_attributes(attributes: &mut Value) {
    let Some(object) = attributes.as_object_mut() else {
        return;
    };
    for key in SQL_TEMPLATE_KEYS {
        if let Some(Value::String(statement)) = object.get_mut(key) {
            *statement = mask_sql_literals(statement);
        }
    }
}

fn mask_sql_raw_span(span: &mut Value) {
    let Some(object) = span.as_object_mut() else {
        return;
    };
    if let Some(attributes) = object.get_mut("attributes").and_then(Value::as_array_mut) {
        mask_sql_attribute_array(attributes);
    }
    if let Some(events) = object.get_mut("events").and_then(Value::as_array_mut) {
        for event in events {
            if let Some(attributes) = event.get_mut("attributes").and_then(Value::as_array_mut) {
                mask_sql_attribute_array(attributes);
            }
        }
    }
}

fn mask_sql_attribute_array(attributes: &mut [Value]) {
    for attribute in attributes {
        let Some(key) = attribute.get("key").and_then(Value::as_str) else {
            continue;
        };
        if !SQL_TEMPLATE_KEYS.contains(&key) {
            continue;
        }
        let masked = attribute
            .get("value")
            .and_then(|value| value.get("stringValue"))
            .and_then(Value::as_str)
            .map(mask_sql_literals);
        if let Some(masked) = masked
            && let Some(value) = attribute.get_mut("value")
            && let Some(object) = value.as_object_mut()
        {
            object.insert("stringValue".to_owned(), Value::String(masked));
        }
    }
}

/// Replace textual and numeric SQL literals with placeholders. This is a
/// deterministic syntactic mask, not a SQL parser; it must never reveal bound
/// value text in stored statements.
pub fn mask_sql_literals(statement: &str) -> String {
    let chars: Vec<char> = statement.chars().collect();
    let mut output = String::with_capacity(statement.len());
    let mut index = 0;
    while index < chars.len() {
        let current = chars[index];
        if current == '\'' {
            output.push('?');
            index += 1;
            while index < chars.len() {
                if chars[index] == '\'' {
                    if index + 1 < chars.len() && chars[index + 1] == '\'' {
                        index += 2;
                        continue;
                    }
                    index += 1;
                    break;
                }
                index += 1;
            }
            continue;
        }
        if current == '"' || current == '`' {
            let quote = current;
            output.push(current);
            index += 1;
            while index < chars.len() {
                output.push(chars[index]);
                if chars[index] == quote {
                    index += 1;
                    break;
                }
                index += 1;
            }
            continue;
        }
        if current.is_ascii_digit() {
            let previous = index
                .checked_sub(1)
                .and_then(|previous| chars.get(previous));
            let previous_is_identifier = previous.is_some_and(|previous| {
                previous.is_ascii_alphanumeric() || *previous == '_' || *previous == '$'
            });
            if !previous_is_identifier {
                let mut end = index;
                while end < chars.len() {
                    let next = chars[end];
                    if next.is_ascii_digit() || next == '.' {
                        end += 1;
                    } else {
                        break;
                    }
                }
                let after = chars.get(end);
                let after_is_identifier = after.is_some_and(|after| {
                    after.is_ascii_alphanumeric() || *after == '_' || *after == '$'
                });
                if !after_is_identifier {
                    output.push('?');
                    index = end;
                    continue;
                }
            }
        }
        output.push(current);
        index += 1;
    }
    output
}

fn attribute_map(attributes: Option<&[AttributeJson]>) -> Value {
    let mut map = Map::new();
    if let Some(attributes) = attributes {
        for attribute in attributes {
            if let Some(value) = attribute.value.as_ref().and_then(any_value_to_json) {
                map.insert(attribute.key.clone(), value);
            }
        }
    }
    Value::Object(map)
}

fn any_value_to_json(value: &Value) -> Option<Value> {
    let Value::Object(object) = value else {
        return None;
    };
    if let Some(inner) = object.get("stringValue") {
        return inner.as_str().map(|value| Value::String(value.to_owned()));
    }
    if let Some(inner) = object.get("intValue") {
        return match inner {
            Value::String(text) => text.parse::<i64>().ok().map(Value::from),
            Value::Number(number) => number
                .as_i64()
                .or_else(|| number.as_u64().and_then(|value| i64::try_from(value).ok()))
                .map(Value::from),
            _ => None,
        };
    }
    if let Some(inner) = object.get("boolValue") {
        return inner.as_bool().map(Value::Bool);
    }
    if let Some(inner) = object.get("doubleValue") {
        return inner
            .as_f64()
            .and_then(serde_json::Number::from_f64)
            .map(Value::Number);
    }
    if let Some(inner) = object.get("arrayValue") {
        let values = inner.get("values")?.as_array()?;
        return Some(Value::Array(
            values.iter().filter_map(any_value_to_json).collect(),
        ));
    }
    if let Some(inner) = object.get("kvlistValue") {
        let values = inner.get("values")?.as_array()?;
        let mut map = Map::new();
        for entry in values {
            let key = entry.get("key")?.as_str()?;
            let value = entry.get("value")?;
            if let Some(value) = any_value_to_json(value) {
                map.insert(key.to_owned(), value);
            }
        }
        return Some(Value::Object(map));
    }
    None
}

fn parse_nanos(value: &Value) -> Result<u64, EvidenceError> {
    match value {
        Value::String(text) => text
            .parse::<u64>()
            .map_err(|_| EvidenceError::InvalidField("invalid Unix nanoseconds".into())),
        Value::Number(number) => number
            .as_u64()
            .ok_or_else(|| EvidenceError::InvalidField("invalid Unix nanoseconds".into())),
        _ => Err(EvidenceError::InvalidField(
            "invalid Unix nanoseconds".into(),
        )),
    }
}

fn value_as_i64(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_u64().and_then(|value| i64::try_from(value).ok())),
        Value::String(text) => text.parse().ok(),
        _ => None,
    }
}

fn value_as_u32(value: &Value) -> Option<u32> {
    match value {
        Value::Number(number) => number.as_u64().and_then(|value| u32::try_from(value).ok()),
        Value::String(text) => text.parse().ok(),
        _ => None,
    }
}

fn value_as_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
