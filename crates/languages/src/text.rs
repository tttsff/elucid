use crate::provider::{LanguageProvider, ProviderCapabilities, ProviderInfo};
use crate::{ProviderError, ProviderOutput, SourceFile};
use engine_ucm::{UcmConfidence, UcmNode, UcmNodeId, UcmNodeKind, UcmOrigin};

#[derive(Debug, Clone, Copy, Default)]
pub struct TextProvider;

impl LanguageProvider for TextProvider {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: "text".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            origin: UcmOrigin::Text,
            languages: vec!["*".to_owned()],
            capabilities: ProviderCapabilities::default(),
        }
    }

    fn supports(&self, _file: &SourceFile<'_>) -> bool {
        true
    }

    fn extract(&self, file: &SourceFile<'_>) -> Result<ProviderOutput, ProviderError> {
        let line_count = u32::try_from(file.text.lines().count().max(1)).unwrap_or(u32::MAX);
        let node = UcmNode {
            id: UcmNodeId(format!("file:{}", file.relative_path)),
            kind: UcmNodeKind::File,
            name: file.relative_path.to_owned(),
            qualified_name: None,
            file: file.relative_path.to_owned(),
            start_line: 1,
            start_column: 1,
            end_line: line_count,
            end_column: 1,
            language: file.language.to_owned(),
            origin: UcmOrigin::Text,
            confidence: UcmConfidence::Syntactic,
            attributes: Default::default(),
        };
        Ok(ProviderOutput {
            nodes: vec![node],
            edges: Vec::new(),
            references: Vec::new(),
            partial_parse: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SourceFile;
    use engine_ucm::{UcmConfidence, UcmNodeKind, UcmOrigin};

    #[test]
    fn text_provider_emits_one_file_fact_with_hash_context() {
        let source = SourceFile {
            relative_path: "notes/THING.unknown",
            language: "unknown",
            text: "alpha\nbeta\n",
            file_hash: "hash",
        };
        assert!(TextProvider.supports(&source));
        let output = TextProvider.extract(&source).unwrap();

        assert!(output.edges.is_empty());
        assert!(output.references.is_empty());
        assert_eq!(output.nodes.len(), 1);
        let node = &output.nodes[0];
        assert_eq!(node.id.0, "file:notes/THING.unknown");
        assert_eq!(node.kind, UcmNodeKind::File);
        assert_eq!(node.name, "notes/THING.unknown");
        assert_eq!(node.qualified_name, None);
        assert_eq!(node.file, "notes/THING.unknown");
        assert_eq!(node.start_line, 1);
        assert_eq!(node.start_column, 1);
        assert_eq!(node.end_line, 2);
        assert_eq!(node.end_column, 1);
        assert_eq!(node.language, "unknown");
        assert_eq!(node.origin, UcmOrigin::Text);
        assert_eq!(node.confidence, UcmConfidence::Syntactic);
        assert!(node.attributes.is_empty());
    }

    #[test]
    fn text_provider_handles_empty_files_and_declares_its_info() {
        let source = SourceFile {
            relative_path: "empty.unknown",
            language: "text",
            text: "",
            file_hash: "hash",
        };
        let output = TextProvider.extract(&source).unwrap();
        assert_eq!(output.nodes[0].end_line, 1);

        let info = TextProvider.info();
        assert_eq!(info.id, "text");
        assert_eq!(info.origin, UcmOrigin::Text);
        assert_eq!(info.languages, vec!["*".to_owned()]);
        assert_eq!(info.capabilities, ProviderCapabilities::default());
    }
}
