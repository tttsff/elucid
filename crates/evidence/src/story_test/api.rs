use super::recording::{HttpCall, parse_story, relative_page_path};
use super::safety::{field_is_sensitive, looks_sensitive_text, placeholder_id, safe_to_write};
use super::{
    GeneratedStoryTest, StoryTestError, StoryTestInput, StoryTestKind, StoryTestPlaceholder,
    StoryTestRequestChoice, StoryTestRunner, StoryTestRunnerChoice, slug_label,
};
use engine_domain::{Payload, RedactionState, StepKind};
use serde_json::Value;
use std::collections::BTreeMap;

pub fn generate(input: StoryTestInput<'_>) -> Result<GeneratedStoryTest, StoryTestError> {
    let selected = parse_story(input.selected);
    let mut calls = selected.http.clone();
    if calls.is_empty() {
        for story_step in &input.selected.steps {
            if story_step.step.kind == StepKind::HttpServer {
                let parsed = parse_story(&engine_domain::Story {
                    action: input.selected.action.clone(),
                    steps: vec![story_step.clone()],
                });
                calls.extend(parsed.http);
            }
        }
    }
    if calls.is_empty() {
        return Err(StoryTestError::Invalid(
            "This story has no HTTP request to turn into an API test.".to_owned(),
        ));
    }
    let requests: Vec<StoryTestRequestChoice> = calls
        .iter()
        .map(|call| StoryTestRequestChoice {
            step_id: call.step_id.clone(),
            label: format!("{} {}", call.method, call.path),
        })
        .collect();
    let chosen = input
        .options
        .request_step_id
        .as_deref()
        .and_then(|id| calls.iter().find(|call| call.step_id == id))
        .or_else(|| {
            calls
                .iter()
                .find(|call| matches!(call.method.as_str(), "POST" | "PUT" | "PATCH" | "DELETE"))
        })
        .unwrap_or(&calls[0]);

    let runner = input.options.runner.unwrap_or(input.setup.default_runner);
    let runner = if runner == StoryTestRunner::Playwright && !input.setup.has_playwright {
        if input.setup.runners.contains(&StoryTestRunner::Vitest) {
            StoryTestRunner::Vitest
        } else if input.setup.runners.contains(&StoryTestRunner::Jest) {
            StoryTestRunner::Jest
        } else if input.setup.runners.contains(&StoryTestRunner::Pytest) {
            StoryTestRunner::Pytest
        } else {
            StoryTestRunner::NodeTest
        }
    } else {
        runner
    };

    let mut notes = input.setup.notes.clone();
    notes.push(
        "Cookies and authorization headers are not recorded. Add them in the test if the request needs them."
            .to_owned(),
    );

    let mut placeholders = Vec::new();
    let body = request_body(
        chosen,
        input.payloads,
        &input.options.values,
        &mut placeholders,
        &mut notes,
    );
    let response = response_shape(chosen, input.payloads);
    let path = request_path(chosen, selected.page_url.as_deref());
    let content = emit(
        runner,
        input.setup.language == "ts",
        chosen,
        &path,
        body.as_deref(),
        response.as_ref(),
        input.setup,
    );
    let ext = match runner {
        StoryTestRunner::Pytest => "py",
        StoryTestRunner::Jest => "cjs",
        _ if input.setup.language == "ts" && runner != StoryTestRunner::NodeTest => "ts",
        _ => "js",
    };
    let suffix = if runner == StoryTestRunner::Pytest {
        "_test".to_owned()
    } else {
        input.setup.suffix.clone()
    };
    let file_name = if runner == StoryTestRunner::Pytest {
        format!(
            "test_{}.py",
            slug_label(&format!("{}-{}", chosen.method, chosen.path)).replace('-', "_")
        )
    } else {
        format!(
            "{}-{}{suffix}.{ext}",
            slug_label(&chosen.method),
            slug_label(&chosen.path),
        )
    };
    let relative = if runner == StoryTestRunner::Pytest {
        file_name
    } else {
        format!("{}/{}", input.setup.test_dir, file_name)
    };
    Ok(GeneratedStoryTest {
        path: input.setup.join(&relative),
        content,
        language: if ext == "py" {
            "python".to_owned()
        } else if ext == "ts" {
            "typescript".to_owned()
        } else {
            "javascript".to_owned()
        },
        notes,
        placeholders,
        runners: input
            .setup
            .runners
            .iter()
            .copied()
            .map(|id| StoryTestRunnerChoice {
                id,
                label: id.label().to_owned(),
            })
            .collect(),
        requests,
        earlier_count: 0,
        kind: StoryTestKind::Api,
        runner: Some(runner),
    })
}

