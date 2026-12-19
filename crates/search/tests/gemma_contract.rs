#![cfg(feature = "embeddinggemma")]

use engine_search::{
    Embedder, EmbeddingGemma, EmbeddingInput, MODEL_FILES, ModelConfig, SearchError,
    format_document, format_query, verify_model_directory,
};
use std::fs;
use std::path::Path;
use tempfile::tempdir;

#[test]
fn query_and_document_prompts_match_the_model_contract() {
    assert_eq!(
        format_query("fetch the cart"),
        "task: code retrieval | query: fetch the cart"
    );
    assert_eq!(
        format_document(
            "web/src/cart.ts · checkoutCart",
            "export function checkoutCart() {}"
        ),
        "title: web/src/cart.ts · checkoutCart | text: export function checkoutCart() {}"
    );
}

#[test]
fn default_model_config_uses_bounded_threads_and_the_model_context() {
    let config = ModelConfig::default();
    assert_eq!(config.max_tokens, 8192);
    assert!((1..=4).contains(&config.intra_threads));
}

#[test]
fn manifest_has_no_fp16_artifact_and_pins_the_quantized_files() {
    assert_eq!(MODEL_FILES.len(), 3);
    let expected = [
        (
            "onnx/model_quantized.onnx",
            495_165_u64,
            "d06edd601f851c633a2519304cbeb8dc6170d7ceb61b436625c17fb9b6e74953",
        ),
        (
            "onnx/model_quantized.onnx_data",
            313_724_928_u64,
            "278a7ff1248c3618e4bd11a607fc54f7bdc7778854230f3956d3f86bd9db4f3b",
        ),
        (
            "tokenizer.json",
            32_170_510_u64,
            "4d777ef5bdc1aa36227abdfb77c3e49e7b9c892d16e1b6bda41c393504828be4",
        ),
    ];
    for (file, (path, bytes, sha256)) in MODEL_FILES.iter().zip(expected) {
        assert_eq!(file.path, path);
        assert_eq!(file.bytes, bytes);
        assert_eq!(file.sha256, sha256);
        assert!(!file.path.to_lowercase().contains("f16"));
        assert!(!file.path.to_lowercase().contains("fp16"));
    }
}

#[test]
fn verify_rejects_missing_wrong_size_and_wrong_hash_files() {
    let dir = tempdir().unwrap();
    let error = verify_model_directory(dir.path()).unwrap_err();
    assert!(matches!(error, SearchError::Embedding(_)), "{error:?}");

    let model = dir.path().join(MODEL_FILES[0].path);
    fs::create_dir_all(model.parent().unwrap()).unwrap();
    fs::write(&model, [0_u8; 1]).unwrap();
    let error = verify_model_directory(dir.path()).unwrap_err();
    assert!(matches!(error, SearchError::Embedding(_)), "{error:?}");
    assert!(error.to_string().contains("size"), "{error}");

    fs::write(&model, vec![0_u8; MODEL_FILES[0].bytes as usize]).unwrap();
    let error = verify_model_directory(dir.path()).unwrap_err();
    assert!(matches!(error, SearchError::Embedding(_)), "{error:?}");
    assert!(error.to_string().contains("sha256"), "{error}");
}

#[test]
fn inference_runtime_has_no_download_path_and_no_media_or_fp16_selection() {
    let runtime = include_str!("../src/gemma/runtime.rs");
    assert!(!runtime.contains("reqwest"));
    assert!(!runtime.contains("ureq"));
    assert!(!runtime.contains("http://"));
    assert!(!runtime.contains("https://"));
    assert!(!runtime.contains("ensure_ready"));
    assert!(!runtime.contains(".unwrap()"), "runtime must map errors");
    assert!(
        MODEL_FILES
            .iter()
            .all(|file| !file.path.to_lowercase().contains("f16"))
    );
}

#[test]
fn gated_real_model_embeds_relevant_code_better_than_unrelated_code() {
    let Some(directory) = std::env::var_os("ENGINE_EMBEDDING_MODEL_DIR") else {
        eprintln!(
            "skipping real EmbeddingGemma test: set ENGINE_EMBEDDING_MODEL_DIR to a verified model directory"
        );
        return;
    };
    verify_model_directory(Path::new(&directory)).expect("checked model directory verifies");
    let mut embedder =
        EmbeddingGemma::load(Path::new(&directory), ModelConfig::default()).expect("model loads");
    let info = embedder.info();
    assert_eq!(info.id, "google/embeddinggemma-2");
    assert_eq!(info.dimension, 256);
    assert_eq!(info.prompt_version, "embeddinggemma-code-retrieval-v1");
    assert!(
        info.version
            .contains("daa72c51243991dfcaf9f9137d2c573d8f7790c0")
    );
    assert!(!info.version.contains("fp16"));

    let query = "fetch the cart and send it to the order service";
    let query_vector = embedder.embed_query(query).expect("query embeds");
    let documents = embedder
        .embed_documents(&[
            EmbeddingInput {
                title: "web/src/cart.ts · checkoutCart",
                text: "export function checkoutCart() { return sendOrder(getCart()); }",
            },
            EmbeddingInput {
                title: "web/src/theme.ts · theme",
                text: "export const buttonColor = 'red';",
            },
        ])
        .expect("documents embed");
    for vector in std::iter::once(&query_vector).chain(documents.iter()) {
        assert_eq!(vector.len(), 256);
        assert!(vector.iter().all(|value| value.is_finite()));
        let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 0.001, "norm {norm}");
    }
    let relevant: f32 = query_vector
        .iter()
        .zip(&documents[0])
        .map(|(left, right)| left * right)
        .sum();
    let unrelated: f32 = query_vector
        .iter()
        .zip(&documents[1])
        .map(|(left, right)| left * right)
        .sum();
    assert!(
        relevant > unrelated,
        "relevant score {relevant} should beat unrelated {unrelated}"
    );

    let repeated = embedder.embed_query(query).expect("query embeds again");
    for (left, right) in query_vector.iter().zip(&repeated) {
        assert!((left - right).abs() < 0.000001);
    }
}
