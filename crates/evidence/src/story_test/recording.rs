use super::safety::{contains_redacted, looks_sensitive_text, safe_to_write};
use engine_domain::{ActionKind, Step, StepKind, Story};
use serde_json::Value;
use url::Url;

const MAX_EARLIER: usize = 50;

#[derive(Debug, Clone)]
pub struct Locator {
    pub by: String,
    pub role: Option<String>,
    pub text: Option<String>,
    pub value: Option<String>,
    pub attribute: Option<String>,
    pub exact: bool,
    pub count: Option<u64>,
    pub index: u64,
}

#[derive(Debug, Clone)]
pub struct Element {
    pub input_type: Option<String>,
    pub control: String,
    pub form: Option<u64>,
    pub confidential: bool,
    pub locators: Vec<Locator>,
}

#[derive(Debug, Clone)]
pub struct UiEvent {
    pub event: String,
    pub target: Option<String>,
    pub element: Option<Element>,
}

#[derive(Debug, Clone)]
pub struct HttpCall {
    pub step_id: String,
    pub method: String,
    pub url: String,
    pub path: String,
    pub status: Option<u16>,
    pub injected: bool,
    pub failed: bool,
    pub request_label: Option<String>,
    pub response_label: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RecordedAction {
    pub label: String,
    pub trigger: Option<String>,
    pub kind: ActionKind,
    pub started_at_ms: i64,
    pub session_id: String,
    pub page_id: Option<String>,
    pub page_url: Option<String>,
    pub element: Option<Element>,
    pub events: Vec<UiEvent>,
    pub http: Vec<HttpCall>,
    pub navigations: Vec<String>,
    pub old_recording: bool,
}

pub fn parse_story(story: &Story) -> RecordedAction {
    let root = story
        .steps
        .iter()
        .find(|story_step| story_step.step.parent_id.is_none())
        .or_else(|| story.steps.first())
        .map(|story_step| &story_step.step);
    let attributes = root.map(|step| &step.attributes);
    let page_id = attr_str(attributes, "page.id");
    let page_url = attr_str(attributes, "page.url");
    let element = attributes.and_then(element_from);
    let old_recording = element.is_none() && page_id.is_none();

    let mut events = Vec::new();
    let mut http = Vec::new();
    let mut navigations = Vec::new();
    let mut sequenced: Vec<(u64, i64, &Step)> = Vec::new();

    for story_step in &story.steps {
        let step = &story_step.step;
        match step.kind {
            StepKind::UiEvent => {
                let sequence = attr_u64(Some(&step.attributes), "ui.sequence").unwrap_or(0);
                sequenced.push((sequence, step.started_at_ms, step));
            }
            StepKind::HttpClient | StepKind::HttpServer => {
                if let Some(call) = http_from(step) {
                    http.push(call);
                }
            }
            StepKind::Navigation => {
                if let Some(url) = attr_str(Some(&step.attributes), "url.full") {
                    navigations.push(url);
                }
            }
            _ => {}
        }
    }

    sequenced.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.cmp(&right.1)));
    for (_, _, step) in sequenced {
        if step.parent_id.is_none() {
            continue;
        }
        let event =
            attr_str(Some(&step.attributes), "engine.event").unwrap_or_else(|| "ui".to_owned());
        events.push(UiEvent {
            event,
            target: attr_str(Some(&step.attributes), "ui.target"),
            element: element_from(&step.attributes),
        });
    }

    RecordedAction {
        label: story.action.label.clone(),
        trigger: story.action.trigger.clone(),
        kind: story.action.kind,
        started_at_ms: story.action.started_at_ms,
        session_id: story.action.session_id.0.clone(),
        page_id,
        page_url,
        element,
        events,
        http,
        navigations,
        old_recording,
    }
}

pub fn earlier_on_same_page<'a>(
    selected: &RecordedAction,
    earlier: &'a [RecordedAction],
    include_earlier: bool,
) -> Vec<&'a RecordedAction> {
    let mut chosen: Vec<&RecordedAction> = earlier
        .iter()
        .filter(|action| action.session_id == selected.session_id)
        .filter(|action| action.started_at_ms < selected.started_at_ms)
        .filter(|action| action.kind == ActionKind::Ui)
        .filter(|action| match (&selected.page_id, &action.page_id) {
            (Some(left), Some(right)) => left == right,
            _ => include_earlier,
        })
        .collect();
    chosen.sort_by_key(|action| action.started_at_ms);
    if chosen.len() > MAX_EARLIER {
        chosen = chosen.split_off(chosen.len() - MAX_EARLIER);
    }
    if include_earlier {
        return chosen;
    }
    let form = selected.element.as_ref().and_then(|element| element.form);
    chosen
        .into_iter()
        .filter(|action| {
            form.is_some()
                && action.element.as_ref().and_then(|element| element.form) == form
                && is_field_action(action)
        })
        .collect()
}

pub fn is_focus_only(action: &RecordedAction) -> bool {
    if action.events.is_empty() {
        return action.label.starts_with("Focus ");
    }
    action.events.iter().all(|event| event.event == "focus") && action.http.is_empty()
}

pub fn is_field_action(action: &RecordedAction) -> bool {
    action.label.starts_with("Type into ")
        || action.label.starts_with("Change ")
        || action
            .events
            .iter()
            .any(|event| matches!(event.event.as_str(), "input" | "change" | "focus"))
}