fn request_path(call: &HttpCall, page_url: Option<&str>) -> String {
    if let Some(path) = relative_page_path(&call.url) {
        return path;
    }
    let _ = page_url;
    call.path.clone()
}

fn request_body(
    call: &HttpCall,
    payloads: &dyn Fn(&str) -> Option<Payload>,
    values: &BTreeMap<String, String>,
    placeholders: &mut Vec<StoryTestPlaceholder>,
    notes: &mut Vec<String>,
) -> Option<String> {
    let mutating = matches!(call.method.as_str(), "POST" | "PUT" | "PATCH");
    let Some(hash) = &call.request_label else {
        if mutating {
            placeholders.push(StoryTestPlaceholder {
                id: "request-body".to_owned(),
                label: "request body".to_owned(),
                confidential: false,
                env_var: None,
            });
            notes.push(
                "The request body was not recorded. Fill in the placeholder before running the test."
                    .to_owned(),
            );
            return Some(placeholder_body("request body", values));
        }
        return None;
    };
    let Some(payload) = payloads(hash) else {
        if mutating {
            notes.push("The recorded request body is no longer available.".to_owned());
            return Some(placeholder_body("request body", values));
        }
        return None;
    };
    if payload.truncated || payload.redaction != RedactionState::Clean {
        notes.push(
            "The recorded request body was truncated or masked, so the test uses a placeholder."
                .to_owned(),
        );
        placeholders.push(StoryTestPlaceholder {
            id: "request-body".to_owned(),
            label: "request body".to_owned(),
            confidential: payload.redaction != RedactionState::Clean,
            env_var: None,
        });
        return Some(placeholder_body("request body", values));
    }
    let text = String::from_utf8_lossy(&payload.content);
    if looks_sensitive_text(&text) && serde_json::from_str::<Value>(&text).is_err() {
        notes.push(
            "The recorded request body looked sensitive, so the test uses a placeholder."
                .to_owned(),
        );
        return Some(placeholder_body("request body", values));
    }
    if let Ok(json) = serde_json::from_str::<Value>(&text) {
        let sanitized = sanitize_json(&json, placeholders, 0);
        return Some(serde_json::to_string_pretty(&sanitized).unwrap_or_else(|_| "{}".to_owned()));
    }
    if text.contains('=') && !text.contains('\n') {
        return Some(sanitize_form(&text, values, placeholders));
    }
    if safe_to_write(&text) {
        Some(text.into_owned())
    } else {
        Some(placeholder_body("request body", values))
    }
}

fn placeholder_body(label: &str, values: &BTreeMap<String, String>) -> String {
    if let Some(value) = values.get("request-body")
        && safe_to_write(value)
    {
        return value.clone();
    }
    format!("TODO_BODY:{label}")
}

fn sanitize_json(
    value: &Value,
    placeholders: &mut Vec<StoryTestPlaceholder>,
    index: usize,
) -> Value {
    match value {
        Value::Object(map) => {
            let mut next = serde_json::Map::new();
            for (key, child) in map {
                if field_is_sensitive(key) {
                    let id = placeholder_id(key, placeholders.len() + index + 1);
                    placeholders.push(StoryTestPlaceholder {
                        id: id.clone(),
                        label: key.clone(),
                        confidential: true,
                        env_var: Some(super::safety::env_var_for(key)),
                    });
                    next.insert(key.clone(), Value::String(format!("TODO:{key}")));
                } else {
                    next.insert(key.clone(), sanitize_json(child, placeholders, index + 1));
                }
            }
            Value::Object(next)
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| sanitize_json(item, placeholders, index + 1))
                .collect(),
        ),
        Value::String(text) if looks_sensitive_text(text) => {
            let id = placeholder_id("value", placeholders.len() + 1);
            placeholders.push(StoryTestPlaceholder {
                id,
                label: "value".to_owned(),
                confidential: true,
                env_var: None,
            });
            Value::String("TODO:value".to_owned())
        }
        other => other.clone(),
    }
}

