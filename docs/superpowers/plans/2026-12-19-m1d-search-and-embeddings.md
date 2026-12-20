# M1D Search and Embeddings Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add the on-device, adapter-independent search half of M1: UCM-derived chunks, SQLite FTS5 BM25, EmbeddingGemma 2 (ONNX, 256-d MRL) vectors, hybrid retrieval, literal/regex search, honest model/coverage status and a keyboard-first search overlay that opens results in the existing Code viewer.

**Architecture:** A new `engine-search` crate owns chunk construction, code-aware tokenization, retrieval fusion, the embedder boundary and the EmbeddingGemma 2 runtime. `engine-store` gains migration 0005 with chunk/FTS/vector tables and exposes typed persistence/query methods. The Engine builds and commits chunks with each project snapshot, runs a background embedding job, and owns the model assets, lazy runtime and idle unload. Tauri and the React UI expose search, model setup and coverage. BM25 and literal/regex search never require the model, a runtime adapter or an LSP server.

**Tech Stack:** Rust 2024, pinned Rust 1.100.1, SQLite WAL + FTS5, `ort` 2.0.0-rc.15 (ONNX Runtime 1.31) with `tokenizers` 1.0.0, Tauri 2, React 19/Vite/TypeScript/Vitest. No `unsafe` in project crates.

**Spec:** [docs/superpowers/specs/2026-12-19-universal-engine-design.md](../specs/2026-12-19-universal-engine-design.md), especially §4.3 (search acceptance), §9.5–§9.8, §12 (resources) and milestone M1.

**Model artifact decision:** The official `google/embeddinggemma-2` repository (`f9972ac22e696a105c482202646979e33e4b5a1e`) publishes the checkpoint as safetensors; it contains no ONNX Runtime artifact. M1D therefore pins the Apache-2.0 conversion `onnx-community/embeddinggemma-2-ONNX` at `daa72c51243991dfcaf9f9137d2c573d8f7790c0`, records the base-model revision, verifies SHA-256, and shows both the Google base model and the conversion source/license. The runtime boundary is still ONNX Runtime through `ort` as the spec requires. The quantized `model_quantized.onnx` + `.onnx_data` and the tokenizer were the initial candidate; Task 11 compared it with the fp32 ONNX conversion on the retrieval set and kept quantized because it passed all thresholds and was within the 0.02 NDCG margin. The spec/research/README notes record the selection.

**Model assets (initial manifest):**

| File | Bytes | SHA-256 |
|---|---:|---|
| `onnx/model_quantized.onnx` | 495165 | `d06edd601f851c633a2519304cbeb8dc6170d7ceb61b436625c17fb9b6e74953` |
| `onnx/model_quantized.onnx_data` | 313724928 | `278a7ff1248c3618e4bd11a607fc54f7bdc7778854230f3956d3f86bd9db4f3b` |
| `tokenizer.json` | 32170510 | `4d777ef5bdc1aa36227abdfb77c3e49e7b9c892d16e1b6bda41c393504828be4` |

The prompt contract is the model card's code-search pair: query `task: code retrieval | query: {query}`, document `title: {title} | text: {document}`. Native output 768-d is truncated to the leading 256 dimensions and L2-normalized. No fp16 inference. A verified copy of this exact artifact is available in this session at `/home/elam/tmp/eg2/model` for the gated task/eval runs; it is not shipped or committed.

**Execution status (2026-12-19):** Complete. Tasks 1-11 were executed test-first with a commit per task, and the single final whole-branch review is complete with all four Important findings fixed. M1D adds no run/preview, evidence, AI-answer, adapter or M2-M5 scope.

## Global Constraints

- Rust 2024, pinned Rust 1.100.1, `cargo fmt`/`clippy -D warnings`, no `unsafe` in project crates.
- Every file accounted for by M1A/M1B must remain searchable by text; search must work with no model, no LSP server, no runtime adapter and the project stopped.
- Source files are read-only. Search data is derived, per-project, rebuildable and deleted/cleared with the project index. No source path outside the accounted project snapshot is searched.
- Model inference is offline after the explicit, user-requested download. No telemetry, no silent model updates, no model-specific framework branches in core packages. License (Apache-2.0) and source/attribution are visible.
- BM25 and literal/regex search remain available while the model is absent, downloading, unavailable or still embedding. Search must never block the UI or silently pretend semantic coverage exists.
- Existing M0-M1C behavior and all workspace/UI gates must keep passing. M1D adds no AI answer generation; the result model stays ready for M4.
- Tests are deterministic and offline by default. Real-model inference is gated by `ENGINE_EMBEDDING_MODEL_DIR`; the M1D acceptance run sets it explicitly. Model download tests use a local test server, never the public network.
- The model runtime is lazy-loaded, thread-bounded and unloaded after idle. The explicit model download is the only search-related network operation.
- One final fresh-context whole-branch review at the end; fix every Important finding before M2; do not run a second review after the fixes.

## Review Focus

- A query that is empty, punctuation-only, only stop words, an invalid regex, or a very long literal must produce a clear result/error, never a crash, hang or whole-corpus dump.
- A missing, corrupt, partially downloaded or failed model must degrade to BM25/exact search with an actionable status and retry/local-directory path; it must not block indexing.
- A project switch, delete, rebuild, watcher refresh or embedding failure while the embedding job is running must not store/display another project's vectors, leave stale coverage, or block later searches.
- Unknown-language, empty, minified, huge or top-level-only files must remain covered by at least one chunk and by literal/regex search; splitting must preserve line ranges and overlap.
- Search during indexing, concurrent queries while embedding, and model idle unload/reload must remain bounded and panic-free.

