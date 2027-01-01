//! Import of cURL commands and Postman collections into saved requests.
//!
//! Neither format is executed: a cURL command is only split into words, the
//! way a POSIX shell would split it, and a Postman collection is only read as
//! JSON. Values that look like credentials become secret variables whose values
//! the caller moves to the keychain; they are never returned in the requests.

use super::checks::ApiCheck;
use super::{ApiSavedRequest, ApiVariable, is_sensitive_header, validate_saved_request};
use crate::error::EngineError;
use engine_http::ApiHttpHeader;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

const MAX_IMPORT_BYTES: usize = 5 * 1024 * 1024;
const MAX_IMPORT_REQUESTS: usize = 500;
const MAX_FOLDER_DEPTH: usize = 16;
const MAX_REPORT_ITEMS: usize = 200;
const ALLOWED_METHODS: &[&str] = &["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiRequestImport {
    pub collection_name: String,
    pub requests: Vec<ApiSavedRequest>,
    /// Suggested variables. A secret's value is returned once, for the caller
    /// to store in the keychain, and is `None` in what the caller returns on.
    pub variables: Vec<ApiVariable>,
    pub report: ApiRequestImportReport,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiRequestImportReport {
    pub request_count: usize,
    /// Requests and folders that could not be imported, with the reason.
    pub skipped: Vec<String>,
    /// Things that were imported differently from the source, such as scripts
    /// that were not taken over.
    pub warnings: Vec<String>,
    /// Names of the secret variables that received a value from the import.
    pub secrets: Vec<String>,
}

/// A secret value on its way to the keychain. It is deliberately not
/// serializable, so it cannot reach the UI or a file by accident.
pub struct ImportedSecret {
    pub name: String,
    pub value: String,
}

fn too_large() -> EngineError {
    EngineError::Api("the import is larger than 5 MiB".to_owned())
}

fn push_unique(list: &mut Vec<String>, message: String) {
    if list.len() < MAX_REPORT_ITEMS && !list.contains(&message) {
        list.push(message);
    }
}

fn short(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() > 80 {
        text.chars().take(80).collect::<String>() + "…"
    } else {
        text.to_owned()
    }
}

// ---------------------------------------------------------------------------
// Variables and secrets
// ---------------------------------------------------------------------------

struct VariableTable {
    taken: HashSet<String>,
    by_source: HashMap<String, String>,
    variables: Vec<ApiVariable>,
    secrets: Vec<ImportedSecret>,
}

impl VariableTable {
    fn new(taken: &[String]) -> Self {
        Self {
            taken: taken.iter().cloned().collect(),
            by_source: HashMap::new(),
            variables: Vec::new(),
            secrets: Vec::new(),
        }
    }

    fn unique(&mut self, raw: &str) -> String {
        let mut base = String::new();
        for character in raw.trim().chars() {
            if character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '-') {
                base.push(character);
            } else if !base.ends_with('_') {
                base.push('_');
            }
            if base.len() >= 80 {
                break;
            }
        }
        let base = base.trim_matches('_').to_owned();
        let mut base = if base.is_empty() {
            "variable".to_owned()
        } else {
            base
        };
        if base.starts_with(|c: char| c.is_ascii_digit()) {
            base.insert(0, '_');
        }
        let mut candidate = base.clone();
        let mut suffix = 2;
        while self.taken.contains(&candidate) {
            candidate = format!("{base}_{suffix}");
            suffix += 1;
        }
        self.taken.insert(candidate.clone());
        candidate
    }

    /// A variable for a name used in the source, created on first use.
    fn declare(&mut self, source: &str, value: Option<String>, secret: bool) -> String {
        if let Some(name) = self.by_source.get(source) {
            return name.clone();
        }
        // A placeholder that names a variable this import already created, such
        // as a secret made for a header, refers to that variable.
        if self
            .variables
            .iter()
            .any(|variable| variable.name == source)
        {
            self.by_source.insert(source.to_owned(), source.to_owned());
            return source.to_owned();
        }
        let name = self.unique(source);
        self.by_source.insert(source.to_owned(), name.clone());
        if secret && let Some(value) = value.as_ref().filter(|value| !value.is_empty()) {
            self.secrets.push(ImportedSecret {
                name: name.clone(),
                value: value.clone(),
            });
        }
        self.variables.push(ApiVariable {
            name: name.clone(),
            value: if secret { None } else { value },
            secret,
        });
        name
    }

    /// Move a literal credential into a new secret variable and return its
    /// placeholder.
    fn hide(&mut self, hint: &str, value: &str) -> String {
        let name = self.unique(hint);
        self.secrets.push(ImportedSecret {
            name: name.clone(),
            value: value.to_owned(),
        });
        self.variables.push(ApiVariable {
            name: name.clone(),
            value: None,
            secret: true,
        });
        format!("{{{{{name}}}}}")
    }
}

fn placeholder_only(value: &str) -> Option<&str> {
    let inner = value.trim().strip_prefix("{{")?.strip_suffix("}}")?;
    (!inner.contains("{{") && !inner.contains("}}")).then_some(inner.trim())
}

fn name_looks_secret(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "token",
        "secret",
        "password",
        "passwd",
        "api_key",
        "apikey",
        "api-key",
        "auth",
        "credential",
        "private",
        "session",
        "cookie",
        "signature",
    ]
    .iter()
    .any(|needle| name.contains(needle))
}

/// `{{name}}` placeholders become Elucid variables; a name that looks like a
/// credential becomes a secret variable.
fn rewrite_placeholders(text: &str, table: &mut VariableTable) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let Some(end) = rest[start + 2..].find("}}") else {
            break;
        };
        let source = rest[start + 2..start + 2 + end].trim();
        output.push_str(&rest[..start]);
        if source.is_empty() || source.starts_with('$') {
            output.push_str(&rest[start..start + 2 + end + 2]);
        } else {
            let name = table.declare(source, None, name_looks_secret(source));
            output.push_str(&format!("{{{{{name}}}}}"));
        }
        rest = &rest[start + 2 + end + 2..];
    }
    output.push_str(rest);
    output
}

fn has_unresolved_placeholder(text: &str) -> bool {
    text.split("{{").skip(1).any(|part| {
        part.split_once("}}")
            .is_some_and(|(name, _)| name.trim().starts_with('$'))
    })
}

fn hide_literal(value: &str, hint: &str, table: &mut VariableTable) -> String {
    if value.trim().is_empty() || value.contains("{{") {
        value.to_owned()
    } else {
        table.hide(hint, value.trim())
    }
}

/// Hide the credential in a sensitive header. A known scheme word such as
/// `Bearer` stays readable in front of the placeholder.
fn protect_header(name: &str, value: &str, table: &mut VariableTable) -> String {
    if value.contains("{{") || value.trim().is_empty() {
        return value.to_owned();
    }
    let hint = format!("{name}_secret");
    if name.eq_ignore_ascii_case("authorization")
        || name.eq_ignore_ascii_case("proxy-authorization")
    {
        if let Some((scheme, credential)) = value.trim().split_once(' ')
            && !credential.trim().is_empty()
        {
            let placeholder = table.hide(&hint, credential.trim());
            return format!("{scheme} {placeholder}");
        }
    }
    table.hide(&hint, value.trim())
}

