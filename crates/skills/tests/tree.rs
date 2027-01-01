use std::fs;
use std::path::{Path, PathBuf};

use engine_skills::{
    MAX_RESOURCE_TEXT_BYTES, MAX_TREE_BYTES, ManifestFile, ResourceKind, ScanOptions,
    TreeErrorKind, build_resource_summary, classify_resource, read_text_resource,
    read_verified_file, resolve_resource, scan_skill_tree, sha256_hex, validate_relative_path,
};
use tempfile::tempdir;

#[cfg(unix)]
use std::os::unix::ffi::OsStringExt;
#[cfg(unix)]
use std::os::unix::fs::symlink;
#[cfg(unix)]
use std::os::unix::net::UnixListener;

const SKILL_MD: &[u8] = b"---\nname: demo\ndescription: A demo skill.\n---\nbody\n";

fn write_file(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent");
    }
    fs::write(path, bytes).expect("write file");
}

fn create_skill(root: &Path) -> PathBuf {
    let skill = root.join("demo");
    write_file(&skill.join("SKILL.md"), SKILL_MD);
    skill
}

#[test]
fn classify_resource_fully_validates_utf8_and_nul() {
    assert_eq!(classify_resource(b"hello\n"), ResourceKind::Text);
    assert_eq!(classify_resource(b""), ResourceKind::Text);
    assert_eq!(classify_resource(b"hello\0world"), ResourceKind::Binary);
    assert_eq!(classify_resource(&[0xff, 0xfe]), ResourceKind::Binary);

    let exact = vec![b'a'; MAX_RESOURCE_TEXT_BYTES as usize];
    assert_eq!(classify_resource(&exact), ResourceKind::Text);
    let over = vec![b'a'; MAX_RESOURCE_TEXT_BYTES as usize + 1];
    assert_eq!(classify_resource(&over), ResourceKind::TextTooLarge);

    let mut boundary = vec![b'a'; 8 * 1024 - 1];
    boundary.extend_from_slice("😀".as_bytes());
    boundary.resize(MAX_RESOURCE_TEXT_BYTES as usize + 1, b'a');
    assert_eq!(classify_resource(&boundary), ResourceKind::TextTooLarge);

    let mut invalid_tail = vec![b'a'; MAX_RESOURCE_TEXT_BYTES as usize + 1];
    *invalid_tail.last_mut().expect("tail") = 0xff;
    assert_eq!(classify_resource(&invalid_tail), ResourceKind::Binary);

    let mut incomplete_tail = vec![b'a'; MAX_RESOURCE_TEXT_BYTES as usize + 1];
    *incomplete_tail.last_mut().expect("tail") = 0xf0;
    assert_eq!(classify_resource(&incomplete_tail), ResourceKind::Binary);

    let mut nul_tail = vec![b'a'; MAX_RESOURCE_TEXT_BYTES as usize + 1];
    *nul_tail.last_mut().expect("tail") = 0;
    assert_eq!(classify_resource(&nul_tail), ResourceKind::Binary);
}

