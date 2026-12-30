//! On-device code search over Engine's Universal Code Model.

mod chunk;
mod embedder;
#[cfg(feature = "embeddinggemma")]
mod gemma;
mod retrieval;
mod tokens;

pub use chunk::{CHUNK_MAX_CHARS, CHUNK_OVERLAP_CHARS, SearchChunk, SearchFile, build_chunks};
pub use embedder::{
    EMBEDDING_DIMENSION, Embedder, EmbeddingInput, EmbeddingModelInfo, HashingEmbedder,
    PROMPT_VERSION, QUERY_PREFIX, VectorRecord,
};
#[cfg(feature = "embeddinggemma")]
pub use gemma::{
    EmbeddingGemma, MODEL_BASE_REPOSITORY, MODEL_BASE_REVISION, MODEL_FILES, MODEL_REPOSITORY,
    MODEL_REVISION, MODEL_VERSION, ModelAssetState, ModelAssetStatus, ModelConfig, ModelFile,
    ModelFiles, embedding_model_info, format_document, format_query, onnx_environment,
    verify_model_directory,
};
pub use retrieval::{
    ExactVectorIndex, LexicalCandidate, PassThroughReranker, Reranker, SemanticCandidate,
    VectorIndex, exact_results, fuse_hybrid, resolve_mode,
};
pub use tokens::{
    DEFAULT_SEARCH_LIMIT, DOCUMENT_PREFIX_VERSION, MAX_QUERY_CHARS, MAX_SEARCH_LIMIT, SearchError,
    code_tokens, fts_query,
};

use serde::{Deserialize, Serialize};

/// The requested retrieval path. Hybrid automatically recognizes quoted
/// literals and `/.../` regular-expression wrappers in the query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchMode {
    #[default]
    Hybrid,
    Literal,
    Regex,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchRequest {
    pub query: String,
    #[serde(default)]
    pub mode: SearchMode,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// One ranked code result. `matched_by` records the paths that contributed
/// (`lexical`, `semantic`, `literal`, `regex`) so the caller can display the
/// confidence signal rather than hiding it in a single score.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub chunk_id: String,
    pub path: String,
    pub language: Option<String>,
    pub kind: String,
    pub symbol: Option<String>,
    pub qualified_name: Option<String>,
    pub origin: Option<String>,
    pub confidence: Option<String>,
    pub file_hash: Option<String>,
    pub start_line: u32,
    pub end_line: u32,
    pub title: String,
    pub snippet: String,
    pub score: f32,
    pub matched_by: Vec<String>,
    pub lexical_score: Option<f32>,
    pub semantic_score: Option<f32>,
    pub exact: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub query: String,
    pub requested_mode: SearchMode,
    pub effective_mode: SearchMode,
    pub results: Vec<SearchResult>,
    pub total: usize,
    pub took_ms: u64,
    pub semantic_used: bool,
    pub warnings: Vec<String>,
}
