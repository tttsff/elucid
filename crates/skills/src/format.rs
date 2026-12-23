use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use unicode_normalization::UnicodeNormalization;

use crate::{
    MAX_BODY_SCALARS, MAX_COMPATIBILITY_SCALARS, MAX_DESCRIPTION_SCALARS, MAX_FRONTMATTER_BYTES,
    MAX_NAME_SCALARS, MAX_SKILL_FILE_BYTES, MAX_YAML_DEPTH,
};

/// Severity of a skill-format finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// A hard failure: the skill is not loadable.
    Error,
    /// A policy or compatibility warning; the skill may still be loadable.
    Warning,
}

/// Kinds of skill-format findings.
///
/// Findings carry structure only. They never carry source text or untrusted
/// field names. Unknown-field keys are not echoed in diagnostics; the manager
/// can show them from the raw file. `CompatibilityEmpty` is a warning for
/// discovery but blocks both `spec_valid` and `strict_valid` because the
/// published compatibility range is 1-500 characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    BomBeforeFrontmatter,
    LeadingWhitespaceBeforeFrontmatter,
    MissingFrontmatter,
    InvalidOpeningDelimiter,
    MissingClosingDelimiter,
    InvalidUtf8,
    FileTooLarge,
    FrontmatterTooLarge,
    BodyTooLarge,
    YamlTooDeep,
    UnparseableYaml,
    FrontmatterNotMapping,
    MissingName,
    NameNotString,
    NameEmpty,
    UnsafeName,
    MissingDescription,
    DescriptionNotString,
    DescriptionEmpty,
    LowercaseSkillFile,
    NameTooLong,
    NameInvalidCharacter,
    NameLeadingHyphen,
    NameTrailingHyphen,
    NameConsecutiveHyphens,
    NameNotLowercase,
    NameDirectoryMismatch,
    DescriptionTooLong,
    LicenseNotString,
    CompatibilityNotString,
    CompatibilityEmpty,
    CompatibilityTooLong,
    MetadataNotMapping,
    MetadataNonStringKey,
    MetadataNonStringValue,
    AllowedToolsUnsupported,
    UnknownField,
    NonStringFieldKey,
    InvocationHintInvalid,
    EmptyBody,
}

impl FindingKind {
    /// Whether this finding is a hard failure (blocks `loadable`).
    pub const fn is_hard(self) -> bool {
        matches!(
            self,
            Self::BomBeforeFrontmatter
                | Self::LeadingWhitespaceBeforeFrontmatter
                | Self::MissingFrontmatter
                | Self::InvalidOpeningDelimiter
                | Self::MissingClosingDelimiter
                | Self::InvalidUtf8
                | Self::FileTooLarge
                | Self::FrontmatterTooLarge
                | Self::BodyTooLarge
                | Self::YamlTooDeep
                | Self::UnparseableYaml
                | Self::FrontmatterNotMapping
                | Self::MissingName
                | Self::NameNotString
                | Self::NameEmpty
                | Self::UnsafeName
                | Self::MissingDescription
                | Self::DescriptionNotString
                | Self::DescriptionEmpty
        )
    }

    /// Severity derived from the finding kind.
    pub const fn severity(self) -> Severity {
        if self.is_hard() {
            Severity::Error
        } else {
            Severity::Warning
        }
    }

    /// Whether this finding prevents the reference-validator-shaped skill.
    ///
    /// This follows the reference validator's documented checks plus the
    /// format's 1-500 compatibility minimum. Its leniencies for lowercase
    /// `skill.md`, optional-field shapes and nonstandard `allowed-tools` remain
    /// loadable warnings; strict import/create still checks the name,
    /// description, compatibility and exact-file rules.
    pub const fn blocks_spec(self) -> bool {
        if self.is_hard() {
            return true;
        }
        matches!(
            self,
            Self::NameTooLong
                | Self::NameInvalidCharacter
                | Self::NameLeadingHyphen
                | Self::NameTrailingHyphen
                | Self::NameConsecutiveHyphens
                | Self::NameNotLowercase
                | Self::NameDirectoryMismatch
                | Self::DescriptionTooLong
                | Self::CompatibilityNotString
                | Self::CompatibilityEmpty
                | Self::CompatibilityTooLong
                | Self::UnknownField
                | Self::NonStringFieldKey
                | Self::InvocationHintInvalid
        )
    }

