//! Inline code suggestions from a local model.
//!
//! The editor sends the code around the cursor; this module picks a local
//! provider, refuses files that may hold secrets, and keeps at most one model
//! request in flight so fast typing never queues stale work.

use crate::engine::Engine;
use crate::error::EngineError;
use engine_ai::completion::{
    CodeCompletion, CompletionBackend, CompletionContext, CompletionUnavailable,
    probe_completion_backend,
};
use engine_ai::{ProviderKind, ProviderProfile};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

/// How long a successful runner probe is reused before asking again.
const PROBE_TTL: Duration = Duration::from_secs(30);
/// How long a failed probe is remembered, so typing does not hammer a runner
/// that is down or lacks a suitable model.
const FAILED_PROBE_TTL: Duration = Duration::from_secs(10);
/// Largest prefix or suffix accepted from the editor.
const MAX_CONTEXT_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeCompletionRequest {
    /// Project-relative path of the file being edited.
    pub path: String,
    pub prefix: String,
    pub suffix: String,
    #[serde(default)]
    pub language: Option<String>,
}

/// Whether inline suggestions can run, and with which local model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeCompletionStatus {
    pub available: bool,
    pub provider_id: Option<String>,
    pub provider_name: Option<String>,
    pub model: Option<String>,
    /// Plain-language reason when suggestions are unavailable.
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeCompletionView {
    /// Editor request id this answer belongs to.
    pub request_id: u64,
    /// Suggestion text; empty when there is nothing useful to show.
    pub text: String,
    pub model: Option<String>,
    /// True when a newer request replaced this one before it finished.
    pub cancelled: bool,
    /// Set when suggestions cannot run; the editor shows it once.
    pub unavailable: Option<String>,
}

#[derive(Debug, Clone)]
struct Probe {
    provider_id: String,
    base_url: String,
    model: String,
    result: Result<CompletionBackend, String>,
    at: Instant,
}

#[derive(Default)]
pub(crate) struct CodeCompletionRuntime {
    latest: Arc<AtomicU64>,
    in_flight: StdMutex<Option<Arc<AtomicBool>>>,
    probe: StdMutex<Option<Probe>>,
}

impl CodeCompletionRuntime {
    /// Cancel the request in flight, if any.
    pub(crate) fn cancel(&self) {
        self.latest.fetch_add(1, Ordering::SeqCst);
        if let Some(flag) = self
            .in_flight
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            flag.store(true, Ordering::SeqCst);
        }
    }

    fn begin(&self, request_id: u64) -> Arc<AtomicBool> {
        self.cancel();
        self.latest.store(request_id, Ordering::SeqCst);
        let flag = Arc::new(AtomicBool::new(false));
        *self
            .in_flight
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Arc::clone(&flag));
        flag
    }
}

/// Files whose contents must never be sent to a model, even a local one.
pub fn is_secret_path(path: &str) -> bool {
    let normalized = path.replace('\\', "/").to_ascii_lowercase();
    let segments: Vec<&str> = normalized
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let Some(name) = segments.last().copied() else {
        return true;
    };
    if segments[..segments.len() - 1].iter().any(|folder| {
        matches!(
            *folder,
            ".ssh" | ".gnupg" | ".aws" | ".kube" | ".docker" | ".password-store" | "secrets"
        )
    }) {
        return true;
    }
    if name == ".env" || name.starts_with(".env.") || name.ends_with(".env") {
        return true;
    }
    if matches!(
        name,
        ".npmrc"
            | ".netrc"
            | "_netrc"
            | ".pypirc"
            | ".git-credentials"
            | ".dockercfg"
            | "credentials"
            | "credentials.json"
            | "credentials.yml"
            | "credentials.yaml"
            | "secrets.json"
            | "secrets.yml"
            | "secrets.yaml"
            | "secrets.toml"
            | "service-account.json"
            | "id_rsa"
            | "id_dsa"
            | "id_ecdsa"
            | "id_ed25519"
    ) {
        return true;
    }
    [
        ".pem",
        ".key",
        ".p12",
        ".pfx",
        ".jks",
        ".keystore",
        ".kdbx",
        ".asc",
        ".gpg",
        ".ppk",
    ]
    .iter()
    .any(|extension| name.ends_with(extension))
        || name.contains("secret")
}

