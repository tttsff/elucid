#![cfg(feature = "embeddinggemma")]

use engine_search::{
    MODEL_FILES, ModelAssetState, ModelAssetStatus, ModelFile, ModelFiles, SearchError,
    embedding_model_info, verify_model_directory,
};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tempfile::tempdir;

const FIRST_NAME: &str = "weights.bin";
const FIRST: &[u8] = b"hello embeddinggemma weights";
const SECOND_NAME: &str = "nested/tokenizer.json";
const SECOND: &[u8] = b"{\"version\":\"1.0\",\"kind\":\"test\"}";

const TEST_FILES: &[ModelFile] = &[
    ModelFile {
        path: FIRST_NAME,
        bytes: 28,
        sha256: "e1e52ba790b02aa43a5584fb2f78a7168eb2d6d77c9f7240468235ec63a301e7",
    },
    ModelFile {
        path: SECOND_NAME,
        bytes: 31,
        sha256: "24d6fd066d516cd1fdf0d84fcffb75c3477c67e8a2d4e96adeaba66e49d80a13",
    },
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    Corrupt,
    Truncate,
    Delay,
}

struct TestServer {
    address: SocketAddr,
    requests: Arc<AtomicUsize>,
    mode: Arc<Mutex<Mode>>,
    shutdown: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl TestServer {
    fn start(files: HashMap<String, Vec<u8>>, mode: Mode) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let requests = Arc::new(AtomicUsize::new(0));
        let mode = Arc::new(Mutex::new(mode));
        let shutdown = Arc::new(AtomicBool::new(false));
        let files = Arc::new(files);
        let requests_thread = Arc::clone(&requests);
        let mode_thread = Arc::clone(&mode);
        let shutdown_thread = Arc::clone(&shutdown);
        let thread = std::thread::spawn(move || {
            while !shutdown_thread.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        // macOS and the BSDs inherit O_NONBLOCK from the
                        // non-blocking listener; read the request blocking.
                        let _ = stream.set_nonblocking(false);
                        handle_request(stream, &files, &mode_thread, &requests_thread);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            address,
            requests,
            mode,
            shutdown,
            thread: Some(thread),
        }
    }

    fn base_url(&self) -> String {
        format!("http://{}", self.address)
    }

    fn requests(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }

    fn set_mode(&self, mode: Mode) {
        *self.mode.lock().unwrap() = mode;
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.address);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn handle_request(
    mut stream: TcpStream,
    files: &HashMap<String, Vec<u8>>,
    mode: &Mutex<Mode>,
    requests: &AtomicUsize,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut request = vec![0_u8; 8192];
    let read = stream.read(&mut request).unwrap_or(0);
    if read == 0 {
        return;
    }
    let request = String::from_utf8_lossy(&request[..read]);
    let path = request
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("/")
        .trim_start_matches('/')
        .to_owned();
    requests.fetch_add(1, Ordering::SeqCst);
    let Some(content) = files.get(&path) else {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };
    let mode = *mode.lock().unwrap();
    let mut content = content.clone();
    if mode == Mode::Corrupt
        && let Some(last) = content.last_mut()
    {
        *last ^= 1;
    }
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        content.len()
    );
    if stream.write_all(header.as_bytes()).is_err() {
        return;
    }
    match mode {
        Mode::Truncate => {
            if !content.is_empty() {
                content.pop();
            }
            let _ = stream.write_all(&content);
        }
        Mode::Delay => {
            let midpoint = content.len() / 2;
            let _ = stream.write_all(&content[..midpoint]);
            let _ = stream.flush();
            std::thread::sleep(Duration::from_millis(300));
            let _ = stream.write_all(&content[midpoint..]);
        }
        Mode::Normal | Mode::Corrupt => {
            let _ = stream.write_all(&content);
        }
    }
}

fn default_files() -> HashMap<String, Vec<u8>> {
    HashMap::from([
        (FIRST_NAME.to_owned(), FIRST.to_vec()),
        (SECOND_NAME.to_owned(), SECOND.to_vec()),
    ])
}

fn cache_files(server: &TestServer, cache: &Path) -> ModelFiles {
    ModelFiles::with_manifest(
        cache.to_path_buf(),
        server.base_url(),
        TEST_FILES,
        embedding_model_info(),
    )
}

fn write_manifest_files(root: &Path, corrupt_second: bool) {
    for (name, content) in [
        (FIRST_NAME, FIRST.to_vec()),
        (
            SECOND_NAME,
            if corrupt_second {
                let mut content = SECOND.to_vec();
                content[0] ^= 1;
                content
            } else {
                SECOND.to_vec()
            },
        ),
    ] {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
}

fn assert_manifest_dir(dir: &Path) {
    for (name, content) in [(FIRST_NAME, FIRST), (SECOND_NAME, SECOND)] {
        assert_eq!(fs::read(dir.join(name)).unwrap(), content);
    }
}

#[test]
fn downloads_verifies_ready_and_does_not_touch_network_again() {
    let server = TestServer::start(default_files(), Mode::Normal);
    let cache = tempdir().unwrap();
    let files = cache_files(&server, cache.path());
    let initial = files.status();
    assert_eq!(initial.state, ModelAssetState::Missing);
    assert_eq!(initial.bytes_downloaded, 0);
    assert_eq!(initial.total_bytes, 59);
    assert!(initial.directory.is_none());
    assert_eq!(initial.model.id, "google/embeddinggemma-2");

    let directory = files.ensure_ready().unwrap();
    let status = files.status();
    assert_eq!(directory, cache.path());
    assert_eq!(status.state, ModelAssetState::Ready);
    assert_eq!(status.bytes_downloaded, 59);
    assert_eq!(status.total_bytes, 59);
    assert_eq!(status.directory.as_deref(), Some(cache.path()));
    assert_eq!(files.current_directory(), Some(cache.path().to_path_buf()));
    assert_manifest_dir(cache.path());
    assert_eq!(server.requests(), 2);

    let requests = server.requests();
    assert_eq!(files.ensure_ready().unwrap(), cache.path());
    assert_eq!(
        server.requests(),
        requests,
        "verified files must not hit the network"
    );
}

#[test]
fn corrupt_bytes_fail_sha_and_leave_no_final_file() {
    let server = TestServer::start(default_files(), Mode::Corrupt);
    let cache = tempdir().unwrap();
    let files = cache_files(&server, cache.path());
    let error = files.ensure_ready().unwrap_err();
    assert!(matches!(error, SearchError::Embedding(_)), "{error:?}");
    assert!(
        error.to_string().to_lowercase().contains("sha256"),
        "{error}"
    );
    assert_eq!(files.status().state, ModelAssetState::Failed);
    assert!(files.status().directory.is_none());
    assert!(files.current_directory().is_none());
    assert!(!cache.path().join(FIRST_NAME).exists());
}

#[test]
fn truncated_download_retries_cleanly_without_a_partial_final_file() {
    let server = TestServer::start(default_files(), Mode::Truncate);
    let cache = tempdir().unwrap();
    let files = cache_files(&server, cache.path());
    let error = files.ensure_ready().unwrap_err();
    assert!(matches!(error, SearchError::Embedding(_)), "{error:?}");
    assert!(!cache.path().join(FIRST_NAME).exists());
    assert_eq!(files.status().state, ModelAssetState::Failed);

    server.set_mode(Mode::Normal);
    let directory = files.ensure_ready().unwrap();
    assert_eq!(directory, cache.path());
    assert_eq!(files.status().state, ModelAssetState::Ready);
    assert_manifest_dir(cache.path());
}

#[test]
fn use_directory_validates_and_invalid_paths_keep_the_previous_source() {
    let cache = tempdir().unwrap();
    let server = TestServer::start(default_files(), Mode::Normal);
    let files = cache_files(&server, cache.path());
    let valid = tempdir().unwrap();
    write_manifest_files(valid.path(), false);
    files.use_directory(valid.path()).unwrap();
    assert_eq!(files.current_directory(), Some(valid.path().to_path_buf()));
    assert_eq!(files.status().state, ModelAssetState::Ready);
    assert_eq!(files.ensure_ready().unwrap(), valid.path());
    assert_eq!(server.requests(), 0);

    let partial = tempdir().unwrap();
    write_manifest_files(partial.path(), false);
    fs::remove_file(partial.path().join(SECOND_NAME)).unwrap();
    let error = files.use_directory(partial.path()).unwrap_err();
    assert!(matches!(error, SearchError::Embedding(_)), "{error:?}");
    assert_eq!(
        files.current_directory(),
        Some(valid.path().to_path_buf()),
        "invalid local directory must not replace the previous source"
    );

    let corrupt = tempdir().unwrap();
    write_manifest_files(corrupt.path(), true);
    let error = files.use_directory(corrupt.path()).unwrap_err();
    assert!(matches!(error, SearchError::Embedding(_)), "{error:?}");
    assert!(
        error.to_string().to_lowercase().contains("sha256"),
        "{error}"
    );
    assert_eq!(files.current_directory(), Some(valid.path().to_path_buf()));

    let mut content = fs::read(valid.path().join(SECOND_NAME)).unwrap();
    content[0] ^= 1;
    fs::write(valid.path().join(SECOND_NAME), content).unwrap();
    let error = files.ensure_ready().unwrap_err();
    assert!(matches!(error, SearchError::Embedding(_)), "{error:?}");
    assert_eq!(files.status().state, ModelAssetState::Failed);
    assert!(files.current_directory().is_none());
    assert_eq!(
        server.requests(),
        0,
        "an invalid external directory must fail rather than fall back to download"
    );
}

#[test]
fn status_reports_progress_and_serializes_as_camel_case() {
    let content = vec![b'x'; 512 * 1024];
    let digest = Sha256::digest(&content)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let manifest: &'static [ModelFile] = Box::leak(Box::new([ModelFile {
        path: "big.bin",
        bytes: content.len() as u64,
        sha256: Box::leak(digest.into_boxed_str()),
    }]));
    let server = TestServer::start(
        HashMap::from([("big.bin".to_owned(), content)]),
        Mode::Delay,
    );
    let cache = tempdir().unwrap();
    let files = Arc::new(ModelFiles::with_manifest(
        cache.path().to_path_buf(),
        server.base_url(),
        manifest,
        embedding_model_info(),
    ));
    let worker = {
        let files = Arc::clone(&files);
        std::thread::spawn(move || files.ensure_ready())
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut saw_progress = false;
    while Instant::now() < deadline {
        let status = files.status();
        if status.state == ModelAssetState::Downloading
            && status.bytes_downloaded > 0
            && status.bytes_downloaded < status.total_bytes
        {
            saw_progress = true;
            break;
        }
        if worker.is_finished() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    worker.join().unwrap().unwrap();
    assert!(
        saw_progress,
        "expected an intermediate bytes_downloaded status"
    );
    let status = files.status();
    assert_eq!(status.state, ModelAssetState::Ready);
    assert_eq!(status.bytes_downloaded, status.total_bytes);
    let encoded = serde_json::to_value(&status).unwrap();
    for key in [
        "state",
        "bytesDownloaded",
        "totalBytes",
        "error",
        "directory",
        "model",
    ] {
        assert!(encoded.get(key).is_some(), "missing {key} in {encoded}");
    }
    assert_eq!(encoded["state"], "ready");
}

#[test]
fn adopt_cache_reports_missing_failed_and_does_not_probe_the_network() {
    let missing = tempdir().unwrap();
    let files = ModelFiles::new(missing.path().join("absent"));
    files.adopt_cache();
    assert_eq!(files.status().state, ModelAssetState::Missing);

    let cache = tempdir().unwrap();
    let files = ModelFiles::new(cache.path().to_path_buf());
    std::fs::write(cache.path().join("partial.bin"), b"not a model").unwrap();
    files.adopt_cache();
    let status = files.status();
    assert_eq!(status.state, ModelAssetState::Failed);
    assert!(status.error.is_some());
    assert_eq!(status.bytes_downloaded, 0);
}

#[test]
fn production_defaults_are_initialized_without_a_download_and_local_copy_verifies() {
    let cache = tempdir().unwrap();
    let files = ModelFiles::new(cache.path().to_path_buf());
    let status: ModelAssetStatus = files.status();
    assert_eq!(status.state, ModelAssetState::Missing);
    assert_eq!(
        status.total_bytes,
        MODEL_FILES.iter().map(|file| file.bytes).sum::<u64>()
    );
    assert_eq!(status.bytes_downloaded, 0);
    assert!(status.directory.is_none());
    assert_eq!(status.model, embedding_model_info());

    if let Some(local) = std::env::var_os("ENGINE_EMBEDDING_MODEL_DIR") {
        verify_model_directory(Path::new(&local)).unwrap();
    }
}

#[test]
fn model_asset_status_contract_uses_expected_wire_names() {
    let status = ModelAssetStatus {
        state: ModelAssetState::Failed,
        bytes_downloaded: 3,
        total_bytes: 9,
        error: Some("boom".into()),
        directory: None,
        model: embedding_model_info(),
    };
    let encoded = serde_json::to_value(&status).unwrap();
    assert_eq!(encoded["state"], "failed");
    assert_eq!(encoded["bytesDownloaded"], 3);
    assert_eq!(encoded["error"], "boom");
    assert!(encoded.get("model").is_some());
    let _: ModelAssetStatus = status;
}