    /// Whether this finding prevents strict import/create.
    ///
    /// Unknown extensions, metadata shapes, `allowed-tools` variants and
    /// invocation hints are allowed with warnings; name, description,
    /// compatibility and exact-file requirements are not.
    pub const fn blocks_strict(self) -> bool {
        if self.is_hard() {
            return true;
        }
        matches!(
            self,
            Self::LowercaseSkillFile
                | Self::NameTooLong
                | Self::NameInvalidCharacter
                | Self::NameLeadingHyphen
                | Self::NameTrailingHyphen
                | Self::NameConsecutiveHyphens
                | Self::NameNotLowercase
                | Self::NameDirectoryMismatch
                | Self::DescriptionTooLong
                | Self::CompatibilityNotString
                | Self::CompatibilityEmpty
                | Self::CompatibilityTooLong
        )
    }
}

/// A value-free skill diagnostic: path, field, line and kind only.
///
/// The diagnostic never contains source text, an untrusted field name or a
/// matched value. `field` is a static name for one of the six defined fields or
/// a recognized invocation hint; it is `None` for unknown fields and for
/// non-string keys. `path` is a skill-relative file name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub severity: Severity,
    pub kind: FindingKind,
    pub path: String,
    pub field: Option<String>,
    pub line: Option<u32>,
}

impl Diagnostic {
    pub fn new(
        kind: FindingKind,
        path: impl Into<String>,
        field: Option<&str>,
        line: Option<u32>,
    ) -> Self {
        Self {
            severity: kind.severity(),
            kind,
            path: path.into(),
            field: field.map(str::to_owned),
            line,
        }
    }
}

/// The recognized `SKILL.md` file names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillFileName {
    /// Exact, case-sensitive `SKILL.md` (strict import/create).
    SkillMd,
    /// Lowercase `skill.md` fallback (lenient discovery only).
    LowercaseSkillMd,
}

impl SkillFileName {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SkillMd => "SKILL.md",
            Self::LowercaseSkillMd => "skill.md",
        }
    }

    pub const fn is_fallback(self) -> bool {
        matches!(self, Self::LowercaseSkillMd)
    }

    pub fn from_file_name(name: &str) -> Option<Self> {
        match name {
            "SKILL.md" => Some(Self::SkillMd),
            "skill.md" => Some(Self::LowercaseSkillMd),
            _ => None,
        }
    }
}

/// Post-parse skill fields.
///
/// Required fields are always present as strings in the returned inspection;
/// a hard failure may leave them empty. Optional raw YAML values and the full
/// parsed frontmatter mapping are retained for display/preservation. This crate
/// never serializes a rewritten `SKILL.md`: edits stay raw-text.
/// Content-bearing parsed frontmatter fields.
///
/// This type carries untrusted skill content for manager display and
/// preservation. It is not a diagnostic. `raw`, `unknown`, `metadata` and
/// `allowed_tools` preserve YAML values (including unknown tags) and must not be
/// logged or persisted as value-free evidence. Diagnostics live in
/// [`SkillInspection::findings`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SkillFields {
    /// NFKC-normalized, trimmed, Unicode-lowercased display name.
    pub name: String,
    /// Description exactly as parsed (not trimmed or normalized).
    pub description: String,
    /// License string, when the value is a string.
    pub license: Option<String>,
    /// Compatibility string, when the value is a string.
    pub compatibility: Option<String>,
    /// Raw parsed `metadata` value, if present.
    pub metadata: Option<Value>,
    /// Raw parsed `allowed-tools` value, if present.
    ///
    /// Informational only: Elucid never treats this value as a tool grant,
    /// approval or permission. Use [`SkillFields::allowed_tools_string`] for the
    /// non-empty comma-free scalar form, or show the raw value for display.
    pub allowed_tools: Option<Value>,
    /// Other top-level fields, preserved by name. These names and values are
    /// untrusted content and are not echoed in diagnostics.
    pub unknown: BTreeMap<String, Value>,
    /// Full parsed frontmatter value, if YAML parsing succeeded.
    pub raw: Option<Value>,
}

impl SkillFields {
    /// Return `metadata` as a string-to-string map, or `None` if it is not one.
    pub fn metadata_string_map(&self) -> Option<BTreeMap<String, String>> {
        let Value::Mapping(mapping) = untag(self.metadata.as_ref()?) else {
            return None;
        };
        let mut values = BTreeMap::new();
        for (key, value) in mapping {
            values.insert(
                untag(key).as_str()?.to_owned(),
                untag(value).as_str()?.to_owned(),
            );
        }
        Some(values)
    }

