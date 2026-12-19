use super::client::LspSymbol;
use super::position::lsp_position_to_ucm;
use crate::ProviderInfo;
use engine_ucm::{UcmConfidence, UcmGraph, UcmNode, UcmNodeId, UcmNodeKind, UcmOrigin};
use lsp_types::SymbolKind;
use serde_json::json;

const PROVENANCE_KEYS: &[&str] = &[
    "provider.id",
    "provider.version",
    "file.hash",
    "ucm.conflicts",
];

#[derive(Debug, Clone, Copy)]
pub(crate) struct SymbolSource<'a> {
    pub relative_path: &'a str,
    pub language: &'a str,
    pub text: &'a str,
    pub file_hash: &'a str,
}

/// Convert one normalized LSP symbol into a UCM node. Grammar anchors are
/// reused when file, kind, name and start line agree; their non-provenance
/// attributes seed the new fact while UCM insertion preserves the old fact.
pub(crate) fn symbol_node(
    server_id: &str,
    provider: &ProviderInfo,
    source: &SymbolSource<'_>,
    symbol: &LspSymbol,
    grammar: &UcmGraph,
) -> Option<UcmNode> {
    let kind = node_kind(symbol.kind)?;
    let (start_line, start_column) = lsp_position_to_ucm(source.text, symbol.range.start).ok()?;
    let (end_line, end_column) = lsp_position_to_ucm(source.text, symbol.range.end).ok()?;
    let qualified_name = match symbol.container_name.as_deref() {
        Some(container) => format!("{container}.{}", symbol.name),
        None => symbol.name.clone(),
    };
    let anchor = grammar
        .nodes
        .iter()
        .filter(|node| {
            node.file == source.relative_path
                && node.name == symbol.name
                && node.kind == kind
                && node.start_line == start_line
        })
        .min_by(|left, right| left.id.cmp(&right.id));
    let mut attributes = anchor
        .map(|anchor| anchor.attributes.clone())
        .unwrap_or_default();
    for key in PROVENANCE_KEYS {
        attributes.remove(*key);
    }
    if let Some(detail) = &symbol.detail {
        attributes
            .entry("signature".into())
            .or_insert_with(|| json!(detail));
    }
    attributes.insert("provider.id".into(), json!(provider.id));
    attributes.insert("provider.version".into(), json!(provider.version));
    attributes.insert("file.hash".into(), json!(source.file_hash));
    let id = match anchor {
        Some(anchor) => anchor.id.clone(),
        None => UcmNodeId(format!(
            "lsp:{server_id}:{}:{}:{}:{}",
            source.relative_path,
            node_kind_key(kind),
            qualified_name,
            start_line
        )),
    };
    Some(UcmNode {
        id,
        kind,
        name: symbol.name.clone(),
        qualified_name: Some(qualified_name),
        file: source.relative_path.to_owned(),
        start_line,
        start_column,
        end_line,
        end_column,
        language: source.language.to_owned(),
        origin: UcmOrigin::Lsp,
        confidence: UcmConfidence::Resolved,
        attributes,
    })
}

