//! Reading the web for a spoken question while the conversation goes on.
//!
//! A page is opened in Obscura when that local browser is installed, otherwise
//! fetched directly; only its text is kept. A search reads the top result the
//! same way. Nothing here is an instruction to the model: the text is passed on
//! as untrusted data.

use crate::engine::Engine;
use crate::error::EngineError;
use crate::web::{ObscuraBrowser, validate_web_url};
use regex::Regex;
use serde::Serialize;
use std::net::{IpAddr, SocketAddr};
use std::sync::OnceLock;
use std::time::Duration;
use url::Url;

const PAGE_LIMIT: usize = 6_000;
const SEARCH_LIMIT: usize = 5;
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundRead {
    /// `page` or `search`.
    pub kind: String,
    pub title: String,
    pub url: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SearchHit {
    title: String,
    url: String,
    snippet: String,
}

/// The URL a request names, if it names one.
pub fn find_url(text: &str) -> Option<String> {
    for raw in text.split_whitespace() {
        let token = raw.trim_matches(|c: char| {
            matches!(
                c,
                '(' | ')' | '[' | ']' | '<' | '>' | '"' | '\'' | ',' | '.' | ';' | ':' | '!' | '?'
            )
        });
        let candidate = if token.starts_with("http://") || token.starts_with("https://") {
            token.to_owned()
        } else if looks_like_domain(token) {
            format!("https://{token}")
        } else {
            continue;
        };
        if let Ok(url) = Url::parse(&candidate) {
            return Some(url.to_string());
        }
    }
    None
}

fn looks_like_domain(token: &str) -> bool {
    let Some((host, path)) = token.split_once('/').map_or(Some((token, "")), Some) else {
        return false;
    };
    let Some((name, ending)) = host.rsplit_once('.') else {
        return false;
    };
    !name.is_empty()
        && ending.len() >= 2
        && ending.len() <= 24
        && ending.chars().all(|c| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
        && !path.contains(' ')
}

/// What the user asked to look up, without the words that say to look it up.
pub fn search_query(request: &str) -> String {
    let mut text = request.trim().to_lowercase();
    for lead in [
        "read aloud about ",
        "read aloud ",
        "read about ",
        "read ",
        "look up ",
        "search the web for ",
        "search online for ",
        "search for ",
        "search ",
        "find out about ",
        "find out ",
        "tell me about ",
        "what does ",
        "läs upp om ",
        "läs upp ",
        "läs om ",
        "läs ",
        "sök på nätet efter ",
        "sök på webben efter ",
        "sök efter ",
        "sök ",
        "slå upp ",
        "berätta om ",
        "hitta information om ",
        "hitta ",
    ] {
        if let Some(rest) = text.strip_prefix(lead) {
            text = rest.trim().to_owned();
            break;
        }
    }
    for tail in [
        " for me",
        " åt mig",
        " online",
        " on the web",
        " på nätet",
        " på webben",
        " please",
        " tack",
    ] {
        if let Some(rest) = text.strip_suffix(tail) {
            text = rest.trim().to_owned();
        }
    }
    text.trim_matches(|c: char| !c.is_alphanumeric()).to_owned()
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn decode_entities(text: &str) -> String {
    static NAMED: OnceLock<Regex> = OnceLock::new();
    static NUMERIC: OnceLock<Regex> = OnceLock::new();
    let named_re = NAMED.get_or_init(|| Regex::new(r"&([a-zA-Z]{2,8});").expect("entity regex"));
    let numeric_re =
        NUMERIC.get_or_init(|| Regex::new(r"&#(x?[0-9a-fA-F]{1,6});").expect("entity regex"));
    let named = named_re.replace_all(text, |caps: &regex::Captures<'_>| {
        let name = caps.get(1).map_or("", |m| m.as_str());
        match name {
            "nbsp" => " ".to_owned(),
            "amp" => "&".to_owned(),
            "lt" => "<".to_owned(),
            "gt" => ">".to_owned(),
            "quot" => "\"".to_owned(),
            "apos" => "'".to_owned(),
            "mdash" => "—".to_owned(),
            "ndash" => "–".to_owned(),
            "hellip" => "…".to_owned(),
            "rsquo" | "lsquo" => "'".to_owned(),
            "ldquo" | "rdquo" => "\"".to_owned(),
            "middot" => "·".to_owned(),
            "copy" => "©".to_owned(),
            _ => caps.get(0).map_or(String::new(), |m| m.as_str().to_owned()),
        }
    });
    numeric_re
        .replace_all(&named, |caps: &regex::Captures<'_>| {
            let raw = caps.get(1).map_or("", |m| m.as_str());
            let value = if let Some(hex) = raw.strip_prefix('x') {
                u32::from_str_radix(hex, 16).ok()
            } else {
                raw.parse::<u32>().ok()
            };
            value
                .and_then(char::from_u32)
                .map(|c| c.to_string())
                .unwrap_or_else(|| caps.get(0).map_or(String::new(), |m| m.as_str().to_owned()))
        })
        .into_owned()
}

/// The readable text of an HTML page and its title.
pub fn html_to_text(html: &str) -> (String, String) {
    static TITLE: OnceLock<Regex> = OnceLock::new();
    static DROP: OnceLock<Regex> = OnceLock::new();
    static BREAK: OnceLock<Regex> = OnceLock::new();
    static TAGS: OnceLock<Regex> = OnceLock::new();
    static SPACES: OnceLock<Regex> = OnceLock::new();
    let title_re =
        TITLE.get_or_init(|| Regex::new(r"(?is)<title[^>]*>(.*?)</title>").expect("title regex"));
    let drop_re = DROP.get_or_init(|| {
        let tags = [
            "head", "title", "script", "style", "noscript", "svg", "template", "iframe", "nav",
            "footer", "header",
        ];
        let body = tags
            .iter()
            .map(|tag| format!("(?is)<{tag}[^>]*>.*?</{tag}>"))
            .collect::<Vec<_>>()
            .join("|");
        Regex::new(&body).expect("drop regex")
    });
    let break_re = BREAK.get_or_init(|| {
        Regex::new(r"(?i)</?(p|div|br|li|ul|ol|tr|td|th|h[1-6]|section|article|main|aside|blockquote|pre|table|figcaption|hr)[^>]*>")
            .expect("break regex")
    });
    let tag_re = TAGS.get_or_init(|| Regex::new(r"(?s)<[^>]*>").expect("tag regex"));
    let space_re = SPACES.get_or_init(|| Regex::new(r"[ \t\u{a0}]+").expect("space regex"));
    static BEFORE_MARK: OnceLock<Regex> = OnceLock::new();
    let before_mark = BEFORE_MARK.get_or_init(|| Regex::new(r" +([.,;:!?])").expect("mark regex"));
    let title = title_re
        .captures(html)
        .and_then(|caps| caps.get(1))
        .map(|m| collapse(&decode_entities(&tag_re.replace_all(m.as_str(), " "))))
        .unwrap_or_default();
    let body = drop_re.replace_all(html, " ");
    let body = break_re.replace_all(&body, "\n");
    let body = tag_re.replace_all(&body, " ");
    let body = decode_entities(&body);
    let mut lines = Vec::new();
    for line in body.lines() {
        let clean = collapse(&space_re.replace_all(line, " "));
        let clean = collapse(&before_mark.replace_all(&clean, "$1"));
        if !clean.is_empty() {
            lines.push(clean);
        }
    }
    (lines.join("\n"), title)
}

fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let mut cut = text.chars().take(limit).collect::<String>();
    cut.push('…');
    cut
}

