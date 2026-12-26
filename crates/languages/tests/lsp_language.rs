use engine_languages::lsp::{LspLanguageId, catalog};

#[test]
fn typescript_catalog_and_wire_ids_use_react_specific_names() {
    let typescript = catalog()
        .iter()
        .find(|entry| entry.id == "typescript")
        .unwrap();
    assert_eq!(
        typescript.languages,
        [
            "typescript",
            "typescriptreact",
            "javascript",
            "javascriptreact"
        ]
    );
    for (path, expected) in [
        ("src/app.ts", "typescript"),
        ("src/app.tsx", "typescriptreact"),
        ("src/app.js", "javascript"),
        ("src/app.jsx", "javascriptreact"),
    ] {
        let id = LspLanguageId::for_path(path).unwrap();
        assert_eq!(id.as_str(), expected);
        assert!(typescript.languages.contains(&id.as_str()));
    }
}

#[test]
fn grammar_names_remain_separate_from_lsp_wire_names() {
    assert_eq!(
        LspLanguageId::for_grammar("tsx"),
        Some(LspLanguageId::TypeScriptReact)
    );
    assert_eq!(
        LspLanguageId::for_grammar("jsx"),
        Some(LspLanguageId::JavaScriptReact)
    );
    assert_eq!(
        LspLanguageId::for_source("README", "tsx"),
        Some(LspLanguageId::TypeScriptReact)
    );
}
