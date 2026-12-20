# M1A Code Understanding Foundation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Account for every file in an opened project, build a polyglot Universal Code Model (UCM) from bundled grammar/text providers without a runtime or framework adapter, and answer deterministic code-navigation queries.

> **Execution status (2026-12-19):** Tasks 1-8 are complete. M1B tasks are also complete in the [M1B plan](2026-12-19-m1b-index-lifecycle-and-structure.md), and its final whole-branch review is complete with all Important findings fixed; M1C-M1D remain required before M1 is complete. See the [repository README](../../../README.md) for current boundaries and follow-ups.
>
> **Final review (2026-12-19):** A fresh-context whole-branch review found and had fixed: Engine data exclusion, walker error diagnostics, path/symlink handling, UTF-8-BOM binary detection, symbol-kind-filtered name resolution, grammar parse-error reporting, role-aware reference extraction, preservation of all reference occurrence sites, and containing-file imports in symbol neighborhoods. The post-review implementation adds `ScanPolicy.excluded_roots` and `ProjectFiles.errors`/`ScanError` beyond the Task 7 interface shown below. Accepted M1A boundaries remain documented in the README.

**Architecture:** The scanner enumerates the canonical project root, classifies and decodes files, and runs a provider registry. Grammar providers are data-driven tree-sitter syntax packs that emit neutral definitions/imports/call candidates; the text provider guarantees a file fact for every decodable file. A project assembler resolves candidates by name, records unresolved facts, and feeds an extended UCM graph with provenance, confidence, attributes and deterministic merge rules; a query module provides the navigation primitives. Persistence/background jobs, LSP, search/embeddings and UI integration are follow-up plans that build on these library contracts.

**Tech Stack:** Rust 2024, tree-sitter 0.27 with bundled grammar crates, `ignore` 0.4, `encoding_rs` + `chardetng`, sha2, serde/serde_json. Runtime/test environment: Rust 1.100.1, Node 24 where UI is involved.

**Spec:** [docs/superpowers/specs/2026-12-19-universal-engine-design.md](../specs/2026-12-19-universal-engine-design.md)

## Global Constraints

- Rust 2024; no `unsafe` in project crates. Tests must be deterministic, offline and pass without a running project.
- The UCM, code-understanding crates and language providers never depend on runtime/framework adapters. No framework names or adapter imports enter `engine-ucm`, `engine-languages` or `engine-code`.
- Every regular file is accounted for. `.git` and Engine's own data are not source; ignored/vendor files are listed with an exclusion reason and can be included by policy. Symlinks are not followed; source files are never modified.
- File states are exactly `parsed`, `indexed-text`, `catalogued` (binary/media/archive/oversized/unsupported), `excluded` (VCS/vendor/user) and `error`. Reasons are explicit; no file is silently dropped.
- UCM facts record provider origin/confidence, file content hash and provider version in attributes; provider facts are merged deterministically. Grammar facts are syntactic; name-resolved call candidates are heuristic; language-server facts are reserved for the later LSP plan.
- Engine↔UI JSON is camelCase and enum values snake_case. IDs must be stable across rebuilds; result ordering must be deterministic.
- This plan is **M1A**: file accounting, UCM/provider foundation, grammar/text providers and navigation queries. M1B (store/background lifecycle, watcher, Index report and Structure UI) is complete in the [M1B plan](2026-12-19-m1b-index-lifecycle-and-structure.md) with its final whole-branch review completed and all Important findings fixed; M1C (optional LSP provider) and M1D (chunks/FTS5/EmbeddingGemma 2/hybrid search and search UI) are separate plans and remain required before M1 is complete.
- Commit after each task.

## Review Focus

These are the input classes the spec implies that the happy paths will not expose; each has an owning test in the referenced task.

1. Path and symlink escape, `.git`/Engine-data leakage, and ignored trees becoming invisible — Task 7.
2. Encoding, BOM, invalid bytes, binary/control content, empty files, oversized/media/archive files and read errors misclassified or decoded incorrectly — Tasks 1 and 7.
3. Provider isolation: one grammar failure must not remove text facts or other providers' facts; unsupported files must still be `indexed-text`; parse errors are reported, not silently downgraded — Tasks 3, 4 and 7.
4. Deterministic identities, ordering and repeated-scans; changed file hashes must not reuse stale facts — Tasks 2, 7 and 8.
5. Ambiguous/duplicate symbol names, unresolved or cross-file references, cyclic calls and multiple providers must not fabricate a resolved edge — Tasks 7 and 8.

