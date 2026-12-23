use engine_secrets::{
    MAX_FINDINGS, MAX_SCAN_BYTES, SecretError, SecretKind, redact_json_value, redact_text,
    scan_text,
};
use serde_json::{Map, Value, json};

const AWS_KEY: &str = "AKIA7XK9Q2M4Z8P1V3N5";
const GITHUB_TOKEN: &str = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
const OPENAI_KEY: &str = "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789";
const JWT: &str =
    "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
const HIGH_ENTROPY: &str = "aB3dE5fG7hJ9kL2mN4pQ6rS8tU0vW2xY4zA6bC8dE0fG2hI4jK";
const RSA_BLOCK: &str =
    "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEAmaterial\n-----END RSA PRIVATE KEY-----";

fn kinds(text: &str) -> Vec<SecretKind> {
    scan_text(None, text)
        .expect("scan should succeed")
        .into_iter()
        .map(|finding| finding.kind)
        .collect()
}

#[test]
fn detects_known_token_prefixes_for_cloud_source_host_payment_and_model_providers() {
    assert_eq!(
        kinds(&format!("aws {AWS_KEY} end")),
        vec![SecretKind::KnownToken]
    );
    assert!(kinds(&format!("github {GITHUB_TOKEN}")).contains(&SecretKind::KnownToken));
    assert!(kinds("slack xoxb-1234567890-abcdefghij").contains(&SecretKind::KnownToken));
    assert!(kinds("stripe sk_live_abcdefghijklmnop1234").contains(&SecretKind::KnownToken));
    assert!(kinds("gitlab glpat-abcdefghijklmnopqrstuvwx").contains(&SecretKind::KnownToken));
    assert!(kinds(&format!("openai {OPENAI_KEY}")).contains(&SecretKind::KnownToken));
    assert!(
        kinds("anthropic sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789")
            .contains(&SecretKind::KnownToken)
    );
    assert!(
        kinds("google AIzaSyA1234567890abcdefghijklmnopqrstuv").contains(&SecretKind::KnownToken)
    );
    assert!(
        kinds("huggingface hf_abcdefghijklmnopqrstuvwxyz0123456789")
            .contains(&SecretKind::KnownToken)
    );
    assert!(
        kinds("npm npm_abcdefghijklmnopqrstuvwxyz0123456789").contains(&SecretKind::KnownToken)
    );
    assert!(kinds("square sq0atp-abcdefghijklmnop1234").contains(&SecretKind::KnownToken));
}

#[test]
fn aws_access_key_ids_are_detected_but_iam_identifiers_are_not() {
    assert_eq!(kinds("AKIA7XK9Q2M4Z8P1V3N5"), vec![SecretKind::KnownToken]);
    assert_eq!(kinds("ASIA7XK9Q2M4Z8P1V3N5"), vec![SecretKind::KnownToken]);
    for prefix in ["AIDA", "AROA", "AIPA", "ANPA", "ANVA", "APKA", "AGPA"] {
        let identifier = format!("{prefix}1234567890ABCDEF");
        assert!(
            kinds(&identifier).is_empty(),
            "AWS IAM identifier {prefix} must not be treated as a credential"
        );
    }
}

#[test]
fn detects_private_key_blocks_and_ignores_public_certificates() {
    let findings = scan_text(Some("keys/id_rsa"), RSA_BLOCK).expect("scan");
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].kind, SecretKind::PrivateKey);
    assert_eq!(findings[0].byte_start, 0);
    assert_eq!(findings[0].byte_end, RSA_BLOCK.len());

    let openssh = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW\n-----END OPENSSH PRIVATE KEY-----";
    assert_eq!(kinds(openssh), vec![SecretKind::PrivateKey]);

    let certificate = "-----BEGIN CERTIFICATE-----\nMIIBfake\n-----END CERTIFICATE-----";
    assert!(kinds(certificate).is_empty());

    let placeholder = "-----BEGIN PRIVATE KEY-----\nexample\n-----END PRIVATE KEY-----";
    assert!(kinds(placeholder).is_empty());
}

