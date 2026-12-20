use crate::provider::{LanguageProvider, ProviderCapabilities, ProviderInfo};
use crate::{ProviderError, ProviderOutput, ProviderReference, SourceFile};
use engine_ucm::{UcmConfidence, UcmEdge, UcmEdgeKind, UcmNode, UcmNodeId, UcmNodeKind, UcmOrigin};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use tree_sitter::{Language, Node, Parser};

const LANGUAGES: &[&str] = &[
    "typescript",
    "tsx",
    "javascript",
    "python",
    "java",
    "yaml",
    "hcl",
    "json",
    "toml",
    "markdown",
    "bash",
    "rust",
    "go",
    "sql",
    "html",
    "css",
];

#[derive(Debug, Default, Clone, Copy)]
pub struct GrammarProvider;

impl GrammarProvider {
    pub fn new() -> Result<Self, ProviderError> {
        let mut parser = Parser::new();
        for language_id in LANGUAGES {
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
            id: "tree-sitter".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            origin: UcmOrigin::Grammar,
            languages: LANGUAGES
                .iter()
                .map(|language| (*language).to_owned())
                .collect(),
            capabilities: ProviderCapabilities {
                structure: true,
                symbols: true,
                references: true,
                calls: true,
                types: true,
                docs: true,
            },
        }
    }

    fn supports(&self, file: &SourceFile<'_>) -> bool {
        language_for(file.language).is_some()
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
        let had_errors = tree.root_node().has_error();
        let mut extraction = Extraction::new(file);
        match file.language {
            "yaml" => extraction.visit_yaml(tree.root_node(), None, ""),
            "json" => extraction.visit_json(tree.root_node(), None, ""),
            "toml" => extraction.visit_toml_document(tree.root_node()),
            "hcl" => extraction.visit_hcl(tree.root_node(), None),
            "markdown" => extraction.visit_markdown_document(tree.root_node()),
            "sql" => extraction.visit_sql(tree.root_node()),
            "css" => extraction.visit_css(tree.root_node()),
            "html" => extraction.visit_html(tree.root_node()),
            _ => extraction.visit(tree.root_node(), None, None),
        }
        let output = ProviderOutput {
            nodes: extraction.nodes,
            edges: extraction.edges,
            references: extraction.references,
            partial_parse: had_errors,
        };
        // Keep recovered facts from valid subtrees, but still fail when an
        // error tree produced no structure beyond stray references.
        if had_errors && output.nodes.is_empty() && output.edges.is_empty() {
            return Err(ProviderError::ParseFailed(file.relative_path.to_owned()));
        }
        Ok(output)
    }
}

fn language_for(language_id: &str) -> Option<Language> {
    match language_id {
        "typescript" => Some(tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()),
        "tsx" => Some(tree_sitter_typescript::LANGUAGE_TSX.into()),
        "javascript" => Some(tree_sitter_javascript::LANGUAGE.into()),
        "python" => Some(tree_sitter_python::LANGUAGE.into()),
        "java" => Some(tree_sitter_java::LANGUAGE.into()),
        "yaml" => Some(tree_sitter_yaml::LANGUAGE.into()),
        "hcl" => Some(tree_sitter_hcl::LANGUAGE.into()),
        "json" => Some(tree_sitter_json::LANGUAGE.into()),
        "toml" => Some(tree_sitter_toml_ng::LANGUAGE.into()),
        "markdown" => Some(tree_sitter_md::LANGUAGE.into()),
        "bash" => Some(tree_sitter_bash::LANGUAGE.into()),
        "rust" => Some(tree_sitter_rust::LANGUAGE.into()),
        "go" => Some(tree_sitter_go::LANGUAGE.into()),
        "sql" => Some(tree_sitter_sequel::LANGUAGE.into()),
        "html" => Some(tree_sitter_html::LANGUAGE.into()),
        "css" => Some(tree_sitter_css::LANGUAGE.into()),
        _ => None,
    }
}

struct SymbolFrame {
    id: UcmNodeId,
    kind: UcmNodeKind,
    qualified_name: String,
}

struct Extraction<'a> {
    file: &'a SourceFile<'a>,
    file_id: UcmNodeId,
    nodes: Vec<UcmNode>,
    edges: Vec<UcmEdge>,
    references: Vec<ProviderReference>,
    call_targets: BTreeSet<usize>,
}

impl<'a> Extraction<'a> {
    fn new(file: &'a SourceFile<'a>) -> Self {
        Self {
            file,
            file_id: UcmNodeId(format!("file:{}", file.relative_path)),
            nodes: Vec::new(),
            edges: Vec::new(),
            references: Vec::new(),
            call_targets: BTreeSet::new(),
        }
    }

    fn visit(&mut self, node: Node<'_>, parent_field: Option<&str>, current: Option<&SymbolFrame>) {
        if self.handle_special(node) {
            return;
        }

        if let Some((callee, name)) = self.call_callee(node) {
            let from = current
                .map(|frame| frame.id.clone())
                .unwrap_or_else(|| self.file_id.clone());
            let position = callee.start_position();
            self.call_targets.insert(callee.start_byte());
            self.references.push(ProviderReference {
                from,
                name,
                kind: UcmEdgeKind::Calls,
                file: self.file.relative_path.to_owned(),
                line: to_u32(position.row + 1),
                column: to_u32(position.column + 1),
            });
        }

        let next_frame = self.declaration(node, current);

        if self.is_reference_identifier(node)
            && self.is_reference_position(node, parent_field)
            && !self.call_targets.contains(&node.start_byte())
            && let Some(name) = self.node_text(node)
        {
            let from = current
                .map(|frame| frame.id.clone())
                .unwrap_or_else(|| self.file_id.clone());
            let position = node.start_position();
            self.references.push(ProviderReference {
                from,
                name,
                kind: UcmEdgeKind::References,
                file: self.file.relative_path.to_owned(),
                line: to_u32(position.row + 1),
                column: to_u32(position.column + 1),
            });
        }

        let context = next_frame.as_ref().or(current);
        for index in 0..node.child_count() {
            let Some(child) = node.child(index) else {
                continue;
            };
            let field = node.field_name_for_child(index);
            self.visit(child, field, context);
        }
    }

    fn declaration(
        &mut self,
        node: Node<'_>,
        current: Option<&SymbolFrame>,
    ) -> Option<SymbolFrame> {
        let kind = self.declaration_kind(node, current)?;
        let name_node = node.child_by_field_name("name")?;
        let name = self.node_text(name_node)?;
        if name.is_empty() {
            return None;
        }
        let qualified_name = match current {
            Some(parent) => format!("{}.{}", parent.qualified_name, name),
            None => match self.external_method_qualifier(node) {
                Some(qualifier) => format!("{qualifier}.{name}"),
                None => name.clone(),
            },
        };
        let line = to_u32(node.start_position().row + 1);
        let mut attributes = BTreeMap::new();
        if let Some(signature) = self.signature(node) {
            attributes.insert("signature".to_owned(), Value::String(signature));
        }
        if let Some(doc) = self.doc_for_declaration(node) {
            attributes.insert("doc".to_owned(), Value::String(doc));
        }
        let id = UcmNodeId(format!(
            "grammar:{}:{}:{}:{}",
            self.file.relative_path,
            node_kind_key(kind),
            qualified_name,
            line
        ));
        let start = node.start_position();
        let end = node.end_position();
        self.nodes.push(UcmNode {
            id: id.clone(),
            kind,
            name,
            qualified_name: Some(qualified_name.clone()),
            file: self.file.relative_path.to_owned(),
            start_line: to_u32(start.row + 1),
            start_column: to_u32(start.column + 1),
            end_line: to_u32(end.row + 1),
            end_column: to_u32(end.column + 1),
            language: self.file.language.to_owned(),
            origin: UcmOrigin::Grammar,
            confidence: UcmConfidence::Syntactic,
            attributes,
        });

        let (from, edge_kind) = match current {
            Some(parent) => (parent.id.clone(), UcmEdgeKind::Contains),
            None => (self.file_id.clone(), UcmEdgeKind::Defines),
        };
        self.edges.push(UcmEdge {
            from,
            to: id.clone(),
            kind: edge_kind,
            origin: UcmOrigin::Grammar,
            confidence: UcmConfidence::Syntactic,
            attributes: BTreeMap::new(),
        });

        Some(SymbolFrame {
            id,
            kind,
            qualified_name,
        })
    }

    fn declaration_kind(
        &self,
        node: Node<'_>,
        current: Option<&SymbolFrame>,
    ) -> Option<UcmNodeKind> {
        let in_type = current.is_some_and(|frame| frame.kind == UcmNodeKind::Type);
        match self.file.language {
            "typescript" | "tsx" | "javascript" => match node.kind() {
                "function_declaration"
                | "generator_function_declaration"
                | "function_signature" => Some(UcmNodeKind::Function),
                "method_definition" | "abstract_method_signature" | "method_signature" => {
                    Some(UcmNodeKind::Method)
                }
                "class_declaration"
                | "abstract_class_declaration"
                | "interface_declaration"
                | "type_alias_declaration"
                | "enum_declaration" => Some(UcmNodeKind::Type),
                "variable_declarator" if self.is_function_variable(node) => {
                    Some(UcmNodeKind::Function)
                }
                _ => None,
            },
            "python" => match node.kind() {
                "function_definition" => Some(if in_type {
                    UcmNodeKind::Method
                } else {
                    UcmNodeKind::Function
                }),
                "class_definition" => Some(UcmNodeKind::Type),
                _ => None,
            },
            "java" => match node.kind() {
                "class_declaration"
                | "interface_declaration"
                | "enum_declaration"
                | "record_declaration"
                | "annotation_type_declaration" => Some(UcmNodeKind::Type),
                "method_declaration" | "constructor_declaration" => Some(UcmNodeKind::Method),
                _ => None,
            },
            "bash" => match node.kind() {
                "function_definition" => Some(UcmNodeKind::Function),
                _ => None,
            },
            "rust" => match node.kind() {
                "function_item" | "function_signature_item" => {
                    if in_type || self.rust_impl_qualifier(node).is_some() {
                        Some(UcmNodeKind::Method)
                    } else {
                        Some(UcmNodeKind::Function)
                    }
                }
                "struct_item" | "enum_item" | "union_item" | "trait_item" | "type_item" => {
                    Some(UcmNodeKind::Type)
                }
                _ => None,
            },
            "go" => match node.kind() {
                "function_declaration" => Some(UcmNodeKind::Function),
                "method_declaration" => Some(UcmNodeKind::Method),
                "type_spec" | "type_alias" => Some(UcmNodeKind::Type),
                _ => None,
            },
            _ => None,
        }
    }

