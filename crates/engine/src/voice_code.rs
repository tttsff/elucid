//! Voice Code Mode: live web playground server, project snapshots and file help.

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_SERVED_BYTES: u64 = 32 * 1024 * 1024;
const MAX_TEXT_BYTES: u64 = 512 * 1024;
const MAX_FILES_LISTED: usize = 400;
const SNAPSHOT_MAX_FILES: usize = 120;
const SNAPSHOT_MAX_FILE_BYTES: u64 = 512 * 1024;
const SNAPSHOT_KEEP: usize = 25;
const IGNORED_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    ".elucid",
    "__pycache__",
    ".venv",
    ".next",
    ".turbo",
];

const PREVIEW_BRIDGE: &str = r#"<script data-elucid-preview="1">
(() => {
  if (window.__elucidPreviewBridge) return;
  window.__elucidPreviewBridge = true;
  const post = (message) => { try { window.parent.postMessage(Object.assign({ source: 'elucid-preview' }, message), '*'); } catch (error) {} };
  const selectorOf = (element) => {
    if (!element || element.nodeType !== 1) return '';
    const parts = [element.tagName.toLowerCase()];
    if (element.id) parts.push('#' + element.id);
    const classes = Array.from(element.classList || []).filter(Boolean).slice(0, 3);
    if (classes.length) parts.push('.' + classes.join('.'));
    return parts.join('');
  };
  let picking = false;
  let highlighted = null;
  const clearHighlight = () => { if (highlighted) { highlighted.style.outline = ''; highlighted.style.outlineOffset = ''; highlighted = null; } };
  window.addEventListener('message', (event) => {
    const data = event.data;
    if (!data || data.source !== 'elucid-parent') return;
    if (data.type === 'pick') { picking = !!data.enabled; if (!picking) clearHighlight(); }
  });
  window.addEventListener('mouseover', (event) => {
    if (!picking || !(event.target instanceof Element)) return;
    clearHighlight();
    highlighted = event.target;
    highlighted.style.outline = '2px solid #84cc16';
    highlighted.style.outlineOffset = '2px';
  }, true);
  window.addEventListener('click', (event) => {
    if (!picking) return;
    event.preventDefault();
    event.stopPropagation();
    const element = event.target instanceof Element ? event.target : null;
    if (!element) return;
    const text = (element.innerText || element.textContent || '').trim().replace(/\s+/g, ' ').slice(0, 120);
    post({ type: 'pick', selector: selectorOf(element), tag: element.tagName.toLowerCase(), id: element.id || '', classes: Array.from(element.classList || []).slice(0, 4).join(' '), text });
    picking = false;
    clearHighlight();
  }, true);
  window.addEventListener('error', (event) => post({ type: 'error', message: event.message || String(event.error || 'Script error') }));
  window.addEventListener('unhandledrejection', (event) => post({ type: 'error', message: 'Unhandled promise rejection: ' + ((event.reason && (event.reason.message || event.reason)) || '') }));
  const originalError = console.error;
  console.error = (...args) => {
    post({ type: 'console', level: 'error', message: args.map((arg) => { if (typeof arg === 'string') return arg; try { return JSON.stringify(arg); } catch (error) { return String(arg); } }).join(' ').slice(0, 600) });
    return originalError.apply(console, args);
  };
  post({ type: 'ready', title: document.title || '' });
})();
</script>"#;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceCodeFile {
    pub path: String,
    pub bytes: u64,
    pub modified_ms: u64,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceCodePreview {
    pub url: String,
    pub revision: String,
    pub files: Vec<VoiceCodeFile>,
    pub index_html: bool,
    pub form_file: Option<String>,
    pub form_script: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceCodeFileContent {
    pub path: String,
    pub content: String,
    pub bytes: u64,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceCodeSnapshot {
    pub id: String,
    pub label: String,
    pub created_at_ms: i64,
    pub files: usize,
}

fn unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn serve_root(root: &Path) -> Result<u16, String> {
    static SERVERS: OnceLock<Mutex<HashMap<PathBuf, u16>>> = OnceLock::new();
    let root = root
        .canonicalize()
        .map_err(|error| format!("could not open the project folder: {error}"))?;
    if !root.is_dir() {
        return Err("the project folder is not a directory".to_owned());
    }
    let servers = SERVERS.get_or_init(|| Mutex::new(HashMap::new()));
    {
        let map = servers.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(port) = map.get(&root) {
            return Ok(*port);
        }
    }
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|error| format!("could not start the preview server: {error}"))?;
    let port = listener
        .local_addr()
        .map_err(|error| error.to_string())?
        .port();
    let thread_root = root.clone();
    std::thread::Builder::new()
        .name("elucid-voice-code-preview".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { break };
                let root = thread_root.clone();
                let _ = std::thread::Builder::new()
                    .name("elucid-voice-code-http".into())
                    .spawn(move || {
                        let _ = handle_http(stream, &root);
                    });
            }
        })
        .map_err(|error| format!("could not start the preview server: {error}"))?;
    let mut map = servers.lock().unwrap_or_else(|error| error.into_inner());
    map.insert(root, port);
    Ok(port)
}

