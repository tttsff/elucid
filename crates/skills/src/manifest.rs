use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{SKILL_KEY_PREFIX, SKILL_KEY_PREFIX_HEX_LENGTHS};

/// Lowercase hexadecimal SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(64);
    for byte in digest {
        output.push(char::from(HEX[usize::from(byte >> 4)]));
        output.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    output
}

/// Stable identity inputs for a server-generated skill key.
///
/// `scope`, `project_root`, `root` and `relative_path` are part of the hashed
/// identity. Callers should pass canonical scope/root/project strings and a
/// manifest-relative skill directory using `/` separators. The key deliberately
/// changes if any of these moves.
///
/// A key is an identifier, not a trust token. Persisted rows must verify these
/// identity fields (and the manifest digest) on every lookup; never look up by
/// key alone.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SkillKeyInput {
    pub scope: String,
    pub project_root: Option<String>,
    pub root: String,
    pub relative_path: String,
}

impl SkillKeyInput {
    pub fn new(scope: &str, project_root: Option<&str>, root: &str, relative_path: &str) -> Self {
        Self {
            scope: scope.to_owned(),
            project_root: project_root.map(str::to_owned),
            root: root.to_owned(),
            relative_path: relative_path.to_owned(),
        }
    }
}

/// Base skill key: `sk_` plus the first 16 lowercase SHA-256 hex digits.
///
/// This function cannot see other keys or global preference reservations. Use
/// [`skill_keys`] for a candidate set and [`skill_keys_with_reserved`] when
/// assigning over the global preference namespace.
pub fn skill_key(input: &SkillKeyInput) -> String {
    let hash = sha256_hex(&skill_key_identity(input));
    let length = SKILL_KEY_PREFIX_HEX_LENGTHS[0];
    format!("{SKILL_KEY_PREFIX}{}", &hash[..length])
}

/// Assign collision-extended skill keys to a candidate set.
///
/// Identical identities receive the same key. Different identities whose base
/// prefixes collide are both extended to the smallest accepted hex-prefix length
/// that distinguishes them. The result is deterministic for the set and is
/// returned in input order.
///
/// This variant has no global reservations and is suitable only for in-memory
/// candidate sets. Task 4 preference allocation must use
/// [`skill_keys_with_reserved`] with the global reserved/existing keys.
pub fn skill_keys(inputs: &[SkillKeyInput]) -> Vec<String> {
    skill_keys_with_reserved(inputs, &[])
}

/// Assign collision-extended keys while avoiding globally reserved keys.
///
/// `reserved_keys` are exact generated-key strings owned by identities that are
/// not in `inputs` (for example preference rows for projects that are not being
/// scanned). A returned key avoids every exact reserved key at each accepted
/// prefix length; reserved keys themselves are not extended by this function.
///
/// To compute over the global preference namespace, include the identity of
/// every existing preference row that can be reconstructed in `inputs` together
/// with new candidates, and pass the keys of rows that cannot be included as
/// `reserved_keys`. Compare the returned keys with stored rows and update any
/// row whose key extended (and its pins) atomically; do not keep the old key.
/// Identical identities get the same key. Reserved matching is exact key
/// equality, because `skill_preferences.key` is a primary key; a candidate key
/// that is merely a prefix of a reserved key is a different key. Keys are
/// identifiers: every lookup must still verify the stored scope, project root,
/// relative path and manifest digest, never the key alone.
///
/// The longest accepted key is 64 SHA-256 hex digits. If that full prefix is
/// itself reserved or shared, no further extension is possible (a full 256-bit
/// collision); callers should treat that as a fatal collision.
pub fn skill_keys_with_reserved(inputs: &[SkillKeyInput], reserved_keys: &[String]) -> Vec<String> {
    if inputs.is_empty() {
        return Vec::new();
    }
    let identities: Vec<Vec<u8>> = inputs.iter().map(skill_key_identity).collect();
    let hashes: Vec<String> = identities
        .iter()
        .map(|identity| sha256_hex(identity))
        .collect();
    let reserved: BTreeSet<String> = reserved_keys.iter().cloned().collect();
    let lengths = assign_key_lengths(&hashes, &identities, &reserved);
    inputs
        .iter()
        .enumerate()
        .map(|(index, _)| format!("{SKILL_KEY_PREFIX}{}", &hashes[index][..lengths[index]]))
        .collect()
}