fn private_ip(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [first, second, ..] = ip.octets();
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_broadcast()
                || ip.is_unspecified()
                || ip.is_multicast()
                || ip.is_documentation()
                || first == 0
                // Shared by carriers and private overlay networks.
                || (first == 100 && (64..128).contains(&second))
        }
        IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || ip.is_multicast()
                || ip
                    .to_ipv4_mapped()
                    .is_some_and(|ip| private_ip(&IpAddr::V4(ip)))
        }
    }
}

/// The addresses behind a URL, when every one of them is on the internet.
async fn public_addresses(url: &Url) -> Result<Vec<SocketAddr>, String> {
    let port = url.port_or_known_default().unwrap_or(443);
    let addresses = match url.host().ok_or("the address has no host")? {
        url::Host::Ipv4(ip) => vec![SocketAddr::new(IpAddr::V4(ip), port)],
        url::Host::Ipv6(ip) => vec![SocketAddr::new(IpAddr::V6(ip), port)],
        url::Host::Domain(host) => tokio::net::lookup_host((host, port))
            .await
            .map_err(|error| format!("could not find {host}: {error}"))?
            .collect(),
    };
    if addresses.is_empty() {
        return Err(format!("could not find {}", url.host_str().unwrap_or("")));
    }
    if addresses.iter().any(|address| private_ip(&address.ip())) {
        return Err("private and local network addresses are not read.".to_owned());
    }
    Ok(addresses)
}

