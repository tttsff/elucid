# Engine

Engine is a local-first desktop tool for seeing what actually happens when you use a project: from a UI event through the network and backend code to data, side by side with the source. The engine core is Rust. The visible interface is a TypeScript UI inside a Tauri desktop app. The longer-term design adds framework-independent code understanding, search, runtime adapters and AI explanations.

**Status: Engine 0.1 is in development. M0, M1A, M1B, M1C and M1D are implemented and tested: the desktop app opens a project, builds and persists a background index, enriches it with optional user-installed language servers, watches for changes, exposes the Index report and Code/Structure navigation, still proves the M0 runtime-evidence path, and adds on-device code search with BM25, EmbeddingGemma 2 hybrid retrieval and literal/regex modes. M1B's, M1C's and M1D's final whole-branch reviews are complete with all Important findings fixed.** The M0 path proves one complete path with one manual session:

- open a local project and seed a Universal Code Model (UCM)
- run one manually configured process
- load the project through a loopback preview proxy that injects a browser recorder
- receive OTLP/HTTP JSON and browser evidence
- assemble one Action from W3C trace context and build a source-linked Story
- show the Story and highlighted source in a minimal Tauri desktop UI
- open the preview in the system browser and stop the session cleanly

The app still has no AI explanations, embedded preview, tray, automatic updates, installers or final visual design. M2-M5 remain required for 0.1. Read the approved [M0 plan](docs/superpowers/plans/2026-12-19-m0-walking-skeleton.md), the [M1A code-understanding plan](docs/superpowers/plans/2026-12-19-m1a-code-understanding-foundation.md), the [M1B index-lifecycle plan](docs/superpowers/plans/2026-12-19-m1b-index-lifecycle-and-structure.md), the [M1C optional-LSP plan](docs/superpowers/plans/2026-12-19-m1c-optional-lsp-provider.md), the [M1D search plan](docs/superpowers/plans/2026-12-19-m1d-search-and-embeddings.md) and the [technology review](docs/research/2026-12-19-technology-review.md) for the reasoning and tradeoffs.

## Workspace layout

```text
apps/desktop/src-tauri   Tauri 2 shell, permissions, IPC commands and shutdown handling
agents/browser           Out-of-tree browser recorder injected by the preview proxy
crates/
  code                   File accounting, decoding, UCM assembly and name resolution
  domain                 IDs, Actions, Steps, Stories and source references
  engine                 Engine facade, session and index lifecycle and evidence pipeline
  evidence               OTLP normalization, source maps, action assembly and stories
  gateway                Loopback ingest/receiver gateway and preview proxy
  languages              Provider contract, bundled grammar/text pack, optional LSP module and detection
  launch                 Process supervision and crash-safe session records
  lsp-test-server        Controlled LSP peer for tests and acceptance; never shipped
  search                 UCM chunking, code tokenization, BM25/hybrid/literal/regex retrieval and EmbeddingGemma 2 runtime
  store                  SQLite persistence and project-index snapshots
  ucm                    Universal Code Model graph, merge rules and navigation queries
fixtures/web-sql         Owned reference project: React UI, Node server and SQLite
fixtures/web-generic     Generic browser recorder fixture: input, SPA navigation, WebSocket, XHR, console/unload
fixtures/polyglot-code   Grammar-only TS/Java/Python/YAML/HCL/Markdown acceptance project
fixtures/search-eval     Owned cart/order retrieval-evaluation project and fixed case set
ui                       React/TypeScript index, structure and code-navigation UI
docs                     Design spec, plans and research
.github/workflows        Linux/macOS CI
```

The [UI README](ui/README.md) documents the frontend stack and commands. The [fixture README](fixtures/web-sql/README.md) documents the fixture's server, recorder checks and source-map layout. The [generic browser fixture README](fixtures/web-generic/README.md) documents the input/navigation/WebSocket/XHR/console fixture, its source maps and the recorder scenario driver. The [languages README](crates/languages/README.md) documents the bundled provider pack and the optional LSP module. The [search README](crates/search/README.md) documents chunking, retrieval, the model artifact, evaluation and boundaries; the [retrieval-evaluation README](fixtures/search-eval/README.md) documents the owned case set.