## File Structure

```
crates/
  code/src/accounting.rs        # file state/reason model, extension and content classification, text decoding
  code/src/scan.rs              # canonical scanner, policy, provider registry orchestration, UCM assembly
  code/src/inventory.rs         # ProjectFiles / file lookup and source-path matching
  code/src/seed.rs              # compatibility wrapper + UCM file-node assembly
  ucm/src/graph.rs              # neutral graph types, confidence ordering, deterministic merge
  ucm/src/query.rs              # language-agnostic navigation queries
  languages/src/lib.rs          # provider contract, SourceFile and registry exports
  languages/src/provider.rs     # ProviderInfo/Capabilities/Registry and isolated provider runs
  languages/src/text.rs         # file-level text provider
  languages/src/detect.rs       # extension/filename/shebang/content language detection
  languages/src/grammar.rs      # tree-sitter grammar registry and syntax extraction
fixtures/polyglot-code/         # committed polyglot acceptance fixture (source only)
```

## Task 1: File classification and text decoding

**Files:**
- Create: `crates/code/src/accounting.rs`
- Modify: `crates/code/Cargo.toml` (add `encoding_rs`, `chardetng`, `serde`, `serde_json`)
- Modify: `crates/code/src/lib.rs` (export module/types)

**Interfaces:**
```rust
pub const DEFAULT_MAX_TEXT_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileState { Parsed, IndexedText, Catalogued, Excluded, Error }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileReasonCode {
    Binary, Media, Archive, Oversized, Unsupported,
    VcsIgnore, Vendor, UserExclusion,
    ReadError, DecodeError, ParseError,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileReason { pub code: FileReasonCode, pub detail: Option<String> }

pub struct DecodedText { pub text: String, pub encoding: &'static str, pub had_errors: bool }

pub fn decode_text(bytes: &[u8]) -> DecodedText;
pub fn catalogued_reason(relative_path: &str, size: u64, max_text_bytes: u64) -> Option<FileReason>;
pub fn binary_reason(bytes: &[u8]) -> Option<FileReason>;
```
- `catalogued_reason` covers oversized, known media, archives and compiled/unsupported artifacts; `binary_reason` detects NUL bytes and control-heavy content. Text files with an unknown extension/language are not catalogued; they become `indexed-text` in Task 7.
- Decoding prefers UTF-8, strips a UTF-8 BOM, handles BOM-marked UTF-16LE/BE, then uses `chardetng` to choose an encoding and decodes with replacement. `had_errors` records replacement. The original bytes are never modified.

**Steps:**
- [x] Write failing tests in `accounting.rs` for: UTF-8 BOM removal, UTF-16LE/BE BOM decode, invalid UTF-8 replacement, legacy-encoding detection (e.g. Windows-1252 `café`), empty input, NUL/control-heavy binary, media/archive/compiled extensions, and the 2 MiB default cap.
- [x] Run `cargo test -p engine-code accounting` and confirm the API is missing/fails.
- [x] Implement the types and functions above. Keep extension lists in private data tables, not scattered branches.
- [x] Run the tests, `cargo fmt --all`, then commit: `feat: classify and decode project file content`.

## Task 2: UCM neutral schema and deterministic merge

**Files:**
- Modify: `crates/ucm/Cargo.toml` (add `serde_json`)
- Modify: `crates/ucm/src/graph.rs`, `crates/ucm/src/lib.rs`
- Update constructors in `crates/code`, `crates/evidence` (only if it constructs UCM nodes) and tests

**Interfaces:**
```rust
pub type UcmAttributes = std::collections::BTreeMap<String, serde_json::Value>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UcmNodeKind { File, Module, Namespace, Type, Function, Method, Field, DocSection, ConfigEntity, Other }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UcmEdgeKind {
    Contains, Defines, Imports, References, Calls,
    Extends, Implements, Documents, ConfigReference, Other,
}

impl UcmConfidence {
    pub fn rank(self) -> u8; // heuristic 0, syntactic 1, resolved 2
}

impl UcmGraph {
    pub fn insert_node(&mut self, node: UcmNode);
    pub fn insert_edge(&mut self, edge: UcmEdge);
    pub fn merge(&mut self, other: UcmGraph);
    pub fn normalize(&mut self); // stable node/edge order
    pub fn node(&self, id: &UcmNodeId) -> Option<&UcmNode>;
}
```
- Both `UcmNode` and `UcmEdge` gain `attributes: UcmAttributes`. Existing `name`/`qualified_name`/ranges/origin/confidence stay.
- Annotation keys used by later tasks: `provider.id`, `provider.version`, `file.hash`, `ucm.unresolved`; merge conflicts use `ucm.conflicts`.
- `insert_node` deduplicates by `UcmNodeId`. The higher confidence wins; equal confidence keeps the existing fact. Every losing fact is retained as a JSON object under the winner's `ucm.conflicts` with its `origin`, `confidence`, and attributes (strip any nested `ucm.conflicts` to avoid recursion). `insert_edge` deduplicates by `(from, to, kind)` with the same rule. `normalize` sorts nodes by ID and edges by `(from, to, kind)`; it must be idempotent.