/// A client for one request: it follows no redirect, and reaches the host only
/// at the addresses that were checked, whatever the name resolves to later.
fn http_client(host: &str, addresses: &[SocketAddr]) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(host, addresses)
        .timeout(FETCH_TIMEOUT)
        .connect_timeout(Duration::from_secs(10))
        .user_agent(
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Elucid/0.1",
        )
        .build()
        .map_err(|error| error.to_string())
}

/// Open a page on the internet. Every redirect is checked like the first
/// address, so a public page cannot lead to this computer or its network.
async fn open_public(
    url: &str,
    addresses_of: impl AsyncFn(&Url) -> Result<Vec<SocketAddr>, String>,
) -> Result<reqwest::Response, String> {
    let mut next = validate_web_url(url)?;
    for _ in 0..=MAX_REDIRECTS {
        let addresses = addresses_of(&next).await?;
        let client = http_client(next.host_str().unwrap_or(""), &addresses)?;
        let response = client
            .get(next.clone())
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| format!("could not read {url}: {error}"))?;
        let target = response
            .headers()
            .get(reqwest::header::LOCATION)
            .filter(|_| response.status().is_redirection())
            .and_then(|value| std::str::from_utf8(value.as_bytes()).ok());
        let Some(target) = target else {
            return Ok(response);
        };
        let target = next
            .join(target)
            .map_err(|error| format!("could not read {url}: {error}"))?;
        next = validate_web_url(target.as_str())?;
    }
    Err(format!("could not read {url}: too many redirects"))
}

async fn fetch_limited(url: &str) -> Result<(String, Option<String>), String> {
    read_limited(open_public(url, public_addresses).await?).await
}

async fn read_limited(mut response: reqwest::Response) -> Result<(String, Option<String>), String> {
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
        let room = MAX_BYTES.saturating_sub(body.len());
        if room == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..chunk.len().min(room)]);
    }
    let text = String::from_utf8_lossy(&body).into_owned();
    if content_type.contains("html") || text.trim_start().starts_with('<') {
        let (plain, title) = html_to_text(&text);
        Ok((plain, if title.is_empty() { None } else { Some(title) }))
    } else {
        Ok((collapse(&text), None))
    }
}

