use engine_skills::{
    FindingKind, MAX_BODY_SCALARS, MAX_FRONTMATTER_BYTES, MAX_SKILL_FILE_BYTES, Severity,
    SkillFileName, inspect_skill, inspect_skill_file, inspect_skill_in, normalize_name,
};

fn skill_with(extra: &str) -> Vec<u8> {
    format!("---\nname: demo-skill\ndescription: Does a demo thing.\n{extra}---\nbody\n")
        .into_bytes()
}

fn skill_body(frontmatter: &str, body: &str) -> Vec<u8> {
    format!("---\n{frontmatter}---\n{body}").into_bytes()
}

#[test]
fn exact_six_fields_are_spec_loadable_and_strict() {
    let bytes = b"---\nname: demo-skill\ndescription: Does a demo thing.\nlicense: MIT\ncompatibility: Requires nothing\nmetadata:\n  author: example\n  version: \"1.0\"\nallowed-tools: Read Grep\n---\n# Body\nBody text\n";
    let inspection = inspect_skill_in(bytes, "demo-skill");
    assert!(inspection.loadable);
    assert!(inspection.spec_valid);
    assert!(inspection.strict_valid);
    assert!(inspection.findings.is_empty(), "{:?}", inspection.findings);
    assert_eq!(inspection.fields.name, "demo-skill");
    assert_eq!(inspection.fields.description, "Does a demo thing.");
    assert_eq!(inspection.fields.license.as_deref(), Some("MIT"));
    assert_eq!(
        inspection.fields.compatibility.as_deref(),
        Some("Requires nothing")
    );
    assert_eq!(inspection.fields.allowed_tools_string(), Some("Read Grep"));
    let metadata = inspection.fields.metadata_string_map().expect("string map");
    assert_eq!(metadata.get("author").map(String::as_str), Some("example"));
    assert_eq!(metadata.get("version").map(String::as_str), Some("1.0"));
    assert!(inspection.fields.unknown.is_empty());
    assert!(inspection.fields.raw.is_some());
    assert_eq!(inspection.body, "# Body\nBody text\n");
    assert_eq!(inspection.body_start, bytes.len() - inspection.body.len());
    assert_eq!(inspection.body_scalars, inspection.body.chars().count());
    assert!(inspection.invocation.model_invocable);
    assert!(inspection.invocation.user_invocable);
    assert_eq!(inspection.invocation.disable_model_invocation, None);
}

#[test]
fn unknown_fields_and_top_level_version_are_warnings() {
    let bytes = skill_with("version: \"1.0\"\nauthor: Example\nwhen_to_use: Inert\n");
    let inspection = inspect_skill(&bytes);
    assert!(inspection.loadable);
    assert!(!inspection.spec_valid);
    assert!(inspection.strict_valid);
    assert!(inspection.has_finding(FindingKind::UnknownField));
    let unknown_findings: Vec<_> = inspection
        .findings
        .iter()
        .filter(|finding| finding.kind == FindingKind::UnknownField)
        .collect();
    assert_eq!(unknown_findings.len(), 3);
    assert!(
        unknown_findings
            .iter()
            .all(|finding| finding.field.is_none())
    );
    let serialized = serde_json::to_string(&inspection.findings).expect("serialize findings");
    for field in ["version", "author", "when_to_use"] {
        assert!(!serialized.contains(field), "{serialized}");
        assert!(inspection.fields.unknown.contains_key(field));
        assert_eq!(
            inspection
                .fields
                .raw
                .as_ref()
                .and_then(|raw| raw.get(field.to_owned()))
                .and_then(|value| value.as_str()),
            Some(match field {
                "version" => "1.0",
                "author" => "Example",
                _ => "Inert",
            })
        );
    }
    assert_eq!(inspection.fields.name, "demo-skill");
    assert!(inspection.invocation.model_invocable);
    assert!(inspection.invocation.user_invocable);
}

#[test]
fn structural_failures_are_hard() {
    let cases: Vec<(&str, Vec<u8>, FindingKind)> = vec![
        (
            "bom",
            {
                let mut bytes = vec![0xEF, 0xBB, 0xBF];
                bytes.extend_from_slice(b"---\nname: demo\ndescription: desc\n---\nbody\n");
                bytes
            },
            FindingKind::BomBeforeFrontmatter,
        ),
        (
            "leading space",
            b" ---\nname: demo\ndescription: desc\n---\nbody\n".to_vec(),
            FindingKind::LeadingWhitespaceBeforeFrontmatter,
        ),
        (
            "leading newline",
            b"\n---\nname: demo\ndescription: desc\n---\nbody\n".to_vec(),
            FindingKind::LeadingWhitespaceBeforeFrontmatter,
        ),
        (
            "missing frontmatter",
            b"name: demo\ndescription: desc\n".to_vec(),
            FindingKind::MissingFrontmatter,
        ),
        (
            "invalid opening delimiter",
            b"--- name: demo\ndescription: desc\n---\nbody\n".to_vec(),
            FindingKind::InvalidOpeningDelimiter,
        ),
        (
            "missing closing delimiter",
            b"---\nname: demo\ndescription: desc\nbody\n".to_vec(),
            FindingKind::MissingClosingDelimiter,
        ),
        (
            "non-mapping mapping",
            b"---\n- name: demo\n  description: desc\n---\nbody\n".to_vec(),
            FindingKind::FrontmatterNotMapping,
        ),
        (
            "empty frontmatter",
            b"---\n---\nbody\n".to_vec(),
            FindingKind::FrontmatterNotMapping,
        ),
        (
            "unparseable yaml",
            b"---\nname: demo\ndescription: \"unterminated\n---\nbody\n".to_vec(),
            FindingKind::UnparseableYaml,
        ),
    ];

    for (label, bytes, kind) in cases {
        let inspection = inspect_skill(&bytes);
        assert!(!inspection.loadable, "{label}");
        assert!(!inspection.spec_valid, "{label}");
        assert!(!inspection.strict_valid, "{label}");
        assert!(inspection.has_finding(kind), "{label}: {kind:?}");
    }
}

