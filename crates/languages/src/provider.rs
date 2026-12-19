use crate::grammar::GrammarProvider;
use crate::text::TextProvider;
use crate::{ProviderError, ProviderOutput, SourceFile};
use engine_ucm::UcmOrigin;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProviderCapabilities {
    pub structure: bool,
    pub symbols: bool,
    pub references: bool,
    pub calls: bool,
    pub types: bool,
    pub docs: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderInfo {
    pub id: &'static str,
    pub version: &'static str,
    pub origin: UcmOrigin,
    pub languages: Vec<&'static str>,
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
            .map(|provider| provider.info())
            .collect()
    }

    pub fn extract_all(&self, file: &SourceFile<'_>) -> ProviderRun {
        let mut outputs = Vec::new();
        let mut failures = Vec::new();
        for provider in &self.providers {
            let info = provider.info();
            if !provider.supports(file) {
                continue;
            }
            match provider.extract(file) {
                Ok(output) => outputs.push((info, output)),
                Err(error) => failures.push(ProviderFailure {
                    provider_id: info.id.to_owned(),
                    error: error.to_string(),
                }),
            }
        }
        ProviderRun { outputs, failures }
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
                id: "working",
                version: "1",
                origin: UcmOrigin::Text,
                languages: vec!["fake"],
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
                id: "failing",
                version: "1",
                origin: UcmOrigin::Text,
                languages: vec!["fake"],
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
        assert_eq!(text.languages, vec!["*"]);
        assert!(!text.version.is_empty());

        let grammar = providers
            .iter()
            .find(|provider| provider.id == "tree-sitter")
            .expect("grammar provider");
        assert_eq!(grammar.origin, UcmOrigin::Grammar);
        assert!(grammar.languages.contains(&"typescript"));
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
        assert!(run.failures[0].error.contains("boom"));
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