fn parse_duckduckgo(html: &str) -> Vec<SearchHit> {
    static RESULT: OnceLock<Regex> = OnceLock::new();
    static TAG: OnceLock<Regex> = OnceLock::new();
    let result_re = RESULT.get_or_init(|| {
        Regex::new(
            r#"(?is)<a[^>]*class="[^"]*result__a[^"]*"[^>]*href="([^"]+)"[^>]*>(.*?)</a>.*?<a[^>]*class="[^"]*result__snippet[^"]*"[^>]*>(.*?)</a>"#,
        )
        .expect("result regex")
    });
    let tag_re = TAG.get_or_init(|| Regex::new(r"(?s)<[^>]*>").expect("tag regex"));
    let mut hits = Vec::new();
    for caps in result_re.captures_iter(html) {
        let href = caps.get(1).map_or("", |m| m.as_str());
        let title = collapse(&decode_entities(
            &tag_re.replace_all(caps.get(2).map_or("", |m| m.as_str()), ""),
        ));
        let snippet = collapse(&decode_entities(
            &tag_re.replace_all(caps.get(3).map_or("", |m| m.as_str()), ""),
        ));
        let url = decode_duckduckgo_url(href);
        if !url.is_empty() && !title.is_empty() {
            hits.push(SearchHit {
                title,
                url,
                snippet,
            });
        }
        if hits.len() >= SEARCH_LIMIT {
            break;
        }
    }
    hits
}

fn decode_duckduckgo_url(href: &str) -> String {
    let href = decode_entities(href);
    if let Some((_, query)) = href.split_once("uddg=") {
        let encoded = query.split('&').next().unwrap_or(query);
        if let Ok(decoded) = url::form_urlencoded::parse(format!("u={encoded}").as_bytes())
            .find(|(key, _)| key == "u")
            .map(|(_, value)| value.into_owned())
            .ok_or(())
        {
            return decoded;
        }
    }
    if href.starts_with("//") {
        format!("https:{href}")
    } else if href.starts_with("http://") || href.starts_with("https://") {
        href
    } else {
        String::new()
    }
}

async fn search_direct(query: &str) -> Result<String, String> {
    let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    let html = open_public(
        &format!("https://html.duckduckgo.com/html/?q={encoded}"),
        public_addresses,
    )
    .await
    .map_err(|error| format!("the web search failed: {error}"))?
    .text()
    .await
    .map_err(|error| error.to_string())?;
    let hits = parse_duckduckgo(&html);
    if hits.is_empty() {
        return Err("the web search found nothing".to_owned());
    }
    let mut text = String::new();
    for (at, hit) in hits.iter().enumerate() {
        text.push_str(&format!(
            "{}. {} — {}\n{}\n",
            at + 1,
            hit.title,
            hit.url,
            hit.snippet
        ));
    }
    // Read the page the search liked most, so the answer is about the page and
    // not only about a list of links.
    if let Ok((plain, _)) = fetch_limited(&hits[0].url).await
        && plain.chars().count() > 200
    {
        text.push_str(&format!(
            "\nFrom the first page ({}, {}):\n{}",
            hits[0].title,
            hits[0].url,
            truncate(&plain, PAGE_LIMIT)
        ));
    }
    Ok(text)
}

