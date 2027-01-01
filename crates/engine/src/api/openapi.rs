use super::{ApiSavedRequest, ApiVariable, is_sensitive_header, validate_saved_request};
use crate::error::EngineError;
use engine_http::ApiHttpHeader;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

const MAX_SPEC_BYTES: usize = 5 * 1024 * 1024;
const OPENAPI_METHODS: &[&str] = &["get", "put", "post", "delete", "options", "head", "patch"];
const ALL_OPERATION_METHODS: &[&str] = &[
    "get", "put", "post", "delete", "options", "head", "patch", "trace",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpecKind {
    OpenApi,
    Swagger,
}

impl SpecKind {
    fn label(self) -> &'static str {
        match self {
            Self::OpenApi => "openapi",
            Self::Swagger => "swagger",
        }
    }
}

#[derive(Debug, Clone)]
struct ParsedSpec {
    spec: Value,
    title: String,
    version: String,
    kind: SpecKind,
    operation_count: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiSpecView {
    pub path: String,
    pub title: String,
    pub spec_version: String,
    pub kind: String,
    pub operation_count: usize,
    pub spec: Value,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiImportReport {
    pub title: String,
    pub operation_count: usize,
    pub request_count: usize,
    pub skipped: Vec<String>,
    pub warnings: Vec<String>,
    pub missing_variables: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiOpenApiImport {
    pub collection_name: String,
    pub requests: Vec<ApiSavedRequest>,
    pub suggested_variables: Vec<ApiVariable>,
    pub report: ApiImportReport,
}

fn parse_document(content: &str) -> Result<Value, EngineError> {
    if content.len() > MAX_SPEC_BYTES {
        return Err(EngineError::Api(
            "the OpenAPI document is too large to import".to_owned(),
        ));
    }
    if let Ok(value) = serde_json::from_str::<Value>(content) {
        return Ok(value);
    }
    serde_yaml::from_str::<Value>(content)
        .map_err(|error| EngineError::Api(format!("invalid OpenAPI JSON/YAML: {error}")))
}

fn external_reference(value: &Value) -> Option<&str> {
    match value {
        Value::Object(map) => {
            if let Some(reference) = map.get("$ref").and_then(Value::as_str)
                && !reference.starts_with('#')
            {
                return Some(reference);
            }
            map.values().find_map(external_reference)
        }
        Value::Array(items) => items.iter().find_map(external_reference),
        _ => None,
    }
}

fn count_operations(spec: &Value) -> usize {
    spec.get("paths")
        .and_then(Value::as_object)
        .map(|paths| {
            paths
                .values()
                .map(|path| {
                    ALL_OPERATION_METHODS
                        .iter()
                        .filter(|method| {
                            path.get(**method)
                                .is_some_and(|operation| operation.is_object())
                        })
                        .count()
                })
                .sum()
        })
        .unwrap_or(0)
}

fn parse_spec(path: &str, content: &str) -> Result<ParsedSpec, EngineError> {
    let spec = parse_document(content)?;
    let Some(root) = spec.as_object() else {
        return Err(EngineError::Api(
            "the OpenAPI document must be a JSON/YAML object".to_owned(),
        ));
    };
    if let Some(reference) = external_reference(&spec) {
        return Err(EngineError::Api(format!(
            "external $ref is not allowed in an OpenAPI document: {reference}"
        )));
    }
    let (kind, version) = if let Some(version) = root.get("openapi").and_then(Value::as_str) {
        (SpecKind::OpenApi, version.to_owned())
    } else if let Some(version) = root.get("swagger").and_then(Value::as_str) {
        (SpecKind::Swagger, version.to_owned())
    } else {
        return Err(EngineError::Api(
            "the document does not declare openapi or swagger".to_owned(),
        ));
    };
    let file_stem = std::path::Path::new(path)
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("API");
    let title = root
        .get("info")
        .and_then(Value::as_object)
        .and_then(|info| info.get("title"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or(file_stem)
        .to_owned();
    let operation_count = count_operations(&spec);
    Ok(ParsedSpec {
        spec,
        title,
        version,
        kind,
        operation_count,
    })
}

pub fn spec_view(path: &str, content: &str) -> Result<ApiSpecView, EngineError> {
    let parsed = parse_spec(path, content)?;
    Ok(ApiSpecView {
        path: path.to_owned(),
        title: parsed.title,
        spec_version: parsed.version,
        kind: parsed.kind.label().to_owned(),
        operation_count: parsed.operation_count,
        spec: parsed.spec,
    })
}

struct ImportBuilder {
    root: Value,
    spec_path: String,
    variable_names: HashMap<String, String>,
    suggested: BTreeMap<String, ApiVariable>,
    warnings: Vec<String>,
    skipped: Vec<String>,
    request_names: HashSet<String>,
    base_url: String,
}

impl ImportBuilder {
    fn warning(&mut self, message: impl Into<String>) {
        let message = message.into();
        if !self.warnings.contains(&message) {
            self.warnings.push(message);
        }
    }

    fn skip(&mut self, message: impl Into<String>) {
        let message = message.into();
        if !self.skipped.contains(&message) {
            self.skipped.push(message);
        }
    }

    fn variable_name(&mut self, raw: &str, secret: bool) -> String {
        if let Some(existing) = self.variable_names.get(raw) {
            let name = existing.clone();
            if let Some(variable) = self.suggested.get_mut(&name)
                && secret
            {
                variable.secret = true;
            }
            return name;
        }
        let mut base = String::new();
        for (index, character) in raw.chars().enumerate() {
            if index == 0 && !(character.is_ascii_alphabetic() || character == '_') {
                base.push('_');
            }
            if character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '-') {
                base.push(character);
            } else {
                base.push('_');
            }
            if base.len() >= 80 {
                break;
            }
        }
        if base.is_empty() {
            base.push_str("variable");
        }
        if base
            .chars()
            .next()
            .is_some_and(|character| character.is_ascii_digit())
        {
            base.insert(0, '_');
        }
        let mut candidate = base.clone();
        let mut suffix = 2;
        while self.suggested.contains_key(&candidate) {
            candidate = format!("{base}_{suffix}");
            suffix += 1;
        }
        self.variable_names
            .insert(raw.to_owned(), candidate.clone());
        self.suggested.insert(
            candidate.clone(),
            ApiVariable {
                name: candidate.clone(),
                value: None,
                secret,
            },
        );
        candidate
    }

    fn variable(&mut self, raw: &str, secret: bool) -> String {
        let name = self.variable_name(raw, secret);
        format!("{{{{{name}}}}}")
    }
}

fn resolve(root: &Value, value: &Value) -> Result<Value, EngineError> {
    let mut current = value.clone();
    let mut seen = HashSet::new();
    for _ in 0..32 {
        let Some(reference) = current.get("$ref").and_then(Value::as_str) else {
            return Ok(current);
        };
        if !reference.starts_with('#') {
            return Err(EngineError::Api(format!(
                "external $ref is not allowed: {reference}"
            )));
        }
        if !seen.insert(reference.to_owned()) {
            return Err(EngineError::Api("cyclic $ref was found".to_owned()));
        }
        let pointer = reference.strip_prefix('#').unwrap_or("");
        current = root
            .pointer(pointer)
            .cloned()
            .ok_or_else(|| EngineError::Api(format!("unresolved $ref: {reference}")))?;
    }
    Err(EngineError::Api("too many nested $ref entries".to_owned()))
}

fn scalar_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(value) => Some(value.to_string()),
        _ => None,
    }
}

fn name_looks_sensitive(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        "token",
        "secret",
        "password",
        "passwd",
        "key",
        "auth",
        "signature",
        "cookie",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn generated_scalar(schema: &Value) -> Option<String> {
    let schema = schema.as_object()?;
    if let Some(value) = schema.get("example").and_then(scalar_text) {
        return Some(value);
    }
    if let Some(value) = schema.get("default").and_then(scalar_text) {
        return Some(value);
    }
    if let Some(value) = schema.get("const").and_then(scalar_text) {
        return Some(value);
    }
    if let Some(value) = schema
        .get("enum")
        .and_then(Value::as_array)
        .and_then(|items| items.iter().find_map(scalar_text))
    {
        return Some(value);
    }
    None
}

fn parameter_value(builder: &mut ImportBuilder, parameter: &Value) -> Option<String> {
    let root = builder.root.clone();
    if let Some(value) = parameter.get("example").and_then(scalar_text) {
        return Some(value);
    }
    if let Some(examples) = parameter.get("examples").and_then(Value::as_object) {
        for example in examples.values() {
            let example = resolve(&root, example).ok()?;
            if let Some(value) = example.get("value").and_then(scalar_text) {
                return Some(value);
            }
        }
    }
    let schema = parameter.get("schema")?;
    let schema = resolve(&root, schema).ok()?;
    generated_scalar(&schema)
}

fn encode_component(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

fn parameter_entries(root: &Value, path_item: &Value, operation: &Value) -> Vec<Value> {
    let mut entries: BTreeMap<String, Value> = BTreeMap::new();
    for source in [path_item, operation] {
        let Some(parameters) = source.get("parameters").and_then(Value::as_array) else {
            continue;
        };
        for parameter in parameters {
            let Ok(parameter) = resolve(root, parameter) else {
                continue;
            };
            let name = parameter.get("name").and_then(Value::as_str).unwrap_or("");
            let location = parameter.get("in").and_then(Value::as_str).unwrap_or("");
            if name.is_empty() || location.is_empty() {
                continue;
            }
            entries.insert(format!("{location}:{name}"), parameter);
        }
    }
    entries.into_values().collect()
}

fn replace_unresolved_path_variables(path: &str, builder: &mut ImportBuilder) -> String {
    let mut output = String::with_capacity(path.len());
    let mut chars = path.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '{' {
            if chars.peek() == Some(&'{') {
                output.push(character);
                output.push(chars.next().unwrap_or_default());
                continue;
            }
            let mut name = String::new();
            let mut closed = false;
            for next in chars.by_ref() {
                if next == '}' {
                    closed = true;
                    break;
                }
                name.push(next);
            }
            if closed && !name.trim().is_empty() {
                let placeholder = builder.variable(name.trim(), false);
                output.push_str(&placeholder);
            } else {
                output.push('{');
                output.push_str(&name);
                if closed {
                    output.push('}');
                }
            }
        } else {
            output.push(character);
        }
    }
    output
}

fn set_header(headers: &mut Vec<ApiHttpHeader>, name: &str, value: String) {
    if let Some(existing) = headers
        .iter_mut()
        .find(|header| header.name.eq_ignore_ascii_case(name))
    {
        existing.value = value;
    } else {
        headers.push(ApiHttpHeader {
            name: name.to_owned(),
            value,
        });
    }
}

fn security_requirements(root: &Value, operation: &Value) -> Option<Vec<Value>> {
    let security = match operation.get("security") {
        Some(value) => value,
        None => root.get("security").unwrap_or(&Value::Null),
    };
    security.as_array().cloned()
}

fn security_scheme<'a>(root: &'a Value, name: &str) -> Option<&'a Value> {
    let scheme = root
        .get("components")
        .and_then(Value::as_object)
        .and_then(|components| components.get("securitySchemes"))
        .and_then(Value::as_object)
        .and_then(|schemes| schemes.get(name));
    if scheme.is_some() {
        return scheme;
    }
    root.get("securityDefinitions")
        .and_then(Value::as_object)
        .and_then(|definitions| definitions.get(name))
}

fn apply_security(
    builder: &mut ImportBuilder,
    operation: &Value,
    headers: &mut Vec<ApiHttpHeader>,
    query: &mut Vec<(String, String)>,
    cookies: &mut Vec<(String, String)>,
) {
    let Some(requirements) = security_requirements(&builder.root, operation) else {
        return;
    };
    let Some(requirement) = requirements
        .iter()
        .find_map(Value::as_object)
        .filter(|requirement| !requirement.is_empty())
    else {
        return;
    };
    let root = builder.root.clone();
    for scheme_name in requirement.keys() {
        let Some(raw_scheme) = security_scheme(&root, scheme_name) else {
            builder.warning(format!(
                "security scheme {scheme_name} is missing from components.securitySchemes"
            ));
            continue;
        };
        let Ok(scheme) = resolve(&root, raw_scheme) else {
            builder.warning(format!(
                "security scheme {scheme_name} could not be resolved"
            ));
            continue;
        };
        let kind = scheme.get("type").and_then(Value::as_str).unwrap_or("");
        match kind {
            "http" => {
                let http = scheme.get("scheme").and_then(Value::as_str).unwrap_or("");
                let variable = builder.variable(scheme_name, true);
                match http.to_ascii_lowercase().as_str() {
                    "bearer" => {
                        set_header(headers, "Authorization", format!("Bearer {variable}"));
                    }
                    "basic" => {
                        set_header(headers, "Authorization", format!("Basic {variable}"));
                        builder.warning(format!(
                            "basic auth {scheme_name} needs a base64(username:password) variable"
                        ));
                    }
                    _ => builder.warning(format!(
                        "HTTP security scheme {scheme_name} ({http}) is not imported"
                    )),
                }
            }
            "apiKey" => {
                let name = scheme.get("name").and_then(Value::as_str).unwrap_or("");
                let location = scheme.get("in").and_then(Value::as_str).unwrap_or("");
                if name.is_empty() {
                    builder.warning(format!("apiKey scheme {scheme_name} has no name"));
                    continue;
                }
                let variable = builder.variable(scheme_name, true);
                match location {
                    "header" => set_header(headers, name, variable),
                    "query" => query.push((name.to_owned(), variable)),
                    "cookie" => cookies.push((name.to_owned(), variable)),
                    other => builder.warning(format!(
                        "apiKey scheme {scheme_name} uses unsupported location {other}"
                    )),
                }
            }
            "oauth2" | "openIdConnect" => {
                builder.warning(format!(
                    "OAuth2/OIDC scheme {scheme_name} is not executed; an access-token variable is generated"
                ));
                let variable = builder.variable(scheme_name, true);
                set_header(headers, "Authorization", format!("Bearer {variable}"));
            }
            "mutualTLS" => {
                builder.warning(format!("mutual TLS scheme {scheme_name} is not imported"));
            }
            other => builder.warning(format!(
                "security scheme {scheme_name} has unsupported type {other}"
            )),
        }
    }
}

fn schema_example(
    root: &Value,
    schema: &Value,
    depth: usize,
    seen: &mut HashSet<String>,
) -> Option<Value> {
    if depth > 12 {
        return None;
    }
    let reference = schema
        .get("$ref")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if let Some(reference) = reference.as_deref()
        && !seen.insert(reference.to_owned())
    {
        return Some(Value::Object(Map::new()));
    }
    let schema = resolve(root, schema).ok()?;
    if let Some(example) = schema.get("example") {
        return Some(example.clone());
    }
    if let Some(default) = schema.get("default") {
        return Some(default.clone());
    }
    if let Some(value) = schema.get("const") {
        return Some(value.clone());
    }
    if let Some(value) = schema
        .get("enum")
        .and_then(Value::as_array)
        .and_then(|values| values.first())
    {
        return Some(value.clone());
    }
    if let Some(all_of) = schema.get("allOf").and_then(Value::as_array) {
        let mut merged = Map::new();
        for item in all_of {
            if let Some(Value::Object(object)) = schema_example(root, item, depth + 1, seen) {
                for (key, value) in object {
                    merged.insert(key, value);
                }
            }
        }
        if !merged.is_empty() {
            return Some(Value::Object(merged));
        }
    }
    for key in ["oneOf", "anyOf"] {
        if let Some(items) = schema.get(key).and_then(Value::as_array) {
            for item in items {
                if let Some(value) = schema_example(root, item, depth + 1, seen) {
                    return Some(value);
                }
            }
        }
    }
    let kind = schema.get("type").and_then(Value::as_str);
    match kind {
        Some("object") | None if schema.get("properties").is_some() => {
            let mut object = Map::new();
            if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
                for (name, property) in properties {
                    if let Some(value) = schema_example(root, property, depth + 1, seen) {
                        object.insert(name.clone(), value);
                    }
                }
            }
            Some(Value::Object(object))
        }
        Some("array") | None if schema.get("items").is_some() => {
            let items = schema.get("items")?;
            Some(Value::Array(
                schema_example(root, items, depth + 1, seen)
                    .into_iter()
                    .collect(),
            ))
        }
        Some("array") => Some(Value::Array(Vec::new())),
        Some("string") => {
            let value = match schema.get("format").and_then(Value::as_str) {
                Some("date") => "2026-01-01",
                Some("date-time") => "2026-01-01T00:00:00Z",
                Some("email") => "user@example.com",
                Some("uri" | "url") => "https://example.com",
                Some("uuid") => "00000000-0000-4000-8000-000000000000",
                _ => "string",
            };
            Some(Value::String(value.to_owned()))
        }
        Some("integer") | Some("number") => Some(Value::from(0)),
        Some("boolean") => Some(Value::Bool(true)),
        Some("null") => Some(Value::Null),
        _ => Some(Value::String("string".to_owned())),
    }
}