#[test]
fn detects_url_credentials_without_matching_plain_urls_or_placeholders() {
    assert_eq!(
        kinds("postgres://alice:hunter2@db.internal/app"),
        vec![SecretKind::UrlCredential]
    );
    assert_eq!(
        kinds("redis://:hunter2@cache:6379/0"),
        vec![SecretKind::UrlCredential]
    );
    assert_eq!(
        kinds("jdbc:postgres://alice:hunter2@db.internal/app"),
        vec![SecretKind::UrlCredential]
    );
    assert!(kinds("https://user@github.com/repo").is_empty());
    assert!(kinds("postgres://user:password@db.internal/app").is_empty());
    assert!(kinds("postgres://user:example-password@db.internal/app").is_empty());
}

#[test]
fn detects_labelled_secret_assignments_and_their_variants() {
    assert_eq!(
        kinds("password = \"hunter2\""),
        vec![SecretKind::LabelledSecret]
    );
    assert_eq!(
        kinds("API_KEY=abc123def456"),
        vec![SecretKind::LabelledSecret]
    );
    assert_eq!(
        kinds("client_secret: s3cr3tvalue"),
        vec![SecretKind::LabelledSecret]
    );
    assert_eq!(
        kinds("dbPassword = \"hunter2\""),
        vec![SecretKind::LabelledSecret]
    );
    assert_eq!(
        kinds("aws_secret_access_key = \"abc123def456ghi\""),
        vec![SecretKind::LabelledSecret]
    );
    assert_eq!(
        kinds("\"password\": \"hunter2\""),
        vec![SecretKind::LabelledSecret]
    );
    assert_eq!(
        kinds("password = 'hunter2'"),
        vec![SecretKind::LabelledSecret]
    );
}

#[test]
fn detects_plural_and_abbreviated_sensitive_names() {
    for text in [
        "tokens = \"abc123def456\"",
        "apiKeys = \"abc123def456\"",
        "accessTokens: \"abc123def456\"",
        "pass = \"hunter2\"",
        "PASS = \"hunter2\"",
        "user_pass = \"hunter2\"",
        "DB_PASS = \"hunter2\"",
        "dbPass = \"hunter2\"",
        "api_keys = \"abc123def456\"",
        "access_tokens = \"abc123def456\"",
        "\"tokens\": \"abc123def456\"",
        "\"apiKeys\": \"abc123def456\"",
        "\"pass\": \"hunter2\"",
        "passwords = \"hunter2\"",
        "secrets = \"hunter2\"",
    ] {
        assert_eq!(
            kinds(text),
            vec![SecretKind::LabelledSecret],
            "expected plural/abbrev finding: {text}"
        );
    }
}

#[test]
fn plural_quantity_and_unrelated_pass_words_are_not_sensitive() {
    for text in [
        "max_tokens = 4096",
        "num_tokens = 4096",
        "token_count = 4096",
        "max_api_keys = 1000",
        "max_passwords = 4096",
        "max_pass = 4096",
        "max_secrets = 4096",
        "max_credentials = 4096",
        "max_cookies = 4096",
        "bypass = \"abc123def456\"",
        "compass = \"abc123def456\"",
        "passport = \"abc123def456\"",
    ] {
        assert!(
            kinds(text).is_empty(),
            "unexpected plural/abbrev finding: {text}"
        );
    }
}

#[test]
fn ordinary_code_and_configuration_are_not_secret_assignments() {
    for text in [
        "PWD=/home/elam",
        "PWD=\"/home/elam\"",
        "password = None",
        "password = \"${DB_PASSWORD}\"",
        "password = \"process.env.PASSWORD\"",
        "password = \"your-password\"",
        "password = \"example123\"",
        "password = \"test123\"",
        "password = \"test_password\"",
        "password = \"test_password123\"",
        "token = \"sample-token\"",
        "token = \"test/password\"",
        "secret = \"dummy_value\"",
        "password = \"password\"",
        "tokenizer = \"abc123def456\"",
        "token_count = 5",
        "max_tokens = 4096",
        "password_hash = \"abcdef0123456789\"",
        "public_key = \"ssh-rsa AAAA\"",
        "client_id = \"abc123def456\"",
        "auth_type = \"oauth\"",
        "key = \"abc123def456\"",
    ] {
        assert!(
            kinds(text).is_empty(),
            "unexpected finding for ordinary text"
        );
    }
}

