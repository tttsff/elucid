use engine_search::{
    ExactVectorIndex, LexicalCandidate, PassThroughReranker, Reranker, SearchChunk, SearchError,
    SearchMode, SearchResult, SemanticCandidate, VectorIndex, VectorRecord, exact_results,
    fuse_hybrid, resolve_mode,
};
use std::time::{Duration, Instant};

#[allow(clippy::too_many_arguments)]
fn chunk_meta(
    id: &str,
    path: &str,
    symbol: &str,
    body: &str,
    signature: &str,
    start_line: u32,
    end_line: u32,
    origin: &str,
    confidence: &str,
) -> SearchChunk {
    let title = format!("{path} · {symbol}");
    let document = format!(
        "Path: {path}\nLanguage: typescript\nKind: function\nSymbol: {symbol}\nSignature: {signature}\nDocumentation: none\nImports: none\nCallers: none\nCallees: none\nReferences: none\nTypes: none\n\n{body}"
    );
    SearchChunk {
        id: id.into(),
        path: path.into(),
        language: Some("typescript".into()),
        kind: "function".into(),
        symbol_name: Some(symbol.into()),
        qualified_name: Some(symbol.into()),
        origin: Some(origin.into()),
        confidence: Some(confidence.into()),
        start_line,
        end_line,
        title,
        body: body.into(),
        document,
        content_hash: format!("hash-{id}"),
        tokens: String::new(),
    }
}

fn chunk(id: &str, path: &str, symbol: &str, body: &str) -> SearchChunk {
    chunk_meta(
        id,
        path,
        symbol,
        body,
        &format!("function {symbol}()"),
        1,
        2,
        "grammar",
        "syntactic",
    )
}

fn lexical(chunk: &SearchChunk, score: f32) -> LexicalCandidate {
    LexicalCandidate {
        chunk: chunk.clone(),
        score,
    }
}

fn semantic(chunk: &SearchChunk, score: f32) -> SemanticCandidate {
    SemanticCandidate {
        chunk: chunk.clone(),
        score,
    }
}

fn ids(results: &[SearchResult]) -> Vec<&str> {
    results
        .iter()
        .map(|result| result.chunk_id.as_str())
        .collect()
}

#[test]
fn rrf_merges_ranks_groups_split_chunks_and_applies_limit() {
    let alpha1 = chunk(
        "alpha1",
        "src/alpha.ts",
        "alpha",
        "alpha body wanted snippet\ncart",
    );
    let alpha2 = chunk("alpha2", "src/alpha.ts", "alpha", "split chunk body cart");
    let beta = chunk("beta", "src/beta.ts", "beta", "beta body cart");
    let gamma = chunk("gamma", "src/gamma.ts", "gamma", "gamma body cart");

    let lexical_candidates = [
        lexical(&alpha1, 5.0),
        lexical(&beta, 4.0),
        lexical(&alpha2, 3.0),
    ];
    let semantic_candidates = [semantic(&gamma, 0.9), semantic(&alpha1, 0.8)];

    let results = fuse_hybrid("cart", &lexical_candidates, &semantic_candidates, 10);
    assert_eq!(ids(&results), vec!["alpha1", "gamma", "beta"]);
    let alpha = &results[0];
    assert_eq!(alpha.matched_by, vec!["lexical", "semantic"]);
    assert_eq!(alpha.lexical_score, Some(5.0));
    assert_eq!(alpha.semantic_score, Some(0.8));
    assert!(!alpha.exact);
    assert!(alpha.snippet.contains("wanted snippet"));
    let expected = 0.05 / 61.0 + 1.0 / 62.0;
    assert!((alpha.score - expected).abs() < 0.0001, "{}", alpha.score);
    assert_eq!(results[1].matched_by, vec!["semantic"]);
    assert_eq!(results[1].lexical_score, None);

    let limited = fuse_hybrid("cart", &lexical_candidates, &semantic_candidates, 2);
    assert_eq!(ids(&limited), vec!["alpha1", "gamma"]);

    let fallback = fuse_hybrid("cart", &lexical_candidates, &[], 10);
    assert_eq!(ids(&fallback), vec!["alpha1", "beta"]);
    assert!(
        fallback
            .iter()
            .all(|result| result.semantic_score.is_none() && result.matched_by == ["lexical"])
    );
    assert_eq!(
        ids(&fuse_hybrid(
            "cart",
            &lexical_candidates,
            &semantic_candidates,
            0
        )),
        Vec::<&str>::new()
    );
}