fn media_example(
    root: &Value,
    media: &Value,
    depth: usize,
    seen: &mut HashSet<String>,
) -> Option<Value> {
    if let Some(example) = media.get("example") {
        return Some(example.clone());
    }
    if let Some(examples) = media.get("examples").and_then(Value::as_object) {
        for example in examples.values() {
            let example = resolve(root, example).ok()?;
            if let Some(value) = example.get("value") {
                return Some(value.clone());
            }
        }
    }
    let schema = media.get("schema")?;
    schema_example(root, schema, depth, seen)
}

fn encode_form_object(object: &Map<String, Value>) -> String {
    let mut pairs = Vec::new();
    for (name, value) in object {
        let Some(value) = scalar_text(value) else {
            continue;
        };
        pairs.push(format!(
            "{}={}",
            encode_component(name),
            encode_component(&value)
        ));
    }
    pairs.join("&")
}

fn build_body(
    builder: &mut ImportBuilder,
    operation: &Value,
    headers: &mut Vec<ApiHttpHeader>,
) -> Option<String> {
    let raw = operation.get("requestBody")?;
    let root = builder.root.clone();
    let body = resolve(&root, raw).ok()?;
    let content = body.get("content").and_then(Value::as_object)?;
    let preferred = [
        "application/json",
        "application/x-www-form-urlencoded",
        "text/plain",
    ]
    .iter()
    .find(|name| content.contains_key(**name))
    .copied()
    .or_else(|| {
        content
            .keys()
            .find(|name| name.contains("json") || name.ends_with("+json"))
            .map(String::as_str)
    });
    let Some(preferred) = preferred else {
        builder.warning(format!(
            "request body content types are not supported: {}",
            content.keys().cloned().collect::<Vec<_>>().join(", ")
        ));
        return None;
    };
    let media = content.get(preferred)?;
    let mut seen = HashSet::new();
    let value = media_example(&root, media, 0, &mut seen);
    match preferred {
        "application/json" => {
            set_header(headers, "Content-Type", preferred.to_owned());
            value
                .as_ref()
                .and_then(|value| serde_json::to_string_pretty(value).ok())
        }
        "application/x-www-form-urlencoded" => {
            set_header(headers, "Content-Type", preferred.to_owned());
            value
                .as_ref()
                .and_then(|value| value.as_object().map(encode_form_object))
        }
        "text/plain" => {
            set_header(headers, "Content-Type", preferred.to_owned());
            value.and_then(|value| scalar_text(&value))
        }
        _ => {
            if let Some(example) = value {
                set_header(headers, "Content-Type", preferred.to_owned());
                serde_json::to_string_pretty(&example).ok()
            } else {
                None
            }
        }
    }
}