fn assign_key_lengths(
    hashes: &[String],
    identities: &[Vec<u8>],
    reserved: &BTreeSet<String>,
) -> Vec<usize> {
    let mut lengths = vec![SKILL_KEY_PREFIX_HEX_LENGTHS[0]; hashes.len()];
    for index in 0..hashes.len() {
        for (position, length) in SKILL_KEY_PREFIX_HEX_LENGTHS.iter().enumerate() {
            let prefix = &hashes[index][..*length];
            let key = format!("{SKILL_KEY_PREFIX}{prefix}");
            let collides_with_inputs = (0..hashes.len()).any(|other| {
                other != index
                    && identities[other] != identities[index]
                    && hashes[other].starts_with(prefix)
            });
            let collides_with_reserved = reserved.contains(&key);
            lengths[index] = *length;
            if !collides_with_inputs && !collides_with_reserved {
                break;
            }
            if position + 1 == SKILL_KEY_PREFIX_HEX_LENGTHS.len() {
                break;
            }
        }
    }
    lengths
}

/// Whether a string has the shape of a generated skill key.
pub fn is_skill_key(key: &str) -> bool {
    let Some(rest) = key.strip_prefix(SKILL_KEY_PREFIX) else {
        return false;
    };
    SKILL_KEY_PREFIX_HEX_LENGTHS.contains(&rest.len())
        && rest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Whether a stored key is a valid SHA-256 prefix for this identity.
///
/// This is a consistency check only. It does not prove the key is the one
/// assigned in the current global namespace: collision extension depends on the
/// candidate and reserved sets. A lookup must also verify the stored scope,
/// project root, relative path and manifest digest; never trust the key alone.
pub fn skill_key_matches_identity(input: &SkillKeyInput, key: &str) -> bool {
    let Some(hex) = key.strip_prefix(SKILL_KEY_PREFIX) else {
        return false;
    };
    if !SKILL_KEY_PREFIX_HEX_LENGTHS.contains(&hex.len()) {
        return false;
    }
    let hash = sha256_hex(&skill_key_identity(input));
    hash.starts_with(hex)
}

/// One regular file in a skill manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestFile {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

/// Content-bound skill manifest (trust manifest).
///
/// `files` is sorted by manifest-relative path. `tree_digest` binds the sorted
/// path/size/hash records; `canonical_base_digest` binds the canonical base
/// directory string; `manifest_digest` binds both. This manifest is the trust
/// snapshot for the exact bytes and base path.
///
/// A skill key or a manifest digest alone is not a lookup identity. Persisted
/// preference/pin rows must verify scope, project root, relative path and
/// manifest digest on every lookup. Activation must read each file once and
/// compare its bytes against the pinned per-file hashes before delivering them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillManifest {
    pub files: Vec<ManifestFile>,
    pub file_count: usize,
    pub total_bytes: u64,
    pub tree_digest: String,
    pub canonical_base: String,
    pub canonical_base_digest: String,
    pub manifest_digest: String,
}

impl SkillManifest {
    /// Build a deterministic manifest, sorting `files` by path.
    pub fn new(canonical_base: impl Into<String>, mut files: Vec<ManifestFile>) -> Self {
        files.sort_by(|left, right| left.path.cmp(&right.path));
        let file_count = files.len();
        let total_bytes = files.iter().map(|file| file.size).sum();
        let tree_digest = tree_digest(&files);
        let canonical_base = canonical_base.into();
        let canonical_base_digest = canonical_base_digest(&canonical_base);
        let manifest_digest = manifest_digest(&tree_digest, &canonical_base_digest);
        Self {
            files,
            file_count,
            total_bytes,
            tree_digest,
            canonical_base,
            canonical_base_digest,
            manifest_digest,
        }
    }
}

/// SHA-256 of the canonical base directory string.
pub fn canonical_base_digest(canonical_base: &str) -> String {
    let mut input = Vec::new();
    input.extend_from_slice(b"elucid-skill-base-v1\0");
    push_field(&mut input, canonical_base.as_bytes());
    sha256_hex(&input)
}

fn tree_digest(files: &[ManifestFile]) -> String {
    let mut input = Vec::new();
    input.extend_from_slice(b"elucid-skill-tree-v1\0");
    input.extend_from_slice(&(files.len() as u64).to_be_bytes());
    for file in files {
        push_field(&mut input, file.path.as_bytes());
        input.extend_from_slice(&file.size.to_be_bytes());
        push_field(&mut input, file.sha256.as_bytes());
    }
    sha256_hex(&input)
}

