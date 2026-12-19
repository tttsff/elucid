pub use engine_domain::RedactionState;
use engine_domain::{Action, RawEvidence, Step};
use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

pub const REDACTED: &str = "[redacted]";
const SQL_TEMPLATE_KEYS: [&str; 2] = ["db.statement", "db.query.text"];

fn sensitive_key_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r#"(?i)((?:password|passwd|pwd|passcode|secret|client[_ -]?secret|token|access[_ -]?token|refresh[_ -]?token|id[_ -]?token|api[_ -]?key|apikey|authorization|proxy-authorization|set-cookie|cookie|credential|private[_ -]?key)\s*["']?\s*[:=]\s*)("[^"]*"|'[^']*'|[^\s,&;}\]]+)"#).expect("secret assignment regex is valid")
    })
}

fn bearer_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"(?i)\b(bearer|basic)\s+[A-Za-z0-9._~+/=-]{4,}").expect("bearer regex is valid")
    })
}

fn jwt_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b")
            .expect("jwt regex is valid")
    })
}

fn private_key_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?-----END [A-Z ]*PRIVATE KEY-----")
            .expect("private key regex is valid")
    })
}

fn cloud_key_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"\b(?:AKIA[0-9A-Z]{16}|sk-[A-Za-z0-9_-]{16,}|xox[baprs]-[A-Za-z0-9-]{10,})\b")
            .expect("cloud key regex is valid")
    })
}

pub fn is_sensitive_key(key: &str) -> bool {
    let compact = key
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect::<String>();
    [
        "authorization",
        "auth",
        "cookie",
        "password",
        "passwd",
        "passcode",
        "secret",
        "token",
        "apikey",
        "credential",
        "privatekey",
        "sessionid",
        "session",
        "csrf",
        "accesskey",
        "passphrase",
    ]
    .iter()
    .any(|needle| compact.contains(needle))
}

fn is_sql_key(key: &str) -> bool {
    SQL_TEMPLATE_KEYS.contains(&key)
}

fn replace_changed(
    input: &str,
    regex: &Regex,
    replacement: &str,
    state: &mut RedactionState,
) -> String {
    if regex.is_match(input) {
        *state = RedactionState::Redacted;
        regex.replace_all(input, replacement).into_owned()
    } else {
        input.to_owned()
    }
}

/// Mask textual secret patterns from an unparsed string. This is deliberately
/// conservative: matching tokens are always redacted, even if a false positive
/// occurs.
pub fn redact_text(input: &str) -> (String, RedactionState) {
    let mut state = RedactionState::Clean;
    let mut output = input.to_owned();
    output = replace_changed(&output, bearer_regex(), "$1 [redacted]", &mut state);
    output = replace_changed(&output, jwt_regex(), REDACTED, &mut state);
    output = replace_changed(&output, private_key_regex(), REDACTED, &mut state);
    output = replace_changed(&output, cloud_key_regex(), REDACTED, &mut state);
    output = replace_changed(&output, sensitive_key_regex(), "$1[redacted]", &mut state);
    (output, state)
}

pub fn redact_content(input: &str) -> (String, RedactionState) {
    let trimmed = input.trim_start();
    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && let Ok(mut value) = serde_json::from_str::<Value>(input)
    {
        let state = redact_value(&mut value);
        if state == RedactionState::Clean {
            return (input.to_owned(), state);
        }
        let text = serde_json::to_string(&value).unwrap_or_else(|_| REDACTED.to_owned());
        return (text, state);
    }
    redact_text(input)
}

fn redact_sql_value(value: &mut Value) -> RedactionState {
    match value {
        Value::String(statement) => {
            let masked = mask_sql_literals(statement);
            if masked != *statement {
                *statement = masked;
                RedactionState::Redacted
            } else {
                RedactionState::Clean
            }
        }
        Value::Array(items) => combine(items.iter_mut().map(redact_sql_value)),
        Value::Object(object) => {
            let mut state = RedactionState::Clean;
            for value in object.values_mut() {
                state = state.or(redact_sql_value(value));
            }
            state
        }
        _ => RedactionState::Clean,
    }
}

fn combine(states: impl IntoIterator<Item = RedactionState>) -> RedactionState {
    let mut result = RedactionState::Clean;
    for state in states {
        result = result.or(state);
    }
    result
}