fn sanitize_form(
    text: &str,
    values: &BTreeMap<String, String>,
    placeholders: &mut Vec<StoryTestPlaceholder>,
) -> String {
    let mut parts = Vec::new();
    for pair in text.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if field_is_sensitive(key) || looks_sensitive_text(value) {
            placeholders.push(StoryTestPlaceholder {
                id: placeholder_id(key, placeholders.len() + 1),
                label: key.to_owned(),
                confidential: field_is_sensitive(key),
                env_var: field_is_sensitive(key).then(|| super::safety::env_var_for(key)),
            });
            let filled = values
                .get(key)
                .filter(|value| safe_to_write(value))
                .cloned()
                .unwrap_or_else(|| format!("TODO:{key}"));
            parts.push(format!("{key}={filled}"));
        } else {
            parts.push(pair.to_owned());
        }
    }
    parts.join("&")
}

fn response_shape(call: &HttpCall, payloads: &dyn Fn(&str) -> Option<Payload>) -> Option<Value> {
    let hash = call.response_label.as_ref()?;
    let payload = payloads(hash)?;
    if payload.truncated || payload.redaction == RedactionState::Redacted {
        return None;
    }
    let text = String::from_utf8(payload.content).ok()?;
    let json: Value = serde_json::from_str(&text).ok()?;
    Some(shape_of(&json))
}

fn shape_of(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut next = serde_json::Map::new();
            for (key, child) in map {
                if field_is_sensitive(key) {
                    next.insert(key.clone(), Value::String("present".to_owned()));
                } else {
                    next.insert(key.clone(), shape_of(child));
                }
            }
            Value::Object(next)
        }
        Value::Array(items) => Value::Array(items.first().map(shape_of).into_iter().collect()),
        Value::String(_) => Value::String("string".to_owned()),
        Value::Number(_) => Value::String("number".to_owned()),
        Value::Bool(_) => Value::String("boolean".to_owned()),
        Value::Null => Value::String("null".to_owned()),
    }
}

fn emit(
    runner: StoryTestRunner,
    typescript: bool,
    call: &HttpCall,
    path: &str,
    body: Option<&str>,
    shape: Option<&Value>,
    setup: &super::setup::TestSetup,
) -> String {
    let status = expected_status(call);
    let base = setup
        .base_url
        .clone()
        .or_else(|| setup.port.map(|port| format!("http://localhost:{port}")))
        .unwrap_or_else(|| "http://localhost:3000".to_owned());
    match runner {
        StoryTestRunner::Playwright => {
            emit_playwright(typescript, call, path, body, shape, status, setup)
        }
        StoryTestRunner::Vitest => emit_js(runner, call, path, body, shape, status, &base),
        StoryTestRunner::Jest => emit_js(runner, call, path, body, shape, status, &base),
        StoryTestRunner::NodeTest => emit_node(call, path, body, shape, status, &base),
        StoryTestRunner::Pytest => emit_pytest(call, path, body, shape, status, &base),
    }
}

fn expected_status(call: &HttpCall) -> String {
    if call.failed || call.status.is_some_and(|code| code >= 500) {
        "success".to_owned()
    } else if let Some(code) = call.status {
        code.to_string()
    } else {
        "success".to_owned()
    }
}

fn emit_playwright(
    typescript: bool,
    call: &HttpCall,
    path: &str,
    body: Option<&str>,
    shape: Option<&Value>,
    status: String,
    setup: &super::setup::TestSetup,
) -> String {
    let mut out = String::from("import { expect, test } from '@playwright/test'\n\n");
    if setup.base_url.is_none() {
        let port = setup.port.unwrap_or(3000);
        out.push_str(&format!(
            "test.use({{ baseURL: process.env.BASE_URL ?? 'http://localhost:{port}' }})\n\n"
        ));
    }
    out.push_str(&format!(
        "test('{} {}', async ({{ request }}) => {{\n",
        call.method, path
    ));
    out.push_str(&format!(
        "  const response = await request.fetch({}, {{\n    method: {},\n",
        js(path),
        js(&call.method)
    ));
    if let Some(body) = body {
        if body.starts_with("TODO_BODY:") {
            out.push_str("    data: todo('request body'),\n");
        } else if body.trim_start().starts_with('{') || body.trim_start().starts_with('[') {
            out.push_str(&format!("    data: {},\n", body));
        } else {
            out.push_str(&format!("    data: {},\n", js(body)));
        }
    }
    out.push_str("  })\n");
    emit_status_js(&mut out, &status, "response");
    emit_shape_js(&mut out, shape, typescript);
    out.push_str("})\n");
    if body.is_some_and(|body| body.starts_with("TODO_BODY:")) {
        let helper = if typescript {
            "function todo(name: string): never {\n"
        } else {
            "function todo(name) {\n"
        };
        out.push_str(&format!(
            "\n{helper}  throw new Error(`Fill in the ${{name}}. The recording did not store it.`)\n}}\n"
        ));
    }
    out
}

