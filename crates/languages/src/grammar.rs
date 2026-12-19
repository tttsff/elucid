use crate::provider::{LanguageProvider, ProviderCapabilities, ProviderInfo};
use crate::{ProviderError, ProviderOutput, SourceFile};
use engine_ucm::{UcmConfidence, UcmNode, UcmNodeId, UcmNodeKind, UcmOrigin};
use tree_sitter::{Language, Node, Parser};

#[derive(Debug, Default, Clone, Copy)]
pub struct GrammarProvider;

impl GrammarProvider {
    pub fn new() -> Result<Self, ProviderError> {
        let mut parser = Parser::new();
        for language_id in ["typescript", "tsx", "javascript"] {
            let language = language_for(language_id).ok_or_else(|| {
                ProviderError::Language(format!("missing built-in grammar for {language_id}"))
            })?;
            parser
                .set_language(&language)
                .map_err(|error| ProviderError::Language(error.to_string()))?;
        }
        Ok(Self)
    }
}

impl LanguageProvider for GrammarProvider {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: "tree-sitter",
            version: env!("CARGO_PKG_VERSION"),
            origin: UcmOrigin::Grammar,
            languages: vec!["typescript", "tsx", "javascript"],
            capabilities: ProviderCapabilities {
                structure: true,
                symbols: true,
                references: false,
                calls: false,
                types: true,
                docs: false,
            },
        }
    }

    fn supports(&self, file: &SourceFile<'_>) -> bool {
        matches!(file.language, "typescript" | "tsx" | "javascript")
    }

    fn extract(&self, file: &SourceFile<'_>) -> Result<ProviderOutput, ProviderError> {
        let language = language_for(file.language)
            .ok_or_else(|| ProviderError::UnsupportedLanguage(file.language.to_owned()))?;
        let mut parser = Parser::new();
        parser
            .set_language(&language)
            .map_err(|error| ProviderError::Language(error.to_string()))?;
        let tree = parser
            .parse(file.text, None)
            .ok_or_else(|| ProviderError::ParseFailed(file.relative_path.to_owned()))?;

        let mut nodes = Vec::new();
        collect_declarations(tree.root_node(), file, &mut nodes);
        Ok(ProviderOutput {
            nodes,
            edges: Vec::new(),
            references: Vec::new(),
        })
    }
}

fn language_for(language_id: &str) -> Option<Language> {
    match language_id {
        "typescript" => Some(tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()),
        "tsx" => Some(tree_sitter_typescript::LANGUAGE_TSX.into()),
        "javascript" => Some(tree_sitter_javascript::LANGUAGE.into()),
        _ => None,
    }
}

fn collect_declarations(node: Node<'_>, file: &SourceFile<'_>, nodes: &mut Vec<UcmNode>) {
    if let Some(kind) = declaration_kind(node.kind())
        && let Some(name_node) = node.child_by_field_name("name")
        && let Ok(name) = name_node.utf8_text(file.text.as_bytes())
    {
        let start = node.start_position();
        let end = node.end_position();
        nodes.push(UcmNode {
            id: UcmNodeId(format!(
                "grammar:{}:{}",
                file.relative_path,
                node.start_byte()
            )),
            kind,
            name: name.to_owned(),
            qualified_name: None,
            file: file.relative_path.to_owned(),
            start_line: to_u32(start.row + 1),
            start_column: to_u32(start.column + 1),
            end_line: to_u32(end.row + 1),
            end_column: to_u32(end.column + 1),
            language: file.language.to_owned(),
            origin: UcmOrigin::Grammar,
            confidence: UcmConfidence::Syntactic,
            attributes: Default::default(),
        });
    }

    for index in 0..node.child_count() {
        if let Some(child) = node.child(index) {
            collect_declarations(child, file, nodes);
        }
    }
}

fn declaration_kind(kind: &str) -> Option<UcmNodeKind> {
    match kind {
        "function_declaration" | "generator_function_declaration" | "function_signature" => {
            Some(UcmNodeKind::Function)
        }
        "method_definition" | "abstract_method_signature" | "method_signature" => {
            Some(UcmNodeKind::Method)
        }
        "class_declaration"
        | "abstract_class_declaration"
        | "interface_declaration"
        | "type_alias_declaration" => Some(UcmNodeKind::Type),
        _ => None,
    }
}

fn to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}