#[test]
fn empty_body_warns_without_blocking() {
    let bytes = b"---\nname: demo\ndescription: desc\n---\n";
    let inspection = inspect_skill(bytes);
    assert!(inspection.has_finding(FindingKind::EmptyBody));
    assert!(inspection.loadable);
    assert!(inspection.spec_valid);
    assert!(inspection.strict_valid);
    assert!(inspection.body.is_empty());
    assert_eq!(inspection.body_scalars, 0);
}

#[test]
fn lowercase_fallback_is_loadable_but_not_strict_importable() {
    let bytes = b"---\nname: demo\ndescription: desc\n---\nbody\n";
    let exact = inspect_skill_file(bytes, SkillFileName::SkillMd, Some("demo"));
    assert!(!exact.has_finding(FindingKind::LowercaseSkillFile));
    assert!(exact.strict_valid);

    let fallback = inspect_skill_file(bytes, SkillFileName::LowercaseSkillMd, Some("demo"));
    assert!(fallback.has_finding(FindingKind::LowercaseSkillFile));
    assert!(fallback.loadable);
    assert!(fallback.spec_valid);
    assert!(!fallback.strict_valid);
    let finding = fallback
        .findings
        .iter()
        .find(|finding| finding.kind == FindingKind::LowercaseSkillFile)
        .expect("fallback finding");
    assert_eq!(finding.path, "skill.md");
    assert_eq!(
        SkillFileName::from_file_name("SKILL.md"),
        Some(SkillFileName::SkillMd)
    );
    assert_eq!(
        SkillFileName::from_file_name("skill.md"),
        Some(SkillFileName::LowercaseSkillMd)
    );
    assert_eq!(SkillFileName::from_file_name("Skill.md"), None);
}

#[test]
fn name_normalization_nfkc_trim_lowercase_and_unicode() {
    assert_eq!(normalize_name("  Ｄｅｍｏ－Ｓｋｉｌｌ  "), "demo-skill");
    assert_eq!(normalize_name("  Café-Über  "), "café-über");

    let bytes =
        "---\nname: \"  ｄｅｍｏ－ｓｋｉｌｌ  \"\ndescription: desc\n---\nbody\n".as_bytes();
    let inspection = inspect_skill_in(bytes, "demo-skill");
    assert_eq!(inspection.fields.name, "demo-skill");
    assert!(inspection.loadable);
    assert!(inspection.spec_valid);
    assert!(inspection.strict_valid);
    assert!(inspection.findings.is_empty(), "{:?}", inspection.findings);

    let bytes = "---\nname: caf\u{e9}-\u{fc}ber\ndescription: desc\n---\nbody\n".as_bytes();
    let inspection = inspect_skill_in(bytes, "caf\u{e9}-\u{fc}ber");
    assert_eq!(inspection.fields.name, "caf\u{e9}-\u{fc}ber");
    assert!(inspection.spec_valid);
    assert!(inspection.strict_valid);

    let bytes = b"---\nname: MySkill\ndescription: desc\n---\nbody\n";
    let inspection = inspect_skill_in(bytes, "MySkill");
    assert_eq!(inspection.fields.name, "myskill");
    assert!(inspection.has_finding(FindingKind::NameNotLowercase));
    assert!(!inspection.has_finding(FindingKind::NameDirectoryMismatch));
    assert!(inspection.loadable);
    assert!(!inspection.spec_valid);
    assert!(!inspection.strict_valid);

    let inspection = inspect_skill_in(bytes, "myskill");
    assert!(inspection.has_finding(FindingKind::NameNotLowercase));
    assert!(inspection.has_finding(FindingKind::NameDirectoryMismatch));
    assert!(inspection.loadable);

    let bytes = b"---\nname: demo-skill\ndescription: desc\n---\nbody\n";
    let inspection = inspect_skill_in(bytes, "Demo-Skill");
    assert!(inspection.has_finding(FindingKind::NameDirectoryMismatch));
    assert!(!inspection.spec_valid);
    assert!(inspection.loadable);

    let bytes = b"---\nname: demo-skill\ndescription: desc\n---\nbody\n";
    let inspection = inspect_skill_in(bytes, "ｄｅｍｏ－ｓｋｉｌｌ");
    assert!(!inspection.has_finding(FindingKind::NameDirectoryMismatch));
    assert!(inspection.strict_valid);
}