fn emit_js(
    runner: StoryTestRunner,
    call: &HttpCall,
    path: &str,
    body: Option<&str>,
    shape: Option<&Value>,
    status: String,
    base: &str,
) -> String {
    let mut out = String::new();
    if runner == StoryTestRunner::Vitest {
        out.push_str("// @vitest-environment node\nimport { expect, test } from 'vitest'\n\n");
    } else if runner == StoryTestRunner::Jest {
        out.push_str("/**\n * @jest-environment node\n */\n\n");
    }
    out.push_str(&format!(
        "const baseURL = appBase({})\n\nfunction appBase(fallback) {{\n  const candidate = process.env.STORY_TEST_BASE_URL || process.env.BASE_URL\n  return candidate && /^https?:\\/\\//.test(candidate) ? candidate : fallback\n}}\n\n",
        js(base)
    ));
    out.push_str(&format!(
        "test('{} {}', async () => {{\n",
        call.method, path
    ));
    out.push_str(&format!(
        "  const response = await fetch(new URL({}, baseURL), {{\n    method: {},\n",
        js(path),
        js(&call.method)
    ));
    if let Some(body) = body {
        out.push_str("    headers: { 'content-type': 'application/json' },\n");
        if body.starts_with("TODO_BODY:") {
            out.push_str("    body: todo('request body'),\n");
        } else {
            out.push_str(&format!(
                "    body: JSON.stringify({}),\n",
                json_or_string(body)
            ));
        }
    }
    out.push_str("  })\n");
    emit_status_js(&mut out, &status, "response");
    emit_shape_fetch(&mut out, shape);
    out.push_str("})\n");
    if body.is_some_and(|body| body.starts_with("TODO_BODY:")) {
        out.push_str(
            "\nfunction todo(name) {\n  throw new Error(`Fill in the ${name}. The recording did not store it.`)\n}\n",
        );
    }
    out
}

fn emit_node(
    call: &HttpCall,
    path: &str,
    body: Option<&str>,
    shape: Option<&Value>,
    status: String,
    base: &str,
) -> String {
    let mut out =
        String::from("import assert from 'node:assert/strict'\nimport test from 'node:test'\n\n");
    out.push_str(&format!(
        "const baseURL = appBase({})\n\nfunction appBase(fallback) {{\n  const candidate = process.env.STORY_TEST_BASE_URL || process.env.BASE_URL\n  return candidate && /^https?:\\/\\//.test(candidate) ? candidate : fallback\n}}\n\n",
        js(base)
    ));
    out.push_str(&format!(
        "test('{} {}', async () => {{\n",
        call.method, path
    ));
    out.push_str(&format!(
        "  const response = await fetch(new URL({}, baseURL), {{\n    method: {},\n",
        js(path),
        js(&call.method)
    ));
    if let Some(body) = body {
        out.push_str("    headers: { 'content-type': 'application/json' },\n");
        if body.starts_with("TODO_BODY:") {
            out.push_str("    body: todo('request body'),\n");
        } else {
            out.push_str(&format!(
                "    body: JSON.stringify({}),\n",
                json_or_string(body)
            ));
        }
    }
    out.push_str("  })\n");
    if status == "success" {
        out.push_str("  assert.equal(response.ok, true)\n");
    } else {
        out.push_str(&format!("  assert.equal(response.status, {status})\n"));
    }
    if shape.is_some() {
        out.push_str("  const payload = await response.json()\n");
        out.push_str("  assert.equal(typeof payload, 'object')\n");
    }
    out.push_str("})\n");
    if body.is_some_and(|body| body.starts_with("TODO_BODY:")) {
        out.push_str(
            "\nfunction todo(name) {\n  throw new Error(`Fill in the ${name}. The recording did not store it.`)\n}\n",
        );
    }
    out
}

