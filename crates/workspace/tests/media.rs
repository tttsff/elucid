use engine_workspace::media::{
    MAX_IMAGE_BYTES, MAX_IMAGES, MediaError, MediaRegistry, detect_image_mime,
};
use std::path::Path;
use tempfile::tempdir;

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(&[0; 8]);
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes
}

#[test]
fn detects_png_and_enforces_registry_scope_and_limits() {
    let root = tempdir().unwrap();
    let other = tempdir().unwrap();
    let registry = MediaRegistry::default();
    let bytes = png(64, 32);
    let (mime, width, height, frames) = detect_image_mime(&bytes).unwrap();
    assert_eq!(mime, "image/png");
    assert_eq!((width, height, frames), (64, 32, 1));
    let token = registry
        .insert(
            root.path(),
            Path::new("src/a.png"),
            mime,
            bytes.len(),
            width,
            height,
            frames,
        )
        .unwrap();
    assert!(registry.get(&token, root.path()).is_ok());
    assert!(matches!(
        registry.get(&token, other.path()),
        Err(MediaError::NotFound)
    ));
    assert!(registry.revoke(&token));
    assert!(!registry.revoke(&token));
}

#[test]
fn rejects_unsupported_oversize_and_full_registry() {
    assert!(detect_image_mime(b"not an image").is_none());
    let root = tempdir().unwrap();
    let registry = MediaRegistry::default();
    assert!(matches!(
        registry.insert(
            root.path(),
            Path::new("a.png"),
            "image/png",
            MAX_IMAGE_BYTES + 1,
            1,
            1,
            1
        ),
        Err(MediaError::TooLarge)
    ));
    for index in 0..MAX_IMAGES {
        registry
            .insert(
                root.path(),
                Path::new(&format!("{index}.png")),
                "image/png",
                1,
                1,
                1,
                1,
            )
            .unwrap();
    }
    assert!(matches!(
        registry.insert(
            root.path(),
            Path::new("overflow.png"),
            "image/png",
            1,
            1,
            1,
            1
        ),
        Err(MediaError::Full)
    ));
    assert_eq!(registry.revoke_project(root.path()), MAX_IMAGES);
    assert_eq!(registry.len(), 0);
}
