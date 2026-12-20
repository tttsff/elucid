use engine_search::{
    DEFAULT_SEARCH_LIMIT, EMBEDDING_DIMENSION, MAX_SEARCH_LIMIT, PROMPT_VERSION, QUERY_PREFIX,
    SearchMode, SearchRequest, SearchResponse, SearchResult, code_tokens, fts_query,
};

fn contains(tokens: &[String], expected: &str) -> bool {
    tokens.iter().any(|token| token == expected)
}

#[test]
fn code_tokens_split_identifiers_paths_and_unicode_but_keep_occurrences() {
    let camel = code_tokens("checkoutCart");
    assert!(contains(&camel, "checkoutcart"), "{camel:?}");
    assert!(contains(&camel, "checkout"), "{camel:?}");
    assert!(contains(&camel, "cart"), "{camel:?}");

    let upper_snake = code_tokens("ORDER_ITEM");
    assert!(contains(&upper_snake, "order_item"), "{upper_snake:?}");
    assert!(contains(&upper_snake, "order"), "{upper_snake:?}");
    assert!(contains(&upper_snake, "item"), "{upper_snake:?}");

    let kebab = code_tokens("order-service");
    assert!(contains(&kebab, "order-service"), "{kebab:?}");
    assert!(contains(&kebab, "service"), "{kebab:?}");

    let path = code_tokens("web/src/orders.ts");
    for part in ["web", "src", "orders", "ts"] {
        assert!(contains(&path, part), "{path:?}");
    }
    let swedish = code_tokens("kundvagnen åäö");
    assert!(contains(&swedish, "kundvagnen"), "{swedish:?}");
    assert!(contains(&swedish, "åäö"), "{swedish:?}");

    let repeated = code_tokens("cart cart");
    assert_eq!(
        repeated.iter().filter(|token| *token == "cart").count(),
        2,
        "{repeated:?}"
    );
}

#[test]
fn fts_query_quotes_terms_and_removes_swedish_and_english_stopwords() {
    assert_eq!(
        fts_query("fetch data from kundvagnen").as_deref(),
        Some("\"fetch\" OR \"data\" OR \"kundvagnen\"")
    );
    assert_eq!(
        fts_query("var hämtar jag data").as_deref(),
        Some("\"hämtar\" OR \"data\"")
    );
    assert_eq!(fts_query("the and of"), None);
    assert_eq!(fts_query("   "), None);
    assert_eq!(fts_query("\"orders\" OR *").as_deref(), Some("\"orders\""));
}

#[test]
fn search_modes_and_requests_use_the_public_wire_shape() {
    assert_eq!(
        serde_json::to_string(&SearchMode::Hybrid).unwrap(),
        "\"hybrid\""
    );
    assert_eq!(
        serde_json::to_string(&SearchMode::Literal).unwrap(),
        "\"literal\""
    );
    assert_eq!(
        serde_json::to_string(&SearchMode::Regex).unwrap(),
        "\"regex\""
    );
    let request: SearchRequest = serde_json::from_str(r#"{"query":"cart"}"#).unwrap();
    assert_eq!(request.query, "cart");
    assert_eq!(request.mode, SearchMode::Hybrid);
    assert_eq!(request.limit, None);
    assert_eq!(DEFAULT_SEARCH_LIMIT, 12);
    assert_eq!(MAX_SEARCH_LIMIT, 50);
    assert_eq!(EMBEDDING_DIMENSION, 256);
    assert_eq!(QUERY_PREFIX, "task: code retrieval | query: ");
    assert_eq!(PROMPT_VERSION, "embeddinggemma-code-retrieval-v1");
}

#[test]
fn search_dtos_serialize_with_camel_case_fields() {
    let result = SearchResult {
        chunk_id: "chunk-1".into(),
        path: "src/cart.ts".into(),
        language: Some("typescript".into()),
        kind: "function".into(),
        symbol: Some("checkoutCart".into()),
        qualified_name: Some("checkoutCart".into()),
        origin: Some("grammar".into()),
        confidence: Some("syntactic".into()),
        file_hash: None,
        start_line: 4,
        end_line: 9,
        title: "src/cart.ts · checkoutCart".into(),
        snippet: "export function checkoutCart() {}".into(),
        score: 0.5,
        matched_by: vec!["lexical".into()],
        lexical_score: Some(1.0),
        semantic_score: None,
        exact: false,
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["chunkId"], "chunk-1");
    assert_eq!(json["qualifiedName"], "checkoutCart");
    assert_eq!(json["startLine"], 4);
    assert_eq!(json["matchedBy"][0], "lexical");
    assert_eq!(json["lexicalScore"], 1.0);
    assert!(json.get("semanticScore").is_some());
    assert_eq!(json["exact"], false);

    let response = SearchResponse {
        query: "cart".into(),
        requested_mode: SearchMode::Hybrid,
        effective_mode: SearchMode::Hybrid,
        results: vec![result],
        total: 1,
        took_ms: 3,
        semantic_used: false,
        warnings: vec!["model missing".into()],
    };
    let json = serde_json::to_value(&response).unwrap();
    assert_eq!(json["requestedMode"], "hybrid");
    assert_eq!(json["effectiveMode"], "hybrid");
    assert_eq!(json["tookMs"], 3);
    assert_eq!(json["semanticUsed"], false);
}