impl Engine {
    /// Read a page or search for something, for a question asked in the
    /// background. Returns text for the model, never audio.
    pub async fn voice_background_read(
        &self,
        request: String,
    ) -> Result<BackgroundRead, EngineError> {
        let request = request.trim().to_owned();
        if request.is_empty() {
            return Err(EngineError::Voice(
                "say which page or what to look up".to_owned(),
            ));
        }
        let runtime = self.web_runtime();
        let browser = ObscuraBrowser::new(&runtime);
        let via_obscura = runtime.binary.is_some();
        if let Some(raw) = find_url(&request) {
            let url = validate_web_url(&raw).map_err(EngineError::Voice)?;
            let url = url.to_string();
            if via_obscura && browser.web_available() {
                let page = browser
                    .open_page(&url, None)
                    .await
                    .map_err(EngineError::Voice)?;
                let title = browser
                    .page_info()
                    .map(|info| info.title)
                    .unwrap_or_default();
                return Ok(BackgroundRead {
                    kind: "page".to_owned(),
                    title,
                    url,
                    text: truncate(&collapse_keep_lines(&page), PAGE_LIMIT),
                });
            }
            let (text, title) = fetch_limited(&url).await.map_err(EngineError::Voice)?;
            return Ok(BackgroundRead {
                kind: "page".to_owned(),
                title: title.unwrap_or_default(),
                url,
                text: truncate(&text, PAGE_LIMIT),
            });
        }
        let query = search_query(&request);
        if query.is_empty() {
            return Err(EngineError::Voice(
                "say which page to read or what to search for".to_owned(),
            ));
        }
        if browser.search_available() {
            let results = browser
                .search(&query, SEARCH_LIMIT, None)
                .await
                .map_err(EngineError::Voice)?;
            return Ok(BackgroundRead {
                kind: "search".to_owned(),
                title: query,
                url: String::new(),
                text: truncate(&results, PAGE_LIMIT),
            });
        }
        let text = search_direct(&query).await.map_err(EngineError::Voice)?;
        Ok(BackgroundRead {
            kind: "search".to_owned(),
            title: query,
            url: String::new(),
            text: truncate(&text, PAGE_LIMIT),
        })
    }
}