**Steps:**
- [x] Write failing tests for: new edge kinds/namespace serialize as snake_case; higher-confidence duplicate replaces fields while retaining the loser in `ucm.conflicts`; lower/equal-confidence duplicate keeps the first and records the new conflict; duplicate edges dedupe; `normalize` sorts deterministically and is idempotent.
- [x] Implement the schema and merge methods; update every existing UCM constructor with empty attributes.
- [x] Run `cargo test --workspace` (or the affected crates) and `cargo fmt --all`; commit: `feat: add provenance-aware UCM merge and attributes`.

## Task 3: Language provider contract, registry and text provider

**Files:**
- Create: `crates/languages/src/provider.rs`, `crates/languages/src/text.rs`
- Modify: `crates/languages/src/lib.rs`, `crates/languages/src/detect.rs`, `crates/languages/src/grammar.rs`
- Modify callers/tests in `crates/code`

**Interfaces:**
```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProviderCapabilities {
    pub structure: bool, pub symbols: bool, pub references: bool,
    pub calls: bool, pub types: bool, pub docs: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderInfo {
    pub id: &'static str,
    pub version: &'static str,
    pub origin: UcmOrigin,
    pub languages: Vec<&'static str>,
    pub capabilities: ProviderCapabilities,
}

pub struct SourceFile<'a> {
    pub relative_path: &'a str, pub language: &'a str,
    pub text: &'a str, pub file_hash: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderReference {
    pub from: UcmNodeId, pub name: String, pub kind: UcmEdgeKind,
    pub file: String, pub line: u32, pub column: u32,
}

pub struct ProviderOutput {
    pub nodes: Vec<UcmNode>, pub edges: Vec<UcmEdge>,
    pub references: Vec<ProviderReference>,
}

pub trait LanguageProvider: Send + Sync {
    fn info(&self) -> ProviderInfo;
    fn supports(&self, file: &SourceFile<'_>) -> bool;
    fn extract(&self, file: &SourceFile<'_>) -> Result<ProviderOutput, ProviderError>;
}

pub struct ProviderFailure { pub provider_id: String, pub error: String }
pub struct ProviderRun { pub outputs: Vec<(ProviderInfo, ProviderOutput)>, pub failures: Vec<ProviderFailure> }

pub struct ProviderRegistry { /* text + grammar providers */ }
impl ProviderRegistry {
    pub fn new() -> Result<Self, ProviderError>;
    pub fn providers(&self) -> Vec<ProviderInfo>;
    pub fn extract_all(&self, file: &SourceFile<'_>) -> ProviderRun;
}

pub fn detect_language(relative_path: &str) -> Option<&'static str>;
pub fn detect_language_with_content(relative_path: &str, text: &str) -> Option<&'static str>;
```
- Keep the existing `GrammarProvider` as the grammar provider; its `info()` declares the packaged languages and syntax capabilities. The text provider always supports a decodable file and emits a `File` node (`id: file:<relative_path>`, range 1..line count, origin Text, confidence Syntactic).
- A provider failure is isolated: remaining providers still run, the failure is in `ProviderRun.failures`, and no unsupported language yields a failure.
- Language detection covers extensions and filenames for the Task 4–6 pack; shebang lines (`python`, `node`, `bash`, `sh`, `ruby` if supported) and conservative content hints are used only when the path has no recognised extension/filename.

**Steps:**
- [x] Write failing tests for text-provider file facts, extension/filename/shebang recognition, provider isolation with a fake failing provider, and a grammar provider that does not support a language.
- [x] Implement the contract/registry/text provider and extend detection. Update existing grammar tests to provide `file_hash`.
- [x] Run `cargo test -p engine-languages` and dependent tests; commit: `feat: add language provider registry and text facts`.

## Task 4: Grammar pack — TypeScript, JavaScript, Python and Java