    fn is_function_variable(&self, node: Node<'_>) -> bool {
        let Some(name) = node.child_by_field_name("name") else {
            return false;
        };
        if name.kind() != "identifier" {
            return false;
        }
        node.child_by_field_name("value")
            .is_some_and(|value| matches!(value.kind(), "arrow_function" | "function_expression"))
    }

    fn signature(&self, node: Node<'_>) -> Option<String> {
        let mut end = node.end_byte();
        if let Some(body) = node.child_by_field_name("body") {
            end = body.start_byte();
        } else if node.kind() == "variable_declarator"
            && let Some(value) = node.child_by_field_name("value")
            && let Some(body) = value.child_by_field_name("body")
        {
            end = body.start_byte();
        }
        let signature = self.file.text.get(node.start_byte()..end)?.trim();
        if signature.is_empty() {
            None
        } else {
            Some(signature.chars().take(1024).collect())
        }
    }

    fn doc_for_declaration(&self, node: Node<'_>) -> Option<String> {
        let anchor = self.doc_anchor(node);
        let mut next_start_row = anchor.start_position().row;
        let mut cursor = anchor.prev_named_sibling();
        let mut comments = Vec::new();
        while let Some(sibling) = cursor {
            if !sibling.kind().contains("comment") {
                break;
            }
            if sibling.end_position().row + 1 < next_start_row {
                break;
            }
            if let Some(text) = self.node_text(sibling)
                && !text.trim_start().starts_with("#!")
            {
                comments.push(text);
            }
            next_start_row = sibling.start_position().row;
            cursor = sibling.prev_named_sibling();
        }
        comments.reverse();
        let doc = comments.join("\n");
        let doc = doc.trim();
        if doc.is_empty() {
            None
        } else {
            Some(doc.chars().take(4096).collect())
        }
    }

