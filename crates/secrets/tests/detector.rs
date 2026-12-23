use engine_secrets::{
    MAX_FINDINGS, MAX_SCAN_BYTES, SecretError, SecretKind, redact_json_value, redact_text,
    scan_text,
};
use serde_json::{Value, json};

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
        "max_tokens = 512",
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
