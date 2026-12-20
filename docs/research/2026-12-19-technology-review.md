# Engine — online technology review

**Date:** 2026-12-19  
**Purpose:** Survey current standards, open-source tools and Hugging Face models that could make Engine materially better, and identify ideas not yet in the design. This report is the research basis for revision 2 of the [design specification](../superpowers/specs/2026-12-19-universal-engine-design.md).

Every source below was checked on 2026-12-19. External benchmark numbers are reported by their publishers unless stated otherwise and are not re-run on Engine's fixtures; Engine's own M1D retrieval evaluation is an in-repo, owned fixture and is reported in the M1D implementation note below.

## Implementation note (M1C, 2026-12-19)

M1C implemented the LSP recommendation as a deliberately narrow, read-only provider rather than a general language-server host. The implementation uses `lsp-types` 0.97 with Content-Length JSON-RPC over stdio, a fixed five-server catalog (TypeScript/JavaScript, Python, Java, Rust and Go), explicit enable/command overrides stored in SQLite, and no download, installation or bundling path. It never starts a repository-supplied executable. The client allowlist covers symbols, definitions, references, type definitions, hover and call hierarchy; rename, formatting, code actions, execute-command and apply-edit requests are excluded, and unexpected server-to-client requests are refused. Sessions are lazy, per-project, canonical-root scoped and bounded. LSP facts carry provider/file provenance and merge above matched grammar facts, retaining the grammar facts as conflicts; disabled, missing, crashing, timed-out or protocol-failing servers leave the grammar/text baseline usable.

The controlled Rust test peer (`crates/lsp-test-server`, not shipped) exercises the contract; no real language server is a test dependency. This settles the 0.1 scope: the LSP feature validates the provider boundary and UCM merge path, not compiler-grade coverage or a server marketplace. SCIP/LSIF, server provisioning, semantic tokens, diagnostics and broader server compatibility remain future work, as the review recommended. The final whole-branch review for M1C is complete and all Important findings were fixed.

## Implementation note (M1D, 2026-12-19)

M1D implemented the code-search recommendation as an adapter-independent text-only path: UCM-derived chunks (4000-character cap, 400-character overlap, structural context plus original body), SQLite FTS5 BM25, exact-cosine vectors, weighted RRF fusion, literal and regex modes, and a lazy CPU EmbeddingGemma 2 runtime behind the `Embedder` boundary. The selected artifact is the Apache-2.0 quantized ONNX conversion from `onnx-community/embeddinggemma-2-ONNX@daa72c51243991dfcaf9f9137d2c573d8f7790c0`; the official `google/embeddinggemma-2@f9972ac22e696a105c482202646979e33e4b5a1e` checkpoint ships safetensors, so Engine records both the base and conversion revisions and verifies every file's size and SHA-256 before loading. It truncates 768-d to 256-d, normalizes, never uses fp16, and loads no vision/audio encoders.

The owned 27-case evaluation (Swedish/English natural language, multi-hop, exact identifiers, quoted literals, regexes, short keywords and unknown-format content) confirmed the review's main points. Release-build results with the quantized artifact: hybrid NDCG@10 **0.8981**, BM25-only **0.5057**, hybrid warm p95 **78 ms** over all hybrid cases, BM25 p95 **8 ms**, warm query-embedding p95 **62.4 ms**, cold load **990 ms**. The fp32 artifact from the same conversion scored **0.8960** NDCG@10, within the plan's 0.02 margin, so quantized stays selected; fp32 was faster warm (32 ms hybrid p95, 26.0 ms query embedding) but 3.2× larger and slower to cold-load (1523 ms). Exact/literal/regex cases returned their primary result at rank 1, short keywords stayed non-empty in the top 5, and unknown-format content was searchable. This validates the review's "exact keyword search is the missing half" and the short-keyword concern on a small owned fixture, not a general code-retrieval benchmark.