    fn doc_anchor<'tree>(&self, node: Node<'tree>) -> Node<'tree> {
        let mut anchor = node;
        while let Some(parent) = anchor.parent() {
            if matches!(
                parent.kind(),
                "export_statement"
                    | "lexical_declaration"
                    | "variable_declaration"
                    | "decorated_definition"
            ) {
                anchor = parent;
            } else {
                break;
            }
        }
        anchor
    }

    fn handle_special(&mut self, node: Node<'_>) -> bool {
        match self.file.language {
            "typescript" | "tsx" | "javascript" => match node.kind() {
                "import_statement" => {
                    if let Some(source) = node.child_by_field_name("source")
                        && let Some(name) = self.unquoted(source)
                    {
                        self.add_import(node, name);
                    }
                    true
                }
                "export_statement" if node.child_by_field_name("source").is_some() => {
                    if let Some(source) = node.child_by_field_name("source")
                        && let Some(name) = self.unquoted(source)
                    {
                        self.add_import(node, name);
                    }
                    true
                }
                _ => false,
            },
            "python" => match node.kind() {
                "import_statement" => {
                    self.python_import_statement(node);
                    true
                }
                "import_from_statement" => {
                    self.python_import_from_statement(node);
                    true
                }
                _ => false,
            },
            "java" => match node.kind() {
                "package_declaration" => true,
                "import_declaration" => {
                    if let Some(name) = self.java_import_name(node) {
                        self.add_import(node, name);
                    }
                    true
                }
                _ => false,
            },
            "rust" => match node.kind() {
                "use_declaration" => {
                    if let Some(argument) = node.child_by_field_name("argument")
                        && let Some(text) = self.node_text(argument)
                    {
                        let name = text.trim();
                        if !name.is_empty() {
                            self.add_import(node, name.to_owned());
                        }
                    }
                    true
                }
                _ => false,
            },
            "go" => match node.kind() {
                "import_declaration" => {
                    self.go_import_declaration(node);
                    true
                }
                _ => false,
            },
            _ => false,
        }
    }

    fn python_import_statement(&mut self, node: Node<'_>) {
        let mut added = false;
        for index in 0..node.child_count() {
            let Some(child) = node.child(index) else {
                continue;
            };
            let is_name = node.field_name_for_child(index) == Some("name");
            if !is_name {
                continue;
            }
            let name_node = if child.kind() == "aliased_import" {
                child.child_by_field_name("name").unwrap_or(child)
            } else {
                child
            };
            if let Some(name) = self.node_text(name_node) {
                self.add_import(node, name);
                added = true;
            }
        }
        if !added && let Some(text) = self.node_text(node) {
            for spec in python_import_fallback(&text) {
                self.add_import(node, spec);
            }
        }
    }

    fn python_import_from_statement(&mut self, node: Node<'_>) {
        let module = node
            .child_by_field_name("module_name")
            .and_then(|module| self.node_text(module))
            .or_else(|| {
                let text = self.node_text(node)?;
                python_from_fallback(&text)
            });
        if let Some(module) = module {
            self.add_import(node, module);
        }
    }

    fn java_import_name(&self, node: Node<'_>) -> Option<String> {
        let text = self.node_text(node)?;
        java_import_fallback(&text)
    }

    fn add_import(&mut self, node: Node<'_>, name: String) {
        let position = node.start_position();
        self.references.push(ProviderReference {
            from: self.file_id.clone(),
            name,
            kind: UcmEdgeKind::Imports,
            file: self.file.relative_path.to_owned(),
            line: to_u32(position.row + 1),
            column: to_u32(position.column + 1),
        });
    }

    fn call_callee<'n>(&self, node: Node<'n>) -> Option<(Node<'n>, String)> {
        match self.file.language {
            "typescript" | "tsx" | "javascript" => {
                if node.kind() != "call_expression" {
                    return None;
                }
                let function = node.child_by_field_name("function")?;
                match function.kind() {
                    "identifier" => Some((function, self.node_text(function)?)),
                    "member_expression" => {
                        let property = function.child_by_field_name("property")?;
                        if matches!(
                            property.kind(),
                            "property_identifier" | "private_property_identifier"
                        ) {
                            Some((property, self.node_text(property)?))
                        } else {
                            None
                        }
                    }
                    _ => None,
                }
            }
            "python" => {
                if node.kind() != "call" {
                    return None;
                }
                let function = node.child_by_field_name("function")?;
                match function.kind() {
                    "identifier" => Some((function, self.node_text(function)?)),
                    "attribute" => {
                        let attribute = function.child_by_field_name("attribute")?;
                        Some((attribute, self.node_text(attribute)?))
                    }
                    _ => None,
                }
            }
            "java" => {
                if node.kind() != "method_invocation" {
                    return None;
                }
                let name = node.child_by_field_name("name")?;
                Some((name, self.node_text(name)?))
            }
            "rust" => {
                if node.kind() != "call_expression" {
                    return None;
                }
                let function = node.child_by_field_name("function")?;
                let target = match function.kind() {
                    "identifier" => function,
                    "scoped_identifier" => function.child_by_field_name("name")?,
                    "field_expression" => function.child_by_field_name("field")?,
                    "generic_function" => {
                        let inner = function.child_by_field_name("function")?;
                        match inner.kind() {
                            "identifier" => inner,
                            "scoped_identifier" => inner.child_by_field_name("name")?,
                            _ => return None,
                        }
                    }
                    _ => return None,
                };
                Some((target, self.node_text(target)?))
            }
            "go" => {
                if node.kind() != "call_expression" {
                    return None;
                }
                let function = node.child_by_field_name("function")?;
                let target = match function.kind() {
                    "identifier" => function,
                    "selector_expression" => function.child_by_field_name("field")?,
                    _ => return None,
                };
                Some((target, self.node_text(target)?))
            }
            _ => None,
        }
    }

    fn is_reference_identifier(&self, node: Node<'_>) -> bool {
        match self.file.language {
            "typescript" | "tsx" | "javascript" => {
                matches!(node.kind(), "identifier" | "type_identifier")
            }
            "python" => node.kind() == "identifier",
            "java" => matches!(node.kind(), "identifier" | "type_identifier"),
            "rust" | "go" => matches!(node.kind(), "identifier" | "type_identifier"),
            _ => false,
        }
    }

    fn is_reference_position(&self, node: Node<'_>, parent_field: Option<&str>) -> bool {
        if matches!(
            parent_field,
            Some("property" | "attribute" | "field" | "key" | "label" | "alias")
        ) {
            return false;
        }
        if matches!(
            parent_field,
            Some("parameters" | "parameter" | "type_parameters")
        ) && node.kind() == "identifier"
        {
            return false;
        }
        let Some(parent) = node.parent() else {
            return true;
        };
        if self.is_binding_name(node, parent_field, parent.kind()) {
            return false;
        }
        if parent_field == Some("name") {
            return matches!(
                parent.kind(),
                "jsx_opening_element"
                    | "jsx_self_closing_element"
                    | "annotation"
                    | "marker_annotation"
                    | "scoped_identifier"
                    | "scoped_type_identifier"
                    | "nested_type_identifier"
                    | "qualified_type"
            );
        }
        true
    }

    fn is_binding_name(
        &self,
        node: Node<'_>,
        parent_field: Option<&str>,
        parent_kind: &str,
    ) -> bool {
        if parent_field.is_none()
            && node.kind() == "identifier"
            && matches!(
                parent_kind,
                "formal_parameters"
                    | "parameters"
                    | "lambda_parameters"
                    | "inferred_parameters"
                    | "closure_parameters"
                    | "typed_parameter"
                    | "typed_default_parameter"
                    | "list_splat_pattern"
                    | "dictionary_splat_pattern"
            )
        {
            return true;
        }
        match self.file.language {
            "typescript" | "tsx" | "javascript" => {
                matches!(parent_field, Some("pattern"))
                    && matches!(
                        parent_kind,
                        "required_parameter" | "optional_parameter" | "rest_pattern" | "parameter"
                    )
            }
            "rust" => {
                matches!(parent_field, Some("pattern") | Some("parameter"))
                    && matches!(parent_kind, "parameter" | "closure_parameter")
            }
            _ => false,
        }
    }

    fn node_text(&self, node: Node<'_>) -> Option<String> {
        node.utf8_text(self.file.text.as_bytes())
            .ok()
            .map(str::to_owned)
    }

    fn unquoted(&self, node: Node<'_>) -> Option<String> {
        let text = self.node_text(node)?;
        Some(unquote(&text))
    }

    fn add_entity(
        &mut self,
        node: Node<'_>,
        kind: UcmNodeKind,
        name: String,
        qualified_name: String,
        parent: Option<&SymbolFrame>,
    ) -> SymbolFrame {
        let start = node.start_position();
        let end = node.end_position();
        let line = to_u32(start.row + 1);
        let id = UcmNodeId(format!(
            "grammar:{}:{}:{}:{}",
            self.file.relative_path,
            node_kind_key(kind),
            qualified_name,
            line
        ));
        self.nodes.push(UcmNode {
            id: id.clone(),
            kind,
            name,
            qualified_name: Some(qualified_name.clone()),
            file: self.file.relative_path.to_owned(),
            start_line: to_u32(start.row + 1),
            start_column: to_u32(start.column + 1),
            end_line: to_u32(end.row + 1),
            end_column: to_u32(end.column + 1),
            language: self.file.language.to_owned(),
            origin: UcmOrigin::Grammar,
            confidence: UcmConfidence::Syntactic,
            attributes: BTreeMap::new(),
        });
        let (from, edge_kind) = match parent {
            Some(parent) => (parent.id.clone(), UcmEdgeKind::Contains),
            None => (self.file_id.clone(), UcmEdgeKind::Defines),
        };
        self.edges.push(UcmEdge {
            from,
            to: id.clone(),
            kind: edge_kind,
            origin: UcmOrigin::Grammar,
            confidence: UcmConfidence::Syntactic,
            attributes: BTreeMap::new(),
        });
        SymbolFrame {
            id,
            kind,
            qualified_name,
        }
    }

    fn add_config_key(
        &mut self,
        node: Node<'_>,
        key: &str,
        prefix: &str,
        parent: Option<&SymbolFrame>,
    ) -> SymbolFrame {
        let qualified = if prefix.is_empty() {
            key.to_owned()
        } else {
            format!("{prefix}.{key}")
        };
        self.add_entity(
            node,
            UcmNodeKind::ConfigEntity,
            key.to_owned(),
            qualified,
            parent,
        )
    }

    fn add_provider_reference(
        &mut self,
        from: UcmNodeId,
        node: Node<'_>,
        name: String,
        kind: UcmEdgeKind,
    ) {
        let position = node.start_position();
        self.references.push(ProviderReference {
            from,
            name,
            kind,
            file: self.file.relative_path.to_owned(),
            line: to_u32(position.row + 1),
            column: to_u32(position.column + 1),
        });
    }

    fn visit_yaml(&mut self, node: Node<'_>, parent: Option<&SymbolFrame>, prefix: &str) {
        match node.kind() {
            "block_mapping_pair" | "flow_pair" => {
                let Some(key_node) = node.child_by_field_name("key") else {
                    return;
                };
                let Some(raw) = self.node_text(key_node) else {
                    return;
                };
                let key = unquote(&raw);
                let key = key.trim();
                if key.is_empty() {
                    return;
                }
                let frame = self.add_config_key(node, key, prefix, parent);
                if let Some(value) = node.child_by_field_name("value") {
                    self.visit_yaml(value, Some(&frame), &frame.qualified_name);
                }
            }
            "block_sequence" => {
                let mut index = 0;
                for child in named_children(node) {
                    if child.kind() != "block_sequence_item" {
                        continue;
                    }
                    let next = indexed_prefix(prefix, index);
                    self.visit_yaml(child, parent, &next);
                    index += 1;
                }
            }
            "flow_sequence" => {
                let mut index = 0;
                for child in named_children(node) {
                    if child.kind() == "comment" {
                        continue;
                    }
                    let next = indexed_prefix(prefix, index);
                    self.visit_yaml(child, parent, &next);
                    index += 1;
                }
            }
            "block_sequence_item" => {
                for child in named_children(node) {
                    self.visit_yaml(child, parent, prefix);
                }
            }
            "stream" | "document" | "block_node" | "flow_node" | "block_mapping"
            | "flow_mapping" => {
                for child in named_children(node) {
                    self.visit_yaml(child, parent, prefix);
                }
            }
            "comment" => {}
            _ => {
                for child in named_children(node) {
                    self.visit_yaml(child, parent, prefix);
                }
            }
        }
    }

    fn visit_json(&mut self, node: Node<'_>, parent: Option<&SymbolFrame>, prefix: &str) {
        match node.kind() {
            "pair" => {
                let Some(key_node) = node.child_by_field_name("key") else {
                    return;
                };
                let Some(raw) = self.node_text(key_node) else {
                    return;
                };
                let key = unquote(&raw);
                let key = key.trim();
                if key.is_empty() {
                    return;
                }
                let frame = self.add_config_key(node, key, prefix, parent);
                if let Some(value) = node.child_by_field_name("value") {
                    self.visit_json(value, Some(&frame), &frame.qualified_name);
                }
            }
            "array" => {
                for (index, child) in named_children(node).into_iter().enumerate() {
                    let next = indexed_prefix(prefix, index);
                    self.visit_json(child, parent, &next);
                }
            }
            "object" | "document" => {
                for child in named_children(node) {
                    self.visit_json(child, parent, prefix);
                }
            }
            _ => {}
        }
    }

    fn visit_toml_document(&mut self, document: Node<'_>) {
        let mut array_indices: BTreeMap<String, usize> = BTreeMap::new();
        for child in named_children(document) {
            match child.kind() {
                "table" => {
                    let Some(header) = direct_toml_key_node(child) else {
                        continue;
                    };
                    let segments = self.toml_key_segments(header);
                    let path = segments.join(".");
                    if path.is_empty() {
                        continue;
                    }
                    let name = segments.last().cloned().unwrap_or_else(|| path.clone());
                    let frame =
                        self.add_entity(child, UcmNodeKind::ConfigEntity, name, path.clone(), None);
                    self.visit_toml_table_contents(child, &frame, &path);
                }
                "table_array_element" => {
                    let Some(header) = direct_toml_key_node(child) else {
                        continue;
                    };
                    let segments = self.toml_key_segments(header);
                    let path = segments.join(".");
                    if path.is_empty() {
                        continue;
                    }
                    let count = array_indices.entry(path.clone()).or_insert(0);
                    let index = *count;
                    *count += 1;
                    let qualified = format!("{path}[{index}]");
                    let name = segments.last().cloned().unwrap_or_else(|| path.clone());
                    let frame = self.add_entity(
                        child,
                        UcmNodeKind::ConfigEntity,
                        name,
                        qualified.clone(),
                        None,
                    );
                    self.visit_toml_table_contents(child, &frame, &qualified);
                }
                "pair" => self.visit_toml_pair(child, None, ""),
                _ => {}
            }
        }
    }

    fn visit_toml_table_contents(&mut self, table: Node<'_>, frame: &SymbolFrame, prefix: &str) {
        for child in named_children(table) {
            if child.kind() == "pair" {
                self.visit_toml_pair(child, Some(frame), prefix);
            }
        }
    }

    fn visit_toml_pair(&mut self, pair: Node<'_>, parent: Option<&SymbolFrame>, prefix: &str) {
        let Some(key_node) = direct_toml_key_node(pair) else {
            return;
        };
        let segments = self.toml_key_segments(key_node);
        let path = segments.join(".");
        if path.is_empty() {
            return;
        }
        let name = segments.last().cloned().unwrap_or_else(|| path.clone());
        let qualified = if prefix.is_empty() {
            path.clone()
        } else {
            format!("{prefix}.{path}")
        };
        let frame = self.add_entity(
            pair,
            UcmNodeKind::ConfigEntity,
            name,
            qualified.clone(),
            parent,
        );
        if let Some(value) = direct_toml_value_node(pair) {
            self.visit_toml_value(value, &frame, &qualified);
        }
    }

    fn visit_toml_value(&mut self, node: Node<'_>, parent: &SymbolFrame, prefix: &str) {
        match node.kind() {
            "inline_table" => {
                for child in named_children(node) {
                    if child.kind() == "pair" {
                        self.visit_toml_pair(child, Some(parent), prefix);
                    }
                }
            }
            "array" => {
                for (index, child) in named_children(node).into_iter().enumerate() {
                    let next = indexed_prefix(prefix, index);
                    match child.kind() {
                        "inline_table" => {
                            for pair in named_children(child) {
                                if pair.kind() == "pair" {
                                    self.visit_toml_pair(pair, Some(parent), &next);
                                }
                            }
                        }
                        "array" => self.visit_toml_value(child, parent, &next),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn toml_key_segments(&self, node: Node<'_>) -> Vec<String> {
        match node.kind() {
            "bare_key" => self
                .node_text(node)
                .map(|text| vec![text.trim().to_owned()])
                .unwrap_or_default(),
            "quoted_key" => self
                .node_text(node)
                .map(|text| vec![unquote(&text)])
                .unwrap_or_default(),
            "dotted_key" => named_children(node)
                .into_iter()
                .flat_map(|child| self.toml_key_segments(child))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn visit_hcl(&mut self, node: Node<'_>, current: Option<&SymbolFrame>) {
        match node.kind() {
            "block" => {
                if let Some((block_type, labels)) = self.hcl_block_info(node) {
                    let mut segments = vec![block_type.clone()];
                    segments.extend(labels.iter().cloned());
                    let local_path = segments.join(".");
                    let qualified = match current {
                        Some(parent) => format!("{}.{}", parent.qualified_name, local_path),
                        None => local_path,
                    };
                    let name = labels.last().cloned().unwrap_or_else(|| block_type.clone());
                    let frame =
                        self.add_entity(node, UcmNodeKind::ConfigEntity, name, qualified, current);
                    if block_type == "module"
                        && let Some((source, source_node)) = self.hcl_module_source(node)
                    {
                        self.add_provider_reference(
                            frame.id.clone(),
                            source_node,
                            source,
                            UcmEdgeKind::Imports,
                        );
                    }
                    for child in named_children(node) {
                        if child.kind() == "body" {
                            self.visit_hcl(child, Some(&frame));
                        }
                    }
                } else {
                    for child in named_children(node) {
                        self.visit_hcl(child, current);
                    }
                }
            }
            "expression" => {
                if let Some(name) = self.hcl_traversal_name(node) {
                    let from = current
                        .map(|frame| frame.id.clone())
                        .unwrap_or_else(|| self.file_id.clone());
                    self.add_provider_reference(from, node, name, UcmEdgeKind::ConfigReference);
                }
                for child in named_children(node) {
                    self.visit_hcl(child, current);
                }
            }
            _ => {
                for child in named_children(node) {
                    self.visit_hcl(child, current);
                }
            }
        }
    }

    fn hcl_block_info(&self, node: Node<'_>) -> Option<(String, Vec<String>)> {
        let mut block_type = None;
        let mut labels = Vec::new();
        for child in named_children(node) {
            match child.kind() {
                "identifier" if block_type.is_none() => {
                    block_type = self.node_text(child);
                }
                "string_lit" => {
                    if let Some(label) = self.node_text(child) {
                        labels.push(unquote(&label));
                    }
                }
                "body" => break,
                _ => {}
            }
        }
        let block_type = block_type?;
        if block_type.is_empty() {
            None
        } else {
            Some((block_type, labels))
        }
    }

    fn hcl_traversal_name(&self, node: Node<'_>) -> Option<String> {
        let children = named_children(node);
        if children.len() < 2 || children[0].kind() != "variable_expr" {
            return None;
        }
        let root = named_children(children[0])
            .into_iter()
            .find(|child| child.kind() == "identifier")?;
        let root = self.node_text(root)?;
        if !matches!(root.as_str(), "var" | "module") {
            return None;
        }
        let mut parts = vec![root];
        for child in &children[1..] {
            if child.kind() != "get_attr" {
                return None;
            }
            let attribute = named_children(*child)
                .into_iter()
                .find(|child| child.kind() == "identifier")?;
            parts.push(self.node_text(attribute)?);
        }
        (parts.len() > 1).then(|| parts.join("."))
    }

    fn hcl_module_source<'tree>(&self, block: Node<'tree>) -> Option<(String, Node<'tree>)> {
        let body = named_children(block)
            .into_iter()
            .find(|child| child.kind() == "body")?;
        for attribute in named_children(body)
            .into_iter()
            .filter(|child| child.kind() == "attribute")
        {
            let name = named_children(attribute)
                .into_iter()
                .find(|child| child.kind() == "identifier")
                .and_then(|child| self.node_text(child));
            if name.as_deref().map(str::trim) != Some("source") {
                continue;
            }
            let expression = named_children(attribute)
                .into_iter()
                .find(|child| child.kind() == "expression")?;
            if let Some(found) = self.hcl_string_literal(expression) {
                return Some(found);
            }
        }
        None
    }

    fn hcl_string_literal<'tree>(&self, node: Node<'tree>) -> Option<(String, Node<'tree>)> {
        match node.kind() {
            "string_lit" | "quoted_template" => {
                let text = self.node_text(node)?;
                if text.contains("${") || text.contains("%{") {
                    return None;
                }
                Some((unquote(&text), node))
            }
            "expression" | "literal_value" | "template_expr" => {
                for child in named_children(node) {
                    if let Some(found) = self.hcl_string_literal(child) {
                        return Some(found);
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn visit_markdown_document(&mut self, document: Node<'_>) {
        self.visit_markdown_sections(document, None);
    }

    fn visit_markdown_sections(&mut self, container: Node<'_>, parent: Option<&SymbolFrame>) {
        for child in named_children(container) {
            if child.kind() != "section" {
                continue;
            }
            let heading = named_children(child)
                .into_iter()
                .find(|child| matches!(child.kind(), "atx_heading" | "setext_heading"));
            if let Some(heading) = heading
                && let Some(name) = self.markdown_heading_name(heading)
            {
                let qualified = match parent {
                    Some(parent) => format!("{}.{}", parent.qualified_name, name),
                    None => name.clone(),
                };
                let frame =
                    self.add_entity(child, UcmNodeKind::DocSection, name, qualified, parent);
                self.visit_markdown_sections(child, Some(&frame));
            } else {
                self.visit_markdown_sections(child, parent);
            }
        }
    }

    fn markdown_heading_name(&self, heading: Node<'_>) -> Option<String> {
        let content = heading.child_by_field_name("heading_content")?;
        let name = self.node_text(content)?;
        let name = name.trim();
        if name.is_empty() {
            None
        } else {
            Some(name.to_owned())
        }
    }

    fn external_method_qualifier(&self, node: Node<'_>) -> Option<String> {
        match self.file.language {
            "rust" => self.rust_impl_qualifier(node),
            "go" if node.kind() == "method_declaration" => self.go_receiver_type(node),
            _ => None,
        }
    }

    fn rust_impl_qualifier(&self, node: Node<'_>) -> Option<String> {
        if !matches!(node.kind(), "function_item" | "function_signature_item") {
            return None;
        }
        let parent = node.parent()?;
        if parent.kind() != "declaration_list" {
            return None;
        }
        let impl_node = parent.parent()?;
        if impl_node.kind() != "impl_item" {
            return None;
        }
        let type_node = impl_node.child_by_field_name("type")?;
        self.rust_type_name(type_node)
    }

    fn rust_type_name(&self, node: Node<'_>) -> Option<String> {
        if node.kind() == "type_identifier" {
            return self.node_text(node);
        }
        if node.kind() == "scoped_type_identifier"
            && let Some(name) = node.child_by_field_name("name")
            && let Some(text) = self.node_text(name)
        {
            return Some(text);
        }
        for child in named_children(node) {
            if let Some(name) = self.rust_type_name(child) {
                return Some(name);
            }
        }
        None
    }

    fn go_receiver_type(&self, node: Node<'_>) -> Option<String> {
        let receiver = node.child_by_field_name("receiver")?;
        self.first_type_identifier(receiver)
    }

    fn first_type_identifier(&self, node: Node<'_>) -> Option<String> {
        if node.kind() == "type_identifier" {
            return self.node_text(node);
        }
        for child in named_children(node) {
            if let Some(name) = self.first_type_identifier(child) {
                return Some(name);
            }
        }
        None
    }

    fn go_import_declaration(&mut self, node: Node<'_>) {
        if node.kind() == "import_spec" {
            if let Some(path) = node.child_by_field_name("path")
                && let Some(text) = self.node_text(path)
            {
                let name = unquote(&text);
                if !name.is_empty() {
                    self.add_import(node, name);
                }
            }
            return;
        }
        for child in named_children(node) {
            self.go_import_declaration(child);
        }
    }

    fn visit_sql(&mut self, node: Node<'_>) {
        if matches!(node.kind(), "create_table" | "create_view")
            && let Some(name) = self.sql_object_name(node)
        {
            self.add_entity(node, UcmNodeKind::ConfigEntity, name.clone(), name, None);
        }
        for child in named_children(node) {
            self.visit_sql(child);
        }
    }

    fn sql_object_name(&self, node: Node<'_>) -> Option<String> {
        let objects = named_children(node);
        let object = objects
            .iter()
            .find(|child| child.kind() == "object_reference")
            .or_else(|| objects.iter().find(|child| child.kind() == "identifier"))?;
        let text = self.node_text(*object)?;
        let name = unquote(&text);
        let name = name.trim();
        if name.is_empty() {
            None
        } else {
            Some(name.to_owned())
        }
    }

    fn visit_css(&mut self, node: Node<'_>) {
        if node.kind() == "rule_set" {
            let selectors = named_children(node)
                .into_iter()
                .find(|child| child.kind() == "selectors");
            if let Some(selectors) = selectors
                && let Some(text) = self.node_text(selectors)
            {
                let name = text.trim();
                if !name.is_empty() {
                    self.add_entity(
                        node,
                        UcmNodeKind::ConfigEntity,
                        name.to_owned(),
                        name.to_owned(),
                        None,
                    );
                }
            }
        }
        for child in named_children(node) {
            self.visit_css(child);
        }
    }

    fn visit_html(&mut self, node: Node<'_>) {
        if node.kind() == "element"
            && let Some(id) = self.html_element_id(node)
        {
            self.add_entity(node, UcmNodeKind::ConfigEntity, id.clone(), id, None);
        }
        for child in named_children(node) {
            self.visit_html(child);
        }
    }

    fn html_element_id(&self, element: Node<'_>) -> Option<String> {
        let tag = named_children(element)
            .into_iter()
            .find(|child| matches!(child.kind(), "start_tag" | "self_closing_tag"))?;
        for attribute in named_children(tag)
            .into_iter()
            .filter(|child| child.kind() == "attribute")
        {
            let is_id = named_children(attribute)
                .into_iter()
                .find(|child| child.kind() == "attribute_name")
                .and_then(|child| self.node_text(child))
                .is_some_and(|name| name.trim().eq_ignore_ascii_case("id"));
            if !is_id {
                continue;
            }
            let value_node = named_children(attribute).into_iter().find(|child| {
                matches!(child.kind(), "attribute_value" | "quoted_attribute_value")
            })?;
            let text = self.node_text(value_node)?;
            let value = unquote(&text);
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_owned());
            }
        }
        None
    }
}

fn named_children<'tree>(node: Node<'tree>) -> Vec<Node<'tree>> {
    let mut children = Vec::new();
    for index in 0..node.child_count() {
        if let Some(child) = node.child(index)
            && child.is_named()
        {
            children.push(child);
        }
    }
    children
}

fn indexed_prefix(prefix: &str, index: usize) -> String {
    if prefix.is_empty() {
        format!("[{index}]")
    } else {
        format!("{prefix}[{index}]")
    }
}

fn is_toml_key_kind(kind: &str) -> bool {
    matches!(kind, "bare_key" | "dotted_key" | "quoted_key")
}

fn direct_toml_key_node(node: Node<'_>) -> Option<Node<'_>> {
    named_children(node)
        .into_iter()
        .find(|child| is_toml_key_kind(child.kind()))
}

fn direct_toml_value_node(node: Node<'_>) -> Option<Node<'_>> {
    named_children(node)
        .into_iter()
        .find(|child| !is_toml_key_kind(child.kind()) && child.kind() != "comment")
}

fn unquote(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.len() >= 2 {
        let first = trimmed.as_bytes()[0];
        let last = trimmed.as_bytes()[trimmed.len() - 1];
        if (first == b'"' && last == b'"')
            || (first == b'\'' && last == b'\'')
            || (first == b'`' && last == b'`')
        {
            return trimmed[1..trimmed.len() - 1].to_owned();
        }
    }
    trimmed.to_owned()
}

fn python_import_fallback(text: &str) -> Vec<String> {
    let spec = text.trim().strip_prefix("import").unwrap_or(text).trim();
    spec.split(',')
        .filter_map(|part| {
            let base = part.trim().split(" as ").next()?.trim();
            (!base.is_empty()).then(|| base.to_owned())
        })
        .collect()
}

fn python_from_fallback(text: &str) -> Option<String> {
    let rest = text.trim().strip_prefix("from")?.trim();
    let module = rest.split(" import ").next()?.trim();
    (!module.is_empty()).then(|| module.to_owned())
}

fn java_import_fallback(text: &str) -> Option<String> {
    let rest = text.trim().strip_prefix("import")?.trim_start();
    let rest = if let Some(after) = rest.strip_prefix("static")
        && after.chars().next().is_some_and(char::is_whitespace)
    {
        after.trim_start()
    } else {
        rest
    };
    let rest = rest.strip_suffix(';').unwrap_or(rest).trim();
    (!rest.is_empty()).then(|| rest.to_owned())
}

fn node_kind_key(kind: UcmNodeKind) -> &'static str {
    match kind {
        UcmNodeKind::File => "file",
        UcmNodeKind::Module => "module",
        UcmNodeKind::Namespace => "namespace",
        UcmNodeKind::Type => "type",
        UcmNodeKind::Function => "function",
        UcmNodeKind::Method => "method",
        UcmNodeKind::Field => "field",
        UcmNodeKind::DocSection => "doc_section",
        UcmNodeKind::ConfigEntity => "config_entity",
        UcmNodeKind::Other => "other",
    }
}

fn to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ProviderError, ProviderOutput, ProviderReference, SourceFile};
    use engine_ucm::{UcmEdgeKind, UcmNode, UcmNodeId, UcmNodeKind};

    fn extract(path: &'static str, language: &'static str, text: &'static str) -> ProviderOutput {
        let provider = GrammarProvider::new().unwrap();
        provider
            .extract(&SourceFile {
                relative_path: path,
                language,
                text,
                file_hash: "hash",
            })
            .unwrap()
    }

    fn node<'a>(output: &'a ProviderOutput, name: &str, kind: UcmNodeKind) -> &'a UcmNode {
        output
            .nodes
            .iter()
            .find(|node| node.name == name && node.kind == kind)
            .unwrap_or_else(|| panic!("missing {kind:?} named {name}"))
    }

    fn has_edge(output: &ProviderOutput, from: &str, to: &UcmNodeId, kind: UcmEdgeKind) -> bool {
        output
            .edges
            .iter()
            .any(|edge| edge.from.0 == from && &edge.to == to && edge.kind == kind)
    }

    fn reference<'a>(
        output: &'a ProviderOutput,
        name: &str,
        kind: UcmEdgeKind,
    ) -> &'a ProviderReference {
        output
            .references
            .iter()
            .find(|reference| reference.name == name && reference.kind == kind)
            .unwrap_or_else(|| panic!("missing {kind:?} reference named {name}"))
    }

    #[test]
    fn typescript_extracts_outline_imports_calls_and_references() {
        let output = extract(
            "web/src/orders.ts",
            "typescript",
            r#"import { loadOrder } from "./api";
import type { Order } from "./types";

export function App() {
  const client = new Client();
  loadOrder();
  client.render();
}

class Client {
  render(value: Order) {
    return value;
  }
}

interface Props {
  id: number;
}

type Result = { ok: boolean };
"#,
        );

        let app = node(&output, "App", UcmNodeKind::Function);
        assert_eq!(app.id.0, "grammar:web/src/orders.ts:function:App:4");
        assert_eq!(app.qualified_name.as_deref(), Some("App"));
        assert_eq!(app.start_line, 4);
        assert!(
            app.attributes
                .get("signature")
                .and_then(|value| value.as_str())
                .is_some_and(|signature| signature.contains("function App()"))
        );

        let client = node(&output, "Client", UcmNodeKind::Type);
        assert_eq!(client.qualified_name.as_deref(), Some("Client"));
        let render = node(&output, "render", UcmNodeKind::Method);
        assert_eq!(render.qualified_name.as_deref(), Some("Client.render"));
        assert_eq!(
            render.id.0,
            "grammar:web/src/orders.ts:method:Client.render:11"
        );
        let props = node(&output, "Props", UcmNodeKind::Type);
        assert_eq!(props.qualified_name.as_deref(), Some("Props"));
        let result = node(&output, "Result", UcmNodeKind::Type);
        assert_eq!(result.qualified_name.as_deref(), Some("Result"));

        let file = "file:web/src/orders.ts";
        assert!(has_edge(&output, file, &app.id, UcmEdgeKind::Defines));
        assert!(has_edge(&output, file, &client.id, UcmEdgeKind::Defines));
        assert!(has_edge(
            &output,
            &client.id.0,
            &render.id,
            UcmEdgeKind::Contains
        ));
        assert!(has_edge(&output, file, &props.id, UcmEdgeKind::Defines));
        assert!(has_edge(&output, file, &result.id, UcmEdgeKind::Defines));

        let api_import = reference(&output, "./api", UcmEdgeKind::Imports);
        assert_eq!(api_import.from.0, file);
        assert_eq!(api_import.file, "web/src/orders.ts");
        let types_import = reference(&output, "./types", UcmEdgeKind::Imports);
        assert_eq!(types_import.from.0, file);

        let load_order = reference(&output, "loadOrder", UcmEdgeKind::Calls);
        assert_eq!(load_order.from, app.id);
        let render_call = reference(&output, "render", UcmEdgeKind::Calls);
        assert_eq!(render_call.from, app.id);

        let client_ref = reference(&output, "Client", UcmEdgeKind::References);
        assert_eq!(client_ref.from, app.id);
    }

    #[test]
    fn tsx_extracts_a_jsx_call_from_the_enclosing_function() {
        let output = extract(
            "web/src/View.tsx",
            "tsx",
            r#"import { useEffect } from "react";

export function View() {
  return <button onClick={() => useEffect(() => {}, [])}>Go</button>;
}
"#,
        );

        let view = node(&output, "View", UcmNodeKind::Function);
        assert_eq!(view.id.0, "grammar:web/src/View.tsx:function:View:3");
        assert!(has_edge(
            &output,
            "file:web/src/View.tsx",
            &view.id,
            UcmEdgeKind::Defines
        ));
        assert_eq!(
            reference(&output, "react", UcmEdgeKind::Imports).from.0,
            "file:web/src/View.tsx"
        );
        let call = reference(&output, "useEffect", UcmEdgeKind::Calls);
        assert_eq!(call.from, view.id);
    }

    #[test]
    fn javascript_extracts_outline_imports_and_calls() {
        let output = extract(
            "server/run.js",
            "javascript",
            r#"import { make } from "./factory.js";

export function run() {
  return make();
}

class Store {
  get(id) {
    return id;
  }
}
"#,
        );

        let run = node(&output, "run", UcmNodeKind::Function);
        assert_eq!(run.id.0, "grammar:server/run.js:function:run:3");
        let store = node(&output, "Store", UcmNodeKind::Type);
        assert_eq!(store.qualified_name.as_deref(), Some("Store"));
        let get = node(&output, "get", UcmNodeKind::Method);
        assert_eq!(get.qualified_name.as_deref(), Some("Store.get"));
        assert_eq!(get.id.0, "grammar:server/run.js:method:Store.get:8");

        assert!(has_edge(
            &output,
            "file:server/run.js",
            &run.id,
            UcmEdgeKind::Defines
        ));
        assert!(has_edge(
            &output,
            "file:server/run.js",
            &store.id,
            UcmEdgeKind::Defines
        ));
        assert!(has_edge(
            &output,
            &store.id.0,
            &get.id,
            UcmEdgeKind::Contains
        ));
        assert_eq!(
            reference(&output, "./factory.js", UcmEdgeKind::Imports)
                .from
                .0,
            "file:server/run.js"
        );
        assert_eq!(reference(&output, "make", UcmEdgeKind::Calls).from, run.id);
    }

    #[test]
    fn python_extracts_outline_imports_calls_and_signatures() {
        let output = extract(
            "app/service.py",
            "python",
            r#"from order_store import OrderStore
import os

class OrderService:
    def fetch(self, order_id):
        store = OrderStore()
        return load(store, order_id)

def load(store, order_id):
    return store.get(order_id)
"#,
        );

        let service = node(&output, "OrderService", UcmNodeKind::Type);
        assert_eq!(service.id.0, "grammar:app/service.py:type:OrderService:4");
        assert_eq!(service.qualified_name.as_deref(), Some("OrderService"));
        let fetch = node(&output, "fetch", UcmNodeKind::Method);
        assert_eq!(fetch.qualified_name.as_deref(), Some("OrderService.fetch"));
        assert_eq!(
            fetch.id.0,
            "grammar:app/service.py:method:OrderService.fetch:5"
        );
        assert!(
            fetch
                .attributes
                .get("signature")
                .and_then(|value| value.as_str())
                .is_some_and(|signature| signature.contains("def fetch(self, order_id)"))
        );
        let load = node(&output, "load", UcmNodeKind::Function);
        assert_eq!(load.qualified_name.as_deref(), Some("load"));
        assert_eq!(load.id.0, "grammar:app/service.py:function:load:9");

        assert!(has_edge(
            &output,
            "file:app/service.py",
            &service.id,
            UcmEdgeKind::Defines
        ));
        assert!(has_edge(
            &output,
            &service.id.0,
            &fetch.id,
            UcmEdgeKind::Contains
        ));
        assert!(has_edge(
            &output,
            "file:app/service.py",
            &load.id,
            UcmEdgeKind::Defines
        ));

        assert_eq!(
            reference(&output, "order_store", UcmEdgeKind::Imports)
                .from
                .0,
            "file:app/service.py"
        );
        assert_eq!(
            reference(&output, "os", UcmEdgeKind::Imports).from.0,
            "file:app/service.py"
        );

        assert_eq!(
            reference(&output, "OrderStore", UcmEdgeKind::Calls).from,
            fetch.id
        );
        assert_eq!(
            reference(&output, "load", UcmEdgeKind::Calls).from,
            fetch.id
        );
        assert_eq!(reference(&output, "get", UcmEdgeKind::Calls).from, load.id);
    }

    #[test]
    fn java_extracts_outline_imports_calls_and_references() {
        let output = extract(
            "src/main/java/com/example/OrderController.java",
            "java",
            r#"package com.example;

import java.util.List;
import static com.example.Util.helper;

public class OrderController extends BaseController implements Handler {
    public List<String> loadOrders(int id) {
        return helper(id);
    }

    public void save() {
        Util.helper();
    }
}
"#,
        );

        let class = node(&output, "OrderController", UcmNodeKind::Type);
        assert_eq!(
            class.id.0,
            "grammar:src/main/java/com/example/OrderController.java:type:OrderController:6"
        );
        assert_eq!(class.qualified_name.as_deref(), Some("OrderController"));
        let load_orders = node(&output, "loadOrders", UcmNodeKind::Method);
        assert_eq!(
            load_orders.qualified_name.as_deref(),
            Some("OrderController.loadOrders")
        );
        let save = node(&output, "save", UcmNodeKind::Method);
        assert_eq!(
            save.id.0,
            "grammar:src/main/java/com/example/OrderController.java:method:OrderController.save:11"
        );
        assert!(
            load_orders
                .attributes
                .get("signature")
                .and_then(|value| value.as_str())
                .is_some_and(
                    |signature| signature.contains("public List<String> loadOrders(int id)")
                )
        );

        let file = "file:src/main/java/com/example/OrderController.java";
        assert!(has_edge(&output, file, &class.id, UcmEdgeKind::Defines));
        assert!(has_edge(
            &output,
            &class.id.0,
            &load_orders.id,
            UcmEdgeKind::Contains
        ));
        assert!(has_edge(
            &output,
            &class.id.0,
            &save.id,
            UcmEdgeKind::Contains
        ));

        assert_eq!(
            reference(&output, "java.util.List", UcmEdgeKind::Imports)
                .from
                .0,
            file
        );
        assert_eq!(
            reference(&output, "com.example.Util.helper", UcmEdgeKind::Imports)
                .from
                .0,
            file
        );

        assert_eq!(
            reference(&output, "helper", UcmEdgeKind::Calls).from,
            load_orders.id
        );
        let helper_calls = output
            .references
            .iter()
            .filter(|reference| reference.kind == UcmEdgeKind::Calls && reference.name == "helper")
            .count();
        assert_eq!(helper_calls, 2);

        let base_ref = reference(&output, "BaseController", UcmEdgeKind::References);
        assert_eq!(base_ref.from, class.id);
    }

    #[test]
    fn captures_adjacent_doc_comments_for_wrapped_and_plain_declarations() {
        let output = extract(
            "src/docs.ts",
            "typescript",
            r#"/** Load an order. */
export function load() {
  return true;
}

/** Store an order. */
class Store {}

// Not attached to a declaration because a blank line follows.

function separate() {}
"#,
        );

        let load = node(&output, "load", UcmNodeKind::Function);
        assert!(
            load.attributes
                .get("doc")
                .and_then(|value| value.as_str())
                .is_some_and(|doc| doc.contains("Load an order."))
        );
        let store = node(&output, "Store", UcmNodeKind::Type);
        assert!(
            store
                .attributes
                .get("doc")
                .and_then(|value| value.as_str())
                .is_some_and(|doc| doc.contains("Store an order."))
        );
        let separate = node(&output, "separate", UcmNodeKind::Function);
        assert!(!separate.attributes.contains_key("doc"));

        let java = extract(
            "src/Orders.java",
            "java",
            r#"/** Creates orders. */
public class Orders {
    /** Loads orders. */
    public void load() {}
}
"#,
        );
        let class = node(&java, "Orders", UcmNodeKind::Type);
        assert!(
            class
                .attributes
                .get("doc")
                .and_then(|value| value.as_str())
                .is_some_and(|doc| doc.contains("Creates orders."))
        );
        let method = node(&java, "load", UcmNodeKind::Method);
        assert!(
            method
                .attributes
                .get("doc")
                .and_then(|value| value.as_str())
                .is_some_and(|doc| doc.contains("Loads orders."))
        );
    }

    #[test]
    fn typescript_captures_arrow_function_variables() {
        let output = extract(
            "src/load.ts",
            "typescript",
            r#"const load = async () => {
  return fetch();
};
"#,
        );

        let load = node(&output, "load", UcmNodeKind::Function);
        assert_eq!(load.id.0, "grammar:src/load.ts:function:load:1");
        assert_eq!(load.qualified_name.as_deref(), Some("load"));
        assert!(has_edge(
            &output,
            "file:src/load.ts",
            &load.id,
            UcmEdgeKind::Defines
        ));
        assert_eq!(
            reference(&output, "fetch", UcmEdgeKind::Calls).from,
            load.id
        );
    }

    fn references_from(output: &ProviderOutput, name: &str, from: &UcmNodeId) -> usize {
        output
            .references
            .iter()
            .filter(|reference| {
                reference.name == name
                    && reference.kind == UcmEdgeKind::References
                    && &reference.from == from
            })
            .count()
    }

    #[test]
    fn references_cover_jsx_parameter_types_bounds_defaults_and_operands() {
        let output = extract(
            "web/src/View.tsx",
            "tsx",
            r#"export function combine<T extends Base>(client: Client, unusedParam: Unused, fallback: Other = defaultClient): Result {
  alpha + beta;
  alpha = beta;
  return alpha;
}

export function View() {
  return <Client />;
}
"#,
        );

        let combine = node(&output, "combine", UcmNodeKind::Function);
        let view = node(&output, "View", UcmNodeKind::Function);
        for name in [
            "Base",
            "Client",
            "Unused",
            "Other",
            "defaultClient",
            "alpha",
            "beta",
            "Result",
        ] {
            assert!(references_from(&output, name, &combine.id) > 0, "{name}");
        }
        assert!(references_from(&output, "Client", &view.id) > 0);
        assert!(references_from(&output, "alpha", &combine.id) >= 3);
        assert!(references_from(&output, "beta", &combine.id) >= 2);
        for name in ["client", "unusedParam", "fallback", "T"] {
            assert!(
                output
                    .references
                    .iter()
                    .all(|reference| reference.name != name
                        || reference.kind != UcmEdgeKind::References),
                "unexpected reference {name}"
            );
        }
    }

    #[test]
    fn references_cover_annotations_parameter_types_and_operands() {
        let java = extract(
            "src/Example.java",
            "java",
            r#"class Example {
    @Override
    @pkg.Anno
    public void handle(Client unusedParam, Other otherParam) {
        alpha + beta;
        alpha = beta;
    }
}
"#,
        );
        let java_handle = node(&java, "handle", UcmNodeKind::Method);
        for name in ["Override", "Anno", "Client", "Other", "alpha", "beta"] {
            assert!(references_from(&java, name, &java_handle.id) > 0, "{name}");
        }
        for name in ["Example", "handle", "unusedParam", "otherParam"] {
            assert!(
                java.references
                    .iter()
                    .all(|reference| reference.name != name
                        || reference.kind != UcmEdgeKind::References),
                "unexpected Java reference {name}"
            );
        }

        let python = extract(
            "app/handler.py",
            "python",
            r#"def handle(unused_param: Client, other: Other = fallback):
    alpha + beta
    alpha = beta
    return alpha
"#,
        );
        let python_handle = node(&python, "handle", UcmNodeKind::Function);
        for name in ["Client", "Other", "fallback", "alpha", "beta"] {
            assert!(
                references_from(&python, name, &python_handle.id) > 0,
                "{name}"
            );
        }
        for name in ["handle", "unused_param", "other"] {
            assert!(
                python
                    .references
                    .iter()
                    .all(|reference| reference.name != name
                        || reference.kind != UcmEdgeKind::References),
                "unexpected Python reference {name}"
            );
        }
    }

    #[test]
    fn references_cover_rust_and_go_parameter_types_bounds_and_operands() {
        let rust = extract(
            "src/lib.rs",
            "rust",
            r#"fn handle<T: Bound>(unused_param: Client, other: Other) {
    alpha + beta;
    alpha = beta;
}
"#,
        );
        let rust_handle = node(&rust, "handle", UcmNodeKind::Function);
        for name in ["Bound", "Client", "Other", "alpha", "beta"] {
            assert!(references_from(&rust, name, &rust_handle.id) > 0, "{name}");
        }
        for name in ["handle", "T", "unused_param", "other"] {
            assert!(
                rust.references
                    .iter()
                    .all(|reference| reference.name != name
                        || reference.kind != UcmEdgeKind::References),
                "unexpected Rust reference {name}"
            );
        }

        let go = extract(
            "cmd/main.go",
            "go",
            r#"package p
func handle(unusedParam Client, other Other) {
    if alpha + beta > 0 {
        alpha = beta
    }
}
"#,
        );
        let go_handle = node(&go, "handle", UcmNodeKind::Function);
        for name in ["Client", "Other", "alpha", "beta"] {
            assert!(references_from(&go, name, &go_handle.id) > 0, "{name}");
        }
        for name in ["handle", "unusedParam", "other"] {
            assert!(
                go.references
                    .iter()
                    .all(|reference| reference.name != name
                        || reference.kind != UcmEdgeKind::References),
                "unexpected Go reference {name}"
            );
        }
    }

    #[test]
    fn malformed_grammar_input_is_a_parse_failure() {
        let provider = GrammarProvider::new().unwrap();
        let source = SourceFile {
            relative_path: "src/broken.ts",
            language: "typescript",
            text: "export function broken( {",
            file_hash: "hash",
        };
        assert!(matches!(
            provider.extract(&source),
            Err(ProviderError::ParseFailed(_))
        ));
    }

    #[test]
    fn partial_parse_keeps_valid_symbols_from_a_file_with_syntax_errors() {
        let provider = GrammarProvider::new().unwrap();
        let source = SourceFile {
            relative_path: "src/partial.ts",
            language: "typescript",
            text: "export function kept() { return 1; }\nexport function broken( {\n",
            file_hash: "hash",
        };
        let output = provider
            .extract(&source)
            .expect("valid symbols should survive a syntax error elsewhere");
        assert!(output.partial_parse);
        assert!(
            output
                .nodes
                .iter()
                .any(|node| node.kind == UcmNodeKind::Function && node.name == "kept"),
            "{:?}",
            output.nodes
        );
    }
}

