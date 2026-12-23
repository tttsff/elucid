//! Agent Skills format, manifest and delivery primitives.
//!
//! This crate owns the file-format and policy primitives for Elucid's Agent
//! Skills support. It has no Store, agent, UI or script-execution code. It
//! parses and validates the frontmatter of a single `SKILL.md`, builds
//! content-bound tree manifests, validates skill keys, and assembles bounded
//! delivery envelopes. It never executes scripts, reads network resources or
//! rewrites YAML or Markdown.
//!
//! The format snapshot is pinned to:
//! - `agentskills/agentskills` commit [`SPEC_SNAPSHOT_COMMIT`]
//! - `docs/specification.mdx` SHA-256 [`SPEC_SNAPSHOT_SHA256`]
//!
//! All size limits that name bytes are UTF-8 byte limits. All limits that name
//! scalars are Rust `char`/Unicode scalar-value counts. A Skill's delivered body
//! is always the exact text after the closing frontmatter delimiter line; it is
//! never trimmed, normalized or rewritten.
//!
//! # Value-free diagnostics and content-bearing values
//!
//! Diagnostics and errors contain paths, static field names, line numbers,
//! kinds and sizes only. They never contain YAML/Markdown source or matched
//! values. Unknown-field key names are untrusted content and are not echoed in
//! diagnostics; the manager can show them from the raw file.
//!
//! [`SkillInspection`], [`SkillFields`], [`TextResource`], [`VerifiedFile`],
//! catalog text, resource summaries and delivery envelopes carry content for
//! manager/agent use. They are not diagnostics and must not be logged or
//! persisted as value-free evidence wholesale.
//!
//! # Trust and key lookup
//!
//! [`SkillManifest`] and [`SkillTree`] bind exact file bytes, paths, sizes,
//! hashes, the canonical base path and the manifest digest. A skill key is an
//! identifier, not a trust token. Persisted preference/pin rows must verify
//! scope, project root, relative path and manifest digest on every lookup; never
//! look up by key alone. Activation should use the manifest-bound readers so the
//! bytes delivered are the bytes verified.
//!
//! YAML parsing relies on `serde_yaml`'s recursion and repetition limits plus
//! the post-parse [`MAX_YAML_DEPTH`] bound. YAML anchors, aliases and tags are
//! parsed rather than rejected; tags on defined fields are interpreted through
//! their inner value and remain in the preserved raw frontmatter.

pub mod delivery;
pub mod format;
pub mod manifest;
pub mod tree;

pub use delivery::{
    ActivationEnvelope, ActivationEnvelopeInput, BaseDirectory, CATALOG_PREAMBLE, CatalogEntry,
    CatalogOmission, CatalogOmissionReason, CatalogSkill, DeliveryEnvelope, DeliveryError,
    ModelCatalog, ResourceEnvelopeInput, ResourcePage, ResourceSummary, ResourceSummaryEntry,
    build_activation_envelope, build_model_catalog, build_resource_envelope,
    build_resource_summary, catalog_description, resource_page,
};
pub use format::{
    Diagnostic, FindingKind, Invocation, Severity, SkillFields, SkillFileName, SkillInspection,
    inspect_skill, inspect_skill_file, inspect_skill_in, normalize_name,
};
pub use manifest::{
    ManifestFile, SkillKeyInput, SkillManifest, canonical_base_digest, is_skill_key, sha256_hex,
    skill_key, skill_key_matches_identity, skill_keys, skill_keys_with_reserved,
};
pub use tree::{
    DEFAULT_EXCLUDED_NAMES, ResourceKind, ScanOptions, SkillTree, TextResource, TreeError,
    TreeErrorKind, TreeFile, VerifiedFile, classify_resource, read_text_resource,
    read_verified_file, resolve_resource, scan_skill_tree, validate_relative_path,
};

