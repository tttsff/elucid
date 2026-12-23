//! Secret rule families, labels and thresholds.
//!
//! Rules run over the complete UTF-8 text. They produce internal spans only;
//! `redact` turns those spans into value-bearing copies. Findings never carry
//! matched bytes.

use crate::SecretError;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::OnceLock;

/// Complete-text scan limit. Larger inputs fail closed; the scanner never
/// inspects a truncated preview.
pub const MAX_SCAN_BYTES: usize = 64 * 1024 * 1024;
/// Maximum number of merged findings in one scan. Larger result sets fail
/// closed rather than returning an incomplete finding list.
pub const MAX_FINDINGS: usize = 4096;
/// Internal raw-match budget. It is deliberately larger than the final
/// finding limit to absorb overlapping rule families before spans are merged.
const MAX_CANDIDATES: usize = MAX_FINDINGS * 16;
/// Minimum length of the context-gated high-entropy token family.
pub const MIN_ENTROPY_TOKEN_CHARS: usize = 32;
/// Minimum Shannon entropy (bits per character) for the high-entropy family.
pub const MIN_ENTROPY_BITS_PER_CHAR: f64 = 4.0;
/// Number of preceding lines inspected for high-entropy context.
pub const SENSITIVE_CONTEXT_LINES: usize = 2;
/// Maximum bytes of preceding/current-line context inspected per token.
const MAX_CONTEXT_BYTES: usize = 8 * 1024;
/// Replacement text used by the value-bearing redaction APIs.
pub(crate) const REDACTED: &str = "[redacted]";
/// Private-key blocks longer than this are not checked for placeholder text,
/// which keeps placeholder scanning bounded while all real keys are covered.
const MAX_PLACEHOLDER_BLOCK_BYTES: usize = 64 * 1024;

/// The rule family that matched. Findings carry this kind and a location, never
/// the matched value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretKind {
    /// A PEM/PGP/OpenSSH private-key block.
    PrivateKey,
    /// Credentials in a URL authority (`scheme://user:password@host`).
    UrlCredential,
    /// A known provider, package-host, cloud, payment or model-API token prefix.
    KnownToken,
    /// A JWT/JWE-like dot-separated token starting with `eyJ`.
    Jwt,
    /// A cookie or Authorization header value.
    AuthorizationHeader,
    /// A labelled assignment such as `password = ...` or a cookie header.
    LabelledSecret,
    /// A long high-entropy token with sensitive context.
    HighEntropyToken,
}

impl SecretKind {
    /// Human-readable, value-free label for UI and diagnostics.
    pub fn label(self) -> &'static str {
        match self {
            Self::PrivateKey => "private key",
            Self::UrlCredential => "URL credentials",
            Self::KnownToken => "known credential token",
            Self::Jwt => "JWT",
            Self::AuthorizationHeader => "authorization header",
            Self::LabelledSecret => "labelled secret assignment",
            Self::HighEntropyToken => "high-entropy token",
        }
    }

    /// Stable machine code, matching the serialized representation.
    pub fn code(self) -> &'static str {
        match self {
            Self::PrivateKey => "private_key",
            Self::UrlCredential => "url_credential",
            Self::KnownToken => "known_token",
            Self::Jwt => "jwt",
            Self::AuthorizationHeader => "authorization_header",
            Self::LabelledSecret => "labelled_secret",
            Self::HighEntropyToken => "high_entropy_token",
        }
    }
}

impl fmt::Display for SecretKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

/// A value-free finding. `line` and `column` are 1-based; `column` counts
/// Unicode scalar values. Byte offsets are half-open. `path` is unchanged
/// caller-supplied metadata (for example a relative file path or field label)
/// and must not contain the secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretFinding {
    /// Rule family.
    pub kind: SecretKind,
    /// Optional caller-supplied source label; report with `-`/`<input>` when
    /// absent. The crate never fills it with matched input.
    pub path: Option<String>,
    /// 1-based line number.
    pub line: u32,
    /// 1-based Unicode-scalar column within the line.
    pub column: u32,
    /// Half-open byte start in the scanned text.
    pub byte_start: usize,
    /// Half-open byte end in the scanned text.
    pub byte_end: usize,
}

impl fmt::Display for SecretFinding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.path {
            Some(path) => write!(
                formatter,
                "{path}:{}:{}: {}",
                self.line, self.column, self.kind
            ),
            None => write!(formatter, "{}:{}: {}", self.line, self.column, self.kind),
        }
    }
}