#[cfg(test)]
mod config_tests {
    use super::*;
    use crate::{ProviderOutput, ProviderReference, SourceFile};
    use engine_ucm::{UcmEdgeKind, UcmNode, UcmNodeId, UcmNodeKind};

    fn extract(path: &'static str, language: &'static str, text: &'static str) -> ProviderOutput {
        let provider = GrammarProvider::new().unwrap();
        provider
            .extract(&SourceFile {
                relative_path: path,
                language,
                text,
                file_hash: "hash",
            })
            .unwrap()
    }

    fn entity<'a>(output: &'a ProviderOutput, qualified_name: &str) -> &'a UcmNode {
        output
            .nodes
            .iter()
            .find(|node| node.qualified_name.as_deref() == Some(qualified_name))
            .unwrap_or_else(|| {
                panic!(
                    "missing config entity {qualified_name}\n{:#?}",
                    output.nodes
                )
            })
    }

    fn has_edge(output: &ProviderOutput, from: &str, to: &UcmNodeId, kind: UcmEdgeKind) -> bool {
        output
            .edges
            .iter()
            .any(|edge| edge.from.0 == from && &edge.to == to && edge.kind == kind)
    }

    fn reference<'a>(
        output: &'a ProviderOutput,
        name: &str,
        kind: UcmEdgeKind,
    ) -> &'a ProviderReference {
        output
            .references
            .iter()
            .find(|reference| reference.name == name && reference.kind == kind)
            .unwrap_or_else(|| {
                panic!(
                    "missing {kind:?} reference named {name}\n{:#?}",
                    output.references
                )
            })
    }

    #[test]
    fn yaml_nesting_includes_sequences_and_qualified_names() {
        let output = extract(
            "config/app.yaml",
            "yaml",
            r#"services:
  api:
    image: "app:latest"
    ports:
      - 8080
    env:
      LOG_LEVEL: debug
instances:
  - name: one
  - name: two
"#,
        );

        let services = entity(&output, "services");
        assert_eq!(services.kind, UcmNodeKind::ConfigEntity);
        assert_eq!(
            services.id.0,
            "grammar:config/app.yaml:config_entity:services:1"
        );
        assert_eq!(services.name, "services");
        let image = entity(&output, "services.api.image");
        assert_eq!(image.kind, UcmNodeKind::ConfigEntity);
        assert_eq!(
            image.id.0,
            "grammar:config/app.yaml:config_entity:services.api.image:3"
        );
        assert_eq!(image.name, "image");
        let log_level = entity(&output, "services.api.env.LOG_LEVEL");
        assert_eq!(log_level.start_line, 7);
        let instances = entity(&output, "instances");
        let first = entity(&output, "instances[0].name");
        let second = entity(&output, "instances[1].name");
        assert_eq!(first.name, "name");
        assert_eq!(second.name, "name");
        assert_eq!(first.start_line, 9);
        assert_eq!(second.start_line, 10);

        let file = "file:config/app.yaml";
        assert!(has_edge(&output, file, &services.id, UcmEdgeKind::Defines));
        assert!(has_edge(
            &output,
            &services.id.0,
            &entity(&output, "services.api").id,
            UcmEdgeKind::Contains
        ));
        assert!(has_edge(
            &output,
            &entity(&output, "services.api").id.0,
            &image.id,
            UcmEdgeKind::Contains
        ));
        assert!(has_edge(
            &output,
            &entity(&output, "services.api.env").id.0,
            &log_level.id,
            UcmEdgeKind::Contains
        ));
        assert!(has_edge(
            &output,
            &instances.id.0,
            &first.id,
            UcmEdgeKind::Contains
        ));
        assert!(has_edge(
            &output,
            &instances.id.0,
            &second.id,
            UcmEdgeKind::Contains
        ));
    }

    #[test]
    fn hcl_blocks_labels_and_variable_references_are_structural() {
        let output = extract(
            "infra/main.tf",
            "hcl",
            r#"variable "bucket_name" {
  type = string
}

resource "aws_s3_bucket" "logs" {
  bucket = var.bucket_name
  lifecycle {
    prevent_destroy = true
  }
}

module "vpc" {
  source = "./modules/vpc"
  cidr   = var.vpc_cidr
  name   = module.network.id
}
"#,
        );

        let variable = entity(&output, "variable.bucket_name");
        assert_eq!(variable.kind, UcmNodeKind::ConfigEntity);
        assert_eq!(variable.name, "bucket_name");
        assert_eq!(
            variable.id.0,
            "grammar:infra/main.tf:config_entity:variable.bucket_name:1"
        );
        let resource = entity(&output, "resource.aws_s3_bucket.logs");
        assert_eq!(resource.name, "logs");
        assert_eq!(resource.start_line, 5);
        let lifecycle = entity(&output, "resource.aws_s3_bucket.logs.lifecycle");
        assert_eq!(lifecycle.name, "lifecycle");
        let module = entity(&output, "module.vpc");
        assert_eq!(module.name, "vpc");

        let file = "file:infra/main.tf";
        assert!(has_edge(&output, file, &variable.id, UcmEdgeKind::Defines));
        assert!(has_edge(&output, file, &resource.id, UcmEdgeKind::Defines));
        assert!(has_edge(&output, file, &module.id, UcmEdgeKind::Defines));
        assert!(has_edge(
            &output,
            &resource.id.0,
            &lifecycle.id,
            UcmEdgeKind::Contains
        ));

        let source = reference(&output, "./modules/vpc", UcmEdgeKind::Imports);
        assert_eq!(source.from, module.id);
        let bucket_ref = reference(&output, "var.bucket_name", UcmEdgeKind::ConfigReference);
        assert_eq!(bucket_ref.from, resource.id);
        let cidr_ref = reference(&output, "var.vpc_cidr", UcmEdgeKind::ConfigReference);
        assert_eq!(cidr_ref.from, module.id);
        let module_ref = reference(&output, "module.network.id", UcmEdgeKind::ConfigReference);
        assert_eq!(module_ref.from, module.id);
    }

    #[test]
    fn hcl_module_source_only_uses_a_literal_string_value() {
        let output = extract(
            "infra/modules.tf",
            "hcl",
            r#"module "computed" {
  source = format("%s/modules/vpc", var.root)
}

module "literal" {
  source = "./modules/literal"
}
"#,
        );

        assert!(
            !output
                .references
                .iter()
                .any(|reference| reference.kind == UcmEdgeKind::Imports
                    && reference.name == "%s/modules/vpc"),
            "a string inside a function call must not be treated as an import"
        );
        assert!(
            output
                .references
                .iter()
                .any(|reference| reference.kind == UcmEdgeKind::Imports
                    && reference.name == "./modules/literal")
        );
    }

    #[test]
    fn json_objects_sequences_and_qualified_names() {
        let output = extract(
            "data/config.json",
            "json",
            r#"{
  "services": {
    "api": {
      "image": "app",
      "ports": [8080]
    }
  },
  "items": [
    {"name": "one"},
    {"name": "two"}
  ]
}
"#,
        );

        let services = entity(&output, "services");
        assert_eq!(services.kind, UcmNodeKind::ConfigEntity);
        assert_eq!(
            services.id.0,
            "grammar:data/config.json:config_entity:services:2"
        );
        assert_eq!(services.name, "services");
        let image = entity(&output, "services.api.image");
        assert_eq!(image.start_line, 4);
        let ports = entity(&output, "services.api.ports");
        assert_eq!(ports.start_line, 5);
        let items = entity(&output, "items");
        let one = entity(&output, "items[0].name");
        let two = entity(&output, "items[1].name");
        assert_eq!(one.start_line, 9);
        assert_eq!(two.start_line, 10);

        let file = "file:data/config.json";
        assert!(has_edge(&output, file, &services.id, UcmEdgeKind::Defines));
        assert!(has_edge(
            &output,
            &services.id.0,
            &entity(&output, "services.api").id,
            UcmEdgeKind::Contains
        ));
        assert!(has_edge(
            &output,
            &items.id.0,
            &one.id,
            UcmEdgeKind::Contains
        ));
    }

    #[test]
    fn toml_tables_dotted_keys_and_inline_tables() {
        let output = extract(
            "data/settings.toml",
            "toml",
            r#"[package]
name = "demo"
version.workspace = true

[dependencies]
serde = { version = "1", features = ["derive"] }
local = { path = "../local" }

[[bin]]
name = "engine"
"#,
        );

        let package = entity(&output, "package");
        assert_eq!(package.kind, UcmNodeKind::ConfigEntity);
        assert_eq!(
            package.id.0,
            "grammar:data/settings.toml:config_entity:package:1"
        );
        assert_eq!(package.name, "package");
        let name = entity(&output, "package.name");
        assert_eq!(name.name, "name");
        assert_eq!(name.start_line, 2);
        let dotted = entity(&output, "package.version.workspace");
        assert_eq!(dotted.name, "workspace");
        assert_eq!(dotted.start_line, 3);
        let dependencies = entity(&output, "dependencies");
        let serde = entity(&output, "dependencies.serde");
        let version = entity(&output, "dependencies.serde.version");
        let features = entity(&output, "dependencies.serde.features");
        let path = entity(&output, "dependencies.local.path");
        let bin = entity(&output, "bin[0]");
        let bin_name = entity(&output, "bin[0].name");
        assert_eq!(bin.start_line, 9);
        assert_eq!(bin_name.start_line, 10);

        assert!(has_edge(
            &output,
            "file:data/settings.toml",
            &package.id,
            UcmEdgeKind::Defines
        ));
        assert!(has_edge(
            &output,
            &package.id.0,
            &name.id,
            UcmEdgeKind::Contains
        ));
        assert!(has_edge(
            &output,
            &package.id.0,
            &dotted.id,
            UcmEdgeKind::Contains
        ));
        assert!(has_edge(
            &output,
            &dependencies.id.0,
            &serde.id,
            UcmEdgeKind::Contains
        ));
        assert!(has_edge(
            &output,
            &serde.id.0,
            &version.id,
            UcmEdgeKind::Contains
        ));
        assert!(has_edge(
            &output,
            &serde.id.0,
            &features.id,
            UcmEdgeKind::Contains
        ));
        assert!(has_edge(
            &output,
            &entity(&output, "dependencies.local").id.0,
            &path.id,
            UcmEdgeKind::Contains
        ));
        assert!(has_edge(
            &output,
            "file:data/settings.toml",
            &bin.id,
            UcmEdgeKind::Defines
        ));
        assert!(has_edge(
            &output,
            &bin.id.0,
            &bin_name.id,
            UcmEdgeKind::Contains
        ));
    }

    #[test]
    fn markdown_headings_form_a_section_tree() {
        let output = extract(
            "docs/guide.md",
            "markdown",
            r#"# Getting Started

Intro.

## Install

Steps.

### Verify

Run it.

## Usage

Use it.

# Reference
"#,
        );

        let getting_started = entity(&output, "Getting Started");
        assert_eq!(getting_started.kind, UcmNodeKind::DocSection);
        assert_eq!(getting_started.name, "Getting Started");
        assert_eq!(
            getting_started.id.0,
            "grammar:docs/guide.md:doc_section:Getting Started:1"
        );
        let install = entity(&output, "Getting Started.Install");
        assert_eq!(install.kind, UcmNodeKind::DocSection);
        assert_eq!(install.name, "Install");
        assert_eq!(install.start_line, 5);
        let verify = entity(&output, "Getting Started.Install.Verify");
        assert_eq!(verify.start_line, 9);
        let usage = entity(&output, "Getting Started.Usage");
        assert_eq!(usage.start_line, 13);
        let reference_section = entity(&output, "Reference");
        assert_eq!(reference_section.start_line, 17);

        assert!(has_edge(
            &output,
            "file:docs/guide.md",
            &getting_started.id,
            UcmEdgeKind::Defines
        ));
        assert!(has_edge(
            &output,
            &getting_started.id.0,
            &install.id,
            UcmEdgeKind::Contains
        ));
        assert!(has_edge(
            &output,
            &install.id.0,
            &verify.id,
            UcmEdgeKind::Contains
        ));
        assert!(has_edge(
            &output,
            &getting_started.id.0,
            &usage.id,
            UcmEdgeKind::Contains
        ));
        assert!(has_edge(
            &output,
            "file:docs/guide.md",
            &reference_section.id,
            UcmEdgeKind::Defines
        ));
    }

    #[test]
    fn config_grammars_are_advertised() {
        let info = GrammarProvider::new().unwrap().info();
        for language in [
            "yaml", "hcl", "json", "toml", "markdown", "bash", "sql", "html", "css", "rust", "go",
        ] {
            assert!(
                info.languages.iter().any(|candidate| candidate == language),
                "{language}"
            );
        }
    }
}