---

### Task 1: Search crate vocabulary, code-aware tokenization and embedder boundary

**Files:**
- Create: `crates/search/Cargo.toml`
- Create: `crates/search/src/lib.rs`, `crates/search/src/tokens.rs`, `crates/search/src/embedder.rs`
- Create: `crates/search/tests/tokens.rs`, `crates/search/tests/embedder.rs`
- Modify: root `Cargo.toml` workspace members

**Interfaces:**
- `SearchMode { Hybrid, Literal, Regex }` with serde `snake_case` and `Default = Hybrid`.
- `SearchRequest { query: String, #[serde(default)] mode: SearchMode, #[serde(default)] limit: Option<usize> }`.
- `SearchError { InvalidQuery(String), InvalidRegex(String), Embedding(String) }` (`thiserror`).
- `SearchResult { chunk_id, path, language: Option<String>, kind, symbol: Option<String>, qualified_name: Option<String>, origin: Option<String>, confidence: Option<String>, start_line, end_line, title, snippet, score: f32, matched_by: Vec<String>, lexical_score: Option<f32>, semantic_score: Option<f32>, exact: bool }`.
- `SearchResponse { query, requested_mode, effective_mode, results, total, took_ms, semantic_used, warnings }`.
- `EmbeddingModelInfo { id, version, dimension, prompt_version, max_tokens, source, license }`.
- `EmbeddingInput<'a> { title: &'a str, text: &'a str }`.
- `trait Embedder: Send { fn info(&self) -> EmbeddingModelInfo; fn embed_query(&mut self, query: &str) -> Result<Vec<f32>, SearchError>; fn embed_documents(&mut self, documents: &[EmbeddingInput<'_>]) -> Result<Vec<Vec<f32>>, SearchError>; }`.
- `HashingEmbedder` (deterministic, 256-d, L2-normalized; test/reference only, info id `hash-test`).
- `pub fn code_tokens(text: &str) -> Vec<String>`; `pub fn fts_query(query: &str) -> Option<String>`.
- Constants: `EMBEDDING_DIMENSION = 256`, `QUERY_PREFIX = "task: code retrieval | query: "`, `DOCUMENT_PREFIX_VERSION = "title-text-v1"`, `PROMPT_VERSION = "embeddinggemma-code-retrieval-v1"`, `DEFAULT_SEARCH_LIMIT = 12`, `MAX_SEARCH_LIMIT = 50`.

- [ ] **Step 1: Write failing token/DTO/embedder tests.**
  - `checkoutCart`, `ORDER_ITEM`, `order-service`, `web/src/orders.ts`, Swedish words and non-ASCII letters: full lower token and parts are present (`checkout`, `cart`, `order`, `item`, `service`, `ts`); duplicate occurrences are preserved for BM25 frequency.
  - `fts_query("fetch data from kundvagnen")` is `Some("\"fetch\" OR \"data\" OR \"kundvagnen\"")`; only stop words returns `None`; FTS operators/quotes cannot escape the quoted-token form.
  - `SearchMode` serializes `hybrid`/`literal`/`regex`; `SearchRequest` defaults mode to hybrid; limit is clamped at callers later.
  - `HashingEmbedder` returns 256 floats, norm within 1e-4 of 1, is deterministic and gives the same vector for query/document token-overlap cases; info reports the expected id/dimension/prompt version.
- [ ] **Step 2: Run the focused tests and verify they fail because the crate/type/functions do not exist.**
- [ ] **Step 3: Implement the crate, tokenizer, FTS expression builder, DTOs and `HashingEmbedder`.**
  - Stop-word list is explicit English + Swedish; code identifiers are never stopword-filtered at index time, only query terms use the list.
  - Include the full lowercased identifier plus camel/snake/acronym parts; path separators and extensions produce tokens.
- [ ] **Step 4: Run `cargo test -p engine-search` and verify pass.**
- [ ] **Step 5: Commit** — `feat: add search vocabulary and the embedding boundary`.

### Task 2: UCM chunk documents and secured source reads

**Files:**
- Create: `crates/search/src/chunk.rs`, `crates/search/tests/chunk_contract.rs`
- Create: `crates/code/src/sources.rs`; modify `crates/code/src/lib.rs` exports, `crates/code/src/scan.rs` helpers if needed
- Modify: `crates/search/src/lib.rs`

**Interfaces:**
- `SearchFile<'a> { relative_path: &'a str, language: Option<&'a str>, text: &'a str }`.
- `SearchChunk { id, path, language: Option<String>, kind, symbol_name: Option<String>, qualified_name: Option<String>, origin: Option<String>, confidence: Option<String>, start_line, end_line, title, body, document, content_hash, tokens }` (serde `camelCase`).
- `pub fn build_chunks(ucm: &UcmGraph, files: &[SearchFile<'_>]) -> Vec<SearchChunk>`.
- `engine_code::IndexedSource { relative_path, language: Option<String>, text }` and `pub fn read_indexed_sources(project: &ProjectFiles) -> Result<Vec<IndexedSource>, CodeError>`.
- Chunk limits: `CHUNK_MAX_CHARS = 4000`, `CHUNK_OVERLAP_CHARS = 400`; a chunk id is SHA-256 of `"1\0path\0start_line\0end_line\0content_hash"`; `content_hash` is SHA-256 of the full document text.

