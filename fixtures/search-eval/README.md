# Search evaluation fixture

This directory is an owned, self-contained retrieval evaluation. The project
under `project/` intentionally contains TypeScript, TSX, SQL, Markdown and an
unknown text extension so every index path is exercised without third-party
code. `retrieval.json` holds the fixed questions and graded expectations.

The case metadata and this README live outside the indexed project so search
cannot retrieve the evaluation set itself. Run the fast lexical baseline with:

```sh
cargo test -p engine --test search_eval bm25_baseline_is_lexical_without_a_model
```

Run the real-model threshold gate with a verified EmbeddingGemma 2 directory:

```sh
ENGINE_EMBEDDING_MODEL_DIR=/path/to/embeddinggemma-2 \
  cargo test -p engine --test search_eval -- --nocapture
```

The model directory must match the manifest pinned by `engine-search`; the
manual bootstrap and checksums are documented in `crates/search/README.md`.
