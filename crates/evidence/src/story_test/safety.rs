use crate::redact::{REDACTED, is_sensitive_key, redact_text};
use engine_domain::RedactionState;
use regex::Regex;
use std::sync::OnceLock;

pub fn contains_redacted(text: &str) -> bool {
    text.contains(REDACTED)
}

pub fn looks_sensitive_text(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    if contains_redacted(text) {
        return true;
    }
    if redact_text(text).1 != RedactionState::Clean {
        return true;
    }
    email_regex().is_match(text)
        || long_digits_regex().is_match(text)
        || opaque_token_regex().is_match(text)
}

pub fn field_is_sensitive(name: &str) -> bool {
    is_sensitive_key(name) || looks_sensitive_text(name)
}

pub fn safe_to_write(text: &str) -> bool {
    !looks_sensitive_text(text)
}

pub fn env_var_for(label: &str) -> String {
    let mut name = String::from("STORY_TEST_");
    for character in label.chars() {
        if character.is_ascii_alphanumeric() {
            name.push(character.to_ascii_uppercase());
        } else if !name.ends_with('_') {
            name.push('_');
        }
    }
    let trimmed = name.trim_end_matches('_');
    if trimmed == "STORY_TEST" {
        "STORY_TEST_VALUE".to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub fn placeholder_id(label: &str, index: usize) -> String {
    let mut id = String::new();
    for character in label.chars() {
        if character.is_ascii_alphanumeric() {
            id.push(character.to_ascii_lowercase());
        } else if !id.ends_with('-') {
            id.push('-');
        }
    }
    let id = id.trim_matches('-');
    if id.is_empty() {
        format!("value-{index}")
    } else {
        format!("{id}-{index}")
    }
}

fn email_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"(?i)\b[A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,}\b").expect("email")
    })
}

fn long_digits_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| Regex::new(r"\b\d{8,}\b").expect("digits"))
}

fn opaque_token_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| Regex::new(r"\b[A-Za-z0-9_-]{24,}\b").expect("token"))
}