fn emit_pytest(
    call: &HttpCall,
    path: &str,
    body: Option<&str>,
    shape: Option<&Value>,
    status: String,
    base: &str,
) -> String {
    let mut out = String::from("import json\nimport os\nimport urllib.request\n\n");
    out.push_str(&format!(
        "BASE_URL = os.environ.get('STORY_TEST_BASE_URL') or os.environ.get('BASE_URL') or {}\nif not BASE_URL.startswith('http'):\n    BASE_URL = {}\n\n",
        py(base),
        py(base)
    ));
    out.push_str(&format!(
        "def test_{}():\n",
        slug_label(&format!("{}-{}", call.method, path)).replace('-', "_")
    ));
    out.push_str(&format!(
        "    request = urllib.request.Request(BASE_URL + {}, method={})\n",
        py(path),
        py(&call.method)
    ));
    if let Some(body) = body {
        if body.starts_with("TODO_BODY:") {
            out.push_str("    raise RuntimeError('Fill in the request body. The recording did not store it.')\n");
            return out;
        }
        out.push_str("    request.add_header('content-type', 'application/json')\n");
        out.push_str(&format!(
            "    request.data = json.dumps({}).encode()\n",
            py_json(body)
        ));
    }
    out.push_str("    with urllib.request.urlopen(request) as response:\n");
    if status == "success" {
        out.push_str("        assert 200 <= response.status < 300\n");
    } else {
        out.push_str(&format!("        assert response.status == {status}\n"));
    }
    if shape.is_some() {
        out.push_str("        payload = json.loads(response.read().decode())\n");
        out.push_str("        assert isinstance(payload, (dict, list))\n");
    }
    out
}

fn emit_status_js(out: &mut String, status: &str, name: &str) {
    if status == "success" {
        out.push_str(&format!("  expect({name}.ok).toBeTruthy()\n"));
    } else {
        out.push_str(&format!("  expect({name}.status).toBe({status})\n"));
    }
}

fn emit_shape_js(out: &mut String, shape: Option<&Value>, _typescript: bool) {
    let Some(shape) = shape else {
        return;
    };
    out.push_str("  const payload = await response.json()\n");
    emit_shape_asserts(out, shape, "payload");
}

fn emit_shape_fetch(out: &mut String, shape: Option<&Value>) {
    let Some(shape) = shape else {
        return;
    };
    out.push_str("  const payload = await response.json()\n");
    emit_shape_asserts(out, shape, "payload");
}

fn emit_shape_asserts(out: &mut String, shape: &Value, expr: &str) {
    match shape {
        Value::Object(map) => {
            out.push_str(&format!("  expect({expr}).toEqual(expect.any(Object))\n"));
            for (key, child) in map {
                if key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    emit_shape_asserts(out, child, &format!("{expr}.{key}"));
                }
            }
        }
        Value::Array(_) => {
            out.push_str(&format!("  expect(Array.isArray({expr})).toBeTruthy()\n"));
        }
        Value::String(kind) if kind == "present" => {
            out.push_str(&format!("  expect({expr}).toBeDefined()\n"));
        }
        Value::String(kind) => {
            out.push_str(&format!("  expect(typeof {expr}).toBe({})\n", js(kind)));
        }
        _ => {}
    }
}

fn json_or_string(body: &str) -> String {
    if body.trim_start().starts_with('{') || body.trim_start().starts_with('[') {
        body.to_owned()
    } else {
        js(body)
    }
}

fn js(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned())
}

fn py(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn py_json(body: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(body) {
        python_literal(&value)
    } else {
        py(body)
    }
}

fn python_literal(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let inner = map
                .iter()
                .map(|(key, child)| format!("{}: {}", py(key), python_literal(child)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{{{inner}}}")
        }
        Value::Array(items) => {
            let inner = items
                .iter()
                .map(python_literal)
                .collect::<Vec<_>>()
                .join(", ");
            format!("[{inner}]")
        }
        Value::String(text) => py(text),
        Value::Number(number) => number.to_string(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Null => "None".to_owned(),
    }
}