#[test]
fn scan_tree_hashes_sorts_classifies_and_verifies() {
    let temp = tempdir().expect("tempdir");
    let skill = create_skill(temp.path());
    write_file(&skill.join("scripts/run.sh"), b"#!/bin/sh\r\necho hi\r\n");
    write_file(&skill.join("assets/data.bin"), b"\0\x01\x02");
    write_file(&skill.join("references/empty.txt"), b"");
    write_file(&skill.join("references/small.txt"), "héllo\r\n".as_bytes());
    write_file(&skill.join("references/invalid.txt"), &[0xff, 0xfe]);
    write_file(
        &skill.join("references/big.txt"),
        &vec![b'a'; MAX_RESOURCE_TEXT_BYTES as usize + 1],
    );

    let tree = scan_skill_tree(&skill, &ScanOptions::default()).expect("scan");
    assert_eq!(tree.skill_file, "SKILL.md");
    assert_eq!(
        tree.base,
        fs::canonicalize(&skill).expect("canonical skill")
    );
    assert_eq!(
        tree.manifest.canonical_base,
        tree.base.to_str().expect("utf-8 base")
    );
    assert_eq!(tree.files.len(), 7);
    assert_eq!(tree.manifest.file_count, 7);
    assert!(
        tree.files
            .windows(2)
            .all(|window| window[0].path < window[1].path)
    );
    assert_eq!(
        tree.manifest.files,
        tree.files
            .iter()
            .map(|file| file.manifest_file())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        tree.files
            .iter()
            .find(|file| file.path == "scripts/run.sh")
            .expect("run.sh")
            .kind,
        ResourceKind::Text
    );
    assert_eq!(
        tree.files
            .iter()
            .find(|file| file.path == "assets/data.bin")
            .expect("data.bin")
            .kind,
        ResourceKind::Binary
    );
    assert_eq!(
        tree.files
            .iter()
            .find(|file| file.path == "references/big.txt")
            .expect("big.txt")
            .kind,
        ResourceKind::TextTooLarge
    );
    assert_eq!(
        tree.files
            .iter()
            .find(|file| file.path == "references/empty.txt")
            .expect("empty.txt")
            .kind,
        ResourceKind::Text
    );
    assert_eq!(
        tree.files
            .iter()
            .find(|file| file.path == "references/invalid.txt")
            .expect("invalid.txt")
            .kind,
        ResourceKind::Binary
    );
    assert_eq!(
        tree.files
            .iter()
            .find(|file| file.path == "references/small.txt")
            .expect("small.txt")
            .sha256,
        sha256_hex("héllo\r\n".as_bytes())
    );
    assert!(tree.skill_md().is_some());
    assert_eq!(tree.resources().count(), 6);
    assert_eq!(tree.resource_summary_entries().len(), 6);
    assert!(tree.find("scripts/run.sh").is_some());
    assert!(
        !tree
            .resource_summary_entries()
            .iter()
            .any(|entry| entry.path == "SKILL.md")
    );

    let small = tree
        .find("references/small.txt")
        .expect("small")
        .manifest_file();
    let read = read_text_resource(&skill, "references/small.txt", Some(&small)).expect("read");
    assert_eq!(read.text, "héllo\r\n");
    assert_eq!(read.kind, ResourceKind::Text);
    assert_eq!(read.sha256, small.sha256);

    let tree_read = tree
        .read_resource("references/small.txt")
        .expect("manifest-bound resource read");
    assert_eq!(tree_read, read);
    let tree_skill = tree.read_skill_file().expect("manifest-bound skill read");
    assert_eq!(tree_skill.bytes, SKILL_MD);
    assert_eq!(
        tree.read_resource("missing.txt")
            .expect_err("manifest membership")
            .kind,
        TreeErrorKind::ResourceNotFound
    );
    assert_eq!(
        tree.read_resource("assets/data.bin")
            .expect_err("binary")
            .kind,
        TreeErrorKind::BinaryNotReadable
    );

    let empty = read_text_resource(&skill, "references/empty.txt", None).expect("empty");
    assert!(empty.text.is_empty());

    let binary_error =
        read_text_resource(&skill, "assets/data.bin", None).expect_err("binary must not be read");
    assert_eq!(binary_error.kind, TreeErrorKind::BinaryNotReadable);

    let large_error = read_text_resource(&skill, "references/big.txt", None)
        .expect_err("large text must not be read");
    assert_eq!(large_error.kind, TreeErrorKind::ResourceTooLarge);

    let expected = tree.skill_md().expect("skill file").manifest_file();
    let verified =
        read_verified_file(&skill, "SKILL.md", Some(&expected)).expect("verified skill file");
    assert_eq!(verified.bytes, SKILL_MD);
    assert_eq!(verified.kind, ResourceKind::Text);

    let mut wrong_path = expected.clone();
    wrong_path.path = "other.md".to_owned();
    assert_eq!(
        read_verified_file(&skill, "SKILL.md", Some(&wrong_path))
            .expect_err("path mismatch")
            .kind,
        TreeErrorKind::ManifestPathMismatch
    );

    fs::write(skill.join("SKILL.md"), b"changed").expect("modify skill");
    assert_eq!(
        read_verified_file(&skill, "SKILL.md", Some(&expected))
            .expect_err("changed content")
            .kind,
        TreeErrorKind::ContentChanged
    );
    assert_eq!(
        tree.read_skill_file()
            .expect_err("changed manifest-bound skill")
            .kind,
        TreeErrorKind::ContentChanged
    );

    fs::write(skill.join("references/small.txt"), b"changed").expect("modify resource");
    assert_eq!(
        tree.read_resource("references/small.txt")
            .expect_err("changed manifest-bound resource")
            .kind,
        TreeErrorKind::ContentChanged
    );
}