/// A merged rule span. `priority` is lower for more specific rule families and
/// breaks ties when two equal-width matches yield the same merged span.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RuleMatch {
    pub(crate) kind: SecretKind,
    pub(crate) start: usize,
    pub(crate) end: usize,
    priority: u8,
}

const PRIORITY_PRIVATE_KEY: u8 = 0;
const PRIORITY_URL_CREDENTIAL: u8 = 1;
const PRIORITY_KNOWN_TOKEN: u8 = 2;
const PRIORITY_JWT: u8 = 3;
const PRIORITY_AUTHORIZATION: u8 = 4;
const PRIORITY_LABELLED: u8 = 5;
const PRIORITY_HIGH_ENTROPY: u8 = 6;

const PLACEHOLDER_WORDS: &[&str] = &[
    "redacted",
    "[redacted]",
    "changeme",
    "changeit",
    "change-me",
    "change_me",
    "placeholder",
    "example",
    "sample",
    "dummy",
    "fake",
    "test",
    "testing",
    "secret",
    "secret_value",
    "password",
    "passwd",
    "pass",
    "pwd",
    "token",
    "bearer",
    "basic",
    "authorization",
    "apikey",
    "api_key",
    "api-key",
    "credentials",
    "credential",
    "none",
    "null",
    "nil",
    "true",
    "false",
    "undefined",
    "todo",
    "xxx",
    "xxxx",
    "xxxxx",
    "string",
    "number",
    "boolean",
    "value",
    "env",
    "default",
    "defaults",
    "required",
    "optional",
    "enabled",
    "disabled",
];

const TYPE_WORDS: &[&str] = &[
    "none",
    "null",
    "nil",
    "true",
    "false",
    "undefined",
    "string",
    "str",
    "bool",
    "boolean",
    "number",
    "int",
    "integer",
    "bytes",
    "any",
    "unknown",
    "env",
    "value",
    "required",
    "optional",
];

const REFERENCE_PREFIXES: &[&str] = &[
    "arn:aws:secretsmanager",
    "env.",
    "env:",
    "env::",
    "file:",
    "vault:",
    "secret:",
    "secrets:",
    "op://",
    "ssm://",
    "keychain:",
    "process.env",
    "os.environ",
    "os.getenv",
    "std::env",
    "system.getenv",
    "getenv(",
    "secrets.",
    "config.",
];

const SENSITIVE_KEY_SUFFIXES: &[&str] = &[
    "password",
    "passwords",
    "passwd",
    "passcode",
    "passphrase",
    "pwd",
    "secret",
    "secrets",
    "token",
    "apikey",
    "accesskey",
    "secretkey",
    "privatekey",
    "accountkey",
    "subscriptionkey",
    "signingkey",
    "encryptionkey",
    "masterkey",
    "sessionid",
    "sessiontoken",
    "authorizationcode",
    "clientsecret",
    "accesstoken",
    "refreshtoken",
    "idtoken",
    "authtoken",
    "bearertoken",
    "authorization",
    "proxyauthorization",
    "cookie",
    "cookies",
    "credential",
    "credentials",
];

const STRONG_KEY_COMPONENTS: &[&str] = &[
    "password",
    "passwords",
    "passwd",
    "pwd",
    "passcode",
    "passphrase",
    "secret",
    "secrets",
    "token",
    "authorization",
    "cookie",
    "cookies",
    "credential",
    "credentials",
    "bearer",
    "auth",
];

const STRONG_KEY_PAIRS: &[(&str, &str)] = &[
    ("api", "key"),
    ("access", "key"),
    ("secret", "key"),
    ("private", "key"),
    ("account", "key"),
    ("subscription", "key"),
    ("signing", "key"),
    ("encryption", "key"),
    ("master", "key"),
    ("session", "id"),
];

const BENIGN_KEY_LAST: &[&str] = &[
    "age",
    "alg",
    "algorithm",
    "algorithms",
    "budget",
    "budgets",
    "count",
    "counts",
    "dir",
    "dirs",
    "directory",
    "disabled",
    "encoding",
    "encodings",
    "endpoint",
    "endpoints",
    "enabled",
    "error",
    "errors",
    "expiration",
    "expires",
    "expiry",
    "file",
    "files",
    "format",
    "formats",
    "hash",
    "hashes",
    "host",
    "hosts",
    "id",
    "ids",
    "index",
    "indices",
    "kind",
    "kinds",
    "len",
    "length",
    "limit",
    "limits",
    "max",
    "maximum",
    "min",
    "minimum",
    "mode",
    "name",
    "names",
    "num",
    "number",
    "optional",
    "path",
    "paths",
    "pattern",
    "patterns",
    "policies",
    "policy",
    "port",
    "ports",
    "prefix",
    "prefixes",
    "quota",
    "quotas",
    "remaining",
    "required",
    "rule",
    "rules",
    "scheme",
    "schemes",
    "size",
    "sizes",
    "spent",
    "state",
    "stats",
    "statistics",
    "status",
    "suffix",
    "suffixes",
    "total",
    "totals",
    "ttl",
    "type",
    "types",
    "uri",
    "uris",
    "url",
    "urls",
    "usage",
    "used",
    "version",
    "versions",
    "warning",
    "warnings",
];

