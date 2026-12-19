use crate::EvidenceError;
use crate::browser_event::{RawFrame, ResolvedStack};
use crate::project_handle::ProjectFilesHandle;
use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use engine_code::ProjectFiles;
use engine_domain::{Frame, SourceRef, SourceResolution};
use percent_encoding::percent_decode_str;
use sourcemap::SourceMap;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use url::Url;

#[async_trait]
pub trait ScriptFetcher: Send + Sync {
    async fn fetch(&self, url: &Url) -> Result<String, String>;
}

pub struct SourceMapResolver {
    preview_origin: Url,
    projects: ProjectFilesHandle,
    fetcher: Arc<dyn ScriptFetcher>,
    cache: Mutex<HashMap<String, String>>,
}

impl SourceMapResolver {
    pub fn new(
        preview_origin: Url,
        projects: Arc<ProjectFiles>,
        fetcher: Arc<dyn ScriptFetcher>,
    ) -> Self {
        Self::with_handle(preview_origin, ProjectFilesHandle::new(projects), fetcher)
    }

    pub fn with_handle(
        preview_origin: Url,
        projects: ProjectFilesHandle,
        fetcher: Arc<dyn ScriptFetcher>,
    ) -> Self {
        Self {
            preview_origin,
            projects,
            fetcher,
            cache: Mutex::new(HashMap::new()),
        }
    }

    pub async fn resolve(&self, frames: &[RawFrame]) -> ResolvedStack {
        let mut resolved_frames = Vec::with_capacity(frames.len());
        let mut best_source = None;

        for frame in frames {
            match self.map_frame(frame).await {
                Some((mapped, source)) => {
                    if best_source.is_none() {
                        best_source = Some(source);
                    }
                    resolved_frames.push(mapped);
                }
                None => resolved_frames.push(Frame {
                    function: frame.function.clone(),
                    file: sanitized_frame_url(&frame.url),
                    line: frame.line,
                    column: frame.column,
                    is_application: false,
                    module: None,
                }),
            }
        }

        let source_resolution = if best_source.is_some() {
            SourceResolution::Mapped
        } else {
            SourceResolution::Unknown
        };
        ResolvedStack {
            frames: resolved_frames,
            best_source,
            source_resolution,
        }
    }

    async fn map_frame(&self, frame: &RawFrame) -> Option<(Frame, SourceRef)> {
        let url = Url::parse(&frame.url).ok()?;
        if url.origin() != self.preview_origin.origin() || !is_javascript(&url) {
            return None;
        }

        let script = self.fetch_cached(&url).await?;
        let source_map = self.load_source_map(&url, &script).await?;
        let generated_line = frame.line.checked_sub(1)?;
        let generated_column = frame.column.checked_sub(1)?;
        let token = source_map.lookup_token(generated_line, generated_column)?;
        let source = token.get_source()?;
        let projects = self.projects.current()?;
        let project_file = projects
            .find_exact(source)
            .or_else(|| projects.match_source_path(source))?;
        let line = token.get_src_line().checked_add(1)?;
        let column = token.get_src_col().checked_add(1)?;
        let function = frame
            .function
            .clone()
            .or_else(|| token.get_name().map(str::to_owned));
        let mut source_ref = SourceRef {
            path: project_file.relative_path.clone(),
            start_line: line,
            start_column: column,
            end_line: None,
            end_column: None,
            symbol: function.clone(),
            language: project_file.language.clone(),
            resolution: SourceResolution::Mapped,
            resolved_by: Some("sourcemap".to_owned()),
            file_hash: project_file.file_hash.clone(),
            ucm_node_id: None,
        };
        crate::link_source_to_ucm(&projects, &mut source_ref);
        let mapped = Frame {
            function,
            file: project_file.relative_path.clone(),
            line,
            column,
            is_application: true,
            module: None,
        };
        Some((mapped, source_ref))
    }

    async fn load_source_map(&self, script_url: &Url, script: &str) -> Option<SourceMap> {
        let mapping_url = find_source_mapping_url(script)?;
        let map_text = if mapping_url.starts_with("data:") {
            if mapping_url.len() > 8 * 1024 * 1024 {
                return None;
            }
            decode_data_url(&mapping_url)?
        } else {
            let map_url = script_url.join(&mapping_url).ok()?;
            if map_url.origin() != self.preview_origin.origin() {
                return None;
            }
            self.fetch_cached(&map_url).await?
        };
        SourceMap::from_slice(map_text.as_bytes()).ok()
    }

    async fn fetch_cached(&self, url: &Url) -> Option<String> {
        let key = url.as_str().to_owned();
        if let Some(cached) = self.cache.lock().await.get(&key).cloned() {
            return Some(cached);
        }
        let text = self.fetcher.fetch(url).await.ok()?;
        self.cache.lock().await.insert(key, text.clone());
        Some(text)
    }
}

pub struct ReqwestFetcher {
    client: reqwest::Client,
}

impl ReqwestFetcher {
    pub fn new() -> Result<Self, EvidenceError> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .build()
            .map_err(|error| EvidenceError::FetchClient(error.to_string()))?;
        Ok(Self { client })
    }
}

#[async_trait]
impl ScriptFetcher for ReqwestFetcher {
    async fn fetch(&self, url: &Url) -> Result<String, String> {
        let response = self
            .client
            .get(url.as_str())
            .send()
            .await
            .map_err(|error| error.to_string())?;
        if !response.status().is_success() {
            return Err(format!("HTTP {}", response.status()));
        }
        if response
            .content_length()
            .is_some_and(|length| length > 8 * 1024 * 1024)
        {
            return Err("source map response exceeds the 8 MiB limit".to_owned());
        }
        let bytes = response.bytes().await.map_err(|error| error.to_string())?;
        if bytes.len() > 8 * 1024 * 1024 {
            return Err("source map response exceeds the 8 MiB limit".to_owned());
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

fn is_javascript(url: &Url) -> bool {
    let path = url.path();
    path.ends_with(".js") || path.ends_with(".mjs")
}

fn find_source_mapping_url(script: &str) -> Option<String> {
    const MARKER: &str = "sourceMappingURL=";
    let marker_at = script.rfind(MARKER)? + MARKER.len();
    let remainder = &script[marker_at..];
    let end = remainder
        .find(|character: char| character.is_whitespace() || character == '*')
        .unwrap_or(remainder.len());
    let value = remainder[..end].trim().trim_matches(['"', '\'']);
    if value.is_empty() {
        None
    } else {
        Some(value.to_owned())
    }
}

fn sanitized_frame_url(url: &str) -> String {
    match Url::parse(url) {
        Ok(mut parsed) => {
            parsed.set_query(None);
            parsed.set_fragment(None);
            parsed.to_string()
        }
        Err(_) => url.split(['?', '#']).next().unwrap_or("").to_owned(),
    }
}

fn decode_data_url(value: &str) -> Option<String> {
    let rest = value.strip_prefix("data:")?;
    let (metadata, data) = rest.split_once(',')?;
    let bytes = if metadata
        .split(';')
        .any(|part| part.eq_ignore_ascii_case("base64"))
    {
        STANDARD.decode(data).ok()?
    } else {
        percent_decode_str(data).collect::<Vec<u8>>()
    };
    String::from_utf8(bytes).ok()
}