#[test]
fn file_count_tree_byte_and_depth_caps() {
    let temp = tempdir().expect("tempdir");
    let skill = create_skill(temp.path());
    for index in 0..998 {
        write_file(&skill.join(format!("f-{index:04}.txt")), b"x");
    }
    let tree = scan_skill_tree(&skill, &ScanOptions::default()).expect("999 files");
    assert_eq!(tree.files.len(), 999);
    write_file(&skill.join("f-0998.txt"), b"x");
    let tree = scan_skill_tree(&skill, &ScanOptions::default()).expect("1000 files");
    assert_eq!(tree.files.len(), 1_000);
    write_file(&skill.join("f-0999.txt"), b"x");
    assert_eq!(
        scan_skill_tree(&skill, &ScanOptions::default())
            .expect_err("1001 files")
            .kind,
        TreeErrorKind::TooManyFiles
    );

    let temp = tempdir().expect("tempdir");
    let skill = create_skill(temp.path());
    let huge = fs::File::create(skill.join("huge.bin")).expect("create huge");
    huge.set_len(MAX_TREE_BYTES + 1).expect("set huge length");
    drop(huge);
    assert_eq!(
        scan_skill_tree(&skill, &ScanOptions::default())
            .expect_err("tree too large")
            .kind,
        TreeErrorKind::TreeTooLarge
    );

    let temp = tempdir().expect("tempdir");
    let skill = create_skill(temp.path());
    let mut deep = skill.clone();
    for depth in 1..=64 {
        deep.push(format!("d{depth}"));
    }
    fs::create_dir_all(&deep).expect("create depth 64");
    scan_skill_tree(&skill, &ScanOptions::default()).expect("depth 64 is allowed");
    fs::create_dir_all(deep.join("d65")).expect("create depth 65");
    assert_eq!(
        scan_skill_tree(&skill, &ScanOptions::default())
            .expect_err("depth 65")
            .kind,
        TreeErrorKind::TreeTooDeep
    );
}

#[test]
fn scan_excludes_internals_but_not_every_hidden_directory() {
    let temp = tempdir().expect("tempdir");
    let skill = create_skill(temp.path());
    for internal in [
        ".git/config",
        ".hg/x",
        ".svn/x",
        "node_modules/x",
        "target/x",
    ] {
        write_file(&skill.join(internal), b"internal");
    }
    write_file(&skill.join(".hidden/keep.txt"), b"keep");
    write_file(&skill.join(".elucid-skill-write-abc.tmp"), b"temp");
    write_file(&skill.join(".elucid-import-leftover/SKILL.md"), b"temp");
    write_file(&skill.join("custom-dist/x"), b"build");
    write_file(&skill.join("references/cache/a.txt"), b"cache");
    write_file(&skill.join("references/keep/a.txt"), b"keep");
    write_file(
        &skill.join(".hidden/nested/node_modules/y"),
        b"nested internal",
    );

    let tree = scan_skill_tree(&skill, &ScanOptions::default()).expect("scan");
    for internal in [
        ".git/config",
        ".hg/x",
        ".svn/x",
        "node_modules/x",
        "target/x",
    ] {
        assert!(tree.find(internal).is_none(), "{internal}");
    }
    assert!(tree.find(".hidden/keep.txt").is_some());
    assert!(tree.find(".hidden/nested/node_modules/y").is_none());
    assert!(tree.find(".elucid-skill-write-abc.tmp").is_none());
    assert!(tree.find(".elucid-import-leftover/SKILL.md").is_none());
    assert!(tree.find("custom-dist/x").is_some());
    assert!(tree.find("references/cache/a.txt").is_some());

    let options = ScanOptions {
        extra_excluded_names: vec!["custom-dist".to_owned()],
        extra_excluded_paths: vec!["references/cache".to_owned()],
    };
    let tree = scan_skill_tree(&skill, &options).expect("scan with excludes");
    assert!(tree.find("custom-dist/x").is_none());
    assert!(tree.find("references/cache/a.txt").is_none());
    assert!(tree.find("references/keep/a.txt").is_some());
    assert!(tree.find(".hidden/keep.txt").is_some());
}

