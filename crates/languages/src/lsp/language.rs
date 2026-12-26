use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LspLanguageId {
    TypeScript,
    TypeScriptReact,
    JavaScript,
    JavaScriptReact,
    Python,
    Java,
    Rust,
    Go,
}

impl LspLanguageId {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TypeScript => "typescript",
            Self::TypeScriptReact => "typescriptreact",
            Self::JavaScript => "javascript",
            Self::JavaScriptReact => "javascriptreact",
            Self::Python => "python",
            Self::Java => "java",
            Self::Rust => "rust",
            Self::Go => "go",
        }
    }

    /// LSP wire ids are path-aware. Grammar detection deliberately keeps its
    /// existing `tsx`/`jsx` names for UCM and provider metadata.
    pub fn for_path(path: &str) -> Option<Self> {
        let extension = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
        Some(match extension.as_str() {
            "ts" | "mts" | "cts" => Self::TypeScript,
            "tsx" => Self::TypeScriptReact,
            "js" | "mjs" | "cjs" => Self::JavaScript,
            "jsx" => Self::JavaScriptReact,
            "py" | "pyi" | "pyw" => Self::Python,
            "java" => Self::Java,
            "rs" => Self::Rust,
            "go" => Self::Go,
            _ => return None,
        })
    }

    pub fn for_grammar(language: &str) -> Option<Self> {
        Some(match language {
            "typescript" => Self::TypeScript,
            "tsx" => Self::TypeScriptReact,
            "javascript" => Self::JavaScript,
            "jsx" => Self::JavaScriptReact,
            "python" => Self::Python,
            "java" => Self::Java,
            "rust" => Self::Rust,
            "go" => Self::Go,
            _ => return None,
        })
    }

    pub fn for_source(path: &str, grammar_language: &str) -> Option<Self> {
        Self::for_path(path).or_else(|| Self::for_grammar(grammar_language))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typescript_wire_ids_are_path_aware() {
        for (path, expected) in [
            ("src/app.ts", LspLanguageId::TypeScript),
            ("src/app.tsx", LspLanguageId::TypeScriptReact),
            ("src/app.js", LspLanguageId::JavaScript),
            ("src/app.jsx", LspLanguageId::JavaScriptReact),
        ] {
            assert_eq!(LspLanguageId::for_path(path), Some(expected));
            assert_eq!(
                LspLanguageId::for_path(path).unwrap().as_str(),
                expected.as_str()
            );
        }
        assert_eq!(
            LspLanguageId::for_source("README", "tsx"),
            Some(LspLanguageId::TypeScriptReact)
        );
        assert_eq!(LspLanguageId::for_path("README"), None);
    }
}