fn private_key_token_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(
            r"-----BEGIN (?P<begin>[A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?)-----|-----END (?P<end>[A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?)-----",
        )
        .expect("private-key header regex is valid")
    })
}

fn url_credential_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"(?i)\b[a-z][a-z0-9+.-]{1,15}://(?P<userinfo>[^/\s:@]*:[^/\s@]+)@")
            .expect("URL credential regex is valid")
    })
}

fn known_token_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(
            r"(?x)
            \b(?:AKIA|ASIA|AIDA|AROA|AIPA|ANPA|ANVA|APKA|AGPA)[A-Z0-9]{16}\b
            | \b(?:sk|rk)_(?:live|test)_[A-Za-z0-9]{16,}\b
            | \bwhsec_[A-Za-z0-9]{20,}\b
            | \bsq0(?:atp|csp)-[A-Za-z0-9_-]{16,}\b
            | \bgh[pousr]_[A-Za-z0-9]{20,}\b
            | \bgithub_pat_[A-Za-z0-9_]{20,}\b
            | \bgl(?:pat|ptt|rt|dt|ft)-[A-Za-z0-9_-]{20,}\b
            | \bxox[baprs]-[A-Za-z0-9-]{10,}\b
            | \bxapp-[A-Za-z0-9-]{10,}\b
            | \bsk-(?:(?:proj|ant|or|live|test|svcacct|admin)[-_])?[A-Za-z0-9_-]{20,}\b
            | \bAIza[0-9A-Za-z_-]{30,}\b
            | \bya29\.[0-9A-Za-z_-]{20,}\b
            | \bhf_[A-Za-z0-9]{20,}\b
            | \bnpm_[A-Za-z0-9]{20,}\b
            | \bpypi-[A-Za-z0-9_-]{30,}\b
            | \brubygems_[A-Za-z0-9]{20,}\b
            | \bdo[op]_v1_[a-fA-F0-9]{64}\b
            | \bhv[sbr]\.[A-Za-z0-9_-]{20,}\b
            | \bgsk_[A-Za-z0-9]{20,}\b
            | \bpplx-[A-Za-z0-9_-]{20,}\b
            | \bxai-[A-Za-z0-9_-]{20,}\b
            | \br8_[A-Za-z0-9]{20,}\b
            | \bntn_[A-Za-z0-9]{20,}\b
            | \blin_api_[A-Za-z0-9]{20,}\b
            | \bSG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{20,}\b
            | \bkey-[0-9a-f]{32}\b
            | \bSK[0-9a-f]{32}\b
            ",
        )
        .expect("known-token regex is valid")
    })
}

fn jwt_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}(?:\.[A-Za-z0-9_-]*){1,3}")
            .expect("JWT regex is valid")
    })
}

fn authorization_header_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"(?i)\b(?:proxy-authorization|authorization)\s*[:=]\s*(?P<value>[^\r\n]+)")
            .expect("authorization header regex is valid")
    })
}

fn bare_authorization_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"(?i)\b(?:bearer|basic)\s+(?P<token>[A-Za-z0-9._~+/=-]{4,})")
            .expect("bare authorization regex is valid")
    })
}

fn cookie_header_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"(?i)\b(?:set-cookie|cookie)\s*[:=]\s*(?P<value>[^\r\n]+)")
            .expect("cookie header regex is valid")
    })
}

fn labelled_secret_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(
            r#"(?ix)
            \b(?P<label>
                [A-Za-z0-9_]*
                (?:
                    password|passwd|pwd|passcode|passphrase|
                    secret|token|
                    api[\x20_.-]?key|access[\x20_.-]?key|secret[\x20_.-]?key|
                    private[\x20_.-]?key|account[\x20_.-]?key|subscription[\x20_.-]?key|
                    signing[\x20_.-]?key|encryption[\x20_.-]?key|master[\x20_.-]?key|
                    authorization|proxy[\x20_.-]?authorization|authorization[\x20_.-]?code|
                    cookie|credential|credentials|
                    session[\x20_.-]?id|
                    auth|bearer
                )
                (?:[\x20_.-]?(?:values?|data|contents?|text|headers?))?
            )\b
            ["']?\s*(?::=|=>|:|=)\s*
            (?:
                "(?P<dq>(?:[^"\\\r\n]|\\.){4,})"
              | '(?P<sq>(?:[^'\\\r\n]|\\.){4,})'
              | (?P<bare>[^\s,;&)}\]"'`\#|]{4,})
            )
            "#,
        )
        .expect("labelled-secret regex is valid")
    })
}

