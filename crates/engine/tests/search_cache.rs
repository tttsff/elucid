//! Real-model cache restart check. Kept in its own integration-test process
//! because ONNX Runtime permits only one environment per process.

use engine::{Engine, IndexRunState, SearchMode, SearchRequest};
use engine_search::ModelAssetState;
use std::fs;
use std::path::{Path, PathBuf};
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
        "import { sendOrder } from \"./orders\";\n\nexport function checkoutCart() {\n  return sendOrder(getCart());\n}\n",
    );
    write(
        root,
        "web/src/orders.ts",
        "export function sendOrder(cart) {\n  return cart;\n}\n",
    );
}

async fn wait_for_index(engine: &Engine) -> engine::IndexStatus {
    let deadline = Instant::now() + Duration::from_secs(15);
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

#[tokio::test]
async fn a_verified_managed_cache_is_adopted_after_restart_without_prepare() {
    let Some(local) = std::env::var_os("ENGINE_EMBEDDING_MODEL_DIR") else {
        eprintln!(
            "skipping managed-cache restart test: set ENGINE_EMBEDDING_MODEL_DIR to a verified model directory"
        );
        return;
    };
    let local = PathBuf::from(local);
    assert!(local.is_dir(), "model directory is absent: {local:?}");
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    let data = dir.path().join("data");
    fixture(&root);
    let cache = data.join("models").join("embeddinggemma-2");
    for relative in [
        "onnx/model_quantized.onnx",
        "onnx/model_quantized.onnx_data",
        "tokenizer.json",
    ] {
        let target = cache.join(relative);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(local.join(relative), target).unwrap();
    }

    // First session: a previously downloaded managed cache is adopted at
    // construction without a download or inference. ONNX Runtime permits one
    // environment per process, so the inference session starts only after the
    // recreated Engine below (a real app restart is a fresh process).
    let engine = Engine::new(&data).unwrap();
    let status = engine.search_status().await.unwrap();
    assert_eq!(status.model.state, ModelAssetState::Ready);
    assert_eq!(status.model.directory.as_deref(), Some(cache.as_path()));
    assert_eq!(engine.search_model_dir(), Some(cache.clone()));
    drop(engine);

    let restarted = Engine::new(&data).unwrap();
    let status = restarted.search_status().await.unwrap();
    assert_eq!(status.model.state, ModelAssetState::Ready);
    assert_eq!(restarted.search_model_dir(), Some(cache));
    restarted.open_project(&root).await.unwrap();
    assert_eq!(wait_for_index(&restarted).await.state, IndexRunState::Ready);
    let status = restarted.prepare_search_model().await.unwrap();
    assert_eq!(status.embedded_chunks, status.chunks);
    let response = restarted
        .search(SearchRequest {
            query: "checkoutCart".into(),
            mode: SearchMode::Hybrid,
            limit: None,
        })
        .await
        .unwrap();
    assert!(response.semantic_used);
}