#[test]
fn detects_jwt_like_values() {
    assert_eq!(kinds(JWT), vec![SecretKind::Jwt]);
    let unsigned = "eyJhbGciOiJub25lIn0.eyJzdWIiOiIxMjM0NTY3ODkwIn0.";
    assert_eq!(kinds(unsigned), vec![SecretKind::Jwt]);
    let jwe_direct = "eyJhbGciOiJkaXIiLCJlbmMiOiJBMjU2R0NNIn0..R4p6nL2c8Q1sV9xY.z3qW8bK2mV7nP0sT1uX4yA.A1b2C3d4E5f6G7h8I9j0KQ";
    assert_eq!(kinds(jwe_direct), vec![SecretKind::Jwt]);
    assert_eq!(redact_text(jwe_direct).expect("redact").text, "[redacted]");
    let not_jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0";
    assert!(kinds(not_jwt).is_empty());
}

#[test]
fn detects_authorization_and_cookie_header_values() {
    assert_eq!(
        kinds("Authorization: Bearer abcdefgh12345678"),
        vec![SecretKind::AuthorizationHeader]
    );
    assert_eq!(
        kinds("Authorization: Basic dXNlcjpwYXNz"),
        vec![SecretKind::AuthorizationHeader]
    );
    assert_eq!(
        kinds("Authorization: Digest username=\"alice\", response=\"deadbeef\""),
        vec![SecretKind::AuthorizationHeader]
    );
    assert_eq!(
        kinds("proxy-authorization: Bearer abcdefgh12345678"),
        vec![SecretKind::AuthorizationHeader]
    );
    assert_eq!(
        kinds("Bearer abcdefgh12345678"),
        vec![SecretKind::AuthorizationHeader]
    );
    assert_eq!(
        kinds("Authorization: CustomScheme abcdefgh12345678"),
        vec![SecretKind::AuthorizationHeader]
    );
    assert_eq!(
        kinds("\"Authorization\": abcdefgh12345678"),
        vec![SecretKind::AuthorizationHeader]
    );
    assert_eq!(
        kinds("\"Cookie\": sessionid=abc123"),
        vec![SecretKind::LabelledSecret]
    );
    assert_eq!(
        kinds("Cookie: sessionid=abc123; theme=dark"),
        vec![SecretKind::LabelledSecret]
    );
    assert_eq!(
        kinds("Set-Cookie: sessionid=abc123; Path=/; HttpOnly"),
        vec![SecretKind::LabelledSecret]
    );
    for text in [
        "Authorization: required",
        "Authorization: Bearer authentication",
        "Authorization: Bearer Digest",
        "Authorization: CustomScheme",
        "Authorization: Digest",
        "\"Authorization\": required",
        "Basic authentication",
        "Cookie: no",
        "Authorization: Bearer [redacted]",
        "Authorization: Bearer example",
    ] {
        assert!(
            kinds(text).is_empty(),
            "unexpected finding for header text: {text}"
        );
    }
}

#[test]
fn auth_scheme_and_mode_words_are_not_secret_assignments() {
    for text in [
        "auth = \"oauth\"",
        "auth = \"jwt\"",
        "auth = jwt",
        "auth = \"oauth2\"",
        "auth = \"CustomScheme\"",
        "credentials: \"include\"",
        "credentials: include",
        "credentials: \"same-origin\"",
        "credentials: \"omit\"",
        "\"Authorization\": \"Digest\"",
        "\"Authorization\": \"JWT\"",
        "\"Authorization\": \"OAuth\"",
        "\"Authorization\": \"CustomScheme\"",
        "Authorization: Digest",
    ] {
        assert!(
            kinds(text).is_empty(),
            "unexpected auth-mode finding: {text}"
        );
    }
    assert_eq!(
        kinds("auth = \"hunter2\""),
        vec![SecretKind::LabelledSecret]
    );
    assert_eq!(
        kinds("credentials: \"b3tter\""),
        vec![SecretKind::LabelledSecret]
    );
    assert_eq!(
        kinds("auth = \"abcdefgh12345678\""),
        vec![SecretKind::LabelledSecret]
    );
    assert_eq!(
        kinds("token = \"abcdefgh\""),
        vec![SecretKind::LabelledSecret]
    );
}

