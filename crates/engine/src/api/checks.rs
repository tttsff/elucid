//! Checks on API responses: what a saved request expects of its status,
//! headers, body fields and response time, and how one response measured up.

use super::{ApiVariable, build_variables, substitute_template};
use crate::engine::Engine;
use crate::error::EngineError;
use engine_http::ApiHttpResponse;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

const MAX_CHECKS: usize = 50;
const MAX_PROPERTY_BYTES: usize = 512;
const MAX_EXPECTED_BYTES: usize = 8 * 1024;
const MAX_ACTUAL_CHARS: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ApiCheckTarget {
    Status,
    Header,
    Body,
    ResponseTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ApiCheckOperator {
    Equals,
    NotEquals,
    Contains,
    NotContains,
    Exists,
    NotExists,
    LessThan,
    GreaterThan,
}

impl ApiCheckOperator {
    fn phrase(self) -> &'static str {
        match self {
            Self::Equals => "is",
            Self::NotEquals => "is not",
            Self::Contains => "contains",
            Self::NotContains => "does not contain",
            Self::Exists => "exists",
            Self::NotExists => "does not exist",
            Self::LessThan => "is less than",
            Self::GreaterThan => "is greater than",
        }
    }

    fn needs_expected(self) -> bool {
        !matches!(self, Self::Exists | Self::NotExists)
    }
}

/// One expectation on a response. `property` is the header name for header
/// checks and the field path for body checks; an empty path is the whole body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiCheck {
    pub id: String,
    pub target: ApiCheckTarget,
    #[serde(default)]
    pub property: String,
    pub operator: ApiCheckOperator,
    #[serde(default)]
    pub expected: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiCheckResult {
    pub id: String,
    pub label: String,
    pub passed: bool,
    /// What the response held, shortened and without known secrets.
    pub actual: Option<String>,
    /// Why the check could not be met when the value alone does not say it.
    pub message: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiRunInput {
    pub prepared_id: String,
    #[serde(default)]
    pub checks: Vec<ApiCheck>,
    #[serde(default)]
    pub variables: Vec<ApiVariable>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiRunResult {
    pub response: ApiHttpResponse,
    pub checks: Vec<ApiCheckResult>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PathSegment {
    Key(String),
    Index(usize),
}

fn invalid_path(path: &str) -> EngineError {
    EngineError::Api(format!(
        "{path} is not a valid body field; write it like data.items[0].name"
    ))
}

fn parse_path(path: &str) -> Result<Vec<PathSegment>, EngineError> {
    let trimmed = path.trim();
    let mut rest = trimmed.strip_prefix('$').unwrap_or(trimmed);
    let mut segments = Vec::new();
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('[') {
            let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''));
            if let Some(quote) = quote {
                let inner = &after[1..];
                let end = inner.find(quote).ok_or_else(|| invalid_path(path))?;
                segments.push(PathSegment::Key(inner[..end].to_owned()));
                rest = inner[end + 1..]
                    .strip_prefix(']')
                    .ok_or_else(|| invalid_path(path))?;
            } else {
                let end = after.find(']').ok_or_else(|| invalid_path(path))?;
                let index = after[..end]
                    .trim()
                    .parse()
                    .map_err(|_| invalid_path(path))?;
                segments.push(PathSegment::Index(index));
                rest = &after[end + 1..];
            }
            continue;
        }
        if let Some(after) = rest.strip_prefix('.') {
            if after.is_empty() || after.starts_with(['.', '[']) {
                return Err(invalid_path(path));
            }
            rest = after;
        } else if !segments.is_empty() {
            return Err(invalid_path(path));
        }
        let end = rest.find(['.', '[']).unwrap_or(rest.len());
        if end == 0 {
            return Err(invalid_path(path));
        }
        segments.push(PathSegment::Key(rest[..end].to_owned()));
        rest = &rest[end..];
    }
    Ok(segments)
}