- [ ] **Step 1: Write failing tests.**
  - A hand-built UCM with a function and a type/method at known lines produces symbol chunks whose `document` contains path, language, qualified symbol, signature/doc attributes, imports, callers/references from the UCM neighborhood and the exact source lines; `body` is the original code.
  - A file with no symbols produces deterministic line chunks; a file with top-level imports outside symbol ranges produces gap chunks; every line of every content file is covered by at least one chunk.
  - A >10,000-character function splits into overlapping chunks with contiguous/overlapping line ranges; a minified single line is split at char boundaries without panicking.
  - Same inputs produce identical chunk ids/order; changing source or UCM context changes affected ids only.
  - `read_indexed_sources` reads only content files, returns decoded text, skips excluded/catalogued/binary files, and skips a file whose on-disk hash changed after scanning.
- [ ] **Step 2: Run focused tests and verify they fail.**
- [ ] **Step 3: Implement chunk construction and secured source reads.**
  - Symbol units are UCM non-file/non-unresolved nodes; never emit the unresolved placeholder ranges. Add gap chunks for uncovered lines. Symbol context uses deterministic UCM queries and is length-bounded per list.
  - Secured reads reuse the existing descriptor-relative `SecureRoot` path and SHA-256 checks; no new scanning/walker.
- [ ] **Step 4: Run `cargo test -p engine-search` and `cargo test -p engine-code --lib`; verify pass.**
- [ ] **Step 5: Commit** — `feat: build UCM search chunks and read secured sources`.

### Task 3: SQLite migration 0005, FTS5 BM25 and vector persistence

**Files:**
- Create: `crates/store/src/migrations/0005_search.sql`, `crates/store/src/search.rs`, `crates/store/tests/search.rs`
- Modify: `crates/store/Cargo.toml` (depend on `engine-search` with `default-features = false`), `crates/store/src/lib.rs`

**Interfaces:**
- Tables: `search_chunks` (project, chunk id, path, language, kind, symbol, qualified name, origin, confidence, lines, title, body, document, content hash, tokens, unique project/chunk), `search_chunks_fts` (FTS5 tokens, external content, triggers for insert/delete/update), `search_vectors` (project, chunk id, model id/version, prompt version, dimension, content hash, BLOB), `search_settings` (key/value). All per-project rows cascade with `projects`.
- `Store::save_project_index_with_search(&self, index: &ProjectFiles, chunks: &[SearchChunk], indexed_at_ms: i64) -> Result<(), StoreError>` commits the snapshot and search chunks atomically; unchanged chunk vectors are preserved and vectors for removed chunk ids are pruned.
- `Store::save_project_index` keeps existing search rows (for callers that do not rebuild search).
- `Store::search_lexical(project_root, fts_query, limit) -> Result<Vec<LexicalHit>, StoreError>` returning project chunks and positive relevance.
- `Store::load_search_chunks(project_root) -> Vec<SearchChunk>`.
- `Store::search_coverage(project_root, info) -> SearchCoverage { total_chunks, embedded_chunks }`.
- `Store::chunks_missing_vectors(project_root, info) -> Vec<SearchChunk>`.
- `Store::save_search_vectors(project_root, info, vectors: &[(chunk_id, Vec<f32>)], content_hashes: &[(chunk_id, String)]) -> Result<(), StoreError>` only inserts for currently present chunks with matching content hash.
- `Store::load_search_vectors(project_root, info) -> Vec<VectorRecord>`; `VectorRecord { chunk_id: String, vector: Vec<f32>, content_hash: String }` is the shared chunk-vector record.
- `Store::clear_search_index(project_root)`; `Store::search_setting(key)`/`set_search_setting(key, value)`.
- `StoreError` gains no generic search compile dependency on ONNX/model features.

- [ ] **Step 1: Write failing store tests.**
  - Migration 0005 applies on a v4 DB with the online backup, preserves existing projects/indexes, and FTS5 is available in the bundled SQLite.
  - Saving chunks makes FTS BM25 find `cart`/`checkoutCart`/path/extension/doc tokens and orders the best project chunk first; deleting/replacing project chunks removes old matches via triggers.
  - Vectors for a chunk with the same id/content hash survive a snapshot save; vectors for removed chunks are pruned; another model/prompt key is independent; coverage counts exact totals.
  - `save_search_vectors` refuses absent/changed chunks.
  - `search_settings` round-trips; project delete cascades search rows.
- [ ] **Step 2: Run focused tests and verify they fail.**
- [ ] **Step 3: Implement migration, triggers, typed SQL and tests.** Use parameterized SQL only; BLOB is little-endian f32. The store must not construct query semantics beyond the supplied FTS expression.
- [ ] **Step 4: Run `cargo test -p engine-store`; verify pass.**
- [ ] **Step 5: Commit** — `feat: persist search chunks, FTS5 index and vectors`.

### Task 4: Retrieval ranking, literal/regex search and grouping

**Files:**
- Create: `crates/search/src/retrieval.rs`, `crates/search/tests/retrieval.rs`
- Modify: `crates/search/src/lib.rs`, `crates/search/Cargo.toml` (add `regex`)