#[test]
fn name_hyphen_rules_length_and_directory_match() {
    let long = "a".repeat(64);
    let bytes = skill_body(&format!("name: {long}\ndescription: desc\n"), "body\n");
    let inspection = inspect_skill(&bytes);
    assert!(!inspection.has_finding(FindingKind::NameTooLong));
    assert!(inspection.spec_valid);
    assert!(inspection.strict_valid);

    let too_long = "a".repeat(65);
    let bytes = skill_body(&format!("name: {too_long}\ndescription: desc\n"), "body\n");
    let inspection = inspect_skill(&bytes);
    assert!(inspection.has_finding(FindingKind::NameTooLong));
    assert!(inspection.loadable);
    assert!(!inspection.spec_valid);
    assert!(!inspection.strict_valid);

    let astral = "\u{10428}".repeat(64);
    let bytes = skill_body(&format!("name: {astral}\ndescription: desc\n"), "body\n");
    let inspection = inspect_skill(&bytes);
    assert_eq!(inspection.fields.name.chars().count(), 64);
    assert!(!inspection.has_finding(FindingKind::NameTooLong));
    assert!(inspection.loadable);

    for (name, kind) in [
        ("-demo", FindingKind::NameLeadingHyphen),
        ("demo-", FindingKind::NameTrailingHyphen),
        ("de--mo", FindingKind::NameConsecutiveHyphens),
        ("demo_skill", FindingKind::NameInvalidCharacter),
    ] {
        let bytes = skill_body(&format!("name: {name}\ndescription: desc\n"), "body\n");
        let inspection = inspect_skill(&bytes);
        assert!(inspection.has_finding(kind), "{name}: {kind:?}");
        assert!(inspection.loadable, "{name}");
        assert!(!inspection.spec_valid, "{name}");
        assert!(!inspection.strict_valid, "{name}");
    }

    let bytes = skill_body("name: demo-skill\ndescription: desc\n", "body\n");
    let inspection = inspect_skill_in(&bytes, "other-directory");
    assert!(inspection.has_finding(FindingKind::NameDirectoryMismatch));
    assert!(inspection.loadable);
    assert!(!inspection.spec_valid);
    assert!(!inspection.strict_valid);

    let bytes = b"---\nname: demo/skill\ndescription: desc\n---\nbody\n";
    let inspection = inspect_skill(bytes);
    assert!(inspection.has_finding(FindingKind::UnsafeName));
    assert!(!inspection.loadable);

    let bytes = b"---\nname: \"demo\\u0007skill\"\ndescription: desc\n---\nbody\n";
    let inspection = inspect_skill(bytes);
    assert!(inspection.has_finding(FindingKind::UnsafeName));
    assert!(!inspection.loadable);
}

#[test]
fn description_limits_and_astral_scalars() {
    let bytes = skill_body("name: demo\ndescription: x\n", "body\n");
    assert!(inspect_skill(&bytes).spec_valid);

    let bytes = skill_body(
        &format!("name: demo\ndescription: {}\n", "a".repeat(1024)),
        "body\n",
    );
    let inspection = inspect_skill(&bytes);
    assert!(!inspection.has_finding(FindingKind::DescriptionTooLong));
    assert!(inspection.spec_valid);
    assert!(inspection.strict_valid);

    let bytes = skill_body(
        &format!("name: demo\ndescription: {}\n", "a".repeat(1025)),
        "body\n",
    );
    let inspection = inspect_skill(&bytes);
    assert!(inspection.has_finding(FindingKind::DescriptionTooLong));
    assert!(inspection.loadable);
    assert!(!inspection.spec_valid);
    assert!(!inspection.strict_valid);

    let bytes = skill_body(
        &format!("name: demo\ndescription: {}\n", "😀".repeat(1024)),
        "body\n",
    );
    let inspection = inspect_skill(&bytes);
    assert_eq!(inspection.fields.description.chars().count(), 1024);
    assert!(!inspection.has_finding(FindingKind::DescriptionTooLong));
    assert!(inspection.loadable);

    let bytes = skill_body(
        &format!("name: demo\ndescription: {}\n", "😀".repeat(1025)),
        "body\n",
    );
    let inspection = inspect_skill(&bytes);
    assert!(inspection.has_finding(FindingKind::DescriptionTooLong));
    assert!(inspection.loadable);

    let bytes = skill_body("name: demo\ndescription: \"\"\n", "body\n");
    let inspection = inspect_skill(&bytes);
    assert!(inspection.has_finding(FindingKind::DescriptionEmpty));
    assert!(!inspection.loadable);

    let bytes = skill_body("name: demo\ndescription: \"   \"\n", "body\n");
    let inspection = inspect_skill(&bytes);
    assert!(inspection.has_finding(FindingKind::DescriptionEmpty));
    assert!(!inspection.loadable);

    let bytes = skill_body("name: demo\ndescription: 3\n", "body\n");
    let inspection = inspect_skill(&bytes);
    assert!(inspection.has_finding(FindingKind::DescriptionNotString));
    assert!(!inspection.loadable);

    let bytes = skill_body("name: demo\n", "body\n");
    let inspection = inspect_skill(&bytes);
    assert!(inspection.has_finding(FindingKind::MissingDescription));
    assert!(!inspection.loadable);
}