#[test]
fn high_entropy_tokens_require_sensitive_context_and_filters() {
    let with_context = format!("the token is supplied by the environment\n{HIGH_ENTROPY}\n");
    assert_eq!(kinds(&with_context), vec![SecretKind::HighEntropyToken]);

    let compound_context = format!("the dbPassword is supplied\n{HIGH_ENTROPY}\n");
    assert_eq!(kinds(&compound_context), vec![SecretKind::HighEntropyToken]);

    let without_context = format!("the value is supplied by the environment\n{HIGH_ENTROPY}\n");
    assert!(kinds(&without_context).is_empty());

    let self_context = format!("token{HIGH_ENTROPY}");
    assert!(kinds(&self_context).is_empty());

    let uuid = "550e8400-e29b-41d4-a716-446655440000";
    assert!(kinds(&format!("the token is\n{uuid}\n")).is_empty());

    let hash = "0123456789abcdef0123456789abcdef";
    assert!(kinds(&format!("the token is\n{hash}\n")).is_empty());

    let long_low_entropy = "a1".repeat(24);
    assert!(kinds(&format!("the token is\n{long_low_entropy}\n")).is_empty());

    let same_line_before = format!("token {HIGH_ENTROPY}\n");
    assert_eq!(kinds(&same_line_before), vec![SecretKind::HighEntropyToken]);

    let same_line_after = format!("{HIGH_ENTROPY} token\n");
    assert_eq!(kinds(&same_line_after), vec![SecretKind::HighEntropyToken]);

    let two_lines_before = format!("token\nfiller\n{HIGH_ENTROPY}\n");
    assert_eq!(kinds(&two_lines_before), vec![SecretKind::HighEntropyToken]);

    let three_lines_before = format!("token\nfiller\nfiller\n{HIGH_ENTROPY}\n");
    assert!(kinds(&three_lines_before).is_empty());

    let plural_context = format!("tokens are supplied\n{HIGH_ENTROPY}\n");
    assert_eq!(kinds(&plural_context), vec![SecretKind::HighEntropyToken]);

    let pass_context = format!("pass is supplied\n{HIGH_ENTROPY}\n");
    assert_eq!(kinds(&pass_context), vec![SecretKind::HighEntropyToken]);

    let db_pass_context = format!("dbPass is supplied\n{HIGH_ENTROPY}\n");
    assert_eq!(kinds(&db_pass_context), vec![SecretKind::HighEntropyToken]);

    let bypass_context = format!("bypass is supplied\n{HIGH_ENTROPY}\n");
    assert!(kinds(&bypass_context).is_empty());

    let max_tokens_context = format!("max_tokens: 4096\n{HIGH_ENTROPY}\n");
    assert!(kinds(&max_tokens_context).is_empty());

    let near_window = format!("token {} {}", " ".repeat(8 * 1024 - 16), HIGH_ENTROPY);
    assert_eq!(kinds(&near_window), vec![SecretKind::HighEntropyToken]);

    let beyond_window = format!("token {} {}", " ".repeat(8 * 1024 + 16), HIGH_ENTROPY);
    assert!(kinds(&beyond_window).is_empty());

    let beyond_after_window = format!("{HIGH_ENTROPY} {} token\n", " ".repeat(8 * 1024 + 16));
    assert!(kinds(&beyond_after_window).is_empty());
}

// Per-token 8 KiB context rescans would make this input scale as
// token_count x window. The indexed path performs one context pass plus
// amortized line bookkeeping.
#[test]
fn high_entropy_context_lookup_scales_without_rescanning_fixed_windows() {
    const TOKENS: usize = 10_000;
    let mut text = String::with_capacity(TOKENS * (HIGH_ENTROPY.len() + 1) + 64);
    for index in 0..TOKENS {
        if index > 0 {
            text.push(' ');
        }
        text.push_str(HIGH_ENTROPY);
    }
    text.push_str("\ntoken\n");
    text.push_str(HIGH_ENTROPY);
    text.push('\n');

    let findings = scan_text(None, &text).expect("scan");
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].kind, SecretKind::HighEntropyToken);
    assert_eq!(findings[0].line, 3);
}