The evaluation changed the ranking design slightly: semantic priority for natural-language queries (RRF k=60, semantic weight 1.0, lexical weight 0.05), non-positive lexical candidates excluded, long-query token-overlap boosts scaled down steeply, while exact symbol/path/signature equality boosts remain. No reranker is enabled (the CoREB caution still stands); no AI answer layer, media encoders, fp16, approximate vector index or automatic model update is enabled. Model acquisition and the UI overlay are described in the [search README](../../crates/search/README.md) and [UI README](../../ui/README.md). Limitations: synthetic owned fixture, one model and prompt, exact vector scan, and no real language-server compatibility test in this milestone. M1D's single final whole-branch review found four Important issues (managed-cache adoption after restart, empty-file searchability, a bounded query limit, opt-in gating of all real-model tests); all were fixed and verified, and no second review was run.

## Implementation note (M2, 2026-12-19)

M2 implemented the run-system and preview recommendation as stack-independent machinery. `crates/launch` now detects evidence-backed candidates from package scripts, README commands/ports, Kiri Compose (only with the Docker-compatible Kiri CLI; Docker is never selected), Makefile and Dockerfile without executing them; validates a serializable DAG; fingerprints executable fields only; requires explicit first-run confirmation; and records candidate evidence (commands and most ports/readiness checks have file/line evidence; Compose/default ports can use file-level evidence). A multi-node supervisor starts each node in its own process group, allocates preferred or ephemeral ports, waits on TCP/HTTP/log/process readiness with bounds, keeps 200-line log rings, stops in reverse dependency order, isolates crashes to dependents and supports single-node restart. Per-node session records and a data-directory lock make Engine cleanup verify the session marker and pid/pgid/start time before signalling; pre-existing Compose services are never stopped, Compose ownership covers the complete service inventory and survives restart, and a live unverified record is retained rather than deleted. Engine adds saved-plan persistence, session history, a capability DTO with honest unavailable/not-configured states, changed-detection diffs with renewed confirmation, prep logs and failure tails, terminal Stop with a 600 s bound, Command/Process Actions with separate argv (no shell), and deterministic origin-bound trace propagation through a preview URL prefix. The M2 final whole-branch review found seven Important findings (stale first-open detection, missing changed-detection diff/reconfirmation, lost failure tails/prep logs, Compose ownership/restart/fixed-port gaps, terminal stop/timeout, cwd-dependent cleanup, and cross-origin redirect trace leakage) and all were fixed and verified; no second review was run.

The preview is a loopback all-method and WebSocket proxy with Host/Origin/CORS enforcement, token stripping, HMR forwarding, HTML recorder injection with visible status, an embedded sandboxed iframe and a loopback-only Tauri CSP with no remote IPC access; external browser fallback remains. M2 intentionally does not adopt OTel JS user-action capture, OTLP protobuf/gRPC, browser agent auto-instrumentation or WebDriver BiDi; the recorder stays Engine-injected and OTLP JSON/HTTP stays the ingest format. The web-sql fixture is detected with evidence, confirmed once, started via `start_plan` with a supervisor-allocated `PORT`, and driven through its complete browser Story; the generic fixture exercises input grouping, SPA navigation, WebSocket, XHR, console/window errors and unload. No runtime adapter, AI provider, interactive PTY or non-WebSocket response streaming is claimed. The M2 final whole-branch review is complete with all Important findings fixed; the implementation, tests and accepted limits are documented in the [launch README](../../crates/launch/README.md), [UI README](../../ui/README.md) and plan.

## Short version

