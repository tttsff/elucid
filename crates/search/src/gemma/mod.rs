//! EmbeddingGemma 2 through ONNX Runtime behind the same Embedder boundary as
//! the deterministic reference embedder.

mod manifest;
mod runtime;

pub use manifest::{
    MODEL_BASE_REPOSITORY, MODEL_BASE_REVISION, MODEL_FILES, MODEL_REPOSITORY, MODEL_REVISION,
    MODEL_VERSION, ModelFile, verify_model_directory,
};
pub use runtime::{EmbeddingGemma, ModelConfig, format_document, format_query};