fn high_entropy_token_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"[A-Za-z0-9+/=_-]{32,}").expect("high-entropy token regex is valid")
    })
}

fn sensitive_context_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(
            r"(?i)\b[A-Za-z0-9_]*(?:password|passwd|pwd|passcode|passphrase|secret|token|authorization(?:[ _.-]?code)?|cookie|credential|credentials|bearer|auth|jwt|signature)\b|\b[A-Za-z0-9_]*(?:api|access|secret|private|signing|encryption|master|account|subscription)[ _.-]?key\b|\b[A-Za-z0-9_]*session[ _.-]?id\b",
        )
        .expect("sensitive-context regex is valid")
    })
}

fn uuid_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"(?i)^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$")
            .expect("UUID regex is valid")
    })
}

fn placeholder_marker_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(
            r"(?i)placeholder|example|redacted|changeme|change[ _-]?me|your[ _-]|replace[ _-]?me|insert[ _-]?here|xxxx",
        )
        .expect("placeholder-marker regex is valid")
    })
}

fn starts_with_ascii_case_insensitive(value: &str, prefix: &str) -> bool {
    value
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn is_filesystem_path(value: &str) -> bool {
    let value = value.trim();
    if value.starts_with('/')
        || value.starts_with("~/")
        || value.starts_with("./")
        || value.starts_with("../")
        || value.starts_with("\\\\")
    {
        return true;
    }
    let bytes = value.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

fn is_reference_value(raw: &str) -> bool {
    let value = raw.trim();
    if value.is_empty() || is_filesystem_path(value) {
        return true;
    }
    if value.len() >= 3 && value.starts_with('%') && value.ends_with('%') {
        let inner = &value[1..value.len() - 1];
        if !inner.is_empty()
            && inner
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '_')
        {
            return true;
        }
    }
    REFERENCE_PREFIXES
        .iter()
        .any(|prefix| starts_with_ascii_case_insensitive(value, prefix))
}

fn has_placeholder_marker(value: &str) -> bool {
    placeholder_marker_regex().is_match(value)
}

fn is_mask(value: &str) -> bool {
    let mut characters = value.chars();
    if let Some(first) = characters.next()
        && value.chars().all(|character| character == first)
    {
        return true;
    }
    value
        .chars()
        .all(|character| matches!(character, '*' | 'x' | 'X' | '.'))
}

fn is_placeholder_word_sequence(value: &str) -> bool {
    let mut saw_word = false;
    for token in value.split(|character: char| {
        matches!(
            character,
            '_' | '-' | '.' | '/' | ':' | ',' | ';' | ' ' | '\t'
        )
    }) {
        if token.is_empty() {
            continue;
        }
        if token.chars().all(|character| character.is_ascii_digit()) {
            continue;
        }
        let without_digits = token.trim_end_matches(|character: char| character.is_ascii_digit());
        let token_is_placeholder = PLACEHOLDER_WORDS
            .iter()
            .any(|word| token.eq_ignore_ascii_case(word))
            || (without_digits.len() < token.len()
                && !without_digits.is_empty()
                && PLACEHOLDER_WORDS
                    .iter()
                    .any(|word| without_digits.eq_ignore_ascii_case(word)));
        if !token_is_placeholder {
            return false;
        }
        saw_word = true;
    }
    saw_word
}

fn is_dollar_variable(value: &str) -> bool {
    let Some(rest) = value.strip_prefix('$') else {
        return false;
    };
    !rest.is_empty()
        && rest
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
}

fn is_placeholder_value(raw: &str) -> bool {
    let value = raw.trim();
    if value.len() < 4 {
        return true;
    }
    if PLACEHOLDER_WORDS
        .iter()
        .any(|word| value.eq_ignore_ascii_case(word))
    {
        return true;
    }
    let without_digits = value.trim_end_matches(|character: char| character.is_ascii_digit());
    if without_digits.len() < value.len()
        && !without_digits.is_empty()
        && PLACEHOLDER_WORDS
            .iter()
            .any(|word| without_digits.eq_ignore_ascii_case(word))
    {
        return true;
    }
    if has_placeholder_marker(value) || is_placeholder_word_sequence(value) {
        return true;
    }
    if value.starts_with('<') && value.ends_with('>') {
        return true;
    }
    if value.starts_with("${") || value.starts_with("$(") || value.starts_with("{{") {
        return true;
    }
    if is_dollar_variable(value) || is_mask(value) {
        return true;
    }
    if value.starts_with('%') && value.ends_with('%') {
        let inner = &value[1..value.len() - 1];
        if !inner.is_empty()
            && inner
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '_')
        {
            return true;
        }
    }
    false
}

