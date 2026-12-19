use super::manifest::{
    MODEL_BASE_REPOSITORY, MODEL_BASE_REVISION, MODEL_REPOSITORY, MODEL_VERSION,
    verify_model_directory,
};
use crate::SearchError;
use crate::embedder::{
    EMBEDDING_DIMENSION, Embedder, EmbeddingInput, EmbeddingModelInfo, PROMPT_VERSION, QUERY_PREFIX,
};
use ndarray::Array2;
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::value::Value;
use std::path::Path;
use tokenizers::{EncodeOptions, Tokenizer};

pub const MODEL_MAX_TOKENS: usize = 8192;
const MODEL_FILE: &str = "onnx/model_quantized.onnx";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelConfig {
    pub intra_threads: usize,
    pub max_tokens: usize,
}

impl Default for ModelConfig {
    fn default() -> Self {
        let available = std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(4);
        Self {
            intra_threads: available.clamp(1, 4),
            max_tokens: MODEL_MAX_TOKENS,
        }
    }
}

pub fn embedding_model_info() -> EmbeddingModelInfo {
    EmbeddingModelInfo {
        id: MODEL_BASE_REPOSITORY.into(),
        version: MODEL_VERSION.into(),
        dimension: EMBEDDING_DIMENSION,
        prompt_version: PROMPT_VERSION.into(),
        max_tokens: MODEL_MAX_TOKENS,
        source: format!(
            "{MODEL_REPOSITORY} Apache-2.0 conversion of {MODEL_BASE_REPOSITORY}@{MODEL_BASE_REVISION}"
        ),
        license: "Apache-2.0".into(),
    }
}

pub fn format_query(query: &str) -> String {
    format!("{QUERY_PREFIX}{query}")
}

pub fn format_document(title: &str, document: &str) -> String {
    format!("title: {title} | text: {document}")
}

pub struct EmbeddingGemma {
    tokenizer: Tokenizer,
    session: Session,
    config: ModelConfig,
    info: EmbeddingModelInfo,
}

