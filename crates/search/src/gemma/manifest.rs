use crate::SearchError;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::Path;

/// The official Google checkpoint that defines the model, tokenizer and
/// retrieval behavior.
pub const MODEL_BASE_REPOSITORY: &str = "google/embeddinggemma-2";
pub const MODEL_BASE_REVISION: &str = "f9972ac22e696a105c482202646979e33e4b5a1e";
/// The pinned Apache-2.0 ONNX conversion. The official repository ships
/// safetensors only, so the runtime consumes this conversion and records both
/// the base model and the conversion revision.
pub const MODEL_REPOSITORY: &str = "onnx-community/embeddinggemma-2-ONNX";
pub const MODEL_REVISION: &str = "daa72c51243991dfcaf9f9137d2c573d8f7790c0";
pub const MODEL_VERSION: &str = "onnx-community/embeddinggemma-2-ONNX@daa72c51243991dfcaf9f9137d2c573d8f7790c0/model_quantized.onnx";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelFile {
    /// Path inside the model repository and the verified local directory.
    pub path: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// Selected 0.1 artifact: the quantized ONNX text model. The Task 11
/// quantized-vs-fp32 retrieval evaluation passed all thresholds and kept the
/// quantized build within the 0.02 NDCG margin; see crates/search/README.md.
pub const MODEL_FILES: &[ModelFile] = &[
    ModelFile {
        path: "onnx/model_quantized.onnx",
        bytes: 495_165,
        sha256: "d06edd601f851c633a2519304cbeb8dc6170d7ceb61b436625c17fb9b6e74953",
    },
    ModelFile {
        path: "onnx/model_quantized.onnx_data",
        bytes: 313_724_928,
        sha256: "278a7ff1248c3618e4bd11a607fc54f7bdc7778854230f3956d3f86bd9db4f3b",
    },
    ModelFile {
        path: "tokenizer.json",
        bytes: 32_170_510,
        sha256: "4d777ef5bdc1aa36227abdfb77c3e49e7b9c892d16e1b6bda41c393504828be4",
    },
];

/// Verify every required manifest file, by byte length and SHA-256, before any
/// ONNX/tokenizer code is allowed to load it. Missing or partial directories
/// are explicit errors, never a silent fallback to another model.
pub fn verify_model_directory(dir: &Path) -> Result<(), SearchError> {
    verify_model_files(dir, MODEL_FILES)
}

pub(crate) fn verify_model_files(dir: &Path, files: &[ModelFile]) -> Result<(), SearchError> {
    for file in files {
        verify_model_file(&dir.join(file.path), file)?;
    }
    Ok(())
}

pub(crate) fn verify_model_file(path: &Path, file: &ModelFile) -> Result<(), SearchError> {
    let metadata = fs::metadata(path).map_err(|error| {
        SearchError::Embedding(format!(
            "model file {} is missing or unreadable: {error}",
            file.path
        ))
    })?;
    if !metadata.is_file() {
        return Err(SearchError::Embedding(format!(
            "model path {} is not a regular file",
            file.path
        )));
    }
    if metadata.len() != file.bytes {
        return Err(SearchError::Embedding(format!(
            "model file {} has the wrong size: expected {}, found {}",
            file.path,
            file.bytes,
            metadata.len()
        )));
    }
    let mut handle = fs::File::open(path).map_err(|error| {
        SearchError::Embedding(format!("could not open model file {}: {error}", file.path))
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = handle.read(&mut buffer).map_err(|error| {
            SearchError::Embedding(format!("could not read model file {}: {error}", file.path))
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let actual = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if actual != file.sha256 {
        return Err(SearchError::Embedding(format!(
            "model file {} failed the sha256 check: expected {}, found {actual}",
            file.path, file.sha256
        )));
    }
    Ok(())
}