trait RedactionStateExt {
    fn or(self, other: Self) -> Self;
}

impl RedactionStateExt for RedactionState {
    fn or(self, other: Self) -> Self {
        if matches!(self, Self::Redacted | Self::Partial) {
            self
        } else {
            other
        }
    }
}

/// Recursively redact a JSON value by key and textual heuristics. Sensitive
/// fields are replaced wholesale rather than partially masked.
pub fn redact_value(value: &mut Value) -> RedactionState {
    match value {
        Value::String(text) => {
            let (redacted, state) = redact_text(text);
            *text = redacted;
            state
        }
        Value::Array(items) => combine(items.iter_mut().map(redact_value)),
        Value::Object(object) => {
            let mut state = RedactionState::Clean;
            for (key, item) in object {
                if is_sensitive_key(key) {
                    *item = Value::String(REDACTED.to_owned());
                    state = RedactionState::Redacted;
                } else if is_sql_key(key) {
                    state = state.or(redact_sql_value(item));
                } else {
                    state = state.or(redact_value(item));
                }
            }
            state
        }
        _ => RedactionState::Clean,
    }
}

fn redact_otlp_entries(value: &mut Value) -> RedactionState {
    match value {
        Value::Array(items) => combine(items.iter_mut().map(redact_otlp_entries)),
        Value::Object(object) => {
            let mut state = RedactionState::Clean;
            if let Some(Value::String(attribute_key)) = object.get("key").cloned() {
                if is_sensitive_key(&attribute_key) {
                    if let Some(item) = object.get_mut("value") {
                        *item = Value::String(REDACTED.to_owned());
                    }
                    state = RedactionState::Redacted;
                } else if is_sql_key(&attribute_key)
                    && let Some(item) = object.get_mut("value")
                {
                    state = state.or(redact_sql_value(item));
                } else if let Some(item) = object.get_mut("value") {
                    state = state.or(redact_otlp_entries(item));
                }
                // Still redact other nested fields/attributes.
                for (key, item) in object {
                    if key != "value" && key != "key" {
                        state = state.or(redact_value(item));
                    }
                }
                return state;
            }
            for (key, item) in object {
                if is_sensitive_key(key) {
                    *item = Value::String(REDACTED.to_owned());
                    state = RedactionState::Redacted;
                } else {
                    state = state.or(redact_otlp_entries(item));
                }
            }
            state
        }
        Value::String(text) => {
            let (redacted, state) = redact_text(text);
            *text = redacted;
            state
        }
        _ => RedactionState::Clean,
    }
}

/// Redact a raw OTLP span, including the {key, value} attribute entries whose
/// key carries header/SQL meaning.
pub fn redact_otlp_span(span: &mut Value) -> RedactionState {
    let generic = redact_value(span);
    generic.or(redact_otlp_entries(span))
}

fn redact_raw_evidence(raw: &mut RawEvidence) -> RedactionState {
    if raw.source == "otlp" {
        redact_otlp_span(&mut raw.payload)
    } else {
        redact_value(&mut raw.payload)
    }
}

pub fn redact_step_evidence(step: &mut Step) -> RedactionState {
    let mut state = RedactionState::Clean;
    let (name, name_state) = redact_text(&step.name);
    step.name = name;
    state = state.or(name_state);
    if let Some(error) = step.error.as_mut() {
        let (redacted, error_state) = redact_text(error);
        *error = redacted;
        state = state.or(error_state);
    }
    state = state.or(redact_value(&mut step.attributes));
    if let Some(raw) = step.raw_evidence.as_mut() {
        state = state.or(redact_raw_evidence(raw));
    }
    if let Some(service) = step.service.as_mut() {
        let (redacted, service_state) = redact_text(service);
        *service = redacted;
        state = state.or(service_state);
    }
    for frame in &mut step.frames {
        for field in [&mut frame.function, &mut frame.module] {
            if let Some(value) = field.as_mut() {
                let (redacted, field_state) = redact_text(value);
                *value = redacted;
                state = state.or(field_state);
            }
        }
        let (redacted, file_state) = redact_text(&frame.file);
        frame.file = redacted;
        state = state.or(file_state);
    }
    if let Some(source) = step.source.as_mut()
        && let Some(symbol) = source.symbol.as_mut()
    {
        let (redacted, symbol_state) = redact_text(symbol);
        *symbol = redacted;
        state = state.or(symbol_state);
    }
    if let Some(call_site) = step.call_site.as_mut()
        && let Some(symbol) = call_site.symbol.as_mut()
    {
        let (redacted, symbol_state) = redact_text(symbol);
        *symbol = redacted;
        state = state.or(symbol_state);
    }
    for link in &mut step.links {
        if let Some(reason) = link.reason.as_mut() {
            let (redacted, reason_state) = redact_text(reason);
            *reason = redacted;
            state = state.or(reason_state);
        }
    }
    state
}