fn collapse_keep_lines(text: &str) -> String {
    text.lines()
        .map(collapse)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_names_a_page_or_a_question() {
        assert_eq!(
            find_url("read https://example.com/a?b=1 and tell me what it says").as_deref(),
            Some("https://example.com/a?b=1")
        );
        assert_eq!(
            find_url("läs example.com om solen.").as_deref(),
            Some("https://example.com/")
        );
        assert_eq!(find_url("tell me about the city of Lund"), None);
        assert_eq!(find_url("what is e.g. this"), None);
        assert_eq!(
            search_query("look up the population of Stockholm"),
            "the population of stockholm"
        );
        assert_eq!(
            search_query("sök på nätet efter vädret i Malmö"),
            "vädret i malmö"
        );
        assert_eq!(search_query("read about sourdough"), "sourdough");
    }

    #[test]
    fn pages_become_readable_text_with_their_title() {
        let html = "<html><head><title>Example &amp; Co</title><style>p{color:red}</style></head>\
            <body><script>alert(1)</script><h1>Hello</h1><p>One&nbsp;two &mdash; three.</p>\
            <p>Four &#8217;five&#x27;</p></body></html>";
        let (text, title) = html_to_text(html);
        assert_eq!(title, "Example & Co");
        assert_eq!(text, "Hello\nOne two — three.\nFour ’five'");
        assert!(!text.contains("alert"));
    }

    #[test]
    fn duckduckgo_results_are_unwrapped() {
        let html = r##"<a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.org%2Fpage&amp;rut=abc">Example <b>page</b></a><a class="result__snippet" href="#">A snippet about <b>things</b>.</a>"##;
        let hits = parse_duckduckgo(html);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].url, "https://example.org/page");
        assert_eq!(hits[0].title, "Example page");
        assert_eq!(hits[0].snippet, "A snippet about things.");
    }

    /// Talks to the network and to Obscura when it is installed:
    /// `cargo test -p engine --lib live_web -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn live_web_reads_a_page_and_searches_with_obscura() {
        let root = tempfile::tempdir().unwrap();
        let engine = Engine::new(&root.path().join("data")).unwrap();
        engine
            .set_web_settings(crate::WebSettings {
                enabled: true,
                search_enabled: true,
                obscura_path: None,
            })
            .await
            .unwrap();
        let page = engine
            .voice_background_read("read https://example.com and tell me what it says".to_owned())
            .await
            .unwrap();
        eprintln!("page: {:?} -> {}", page.title, truncate(&page.text, 200));
        assert_eq!(page.kind, "page");
        assert!(
            page.text.to_lowercase().contains("example"),
            "{}",
            page.text
        );
        let search = engine
            .voice_background_read("look up the population of Stockholm".to_owned())
            .await
            .unwrap();
        eprintln!(
            "search: {} -> {}",
            search.title,
            truncate(&search.text, 300)
        );
        assert_eq!(search.kind, "search");
        assert!(
            search.text.to_lowercase().contains("stockholm"),
            "{}",
            search.text
        );
    }

    #[test]
    fn private_addresses_are_not_read() {
        assert!(private_ip(&"127.0.0.1".parse().unwrap()));
        assert!(private_ip(&"192.168.1.2".parse().unwrap()));
        assert!(private_ip(&"::1".parse().unwrap()));
        assert!(!private_ip(&"93.184.216.34".parse().unwrap()));
    }

    #[test]
    fn addresses_that_only_look_public_are_not_read() {
        for address in [
            "::ffff:127.0.0.1",
            "::ffff:192.168.1.2",
            "100.64.0.1",
            "0.1.2.3",
        ] {
            assert!(private_ip(&address.parse().unwrap()), "{address}");
        }
        assert!(!private_ip(&"100.128.0.1".parse().unwrap()));
        assert!(!private_ip(&"::ffff:93.184.216.34".parse().unwrap()));
    }

    /// A server that answers each path with a redirect or a page, and keeps the
    /// paths it was asked for.
    async fn server(
        answers: Vec<(&'static str, String)>,
    ) -> (SocketAddr, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = asked.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = [0_u8; 4096];
                let read = stream.read(&mut request).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]).into_owned();
                let path = request.split(' ').nth(1).unwrap_or("").to_owned();
                let answer = answers
                    .iter()
                    .find(|(known, _)| *known == path)
                    .map_or("", |(_, answer)| answer.as_str());
                seen.lock().unwrap().push(path);
                let reply = if let Some(text) = answer.strip_prefix("text:") {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                        text.len()
                    )
                } else {
                    format!(
                        "HTTP/1.1 302 Found\r\nLocation: {answer}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                };
                let _ = stream.write_all(reply.as_bytes()).await;
            }
        });
        (address, asked)
    }

    /// `public.test` stands for a site on the internet; every other address goes
    /// through the real check.
    async fn read_from(address: SocketAddr, path: &str) -> Result<String, String> {
        let url = format!("http://public.test:{}{path}", address.port());
        let response = open_public(&url, async |url: &Url| {
            if url.host_str() == Some("public.test") {
                Ok(vec![address])
            } else {
                public_addresses(url).await
            }
        })
        .await?;
        read_limited(response).await.map(|(text, _)| text)
    }

    #[tokio::test]
    async fn a_public_page_cannot_lead_to_the_local_network() {
        let (private, asked) = server(vec![("/secret", "text:secret".to_owned())]).await;
        let port = private.port();
        for target in [
            format!("http://127.0.0.1:{port}/secret"),
            format!("http://localhost:{port}/secret"),
            format!("http://[::ffff:127.0.0.1]:{port}/secret"),
            format!("//127.0.0.1:{port}/secret"),
            "http://192.168.1.1/".to_owned(),
            "file:///etc/passwd".to_owned(),
        ] {
            let (public, _) = server(vec![
                ("/direct", target.clone()),
                ("/hop", "/direct".to_owned()),
            ])
            .await;
            for path in ["/direct", "/hop"] {
                let read = read_from(public, path).await;
                assert!(read.is_err(), "{target}: {read:?}");
            }
        }
        assert!(asked.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn ordinary_redirects_still_reach_the_page() {
        let (public, asked) = server(vec![
            ("/old", "/new".to_owned()),
            ("/new", "text:the page".to_owned()),
            ("/loop", "/loop".to_owned()),
        ])
        .await;
        assert_eq!(read_from(public, "/old").await.unwrap(), "the page");
        assert_eq!(*asked.lock().unwrap(), ["/old", "/new"]);
        let error = read_from(public, "/loop").await.unwrap_err();
        assert!(error.contains("too many redirects"), "{error}");
    }
}
