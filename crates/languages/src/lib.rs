pub mod detect;
pub mod grammar;
pub mod lsp;
pub mod provider;
pub mod text;

pub use detect::{detect_language, detect_language_with_content};
pub use grammar::GrammarProvider;
pub use provider::{
    LanguageProvider, ProviderCapabilities, ProviderFailure, ProviderInfo, ProviderRegistry,
    ProviderRun,
};
pub use text::TextProvider;

use engine_ucm::{UcmEdge, UcmEdgeKind, UcmNode, UcmNodeId};
use thiserror::Error;

#[derive(Debug, Clone, Copy)]
pub struct SourceFile<'a> {
    pub relative_path: &'a str,
    pub language: &'a str,
    pub text: &'a str,
    pub file_hash: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderReference {
    pub from: UcmNodeId,
    pub name: String,
    pub kind: UcmEdgeKind,
    pub file: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderOutput {
    pub nodes: Vec<UcmNode>,
    pub edges: Vec<UcmEdge>,
    pub references: Vec<ProviderReference>,
    /// True when the provider recovered facts from input that also had
    /// unparseable regions. The scanner keeps both the recovered facts and an
    /// error state so the parse failure is still visible.
    pub partial_parse: bool,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ProviderError {
    #[error("unsupported language: {0}")]
    UnsupportedLanguage(String),
    #[error("tree-sitter language setup failed: {0}")]
    Language(String),
    #[error("tree-sitter produced no usable tree for {0}")]
    ParseFailed(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_ucm::{UcmConfidence, UcmNode, UcmNodeKind, UcmOrigin};

    fn node<'a>(nodes: &'a [UcmNode], name: &str, kind: UcmNodeKind) -> &'a UcmNode {
        nodes
            .iter()
            .find(|node| node.name == name && node.kind == kind)
            .unwrap_or_else(|| panic!("missing {kind:?} named {name}"))
    }

    #[test]
    fn detect_language_handles_ts_tsx_js_mjs() {
        assert_eq!(detect_language("web/src/App.tsx"), Some("tsx"));
        assert_eq!(detect_language("src/types.ts"), Some("typescript"));
        assert_eq!(detect_language("server.js"), Some("javascript"));
        assert_eq!(detect_language("server.mjs"), Some("javascript"));
        assert_eq!(detect_language("README.md"), Some("markdown"));
    }

    #[test]
    fn grammar_provider_extracts_functions_classes_and_methods() {
        let provider = GrammarProvider::new().unwrap();

        let tsx = SourceFile {
            relative_path: "web/src/App.tsx",
            language: "tsx",
            text: r#"import { useState } from "react";

export function App() {
  return <button>Load order</button>;
}

class Client {
  load(id: number) {
    return id;
  }
}

interface Props {
  id: number;
}

type Result = { ok: boolean };
"#,
            file_hash: "tsx-hash",
        };
        assert!(provider.supports(&tsx));
        let output = provider.extract(&tsx).unwrap();

        let app = node(&output.nodes, "App", UcmNodeKind::Function);
        assert_eq!(app.start_line, 3);
        assert_eq!(app.language, "tsx");
        assert_eq!(app.file, "web/src/App.tsx");
        assert_eq!(app.origin, UcmOrigin::Grammar);
        assert_eq!(app.confidence, UcmConfidence::Syntactic);

        let client = node(&output.nodes, "Client", UcmNodeKind::Type);
        assert_eq!(client.start_line, 7);
        let load = node(&output.nodes, "load", UcmNodeKind::Method);
        assert_eq!(load.start_line, 8);
        let props = node(&output.nodes, "Props", UcmNodeKind::Type);
        assert_eq!(props.start_line, 13);
        let result = node(&output.nodes, "Result", UcmNodeKind::Type);
        assert_eq!(result.start_line, 17);

        let js = SourceFile {
            relative_path: "server.mjs",
            language: "javascript",
            text: r#"function add(a, b) {
  return a + b;
}

class Store {
  get(id) {
    return id;
  }
}
"#,
            file_hash: "js-hash",
        };
        assert!(provider.supports(&js));
        let output = provider.extract(&js).unwrap();

        let add = node(&output.nodes, "add", UcmNodeKind::Function);
        assert_eq!(add.start_line, 1);
        let store = node(&output.nodes, "Store", UcmNodeKind::Type);
        assert_eq!(store.start_line, 5);
        let get = node(&output.nodes, "get", UcmNodeKind::Method);
        assert_eq!(get.start_line, 6);
        assert_eq!(get.language, "javascript");
        assert_eq!(store.origin, UcmOrigin::Grammar);
        assert_eq!(store.confidence, UcmConfidence::Syntactic);
    }

    #[test]
    fn grammar_provider_declares_languages_and_capabilities() {
        let provider = GrammarProvider::new().unwrap();
        let info = provider.info();
        assert_eq!(info.id, "tree-sitter");
        assert_eq!(info.origin, UcmOrigin::Grammar);
        for language in ["typescript", "tsx", "javascript", "python", "java"] {
            assert!(
                info.languages.iter().any(|candidate| candidate == language),
                "{language}"
            );
        }
        assert!(info.capabilities.structure);
        assert!(info.capabilities.symbols);
        assert!(info.capabilities.types);
        assert!(info.capabilities.references);
        assert!(info.capabilities.calls);
        assert!(info.capabilities.docs);
    }

    #[test]
    fn grammar_provider_ignores_unsupported_language() {
        let provider = GrammarProvider::new().unwrap();
        let unsupported = SourceFile {
            relative_path: "legacy.cobol",
            language: "cobol",
            text: "DISPLAY 'hello'.",
            file_hash: "unsupported-hash",
        };
        assert!(!provider.supports(&unsupported));
        assert!(matches!(
            provider.extract(&unsupported),
            Err(ProviderError::UnsupportedLanguage(_))
        ));
    }
}