**Interfaces:**
- `LexicalCandidate { chunk: SearchChunk, score: f32 }`, `SemanticCandidate { chunk: SearchChunk, score: f32 }` (or a shared chunk+candidate type).
- `trait VectorIndex: Send { fn search(&self, query: &[f32], limit: usize) -> Vec<(String, f32)>; }`; `ExactVectorIndex::new(Vec<VectorRecord>)` consumes the vector records from Task 3 and performs exact normalized-f32 dot-product search behind the interface. 0.1 constructs only the exact implementation; an approximate implementation can replace it later without changing retrieval semantics.
- `trait Reranker: Send + Sync { fn rerank(&self, query: &str, results: Vec<SearchResult>) -> Vec<SearchResult>; }` is the optional post-fusion interface; 0.1 passes results through unchanged and enables no generic/code reranker.
- `pub fn resolve_mode(query: &str, requested: SearchMode) -> Result<(SearchMode, String), SearchError>` (hybrid quotes → literal, `/.../` → regex; explicit modes strip a matching wrapper).
- `pub fn fuse_hybrid(query, lexical: &[LexicalCandidate], semantic: &[SemanticCandidate], limit: usize) -> Vec<SearchResult>`.
- `pub fn exact_results(query, mode: SearchMode, chunks: &[SearchChunk], limit: usize) -> Result<Vec<SearchResult>, SearchError>`.
- RRF uses k=60; results are grouped by `(path, qualified_name or symbol_name or path)`; overlapping/split chunks of one symbol collapse to the best scoring chunk; exact mode dedupes identical path/line/range matches. Boosts include exact symbol/path/signature token matches and chunks carrying UCM-resolved/LSP origin; adapter route/component boosts wait for adapters (M2/M3). Multi-hop cases rely on UCM context in documents in 0.1; no second-stage reranker is enabled.

- [ ] **Step 1: Write failing ranking tests.**
  - RRF ordering with lexical/semantic ranks; duplicate chunks collapsed; symbol/path exact token boosts; best snippet wins; limit enforced; zero semantic candidates fall back to lexical order.
  - `resolve_mode` handles quoted phrases and `/regex/` and rejects empty/whitespace.
  - Literal search finds a case-sensitive identifier/path and a quoted phrase; regex validates and refuses to hang on a pathological pattern (use a short deadline/`regex` linear-time engine); invalid regex returns `InvalidRegex`.
  - Case mismatch in literal is not found; regex can be case-insensitive only when the pattern says so.
- [ ] **Step 2: Run focused tests and verify they fail.**
- [ ] **Step 3: Implement ranking, query parsing, snippet extraction and grouping.**
- [ ] **Step 4: Run `cargo test -p engine-search`; verify pass.**
- [ ] **Step 5: Commit** — `feat: rank hybrid, literal and regex search results`.

### Task 5: Engine chunk indexing and BM25/exact search

**Files:**
- Modify: `crates/engine/Cargo.toml` (add `engine-search`), `crates/engine/src/engine.rs`, `crates/engine/src/error.rs`, `crates/engine/src/lib.rs`
- Create: `crates/engine/tests/search_lexical.rs` (fixture helper may live in the test)
- Modify: `crates/engine/src/lib.rs` exports and test helpers as needed

**Interfaces:**
- `pub async fn Engine::search(&self, request: SearchRequest) -> Result<SearchResponse, EngineError>` (blocking DB/model work inside `spawn_blocking`; no Tauri yet).
- `EngineError::Search(String)`.
- Index commit calls `read_indexed_sources`, `build_chunks`, `Store::save_project_index_with_search`; index delete clears search rows; opening/rebuilding uses the same path.
- Search request validation: trim/non-empty; limit default 12/clamp 50; no open project → `ProjectNotOpen`; unindexed project returns an honest empty response/zero coverage rather than panicking.
- Hybrid without a model is BM25-only with `semantic_used=false` and a warning; exact/literal/regex works with no model.

- [ ] **Step 1: Write failing Engine integration tests.**
  - Open a generated TypeScript project with cart/order functions, wait for Index ready, run a literal identifier and a regex for a known symbol, assert path/symbol/line and an unknown-language file matches exact text.
  - BM25 query with a code keyword and a short keyword returns ranked results; no-model hybrid returns lexical results and `semantic_used=false`.
  - Rebuild produces identical chunk ids/index state; changing a file removes old chunk text and adds the new one; deleting the index clears all matches.
  - A missing/changed source at chunk-build time does not write a chunk for that file; no other files are lost.
  - Search while a new index is running uses the last committed search snapshot and never crashes.
- [ ] **Step 2: Run focused tests and verify they fail.**
- [ ] **Step 3: Implement chunk build/save in the index worker and the Engine search method.**
  - Chunk building runs in the blocking scan/commit path; no network/model work. Read errors are recorded as index/search diagnostics, not silently dropped.
  - Search executes store FTS/exact against the active project's committed search rows.
- [ ] **Step 4: Run `cargo test -p engine --test search_lexical` and existing Engine gates; verify pass.**
- [ ] **Step 5: Commit** — `feat: index chunks and serve BM25/exact search from the engine`.

### Task 6: EmbeddingGemma 2 ONNX runtime and verified local model directory

**Files:**
- Modify: `crates/search/Cargo.toml` (optional `ort = "=2.0.0-rc.15"`, `tokenizers = "1.0.0"`, `ndarray = "0.17"`, feature `embeddinggemma` and default features), `crates/search/src/lib.rs`
- Create: `crates/search/src/gemma/mod.rs`, `crates/search/src/gemma/manifest.rs`, `crates/search/src/gemma/runtime.rs`, `crates/search/tests/gemma_contract.rs`
- Modify: `crates/engine/Cargo.toml` to enable the model feature; `crates/store` keeps `default-features = false`