#[test]
fn symbol_path_signature_and_origin_boosts_reorder_near_ties() {
    let plain = chunk(
        "plain",
        "src/a.ts",
        "alpha",
        "export function alpha() { orders(); }",
    );

    let symbol = chunk(
        "symbol",
        "src/b.ts",
        "orders",
        "export function orders() {}",
    );
    let results = fuse_hybrid(
        "orders",
        &[lexical(&plain, 3.0), lexical(&symbol, 2.0)],
        &[],
        10,
    );
    assert_eq!(ids(&results)[0], "symbol");

    let path = chunk_meta(
        "path",
        "src/orders.ts",
        "beta",
        "export function beta() {}",
        "function beta()",
        1,
        2,
        "grammar",
        "syntactic",
    );
    let results = fuse_hybrid(
        "orders",
        &[lexical(&plain, 3.0), lexical(&path, 2.0)],
        &[],
        10,
    );
    assert_eq!(ids(&results)[0], "path");

    let signature = chunk_meta(
        "signature",
        "src/b.ts",
        "gamma",
        "export function gamma() {}",
        "function loadOrders()",
        1,
        2,
        "grammar",
        "syntactic",
    );
    let results = fuse_hybrid(
        "orders",
        &[lexical(&plain, 3.0), lexical(&signature, 2.0)],
        &[],
        10,
    );
    assert_eq!(ids(&results)[0], "signature");

    let resolved = chunk_meta(
        "resolved",
        "src/c.ts",
        "delta",
        "cart delta",
        "function delta()",
        1,
        2,
        "lsp",
        "resolved",
    );
    let results = fuse_hybrid(
        "cart",
        &[lexical(&plain, 3.0), lexical(&resolved, 2.0)],
        &[],
        10,
    );
    assert_eq!(ids(&results)[0], "resolved");
}

#[test]
fn zero_score_lexical_candidates_do_not_earn_rrf_credit() {
    let zero = chunk("zero", "src/zero.ts", "zero", "cart zero body");
    let semantic_hit = chunk(
        "semantic",
        "src/semantic.ts",
        "semantic",
        "cart semantic body",
    );
    let results = fuse_hybrid(
        "cart",
        &[lexical(&zero, 0.0)],
        &[semantic(&semantic_hit, 0.9)],
        10,
    );
    assert_eq!(ids(&results), vec!["semantic"]);
}

#[test]
fn long_query_token_overlap_does_not_override_a_strong_lexical_margin() {
    let plain = chunk("plain", "src/a.ts", "alpha", "orders are handled here");
    let boosted = chunk("boosted", "src/orders.ts", "orders", "orders");
    let results = fuse_hybrid(
        "where are the orders kept for the customer account today",
        &[lexical(&plain, 3.0), lexical(&boosted, 2.0)],
        &[],
        10,
    );
    assert_eq!(ids(&results)[0], "plain");
}

#[test]
fn resolve_mode_handles_quotes_regex_wrappers_and_rejects_empty_queries() {
    assert_eq!(
        resolve_mode("  cart  ", SearchMode::Hybrid).unwrap(),
        (SearchMode::Hybrid, "cart".to_owned())
    );
    assert_eq!(
        resolve_mode("\"Sends the cart\"", SearchMode::Hybrid).unwrap(),
        (SearchMode::Literal, "Sends the cart".to_owned())
    );
    assert_eq!(
        resolve_mode("/checkout.*/", SearchMode::Hybrid).unwrap(),
        (SearchMode::Regex, "checkout.*".to_owned())
    );
    assert_eq!(
        resolve_mode(" /checkout.*/ ", SearchMode::Regex).unwrap(),
        (SearchMode::Regex, "checkout.*".to_owned())
    );
    assert_eq!(
        resolve_mode(" \"Sends the cart\" ", SearchMode::Literal).unwrap(),
        (SearchMode::Literal, "Sends the cart".to_owned())
    );
    assert_eq!(
        resolve_mode("/foo/", SearchMode::Literal).unwrap(),
        (SearchMode::Literal, "/foo/".to_owned())
    );
    assert_eq!(
        resolve_mode("\"foo\"", SearchMode::Regex).unwrap(),
        (SearchMode::Regex, "\"foo\"".to_owned())
    );
    assert_eq!(
        resolve_mode("find /api/orders", SearchMode::Hybrid).unwrap(),
        (SearchMode::Hybrid, "find /api/orders".to_owned())
    );
    assert_eq!(
        resolve_mode("\"foo\" or bar", SearchMode::Hybrid).unwrap(),
        (SearchMode::Hybrid, "\"foo\" or bar".to_owned())
    );
    for query in ["", "   ", "\"\"", "/ /"] {
        assert!(
            matches!(
                resolve_mode(query, SearchMode::Hybrid),
                Err(SearchError::InvalidQuery(_))
            ),
            "query {query:?} should be empty"
        );
    }
}