#[test]
fn compatibility_and_license_variants() {
    for compatibility in ["x", &"a".repeat(500)] {
        let bytes = skill_body(
            &format!("name: demo\ndescription: desc\ncompatibility: {compatibility}\n"),
            "body\n",
        );
        let inspection = inspect_skill(&bytes);
        assert!(!inspection.findings.iter().any(|finding| {
            matches!(
                finding.kind,
                FindingKind::CompatibilityTooLong
                    | FindingKind::CompatibilityEmpty
                    | FindingKind::CompatibilityNotString
            )
        }));
        assert!(inspection.spec_valid);
        assert!(inspection.strict_valid);
    }

    let bytes = skill_body(
        &format!(
            "name: demo\ndescription: desc\ncompatibility: {}\n",
            "a".repeat(501)
        ),
        "body\n",
    );
    let inspection = inspect_skill(&bytes);
    assert!(inspection.has_finding(FindingKind::CompatibilityTooLong));
    assert!(inspection.loadable);
    assert!(!inspection.spec_valid);
    assert!(!inspection.strict_valid);

    let bytes = skill_body(
        "name: demo\ndescription: desc\ncompatibility: \"\"\n",
        "body\n",
    );
    let inspection = inspect_skill(&bytes);
    assert!(inspection.has_finding(FindingKind::CompatibilityEmpty));
    assert!(inspection.loadable);
    assert!(!inspection.spec_valid);
    assert!(!inspection.strict_valid);

    let bytes = skill_body(
        "name: demo\ndescription: desc\ncompatibility: [env]\n",
        "body\n",
    );
    let inspection = inspect_skill(&bytes);
    assert!(inspection.has_finding(FindingKind::CompatibilityNotString));
    assert!(inspection.loadable);
    assert!(!inspection.spec_valid);
    assert!(!inspection.strict_valid);

    let bytes = skill_body("name: demo\ndescription: desc\nlicense: 7\n", "body\n");
    let inspection = inspect_skill(&bytes);
    assert!(inspection.has_finding(FindingKind::LicenseNotString));
    assert!(inspection.loadable);
    assert!(inspection.spec_valid);
    assert!(inspection.strict_valid);
}

#[test]
fn empty_compatibility_blocks_spec_and_strict_but_stays_loadable() {
    for value in ["\"\"", "\"   \""] {
        let bytes = skill_body(
            &format!("name: demo\ndescription: desc\ncompatibility: {value}\n"),
            "body\n",
        );
        let inspection = inspect_skill(&bytes);
        assert!(
            inspection.has_finding(FindingKind::CompatibilityEmpty),
            "{value}"
        );
        assert!(inspection.loadable, "{value}");
        assert!(!inspection.spec_valid, "{value}");
        assert!(!inspection.strict_valid, "{value}");
    }
}

#[test]
fn metadata_variants() {
    let bytes = skill_body(
        "name: demo\ndescription: desc\nmetadata:\n  author: example\n  version: \"1.0\"\n",
        "body\n",
    );
    let inspection = inspect_skill(&bytes);
    assert!(inspection.findings.is_empty());
    assert_eq!(inspection.fields.metadata_string_map().unwrap().len(), 2);
    assert!(inspection.spec_valid);

    let bytes = skill_body(
        "name: demo\ndescription: desc\nmetadata:\n  nested:\n    a: b\n",
        "body\n",
    );
    let inspection = inspect_skill(&bytes);
    assert!(inspection.has_finding(FindingKind::MetadataNonStringValue));
    assert!(inspection.loadable);
    assert!(inspection.spec_valid);
    assert!(inspection.strict_valid);
    assert!(inspection.fields.metadata_string_map().is_none());
    assert!(inspection.fields.metadata.is_some());

    let bytes = skill_body(
        "name: demo\ndescription: desc\nmetadata:\n  count: 3\n",
        "body\n",
    );
    let inspection = inspect_skill(&bytes);
    assert!(inspection.has_finding(FindingKind::MetadataNonStringValue));
    assert!(inspection.strict_valid);

    let bytes = skill_body(
        "name: demo\ndescription: desc\nmetadata:\n  1: value\n",
        "body\n",
    );
    let inspection = inspect_skill(&bytes);
    assert!(inspection.has_finding(FindingKind::MetadataNonStringKey));
    assert!(inspection.loadable);
    assert!(inspection.spec_valid);
    assert!(inspection.strict_valid);

    let bytes = skill_body("name: demo\ndescription: desc\nmetadata: hello\n", "body\n");
    let inspection = inspect_skill(&bytes);
    assert!(inspection.has_finding(FindingKind::MetadataNotMapping));
    assert!(inspection.loadable);
    assert!(inspection.spec_valid);
    assert!(inspection.strict_valid);

    let bytes = skill_body(
        "name: demo\ndescription: desc\nmetadata: !custom\n  author: Example\n",
        "body\n",
    );
    let inspection = inspect_skill(&bytes);
    assert!(inspection.loadable, "{:?}", inspection.findings);
    assert!(inspection.spec_valid, "{:?}", inspection.findings);
    assert!(inspection.strict_valid, "{:?}", inspection.findings);
    assert_eq!(
        inspection
            .fields
            .metadata_string_map()
            .expect("metadata map")
            .get("author")
            .map(String::as_str),
        Some("Example")
    );
}

#[test]
fn allowed_tools_variants() {
    let bytes = skill_body(
        "name: demo\ndescription: desc\nallowed-tools: Read Grep\n",
        "body\n",
    );
    let inspection = inspect_skill(&bytes);
    assert!(inspection.findings.is_empty());
    assert_eq!(inspection.fields.allowed_tools_string(), Some("Read Grep"));
    assert!(inspection.spec_valid);

    for value in [
        "Read, Grep",
        "[Read, Grep]",
        "{Read: true}",
        "\"\"",
        "\"   \"",
    ] {
        let bytes = skill_body(
            &format!("name: demo\ndescription: desc\nallowed-tools: {value}\n"),
            "body\n",
        );
        let inspection = inspect_skill(&bytes);
        assert!(
            inspection.has_finding(FindingKind::AllowedToolsUnsupported),
            "{value}"
        );
        assert!(inspection.loadable, "{value}");
        assert!(inspection.spec_valid, "{value}");
        assert!(inspection.strict_valid, "{value}");
        assert_eq!(inspection.fields.allowed_tools_string(), None, "{value}");
        assert!(inspection.fields.allowed_tools.is_some(), "{value}");
    }
}

