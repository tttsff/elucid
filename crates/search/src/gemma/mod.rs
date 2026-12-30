//! EmbeddingGemma 2 through ONNX Runtime behind the same Embedder boundary as
//! the deterministic reference embedder.

mod assets;
mod manifest;
mod runtime;

pub use assets::{ModelAssetState, ModelAssetStatus, ModelFiles};
pub use manifest::{
    MODEL_BASE_REPOSITORY, MODEL_BASE_REVISION, MODEL_FILES, MODEL_REPOSITORY, MODEL_REVISION,
    MODEL_VERSION, ModelFile, verify_model_directory,
};
pub use runtime::{
    EmbeddingGemma, ModelConfig, embedding_model_info, format_document, format_query,
    onnx_environment,
};