fn has_repeated_char_run(value: &str, minimum: usize) -> bool {
    let mut previous = None;
    let mut run = 0usize;
    for character in value.chars() {
        if previous == Some(character) {
            run += 1;
            if run >= minimum {
                return true;
            }
        } else {
            previous = Some(character);
            run = 1;
        }
    }
    false
}

fn is_known_token_placeholder(value: &str) -> bool {
    is_placeholder_value(value) || has_repeated_char_run(value, 6)
}

fn looks_like_code_reference(raw: &str, quoted: bool) -> bool {
    if is_reference_value(raw) {
        return true;
    }
    if quoted {
        return false;
    }
    let value = raw.trim();
    if value.is_empty() {
        return true;
    }
    if value.starts_with('$') || value.starts_with('%') || value.starts_with('{') {
        return true;
    }
    if value.contains('(') || value.contains("::") || value.contains("->") || value.contains("=>") {
        return true;
    }
    TYPE_WORDS
        .iter()
        .any(|word| value.eq_ignore_ascii_case(word))
}

fn is_known_auth_scheme(value: &str) -> bool {
    [
        "bearer",
        "basic",
        "token",
        "digest",
        "negotiate",
        "apikey",
        "api-key",
        "aws4-hmac-sha256",
        "oauth",
        "sso",
        "hmac",
        "sharedkey",
        "ntlm",
    ]
    .iter()
    .any(|scheme| value.eq_ignore_ascii_case(scheme))
}

fn looks_like_credential_token(value: &str) -> bool {
    if value.len() < 4 || is_placeholder_value(value) || is_known_auth_scheme(value) {
        return false;
    }
    let mut has_digit_or_symbol = false;
    let mut has_upper = false;
    let mut has_lower = false;
    for character in value.chars() {
        if character.is_ascii_digit() || !character.is_ascii_alphanumeric() {
            has_digit_or_symbol = true;
        }
        if character.is_ascii_uppercase() {
            has_upper = true;
        }
        if character.is_ascii_lowercase() {
            has_lower = true;
        }
    }
    has_digit_or_symbol || (has_upper && has_lower) || value.len() >= 20
}

fn looks_like_standalone_token(value: &str) -> bool {
    if value.len() < 4 || is_placeholder_value(value) || is_known_auth_scheme(value) {
        return false;
    }
    value
        .chars()
        .any(|character| character.is_ascii_digit() || !character.is_ascii_alphanumeric())
        || value.len() >= 20
}

fn is_header_label(label: &str) -> bool {
    is_authorization_label(label)
        || label.eq_ignore_ascii_case("cookie")
        || label.eq_ignore_ascii_case("set-cookie")
}

fn is_authorization_label(label: &str) -> bool {
    label.eq_ignore_ascii_case("authorization") || label.eq_ignore_ascii_case("proxy-authorization")
}

fn labelled_value<'a>(captures: &'a regex::Captures<'a>) -> Option<(&'a str, bool, usize, usize)> {
    if let Some(value) = captures.name("dq") {
        return Some((value.as_str(), true, value.start(), value.end()));
    }
    if let Some(value) = captures.name("sq") {
        return Some((value.as_str(), true, value.start(), value.end()));
    }
    if let Some(value) = captures.name("bare") {
        return Some((value.as_str(), false, value.start(), value.end()));
    }
    None
}

fn authorization_value_span(value: &str, value_start: usize) -> Option<(usize, usize)> {
    let leading = value.len() - value.trim_start().len();
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('"') || trimmed.starts_with('\'') {
        return None;
    }
    if is_placeholder_value(trimmed) {
        return None;
    }
    let base = value_start + leading;
    let end = base + trimmed.len();
    let Some(first_end) = trimmed.find(|character: char| character.is_whitespace()) else {
        return looks_like_standalone_token(trimmed).then_some((base, end));
    };
    let first = &trimmed[..first_end];
    let rest_raw = &trimmed[first_end..];
    let rest = rest_raw.trim_start();
    if rest.is_empty() {
        return looks_like_standalone_token(first).then_some((base, end));
    }
    let rest_offset = first_end + (rest_raw.len() - rest.len());
    let rest_start = base + rest_offset;
    if rest.contains('=') {
        return Some((rest_start, end));
    }
    if rest.chars().any(char::is_whitespace)
        || is_known_auth_scheme(rest)
        || !looks_like_credential_token(rest)
    {
        return None;
    }
    Some((rest_start, end))
}

