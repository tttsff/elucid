use super::recording::{
    Element, Locator, RecordedAction, earlier_on_same_page, is_focus_only, parse_story,
    path_pattern, relative_page_path, same_origin_or_loopback,
};
use super::safety::{env_var_for, field_is_sensitive, placeholder_id, safe_to_write};
use super::setup::TestSetup;
use super::{
    GeneratedStoryTest, StoryTestError, StoryTestInput, StoryTestKind, StoryTestPlaceholder,
    StoryTestRunner, slug_label,
};
use std::collections::BTreeMap;

pub fn generate(input: StoryTestInput<'_>) -> Result<GeneratedStoryTest, StoryTestError> {
    if input.selected.action.kind != engine_domain::ActionKind::Ui {
        return Err(StoryTestError::Invalid(
            "A browser test needs a UI action. Choose API test for an inbound request.".to_owned(),
        ));
    }
    let selected = parse_story(input.selected);
    let earlier_parsed: Vec<RecordedAction> = input.earlier.iter().map(parse_story).collect();
    let earlier = earlier_on_same_page(&selected, &earlier_parsed, input.options.include_earlier);
    let earlier_count = earlier.len();
    let mut actions: Vec<&RecordedAction> = earlier;
    actions.push(&selected);

    let mut notes = input.setup.notes.clone();
    if selected.old_recording || actions.iter().any(|action| action.old_recording) {
        notes.push(
            "This recording has no element descriptors. Locators were derived from labels and may need a manual fix."
                .to_owned(),
        );
    }
    notes.push(
        "Add an assertion for the visible result. The recording does not capture page text."
            .to_owned(),
    );

    let mut placeholders = Vec::new();
    let mut body = String::new();
    let start = start_path(&actions, &mut notes);
    let typescript = input.setup.language == "ts";
    emit_header(&mut body, input.setup, typescript, &start);
    body.push_str("  page.on('pageerror', (error) => {\n    throw error\n  })\n");
    if input.setup.base_url.is_some() {
        body.push_str(&format!("  await page.goto({})\n", js_string(&start)));
    } else {
        body.push_str(&format!(
            "  await page.goto(new URL({}, baseURL).href)\n",
            js_string(&start)
        ));
    }

    let mut fill_index = 0usize;
    let mut last_fill: BTreeMap<String, usize> = BTreeMap::new();
    let mut pending_http: Vec<(String, String, Option<u16>, bool, bool)> = Vec::new();

    for (action_index, action) in actions.iter().enumerate() {
        let lead_in = action_index + 1 < actions.len();
        if is_focus_only(action) {
            continue;
        }
        if action.label.starts_with("Load ") {
            if let Some(url) = action.navigations.first().or(action.page_url.as_ref())
                && let Some(path) = relative_page_path(url)
            {
                body.push_str(&format!(
                    "  await expect(page).toHaveURL(new RegExp({}))\n",
                    js_string(&path_pattern(&path))
                ));
            }
            continue;
        }

        let collapsed = collapse_events(action);
        let mut clicked_submit = false;
        for event in &collapsed {
            match event.kind.as_str() {
                "fill" => {
                    fill_index += 1;
                    let key = event.field_key.clone();
                    if let Some(previous) = last_fill.get(&key) {
                        let _ = previous;
                    }
                    last_fill.insert(key, fill_index);
                    let placeholder = make_placeholder(event, fill_index, &input.options.values);
                    let value_expr = value_expression(&placeholder, &input.options.values);
                    placeholders.push(placeholder);
                    body.push_str(&format!("  await {}.fill({})\n", event.locator, value_expr));
                }
                "select" => {
                    fill_index += 1;
                    let placeholder = make_placeholder(event, fill_index, &input.options.values);
                    let value_expr = value_expression(&placeholder, &input.options.values);
                    placeholders.push(placeholder);
                    body.push_str(&format!(
                        "  await {}.selectOption({})\n",
                        event.locator, value_expr
                    ));
                }
                "file" => {
                    fill_index += 1;
                    let placeholder = make_placeholder(event, fill_index, &input.options.values);
                    let value_expr = value_expression(&placeholder, &input.options.values);
                    placeholders.push(placeholder);
                    body.push_str(&format!(
                        "  await {}.setInputFiles({})\n",
                        event.locator, value_expr
                    ));
                }
                "check" | "click" => {
                    emit_http_waits(&mut body, action, lead_in, &mut pending_http);
                    body.push_str(&format!("  await {}.click()\n", event.locator));
                    if event.submit {
                        clicked_submit = true;
                    }
                }
                "enter" => {
                    emit_http_waits(&mut body, action, lead_in, &mut pending_http);
                    body.push_str(&format!("  await {}.press('Enter')\n", event.locator));
                    clicked_submit = true;
                }
                "submit" if !clicked_submit => {
                    emit_http_waits(&mut body, action, lead_in, &mut pending_http);
                    body.push_str("  await page.keyboard.press('Enter')\n");
                    clicked_submit = true;
                }
                _ => {}
            }
        }
        if collapsed.is_empty() && action.label.starts_with("Click ") {
            let locator = locator_for_action(action, input.setup);
            emit_http_waits(&mut body, action, lead_in, &mut pending_http);
            body.push_str(&format!("  await {locator}.click()\n"));
        }
        emit_http_asserts(&mut body, &pending_http, lead_in, &mut notes);
        pending_http.clear();
        if let Some(url) = action.navigations.last()
            && let Some(path) = relative_page_path(url)
        {
            body.push_str(&format!(
                "  await expect(page).toHaveURL(new RegExp({}))\n",
                js_string(&path_pattern(&path))
            ));
        }
    }

    body.push_str("  // TODO: assert the visible result of this story.\n");
    body.push_str("})\n");

    let file_name = format!(
        "{}{}{}",
        slug_label(&input.selected.action.label),
        input.setup.suffix,
        if typescript { ".ts" } else { ".js" }
    );
    let path = input
        .setup
        .join(&format!("{}/{}", input.setup.test_dir, file_name));
    Ok(GeneratedStoryTest {
        path,
        content: body,
        language: if typescript {
            "typescript"
        } else {
            "javascript"
        }
        .to_owned(),
        notes,
        placeholders,
        runners: vec![super::StoryTestRunnerChoice {
            id: StoryTestRunner::Playwright,
            label: StoryTestRunner::Playwright.label().to_owned(),
        }],
        requests: Vec::new(),
        earlier_count,
        kind: StoryTestKind::Browser,
        runner: Some(StoryTestRunner::Playwright),
    })
}

