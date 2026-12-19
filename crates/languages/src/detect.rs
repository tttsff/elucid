use std::path::Path;

pub fn detect_language(relative_path: &str) -> Option<&'static str> {
    let extension = Path::new(relative_path)
        .extension()?
        .to_str()?
        .to_ascii_lowercase();

    match extension.as_str() {
        "tsx" => Some("tsx"),
        "ts" | "mts" | "cts" => Some("typescript"),
        "js" | "mjs" | "cjs" | "jsx" => Some("javascript"),
        _ => None,
    }
}