#[test]
fn placeholder_and_example_values_are_filtered() {
    for text in [
        "AKIAIOSFODNN7EXAMPLE",
        "password = \"changeme\"",
        "password = \"change me\"",
        "password = \"your_token_here\"",
        "password = placeholder",
        "password = \"<redacted>\"",
        "password = secret",
        "password = None",
        "password = std::env::var(\"PASSWORD\")",
        "token = \"example\"",
        "token = \"test123\"",
        "Authorization: required",
        "Cookie: no",
    ] {
        assert!(kinds(text).is_empty(), "unexpected finding for placeholder");
    }

    let too_many_x = format!("AIza{}", "X".repeat(35));
    assert!(kinds(&too_many_x).is_empty());
    let repeated = format!("ghp_{}", "x".repeat(36));
    assert!(kinds(&repeated).is_empty());
    let aws_placeholder = format!("AKIA{}", "A".repeat(16));
    assert!(kinds(&aws_placeholder).is_empty());

    assert_eq!(
        kinds("password = \"hunter2\""),
        vec![SecretKind::LabelledSecret]
    );
    assert_eq!(
        kinds("password = \"correct horse battery staple\""),
        vec![SecretKind::LabelledSecret]
    );
}

#[test]
fn findings_report_locations_and_never_values() {
    let text = "line one\nAPI_KEY=abc123def456\n";
    let findings = scan_text(Some("src/config.env"), text).expect("scan");
    assert_eq!(findings.len(), 1);
    let finding = &findings[0];
    assert_eq!(finding.kind, SecretKind::LabelledSecret);
    assert_eq!(finding.path.as_deref(), Some("src/config.env"));
    assert_eq!(finding.line, 2);
    assert_eq!(finding.column, 9);
    assert_eq!(finding.byte_start, 17);
    assert_eq!(finding.byte_end, 17 + "abc123def456".len());
    assert_eq!(&text[finding.byte_start..finding.byte_end], "abc123def456");

    let serialized = serde_json::to_string(&findings).expect("serialize");
    assert!(!serialized.contains("abc123def456"));
    assert!(serialized.contains("\"kind\":\"labelled_secret\""));
    assert!(serialized.contains("\"byteStart\":17"));

    let debug = format!("{findings:?}");
    assert!(!debug.contains("abc123def456"));
    let displayed = finding.to_string();
    assert!(!displayed.contains("abc123def456"));
    assert!(displayed.contains("src/config.env"));
}

#[test]
fn columns_count_unicode_scalars_and_path_is_optional() {
    let text = "é token = \"hunter2\"";
    let findings = scan_text(None, text).expect("scan");
    assert_eq!(findings.len(), 1);
    let start = text.find("hunter2").expect("value offset");
    assert_eq!(findings[0].byte_start, start);
    assert_eq!(
        findings[0].column as usize,
        text[..start].chars().count() + 1
    );
    assert_eq!(findings[0].line, 1);
    assert!(findings[0].path.is_none());

    let serialized = serde_json::to_value(&findings[0]).expect("serialize");
    assert!(serialized["path"].is_null());
    assert!(!format!("{:?}", findings[0]).contains("hunter2"));
}

#[test]
fn redaction_preserves_surroundings_and_reports_methods() {
    let text =
        "connect with postgres://alice:hunter2@db.internal/app and password = \"s3cr3tvalue\"";
    let redacted = redact_text(text).expect("redact");
    assert_eq!(
        redacted.text,
        "connect with postgres://[redacted]@db.internal/app and password = \"[redacted]\""
    );
    assert_eq!(redacted.count, 2);
    assert_eq!(
        redacted.methods,
        vec![SecretKind::UrlCredential, SecretKind::LabelledSecret]
    );
    let debug = format!("{redacted:?}");
    assert!(!debug.contains("hunter2"));
    assert!(!debug.contains("s3cr3tvalue"));
    assert!(!redacted.text.contains("hunter2"));
    assert!(!redacted.text.contains("s3cr3tvalue"));
}

#[test]
fn private_key_redaction_replaces_the_whole_block() {
    let text = format!("before\n{RSA_BLOCK}\nafter");
    let redacted = redact_text(&text).expect("redact");
    assert_eq!(redacted.text, "before\n[redacted]\nafter");
    assert_eq!(redacted.count, 1);
    assert_eq!(redacted.methods, vec![SecretKind::PrivateKey]);
}