fn request_name(
    builder: &mut ImportBuilder,
    operation: &Value,
    method: &str,
    path: &str,
) -> String {
    let raw = operation
        .get("operationId")
        .and_then(Value::as_str)
        .or_else(|| operation.get("summary").and_then(Value::as_str))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{} {}", method.to_ascii_uppercase(), path));
    let mut base = raw.chars().take(200).collect::<String>();
    if base.trim().is_empty() {
        base = format!("{} {}", method.to_ascii_uppercase(), path);
    }
    let mut name = base.clone();
    let mut suffix = 2;
    while !builder.request_names.insert(name.clone()) {
        name = format!("{base} ({suffix})");
        suffix += 1;
    }
    name
}

fn server_base_url(builder: &mut ImportBuilder) -> String {
    let root = builder.root.clone();
    let Some(server) = root
        .get("servers")
        .and_then(Value::as_array)
        .and_then(|servers| servers.first())
        .and_then(|server| resolve(&root, server).ok())
    else {
        let placeholder = builder.variable("baseUrl", false);
        return placeholder;
    };
    if root
        .get("servers")
        .and_then(Value::as_array)
        .is_some_and(|servers| servers.len() > 1)
    {
        builder.warning("only the first OpenAPI server was imported");
    }
    let raw = server
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let mut result = raw.clone();
    if let Some(variables) = server.get("variables").and_then(Value::as_object) {
        for (name, variable) in variables {
            let Some(variable) = resolve(&root, variable).ok() else {
                continue;
            };
            let value = variable.get("default").and_then(scalar_text).or_else(|| {
                variable
                    .get("enum")
                    .and_then(Value::as_array)
                    .and_then(|values| values.first())
                    .and_then(scalar_text)
            });
            let replacement = value.unwrap_or_else(|| builder.variable(name, false));
            result = result.replace(&format!("{{{name}}}"), &replacement);
        }
    }
    if result.starts_with("http://") || result.starts_with("https://") {
        result.trim_end_matches('/').to_owned()
    } else if result.starts_with('/') {
        format!("{}{}", builder.variable("baseUrl", false), result)
    } else if result.is_empty() {
        builder.variable("baseUrl", false)
    } else {
        builder
            .warning("the first OpenAPI server URL is relative and a baseUrl variable is required");
        format!(
            "{}/{}",
            builder.variable("baseUrl", false),
            result.trim_start_matches('/')
        )
    }
}