fn protect_url(raw: &str, table: &mut VariableTable, warnings: &mut Vec<String>) -> String {
    let mut url = raw.trim().to_owned();
    if let Some(scheme_end) = url.find("://") {
        let authority_start = scheme_end + 3;
        let authority_end = url[authority_start..]
            .find(['/', '?', '#'])
            .map_or(url.len(), |offset| authority_start + offset);
        if let Some(at) = url[authority_start..authority_end].rfind('@') {
            let userinfo = url[authority_start..authority_start + at].to_owned();
            url.replace_range(authority_start..authority_start + at + 1, "");
            if let Some((_, password)) = userinfo.split_once(':') {
                let placeholder = hide_literal(password, "url_password", table);
                push_unique(
                    warnings,
                    format!(
                        "The password in the URL was moved to the secret variable {}; Elucid does not send passwords inside URLs, so add an Authorization header that uses it.",
                        placeholder.trim_matches(['{', '}'])
                    ),
                );
            } else {
                push_unique(
                    warnings,
                    "The user name in the URL was removed; Elucid does not send credentials inside URLs.".to_owned(),
                );
            }
        }
    }
    if let Some(hash) = url.find('#') {
        url.truncate(hash);
    }
    let Some(question) = url.find('?') else {
        return url;
    };
    let query = url[question + 1..]
        .split('&')
        .map(|pair| {
            let Some((key, value)) = pair.split_once('=') else {
                return pair.to_owned();
            };
            if name_looks_secret(&percent_decode(key)) && !value.is_empty() {
                let hint = format!("{}_secret", percent_decode(key));
                format!("{key}={}", hide_literal(value, &hint, table))
            } else {
                pair.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("&");
    format!("{}?{query}", &url[..question])
}

fn percent_decode(text: &str) -> String {
    url::form_urlencoded::parse(format!("k={text}").as_bytes())
        .next()
        .map(|(_, value)| value.into_owned())
        .unwrap_or_else(|| text.to_owned())
}

fn protect_json(value: &mut Value, table: &mut VariableTable) {
    match value {
        Value::Object(object) => {
            for (key, item) in object.iter_mut() {
                if name_looks_secret(key) {
                    if let Value::String(text) = item
                        && !text.is_empty()
                        && !text.contains("{{")
                    {
                        *text = table.hide(key, text);
                    }
                } else {
                    protect_json(item, table);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| protect_json(item, table)),
        _ => {}
    }
}

fn protect_body(body: &str, content_type: Option<&str>, table: &mut VariableTable) -> String {
    let content_type = content_type.unwrap_or("").to_ascii_lowercase();
    if content_type.contains("x-www-form-urlencoded") {
        return body
            .split('&')
            .map(|pair| match pair.split_once('=') {
                Some((key, value))
                    if name_looks_secret(&percent_decode(key)) && !value.is_empty() =>
                {
                    format!("{key}={}", hide_literal(value, &percent_decode(key), table))
                }
                _ => pair.to_owned(),
            })
            .collect::<Vec<_>>()
            .join("&");
    }
    if (content_type.contains("json") || content_type.is_empty())
        && let Ok(mut json) = serde_json::from_str::<Value>(body)
        && json.is_object()
    {
        protect_json(&mut json, table);
        if let Ok(text) = serde_json::to_string_pretty(&json) {
            return text;
        }
    }
    body.to_owned()
}

fn content_type(headers: &[ApiHttpHeader]) -> Option<String> {
    headers
        .iter()
        .find(|header| header.name.eq_ignore_ascii_case("content-type"))
        .map(|header| header.value.clone())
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

struct Draft {
    name: String,
    method: String,
    url: String,
    headers: Vec<ApiHttpHeader>,
    body: Option<String>,
    checks: Vec<ApiCheck>,
}

impl Draft {
    fn new(name: String, method: String, url: String) -> Self {
        Self {
            name,
            method,
            url,
            headers: Vec::new(),
            body: None,
            checks: Vec::new(),
        }
    }
}

/// Rewrite placeholders, move credentials into secret variables and validate.
fn finish(
    draft: Draft,
    table: &mut VariableTable,
    report: &mut ApiRequestImportReport,
) -> Option<ApiSavedRequest> {
    let mut warnings = Vec::new();
    let url = rewrite_placeholders(&draft.url, table);
    let url = protect_url(&url, table, &mut warnings);
    let mut headers = Vec::new();
    for header in &draft.headers {
        let name = header.name.trim().to_owned();
        if name.is_empty() {
            continue;
        }
        let value = rewrite_placeholders(&header.value, table);
        let value = if is_sensitive_header(&name) {
            protect_header(&name, &value, table)
        } else {
            value
        };
        if engine_http::validate_header(&name, &value).is_err() {
            push_unique(
                &mut report.warnings,
                format!(
                    "{}: the header {} is managed by Elucid or invalid and was left out",
                    draft.name, name
                ),
            );
            continue;
        }
        headers.push(ApiHttpHeader { name, value });
    }
    let body = draft.body.as_deref().map(|body| {
        let body = rewrite_placeholders(body, table);
        protect_body(&body, content_type(&headers).as_deref(), table)
    });
    for text in std::iter::once(&url)
        .chain(headers.iter().map(|header| &header.value))
        .chain(body.iter())
    {
        if has_unresolved_placeholder(text) {
            push_unique(
                &mut report.warnings,
                format!(
                    "{}: a dynamic variable such as {{{{$timestamp}}}} was kept as written; replace it before sending",
                    draft.name
                ),
            );
        }
    }
    for warning in warnings {
        push_unique(&mut report.warnings, format!("{}: {warning}", draft.name));
    }
    let method = draft.method.trim().to_ascii_uppercase();
    if !ALLOWED_METHODS.contains(&method.as_str()) {
        push_unique(
            &mut report.skipped,
            format!("{}: the method {method} is not supported", draft.name),
        );
        return None;
    }
    let request = ApiSavedRequest {
        id: Uuid::new_v4().to_string(),
        name: short(&draft.name),
        method,
        url,
        headers,
        body,
        source_spec: None,
        checks: draft.checks,
    };
    match validate_saved_request(&request) {
        Ok(()) => Some(request),
        Err(error) => {
            push_unique(&mut report.skipped, format!("{}: {error}", draft.name));
            None
        }
    }
}

fn report_for(
    requests: &[ApiSavedRequest],
    mut report: ApiRequestImportReport,
    table: &VariableTable,
) -> ApiRequestImportReport {
    report.request_count = requests.len();
    report.secrets = table
        .secrets
        .iter()
        .map(|secret| secret.name.clone())
        .collect();
    report
}

// ---------------------------------------------------------------------------
// cURL
// ---------------------------------------------------------------------------

/// Split a command line into words the way a POSIX shell does, without running
/// anything. Expansions (`$`, backticks) and operators are refused, because
/// their result would depend on a shell.
fn shell_words(command: &str) -> Result<Vec<String>, EngineError> {
    let refuse = |what: &str| {
        Err(EngineError::Api(format!(
            "the command uses {what}, which Elucid does not run; paste a single curl command without shell features"
        )))
    };
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut chars = command.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            ' ' | '\t' | '\r' | '\n' => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            '\'' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => word.push(c),
                        None => {
                            return Err(EngineError::Api(
                                "a single quote in the command is not closed".to_owned(),
                            ));
                        }
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(c @ ('"' | '\\' | '$' | '`')) => word.push(c),
                            Some('\n') => {}
                            Some(c) => {
                                word.push('\\');
                                word.push(c);
                            }
                            None => {}
                        },
                        Some('$' | '`') => return refuse("a shell expansion"),
                        Some(c) => word.push(c),
                        None => {
                            return Err(EngineError::Api(
                                "a double quote in the command is not closed".to_owned(),
                            ));
                        }
                    }
                }
            }
            '\\' => match chars.next() {
                Some('\n') => {}
                Some('\r') if chars.peek() == Some(&'\n') => {
                    chars.next();
                }
                Some(c) => {
                    in_word = true;
                    word.push(c);
                }
                None => {}
            },
            '$' | '`' => return refuse("a shell expansion"),
            '|' | '&' | ';' | '<' | '>' | '(' | ')' => return refuse("a shell operator"),
            '#' if !in_word => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            c => {
                in_word = true;
                word.push(c);
            }
        }
    }
    if in_word {
        words.push(word);
    }
    Ok(words)
}