    /// Return `allowed-tools` only when it is a non-empty, comma-free scalar.
    ///
    /// This value is informational only. It never grants tools or permissions,
    /// and no per-token grammar is validated. List, comma and non-scalar
    /// variants are warned and ignored.
    pub fn allowed_tools_string(&self) -> Option<&str> {
        let value = untag(self.allowed_tools.as_ref()?).as_str()?;
        if value.trim().is_empty() || value.contains(',') {
            None
        } else {
            Some(value)
        }
    }
}

/// Restrictive invocation hints.
///
/// Only the restrictive direction is honored. `disable-model-invocation: true`
/// removes the skill from the model catalog/tool; `user-invocable: false`
/// removes it from the user picker. A malformed hint is treated conservatively
/// as non-exposure in that direction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invocation {
    /// Whether the skill may be exposed to the model.
    pub model_invocable: bool,
    /// Whether the skill may be selected by the user.
    pub user_invocable: bool,
    /// Valid parsed `disable-model-invocation` value, if any.
    pub disable_model_invocation: Option<bool>,
    /// Valid parsed `user-invocable` value, if any.
    pub user_invocable_value: Option<bool>,
    /// Whether `disable-model-invocation` was present with a malformed value.
    pub model_hint_malformed: bool,
    /// Whether `user-invocable` was present with a malformed value.
    pub user_hint_malformed: bool,
}

impl Default for Invocation {
    fn default() -> Self {
        Self {
            model_invocable: true,
            user_invocable: true,
            disable_model_invocation: None,
            user_invocable_value: None,
            model_hint_malformed: false,
            user_hint_malformed: false,
        }
    }
}

/// Result of inspecting one `SKILL.md` byte string.
///
/// This is a content-bearing result: it includes the exact Markdown body and
/// parsed YAML values for manager/agent delivery. It is not a diagnostic. Do
/// not log or persist it as value-free evidence; use `findings` for diagnostics
/// and metadata/digest fields for durable evidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillInspection {
    /// Parsed fields. Empty when parsing failed before a mapping was available.
    pub fields: SkillFields,
    /// Exact delivered body after the closing frontmatter delimiter line.
    pub body: String,
    /// Byte offset of `body` in the inspected file, or 0 if it was not located.
    pub body_start: usize,
    /// YAML frontmatter byte count, excluding the delimiter lines.
    pub frontmatter_bytes: usize,
    /// Unicode scalar count of `body`.
    pub body_scalars: usize,
    /// Whether the reference-validator-shaped constraints pass.
    pub spec_valid: bool,
    /// Whether all hard (discovery) constraints pass.
    pub loadable: bool,
    /// Whether loadable plus strict import/create constraints pass.
    pub strict_valid: bool,
    /// Value-free diagnostics.
    pub findings: Vec<Diagnostic>,
    /// Invocation restrictions.
    pub invocation: Invocation,
}

impl SkillInspection {
    /// Whether the inspection contains the given finding kind.
    pub fn has_finding(&self, kind: FindingKind) -> bool {
        self.findings.iter().any(|finding| finding.kind == kind)
    }

    fn finish(mut self) -> Self {
        self.findings.sort_by(|left, right| {
            left.severity
                .cmp(&right.severity)
                .then_with(|| {
                    left.line
                        .unwrap_or(u32::MAX)
                        .cmp(&right.line.unwrap_or(u32::MAX))
                })
                .then_with(|| left.field.cmp(&right.field))
                .then_with(|| left.kind.cmp(&right.kind))
        });
        let loadable = !self.findings.iter().any(|finding| finding.kind.is_hard());
        self.loadable = loadable;
        self.strict_valid = loadable
            && !self
                .findings
                .iter()
                .any(|finding| finding.kind.blocks_strict());
        self.spec_valid = loadable
            && !self
                .findings
                .iter()
                .any(|finding| finding.kind.blocks_spec());
        self
    }
}

/// Normalize a skill name: NFKC, trim, then Unicode lowercase.
pub fn normalize_name(raw: &str) -> String {
    let normalized: String = raw.trim().nfkc().collect();
    normalized.trim().to_lowercase()
}