**Interfaces:**
- `ModelConfig { intra_threads: usize, max_tokens: usize }` with defaults (4 threads or available CPUs; 8192 max tokens).
- `MODEL_FILES: &[ModelFile]` with repo path, bytes, SHA-256 from the manifest above; `verify_model_directory(dir: &Path) -> Result<(), SearchError>`.
- `EmbeddingGemma::load(dir: &Path, config: ModelConfig) -> Result<Self, SearchError>` and its `Embedder` implementation.
- The runtime uses `tokenizers::from_file`, encodes with special tokens, truncates to `max_tokens`, supplies empty `[0,512]` image/video/audio feature tensors, runs ONNX with `sentence_embedding`, truncates to 256 and L2-normalizes.
- `format_query` uses `QUERY_PREFIX`; `format_document` uses `title: {title} | text: {document}`; model info id `google/embeddinggemma-2`, version identifies the ONNX artifact/revision, dimension 256, prompt/source/license.
- Errors are converted from `ort`/tokenizer into `SearchError` strings; no `unwrap` on tensor/session operations, no fp16.

- [ ] **Step 1: Write tests.**
  - Exact query/document formatting tests; manifest bytes/SHA constants; missing/wrong-size/wrong-SHA file rejection.
  - Gated real-model test (`ENGINE_EMBEDDING_MODEL_DIR`): when set, the pinned local model loads; query/document vectors have 256 finite elements and unit norm; relevant code doc scores above an unrelated doc; the same input is deterministic; no network is used. The test prints a skip and passes when the env var is absent.
  - A source-level assertion/test that no `f16`/fp16 artifact is selected and that no model download is triggered by inference.
- [ ] **Step 2: Run focused tests with no env (skip) and with `ENGINE_EMBEDDING_MODEL_DIR=/home/elam/tmp/eg2/model` from the checked local copy; verify.**
- [ ] **Step 3: Implement manifest verification, tokenizer/ONNX runtime and formatting.**
  - ONNX session uses `ort` CPU provider, configured intra-op threads and level-3 optimization. Use the `ort` API proven by the spike; map errors.
  - Do not load the optional media inputs beyond empty placeholders; the text path is 270M.
- [ ] **Step 4: Run `cargo test -p engine-search --features embeddinggemma` in both modes; verify pass.**
- [ ] **Step 5: Commit** — `feat: run EmbeddingGemma 2 on ONNX Runtime`.

### Task 7: Model acquisition, local directories and asset status

**Files:**
- Create: `crates/search/src/gemma/assets.rs`, `crates/search/tests/model_assets.rs`
- Modify: `crates/search/Cargo.toml` (`reqwest` with `blocking`/`rustls`, optional under the model feature), `src/gemma/mod.rs`

**Interfaces:**
- `ModelAssetState { Missing, Downloading, Verifying, Ready, Failed }`; `ModelAssetStatus { state, bytes_downloaded, total_bytes, error, directory, model: EmbeddingModelInfo }` (serde `camelCase`).
- `pub struct ModelFiles` owns the asset state and cache directory. `ModelFiles::new(cache_dir)` starts Missing; `ensure_ready() -> Result<PathBuf, SearchError>` verifies existing files, otherwise downloads each manifest file to `.part`, verifies bytes/SHA-256, atomically renames, and verifies again; `use_directory(dir)` validates an existing directory against all manifest SHA-256/size checks; `current_directory()`; `status()`. No silent fallback on invalid/partial input.
- Download base URLs are constructor-injected (production uses pinned `https://huggingface.co/{repo}/resolve/{revision}/...`); tests use a local `TcpListener` HTTP server.
- This task ends at the assets layer and does not add Engine APIs; Engine persistence of the `search_model_directory` setting and all model lifecycle APIs arrive in Task 8.

- [ ] **Step 1: Write tests.**
  - Local HTTP test server serves tiny valid/invalid files and a manifest override: successful ensure_ready verifies and marks Ready; one corrupted byte fails SHA and leaves no Ready directory; a truncated response fails without exposing a partial final file; an interrupted state remains/retries cleanly.
  - Local dir tests validate required files/checksums, reject partial/wrong files, and report a clear error.
  - A status test checks bytes/total/progress and that no network is touched when assets already verify. The production manifest SHA-256 values match the checked local copy at `/home/elam/tmp/eg2/model`.
- [ ] **Step 2: Run focused tests and verify they fail.**
- [ ] **Step 3: Implement the downloader, local directory validation, state machine and Engine persistence.**
  - Use rustls HTTPS, bounded chunked streaming, no redirect to non-HTTPS for production, no model update unless files are absent/mismatched, and no automatic download from `Engine::new`.
  - Verify SHA-256 while/after streaming; never log credentials; the public model has no credentials.
- [ ] **Step 4: Run focused Engine/search/store tests; verify pass.**
- [ ] **Step 5: Commit** — `feat: acquire and verify the EmbeddingGemma 2 model`.

### Task 8: Engine semantic indexing, hybrid search, model lifecycle and search status

**Files:**
- Create: `crates/engine/src/search.rs` (or focused modules), `crates/engine/tests/search_semantic.rs`
- Modify: `crates/engine/src/engine.rs`, `src/index.rs`/`src/lib.rs` exports, `EngineError`, EngineInner fields and lifecycle
- Modify: `crates/search` status/response types if needed