/// Options that take a value and change nothing about the request Elucid sends.
const IGNORED_VALUE_OPTIONS: &[&str] = &[
    "-o",
    "--output",
    "-m",
    "--max-time",
    "--connect-timeout",
    "--retry",
    "--retry-delay",
    "-w",
    "--write-out",
    "--limit-rate",
    "-c",
    "--cookie-jar",
    "--cacert",
    "--capath",
    "-E",
    "--cert",
    "--key",
    "--resolve",
    "--interface",
    "--max-redirs",
    "-K",
    "--config",
    "--proxy",
    "-x",
    "--proxy-user",
    "-U",
    "--cert-type",
    "--key-type",
    "--pinnedpubkey",
    "--ciphers",
    "--tls-max",
    "--expect100-timeout",
    "--speed-limit",
    "--speed-time",
    "-D",
    "--dump-header",
    "--trace",
    "--trace-ascii",
    "--stderr",
    "--unix-socket",
    "--abstract-unix-socket",
    "--local-port",
    "--dns-servers",
    "--noproxy",
    "--proto",
    "--proto-redir",
    "--request-target",
    "--aws-sigv4",
    "--oauth2-bearer",
];

const IGNORED_FLAG_OPTIONS: &[&str] = &[
    "-s",
    "--silent",
    "-S",
    "--show-error",
    "-v",
    "--verbose",
    "-i",
    "--include",
    "-f",
    "--fail",
    "--fail-with-body",
    "--fail-early",
    "-k",
    "--insecure",
    "--compressed",
    "--http1.0",
    "--http1.1",
    "--http2",
    "--http2-prior-knowledge",
    "--http3",
    "-4",
    "--ipv4",
    "-6",
    "--ipv6",
    "-N",
    "--no-buffer",
    "-#",
    "--progress-bar",
    "--no-progress-meter",
    "-g",
    "--globoff",
    "--no-keepalive",
    "--keepalive",
    "--path-as-is",
    "--tr-encoding",
    "--tcp-nodelay",
    "--ssl",
    "--ssl-reqd",
    "--tlsv1",
    "--tlsv1.0",
    "--tlsv1.1",
    "--tlsv1.2",
    "--tlsv1.3",
    "--anyauth",
    "--basic",
    "--no-alpn",
    "--no-sessionid",
    "--styled-output",
    "--no-styled-output",
    "--remote-name",
    "-O",
    "--remote-header-name",
    "-J",
    "--create-dirs",
    "--raw",
    "--trace-time",
    "--suppress-connect-headers",
    "--http3-only",
];