## Code understanding and indexing (M1A + M1B)

The M1A foundation and M1B index lifecycle are implemented, reviewed and tested. M1A provides:

- full project accounting with explicit `parsed`, `indexed-text`, `catalogued`, `excluded` and `error` states, reasons, hashing, decoding, symlink-safe descriptor-relative reads and an include-excluded policy; directory-walk failures are reported as `ProjectFiles.errors`, non-UTF-8 names become synthetic error records, and the Engine data root is passed as an excluded root so it is never listed or served as source;
- 16 bundled tree-sitter language IDs plus a text provider that keeps file facts for decodable files; malformed grammar input is reported as an error state while text facts are retained;
- deterministic UCM assembly with provider/file-hash provenance, symbol-kind-filtered name resolution, import module placeholders and visibly `ucm.unresolved` targets; same-provider call/reference occurrences are grouped into one edge whose `source.sites` attribute preserves every occurrence;
- deterministic navigation queries: outline, definition lookup, references, callers/callees, dependencies/dependents, impact, architecture, neighborhood (including the containing file's imports for symbol targets) and symbol search; and
- the committed [polyglot acceptance fixture](fixtures/polyglot-code/README.md) and a library-only scan test covering TypeScript, Java, Python, YAML, HCL, Markdown and unknown text.

### Background index, watcher and navigation UI (M1B)

- Opening a project returns immediately with the persisted or empty snapshot; indexing runs in the background with progress, cancellation and stage reporting.
- Committed snapshots (project settings, file inventory, provider metadata, UCM nodes and edges, and diagnostics) are persisted transactionally in SQLite together with row-count metadata. Loading uses one read transaction and validates counts and node/file references; pending migrations take an online SQLite backup first. Reopening loads the last committed snapshot before refreshing it.
- Index jobs are guarded by a project epoch, per-job token and commit lock, so a stale or cancelled job cannot overwrite a newer decision. Opening a project, Rebuild, Delete, include-excluded and Cancel take the same commit guard.
- Sessions read a live snapshot handle. Evidence and browser source maps resolve against the latest committed snapshot, so a session started before the first commit resolves later evidence once the index is ready.
- A recursive `notify` watcher debounces bursts at 250 ms, ignores access events, `.git` and Engine data roots, coalesces events while a job is running into one pending refresh, and starts watcher-triggered jobs from the shared extraction cache.
- The Index trigger and dialog show status, file-state and reason counts, provider facts and coverage, scan diagnostics and every accounted file, with rebuild, cancel, delete and include-excluded controls. The Code/Structure tabs provide architecture, file, outline and symbol-context navigation with provider/confidence labels and open-source actions.

### Optional LSP provider (M1C)

M1C adds an optional semantic provider on top of the grammar/text baseline. The implementation is reviewed and tested; its whole-branch review is complete with all Important findings fixed.

- **Explicit opt-in.** Servers are user-installed tools. Engine never downloads, installs, bundles or auto-starts them. Each catalog entry is disabled by default; the user enables it and may override the command in the Index dialog's Language servers section. Settings are global SQLite rows (migration 0004).
- **Known catalog.** TypeScript/JavaScript (`typescript`, `tsx`, `javascript`) with `typescript-language-server --stdio`; Python with `pyright-langserver --stdio`; Java with `jdtls`; Rust with `rust-analyzer`; Go with `gopls`.
- **Safe commands.** Commands are parsed as argv without a shell, resolved from the user's PATH or an absolute path, and rejected if the path or its resolved target lies inside the project root. The child environment additionally removes empty, relative and project-local PATH entries, so `/usr/bin/env`-style launcher shebangs cannot resolve a project-supplied interpreter. Project-supplied commands are never executed.
- **Read-only and scoped.** The client allowlist contains lifecycle, document sync, document/workspace symbols, definition, references, typeDefinition, hover and call hierarchy. It sends no rename, edit, formatting, code-action or execute-command requests and refuses every other server-to-client request except progress/capability registration and workspace-folder queries. Sessions start lazily per project in their own process group with a canonical root/cwd and bounded timeouts, header/message sizes and query counts; shutdown and failure paths kill the group and do not wait unboundedly for reader threads.
- **Lifecycle and fallback.** Opening, rebuilding, disabling, deleting, switching projects or changing settings replaces or stops the manager; failed starts are not retried, while a missing command is rechecked. Missing, crashing, timed-out or disabled servers leave grammar/text facts, indexing and navigation usable with a visible state and reason. Server facts carry `lsp`/`resolved` provenance and provider id/version/file hash; matched grammar facts remain in `ucm.conflicts`.
- **Surface.** The Index dialog lists every catalog entry with status, executable, effective command, reason and enable/command-override controls. The catalog is fixed in this milestone; there is no general server registry, install flow, semantic-token or diagnostic stream, editing, rename, formatting or execute-command capability.
- **Test peer.** `crates/lsp-test-server` is a publish-false controlled peer used by language, engine and provider-contract tests. It speaks Content-Length JSON-RPC and has full, crash, hang, no-references, outside-definition and capability-isolation modes. It is not part of the app.

### Code search and embeddings (M1D)

M1D adds adapter-independent, on-device code search. The implementation is reviewed and tested; the single final whole-branch review's Important findings were fixed.

- **Chunks.** Every committed project snapshot turns UCM symbols, top-level file gaps, SQL, Markdown and unknown-format text into `search_chunks` whose source bodies are capped at 4000 characters with 400-character overlap, carrying stable structural context and the original body; empty files remain searchable via a non-empty path snippet. BM25 and vectors persist in SQLite migration `0005`; deleting a project or replacing an index clears its rows.
- **Retrieval.** Hybrid search fuses FTS5 BM25 and exact cosine vector candidates (weighted RRF, semantic weight 1.0, lexical weight 0.05, grouping by path/symbol). Natural-language questions work in Swedish and English; exact identifiers, quoted strings and regexes have direct top-1 paths. Exact symbol/path/signature boosts remain, while low-information long-query token overlaps are scaled down. BM25 and literal/regex search work with no model, adapter or LSP server.
- **Model.** The selected artifact is the Apache-2.0 quantized text-only EmbeddingGemma 2 ONNX conversion from `onnx-community/embeddinggemma-2-ONNX@daa72c51243991dfcaf9f9137d2c573d8f7790c0` (base `google/embeddinggemma-2@f9972ac22e696a105c482202646979e33e4b5a1e`, which ships no ONNX). Files, byte lengths and SHA-256 hashes are pinned and verified before loading; the runtime truncates 768 to 256 dimensions and normalizes. It is lazy-loaded, uses one ONNX Environment, unloads after 300 seconds idle and runs a coalescing background embedding job. The model is downloaded only after an explicit user action into the data-directory cache, or supplied as a verified local directory; a verified managed cache is adopted after restart without a download; a missing, corrupt, failed or busy model degrades to BM25 with explicit status and warnings. No reranker, AI answer layer, media encoder, fp16 or automatic model update is enabled. The exact-fp32 artifact from the same conversion was evaluated: quantized NDCG@10 0.8981 vs fp32 0.8960 (within the 0.02 selection margin), so quantized remains selected despite fp32's faster warm inference and larger, slower-loading files.
- **Surface.** `search`, `search_status`, `prepare_search_model` and `use_search_model_directory` are exposed over IPC. The keyboard-first overlay opens from the top-bar trigger, `Ctrl/Cmd+K` or `/` outside text fields; it has Hybrid/Literal/Regex modes, autofocus, arrow-key results, Enter-to-open, model setup/local-directory controls, coverage and honest fallback warnings. Results open the Code tab at the path and line.
- **Evaluation.** The owned [search-eval fixture](fixtures/search-eval/README.md) has 27 fixed cases (natural language, multi-hop, exact identifiers, quoted literals, regexes, short keywords and an unknown-format note). Release-build numbers: hybrid NDCG@10 0.8981, BM25-only 0.5057, hybrid p95 78 ms over all hybrid cases, BM25 p95 8 ms, warm query-embedding p95 62.4 ms, cold load 990 ms. Queries are capped at 4096 characters, empty files are searchable, and a verified managed model cache is adopted after restart without a download. The gated test asserts every natural-language primary result in the top 3, exact/literal/regex top 1, short keywords in the top 5, unknown content searchable, hybrid NDCG@10 ≥ 0.80 with no regression against BM25, no stale project results, and warm p95 targets (BM25 ≤ 150 ms, hybrid ≤ 500 ms). The real-model gate requires a verified model directory; the model-less baseline runs in normal CI.
- **Boundaries.** The evaluation is an owned, small synthetic fixture with a fixed case set; results should not be generalized beyond it. Real language-server compatibility is still tested only through the controlled peer. The model download path is exercised by test servers and local directories, not a live network in automated gates. Search is 0.1 text-only semantic search with exact vector scan and a fixed default embedder.

M1D is complete and reviewed. M2-M5 remain as designed.

Current code-understanding and indexing boundaries are recorded so they do not become silent omissions:

- Grammar lowering uses one shared AST traversal with per-language rules; tree-sitter query packs, deeper Rust/Go containment and richer SQL/CSS/HTML structure remain follow-up provider work (see the [languages README](crates/languages/README.md)).
- Call/reference resolution is a deterministic name heuristic filtered by symbol kind; ambiguous or missing targets stay unresolved and are never upgraded by grammar. Optional LSP facts supplement this when a server is enabled and healthy.
- The decoder is intentionally permissive (replacement for invalid bytes), so the `DecodeError` state is reserved rather than emitted; per-file read and provider failures (including provider panics) are reported. VCS ignore handling uses repository/ancestor rules and built-in vendor defaults; user-global gitignore is not consulted.
- Architecture is a top-level path-segment/language summary, not a semantic package graph. UCM semantic nodes cover parsed/indexed text; excluded, catalogued and unreadable files remain inventory records (plus any `ProjectFiles.errors` diagnostics). Provider capabilities and versions are at provider/pack granularity rather than per language or per grammar crate.
- The provider-extraction cache is in memory only. It is owned by the active Engine, reused for watcher and pending refreshes, and discarded on Engine restart and on explicit open, rebuild and include-excluded jobs. There is no on-disk provider-extraction cache.
- Delete clears the persisted index and stops the watcher. Automatic refresh remains stopped until an explicit rebuild or reopening the project. Watcher startup failures are reported in Index status but do not block manual rebuild.
- M1B persists one active project snapshot at a time; there is no cross-project navigation, index history, versioning or export.
- Evidence that arrives before the first successful index commit is not retroactively relinked; later evidence uses the latest committed snapshot. The manual walkthrough waits for Index ready before starting a session.
- The Code view remains a read-only, line-numbered plain-text viewer with line highlighting. Syntax highlighting and an embedded preview are not implemented. The M1D search overlay is implemented; it opens results directly in the Code tab. Optional LSP and M1D chunks/embeddings are implemented.

## Prerequisites

- Rust with `rustup`. The repository pins **Rust 1.100.1** in `rust-toolchain.toml` and needs `rustfmt` and `clippy`.
- **Node.js 24 or newer** and npm. CI runs Node 24.
- **Playwright Chromium** for the fixture browser tests: `(cd fixtures/web-sql && npx playwright install chromium)`.
- A graphical session for the Tauri window. The automated Rust and UI tests do not need a display.
- Optional language servers are user-installed tools; no real server is required for the baseline or tests. The controlled test peer is built from this repository.

Linux also needs the Tauri 2 webview and build prerequisites. On Debian/Ubuntu:

```sh
sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev \
  librsvg2-dev libxdo-dev libssl-dev pkg-config patchelf
```

On Arch/CachyOS, install `webkit2gtk-4.1`, `gtk3`, `librsvg`, `pkgconf`, `patchelf` and the base development toolchain (`base-devel`). The app has no tray yet, so no AppIndicator package is required. Check the webview with:

```sh
pkg-config --modversion webkit2gtk-4.1
```

macOS uses the system WebKit and needs the Xcode command-line tools. macOS signing and notarization remain external release dependencies.

## Install and build

Run these from the repository root:

```sh
npm ci --prefix ui
npm ci --prefix fixtures/web-sql
npm --prefix fixtures/web-sql run build
(cd fixtures/web-sql && npx playwright install chromium)
npm --prefix ui run build
```

The last command matters before any Cargo command that builds `engine-desktop`: the Tauri crate embeds `ui/dist` at compile time. If you edit the UI, rebuild it before rebuilding the desktop crate.

The fixture build produces `fixtures/web-sql/dist`, including the source maps used to map the browser's `fetch` call to `web/src/App.tsx`. Both `node_modules` and `dist` are ignored.

## Tests and checks

After the install/build steps:

```sh
cargo build -p engine-lsp-test-server
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo check -p engine-desktop

npm --prefix ui test -- --run
npm --prefix ui run lint
npm --prefix fixtures/web-sql run test:e2e
```

`cargo test --workspace` includes the Rust unit tests, the desktop command tests, the grammar-only polyglot acceptance test, the M1B index lifecycle acceptance test (`crates/engine/tests/index_lifecycle.rs`) and the fixture end-to-end test that drives a real browser click through the browser recorder, preview proxy, OTLP ingest, assembler and store. The lifecycle test copies the polyglot fixture, adds malformed, catalogued and excluded files, and verifies background indexing, watched refresh, delete, rebuild and reopen persistence. The end-to-end test requires the fixture to be built and Playwright Chromium to be installed; the polyglot scan and index-lifecycle acceptance tests need neither a browser nor a running project. The separate fixture e2e command runs the fixture's standalone browser test. The M1B final review added regression tests for commit serialization, snapshot integrity and migration backups, live session snapshot resolution, watcher pending/error recovery, JSON DTO field contracts and UI focus/accessibility. The M1C suite builds the controlled peer first and adds `crates/languages/tests/provider_contract.rs` and `crates/engine/tests/lsp_lifecycle.rs`: provenance/conflict merging, read-only method checks, enable/disable/delete/rebuild, missing and crashing fallback with grammar and text navigation, settings persistence, project-switch shutdown and watcher reuse. The peer is test-only. M1C's final whole-branch review is complete and all Important findings were fixed.

The M1D suite adds search tokenizer/chunk/retrieval/model/asset tests, store migration/FTS/vector tests, Engine lexical/hybrid/model-lifecycle tests, the model-less BM25 retrieval evaluation and the gated real-model quality/performance evaluation. The 27-case fixture, thresholds, model artifacts, ranking measurements and accepted limitations are documented in the [search README](crates/search/README.md). The model-less baseline always runs; the real-model gate is opt-in and requires a verified local directory:

```sh
ENGINE_EMBEDDING_MODEL_DIR=/path/to/embeddinggemma-2 \
  cargo test --release -p engine --test search_eval --test search_eval_embedding -- --nocapture
```

Run the desktop UI with the native window:

```sh
npm --prefix ui run build
cargo run -p engine-desktop
```

The Tauri app stores its Engine data under the platform application data directory, for example `~/.local/share/dev.engine.desktop` on Linux or `~/Library/Application Support/dev.engine.desktop` on macOS.

### Manual M0 + M1D walkthrough

1. In the Engine window, enter the absolute path to `fixtures/web-sql` and choose **Open project**. The summary starts at zero while indexing runs in the background. Wait for the top-bar trigger to read **Index ready**, then open **Index** to inspect the file states, reasons, providers, diagnostics and every accounted file.
2. Choose **Search project**, press `Ctrl/Cmd+K`, or press `/` outside a text field. Try a natural-language question in Swedish or English, an identifier in Literal mode, or a `/regex/` in Regex mode. Results open the Code tab at the matching path and line. A missing model keeps BM25/literal/regex search available and offers download, retry and a local-directory path.
3. Switch to the **Structure** tab, select a file, then a symbol, and inspect its definitions, callers, callees and impact with provider/confidence labels. Choose **Open source** to read and highlight its line in the **Code** tab.
4. Leave the program as `node`, the arguments as `server.mjs`, and choose a free port (the default is `8787`). Choose **Start**.
5. Choose **Open in browser** in the Preview pane and click **Load order** on the fixture page. Keep the page open for about a second so the recorder's 700 ms idle timer can close the Action.
6. Back in Engine, the Action and its UI, network, backend and data steps should appear. Select a step to read and highlight its source in the code pane.
7. Choose **Stop**, or close the window. Both stop the active session; crash leftovers are cleaned up on the next Engine start.

The preview is opened in the system browser in M0. There is no embedded iframe yet. The minimal dark UI frame now includes the Index dialog, the keyboard-first search overlay and a keyboard-operable Code/Structure tablist; the full keyboard keymap and final visual design belong to M5. The Code viewer is plain text with line highlighting, not syntax highlighting.

## Known follow-ups from the M0 review

M0 deliberately stops short of a few requirements that belong to the full 0.1 product. They are tracked here so they do not disappear while the later milestones are built:

- The gateway binds loopback and authenticates ingestion and browser events with per-session tokens, but Host/Origin validation and deny-by-default CORS from spec §11.3 are not implemented yet. Add them with the M2/M3 gateway hardening.
- A browser `ActionEnded` that arrives before its `ActionStarted` is ignored by the M0 assembler (the recorder normally posts start roughly 700 ms before end). Out-of-order end reconciliation belongs to the evidence/agent hardening milestone.
- There is no single-instance/session-ownership lock. A second Engine process using the same data directory can treat a verified live session from the first instance as stale; session ownership moves into the M2 lifecycle work.
- Initialization failures are returned from Tauri setup with the data-directory path and cause; Tauri reports them as a startup failure, not a native error dialog. A dedicated error surface is later UI work.

## CI

`.github/workflows/ci.yml` runs a Linux/macOS matrix. It installs Node 24 and Rust, the Linux Tauri dependencies, Playwright Chromium, builds both frontend assets, and runs the same Rust, UI and fixture checks listed above. Dependency installation is the only networked setup; the tests themselves use loopback/local resources. Local verification was performed on Linux. The macOS job is part of the CI matrix but was not executed in this development environment; signing and notarization remain external release dependencies.

## Troubleshooting

- **`pkg-config` cannot find `webkit2gtk-4.1`.** Install the Tauri Linux prerequisites above and confirm `pkg-config --modversion webkit2gtk-4.1` succeeds. This is the most common first-build failure on a fresh Linux machine.
- **`engine-desktop` has no frontend assets / `ui/dist` is missing.** Run `npm --prefix ui run build` before Cargo. Tauri embeds the asset directory; `cargo check` without it is expected to fail.
- **Playwright cannot launch Chromium.** Run `(cd fixtures/web-sql && npx playwright install chromium)`. On Linux, `npx playwright install --with-deps chromium` also installs the browser's system libraries.
- **The fixture test panics about missing source maps.** Rebuild the fixture with `npm --prefix fixtures/web-sql run build` and confirm the emitted `dist/assets/*.js.map` exists. The e2e failure message points at the fixture README and prints the Story steps; keep the path-safety checks intact and fix the fixture's source-map layout if it is wrong.
- **An Action is still `Running` after a click.** The recorder ends an Action after network activity settles and 700 ms pass with no activity. Closing the browser page before that timer fires leaves the Action running; keep the page open briefly.
- **A previous session stayed behind after a crash.** Engine removes stale session records on the next start. The session record files live under the application data directory's `sessions/` folder.
