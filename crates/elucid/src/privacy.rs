use serde_json::Value;

pub struct ElucidPrivacyRedactor;

impl ElucidPrivacyRedactor {
    pub fn redact_text(input: &str) -> String {
        let mut text = input.to_owned();
        text = redact_pem(&text);
        text = redact_token(&text, "sk-", 16);
        text = redact_token(&text, "ghp_", 20);
        text = redact_token(&text, "github_pat_", 22);
        text = redact_token(&text, "hf_", 20);
        text = redact_token(&text, "Bearer ", 16);
        text = redact_token(&text, "Basic ", 16);
        text = redact_credentialed_urls(&text);
        text = redact_ssn(&text);
        text
    }

    pub fn redact_value(value: Value) -> Value {
        match value {
            Value::String(text) => Value::String(Self::redact_text(&text)),
            Value::Array(values) => {
                Value::Array(values.into_iter().map(Self::redact_value).collect())
            }
            Value::Object(values) => Value::Object(
                values
                    .into_iter()
                    .map(|(key, value)| (key, Self::redact_value(value)))
                    .collect(),
            ),
            other => other,
        }
    }
}

fn redact_pem(input: &str) -> String {
    let Some(start) = input.find("-----BEGIN ") else {
        return input.to_owned();
    };
    let Some(end) = input[start..].find("-----END ") else {
        return input.to_owned();
    };
    let end = start + end;
    let after = input[end..]
        .find('\n')
        .map(|offset| end + offset + 1)
        .unwrap_or(input.len());
    format!(
        "{}[redacted private key]{}",
        &input[..start],
        &input[after..]
    )
}

fn redact_token(input: &str, prefix: &str, minimum: usize) -> String {
    let mut output = String::new();
    let mut rest = input;
    while let Some(index) = rest.find(prefix) {
        output.push_str(&rest[..index]);
        let token = &rest[index..];
        let end = token
            .char_indices()
            .find(|(_, character)| {
                character.is_whitespace() || matches!(character, ',' | ';' | '"' | '\'')
            })
            .map(|(index, _)| index)
            .unwrap_or(token.len());
        if end >= prefix.len() + minimum {
            output.push_str("[redacted]");
        } else {
            output.push_str(&token[..end]);
        }
        rest = &token[end..];
    }
    output.push_str(rest);
    output
}

fn redact_credentialed_urls(input: &str) -> String {
    let mut output = String::new();
    let mut rest = input;
    while let Some(scheme) = rest.find("://") {
        output.push_str(&rest[..scheme + 3]);
        let after_scheme = &rest[scheme + 3..];
        let Some(at) = after_scheme.find('@') else {
            output.push_str(after_scheme);
            return output;
        };
        output.push_str("[redacted]@");
        rest = &after_scheme[at + 1..];
    }
    output.push_str(rest);
    output
}

fn redact_ssn(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = String::new();
    let mut index = 0;
    while index < bytes.len() {
        if index + 10 < bytes.len()
            && bytes[index + 3] == b'-'
            && bytes[index + 6] == b'-'
            && (0..11).all(|offset| {
                if offset == 3 || offset == 6 {
                    true
                } else {
                    bytes[index + offset].is_ascii_digit()
                }
            })
        {
            output.push_str("[redacted]");
            index += 11;
        } else {
            output.push(bytes[index] as char);
            index += 1;
        }
    }
    output
}