#[test]
fn missing_and_lowercase_skill_file_selection() {
    let temp = tempdir().expect("tempdir");
    let no_skill = temp.path().join("no-skill");
    write_file(&no_skill.join("notes.txt"), b"notes");
    assert_eq!(
        scan_skill_tree(&no_skill, &ScanOptions::default())
            .expect_err("missing skill file")
            .kind,
        TreeErrorKind::MissingSkillFile
    );

    let lower = temp.path().join("lower");
    write_file(&lower.join("skill.md"), SKILL_MD);
    let tree = scan_skill_tree(&lower, &ScanOptions::default()).expect("lowercase skill");
    assert_eq!(tree.skill_file, "skill.md");
    assert!(tree.skill_md().is_some());

    let both = temp.path().join("both");
    write_file(&both.join("SKILL.md"), SKILL_MD);
    write_file(&both.join("skill.md"), b"secondary");
    let distinct_names = fs::read_dir(&both)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .count()
        == 2;
    let tree = scan_skill_tree(&both, &ScanOptions::default()).expect("both skill files");
    assert_eq!(tree.skill_file, "SKILL.md");
    if distinct_names {
        // macOS APFS is case-insensitive, so both names cannot coexist there.
        assert!(tree.find("skill.md").is_some());
    }
}

#[test]
fn path_validation_and_resolution_reject_escapes_and_symlinks() {
    for valid in [
        "SKILL.md",
        "references/a.txt",
        "assets/logo.png",
        "a b.txt",
        ".hidden/file",
    ] {
        validate_relative_path(valid).expect(valid);
    }
    for invalid in [
        "",
        "/absolute",
        "../outside",
        "a/../b",
        "a//b",
        "a/",
        "a/./b",
        ".",
        "..",
        "a\\b",
        "C:foo",
        "a:b",
        "a\nb",
        "a\u{2028}b",
        "a\0b",
    ] {
        assert_eq!(
            validate_relative_path(invalid).expect_err(invalid).kind,
            TreeErrorKind::InvalidRelativePath,
            "{invalid:?}"
        );
    }

    let temp = tempdir().expect("tempdir");
    let skill = create_skill(temp.path());
    write_file(&skill.join("references/a.txt"), b"hello");

    let resolved = resolve_resource(&skill, "references/a.txt").expect("resolve");
    assert_eq!(
        resolved,
        fs::canonicalize(skill.join("references/a.txt")).expect("canonical")
    );
    assert_eq!(
        resolve_resource(&skill, "references")
            .expect_err("directory is not a resource")
            .kind,
        TreeErrorKind::NotRegularFile
    );
    assert_eq!(
        resolve_resource(&skill, "missing.txt")
            .expect_err("missing")
            .kind,
        TreeErrorKind::ResourceNotFound
    );
    assert_eq!(
        resolve_resource(&skill, "../outside")
            .expect_err("escape")
            .kind,
        TreeErrorKind::InvalidRelativePath
    );
    assert_eq!(
        resolve_resource(&skill, "/etc/passwd")
            .expect_err("absolute")
            .kind,
        TreeErrorKind::InvalidRelativePath
    );

    #[cfg(unix)]
    {
        let outside = temp.path().join("outside.txt");
        write_file(&outside, b"outside");
        symlink(&outside, skill.join("link.txt")).expect("file symlink");
        assert_eq!(
            resolve_resource(&skill, "link.txt")
                .expect_err("symlink")
                .kind,
            TreeErrorKind::InteriorSymlink
        );

        let outside_dir = temp.path().join("outside-dir");
        write_file(&outside_dir.join("a.txt"), b"outside");
        symlink(&outside_dir, skill.join("linkdir")).expect("dir symlink");
        assert_eq!(
            resolve_resource(&skill, "linkdir/a.txt")
                .expect_err("interior symlink")
                .kind,
            TreeErrorKind::InteriorSymlink
        );
    }

    let file_base = temp.path().join("not-a-directory");
    write_file(&file_base, b"x");
    assert_eq!(
        read_text_resource(&file_base, "x", None)
            .expect_err("file base")
            .kind,
        TreeErrorKind::NotADirectory
    );
    assert_eq!(
        read_text_resource(&temp.path().join("missing-base"), "x", None)
            .expect_err("missing base")
            .kind,
        TreeErrorKind::BaseUnavailable
    );
    assert_eq!(
        scan_skill_tree(&temp.path().join("missing-base"), &ScanOptions::default())
            .expect_err("missing base")
            .kind,
        TreeErrorKind::BaseUnavailable
    );
    assert_eq!(
        scan_skill_tree(&file_base, &ScanOptions::default())
            .expect_err("file base")
            .kind,
        TreeErrorKind::NotADirectory
    );
}

