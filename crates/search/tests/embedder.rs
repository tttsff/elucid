use engine_search::{
    EMBEDDING_DIMENSION, Embedder, EmbeddingInput, HashingEmbedder, PROMPT_VERSION,
};

fn norm(vector: &[f32]) -> f32 {
    vector.iter().map(|value| value * value).sum::<f32>().sqrt()
}

fn dot(left: &[f32], right: &[f32]) -> f32 {
    left.iter().zip(right).map(|(a, b)| a * b).sum()
}

#[test]
fn hashing_embedder_is_normalized_and_deterministic() {
    let mut first = HashingEmbedder::new();
    let info = first.info();
    assert_eq!(info.id, "hash-test");
    assert_eq!(info.dimension, EMBEDDING_DIMENSION);
    assert_eq!(info.prompt_version, PROMPT_VERSION);

    let query = first.embed_query("checkoutCart").unwrap();
    assert_eq!(query.len(), EMBEDDING_DIMENSION);
    assert!(
        norm(&query) > 0.999 && norm(&query) < 1.001,
        "{}",
        norm(&query)
    );
    assert!(query.iter().all(|value| value.is_finite()));

    let again = first.embed_query("checkoutCart").unwrap();
    assert_eq!(query, again);

    let mut second = HashingEmbedder::new();
    assert_eq!(query, second.embed_query("checkoutCart").unwrap());
}

#[test]
fn hashing_embedder_prefers_overlapping_document_tokens() {
    let mut embedder = HashingEmbedder::new();
    let query = embedder.embed_query("checkoutCart").unwrap();
    let documents = embedder
        .embed_documents(&[
            EmbeddingInput {
                title: "orders.ts",
                text: "export function checkoutCart() { return sendOrder(); }",
            },
            EmbeddingInput {
                title: "theme.css",
                text: ".primary { color: red; }",
            },
        ])
        .unwrap();
    assert_eq!(documents.len(), 2);
    assert!(documents.iter().all(|doc| doc.len() == EMBEDDING_DIMENSION));
    assert!(norm(&documents[0]) > 0.999);
    assert!(dot(&query, &documents[0]) > dot(&query, &documents[1]));

    let same = embedder
        .embed_documents(&[EmbeddingInput {
            title: "checkoutCart",
            text: "",
        }])
        .unwrap();
    assert_eq!(query, same[0]);
}