fn profile_from_record(
    record: &engine_store::AiProviderRecord,
) -> Result<ProviderProfile, EngineError> {
    let kind = match record.kind.as_str() {
        "open_ai_compatible" => ProviderKind::OpenAiCompatible,
        "anthropic" => ProviderKind::Anthropic,
        "gemini" => ProviderKind::Gemini,
        other => return Err(EngineError::Ai(format!("unknown provider kind: {other}"))),
    };
    Ok(ProviderProfile {
        id: record.id.clone(),
        name: record.name.clone(),
        kind,
        base_url: record.base_url.clone(),
        model: record.model.clone(),
        timeout_ms: record.timeout_ms,
        context_tokens: record.context_tokens,
    })
}

/// Choose the local provider for suggestions: the default one when it is
/// local, otherwise the first local OpenAI-compatible provider.
fn pick_local_profile(engine: &Engine) -> Result<ProviderProfile, String> {
    let records = engine
        .ai_runtime()
        .records()
        .map_err(|error| error.to_string())?;
    if records.is_empty() {
        return Err(
            "No AI provider is configured. Add a local model server such as Ollama in Models & AI."
                .to_owned(),
        );
    }
    let local: Vec<_> = records
        .iter()
        .filter(|record| {
            record.kind == "open_ai_compatible" && engine_ai::is_loopback_url(&record.base_url)
        })
        .collect();
    let chosen = local
        .iter()
        .find(|record| record.is_default)
        .or_else(|| local.first())
        .copied();
    match chosen {
        Some(record) => profile_from_record(record).map_err(|error| error.to_string()),
        None => Err(
            "Inline suggestions only use local models, and no local model server is configured. Add Ollama, llama.cpp or LM Studio in Models & AI."
                .to_owned(),
        ),
    }
}

impl Engine {
    fn code_completion_runtime(&self) -> Arc<CodeCompletionRuntime> {
        Arc::clone(&self.inner.code_completion)
    }

