use engine::{Engine, EngineError, IndexRunState};
use engine_search::{
    Embedder, EmbeddingInput, EmbeddingModelInfo, HashingEmbedder, ModelAssetState, SearchError,
    SearchMode, SearchRequest, SearchResponse,
};
use engine_store::Store;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tempfile::tempdir;

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, text).unwrap();
}

fn fixture(root: &Path) {
    write(
        root,
        "web/src/cart.ts",
        "import { sendOrder } from \"./orders\";\n\nexport function getCart() {\n  return loadCart();\n}\n\nexport function checkoutCart() {\n  return sendOrder(getCart());\n}\n",
    );
    write(
        root,
        "web/src/orders.ts",
        "export function sendOrder(cart) {\n  return cart;\n}\n",
    );
    write(
        root,
        "web/src/theme.ts",
        "export function theme() { return 'red'; }\n",
    );
    write(
        root,
        "notes/runbook.unknown",
        "Kundvagnen skickas till order-tjänsten.\n",
    );
}

async fn wait_for_index(engine: &Engine) -> engine::IndexStatus {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let status = engine.index_status();
        if status.state != IndexRunState::Running {
            return status;
        }
        if Instant::now() >= deadline {
            panic!("index did not finish before the deadline: {status:?}");
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn search(engine: &Engine, query: &str, mode: SearchMode) -> SearchResponse {
    engine
        .search(SearchRequest {
            query: query.into(),
            mode,
            limit: None,
        })
        .await
        .unwrap()
}

fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    let data = dir.path().join("data");
    fixture(&root);
    (dir, root, data)
}

struct CountingEmbedder {
    info: EmbeddingModelInfo,
    documents: Arc<AtomicUsize>,
    queries: Arc<AtomicUsize>,
}

impl CountingEmbedder {
    fn new() -> (Self, Arc<AtomicUsize>, Arc<AtomicUsize>) {
        let documents = Arc::new(AtomicUsize::new(0));
        let queries = Arc::new(AtomicUsize::new(0));
        (
            Self {
                info: HashingEmbedder::new().info(),
                documents: Arc::clone(&documents),
                queries: Arc::clone(&queries),
            },
            documents,
            queries,
        )
    }
}

impl Embedder for CountingEmbedder {
    fn info(&self) -> EmbeddingModelInfo {
        self.info.clone()
    }

    fn embed_query(&mut self, query: &str) -> Result<Vec<f32>, SearchError> {
        self.queries.fetch_add(1, Ordering::SeqCst);
        HashingEmbedder::new().embed_query(query)
    }

    fn embed_documents(
        &mut self,
        documents: &[EmbeddingInput<'_>],
    ) -> Result<Vec<Vec<f32>>, SearchError> {
        self.documents.fetch_add(documents.len(), Ordering::SeqCst);
        HashingEmbedder::new().embed_documents(documents)
    }
}

struct FailingEmbedder {
    info: EmbeddingModelInfo,
}

impl FailingEmbedder {
    fn new() -> Self {
        Self {
            info: HashingEmbedder::new().info(),
        }
    }
}

impl Embedder for FailingEmbedder {
    fn info(&self) -> EmbeddingModelInfo {
        self.info.clone()
    }

    fn embed_query(&mut self, _query: &str) -> Result<Vec<f32>, SearchError> {
        Err(SearchError::Embedding("fail-query".into()))
    }

    fn embed_documents(
        &mut self,
        _documents: &[EmbeddingInput<'_>],
    ) -> Result<Vec<Vec<f32>>, SearchError> {
        Err(SearchError::Embedding("fail-documents".into()))
    }
}

struct Gate {
    entered: AtomicBool,
    released: AtomicBool,
    lock: Mutex<()>,
    condition: Condvar,
}

impl Gate {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            entered: AtomicBool::new(false),
            released: AtomicBool::new(false),
            lock: Mutex::new(()),
            condition: Condvar::new(),
        })
    }

    fn enter_and_wait(&self) {
        self.entered.store(true, Ordering::SeqCst);
        let mut guard = self.lock.lock().unwrap();
        while !self.released.load(Ordering::SeqCst) {
            guard = self.condition.wait(guard).unwrap();
        }
    }

    fn release(&self) {
        self.released.store(true, Ordering::SeqCst);
        self.condition.notify_all();
    }

    async fn wait_entered(&self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !self.entered.load(Ordering::SeqCst) {
            if Instant::now() >= deadline {
                panic!("embedder was never entered");
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

struct GatedEmbedder {
    info: EmbeddingModelInfo,
    gate: Arc<Gate>,
}

impl GatedEmbedder {
    fn new(gate: Arc<Gate>) -> Self {
        Self {
            info: HashingEmbedder::new().info(),
            gate,
        }
    }
}

impl Embedder for GatedEmbedder {
    fn info(&self) -> EmbeddingModelInfo {
        self.info.clone()
    }

    fn embed_query(&mut self, query: &str) -> Result<Vec<f32>, SearchError> {
        HashingEmbedder::new().embed_query(query)
    }

    fn embed_documents(
        &mut self,
        documents: &[EmbeddingInput<'_>],
    ) -> Result<Vec<Vec<f32>>, SearchError> {
        self.gate.enter_and_wait();
        HashingEmbedder::new().embed_documents(documents)
    }
}

#[tokio::test]
async fn injected_embedder_embeds_chunks_and_enables_semantic_hybrid() {
    let (_dir, root, data) = setup();
    let engine = Engine::new_with_embedder(&data, Arc::new(HashingEmbedder::new())).unwrap();
    engine.open_project(&root).await.unwrap();
    assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);
    let status = engine.prepare_search_model().await.unwrap();
    assert_eq!(status.model.state, ModelAssetState::Ready);
    assert_eq!(status.model.model.id, "hash-test");
    assert!(status.model_loaded);
    assert!(status.chunks > 0);
    assert_eq!(status.embedded_chunks, status.chunks);
    assert_eq!(status.embedding.embedded, status.chunks);
    assert_eq!(status.embedding.total, status.chunks);
    assert!(!status.embedding.running);
    assert!(status.embedding.error.is_none());
    assert_eq!(
        status.project_root.as_deref(),
        Some(root.canonicalize().unwrap().to_string_lossy().as_ref())
    );
    assert!(status.indexed);
    assert!(engine.search_model_dir().is_none());

    let response = search(&engine, "checkoutCart", SearchMode::Hybrid).await;
    assert!(response.semantic_used);
    assert!(!response.results.is_empty());
    assert!(
        response
            .results
            .iter()
            .any(|result| result.matched_by.iter().any(|kind| kind == "semantic"))
    );
}

#[tokio::test]
async fn bm25_only_engine_reports_missing_model_and_still_returns_lexical() {
    let (_dir, root, data) = setup();
    let engine = Engine::new(&data).unwrap();
    let status = engine.search_status().await.unwrap();
    assert!(status.project_root.is_none());
    assert_eq!(status.chunks, 0);
    assert_eq!(status.embedded_chunks, 0);
    assert_eq!(status.model.state, ModelAssetState::Missing);
    assert!(!status.model_loaded);
    assert!(engine.search_model_dir().is_none());

    engine.open_project(&root).await.unwrap();
    assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);
    let status = engine.search_status().await.unwrap();
    assert_eq!(status.model.state, ModelAssetState::Missing);
    assert!(!status.model_loaded);
    assert!(status.chunks > 0);
    assert_eq!(status.embedded_chunks, 0);
    assert!(status.embedding.error.is_none());

    let response = search(&engine, "checkoutCart", SearchMode::Hybrid).await;
    assert!(!response.semantic_used);
    assert!(!response.warnings.is_empty());
    assert!(!response.results.is_empty());
    assert!(
        engine
            .search(SearchRequest {
                query: "checkoutCart".into(),
                mode: SearchMode::Hybrid,
                limit: None,
            })
            .await
            .unwrap()
            .results
            .iter()
            .any(|result| result.matched_by.iter().any(|kind| kind == "lexical"))
    );
}

#[tokio::test]
async fn failing_embedder_records_error_and_keeps_bm25_results() {
    let (_dir, root, data) = setup();
    let engine = Engine::new_with_embedder(&data, Arc::new(FailingEmbedder::new())).unwrap();
    engine.open_project(&root).await.unwrap();
    assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);
    let status = engine.prepare_search_model().await.unwrap();
    assert!(status.model_loaded);
    assert!(status.embedding.error.is_some());
    assert!(
        status
            .embedding
            .error
            .as_deref()
            .unwrap()
            .contains("fail-documents")
    );
    assert!(!status.embedding.running);
    assert_eq!(status.embedded_chunks, 0);
    assert!(status.chunks > 0);

    let response = search(&engine, "checkoutCart", SearchMode::Hybrid).await;
    assert!(!response.semantic_used);
    assert!(!response.warnings.is_empty());
    assert!(!response.results.is_empty());
}

#[tokio::test]
async fn rebuild_embeds_only_new_theme_chunks() {
    let (_dir, root, data) = setup();
    let (embedder, documents, _queries) = CountingEmbedder::new();
    let engine = Engine::new_with_embedder(&data, Arc::new(embedder)).unwrap();
    engine.open_project(&root).await.unwrap();
    assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);
    let status = engine.prepare_search_model().await.unwrap();
    let initial_documents = documents.load(Ordering::SeqCst);
    assert_eq!(initial_documents, status.chunks);
    let initial_chunks = Store::open(&data)
        .unwrap()
        .load_search_chunks(&root.canonicalize().unwrap())
        .unwrap();
    let initial_cart = initial_chunks
        .iter()
        .filter(|chunk| chunk.path == "web/src/cart.ts")
        .map(|chunk| chunk.id.clone())
        .collect::<Vec<_>>();

    engine.rebuild_index().await.unwrap();
    assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);
    let status = engine.prepare_search_model().await.unwrap();
    assert_eq!(documents.load(Ordering::SeqCst), initial_documents);
    assert_eq!(status.embedded_chunks, status.chunks);

    write(
        &root,
        "web/src/theme.ts",
        "export function theme() { return 'blue'; }\nexport function extraTheme() { return 'green'; }\n",
    );
    engine.rebuild_index().await.unwrap();
    assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);
    let status = engine.prepare_search_model().await.unwrap();
    let store = Store::open(&data).unwrap();
    let chunks = store
        .load_search_chunks(&root.canonicalize().unwrap())
        .unwrap();
    let theme_chunks = chunks
        .iter()
        .filter(|chunk| chunk.path == "web/src/theme.ts")
        .count();
    assert!(theme_chunks > 0);
    assert_eq!(
        documents.load(Ordering::SeqCst),
        initial_documents + theme_chunks
    );
    let cart_after = chunks
        .iter()
        .filter(|chunk| chunk.path == "web/src/cart.ts")
        .map(|chunk| chunk.id.clone())
        .collect::<Vec<_>>();
    assert_eq!(initial_cart, cart_after);
    let embedded = status.embedded_chunks;
    assert_eq!(embedded, status.chunks);
}

