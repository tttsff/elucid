use lsp_types::Uri;
use std::fs;
use std::path::{Component, Path};
use std::str::FromStr;
use thiserror::Error;
use url::Url;

#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum UriError {
    #[error("project file path is empty or absolute: {0}")]
    InvalidRelative(String),
    #[error("could not resolve the project root: {0}")]
    Root(String),
    #[error("project path points outside the project: {0}")]
    Outside(String),
    #[error("could not build a local file URI: {0}")]
    Build(String),
}

/// Build a local `file:` URI for a path below the canonical project root.
pub(crate) fn file_uri(root: &Path, relative_path: &str) -> Result<Uri, UriError> {
    let root = root
        .canonicalize()
        .map_err(|error| UriError::Root(format!("{}: {error}", root.display())))?;
    let relative = Path::new(relative_path);
    if relative_path.is_empty()
        || relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(UriError::InvalidRelative(relative_path.to_owned()));
    }
    let path = root.join(relative);
    if let Some(parent) = path.parent()
        && let Ok(canonical_parent) = parent.canonicalize()
        && !canonical_parent.starts_with(&root)
    {
        return Err(UriError::Outside(path.display().to_string()));
    }
    if fs::symlink_metadata(&path).is_ok() {
        let canonical = path
            .canonicalize()
            .map_err(|error| UriError::Root(format!("{}: {error}", path.display())))?;
        if !canonical.starts_with(&root) {
            return Err(UriError::Outside(path.display().to_string()));
        }
    }
    let url =
        Url::from_file_path(&path).map_err(|()| UriError::Build(path.display().to_string()))?;
    Uri::from_str(url.as_str())
        .map_err(|error| UriError::Build(format!("{}: {error:?}", url.as_str())))
}

/// Map a local `file:` URI below the canonical project root to a
/// project-relative path. The helper checks scope and symlink escapes but
/// intentionally leaves inventory filtering to its caller.
pub(crate) fn relative_from_uri(root: &Path, uri: &Uri) -> Option<String> {
    let root = root.canonicalize().ok()?;
    let url = Url::parse(uri.as_str()).ok()?;
    if url.scheme() != "file"
        || url.query().is_some()
        || url.fragment().is_some()
        || url
            .host_str()
            .is_some_and(|host| !host.is_empty() && host != "localhost")
    {
        return None;
    }
    let path = url.to_file_path().ok()?;
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return None;
    }
    let relative = path.strip_prefix(&root).ok()?;
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return None;
    }
    if let Some(parent) = path.parent()
        && let Ok(canonical_parent) = parent.canonicalize()
        && !canonical_parent.starts_with(&root)
    {
        return None;
    }
    if fs::symlink_metadata(&path).is_ok() {
        let canonical = path.canonicalize().ok()?;
        if !canonical.starts_with(&root) {
            return None;
        }
    }
    let relative = relative.to_str()?;
    Some(relative.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp_types::Uri;
    use std::fs;
    use std::path::Path;
    use std::str::FromStr;
    use tempfile::tempdir;
    use url::Url;

    fn uri_for(path: &Path) -> Uri {
        let url = Url::from_file_path(path).unwrap();
        Uri::from_str(url.as_str()).unwrap()
    }

    #[test]
    fn file_uris_round_trip_spaces_and_percent_encoding() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        let path = root.join("web/src/with space#1.ts");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "export const x = 1;\n").unwrap();
        // macOS tempdirs live under /var, a symlink to /private/var, so use
        // the canonical root for both spellings of the same file.
        let root = root.canonicalize().unwrap();
        let path = root.join("web/src/with space#1.ts");

        let uri = file_uri(&root, "web/src/with space#1.ts").unwrap();
        assert!(uri.as_str().contains("%20"), "{}", uri.as_str());
        assert!(uri.as_str().contains("%23"), "{}", uri.as_str());
        assert_eq!(
            relative_from_uri(&root, &uri).as_deref(),
            Some("web/src/with space#1.ts")
        );
        assert_eq!(
            relative_from_uri(&root, &uri_for(&path)).as_deref(),
            Some("web/src/with space#1.ts")
        );
    }

    #[test]
    fn missing_files_under_the_root_are_left_for_inventory_filtering() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(&root).unwrap();
        let uri = file_uri(&root, "web/src/missing.ts").unwrap();
        assert_eq!(
            relative_from_uri(&root, &uri).as_deref(),
            Some("web/src/missing.ts")
        );
    }

    #[test]
    fn outside_non_file_and_odd_uris_map_to_none() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(&root).unwrap();
        let outside = dir.path().join("outside.ts");
        fs::write(&outside, "export const outside = 1;\n").unwrap();
        assert!(relative_from_uri(&root, &uri_for(&outside)).is_none());

        let web = Uri::from_str("https://example.com/web/src/orders.ts").unwrap();
        assert!(relative_from_uri(&root, &web).is_none());
        let remote_file = Uri::from_str("file://example.com/web/src/orders.ts").unwrap();
        assert!(relative_from_uri(&root, &remote_file).is_none());
        let query = Uri::from_str("file:///tmp/orders.ts?raw=1").unwrap();
        assert!(relative_from_uri(&root, &query).is_none());
        let fragment = Uri::from_str("file:///tmp/orders.ts#L1").unwrap();
        assert!(relative_from_uri(&root, &fragment).is_none());
        assert!(Uri::from_str("not a uri").is_err());
        let relative = Uri::from_str("not-a-uri").unwrap();
        assert!(relative_from_uri(&root, &relative).is_none());
    }

    #[test]
    fn relative_path_validation_rejects_escape_attempts() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(&root).unwrap();
        assert!(file_uri(&root, "").is_err());
        assert!(file_uri(&root, "../outside.ts").is_err());
        assert!(file_uri(&root, "web/../../outside.ts").is_err());
        assert!(file_uri(&root, "/absolute.ts").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_that_escape_the_root_are_rejected() {
        use std::os::unix::fs::symlink;

        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("web/src")).unwrap();
        let outside = dir.path().join("outside.ts");
        fs::write(&outside, "export const outside = 1;\n").unwrap();
        let link = root.join("web/src/escape.ts");
        symlink(&outside, &link).unwrap();

        assert!(relative_from_uri(&root, &uri_for(&link)).is_none());
        assert!(file_uri(&root, "web/src/escape.ts").is_err());
    }
}
