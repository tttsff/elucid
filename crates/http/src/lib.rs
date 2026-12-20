//! Native HTTP execution for the Engine API workspace.
//!
//! This crate owns network policy, DNS resolution/classification, redirect and
//! proxy handling, header/body limits and cancellation-free one-shot execution.
//! It does not read files, keys or UI state. The Engine resolves secrets before
//! calling it and records redacted history after it returns.

use base64::Engine as _;
use futures_util::StreamExt;
use http::header::{HeaderName, HeaderValue};
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::{Duration, Instant};
use url::{Host, Url};

pub const MAX_REQUEST_BODY_BYTES: usize = 1024 * 1024;
pub const MAX_RESPONSE_BODY_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_URL_BYTES: usize = 8 * 1024;
pub const MAX_HEADERS: usize = 100;
pub const MAX_HEADER_NAME_BYTES: usize = 128;
pub const MAX_HEADER_VALUE_BYTES: usize = 8 * 1024;
pub const MAX_DNS_ADDRESSES: usize = 64;
pub const DEFAULT_TIMEOUT_MS: u64 = 60_000;
pub const MAX_TIMEOUT_MS: u64 = 300_000;
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

const FORBIDDEN_HEADERS: &[&str] = &[
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "upgrade",
    "proxy-connection",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "keep-alive",
];