#[test]
fn text_resource_limit_and_binary_no_read() {
    let temp = tempdir().expect("tempdir");
    let base = temp.path().join("resources");
    write_file(
        &base.join("exact.txt"),
        &vec![b'a'; MAX_RESOURCE_TEXT_BYTES as usize],
    );
    write_file(
        &base.join("over.txt"),
        &vec![b'a'; MAX_RESOURCE_TEXT_BYTES as usize + 1],
    );
    let mut over_invalid = vec![b'a'; MAX_RESOURCE_TEXT_BYTES as usize + 1];
    *over_invalid.last_mut().expect("tail") = 0xff;
    write_file(&base.join("over-invalid.txt"), &over_invalid);
    let mut over_nul = vec![b'a'; MAX_RESOURCE_TEXT_BYTES as usize + 1];
    *over_nul.last_mut().expect("tail") = 0;
    write_file(&base.join("over-nul.txt"), &over_nul);
    let mut over_incomplete = vec![b'a'; MAX_RESOURCE_TEXT_BYTES as usize + 1];
    *over_incomplete.last_mut().expect("tail") = 0xf0;
    write_file(&base.join("over-incomplete.txt"), &over_incomplete);
    let mut over_multibyte = vec![b'a'; 64 * 1024 - 1];
    over_multibyte.extend_from_slice("😀".as_bytes());
    over_multibyte.resize(MAX_RESOURCE_TEXT_BYTES as usize + 1, b'a');
    write_file(&base.join("over-multibyte.txt"), &over_multibyte);
    write_file(&base.join("binary.bin"), b"secret-bytes\0more");
    write_file(&base.join("invalid.txt"), &[0xff, 0xfe]);
    write_file(&base.join("empty.txt"), b"");
    write_file(&base.join("text.txt"), "line\r\nCafe\u{301}\n".as_bytes());

    let exact = read_text_resource(&base, "exact.txt", None).expect("exact 1 MiB");
    assert_eq!(exact.text.chars().count(), MAX_RESOURCE_TEXT_BYTES as usize);
    let over = read_text_resource(&base, "over.txt", None).expect_err("over 1 MiB");
    assert_eq!(over.kind, TreeErrorKind::ResourceTooLarge);
    for name in ["over-invalid.txt", "over-nul.txt", "over-incomplete.txt"] {
        assert_eq!(
            read_text_resource(&base, name, None)
                .expect_err("invalid or NUL large file is binary")
                .kind,
            TreeErrorKind::BinaryNotReadable,
            "{name}"
        );
    }
    assert_eq!(
        read_text_resource(&base, "over-multibyte.txt", None)
            .expect_err("valid large text")
            .kind,
        TreeErrorKind::ResourceTooLarge
    );
    let binary = read_text_resource(&base, "binary.bin", None).expect_err("binary");
    assert_eq!(binary.kind, TreeErrorKind::BinaryNotReadable);
    assert!(!format!("{binary:?}").contains("secret-bytes"));
    assert!(!format!("{binary}").contains("secret-bytes"));
    let invalid = read_text_resource(&base, "invalid.txt", None).expect_err("invalid utf8");
    assert_eq!(invalid.kind, TreeErrorKind::BinaryNotReadable);
    let empty = read_text_resource(&base, "empty.txt", None).expect("empty text");
    assert!(empty.text.is_empty());
    let text = read_text_resource(&base, "text.txt", None).expect("text");
    assert_eq!(text.text, "line\r\nCafe\u{301}\n");

    let expected = ManifestFile {
        path: "text.txt".to_owned(),
        size: text.size,
        sha256: text.sha256.clone(),
    };
    read_text_resource(&base, "text.txt", Some(&expected)).expect("verified read");
    fs::write(base.join("text.txt"), b"changed").expect("change");
    assert_eq!(
        read_text_resource(&base, "text.txt", Some(&expected))
            .expect_err("changed")
            .kind,
        TreeErrorKind::ContentChanged
    );
}