fn find_header_end(bytes: &[u8]) -> Option<usize> {
    bytes
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|position| position + 4)
}

fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = *bytes.get(index + 1)?;
            let low = *bytes.get(index + 2)?;
            let hex = |byte: u8| -> Option<u8> {
                match byte {
                    b'0'..=b'9' => Some(byte - b'0'),
                    b'a'..=b'f' => Some(byte - b'a' + 10),
                    b'A'..=b'F' => Some(byte - b'A' + 10),
                    _ => None,
                }
            };
            out.push(hex(high)? * 16 + hex(low)?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn mime_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("html") | Some("htm") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js") | Some("mjs") => "text/javascript; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("avif") => "image/avif",
        Some("ico") => "image/x-icon",
        Some("wasm") => "application/wasm",
        Some("glb") => "model/gltf-binary",
        Some("gltf") => "model/gltf+json",
        Some("stl") => "model/stl",
        Some("obj") => "model/obj",
        Some("txt") | Some("md") | Some("form") => "text/plain; charset=utf-8",
        Some("woff") => "font/woff",
        Some("woff2") => "font/woff2",
        Some("ttf") => "font/ttf",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("ogg") => "audio/ogg",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        _ => "application/octet-stream",
    }
}

fn inject_preview_script(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    if let Some(position) = lower.rfind("</body>") {
        let mut out = String::with_capacity(html.len() + PREVIEW_BRIDGE.len());
        out.push_str(&html[..position]);
        out.push_str(PREVIEW_BRIDGE);
        out.push_str(&html[position..]);
        out
    } else {
        format!("{html}\n{PREVIEW_BRIDGE}")
    }
}

fn handle_http(mut stream: TcpStream, root: &Path) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut request = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            break None;
        }
        request.extend_from_slice(&chunk[..read]);
        if let Some(position) = find_header_end(&request) {
            break Some(position);
        }
        if request.len() > 64 * 1024 {
            break None;
        }
    };
    let Some(header_end) = header_end else {
        return write_response(
            &mut stream,
            "400 Bad Request",
            "text/plain; charset=utf-8",
            b"Bad request",
            false,
        );
    };
    let head = String::from_utf8_lossy(&request[..header_end]);
    let mut lines = head.lines();
    let Some(first) = lines.next() else {
        return write_response(
            &mut stream,
            "400 Bad Request",
            "text/plain; charset=utf-8",
            b"Bad request",
            false,
        );
    };
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");
    if method != "GET" && method != "HEAD" {
        return write_response(
            &mut stream,
            "405 Method Not Allowed",
            "text/plain; charset=utf-8",
            b"Method not allowed",
            false,
        );
    }
    let raw_path = target.split(['?', '#']).next().unwrap_or("/");
    let Some(decoded) = percent_decode(raw_path) else {
        return write_response(
            &mut stream,
            "400 Bad Request",
            "text/plain; charset=utf-8",
            b"Bad path",
            false,
        );
    };
    let trimmed = decoded.trim_start_matches('/');
    let mut relative = if trimmed.is_empty() {
        PathBuf::from("index.html")
    } else {
        PathBuf::from(trimmed)
    };
    if relative.components().any(|component| {
        matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return write_response(
            &mut stream,
            "403 Forbidden",
            "text/plain; charset=utf-8",
            b"Forbidden",
            false,
        );
    }
    let mut target_path = root.join(&relative);
    if target_path.is_dir() {
        relative.push("index.html");
        target_path = root.join(&relative);
    }
    let Ok(canonical) = target_path.canonicalize() else {
        return write_response(
            &mut stream,
            "404 Not Found",
            "text/plain; charset=utf-8",
            b"Not found",
            false,
        );
    };
    if !canonical.starts_with(root) || !canonical.is_file() {
        return write_response(
            &mut stream,
            "403 Forbidden",
            "text/plain; charset=utf-8",
            b"Forbidden",
            false,
        );
    }
    let metadata = std::fs::metadata(&canonical)?;
    if metadata.len() > MAX_SERVED_BYTES {
        return write_response(
            &mut stream,
            "413 Payload Too Large",
            "text/plain; charset=utf-8",
            b"File too large",
            false,
        );
    }
    let mut bytes = std::fs::read(&canonical)?;
    let mime = mime_type(&canonical);
    if mime.starts_with("text/html") {
        let html = String::from_utf8_lossy(&bytes).into_owned();
        bytes = inject_preview_script(&html).into_bytes();
    }
    write_response(&mut stream, "200 OK", mime, &bytes, method == "HEAD")
}