struct CollapsedEvent {
    kind: String,
    locator: String,
    label: String,
    field_key: String,
    confidential: bool,
    submit: bool,
}

fn collapse_events(action: &RecordedAction) -> Vec<CollapsedEvent> {
    let mut events = Vec::new();
    let mut last_fill: Option<usize> = None;
    for event in &action.events {
        match event.event.as_str() {
            "focus" => {}
            "input" | "change" => {
                let element = event.element.as_ref().or(action.element.as_ref());
                let control = element
                    .map(|element| element.control.as_str())
                    .unwrap_or("text");
                let label = field_label(action, event.target.as_deref());
                let locator = locator_expr(element, action, &label, true);
                let confidential = element.is_some_and(|element| element.confidential)
                    || field_is_sensitive(&label);
                let kind = match control {
                    "select" => "select",
                    "checkbox" | "radio" => "check",
                    "file" => "file",
                    _ => "fill",
                };
                if kind == "fill" {
                    if let Some(index) = last_fill {
                        events[index] = CollapsedEvent {
                            kind: kind.to_owned(),
                            locator,
                            label: label.clone(),
                            field_key: label,
                            confidential,
                            submit: false,
                        };
                        continue;
                    }
                    last_fill = Some(events.len());
                } else {
                    last_fill = None;
                }
                events.push(CollapsedEvent {
                    kind: kind.to_owned(),
                    locator,
                    label: label.clone(),
                    field_key: label,
                    confidential,
                    submit: false,
                });
            }
            "click" => {
                last_fill = None;
                let element = event.element.as_ref().or(action.element.as_ref());
                let label = click_label(action, event.target.as_deref());
                events.push(CollapsedEvent {
                    kind: "click".to_owned(),
                    locator: locator_expr(element, action, &label, false),
                    label,
                    field_key: String::new(),
                    confidential: false,
                    submit: element.is_some_and(|element| {
                        element.input_type.as_deref() == Some("submit")
                            || element.control == "click"
                    }),
                });
            }
            "enter" => {
                last_fill = None;
                let element = event.element.as_ref().or(action.element.as_ref());
                let label = field_label(action, event.target.as_deref());
                events.push(CollapsedEvent {
                    kind: "enter".to_owned(),
                    locator: locator_expr(element, action, &label, true),
                    label,
                    field_key: String::new(),
                    confidential: false,
                    submit: true,
                });
            }
            "submit" => {
                last_fill = None;
                events.push(CollapsedEvent {
                    kind: "submit".to_owned(),
                    locator: String::new(),
                    label: action.label.clone(),
                    field_key: String::new(),
                    confidential: false,
                    submit: true,
                });
            }
            _ => {}
        }
    }
    if events.is_empty() {
        if action.label.starts_with("Type into ") || action.label.starts_with("Change ") {
            let label = quoted(&action.label).unwrap_or_else(|| action.label.clone());
            let element = action.element.as_ref();
            let control = element
                .map(|element| element.control.as_str())
                .unwrap_or("text");
            let kind = match control {
                "select" => "select",
                "checkbox" | "radio" => "check",
                "file" => "file",
                _ => "fill",
            };
            events.push(CollapsedEvent {
                kind: kind.to_owned(),
                locator: locator_expr(element, action, &label, true),
                field_key: label.clone(),
                confidential: element.is_some_and(|element| element.confidential)
                    || field_is_sensitive(&label),
                label,
                submit: false,
            });
        } else if action.label.starts_with("Click ") {
            let label = quoted(&action.label).unwrap_or_else(|| action.label.clone());
            events.push(CollapsedEvent {
                kind: "click".to_owned(),
                locator: locator_expr(action.element.as_ref(), action, &label, false),
                field_key: String::new(),
                confidential: false,
                label,
                submit: true,
            });
        }
    }
    events
}