pub(crate) fn node_kind(kind: SymbolKind) -> Option<UcmNodeKind> {
    if kind == SymbolKind::FILE {
        None
    } else if matches!(
        kind,
        SymbolKind::MODULE | SymbolKind::NAMESPACE | SymbolKind::PACKAGE
    ) {
        Some(UcmNodeKind::Module)
    } else if matches!(
        kind,
        SymbolKind::CLASS
            | SymbolKind::ENUM
            | SymbolKind::INTERFACE
            | SymbolKind::STRUCT
            | SymbolKind::TYPE_PARAMETER
    ) {
        Some(UcmNodeKind::Type)
    } else if kind == SymbolKind::FUNCTION {
        Some(UcmNodeKind::Function)
    } else if matches!(kind, SymbolKind::METHOD | SymbolKind::CONSTRUCTOR) {
        Some(UcmNodeKind::Method)
    } else if matches!(
        kind,
        SymbolKind::PROPERTY
            | SymbolKind::FIELD
            | SymbolKind::VARIABLE
            | SymbolKind::CONSTANT
            | SymbolKind::ENUM_MEMBER
    ) {
        Some(UcmNodeKind::Field)
    } else {
        Some(UcmNodeKind::Other)
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProviderCapabilities;
    use lsp_types::{Position, Range, Uri};
    use std::collections::BTreeMap;
    use std::str::FromStr;

    fn provider() -> ProviderInfo {
        ProviderInfo {
            id: "lsp:typescript".into(),
            version: "0.1.0".into(),
            origin: UcmOrigin::Lsp,
            languages: vec!["typescript".into()],
            capabilities: ProviderCapabilities::default(),
        }
    }

    fn symbol(name: &str, kind: SymbolKind, start: Position, end: Position) -> LspSymbol {
        LspSymbol {
            uri: Uri::from_str("file:///repo/web/src/orders.ts").unwrap(),
            name: name.into(),
            kind,
            range: Range::new(start, end),
            selection_range: Range::new(start, end),
            container_name: None,
            detail: Some(format!("detail for {name}")),
        }
    }

    fn source() -> SymbolSource<'static> {
        SymbolSource {
            relative_path: "web/src/orders.ts",
            language: "typescript",
            text: "export interface Order {\n  id: string;\n}\n",
            file_hash: "orders-hash",
        }
    }

    #[test]
    fn maps_lsp_symbol_kinds_and_skips_file_nodes() {
        assert_eq!(node_kind(SymbolKind::INTERFACE), Some(UcmNodeKind::Type));
        assert_eq!(node_kind(SymbolKind::FUNCTION), Some(UcmNodeKind::Function));
        assert_eq!(node_kind(SymbolKind::METHOD), Some(UcmNodeKind::Method));
        assert_eq!(node_kind(SymbolKind::FIELD), Some(UcmNodeKind::Field));
        assert_eq!(node_kind(SymbolKind::MODULE), Some(UcmNodeKind::Module));
        assert_eq!(node_kind(SymbolKind::FILE), None);
        assert_eq!(node_kind(SymbolKind::STRING), Some(UcmNodeKind::Other));
    }

    #[test]
    fn matched_symbols_reuse_grammar_ids_and_non_provenance_attributes() {
        let grammar = UcmGraph {
            nodes: vec![UcmNode {
                id: UcmNodeId("grammar:order".into()),
                kind: UcmNodeKind::Type,
                name: "Order".into(),
                qualified_name: Some("Order".into()),
                file: "web/src/orders.ts".into(),
                start_line: 1,
                start_column: 1,
                end_line: 3,
                end_column: 2,
                language: "typescript".into(),
                origin: UcmOrigin::Grammar,
                confidence: UcmConfidence::Syntactic,
                attributes: BTreeMap::from([
                    ("provider.id".into(), json!("tree-sitter")),
                    ("provider.version".into(), json!("0.1.0")),
                    ("file.hash".into(), json!("old-hash")),
                    ("signature".into(), json!("grammar signature")),
                    ("ucm.conflicts".into(), json!([])),
                ]),
            }],
            edges: vec![],
        };
        let symbol = symbol(
            "Order",
            SymbolKind::INTERFACE,
            Position::new(0, 0),
            Position::new(2, 1),
        );
        let node = symbol_node("typescript", &provider(), &source(), &symbol, &grammar).unwrap();
        assert_eq!(node.id.0, "grammar:order");
        assert_eq!(node.origin, UcmOrigin::Lsp);
        assert_eq!(node.confidence, UcmConfidence::Resolved);
        assert_eq!(node.start_line, 1);
        assert_eq!(node.start_column, 1);
        assert_eq!(node.end_line, 3);
        assert_eq!(node.end_column, 2);
        assert_eq!(node.attributes["provider.id"], "lsp:typescript");
        assert_eq!(node.attributes["provider.version"], "0.1.0");
        assert_eq!(node.attributes["file.hash"], "orders-hash");
        assert_eq!(node.attributes["signature"], "grammar signature");
        assert!(!node.attributes.contains_key("ucm.conflicts"));
    }

    #[test]
    fn unmatched_symbols_get_deterministic_lsp_ids() {
        let symbol = symbol(
            "Order",
            SymbolKind::INTERFACE,
            Position::new(0, 0),
            Position::new(2, 1),
        );
        let node = symbol_node(
            "typescript",
            &provider(),
            &source(),
            &symbol,
            &UcmGraph::default(),
        )
        .unwrap();
        assert_eq!(node.id.0, "lsp:typescript:web/src/orders.ts:type:Order:1");
        assert_eq!(node.attributes["signature"], "detail for Order");
    }
}