fn cookie_value_span(value: &str, value_start: usize) -> Option<(usize, usize)> {
    let leading = value.len() - value.trim_start().len();
    let trimmed = value.trim();
    if trimmed.len() < 4
        || trimmed.starts_with('"')
        || trimmed.starts_with('\'')
        || is_placeholder_value(trimmed)
        || !trimmed.contains('=')
    {
        return None;
    }
    let start = value_start + leading;
    Some((start, start + trimmed.len()))
}

fn private_key_spans(text: &str) -> Result<Vec<(usize, usize)>, SecretError> {
    let mut spans = Vec::new();
    let mut stack: Vec<(&str, usize)> = Vec::new();
    for captures in private_key_token_regex().captures_iter(text) {
        let Some(whole) = captures.get(0) else {
            continue;
        };
        if let Some(begin) = captures.name("begin") {
            stack.push((begin.as_str(), whole.start()));
        } else if let Some(end) = captures.name("end")
            && let Some(position) = stack.iter().rposition(|(label, _)| *label == end.as_str())
        {
            let (_, start) = stack[position];
            if spans.len() >= MAX_CANDIDATES {
                return Err(SecretError::TooManyFindings {
                    limit: MAX_FINDINGS,
                });
            }
            spans.push((start, whole.end()));
            stack.truncate(position);
        }
    }
    Ok(spans)
}

fn push_candidate(
    candidates: &mut Vec<RuleMatch>,
    kind: SecretKind,
    priority: u8,
    start: usize,
    end: usize,
) -> Result<(), SecretError> {
    if end <= start {
        return Ok(());
    }
    if candidates.len() >= MAX_CANDIDATES {
        return Err(SecretError::TooManyFindings {
            limit: MAX_FINDINGS,
        });
    }
    candidates.push(RuleMatch {
        kind,
        start,
        end,
        priority,
    });
    Ok(())
}

fn shannon_entropy(value: &str) -> f64 {
    let mut counts = [0usize; 256];
    let mut total = 0usize;
    for byte in value.bytes() {
        counts[byte as usize] += 1;
        total += 1;
    }
    if total == 0 {
        return 0.0;
    }
    let total = total as f64;
    counts
        .iter()
        .filter(|count| **count > 0)
        .map(|count| {
            let probability = *count as f64 / total;
            -probability * probability.log2()
        })
        .sum()
}

fn has_mixed_classes(value: &str) -> bool {
    let mut has_digit = false;
    let mut has_alpha = false;
    for character in value.chars() {
        if character.is_ascii_digit() {
            has_digit = true;
        } else if character.is_ascii_alphabetic() {
            has_alpha = true;
        }
    }
    has_digit && has_alpha
}

fn is_uuid_or_hash(value: &str) -> bool {
    uuid_regex().is_match(value)
        || (value.len() >= 32 && value.as_bytes().iter().all(|byte| byte.is_ascii_hexdigit()))
}

fn has_sensitive_context(text: &str, start: usize, end: usize) -> bool {
    let bytes = text.as_bytes();
    let lower_bound = start.saturating_sub(MAX_CONTEXT_BYTES);
    let mut index = start;
    let mut newlines = 0usize;
    while index > lower_bound {
        index -= 1;
        if bytes[index] == b'\n' {
            newlines += 1;
            if newlines > SENSITIVE_CONTEXT_LINES {
                break;
            }
        }
    }
    let mut context_start = if newlines > SENSITIVE_CONTEXT_LINES {
        index + 1
    } else {
        lower_bound
    };
    while context_start < start && !text.is_char_boundary(context_start) {
        context_start += 1;
    }
    let after_limit = end.saturating_add(MAX_CONTEXT_BYTES).min(text.len());
    let Some(tail) = text.get(end..) else {
        return false;
    };
    let mut line_end = tail.find('\n').map_or(text.len(), |offset| end + offset);
    if line_end > after_limit {
        line_end = after_limit;
    }
    while line_end > end && !text.is_char_boundary(line_end) {
        line_end -= 1;
    }
    let before = &text[context_start..start];
    let after = &text[end..line_end];
    sensitive_context_regex().is_match(before) || sensitive_context_regex().is_match(after)
}