#[test]
fn overlapping_rule_matches_are_merged_into_one_safe_redaction() {
    let text = "password = \"postgres://alice:hunter2@db.internal/app\"";
    let findings = scan_text(None, text).expect("scan");
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].kind, SecretKind::LabelledSecret);
    let redacted = redact_text(text).expect("redact");
    assert_eq!(redacted.text, "password = \"[redacted]\"");
    assert_eq!(redacted.count, 1);
    assert_eq!(redacted.methods, vec![SecretKind::LabelledSecret]);
    assert!(!redacted.text.contains("hunter2"));
}

#[test]
fn header_redaction_preserves_labels_and_schemes() {
    let redacted = redact_text("Authorization: Bearer abcdefgh12345678").expect("redact");
    assert_eq!(redacted.text, "Authorization: Bearer [redacted]");
    assert_eq!(redacted.methods, vec![SecretKind::AuthorizationHeader]);

    let redacted_cookie = redact_text("Cookie: sessionid=abc123; theme=dark").expect("redact");
    assert_eq!(redacted_cookie.text, "Cookie: [redacted]");
    assert_eq!(redacted_cookie.methods, vec![SecretKind::LabelledSecret]);
}

#[test]
fn redaction_is_idempotent() {
    let text = "Authorization: Bearer abcdefgh12345678\nCookie: sessionid=abc123\npassword = \"hunter2\"\npostgres://alice:hunter2@db.internal/app\n";
    let once = redact_text(text).expect("redact");
    let twice = redact_text(&once.text).expect("redact");
    assert_eq!(once.text, twice.text);
    assert_eq!(twice.count, 0);
    assert!(twice.methods.is_empty());
    assert!(scan_text(None, &once.text).expect("scan").is_empty());
}

#[test]
fn json_redaction_handles_nested_values_and_sensitive_keys() {
    let value = json!({
        "password": "hunter2",
        "accessToken": "abc123def456",
        "nested": {
            "client_secret": "s3cr3tvalue",
            "note": "Authorization: Bearer abcdefgh12345678",
            "tokenizer": "keep",
            "max_tokens": 512,
            "token_count": 7,
            "safe": "hello",
            "certificate": "-----BEGIN CERTIFICATE-----\nMIIBfake\n-----END CERTIFICATE-----"
        },
        "items": [
            "API_KEY=abc123def456",
            {"apiKey": "zzzzzzzzzzzz"},
            7,
            null
        ],
        "publicKey": "SSH-PUBLIC-KEY-DATA"
    });
    let redacted = redact_json_value(&value).expect("redact");
    assert_eq!(redacted["password"], json!("[redacted]"));
    assert_eq!(redacted["accessToken"], json!("[redacted]"));
    assert_eq!(redacted["nested"]["client_secret"], json!("[redacted]"));
    assert_eq!(
        redacted["nested"]["note"],
        json!("Authorization: Bearer [redacted]")
    );
    assert_eq!(redacted["nested"]["tokenizer"], json!("keep"));
    assert_eq!(redacted["nested"]["max_tokens"], json!(512));
    assert_eq!(redacted["nested"]["token_count"], json!(7));
    assert_eq!(redacted["nested"]["safe"], json!("hello"));
    assert_eq!(
        redacted["nested"]["certificate"],
        value["nested"]["certificate"]
    );
    assert_eq!(redacted["items"][0], json!("API_KEY=[redacted]"));
    assert_eq!(redacted["items"][1]["apiKey"], json!("[redacted]"));
    assert_eq!(redacted["items"][2], json!(7));
    assert!(redacted["items"][3].is_null());
    assert_eq!(redacted["publicKey"], json!("SSH-PUBLIC-KEY-DATA"));

    let text = serde_json::to_string(&redacted).expect("serialize");
    for secret in [
        "hunter2",
        "abc123def456",
        "s3cr3tvalue",
        "abcdefgh12345678",
        "zzzzzzzzzzzz",
    ] {
        assert!(!text.contains(secret));
    }
    assert!(text.contains("tokenizer"));
    assert!(text.contains("max_tokens"));
    assert_eq!(redact_json_value(&redacted).expect("redact"), redacted);
}

#[test]
fn json_redaction_leaves_empty_sensitive_values_alone() {
    let value = json!({"password": null, "token": "", "secret": []});
    assert_eq!(redact_json_value(&value).expect("redact"), value);
}