**Files:**
- Modify: `crates/languages/Cargo.toml` (add Python/Java grammar crates and tree-sitter support as needed)
- Modify: `crates/languages/src/grammar.rs` (grammar registry and syntax extraction)
- Test: unit tests in `crates/languages/src/grammar.rs`

**Interfaces:**
- Grammar node IDs: `grammar:<relative_path>:<kind>:<qualified_name or name>:<start_line>`; file node IDs remain `file:<relative_path>`.
- Symbols: file→top-level symbol `Defines`; container→member `Contains`; imports as `ProviderReference { kind: Imports, from: file node }`; calls as `ProviderReference { kind: Calls, from: enclosing symbol or file node, name: last identifier of the callee }`. General identifier references (outside declarations/imports) are `References`.
- Node attributes may include `signature` and `doc` when structurally extractable. Provider/file-hash annotations are stamped by Task 7.
- Grammar facts are `origin: Grammar, confidence: Syntactic`.

**Steps:**
- [x] Add focused failing tests for each language: a function/class/method outline with qualified names, file/container edges, at least one import reference and one call reference; keep the existing JS/TSX tests passing.
- [x] Extend the grammar registry and extraction for TSX, TypeScript, JavaScript, Python and Java. Use bundled grammar crates at resolved versions compatible with tree-sitter 0.27; no grammar is loaded from the project or network.
- [x] Run `cargo test -p engine-languages`; commit: `feat: extract TS, Python and Java UCM facts`.

## Task 5: Grammar pack — configuration and data formats

**Files:**
- Modify: `crates/languages/Cargo.toml` (grammar crates for YAML/HCL/JSON/TOML/Markdown)
- Modify: `crates/languages/src/grammar.rs`, `crates/languages/src/detect.rs`
- Test: unit tests in `crates/languages/src/grammar.rs`

**Interfaces:**
- YAML/TOML/JSON mapping keys and HCL blocks/labels are `ConfigEntity` nodes with qualified names built from nesting; containment edges use `Contains`.
- Markdown headings are `DocSection` nodes with qualified names built from the heading path; nested headings use `Contains`.
- HCL `module`/variable references that are structurally identifiable are `ProviderReference` facts (kind `ConfigReference` or `Imports` as appropriate); unresolved values are not guessed.

**Steps:**
- [x] Add failing fixtures/tests for YAML nesting, HCL resource/block labels, JSON/TOML keys, and Markdown heading hierarchy.
- [x] Add the grammar crates and syntax specs; register them with detection. Keep any unparsable file at the scanner level; this task only provides provider facts.
- [x] Run tests; commit: `feat: add config and document grammar facts`.

## Task 6: Grammar pack — shell, SQL, markup/styles, Rust and Go

**Files:**
- Modify: `crates/languages/Cargo.toml` (bash, SQL, HTML/CSS, Rust, Go grammar crates)
- Modify: `crates/languages/src/grammar.rs`, `crates/languages/src/detect.rs`
- Test: unit tests in `crates/languages/src/grammar.rs`

**Interfaces:**
- Bash function definitions and Rust/Go function/type definitions, imports, and call references produce UCM facts.
- SQL table/view definitions and CSS selectors/HTML identifiers may be modelled as `ConfigEntity` or `Other` with signatures; at minimum each supported grammar marks the file as parseable and the file fact remains.
- The packaged language IDs are documented in `crates/languages/README.md` or module docs and are available through `ProviderInfo.languages`.

**Steps:**
- [x] Add failing tests with one representative file per language for the facts this task promises.
- [x] Add grammar crates and syntax specs; verify all compile against tree-sitter 0.27. If a grammar crate is incompatible, omit that language from the packaged list and record the reason rather than silently claiming support.
- [x] Document the packaged list; run tests and commit: `feat: broaden the grammar pack`.

## Task 7: Full accounting scanner and UCM assembly

**Files:**
- Create: `crates/code/src/scan.rs`
- Modify: `crates/code/src/inventory.rs`, `crates/code/src/seed.rs`, `crates/code/src/lib.rs`
- Modify: `crates/engine/src/engine.rs` and tests for the new `ProjectFiles` summary
- Test: unit tests in `scan.rs` / `code/src/lib.rs`; update M0 source-matching tests

