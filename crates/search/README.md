# engine-search

`engine-search` is the adapter-independent retrieval layer for Engine M1D. It owns search DTOs, code-aware tokenization, UCM-derived chunk construction, hybrid/literal/regex retrieval and the on-device EmbeddingGemma 2 embedder boundary. The Engine crate owns project lifecycle, persistence, background embedding and model acquisition; `engine-search` never opens a project database, downloads on its own, or talks to a language adapter.

The module split is:

- `tokens.rs` — code-aware tokenization for camelCase, snake_case, paths, extensions and Unicode, plus BM25/FTS5 query construction and Swedish/English stop words.
- `chunk.rs` — `SearchChunk`/`SearchFile` and deterministic `build_chunks` from UCM units and uncovered file gaps, bounded to 4000 characters with 400-character overlap.
- `retrieval.rs` — resolve modes, weighted reciprocal-rank fusion, grouping, semantic/exact vector interfaces, literal and regex search, and the disabled-by-default reranker boundary.
- `gemma/` — asset manifest/verification, HTTPS acquisition, local-directory validation, ONNX Runtime/tokenizer loading, prompts, MRL truncation and normalization.

## Chunking

Each file is chunked from its committed UCM graph. Parsed symbols become function/class/method/type units; unresolved import/module placeholders are excluded; lines not covered by any UCM unit become `file`-gap chunks. A symbol chunk carries stable context (path, language, kind, symbol, signature, documentation, imports, callers, callees, references and types) followed by the original source body. The body is what snippets use; the full document is what BM25 and embeddings see. This keeps top-level code, SQL, Markdown and unknown files searchable while giving code units their structural neighbourhood for multi-hop questions.

## Lexical search and modes

Search chunks are persisted with SQLite migration `0005` (`search_chunks`, FTS5 `search_chunks_fts`, `search_vectors`, `search_settings`). FTS5 uses the code-aware `tokens` projection plus paths and document context. BM25 and literal/regex search work without the model, an LSP server or an adapter.

`resolve_mode` treats a quoted hybrid query as literal, `/.../` as regex and strips a matching wrapper in an explicit mode. Literal search is case-sensitive over paths and documents, reports a source snippet and marks results `exact: true`. Regex search validates through `regex` with bounded size/DFA limits. Both group duplicate symbol chunks and deduplicate identical ranges. `literal` and `regex` never use the model.

## Embeddings, model and vectors

The text-only, CPU EmbeddingGemma 2 embedder implements the `Embedder` boundary. Documents use `title: {title} | text: {document}`; queries use `task: code retrieval | query: {query}`. The 768-dimensional output is truncated to 256 dimensions (MRL) and L2-normalized. E5/fp16 is not used. Media inputs are explicit empty tensors; no vision/audio encoders are shipped in M1D. The ONNX Runtime is loaded lazily and telemetry is disabled.

The official Google checkpoint is `google/embeddinggemma-2` at `f9972ac22e696a105c482202646979e33e4b5a1e` (Apache-2.0; its repository ships safetensors, not ONNX). Engine therefore pins the `onnx-community/embeddinggemma-2-ONNX` conversion at `daa72c51243991dfcaf9f9137d2c573d8f7790c0` and records both the base checkpoint and the conversion revision. The selected 0.1 artifact is the quantized text model:

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `onnx/model_quantized.onnx` | 495165 | `d06edd601f851c633a2519304cbeb8dc6170d7ceb61b436625c17fb9b6e74953` |
| `onnx/model_quantized.onnx_data` | 313724928 | `278a7ff1248c3618e4bd11a607fc54f7bdc7778854230f3956d3f86bd9db4f3b` |
| `tokenizer.json` | 32170510 | `4d777ef5bdc1aa36227abdfb77c3e49e7b9c892d16e1b6bda41c393504828be4` |

Total: 346390603 bytes. The manifest is `gemma/manifest.rs`; `verify_model_directory` checks every file's length and SHA-256 before any runtime or tokenizer load. Model acquisition (managed cache directory or an explicit user-selected local directory) uses HTTPS-only redirects, `.part` downloads, size/SHA verification, atomic rename and a second verification. A missing, corrupt, partial or failed model degrades to BM25/literal/regex with status and retry/local-directory actions; it never triggers an automatic retry loop or a silent model update.

### fp32 comparison and artifact choice

The same evaluation also ran against the pinned fp32 text artifact from the same conversion revision: `onnx/model.onnx` (421421 bytes, `bc47de15f81208a5c99e5ab10f746d5e33b51ea228b7dc0bef9c133a94f1c1c3`) and `onnx/model.onnx_data` (1084170240 bytes, `9fd452bfc6916e5a92f080f8dada35598ca4512b21c65897d4c5974d5f9630a2`), plus the same tokenizer. The fp32 files total 1.116 GiB versus 346 MiB for quantized.