#[test]
fn json_redaction_scans_secret_like_keys() {
    let mut object = serde_json::Map::new();
    object.insert(GITHUB_TOKEN.to_owned(), json!("kept"));
    let value = Value::Object(object);
    let redacted = redact_json_value(&value).expect("redact");
    assert_eq!(redacted.get("[redacted]"), Some(&json!("kept")));
    let text = serde_json::to_string(&redacted).expect("serialize");
    assert!(!text.contains(GITHUB_TOKEN));
}

#[test]
fn json_redaction_handles_plural_and_quantity_names() {
    let value = json!({
        "tokens": "abc123def456",
        "apiKeys": "abc123def456",
        "accessTokens": "abc123def456",
        "pass": "hunter2",
        "pass_value": "hunter2",
        "user_pass": "hunter2",
        "max_tokens": 4096,
        "num_tokens": 4096,
        "max_api_keys": 10,
        "max_passwords": 4096,
        "max_pass": 3,
        "token_count": 7,
        "bypass": "hunter2",
        "compass": "abc123def456",
        "passport": "abc123def456"
    });
    let redacted = redact_json_value(&value).expect("redact");
    for key in [
        "tokens",
        "apiKeys",
        "accessTokens",
        "pass",
        "pass_value",
        "user_pass",
    ] {
        assert_eq!(redacted[key], json!("[redacted]"), "key {key}");
    }
    for key in [
        "max_tokens",
        "num_tokens",
        "max_api_keys",
        "max_passwords",
        "max_pass",
        "token_count",
        "bypass",
        "compass",
        "passport",
    ] {
        assert_eq!(redacted[key], value[key], "key {key}");
    }
}

#[test]
fn json_redaction_keeps_colliding_redacted_keys() {
    let mut object = Map::new();
    object.insert(GITHUB_TOKEN.to_owned(), json!("first"));
    object.insert(OPENAI_KEY.to_owned(), json!("second"));
    let redacted = redact_json_value(&Value::Object(object)).expect("redact");
    assert_eq!(redacted.get("[redacted]"), Some(&json!("first")));
    assert_eq!(redacted.get("[redacted]#2"), Some(&json!("second")));
    let text = serde_json::to_string(&redacted).expect("serialize");
    assert!(!text.contains(GITHUB_TOKEN));
    assert!(!text.contains(OPENAI_KEY));
}

#[test]
fn json_redaction_replaces_non_string_and_large_sensitive_values() {
    let large = "x".repeat(1024 * 1024);
    let large_len = large.len();
    let value = json!({
        "password": ["a", "b"],
        "token": {"nested": "hunter2"},
        "secret": 1234,
        "apiKey": large
    });
    let redacted = redact_json_value(&value).expect("redact");
    assert_eq!(redacted["password"], json!("[redacted]"));
    assert_eq!(redacted["token"], json!("[redacted]"));
    assert_eq!(redacted["secret"], json!("[redacted]"));
    assert_eq!(redacted["apiKey"], json!("[redacted]"));
    let text = serde_json::to_string(&redacted).expect("serialize");
    assert!(!text.contains("hunter2"));
    assert!(text.len() < large_len);
}

#[test]
fn raw_candidate_budget_is_reported_separately() {
    const RAW_CANDIDATE_BUDGET: usize = MAX_FINDINGS * 16;
    let text = "password = \"hunter2\"\n".repeat(RAW_CANDIDATE_BUDGET + 1);
    let error = scan_text(None, &text).expect_err("raw candidate budget");
    assert!(matches!(
        &error,
        SecretError::TooManyFindings { limit } if *limit == RAW_CANDIDATE_BUDGET
    ));
    assert!(!error.to_string().contains("hunter2"));
    assert!(!format!("{error:?}").contains("hunter2"));
}

#[test]
fn locations_are_correct_after_multiline_matches() {
    let text = format!("prefix\n{RSA_BLOCK}\nAPI_KEY=abc123def456\n");
    let findings = scan_text(Some("config.env"), &text).expect("scan");
    assert_eq!(findings.len(), 2);
    assert_eq!(findings[0].kind, SecretKind::PrivateKey);
    assert_eq!((findings[0].line, findings[0].column), (2, 1));
    assert_eq!(findings[1].kind, SecretKind::LabelledSecret);
    assert_eq!((findings[1].line, findings[1].column), (5, 9));
    assert_eq!(
        &text[findings[1].byte_start..findings[1].byte_end],
        "abc123def456"
    );
}