**Interfaces:**
```rust
pub struct ScanPolicy {
    pub include_excluded: bool,
    pub max_text_bytes: u64,
    pub user_excluded: std::collections::BTreeSet<String>,
}
impl Default for ScanPolicy { /* include_excluded false, max 2 MiB, empty */ }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectFileInfo {
    pub relative_path: String, pub language: Option<String>,
    pub state: FileState, pub reason: Option<FileReason>,
    pub size: u64, pub file_hash: Option<String>, pub encoding: Option<String>,
}

pub struct ProjectFiles {
    pub root: std::path::PathBuf,
    pub files: Vec<ProjectFileInfo>,
    pub ucm: UcmGraph,
    pub providers: Vec<ProviderInfo>,
}

pub fn scan_project(root: &Path, policy: &ScanPolicy) -> Result<ProjectFiles, CodeError>;
```
- Enumerate all regular files (no ignore filter) but prune `.git`; separately run the normal ignore walk using the repository rules plus built-in vendor/generated directory defaults. Excluded files are still listed with reason; `include_excluded` makes them eligible for content instead of excluded. `.git` and Engine data are never accounted. Do not follow symlinks; symlink entries are not files.
- Check metadata for oversized/media/archive/compiled artifacts before reading. Read content files once, compute SHA-256, decode, detect language, run the provider registry, and mark states:
  - `parsed` when a grammar provider parsed the file; `indexed-text` when no grammar supports a decodable text file; `catalogued` for binary/media/archive/oversized/unsupported; `excluded` for policy; `error` for read/decode/parse failure.
- `ProjectFiles.files` contains every accounted file. `find_exact` and `match_source_path` only resolve content files (`parsed`/`indexed-text`); add an explicit lookup for any accounted file if needed. Preserve M0 source-map matching behavior for content files.
- Stamp provider metadata and file hash into every emitted fact: `provider.id`, `provider.version`, `file.hash`. Insert all outputs through `UcmGraph::insert_node`/`insert_edge`; run `normalize`.
- Resolve `ProviderReference`s deterministically:
  - `Imports` become edges to a module placeholder node (`module` node) with the specifier and file/line attributes; unresolved imports remain visibly unresolved.
  - `Calls`/`References` resolve to a unique definition by name, preferring the same file; ambiguous/missing targets become an `Other` node with `ucm.unresolved: true` and candidate details, never a fabricated resolved edge. Edges created by this name-resolution pass are `Heuristic`.
- Provider failures are per-file errors, not whole-scan failures. The scan result has deterministic file/node/edge ordering.
- `load_project(root)` becomes a compatibility wrapper using default policy. Source matching/evidence tests must keep passing; update engine tests for counts and any file-field changes.

**Steps:**
- [x] Write failing tests for: full listing of ignored files with Excluded reasons and `.git` absent; include_excluded changes states; symlink to outside not read; media/binary/oversized/empty/unknown files states; read/decode error state; parser failure isolation; provider metadata/file-hash annotations; unique/ambiguous/unresolved call edges; imports; deterministic rebuild; existing TS/TSX seed behavior.
- [x] Implement the scanner, policy, UCM assembly and lookup changes. Update callers and M0 tests that depended on excluded files being invisible.
- [x] Run `cargo test --workspace`; commit: `feat: scan and assemble universal project facts`.

## Task 8: Navigation queries and polyglot acceptance

**Files:**
- Create: `crates/ucm/src/query.rs`
- Modify: `crates/ucm/src/lib.rs`
- Create: `fixtures/polyglot-code/` (TS/Java/Python/YAML/HCL/Markdown/unknown-language files; no ignored/generated source committed)
- Test: tests in `query.rs`, `crates/code/src/scan.rs` and/or a new integration test