/// Inspect a `SKILL.md` byte string without a directory check.
///
/// This is the content-only entry point: name-to-directory matching is not
/// checked because no directory name is supplied. Use [`inspect_skill_in`] or
/// [`inspect_skill_file`] when checking a directory.
pub fn inspect_skill(bytes: &[u8]) -> SkillInspection {
    inspect_skill_file(bytes, SkillFileName::SkillMd, None)
}

/// Inspect an exact `SKILL.md` and check its directory name.
pub fn inspect_skill_in(bytes: &[u8], directory_name: &str) -> SkillInspection {
    inspect_skill_file(bytes, SkillFileName::SkillMd, Some(directory_name))
}

/// Inspect a skill file with an explicit file name and optional directory name.
pub fn inspect_skill_file(
    bytes: &[u8],
    file_name: SkillFileName,
    directory_name: Option<&str>,
) -> SkillInspection {
    let path = file_name.as_str();
    let mut findings = Vec::new();

    if file_name.is_fallback() {
        add(
            &mut findings,
            path,
            FindingKind::LowercaseSkillFile,
            None,
            None,
        );
    }

    if bytes.len() > MAX_SKILL_FILE_BYTES {
        add(&mut findings, path, FindingKind::FileTooLarge, None, None);
        return inspection(
            findings,
            SkillFields::default(),
            String::new(),
            0,
            0,
            0,
            Invocation::default(),
        );
    }

    let Ok(text) = std::str::from_utf8(bytes) else {
        add(&mut findings, path, FindingKind::InvalidUtf8, None, None);
        return inspection(
            findings,
            SkillFields::default(),
            String::new(),
            0,
            0,
            0,
            Invocation::default(),
        );
    };

    if text.starts_with('\u{feff}') {
        add(
            &mut findings,
            path,
            FindingKind::BomBeforeFrontmatter,
            None,
            None,
        );
        return inspection(
            findings,
            SkillFields::default(),
            String::new(),
            0,
            0,
            0,
            Invocation::default(),
        );
    }

    if text.chars().next().is_some_and(char::is_whitespace) {
        let kind = if text.trim_start().starts_with("---") {
            FindingKind::LeadingWhitespaceBeforeFrontmatter
        } else {
            FindingKind::MissingFrontmatter
        };
        add(&mut findings, path, kind, None, None);
        return inspection(
            findings,
            SkillFields::default(),
            String::new(),
            0,
            0,
            0,
            Invocation::default(),
        );
    }

    if !text.starts_with("---") {
        add(
            &mut findings,
            path,
            FindingKind::MissingFrontmatter,
            None,
            None,
        );
        return inspection(
            findings,
            SkillFields::default(),
            String::new(),
            0,
            0,
            0,
            Invocation::default(),
        );
    }

    let (opening_end, opening_next) = line_bounds(text, 0);
    if !is_delimiter_line(&text[..opening_end]) {
        add(
            &mut findings,
            path,
            FindingKind::InvalidOpeningDelimiter,
            None,
            Some(1),
        );
        return inspection(
            findings,
            SkillFields::default(),
            String::new(),
            0,
            0,
            0,
            Invocation::default(),
        );
    }

    let Some(opening_next) = opening_next else {
        add(
            &mut findings,
            path,
            FindingKind::MissingClosingDelimiter,
            None,
            None,
        );
        return inspection(
            findings,
            SkillFields::default(),
            String::new(),
            0,
            0,
            0,
            Invocation::default(),
        );
    };

    let mut cursor = opening_next;
    let mut closing = None;
    loop {
        let (content_end, next) = line_bounds(text, cursor);
        if is_delimiter_line(&text[cursor..content_end]) {
            let body_start = next.unwrap_or(text.len());
            closing = Some((cursor, body_start));
            break;
        }
        match next {
            Some(next) => cursor = next,
            None => break,
        }
    }

    let Some((closing_start, body_start)) = closing else {
        add(
            &mut findings,
            path,
            FindingKind::MissingClosingDelimiter,
            None,
            None,
        );
        return inspection(
            findings,
            SkillFields::default(),
            String::new(),
            0,
            0,
            0,
            Invocation::default(),
        );
    };

    let frontmatter = &text[opening_next..closing_start];
    let frontmatter_bytes = frontmatter.len();
    let body = &text[body_start..];
    let body_scalars = body.chars().count();

    if body_scalars > MAX_BODY_SCALARS {
        add(&mut findings, path, FindingKind::BodyTooLarge, None, None);
    }
    if body.is_empty() {
        add(&mut findings, path, FindingKind::EmptyBody, None, None);
    }

    if frontmatter_bytes > MAX_FRONTMATTER_BYTES {
        add(
            &mut findings,
            path,
            FindingKind::FrontmatterTooLarge,
            None,
            None,
        );
        return inspection(
            findings,
            SkillFields::default(),
            body.to_owned(),
            body_start,
            frontmatter_bytes,
            body_scalars,
            Invocation::default(),
        );
    }

    let value: Value = match serde_yaml::from_str(frontmatter) {
        Ok(value) => value,
        Err(error) => {
            let line = error.location().map(|location| {
                u32::try_from(location.line())
                    .unwrap_or(u32::MAX)
                    .saturating_add(1)
            });
            add(
                &mut findings,
                path,
                FindingKind::UnparseableYaml,
                None,
                line,
            );
            return inspection(
                findings,
                SkillFields::default(),
                body.to_owned(),
                body_start,
                frontmatter_bytes,
                body_scalars,
                Invocation::default(),
            );
        }
    };

    if value_depth(&value) > MAX_YAML_DEPTH {
        add(&mut findings, path, FindingKind::YamlTooDeep, None, None);
        return inspection(
            findings,
            SkillFields::default(),
            body.to_owned(),
            body_start,
            frontmatter_bytes,
            body_scalars,
            Invocation::default(),
        );
    }

    let mut fields = SkillFields {
        raw: Some(value.clone()),
        ..SkillFields::default()
    };
    let Some(mapping) = untag(&value).as_mapping() else {
        add(
            &mut findings,
            path,
            FindingKind::FrontmatterNotMapping,
            None,
            None,
        );
        return inspection(
            findings,
            fields,
            body.to_owned(),
            body_start,
            frontmatter_bytes,
            body_scalars,
            Invocation::default(),
        );
    };

    let mut invocation = Invocation::default();
    let mut seen_name = false;
    let mut seen_description = false;

    for (key_value, raw_value) in mapping {
        let Some(key) = untag(key_value).as_str() else {
            add(
                &mut findings,
                path,
                FindingKind::NonStringFieldKey,
                None,
                None,
            );
            continue;
        };
        let value = untag(raw_value);
        let line = field_line(frontmatter, key);
        match key {
            "name" => {
                seen_name = true;
                if let Some(raw) = value.as_str() {
                    fields.name = process_name(raw, directory_name, line, path, &mut findings);
                } else {
                    add(
                        &mut findings,
                        path,
                        FindingKind::NameNotString,
                        Some("name"),
                        line,
                    );
                }
            }
            "description" => {
                seen_description = true;
                if let Some(raw) = value.as_str() {
                    fields.description = raw.to_owned();
                    if raw.trim().is_empty() {
                        add(
                            &mut findings,
                            path,
                            FindingKind::DescriptionEmpty,
                            Some("description"),
                            line,
                        );
                    } else if raw.chars().count() > MAX_DESCRIPTION_SCALARS {
                        add(
                            &mut findings,
                            path,
                            FindingKind::DescriptionTooLong,
                            Some("description"),
                            line,
                        );
                    }
                } else {
                    add(
                        &mut findings,
                        path,
                        FindingKind::DescriptionNotString,
                        Some("description"),
                        line,
                    );
                }
            }
            "license" => {
                if let Some(raw) = value.as_str() {
                    fields.license = Some(raw.to_owned());
                } else {
                    add(
                        &mut findings,
                        path,
                        FindingKind::LicenseNotString,
                        Some("license"),
                        line,
                    );
                }
            }
            "compatibility" => {
                if let Some(raw) = value.as_str() {
                    fields.compatibility = Some(raw.to_owned());
                    if raw.trim().is_empty() {
                        add(
                            &mut findings,
                            path,
                            FindingKind::CompatibilityEmpty,
                            Some("compatibility"),
                            line,
                        );
                    } else if raw.chars().count() > MAX_COMPATIBILITY_SCALARS {
                        add(
                            &mut findings,
                            path,
                            FindingKind::CompatibilityTooLong,
                            Some("compatibility"),
                            line,
                        );
                    }
                } else {
                    add(
                        &mut findings,
                        path,
                        FindingKind::CompatibilityNotString,
                        Some("compatibility"),
                        line,
                    );
                }
            }
            "metadata" => {
                fields.metadata = Some(raw_value.clone());
                match value {
                    Value::Mapping(metadata) => {
                        for (metadata_key, metadata_value) in metadata {
                            if untag(metadata_key).as_str().is_none() {
                                add(
                                    &mut findings,
                                    path,
                                    FindingKind::MetadataNonStringKey,
                                    Some("metadata"),
                                    line,
                                );
                            }
                            if untag(metadata_value).as_str().is_none() {
                                add(
                                    &mut findings,
                                    path,
                                    FindingKind::MetadataNonStringValue,
                                    Some("metadata"),
                                    line,
                                );
                            }
                        }
                    }
                    _ => add(
                        &mut findings,
                        path,
                        FindingKind::MetadataNotMapping,
                        Some("metadata"),
                        line,
                    ),
                }
            }
            "allowed-tools" => {
                fields.allowed_tools = Some(raw_value.clone());
                let valid = value
                    .as_str()
                    .is_some_and(|tools| !tools.trim().is_empty() && !tools.contains(','));
                if !valid {
                    add(
                        &mut findings,
                        path,
                        FindingKind::AllowedToolsUnsupported,
                        Some("allowed-tools"),
                        line,
                    );
                }
            }
            _ => {
                fields.unknown.insert(key.to_owned(), raw_value.clone());
                add(&mut findings, path, FindingKind::UnknownField, None, line);
                match key {
                    "disable-model-invocation" => match value {
                        Value::Bool(enabled) => {
                            invocation.disable_model_invocation = Some(*enabled);
                            invocation.model_invocable = !*enabled;
                        }
                        _ => {
                            invocation.model_invocable = false;
                            invocation.model_hint_malformed = true;
                            add(
                                &mut findings,
                                path,
                                FindingKind::InvocationHintInvalid,
                                Some(key),
                                line,
                            );
                        }
                    },
                    "user-invocable" => match value {
                        Value::Bool(invocable) => {
                            invocation.user_invocable_value = Some(*invocable);
                            invocation.user_invocable = *invocable;
                        }
                        _ => {
                            invocation.user_invocable = false;
                            invocation.user_hint_malformed = true;
                            add(
                                &mut findings,
                                path,
                                FindingKind::InvocationHintInvalid,
                                Some(key),
                                line,
                            );
                        }
                    },
                    _ => {}
                }
            }
        }
    }

    if !seen_name {
        add(
            &mut findings,
            path,
            FindingKind::MissingName,
            Some("name"),
            None,
        );
    }
    if !seen_description {
        add(
            &mut findings,
            path,
            FindingKind::MissingDescription,
            Some("description"),
            None,
        );
    }

    inspection(
        findings,
        fields,
        body.to_owned(),
        body_start,
        frontmatter_bytes,
        body_scalars,
        invocation,
    )
}

