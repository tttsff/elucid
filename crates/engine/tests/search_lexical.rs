use engine::{Engine, EngineError, IndexRunState};
use engine_search::{SearchMode, SearchRequest, SearchResponse};
use engine_store::Store;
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
        "import { sendOrder } from \"./orders\";\n\nexport function getCart() {\n  return loadCart();\n}\n\nexport function checkoutCart() {\n  return sendOrder(getCart());\n}\n",
    );
    write(
        root,
        "web/src/orders.ts",
        "export function sendOrder(cart) {\n  return cart;\n}\n",
    );
    write(
        root,
        "notes/runbook.unknown",
        "Kundvagnen skickas till order-tjänsten.\n",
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

fn setup() -> (tempfile::TempDir, PathBuf, PathBuf, Engine) {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    let data = dir.path().join("data");
    fixture(&root);
    let engine = Engine::new(&data).unwrap();
    (dir, root, data, engine)
}

#[test]
fn exact_literal_regex_and_unknown_text_search_work_without_a_model() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let (_dir, root, _data, engine) = setup();
        engine.open_project(&root).await.unwrap();
        assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);

        let literal = search(&engine, "checkoutCart", SearchMode::Literal).await;
        assert_eq!(literal.requested_mode, SearchMode::Literal);
        assert_eq!(literal.effective_mode, SearchMode::Literal);
        assert!(!literal.semantic_used);
        let result = literal
            .results
            .iter()
            .find(|result| result.path == "web/src/cart.ts")
            .expect("literal identifier result");
        assert_eq!(result.symbol.as_deref(), Some("checkoutCart"));
        assert_eq!(result.start_line, 7);
        assert!(result.exact);
        assert!(result.matched_by.iter().any(|kind| kind == "literal"));

        let regex = search(&engine, "checkout[A-Za-z]+", SearchMode::Regex).await;
        assert_eq!(regex.effective_mode, SearchMode::Regex);
        assert!(
            regex
                .results
                .iter()
                .any(|result| result.path == "web/src/cart.ts"
                    && result.symbol.as_deref() == Some("checkoutCart"))
        );

        let unknown = search(&engine, "Kundvagnen skickas", SearchMode::Literal).await;
        let unknown_result = unknown
            .results
            .iter()
            .find(|result| result.path == "notes/runbook.unknown")
            .expect("unknown-language file is searchable");
        assert_eq!(unknown_result.kind, "file");
        assert!(unknown_result.symbol.is_none());
    });
}

#[test]
fn search_results_carry_indexed_file_hashes() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let (_dir, root, _data, engine) = setup();
        engine.open_project(&root).await.unwrap();
        assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);

        let overview = engine.structure_overview().await.unwrap();
        let expected = overview
            .files
            .iter()
            .find(|file| file.path == "web/src/cart.ts")
            .and_then(|file| file.file_hash.clone())
            .expect("indexed file hash");
        assert_eq!(expected.len(), 64);

        let response = search(&engine, "checkoutCart", SearchMode::Literal).await;
        let result = response
            .results
            .iter()
            .find(|result| result.path == "web/src/cart.ts")
            .expect("literal result");
        assert_eq!(result.file_hash.as_deref(), Some(expected.as_str()));
    });
}

#[test]
fn empty_and_whitespace_only_files_are_searchable_in_all_modes() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let (_dir, root, _data, engine) = setup();
        write(&root, "web/src/empty.ts", "");
        write(&root, "web/src/blank.ts", "  \n\n");
        engine.open_project(&root).await.unwrap();
        assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);

        let empty = search(&engine, "empty.ts", SearchMode::Literal).await;
        let empty_result = empty
            .results
            .iter()
            .find(|result| result.path == "web/src/empty.ts")
            .expect("empty file is searchable by path");
        assert!(!empty_result.snippet.trim().is_empty());
        assert!(empty_result.exact);

        let blank = search(&engine, "blank.ts", SearchMode::Literal).await;
        let blank_result = blank
            .results
            .iter()
            .find(|result| result.path == "web/src/blank.ts")
            .expect("whitespace-only file is searchable by path");
        assert!(!blank_result.snippet.trim().is_empty());

        let regex = search(&engine, r"empty\.ts$", SearchMode::Regex).await;
        assert!(
            regex
                .results
                .iter()
                .any(|result| result.path == "web/src/empty.ts"),
            "empty file is searchable by regex"
        );

        let hybrid = search(&engine, "blank.ts", SearchMode::Hybrid).await;
        let hybrid_result = hybrid
            .results
            .iter()
            .find(|result| result.path == "web/src/blank.ts")
            .expect("empty file is searchable in hybrid fallback");
        assert!(!hybrid_result.snippet.trim().is_empty());
        assert!(!hybrid.warnings.is_empty());
    });
}