/// Collect, merge and sort all rule-family matches. Overlapping matches are
/// merged so a specific inner match can never hide a broader secret span. The
/// kind of a merged finding comes from the widest contributing match, with
/// rule priority breaking width ties.
pub(crate) fn collect_matches(text: &str) -> Result<Vec<RuleMatch>, SecretError> {
    if text.len() > MAX_SCAN_BYTES {
        return Err(SecretError::TooLarge {
            bytes: text.len(),
            limit: MAX_SCAN_BYTES,
        });
    }

    let mut candidates = Vec::new();

    for (start, end) in private_key_spans(text)? {
        let block = &text[start..end];
        if block.len() <= MAX_PLACEHOLDER_BLOCK_BYTES && is_placeholder_value(block) {
            continue;
        }
        push_candidate(
            &mut candidates,
            SecretKind::PrivateKey,
            PRIORITY_PRIVATE_KEY,
            start,
            end,
        )?;
    }

    for captures in url_credential_regex().captures_iter(text) {
        let Some(userinfo) = captures.name("userinfo") else {
            continue;
        };
        let Some((_, password)) = userinfo.as_str().split_once(':') else {
            continue;
        };
        if password.is_empty() || is_placeholder_value(password) || is_reference_value(password) {
            continue;
        }
        push_candidate(
            &mut candidates,
            SecretKind::UrlCredential,
            PRIORITY_URL_CREDENTIAL,
            userinfo.start(),
            userinfo.end(),
        )?;
    }

    for matched in known_token_regex().find_iter(text) {
        if is_known_token_placeholder(matched.as_str()) {
            continue;
        }
        push_candidate(
            &mut candidates,
            SecretKind::KnownToken,
            PRIORITY_KNOWN_TOKEN,
            matched.start(),
            matched.end(),
        )?;
    }

    for matched in jwt_regex().find_iter(text) {
        if is_placeholder_value(matched.as_str()) {
            continue;
        }
        push_candidate(
            &mut candidates,
            SecretKind::Jwt,
            PRIORITY_JWT,
            matched.start(),
            matched.end(),
        )?;
    }

    for captures in authorization_header_regex().captures_iter(text) {
        let Some(value) = captures.name("value") else {
            continue;
        };
        if let Some((start, end)) = authorization_value_span(value.as_str(), value.start()) {
            push_candidate(
                &mut candidates,
                SecretKind::AuthorizationHeader,
                PRIORITY_AUTHORIZATION,
                start,
                end,
            )?;
        }
    }

    for captures in cookie_header_regex().captures_iter(text) {
        let Some(value) = captures.name("value") else {
            continue;
        };
        if let Some((start, end)) = cookie_value_span(value.as_str(), value.start()) {
            push_candidate(
                &mut candidates,
                SecretKind::LabelledSecret,
                PRIORITY_LABELLED,
                start,
                end,
            )?;
        }
    }

    for captures in bare_authorization_regex().captures_iter(text) {
        let Some(token) = captures.name("token") else {
            continue;
        };
        if !looks_like_credential_token(token.as_str()) {
            continue;
        }
        push_candidate(
            &mut candidates,
            SecretKind::AuthorizationHeader,
            PRIORITY_AUTHORIZATION,
            token.start(),
            token.end(),
        )?;
    }

    for captures in labelled_secret_regex().captures_iter(text) {
        let Some(label) = captures.name("label") else {
            continue;
        };
        let Some((value, quoted, start, end)) = labelled_value(&captures) else {
            continue;
        };
        if label.as_str().eq_ignore_ascii_case("oauth") {
            continue;
        }
        if !quoted && is_header_label(label.as_str()) {
            let recognized = if is_authorization_label(label.as_str()) {
                authorization_value_span(value, start).map(|span| {
                    (
                        SecretKind::AuthorizationHeader,
                        PRIORITY_AUTHORIZATION,
                        span,
                    )
                })
            } else {
                cookie_value_span(value, start)
                    .map(|span| (SecretKind::LabelledSecret, PRIORITY_LABELLED, span))
            };
            if let Some((kind, priority, (start, end))) = recognized {
                push_candidate(&mut candidates, kind, priority, start, end)?;
            }
            continue;
        }
        if is_placeholder_value(value) || looks_like_code_reference(value, quoted) {
            continue;
        }
        push_candidate(
            &mut candidates,
            SecretKind::LabelledSecret,
            PRIORITY_LABELLED,
            start,
            end,
        )?;
    }

    for matched in high_entropy_token_regex().find_iter(text) {
        let token = matched.as_str();
        if token.len() < MIN_ENTROPY_TOKEN_CHARS
            || is_placeholder_value(token)
            || is_uuid_or_hash(token)
            || !has_mixed_classes(token)
            || shannon_entropy(token) < MIN_ENTROPY_BITS_PER_CHAR
            || !has_sensitive_context(text, matched.start(), matched.end())
        {
            continue;
        }
        push_candidate(
            &mut candidates,
            SecretKind::HighEntropyToken,
            PRIORITY_HIGH_ENTROPY,
            matched.start(),
            matched.end(),
        )?;
    }

    candidates.sort_by(|left, right| {
        left.start
            .cmp(&right.start)
            .then(left.end.cmp(&right.end))
            .then(left.priority.cmp(&right.priority))
    });

    struct Merged {
        kind: SecretKind,
        start: usize,
        end: usize,
        best_width: usize,
        best_priority: u8,
    }

    let mut merged: Vec<Merged> = Vec::new();
    for candidate in candidates {
        let width = candidate.end - candidate.start;
        if let Some(last) = merged.last_mut()
            && candidate.start < last.end
        {
            if candidate.end > last.end {
                last.end = candidate.end;
            }
            if width > last.best_width
                || (width == last.best_width && candidate.priority < last.best_priority)
            {
                last.kind = candidate.kind;
                last.best_width = width;
                last.best_priority = candidate.priority;
            }
            continue;
        }
        merged.push(Merged {
            kind: candidate.kind,
            start: candidate.start,
            end: candidate.end,
            best_width: width,
            best_priority: candidate.priority,
        });
    }

    if merged.len() > MAX_FINDINGS {
        return Err(SecretError::TooManyFindings {
            limit: MAX_FINDINGS,
        });
    }

    Ok(merged
        .into_iter()
        .map(|matched| RuleMatch {
            kind: matched.kind,
            start: matched.start,
            end: matched.end,
            priority: matched.best_priority,
        })
        .collect())
}