fn join_url(base: &str, path: &str) -> String {
    if path.is_empty() {
        return base.to_owned();
    }
    if base.ends_with('/') && path.starts_with('/') {
        format!("{}{}", base, path.trim_start_matches('/'))
    } else if !base.ends_with('/') && !path.starts_with('/') {
        format!("{base}/{path}")
    } else {
        format!("{base}{path}")
    }
}

fn import_operation(
    builder: &mut ImportBuilder,
    path: &str,
    path_item: &Value,
    operation: &Value,
    method: &str,
) -> Option<ApiSavedRequest> {
    let root = builder.root.clone();
    let name = request_name(builder, operation, method, path);
    let mut headers = Vec::new();
    let mut query = Vec::new();
    let mut cookies = Vec::new();
    let mut url_path = path.to_owned();
    for parameter in parameter_entries(&root, path_item, operation) {
        let Ok(parameter) = resolve(&root, &parameter) else {
            builder.warning("a parameter $ref could not be resolved");
            continue;
        };
        let parameter_name = parameter
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let location = parameter.get("in").and_then(Value::as_str).unwrap_or("");
        let required = parameter
            .get("required")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let sensitive = name_looks_sensitive(&parameter_name)
            || (location == "header" && is_sensitive_header(&parameter_name))
            || location == "cookie";
        let value = if sensitive {
            None
        } else {
            parameter_value(builder, &parameter)
        };
        match location {
            "path" => {
                if parameter_name.is_empty() {
                    continue;
                }
                let replacement = if let Some(value) = value {
                    encode_component(&value)
                } else {
                    builder.variable(&parameter_name, sensitive)
                };
                url_path = url_path.replace(&format!("{{{parameter_name}}}"), &replacement);
            }
            "query" => {
                if !required && value.is_none() && !sensitive {
                    continue;
                }
                let encoded = match value {
                    Some(value) => encode_component(&value),
                    None => builder.variable(&parameter_name, sensitive),
                };
                query.push((parameter_name, encoded));
            }
            "header" => {
                if !required && value.is_none() && !sensitive {
                    continue;
                }
                if parameter_name.is_empty() {
                    continue;
                }
                let header_value = match value {
                    Some(value) => value,
                    None => builder.variable(&parameter_name, sensitive),
                };
                set_header(&mut headers, &parameter_name, header_value);
            }
            "cookie" => {
                if !required && parameter_value(builder, &parameter).is_none() {
                    continue;
                }
                let placeholder = builder.variable(&parameter_name, true);
                cookies.push((parameter_name, placeholder));
            }
            _ => {}
        }
    }
    url_path = replace_unresolved_path_variables(&url_path, builder);
    apply_security(builder, operation, &mut headers, &mut query, &mut cookies);
    if !cookies.is_empty() {
        let value = cookies
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("; ");
        set_header(&mut headers, "Cookie", value);
    }
    let body = build_body(builder, operation, &mut headers);
    let mut url = join_url(&builder.base_url, &url_path);
    if !query.is_empty() {
        let separator = if url.contains('?') { '&' } else { '?' };
        let query = query
            .into_iter()
            .map(|(name, value)| {
                let name = encode_component(&name);
                if value.starts_with("{{") && value.ends_with("}}") {
                    format!("{name}={value}")
                } else {
                    format!("{name}={}", encode_component(&value))
                }
            })
            .collect::<Vec<_>>()
            .join("&");
        url.push(separator);
        url.push_str(&query);
    }
    if let Some(callbacks) = operation.get("callbacks")
        && callbacks
            .as_object()
            .is_some_and(|callbacks| !callbacks.is_empty())
    {
        builder.warning(format!("callbacks in {name} were not imported"));
    }
    let request = ApiSavedRequest {
        id: Uuid::new_v4().to_string(),
        name,
        method: method.to_ascii_uppercase(),
        url,
        headers,
        body,
        source_spec: Some(builder.spec_path.clone()),
        checks: Vec::new(),
    };
    match validate_saved_request(&request) {
        Ok(()) => Some(request),
        Err(error) => {
            builder.warning(format!("{} was skipped: {error}", request.name));
            None
        }
    }
}