fn emit_http_waits(
    body: &mut String,
    action: &RecordedAction,
    _lead_in: bool,
    pending: &mut Vec<(String, String, Option<u16>, bool, bool)>,
) {
    if !pending.is_empty() {
        return;
    }
    let mut count = 0usize;
    for call in &action.http {
        if count >= 5 {
            break;
        }
        if !call.injected && !same_origin_or_loopback(&call.url, action.page_url.as_deref()) {
            continue;
        }
        if !same_origin_or_loopback(&call.url, action.page_url.as_deref()) && !call.injected {
            continue;
        }
        count += 1;
        let name = format!("response{count}");
        body.push_str(&format!(
            "  const {name} = page.waitForResponse((response) => response.request().method() === {} && new RegExp({}).test(new URL(response.url()).pathname))\n",
            js_string(&call.method),
            js_string(&path_pattern(call.path.split('?').next().unwrap_or(&call.path))),
        ));
        pending.push((name, call.method.clone(), call.status, call.failed, false));
    }
}

fn emit_http_asserts(
    body: &mut String,
    pending: &[(String, String, Option<u16>, bool, bool)],
    lead_in: bool,
    notes: &mut Vec<String>,
) {
    for (name, method, status, failed, _) in pending {
        body.push_str(&format!("  await {name}\n"));
        if lead_in {
            continue;
        }
        if *failed || status.is_some_and(|code| code >= 500) {
            body.push_str(&format!(
                "  expect((await {name}).ok(), '{method} failed in the recording').toBeTruthy()\n"
            ));
        } else if let Some(code) = status {
            if *code >= 400 {
                notes.push(format!(
                    "The recording saw HTTP {code} for {method}. The test keeps that status."
                ));
            }
            body.push_str(&format!("  expect((await {name}).status()).toBe({code})\n"));
        } else {
            body.push_str(&format!("  expect((await {name}).ok()).toBeTruthy()\n"));
        }
    }
}

fn start_path(actions: &[&RecordedAction], notes: &mut Vec<String>) -> String {
    for action in actions {
        if let Some(url) = &action.page_url
            && let Some(path) = relative_page_path(url)
        {
            return path;
        }
    }
    notes.push("The recording has no page address. The test starts at /.".to_owned());
    "/".to_owned()
}

fn emit_header(body: &mut String, setup: &TestSetup, typescript: bool, _start: &str) {
    body.push_str("import { expect, test } from '@playwright/test'\n\n");
    if typescript {
        body.push_str("function todo(name: string): string {\n");
    } else {
        body.push_str("function todo(name) {\n");
    }
    body.push_str(
        "  throw new Error(`Fill in the value for \"${name}\". The recording did not store typed values.`)\n}\n\n",
    );
    if typescript {
        body.push_str("function requiredEnv(name: string): string {\n");
    } else {
        body.push_str("function requiredEnv(name) {\n");
    }
    body.push_str(
        "  const value = process.env[name]\n  if (!value) throw new Error(`Set ${name} before running this test.`)\n  return value\n}\n\n",
    );
    if typescript {
        body.push_str("function appBase(fallback: string): string {\n");
    } else {
        body.push_str("function appBase(fallback) {\n");
    }
    body.push_str(
        "  const candidate = process.env.STORY_TEST_BASE_URL || process.env.BASE_URL\n  return candidate && /^https?:\\/\\//.test(candidate) ? candidate : fallback\n}\n\n",
    );
    body.push_str("test('replays the recorded story', async ({ page }) => {\n");
    if setup.base_url.is_none() {
        let port = setup.port.unwrap_or(3000);
        body.push_str(&format!(
            "  const baseURL = appBase('http://localhost:{port}')\n"
        ));
    }
}

fn make_placeholder(
    event: &CollapsedEvent,
    index: usize,
    _values: &BTreeMap<String, String>,
) -> StoryTestPlaceholder {
    let confidential = event.confidential;
    StoryTestPlaceholder {
        id: placeholder_id(&event.label, index),
        label: event.label.clone(),
        confidential,
        env_var: confidential.then(|| env_var_for(&event.label)),
    }
}