fn manifest_digest(tree_digest: &str, canonical_base_digest: &str) -> String {
    let mut input = Vec::new();
    input.extend_from_slice(b"elucid-skill-manifest-v1\0");
    push_field(&mut input, tree_digest.as_bytes());
    push_field(&mut input, canonical_base_digest.as_bytes());
    sha256_hex(&input)
}

fn skill_key_identity(input: &SkillKeyInput) -> Vec<u8> {
    let mut output = Vec::new();
    output.extend_from_slice(b"elucid-skill-key-v1\0");
    push_field(&mut output, input.scope.as_bytes());
    match &input.project_root {
        Some(project_root) => {
            output.push(1);
            push_field(&mut output, project_root.as_bytes());
        }
        None => output.push(0),
    }
    push_field(&mut output, input.root.as_bytes());
    push_field(&mut output, input.relative_path.as_bytes());
    output
}

fn push_field(output: &mut Vec<u8>, bytes: &[u8]) {
    output.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
    output.extend_from_slice(bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash_with_prefix(prefix: &str) -> String {
        let mut hash = prefix.to_owned();
        hash.push_str(&"0".repeat(64 - hash.len()));
        hash
    }

    #[test]
    fn three_way_collision_extends_each_identity() {
        let first = hash_with_prefix(&"a".repeat(24));
        let second = format!("{}{}", "a".repeat(24), "1".repeat(40));
        let third = format!("{}{}{}", "a".repeat(16), "b".repeat(8), "0".repeat(40));
        let hashes = vec![first, second, third];
        let identities = vec![vec![0u8], vec![1u8], vec![2u8]];
        let lengths = assign_key_lengths(&hashes, &identities, &BTreeSet::new());
        assert_eq!(lengths, vec![32, 32, 24]);
        let keys: Vec<String> = hashes
            .iter()
            .zip(lengths)
            .map(|(hash, length)| format!("{SKILL_KEY_PREFIX}{}", &hash[..length]))
            .collect();
        assert_eq!(keys.len(), 3);
        assert_ne!(keys[0], keys[1]);
        assert_ne!(keys[0], keys[2]);
        assert_ne!(keys[1], keys[2]);
    }

    #[test]
    fn existing_key_changes_when_a_colliding_candidate_appears() {
        let first = hash_with_prefix(&"a".repeat(16));
        let second = format!("{}{}", "a".repeat(16), "b".repeat(48));
        let identities = vec![vec![0u8], vec![1u8]];
        let alone =
            assign_key_lengths(std::slice::from_ref(&first), &[vec![0u8]], &BTreeSet::new());
        assert_eq!(alone, vec![16]);
        let together = assign_key_lengths(&[first, second], &identities, &BTreeSet::new());
        assert_eq!(together, vec![24, 24]);
    }

    #[test]
    fn globally_reserved_key_forces_extension_and_does_not_affect_others() {
        let first = hash_with_prefix(&"c".repeat(16));
        let second = hash_with_prefix(&"d".repeat(16));
        let reserved = BTreeSet::from([format!("{SKILL_KEY_PREFIX}{}", &first[..16])]);
        let lengths = assign_key_lengths(&[first, second], &[vec![0u8], vec![1u8]], &reserved);
        assert_eq!(lengths, vec![24, 16]);
    }

    #[test]
    fn reserved_extension_can_chain_to_longer_prefixes() {
        let hash = hash_with_prefix(&"e".repeat(16));
        let reserved = BTreeSet::from([
            format!("{SKILL_KEY_PREFIX}{}", &hash[..16]),
            format!("{SKILL_KEY_PREFIX}{}", &hash[..24]),
        ]);
        let lengths = assign_key_lengths(&[hash], &[vec![0u8]], &reserved);
        assert_eq!(lengths, vec![32]);
    }

    #[test]
    fn reserved_matching_is_exact_key_equality_not_prefix() {
        let hash = hash_with_prefix(&"a".repeat(16));
        let longer_reserved = format!("{SKILL_KEY_PREFIX}{}{}", &hash[..16], "b".repeat(8));
        let reserved = BTreeSet::from([longer_reserved]);
        let lengths = assign_key_lengths(&[hash], &[vec![0u8]], &reserved);
        assert_eq!(lengths, vec![16]);
    }

    #[test]
    fn duplicate_identities_share_reserved_extension() {
        let hash = hash_with_prefix(&"f".repeat(16));
        let reserved = BTreeSet::from([format!("{SKILL_KEY_PREFIX}{}", &hash[..16])]);
        let lengths = assign_key_lengths(&[hash.clone(), hash], &[vec![0u8], vec![0u8]], &reserved);
        assert_eq!(lengths, vec![24, 24]);
    }
}