#[test]
fn oversized_queries_are_invalid_with_a_clear_message() {
    let query = "a".repeat(engine_search::MAX_QUERY_CHARS + 1);
    let error = resolve_mode(&query, SearchMode::Hybrid).unwrap_err();
    assert!(matches!(error, SearchError::InvalidQuery(_)));
    assert!(error.to_string().contains("longer than"));
    assert!(
        resolve_mode(
            &"a".repeat(engine_search::MAX_QUERY_CHARS),
            SearchMode::Literal
        )
        .is_ok()
    );
}

#[test]
fn literal_search_is_case_sensitive_and_finds_identifier_path_and_phrase() {
    let checkout = chunk_meta(
        "checkout",
        "src/Checkout.ts",
        "checkoutCart",
        "export function checkoutCart() {\n  return \"Sends the cart\";\n}",
        "export function checkoutCart()",
        1,
        3,
        "grammar",
        "syntactic",
    );
    let theme = chunk(
        "theme",
        "src/theme.ts",
        "theme",
        "export const button = 'red';",
    );
    let chunks = [checkout.clone(), theme];

    let identifier = exact_results("checkoutCart", SearchMode::Literal, &chunks, 10).unwrap();
    assert_eq!(ids(&identifier), vec!["checkout"]);
    assert_eq!(identifier[0].matched_by, vec!["literal"]);
    assert!(identifier[0].exact);
    assert!(identifier[0].snippet.contains("checkoutCart"));
    assert_eq!(identifier[0].lexical_score, None);

    let path = exact_results("src/Checkout.ts", SearchMode::Literal, &chunks, 10).unwrap();
    assert_eq!(ids(&path), vec!["checkout"]);

    let phrase = exact_results("\"Sends the cart\"", SearchMode::Literal, &chunks, 10).unwrap();
    assert_eq!(ids(&phrase), vec!["checkout"]);
    assert!(phrase[0].snippet.contains("Sends the cart"));

    assert!(
        exact_results("sends the cart", SearchMode::Literal, &chunks, 10)
            .unwrap()
            .is_empty()
    );
    assert!(
        exact_results("SENDS THE CART", SearchMode::Literal, &chunks, 10)
            .unwrap()
            .is_empty()
    );
    assert!(
        exact_results("checkoutcart", SearchMode::Literal, &chunks, 10)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn regex_search_validates_is_linear_and_respects_flags() {
    let checkout = chunk(
        "checkout",
        "src/Checkout.ts",
        "checkoutCart",
        "export function checkoutCart() {\n  return \"Sends the cart\";\n}",
    );
    let theme = chunk(
        "theme",
        "src/theme.ts",
        "theme",
        "export const button = 'red';",
    );
    let chunks = [checkout, theme];

    let matched = exact_results("checkout[A-Za-z]+", SearchMode::Regex, &chunks, 10).unwrap();
    assert_eq!(ids(&matched), vec!["checkout"]);
    assert_eq!(matched[0].matched_by, vec!["regex"]);
    assert!(matched[0].exact);

    let insensitive = exact_results("(?i)sends the cart", SearchMode::Regex, &chunks, 10).unwrap();
    assert_eq!(ids(&insensitive), vec!["checkout"]);
    assert!(
        exact_results("SENDS THE CART", SearchMode::Regex, &chunks, 10)
            .unwrap()
            .is_empty()
    );

    let invalid = exact_results("(", SearchMode::Regex, &chunks, 10).unwrap_err();
    assert!(matches!(invalid, SearchError::InvalidRegex(_)));

    let long = format!("{}b", "a".repeat(120_000));
    let pathological = chunk("long", "src/long.ts", "long", &long);
    let started = Instant::now();
    let results = exact_results("(a+)+$", SearchMode::Regex, &[pathological], 10).unwrap();
    assert!(results.is_empty());
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "regex search took {:?}",
        started.elapsed()
    );
}

#[test]
fn exact_results_group_split_chunks_and_dedupe_identical_ranges() {
    let split1 = chunk_meta(
        "split1",
        "src/split.ts",
        "split",
        "cart one",
        "function split()",
        1,
        2,
        "grammar",
        "syntactic",
    );
    let split2 = chunk_meta(
        "split2",
        "src/split.ts",
        "split",
        "cart cart cart",
        "function split()",
        2,
        4,
        "grammar",
        "syntactic",
    );
    let duplicate_range_a = chunk_meta(
        "rangeA",
        "src/range.ts",
        "rangeA",
        "cart duplicate",
        "function rangeA()",
        5,
        6,
        "grammar",
        "syntactic",
    );
    let duplicate_range_b = chunk_meta(
        "rangeB",
        "src/range.ts",
        "rangeB",
        "cart cart duplicate",
        "function rangeB()",
        5,
        6,
        "grammar",
        "syntactic",
    );
    let chunks = [split1, split2, duplicate_range_a, duplicate_range_b];
    let results = exact_results("cart", SearchMode::Literal, &chunks, 10).unwrap();
    assert_eq!(ids(&results), vec!["split2", "rangeB"]);
    assert!(results[0].snippet.contains("cart cart cart"));
    assert_eq!(
        ids(&exact_results("cart", SearchMode::Literal, &chunks, 1).unwrap()),
        vec!["split2"]
    );
    assert!(results.iter().all(|result| result.exact));
}

#[test]
fn exact_vector_index_normalizes_scores_limits_and_checks_dimensions() {
    let records = vec![
        VectorRecord {
            chunk_id: "x".into(),
            vector: vec![2.0, 0.0, 0.0],
            content_hash: "hx".into(),
        },
        VectorRecord {
            chunk_id: "y".into(),
            vector: vec![1.0, 1.0, 0.0],
            content_hash: "hy".into(),
        },
        VectorRecord {
            chunk_id: "z".into(),
            vector: vec![-1.0, 0.0, 0.0],
            content_hash: "hz".into(),
        },
    ];
    fn assert_send<T: Send>() {}
    assert_send::<ExactVectorIndex>();
    let index: Box<dyn VectorIndex> = Box::new(ExactVectorIndex::new(records));
    let results = index.search(&[1.0, 0.0, 0.0], 10);
    assert_eq!(
        results
            .iter()
            .map(|(id, _)| id.as_str())
            .collect::<Vec<_>>(),
        vec!["x", "y", "z"]
    );
    assert!((results[0].1 - 1.0).abs() < 0.0001);
    assert!((results[1].1 - 0.707_106_77).abs() < 0.0001);
    assert!((results[2].1 + 1.0).abs() < 0.0001);
    assert_eq!(index.search(&[1.0, 0.0, 0.0], 2).len(), 2);
    assert!(index.search(&[1.0, 0.0], 10).is_empty());
    let empty = ExactVectorIndex::new(Vec::new());
    assert!(empty.search(&[1.0, 0.0, 0.0], 10).is_empty());
}

#[test]
fn reranker_interface_passes_results_through_in_0_1() {
    let result = SearchResult {
        chunk_id: "a".into(),
        path: "src/a.ts".into(),
        language: Some("typescript".into()),
        kind: "function".into(),
        symbol: Some("a".into()),
        qualified_name: Some("a".into()),
        origin: Some("grammar".into()),
        confidence: Some("syntactic".into()),
        file_hash: None,
        start_line: 1,
        end_line: 2,
        title: "src/a.ts · a".into(),
        snippet: "function a() {}".into(),
        score: 1.0,
        matched_by: vec!["lexical".into()],
        lexical_score: Some(1.0),
        semantic_score: None,
        exact: false,
    };
    let reranker = PassThroughReranker;
    assert_eq!(
        reranker.rerank("a", vec![result.clone()]),
        vec![result.clone()]
    );
    let expected = result.clone();
    let object: Box<dyn Reranker> = Box::new(PassThroughReranker);
    assert_eq!(object.rerank("a", vec![result]), vec![expected]);
}

#[test]
fn exact_results_require_an_exact_mode() {
    let error = exact_results("cart", SearchMode::Hybrid, &[], 10).unwrap_err();
    assert!(matches!(error, SearchError::InvalidQuery(_)));
}
