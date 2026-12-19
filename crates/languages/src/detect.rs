use std::path::Path;

const EXTENSIONS: &[(&str, &str)] = &[
    ("ts", "typescript"),
    ("mts", "typescript"),
    ("cts", "typescript"),
    ("tsx", "tsx"),
    ("js", "javascript"),
    ("mjs", "javascript"),
    ("cjs", "javascript"),
    ("jsx", "javascript"),
    ("py", "python"),
    ("pyi", "python"),
    ("pyw", "python"),
    ("java", "java"),
    ("yaml", "yaml"),
    ("yml", "yaml"),
    ("hcl", "hcl"),
    ("tf", "hcl"),
    ("tfvars", "hcl"),
    ("json", "json"),
    ("toml", "toml"),
    ("md", "markdown"),
    ("markdown", "markdown"),
    ("html", "html"),
    ("htm", "html"),
    ("css", "css"),
    ("sh", "bash"),
    ("bash", "bash"),
    ("zsh", "bash"),
    ("ksh", "bash"),
    ("sql", "sql"),
    ("rs", "rust"),
    ("go", "go"),
];

const FILENAMES: &[(&str, &str)] = &[
    (".bashrc", "bash"),
    (".bash_profile", "bash"),
    (".bash_login", "bash"),
    (".profile", "bash"),
    (".zshrc", "bash"),
    (".zprofile", "bash"),
    (".zshenv", "bash"),
    ("pkgbuild", "bash"),
    ("cargo.lock", "toml"),
];

pub fn detect_language(relative_path: &str) -> Option<&'static str> {
    let path = Path::new(relative_path);

    if let Some(extension) = path.extension().and_then(|value| value.to_str()) {
        let extension = extension.to_ascii_lowercase();
        if let Some((_, language)) = EXTENSIONS
            .iter()
            .find(|(candidate, _)| *candidate == extension.as_str())
        {
            return Some(language);
        }
    }

    let filename = path.file_name()?.to_str()?.to_ascii_lowercase();
    FILENAMES
        .iter()
        .find(|(candidate, _)| *candidate == filename.as_str())
        .map(|(_, language)| *language)
}

pub fn detect_language_with_content(relative_path: &str, text: &str) -> Option<&'static str> {
    detect_language(relative_path)
        .or_else(|| shebang_language(text))
        .or_else(|| content_hint(text))
}

fn shebang_language(text: &str) -> Option<&'static str> {
    let first_line = text.lines().next()?;
    let rest = first_line.strip_prefix("#!")?.trim();
    let mut tokens = rest.split_whitespace();
    let mut command = tokens.next()?;
    if command.rsplit('/').next() == Some("env") {
        command = tokens.find(|token| !token.starts_with('-') && !token.contains('='))?;
    }
    let interpreter = command.rsplit('/').next()?;
    interpreter_language(interpreter)
}

fn interpreter_language(interpreter: &str) -> Option<&'static str> {
    let interpreter = interpreter.to_ascii_lowercase();
    if interpreter.starts_with("python") {
        Some("python")
    } else if matches!(interpreter.as_str(), "node" | "nodejs" | "deno" | "bun") {
        Some("javascript")
    } else if matches!(interpreter.as_str(), "bash" | "sh" | "zsh" | "dash" | "ksh") {
        Some("bash")
    } else {
        None
    }
}

fn content_hint(text: &str) -> Option<&'static str> {
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    let prefix: String = trimmed
        .chars()
        .take(64)
        .collect::<String>()
        .to_ascii_lowercase();
    if prefix.starts_with("<!doctype html") || prefix.starts_with("<html") {
        return Some("html");
    }
    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && serde_json::from_str::<serde_json::Value>(trimmed).is_ok()
    {
        return Some("json");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_cover_the_m1a_pack() {
        for (path, expected) in [
            ("src/app.ts", Some("typescript")),
            ("src/app.tsx", Some("tsx")),
            ("src/app.mjs", Some("javascript")),
            ("src/app.py", Some("python")),
            ("src/App.java", Some("java")),
            ("config/app.yaml", Some("yaml")),
            ("infra/main.tf", Some("hcl")),
            ("data/app.json", Some("json")),
            ("Cargo.toml", Some("toml")),
            ("README.MD", Some("markdown")),
            ("web/index.html", Some("html")),
            ("web/app.css", Some("css")),
            ("src/main.rs", Some("rust")),
            ("cmd/main.go", Some("go")),
            ("db/schema.sql", Some("sql")),
        ] {
            assert_eq!(detect_language(path), expected, "{path}");
        }
        assert_eq!(detect_language("scripts/deploy"), None);
    }

    #[test]
    fn filenames_cover_shell_dotfiles_and_locks() {
        assert_eq!(detect_language("scripts/.bashrc"), Some("bash"));
        assert_eq!(detect_language("scripts/.zshrc"), Some("bash"));
        assert_eq!(detect_language("scripts/PKGBUILD"), Some("bash"));
        assert_eq!(detect_language("Cargo.lock"), Some("toml"));
        assert_eq!(detect_language("notes/file.unknown"), None);
    }

    #[test]
    fn shebangs_are_used_only_without_a_recognised_path() {
        assert_eq!(
            detect_language_with_content("bin/run", "#!/usr/bin/env python3\nprint('x')\n"),
            Some("python")
        );
        assert_eq!(
            detect_language_with_content("bin/run", "#!/usr/bin/python3.12\n"),
            Some("python")
        );
        assert_eq!(
            detect_language_with_content("bin/run", "#!/usr/bin/env -S node --flag\n"),
            Some("javascript")
        );
        assert_eq!(
            detect_language_with_content("bin/run", "#!/bin/bash\n"),
            Some("bash")
        );
        assert_eq!(
            detect_language_with_content("bin/run", "#!/usr/bin/env ruby\n"),
            None
        );
        assert_eq!(
            detect_language_with_content("src/app.ts", "#!/usr/bin/env python3\n"),
            Some("typescript")
        );
    }

    #[test]
    fn conservative_content_hints_cover_json_and_html_only_without_a_path_match() {
        assert_eq!(
            detect_language_with_content("config/blob", "{\"name\": \"value\"}\n"),
            Some("json")
        );
        assert_eq!(
            detect_language_with_content("static/page", "<!DOCTYPE html><html></html>"),
            Some("html")
        );
        assert_eq!(
            detect_language_with_content("static/page", "<html><body></body></html>"),
            Some("html")
        );
        assert_eq!(
            detect_language_with_content("data.conf", "{\"name\": \"value\"}"),
            Some("json")
        );
        assert_eq!(
            detect_language_with_content("data.json", "<html></html>"),
            Some("json")
        );
        assert_eq!(
            detect_language_with_content("notes/readme", "plain prose\n"),
            None
        );
    }
}
