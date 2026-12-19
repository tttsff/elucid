use engine_search::{Embedder, EmbeddingGemma, ModelConfig};
use serde::Deserialize;
use std::path::Path;
use std::time::Instant;

#[derive(Debug, Deserialize)]
struct EvalSet {
    cases: Vec<EvalCase>,
}

#[derive(Debug, Deserialize)]
struct EvalCase {
    kind: String,
    query: String,
}

#[test]
fn warm_query_embedding_latency_is_measured_separately() {
    let Some(model_dir) = std::env::var_os("ENGINE_EMBEDDING_MODEL_DIR") else {
        eprintln!(
            "skipping query-embedding measurement: set ENGINE_EMBEDDING_MODEL_DIR to a verified model directory"
        );
        return;
    };
    let cases = serde_json::from_str::<EvalSet>(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/search-eval/retrieval.json"),
        )
        .expect("read retrieval.json"),
    )
    .expect("valid retrieval.json")
    .cases
    .into_iter()
    .filter(|case| matches!(case.kind.as_str(), "natural_language" | "multi_hop"))
    .collect::<Vec<_>>();

    let cold = Instant::now();
    let mut embedder =
        EmbeddingGemma::load(Path::new(&model_dir), ModelConfig::default()).expect("load model");
    let cold_load_ms = cold.elapsed().as_secs_f64() * 1000.0;
    embedder
        .embed_query("warm the query embedding")
        .expect("warmup query embedding");
    let mut latencies = Vec::new();
    for case in &cases {
        let started = Instant::now();
        embedder
            .embed_query(&case.query)
            .expect("warm query embedding");
        latencies.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    latencies.sort_by(f64::total_cmp);
    let index = ((0.95 * latencies.len() as f64).ceil() as usize).saturating_sub(1);
    let p95 = latencies.get(index).copied().unwrap_or(0.0);
    println!(
        "search-eval: query-embedding p95 = {p95:.1} ms over {} queries (cold load {cold_load_ms:.1} ms)",
        latencies.len()
    );
    assert!(p95 > 0.0);
}