fn process_name(
    raw: &str,
    directory_name: Option<&str>,
    line: Option<u32>,
    path: &str,
    findings: &mut Vec<Diagnostic>,
) -> String {
    let normalized = normalize_name(raw);
    if normalized.is_empty() {
        add(findings, path, FindingKind::NameEmpty, Some("name"), line);
        return normalized;
    }

    if has_unsafe_name_char(raw) || has_unsafe_name_char(&normalized) {
        add(findings, path, FindingKind::UnsafeName, Some("name"), line);
    }

    let nfkc: String = raw.trim().nfkc().collect();
    let nfkc_trimmed = nfkc.trim();
    if nfkc_trimmed != normalized {
        add(
            findings,
            path,
            FindingKind::NameNotLowercase,
            Some("name"),
            line,
        );
    }

    if normalized.chars().count() > MAX_NAME_SCALARS {
        add(findings, path, FindingKind::NameTooLong, Some("name"), line);
    }
    if normalized
        .chars()
        .any(|character| !(character.is_alphanumeric() || character == '-'))
    {
        add(
            findings,
            path,
            FindingKind::NameInvalidCharacter,
            Some("name"),
            line,
        );
    }
    if normalized.starts_with('-') {
        add(
            findings,
            path,
            FindingKind::NameLeadingHyphen,
            Some("name"),
            line,
        );
    }
    if normalized.ends_with('-') {
        add(
            findings,
            path,
            FindingKind::NameTrailingHyphen,
            Some("name"),
            line,
        );
    }
    if normalized.contains("--") {
        add(
            findings,
            path,
            FindingKind::NameConsecutiveHyphens,
            Some("name"),
            line,
        );
    }

    if let Some(directory_name) = directory_name {
        let directory: String = directory_name.nfkc().collect();
        if directory != nfkc_trimmed {
            add(
                findings,
                path,
                FindingKind::NameDirectoryMismatch,
                Some("name"),
                line,
            );
        }
    }

    normalized
}