fn key_components(key: &str) -> Vec<String> {
    let mut components = Vec::new();
    let mut current = String::new();
    let mut previous: Option<char> = None;
    for character in key.chars() {
        if character.is_ascii_alphanumeric() {
            if let Some(previous) = previous
                && previous.is_ascii_lowercase()
                && character.is_ascii_uppercase()
                && !current.is_empty()
            {
                components.push(std::mem::take(&mut current));
            }
            current.push(character.to_ascii_lowercase());
        } else if !current.is_empty() {
            components.push(std::mem::take(&mut current));
        }
        previous = Some(character);
    }
    if !current.is_empty() {
        components.push(current);
    }
    components
}

/// Whether a JSON object key names a secret-bearing value. The check is
/// deliberately conservative but avoids common non-secret names such as
/// `tokenizer`, `token_count` and `max_tokens`.
pub(crate) fn is_sensitive_key(key: &str) -> bool {
    if key.len() > 1024 {
        return false;
    }
    let components = key_components(key);
    if components.is_empty() {
        return false;
    }
    let compact = components.concat();
    if SENSITIVE_KEY_SUFFIXES
        .iter()
        .any(|suffix| compact.ends_with(*suffix))
    {
        return true;
    }
    let Some(last) = components.last() else {
        return false;
    };
    if BENIGN_KEY_LAST.contains(&last.as_str()) {
        return false;
    }
    if components
        .iter()
        .any(|component| STRONG_KEY_COMPONENTS.contains(&component.as_str()))
    {
        return true;
    }
    components.windows(2).any(|pair| {
        STRONG_KEY_PAIRS
            .iter()
            .any(|(first, second)| pair[0].as_str() == *first && pair[1].as_str() == *second)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensitive_key_detection_avoids_counts_and_tokenizers() {
        for key in [
            "password",
            "accessToken",
            "apiKey",
            "client_secret",
            "authorization",
            "Cookie",
            "sessionId",
            "cookieValue",
            "api_key_value",
            "awsSecretAccessKey",
            "private_key_pem",
        ] {
            assert!(is_sensitive_key(key), "expected sensitive key: {key}");
        }
        for key in [
            "tokenizer",
            "token_count",
            "max_tokens",
            "tokenType",
            "passwordHash",
            "publicKey",
            "clientId",
            "oauth",
            "authType",
            "passwordPolicy",
            "secretName",
            "privateKeyFile",
        ] {
            assert!(!is_sensitive_key(key), "unexpected sensitive key: {key}");
        }
    }
}