#[cfg(test)]
mod systems_tests {
    use super::*;
    use crate::{ProviderOutput, ProviderReference, ProviderRegistry, SourceFile};
    use engine_ucm::{UcmEdgeKind, UcmNode, UcmNodeId, UcmNodeKind};

    fn extract(path: &'static str, language: &'static str, text: &'static str) -> ProviderOutput {
        let provider = GrammarProvider::new().unwrap();
        provider
            .extract(&SourceFile {
                relative_path: path,
                language,
                text,
                file_hash: "hash",
            })
            .unwrap()
    }

    fn entity<'a>(output: &'a ProviderOutput, qualified_name: &str) -> &'a UcmNode {
        output
            .nodes
            .iter()
            .find(|node| node.qualified_name.as_deref() == Some(qualified_name))
            .unwrap_or_else(|| panic!("missing entity {qualified_name}\n{:#?}", output.nodes))
    }

    fn has_edge(output: &ProviderOutput, from: &str, to: &UcmNodeId, kind: UcmEdgeKind) -> bool {
        output
            .edges
            .iter()
            .any(|edge| edge.from.0 == from && &edge.to == to && edge.kind == kind)
    }

    fn reference<'a>(
        output: &'a ProviderOutput,
        name: &str,
        kind: UcmEdgeKind,
    ) -> &'a ProviderReference {
        output
            .references
            .iter()
            .find(|reference| reference.name == name && reference.kind == kind)
            .unwrap_or_else(|| {
                panic!(
                    "missing {kind:?} reference named {name}\n{:#?}",
                    output.references
                )
            })
    }

    #[test]
    fn registry_keeps_a_text_file_fact_for_each_new_grammar() {
        let registry = ProviderRegistry::new().unwrap();
        for (language, path, text) in [
            ("bash", "scripts/run.sh", "greet() { echo hi; }\n"),
            ("rust", "src/main.rs", "fn main() {}\n"),
            ("go", "cmd/main.go", "package main\n"),
            ("sql", "db/schema.sql", "CREATE TABLE t (id INT);\n"),
            ("html", "web/index.html", "<html><body></body></html>\n"),
            ("css", "web/app.css", "a { color: red; }\n"),
        ] {
            let file = SourceFile {
                relative_path: path,
                language,
                text,
                file_hash: "hash",
            };
            let run = registry.extract_all(&file);
            assert!(run.failures.is_empty(), "{language}: {:?}", run.failures);
            assert!(
                run.outputs.iter().any(|(info, output)| {
                    info.id == "text"
                        && output
                            .nodes
                            .iter()
                            .any(|node| node.id.0 == format!("file:{path}"))
                }),
                "{language} lost its text file fact"
            );
            assert!(
                run.outputs.iter().any(|(info, _)| info.id == "tree-sitter"),
                "{language} did not run the grammar provider"
            );
        }
    }

    #[test]
    fn bash_function_definitions_are_functions() {
        let output = extract(
            "scripts/run.sh",
            "bash",
            r#"#!/usr/bin/env bash
greet() {
  echo "hello"
}
greet "world"
"#,
        );

        let greet = entity(&output, "greet");
        assert_eq!(greet.kind, UcmNodeKind::Function);
        assert_eq!(greet.name, "greet");
        assert_eq!(greet.id.0, "grammar:scripts/run.sh:function:greet:2");
        assert_eq!(greet.start_line, 2);
        assert!(has_edge(
            &output,
            "file:scripts/run.sh",
            &greet.id,
            UcmEdgeKind::Defines
        ));
        assert!(!greet.attributes.contains_key("doc"));
    }

    #[test]
    fn rust_defines_types_functions_imports_and_calls() {
        let output = extract(
            "src/service.rs",
            "rust",
            r#"use std::fs::File;

struct Service {
    name: String,
}

impl Service {
    fn new(name: String) -> Self {
        Self { name }
    }

    fn run(&self) {
        File::open("x");
        helper();
    }
}

fn helper() {}
"#,
        );

        let service = entity(&output, "Service");
        assert_eq!(service.kind, UcmNodeKind::Type);
        assert_eq!(service.id.0, "grammar:src/service.rs:type:Service:3");
        let new = entity(&output, "Service.new");
        assert_eq!(new.kind, UcmNodeKind::Method);
        assert_eq!(new.id.0, "grammar:src/service.rs:method:Service.new:8");
        let run = entity(&output, "Service.run");
        assert_eq!(run.kind, UcmNodeKind::Method);
        assert_eq!(run.id.0, "grammar:src/service.rs:method:Service.run:12");
        let helper = entity(&output, "helper");
        assert_eq!(helper.kind, UcmNodeKind::Function);
        assert_eq!(helper.id.0, "grammar:src/service.rs:function:helper:18");

        let file = "file:src/service.rs";
        assert!(has_edge(&output, file, &service.id, UcmEdgeKind::Defines));
        assert!(has_edge(&output, file, &new.id, UcmEdgeKind::Defines));
        assert!(has_edge(&output, file, &run.id, UcmEdgeKind::Defines));
        assert!(has_edge(&output, file, &helper.id, UcmEdgeKind::Defines));

        assert_eq!(
            reference(&output, "std::fs::File", UcmEdgeKind::Imports)
                .from
                .0,
            file
        );
        assert_eq!(reference(&output, "open", UcmEdgeKind::Calls).from, run.id);
        assert_eq!(
            reference(&output, "helper", UcmEdgeKind::Calls).from,
            run.id
        );
    }

    #[test]
    fn go_defines_types_functions_imports_and_calls() {
        let output = extract(
            "cmd/service.go",
            "go",
            r#"package main

import (
    "fmt"
    m "example.com/mod"
)

type Service struct {
    name string
}

func NewService(name string) *Service {
    return &Service{name: name}
}

func (s *Service) Run() {
    fmt.Println(s.name)
    helper()
}

func helper() {}
"#,
        );

        let service = entity(&output, "Service");
        assert_eq!(service.kind, UcmNodeKind::Type);
        assert_eq!(service.id.0, "grammar:cmd/service.go:type:Service:8");
        let new_service = entity(&output, "NewService");
        assert_eq!(new_service.kind, UcmNodeKind::Function);
        assert_eq!(
            new_service.id.0,
            "grammar:cmd/service.go:function:NewService:12"
        );
        let run = entity(&output, "Service.Run");
        assert_eq!(run.kind, UcmNodeKind::Method);
        assert_eq!(run.id.0, "grammar:cmd/service.go:method:Service.Run:16");
        let helper = entity(&output, "helper");
        assert_eq!(helper.id.0, "grammar:cmd/service.go:function:helper:21");

        let file = "file:cmd/service.go";
        assert!(has_edge(&output, file, &service.id, UcmEdgeKind::Defines));
        assert!(has_edge(
            &output,
            file,
            &new_service.id,
            UcmEdgeKind::Defines
        ));
        assert!(has_edge(&output, file, &run.id, UcmEdgeKind::Defines));
        assert!(has_edge(&output, file, &helper.id, UcmEdgeKind::Defines));

        assert_eq!(reference(&output, "fmt", UcmEdgeKind::Imports).from.0, file);
        assert_eq!(
            reference(&output, "example.com/mod", UcmEdgeKind::Imports)
                .from
                .0,
            file
        );
        assert_eq!(
            reference(&output, "Println", UcmEdgeKind::Calls).from,
            run.id
        );
        assert_eq!(
            reference(&output, "helper", UcmEdgeKind::Calls).from,
            run.id
        );
    }

    #[test]
    fn sql_defines_tables_and_views() {
        let output = extract(
            "db/schema.sql",
            "sql",
            r#"CREATE TABLE orders (
  id INTEGER PRIMARY KEY,
  total NUMERIC
);
CREATE VIEW order_totals AS
SELECT customer_id, SUM(total) FROM orders GROUP BY customer_id;
"#,
        );

        let orders = entity(&output, "orders");
        assert_eq!(orders.kind, UcmNodeKind::ConfigEntity);
        assert_eq!(orders.id.0, "grammar:db/schema.sql:config_entity:orders:1");
        let totals = entity(&output, "order_totals");
        assert_eq!(totals.kind, UcmNodeKind::ConfigEntity);
        assert_eq!(
            totals.id.0,
            "grammar:db/schema.sql:config_entity:order_totals:5"
        );
        assert!(has_edge(
            &output,
            "file:db/schema.sql",
            &orders.id,
            UcmEdgeKind::Defines
        ));
        assert!(has_edge(
            &output,
            "file:db/schema.sql",
            &totals.id,
            UcmEdgeKind::Defines
        ));
    }

    #[test]
    fn css_rules_become_config_entities() {
        let output = extract(
            "web/app.css",
            "css",
            r#".shell {
  color: red;
}

#app > main:hover {
  padding: 4px;
}
"#,
        );

        let shell = entity(&output, ".shell");
        assert_eq!(shell.kind, UcmNodeKind::ConfigEntity);
        assert_eq!(shell.id.0, "grammar:web/app.css:config_entity:.shell:1");
        let hover = entity(&output, "#app > main:hover");
        assert_eq!(hover.kind, UcmNodeKind::ConfigEntity);
        assert_eq!(hover.start_line, 5);
        assert!(has_edge(
            &output,
            "file:web/app.css",
            &shell.id,
            UcmEdgeKind::Defines
        ));
        assert!(has_edge(
            &output,
            "file:web/app.css",
            &hover.id,
            UcmEdgeKind::Defines
        ));
    }

    #[test]
    fn html_ids_become_config_entities() {
        let output = extract(
            "web/index.html",
            "html",
            r#"<!doctype html>
<html>
  <body>
    <main id="app">
      <button id="load-order">Load</button>
    </main>
  </body>
</html>
"#,
        );

        let app = entity(&output, "app");
        assert_eq!(app.kind, UcmNodeKind::ConfigEntity);
        assert_eq!(app.id.0, "grammar:web/index.html:config_entity:app:4");
        let load = entity(&output, "load-order");
        assert_eq!(load.start_line, 5);
        assert!(has_edge(
            &output,
            "file:web/index.html",
            &app.id,
            UcmEdgeKind::Defines
        ));
        assert!(has_edge(
            &output,
            "file:web/index.html",
            &load.id,
            UcmEdgeKind::Defines
        ));
    }
}