**Interfaces:**
- `SearchStatus` (serde `camelCase`): project root, indexed/indexing/revision, `chunks`, `embedded_chunks`, `model: ModelAssetStatus`, `model_loaded`, `embedding: EmbeddingJobStatus { running, pending, error, embedded, total }`, `message`.
- `pub async fn Engine::search_status(&self) -> Result<SearchStatus, EngineError>`; `pub async fn Engine::prepare_search_model(&self) -> Result<SearchStatus, EngineError>` (downloads/verifies, then starts/awaits embedding); `pub async fn Engine::use_search_model_directory(&self, path) -> Result<SearchStatus, EngineError>`; `Engine::search_model_dir() -> Option<PathBuf>`; optional async `unload_search_model` for tests/diagnostics. Persist a user-supplied local directory as `search_model_directory` in `search_settings` and apply it at Engine startup; invalid directories leave the prior source intact.
- `Engine::new_with_embedder(data_dir, Arc<dyn Embedder>)` for tests/alternative providers; production `Engine::new` uses EmbeddingGemma with lazy load.
- Background embedding job: after a committed index/ready assets, embed missing chunks for the current model/prompt in bounded batches through a spawn_blocking task, write vectors with content-hash validation, update coverage, coalesce index changes, cancel on project switch/delete, never write vectors for another project or stale chunk. Search queries and the job share the embedder only per bounded batch.
- Hybrid search: BM25 candidates + query embedding + stored vectors + RRF/grouping; model missing/failed/loading falls back to lexical with an explicit warning; semantic results use only vectors for the current model/prompt/present chunks.
- Idle unload: the loaded runtime is dropped after a configurable idle interval without usage (testable with a short test config); model assets stay verified and reload on demand. No idle task survives Engine drop.
- Search status reads counts from the store and model/job state without holding locks across store/model calls.

- [ ] **Step 1: Write failing Engine tests.**
  - With `new_with_embedder(hash)`: chunks embed to coverage, hybrid search returns semantic-matched results, `SearchResponse.semantic_used=true`, status reports totals/loaded; BM25-only Engine reports no semantic and still returns lexical results.
  - A rebuild adds/removes vectors incrementally without re-embedding unchanged chunk ids; project switch/delete cancels/clears coverage; search during embedding returns available results and a non-final coverage.
  - An injectable failing embedder records a clear status/error and never removes BM25 results; a corrupt/missing model directory with local use fails verification.
  - A local-directory Engine test verifies persistence across Engine restart, rejection of a partial directory, and that the model loads from the directory. The actual network download/prepare path is covered at asset level in Task 7; the gated Task 11 eval exercises the Engine local-directory path end to end.
  - Idle unload/reload test with short idle timeout; concurrent query/job does not panic or deadlock.
- [ ] **Step 2: Run focused tests and verify they fail.**
- [ ] **Step 3: Implement search runtime, job, lifecycle, status and hybrid query flow.**
  - No blocking ONNX/DB work on tokio worker threads: wrap in `spawn_blocking`; serialize store writes via the existing store mutex; bound batches and cancellation checks.
  - Search uses the active project's last committed search rows while a new index is running.
- [ ] **Step 4: Run `cargo test -p engine --test search_semantic` plus existing M1 gates; verify pass.**
- [ ] **Step 5: Commit** — `feat: embed search chunks and serve hybrid results`.

