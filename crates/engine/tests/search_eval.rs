use engine::{Engine, IndexRunState, SearchMode, SearchRequest, SearchResponse, SearchResult};
use engine_search::ModelAssetState;
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tempfile::tempdir;

#[derive(Debug, Deserialize)]
struct EvalSet {
    cases: Vec<EvalCase>,
}

#[derive(Debug, Clone, Deserialize)]
struct EvalCase {
    id: String,
    kind: String,
    mode: String,
    query: String,
    expected: Vec<Expected>,
}

#[derive(Debug, Clone, Deserialize)]
struct Expected {
    path: String,
    symbol: Option<String>,
    grade: u8,
}

struct CaseResult {
    case: EvalCase,
    response: SearchResponse,
    ndcg: f64,
}

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/search-eval/project")
        .canonicalize()
        .expect("search-eval fixture project")
}

fn load_cases() -> Vec<EvalCase> {
    let raw = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/search-eval/retrieval.json"),
    )
    .expect("read retrieval.json");
    serde_json::from_str::<EvalSet>(&raw)
        .expect("valid retrieval.json")
        .cases
}

fn mode(case: &EvalCase) -> SearchMode {
    match case.mode.as_str() {
        "hybrid" => SearchMode::Hybrid,
        "literal" => SearchMode::Literal,
        "regex" => SearchMode::Regex,
        other => panic!("unknown eval mode {other}"),
    }
}