**Interfaces:**
```rust
pub struct RelatedNode { pub node: UcmNode, pub edge: Option<UcmEdge> }
pub struct ArchitectureGroup { pub key: String, pub language: Option<String>, pub nodes: usize, pub files: usize }
pub struct Neighborhood {
    pub node: UcmNode, pub callers: Vec<RelatedNode>, pub callees: Vec<RelatedNode>,
    pub imports: Vec<RelatedNode>, pub references: Vec<RelatedNode>, pub types: Vec<RelatedNode>,
}

pub fn outline(graph: &UcmGraph, file: &str) -> Vec<UcmNode>;
pub fn find_definition(graph: &UcmGraph, name: &str, from_file: Option<&str>) -> Vec<UcmNode>;
pub fn references(graph: &UcmGraph, target: &UcmNodeId) -> Vec<RelatedNode>;
pub fn callers(graph: &UcmGraph, target: &UcmNodeId) -> Vec<RelatedNode>;
pub fn callees(graph: &UcmGraph, source: &UcmNodeId) -> Vec<RelatedNode>;
pub fn dependencies(graph: &UcmGraph, source: &UcmNodeId) -> Vec<RelatedNode>;
pub fn dependents(graph: &UcmGraph, target: &UcmNodeId) -> Vec<RelatedNode>;
pub fn impact(graph: &UcmGraph, target: &UcmNodeId) -> Vec<UcmNode>;
pub fn architecture(graph: &UcmGraph) -> Vec<ArchitectureGroup>;
pub fn neighborhood(graph: &UcmGraph, target: &UcmNodeId) -> Option<Neighborhood>;
pub fn search_symbols(graph: &UcmGraph, query: &str) -> Vec<UcmNode>;
```
- Results are sorted deterministically (file/position/name/id, confidence where relevant). Outline includes symbol nodes in the file, not the File node. Definition lookup returns all definitions ordered by confidence and location; it does not merge distinct providers. Impact is a cycle-safe reverse traversal over calls/references/imports and contains edges. Missing targets yield no result, not a panic.
- Ambiguous/missing references must not be upgraded for display; the UI can label `ucm.unresolved`.

**Steps:**
- [x] Write failing tests with synthetic graphs for outline ordering, multiple definitions, callers/callees, import dependencies/dependents, cycle-safe impact, architecture grouping, symbol search and neighborhood.
- [x] Implement the query module and deterministic sorting.
- [x] Add the committed polyglot fixture and an acceptance test that scans it with no runtime/adapters and asserts: TS/Java/Python/YAML/HCL/Markdown facts exist; unknown-language files are `indexed-text`; imports/call candidates and unresolved facts are labelled; outline/references/callers/impact queries work; scanning twice yields identical IDs and order; no provider failures for valid files.
- [x] Run `cargo test --workspace`, `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`; commit: `feat: add UCM navigation queries and polyglot acceptance`.

## Final Review Refinements

The whole-branch review is complete; the actionable findings were fixed rather than deferred, and there was no second review after fixes.

- Engine-owned data is pruned via canonical `ScanPolicy.excluded_roots`; the Engine passes its data directory and `read_source` only serves accounted project files.
- Directory-walk failures become `ProjectFiles.errors`; symlinked path components and symlink swaps are refused by descriptor-relative no-follow opens; text limits are enforced on bytes actually read; non-UTF-8 names are surfaced as synthetic error entries instead of collisions.
- Binary detection no longer exempts a UTF-8 BOM from NUL/control checks.
- Name resolution only considers symbol kinds compatible with the reference kind, so calls cannot resolve to Markdown headings and references cannot resolve to config entities.
- Tree-sitter error-recovery trees initially produced a parse failure while text facts remained available. The M5 final-review pass changed this so facts recovered from valid subtrees are retained with `ProviderOutput.partial_parse` and the scanner keeps an error state; a tree with no recovered nodes or edges still produces a parse failure. (Recorded in the M5 plan "Partial grammar-tree recovery".)
- General references now cover declaration-excluded identifiers such as JSX names, Java annotations, parameter types, generic bounds/defaults and operand positions; parameter/type-parameter binding names remain excluded.
- Repeated occurrences from one provider are grouped into one edge with all sites in `source.sites`; distinct providers still merge through the normal conflict machinery. Neighborhood imports include the containing file's imports for symbol targets.
- Accepted residual boundaries: architecture uses a top-level path/language proxy; provider capabilities/versions are provider/pack-level; semantic UCM nodes cover parsed/indexed files while excluded/catalogued/read-error files remain inventory/error records.

## Follow-up Plans Required Before M1 Is Complete

> Status (2026-12-19): M1B tasks are complete in the [M1B plan](2026-12-19-m1b-index-lifecycle-and-structure.md), and its final whole-branch review is complete with all Important findings fixed. The M1B bullet below records the original M1A-era follow-up scope; M1C and M1D remain required.

- **M1B:** persistence of project/file/UCM facts, background indexing with progress/cancel, watcher/debounce, rebuild/delete, Index report and provider status UI, Code/Structure navigation surfaces.
- **M1C:** optional LSP provider (detected/configured user servers only, read-only request subset, timeouts/restart limits, provenance and clean disappearance).
- **M1D:** UCM chunk documents, SQLite FTS5 BM25, direct literal/regex search, EmbeddingGemma 2 ONNX runtime/download/checksum/Matryoshka vectors, vector storage, hybrid retrieval, incremental embedding, model-less fallback, search overlay/command palette/code viewer, evaluation set/thresholds/performance.