/// Commit of the inspected `agentskills/agentskills` specification snapshot.
pub const SPEC_SNAPSHOT_COMMIT: &str = "83021e2be457a9b6679148719c1f6074f0ad975e";

/// SHA-256 of `docs/specification.mdx` at [`SPEC_SNAPSHOT_COMMIT`].
pub const SPEC_SNAPSHOT_SHA256: &str =
    "b9079c0c10b7930e8c6a20ff2bc10cda2a3343c55185120e3f1116a1a529b220";

/// Maximum on-disk size of a loadable `SKILL.md` (128 KiB).
pub const MAX_SKILL_FILE_BYTES: usize = 128 * 1024;

/// Maximum YAML frontmatter size (32 KiB), excluding the delimiter lines.
pub const MAX_FRONTMATTER_BYTES: usize = 32 * 1024;

/// Maximum total size of all regular files in a skill tree (64 MiB).
pub const MAX_TREE_BYTES: u64 = 64 * 1024 * 1024;

/// Maximum number of regular files in a skill tree, including `SKILL.md`.
pub const MAX_TREE_FILES: usize = 1_000;

/// Maximum directory nesting depth in a skill tree, with the base at depth 0.
pub const MAX_TREE_DEPTH: usize = 64;

/// Maximum delivered body length in Unicode scalars.
pub const MAX_BODY_SCALARS: usize = 12_000;

/// Maximum size of a readable text resource (1 MiB).
pub const MAX_RESOURCE_TEXT_BYTES: u64 = 1024 * 1024;

/// Maximum number of Unicode scalars in a text resource page.
pub const MAX_RESOURCE_PAGE_SCALARS: usize = 12_000;

/// Maximum number of entries in the bounded activation resource summary.
pub const MAX_RESOURCE_SUMMARY_ENTRIES: usize = 200;

/// Maximum size in Unicode scalars of the bounded activation resource summary.
pub const MAX_RESOURCE_SUMMARY_SCALARS: usize = 2_000;

/// Maximum number of model-catalog skills.
pub const MAX_CATALOG_SKILLS: usize = 64;

/// Maximum size in Unicode scalars of the complete model catalog text.
pub const MAX_CATALOG_SCALARS: usize = 12_000;

/// Maximum assembled activation/resource envelope length in Unicode scalars.
pub const MAX_DELIVERY_SCALARS: usize = 20_000;

/// Maximum normalized skill-name length in Unicode scalars.
pub const MAX_NAME_SCALARS: usize = 64;

/// Maximum description length in Unicode scalars for strict import/spec shape.
pub const MAX_DESCRIPTION_SCALARS: usize = 1_024;

/// Maximum compatibility length in Unicode scalars when present.
pub const MAX_COMPATIBILITY_SCALARS: usize = 500;

/// Maximum catalog presentation length for a long description.
pub const CATALOG_DESCRIPTION_SCALARS: usize = 500;

/// Characters kept from the start of a long catalog description.
pub const CATALOG_DESCRIPTION_HEAD_SCALARS: usize = 299;

/// Characters kept from the end of a long catalog description.
pub const CATALOG_DESCRIPTION_TAIL_SCALARS: usize = 200;

/// Maximum post-parse YAML value depth.
pub const MAX_YAML_DEPTH: usize = 64;

/// Generated skill-key prefix.
pub const SKILL_KEY_PREFIX: &str = "sk_";

/// Baseline SHA-256 hex digits in a skill key (64-bit).
pub const SKILL_KEY_BASE_HEX_DIGITS: usize = 16;

/// Accepted hex-digit lengths for the SHA-256 prefix in a skill key.
///
/// The base key uses the first entry. Colliding identities, or keys reserved by
/// the global preference namespace, are extended to the next length that
/// distinguishes them.
pub const SKILL_KEY_PREFIX_HEX_LENGTHS: &[usize] = &[SKILL_KEY_BASE_HEX_DIGITS, 24, 32, 48, 64];