#[test]
fn resources_beyond_the_summary_are_still_directly_readable() {
    let temp = tempdir().expect("tempdir");
    let skill = create_skill(temp.path());
    for index in 0..250 {
        write_file(
            &skill.join(format!("f-{index:03}.txt")),
            format!("content-{index}").as_bytes(),
        );
    }
    let tree = scan_skill_tree(&skill, &ScanOptions::default()).expect("scan");
    let summary = build_resource_summary(&tree.resource_summary_entries());
    assert_eq!(summary.total, 250);
    assert!(summary.truncated);
    assert!(!summary.text.contains("f-249.txt"));
    assert!(tree.find("f-249.txt").is_some());
    let read = read_text_resource(&skill, "f-249.txt", None).expect("direct path read");
    assert_eq!(read.text, "content-249");
}

#[cfg(unix)]
#[test]
fn scan_rejects_interior_symlinks_and_resolves_top_level_symlinks() {
    let temp = tempdir().expect("tempdir");

    let skill = create_skill(temp.path());
    let outside = temp.path().join("outside.txt");
    write_file(&outside, b"outside");
    symlink(&outside, skill.join("link.txt")).expect("file symlink");
    assert_eq!(
        scan_skill_tree(&skill, &ScanOptions::default())
            .expect_err("interior file symlink")
            .kind,
        TreeErrorKind::InteriorSymlink
    );

    let temp2 = tempdir().expect("tempdir");
    let skill2 = create_skill(temp2.path());
    let outside_dir = temp2.path().join("outside-dir");
    write_file(&outside_dir.join("a.txt"), b"outside");
    symlink(&outside_dir, skill2.join("linked-dir")).expect("dir symlink");
    assert_eq!(
        scan_skill_tree(&skill2, &ScanOptions::default())
            .expect_err("interior directory symlink")
            .kind,
        TreeErrorKind::InteriorSymlink
    );

    let temp3 = tempdir().expect("tempdir");
    let real = create_skill(temp3.path());
    let link = temp3.path().join("linked-skill");
    symlink(&real, &link).expect("top-level skill symlink");
    let tree = scan_skill_tree(&link, &ScanOptions::default()).expect("top-level symlink");
    let canonical = fs::canonicalize(&real).expect("canonical real skill");
    assert_eq!(tree.base, canonical);
    assert_eq!(
        tree.manifest.canonical_base,
        canonical.to_str().expect("utf-8 canonical")
    );
    assert_eq!(tree.skill_file, "SKILL.md");
}

#[cfg(unix)]
#[test]
fn scan_rejects_special_files_and_non_utf8_or_unsafe_names() {
    let temp = tempdir().expect("tempdir");
    let skill = create_skill(temp.path());
    let _listener = UnixListener::bind(skill.join("sock")).expect("bind socket");
    assert_eq!(
        scan_skill_tree(&skill, &ScanOptions::default())
            .expect_err("socket")
            .kind,
        TreeErrorKind::NotRegularFile
    );
    drop(_listener);

    let temp = tempdir().expect("tempdir");
    let skill = create_skill(temp.path());
    let bad_name = std::ffi::OsString::from_vec(vec![b'b', 0xff]);
    if fs::write(skill.join(bad_name), b"x").is_ok() {
        // macOS APFS refuses non-UTF-8 file names, so this part only runs
        // where the filesystem accepts them.
        assert_eq!(
            scan_skill_tree(&skill, &ScanOptions::default())
                .expect_err("non-utf8 name")
                .kind,
            TreeErrorKind::NonUtf8Path
        );
    }

    for name in ["a:b", "a\nb"] {
        let temp = tempdir().expect("tempdir");
        let skill = create_skill(temp.path());
        write_file(&skill.join(name), b"x");
        assert_eq!(
            scan_skill_tree(&skill, &ScanOptions::default())
                .expect_err("unsafe name")
                .kind,
            TreeErrorKind::UnsafePath,
            "{name:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn scan_rejects_non_utf8_base_paths() {
    let temp = tempdir().expect("tempdir");
    let base = temp
        .path()
        .join(std::ffi::OsString::from_vec(vec![b'd', 0xff]));
    if fs::create_dir_all(&base).is_err() {
        // macOS APFS refuses non-UTF-8 directory names.
        return;
    }
    write_file(&base.join("SKILL.md"), SKILL_MD);
    assert_eq!(
        scan_skill_tree(&base, &ScanOptions::default())
            .expect_err("non-utf8 base")
            .kind,
        TreeErrorKind::NonUtf8Path
    );
}