impl EmbeddingGemma {
    pub fn load(dir: &Path, config: ModelConfig) -> Result<Self, SearchError> {
        if config.max_tokens == 0 || config.intra_threads == 0 {
            return Err(SearchError::Embedding(
                "model configuration requires non-zero intra_threads and max_tokens".into(),
            ));
        }
        verify_model_directory(dir)?;
        let tokenizer = tokenizers::from_file(dir.join("tokenizer.json")).map_err(|error| {
            SearchError::Embedding(format!("could not load the model tokenizer: {error}"))
        })?;
        static ENVIRONMENT: std::sync::OnceLock<Result<ort::environment::Environment, String>> =
            std::sync::OnceLock::new();
        let environment = ENVIRONMENT
            .get_or_init(|| {
                ort::init()
                    .with_name("engine-search")
                    .with_telemetry(false)
                    .build()
                    .map_err(|error| error.to_string())
            })
            .as_ref()
            .map_err(|error| {
                SearchError::Embedding(format!("could not initialize ONNX Runtime: {error}"))
            })?;
        let mut builder = Session::builder(environment).map_err(|error| {
            SearchError::Embedding(format!("could not create an ONNX session builder: {error}"))
        })?;
        builder = builder
            .with_intra_threads(config.intra_threads)
            .map_err(|error| {
                SearchError::Embedding(format!(
                    "could not configure ONNX intra-op threads: {error}"
                ))
            })?;
        builder = builder
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|error| {
                SearchError::Embedding(format!("could not configure ONNX optimization: {error}"))
            })?;
        let model_path = dir.join(MODEL_FILE);
        let session = builder.commit_from_file(&model_path).map_err(|error| {
            SearchError::Embedding(format!(
                "could not load ONNX model {}: {error}",
                model_path.display()
            ))
        })?;
        Ok(Self {
            tokenizer,
            session,
            config,
            info: embedding_model_info(),
        })
    }

    fn embed_text(&mut self, text: &str) -> Result<Vec<f32>, SearchError> {
        let encodings = self
            .tokenizer
            .encode(vec![text], &EncodeOptions::default())
            .wait()
            .map_err(|error| {
                SearchError::Embedding(format!("could not tokenize the search text: {error}"))
            })?;
        let encoding = encodings
            .into_iter()
            .next()
            .ok_or_else(|| SearchError::Embedding("the tokenizer returned no encoding".into()))?;
        let mut ids = encoding
            .ids()
            .iter()
            .map(|id| i64::from(*id))
            .collect::<Vec<_>>();
        let mut attention = encoding
            .attention_mask()
            .map(|mask| {
                mask.iter()
                    .map(|value| i64::from(*value))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_else(|| vec![1_i64; ids.len()]);
        if attention.len() != ids.len() {
            return Err(SearchError::Embedding(
                "tokenizer attention mask length does not match token ids".into(),
            ));
        }
        ids.truncate(self.config.max_tokens);
        attention.truncate(self.config.max_tokens);
        if ids.is_empty() {
            return Err(SearchError::Embedding(
                "the search text tokenized to zero tokens".into(),
            ));
        }
        let length = ids.len();
        let input_ids = Array2::from_shape_vec((1, length), ids).map_err(|error| {
            SearchError::Embedding(format!("could not shape ONNX input ids: {error}"))
        })?;
        let attention_mask = Array2::from_shape_vec((1, length), attention).map_err(|error| {
            SearchError::Embedding(format!("could not shape the ONNX attention mask: {error}"))
        })?;
        let image_features = Array2::<f32>::zeros((0, 512));
        let video_features = Array2::<f32>::zeros((0, 512));
        let audio_features = Array2::<f32>::zeros((0, 512));
        let inputs = ort::inputs![
            "input_ids" => Value::from_array(input_ids).map_err(|error| {
                SearchError::Embedding(format!("could not build the ONNX input_ids tensor: {error}"))
            })?,
            "attention_mask" => Value::from_array(attention_mask).map_err(|error| {
                SearchError::Embedding(format!("could not build the ONNX attention mask: {error}"))
            })?,
            "image_features" => Value::from_array(image_features).map_err(|error| {
                SearchError::Embedding(format!("could not build the empty image tensor: {error}"))
            })?,
            "video_features" => Value::from_array(video_features).map_err(|error| {
                SearchError::Embedding(format!("could not build the empty video tensor: {error}"))
            })?,
            "audio_features" => Value::from_array(audio_features).map_err(|error| {
                SearchError::Embedding(format!("could not build the empty audio tensor: {error}"))
            })?,
        ];
        let outputs = self.session.run(inputs).map_err(|error| {
            SearchError::Embedding(format!("ONNX Runtime inference failed: {error}"))
        })?;
        let (_, data) = outputs["sentence_embedding"]
            .try_extract_tensor::<f32>()
            .map_err(|error| {
                SearchError::Embedding(format!(
                    "could not extract the sentence_embedding output: {error}"
                ))
            })?;
        let mut vector = data
            .iter()
            .take(EMBEDDING_DIMENSION)
            .copied()
            .collect::<Vec<_>>();
        if vector.len() != EMBEDDING_DIMENSION {
            return Err(SearchError::Embedding(format!(
                "the model returned {} dimensions, expected {EMBEDDING_DIMENSION}",
                vector.len()
            )));
        }
        let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
        if !norm.is_finite() || norm <= 0.0 {
            return Err(SearchError::Embedding(
                "the model returned a non-finite or zero embedding".into(),
            ));
        }
        for value in &mut vector {
            *value /= norm;
            if !value.is_finite() {
                return Err(SearchError::Embedding(
                    "the normalized embedding contains non-finite values".into(),
                ));
            }
        }
        Ok(vector)
    }
}

impl Embedder for EmbeddingGemma {
    fn info(&self) -> EmbeddingModelInfo {
        self.info.clone()
    }

    fn embed_query(&mut self, query: &str) -> Result<Vec<f32>, SearchError> {
        self.embed_text(&format_query(query))
    }

    fn embed_documents(
        &mut self,
        documents: &[EmbeddingInput<'_>],
    ) -> Result<Vec<Vec<f32>>, SearchError> {
        let mut vectors = Vec::with_capacity(documents.len());
        for document in documents {
            vectors.push(self.embed_text(&format_document(document.title, document.text))?);
        }
        Ok(vectors)
    }
}