fn has_unsafe_name_char(value: &str) -> bool {
    value.chars().any(|character| {
        character.is_control() || matches!(character, '/' | '\\' | '\u{2028}' | '\u{2029}')
    })
}

fn add(
    findings: &mut Vec<Diagnostic>,
    path: &str,
    kind: FindingKind,
    field: Option<&str>,
    line: Option<u32>,
) {
    findings.push(Diagnostic::new(kind, path, field, line));
}

fn inspection(
    findings: Vec<Diagnostic>,
    fields: SkillFields,
    body: String,
    body_start: usize,
    frontmatter_bytes: usize,
    body_scalars: usize,
    invocation: Invocation,
) -> SkillInspection {
    SkillInspection {
        fields,
        body,
        body_start,
        frontmatter_bytes,
        body_scalars,
        spec_valid: false,
        loadable: false,
        strict_valid: false,
        findings,
        invocation,
    }
    .finish()
}

fn is_delimiter_line(line: &str) -> bool {
    line.trim_end_matches([' ', '\t']) == "---"
}

fn line_bounds(text: &str, start: usize) -> (usize, Option<usize>) {
    let bytes = text.as_bytes();
    let mut index = start;
    while index < bytes.len() && bytes[index] != b'\n' && bytes[index] != b'\r' {
        index += 1;
    }
    let content_end = index;
    if index == bytes.len() {
        return (content_end, None);
    }
    if bytes[index] == b'\r' && index + 1 < bytes.len() && bytes[index + 1] == b'\n' {
        (content_end, Some(index + 2))
    } else {
        (content_end, Some(index + 1))
    }
}