    async fn completion_backend(
        &self,
        profile: &ProviderProfile,
        key: Option<&str>,
    ) -> Result<CompletionBackend, String> {
        let runtime = self.code_completion_runtime();
        {
            let cached = runtime
                .probe
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(probe) = cached.as_ref()
                && probe.provider_id == profile.id
                && probe.base_url == profile.base_url
                && probe.model == profile.model
            {
                let ttl = if probe.result.is_ok() {
                    PROBE_TTL
                } else {
                    FAILED_PROBE_TTL
                };
                if probe.at.elapsed() < ttl {
                    return probe.result.clone();
                }
            }
        }
        let result = probe_completion_backend(profile, key)
            .await
            .map_err(|reason: CompletionUnavailable| reason.message(profile));
        *runtime
            .probe
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Probe {
            provider_id: profile.id.clone(),
            base_url: profile.base_url.clone(),
            model: profile.model.clone(),
            result: result.clone(),
            at: Instant::now(),
        });
        result
    }

    /// Report whether inline suggestions can run with a local model.
    pub async fn code_completion_status(&self) -> CodeCompletionStatus {
        let runtime = self.ai_runtime();
        let profile = match pick_local_profile(self) {
            Ok(profile) => profile,
            Err(message) => {
                return CodeCompletionStatus {
                    available: false,
                    provider_id: None,
                    provider_name: None,
                    model: None,
                    message: Some(message),
                };
            }
        };
        let key = runtime.api_key(&profile.id);
        let outcome = self.completion_backend(&profile, key.as_deref()).await;
        CodeCompletionStatus {
            available: outcome.is_ok(),
            provider_id: Some(profile.id.clone()),
            provider_name: Some(profile.name.clone()),
            model: Some(profile.model.clone()),
            message: outcome.err(),
        }
    }

    /// Ask the local model for one inline suggestion. A newer request cancels
    /// the one in flight, which then answers with `cancelled: true`.
    pub async fn code_complete(
        &self,
        request_id: u64,
        request: CodeCompletionRequest,
    ) -> Result<CodeCompletionView, EngineError> {
        let relative = crate::engine::normalize_edit_relative_path(&request.path)?;
        if is_secret_path(&request.path) {
            return Err(EngineError::Ai(format!(
                "inline suggestions are off for files that may contain secrets: {}",
                relative.display()
            )));
        }
        if request.prefix.len() > MAX_CONTEXT_BYTES || request.suffix.len() > MAX_CONTEXT_BYTES {
            return Err(EngineError::Ai(
                "the completion context is too large".to_owned(),
            ));
        }
        let runtime = self.ai_runtime();
        let completion = self.code_completion_runtime();
        let unavailable = |message: String| CodeCompletionView {
            request_id,
            text: String::new(),
            model: None,
            cancelled: false,
            unavailable: Some(message),
        };
        let profile = match pick_local_profile(self) {
            Ok(profile) => profile,
            Err(message) => return Ok(unavailable(message)),
        };
        let key = runtime.api_key(&profile.id);
        // Register this request before awaiting the probe so a newer request
        // always cancels the older one, whatever order the probes finish in.
        let flag = completion.begin(request_id);
        let backend = match self.completion_backend(&profile, key.as_deref()).await {
            Ok(backend) => backend,
            Err(message) => return Ok(unavailable(message)),
        };
        let context = CompletionContext {
            prefix: request.prefix,
            suffix: request.suffix,
            language: request.language,
        };
        let outcome = engine_ai::completion::complete_code(
            &profile,
            key.as_deref(),
            backend,
            &context,
            Arc::clone(&flag),
        )
        .await;
        let stale =
            flag.load(Ordering::SeqCst) || completion.latest.load(Ordering::SeqCst) != request_id;
        match outcome {
            Ok(CodeCompletion { text, model }) if !stale => Ok(CodeCompletionView {
                request_id,
                text,
                model: Some(model),
                cancelled: false,
                unavailable: None,
            }),
            Ok(_) | Err(engine_ai::AiError::Cancelled) => Ok(CodeCompletionView {
                request_id,
                text: String::new(),
                model: Some(profile.model.clone()),
                cancelled: true,
                unavailable: None,
            }),
            Err(error) => {
                // Forget the probe so the next status check looks again.
                *completion
                    .probe
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
                Ok(unavailable(format!(
                    "The local model {} could not suggest code: {error}",
                    profile.model
                )))
            }
        }
    }

    /// Cancel the inline suggestion request in flight, if any.
    pub fn code_completion_cancel(&self) {
        self.code_completion_runtime().cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_files_are_recognised_by_name_and_folder() {
        for path in [
            ".env",
            ".env.local",
            "config/.env.production",
            "prod.env",
            "certs/server.pem",
            "keys/id_ed25519",
            ".ssh/config",
            "deploy/.aws/config",
            ".npmrc",
            "app/secrets.yaml",
            "client_secret.json",
            "keystore.p12",
            "..\\project\\.env",
        ] {
            assert!(is_secret_path(path), "{path}");
        }
        for path in [
            "src/main.rs",
            "ui/src/environment.ts",
            "docs/keyboard.md",
            "src/monkey.py",
            "envelope.txt",
        ] {
            assert!(!is_secret_path(path), "{path}");
        }
    }

    #[test]
    fn a_new_request_cancels_the_previous_one() {
        let runtime = CodeCompletionRuntime::default();
        let first = runtime.begin(1);
        let second = runtime.begin(2);
        assert!(first.load(Ordering::SeqCst));
        assert!(!second.load(Ordering::SeqCst));
        runtime.cancel();
        assert!(second.load(Ordering::SeqCst));
    }
}
