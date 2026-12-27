use url::Url;

pub const MAX_EXTERNAL_LINK_BYTES: usize = 2048;

pub fn validate_external_link(raw: &str) -> Result<Url, String> {
    if raw.is_empty() || raw.len() > MAX_EXTERNAL_LINK_BYTES {
        return Err("external link is empty or too long".into());
    }
    if raw.chars().any(|character| character.is_control()) {
        return Err("external link contains control characters".into());
    }
    let url = Url::parse(raw).map_err(|error| format!("invalid external link: {error}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("only http and https external links are allowed".into());
    }
    if url.host_str().is_none() || url.host_str() == Some("") {
        return Err("external link has no host".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("external link credentials are not allowed".into());
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_http_and_rejects_unsafe_links() {
        assert!(validate_external_link("https://example.com/docs").is_ok());
        assert!(validate_external_link("http://127.0.0.1:3000/").is_ok());
        for invalid in [
            "javascript:alert(1)",
            "data:text/html,hello",
            "file:///etc/passwd",
            "https://user:pass@example.com/",
            "https://example.com/\nbad",
            "not a url",
        ] {
            assert!(validate_external_link(invalid).is_err(), "{invalid}");
        }
        assert!(validate_external_link(&"x".repeat(MAX_EXTERNAL_LINK_BYTES + 1)).is_err());
    }
}