#[tokio::test]
async fn search_during_embedding_returns_lexical_and_non_final_coverage() {
    let (_dir, root, data) = setup();
    let gate = Gate::new();
    let engine =
        Engine::new_with_embedder(&data, Arc::new(GatedEmbedder::new(Arc::clone(&gate)))).unwrap();
    engine.open_project(&root).await.unwrap();
    assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);
    gate.wait_entered().await;
    let status = engine.search_status().await.unwrap();
    assert!(status.embedding.running);
    assert!(status.chunks > 0);
    assert!(status.embedded_chunks < status.chunks);
    assert!(status.model_loaded);

    let response = search(&engine, "checkoutCart", SearchMode::Hybrid).await;
    assert!(!response.semantic_used);
    assert!(!response.warnings.is_empty());
    assert!(!response.results.is_empty());

    gate.release();
    let status = engine.prepare_search_model().await.unwrap();
    assert_eq!(status.embedded_chunks, status.chunks);
    assert!(!status.embedding.running);
}

#[tokio::test]
async fn project_switch_does_not_store_old_project_vectors_and_delete_clears() {
    let dir = tempdir().unwrap();
    let root_a = dir.path().join("project-a");
    let root_b = dir.path().join("project-b");
    let data = dir.path().join("data");
    write(
        &root_a,
        "web/src/a.ts",
        "export function oldProjectFunction() { return 1; }\n",
    );
    write(
        &root_b,
        "web/src/b.ts",
        "export function newProjectFunction() { return 2; }\n",
    );
    let gate = Gate::new();
    let info = HashingEmbedder::new().info();
    let engine =
        Engine::new_with_embedder(&data, Arc::new(GatedEmbedder::new(Arc::clone(&gate)))).unwrap();
    engine.open_project(&root_a).await.unwrap();
    assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);
    gate.wait_entered().await;

    engine.open_project(&root_b).await.unwrap();
    assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);
    gate.release();
    let status = engine.prepare_search_model().await.unwrap();
    assert_eq!(
        status.project_root.as_deref(),
        Some(root_b.canonicalize().unwrap().to_string_lossy().as_ref())
    );
    assert_eq!(status.embedded_chunks, status.chunks);
    let store = Store::open(&data).unwrap();
    assert!(
        store
            .load_search_vectors(&root_a.canonicalize().unwrap(), &info)
            .unwrap()
            .is_empty()
    );
    assert!(
        !store
            .load_search_vectors(&root_b.canonicalize().unwrap(), &info)
            .unwrap()
            .is_empty()
    );

    engine.delete_index().await.unwrap();
    let status = engine.search_status().await.unwrap();
    assert_eq!(status.chunks, 0);
    assert_eq!(status.embedded_chunks, 0);
    assert!(
        store
            .load_search_chunks(&root_b.canonicalize().unwrap())
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn use_search_model_directory_persists_and_loads_the_real_model() {
    let Some(local) = std::env::var_os("ENGINE_EMBEDDING_MODEL_DIR") else {
        eprintln!(
            "skipping local model directory test: set ENGINE_EMBEDDING_MODEL_DIR to a verified model directory"
        );
        return;
    };
    let local = PathBuf::from(local);
    assert!(
        local.is_dir(),
        "ENGINE_EMBEDDING_MODEL_DIR is not a directory: {local:?}"
    );
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    let data = dir.path().join("data");
    fixture(&root);
    let engine = Engine::new(&data).unwrap();
    assert!(engine.search_model_dir().is_none());
    let partial = tempdir().unwrap();
    let error = engine
        .use_search_model_directory(partial.path())
        .await
        .unwrap_err();
    assert!(matches!(error, EngineError::Search(_)), "{error:?}");
    assert!(engine.search_model_dir().is_none());

    let status = engine.use_search_model_directory(&local).await.unwrap();
    assert_eq!(status.model.state, ModelAssetState::Ready);
    assert_eq!(status.model.model.id, "google/embeddinggemma-2");
    assert_eq!(engine.search_model_dir(), Some(local.clone()));
    drop(engine);

    let engine = Engine::new(&data).unwrap();
    assert_eq!(engine.search_model_dir(), Some(local.clone()));
    engine.open_project(&root).await.unwrap();
    assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);
    let status = engine.prepare_search_model().await.unwrap();
    assert!(status.model_loaded);
    assert!(status.chunks > 0);
    assert_eq!(status.embedded_chunks, status.chunks);
    assert_eq!(status.model.model.id, "google/embeddinggemma-2");
    let response = search(&engine, "checkoutCart", SearchMode::Hybrid).await;
    assert!(response.semantic_used);
    assert!(!response.results.is_empty());
}

#[tokio::test]
async fn idle_unload_drops_model_and_next_search_reloads_it() {
    let (_dir, root, data) = setup();
    let engine = Engine::new_with_embedder(&data, Arc::new(HashingEmbedder::new())).unwrap();
    engine.set_search_idle_timeout(Duration::from_millis(80));
    engine.open_project(&root).await.unwrap();
    assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);
    let status = engine.prepare_search_model().await.unwrap();
    assert!(status.model_loaded);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let status = engine.search_status().await.unwrap();
    assert!(
        !status.model_loaded,
        "idle runtime should be unloaded: {status:?}"
    );

    let _ = search(&engine, "checkoutCart", SearchMode::Hybrid).await;
    let status = engine.search_status().await.unwrap();
    assert!(status.model_loaded, "next search should reload the model");
}