pub fn import_openapi(path: &str, content: &str) -> Result<ApiOpenApiImport, EngineError> {
    let parsed = parse_spec(path, content)?;
    if parsed.kind == SpecKind::Swagger {
        return Err(EngineError::Api(
            "request import currently supports OpenAPI 3.x; this Swagger 2.0 document can still be rendered in Docs".to_owned(),
        ));
    }
    let mut builder = ImportBuilder {
        root: parsed.spec.clone(),
        spec_path: path.to_owned(),
        variable_names: HashMap::new(),
        suggested: BTreeMap::new(),
        warnings: Vec::new(),
        skipped: Vec::new(),
        request_names: HashSet::new(),
        base_url: String::new(),
    };
    if builder.root.get("webhooks").is_some() {
        builder.warning("OpenAPI webhooks were not imported");
    }
    let base_url = server_base_url(&mut builder);
    builder.base_url = base_url;
    let mut requests = Vec::new();
    let Some(paths) = builder
        .root
        .get("paths")
        .and_then(Value::as_object)
        .cloned()
    else {
        return Err(EngineError::Api(
            "the OpenAPI document has no paths object".to_owned(),
        ));
    };
    for (path, path_item) in &paths {
        let Ok(path_item) = resolve(&builder.root, path_item) else {
            builder.warning(format!("path item {path} could not be resolved"));
            continue;
        };
        for method in ALL_OPERATION_METHODS {
            let Some(operation) = path_item.get(*method) else {
                continue;
            };
            if !operation.is_object() {
                continue;
            }
            if !OPENAPI_METHODS.contains(method) {
                builder.skip(format!(
                    "{} {} uses unsupported method {method}",
                    method.to_ascii_uppercase(),
                    path
                ));
                continue;
            }
            if let Some(servers) = operation.get("servers").and_then(Value::as_array)
                && !servers.is_empty()
            {
                builder.warning(format!(
                    "operation-level servers on {} {} were ignored",
                    method.to_ascii_uppercase(),
                    path
                ));
            }
            if let Some(request) =
                import_operation(&mut builder, path, &path_item, operation, method)
            {
                requests.push(request);
            }
        }
    }
    let operation_count = parsed.operation_count;
    let variables = builder.suggested.into_values().collect::<Vec<_>>();
    let missing_variables = variables
        .iter()
        .map(|variable| variable.name.clone())
        .collect::<Vec<_>>();
    let report = ApiImportReport {
        title: parsed.title.clone(),
        operation_count,
        request_count: requests.len(),
        skipped: builder.skipped,
        warnings: builder.warnings,
        missing_variables,
    };
    Ok(ApiOpenApiImport {
        collection_name: parsed.title,
        requests,
        suggested_variables: variables,
        report,
    })
}
