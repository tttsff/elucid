use crate::EvidenceError;
use engine_code::ProjectFiles;
use engine_domain::{
    SourceRef, SourceResolution, SpanId, Stage, Step, StepKind, StepStatus, TraceId,
};
use serde::Deserialize;
use serde_json::{Map, Value};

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
}

#[derive(Debug, Deserialize)]
struct StatusJson {
    #[serde(default)]
    code: Option<Value>,
    #[serde(default)]
    message: Option<String>,
}

pub fn normalize_otlp_trace(
    value: &Value,
    projects: &ProjectFiles,
) -> Result<Vec<Step>, EvidenceError> {
    let request: TraceRequest = serde_json::from_value(value.clone())?;
    let mut steps = Vec::new();

    for resource_spans in request.resource_spans {
        let service = resource_service(resource_spans.resource.as_ref());
        for scope in resource_spans.scope_spans {
            for span in scope.spans {
                steps.push(span_to_step(span, service.as_deref(), projects)?);
            }
        }
    }

    Ok(steps)
}

fn span_to_step(
    span: SpanJson,
    service: Option<&str>,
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

    let raw_has_db = span.attributes.as_deref().is_some_and(|attributes| {
        attributes
            .iter()
            .any(|attribute| attribute.key == "db.system" || attribute.key == "db.statement")
    });
    let attributes = attribute_map(span.attributes.as_deref());
    let (kind, stage) = if raw_has_db {
        (StepKind::DbQuery, Stage::Data)
    } else {
        match kind_value {
            2 => (StepKind::HttpServer, Stage::Backend),
            3 => (StepKind::HttpClient, Stage::Network),
            _ => (StepKind::Other, Stage::Unknown),
        }
    };
    let status = match status_code {
        1 => StepStatus::Ok,
        2 => StepStatus::Error,
        _ => StepStatus::Unset,
    };
    let error = if status_code == 2 {
        status_message
    } else {
        None
    };
    let source = source_ref(&attributes, projects);
    let source_resolution = if source.is_some() {
        SourceResolution::Direct
    } else {
        SourceResolution::Unknown
    };

    Ok(Step {
        id: span_id,
        trace_id,
        action_id: None,
        parent_id,
        kind,
        stage,
        name: span.name,
        service: service.map(str::to_owned),
        status,
        error,
        started_at_ms,
        duration_ms,
        attributes,
        source,
        source_resolution,
        call_site: None,
        frames: Vec::new(),
        links: Vec::new(),
        language: None,
        process_id: None,
        adapter: None,
        raw_evidence: None,
        values: Vec::new(),
    })
}

fn resource_service(resource: Option<&ResourceJson>) -> Option<String> {
    let attributes = resource?.attributes.as_deref()?;
    let attributes = attribute_map(Some(attributes));
    attributes
        .get("service.name")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn source_ref(attributes: &Value, projects: &ProjectFiles) -> Option<SourceRef> {
    let path = attributes.get("code.filepath").and_then(Value::as_str)?;
    let line = attributes.get("code.lineno").and_then(value_as_u32)?;
    let file = projects
        .find_exact(path)
        .or_else(|| projects.match_source_path(path))?;

    Some(SourceRef {
        path: file.relative_path.clone(),
        start_line: line,
        start_column: 1,
        end_line: None,
        end_column: None,
        symbol: None,
        language: file.language.clone(),
        resolution: SourceResolution::Direct,
        resolved_by: Some("otlp".to_owned()),
        file_hash: file.file_hash.clone(),
    })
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