fn percent_encode(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

fn encode_data_url(data: &str) -> String {
    data.split('&')
        .map(|pair| match pair.split_once('=') {
            Some((key, value)) => format!("{}={}", percent_encode(key), percent_encode(value)),
            None => percent_encode(pair),
        })
        .collect::<Vec<_>>()
        .join("&")
}

pub fn import_curl(
    command: &str,
    taken: &[String],
) -> Result<(ApiRequestImport, Vec<ImportedSecret>), EngineError> {
    if command.len() > MAX_IMPORT_BYTES {
        return Err(too_large());
    }
    let words = shell_words(command)?;
    let mut words = words.into_iter().peekable();
    match words.next().as_deref() {
        Some("curl" | "curl.exe") => {}
        Some(other) => {
            return Err(EngineError::Api(format!(
                "the command starts with {}, not curl",
                short(other)
            )));
        }
        None => return Err(EngineError::Api("paste a curl command first".to_owned())),
    }
    let mut report = ApiRequestImportReport {
        request_count: 0,
        skipped: Vec::new(),
        warnings: Vec::new(),
        secrets: Vec::new(),
    };
    let mut method: Option<String> = None;
    let mut url: Option<String> = None;
    let mut headers: Vec<ApiHttpHeader> = Vec::new();
    let mut data: Vec<String> = Vec::new();
    let mut url_encode_data = false;
    let mut get = false;
    let mut head = false;
    let mut json = false;
    let mut user: Option<String> = None;
    let mut ignored = Vec::new();

    let next_value = |option: &str, words: &mut std::iter::Peekable<std::vec::IntoIter<String>>| {
        words
            .next()
            .ok_or_else(|| EngineError::Api(format!("the curl option {option} needs a value")))
    };
    while let Some(word) = words.next() {
        // Long options may be written as --option=value.
        let (option, inline) = match word.split_once('=') {
            Some((option, value)) if option.starts_with("--") => {
                (option.to_owned(), Some(value.to_owned()))
            }
            _ => (word.clone(), None),
        };
        let value =
            |words: &mut std::iter::Peekable<std::vec::IntoIter<String>>| match inline.clone() {
                Some(value) => Ok(value),
                None => next_value(&option, words),
            };
        match option.as_str() {
            "--url" => url = Some(value(&mut words)?),
            "-X" | "--request" => method = Some(value(&mut words)?),
            "-H" | "--header" => {
                let header = value(&mut words)?;
                if let Some(name) = header.strip_suffix(';') {
                    headers.push(ApiHttpHeader {
                        name: name.trim().to_owned(),
                        value: String::new(),
                    });
                } else if let Some((name, header_value)) = header.split_once(':') {
                    headers.push(ApiHttpHeader {
                        name: name.trim().to_owned(),
                        value: header_value.trim().to_owned(),
                    });
                } else {
                    push_unique(
                        &mut report.warnings,
                        format!("The header {} has no colon and was left out", short(&header)),
                    );
                }
            }
            "-d" | "--data" | "--data-raw" | "--data-ascii" | "--data-binary" | "--data-urlencode" => {
                let mut body = value(&mut words)?;
                if option != "--data-raw" && body.starts_with('@') {
                    return Err(EngineError::Api(
                        "the command reads its body from a file; paste the body itself instead"
                            .to_owned(),
                    ));
                }
                if option == "--data-urlencode" {
                    url_encode_data = true;
                    if let Some((name, content)) = body.split_once('=')
                        && !name.is_empty()
                    {
                        body = format!("{}={}", percent_encode(name), percent_encode(content));
                    } else {
                        body = percent_encode(&body);
                    }
                } else if option != "--data-binary" {
                    body = body.replace(['\r', '\n'], "");
                }
                data.push(body);
            }
            "--json" => {
                let body = value(&mut words)?;
                if body.starts_with('@') {
                    return Err(EngineError::Api(
                        "the command reads its body from a file; paste the body itself instead"
                            .to_owned(),
                    ));
                }
                json = true;
                data.push(body);
            }
            "-F" | "--form" | "--form-string" => {
                return Err(EngineError::Api(
                    "multipart form uploads (-F) are not supported yet".to_owned(),
                ));
            }
            "-G" | "--get" => get = true,
            "-I" | "--head" => head = true,
            "-u" | "--user" => user = Some(value(&mut words)?),
            "-b" | "--cookie" => {
                let cookie = value(&mut words)?;
                if !cookie.contains('=') {
                    return Err(EngineError::Api(
                        "the command reads cookies from a file; paste the cookie text instead"
                            .to_owned(),
                    ));
                }
                headers.push(ApiHttpHeader {
                    name: "Cookie".to_owned(),
                    value: cookie,
                });
            }
            "-A" | "--user-agent" => headers.push(ApiHttpHeader {
                name: "User-Agent".to_owned(),
                value: value(&mut words)?,
            }),
            "-e" | "--referer" => headers.push(ApiHttpHeader {
                name: "Referer".to_owned(),
                value: value(&mut words)?,
            }),
            "-L" | "--location" | "--location-trusted" => push_unique(
                &mut report.warnings,
                "Elucid does not follow redirects, so -L was ignored and the first response is shown.".to_owned(),
            ),
            _ if IGNORED_VALUE_OPTIONS.contains(&option.as_str()) => {
                value(&mut words)?;
                ignored.push(option);
            }
            _ if IGNORED_FLAG_OPTIONS.contains(&option.as_str()) => ignored.push(option),
            _ if option.starts_with('-') && option.len() > 2 && !option.starts_with("--") => {
                // Combined short flags such as -sSL, or -XPOST.
                let mut chars = option[1..].chars();
                let mut handled = true;
                while let Some(flag) = chars.next() {
                    let single = format!("-{flag}");
                    if matches!(flag, 'X' | 'H' | 'd' | 'u' | 'b' | 'A' | 'e' | 'o' | 'm' | 'w') {
                        let mut rest: String = chars.collect();
                        if rest.is_empty() {
                            rest = next_value(&single, &mut words)?;
                        }
                        match flag {
                            'X' => method = Some(rest.clone()),
                            'H' => match rest.split_once(':') {
                                Some((name, header_value)) => headers.push(ApiHttpHeader {
                                    name: name.trim().to_owned(),
                                    value: header_value.trim().to_owned(),
                                }),
                                None => push_unique(
                                    &mut report.warnings,
                                    format!("The header {} has no colon and was left out", short(&rest)),
                                ),
                            },
                            'd' => data.push(rest.replace(['\r', '\n'], "")),
                            'u' => user = Some(rest.clone()),
                            'b' if rest.contains('=') => headers.push(ApiHttpHeader {
                                name: "Cookie".to_owned(),
                                value: rest.clone(),
                            }),
                            'A' => headers.push(ApiHttpHeader {
                                name: "User-Agent".to_owned(),
                                value: rest.clone(),
                            }),
                            'e' => headers.push(ApiHttpHeader {
                                name: "Referer".to_owned(),
                                value: rest.clone(),
                            }),
                            'b' => {
                                return Err(EngineError::Api(
                                    "the command reads cookies from a file; paste the cookie text instead"
                                        .to_owned(),
                                ));
                            }
                            _ => ignored.push(single.clone()),
                        }
                        break;
                    } else if IGNORED_FLAG_OPTIONS.contains(&single.as_str()) {
                        ignored.push(single);
                    } else if matches!(flag, 'I') {
                        head = true;
                    } else if matches!(flag, 'G') {
                        get = true;
                    } else if matches!(flag, 'L') {
                        push_unique(
                            &mut report.warnings,
                            "Elucid does not follow redirects, so -L was ignored and the first response is shown.".to_owned(),
                        );
                    } else {
                        handled = false;
                        break;
                    }
                }
                if !handled {
                    return Err(EngineError::Api(format!(
                        "the curl option {} is not supported",
                        short(&option)
                    )));
                }
            }
            _ if option.starts_with('-') && option != "-" => {
                return Err(EngineError::Api(format!(
                    "the curl option {} is not supported",
                    short(&option)
                )));
            }
            _ => {
                if url.is_some() {
                    return Err(EngineError::Api(
                        "the command names more than one URL; import one request at a time"
                            .to_owned(),
                    ));
                }
                url = Some(word);
            }
        }
    }
    let Some(mut url) = url else {
        return Err(EngineError::Api("the command has no URL".to_owned()));
    };
    if !url.contains("://") {
        url = format!("http://{url}");
    }
    if !ignored.is_empty() {
        ignored.dedup();
        push_unique(
            &mut report.warnings,
            format!(
                "Options that only affect curl itself were ignored: {}",
                ignored.join(", ")
            ),
        );
    }
    if json {
        if content_type(&headers).is_none() {
            headers.push(ApiHttpHeader {
                name: "Content-Type".to_owned(),
                value: "application/json".to_owned(),
            });
        }
        if !headers
            .iter()
            .any(|header| header.name.eq_ignore_ascii_case("accept"))
        {
            headers.push(ApiHttpHeader {
                name: "Accept".to_owned(),
                value: "application/json".to_owned(),
            });
        }
    }
    let body_text = if data.is_empty() {
        None
    } else if url_encode_data {
        Some(data.join("&"))
    } else {
        Some(data.join("&"))
    };
    let mut body = body_text;
    if let Some(text) = body.as_mut()
        && url_encode_data
    {
        // Already encoded pair by pair above.
        let _ = text;
    }
    if get {
        if let Some(text) = body.take() {
            let encoded = if url_encode_data {
                text
            } else {
                encode_data_url(&text)
            };
            url.push(if url.contains('?') { '&' } else { '?' });
            url.push_str(&encoded);
        }
    } else if body.is_some() && content_type(&headers).is_none() {
        headers.push(ApiHttpHeader {
            name: "Content-Type".to_owned(),
            value: "application/x-www-form-urlencoded".to_owned(),
        });
    }
    let method = method.unwrap_or_else(|| {
        if head {
            "HEAD".to_owned()
        } else if body.is_some() {
            "POST".to_owned()
        } else {
            "GET".to_owned()
        }
    });

    let mut table = VariableTable::new(taken);
    if let Some(user) = user {
        if headers
            .iter()
            .any(|header| header.name.eq_ignore_ascii_case("authorization"))
        {
            push_unique(
                &mut report.warnings,
                "The command has both an Authorization header and -u; the header was kept and -u was ignored.".to_owned(),
            );
        } else {
            apply_basic_auth(&user, &mut headers, &mut table, &mut report.warnings);
        }
    }
    let name = request_name_from_url(&method, &url);
    let draft = Draft {
        headers,
        body,
        ..Draft::new(name, method, url)
    };
    let request = finish(draft, &mut table, &mut report).ok_or_else(|| {
        EngineError::Api(
            report
                .skipped
                .first()
                .cloned()
                .unwrap_or_else(|| "the command could not be imported".to_owned()),
        )
    })?;
    let requests = vec![request];
    let report = report_for(&requests, report, &table);
    Ok((
        ApiRequestImport {
            collection_name: "Imported from cURL".to_owned(),
            requests,
            variables: table.variables.clone(),
            report,
        },
        table.secrets,
    ))
}

/// `-u user:password` becomes a Basic header whose base64 credential lives in a
/// secret variable. With variables in either part the value cannot be encoded
/// ahead of time, so the parts stay readable and the report says so.
fn apply_basic_auth(
    user: &str,
    headers: &mut Vec<ApiHttpHeader>,
    table: &mut VariableTable,
    warnings: &mut Vec<String>,
) {
    let (name, password) = user.split_once(':').unwrap_or((user, ""));
    let name = rewrite_placeholders(name, table);
    let password = rewrite_placeholders(password, table);
    if name.contains("{{") || password.contains("{{") {
        let password = if password.is_empty() || password.contains("{{") {
            password
        } else {
            table.hide("basic_password", &password)
        };
        set_header(headers, "Authorization", format!("Basic {name}:{password}"));
        push_unique(
            warnings,
            "Basic auth uses a variable; Elucid does not encode it, so the secret must hold the base64 of user:password.".to_owned(),
        );
    } else {
        use base64::Engine as _;
        let encoded =
            base64::engine::general_purpose::STANDARD.encode(format!("{name}:{password}"));
        let placeholder = table.hide("basic_auth", &encoded);
        set_header(headers, "Authorization", format!("Basic {placeholder}"));
    }
}

fn request_name_from_url(method: &str, url: &str) -> String {
    let path = url
        .split_once("://")
        .map_or(url, |(_, rest)| rest)
        .split_once('/')
        .map_or("/", |(_, path)| path)
        .split(['?', '#'])
        .next()
        .unwrap_or("/");
    format!(
        "{} /{}",
        method.to_ascii_uppercase(),
        path.trim_start_matches('/')
    )
    .trim_end()
    .to_owned()
}

// ---------------------------------------------------------------------------
// Postman
// ---------------------------------------------------------------------------

fn text_of(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

fn description_of(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) => Some(text.clone()),
        Value::Object(object) => object
            .get("content")
            .and_then(Value::as_str)
            .map(str::to_owned),
        _ => None,
    }
}

