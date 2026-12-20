use crate::grammar::GrammarProvider;
use crate::text::TextProvider;
use crate::{ProviderError, ProviderOutput, SourceFile};
use engine_ucm::UcmOrigin;
use serde::{Deserialize, Serialize};
use std::panic::{AssertUnwindSafe, catch_unwind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderCapabilities {
    pub structure: bool,
    pub symbols: bool,
    pub references: bool,
    pub calls: bool,
    pub types: bool,
    pub docs: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInfo {
    pub id: String,
    pub version: String,
    pub origin: UcmOrigin,
    pub languages: Vec<String>,
    pub capabilities: ProviderCapabilities,
}

pub trait LanguageProvider: Send + Sync {
    fn info(&self) -> ProviderInfo;
    fn supports(&self, file: &SourceFile<'_>) -> bool;
    fn extract(&self, file: &SourceFile<'_>) -> Result<ProviderOutput, ProviderError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderFailure {
    pub provider_id: String,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderRun {
    pub outputs: Vec<(ProviderInfo, ProviderOutput)>,
    pub failures: Vec<ProviderFailure>,
}

pub struct ProviderRegistry {
    providers: Vec<Box<dyn LanguageProvider>>,
}

impl ProviderRegistry {
    pub fn new() -> Result<Self, ProviderError> {
        Ok(Self {
            providers: vec![Box::new(GrammarProvider::new()?), Box::new(TextProvider)],
        })
    }

    /// Build a registry from explicit providers. The built-in language pack is
    /// exposed separately through `new`; this is the low-level extension point.
    pub fn from_providers(providers: Vec<Box<dyn LanguageProvider>>) -> Self {
        Self { providers }
    }

    pub fn providers(&self) -> Vec<ProviderInfo> {
        self.providers
            .iter()
            .filter_map(|provider| provider_info(provider.as_ref()).ok())
            .collect()
    }

    pub fn extract_all(&self, file: &SourceFile<'_>) -> ProviderRun {
        let mut outputs = Vec::new();
        let mut failures = Vec::new();
        for provider in &self.providers {
            let info = match provider_info(provider.as_ref()) {
                Ok(info) => info,
                Err(error) => {
                    failures.push(ProviderFailure {
                        provider_id: "unknown".to_owned(),
                        error,
                    });
                    continue;
                }
            };
            let supports = catch_unwind(AssertUnwindSafe(|| provider.supports(file)));
            match supports {
                Ok(true) => {}
                Ok(false) => continue,
                Err(payload) => {
                    failures.push(ProviderFailure {
                        provider_id: info.id.to_owned(),
                        error: format!(
                            "provider panicked in supports: {}",
                            panic_message(payload.as_ref())
                        ),
                    });
                    continue;
                }
            }
            match catch_unwind(AssertUnwindSafe(|| provider.extract(file))) {
                Ok(Ok(output)) => outputs.push((info, output)),
                Ok(Err(error)) => failures.push(ProviderFailure {
                    provider_id: info.id.to_owned(),
                    error: error.to_string(),
                }),
                Err(payload) => failures.push(ProviderFailure {
                    provider_id: info.id.to_owned(),
                    error: format!("provider panicked: {}", panic_message(payload.as_ref())),
                }),
            }
        }
        ProviderRun { outputs, failures }
    }
}

fn provider_info(provider: &dyn LanguageProvider) -> Result<ProviderInfo, String> {
    catch_unwind(AssertUnwindSafe(|| provider.info())).map_err(|payload| {
        format!(
            "provider panicked in info: {}",
            panic_message(payload.as_ref())
        )
    })
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "unknown panic".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ProviderError, ProviderOutput, SourceFile};
    use engine_ucm::UcmOrigin;

    struct WorkingProvider;

    impl LanguageProvider for WorkingProvider {
        fn info(&self) -> ProviderInfo {
            ProviderInfo {
                id: "working".into(),
                version: "1".into(),
                origin: UcmOrigin::Text,
                languages: vec!["fake".into()],
                capabilities: ProviderCapabilities::default(),
            }
        }

        fn supports(&self, file: &SourceFile<'_>) -> bool {
            file.language == "fake"
        }

        fn extract(&self, _file: &SourceFile<'_>) -> Result<ProviderOutput, ProviderError> {
            Ok(ProviderOutput::default())
        }
    }

    struct FailingProvider;

    impl LanguageProvider for FailingProvider {
        fn info(&self) -> ProviderInfo {
            ProviderInfo {
                id: "failing".into(),
                version: "1".into(),
                origin: UcmOrigin::Text,
                languages: vec!["fake".into()],
                capabilities: ProviderCapabilities::default(),
            }
        }

        fn supports(&self, file: &SourceFile<'_>) -> bool {
            file.language == "fake"
        }

        fn extract(&self, _file: &SourceFile<'_>) -> Result<ProviderOutput, ProviderError> {
            Err(ProviderError::Language("boom".to_owned()))
        }
    }

    struct PanickingInfoProvider;

    impl LanguageProvider for PanickingInfoProvider {
        fn info(&self) -> ProviderInfo {
            panic!("metadata boom");
        }

        fn supports(&self, _file: &SourceFile<'_>) -> bool {
            true
        }

        fn extract(&self, _file: &SourceFile<'_>) -> Result<ProviderOutput, ProviderError> {
            Ok(ProviderOutput::default())
        }
    }

    struct PanickingProvider;

    impl LanguageProvider for PanickingProvider {
        fn info(&self) -> ProviderInfo {
            ProviderInfo {
                id: "panicking".into(),
                version: "1".into(),
                origin: UcmOrigin::Text,
                languages: vec!["panic".into()],
                capabilities: ProviderCapabilities::default(),
            }
        }

        fn supports(&self, file: &SourceFile<'_>) -> bool {
            file.language == "panic"
        }

        fn extract(&self, _file: &SourceFile<'_>) -> Result<ProviderOutput, ProviderError> {
            panic!("boom");
        }
    }

    fn source(language: &'static str) -> SourceFile<'static> {
        SourceFile {
            relative_path: "script.unknown",
            language,
            text: "plain text\n",
            file_hash: "hash",
        }
    }

    #[test]
    fn built_in_registry_exposes_text_and_grammar_metadata() {
        let registry = ProviderRegistry::new().unwrap();
        let providers = registry.providers();
        assert_eq!(providers.len(), 2);

        let text = providers
            .iter()
            .find(|provider| provider.id == "text")
            .expect("text provider");
        assert_eq!(text.origin, UcmOrigin::Text);
        assert_eq!(text.languages, vec!["*".to_owned()]);
        assert!(!text.version.is_empty());

        let grammar = providers
            .iter()
            .find(|provider| provider.id == "tree-sitter")
            .expect("grammar provider");
        assert_eq!(grammar.origin, UcmOrigin::Grammar);
        assert!(
            grammar
                .languages
                .iter()
                .any(|language| language == "typescript")
        );
        assert!(grammar.capabilities.symbols);
        assert!(grammar.capabilities.calls);
    }

    #[test]
    fn provider_failure_is_isolated_from_other_outputs() {
        let registry = ProviderRegistry::from_providers(vec![
            Box::new(WorkingProvider),
            Box::new(FailingProvider),
        ]);

        let run = registry.extract_all(&source("fake"));
        assert_eq!(run.outputs.len(), 1);
        assert_eq!(run.outputs[0].0.id, "working");
        assert_eq!(run.failures.len(), 1);
        assert_eq!(run.failures[0].provider_id, "failing");
        assert!(run.failures[0].error.contains("boom"), "{:?}", run.failures);
    }

    #[test]
    fn provider_metadata_serializes_and_round_trips() {
        let info = ProviderInfo {
            id: "custom".into(),
            version: "2".into(),
            origin: UcmOrigin::Grammar,
            languages: vec!["typescript".into()],
            capabilities: ProviderCapabilities {
                structure: true,
                symbols: true,
                references: false,
                calls: false,
                types: false,
                docs: false,
            },
        };
        let encoded = serde_json::to_value(&info).unwrap();
        assert_eq!(encoded["id"], "custom");
        assert_eq!(encoded["languages"][0], "typescript");
        let decoded: ProviderInfo = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, info);
    }

    #[test]
    fn provider_panic_is_isolated_from_other_outputs() {
        let registry = ProviderRegistry::from_providers(vec![
            Box::new(PanickingProvider),
            Box::new(crate::TextProvider),
        ]);
        let run = registry.extract_all(&source("panic"));
        assert_eq!(run.outputs.len(), 1);
        assert_eq!(run.outputs[0].0.id, "text");
        assert_eq!(run.failures.len(), 1);
        assert_eq!(run.failures[0].provider_id, "panicking");
        assert!(run.failures[0].error.contains("boom"), "{:?}", run.failures);
    }

    #[test]
    fn provider_info_panic_is_isolated_from_metadata_and_extraction() {
        let registry = ProviderRegistry::from_providers(vec![
            Box::new(PanickingInfoProvider),
            Box::new(WorkingProvider),
        ]);

        let metadata = registry.providers();
        assert_eq!(metadata.len(), 1);
        assert_eq!(metadata[0].id, "working");

        let run = registry.extract_all(&source("fake"));
        assert_eq!(run.outputs.len(), 1);
        assert_eq!(run.outputs[0].0.id, "working");
        assert_eq!(run.failures.len(), 1);
        assert!(
            run.failures[0].error.contains("metadata boom"),
            "{:?}",
            run.failures
        );
    }

    #[test]
    fn unsupported_language_is_not_a_provider_failure() {
        let registry = ProviderRegistry::new().unwrap();
        let run = registry.extract_all(&source("unknown-language"));
        assert!(run.failures.is_empty());
        assert_eq!(run.outputs.len(), 1);
        assert_eq!(run.outputs[0].0.id, "text");
        assert_eq!(run.outputs[0].1.nodes.len(), 1);
    }
}