#[test]
fn findings_are_sorted_and_non_overlapping() {
    let text =
        format!("{OPENAI_KEY}\n{RSA_BLOCK}\npassword = \"hunter2\"\ntokens = \"abc123def456\"\n");
    let findings = scan_text(None, &text).expect("scan");
    let kinds: Vec<SecretKind> = findings.iter().map(|finding| finding.kind).collect();
    assert_eq!(
        kinds,
        vec![
            SecretKind::KnownToken,
            SecretKind::PrivateKey,
            SecretKind::LabelledSecret,
            SecretKind::LabelledSecret,
        ]
    );
    assert!(
        findings
            .windows(2)
            .all(|pair| pair[0].byte_start < pair[1].byte_start
                && pair[0].byte_end <= pair[1].byte_start)
    );
}

#[test]
fn scanner_limits_fail_closed_without_echoing_values() {
    assert_eq!(MAX_SCAN_BYTES, 64 * 1024 * 1024);

    let huge = "a".repeat(MAX_SCAN_BYTES + 1);
    assert!(matches!(
        scan_text(None, &huge),
        Err(SecretError::TooLarge { .. })
    ));
    assert!(matches!(
        redact_text(&huge),
        Err(SecretError::TooLarge { .. })
    ));
    let huge_json = Value::String(huge);
    assert!(matches!(
        redact_json_value(&huge_json),
        Err(SecretError::TooLarge { .. })
    ));

    let many_secrets = "password = \"hunter2\"\n".repeat(MAX_FINDINGS + 1);
    let error = scan_text(None, &many_secrets).expect_err("scan must fail closed");
    assert!(matches!(
        &error,
        SecretError::TooManyFindings { limit } if *limit == MAX_FINDINGS
    ));
    let display = error.to_string();
    let debug = format!("{error:?}");
    assert!(!display.contains("hunter2"));
    assert!(!debug.contains("hunter2"));
    assert!(matches!(
        redact_text(&many_secrets),
        Err(SecretError::TooManyFindings { .. })
    ));

    let array = Value::Array(vec![
        Value::String("password = \"hunter2\"".to_owned());
        MAX_FINDINGS + 1
    ]);
    assert!(matches!(
        redact_json_value(&array),
        Err(SecretError::TooManyFindings { .. })
    ));
}

#[test]
fn finding_limit_is_exact() {
    let text = "password = \"hunter2\"\n".repeat(MAX_FINDINGS);
    let findings = scan_text(None, &text).expect("scan");
    assert_eq!(findings.len(), MAX_FINDINGS);

    let too_many = "password = \"hunter2\"\n".repeat(MAX_FINDINGS + 1);
    assert!(matches!(
        scan_text(None, &too_many),
        Err(SecretError::TooManyFindings { .. })
    ));
}

#[test]
fn detects_secrets_across_8kib_and_64kib_boundaries() {
    for offset in [8 * 1024, 64 * 1024] {
        let prefix_len = offset - 10;
        let mut text = "a".repeat(prefix_len);
        text.push(' ');
        let start = text.len();
        text.push_str(OPENAI_KEY);
        text.push(' ');
        text.push_str("tail");
        assert!(start < offset && start + OPENAI_KEY.len() > offset);

        let findings = scan_text(Some("boundary.txt"), &text).expect("scan");
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].kind, SecretKind::KnownToken);
        assert_eq!(findings[0].byte_start, start);
        assert_eq!(findings[0].byte_end, start + OPENAI_KEY.len());

        let redacted = redact_text(&text).expect("redact");
        assert_eq!(
            redacted.text,
            format!("{} [redacted] tail", "a".repeat(prefix_len))
        );
        assert_eq!(redacted.count, 1);
    }
}

#[test]
fn debug_and_display_never_echo_secret_values() {
    let text = "password = \"hunter2\"";
    let redacted = redact_text(text).expect("redact");
    for rendered in [format!("{redacted:?}"), format!("{redacted:#?}")] {
        assert!(!rendered.contains("hunter2"));
    }
    let findings = scan_text(Some("file"), text).expect("scan");
    assert!(!format!("{findings:?}").contains("hunter2"));
    assert!(!findings[0].to_string().contains("hunter2"));
}