pub fn redact_action(action: &mut Action) -> RedactionState {
    let mut state = RedactionState::Clean;
    let (label, label_state) = redact_text(&action.label);
    action.label = label;
    state = state.or(label_state);
    if let Some(trigger) = action.trigger.as_mut() {
        let (redacted, trigger_state) = redact_text(trigger);
        *trigger = redacted;
        state = state.or(trigger_state);
    }
    state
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn redacts_headers_secret_keys_and_textual_tokens() {
        let mut value = json!({
            "Authorization": "Bearer abcdefghijklmnop",
            "Cookie": "session=topsecret; theme=dark",
            "Set-Cookie": "sessionid=secret",
            "password": "hunter2",
            "token": "abc123",
            "secret": "s3cr3t",
            "api_key": "key-value",
            "note": "Authorization: Bearer abcdefghijklmnop and eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.signaturevalue123",
            "safe": "GET /api/orders"
        });
        let state = redact_value(&mut value);
        assert_eq!(state, RedactionState::Redacted);
        assert_eq!(value["Authorization"], REDACTED);
        assert_eq!(value["Cookie"], REDACTED);
        assert_eq!(value["Set-Cookie"], REDACTED);
        assert_eq!(value["password"], REDACTED);
        assert_eq!(value["token"], REDACTED);
        assert_eq!(value["secret"], REDACTED);
        assert_eq!(value["api_key"], REDACTED);
        let note = value["note"].as_str().unwrap();
        assert!(!note.contains("abcdefghijklmnop"), "{note}");
        assert!(!note.contains("eyJhbGciOiJIUzI1NiJ9"), "{note}");
        assert_eq!(value["safe"], "GET /api/orders");
    }

    #[test]
    fn redacts_otlp_attribute_entries_by_key_and_sql() {
        let mut span = json!({
            "attributes": [
                {"key": "http.request.header.authorization", "value": {"stringValue": "Bearer abcdefghijklmnop"}},
                {"key": "http.request.header.cookie", "value": {"stringValue": "session=topsecret"}},
                {"key": "db.statement", "value": {"stringValue": "SELECT * FROM orders WHERE id = 42 AND name = 'Ada'"}},
                {"key": "user.name", "value": {"stringValue": "Ada"}}
            ]
        });
        let state = redact_otlp_span(&mut span);
        assert_eq!(state, RedactionState::Redacted);
        assert_eq!(span["attributes"][0]["value"], REDACTED);
        assert_eq!(span["attributes"][1]["value"], REDACTED);
        assert_eq!(
            span["attributes"][2]["value"]["stringValue"],
            "SELECT * FROM orders WHERE id = ? AND name = ?"
        );
        assert_eq!(span["attributes"][3]["value"]["stringValue"], "Ada");
    }

    #[test]
    fn redacts_json_content_and_text_fallbacks() {
        let (json, state) = redact_content(
            r#"{"password":"hunter2","note":"Bearer abcdefghijklmnop","safe":"ok"}"#,
        );
        assert_eq!(state, RedactionState::Redacted);
        let parsed: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["password"], REDACTED);
        assert!(
            !parsed["note"]
                .as_str()
                .unwrap()
                .contains("abcdefghijklmnop")
        );
        assert_eq!(parsed["safe"], "ok");

        let (text, state) = redact_content("token=abc123&user=Ada");
        assert_eq!(state, RedactionState::Redacted);
        assert!(!text.contains("abc123"));
        assert!(text.contains("user=Ada"));
    }

    #[test]
    fn masking_sql_literals_keeps_identifiers() {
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
    }
}