pub fn relative_page_path(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;
    let mut path = parsed.path().to_owned();
    if path.is_empty() {
        path.push('/');
    }
    if let Some(query) = parsed.query()
        && safe_to_write(query)
    {
        path.push('?');
        path.push_str(query);
    }
    if let Some(fragment) = parsed.fragment()
        && (fragment.starts_with('/') || fragment.starts_with("!/"))
        && safe_to_write(fragment)
    {
        path.push('#');
        path.push_str(fragment);
    }
    Some(path)
}

pub fn path_pattern(path: &str) -> String {
    path.split('/')
        .map(|segment| {
            if segment.is_empty() {
                String::new()
            } else if looks_like_id(segment) {
                "[^/?#]+".to_owned()
            } else {
                regex_escape(segment)
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn looks_like_id(segment: &str) -> bool {
    let decoded = percent_decode(segment);
    if decoded.len() >= 8 && decoded.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return true;
    }
    decoded.chars().all(|c| c.is_ascii_digit()) && decoded.len() >= 2
}

fn percent_decode(segment: &str) -> String {
    urlencoding_lossy(segment)
}

fn urlencoding_lossy(segment: &str) -> String {
    let mut output = String::new();
    let bytes = segment.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let Ok(value) = u8::from_str_radix(&segment[index + 1..index + 3], 16)
        {
            output.push(value as char);
            index += 3;
            continue;
        }
        output.push(bytes[index] as char);
        index += 1;
    }
    output
}

fn regex_escape(segment: &str) -> String {
    let mut output = String::new();
    for character in segment.chars() {
        if matches!(
            character,
            '.' | '+' | '*' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '^' | '$' | '\\'
        ) {
            output.push('\\');
        }
        output.push(character);
    }
    output
}

pub fn same_origin_or_loopback(url: &str, page_url: Option<&str>) -> bool {
    let Ok(parsed) = Url::parse(url) else {
        return false;
    };
    let host = parsed.host_str().unwrap_or("");
    if host == "localhost" || host == "127.0.0.1" || host == "::1" {
        return true;
    }
    page_url
        .and_then(|page| Url::parse(page).ok())
        .is_some_and(|page| page.origin() == parsed.origin())
}

fn http_from(step: &Step) -> Option<HttpCall> {
    let method = attr_str(Some(&step.attributes), "http.request.method")
        .or_else(|| attr_str(Some(&step.attributes), "http.method"))
        .unwrap_or_else(|| "GET".to_owned())
        .to_ascii_uppercase();
    let url = attr_str(Some(&step.attributes), "url.full").or_else(|| {
        attr_str(Some(&step.attributes), "url.path").map(|path| format!("http://localhost{path}"))
    })?;
    let parsed = Url::parse(&url).ok();
    let path = parsed
        .as_ref()
        .map(|parsed| {
            let mut path = parsed.path().to_owned();
            if let Some(query) = parsed.query()
                && safe_to_write(query)
            {
                path.push('?');
                path.push_str(query);
            }
            path
        })
        .unwrap_or_else(|| url.clone());
    let status = step
        .attributes
        .get("http.response.status_code")
        .and_then(Value::as_u64)
        .and_then(|value| u16::try_from(value).ok());
    let injected = step
        .attributes
        .get("engine.trace.injected")
        .and_then(Value::as_bool)
        .unwrap_or(step.kind == StepKind::HttpServer);
    let failed = step.status == engine_domain::StepStatus::Error
        || status.is_some_and(|code| code >= 500)
        || step.error.is_some();
    let request_label = step
        .values
        .iter()
        .find(|value| value.label.as_deref() == Some("request body"))
        .map(|value| value.hash.clone());
    let response_label = step
        .values
        .iter()
        .find(|value| value.label.as_deref() == Some("response body"))
        .map(|value| value.hash.clone());
    Some(HttpCall {
        step_id: step.id.0.clone(),
        method,
        url,
        path,
        status,
        injected,
        failed,
        request_label,
        response_label,
    })
}

fn element_from(attributes: &Value) -> Option<Element> {
    let raw = attributes.get("ui.element")?;
    let control = raw
        .get("control")
        .and_then(Value::as_str)
        .unwrap_or("click")
        .to_owned();
    let locators = raw
        .get("locators")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(locator_from).collect())
        .unwrap_or_default();
    Some(Element {
        input_type: raw.get("type").and_then(Value::as_str).map(str::to_owned),
        control,
        form: raw.get("form").and_then(Value::as_u64),
        confidential: raw
            .get("confidential")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        locators,
    })
}

fn locator_from(value: &Value) -> Option<Locator> {
    let by = value.get("by")?.as_str()?.to_owned();
    let text = value.get("text").and_then(Value::as_str).map(str::to_owned);
    let locator_value = value
        .get("value")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if text
        .as_deref()
        .is_some_and(|text| contains_redacted(text) || looks_sensitive_text(text))
    {
        return None;
    }
    if locator_value
        .as_deref()
        .is_some_and(|text| contains_redacted(text) || looks_sensitive_text(text))
    {
        return None;
    }
    Some(Locator {
        by,
        role: value.get("role").and_then(Value::as_str).map(str::to_owned),
        text,
        value: locator_value,
        attribute: value
            .get("attribute")
            .and_then(Value::as_str)
            .map(str::to_owned),
        exact: value.get("exact").and_then(Value::as_bool).unwrap_or(false),
        count: value.get("count").and_then(Value::as_u64),
        index: value.get("index").and_then(Value::as_u64).unwrap_or(0),
    })
}

fn attr_str(attributes: Option<&Value>, key: &str) -> Option<String> {
    attributes?
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .filter(|value| !value.is_empty())
}

fn attr_u64(attributes: Option<&Value>, key: &str) -> Option<u64> {
    attributes?.get(key).and_then(Value::as_u64)
}