#[test]
fn allowed_tools_spec_example_is_informational() {
    let bytes = skill_body(
        "name: demo\ndescription: desc\nallowed-tools: Bash(git:*) Bash(jq:*) Read\n",
        "body\n",
    );
    let inspection = inspect_skill(&bytes);
    assert!(inspection.loadable, "{:?}", inspection.findings);
    assert!(inspection.spec_valid, "{:?}", inspection.findings);
    assert!(inspection.strict_valid, "{:?}", inspection.findings);
    assert_eq!(
        inspection.fields.allowed_tools_string(),
        Some("Bash(git:*) Bash(jq:*) Read")
    );
    assert!(inspection.fields.allowed_tools.is_some());
}

#[test]
fn invocation_hints_restrict_honestly() {
    let bytes = skill_with("");
    let inspection = inspect_skill(&bytes);
    assert!(inspection.invocation.model_invocable);
    assert!(inspection.invocation.user_invocable);
    assert_eq!(inspection.invocation.disable_model_invocation, None);
    assert_eq!(inspection.invocation.user_invocable_value, None);
    assert!(!inspection.invocation.model_hint_malformed);
    assert!(!inspection.invocation.user_hint_malformed);

    let bytes = skill_with("disable-model-invocation: true\n");
    let inspection = inspect_skill(&bytes);
    assert!(!inspection.invocation.model_invocable);
    assert!(inspection.invocation.user_invocable);
    assert_eq!(inspection.invocation.disable_model_invocation, Some(true));
    assert!(inspection.loadable);
    assert!(!inspection.spec_valid);
    assert!(inspection.strict_valid);
    assert!(inspection.has_finding(FindingKind::UnknownField));

    let bytes = skill_with("disable-model-invocation: false\nuser-invocable: false\n");
    let inspection = inspect_skill(&bytes);
    assert!(inspection.invocation.model_invocable);
    assert!(!inspection.invocation.user_invocable);
    assert_eq!(inspection.invocation.disable_model_invocation, Some(false));
    assert_eq!(inspection.invocation.user_invocable_value, Some(false));
    assert!(inspection.loadable);
    assert!(inspection.strict_valid);

    let bytes = skill_with("disable-model-invocation: \"yes\"\nuser-invocable: [false]\n");
    let inspection = inspect_skill(&bytes);
    assert!(!inspection.invocation.model_invocable);
    assert!(!inspection.invocation.user_invocable);
    assert!(inspection.invocation.model_hint_malformed);
    assert!(inspection.invocation.user_hint_malformed);
    assert_eq!(inspection.invocation.disable_model_invocation, None);
    assert_eq!(inspection.invocation.user_invocable_value, None);
    assert!(
        inspection
            .findings
            .iter()
            .filter(|finding| finding.kind == FindingKind::InvocationHintInvalid)
            .count()
            == 2
    );
    assert!(inspection.loadable);
    assert!(inspection.strict_valid);

    let bytes = skill_with("disable-model-invocation: !!bool true\nuser-invocable: !!bool false\n");
    let inspection = inspect_skill(&bytes);
    assert!(!inspection.invocation.model_invocable);
    assert!(!inspection.invocation.user_invocable);
    assert_eq!(inspection.invocation.disable_model_invocation, Some(true));
    assert_eq!(inspection.invocation.user_invocable_value, Some(false));
}

#[test]
fn exact_body_preserves_crlf_and_whitespace() {
    let bytes = b"---\r\nname: demo\r\ndescription: desc\r\n---\r\n\r\n  Body with CRLF\r\nTrailing  \r\n\r\n";
    let inspection = inspect_skill(bytes);
    let expected = "\r\n  Body with CRLF\r\nTrailing  \r\n\r\n";
    assert_eq!(inspection.body, expected);
    assert_eq!(inspection.body_start, bytes.len() - expected.len());
    assert_eq!(inspection.body_scalars, expected.chars().count());
    assert!(inspection.loadable);

    let bytes = b"---\nname: demo\ndescription: desc\n---\nBody no trailing newline";
    let inspection = inspect_skill(bytes);
    assert_eq!(inspection.body, "Body no trailing newline");
    assert_eq!(inspection.body_start, bytes.len() - inspection.body.len());

    let bytes = "---\nname: demo\ndescription: desc\n---\nCafe\u{301} and \u{e9}\n".as_bytes();
    let inspection = inspect_skill(bytes);
    assert_eq!(inspection.body, "Cafe\u{301} and \u{e9}\n");
}