### Task 9: Tauri search commands and TypeScript client

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands.rs`, `src/lib.rs`
- Modify: `ui/src/types.ts`, `ui/src/api.ts`, `ui/src/api.test.ts`, `ui/src/App.test.tsx` shared mocks as needed
- Create/modify: `apps/desktop/src-tauri/src/commands.rs` tests

**Interfaces:**
- Tauri commands: `search(engine, request: SearchRequest) -> SearchResponse`, `search_status(engine) -> SearchStatus`, `prepare_search_model(engine) -> SearchStatus`, `use_search_model_directory(engine, path: String) -> SearchStatus`.
- TS mirrors: `SearchMode`, `SearchRequest`, `SearchResult`, `SearchResponse`, `SearchStatus`, `EmbeddingModelInfo`, `ModelAssetStatus`, `EmbeddingJobStatus` with camelCase fields matching serde.
- API: `searchProject(request)`, `getSearchStatus()`, `prepareSearchModel()`, `useSearchModelDirectory(path)`.
- Error mapping to strings; no project errors preserved; no model search blocks the UI thread (async Tauri command/spawn_blocking or Engine async).

- [ ] **Step 1: Write failing Tauri/API tests** for no-project errors, argument keys (`request`, `path`), model status serialization, and Engine search status round-trip with a small project.
- [ ] **Step 2: Implement command wrappers/registration, TS types and API functions.**
- [ ] **Step 3: Run `cargo test -p engine-desktop --lib` and UI API tests; verify; build UI before Tauri check as needed.**
- [ ] **Step 4: Commit** — `feat: expose search and model setup over IPC`.

### Task 10: Search overlay and top-bar search trigger

**Files:**
- Create: `ui/src/components/SearchOverlay.tsx`, `SearchOverlay.test.tsx`
- Modify: `ui/src/App.tsx`, `App.test.tsx`, `ui/src/styles.css`, `ui/src/components/IndexDialog.test.tsx` only if shared mocks change
- Modify: `ui/README.md` runtime commands/surface

**Interfaces:**
- `SearchOverlay` props `{ open, onOpenChange, projectOpen, indexRevision, onOpenSource(path, line) }`.
- Top-bar trigger button labelled `Search project` with shortcut hint; global Ctrl/Cmd+K (and `/` when not editing text) opens it; Escape closes via the dialog.
- Overlay: autofocused query input, `Hybrid`/`Literal`/`Regex` mode buttons with accessible names, submit/Enter, status/coverage, model setup/download/retry and local-directory input, result list with path:line, symbol, language, provider/confidence, snippet, matched-by signal, and keyboard Up/Down/Enter. Empty/loading/error/zero-result states are explicit.
- Opening a result closes the overlay and loads the Code tab at its path/line. Search remains available with no model; model controls show download/verification/embedding/error state and license/source attribution.
- The overlay fetches `getSearchStatus` on open and while downloading/embedding; the App's existing index polling continues independently. It never loses an explicit API error or shows stale status after a newer status request.
- Results are grouped as returned; clicking/Enter opens. No AI answer in M1D.

- [ ] **Step 1: Write failing UI tests** for:
  - trigger opens overlay with keyboard shortcut and accessible names; autofocus; Escape/close;
  - mode buttons and Enter submit with the right API payload;
  - results display and click/Enter call `onOpenSource(path, line)`; empty/loading/error/zero states;
  - model missing/downloading/ready/failed status, prepare call, local directory call, error retention and status refresh; polling stops on unmount/close;
  - stale search response suppression (same pattern as Index dialog);
  - App integration mocks and code-tab opening.
- [ ] **Step 2: Implement component, top-bar trigger/shortcut, App wiring, styles and accessible focus behavior.**
- [ ] **Step 3: Run UI tests/lint/build and Tauri check; verify.**
- [ ] **Step 4: Commit** — `feat: add keyboard-first code search overlay`.

### Task 11: Retrieval evaluation, real-model selection, performance and documentation

**Files:**
- Create: `fixtures/search-eval/README.md`, `fixtures/search-eval/retrieval.json`, `fixtures/search-eval/project/**` (owned TypeScript/TSX, SQL, Markdown, top-level code and unknown-format note); the case metadata and README stay outside the indexed project
- Create: `crates/engine/tests/search_eval.rs` (gated by `ENGINE_EMBEDDING_MODEL_DIR`), `crates/engine/tests/search_eval_embedding.rs` (separate process for warm query-embedding measurement)
- Modify: `crates/search/README.md` (create), root `README.md`, `ui/README.md`, `docs/superpowers/specs/2026-12-19-universal-engine-design.md`, `docs/research/2026-12-19-technology-review.md`, this plan
- Possibly tune `CHUNK_MAX_CHARS`, ranking weights and the selected model manifest based on measured results

**Evaluation fixture:** a small owned cart/order project with functions such as `getCart`, `checkoutCart`, `sendOrderToService`, an order client/service, SQL, Markdown/unknown-language notes and deliberate top-level code. `retrieval.json` has fixed Swedish and English natural-language questions (including “Var hämtar jag data från kundvagnen och skickar vidare till order-tjänsten?”), exact identifiers, quoted literals, regexes, short keywords and multi-hop questions, each with expected path/symbol.

**Interfaces:**
- A gated Engine integration test opens the fixture, sets the model directory via `Engine::use_search_model_directory`, waits for embedding coverage, runs Hybrid/Literal/Regex queries, and asserts thresholds: every natural-language case expected result in top 3; exact identifiers/literals/regex top 1; short keywords non-empty top 5; unknown-language content searchable; model-less BM25 still returns lexical results; no stale/mixed project results.
- The test computes NDCG@10 (graded relevance) and records BM25-only vs hybrid results. Thresholds are fixed in the test: hybrid natural-language NDCG@10 ≥ 0.80 and no regression below BM25-only on the fixed set; exact/literal/regex cases must pass.
- Performance measurement: cold load excluded; warm query embeddings measured separately; BM25 and hybrid p95 measured over repeated eval queries. Report numbers; target p95 BM25 ≤ 150 ms and hybrid ≤ 500 ms on the fixture and record whether met.
- Artifact selection: run the same eval with the pinned quantized model and with the fp32 ONNX model (`onnx/model.onnx` + `.onnx_data` from the same revision). Keep the quantized build only if all thresholds pass and its NDCG@10 is within 0.02 of fp32; otherwise update the manifest to fp32 with verified SHAs and document the choice.
- Docs: describe the actual selected artifact, source/revision/checksum/license and both official/ONNX conversion; update M1D status and boundaries (no reranker enabled, no AI answers, no media encoders, fixed embedder default, exact vector search only, real language-server compatibility still untested); update UI commands; record evaluation numbers and limitations. Do not claim 0.1 complete.
- Final gate: run workspace Rust gates, UI gates and the gated real-model eval; record results here. Leave M1D status pending review until the separate final review.

- [x] **Step 1: Create the fixture and eval set; write the failing/gated eval test and BM25 baseline test.**
- [x] **Step 2: Run the eval with the quantized and fp32 local models; record top-k/NDCG/latency; tune only chunking/ranking/thresholds if needed and rerun.**
- [x] **Step 3: Update docs/status and the model manifest decision.**
- [x] **Step 4: Commit** — `test: evaluate search and document M1D`.

**Task 11 result (2026-12-19):**

- Fixture: 27 fixed cases in `fixtures/search-eval/retrieval.json` (8 natural-language, 2 multi-hop, 6 exact identifiers, 3 quoted literals, 3 regexes, 4 short keywords, 1 unknown-format note) over the owned project under `fixtures/search-eval/project`. The metadata and README sit outside the indexed project so search cannot retrieve the eval set itself. The unknown-format note is an English deployment runbook unrelated to the cart/order query so it cannot act as a semantic duplicate.
- Ranking tuning from measured results: the Task 4 equal RRF was replaced with semantic weight 1.0 and lexical weight 0.05 at k = 60; non-positive lexical candidates are not ranked; exact symbol/path/signature equality boosts remain but token-overlap boosts are scaled by the fourth power of query-token count; the NDCG counts each path/symbol expectation once. `crates/search/tests/retrieval.rs` has regression tests for the weights, zero-score candidates, long-query boosts and exact modes.
- Release-build evaluation, quantized selected artifact: hybrid NDCG@10 **0.8981**, BM25-only **0.5057**, hybrid warm p95 **78 ms** over all 14 hybrid cases, BM25 p95 **8 ms**, warm query-embedding p95 **62.4 ms**, cold load **990 ms**. The separate debug run reports higher p95 and enforces no latency target; release p95 met the fixed targets.
- fp32 comparison from the same conversion revision: hybrid NDCG@10 **0.8960**, BM25-only 0.5057, hybrid p95 **32 ms**, BM25 p95 **7 ms**, query-embedding p95 **26.0 ms**, cold load **1523 ms**. Quantized passes all thresholds and is within the 0.02 NDCG margin, so the quantized manifest remains selected. The fp32 patch was temporary and reverted.
- The gated test checks natural-language/multi-hop primaries in the top 3, exact/literal/regex top 1, short keywords in the top 5, unknown content searchable, hybrid NDCG ≥ 0.80 and not below BM25, model-less BM25 lexical results, no stale/mixed project results after opening another project, and warm p95 targets. The gated run needs `ENGINE_EMBEDDING_MODEL_DIR`; the model-less baseline always runs.
- Final gate: workspace Rust formatting, clippy, tests and desktop check; UI tests/lint/build; the gated quantized and fp32 runs; and the fixture browser e2e. Results are recorded below.
- Final gate results: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (including fixture browser e2e, M1B/M1C suites, search suites, store/search and desktop commands) and `cargo check -p engine-desktop` passed. UI: 60 Vitest tests, zero lint warnings/errors and production build passed. Standalone fixture e2e: `ok`. Gated quantized evaluation passed all quality/latency assertions; the temporary fp32 manifest comparison also passed and was reverted. The model-less BM25 baseline passes in the workspace suite; all real-model tests now require `ENGINE_EMBEDDING_MODEL_DIR` and skip cleanly without it.
- The single final whole-branch review found four Important findings, all fixed and verified below; M1D is complete and no M1D/M1B/M1C gaps are silently omitted. At the M1D milestone, 0.1 completion was not claimed.

## Final Review Gate

After Task 11, run one fresh-context whole-branch review of the complete M1D range against this plan and the spec, then fix every Important finding before starting M2. Do not start M2 scope in M1D. Do not run a second review after the fixes.

**Review result (complete, 2026-12-19):**

- **Reviewer:** fresh-context subagent `m1d-review` (did not participate in implementation). **Range:** `8dc715f..40111fb`, branch `build/engine-0.1`; worktree clean; no files modified by the reviewer. It inspected the complete search crate, migration 0005/store APIs, Engine/index/embedding/model lifecycle, Tauri commands, TS API/SearchOverlay, eval fixture/tests and all M1D docs.
- **Important 1 — managed cache forgotten after restart.** Fixed with `ModelFiles::adopt_cache` called from `Engine::new` (verify-only, no download) plus `adopt_cache_reports_missing_failed_and_does_not_probe_the_network` and the gated `crates/engine/tests/search_cache.rs` restart/adoption test. A valid cache becomes Ready and embedding is scheduled when the project opens; an incomplete cache is Failed and actionable.
- **Important 2 — zero-byte/whitespace-only files unsearchable.** Fixed by retaining empty-body chunks in hybrid and exact retrieval and emitting a non-empty `path (no source body)` snippet on path/document matches. Engine tests cover Literal, Regex and model-less Hybrid.
- **Important 3 — unbounded long queries.** Fixed with `MAX_QUERY_CHARS = 4096` in the shared resolver, `InvalidQuery` messages that surface their payload, a tokenizer visitor that stops at the FTS term cap, and a 4096 `maxLength` on the overlay input. Engine tests reject oversized Literal/Hybrid/Regex queries; search tests cover the resolver and error text.
- **Important 4 — real-model tests bypassed the env gate.** Fixed both hardcoded local paths (`search_semantic.rs`, `model_assets.rs`) to require `ENGINE_EMBEDDING_MODEL_DIR`; the Engine local-directory and managed-cache restart tests are opt-in, and the final gate wording now says so.
- **Minor findings addressed:** overlay close resets pending search state, index revisions invalidate old results, result counts/labels are truthful (effective mode, plural), keyboard selection scrolls into view; hybrid p95 now includes all 14 hybrid cases; docs links, plan status, manifest comment, decimal/iec size units and the source-body-vs-document chunk limit wording were corrected; additional empty/oversize/close/index tests were added. The existing `search_during_commit_uses_the_last_committed_snapshot` unit test covers search while a commit is in flight.
- **Accepted non-blocking minors/limitations:** a runtime model-load failure is still reported through search warnings while the verified file state remains Ready and has no dedicated retry button (a later prepare/use-directory call retries); `CHUNK_MAX_CHARS` bounds the source body rather than the full header+body document (the model tokenizer truncates at 8192 tokens); the eval is an owned synthetic fixture with one model/prompt and exact vector scan; model download is exercised with local test servers/directories rather than live network; real LSP compatibility remains untested.
- **Final re-verification after fixes:** format, clippy, workspace tests (including `search_cache` skip without env), desktop check, 60 UI tests/lint/build, standalone fixture e2e, gated quantized and fp32 release eval and gated `search_semantic`/`search_cache` all passed. Final quantized release numbers: hybrid NDCG@10 0.8981, BM25-only 0.5057, hybrid p95 78 ms, BM25 p95 8 ms, query-embedding p95 62.4 ms. fp32: 0.8960 NDCG, hybrid p95 32 ms. The release eval's NDCG/top-k/NDCG/no-regression checks and latency assertions all passed.
- **Review uniqueness:** this was the one and only final whole-branch review for M1D. No second review was run after the fixes, per the user's policy. M1D is closed and M2 may start.