1. **Keep EmbeddingGemma 2 as the default.** It remains an unusually good fit: Apache 2.0, a 270M text backbone (740M with vision/audio), 100+ languages, 8K context, and a large gain on code retrieval over v1. Its multimodal encoders leave room for indexing diagrams/screenshots later.
2. **New code-specialized models are worth evaluating, not replacing.** `papr-embed-code-1` (0.6B/4B, Apache 2.0) and `SPLADE-Code` (learned sparse retrieval) are candidates for an optional high-quality mode. They are larger/different tradeoffs and need local evaluation.
3. **Reranking is not a free win for code.** CoREB reports that off-the-shelf rerankers consistently hurt code retrieval, and Qwen3-Reranker-0.6B's reported MTEB-Code result is below its own 0.6B bi-encoder. Add an off-by-default rerank hook and let code-specific rerankers prove themselves. Do not ship a generic reranker by default.
4. **Exact/literal/regex search is the missing half of search.** CoREB also finds that short keyword queries collapse dense-model retrieval. A fast exact path (identifiers, quoted strings, regex) must be first-class alongside hybrid retrieval. Adopted in revision 2.
5. **The biggest "any stack" runtime upgrade is OpenTelemetry's eBPF wave.** OBI 1.0 covers Java, .NET, Go, Python, Ruby, Node.js, C/C++ and Rust with zero code changes on Linux (privileged); OpenTelemetry Profiles reached public alpha in 2026 and adds sampled line-level profiles across runtimes. Neither belongs in 0.1 (privileges/Linux only, and Profiles is alpha), but they are the right future channels.
6. **MCP is the missing ecosystem surface.** Exposing read-only UCM navigation/search and recorded flows to Cursor/Claude Code/Codex-class tools via the Model Context Protocol is high-value. Adopted as the top post-0.1 integration, using the current spec.
7. **Small platform updates:** shadcn/ui switched its default from Radix to **Base UI** in July 2026; Tauri is at 2.13 (Dec 2026); OpenTelemetry JS SDK 3.0 and its (experimental) browser user-action instrumentation are available. WebDriver BiDi is a working draft with network interception for future external-browser capture.
8. **Feature ideas not in the original spec:** runtime coverage/impact overlays on the UCM, natural-language search over recorded flows, guided walkthroughs/shareable tours, action screenshots, and run-environment detection from devcontainers/Nix/mise. These are recorded as future candidates.

## 1. Adopted into revision 2 of the spec

- **Exact/literal/regex search** is a first-class mode next to BM25 + embeddings; short keyword queries are added to the evaluation set and acceptance criteria. Reason: CoREB's short-keyword and reranking findings.
- **A provider boundary for embeddings**, with EmbeddingGemma 2 as the default, plus an **off-by-default rerank hook** that requires measured gains. Reason: candidates exist but need local evaluation; rerankers are not automatically helpful for code.
- **shadcn/ui with Base UI primitives** as the default (Radix remains selectable). Reason: current shadcn default since July 2026.
- **Future capture roadmap:** OpenTelemetry eBPF Instrumentation, Profiles/JFR sampling, WebDriver BiDi external-browser capture. Reason: universal coverage without per-runtime adapters, with privilege/alpha constraints noted.
- **Future agent integration:** a read-only MCP server is the highest-priority post-0.1 integration. Reason: current MCP specification is stable and stateless, and adjacent tools already expose code graphs through MCP.
- **Future product features recorded:** runtime coverage/impact overlays, flow search, guided walkthroughs, and extra run-environment detection. Reason: they reuse the UCM and evidence layers already planned.
- **Tauri current stable version noted** (2.13 at the time of revision); Base UI and Tauri references updated.

## 2. Code search and code-specialized models (Hugging Face)

### 2.1 EmbeddingGemma 2 remains the default