fn field_line(frontmatter: &str, field: &str) -> Option<u32> {
    let lines: Vec<&str> = frontmatter
        .lines()
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    let minimum_indent = lines
        .iter()
        .filter(|line| {
            let trimmed = line.trim_start();
            !trimmed.is_empty() && !trimmed.starts_with('#')
        })
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    for (index, line) in lines.iter().enumerate() {
        if line.len() - line.trim_start().len() != minimum_indent {
            continue;
        }
        if key_line_matches(line.trim_start(), field) {
            return Some(u32::try_from(index + 2).unwrap_or(u32::MAX));
        }
    }
    None
}

fn key_line_matches(line: &str, field: &str) -> bool {
    if let Some(rest) = line.strip_prefix(field)
        && colon_separates_value(rest.trim_start())
    {
        return true;
    }
    if let Some(rest) = line.strip_prefix('"').or_else(|| line.strip_prefix('\''))
        && let Some(rest) = rest.strip_prefix(field)
        && let Some(rest) = rest.strip_prefix('"').or_else(|| rest.strip_prefix('\''))
        && colon_separates_value(rest.trim_start())
    {
        return true;
    }
    false
}

fn colon_separates_value(rest: &str) -> bool {
    rest.strip_prefix(':')
        .is_some_and(|after| after.is_empty() || after.starts_with(' ') || after.starts_with('\t'))
}

fn untag(mut value: &Value) -> &Value {
    while let Value::Tagged(tagged) = value {
        value = &tagged.value;
    }
    value
}

fn value_depth(root: &Value) -> usize {
    let mut maximum = 0;
    let mut stack = vec![(root, 1usize)];
    while let Some((value, depth)) = stack.pop() {
        maximum = maximum.max(depth);
        match value {
            Value::Sequence(sequence) => {
                for item in sequence {
                    stack.push((item, depth + 1));
                }
            }
            Value::Mapping(mapping) => {
                for (key, value) in mapping {
                    stack.push((key, depth + 1));
                    stack.push((value, depth + 1));
                }
            }
            Value::Tagged(tagged) => stack.push((&tagged.value, depth + 1)),
            _ => {}
        }
    }
    maximum
}