fn disabled(value: &Value) -> bool {
    value
        .get("disabled")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Postman keeps auth parameters either as a list of `{key, value}` or as an
/// object, depending on the export version.
fn auth_param(auth: &Value, kind: &str, key: &str) -> Option<String> {
    match auth.get(kind)? {
        Value::Array(items) => items
            .iter()
            .find(|item| item.get("key").and_then(Value::as_str) == Some(key))
            .and_then(|item| text_of(item.get("value"))),
        Value::Object(object) => text_of(object.get(key)),
        _ => None,
    }
}

struct PostmanImport<'a> {
    table: VariableTable,
    report: ApiRequestImportReport,
    requests: Vec<ApiSavedRequest>,
    names: HashSet<String>,
    scripts: usize,
    _marker: std::marker::PhantomData<&'a ()>,
}

impl PostmanImport<'_> {
    fn warn(&mut self, message: impl Into<String>) {
        push_unique(&mut self.report.warnings, message.into());
    }

    fn skip(&mut self, message: impl Into<String>) {
        push_unique(&mut self.report.skipped, message.into());
    }

    fn unique_name(&mut self, base: &str) -> String {
        let base = if base.trim().is_empty() {
            "Request"
        } else {
            base.trim()
        };
        let mut name = short(base);
        let mut suffix = 2;
        while !self.names.insert(name.clone()) {
            name = format!("{} ({suffix})", short(base));
            suffix += 1;
        }
        name
    }

    fn count_scripts(&mut self, item: &Value) {
        let Some(events) = item.get("event").and_then(Value::as_array) else {
            return;
        };
        for event in events {
            let has_code = event
                .get("script")
                .and_then(|script| script.get("exec"))
                .is_some_and(|exec| match exec {
                    Value::Array(lines) => lines
                        .iter()
                        .any(|line| line.as_str().is_some_and(|line| !line.trim().is_empty())),
                    Value::String(text) => !text.trim().is_empty(),
                    _ => false,
                });
            if has_code && !disabled(event) {
                self.scripts += 1;
            }
        }
    }

    fn url(&mut self, url: &Value, name: &str) -> String {
        match url {
            Value::String(text) => text.clone(),
            Value::Object(object) => {
                if let Some(raw) = object.get("raw").and_then(Value::as_str) {
                    let mut raw = raw.to_owned();
                    let extra = object
                        .get("query")
                        .and_then(Value::as_array)
                        .map(|query| {
                            query
                                .iter()
                                .filter(|param| {
                                    disabled(param)
                                        && param.get("key").and_then(Value::as_str).is_some()
                                })
                                .count()
                        })
                        .unwrap_or(0);
                    if extra > 0 && raw.contains('?') {
                        // Disabled query parameters stay in `raw`; drop them.
                        let (base, query) = raw.split_once('?').unwrap_or((raw.as_str(), ""));
                        let enabled = query
                            .split('&')
                            .filter(|pair| {
                                let key = pair.split('=').next().unwrap_or("");
                                !object.get("query").and_then(Value::as_array).is_some_and(
                                    |params| {
                                        params.iter().any(|param| {
                                            disabled(param)
                                                && param.get("key").and_then(Value::as_str)
                                                    == Some(key)
                                        })
                                    },
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("&");
                        raw = if enabled.is_empty() {
                            base.to_owned()
                        } else {
                            format!("{base}?{enabled}")
                        };
                    }
                    return raw;
                }
                let host = match object.get("host") {
                    Some(Value::Array(parts)) => parts
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join("."),
                    Some(Value::String(host)) => host.clone(),
                    _ => String::new(),
                };
                let path = match object.get("path") {
                    Some(Value::Array(parts)) => parts
                        .iter()
                        .filter_map(|part| {
                            part.as_str()
                                .map(str::to_owned)
                                .or_else(|| text_of(part.get("value")))
                        })
                        .collect::<Vec<_>>()
                        .join("/"),
                    Some(Value::String(path)) => path.trim_start_matches('/').to_owned(),
                    _ => String::new(),
                };
                let protocol = object
                    .get("protocol")
                    .and_then(Value::as_str)
                    .unwrap_or("https");
                let port = text_of(object.get("port"))
                    .map(|port| format!(":{port}"))
                    .unwrap_or_default();
                let query = object
                    .get("query")
                    .and_then(Value::as_array)
                    .map(|params| {
                        params
                            .iter()
                            .filter(|param| !disabled(param))
                            .filter_map(|param| {
                                let key = param.get("key").and_then(Value::as_str)?;
                                let value = text_of(param.get("value")).unwrap_or_default();
                                Some(format!("{key}={value}"))
                            })
                            .collect::<Vec<_>>()
                            .join("&")
                    })
                    .unwrap_or_default();
                let mut built = format!("{protocol}://{host}{port}/{path}");
                if !query.is_empty() {
                    built.push('?');
                    built.push_str(&query);
                }
                if host.is_empty() {
                    self.warn(format!("{name}: the URL has no host"));
                }
                built
            }
            _ => String::new(),
        }
    }

    fn body(
        &mut self,
        body: &Value,
        headers: &mut Vec<ApiHttpHeader>,
        name: &str,
    ) -> Option<String> {
        if disabled(body) {
            return None;
        }
        match body.get("mode").and_then(Value::as_str).unwrap_or("raw") {
            "raw" => {
                let raw = text_of(body.get("raw"))?;
                let language = body
                    .get("options")
                    .and_then(|options| options.get("raw"))
                    .and_then(|raw| raw.get("language"))
                    .and_then(Value::as_str);
                if content_type(headers).is_none()
                    && let Some(kind) = match language {
                        Some("json") => Some("application/json"),
                        Some("xml") => Some("application/xml"),
                        Some("html") => Some("text/html"),
                        Some("javascript") => Some("application/javascript"),
                        _ => None,
                    }
                {
                    headers.push(ApiHttpHeader {
                        name: "Content-Type".to_owned(),
                        value: kind.to_owned(),
                    });
                }
                Some(raw)
            }
            "urlencoded" => {
                if content_type(headers).is_none() {
                    headers.push(ApiHttpHeader {
                        name: "Content-Type".to_owned(),
                        value: "application/x-www-form-urlencoded".to_owned(),
                    });
                }
                let pairs = body
                    .get("urlencoded")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter(|item| !disabled(item))
                            .filter_map(|item| {
                                let key = item.get("key").and_then(Value::as_str)?;
                                let value = text_of(item.get("value")).unwrap_or_default();
                                Some(
                                    format!("{}={}", percent_encode(key), percent_encode(&value))
                                        .replace("%7B%7B", "{{")
                                        .replace("%7D%7D", "}}"),
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("&")
                    })
                    .unwrap_or_default();
                Some(pairs)
            }
            "graphql" => {
                let graphql = body.get("graphql")?;
                if content_type(headers).is_none() {
                    headers.push(ApiHttpHeader {
                        name: "Content-Type".to_owned(),
                        value: "application/json".to_owned(),
                    });
                }
                let query = text_of(graphql.get("query")).unwrap_or_default();
                let variables = text_of(graphql.get("variables"))
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                    .unwrap_or_else(|| Value::Object(Default::default()));
                serde_json::to_string_pretty(&serde_json::json!({
                    "query": query,
                    "variables": variables,
                }))
                .ok()
            }
            "formdata" => {
                self.warn(format!(
                    "{name}: the multipart form body was not imported; Elucid sends text bodies only"
                ));
                None
            }
            "file" => {
                self.warn(format!("{name}: the file body was not imported"));
                None
            }
            other => {
                self.warn(format!("{name}: the body mode {other} was not imported"));
                None
            }
        }
    }

    fn auth(
        &mut self,
        auth: &Value,
        headers: &mut Vec<ApiHttpHeader>,
        url: &mut String,
        name: &str,
    ) {
        let kind = auth.get("type").and_then(Value::as_str).unwrap_or("noauth");
        let secret_value = |this: &mut Self, key: &str, hint: &str| -> Option<String> {
            let value = auth_param(auth, kind, key)?;
            if value.is_empty() {
                return None;
            }
            if let Some(source) = placeholder_only(&value) {
                let variable = this.table.declare(source, None, true);
                return Some(format!("{{{{{variable}}}}}"));
            }
            if value.contains("{{") {
                return Some(rewrite_placeholders(&value, &mut this.table));
            }
            Some(this.table.hide(hint, &value))
        };
        match kind {
            "noauth" => {}
            "bearer" => {
                if let Some(token) = secret_value(self, "token", "bearer_token") {
                    set_header(headers, "Authorization", format!("Bearer {token}"));
                }
            }
            "basic" => {
                let username = auth_param(auth, kind, "username").unwrap_or_default();
                let password = auth_param(auth, kind, "password").unwrap_or_default();
                let username = rewrite_placeholders(&username, &mut self.table);
                let mut warnings = Vec::new();
                apply_basic_auth(
                    &format!("{username}:{password}"),
                    headers,
                    &mut self.table,
                    &mut warnings,
                );
                for warning in warnings {
                    self.warn(format!("{name}: {warning}"));
                }
            }
            "apikey" => {
                let key = auth_param(auth, kind, "key").unwrap_or_default();
                let location = auth_param(auth, kind, "in").unwrap_or_else(|| "header".to_owned());
                if key.is_empty() {
                    self.warn(format!("{name}: the API key has no name and was left out"));
                } else if let Some(value) = secret_value(self, "value", &key) {
                    if location == "query" {
                        url.push(if url.contains('?') { '&' } else { '?' });
                        url.push_str(&format!("{}={value}", percent_encode(&key)));
                    } else {
                        set_header(headers, &key, value);
                    }
                }
            }
            other => self.warn(format!(
                "{name}: {other} auth is not imported; add the header the server expects"
            )),
        }
    }

    fn request(&mut self, item: &Value, inherited_auth: Option<&Value>, folder: &str) {
        if self.requests.len() >= MAX_IMPORT_REQUESTS {
            self.skip(format!(
                "Only the first {MAX_IMPORT_REQUESTS} requests were imported"
            ));
            return;
        }
        let raw_name = item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Request");
        let label = if folder.is_empty() {
            raw_name.to_owned()
        } else {
            format!("{folder} / {raw_name}")
        };
        let Some(request) = item.get("request") else {
            self.skip(format!("{label}: the item has no request"));
            return;
        };
        if let Some(text) = request.as_str() {
            // Older exports store a bare URL string.
            let name = self.unique_name(&label);
            let draft = Draft::new(name, "GET".to_owned(), text.to_owned());
            if let Some(saved) = finish(draft, &mut self.table, &mut self.report) {
                self.requests.push(saved);
            }
            return;
        }
        let method = request
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("GET")
            .to_owned();
        let mut url = self.url(request.get("url").unwrap_or(&Value::Null), &label);
        // `:orderId` path segments are Postman's path variables.
        url = url
            .split('/')
            .map(|segment| match segment.strip_prefix(':') {
                Some(name)
                    if !name.is_empty()
                        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') =>
                {
                    format!("{{{{{name}}}}}")
                }
                _ => segment.to_owned(),
            })
            .collect::<Vec<_>>()
            .join("/");
        let mut headers = request
            .get("header")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter(|header| !disabled(header))
                    .filter_map(|header| {
                        Some(ApiHttpHeader {
                            name: header.get("key").and_then(Value::as_str)?.to_owned(),
                            value: text_of(header.get("value")).unwrap_or_default(),
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let body = request
            .get("body")
            .and_then(|body| self.body(body, &mut headers, &label));
        let auth = request
            .get("auth")
            .filter(|auth| !auth.is_null())
            .or(inherited_auth)
            .cloned();
        if let Some(auth) = auth {
            self.auth(&auth, &mut headers, &mut url, &label);
        }
        let name = self.unique_name(&label);
        let draft = Draft {
            headers,
            body,
            ..Draft::new(name, method, url)
        };
        if let Some(saved) = finish(draft, &mut self.table, &mut self.report) {
            self.requests.push(saved);
        }
    }

    fn items(
        &mut self,
        items: &[Value],
        inherited_auth: Option<&Value>,
        folder: &str,
        depth: usize,
    ) {
        if depth > MAX_FOLDER_DEPTH {
            self.skip(format!(
                "{folder}: folders nested deeper than {MAX_FOLDER_DEPTH} were skipped"
            ));
            return;
        }
        for item in items {
            self.count_scripts(item);
            let name = item.get("name").and_then(Value::as_str).unwrap_or("");
            if let Some(children) = item.get("item").and_then(Value::as_array) {
                let auth = item
                    .get("auth")
                    .filter(|auth| !auth.is_null())
                    .or(inherited_auth);
                let path = if folder.is_empty() {
                    name.to_owned()
                } else {
                    format!("{folder} / {name}")
                };
                self.items(children, auth, &path, depth + 1);
            } else {
                self.request(item, inherited_auth, folder);
            }
        }
    }
}

pub fn import_postman(
    content: &str,
    taken: &[String],
) -> Result<(ApiRequestImport, Vec<ImportedSecret>), EngineError> {
    if content.len() > MAX_IMPORT_BYTES {
        return Err(too_large());
    }
    let root: Value = serde_json::from_str(content.trim_start_matches('\u{feff}'))
        .map_err(|error| EngineError::Api(format!("the file is not valid JSON: {error}")))?;
    let schema = root
        .get("info")
        .and_then(|info| info.get("schema"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let items = root.get("item").and_then(Value::as_array);
    let Some(items) = items else {
        return Err(EngineError::Api(if root.get("values").is_some() {
            "this file is a Postman environment, not a collection; copy its values into the workspace variables".to_owned()
        } else {
            "the file is not a Postman collection: it has no item list".to_owned()
        }));
    };
    if !schema.is_empty() && !schema.contains("/v2.1.0/") && !schema.contains("/v2.0.0/") {
        return Err(EngineError::Api(format!(
            "the collection uses an unsupported schema: {}",
            short(schema)
        )));
    }
    let collection_name = root
        .get("info")
        .and_then(|info| info.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("Imported from Postman")
        .to_owned();
    let mut import = PostmanImport {
        table: VariableTable::new(taken),
        report: ApiRequestImportReport {
            request_count: 0,
            skipped: Vec::new(),
            warnings: Vec::new(),
            secrets: Vec::new(),
        },
        requests: Vec::new(),
        names: HashSet::new(),
        scripts: 0,
        _marker: std::marker::PhantomData,
    };
    if schema.is_empty() {
        import.warn("The file does not say which Postman schema it uses; it was read as v2.1.");
    }
    import.count_scripts(&root);
    if let Some(variables) = root.get("variable").and_then(Value::as_array) {
        for variable in variables.iter().filter(|variable| !disabled(variable)) {
            let Some(key) = variable.get("key").and_then(Value::as_str) else {
                continue;
            };
            let value = text_of(variable.get("value"));
            let secret = variable.get("type").and_then(Value::as_str) == Some("secret")
                || name_looks_secret(key);
            import.table.declare(key, value, secret);
        }
    }
    if let Some(text) = description_of(root.get("info").and_then(|info| info.get("description")))
        && !text.trim().is_empty()
    {
        import.warn("The collection description was not imported.");
    }
    let auth = root.get("auth").filter(|auth| !auth.is_null());
    import.items(items, auth, "", 0);
    if import.scripts > 0 {
        let count = import.scripts;
        import.warn(format!(
            "{count} Postman script{} skipped: Elucid never runs scripts. Add checks to the requests instead.",
            if count == 1 { " was" } else { "s were" }
        ));
    }
    let report = report_for(&import.requests, import.report, &import.table);
    Ok((
        ApiRequestImport {
            collection_name: short(&collection_name),
            requests: import.requests,
            variables: import.table.variables.clone(),
            report,
        },
        import.table.secrets,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header<'a>(request: &'a ApiSavedRequest, name: &str) -> Option<&'a str> {
        request
            .headers
            .iter()
            .find(|header| header.name.eq_ignore_ascii_case(name))
            .map(|header| header.value.as_str())
    }

    #[test]
    fn curl_is_split_like_a_shell_but_never_run() {
        let words = shell_words(
            "curl -X POST 'https://a.example/x y' \\\n  -H \"Accept: application/json\" --data \"{\\\"a\\\": 1}\" # comment\n",
        )
        .unwrap();
        assert_eq!(
            words,
            vec![
                "curl",
                "-X",
                "POST",
                "https://a.example/x y",
                "-H",
                "Accept: application/json",
                "--data",
                "{\"a\": 1}"
            ]
        );
        for bad in [
            "curl https://a.example | sh",
            "curl https://a.example; rm -rf ~",
            "curl https://a.example && echo done",
            "curl \"https://a.example/$HOME\"",
            "curl https://a.example/`id`",
            "curl https://a.example > out.json",
            "curl $(echo https://a.example)",
            "curl 'unclosed",
        ] {
            assert!(shell_words(bad).is_err(), "{bad}");
        }
        assert!(import_curl("wget https://a.example", &[]).is_err());
    }

    #[test]
    fn curl_import_moves_credentials_to_secrets() {
        let command = r#"curl -sSL -X POST "https://api.example.com/v1/orders?api_key=qk_live_9f8e7d6c5b4a&limit=5" \
  -H 'Content-Type: application/json' \
  -H "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.abc123" \
  -H 'X-Trace: {{trace}}' \
  --data-raw '{"sku":"A-1","password":"letmein-42"}'"#;
        let (import, secrets) = import_curl(command, &["trace".to_owned()]).unwrap();
        let request = &import.requests[0];
        assert_eq!(request.method, "POST");
        assert_eq!(
            request.url,
            "https://api.example.com/v1/orders?api_key={{api_key_secret}}&limit=5"
        );
        assert_eq!(
            header(request, "Authorization"),
            Some("Bearer {{Authorization_secret}}")
        );
        assert_eq!(header(request, "X-Trace"), Some("{{trace_2}}"));
        let body = request.body.as_deref().unwrap();
        assert!(body.contains("\"password\": \"{{password}}\""), "{body}");
        assert!(body.contains("\"sku\": \"A-1\""), "{body}");
        let stored = serde_json::to_string(&import).unwrap();
        for secret in ["qk_live", "eyJhbGci", "letmein"] {
            assert!(!stored.contains(secret), "{secret} leaked: {stored}");
        }
        let names = secrets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>();
        assert_eq!(
            names,
            vec!["api_key_secret", "Authorization_secret", "password"]
        );

        let (basic, secrets) =
            import_curl("curl -u shop:hunter2 https://a.example/me", &[]).unwrap();
        assert_eq!(
            header(&basic.requests[0], "Authorization"),
            Some("Basic {{basic_auth}}")
        );
        assert_eq!(secrets[0].name, "basic_auth");
        assert_eq!(
            secrets[0].value,
            base64::Engine::encode(&base64::engine::general_purpose::STANDARD, "shop:hunter2")
        );
        assert!(!serde_json::to_string(&basic).unwrap().contains("hunter2"));
        assert!(
            import
                .report
                .warnings
                .iter()
                .any(|warning| warning.contains("-L")),
            "{:?}",
            import.report.warnings
        );
        assert_eq!(import.report.secrets.len(), 3);
    }

    #[test]
    fn curl_data_implies_post_and_get_moves_it_to_the_query() {
        let (import, _) =
            import_curl("curl localhost:8080/login -d user=ada -d 'note=a b'", &[]).unwrap();
        let request = &import.requests[0];
        assert_eq!(request.method, "POST");
        assert_eq!(request.url, "http://localhost:8080/login");
        assert_eq!(request.body.as_deref(), Some("user=ada&note=a b"));
        assert_eq!(
            header(request, "Content-Type"),
            Some("application/x-www-form-urlencoded")
        );
        let (import, _) = import_curl(
            "curl -G https://a.example/search --data-urlencode 'q=rust lang'",
            &[],
        )
        .unwrap();
        assert_eq!(import.requests[0].method, "GET");
        assert_eq!(
            import.requests[0].url,
            "https://a.example/search?q=rust%20lang"
        );
        assert!(import.requests[0].body.is_none());
        let (import, _) = import_curl("curl --json '{\"a\":1}' https://a.example", &[]).unwrap();
        assert_eq!(
            header(&import.requests[0], "Accept"),
            Some("application/json")
        );
        for bad in [
            "curl -F file=@a.txt https://a.example",
            "curl -d @body.json https://a.example",
            "curl https://a.example https://b.example",
            "curl --frobnicate https://a.example",
            "curl -H 'Accept: a'",
        ] {
            assert!(import_curl(bad, &[]).is_err(), "{bad}");
        }
    }

    const COLLECTION: &str =
        include_str!("../../tests/fixtures/api/orders.postman_collection.json");

    #[test]
    fn postman_collection_imports_folders_auth_and_variables_without_scripts() {
        let (import, secrets) = import_postman(COLLECTION, &[]).unwrap();
        assert_eq!(import.collection_name, "Orders API");
        let names = import
            .requests
            .iter()
            .map(|request| request.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            vec![
                "Sign in",
                "Orders / List orders",
                "Orders / Create order",
                "Orders / Archive / Archive order",
                "Health",
            ]
        );
        let list = &import.requests[1];
        assert_eq!(list.url, "{{baseUrl}}/orders?status=open");
        assert_eq!(header(list, "Authorization"), Some("Bearer {{token}}"));
        assert_eq!(header(list, "X-Disabled"), None);
        let create = &import.requests[2];
        assert_eq!(create.method, "POST");
        assert_eq!(header(create, "Content-Type"), Some("application/json"));
        let sign_in = &import.requests[0];
        let body = sign_in.body.as_deref().unwrap();
        assert!(body.contains("\"password\": \"{{password}}\""), "{body}");
        let archive = &import.requests[3];
        assert_eq!(header(archive, "X-Api-Key"), Some("{{X-Api-Key}}"));
        assert_eq!(archive.url, "{{baseUrl}}/orders/{{orderId}}");
        assert!(
            import
                .variables
                .iter()
                .any(|v| v.name == "orderId" && !v.secret)
        );
        let health = &import.requests[4];
        assert_eq!(health.url, "https://status.example.com/health");

        let variable = |name: &str| {
            import
                .variables
                .iter()
                .find(|variable| variable.name == name)
                .unwrap_or_else(|| panic!("{name}"))
        };
        assert_eq!(
            variable("baseUrl").value.as_deref(),
            Some("https://api.example.com")
        );
        assert!(!variable("baseUrl").secret);
        assert!(variable("token").secret && variable("token").value.is_none());
        assert!(variable("password").secret);
        assert_eq!(
            secrets
                .iter()
                .map(|secret| (secret.name.as_str(), secret.value.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("password", "correct horse battery"),
                ("X-Api-Key", "ak_live_51H8xYz")
            ]
        );
        let stored = serde_json::to_string(&import).unwrap();
        assert!(!stored.contains("correct horse"), "{stored}");
        assert!(!stored.contains("ak_live"), "{stored}");
        assert!(
            import
                .report
                .warnings
                .iter()
                .any(|warning| warning.contains("3 Postman scripts were skipped")),
            "{:?}",
            import.report.warnings
        );
        assert!(
            import
                .report
                .warnings
                .iter()
                .any(|warning| warning.contains("digest")),
            "{:?}",
            import.report.warnings
        );
        assert_eq!(
            import.report.skipped.len(),
            1,
            "{:?}",
            import.report.skipped
        );
        assert!(import.report.skipped[0].contains("TRACE"));
    }

    #[test]
    fn postman_rejects_other_files() {
        assert!(import_postman("{\"values\": []}", &[]).is_err());
        assert!(import_postman("not json", &[]).is_err());
        assert!(
            import_postman(
                "{\"info\":{\"name\":\"x\",\"schema\":\"https://schema.getpostman.com/json/collection/v1.0.0/collection.json\"},\"item\":[]}",
                &[]
            )
            .is_err()
        );
    }
}