const ALLOWED_METHODS: &[&str] = &["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiHttpHeader {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiHttpRequest {
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: Vec<ApiHttpHeader>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

impl ApiHttpRequest {
    pub fn timeout(&self) -> Duration {
        let milliseconds = self
            .timeout_ms
            .unwrap_or(DEFAULT_TIMEOUT_MS)
            .clamp(1_000, MAX_TIMEOUT_MS);
        Duration::from_millis(milliseconds)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AddressClass {
    Public,
    Private,
    Loopback,
    Shared,
}

impl AddressClass {
    pub fn label(self) -> &'static str {
        match self {
            Self::Public => "public internet",
            Self::Private => "private network",
            Self::Loopback => "loopback",
            Self::Shared => "shared address space",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiHttpResponse {
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<ApiHttpHeader>,
    pub body_text: Option<String>,
    pub body_base64: Option<String>,
    pub body_bytes: usize,
    pub duration_ms: u64,
    pub final_url: String,
}

#[derive(Debug, Clone)]
pub struct ResolvedTarget {
    pub origin: String,
    pub host: String,
    pub port: u16,
    pub addresses: Vec<SocketAddr>,
    pub classes: BTreeSet<AddressClass>,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum HttpError {
    #[error("invalid URL: {0}")]
    InvalidUrl(String),
    #[error("only http and https URLs are supported")]
    UnsupportedScheme,
    #[error("URLs containing credentials are not supported; use a secret variable instead")]
    CredentialsInUrl,
    #[error("the URL is too long")]
    UrlTooLong,
    #[error("the URL has a fragment; remove it before sending")]
    FragmentNotAllowed,
    #[error("unsupported HTTP method: {0}")]
    UnsupportedMethod(String),
    #[error("invalid header: {0}")]
    InvalidHeader(String),
    #[error("header is managed by the transport and cannot be set: {0}")]
    ForbiddenHeader(String),
    #[error("the request body is too large")]
    RequestBodyTooLarge,
    #[error("the request contains too many headers")]
    TooManyHeaders,
    #[error("DNS resolution failed: {0}")]
    Dns(String),
    #[error("the host did not resolve to an address")]
    NoAddresses,
    #[error("the host resolved to too many addresses")]
    TooManyAddresses,
    #[error("the destination address is blocked: {0}")]
    BlockedAddress(String),
    #[error("destination approval is required for this origin")]
    ApprovalRequired,
    #[error("the destination changed since it was prepared; review and approve it again")]
    DestinationChanged,
    #[error("the request timed out")]
    Timeout,
    #[error("the HTTP request failed: {0}")]
    Request(String),
    #[error("the response body is too large")]
    ResponseTooLarge,
    #[error("the response body could not be read: {0}")]
    Response(String),
}

impl HttpError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidUrl(_) => "invalid_url",
            Self::UnsupportedScheme => "unsupported_scheme",
            Self::CredentialsInUrl => "credentials_in_url",
            Self::UrlTooLong => "url_too_long",
            Self::FragmentNotAllowed => "fragment_not_allowed",
            Self::UnsupportedMethod(_) => "unsupported_method",
            Self::InvalidHeader(_) => "invalid_header",
            Self::ForbiddenHeader(_) => "forbidden_header",
            Self::RequestBodyTooLarge => "request_body_too_large",
            Self::TooManyHeaders => "too_many_headers",
            Self::Dns(_) | Self::NoAddresses | Self::TooManyAddresses => "dns",
            Self::BlockedAddress(_) => "blocked_address",
            Self::ApprovalRequired => "approval_required",
            Self::DestinationChanged => "destination_changed",
            Self::Timeout => "timeout",
            Self::Request(_) => "request_failed",
            Self::ResponseTooLarge => "response_too_large",
            Self::Response(_) => "response_failed",
        }
    }
}

#[derive(Debug, Clone)]
struct ValidatedRequest {
    method: reqwest::Method,
    url: Url,
    headers: Vec<(HeaderName, HeaderValue)>,
    body: Vec<u8>,
    timeout: Duration,
}

/// Validate one header the same way the runner will, including transport-managed
/// headers. The API workspace uses this before saving requests.
pub fn validate_header(name: &str, value: &str) -> Result<(), HttpError> {
    if name.len() > MAX_HEADER_NAME_BYTES || value.len() > MAX_HEADER_VALUE_BYTES {
        return Err(HttpError::InvalidHeader(name.to_owned()));
    }
    let name = HeaderName::from_bytes(name.trim().as_bytes())
        .map_err(|_| HttpError::InvalidHeader(name.to_owned()))?;
    if FORBIDDEN_HEADERS.contains(&name.as_str()) {
        return Err(HttpError::ForbiddenHeader(name.to_string()));
    }
    HeaderValue::from_str(value).map_err(|_| HttpError::InvalidHeader(name.to_string()))?;
    Ok(())
}

pub fn validate_request(request: &ApiHttpRequest) -> Result<Url, HttpError> {
    let validated = validate(request)?;
    Ok(validated.url)
}

fn validate(request: &ApiHttpRequest) -> Result<ValidatedRequest, HttpError> {
    if request.url.len() > MAX_URL_BYTES {
        return Err(HttpError::UrlTooLong);
    }
    let url =
        Url::parse(request.url.trim()).map_err(|error| HttpError::InvalidUrl(error.to_string()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(HttpError::UnsupportedScheme);
    }
    if url.host().is_none() {
        return Err(HttpError::InvalidUrl("missing host".to_owned()));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(HttpError::CredentialsInUrl);
    }
    if url.fragment().is_some() {
        return Err(HttpError::FragmentNotAllowed);
    }
    let method = reqwest::Method::from_bytes(request.method.trim().to_ascii_uppercase().as_bytes())
        .map_err(|_| HttpError::UnsupportedMethod(request.method.clone()))?;
    if !ALLOWED_METHODS.contains(&method.as_str()) {
        return Err(HttpError::UnsupportedMethod(request.method.clone()));
    }
    if request.headers.len() > MAX_HEADERS {
        return Err(HttpError::TooManyHeaders);
    }
    let mut headers = Vec::with_capacity(request.headers.len());
    for header in &request.headers {
        validate_header(&header.name, &header.value)?;
        let name = HeaderName::from_bytes(header.name.trim().as_bytes())
            .map_err(|_| HttpError::InvalidHeader(header.name.clone()))?;
        let value = HeaderValue::from_str(&header.value)
            .map_err(|_| HttpError::InvalidHeader(header.name.clone()))?;
        headers.push((name, value));
    }
    let body = request
        .body
        .as_deref()
        .unwrap_or_default()
        .as_bytes()
        .to_vec();
    if body.len() > MAX_REQUEST_BODY_BYTES {
        return Err(HttpError::RequestBodyTooLarge);
    }
    let timeout = request.timeout();
    if timeout > Duration::from_millis(MAX_TIMEOUT_MS) {
        return Err(HttpError::Timeout);
    }
    Ok(ValidatedRequest {
        method,
        url,
        headers,
        body,
        timeout,
    })
}

/// Validate the request URL, resolve its host and classify every returned IP.
pub async fn resolve_request(request: &ApiHttpRequest) -> Result<ResolvedTarget, HttpError> {
    let validated = validate(request)?;
    resolve_url(&validated.url).await
}

async fn resolve_url(url: &Url) -> Result<ResolvedTarget, HttpError> {
    let host = url
        .host_str()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| HttpError::InvalidUrl("missing host".to_owned()))?;
    let port = url
        .port_or_known_default()
        .ok_or(HttpError::UnsupportedScheme)?;
    let mut addresses: Vec<SocketAddr> = match url.host() {
        Some(Host::Ipv4(address)) => vec![SocketAddr::from((address, port))],
        Some(Host::Ipv6(address)) => vec![SocketAddr::from((address, port))],
        Some(Host::Domain(_)) => tokio::net::lookup_host((host, port))
            .await
            .map_err(|error| HttpError::Dns(error.to_string()))?
            .collect(),
        None => return Err(HttpError::InvalidUrl("missing host".to_owned())),
    };
    if addresses.is_empty() {
        return Err(HttpError::NoAddresses);
    }
    if addresses.len() > MAX_DNS_ADDRESSES {
        return Err(HttpError::TooManyAddresses);
    }
    addresses.sort_unstable();
    addresses.dedup();
    let mut classes = BTreeSet::new();
    for address in &addresses {
        classes.insert(classify_address(address.ip())?);
    }
    let origin = url.origin().ascii_serialization();
    Ok(ResolvedTarget {
        origin,
        host: host.to_owned(),
        port,
        addresses,
        classes,
    })
}

/// Classify an IP address. Metadata, link-local, unspecified, multicast,
/// broadcast and reserved addresses are rejected regardless of any approval.
pub fn classify_address(address: IpAddr) -> Result<AddressClass, HttpError> {
    let address = match address {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
        other => other,
    };
    match address {
        IpAddr::V4(address) => classify_ipv4(address),
        IpAddr::V6(address) => classify_ipv6(address),
    }
}

fn classify_ipv4(address: Ipv4Addr) -> Result<AddressClass, HttpError> {
    let octets = address.octets();
    if address == Ipv4Addr::new(169, 254, 169, 254)
        || address == Ipv4Addr::new(169, 254, 170, 2)
        || address == Ipv4Addr::new(100, 100, 100, 200)
    {
        return Err(HttpError::BlockedAddress(format!(
            "{address} is a cloud metadata address"
        )));
    }
    if address.is_link_local() {
        return Err(HttpError::BlockedAddress(format!(
            "{address} is link-local"
        )));
    }
    if address.is_unspecified() || octets[0] == 0 {
        return Err(HttpError::BlockedAddress(format!(
            "{address} is unspecified"
        )));
    }
    if address.is_multicast() {
        return Err(HttpError::BlockedAddress(format!("{address} is multicast")));
    }
    if address.is_broadcast() || octets[0] >= 240 {
        return Err(HttpError::BlockedAddress(format!(
            "{address} is reserved or broadcast"
        )));
    }
    if address.is_loopback() {
        return Ok(AddressClass::Loopback);
    }
    if address.is_private() {
        return Ok(AddressClass::Private);
    }
    if octets[0] == 100 && (64..=127).contains(&octets[1]) {
        return Ok(AddressClass::Shared);
    }
    if address.is_documentation()
        || (octets[0] == 198 && (18..=19).contains(&octets[1]))
        || (octets[0] == 192 && octets[1] == 0 && octets[2] == 0)
    {
        return Err(HttpError::BlockedAddress(format!(
            "{address} is a documentation or benchmark address"
        )));
    }
    Ok(AddressClass::Public)
}

fn classify_ipv6(address: Ipv6Addr) -> Result<AddressClass, HttpError> {
    let segments = address.segments();
    if address == Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254) {
        return Err(HttpError::BlockedAddress(format!(
            "{address} is a cloud metadata address"
        )));
    }
    if address.is_loopback() {
        return Ok(AddressClass::Loopback);
    }
    if address.is_unspecified() {
        return Err(HttpError::BlockedAddress(format!(
            "{address} is unspecified"
        )));
    }
    if address.is_unicast_link_local() {
        return Err(HttpError::BlockedAddress(format!(
            "{address} is link-local"
        )));
    }
    if address.is_multicast() {
        return Err(HttpError::BlockedAddress(format!("{address} is multicast")));
    }
    if address.is_unique_local() {
        return Ok(AddressClass::Private);
    }
    if segments[0] == 0x2001 && segments[1] == 0x0db8 {
        return Err(HttpError::BlockedAddress(format!(
            "{address} is a documentation address"
        )));
    }
    Ok(AddressClass::Public)
}

/// Execute one request after the caller has approved every destination class.
/// The host is resolved again and the resulting classes must match the approval.
pub async fn execute(
    request: &ApiHttpRequest,
    approved_classes: &BTreeSet<AddressClass>,
) -> Result<ApiHttpResponse, HttpError> {
    let validated = validate(request)?;
    let target = resolve_url(&validated.url).await?;
    if !target.classes.is_subset(approved_classes) {
        return Err(HttpError::ApprovalRequired);
    }
    let mut builder = reqwest::Client::builder()
        .redirect(Policy::none())
        .no_proxy()
        .timeout(validated.timeout)
        .connect_timeout(CONNECT_TIMEOUT);
    if matches!(validated.url.host(), Some(Host::Domain(_))) {
        builder = builder.resolve_to_addrs(&target.host, &target.addresses);
    }
    let client = builder
        .build()
        .map_err(|error| HttpError::Request(error.to_string()))?;
    let mut builder = client.request(validated.method, validated.url.clone());
    for (name, value) in validated.headers {
        builder = builder.header(name, value);
    }
    let started = Instant::now();
    let response = builder
        .body(validated.body)
        .send()
        .await
        .map_err(map_request_error)?;
    let status = response.status();
    let status_text = status.canonical_reason().unwrap_or("").to_owned();
    let headers = response
        .headers()
        .iter()
        .map(|(name, value)| ApiHttpHeader {
            name: name.as_str().to_owned(),
            value: String::from_utf8_lossy(value.as_bytes()).into_owned(),
        })
        .collect::<Vec<_>>();
    if response
        .content_length()
        .is_some_and(|length| length > MAX_RESPONSE_BODY_BYTES as u64)
    {
        return Err(HttpError::ResponseTooLarge);
    }
    let mut stream = response.bytes_stream();
    let mut body = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(map_request_error)?;
        if body.len() + chunk.len() > MAX_RESPONSE_BODY_BYTES {
            return Err(HttpError::ResponseTooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    let body_bytes = body.len();
    let (body_text, body_base64) = match String::from_utf8(body) {
        Ok(text) => (Some(text), None),
        Err(error) => (
            None,
            Some(base64::engine::general_purpose::STANDARD.encode(error.into_bytes())),
        ),
    };
    Ok(ApiHttpResponse {
        status: status.as_u16(),
        status_text,
        headers,
        body_text,
        body_base64,
        body_bytes,
        duration_ms: started.elapsed().as_millis().min(u64::MAX as u128) as u64,
        final_url: validated.url.to_string(),
    })
}

fn map_request_error(error: reqwest::Error) -> HttpError {
    if error.is_timeout() {
        HttpError::Timeout
    } else {
        HttpError::Request(error.without_url().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn request(method: &str, url: &str) -> ApiHttpRequest {
        ApiHttpRequest {
            method: method.to_owned(),
            url: url.to_owned(),
            headers: Vec::new(),
            body: None,
            timeout_ms: Some(5_000),
        }
    }

    fn loopback_classes() -> BTreeSet<AddressClass> {
        BTreeSet::from([AddressClass::Loopback])
    }

    #[test]
    fn address_classes_cover_the_policy_table() {
        assert_eq!(
            classify_address("127.0.0.1".parse().unwrap()).unwrap(),
            AddressClass::Loopback
        );
        assert_eq!(
            classify_address("10.1.2.3".parse().unwrap()).unwrap(),
            AddressClass::Private
        );
        assert_eq!(
            classify_address("172.16.0.1".parse().unwrap()).unwrap(),
            AddressClass::Private
        );
        assert_eq!(
            classify_address("192.168.1.1".parse().unwrap()).unwrap(),
            AddressClass::Private
        );
        assert_eq!(
            classify_address("100.64.0.1".parse().unwrap()).unwrap(),
            AddressClass::Shared
        );
        assert_eq!(
            classify_address("8.8.8.8".parse().unwrap()).unwrap(),
            AddressClass::Public
        );
        assert_eq!(
            classify_address("::1".parse().unwrap()).unwrap(),
            AddressClass::Loopback
        );
        assert_eq!(
            classify_address("fc00::1".parse().unwrap()).unwrap(),
            AddressClass::Private
        );
        assert_eq!(
            classify_address("::ffff:127.0.0.1".parse().unwrap()).unwrap(),
            AddressClass::Loopback
        );
        assert_eq!(
            classify_address("2001:4860:4860::8888".parse().unwrap()).unwrap(),
            AddressClass::Public
        );
        for blocked in [
            "169.254.169.254",
            "169.254.170.2",
            "100.100.100.200",
            "0.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "fe80::1",
            "fd00:ec2::254",
            "2001:db8::1",
        ] {
            assert!(
                matches!(
                    classify_address(blocked.parse().unwrap()),
                    Err(HttpError::BlockedAddress(_))
                ),
                "{blocked} should be blocked"
            );
        }
    }

    #[test]
    fn validation_rejects_unsafe_inputs() {
        assert!(matches!(
            validate(&request("GET", "ftp://example.com/")),
            Err(HttpError::UnsupportedScheme)
        ));
        assert!(matches!(
            validate(&request("GET", "https://user:secret@example.com/")),
            Err(HttpError::CredentialsInUrl)
        ));
        assert!(matches!(
            validate(&request("GET", "https://example.com/#fragment")),
            Err(HttpError::FragmentNotAllowed)
        ));
        assert!(matches!(
            validate(&request("CONNECT", "https://example.com/")),
            Err(HttpError::UnsupportedMethod(_))
        ));
        let mut with_host = request("GET", "https://example.com/");
        with_host.headers.push(ApiHttpHeader {
            name: "Host".to_owned(),
            value: "example.com".to_owned(),
        });
        assert!(matches!(
            validate(&with_host),
            Err(HttpError::ForbiddenHeader(_))
        ));
        let mut with_bad_header = request("GET", "https://example.com/");
        with_bad_header.headers.push(ApiHttpHeader {
            name: "x-test".to_owned(),
            value: "line\nbreak".to_owned(),
        });
        assert!(matches!(
            validate(&with_bad_header),
            Err(HttpError::InvalidHeader(_))
        ));
        let mut oversized = request("POST", "https://example.com/");
        oversized.body = Some("x".repeat(MAX_REQUEST_BODY_BYTES + 1));
        assert!(matches!(
            validate(&oversized),
            Err(HttpError::RequestBodyTooLarge)
        ));
    }

    #[tokio::test]
    async fn loopback_resolution_is_classified_before_execution() {
        let target = resolve_request(&request("GET", "http://127.0.0.1:9/health"))
            .await
            .unwrap();
        assert!(target.classes.contains(&AddressClass::Loopback));
        assert_eq!(target.port, 9);
        assert_eq!(target.addresses[0].ip().to_string(), "127.0.0.1");
        assert!(
            resolve_request(&request("GET", "http://169.254.169.254/latest"))
                .await
                .is_err()
        );
        assert!(matches!(
            execute(&request("GET", "http://127.0.0.1:9/"), &BTreeSet::new()).await,
            Err(HttpError::ApprovalRequired)
        ));
    }

    async fn response_server(
        status: &str,
        extra_headers: &str,
        body: Vec<u8>,
    ) -> (String, Arc<Mutex<Vec<u8>>>, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let captured = Arc::new(Mutex::new(Vec::new()));
        let captured_by_server = Arc::clone(&captured);
        let head = format!(
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\n{extra_headers}content-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        );
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = Vec::new();
            let mut chunk = [0_u8; 4096];
            let header_end = loop {
                let read = socket.read(&mut chunk).await.unwrap();
                assert!(read > 0, "client closed before request headers");
                buffer.extend_from_slice(&chunk[..read]);
                if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                    break position + 4;
                }
            };
            let headers = String::from_utf8_lossy(&buffer[..header_end]).to_string();
            let length = headers
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .and_then(|value| value.trim().parse::<usize>().ok())
                })
                .unwrap_or(0);
            while buffer.len() < header_end + length {
                let read = socket.read(&mut chunk).await.unwrap();
                assert!(read > 0, "client closed before request body");
                buffer.extend_from_slice(&chunk[..read]);
            }
            *captured_by_server.lock().unwrap() = buffer;
            socket.write_all(head.as_bytes()).await.unwrap();
            socket.write_all(&body).await.unwrap();
        });
        (format!("http://{address}"), captured, handle)
    }

    #[tokio::test]
    async fn executes_a_request_and_returns_the_response() {
        let (base, captured, server) =
            response_server("200 OK", "x-answer: yes\r\n", br#"{"ok":true}"#.to_vec()).await;
        let mut request = request("GET", &format!("{base}/v1/items?x=1"));
        request.headers.push(ApiHttpHeader {
            name: "X-Test".to_owned(),
            value: "yes".to_owned(),
        });
        let response = execute(&request, &loopback_classes()).await.unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.status_text, "OK");
        assert_eq!(response.body_text.as_deref(), Some(r#"{"ok":true}"#));
        assert_eq!(response.body_bytes, 11);
        assert!(
            response
                .headers
                .iter()
                .any(|header| header.name == "x-answer" && header.value == "yes")
        );
        let raw = String::from_utf8_lossy(&captured.lock().unwrap()).to_ascii_lowercase();
        assert!(raw.starts_with("get /v1/items?x=1 http/1.1"));
        assert!(raw.contains("x-test: yes"));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn sends_a_body_and_does_not_follow_redirects() {
        let (base, captured, server) =
            response_server("302 Found", "location: /other\r\n", b"redirect".to_vec()).await;
        let request = ApiHttpRequest {
            method: "POST".to_owned(),
            url: format!("{base}/submit"),
            headers: vec![ApiHttpHeader {
                name: "Content-Type".to_owned(),
                value: "application/json".to_owned(),
            }],
            body: Some(r#"{"name":"engine"}"#.to_owned()),
            timeout_ms: Some(5_000),
        };
        let response = execute(&request, &loopback_classes()).await.unwrap();
        assert_eq!(response.status, 302);
        assert_eq!(response.body_text.as_deref(), Some("redirect"));
        let raw = {
            let captured = captured.lock().unwrap();
            String::from_utf8_lossy(&captured).into_owned()
        };
        assert!(
            raw.to_ascii_lowercase()
                .contains("content-type: application/json")
        );
        assert!(raw.contains(r#"{"name":"engine"}"#));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn rejects_oversized_response_bodies_from_the_header() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = [0_u8; 4096];
            let _ = socket.read(&mut buffer).await;
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                MAX_RESPONSE_BODY_BYTES + 1
            );
            let _ = socket.write_all(head.as_bytes()).await;
            let _ = socket.flush().await;
        });
        let error = execute(
            &request("GET", &format!("http://{address}/large")),
            &loopback_classes(),
        )
        .await
        .unwrap_err();
        assert!(matches!(error, HttpError::ResponseTooLarge));
        server.await.unwrap();
    }
}