fn lookup<'a>(value: &'a Value, path: &[PathSegment]) -> Option<&'a Value> {
    path.iter()
        .try_fold(value, |current, segment| match (segment, current) {
            (PathSegment::Key(key), Value::Object(object)) => object.get(key),
            (PathSegment::Key(key), Value::Array(items)) => {
                key.parse::<usize>().ok().and_then(|index| items.get(index))
            }
            (PathSegment::Index(index), Value::Array(items)) => items.get(*index),
            _ => None,
        })
}

fn is_status_pattern(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 3
        && (b'1'..=b'5').contains(&bytes[0])
        && (bytes[1..].iter().all(u8::is_ascii_digit)
            || bytes[1..].iter().all(|byte| matches!(byte, b'x' | b'X')))
}

fn status_matches(status: u16, expected: &str) -> bool {
    if expected[1..].eq_ignore_ascii_case("xx") {
        status.to_string().as_bytes()[0] == expected.as_bytes()[0]
    } else {
        expected.parse() == Ok(status)
    }
}

/// Validate one check. `expected` is the text to judge, which is the saved
/// template when saving and the resolved value when running.
fn validate_check(check: &ApiCheck, expected: &str) -> Result<(), EngineError> {
    use ApiCheckOperator as Operator;
    let fail = |message: &str| Err(EngineError::Api(message.to_owned()));
    if check.property.len() > MAX_PROPERTY_BYTES || expected.len() > MAX_EXPECTED_BYTES {
        return fail("a check is too long");
    }
    let expected = expected.trim();
    let allowed = match check.target {
        ApiCheckTarget::Status => matches!(
            check.operator,
            Operator::Equals | Operator::NotEquals | Operator::LessThan | Operator::GreaterThan
        ),
        ApiCheckTarget::ResponseTime => {
            matches!(check.operator, Operator::LessThan | Operator::GreaterThan)
        }
        ApiCheckTarget::Header => {
            !matches!(check.operator, Operator::LessThan | Operator::GreaterThan)
        }
        ApiCheckTarget::Body => true,
    };
    if !allowed {
        return fail("a check combines a target and a comparison that do not belong together");
    }
    match check.target {
        ApiCheckTarget::Header if check.property.trim().is_empty() => {
            return fail("a header check needs a header name");
        }
        ApiCheckTarget::Body => {
            parse_path(&check.property)?;
        }
        _ => {}
    }
    if !check.operator.needs_expected() || expected.contains("{{") {
        return Ok(());
    }
    if expected.is_empty() {
        return fail("a check needs a value to compare with");
    }
    let ordered = matches!(check.operator, Operator::LessThan | Operator::GreaterThan);
    match check.target {
        ApiCheckTarget::Status
            if !is_status_pattern(expected) || (ordered && expected.parse::<u16>().is_err()) =>
        {
            fail("a status check needs a status such as 200, or 2xx for a whole group")
        }
        ApiCheckTarget::ResponseTime if expected.parse::<u64>().is_err() => {
            fail("a response time check needs a whole number of milliseconds")
        }
        ApiCheckTarget::Body if ordered && expected.parse::<f64>().is_err() => {
            fail("a less than or greater than check on a body field needs a number")
        }
        _ => Ok(()),
    }
}

pub(super) fn validate_checks(checks: &[ApiCheck]) -> Result<(), EngineError> {
    if checks.len() > MAX_CHECKS {
        return Err(EngineError::Api(format!(
            "a request may have at most {MAX_CHECKS} checks"
        )));
    }
    let mut ids = HashSet::new();
    for check in checks {
        if check.id.is_empty()
            || check.id.len() > super::API_ID_MAX_BYTES
            || !ids.insert(check.id.as_str())
        {
            return Err(EngineError::Api(
                "every check needs its own id of 1 to 128 characters".to_owned(),
            ));
        }
        validate_check(check, &check.expected)?;
    }
    Ok(())
}