fn value_expression(
    placeholder: &StoryTestPlaceholder,
    values: &BTreeMap<String, String>,
) -> String {
    if placeholder.confidential {
        let env = placeholder
            .env_var
            .clone()
            .unwrap_or_else(|| env_var_for(&placeholder.label));
        return format!("requiredEnv({})", js_string(&env));
    }
    if let Some(value) = values.get(&placeholder.id)
        && safe_to_write(value)
    {
        return js_string(value);
    }
    format!("todo({})", js_string(&placeholder.label))
}

fn locator_for_action(action: &RecordedAction, _setup: &TestSetup) -> String {
    let label = quoted(&action.label).unwrap_or_else(|| action.label.clone());
    locator_expr(action.element.as_ref(), action, &label, false)
}

fn locator_expr(
    element: Option<&Element>,
    action: &RecordedAction,
    label: &str,
    field: bool,
) -> String {
    if let Some(element) = element
        && let Some(expr) = best_locator(element)
    {
        return expr;
    }
    fallback_locator(action, label, field)
}

fn best_locator(element: &Element) -> Option<String> {
    let locator = element
        .locators
        .iter()
        .find(|locator| locator.count == Some(1))
        .or_else(|| element.locators.first())?;
    Some(emit_locator(locator))
}

fn emit_locator(locator: &Locator) -> String {
    let mut expr = match locator.by.as_str() {
        "testid" => {
            if locator.attribute.as_deref() == Some("data-testid") || locator.attribute.is_none() {
                format!(
                    "page.getByTestId({})",
                    js_string(locator.value.as_deref().unwrap_or(""))
                )
            } else {
                format!(
                    "page.locator({})",
                    js_string(&format!(
                        "[{}=\"{}\"]",
                        locator.attribute.as_deref().unwrap_or("data-testid"),
                        locator.value.as_deref().unwrap_or("").replace('"', "\\\"")
                    ))
                )
            }
        }
        "role" => {
            let role = locator.role.as_deref().unwrap_or("button");
            let name = locator.text.as_deref().unwrap_or("");
            if locator.exact {
                format!(
                    "page.getByRole({}, {{ name: {}, exact: true }})",
                    js_string(role),
                    js_string(name)
                )
            } else {
                format!(
                    "page.getByRole({}, {{ name: {} }})",
                    js_string(role),
                    js_string(name)
                )
            }
        }
        "label" => format!(
            "page.getByLabel({}{})",
            js_string(locator.text.as_deref().unwrap_or("")),
            if locator.exact {
                ", { exact: true }"
            } else {
                ""
            }
        ),
        "placeholder" => format!(
            "page.getByPlaceholder({}{})",
            js_string(locator.text.as_deref().unwrap_or("")),
            if locator.exact {
                ", { exact: true }"
            } else {
                ""
            }
        ),
        "text" => format!(
            "page.getByText({}{})",
            js_string(locator.text.as_deref().unwrap_or("")),
            if locator.exact {
                ", { exact: true }"
            } else {
                ""
            }
        ),
        _ => format!(
            "page.locator({})",
            js_string(locator.value.as_deref().unwrap_or("body"))
        ),
    };
    if locator.count.unwrap_or(1) > 1 {
        expr.push_str(&format!(".nth({})", locator.index));
    }
    expr
}

fn fallback_locator(action: &RecordedAction, label: &str, field: bool) -> String {
    if let Some(trigger) = &action.trigger
        && let Some((_, id)) = trigger.split_once('#')
        && !id.is_empty()
        && safe_to_write(id)
    {
        return format!("page.locator({})", js_string(&format!("#{id}")));
    }
    if field || action.label.starts_with("Type into ") || action.label.starts_with("Change ") {
        return format!("page.getByLabel({})", js_string(label));
    }
    format!(
        "page.getByRole('button', {{ name: {} }}).or(page.getByText({})).first()",
        js_string(label),
        js_string(label)
    )
}

fn field_label(action: &RecordedAction, target: Option<&str>) -> String {
    target
        .map(str::to_owned)
        .or_else(|| quoted(&action.label))
        .unwrap_or_else(|| action.label.clone())
}

fn click_label(action: &RecordedAction, target: Option<&str>) -> String {
    quoted(&action.label)
        .or_else(|| target.map(str::to_owned))
        .unwrap_or_else(|| action.label.clone())
}

fn quoted(label: &str) -> Option<String> {
    let start = label.find('"')?;
    let rest = &label[start + 1..];
    let end = rest.rfind('"')?;
    Some(rest[..end].to_owned())
}

fn js_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned())
}
