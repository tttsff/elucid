use crate::tokens::{SearchError, query_terms};
use serde::{Deserialize, Serialize};

pub const EMBEDDING_DIMENSION: usize = 256;
pub const QUERY_PREFIX: &str = "task: code retrieval | query: ";
pub const PROMPT_VERSION: &str = "embeddinggemma-code-retrieval-v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddingModelInfo {
    pub id: String,
    pub version: String,
    pub dimension: usize,
    pub prompt_version: String,
    pub max_tokens: usize,
    pub source: String,
    pub license: String,
}

/// A stored vector plus the chunk content hash it was produced for. The hash
/// prevents a vector for an older content revision being used after a rebuild.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorRecord {
    pub chunk_id: String,
    pub vector: Vec<f32>,
    pub content_hash: String,
}

#[derive(Debug, Clone, Copy)]
pub struct EmbeddingInput<'a> {
    pub title: &'a str,
    pub text: &'a str,
}

/// The provider boundary for semantic search. Implementations return
/// L2-normalized vectors of `info().dimension` dimensions and never perform
/// network calls during inference.
pub trait Embedder: Send + Sync {
    fn info(&self) -> EmbeddingModelInfo;
    fn embed_query(&mut self, query: &str) -> Result<Vec<f32>, SearchError>;
    fn embed_documents(
        &mut self,
        documents: &[EmbeddingInput<'_>],
    ) -> Result<Vec<Vec<f32>>, SearchError>;
}

/// Deterministic, dependency-free reference embedder for contract tests and
/// BM25-only fallback tests. It is not a semantic model and must never be
/// selected as the product's default embedder.
pub struct HashingEmbedder {
    info: EmbeddingModelInfo,
}

impl HashingEmbedder {
    pub fn new() -> Self {
        Self {
            info: EmbeddingModelInfo {
                id: "hash-test".into(),
                version: "1".into(),
                dimension: EMBEDDING_DIMENSION,
                prompt_version: PROMPT_VERSION.into(),
                max_tokens: 8192,
                source: "engine-search hashing reference".into(),
                license: "test-only".into(),
            },
        }
    }
}

impl Default for HashingEmbedder {
    fn default() -> Self {
        Self::new()
    }
}

impl Embedder for HashingEmbedder {
    fn info(&self) -> EmbeddingModelInfo {
        self.info.clone()
    }

    fn embed_query(&mut self, query: &str) -> Result<Vec<f32>, SearchError> {
        Ok(hash_vector(&query_terms(query)))
    }

    fn embed_documents(
        &mut self,
        documents: &[EmbeddingInput<'_>],
    ) -> Result<Vec<Vec<f32>>, SearchError> {
        Ok(documents
            .iter()
            .map(|document| {
                let mut terms = query_terms(document.title);
                terms.extend(query_terms(document.text));
                hash_vector(&terms)
            })
            .collect())
    }
}

fn hash_vector(terms: &[String]) -> Vec<f32> {
    let mut vector = vec![0.0_f32; EMBEDDING_DIMENSION];
    for term in terms {
        let bucket = (fnv1a(term) % EMBEDDING_DIMENSION as u64) as usize;
        vector[bucket] += 1.0;
    }
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm > 0.0 {
        for value in &mut vector {
            *value /= norm;
        }
    }
    vector
}

fn fnv1a(value: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in value.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}