#[test]
fn file_frontmatter_and_body_limits() {
    let header = b"---\nname: demo\ndescription: desc\n---\n".to_vec();

    let mut exact_file = header.clone();
    exact_file.extend(std::iter::repeat_n(
        b'a',
        MAX_SKILL_FILE_BYTES - exact_file.len(),
    ));
    let inspection = inspect_skill(&exact_file);
    assert!(!inspection.has_finding(FindingKind::FileTooLarge));
    assert!(inspection.has_finding(FindingKind::BodyTooLarge));
    assert!(!inspection.loadable);

    let mut over_file = header;
    over_file.extend(std::iter::repeat_n(
        b'a',
        MAX_SKILL_FILE_BYTES + 1 - over_file.len(),
    ));
    let inspection = inspect_skill(&over_file);
    assert!(inspection.has_finding(FindingKind::FileTooLarge));
    assert!(!inspection.loadable);
    assert!(inspection.body.is_empty());

    let base = "name: demo\ndescription: desc\nmetadata:\n  pad: ";
    let needed = MAX_FRONTMATTER_BYTES - base.len() - 1;
    let frontmatter = format!("{base}{}\n", "x".repeat(needed));
    let bytes = skill_body(&frontmatter, "body\n");
    let inspection = inspect_skill(&bytes);
    assert_eq!(inspection.frontmatter_bytes, MAX_FRONTMATTER_BYTES);
    assert!(!inspection.has_finding(FindingKind::FrontmatterTooLarge));
    assert!(inspection.loadable);
    assert!(inspection.spec_valid);

    let over_frontmatter = format!("{base}{}\n", "x".repeat(needed + 1));
    let bytes = skill_body(&over_frontmatter, "body\n");
    let inspection = inspect_skill(&bytes);
    assert_eq!(inspection.frontmatter_bytes, MAX_FRONTMATTER_BYTES + 1);
    assert!(inspection.has_finding(FindingKind::FrontmatterTooLarge));
    assert!(!inspection.loadable);

    let body = "a".repeat(MAX_BODY_SCALARS);
    let bytes = skill_body("name: demo\ndescription: desc\n", &body);
    let inspection = inspect_skill(&bytes);
    assert!(!inspection.has_finding(FindingKind::BodyTooLarge));
    assert_eq!(inspection.body_scalars, MAX_BODY_SCALARS);
    assert!(inspection.loadable);
    assert!(inspection.spec_valid);

    let body = "a".repeat(MAX_BODY_SCALARS + 1);
    let bytes = skill_body("name: demo\ndescription: desc\n", &body);
    let inspection = inspect_skill(&bytes);
    assert!(inspection.has_finding(FindingKind::BodyTooLarge));
    assert_eq!(inspection.body.chars().count(), MAX_BODY_SCALARS + 1);
    assert!(!inspection.loadable);

    let body = "😀".repeat(MAX_BODY_SCALARS);
    let bytes = skill_body("name: demo\ndescription: desc\n", &body);
    let inspection = inspect_skill(&bytes);
    assert_eq!(inspection.body_scalars, MAX_BODY_SCALARS);
    assert!(!inspection.has_finding(FindingKind::BodyTooLarge));
    assert!(inspection.loadable);

    let body = "😀".repeat(MAX_BODY_SCALARS + 1);
    let bytes = skill_body("name: demo\ndescription: desc\n", &body);
    let inspection = inspect_skill(&bytes);
    assert!(inspection.has_finding(FindingKind::BodyTooLarge));
    assert!(!inspection.loadable);
}

#[test]
fn parser_diagnostics_never_echo_source() {
    let secret = "super-secret-value-123";
    let bytes = format!("---\nname: demo\ndescription: \"{secret}\n---\nbody\n").into_bytes();
    let inspection = inspect_skill(&bytes);
    assert!(inspection.has_finding(FindingKind::UnparseableYaml));
    let serialized = serde_json::to_string(&inspection.findings).expect("serialize findings");
    assert!(!serialized.contains(secret), "{serialized}");
    for finding in &inspection.findings {
        assert!(!format!("{finding:?}").contains(secret));
        assert!(!finding.path.contains(secret));
    }

    let bytes =
        format!("---\nname: demo\ndescription: desc\nauthor: {secret}\n---\nbody\n").into_bytes();
    let inspection = inspect_skill(&bytes);
    let serialized = serde_json::to_string(&inspection.findings).expect("serialize findings");
    assert!(!serialized.contains(secret), "{serialized}");

    let secret_key = "super-secret-field-name";
    let bytes = format!("---\nname: demo\ndescription: desc\n{secret_key}: value\n---\nbody\n")
        .into_bytes();
    let inspection = inspect_skill(&bytes);
    let serialized = serde_json::to_string(&inspection.findings).expect("serialize findings");
    assert!(!serialized.contains(secret_key), "{serialized}");
    for finding in &inspection.findings {
        assert!(!format!("{finding:?}").contains(secret_key));
    }
}