#[test]
fn oversized_queries_are_rejected_for_every_mode() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let (_dir, root, _data, engine) = setup();
        engine.open_project(&root).await.unwrap();
        assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);
        let query = "a".repeat(engine_search::MAX_QUERY_CHARS + 1);
        for mode in [SearchMode::Hybrid, SearchMode::Literal, SearchMode::Regex] {
            let error = engine
                .search(SearchRequest {
                    query: query.clone(),
                    mode,
                    limit: None,
                })
                .await
                .unwrap_err();
            assert!(
                matches!(error, EngineError::Search(_)),
                "mode {mode:?} returned {error:?}"
            );
            assert!(error.to_string().contains("longer than"));
        }
    });
}

#[test]
fn no_model_hybrid_is_lexical_with_an_honest_warning() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let (_dir, root, _data, engine) = setup();
        engine.open_project(&root).await.unwrap();
        assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);

        let response = search(&engine, "checkoutCart", SearchMode::Hybrid).await;
        assert_eq!(response.requested_mode, SearchMode::Hybrid);
        assert_eq!(response.effective_mode, SearchMode::Hybrid);
        assert!(!response.semantic_used);
        assert!(!response.warnings.is_empty());
        assert!(!response.results.is_empty());
        assert!(
            response
                .results
                .iter()
                .any(|result| result.symbol.as_deref() == Some("checkoutCart"))
        );
        assert!(
            response
                .results
                .iter()
                .all(|result| result.semantic_score.is_none())
        );
        assert!(
            response
                .results
                .iter()
                .any(|result| result.matched_by.iter().any(|kind| kind == "lexical"))
        );

        let short = search(&engine, "cart", SearchMode::Hybrid).await;
        assert!(!short.results.is_empty());
        assert!(
            short
                .results
                .iter()
                .all(|result| !result.snippet.is_empty())
        );
    });
}

#[tokio::test]
async fn rebuild_keeps_chunk_ids_and_changes_delete_replace_search_rows() {
    let (_dir, root, data, engine) = setup();
    engine.open_project(&root).await.unwrap();
    assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);

    let store = Store::open(&data).unwrap();
    let initial = store
        .load_search_chunks(&root.canonicalize().unwrap())
        .unwrap();
    let initial_ids = initial
        .iter()
        .map(|chunk| chunk.id.clone())
        .collect::<Vec<_>>();
    assert!(!initial_ids.is_empty());

    engine.rebuild_index().await.unwrap();
    assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);
    let rebuilt = store
        .load_search_chunks(&root.canonicalize().unwrap())
        .unwrap();
    assert_eq!(
        rebuilt
            .iter()
            .map(|chunk| chunk.id.clone())
            .collect::<Vec<_>>(),
        initial_ids
    );

    write(
        &root,
        "web/src/cart.ts",
        "export function completeCheckout() {\n  return 1;\n}\n",
    );
    engine.rebuild_index().await.unwrap();
    assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);
    assert!(
        search(&engine, "checkoutCart", SearchMode::Literal)
            .await
            .results
            .is_empty()
    );
    assert!(
        !search(&engine, "completeCheckout", SearchMode::Literal)
            .await
            .results
            .is_empty()
    );

    engine.delete_index().await.unwrap();
    assert!(
        search(&engine, "completeCheckout", SearchMode::Literal)
            .await
            .results
            .is_empty()
    );
    assert!(
        store
            .load_search_chunks(&root.canonicalize().unwrap())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn search_validation_limit_and_missing_project_are_explicit() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let (_dir, root, _data, engine) = setup();
        assert!(matches!(
            engine
                .search(SearchRequest {
                    query: "cart".into(),
                    mode: SearchMode::Hybrid,
                    limit: None,
                })
                .await,
            Err(EngineError::ProjectNotOpen)
        ));
        engine.open_project(&root).await.unwrap();
        assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);

        assert!(matches!(
            engine
                .search(SearchRequest {
                    query: "   ".into(),
                    mode: SearchMode::Literal,
                    limit: None,
                })
                .await,
            Err(EngineError::Search(_))
        ));
        assert!(matches!(
            engine
                .search(SearchRequest {
                    query: "(".into(),
                    mode: SearchMode::Regex,
                    limit: None,
                })
                .await,
            Err(EngineError::Search(_))
        ));

        let limited = engine
            .search(SearchRequest {
                query: "cart".into(),
                mode: SearchMode::Literal,
                limit: Some(1),
            })
            .await
            .unwrap();
        assert_eq!(limited.results.len(), 1);
        let clamped = engine
            .search(SearchRequest {
                query: "cart".into(),
                mode: SearchMode::Literal,
                limit: Some(500),
            })
            .await
            .unwrap();
        assert!(clamped.results.len() <= 50);
        let zero_limit = engine
            .search(SearchRequest {
                query: "cart".into(),
                mode: SearchMode::Literal,
                limit: Some(0),
            })
            .await
            .unwrap();
        assert!(zero_limit.results.is_empty());
        assert_eq!(zero_limit.total, 0);

        engine.delete_index().await.unwrap();
        let unindexed = search(&engine, "cart", SearchMode::Literal).await;
        assert!(unindexed.results.is_empty());
        assert_eq!(unindexed.total, 0);
    });
}