The [model card](https://huggingface.co/google/embeddinggemma-2) and [Google's guide](https://developers.googleblog.com/embeddinggemma-2-the-developer-guide/) describe a 740M-parameter multimodal model with a 270M text/code backbone (text-only deployment), 8K context, 100+ languages, 768-dimensional embeddings with Matryoshka truncation to 256/128, task-prefix control, and Apache 2.0 licensing. Google reports MTEB (code, v1) rising from 68.76 (v1) to **78.68**, and native support for images/audio/video. The "text-only" configuration is exactly what Engine indexes first, and the optional vision/audio encoders are a credible future route for diagrams, screenshots and recordings.

Important operational constraints from the card remain in the spec: use bf16/fp32 (not fp16), use the documented code-retrieval prompt format, normalize after truncation, and verify any quantized artifact against retrieval results.

### 2.2 Specialized models worth evaluating (do not replace the default yet)

- **[papr-embed-code-1-4b](https://huggingface.co/papr-ai/papr-embed-code-1-4b)** (and 0.6B variant): open weights under Apache 2.0, based on Qwen3-Embedding and further trained for code retrieval; text-only. The [release post](https://www.papr.ai/blog/introducing-papr-embed-schema-native) describes 4B and 0.6B retrieval models. A third-party [MTEB(Code) audit](https://github.com/webtile-oss/focus/blob/0f881618b73ed60499eb4132f086eef3cec8a19e/embed/AUDIT-RUN3.md#3) pulled 2026-12-11 ranked the 4B variant at 81.13 (mean), above EmbeddingGemma 2's reported 78.68. Different harness/date; treat as a candidate, not a verdict. Cost: 4B parameters and no multimodal encoders.
- **[SPLADE-Code](https://huggingface.co/naver/splade-code-06B)** (0.6B, plus 8B sibling): learned sparse retrieval specialized for code; the authors report it as the top MTEB model under 1B at release (75.4 on MTEB Code; 8B reaches ~79.0). Sparse models can complement BM25 and dense retrieval but add another pipeline and index format. The paper is [On the Challenges and Opportunities of Learned Sparse Retrieval for Code](https://export.arxiv.org/abs/2603.22008).
- **Larger general embedders** (e.g. Nemotron 3.5 Embed/Rerank, 1B/8B, released late 2026) appear in the current open-model landscape; they are of interest mainly as optional high-quality profiles for capable machines ([paper](https://arxiv.org/abs/2612.02850)).
- **CodeRankEmbed / CodeRankLLM**: CodeRankLLM is a 7B listwise code reranker ([HF](https://huggingface.co/nomic-ai/CodeRankLLM), MIT), paired with the smaller CodeRankEmbed retriever. It is a research-grade, GPU-heavy reranker — not a default for a laptop app.

**Recommendation:** make embedding/retrieval providers pluggable, keep EmbeddingGemma 2 as the bundled default, and evaluate specialized models on Engine's fixtures plus a short-keyword/literal set. Prefer the 0.6B-class models for CPU; treat 4B-8B as optional power modes. Don't change the product's default based on third-party leaderboards alone.

### 2.3 Reranking is not a free win for code

- The [CoREB benchmark](https://huggingface.co/datasets/hq-bench/coreb) and its [paper](https://arxiv.org/abs/2605.04615) report that **off-the-shelf rerankers consistently hurt code retrieval** across its tasks; they also found that **short keyword queries** — the closest format to real developer search — collapse every tested model to near-zero nDCG@10, and that code-specialized embeddings dominate code-to-code retrieval. This is the strongest argument for both a direct literal/keyword path and a code-specific reranker evaluation.
- A [published Qwen3-Reranker benchmark summary](https://raw.githubusercontent.com/tangledgroup/tangled-skills/main/misc/qwen3-reranker-1-0-0/reference/02-benchmark-results.md) (third-party, archived) reports MTEB-Code scores of **73.42 for Qwen3-Reranker-0.6B** vs **75.41 for its Qwen3-Embedding-0.6B bi-encoder**, while the 4B/8B rerankers reach ~81.2. A 0.6B cross-encoder is therefore not a clear CPU-friendly upgrade; a 4B+ model is heavy for default client-side search. The [Qwen3-Reranker-0.6B model card](https://huggingface.co/Qwen/Qwen3-Reranker-0.6B) confirms the 0.6B/32K profile.
- Code-specific rerankers (e.g. the CoREB reranker released 2026-05) may do better than general-purpose ones, but must be measured.

**Recommendation:** no default reranker in 0.1; define the hook and measure. If enabled, prefer a code-specific reranker that shows gains on short-keyword and multi-hop queries, without erasing BM25/literal paths.

### 2.4 Exact keyword search is the missing half

The CoREB finding is directly actionable: a developer typing `InvoiceRepository`, `create_order`, a quoted string or a regexp must get exact results instantly, regardless of dense retrieval quality. Revision 2 adds a direct literal/regexp path over the same index (respecting ignore rules) as a first-class search mode, plus short-keyword cases in the acceptance and retrieval evaluation sets. This is cheap engineering and high product value.

## 3. Code understanding and agent integration

- **Codebase-Memory** ([arXiv 2603.27277](https://arxiv.org/abs/2603.27277)) builds a persistent tree-sitter-based knowledge graph exposed through MCP. On 31 repositories it reports 83% answer quality vs 92% for a file-exploration agent, at ~10x fewer tokens and 2.1x fewer tool calls. It validates the UCM/graph direction while showing the ceiling: a graph alone is not a complete substitute for exploration in every task. Engine's combined UCM + runtime evidence + hybrid search is aimed at more than a graph-only tool.
- **LSP** is already adopted as the optional semantic provider. **SCIP** has moved its canonical indexers into the [scip-code](https://github.com/sourcegraph/scip) organization; SCIP/LSIF remain good future standard-index providers. No new core design is required.
- **MCP**: the latest specification is [2026-07-28](https://modelcontextprotocol.org/specification/2026-07-28/changelog). It is now stateless at the protocol/transport level (no `initialize` handshake or session header; `server/discover`; explicit server-minted handles; `subscriptions/listen`), which simplifies exposing a local server. A read-only Engine MCP surface — search, definition/references, callers, UCM navigation, list/get Actions and Stories — would let existing AI coding tools query the live evidence. Security: loopback/stdio, explicit enablement, read-only tools, redaction, no shell/run commands.
- Adjacent tools already combine language servers and MCP (for example, orchestration layers that expose LSP capabilities as MCP tools). This is a real integration pattern, not speculative.

## 4. Runtime capture of "everything"

### 4.1 OpenTelemetry eBPF Instrumentation (OBI)

[OBI](https://opentelemetry.io/docs/zero-code/obi/) reached v1.0.0 in 2026 (OpenTelemetry blog). The docs describe wide language support: **Java (JDK 8+), .NET, Go, Python, Ruby, Node.js, C, C++ and Rust** — zero code changes, protocol-level telemetry. That is the closest existing answer to "capture any stack without writing an adapter."

Constraints:
- Linux + eBPF; requires elevated privileges or approved capabilities (see [OBI security](https://opentelemetry.io/docs/zero-code/obi/security/)) — a developer tool should make this an explicit, optional helper, never a silent requirement.
- It provides network/protocol-level spans, not method-level source flow; language adapters still add depth.
- It cannot cover macOS.

**Recommendation:** evaluate as an optional Linux capture provider after 0.1. It would substantially widen baseline coverage without replacing runtime adapters or OTel/OTLP ingestion.

### 4.2 OpenTelemetry Profiles, JFR and sampled line data

[OpenTelemetry Profiles entered public alpha](https://opentelemetry.io/blog/2026/profiles-alpha/) on 2026-03-26. The signal standardizes profiling data (OTLP Profiles, pprof conversion), and the reference eBPF profiler runs as an OTel Collector component. Reported support includes Go, Node.js (V8), Ruby, .NET 9/10, initial BEAM, automatic Go symbolization and ARM64 support; async-profiler is adding OTel Profiles output. Profiles can carry trace/span IDs for cross-signal correlation.

Constraints: alpha not recommended for critical production; Linux/eBPF with privileges for whole-system profiling; Java support goes through other profilers (JFR/async-profiler) and needs verification; samples are statistical, not exact execution. This would nevertheless add a powerful "where was time actually spent, at line level" layer for all workflows.

**Recommendation:** track Profiles; add sampled-line evidence later (with provenance `sampled`), and consider JFR/async-profiler in the JVM adapter before depending on the eBPF profiler. It must never be presented as exact statement coverage.

### 4.3 WebDriver BiDi

The [W3C WebDriver BiDi working draft (2026-11-12)](https://www.w3.org/TR/2026/WD-webdriver-bidi-20261112/) defines network interception and other browser-automation capabilities across implementations. For Engine beyond the embedded preview, BiDi is a more standard foundation than a custom extension; useful for capturing flows when a developer uses the app in their own browser.

**Recommendation:** target BiDi for future external-browser capture; keep the preview recorder for 0.1.

## 5. Browser instrumentation

- [OpenTelemetry JS SDK 3.0](https://opentelemetry.io/blog/2026/otel-js-sdk-3-0/) is current. The experimental [`@opentelemetry/browser-instrumentation`](https://www.npmjs.com/package/@opentelemetry/browser-instrumentation) package includes web instrumentations and experimental **User Action** click capture.
- The stable OpenTelemetry JS SDK/propagation layers are a good foundation for standard network/context capture; the engine recorder still owns Action semantics, DOM trigger grouping, source maps, React/framework metadata and the engine transport. Official user-action instrumentation remains experimental; evaluate rather than depend on it.
- This is a recommended implementation direction for the full browser recorder (M2), not a requirement that the M0 minimal recorder must already use OTel JS.

## 6. UI, platform and packaging updates

- **shadcn/ui**: [Base UI became the default in July 2026](https://ui.shadcn.com/docs/changelog/2026-07-base-ui-default); Radix remains fully supported/selectable. Revision 2 switches the UI foundation to Base UI by default, preserving accessibility and shadcn's vendored-component model.
- **Tauri**: current stable is **2.13** (released 2026-12-07). No architectural change; pin current stable 2.x and follow its Linux/Wayland and plugin updates.
- **Tailwind CSS v4 / React 19** are current; no change required.
- **Base UI** is the current default primitive library; shadcn components remain vendored source.

## 7. Product ideas not in the original spec

These reuse the UCM/evidence layers, so they are cheap relative to new infrastructure:

- **Runtime coverage/impact overlay:** paint the UCM with symbols/lines observed in recorded flows. Answers "what actually runs here?", "what is dead/unexercised?", and "what might break if I change this?" without a separate coverage setup.
- **Flow search:** natural-language search over recorded Actions/Steps ("show me a flow that calls payments and fails"), using the same local retrieval stack and optional AI answer.
- **Guided walkthroughs / shareable tours:** a curated sequence of Actions, code references and annotations for onboarding. The spec lists team sharing as outside 0.1; this is a natural future direction.
- **Action screenshots:** capture what the user saw at the click (iframe/browser screenshot) and attach it to the Action history. WebDriver BiDi helps for external browsers; the embedded preview can use WebView capture APIs.
- **Run-environment detection from devcontainers, Nix flakes and mise/asdf:** expand "any project can start" beyond manifests/Compose/README. It may also help reproducible setups on Linux and macOS.
- **WASM (Component Model/WASI) adapter packages** for future third-party adapters: better sandboxing/portability than native plugins. Not needed in 0.1; worth keeping in mind for the adapter distribution design.

## 8. Deliberately not adopted now (and why)

- **Replacing EmbeddingGemma 2 with a larger code model by default:** 4B/7B costs and text-only tradeoffs; keep as optional after local evaluation.
- **Default reranker:** reported code-retrieval regressions from generic rerankers; only evaluation-gated.
- **eBPF/OBI, Profiles, JFR as 0.1 requirements:** privileges, Linux-only, alpha status; use as future channels.
- **MCP in 0.1:** high value but new surface and security scope; top post-0.1 priority.
- **WebDriver BiDi in 0.1:** standard basis for later external-browser capture; 0.1 remains preview-only.
- **SCIP/LSIF as 0.1 requirements:** future optional providers; LSP + grammar/text already give broad coverage.
- **Zoekt-scale search infrastructure:** a single local repo is well served by FTS5 + ripgrep-style literal search + vectors; multiple-repo search can revisit indexing options.
- **New local chat model bundling:** the provider abstraction already lets users point at local runtimes.
- **OTel JS experimental user-action capture as the Action source:** keep Action semantics engine-owned while adopting stable OTel pieces.

## 9. Suggested order after 0.1

1. **MCP server** (read-only UCM/search/Actions/Story) — biggest leverage for AI-coding workflows; use MCP 2026-07-28.
2. **Runtime coverage/impact overlay + flow search** — makes all recorded evidence reusable beyond one live session.
3. **Universal capture experiments**: OBI on Linux (opt-in privilege) and JFR/OTel Profiles sampling; pick one based on measured value.
4. **Code-specialized embedder / reranker evaluation** on Engine's own fixtures (including short-keyword and multi-hop sets), optional profiles.
5. **External-browser capture via WebDriver BiDi**; **devcontainer/Nix/mise run-plan detection**; **action screenshots/guided tours** as demand allows.

## 10. Sources

- [EmbeddingGemma 2 model card](https://huggingface.co/google/embeddinggemma-2), [Google developer guide](https://developers.googleblog.com/embeddinggemma-2-the-developer-guide/), [technical report](https://arxiv.org/abs/2610.37364)
- [CoREB code embedding/reranking benchmark](https://huggingface.co/datasets/hq-bench/coreb), [paper](https://arxiv.org/abs/2605.04615)
- [papr-embed-code-1-4b](https://huggingface.co/papr-ai/papr-embed-code-1-4b), [papr blog](https://www.papr.ai/blog/introducing-papr-embed-schema-native)
- [SPLADE-Code-06B](https://huggingface.co/naver/splade-code-06B), [SPLADE-Code 8B](https://huggingface.co/naver/splade-code-8B), [paper](https://export.arxiv.org/abs/2603.22008)
- [CodeRankLLM](https://huggingface.co/nomic-ai/CodeRankLLM), [Qwen3-Reranker-0.6B](https://huggingface.co/Qwen/Qwen3-Reranker-0.6B), [Qwen3 reranker benchmark summary (third-party)](https://raw.githubusercontent.com/tangledgroup/tangled-skills/main/misc/qwen3-reranker-1-0-0/reference/02-benchmark-results.md)
- [Codebase-Memory paper](https://arxiv.org/abs/2603.27277), [SCIP](https://github.com/sourcegraph/scip)
- [OBI docs](https://opentelemetry.io/docs/zero-code/obi/), [OBI security/permissions](https://opentelemetry.io/docs/zero-code/obi/security/), [OBI 1.0 release](https://opentelemetry.io/blog/2026/obi-v1-release/)
- [OpenTelemetry Profiles public alpha](https://opentelemetry.io/blog/2026/profiles-alpha/), [OpenTelemetry JS SDK 3.0](https://opentelemetry.io/blog/2026/otel-js-sdk-3-0/), [browser instrumentations](https://www.npmjs.com/package/@opentelemetry/browser-instrumentation)
- [Model Context Protocol specification 2026-07-28](https://modelcontextprotocol.org/specification/2026-07-28/changelog)
- [WebDriver BiDi working draft 2026-11-12](https://www.w3.org/TR/2026/WD-webdriver-bidi-20261112/)
- [shadcn/ui: Base UI as the default (July 2026)](https://ui.shadcn.com/docs/changelog/2026-07-base-ui-default), [Base UI](https://base-ui.com/)
- [Tauri blog](https://v2.tauri.app/blog/) — 2.13 announcement dated 2026-12-07.

## M3 implementation note (2026-12-19)

M3 is implemented on the reference stack. The OpenTelemetry Java agent 2.34.0 (pinned SHA-256, downloaded only by the prepare/build script) and a thin Engine extension supply method spans, source/frames/errors and the agent hello; the JVM adapter is optional and fail-open, Spring enrichment is a separate removable adapter, and the React layer is a static script plus an inferred unique-symbol mapper. The Engine captures values only after per-session opt-in and applies the deterministic redactor at its boundary; payloads are content-addressed and bounded. External HTTP Steps use the observed host, with loopback app-internal calls remaining Network. On the jvm-plain reference fixture the extension measured +48 ms startup over the OTel agent and +0.37 ms per request (about +13%), within the recorded 250 ms/20% extension budget; these are fixture-specific measurements and should be re-run on release hardware. The M3 final Alibaba open-code-review gate was run once with the user-supplied DeepSeek provider; all high findings and the important medium findings were fixed and remaining limitations recorded in the M3 plan. M3 is complete; M4/M5 remain.

## M4 implementation note (2026-12-19)

M4 is implemented on the M0–M3 base. Provider-neutral chat clients cover OpenAI-compatible, Anthropic and Gemini with streaming SSE, JSON fallback, cancellation and timeouts; keys use the OS keychain when verifiable and otherwise a session-only cache; the Engine context builder is deterministic, redacted, token-budgeted and consent-gated for remote hosts; citations are validated against supplied sources and history is local. The UI adds command palette/keymap remapping with a Space leader, Navigate/Insert, themes, status bar, AI sheet/provider settings and a Data & diagnostics surface. Retention defaults to 30 days/2 GiB with action pinning and explicit evidence deletion. The single final M4 OCR review was run once; its 2 critical, 8 high and important medium findings were fixed, and the remaining accepted findings plus M4 exit limitations (search-answer layout, nested command coverage, first-run/component gallery/accessibility/both-theme review) are recorded in the M4 plan. M5 release packaging/docs and final 0.1 acceptance were completed to the extent available; the release status and limitations are in the [0.1 release notes](../release/2026-12-19-engine-0.1.md).