#[test]
fn validation_levels_are_distinct() {
    let unknown = skill_with("version: \"1.0\"\n");
    let inspection = inspect_skill(&unknown);
    assert!(inspection.loadable && !inspection.spec_valid && inspection.strict_valid);

    let mismatch = skill_body("name: demo\ndescription: desc\n", "body\n");
    let inspection = inspect_skill_in(&mismatch, "other");
    assert!(inspection.loadable && !inspection.spec_valid && !inspection.strict_valid);

    let long_description = skill_body(
        &format!("name: demo\ndescription: {}\n", "a".repeat(1025)),
        "body\n",
    );
    let inspection = inspect_skill(&long_description);
    assert!(inspection.loadable && !inspection.spec_valid && !inspection.strict_valid);

    let nested_metadata = skill_body(
        "name: demo\ndescription: desc\nmetadata:\n  nested:\n    a: b\n",
        "body\n",
    );
    let inspection = inspect_skill(&nested_metadata);
    assert!(inspection.loadable && inspection.spec_valid && inspection.strict_valid);

    let allowed_tools_list = skill_body(
        "name: demo\ndescription: desc\nallowed-tools: [Read, Grep]\n",
        "body\n",
    );
    let inspection = inspect_skill(&allowed_tools_list);
    assert!(inspection.loadable && inspection.spec_valid && inspection.strict_valid);

    let fallback = inspect_skill_file(
        b"---\nname: demo\ndescription: desc\n---\nbody\n",
        SkillFileName::LowercaseSkillMd,
        None,
    );
    assert!(fallback.loadable && fallback.spec_valid && !fallback.strict_valid);

    let missing_description = skill_body("name: demo\n", "body\n");
    let inspection = inspect_skill(&missing_description);
    assert!(!inspection.loadable && !inspection.spec_valid && !inspection.strict_valid);

    let empty_body = skill_body("name: demo\ndescription: desc\n", "");
    let inspection = inspect_skill(&empty_body);
    assert!(inspection.loadable && inspection.spec_valid && inspection.strict_valid);
}

#[test]
fn yaml_anchors_aliases_and_tags_are_parsed_not_hard_failures() {
    let bytes = b"---\nname: demo\ndescription: &desc A demo description\nmetadata:\n  alias: *desc\n---\nbody\n";
    let inspection = inspect_skill(bytes);
    assert!(inspection.loadable, "{:?}", inspection.findings);
    assert!(inspection.spec_valid, "{:?}", inspection.findings);
    assert!(inspection.strict_valid, "{:?}", inspection.findings);
    assert_eq!(inspection.fields.description, "A demo description");
    let metadata = inspection
        .fields
        .metadata_string_map()
        .expect("metadata map");
    assert_eq!(
        metadata.get("alias").map(String::as_str),
        Some("A demo description")
    );

    let bytes = b"---\nname: !!str demo\ndescription: !custom Tagged description\nlicense: !!str MIT\ncompatibility: !!str Linux\nallowed-tools: !!str Read Grep\nmetadata:\n  author: !!str Example\n---\nbody\n";
    let inspection = inspect_skill(bytes);
    assert!(inspection.loadable, "{:?}", inspection.findings);
    assert!(inspection.spec_valid, "{:?}", inspection.findings);
    assert!(inspection.strict_valid, "{:?}", inspection.findings);
    assert_eq!(inspection.fields.name, "demo");
    assert_eq!(inspection.fields.description, "Tagged description");
    assert_eq!(inspection.fields.license.as_deref(), Some("MIT"));
    assert_eq!(inspection.fields.compatibility.as_deref(), Some("Linux"));
    assert_eq!(inspection.fields.allowed_tools_string(), Some("Read Grep"));
    assert_eq!(
        inspection
            .fields
            .metadata_string_map()
            .expect("metadata map")
            .get("author")
            .map(String::as_str),
        Some("Example")
    );
    let raw = inspection.fields.raw.as_ref().expect("raw");
    let mapping = raw.as_mapping().expect("mapping");
    let raw_description = mapping
        .get("description".to_owned())
        .expect("raw description");
    assert!(matches!(raw_description, serde_yaml::Value::Tagged(_)));

    for bytes in [
        b"---\n!!map\nname: demo\ndescription: desc\n---\nbody\n".as_slice(),
        b"---\n&root\nname: demo\ndescription: desc\n---\nbody\n".as_slice(),
    ] {
        let inspection = inspect_skill(bytes);
        assert!(inspection.loadable, "{:?}", inspection.findings);
        assert!(inspection.spec_valid, "{:?}", inspection.findings);
        assert_eq!(inspection.fields.name, "demo");
    }
}

#[test]
fn yaml_post_parse_depth_is_bounded() {
    let nested = format!("{}{}", "[".repeat(40), "]".repeat(40));
    let bytes = skill_body(
        &format!("name: demo\ndescription: desc\nmetadata:\n  deep: {nested}\n"),
        "body\n",
    );
    let inspection = inspect_skill(&bytes);
    assert!(inspection.loadable, "{:?}", inspection.findings);
    assert!(inspection.has_finding(FindingKind::MetadataNonStringValue));

    let mut frontmatter = String::from("name: demo\ndescription: desc\nmetadata:\n");
    for depth in 1..=70 {
        frontmatter.push_str(&"  ".repeat(depth));
        frontmatter.push_str(&format!("level{depth}:\n"));
    }
    frontmatter.push_str(&"  ".repeat(71));
    frontmatter.push_str("value: x\n");
    let bytes = skill_body(&frontmatter, "body\n");
    let inspection = inspect_skill(&bytes);
    assert!(inspection.has_finding(FindingKind::YamlTooDeep));
    assert!(!inspection.loadable);
}

#[test]
fn yaml_library_limits_reject_recursive_aliases_and_deep_flow() {
    let bytes =
        b"---\nname: demo\ndescription: desc\nmetadata:\n  cycle: &self [*self]\n---\nbody\n";
    let inspection = inspect_skill(bytes);
    assert!(!inspection.loadable);
    assert!(inspection.has_finding(FindingKind::UnparseableYaml));

    let nested = format!("{}{}", "[".repeat(200), "]".repeat(200));
    let bytes = skill_body(
        &format!("name: demo\ndescription: desc\nmetadata:\n  deep: {nested}\n"),
        "body\n",
    );
    let inspection = inspect_skill(&bytes);
    assert!(!inspection.loadable);
    assert!(inspection.has_finding(FindingKind::UnparseableYaml));
}