fn write_response(
    stream: &mut TcpStream,
    status: &str,
    mime: &str,
    body: &[u8],
    head_only: bool,
) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    if !head_only {
        stream.write_all(body)?;
    }
    stream.flush()
}

fn file_kind(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("html") | Some("htm") => "html",
        Some("css") => "css",
        Some("js") | Some("mjs") => "script",
        Some("form") => "form",
        Some("json") => "json",
        Some("md") | Some("txt") => "text",
        Some("png") | Some("jpg") | Some("jpeg") | Some("svg") | Some("webp") | Some("gif") => {
            "image"
        }
        Some("glb") | Some("gltf") | Some("stl") | Some("obj") | Some("3mf") | Some("step") => {
            "model"
        }
        _ => "file",
    }
}

fn collect_files(root: &Path, directory: &Path, depth: usize, files: &mut Vec<VoiceCodeFile>) {
    if files.len() >= MAX_FILES_LISTED || depth > 5 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        if files.len() >= MAX_FILES_LISTED {
            return;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            if IGNORED_DIRS.contains(&name.as_str()) || name.starts_with('.') {
                continue;
            }
            collect_files(root, &path, depth + 1, files);
        } else if file_type.is_file() {
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            let Ok(relative) = path.strip_prefix(root) else {
                continue;
            };
            let modified_ms = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|duration| duration.as_millis() as u64)
                .unwrap_or(0);
            files.push(VoiceCodeFile {
                path: relative.to_string_lossy().replace('\\', "/"),
                bytes: metadata.len(),
                modified_ms,
                kind: file_kind(&path).to_owned(),
            });
        }
    }
}

fn preview_revision(root: &Path, files: &[VoiceCodeFile]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(root.to_string_lossy().as_bytes());
    for file in files {
        hasher.update(file.path.as_bytes());
        hasher.update(file.bytes.to_le_bytes());
        hasher.update(file.modified_ms.to_le_bytes());
        if file.bytes <= MAX_TEXT_BYTES
            && file.kind != "image"
            && file.kind != "model"
            && let Ok(bytes) = std::fs::read(root.join(&file.path))
        {
            hasher.update(&bytes);
        }
    }
    let digest = hasher.finalize();
    digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn find_form_file(root: &Path, files: &[VoiceCodeFile]) -> Option<(String, String)> {
    let preferred = files.iter().find(|file| file.path == "model.form");
    let fallback = || {
        files.iter().find(|file| {
            !file.path.contains('/') && file.path.to_ascii_lowercase().ends_with(".form")
        })
    };
    let chosen = preferred.or_else(fallback)?;
    let path = root.join(&chosen.path);
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() as u64 > MAX_TEXT_BYTES {
        return None;
    }
    Some((
        chosen.path.clone(),
        String::from_utf8_lossy(&bytes).into_owned(),
    ))
}

/// Start (or reuse) the loopback preview server for the project and return
/// everything the Voice Code playground needs.
pub fn preview_info(root: &Path) -> Result<VoiceCodePreview, String> {
    let root = root
        .canonicalize()
        .map_err(|error| format!("could not open the project folder: {error}"))?;
    let port = serve_root(&root)?;
    let mut files = Vec::new();
    collect_files(&root, &root, 0, &mut files);
    files.sort_by(|left, right| left.path.cmp(&right.path));
    let revision = preview_revision(&root, &files);
    let form = find_form_file(&root, &files);
    Ok(VoiceCodePreview {
        url: format!("http://127.0.0.1:{port}/"),
        revision,
        index_html: files.iter().any(|file| file.path == "index.html"),
        files,
        form_file: form.as_ref().map(|(name, _)| name.clone()),
        form_script: form.map(|(_, script)| script),
    })
}

fn safe_project_file(root: &Path, relative: &str) -> Result<(PathBuf, PathBuf), String> {
    let root = root
        .canonicalize()
        .map_err(|error| format!("could not open the project folder: {error}"))?;
    let relative_path = Path::new(relative);
    if relative_path.is_absolute()
        || relative_path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err("that path is outside the project".to_owned());
    }
    let target = root.join(relative_path);
    let canonical = target.canonicalize().map_err(|error| error.to_string())?;
    if !canonical.starts_with(&root) || !canonical.is_file() {
        return Err("that file is not part of the project".to_owned());
    }
    Ok((root, canonical))
}

