/// A known, user-installed language server.
///
/// Catalog entries are data. Adding or removing a server is a catalog change,
/// never a framework/runtime adapter branch in the UCM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LspServerDescriptor {
    pub id: &'static str,
    pub name: &'static str,
    pub languages: &'static [&'static str],
    pub default_command: &'static str,
}

const CATALOG: &[LspServerDescriptor] = &[
    LspServerDescriptor {
        id: "typescript",
        name: "TypeScript language server",
        languages: &[
            "typescript",
            "typescriptreact",
            "javascript",
            "javascriptreact",
        ],
        default_command: "typescript-language-server --stdio",
    },
    LspServerDescriptor {
        id: "python",
        name: "Python language server",
        languages: &["python"],
        default_command: "pyright-langserver --stdio",
    },
    LspServerDescriptor {
        id: "java",
        name: "Java language server",
        languages: &["java"],
        default_command: "jdtls",
    },
    LspServerDescriptor {
        id: "rust",
        name: "Rust language server",
        languages: &["rust"],
        default_command: "rust-analyzer",
    },
    LspServerDescriptor {
        id: "go",
        name: "Go language server",
        languages: &["go"],
        default_command: "gopls",
    },
];

pub fn catalog() -> &'static [LspServerDescriptor] {
    CATALOG
}

pub fn descriptor(id: &str) -> Option<&'static LspServerDescriptor> {
    CATALOG.iter().find(|entry| entry.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_stable_and_ordered() {
        let entries = catalog();
        let ids = entries.iter().map(|entry| entry.id).collect::<Vec<_>>();
        assert_eq!(ids, ["typescript", "python", "java", "rust", "go"]);
    }

    #[test]
    fn descriptors_publish_languages_and_commands() {
        let entries = catalog();
        let typescript = entries
            .iter()
            .find(|entry| entry.id == "typescript")
            .expect("typescript descriptor");
        assert_eq!(typescript.name, "TypeScript language server");
        assert_eq!(
            typescript.languages,
            [
                "typescript",
                "typescriptreact",
                "javascript",
                "javascriptreact"
            ]
        );
        assert_eq!(
            typescript.default_command,
            "typescript-language-server --stdio"
        );

        let python = entries
            .iter()
            .find(|entry| entry.id == "python")
            .expect("python descriptor");
        assert_eq!(python.name, "Python language server");
        assert_eq!(python.languages, ["python"]);
        assert_eq!(python.default_command, "pyright-langserver --stdio");

        let java = entries
            .iter()
            .find(|entry| entry.id == "java")
            .expect("java descriptor");
        assert_eq!(java.default_command, "jdtls");
        let rust = entries
            .iter()
            .find(|entry| entry.id == "rust")
            .expect("rust descriptor");
        assert_eq!(rust.default_command, "rust-analyzer");
        let go = entries
            .iter()
            .find(|entry| entry.id == "go")
            .expect("go descriptor");
        assert_eq!(go.default_command, "gopls");
    }

    #[test]
    fn descriptor_lookup_only_returns_known_ids() {
        assert_eq!(
            descriptor("typescript").map(|entry| entry.id),
            Some("typescript")
        );
        assert_eq!(descriptor("python").map(|entry| entry.id), Some("python"));
        assert!(descriptor("unknown").is_none());
        assert!(descriptor("").is_none());
    }
}