async fn wait_for_index(engine: &Engine) -> engine::IndexStatus {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let status = engine.index_status();
        if status.state != IndexRunState::Running {
            return status;
        }
        if Instant::now() >= deadline {
            panic!("index did not finish: {status:?}");
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn search_case(engine: &Engine, case: &EvalCase) -> CaseResult {
    let response = engine
        .search(SearchRequest {
            query: case.query.clone(),
            mode: mode(case),
            limit: Some(10),
        })
        .await
        .unwrap_or_else(|error| panic!("search {} failed: {error}", case.id));
    let ndcg = if matches!(case.kind.as_str(), "natural_language" | "multi_hop") {
        case_ndcg(&response.results, case)
    } else {
        0.0
    };
    CaseResult {
        case: case.clone(),
        response,
        ndcg,
    }
}

async fn run_cases(engine: &Engine, cases: &[EvalCase]) -> Vec<CaseResult> {
    let mut results = Vec::with_capacity(cases.len());
    for case in cases {
        results.push(search_case(engine, case).await);
    }
    results
}

fn result_matches(result: &SearchResult, expected: &Expected) -> bool {
    if result.path != expected.path {
        return false;
    }
    match expected.symbol.as_deref() {
        Some(symbol) => {
            result.symbol.as_deref() == Some(symbol)
                || result.qualified_name.as_deref() == Some(symbol)
        }
        None => true,
    }
}

fn primary_grade(case: &EvalCase) -> u8 {
    case.expected
        .iter()
        .map(|expected| expected.grade)
        .max()
        .unwrap_or(0)
}

fn case_ndcg(results: &[SearchResult], case: &EvalCase) -> f64 {
    let mut ideal = case
        .expected
        .iter()
        .map(|expected| expected.grade as f64)
        .collect::<Vec<_>>();
    ideal.sort_by(|left, right| right.total_cmp(left));
    let idcg = ideal
        .iter()
        .enumerate()
        .map(|(index, grade)| grade / ((index + 2) as f64).log2())
        .sum::<f64>();
    if idcg == 0.0 {
        return 0.0;
    }
    // Expected entries are relevance units (path plus optional symbol). Several
    // chunks can match a path-only expectation, so count an expectation at most
    // once and let its best-ranked matching result carry the grade.
    let mut used = vec![false; case.expected.len()];
    let dcg = results
        .iter()
        .take(10)
        .enumerate()
        .map(|(index, result)| {
            let matching = case
                .expected
                .iter()
                .enumerate()
                .filter(|(expected_index, expected)| {
                    !used[*expected_index] && result_matches(result, expected)
                })
                .max_by_key(|(_, expected)| expected.grade);
            let grade = match matching {
                Some((expected_index, expected)) => {
                    used[expected_index] = true;
                    expected.grade as f64
                }
                None => 0.0,
            };
            grade / ((index + 2) as f64).log2()
        })
        .sum::<f64>();
    dcg / idcg
}

fn primary_rank(results: &[SearchResult], case: &EvalCase) -> Option<usize> {
    let grade = primary_grade(case);
    results
        .iter()
        .position(|result| {
            case.expected
                .iter()
                .any(|expected| expected.grade == grade && result_matches(result, expected))
        })
        .map(|index| index + 1)
}

fn mean_ndcg(results: &[CaseResult]) -> f64 {
    let scored = results
        .iter()
        .filter(|result| matches!(result.case.kind.as_str(), "natural_language" | "multi_hop"))
        .collect::<Vec<_>>();
    if scored.is_empty() {
        return 0.0;
    }
    scored.iter().map(|result| result.ndcg).sum::<f64>() / scored.len() as f64
}

fn assert_hybrid_cases(results: &[CaseResult]) {
    for result in results {
        let top = primary_rank(&result.response.results, &result.case);
        match result.case.kind.as_str() {
            "natural_language" | "multi_hop" => {
                assert!(
                    top.is_some_and(|rank| rank <= 3),
                    "{}: primary expected result rank {top:?} is not in top 3",
                    result.case.id
                );
            }
            "exact_identifier" | "literal" | "regex" => {
                assert_eq!(
                    top,
                    Some(1),
                    "{}: primary expected result rank {top:?} is not 1",
                    result.case.id
                );
            }
            "short_keyword" => {
                assert!(
                    !result.response.results.is_empty(),
                    "{}: short keyword returned no results",
                    result.case.id
                );
                assert!(
                    top.is_some_and(|rank| rank <= 5),
                    "{}: primary expected result rank {top:?} is not in top 5",
                    result.case.id
                );
            }
            "unknown_language" => {
                assert!(
                    top.is_some_and(|rank| rank <= 3),
                    "{}: unknown-language result rank {top:?} is not in top 3",
                    result.case.id
                );
            }
            other => panic!("unknown eval kind {other}"),
        }
    }
}

fn assert_no_mixed_project(results: &[CaseResult], fixture: &Path) {
    let fixture_text = fixture.to_string_lossy();
    for result in results {
        for hit in &result.response.results {
            assert!(
                !hit.path.starts_with('/')
                    && !hit.path.contains("..")
                    && !hit.path.contains(&fixture_text[..]),
                "{}: result path escaped the active project: {}",
                result.case.id,
                hit.path
            );
        }
    }
}

fn p95_ms(samples: &[u64]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let index = ((0.95 * sorted.len() as f64).ceil() as usize)
        .saturating_sub(1)
        .min(sorted.len() - 1);
    sorted[index] as f64
}

fn report_ndcg(label: &str, results: &[CaseResult]) -> f64 {
    let ndcg = mean_ndcg(results);
    println!("search-eval: {label} NDCG@10 = {ndcg:.4}");
    ndcg
}

fn assert_lexical_exact(results: &[CaseResult]) {
    for result in results {
        let top = primary_rank(&result.response.results, &result.case);
        if matches!(
            result.case.kind.as_str(),
            "exact_identifier" | "literal" | "regex" | "unknown_language"
        ) {
            assert_eq!(
                top,
                Some(1),
                "{}: lexical primary expected result rank {top:?} is not 1",
                result.case.id
            );
        }
    }
}

async fn bm25_engine(cases: &[EvalCase]) -> (Vec<CaseResult>, f64) {
    let dir = tempdir().unwrap();
    let engine = Engine::new(&dir.path().join("data")).unwrap();
    engine.open_project(&fixture_root()).await.unwrap();
    let status = wait_for_index(&engine).await;
    assert_eq!(status.state, IndexRunState::Ready);
    let results = run_cases(&engine, cases).await;
    let ndcg = report_ndcg("BM25-only", &results);
    for result in &results {
        if mode(&result.case) == SearchMode::Hybrid {
            assert!(
                !result.response.semantic_used,
                "{}: BM25-only engine claimed semantic coverage",
                result.case.id
            );
        }
    }
    let mut latencies = Vec::new();
    for _ in 0..3 {
        for case in cases {
            let response = engine
                .search(SearchRequest {
                    query: case.query.clone(),
                    mode: mode(case),
                    limit: Some(10),
                })
                .await
                .unwrap();
            latencies.push(response.took_ms);
        }
    }
    let p95 = p95_ms(&latencies);
    println!("search-eval: BM25-only p95 = {p95:.1} ms");
    if cfg!(debug_assertions) {
        println!("search-eval: debug profile; latency target enforced in release");
    } else {
        assert!(p95 <= 150.0, "BM25-only p95 {p95} ms exceeds 150 ms");
    }
    assert_lexical_exact(&results);
    (results, ndcg)
}

async fn other_project(engine: &Engine, fixture: &Path) -> Vec<CaseResult> {
    let dir = tempdir().unwrap();
    let root = dir.path().join("other");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("src/other.ts"),
        "export function unrelatedOtherProject() { return 1; }\n",
    )
    .unwrap();
    engine.open_project(&root).await.unwrap();
    assert_eq!(wait_for_index(engine).await.state, IndexRunState::Ready);
    let checkout = engine
        .search(SearchRequest {
            query: "checkoutCart".into(),
            mode: SearchMode::Literal,
            limit: None,
        })
        .await
        .unwrap();
    assert!(
        checkout.results.is_empty(),
        "stale project results leaked into the newly opened project"
    );
    let other = engine
        .search(SearchRequest {
            query: "unrelatedOtherProject".into(),
            mode: SearchMode::Literal,
            limit: None,
        })
        .await
        .unwrap();
    assert!(
        other
            .results
            .iter()
            .any(|result| result.path == "src/other.ts"),
        "the newly opened project is not searchable"
    );
    let _ = fixture;
    Vec::new()
}

#[tokio::test]
async fn bm25_baseline_is_lexical_without_a_model() {
    let cases = load_cases();
    let (results, ndcg) = bm25_engine(&cases).await;
    assert!(ndcg <= 1.0);
    assert!(
        results
            .iter()
            .filter(|result| result.case.kind == "short_keyword")
            .all(|result| !result.response.results.is_empty()),
        "short keyword queries collapsed without a model"
    );
}

#[tokio::test]
async fn search_eval_real_model_meets_quality_and_latency_thresholds() {
    let Some(model_dir) = std::env::var_os("ENGINE_EMBEDDING_MODEL_DIR") else {
        eprintln!(
            "skipping search evaluation: set ENGINE_EMBEDDING_MODEL_DIR to a verified model directory"
        );
        return;
    };
    let model_dir = PathBuf::from(model_dir);
    let cases = load_cases();
    let fixture = fixture_root();
    let dir = tempdir().unwrap();
    let engine = Engine::new(&dir.path().join("data")).unwrap();
    engine.open_project(&fixture).await.unwrap();
    assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);
    engine
        .use_search_model_directory(&model_dir)
        .await
        .expect("verified model directory");
    let status = engine
        .prepare_search_model()
        .await
        .expect("model preparation and embedding");
    assert!(status.model_loaded, "model should be loaded: {status:?}");
    assert!(status.chunks > 0, "fixture should produce search chunks");
    assert_eq!(
        status.embedded_chunks, status.chunks,
        "embedding coverage should be complete"
    );
    assert_eq!(status.model.state, ModelAssetState::Ready);
    assert_eq!(status.model.model.id, "google/embeddinggemma-2");
    println!(
        "search-eval: model={} version={}",
        status.model.model.id, status.model.model.version
    );

    let results = run_cases(&engine, &cases).await;
    assert_hybrid_cases(&results);
    assert_no_mixed_project(&results, &fixture);
    let hybrid_ndcg = report_ndcg("hybrid", &results);
    assert!(
        hybrid_ndcg >= 0.80,
        "hybrid NDCG@10 {hybrid_ndcg:.4} is below 0.80"
    );
    let (bm25_results, bm25_ndcg) = bm25_engine(&cases).await;
    assert!(
        hybrid_ndcg + 0.000_1 >= bm25_ndcg,
        "hybrid NDCG@10 {hybrid_ndcg:.4} regressed below BM25-only {bm25_ndcg:.4}"
    );
    for result in results
        .iter()
        .filter(|result| result.case.kind == "natural_language")
    {
        if result.response.semantic_used {
            break;
        }
    }
    for result in &bm25_results {
        if mode(&result.case) == SearchMode::Hybrid {
            assert!(!result.response.semantic_used);
        }
    }
    assert!(
        results
            .iter()
            .filter(|result| result.case.kind == "natural_language")
            .all(|result| result.response.semantic_used),
        "hybrid natural-language searches should use the model"
    );

    let mut hybrid_latencies = Vec::new();
    for _ in 0..3 {
        for case in cases
            .iter()
            .filter(|case| matches!(case.kind.as_str(), "natural_language" | "multi_hop"))
        {
            let response = engine
                .search(SearchRequest {
                    query: case.query.clone(),
                    mode: mode(case),
                    limit: Some(10),
                })
                .await
                .unwrap();
            hybrid_latencies.push(response.took_ms);
        }
    }
    let hybrid_p95 = p95_ms(&hybrid_latencies);
    println!("search-eval: hybrid p95 = {hybrid_p95:.1} ms");
    assert!(
        hybrid_p95 <= 500.0,
        "hybrid p95 {hybrid_p95} ms exceeds 500 ms"
    );

    other_project(&engine, &fixture).await;
}