pub fn read_project_file(root: &Path, relative: &str) -> Result<VoiceCodeFileContent, String> {
    let (_, canonical) = safe_project_file(root, relative)?;
    let metadata = std::fs::metadata(&canonical).map_err(|error| error.to_string())?;
    let bytes = std::fs::read(&canonical).map_err(|error| error.to_string())?;
    let truncated = metadata.len() > MAX_TEXT_BYTES;
    let content = if truncated {
        String::from_utf8_lossy(&bytes[..MAX_TEXT_BYTES as usize]).into_owned()
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    Ok(VoiceCodeFileContent {
        path: relative.replace('\\', "/"),
        content,
        bytes: metadata.len(),
        truncated,
    })
}

pub fn write_form_script(root: &Path, script: &str) -> Result<VoiceCodePreview, String> {
    let root = root
        .canonicalize()
        .map_err(|error| format!("could not open the project folder: {error}"))?;
    let path = root.join("model.form");
    let temporary = root.join(format!("model.form.tmp-{}", std::process::id()));
    std::fs::write(&temporary, script.as_bytes()).map_err(|error| error.to_string())?;
    std::fs::rename(&temporary, &path).map_err(|error| error.to_string())?;
    preview_info(&root)
}

fn project_key(root: &Path) -> String {
    let digest = Sha256::digest(root.to_string_lossy().as_bytes());
    digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn snapshots_root(data_dir: &Path, root: &Path) -> Result<PathBuf, String> {
    let root = root
        .canonicalize()
        .map_err(|error| format!("could not open the project folder: {error}"))?;
    Ok(data_dir
        .join("voice-code")
        .join(project_key(&root))
        .join("snapshots"))
}

fn copy_snapshot_files(
    source: &Path,
    destination: &Path,
    depth: usize,
    copied: &mut usize,
) -> std::io::Result<()> {
    if *copied >= SNAPSHOT_MAX_FILES || depth > 5 {
        return Ok(());
    }
    for entry in std::fs::read_dir(source)?.flatten() {
        if *copied >= SNAPSHOT_MAX_FILES {
            return Ok(());
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            if IGNORED_DIRS.contains(&name.as_str()) || name.starts_with('.') {
                continue;
            }
            copy_snapshot_files(&path, &destination.join(&name), depth + 1, copied)?;
        } else if file_type.is_file() {
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.len() > SNAPSHOT_MAX_FILE_BYTES {
                continue;
            }
            std::fs::create_dir_all(destination)?;
            std::fs::copy(&path, destination.join(&name))?;
            *copied += 1;
        }
    }
    Ok(())
}

pub fn snapshots(data_dir: &Path, root: &Path) -> Vec<VoiceCodeSnapshot> {
    let Ok(directory) = snapshots_root(data_dir, root) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&directory) else {
        return Vec::new();
    };
    let mut list = Vec::new();
    for entry in entries.flatten() {
        let manifest = entry.path().join("manifest.json");
        if let Ok(text) = std::fs::read_to_string(manifest)
            && let Ok(snapshot) = serde_json::from_str::<VoiceCodeSnapshot>(&text)
        {
            list.push(snapshot);
        }
    }
    list.sort_by(|left, right| {
        right
            .created_at_ms
            .cmp(&left.created_at_ms)
            .then_with(|| right.id.cmp(&left.id))
    });
    list
}

pub fn create_snapshot(
    data_dir: &Path,
    root: &Path,
    label: &str,
) -> Result<VoiceCodeSnapshot, String> {
    let root = root
        .canonicalize()
        .map_err(|error| format!("could not open the project folder: {error}"))?;
    let directory = snapshots_root(data_dir, &root)?;
    std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let created_at_ms = unix_ms();
    let mut id = format!("{created_at_ms:013}");
    let mut suffix = 1;
    while directory.join(&id).exists() {
        id = format!("{created_at_ms:013}-{suffix}");
        suffix += 1;
    }
    let target = directory.join(&id);
    let files_dir = target.join("files");
    std::fs::create_dir_all(&files_dir).map_err(|error| error.to_string())?;
    let mut copied = 0;
    copy_snapshot_files(&root, &files_dir, 0, &mut copied).map_err(|error| error.to_string())?;
    let label = label.trim().chars().take(180).collect::<String>();
    let snapshot = VoiceCodeSnapshot {
        id: id.clone(),
        label,
        created_at_ms,
        files: copied,
    };
    std::fs::write(
        target.join("manifest.json"),
        serde_json::to_string_pretty(&snapshot).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;
    // Keep only the newest snapshots.
    let mut existing = snapshots(data_dir, &root);
    if existing.len() > SNAPSHOT_KEEP {
        for old in existing.split_off(SNAPSHOT_KEEP) {
            let _ = std::fs::remove_dir_all(directory.join(&old.id));
        }
    }
    Ok(snapshot)
}

pub fn restore_snapshot(
    data_dir: &Path,
    root: &Path,
    id: &str,
) -> Result<VoiceCodeSnapshot, String> {
    if id.is_empty()
        || !id
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '-')
    {
        return Err("invalid snapshot id".to_owned());
    }
    let root = root
        .canonicalize()
        .map_err(|error| format!("could not open the project folder: {error}"))?;
    let directory = snapshots_root(data_dir, &root)?;
    let snapshot_dir = directory.join(id);
    let manifest = std::fs::read_to_string(snapshot_dir.join("manifest.json"))
        .map_err(|error| format!("snapshot not found: {error}"))?;
    let snapshot: VoiceCodeSnapshot =
        serde_json::from_str(&manifest).map_err(|error| error.to_string())?;
    let files_dir = snapshot_dir.join("files");
    copy_restore_files(&files_dir, &root, 0)?;
    Ok(snapshot)
}

fn copy_restore_files(source: &Path, destination: &Path, depth: usize) -> Result<(), String> {
    if depth > 5 {
        return Ok(());
    }
    let entries = std::fs::read_dir(source).map_err(|error| error.to_string())?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let target = destination.join(&name);
        let file_type = entry.file_type().map_err(|error| error.to_string())?;
        if file_type.is_dir() {
            std::fs::create_dir_all(&target).map_err(|error| error.to_string())?;
            copy_restore_files(&path, &target, depth + 1)?;
        } else if file_type.is_file() {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            std::fs::copy(&path, &target).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

/// Instructions appended to the coding agent's system prompt in Voice Code Mode.
pub fn agent_hint() -> String {
    format!(
        "## Voice Code Mode\n\
You are building an app or 3D model inside Elucid Voice Code Mode. The user speaks short commands; make visible progress every turn.\n\
- Web app or website: create or edit files in the open project root. Always keep `index.html` working with no build step (inline CSS/JS or local styles.css and app.js, plus optional extra files). Use polished, modern, responsive design: clear hierarchy, good spacing, readable typography, coherent colors, subtle motion, accessible controls and real working functionality. Do not rely on external CDNs unless the user asks. Persist small state in localStorage or in memory.\n\
- 3D model or Blender-like object (mechanical part, product, sculpture, scene): create or update `model.form` in the project root with the Form language below. It renders live in the 3D tab and exports GLB/STL/OBJ/3MF/STEP/SVG/PNG. Prefer named parts for assemblies; keep helpers prefixed with `_`.\n\
- If the user asks for a website change, edit the web files even if a model.form exists; if they ask for a 3D change, edit model.form.\n\
- Keep replies to 1-2 short sentences: what changed and what to try next.\n\
- File writes inside this project are approved automatically; running commands still asks for approval.\n\n\
Form language reference:\n{}",
        crate::form::form_reference()
    )
}

use crate::engine::Engine;
use crate::error::EngineError;

impl Engine {
    /// Create a fresh project folder under `~/Elucid Projects` (or
    /// `ELUCID_PROJECTS_DIR`) and open it.
    pub async fn voice_code_new_project(
        &self,
        name: &str,
    ) -> Result<crate::ProjectSummary, EngineError> {
        let raw: String = name
            .trim()
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() {
                    character.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        let slug = raw
            .split('-')
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        let slug = if slug.is_empty() {
            "my-app".to_owned()
        } else {
            slug.chars().take(48).collect()
        };
        let base = std::env::var_os("ELUCID_PROJECTS_DIR")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .or_else(|| std::env::var_os("USERPROFILE"))
                    .map(|home| PathBuf::from(home).join("Elucid Projects"))
            })
            .ok_or_else(|| {
                EngineError::Io(std::io::Error::other("could not find the home folder"))
            })?;
        std::fs::create_dir_all(&base)?;
        let mut path = base.join(&slug);
        let mut suffix = 2;
        while path.exists() {
            path = base.join(format!("{slug}-{suffix}"));
            suffix += 1;
        }
        std::fs::create_dir(&path)?;
        self.open_project(&path).await
    }

    pub fn data_dir(&self) -> &Path {
        &self.inner.data_dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn http_get(port: u16, path: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .write_all(
                format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    #[test]
    fn preview_server_serves_html_with_bridge_and_blocks_traversal() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("index.html"),
            "<html><body><h1>Hello</h1></body></html>",
        )
        .unwrap();
        std::fs::write(dir.path().join("app.js"), "console.log('ok')").unwrap();
        let secret = dir.path().parent().unwrap().join("outside-secret.txt");
        std::fs::write(&secret, "SECRET").unwrap();
        let info = preview_info(dir.path()).unwrap();
        assert!(info.index_html);
        assert!(info.files.iter().any(|file| file.path == "app.js"));
        let port = url_port(&info.url);
        let page = http_get(port, "/?v=1");
        assert!(page.starts_with("HTTP/1.1 200 OK"));
        assert!(page.contains("Hello"));
        assert!(page.contains("elucid-preview"));
        let script = http_get(port, "/app.js");
        assert!(script.contains("text/javascript") && script.contains("console.log"));
        let outside = http_get(port, "/../outside-secret.txt");
        assert!(outside.starts_with("HTTP/1.1 403") || outside.starts_with("HTTP/1.1 404"));
        assert!(!outside.contains("SECRET"));
        let _ = std::fs::remove_file(secret);
    }

    fn url_port(url: &str) -> u16 {
        url.trim_start_matches("http://127.0.0.1:")
            .trim_end_matches('/')
            .parse()
            .unwrap()
    }

    #[test]
    fn revision_changes_when_files_change_and_form_scripts_are_found() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("model.form"), "box(1, 1, 1)").unwrap();
        let first = preview_info(dir.path()).unwrap();
        assert_eq!(first.form_file.as_deref(), Some("model.form"));
        assert_eq!(first.form_script.as_deref(), Some("box(1, 1, 1)"));
        std::fs::write(dir.path().join("model.form"), "box(2, 2, 2)").unwrap();
        let second = preview_info(dir.path()).unwrap();
        assert_ne!(first.revision, second.revision);
        assert_eq!(second.form_script.as_deref(), Some("box(2, 2, 2)"));
    }

    #[test]
    fn snapshots_restore_project_files() {
        let project = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        std::fs::write(project.path().join("index.html"), "first").unwrap();
        let snapshot = create_snapshot(data.path(), project.path(), "first version").unwrap();
        assert_eq!(snapshot.files, 1);
        std::fs::write(project.path().join("index.html"), "second").unwrap();
        let listed = snapshots(data.path(), project.path());
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].label, "first version");
        restore_snapshot(data.path(), project.path(), &snapshot.id).unwrap();
        assert_eq!(
            std::fs::read_to_string(project.path().join("index.html")).unwrap(),
            "first"
        );
        assert!(restore_snapshot(data.path(), project.path(), "../bad").is_err());
    }

    #[test]
    fn the_coding_hint_mentions_voice_code_and_form_without_the_old_brand() {
        let hint = agent_hint();
        assert!(hint.contains("Voice Code Mode") && hint.contains("model.form"));
        assert!(hint.contains("box("));
        assert!(!hint.to_ascii_lowercase().contains("sculta"));
    }
}