fn label(check: &ApiCheck) -> String {
    let property = check.property.trim();
    let subject = match check.target {
        ApiCheckTarget::Status => "Status".to_owned(),
        ApiCheckTarget::ResponseTime => "Response time".to_owned(),
        ApiCheckTarget::Header => format!("Header {property}"),
        ApiCheckTarget::Body if property.is_empty() => "Body".to_owned(),
        ApiCheckTarget::Body => format!("Body field {property}"),
    };
    let phrase = check.operator.phrase();
    if !check.operator.needs_expected() {
        return format!("{subject} {phrase}");
    }
    let unit = if check.target == ApiCheckTarget::ResponseTime {
        " ms"
    } else {
        ""
    };
    format!("{subject} {phrase} {}{unit}", check.expected.trim())
}

struct Outcome {
    passed: bool,
    actual: Option<String>,
    message: Option<String>,
}

impl Outcome {
    fn compared(passed: bool, actual: impl Into<String>) -> Self {
        Self {
            passed,
            actual: Some(actual.into()),
            message: None,
        }
    }

    fn explained(passed: bool, message: &str) -> Self {
        Self {
            passed,
            actual: None,
            message: Some(message.to_owned()),
        }
    }
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn json_equals(actual: &Value, expected: &str) -> bool {
    if let Value::String(text) = actual
        && text == expected
    {
        return true;
    }
    let Ok(parsed) = serde_json::from_str::<Value>(expected) else {
        return false;
    };
    match (actual, &parsed) {
        // 1 and 1.0 are the same number to the person writing the check.
        (Value::Number(left), Value::Number(right)) => {
            left == right || left.as_f64() == right.as_f64()
        }
        _ => *actual == parsed,
    }
}

fn json_contains(actual: &Value, expected: &str) -> bool {
    match actual {
        Value::Array(items) => items.iter().any(|item| json_equals(item, expected)),
        Value::Object(object) => object.contains_key(expected),
        other => value_text(other).contains(expected),
    }
}

fn evaluate_value(check: &ApiCheck, actual: &Value, expected: &str) -> Outcome {
    use ApiCheckOperator as Operator;
    let text = value_text(actual);
    let passed = match check.operator {
        Operator::Equals => json_equals(actual, expected),
        Operator::NotEquals => !json_equals(actual, expected),
        Operator::Contains => json_contains(actual, expected),
        Operator::NotContains => !json_contains(actual, expected),
        Operator::Exists => true,
        Operator::NotExists => false,
        Operator::LessThan | Operator::GreaterThan => {
            let (Some(actual), Ok(expected)) = (number(actual), expected.parse::<f64>()) else {
                return Outcome {
                    passed: false,
                    actual: Some(text),
                    message: Some("The value is not a number.".to_owned()),
                };
            };
            if check.operator == Operator::LessThan {
                actual < expected
            } else {
                actual > expected
            }
        }
    };
    Outcome::compared(passed, text)
}

fn evaluate_header(check: &ApiCheck, response: &ApiHttpResponse, expected: &str) -> Outcome {
    use ApiCheckOperator as Operator;
    let values = response
        .headers
        .iter()
        .filter(|header| header.name.eq_ignore_ascii_case(check.property.trim()))
        .map(|header| header.value.trim())
        .collect::<Vec<_>>();
    if values.is_empty() {
        return Outcome::explained(
            check.operator == Operator::NotExists,
            "The response does not have this header.",
        );
    }
    let passed = match check.operator {
        Operator::Equals => values.contains(&expected),
        Operator::NotEquals => !values.contains(&expected),
        Operator::Contains => values.iter().any(|value| value.contains(expected)),
        Operator::NotContains => !values.iter().any(|value| value.contains(expected)),
        Operator::Exists => true,
        Operator::NotExists | Operator::LessThan | Operator::GreaterThan => false,
    };
    Outcome::compared(passed, values.join(", "))
}

fn evaluate_body(
    check: &ApiCheck,
    response: &ApiHttpResponse,
    json: Option<&Value>,
    expected: &str,
) -> Outcome {
    use ApiCheckOperator as Operator;
    let Some(text) = response.body_text.as_deref() else {
        return Outcome::explained(false, "The response body is not text.");
    };
    let path = match parse_path(&check.property) {
        Ok(path) => path,
        Err(error) => return Outcome::explained(false, &error.to_string()),
    };
    if path.is_empty() {
        let text = text.trim();
        return match check.operator {
            Operator::Exists => Outcome::compared(!text.is_empty(), text),
            Operator::NotExists => Outcome::compared(text.is_empty(), text),
            Operator::Contains => Outcome::compared(text.contains(expected), text),
            Operator::NotContains => Outcome::compared(!text.contains(expected), text),
            _ => match json {
                Some(json) => evaluate_value(check, json, expected),
                None => evaluate_value(check, &Value::String(text.to_owned()), expected),
            },
        };
    }
    let Some(json) = json else {
        return Outcome::explained(false, "The response body is not JSON.");
    };
    match lookup(json, &path) {
        Some(value) => evaluate_value(check, value, expected),
        None => Outcome::explained(
            check.operator == Operator::NotExists,
            "The response does not have this field.",
        ),
    }
}

fn presentable(text: &str, secrets: &[String]) -> String {
    let mut text = text.to_owned();
    for secret in secrets.iter().filter(|secret| secret.len() >= 4) {
        text = text.replace(secret, "[secret]");
    }
    if text.chars().count() > MAX_ACTUAL_CHARS {
        text = text.chars().take(MAX_ACTUAL_CHARS).collect::<String>() + "…";
    }
    text
}

/// Evaluate checks against a response. `expected` holds the resolved value of
/// each check, in the same order.
fn evaluate(
    checks: &[ApiCheck],
    expected: &[String],
    response: &ApiHttpResponse,
    secrets: &[String],
) -> Vec<ApiCheckResult> {
    let json = response
        .body_text
        .as_deref()
        .filter(|_| {
            checks
                .iter()
                .any(|check| check.target == ApiCheckTarget::Body)
        })
        .and_then(|text| serde_json::from_str::<Value>(text).ok());
    checks
        .iter()
        .zip(expected)
        .map(|(check, expected)| {
            let expected = expected.trim();
            let outcome = match check.target {
                ApiCheckTarget::Status => {
                    let status = response.status;
                    let limit = expected.parse::<u16>().unwrap_or_default();
                    let passed = match check.operator {
                        ApiCheckOperator::NotEquals => !status_matches(status, expected),
                        ApiCheckOperator::LessThan => status < limit,
                        ApiCheckOperator::GreaterThan => status > limit,
                        _ => status_matches(status, expected),
                    };
                    Outcome::compared(passed, status.to_string())
                }
                ApiCheckTarget::ResponseTime => {
                    let limit = expected.parse::<u64>().unwrap_or_default();
                    let passed = if check.operator == ApiCheckOperator::LessThan {
                        response.duration_ms < limit
                    } else {
                        response.duration_ms > limit
                    };
                    Outcome::compared(passed, format!("{} ms", response.duration_ms))
                }
                ApiCheckTarget::Header => evaluate_header(check, response, expected),
                ApiCheckTarget::Body => evaluate_body(check, response, json.as_ref(), expected),
            };
            ApiCheckResult {
                id: check.id.clone(),
                label: label(check),
                passed: outcome.passed,
                actual: outcome.actual.map(|text| presentable(&text, secrets)),
                message: outcome.message,
            }
        })
        .collect()
}

impl Engine {
    /// Send a prepared, approved request and hold its response against the
    /// checks. Checks are resolved first, so a broken check never sends.
    pub async fn api_run_prepared(&self, input: ApiRunInput) -> Result<ApiRunResult, EngineError> {
        let (_root, project_key) = self.api_context().await?;
        validate_checks(&input.checks)?;
        let (variables, missing, secrets) = build_variables(
            &self.inner_api_runtime(),
            &project_key,
            &input.variables,
        )?;
        let expected = input
            .checks
            .iter()
            .map(|check| {
                if !check.operator.needs_expected() {
                    return Ok(String::new());
                }
                let value = substitute_template(&check.expected, &variables, &missing)?;
                // A resolved value may itself hold "{{", which is plain text here.
                if !value.contains("{{") {
                    validate_check(check, &value)?;
                }
                Ok(value)
            })
            .collect::<Result<Vec<_>, EngineError>>()?;
        let response = self.api_execute_prepared(&input.prepared_id).await?;
        let checks = evaluate(&input.checks, &expected, &response, &secrets);
        Ok(ApiRunResult { response, checks })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_http::ApiHttpHeader;

    fn response(status: u16, body: &str) -> ApiHttpResponse {
        ApiHttpResponse {
            status,
            status_text: String::new(),
            headers: vec![
                ApiHttpHeader {
                    name: "content-type".to_owned(),
                    value: "application/json; charset=utf-8".to_owned(),
                },
                ApiHttpHeader {
                    name: "set-cookie".to_owned(),
                    value: "a=1".to_owned(),
                },
                ApiHttpHeader {
                    name: "set-cookie".to_owned(),
                    value: "b=2".to_owned(),
                },
            ],
            body_text: Some(body.to_owned()),
            body_base64: None,
            body_bytes: body.len(),
            duration_ms: 120,
            final_url: String::new(),
        }
    }

    fn check(
        target: ApiCheckTarget,
        property: &str,
        operator: ApiCheckOperator,
        expected: &str,
    ) -> ApiCheck {
        ApiCheck {
            id: "check".to_owned(),
            target,
            property: property.to_owned(),
            operator,
            expected: expected.to_owned(),
        }
    }

    fn run(check: ApiCheck, response: &ApiHttpResponse) -> ApiCheckResult {
        validate_checks(std::slice::from_ref(&check)).unwrap();
        let expected = vec![check.expected.clone()];
        evaluate(&[check], &expected, response, &["hemlig-nyckel".to_owned()]).remove(0)
    }

    const BODY: &str = r#"{"data":{"items":[{"id":7,"name":"Ada"},{"id":8,"name":"Bo"}],"total":2,"next":null,"price":1.50,"a.b":true},"tags":["new","sale"],"echo":"key hemlig-nyckel"}"#;

    #[test]
    fn status_and_time_checks_compare_numbers_and_groups() {
        use ApiCheckOperator::*;
        use ApiCheckTarget::*;
        let response = response(201, BODY);
        for (target, operator, expected, passed) in [
            (Status, Equals, "201", true),
            (Status, Equals, "200", false),
            (Status, Equals, "2xx", true),
            (Status, Equals, "4xx", false),
            (Status, NotEquals, "5XX", true),
            (Status, LessThan, "300", true),
            (Status, GreaterThan, "201", false),
            (ResponseTime, LessThan, "500", true),
            (ResponseTime, LessThan, "120", false),
            (ResponseTime, GreaterThan, "100", true),
        ] {
            let result = run(check(target, "", operator, expected), &response);
            assert_eq!(result.passed, passed, "{}", result.label);
        }
        let result = run(check(ResponseTime, "", LessThan, "100"), &response);
        assert_eq!(result.label, "Response time is less than 100 ms");
        assert_eq!(result.actual.as_deref(), Some("120 ms"));
    }

    #[test]
    fn header_checks_ignore_name_case_and_see_every_value() {
        use ApiCheckOperator::*;
        let response = response(200, "{}");
        for (name, operator, expected, passed) in [
            ("Content-Type", Contains, "application/json", true),
            ("Content-Type", Equals, "application/json", false),
            ("Set-Cookie", Equals, "b=2", true),
            ("Set-Cookie", NotContains, "c=", true),
            ("X-Missing", NotExists, "", true),
            ("X-Missing", Exists, "", false),
            ("X-Missing", NotEquals, "a", false),
        ] {
            let result = run(
                check(ApiCheckTarget::Header, name, operator, expected),
                &response,
            );
            assert_eq!(result.passed, passed, "{}", result.label);
        }
    }

    #[test]
    fn body_checks_follow_paths_and_compare_json_values() {
        use ApiCheckOperator::*;
        let response = response(200, BODY);
        for (path, operator, expected, passed) in [
            ("data.items[0].name", Equals, "Ada", true),
            ("$.data.items[1].id", Equals, "8", true),
            ("data.items.0.id", Equals, "7", true),
            ("data['a.b']", Equals, "true", true),
            ("data.price", Equals, "1.5", true),
            ("data.total", GreaterThan, "1", true),
            ("data.total", LessThan, "2", false),
            ("data.next", Equals, "null", true),
            ("data.next", Exists, "", true),
            ("data.items[9]", Exists, "", false),
            ("data.items[9]", NotExists, "", true),
            ("data.items[9]", NotEquals, "x", false),
            ("tags", Contains, "sale", true),
            ("tags", Equals, r#"["new","sale"]"#, true),
            ("data", Contains, "total", true),
            ("data.items[0].name", LessThan, "3", false),
            ("", Contains, "\"total\":2", true),
        ] {
            let result = run(
                check(ApiCheckTarget::Body, path, operator, expected),
                &response,
            );
            assert_eq!(result.passed, passed, "{}", result.label);
        }
    }

    #[test]
    fn body_checks_explain_non_json_and_binary_bodies() {
        use ApiCheckOperator::*;
        let mut plain = response(200, "pong");
        let result = run(check(ApiCheckTarget::Body, "", Equals, "pong"), &plain);
        assert!(result.passed);
        let result = run(check(ApiCheckTarget::Body, "id", NotExists, ""), &plain);
        assert!(!result.passed);
        assert!(result.message.unwrap().contains("not JSON"));
        plain.body_text = None;
        let result = run(check(ApiCheckTarget::Body, "", Exists, ""), &plain);
        assert!(result.message.unwrap().contains("not text"));
    }

    #[test]
    fn results_hide_known_secrets_and_stay_short() {
        let mut long = response(200, BODY);
        let result = run(
            check(ApiCheckTarget::Body, "echo", ApiCheckOperator::Exists, ""),
            &long,
        );
        assert_eq!(result.actual.as_deref(), Some("key [secret]"));
        long.body_text = Some("å".repeat(5_000));
        let result = run(
            check(ApiCheckTarget::Body, "", ApiCheckOperator::Exists, ""),
            &long,
        );
        assert_eq!(
            result.actual.unwrap().chars().count(),
            MAX_ACTUAL_CHARS + 1
        );
    }

    #[test]
    fn checks_that_cannot_work_are_refused() {
        use ApiCheckOperator::*;
        use ApiCheckTarget::*;
        for (target, property, operator, expected) in [
            (Status, "", Equals, ""),
            (Status, "", Equals, "okay"),
            (Status, "", LessThan, "2xx"),
            (Status, "", Contains, "200"),
            (ResponseTime, "", LessThan, "fast"),
            (ResponseTime, "", Equals, "5"),
            (Header, " ", Exists, ""),
            (Header, "x", LessThan, "5"),
            (Body, "a..b", Exists, ""),
            (Body, "a[x]", Exists, ""),
            (Body, "a[0]b", Exists, ""),
            (Body, "a", GreaterThan, "x"),
        ] {
            let check = check(target, property, operator, expected);
            assert!(
                validate_checks(std::slice::from_ref(&check)).is_err(),
                "{check:?}"
            );
        }
        let templated = check(Status, "", Equals, "{{expectedStatus}}");
        assert!(validate_checks(&[templated.clone()]).is_ok());
        assert!(validate_checks(&[templated.clone(), templated]).is_err());
    }
}