Release-build evaluation on the owned fixture:

| Artifact | Hybrid NDCG@10 | BM25 NDCG@10 | Hybrid p95 | BM25 p95 | Query-embedding p95 | Cold load |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| quantized (selected) | 0.8981 | 0.5057 | 79 ms | 7 ms | 69.4 ms | 966 ms |
| fp32 | 0.8960 | 0.5057 | 32 ms | 7 ms | 25.9 ms | 1511 ms |

Both pass the fixed thresholds: every natural-language/multi-hop primary result in the top 3, NDCG@10 ≥ 0.80, hybrid not below BM25-only, exact/literal/regex top 1, short keywords non-empty in the top 5, unknown-format content searchable, and warm p95 targets (BM25 ≤ 150 ms, hybrid ≤ 500 ms). The quantized NDCG is within 0.02 of fp32 (in this run slightly higher), so the plan's selection rule keeps quantized. The fp32 model is materially faster warm but is 3.2× larger and slower to cold-load; the quantized artifact remains the 0.1 default. The fp32 comparison was run with the manifest and runtime file temporarily switched to `onnx/model.onnx` and then reverted.

### Ranking beyond raw RRF

M1D started with equal RRF weights. The evaluation showed that common Swedish query words could give low-information BM25 matches a high lexical rank and that long questions could receive a large symbol-name boost from one matching word. The final retriever therefore:

- uses weighted RRF at `k = 60` with semantic weight 1.0 and lexical weight 0.05;
- ignores lexical candidates with a non-positive BM25 score;
- keeps exact symbol/path/signature equality boosts, but scales token-overlap boosts steeply by the query-token count (fourth power);
- groups by `(path, qualified_name or symbol_name or path)` and keeps the best snippet;
- has no reranker enabled — `PassThroughReranker` exists only as the evaluation-gated boundary.

The primary check and NDCG expected-unit accounting use path plus optional symbol, count an expectation at most once, and let its best-ranked result carry the grade. The regression tests cover the weights, zero-score lexical filtering, long-query boost scaling and exact modes.

## Evaluation

The owned fixture is [`fixtures/search-eval`](../../fixtures/search-eval/README.md): a small cart/order TypeScript/TSX project with SQL, Markdown, top-level code, an unknown `.unknown` note and 27 fixed cases (8 natural-language, 2 multi-hop, 6 exact identifiers, 3 quoted literals, 3 regexes, 4 short keywords, 1 unknown-language case). The case file and README sit outside the indexed project so the evaluation cannot retrieve itself.

Run the model-less baseline (always available):

```sh
cargo test -p engine --test search_eval bm25_baseline_is_lexical_without_a_model
```

Run the real-model quality/performance gate against a verified local directory:

```sh
ENGINE_EMBEDDING_MODEL_DIR=/path/to/embeddinggemma-2 \
  cargo test --release -p engine --test search_eval -- --nocapture
```

Measure warm query embeddings separately (cold load excluded):

```sh
ENGINE_EMBEDDING_MODEL_DIR=/path/to/embeddinggemma-2 \
  cargo test --release -p engine --test search_eval_embedding -- --nocapture
```

The gated test skips with a clear message when the environment variable is absent. It opens the fixture through the Engine, verifies the model through `Engine::use_search_model_directory`, waits for full embedding coverage, runs Hybrid/Literal/Regex cases, checks the thresholds and no stale/mixed project results after opening another project, and records hybrid vs BM25-only NDCG and warm p95. The separate embedding test binary exists because ONNX Runtime permits one environment per process. The release target is measured after model preparation; debug-profile p95 is printed but not enforced for the latency target. The cold load is reported separately and excluded from the warm p95.

Limitations: the evaluation is an owned, small, synthetic project with a fixed, human-authored case set; it is not a benchmark of arbitrary repositories. It measures one model, one prompt version, text-only retrieval, exact cosine vector search, no reranker and no AI answer layer. The case set and ranking constants were tuned against this fixture, so the numbers should not be generalized beyond it. Real language-server compatibility remains untested in this milestone (LSP tests use the controlled peer), and the model download path is exercised by test servers/local files rather than a live network in the automated gates.

## Boundaries in 0.1

No enabled reranker, no generated AI answers, no media encoders (vision/audio/video inputs are empty), one fixed default embedder, exact (not approximate) vector search, 256-d text vectors, no fp16, no cross-project vector search, no on-disk provider-extraction cache for embeddings and no automatic model updates.