#[test]
fn block_scalars_and_plain_scalars_with_indicator_lines_are_valid() {
    let bytes = skill_body(
        "name: demo\ndescription: |\n  &starts with ampersand\n  !starts with bang\n  It's fine, \"quotes\" too.\nmetadata:\n  folded: >-\n    &ampersand\n    !bang\n",
        "body\n",
    );
    let inspection = inspect_skill(&bytes);
    assert!(inspection.loadable, "{:?}", inspection.findings);
    assert!(inspection.spec_valid, "{:?}", inspection.findings);
    assert_eq!(
        inspection.fields.description,
        "&starts with ampersand\n!starts with bang\nIt's fine, \"quotes\" too.\n"
    );
    let metadata = inspection
        .fields
        .metadata_string_map()
        .expect("metadata map");
    assert_eq!(
        metadata.get("folded").map(String::as_str),
        Some("&ampersand !bang")
    );
}

#[test]
fn multiline_plain_scalars_apostrophes_and_stray_quotes_are_valid() {
    let bytes = skill_body(
        "name: demo\ndescription: This description continues\n  on the next line and\n  ends here.\nmetadata:\n  note: It's fine to say \"hi\" here.\n  plain: He said \"hi without a closing quote\n",
        "body\n",
    );
    let inspection = inspect_skill(&bytes);
    assert!(inspection.loadable, "{:?}", inspection.findings);
    assert!(inspection.spec_valid, "{:?}", inspection.findings);
    assert_eq!(
        inspection.fields.description,
        "This description continues on the next line and ends here."
    );
    let metadata = inspection
        .fields
        .metadata_string_map()
        .expect("metadata map");
    assert_eq!(
        metadata.get("note").map(String::as_str),
        Some("It's fine to say \"hi\" here.")
    );
    assert_eq!(
        metadata.get("plain").map(String::as_str),
        Some("He said \"hi without a closing quote")
    );
}

#[test]
fn prose_ampersands_asterisks_and_quotes_are_valid() {
    for description in [
        "Use *emphasis*, R & D, and AT&T research.",
        "See https://example.com/?&x=1 for details.",
        "?&a value",
    ] {
        let bytes = skill_body(
            &format!("name: demo\ndescription: {description}\n"),
            "body\n",
        );
        let inspection = inspect_skill(&bytes);
        assert!(
            inspection.loadable,
            "{description}: {:?}",
            inspection.findings
        );
        assert!(
            inspection.spec_valid,
            "{description}: {:?}",
            inspection.findings
        );
    }
}

#[test]
fn no_heuristic_yaml_repair() {
    let bytes = b"---\nname: demo\ndescription: foo: bar\n---\nbody\n";
    let inspection = inspect_skill(bytes);
    assert!(inspection.has_finding(FindingKind::UnparseableYaml));
    assert!(!inspection.loadable);

    let bytes = b"---\nname:demo\ndescription: desc\n---\nbody\n";
    let inspection = inspect_skill(bytes);
    assert!(!inspection.loadable);
    assert!(
        inspection.has_finding(FindingKind::FrontmatterNotMapping)
            || inspection.has_finding(FindingKind::UnparseableYaml)
    );

    let bytes = b"---\nname: demo\ndescription: 'unterminated\n---\nbody\n";
    let inspection = inspect_skill(bytes);
    assert!(inspection.has_finding(FindingKind::UnparseableYaml));
    assert!(!inspection.loadable);
}

#[test]
fn diagnostics_report_path_field_severity_and_line() {
    let bytes = b"---\nname: demo\ndescription: desc\nauthor: Example\n---\nbody\n";
    let inspection = inspect_skill(bytes);
    let finding = inspection
        .findings
        .iter()
        .find(|finding| finding.kind == FindingKind::UnknownField)
        .expect("unknown field finding");
    assert_eq!(finding.path, "SKILL.md");
    assert_eq!(finding.field, None);
    assert_eq!(finding.line, Some(4));
    assert_eq!(finding.severity, Severity::Warning);
    let serialized = serde_json::to_string(&inspection.findings).expect("serialize findings");
    assert!(!serialized.contains("author"), "{serialized}");

    let bytes = b"---\nname: demo\ndescription: \"unterminated\n---\nbody\n";
    let inspection = inspect_skill(bytes);
    let finding = inspection
        .findings
        .iter()
        .find(|finding| finding.kind == FindingKind::UnparseableYaml)
        .expect("yaml finding");
    assert_eq!(finding.path, "SKILL.md");
    assert_eq!(finding.field, None);
    assert_eq!(finding.line, Some(4));
    assert_eq!(finding.severity, Severity::Error);

    let bytes = b"---\n  name: demo\n  description: desc\n  author: Example\n---\nbody\n";
    let inspection = inspect_skill(bytes);
    assert!(inspection.loadable);
    let finding = inspection
        .findings
        .iter()
        .find(|finding| finding.kind == FindingKind::UnknownField)
        .expect("indented unknown field finding");
    assert_eq!(finding.field, None);
    assert_eq!(finding.line, Some(4));
    let serialized = serde_json::to_string(&inspection.findings).expect("serialize findings");
    assert!(!serialized.contains("author"), "{serialized}");
}
