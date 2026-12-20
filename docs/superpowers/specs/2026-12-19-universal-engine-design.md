# Engine — universal code understanding, project runtime and source-linked flow recording

**Design specification** · 2026-12-19  
**Revision:** 2 — incorporates the 2026-12-19 online technology review  
**Status:** 0.1 release baseline (Linux verified; macOS and distribution items external)
**Technology review:** [2026-12-19 review](../../research/2026-12-19-technology-review.md)  
**Working title:** Engine (final product name deferred)  
**Project folder:** `~/Developer/engine`

**Execution status:** M0, M1A, M1B, M1C and M1D tasks are implemented and tested, with their final whole-branch reviews complete. M2 is implemented, its Task 7 acceptance path and documentation are complete, and its final whole-branch review fixed and verified all seven Important findings. M3 and M4 are complete: all M4 exit items (nested command coverage, full populated-App accessibility/layout audit and all-view both-theme visual sign-off) are closed, and the M4 final OCR review ran once with all critical/high and important medium findings fixed or dispositioned. The Tauri window was launched on Hyprland 0.57.2 Wayland and the interface was audited in dark, light and high contrast with keyboard-only, AT-SPI accessible-tree and focus checks; the audit, including its environment boundaries, is in the [accessibility audit](../../release/accessibility-audit.md). The Code view provides Shiki syntax highlighting. Packaging, dependency policy, SBOMs and notices are in place. The current Linux x86_64 packages were rebuilt in Ubuntu 24.04.5 (glibc 2.39 baseline) from source through code commit `0fcdcec` with refreshed SBOMs; the `.deb` passed a repeated apt package-manager clean install and an orphan-free launch/open/start/stop/close lifecycle check, and the package now declares its glibc, `ca-certificates` and `xdg-utils` dependencies. The clean-install record is the [clean-install audit](../../release/clean-install-audit.md). M5 (packaging/release docs) is complete to the extent available in this environment; 0.1 is complete for the verified Linux release. The external distribution items are AUR publication, macOS artifacts/signing and clean install, packaged Fedora `.rpm`/installed Arch verification, Engine's licence decision and a combined full licence-text bundle, CI execution, Java dependency vulnerability scanning and signed SBOM attestations. The single final whole-0.1 OCR review was partial (its report records 6 of 165 selected items failed and the run logged `review_limit_reached` warnings) and was not re-run. All bug-level and security medium final-review findings are fixed or dispositioned; the 59 non-bug medium and 190 low findings and the coverage limits are accepted as known non-blocking 0.1 limitations. Eleven post-review bug fixes (including partial grammar-tree recovery in `02c19d2`, tree-sitter-based Spring annotation scanning in `8b2271a`, adapter instrumentation conflict reporting in `9c34e0d`, rejection of overlapping AI explain requests in `21d4f1f`, retrying LSP request timeouts in `1044c7d`, removing stale XHR listeners on reuse in `1abefff`, keeping search status polling through model actions in `614a1db`, and clearing embedding-job state on early exits in `0fcdcec`) are in the current packages and clean-install-verified. The remaining bug-level dispositions are in the [final-review bug dispositions](../../release/final-review-bug-dispositions.md). See the [repository README](../../../README.md) for current boundaries.

**M1C implementation boundaries:** The optional LSP provider is implemented as a user-enabled, workspace-scoped child-process provider for the fixed five-server catalog (TypeScript/JavaScript, Python, Java, Rust and Go). Settings (enabled flag plus optional argv command override) are global SQLite rows; servers are off by default; Engine never downloads, installs, bundles or auto-starts them and never runs a repository-supplied binary. The client has a read-only allowlist (symbols, definitions, references, type definitions, hover and call hierarchy), sends no rename, edit, formatting, code action or workspace-command request and refuses every other server-to-client request except progress/capability registration and workspace-folder queries. Sessions are lazy per project, scoped to the canonical root and a sanitized child PATH, run in their own process group, bounded in time, message/header size and query count, and stopped on project switch, index delete or close; failure and shutdown paths terminate the process group without an unbounded reader join. LSP facts carry `lsp`/`resolved` provenance and merge over matched grammar facts while the grammar facts remain in `ucm.conflicts`; missing, crashing, timed-out or disabled servers fall back to grammar/text facts with a visible status. The Index dialog exposes enable, command override, status, reason and executable. Current limits: no general server registry or installation flow, no semantic-token or diagnostic stream, no compiler-grade guarantee, no cross-workspace sessions and no SCIP/LSIF provider. The controlled test peer is test-only and not shipped.

**M1D implementation boundaries:** Search is implemented as adapter-independent UCM chunking, SQLite/FTS5 BM25 and exact-cosine vectors, literal/regex search, weighted RRF fusion and an on-device EmbeddingGemma 2 embedder boundary. Chunks carry UCM context and the original source body; BM25 and literal/regex work with no model, model artifacts require an explicit download or a verified local directory, and missing/corrupt/busy models fall back to lexical results with visible status. The selected artifact is the quantized text-only ONNX conversion from `onnx-community/embeddinggemma-2-ONNX@daa72c51243991dfcaf9f9137d2c573d8f7790c0` whose base is `google/embeddinggemma-2@f9972ac22e696a105c482202646979e33e4b5a1e` (the official repository ships safetensors, not ONNX); files are size/SHA-256 verified and both revisions are recorded. The runtime truncates 768-d to 256-d and normalizes; it is CPU, lazy-loaded, idle-unloaded and never uses fp16. The owned 27-case evaluation (Swedish/English natural language, multi-hop, exact identifiers, quoted literals, regexes, short keywords, unknown format) passed its thresholds: release hybrid NDCG@10 0.8981 versus BM25-only 0.5057, hybrid warm p95 78 ms (all hybrid cases), BM25 p95 8 ms, query-embedding p95 62.4 ms; the fp32 artifact from the same conversion scored 0.8960 NDCG@10, within the 0.02 selection margin, so quantized remains selected. The evaluation is small and owned, not a general benchmark. 0.1 boundaries: no enabled reranker, no generated AI answers, no media encoders, fixed embedder default, exact (not approximate) vector search, no fp16 and no automatic model updates. Real language-server compatibility remains untested in M1D (its tests use the controlled peer). A verified managed model cache is adopted at Engine construction after restart without a download; queries are capped at 4096 characters; empty/whitespace-only files remain searchable via a non-empty path snippet. M1D's single final whole-branch review found four Important issues (managed-cache adoption, empty-file searchability, query bound, opt-in real-model test gate) and all are fixed and covered by tests. The search overlay, model setup and commands are documented in the [search README](../../../crates/search/README.md) and [UI README](../../../ui/README.md).

**M2 implementation boundaries:** M2 implements evidence-backed run plans (package/README/Compose/Makefile/Dockerfile detection, manual plans, per-field evidence, DAG validation, executable-only SHA-256 fingerprints, saved edits win, explicit first-run confirmation and edit invalidation), a multi-node supervisor (own process groups, preferred/ephemeral port allocation, TCP/HTTP/log/process readiness, bounded preparation, bounded logs, reverse-dependency stop, crash/dependent restart, single-node restart, verified session-owned cleanup and a single-instance data-directory lock), a loopback all-method/WebSocket preview proxy (token stripping, exact loopback Host/Origin, deny-by-default CORS, HMR forwarding, recorder injection with visible status, sandboxed iframe, loopback-only CSP and no remote Tauri IPC access), the capability DTO, command/process terminal Actions with separate program/arguments and no shell, and the M2 plan/session/terminal/capability UI. M2 deliberately excludes runtime/framework adapters, OTLP protobuf/gRPC, the AI layer, values/redaction UI, command palette/keymap/theme, packaging, an interactive PTY, streaming non-WebSocket preview response bodies (buffered under a 5 s upstream timeout; the 64 MiB cap applies to request bodies) and external-browser capture. Pre-existing Compose services are never stopped. M2's single final whole-branch review is complete with all seven Important findings fixed and verified; 0.1 completion was not claimed at that milestone. M3 implements authenticated OTLP HTTP JSON/protobuf and gRPC ingestion, evidence normalization/provenance/raw bounds/UCM links, off-by-default per-session values with capture-time deterministic redaction, content-addressed payloads and UI payload previews; a separate built-in JVM runtime adapter with the pinned OpenTelemetry Java agent and Engine method/hello extension; optional Spring Boot route/controller/service/data-access enrichment; a React browser adapter layered on the generic recorder; outbound external HTTP-call Steps; a zero-adapter core and shared built-in adapter contract/removal suite; a published JVM overhead measurement; and the gated Spring Boot+React onboarding acceptance (UI→network→controller→service→SQL→external→response) plus a JVM-only removal run. M4 implements the AI provider layer (OpenAI-compatible/Anthropic/Gemini), OS-keychain keys with session-only fallback, provider test/model listing, a deterministic context builder with redaction/UCM/values/token budgets, remote-preview consent, streaming/cancel/citations/history and a Tauri Channel; a command registry/palette, Standard keymap with a Space leader, Navigate/Insert, remap capture, help/status bar and dark/light/high-contrast themes; and local retention/pruning/pinning/diagnostics with a Data & diagnostics UI. M4's single final OCR review was run once; all critical/high and important medium findings were fixed and the remaining accepted findings recorded in the M4 plan. M4's exit items are closed: nested command coverage is complete (`89e05e8`), and the populated-App accessibility/layout audit and all-view both-theme sign-off were completed on 2026-12-20 with the dialog focus-return, focus-trap-test, responsive-header and light Structure/Capabilities fixes recorded in the M4 plan and [accessibility audit](../../release/accessibility-audit.md); a first-run welcome, design-token/component gallery, focus-visible/theme-entry polish, portal-scoped axe-core dialog audit (Design, Command palette, Keymap, AI, Data, Search and Index) and full-App axe states (first-run, project-open, live-session; preview iframe excluded), semantic ink tokens, an OS-following default theme and a real Hyprland launch/theme/dialog review were added after the review. The Code view now uses Shiki 4.6.1 syntax highlighting for the languages Engine detects, lazy-loaded with a plain-text fallback; a real-window check rendered it in dark and light. 0.1 completion was not claimed at that point. M3 received its single final OCR review (DeepSeek provider via OCR native mode); all high findings and the important medium findings were fixed, with remaining accepted limitations recorded in the M3 plan. M3 and M4 are complete, with M4's exit items closed; M5 is complete to the extent available with packaged manual/detected-plan lifecycles, a killed-Engine/relaunch cleanup drill, a crashed-project-process restart, dependency policy/SBOMs, npm audits and packaged notices verified; external distribution items remain. Engine 0.1 is complete to the extent this environment allows, with accepted review limitations recorded in the release notes. M2 Task 6 added the full capability readout and terminal/process UI; Task 7 added the web-sql detected-plan and allocated-port end-to-end, stop cleanup for in-flight terminal commands, documentation and the final review gate. Compose support uses the Docker-compatible Kiri CLI rather than Docker; same-origin trace propagation is origin-bound through a preview-proxy trace URL prefix so cross-origin redirects never receive `traceparent`; changed detection is shown as a concrete executable/evidence diff and requires renewed confirmation; successful prep logs and failure tails reach the session/UI; Stop can cancel an in-flight terminal command and commands have a 600 s bound; cleanup verifies pid/pgid/start time plus the session env marker and never drops a live unverified record.

> One command starts a project. Before you even run it, Engine reads and understands the whole repository through a framework-independent Universal Code Model. While you use the app, it records the causal chain behind every interaction and points each step at the code that ran. The same model powers on-device, natural-language search, and an optional AI layer can explain code and flows with a model you choose.

## Contents

1. [Summary](#1-summary)
2. [Goals, users and non-goals](#2-goals-users-and-non-goals)
3. [Guarantees and vocabulary](#3-guarantees-and-vocabulary)
4. [The first release (0.1)](#4-the-first-release-01)
5. [Experience and interface](#5-experience-and-interface)
6. [Architecture](#6-architecture)
7. [Runtime and sessions](#7-runtime-and-sessions)
8. [Evidence and instrumentation](#8-evidence-and-instrumentation)
9. [Universal code understanding and search](#9-universal-code-understanding-and-search)
10. [AI explanation layer](#10-ai-explanation-layer)
11. [Data, privacy and security](#11-data-privacy-and-security)
12. [Reliability, performance and testing](#12-reliability-performance-and-testing)
13. [Packaging and distribution](#13-packaging-and-distribution)
14. [Milestones](#14-milestones)
15. [Risks and mitigations](#15-risks-and-mitigations)
16. [Deferred product decisions](#16-deferred-product-decisions)
17. [Glossary and references](#17-glossary-and-references)

---

## 1. Summary

Engine is a local desktop application for Linux and macOS that opens an arbitrary software repository, starts it, and turns what the user does in the running application into a readable, source-linked account of what happened. It follows a single interaction from the interface through network calls, backend handlers, data access and any instrumented external service, and it lets the user click any step to see the exact code and values behind it. The same application indexes every file in the repository and supports natural-language code search on the machine with EmbeddingGemma 2. An optional AI layer, using either the user's own API key or a local model, explains code and recorded flows.

The product is built around five verbs:

- **Understand** — build a framework-independent model of the repository: files, symbols, references, calls, dependencies and documents. It exists from the moment the project is opened, without running it and without adapters.
- **Read** — open any folder; account for every file; search and navigate the code.
- **Run** — start the project with one action; the engine derives a visible run plan, starts dependencies and processes, and opens a preview or terminal.
- **Trace** — use the app; every meaningful interaction becomes an *Action* with an evidence-based flow, source locations and explicit provenance.
- **Explain** — optionally ask a configured AI provider to explain a step, an action, a selection or a file, with citations back to code and evidence.

The engine core is written in Rust and lives in the Tauri desktop process. The visible interface is a TypeScript web UI using shadcn/ui, designed keyboard-first. Code understanding is a core, framework-independent model fed by language providers (bundled grammar/text providers and optional standard language servers). Framework and runtime knowledge lives in optional adapters; the engine core contains no framework logic. Everything is local by default: no accounts, no telemetry, loopback-only agent traffic, and no network egress except the model download and AI calls the user explicitly initiates.

The first release (0.1) is centered on a universal, framework-independent code-understanding model: it begins building as soon as a repository is opened, from bundled grammar providers and optional standard language servers, and it never depends on running the project, a framework or a runtime adapter. Around it the release provides on-device search, the run/preview system, evidence capture through generic browser instrumentation and OTLP, one deep language-level runtime adapter (JVM; Spring Boot mapping is optional enrichment), optional AI explanation, and the three-pane keyboard-first interface. Additional runtime/framework/cloud adapters and language providers follow their own contracts.

## 2. Goals, users and non-goals

### 2.1 Primary scenario

A developer joins a team and receives a repository with no personal history. They want to know how the app works without reading every file first. They open the folder in Engine. Before they press Start, the repository is already understood: the Structure view and code navigation expose definitions, references, calls and dependencies from the Universal Code Model, built only from the code and local language tooling. Then they press Start. The app opens in the preview pane and the engine starts recording. They click a button. In the Story pane they see the interaction, the request it sent, the handler and service methods it reached, the SQL it ran, the external calls it made and the response that came back, each with a source location and a clear distinction between what was observed and what was inferred. They can search "Var hämtar jag data från kundvagnen och skickar vidare till order-tjänsten?" and get the exact files and functions, offline. If they have connected a model, they can ask it to explain the flow or a selected function; the explanation cites the evidence beside it.

Secondary uses — debugging an unfamiliar path, reviewing an architecture, preparing documentation, finding code — are supported by the same mechanisms but do not drive new scope in 0.1.

### 2.2 Product goals

- **PG1 — Read and understand everything.** Any opened repository is usable for reading, navigation and search without adapters, setup, a framework, a language server, or a successful run. A Universal Code Model (UCM) built from data-driven language providers exposes symbols, references, calls and dependencies from the first open; no file is silently ignored and each file has a visible index state and reason.
- **PG2 — Start it simply.** A project with detectable start commands starts with one action. When detection fails, the user supplies a command and working directory, and Engine remembers it. The plan and the commands it will run are always visible.
- **PG3 — Show the real flow.** For supported capture paths, an interaction yields a causal flow across process boundaries with the source that ran. Evidence is never replaced by a static guess.
- **PG4 — Be honest about certainty.** Observed events, source resolution and cross-boundary links carry explicit provenance. The capability readout tells the user what this repository supports.
- **PG5 — Find code naturally.** A plain-language question in Swedish or English retrieves the relevant code on-device through the UCM-enriched hybrid index; exact identifiers, literal strings and regular expressions always have a direct search path too.
- **PG6 — Explain with the user's model.** AI explanation works with a local endpoint or the user's own API key. It is optional, explicit about data leaving the machine, and always subordinate to evidence.
- **PG7 — Feel professional.** The app is fast, keyboard-first, accessible, visually calm and as polished as the best developer tools. Every state is designed.
- **PG8 — Stay local and safe.** No telemetry, no accounts, no source-file edits by default, loopback-only agent traffic, user-only data permissions, redacted values by default.
- **PG9 — Be extensible by design.** New languages arrive as language providers and new stacks, frameworks and capture methods as adapters, each through its own contract. The core must pass its tests with no adapters installed and with no language provider beyond the bundled grammar/text baseline.

### 2.3 Non-goals for 0.1

- Production monitoring, APM alerting, long-term telemetry or multi-user dashboards.
- Team collaboration, remote hosts, cloud sync, accounts or role-based access.
- Windows, iOS or Android clients. (Tauri supports these; they are outside 0.1.)
- Source-code editing, code generation or automated refactoring.
- Time-travel replay, statement-level stepping or a general debugger. These are future features; see DAP note in §8.
- Automatic installation of language runtimes, Kiri or system packages, and automatic download/installation of language servers. LSP servers are optional, user-installed tools; bundled grammar/text providers always provide the baseline.
- Guaranteeing compiler-grade name/type resolution for every language. That depth depends on an available LSP provider; otherwise the UCM still supplies grammar-derived structure and text search, with the limit shown.
- Guaranteeing method-level tracing for a stack that has neither an adapter nor OpenTelemetry instrumentation. Baseline observation is defined and reported honestly.
- Provider-side cloud tracing (X-Ray, Cloud Trace, CloudTrail, etc.) and cloud-resource semantic adapters. 0.1 shows calls your code makes where they are instrumented.
- Distribution through the Mac App Store, which conflicts with launching arbitrary local projects.
- Bundling a local chat model. Engine connects to the user's local endpoint.

## 3. Guarantees and vocabulary

These guarantees are design constraints and acceptance criteria, not marketing claims. They apply to 0.1 unless marked otherwise.

### 3.1 Guarantees

- **GU1 — Universal file accounting.** Every regular file under the opened project root is discovered and assigned a visible state: `parsed`, `indexed-text`, `catalogued`, `excluded` or `error`, with a reason. `.git` internals and engine-owned data are not treated as source. Excluded/vendored trees are still listed and can be included in content indexing with a toggle. The reader never silently drops a file or fails a whole project because of one file.
- **GU2 — Observed events are the only flow steps.** A step exists only because a runtime channel reported it. Static analysis can suggest a likely source location for an observed step and can power search, but it never creates a step or is presented as executed code.
- **GU3 — Provenance is explicit.** Every displayed step carries how its source was determined and, for cross-boundary links, how the link was established. Inferred items are visually distinct and explain why. They are never silently promoted to fact.
- **GU4 — Capability honesty.** The project header reports the actual capability set for the repository, and each missing capability has a visible reason. Unsupported depth never looks like successful depth.
- **GU5 — Adapter-blind core.** Core crates do not depend on framework/runtime adapter crates and contain no branches keyed to a framework or runtime name. Framework/runtime knowledge lives in adapters and declarative recipe packs; language knowledge lives in language providers, grammars and language-server data. A test build with no adapters passes the core integration suite using a manual run command.
- **GU6 — No source edits by default.** Engine does not write source files. Instrumentation is injected via launch arguments, environment variables, a proxy and injected scripts. Run plans are stored in application data in 0.1. Future adapters that require build-time instrumentation must make that opt-in, show a diff and support undo; none are part of 0.1.
- **GU7 — Local by construction.** Agent/recorder traffic is accepted only on the loopback gateway with per-launch authentication. No account, no telemetry, no background network requests. Network activity is limited to the model download when the user asks for it, AI calls the user initiates, and update checks if the user enables them.
- **GU8 — AI never constructs the flow.** AI output is generated text. It cannot create or alter steps, provenance, source locations or capabilities. It is labelled as AI-generated and cites the evidence it was given.
- **GU9 — Fail open.** A failed/missing recorder, agent, model or AI provider degrades the relevant capability with a clear status; it does not crash the application, block the launch, or corrupt stored data. Runtime agents must not break or meaningfully stall the project they instrument beyond published limits.
- **GU10 — Derived data is rebuildable.** Indexes, embeddings, assembled stories and statistics can be rebuilt from the repository and stored evidence. Source files remain the source of truth.
- **GU11 — Repo-safe plans.** Plan detection is advisory evidence shown to the user. A plan is never hidden. Running commands from a repository is an explicit action. First use of a detected plan requires a visible confirmation of the commands; subsequent starts use the saved plan.
- **GU12 — Universal, adapter-independent code understanding.** Opening a repository builds the Universal Code Model from language providers (bundled grammars/text, optional LSP) without running the project and without any framework or runtime adapter. Every file the reader accounts for is represented in the inventory/UCM; source, documentation and configuration files are queryable for definitions, references, calls, dependencies, documents and navigation from the first open, with grammar/text fallback where no semantic provider applies. Language support is provided by data and providers, never core framework branches. Semantic depth is labeled with provenance/confidence and reported; no language provider or adapter is required for file accounting or text search.

### 3.2 Vocabulary

- **Action** — a user-level trigger or an externally triggered unit (click, submit, key action, invoked command, inbound request, background request) that groups the flow of what followed.
- **Step** — one observed runtime event in an Action's flow (browser event, HTTP call, method, SQL query, queue operation, external call, process event, error).
- **Evidence** — the raw observed events, frames, timings, attributes and stored values supporting a Step/Action.
- **Story** — a deterministic, readable view of an Action's evidence. It is computed from evidence by the story builder (not by AI) and is not itself primary data.
- **Source reference** — a repository-relative file plus line/column range, optional symbol, resolution method and content hash. An observed Step may have a definition source reference and a call-site frame stack.
- **Frame** — one call-stack entry (function, file, line, module, whether it is application code).
- **Universal Code Model (UCM)** — the language-neutral static graph of files, modules, symbols, references, calls, dependencies and documents built from language providers; the single model behind navigation, analyses, search context and AI context about code structure.
- **Language provider** — a read-only supplier of language facts to the UCM: a bundled grammar/text provider or an optional LSP client using locally installed language servers. Providers know languages and file formats, never frameworks or runtime instrumentation.
- **LSP provider** — the optional language provider that uses the standard Language Server Protocol with user-installed servers to add resolved definitions, references, types and call hierarchy to the UCM.
- **Adapter** — a module that contributes framework/runtime knowledge and/or runtime instrumentation via the adapter contract: detection, run-plan fragments, launch adjustments, mappings, enrichment and capability declarations. Adapters are optional and never prerequisites for code understanding.
- **Agent** — code that runs inside/near a project process and reports runtime events. The browser recorder and runtime agents are agents. An agent is not necessarily an adapter (an adapter provides one).
- **AI provider** — an AI service profile (local or remote) used for explanations. “Provider” is qualified as *language provider* whenever it refers to code facts.
- **Capability** — a feature the engine can actually perform for this project right now (e.g. browser actions, source-level runtime tracing), with a reason when absent.
- **Run session** — one engine-managed start of a project with a frozen plan snapshot and its processes. 0.1 supports one active run session at a time.
- **Evidence provenance axes** — independent properties, defined next.

### 3.3 Provenance axes

| Axis | Values | Rule |
|---|---|---|
| Observation | observed / not observed | Only observed events are flow steps. Static analysis is context, never a step. |
| Source resolution | `direct` / `mapped` / `inferred` / `unknown` | `direct`: the runtime reports original source location (e.g. agent line info, frames). `mapped`: generated positions are deterministically translated to original coordinates through a source map or symbol/debug mapping (e.g. browser bundles). `inferred`: derived statically or heuristically (e.g. route table, call-graph guess). `unknown`: no source available. |
| Link resolution | `propagated` / `inferred` | `propagated`: established by W3C Trace Context or equivalent context propagation. `inferred`: established by the engine from endpoint, time and service evidence, with reason and confidence. |

Inferred links and inferred sources are distinguishable in the UI and expose their reason. A Step may be fully observed but have an `unknown` source; the UI must not imply otherwise.

Code-understanding facts have a separate static provenance (provider origin and confidence; §9.1). They are never runtime evidence, and their confidence is shown wherever they are used as navigation or context.

## 4. The first release (0.1)

### 4.1 Platforms and form

- One Tauri 2 desktop application for Linux (x86_64) and macOS. Linux is the primary development platform; Linux targets include Wayland and X11, with CachyOS/Hyprland tested as a first-class environment. macOS builds are verified on a Mac or macOS CI (signing/notarization requires Apple credentials, not a code change).
- The engine runs in the Tauri process. The UI is served from bundled assets and uses Tauri IPC. The agent gateway, preview proxy and model download are local.
- Local application data; no background service or browser extension required.

### 4.2 Capabilities in 0.1

**Universal code understanding**
- The Universal Code Model (UCM) starts building as soon as a repository is opened and without running it: definitions, references, calls, dependency graphs, symbols, documentation sections and configuration/infrastructure entities, all in one framework-independent graph.
- The bundled grammar provider supplies syntax-level structure with no external tools; a text provider keeps unsupported files searchable. An optional LSP provider adds resolved definitions/references/call hierarchy/types from locally installed language servers. Provider status and confidence are visible; no framework or runtime adapter is required. The engine never downloads language servers or auto-runs server binaries supplied by a repository.
- UCM queries power code navigation (outline, go to definition, find references, callers/callees, dependency/impact views, architecture summaries), search context and AI context. Framework/runtime adapters may add labeled enrichment, but removing them must not reduce baseline understanding.
- UCM facts are static and clearly distinguished from runtime-evidence Steps; all are updated incrementally as files change.

**Read and search**
- File discovery and accounting for every file state in GU1; incremental re-indexing; watcher.
- Search documents are built from UCM units with structural context; docs, config and infrastructure formats are first-class.
- Chunked documents built from the UCM and enriched with structural context; BM25 (SQLite FTS5) plus on-device EmbeddingGemma 2 vectors; hybrid ranking; incremental embedding; rebuildable index.
- A direct literal/exact mode (fast text and regular-expression search over the same index) runs alongside hybrid retrieval, so exact identifiers, quoted strings and precise patterns never depend on embedding quality.
- On-device model download with checksum verification and an optional local model path; BM25-only degradation when the model is unavailable.
- Search overlay from anywhere, including with the project stopped; results grouped by symbol/file and enriched by UCM relationships and confidence; code displayed immediately. Optional AI answer over retrieved code when a provider is configured.

**Run and preview**
- Run-plan detection from adapters and the built-in generic launcher, with evidence; minimal manual command form; plans saved per project in app data.
- Visible first-run plan confirmation; project prep commands run with logs; no automatic runtime/Kiri installation.
- Process supervisor: dependency order, ports, health checks, logs, crash reporting, manual restart.
- Kiri Compose support when the Kiri CLI is available; ownership tracking so externally started services are not stopped.
- Preview proxy and embedded iframe for web apps, with recorder injection, WebSocket/HMR forwarding and frame-blocking-header adjustments for the loopback preview origin.
- Generic browser recorder: actions (click, submit, input sessions, navigation), fetch/XHR/WebSocket, console errors, JS stacks, source-map resolution, safe trace-context injection. React component mapping is a framework adapter.
- Terminal/process pane for CLI and service projects; commands invoked in the engine terminal can be recorded as Actions.
- Capability readout for the current repository.

**Trace**
- Loopback gateway with authenticated OTLP ingestion (HTTP/protobuf and JSON, and OTLP/gRPC) for any process that already emits OpenTelemetry spans.
- Normalization to the engine's Step model; Action formation; propagated and inferred correlation; raw evidence view.
- Source resolution: browser stack positions mapped through source maps (mapped), JVM line tables and stack frames (direct), OTLP-provided code attributes (direct), static route mapping (inferred).
- Evidence values off by default; per-session value capture with redaction, truncation and local-only storage.
- First runtime adapter: JVM agent (language-level, works on any JVM project) with user-code method spans, line mapping, error capture, call-site frames, and OpenTelemetry-based HTTP/SQL/queue/external instrumentation. Spring Boot route/controller/data-access mapping is included as optional framework enrichment, not a requirement for the adapter or for code understanding.
- Browser recorder and OTLP ingestion are universal channels and are present regardless of runtime adapters.
- Provenance badges, story builder, nested steps, library collapse, raw evidence, action history.
- Outbound cloud/external calls are shown where the runtime instrumentation reports them. Cloud-resource semantic adapters and provider-side traces are not in 0.1.

**Explain**
- Optional AI provider configuration: local endpoints (via OpenAI-compatible API) with no key, or cloud providers using the user's API key; native Anthropic and Google Gemini profiles; OpenAI-compatible profile for the wider ecosystem.
- OS-keychain storage for keys; test connection; model selection.
- Explanations of an action, a step, a code selection, a file/function, and optional answers from search results.
- Context builder from evidence + code + UCM relationships + configured redaction; remote-send consent and context preview; local endpoints marked local; streaming answers with citations; AI-generated label; local conversation history; retry/cancel.
- No automatic or background AI requests; no tools/actions by the model.

**Interface**
- TypeScript/React UI with shadcn/ui on Base UI (the current shadcn default; Radix optional), Tailwind CSS, local fonts, Shiki code highlighting, accessible primitives and custom design tokens.
- Three-pane workspace — App preview, Story, Code — resizable and collapsible, with action history, stage rail, provenance, step details, a Code/Structure view for UCM navigation, search overlay, AI sheet, settings/providers sheet, plan screen, help/keymap overlay, welcome screen.
- Keyboard-first keymap: Navigate/Insert model, leader key, pane navigation, command registry/palette, remapping with conflict checks, Standard preset. No Super-key usage. `?` help overlay.
- Dark and light themes designed; default follows OS. Optional compact window chrome; tiling-WM-friendly behavior; tested under Wayland/Hyprland.

**Quality**
- Crash-safe local store (SQLite WAL) with migrations and pre-migration backup; graceful process shutdown; orphan detection; bounded queues and caps; clear failure states.
- Automated tests, fixtures, CI on Linux and macOS, accessibility and keyboard audits; signed packages where credentials allow.

### 4.3 Definition of done for 0.1

1. **Onboarding acceptance.** Given the React + Spring Boot demonstration fixture (including a SQL database and at least one external call), a person who has not read its code can open the folder in Engine, start it with one confirmed action, click a control in the preview, and obtain an Action whose flow contains observed UI, network, controller, service, data-access and response steps. Every displayed step has a real repository source location or is explicitly `unknown`/`inferred`, and provenance is visible. Inferred elements explain themselves.
2. **Search acceptance.** A natural-language Swedish query describing a function that fetches data from X and sends it to Y returns the correct symbol/file in the top results on the fixture repositories; exact identifiers, quoted strings and regular expressions find their matches through the direct search path; short keyword queries do not collapse to empty results; and a literal search finds its definition without the project running. Unknown-language files are still searchable as text.
3. **Install and lifecycle acceptance.** A clean install on Linux and macOS (or the CI equivalents) launches, opens a project, starts/stops it and closes without leaving orphaned project processes or corrupting stored data. A crashed/killed project process is visible with a restart option; a killed engine recovers its database on next launch.
4. **Capability honesty acceptance.** For a repository with no runtime adapter and no OpenTelemetry instrumentation, the app still reads, searches and (when a command is known) launches; the UI states that backend step tracing is unavailable and why. For a stack with a runtime adapter, the depth it provides is reported.
5. **Keyboard/accessibility acceptance.** Every action possible with a mouse is reachable from the keyboard via the command registry (palette or a listed shortcut). The keymap is remappable and conflicts are reported. The keyboard-only audit passes on the core flows; focus is visible and returns correctly; reduced motion and both themes are handled.
6. **Privacy acceptance.** The gateway accepts only authenticated loopback traffic; no telemetry leaves the machine; no AI request is sent without an explicit user action and, for remote providers, a displayed context preview/consent; values are off by default; keys are not present in logs or databases.
7. **Core independence acceptance.** A build/test configuration with no runtime/framework adapters passes the core's understanding/read/run-manual/ingest tests and contains no stack-specific branches. The first runtime adapter can be removed without changing core logic; grammar/text/LSP language providers are not adapters and continue to work.
8. **Universal understanding acceptance.** With the project stopped and no runtime/framework adapters present, a polyglot fixture (for example TypeScript, Java, Python and a YAML/Terraform file) produces a UCM from bundled grammar/text providers: symbol outlines, definitions/references (syntactic where applicable), import/dependency graphs and call candidates are available. When a language server is available (or a controlled test server in CI), resolved definitions/references/call hierarchy appear with LSP provenance and disappear cleanly when the server is removed; files with no grammar remain searchable as text. Search and AI context use the UCM; no framework is required.
9. **Quality gates.** The test matrix in §12 passes, the packaging targets in §13 build, and documentation covers installation, known limitations, privacy and the adapter contract.

### 4.4 First runtime adapter and sequencing

Universal code understanding is the foundation and never depends on the items in this section. The first runtime adapter is the **JVM language adapter** (method-level user-code spans, source mapping, errors). It works on any JVM project; **Spring Boot mapping** ships alongside as optional framework enrichment for the reference fixture, not as a requirement for the adapter or for code understanding. The browser recorder and generic OTLP ingestion are stack-agnostic and ship alongside. **Python** is the next runtime adapter; Node/TypeScript and .NET follow, then Go/Ruby/PHP/Rust/C/C++ and cloud adapters. This order is implementation sequencing, not a core assumption: the core must pass with any adapter removed, and the contract is fixed before the JVM adapter is built.

## 5. Experience and interface

### 5.1 Primary journeys

1. **Onboard.** Welcome → Open project → indexing begins in the background → Start (plan review if first run) → preview opens → the user interacts → the Story fills in → click a step → code opens → optionally explain.
2. **Understand.** Open a project without running it: the Structure view and code navigation show the UCM's definitions, references, callers/callees, dependencies and architecture summary, each with provider/confidence labels. It works with no language server and no runtime adapter, and gets deeper when they are available.
3. **Find code.** Any time: `/` or `Ctrl/Cmd+K` → type a question, exact identifier/string or regular expression → results (grouped by symbol/file, with UCM context and an exact-match mode) → Enter opens the code (no project running required). If a provider is configured, an optional AI answer appears above retrieved code with citations.
4. **Explain.** Select a step/action/selection → "Explain" → context preview (remote) → streaming explanation with citations → follow-up. The evidence remains visible.
5. **Run a non-web project.** Open → Start → terminal/process pane; an inbound request or an engine-terminal command becomes an Action; backend steps appear if an adapter or OTLP supplies them; otherwise baseline evidence and capability status are shown.

### 5.2 Shell and layout

Default workspace (width permitting) is three resizable panes plus a top bar and a thin status bar. App, Story and Code panes are independently focusable; all can be maximized/restored.

```
┌ project · branch · capabilities · Start/Stop · search · settings ┐
├──────────── App preview ──────────┬────── Story ──────┬────── Code ─────────┤
│ live app in iframe (or terminal)  │ action history     │ file · symbol       │
│ reload · open externally          │ stage rail         │ highlighted lines   │
│ recorder / session status         │ step cards         │ definition/call site│
│                                   │ provenance badges  │ Explain code        │
├───────────────────────────────────┴────────────────────┴─────────────────────┤
│ Navigate · project/session · index/model status · contextual key hints       │
└─────────────────────────────────────────────────────────────────────────────┘
```

- **Top bar:** project switcher/open, git branch and dirty marker when available, capability chip, session state and Start/Stop, search trigger, settings.
- **App pane:** embedded preview through the preview proxy, or terminal/process pane for non-web projects. Toolbar: reload, open externally, preview status/recorder status. If embedding fails, a clear explanation and an external-browser action; backend evidence still works.
- **Story pane:** recent Actions strip; selected Action header (label, timing, status); compact stage rail (UI → Network → Backend → Data → Cloud → External); nested step cards; collapsed library groups; provenance badges; expandable details (frames, attributes, SQL, values, links and reasons); "Explain this flow"; "Raw evidence" toggle. Steps update live; the raw evidence always exists.
- **Code pane:** Code and Structure tabs; breadcrumbs; syntax-highlighted read-only code; highlighted target lines; definition and call-site markers; source-resolution and drift notices; UCM navigation (go to definition, find references, callers/callees, dependency/impact lists with provider/confidence labels); copy path; open in external editor; explain selection; and links to Actions that ran this source. Structure shows file/project outlines and relationships before the project is run and without adapters.
- **Language providers (Settings):** lists bundled grammar/text providers and locally detected/configured language servers, with enable/disable and status; LSP servers are never downloaded or supplied by the repository. This is code understanding, separate from runtime/framework adapters.
- **Status bar:** input mode (Navigate/Insert), project/session state, indexing/model progress, contextual key hints. It is information-dense but visually quiet.
- Narrow windows: App/Story/Code collapse into panes/tabs while keeping keyboard focus behavior; the above layout is the default at normal desktop widths.

### 5.3 Keyboard-first behavior

Keyboard-first does not mean keyboard-only: every command has a mouse/visible equivalent, and standard focus traversal (Tab/Shift+Tab, Enter activation, arrow keys) works. The default keymap is Vim-flavored because the product is a developer instrument, and it is fully remappable.

**Modes.** `Navigate` is the default for a non-input surface. Focusing an editable field automatically enters `Insert`; `Esc` leaves Insert and returns to Navigate, closes overlays, and restores focus. Single-key and leader commands are disabled in Insert. IME composition is never intercepted.

**Leader.** `Space` in Navigate is the leader (no `Super` usage; Hyprland keeps its bindings; no global hotkeys are registered by default):

| Chord | Action |
|---|---|
| `Space 1` / `2` / `3` | Focus App / Story / Code pane |
| `Space h/j/k/l` | Focus pane in direction |
| `Space H/J/K/L` | Resize focused pane |
| `Space m` | Maximize/restore focused pane |
| `Space t` | Toggle App preview |
| `Space r` | Start/stop the run session |
| `Space e` | Explain current selection/action |
| `Space a` | Toggle raw evidence for current Action |
| `Space v` | Toggle value capture for this session |
| `Space ?` | Shortcut help |

**Direct keys (Navigate):** `/` find, `:` command palette, `Ctrl/Cmd+K` find, `Ctrl/Cmd+Shift+P` command palette, `Ctrl/Cmd+P` quick-open file, `?` help, `j/k` move in lists/steps, `Enter` activate/open, `[`/`]` previous/next Action, `gg`/`G` first/last, `gd`/`gr` go to definition/find references in Code/Structure, `x` explain, `y` copy `path:line`, `o` open in external editor, `a` raw evidence, `Esc` close/return. Within text inputs and overlays, standard text-editing keys always apply.

**Activation rule.** In Navigate, Enter activates a focused control; Space is the leader. The status bar and help make this explicit. A **Standard** preset disables the modal layer and leader so Space/Enter behave as native control activation; all commands remain available through the command palette and Ctrl/Cmd shortcuts. The first-run hints mention `?` and how to switch presets.

**Command registry.** Every user-visible command is registered with id, title, description, default binding(s), enabled state and scope. The palette lists all commands and their current bindings; the keymap editor remaps them, detects conflicts and can reset to defaults. Single-key and leader bindings exist only in Navigate mode. Key handling ignores events while an input is composed and respects platform modifiers (Cmd on macOS, Ctrl on Linux).

**Tiling-WM friendly.** The application-level pane layout behaves like a small tiling window manager (focus, resize, maximize, toggle). The window works when tiled or fullscreen under Hyprland/Wayland; an optional compact title bar avoids heavy chrome. No interference with WM keybinds.

### 5.4 Visual design and component system

- **Stack:** TypeScript + React + Vite, Tailwind CSS, shadcn/ui components on Base UI primitives (the current shadcn default; Radix remains selectable), Lucide icons, Motion for transitions, Shiki for syntax highlighting, local Geist/Geist Mono fonts. shadcn components are vendored into the UI and restyled with Engine tokens — the result must not read as a stock shadcn demo. Current stable releases are used and pinned; no remote fonts or assets.
- **Themes:** dark and light, both fully designed; default follows the OS. Dark is layered near-black surfaces with crisp 1px hairlines; light uses warm-neutral surfaces. One restrained accent plus a fixed semantic stage palette (UI, Network, Backend, Data, Cloud, External). Provenance is communicated by icon/pattern/label, never by color alone.
- **Typography and rhythm:** Geist for interface, Geist Mono for code/identifiers. A consistent spacing/radius scale, strong hierarchy, readable measure, no dashboard-card walls, no gratuitous gradients. Dense where developers work (story/code), calm and spacious where they start (welcome/plan/settings).
- **Character:** the welcome/open screen has product-grade polish (Lovable-level signature); the workspace is calm and precise (Cursor-level utility). Motion is purposeful and brief (150–250 ms), never blocking input; `prefers-reduced-motion` is honored.
- **Components:** custom tokens plus a component gallery for buttons, panes, step cards, provenance badges, stage rail, dialogs/sheets, inputs, command palette, keymap editor, code viewer, toasts and empty/error states. Both themes and representative window sizes are reviewed with screenshots against real fixtures.

### 5.5 AI explanation UX

Explanation entry points: Action header ("Explain this flow"), selected step ("Explain this step"), code selection ("Explain"), file/symbol ("Explain"), and optional search-result answer ("Answer with AI"). The UI opens an AI sheet over Story/Code, shows the provider and model, and labels output **AI-generated**. Answers stream; citations reference steps and `path:line`, and are clickable. The evidence stays visible.

- **Local vs remote** is always marked. Remote sends open a context preview/consent step; local loopback endpoints skip the consent dialog but still show what will be included.
- **No provider:** entries are present but open a setup/choose-provider state; no button silently does nothing.
- **During a request:** stop, retry, copy, follow-up. Errors (auth, quota, unreachable, context too large, model not found) are specific and actionable; no automatic retry loop that spends the user's quota. One explicit retry is allowed.
- **History:** answers are stored locally with their target and deletable. They are never written into evidence or mixed with observed data; they appear in their own AI section.
- **Follow-ups** keep the same evidence context; each message is explicit.

### 5.6 States

Every state has a designed appearance and a next action: first run/no project; indexing; model downloading/unavailable; searching/no results; no run plan; plan confirmation; preparing; starting; running; project crashed; agent missing/failed; preview blocked; no Actions yet; language server unavailable (syntax-only understanding); partial capability; AI not configured; AI request error; empty code selection; code drifted since recording; database/recovery error. Errors show the cause in plain language, a next action, and expandable technical details/log copy; there are no dead ends.

### 5.7 Accessibility

- shadcn/Base UI-based dialogs, menus, tooltips; semantic roles and labels; visible focus at all times; focus is trapped in modals and restored on close.
- Full keyboard operation and command discoverability (palette + `?`); Standard preset for native control activation; live regions for streaming index/action/AI state.
- Contrast and non-color cues; both themes; reduced-motion; text scaling does not break layout; virtualized lists are focusable.
- Core flows are audited with keyboard only.

## 6. Architecture

### 6.1 Process and trust model

Engine is one Tauri process. Rust core code runs in that process; the UI is a bundled webview. A **loopback gateway** inside the engine is the only service reachable by project-side agents. The previewed web app is served through a **preview proxy on a separate loopback origin** and embedded in an iframe, so project code cannot reach the engine UI origin or Tauri IPC. Project processes are treated as untrusted user code.

- The engine does not ship a separate daemon. Closing the app stops active run sessions gracefully and preserves the stored session; a core crash loses only live streams. The headless core exists as a library/CLI for tests and automation.
- The UI communicates with the engine over Tauri IPC. The gateway accepts authenticated ingest from agents (OTLP and engine agent protocol) and serves the preview. The UI is never served to a project process.
- AI provider calls are made by the engine (not the webview) to configured endpoints; the model download is also an engine action.
- One active RunSession per application window in 0.1. Opening a different project requires ending the active session; history and indexes are per project and persist.

### 6.2 Component layout

Proposed Cargo workspace and packages (names may be refined during implementation; boundaries are normative):

| Component | Responsibility |
|---|---|
| `crates/domain` | Plain data types and rules: ids, Actions, Steps, SourceRefs, provenance enums, capability descriptors, settings value types. No I/O, no adapter knowledge. |
| `crates/store` | SQLite schema/migrations (WAL), blob store, retention, queries for evidence, index metadata, settings storage (secrets excluded). |
| `crates/ucm` | Universal Code Model: language-neutral graph, merge/provenance/confidence rules, queries and analyses (definitions, references, calls, dependencies, impact, architecture). No language/framework branches. |
| `crates/languages` | Language-provider contract and providers: bundled tree-sitter grammar registry/extraction, text provider, optional LSP client/provider, provider lifecycle/status. No framework or runtime instrumentation. |
| `crates/code` | File discovery/classification, ignore/encoding, watcher, orchestration of language providers into the UCM, search-document construction. |
| `crates/search` | BM25 (FTS5) using UCM context, vector index, embedding model management/runtime, hybrid fusion and ranking, indexing jobs. |
| `crates/launch` | Project scan, plan model, detection orchestration, process supervisor, ports, health, logs, Compose ownership, cleanup. |
| `crates/gateway` | Loopback HTTP/WebSocket/gRPC server: authenticated ingestion, OTLP endpoints, preview proxy/injection, session tokens. |
| `crates/evidence` | Normalization, correlation, Action building, story builder, source resolution, redaction, value capture, provenance. |
| `crates/adapter-api` | Adapter contract/traits and capabilities; no concrete stack. |
| `crates/adapters/*` | Built-in framework/runtime adapters (JVM language adapter + optional Spring mapping, React mapping, future Python/Node, cloud). Optional enrichment/evidence; never prerequisites for the UCM or search. |
| `crates/ai` | Provider profiles, keychain access (via platform layer), context/brief builder (evidence + code + UCM context), streaming clients, answer storage. |
| `crates/core` | Engine facade over domain/store/code/search/launch/gateway/evidence/ai; accepts a registry of adapters. Contains no adapter imports. |
| `crates/app` | Composition root: registers built-in adapters and providers; used by desktop and CLI. |
| `apps/desktop/src-tauri` | Tauri shell, IPC commands/events, window/menu/tray/keychain/native integration, packaging resources. |
| `apps/cli` | Headless test/automation driver using the same core/app. |
| `ui` | TypeScript UI (React, Vite, Tailwind, shadcn/ui). |
| `agents/browser` | JavaScript recorder injected into previewed web apps; a separate agent artifact. |
| `agents/jvm` | JVM agent sources/artifact; the Rust adapter supplies launch/mapping. |
| `grammars` | Grammar pack data (tree-sitter grammars and query files), loaded through a registry. |
| `fixtures` | Owned test projects (web, service, CLI) used by CI; not product adapters. |
| `docs` | This specification, run guides, adapter contract notes. |

Dependency rule: `ucm` depends only on core domain types; `languages` depends on UCM/domain types and knows no frameworks or runtime instrumentation; concrete adapters depend on `adapter-api` and may consume UCM APIs for labeled enrichment; `core` accepts registered adapters and language providers without importing them; `app` is the only place that names built-ins. The frontend talks to the app only via IPC; no direct access to agent ports or the store.

### 6.3 Technology baseline

- Rust 2024 edition, pinned current stable toolchain; workspace with strict lints; `unsafe` denied outside small FFI crates; locked dependencies; `cargo-deny`; SBOM.
- Tauri 2 (current stable; 2.13 at the time of this revision) with bundled web assets; platform keychain and native dialog integration through the shell.
- TypeScript with current stable React/Vite/Tailwind and shadcn/ui (Base UI by default; Radix optional); current stable bundler; bundled local fonts/icons; Shiki for code highlighting.
- Standards: W3C Trace Context; OpenTelemetry OTLP (HTTP/protobuf + HTTP/JSON + gRPC) and semantic conventions; Source Map v3; tree-sitter grammars; Language Server Protocol 3.17+ for optional semantic code providers; SQLite WAL + FTS5; TLS 1.3/rustls where TLS is used; HTTP/2 for local services that require it. DAP is the intended standard for future deep inspection, not 0.1.
- On-device model: EmbeddingGemma 2 text-only through ONNX Runtime used from Rust; no GPU requirement.
- AI providers: OpenAI-compatible Chat Completions, Anthropic Messages, Google Gemini; local endpoints via OpenAI-compatible servers (e.g. Ollama, LM Studio, llama.cpp server, vLLM, Strata).

**Rust boundary.** The engine core, Tauri shell and native glue, gateway, UCM, language-provider host/LSP client, reader/indexer, search runtime, launch/supervision, evidence pipeline, AI client, store, CLI and test harness are Rust. Code that must run inside another ecosystem is confined to isolated artifacts loaded by the engine: the browser recorder (JavaScript executing in the page), runtime agents (such as the JVM agent), the TypeScript UI inside Tauri's webview, and external dependencies called through FFI (ONNX Runtime, tree-sitter grammars, system webviews). Optional language-server executables are external, user-installed tools. The engine requires no Node or Python runtime. Native Rust implementations of runtime agents (e.g. JVMTI, N-API or CPython extensions) remain possible later but are not the baseline.

“Latest standards” means the current stable specification and supported release, not pre-release protocols; experimental options are opt-in and never required for the default path.

### 6.4 Adapter contract

An adapter is a module (in 0.1, a built-in Rust crate) implementing the `adapter-api` contract. The model is **detect → plan → instrument → map**, with capabilities declared up front:

- **Detect:** given repository structure/files, return detections (stack/runtime/framework, confidence, evidence) and optional static enrichments (routes, components, config). No global side effects.
- **Plan:** contribute run-plan nodes or fragments (command, cwd, env, ports, health, dependencies, prep steps) for a detection, with the evidence that justified each field.
- **Instrument:** given a plan node and session context, return launch adjustments (additional args/env, agent artifacts, proxy/allowlist settings) and required capabilities. Must not edit source files (0.1).
- **Map:** translate raw events/attributes/static data into engine semantics (stage, labels, source references, link hints, framework context) and optionally propose labeled static enrichment for the UCM/search. Mapping must be deterministic and versioned.
- **Capabilities:** declare what the adapter enables for this repo and what it cannot do, with reasons; must resolve to truthful capability readout.

Contract requirements: an adapter failure is reported and isolated; detection never blocks reading; instrumentation must fail open; adapters provide a version and compatibility range for agents and protocols; the core does not know adapter names. Built-in adapters are registered by `app`. External adapter packages are reserved for the future (distribution/permissions not part of 0.1); the contract and versioning must not preclude them.

A **language provider** is a separate contract (§9.2). Providers contribute language facts to the UCM; adapters contribute framework/runtime knowledge and instrumentation. Everything in this section is optional for code understanding: removing every adapter must leave reading, UCM navigation, dependency analysis, search and AI context fully functional. Adapters may add enrichment to the UCM but cannot be required by queries or search.

Universal channels (preview proxy/browser recorder and OTLP ingestion) are built into the core. Framework-specific browser mapping (e.g. React) is an adapter layered on the generic recorder. Generic launch heuristics are a built-in “generic launcher” adapter/data pack; the core only needs the manual command path.

### 6.5 AI provider interface

The AI provider interface is separate from adapters: list/test models, stream a chat completion, handle cancellation/timeouts/errors. It never emits evidence. Provider profiles are configured in settings; keys live in the OS keychain; local endpoints are detected by loopback address. The brief builder and consent flow (§10) are core.

### 6.6 Data flows

1. **Open:** scan/classify files → language providers populate the UCM (grammar/text; optional LSP where installed) → chunk using UCM units → enqueue embedding → BM25 available immediately → semantic results as vectors complete. The UCM/navigation is usable before Start and without adapters.
2. **Start:** detection + saved plan → review/confirm → supervisor starts services/apps with session env and adapter injections → processes register through the gateway → session becomes active.
3. **Interact:** browser recorder starts an Action and span → trace context reaches backend via safe injection → runtime agents/OTLP continue the trace → gateway normalizes → evidence correlates → Action/story updates stream to the UI → stored.
4. **Search:** query tokens + query embedding → BM25 and vector candidates → hybrid ranking → grouped results → UI opens code; optional AI answer uses retrieved context.
5. **Explain:** target selection → brief builder (evidence + code + redaction) → provider client → streaming, labelled answer → stored locally.
6. **Stop/close:** supervisor drains/stops processes → session finalized → index and history remain; orphan cleanup runs on next start.

### 6.7 Concurrency and jobs

Tokio-based async core; CPU-heavy parsing and embedding run on bounded worker pools; language-provider jobs (including optional LSP child processes with timeouts/resource limits) update the UCM before dependent search/index jobs; SQLite writes are serialized through a store writer while reads serve the UI; large event streams are batched/coalesced; UI updates are throttled. Every background job is cancellable and reports progress through a job registry. Gateway/adapter/ingest queues are bounded (see §12). The UI never blocks on indexing, model load, process startup or AI requests.

## 7. Runtime and sessions

### 7.1 Run plan

A RunPlan is a DAG of nodes. Node fields: id, label, kind (app/service/database/other), command + args, working directory, env, ports, readiness check (TCP connect, HTTP probe, log pattern, Compose health), dependencies, lifecycle ownership (engine-owned or pre-existing), prep steps, evidence for each choice, and which adapter/rule proposed it. The plan stores a version/snapshot; a RunSession references the snapshot it used.

- **Detection sources:** adapters and the built-in generic launcher/data pack; repository files (manifests, Compose, Dockerfile, Makefile, package scripts, README instructions, language/tooling hints). Each proposed field carries evidence displayed in the plan UI. Ambiguous options are shown, not silently resolved.
- **Manual fallback:** when no confident plan exists, the user provides one command and directory (plus optional port/env). This is saved per project and reused; it remains editable.
- **Persistence:** plans live in application data, not the repository, in 0.1. A plan is keyed by canonical project path. (Exporting a shareable recipe into the repository is a future explicit feature.)
- **Change detection:** if detection changes after files change (pull/checkout), the engine informs the user and shows a diff against the saved plan instead of silently switching. Saved manual edits win.
- **Prep steps:** dependency install/build commands from detection are visible rows. They run as part of Start with logs. Engine never installs language runtimes, Kiri or system packages; missing prerequisites produce an actionable message. Prep steps can be disabled/edited.
- **First-run confirmation:** first time a plan is used (and after meaningful changes), the UI shows the exact commands, working directories and environment additions before Start proceeds. Confirmation is required; Start implies consent thereafter for that saved plan. This is the repository-code-execution boundary.

### 7.2 Session lifecycle and supervision

- **Start:** validate prerequisites → create RunSession with frozen plan snapshot → allocate/validate ports → start dependencies in order → health-check → start apps → inject env → attach agents. UI shows per-node progress and readiness. A node failure surfaces the tail of its logs and can stop dependents.
- **Processes:** each node runs in its own process group; stdout/stderr streamed to the log store and process pane. Crash events, exit codes and restart actions are visible. Auto-restart is not enabled by default.
- **Ports:** preferred ports come from the plan; conflicts are detected and an alternative is proposed; resolved port values are injected via env. No silent fallback that makes the app unreachable from its own preview.
- **Stop:** send SIGTERM to engine-owned process groups, wait a grace period, then SIGKILL; stop only Compose services this session owns; never stop pre-existing services. Mark session stopped and finalize evidence. Closing the app performs the same cleanup with a persistent "session was running" record. If the engine is killed, the next launch detects markers and verifies ownership before offering cleanup; unrelated processes are never killed.
- **Isolation:** project processes receive session env and configured injections; they do not receive engine credentials beyond the session ingest token. The preview iframe cannot call Tauri IPC. The write-only ingestion token is scoped to the session; no engine read API is exposed to pages.
- **One active session:** the session state machine is `starting → running → stopping → stopped/failed`; only one session is active per window. UI disables conflicting actions and says why.
- **Persistence:** session metadata, plan snapshot, process log summaries, Actions and evidence are stored per project. Full log retention is bounded (see §11).

### 7.3 Preview

- For HTTP-serving web frontends, Engine starts a preview proxy on a separate loopback origin and embeds it in the App pane via iframe. The proxy forwards HTTP and WebSockets (HMR) to the frontend dev server, injects the recorder script into HTML, serves the recorder endpoint, and removes/adjusts headers that would block the local iframe (`X-Frame-Options`, `Content-Security-Policy` frame-ancestors, and injection-related CSP directives) **only** in this loopback preview context. It does not rewrite application code. Paths/headers are preserved as far as practical.
- The proxy is a best-effort transparent environment. Cookie Domain/Secure handling and redirects/absolute URLs are rewritten only where needed and documented; applications with complex external auth flows may not embed cleanly. "Open externally" remains available; backend evidence still works through OTLP/runtime agents (browser actions require the preview in 0.1).
- The injected recorder must not break strict CSP pages; proxy adjustments and a status check make injection success/failure visible. If the page can't be instrumented, the Story starts from backend evidence and the capability says so.
- Non-web projects use the terminal/process pane. Commands executed in Engine's terminal can be turned into Actions; commands invoked elsewhere are not captured. Native GUI apps can be launched and observed at process/log level in 0.1; no GUI-level action capture.

### 7.4 Capability readout

Capabilities are computed per project and session from detected plan, available agents, and successful channel setup, and are displayed in the header/popover with reasons:
- Reading/understanding/search state: grammar/text baseline, optional LSP servers and their semantic depth, UCM/index coverage;
- launch support (detected plan / manual);
- browser instrumentation (preview + recorder status);
- OTLP ingestion available;
- runtime adapter(s) and frameworks;
- cross-boundary correlation state;
- AI provider configured/not.
The readout updates when things fail (e.g., recorder injection blocked, agent not attached, model unavailable). UI never presents a capability that is not actually functioning.

## 8. Evidence and instrumentation

Runtime evidence is an additive layer on top of universal code understanding. The UCM, navigation and search (§9) work with nothing in this section present; a capture source adds observed Steps and may link them to UCM nodes. The browser recorder and OTLP are generic standards-based channels; runtime/framework adapters are optional depth.

### 8.1 Model

- **Action:** `id` (ULID), `session_id`, kind (`ui`, `inbound_request`, `command`, `background`, `other`), label (human-readable), trigger description, root trace ids, start/end timestamps, duration, status, optional handler source refs, root provenance, metadata.
- **Step:** `id` (span id), `trace_id`, `action_id`, `parent_step_id`/tree, `links` (span links with link provenance and reason), `kind` (ui.event, http.client, http.server, method, db.query, cache, queue.publish, queue.consume, cloud.call, process, log, error, other), `stage` (UI, Network, Backend, Data, Cloud, External, Process), name, service, process id, language/runtime, status/error, start timestamp, duration, attributes (namespaced; OTel semantic conventions), source ref (definition), call-site frames, all frames, values (payload references), source resolution, adapter/agent version, raw-evidence reference.
- **SourceRef:** repo-relative path, start/end line/column, optional symbol/qualified name, language, resolution (`direct`/`mapped`/`inferred`/`unknown`), origin adapter, file content hash at capture.
- **Frame:** function, file, line/column, module, application-code flag.
- **Payload/value:** media type, size, content hash/blob reference, redaction state, truncation marker; sensitive values never stored unwrapped.
- **Timestamps:** UTC wall clock for ordering + agent-reported durations for measurement. Durations are authoritative for step timing where available.
- **Raw evidence:** the normalized event plus enough original attributes/payload references to inspect what was received; bounded.

The story is derived from this model by a deterministic story builder (grouping library steps, selecting the human-readable spine, ordering, nesting) and tested with golden fixtures. The raw evidence view is always available and no observed step is permanently hidden—collapsed groups can be expanded.

### 8.2 Action formation and correlation

- The **outermost trigger** creates an Action: a browser user event starts the Action and its root trace; an inbound request with no linked parent becomes its own Action; an engine-terminal command is an Action; background requests with no user gesture become their own Actions labelled `background`, never attributed to a recent click.
- A browser Action can contain multiple traces (e.g. several fetches, or failed propagation). Each backend server span whose trace joins an existing Action attaches so the Action is not duplicated. If an agent/OTLP root arrives first and a browser root later joins it, the engine merges them using the trace identity; otherwise they remain separate with an inferred link.
- **Propagation:** W3C `traceparent`/`tracestate` across browser fetch/XHR and supported backend instrumentation; context is forwarded across services, queues and async work per OTel semantics. Queue consumers may finish after the Action's UI trigger ended; span links and late events update the Action and are labelled as occurring after the response.
- **Inferred links:** only when evidence is unambiguous (method + path, time window, service identity, causality direction). Stored with reason and confidence, shown distinctly, never used as the sole basis for claiming a step happened. A browser request with no matching backend span shows the observed client step and an explicit "no backend trace observed" note; the engine does not invent a server step.
- **Late/sparse events:** the store updates Actions idempotently (dedupe by trace/span ids); UI streams updates; retention pruning applies after the fact.
- **Merging rules** are conservative and logged: no merging solely on timing if multiple candidates match; prefer propagation; record ambiguity.

### 8.3 Source resolution

- **Browser:** source maps (external or inline, Source Map v3) map generated bundle positions to original TS/JS/JSX; stack traces identify the handler/fetch call site. Dev servers that provide maps are preferred. No source maps → resolution `unknown` (the step still appears). React adapter can add component/handler metadata from the development runtime; it marks whether the mapping is direct or inferred.
- **JVM agent:** class line tables and method metadata give `direct` definition locations; stack frames give the call site. Generated proxies/CGLIB/lambdas are mapped to their underlying source definition when the runtime/agent exposes it; otherwise `unknown`. Source roots and project boundaries classify application vs library code.
- **OTLP/universal:** if spans carry OTel code attributes (`code.*`) or engine extension frames, use them (`direct`); otherwise `unknown`. Static route mapping from an adapter may supply an `inferred` source.
- **Framework/static mapping:** route tables, component trees and manifest/config semantics can map an observed network request or event to source locations as `inferred`, clearly marked. Static context never becomes a Step.
- **Caller:** a Step's frames and optional call-site source let the UI show *“called from”* in addition to the definition. Library frames are collapsed by default.
- **UCM links:** a resolved source location is linked to UCM nodes/edges so the Story can offer go-to-definition, callers/callees and dependencies for observed code. This is navigation help; UCM facts never become Steps.
- **Library/app boundary:** adapters and plan roots declare application roots; the reader knows dependencies/vendor directories. Library steps remain in raw evidence and can be expanded.
- **Drift:** each SourceRef records the file content hash at capture. If the file has changed, old history shows a drift warning and does not highlight a wrong line silently; the recorded snippet/evidence remains viewable.
- **Line/column conventions:** 1-based display lines; columns normalized by the engine; UI displays repository-relative paths unless opening the file.

### 8.4 Capture channels

**A. Generic browser recorder (universal web path).** A small, versioned JavaScript agent, injected by the preview proxy into every previewed HTML document before application code. It:
- starts an Action on clicks, submits, Enter on form fields and history navigations; groups input events into sessions (not one Action per keystroke); ignores noisy events (mousemove, scroll);
- records fetch/XHR/WebSocket requests and responses (metadata always; bodies only with value capture), JS exceptions and `console.error`;
- creates W3C trace context for the Action and injects trace headers only where safe: same-origin requests via the preview proxy or origins explicitly allowlisted by an adapter. It must not add headers to arbitrary cross-origin requests when that would trigger a CORS preflight failure; such requests are left alone and correlated as `inferred`;
- captures JS stack traces and requests source maps for mapping;
- batches events to the preview proxy's write-only engine endpoint and flushes with `sendBeacon` on unload where possible;
- is removable/disabled and reports its injection and capability status.
Limits in 0.1: only inside the preview pane (external browser capture is future); source mapping depends on available source maps; cross-origin backend calls cannot always be safely instrumented and may remain inferred. The capability readout states these.

**B. Runtime agents (deep paths).** Language-specific adapters attach an agent at launch (e.g. JVM `-javaagent`), without source edits. Requirements:
- emit OTel-compatible spans for context propagation, with source frames/call sites and engine extension metadata via the engine ingest path, correlated by trace/span id;
- instrument user-code methods at entry/exit (definition location, call-site stack), exceptions/errors, and framework boundaries; integrate with standard OTel auto-instrumentation for HTTP servers/clients, SQL, queues and SDKs instead of duplicating transport instrumentation;
- declare version/protocol compatibility; serialize/handshake with the engine; apply depth/span caps; fail open; expose whether the agent is attached and healthy;
- use OTel semantic conventions for library spans; engine-specific attributes are namespaced and stable.
- Avoid duplicate/looping spans when both agent and OTel instrumentation report the same method; define suppression/join rules and test them.
- Performance: agent default configuration includes caps and filtering; overhead is benchmarked on fixtures before release (§12).

**C. OTLP ingestion (universal deep-ish path).** The gateway accepts OTLP over HTTP/protobuf, HTTP/JSON and gRPC from any process that already has OpenTelemetry instrumentation, authorized by the session token. Spans are mapped to Steps, preserving trace/span/parent/links, timing and OTel attributes. Source is used when instrumentation provides code attributes/frames; otherwise `unknown`. This path requires no Engine adapter and is documented as the escape hatch for unsupported stacks. The engine may offer setup guidance for enabling OTel, but does not modify the project.

**D. Baseline.** Process lifecycle, exit codes, ports, allocated pids, stdout/stderr and log events are observed for every launched project. There is no root/eBPF/syscall capture in 0.1; non-web projects without an adapter or OTel show baseline evidence only, and the capability readout says so.

**E. Cloud and external calls.** Outbound calls reported by runtime instrumentation (HTTP client, cloud SDK) are Steps (external/cloud stage) with their URL/host and attributes. 0.1 does not include cloud-resource semantic adapters, IaC-to-resource linking, or provider-side traces; those are future adapter work (§14) and must follow the same evidence/provenance rules.

**F. Deep inspection (deferred).** Statement-level execution stepping, locals and branch introspection are future features using each runtime's debugger/DAP behind an on-demand, opt-in "deep inspect" mode. They are not part of 0.1 and are never required for the default story; the method-level default remains evidence-based and always-on subject to caps.

**G. Future universal capture (post-0.1).** Optional OS-level and profiling channels can extend coverage with fewer per-runtime adapters: OpenTelemetry eBPF Instrumentation (OBI) for zero-code protocol spans across JVM, .NET, Go, Python, Ruby, Node, C/C++ and Rust on Linux (with explicitly approved elevated privileges/capabilities); OpenTelemetry Profiles (public alpha) and JFR/async-profiler/eBPF profiling for sampled line-level performance data; and WebDriver BiDi for standard external-browser capture. Each is separately opt-in and permissioned, ingests through the same evidence model, and is labeled as sampled/observed where relevant. None is part of 0.1; they are evaluated after the runtime adapters and UCM are stable.

### 8.5 Values, redaction and privacy

- **Always captured (where the source provides it):** step identity/timing/status, service/process, routing metadata (method, path template, status), SQL statement templates with literals masked, error type/message (redacted), source locations/frames, adapter/capability data. HTTP header names may be stored for structure; sensitive values are not.
- **Values mode (off by default, toggled per session):** request/response bodies (text content types), SQL bind parameters, query parameter values, and similar payload data, still redacted, size-capped and local-only. The UI clearly indicates when values are being captured. Disabling stops new capture immediately.
- **Redaction is always on and deterministic:** Authorization/Cookie/Set-Cookie and common token/password/secret fields; configurable patterns; project-specific deny rules; textual secret heuristics. Redaction is applied at capture time before storage and before any AI context; it is unit-tested. If in doubt, redact.
- **Payload history:** bodies are stored once per content hash; binary content is metadata-only; oversized payloads truncated with an honest marker. Values are pruned with sessions.
- **AI:** only the brief builder may read evidence; context is redacted and, for remote providers, previewed/consented before sending. Values included only when values mode is on, and can be excluded for a given explanation.

### 8.6 First adapters and extension path

0.1: generic browser recorder, OTLP ingestion, the JVM runtime adapter (method-level user code, line tables, errors, call sites) and an optional Spring Boot framework enrichment used for the reference fixture. The JVM adapter is framework-agnostic and must pass its tests on a plain JVM fixture; removing the Spring enrichment must not affect reading, the UCM or search. The JVM adapter is the reference implementation for the contract and its test fixture. Next wave: Python runtime adapter (also the first non-web/CLI deep proof), Node/TypeScript, .NET, then Go, Ruby, PHP, Rust, C/C++; more framework mappings; cloud adapters and provider-side traces. New runtime adapters must not require core changes and must pass the adapter contract suite. Adapter distribution beyond built-ins is deferred, but the contract is designed to allow it.

## 9. Universal code understanding and search

Universal code understanding is a core, framework-independent subsystem. It starts building as soon as a repository is opened — before the project is run and before any runtime or framework adapter is involved — and covers every file the reader accounts for. Language-specific facts are supplied by **language providers** and lowered into one neutral graph, the **Universal Code Model (UCM)**. Navigation, analyses, search, AI context and the UI query the UCM; none of them contains a framework branch.

### 9.1 The Universal Code Model (UCM)

- **Shape.** A language-neutral graph:
  - **Nodes:** files, modules/packages/namespaces as providers expose them, types (classes/interfaces/enums/structs/traits normalized to one kind plus attributes), functions/methods, fields/variables when reliably extractable, documentation sections, and structured configuration/infrastructure entities.
  - **Edges:** contains/member, imports/depends-on, defines, references, calls, extends/implements, documents, and configuration references. Edges may be resolved or unresolved/candidate.
  - **Attributes:** namespaced, provider-specific properties (language, the language's own kind label, modifiers, signature text, module path). The core schema does not gain language-specific columns.
- **Fact provenance and confidence.** Every node and edge records its provider origin (`grammar`, `lsp`, `text`, optional adapter `enrichment`, future index providers) and a confidence:
  - `resolved` — language-server/compiler-quality name resolution;
  - `syntactic` — structurally exact from a grammar, with name resolution not established;
  - `heuristic` — inferred by pattern/name or supplied as adapter enrichment.
  UCM facts are static. They never carry runtime-evidence meaning or claim that something executed.
- **Queries and analyses (language-agnostic, deterministic):** symbol outline for a file or project; definition lookup; find references; callers/callees and call hierarchy where a provider supplies them; import/module/package dependency graph and reverse dependencies; impact set for a symbol, file or module; architecture summary by module/package/language; symbol-name search; and the deterministic neighborhood used by search/AI context (callers, callees, imports, referenced types, related documents).
- **Independence.** The UCM crates depend only on core domain types — not on adapters, runtime evidence or AI. Adapters may add labeled enrichment (for example an HTTP route → handler relationship, a UI component membership, or a table reference), but the UCM and every query above must work with adapters removed. Grammar, text and LSP providers are language providers, not framework/runtime adapters. The universal guarantee is about this mechanism: every file is inventoried, every language with a provider gets structural facts, and every other file remains text-searchable. Semantic depth varies with available providers and is reported, never faked.
- **Identity, updates and storage.** Node/edge identities are anchored to project-relative paths, source ranges and symbol/provider keys; facts record the file content hash and provider/version. Watcher events rebuild the impacted facts incrementally, and UCM updates land before dependent views/search jobs run. The graph and provider metadata are stored locally as derived, rebuildable data. Source files are never modified. When a provider cannot resolve something, the unresolved fact is kept with lower confidence instead of being silently promoted.
- **Linking to evidence.** Runtime Steps reference source locations. Where possible the engine resolves those locations to UCM nodes, so the UI can offer definitions, callers/callees and related code for an observed step. This linking is additive: it does not turn UCM facts into runtime evidence, and the UCM does not need evidence to exist.

### 9.2 Language providers

A **language provider** contributes language facts to the UCM. Its contract is separate from the runtime/framework adapter contract: a provider knows languages and file formats, never frameworks or runtime instrumentation. Providers declare supported languages/file kinds and capabilities (syntax/structure, symbols, references, calls, types, docs). They run during repository understanding, are read-only, and failures are isolated and reported per provider/language. Provider output is merged into the UCM with provenance and confidence; a provider never overwrites higher-confidence facts without retaining the disagreement.

- **Bundled grammar provider (self-contained).** A grammar registry of bundled tree-sitter grammars plus query packs supplies syntax-level facts: definitions/scopes, classes and other type structures, imports/includes, doc comments and signatures, lexical references/call candidates, module boundaries, Markdown sections and structured config/IaC entities. Language detection uses extension, filename, shebang and content hints. Grammars are data: adding a language/updating a grammar is packaging, not core code. A broad 0.1 pack targets mainstream programming languages, shells, SQL, markup/styles, data formats and infrastructure/config formats (the exact packaged list is validated in M1; any file without a grammar remains text-indexed).
- **Optional LSP provider (standard semantic enrichment).** A Rust LSP client implementing the Language Server Protocol (3.17+) can use language servers already installed on the user's machine to add resolved facts: definitions, references, call hierarchy, document/workspace symbols, type definitions/information and hover documentation. Results merge into the UCM with origin `lsp` and confidence `resolved`. The engine detects and offers known server commands and lets the user configure/enable a server per language; only user-enabled or user-configured commands are started, it never downloads servers automatically, never auto-runs a server binary supplied by the repository, and treats servers as user-installed developer tools. It issues only read-only requests (no edits, rename, formatting or arbitrary workspace commands), starts servers lazily for the project, applies timeouts/resource limits, keeps them scoped to the workspace, stops them with the project, and degrades to grammar/text facts with a visible reason if a server is missing, crashes or times out. LSP is optional; the engine and UCM must work without it.
- **Text provider.** Unknown/unsupported languages and partially indexed files still receive path/line/token facts and full-text indexing. No semantic claims are made for them.
- **Adapter enrichment (optional).** Framework/technology adapters may add static, labeled enrichment to the UCM after it exists (e.g. route → handler, UI component membership, table usage). Such edges are marked as enrichment/heuristic, isolated, and removable. They are never a prerequisite for reading, navigation, dependency queries, search or AI context; the UCM and language-provider registry do not import adapter crates.
- **Future providers.** Standard index formats such as SCIP/LSIF, additional grammars, self-contained semantic resolvers (for example stack-graph-style name resolution), and other read-only language providers can plug in through the same contract while preserving provenance/confidence and the adapter-free guarantees.
- **Visibility.** The UI and capability readout list which language providers are active, which grammar languages are available, which LSP servers were detected/configured, and the reason when semantic depth is unavailable. No hidden provider installation or network fetch occurs.

### 9.3 File accounting and indexing pipeline

Opening a project creates/updates a project record and starts a scanner. The scanner walks the canonical project root, classifies every regular file, records its state and feeds language providers. The user can see the whole accounting in an Index report (counts by state, reasons, per-file details, provider coverage) and include/exclude ignored trees.

| State | Meaning |
|---|---|
| `parsed` | A grammar parsed it; structure/symbol facts were extracted; text is indexed. |
| `indexed-text` | No applicable grammar (or a parse-free format); content is indexed for BM25 and embeddings. |
| `catalogued` | Metadata only, with a reason: binary, media, archive, oversized, unsupported. |
| `excluded` | Omitted from content indexing by policy (VCS ignore, vendor/dependency defaults, user exclusion); still listed with the reason and can be included by toggle. |
| `error` | Read/decode/parse failure; still listed; error reported per file. |

- VCS-internal metadata (`.git`) and Engine's own data are not source and are not treated as files to index.
- Ignore policy defaults to the repository's VCS ignore rules plus generated/dependency directories; this is visible and toggleable. Files from ignored trees are still catalogued so nothing is invisible; including them removes the exclusion for content indexing.
- Text detection uses content sniffing plus extension. Decoding handles UTF-8, BOM-marked UTF-16 and detected legacy encodings with replacement for invalid bytes; the original bytes are never modified. Binary detection and size limits are explicit and reported.
- The watcher (`notify`-based, debounced) updates changed files incrementally. Content hashes make updates idempotent and let the index survive restarts. Symlinks are not followed outside the root; submodules are treated as directories (not fetched). Large text files above a configurable cap are catalogued or partially indexed with a clear marker and reason; binary/archive/media contents are not expanded in 0.1.
- All derived state (parse facts, UCM, chunks, vectors, FTS) is rebuildable and separate from source files. A “Rebuild index” action and per-project index deletion exist.

### 9.4 Symbols, relationships and analyses

- Grammar providers extract definitions (functions, methods, classes, interfaces, components and other type structures), doc comments, signatures and imports with source ranges and qualified names, plus lexical reference/call candidates. The LSP provider adds resolved facts where available; the UCM keeps both and ranks by confidence, preserving ambiguity.
- Relationships (imports, call candidates, container/membership, references) are heuristic when grammar-derived and labeled as such. They are real code-navigation aids, but they are never runtime evidence and never presented as observed execution.
- Docs and infrastructure formats are first-class: Markdown sections, OpenAPI documents, SQL DDL, Compose/Kubernetes/Terraform definitions, notebooks, READMEs and configuration files are chunked/structured semantically where a provider or structured parser allows.
- Analyses derived from the UCM include symbol navigation, references, call graphs (where providers supply resolved calls), dependency/reverse-dependency graphs, impact sets and architecture summaries. Each result exposes provider origin/confidence so that a syntactic call candidate is visually different from an LSP-resolved reference.
- UCM facts are updated incrementally when files change; historical source references use stored content hashes (see drift handling in §8.3). Static enrichment from adapters is optional and labeled wherever it appears.
- Search, exploration, AI context and runtime-step source linking all query this one model. There is no separate framework-specific understanding path.

### 9.5 Search documents and chunking

- Documents are built from UCM units, not fixed sliding windows: function/method bodies, classes/types (with member summaries), components, endpoints, Markdown sections, config blocks, and file headers for units without symbols. Very large functions are split with overlap; the cap is well below the model's 8K context (target chunks roughly 200–1,000 tokens).
- Each document carries: repository-relative path, language, qualified symbol name, signature, doc comments, the code, relevant imports, and UCM context (callers/callees/references, routes, tables, config references) when available, with confidence. Markdown/docs use headings/paths. Unknown-language files fall back to path plus line chunks.
- Documents have stable ids derived from path + range + content hash, so re-indexing reuses unchanged vectors. Chunks include the original text for display; snippets are produced from the stored source (and checked against file drift for history).
- Chunk metadata, UCM graph version, model id/version, prompt/template version and schema version are recorded. Changing any of those invalidates exactly the affected vectors, not the whole index or source.

### 9.6 EmbeddingGemma 2

- **Model:** `google/embeddinggemma-2`, text-only configuration. The 270M text backbone is used; the vision/audio encoders are not loaded in 0.1 (the full model is 740M). The model supports 100+ languages and code; its documented code-retrieval task prefix and document format are used exactly. Native output is 768-d; vectors are Matryoshka-truncated to 256-d and L2-normalized after truncation. The 8K context supports the chunk strategy.
- **Runtime:** ONNX Runtime through Rust (`ort`) on CPU; no GPU requirement. The model is lazy-loaded, uses configured thread limits, and is unloaded after idle. Per the model card, inference must never use fp16; the packaged artifact is bf16/fp32 or a validated quantized build selected by retrieval evaluation on our fixtures in M1. Tokenization uses the official tokenizer files and the model's prompt templates.
- **Acquisition:** downloaded from the pinned, licensed ONNX conversion repository (`onnx-community/embeddinggemma-2-ONNX@daa72c51243991dfcaf9f9137d2c573d8f7790c0`; base checkpoint `google/embeddinggemma-2@f9972ac22e696a105c482202646979e33e4b5a1e`) after the user requests semantic indexing, with per-file size and SHA-256 verification; license (Apache 2.0), source and both revisions are shown. The official Google checkpoint ships safetensors rather than ONNX, so the conversion is the runtime artifact and the base remains recorded. The app also accepts a user-provided local model directory after verifying expected files/checksums; no silent model updates. If download or load fails, BM25 search continues and the UI shows the semantic-search status and a retry/setup action.
- **Storage:** vectors are stored with metadata in the local store and loaded into an in-process vector index; the index is rebuildable. 0.1 uses exact/SIMD search for typical repositories and can switch to an approximate index (e.g. HNSW) above a configured size behind the same interface, without changing retrieval semantics.
- **Evaluations:** a fixed retrieval set (Swedish and English questions, exact identifiers, quoted literals, regexes, short keyword queries, unknown-format content and multi-hop “fetch data from X and send it to Y” questions) is used to select the validated artifact, chunk limits and ranking parameters, and to guard regressions. The M1D quantized-vs-fp32 run is recorded in the [search README](../../../crates/search/README.md); the embedding model is never called over the network.
- **Provider boundary and candidate models.** The embedder sits behind a provider interface so retrieval quality can improve without changing index/UI APIs. EmbeddingGemma 2 remains the 0.1 default. Code-specialized open-weight embedders (dense or learned-sparse) can be evaluated later on the same metrics; they are optional local models and must satisfy the same license, offline and privacy rules. Index versions record the embedder and prompt so models can change without corrupting cached vectors.

### 9.7 Hybrid retrieval

- **Lexical:** SQLite FTS5 BM25 with code-aware pre-tokenization — camelCase/snake_case splits, paths, extension-like tokens, doc words — while preserving exact identifier/path matching as a strong signal.
- **Semantic:** query embedding (code-retrieval task prefix) against the vector index; K-nearest over chunks.
- **Exact and regular-expression search:** a direct literal/regexp path over indexed text (same ignore rules) is always available alongside scoring; quoted identifiers and patterns find exact matches regardless of model quality. Short keyword queries are first-class rather than degraded embedding queries.
- **Fusion and ranking:** weighted rank fusion of lexical and semantic candidates, boosts for exact symbol/path/signature matches, UCM-resolved references and adapter-provided route/component metadata, and grouping by symbol/file with the best snippet per group. The 0.1 evaluation selected semantic priority for natural-language queries (semantic weight 1.0, lexical weight 0.05, token-overlap boosts scaled down for long queries, non-positive lexical candidates ignored); exact identifier/literal/regex modes stay independent of this weighting. Duplicate/overlapping chunks are collapsed. Results always carry file, symbol, line range and the code snippet; exact-match/confidence signals are visible. Search modes that use the AI answer layer remain optional and are displayed above, never instead of, code results.
- **Optional rerank:** an interface-based stage after fusion, disabled in 0.1. Generic cross-encoders are not assumed to improve code retrieval (external code-retrieval benchmarks report they can hurt); any reranker must show a measured gain on the Engine evaluation set before it can be enabled.
- **Multi-hop questions:** 0.1 relies on UCM-enriched document context (callers/callees, routes, table names, references); a second-stage retrieval/reranker over candidate neighborhoods remains evaluation-gated and is not enabled. Recorded-Action links for symbols are computed from evidence when results are shown, not fabricated into the index.
- **Availability:** BM25 is usable immediately after indexing; semantic results stream in as vectors finish, with an explicit index coverage state. Search works with the project stopped and with no adapters or LSP servers. Results never block on AI.
- **Quality bar:** the evaluation fixtures include an unknown-language file, exact identifiers, Swedish natural-language queries, short keyword queries, literal/regex cases, and multi-hop questions; acceptance is defined in §4.3. Retrieval quality is measured, not assumed; any alternative embedder or reranker is gated on this evaluation.

### 9.8 Index and provider lifecycle

- Understanding and indexing run in background jobs with progress, cancel and per-file error reporting. The UI shows UCM provider/index/model state; search remains usable during indexing with an honest coverage indicator. Rebuild and delete are available; embedding is batched and incremental by content hash; watch events coalesce.
- Language providers are managed separately from runtime instrumentation: grammar/text providers run in-process; optional LSP servers are child processes with capability negotiation, timeouts, restart limits and workspace-scoped roots; they stop on project close. Provider availability degrades independently.
- Per-project derivations are keyed by canonical path; model/prompt/schema versions are recorded. The store can be backed up/migrated as a whole (§11).
- Resource limits: bounded queues, batch sizes and memory caps; the UI thread never performs parsing/embedding. The model is unloaded when idle and reloaded on demand.

### 9.9 Limits of universal understanding

Engine accounts for all files and has a universal understanding mechanism, but it does not claim compiler-perfect semantics for every language in 0.1. Everything starts with the same UCM provider system: grammar-derived structure is syntactic; resolved references/types/call hierarchy depend on a language server being available and healthy; some languages have no bundled grammar or no LSP server; syntax-level call candidates can be ambiguous. Those facts are labeled with their origin/confidence and are never passed off as exact. Binary files, compiled artifacts, archives, images/audio/video and PDFs are catalogued, not content-indexed (multimodal indexing is future work using EmbeddingGemma 2's other encoders). Oversized files may be partially indexed with a reason. Generated files can be included but may add noise. Static structure and relationships are heuristic where not resolved. None of these limits permits silent omissions: the Index report and provider status state what is available and why.

## 10. AI explanation layer

### 10.1 Providers, profiles and keys

- **Profile types:** OpenAI-compatible (base URL, model, optional API key; chat completions with streaming), Anthropic Messages (API key), Google Gemini (API key). Local endpoints use the OpenAI-compatible profile (e.g. Ollama, LM Studio, llama.cpp server, vLLM, Strata) and need no key unless the local server requires one. The user chooses a default and may switch per explanation.
- **Configuration:** provider profile forms include names, base URL, model (fetched where the provider supports listing, otherwise typed), timeout, and a "Test connection" action. The test sends a minimal harmless request (and may list models) and never repository data. If streaming is unsupported by an endpoint, the client falls back to a non-streaming request with progress; the answer is still labelled.
- **Keys:** stored in the OS keychain (Linux Secret Service/KWallet, macOS Keychain). If no keychain is available, a key is held for the session only and not persisted; there is no plaintext key fallback. Keys never enter the database, logs, diagnostics exports or prompts to other providers. A key is sent only to its own configured endpoint.
- **Local vs remote:** any endpoint whose host is not loopback is treated as remote. The provider sheet marks this; remote use follows the consent rules below. No provider is configured by default and no AI feature calls anything on startup.

### 10.2 Context builder (what the model sees)

- The brief is assembled by Engine from evidence and code, deterministically: the requested target (Action/step/selection/file/search results), the relevant observed steps with timings/status/labels/provenance and source references, selected code excerpts (function-level context where possible, plus enough surrounding lines), deterministic UCM neighborhood context (callers, callees, imports/references, provider/confidence labels), optional frames, SQL templates and — only if values mode is on and the user has not excluded them — redacted values. Search-answer briefs include the retrieved snippets and their locations.
- The brief never includes: API keys, engine/session tokens, environment variables, unrelated files, whole-repository dumps (unless the user explicitly selects a file/definition), unredacted secrets, or hidden evidence. The redaction pipeline runs before the brief is created and again before display.
- UCM context is deterministic and labeled with provider/confidence; the model may explain it but never defines or changes UCM facts.
- A token budget derived from the configured model sizes the brief: user code and the selected step are prioritized; larger context is shortened with an explicit marker. If the requested explanation genuinely does not fit, the UI says why and offers a narrower target rather than silently truncating the essential evidence.
- System instructions require plain-language explanation for an unfamiliar developer, use only the supplied evidence/code, cite `path:line` for claims, state when evidence is insufficient, and never invent steps. The answer language follows the user's interface/query language unless they choose otherwise. The model is not given tools, function calling, shell access, or authority to alter provenance or UCM/provider facts.

### 10.3 Trigger, consent and egress

- AI is off until a provider is configured. All calls are initiated by an explicit user action on a target (button/menu/shortcut). There are no background summaries, warm-up requests with repo data, or automatic re-ask loops.
- **Remote providers:** before sending, the UI shows the provider/model, the sources to be included and the context summary/preview; the user confirms. The confirmation can be remembered for that provider for the session or persistently, but the send remains an explicit action each time. A prompt to review context is available even when a preference disables the repeated dialog.
- **Local endpoints:** the UI still shows what is sent and marks it local; the destructive/remote consent dialog is not required for loopback. A local server on a LAN address counts as remote.
- Nothing is sent when a provider fails validation. TLS certificate validation is not disabled. The engine's own server never proxies AI requests beyond making the direct configured call.

### 10.4 Output, citations and storage

- Answers stream into the AI sheet, labelled **AI-generated**, with provider/model. Citations are rendered as clickable source references; citations that do not match supplied sources are flagged. A "Sources used" list shows the exact files/steps included. Follow-up messages stay within the same target/context unless the user changes it; each send is explicit.
- Answers are stored locally with their target (Action/file/etc.) for later review and are deletable. They are stored separately from evidence, never indexed as evidence, and excluded from diagnostics by default. The user can clear AI history.
- The evidence panels remain visible alongside the answer; the story, code highlighting and citations are the primary paths, and the AI text is never the only representation of what happened.
- Optional search-answer mode uses the top retrieved code documents and cites them; the actual ranked code results remain present below/alongside.

### 10.5 Failures and limits

- Distinct, actionable errors for: no key/not configured, unreachable endpoint, TLS failures, authentication failure, rate limit/quota, context too long, unknown model, malformed/empty response, cancelled request, local runner not running. Timeouts and cancel work for streaming. One explicit retry is available; no automatic retry loop spends quotas.
- AI cannot edit files, run commands, execute tools, create adapters, or change the recorded flow. It has no repository write access. It may be wrong; the UI says so and points to evidence. The system never presents AI prose as observed fact.
- 0.1 does not bundle a local chat model (the user runs/points to one), does not offer provider-side browsing/tools, and does not send data to more than one provider per request. Provider-specific features are not required; a plain chat completion is the contract.

## 11. Data, privacy and security

### 11.1 Data location and ownership

- Application data lives in the user's profile (on Linux, XDG data/cache/config directories; on macOS, Application Support/Caches/Preferences) under the working application id. The final brand may change directories; a migration path is maintained. Directories/files are user-only permissions. All data stays on the machine unless the user explicitly sends an AI request or initiates a model download/update check.
- Data groups: SQLite database (settings, projects, plans, sessions, Actions, Steps, frames, source references, UCM nodes/edges/provider metadata, index metadata, chunks, vectors, AI answers), content-addressed blob store (payloads/snippets/source maps where captured), parser/search caches, logs, model cache, grammar assets (bundled), diagnostics.
- Source files are read-only to Engine. Run plans, settings, index and evidence are in application data in 0.1. Removing project data never touches the repository.
- No account system and no server-side storage. There is no telemetry. Crash/diagnostic reports are written locally and exported only by explicit user action, with secrets/values excluded by default. Update checks, if present in a later version, are opt-in.

### 11.2 Database and retention

- SQLite in WAL mode with a schema-version table and forward-only migrations. Before a migration the store is backed up so a failed upgrade can be recovered; derived tables can be rebuilt. Inserts/updates are idempotent by trace/span/action identity. The blob store is content-addressed and deduplicated.
- **Default retention:** session evidence, recorded payloads and AI history are pruned after 30 days or when a project's stored evidence exceeds 2 GB, whichever comes first; pinning protects individual sessions/Actions, and pruning removes the oldest unpinned data. Project settings and the rebuildable index persist until the project is removed. Logs and diagnostics are size-capped. The user can change retention, prune now, or delete per-project/all data. Source files are never deleted.
- Values are off by default, redacted, truncated to a per-payload cap and stored locally. Headers/secrets follow §8.5. Index content and source snippets are stored locally for search/display; AI history is local. Every deletion path removes the associated blobs and derived rows.
- If the store is unreadable/corrupt, the engine reports it and offers recovery from backup or a clean rebuild of derived data; it must not silently discard evidence or source.

### 11.3 Local service security

- The gateway binds only 127.0.0.1/loopback; no remote bind option in 0.1. Ports are ephemeral. A random per-launch/session token authenticates ingestion; OTLP endpoints require it. The preview proxy is a separate loopback origin with session-scoped access; the previewed app has no Tauri IPC access. Host and Origin headers are validated, CORS is deny-by-default, and cross-site requests cannot read responses. A DNS-rebinding attack against the gateway must not work without the token/Host allowance; tests cover this.
- Agent/recorder ingress is write-only for session events/evidence. No engine read API is exposed to a page or project process; UI queries use Tauri IPC. The recorder token being discoverable by the project's own code is acceptable because it grants only event submission to that session; engine data cannot be read with it.
- The UI's CSP disallows remote scripts/content; external links open in the system browser after validation. The engine's sockets/tokens and AI credentials are never exposed to the webview's project content.
- Network egress: none except explicit model download, explicit AI requests, and update checks if enabled later. There is no crash-reporting endpoint or analytics SDK. The local model download host is the official model repository; URLs/checksums are pinned.

### 11.4 Running repository code

- Starting a project runs code from the repository with the user's privileges. First-run confirmation shows exact commands, directories and injected environment; a changed plan is shown before it runs. Engine never elevates to root, does not install system packages/toolchains, and does not use eBPF or privileged tracing in 0.1.
- The engine does not automatically execute arbitrary instructions found in READMEs without showing them as a plan the user confirms. Environment secrets from the user's shell can be inherited per normal process semantics; the engine must not persist them. The UI must not display/send environment variables to AI or store them.
- **Language servers** (optional) run as user-installed local tools with the user's privileges. Engine detects/offers them, uses only read-only requests, does not download them or auto-run binaries from the repository, and stops them with the project. Their output is static UCM context with provenance, not runtime evidence.
- A malicious repository can still run malicious code when the user chooses to start it, as with any dev tool. The visible plan, confirmation and local-only boundary make that choice explicit. Project code cannot read engine data via the gateway (write-only), Tauri IPC, or the preview origin isolation.

### 11.5 Supply chain, dependencies and licenses

- Locked Rust and web dependencies; `cargo-deny` for license/advisory policy; frontend audit; SBOM per release; pinned toolchain; reproducible builds where practical. Release artifacts and update metadata are signed where credentials exist; update signing keys are not in the repository.
- Bundled/fetched components include Rust crates, Tauri, WebKitGTK (system on Linux), tree-sitter grammars (native), ONNX Runtime (C++), EmbeddingGemma 2 (Apache 2.0 weights, fetched with checksum and notice), and fonts/icons. Third-party notices are kept and shown in About. The application license is a deferred product decision (§16); dependency licenses must remain compatible with the chosen release.
- 0.1 loads only built-in adapters. Future external adapter packages must be explicitly trusted and permissioned; they are never downloaded automatically. Model/grammar updates require user action; there is no silent background download.

### 11.6 Threat model summary

Single-user local developer tool. In scope: protecting secrets/API keys, preventing unrequested AI egress, authenticating local ingestion endpoints against other local processes/websites, isolating the previewed app from engine internals, validating AI consent/redaction, and avoiding privileged processes. Out of scope: a malicious actor with the same OS user account or root (they can read the project and data anyway); physical access; defending the user's machine from the project's own code once they choose to run it; upstream AI provider handling of data after an explicit send (shown in the consent preview). The trust boundaries are documented in the UI (local vs remote, write-only tokens, process execution).

## 12. Reliability, performance and testing

### 12.1 Budgets and targets

- **UI:** the shell becomes interactive without waiting on indexing, model load, process startup or AI; engine work never blocks input. Indexing/embedding run in workers with bounded concurrency. Target: no engine-induced long tasks; cold start target measured on reference hardware and tracked in CI/manual benchmarks.
- **Search:** BM25 p95 ≤ 150 ms and hybrid p95 ≤ 500 ms warm on reference fixtures; query embedding/model load reported separately; results stream as coverage arrives.
- **Runtime agents:** defaults include method filtering, span caps and bounded queues. Overhead is measured on reference fixtures during M3 and published; the shipped default configuration must stay within the agreed regression budget. If an agent's runtime self-monitoring exceeds its budget, it reduces depth and reports that through the capability readout rather than slowing the app indefinitely. Agents fail open.
- **Ingestion:** bounded queues with backpressure; when full, low-value/dependency events are dropped and a visible “dropped N events” marker is recorded (never silent, never unbounded). Per-Action and per-session step caps. Payload caps (e.g. 64 KiB stored per body, larger ones truncated with a marker); total retention per §11.
- **Model/search memory:** lazy-load; unload after idle; configurable thread count; batch embedding with bounds; no UI-phase work. Indexing/search jobs are cancellable.
- **Process operations:** readiness checks and provider requests have timeouts; stop uses a bounded grace period before SIGKILL; a crashed process is reported promptly. No operation waits indefinitely.
- **Startup/upgrade:** migrations take a backup and are tested; upgrades never require re-running the project.

### 12.2 Failure behavior (normative)

- Missing agent/failed instrumentation → baseline evidence + capability reason; launch still succeeds.
- Language server unavailable/crashes/times out → grammar/text facts remain; UCM navigation stays usable; the UI names the degraded provider; no repeated stalled requests.
- Recorder injection blocked/source maps missing → browser actions or source may be missing/unknown; the backend still traces; the UI states the limitation.
- Preview embedding fails → external-browser action + explanation; backend evidence remains available; browser Actions are unavailable.
- Port conflict/service crash/health timeout → visible per-node error with logs and next actions; dependents are not silently left running.
- Model unavailable → BM25-only search with status/retry/setup; no repeated downloads.
- AI provider failure → actionable error; no evidence change; no automatic re-send.
- Store failure/migration failure → clear blocking state, backup/recovery options; no silent data loss.
- Agent protocol/version mismatch → refused with capability reason; no incompatible data corruption.
- Engine killed → next launch detects interrupted sessions, checks orphan ownership before cleanup, offers recovery; derived indexes rebuild.

### 12.3 Testing strategy

- **Unit/property:** domain invariants, idempotent event handling, UCM graph merge/provenance/confidence, language-provider fallbacks, source-map mapping, chunking, redaction, path/ignore logic, hybrid fusion, action-merging rules, keymap conflict checks.
- **Golden fixtures:** story builder outputs, source inference labels, provenance serialization, Action grouping (including negative cases where no merge should happen), UCM navigation/provider-provenance expectations across grammar/LSP providers (including cases where a syntactic candidate must not be promoted), AI context briefs (no secrets), error states.
- **Retrieval evaluation:** fixed Swedish/English/code-identifier/short-keyword/multi-hop query set, plus literal and regex cases; recall/precision and ranking regressions gate artifacts/parameters, including any optional embedder/reranker.
- **Language-provider suite:** grammar/text providers and an LSP provider tested against a controlled test server run the same contract tests, including provider merge/provenance/confidence, fallback when a server is missing/crashes, read-only requests and workspace scoping. **Adapter contract suite:** runtime/framework adapters (starting with the JVM adapter and React mapping) run detection/plan/instrument/map/capability tests, with Spring enrichment removable. A core test build with zero adapters must pass the universal understanding/read/run-manual/ingest suite (GU5, GU12).
- **Integration/E2E:** owned fixture projects (a web frontend + backend + SQL; a CLI/process; a non-web service; and a polyglot fixture for UCM navigation) driven through a headless browser and the engine core; an end-to-end Tauri UI smoke test where automation permits; understand → search → run → click → Action → story → code → AI (with a mock provider) flows. Use real OTel agent/Otlp for fixtures; mock providers for AI APIs and a controlled LSP test server, including streaming and error cases.
- **Security:** gateway auth, Host/Origin/CORS checks, token isolation, preview origin isolation, redaction coverage, no AI call without consent (instrument/mock network), no secrets in logs/diagnostics, keychain-unavailable behavior, language-server launch policy (no repository-supplied binaries, no auto-download, read-only requests), package signature/update verification where applicable.
- **Migrations/upgrades:** schema/version fixtures from prior builds, backup/restore, index rebuild, interrupted session recovery, retention pruning.
- **Accessibility/keyboard:** keyboard-only audit of core flows, focus order, command coverage (every mouse action has a keyboard path/palette command), reduced motion, both themes, contrast checks; screen-reader smoke check.
- **Performance:** search latency, UCM build/query latency, indexing throughput/UI responsiveness, tracing overhead, language-server overhead, gateway ingest load, large-repo scanning, startup; thresholds tracked as regression budgets on reference fixtures.
- **CI matrix:** Linux (X11 and Wayland/Hyprland where automatable, plus headless) and macOS; Rust fmt/clippy/tests; `cargo-deny`; TypeScript typecheck/lint/unit/e2e; core-independence and language-provider tests; packaging smoke builds. macOS packaging and notarization require a macOS runner and Apple credentials and are tracked explicitly.
- **Fuzzing/hardening:** parser, LSP/JSON-RPC and ingest boundaries fuzzed where practical; no unsafe code outside FFI; TLS verified.

### 12.4 Release gates

A release candidate requires: all §4.3 acceptance tests passing; no open critical/high security findings affecting local gateway, keys, AI egress or credential handling; documented known limitations; successful packaging on all targets; keyboard/accessibility audit; core-independence and UCM/language-provider tests; and a privacy review (telemetry/egress/diagnostics). Performance budgets are reported.

## 13. Packaging and distribution

### 13.1 Artifacts and prerequisites

- **Linux:** x86_64 `.deb`, `.rpm` and AppImage bundles from Tauri 2; an Arch/CachyOS PKGBUILD (and AUR publication as a distribution goal) because Arch-derivative users are a primary audience. Runtime prerequisite: the GTK/WebKitGTK 4.1 stack required by Tauri 2; Secret Service/KWallet for keychain storage; Kiri optional for Compose projects. Wayland and X11 both supported; Hyprland/tiling-WM window behavior verified.
- **macOS:** `.dmg`/app bundle (Apple silicon and Intel builds where feasible), with hardened runtime and Developer ID signing/notarization when an Apple Developer account is available. Without credentials, unsigned/ad-hoc development builds are clearly marked and not presented as production distribution. WebKit is the system WKWebView.
- **Language tools:** grammar packs are bundled with the app. Optional LSP servers are detected/configured only if already installed by the user; Engine does not bundle or download them in 0.1.
- **Working title paths:** binary/app name and application id may change with the final brand; any path migration is handled for app data. The specification uses “Engine” as a working title.

### 13.2 Models, grammars and update lifecycle

- The embedding model, tokenizer and prompt metadata are downloaded on demand (pinned revision, checksum, license/notice) or supplied from a local directory. Grammar packs are bundled with the app (or shipped as versioned resources) and can grow by packaging. Optional LSP servers are user-installed tools and are never downloaded or installed by Engine in 0.1.
- Semantic search works offline after the model is cached; BM25 always works. The app reports model state and does not silently update it. An optional offline bundle for the model is a future enhancement.
- Releases are versioned semantically. Agent/gateway protocol versions and store schema versions are tracked; older agents are rejected gracefully and migrations are tested. Updates (signed, opt-in) are a later addition; 0.1 ships manual update documentation and does not silently auto-update.

### 13.3 Legal/licensing

- Third-party license notices and SBOM accompany release artifacts. EmbeddingGemma 2 is Apache 2.0 and requires its notice/attribution; its use follows the model card and the provider's acceptable-use policy included with the model. The app's own license is a deferred decision (§16); dependency license compatibility is reviewed before public release.
- macOS App Store distribution is explicitly not a target due to process-launching/sandbox constraints. Direct distribution via releases.

## 14. Milestones

Each milestone is scoped so it can be planned and verified on its own. The first implementation plan covers **M0**. Milestone exit criteria are release gates for the following milestone; the full acceptance criteria in §4.3 apply to 0.1 (after M5).

### M0 — Walking skeleton

**Goal:** prove the end-to-end evidence pipeline and the architecture with the smallest real app, before stack adapters or production breadth.

- Rust workspace and dependency boundaries; Tauri 2 shell with the basic three-pane UI frame; core facade; store; loopback gateway; manual run plan.
- UCM domain/provider seed: neutral graph types, language-provider contract, file inventory and grammar-provider extraction for the fixture's languages, exercised with no adapters; the full UCM/provider/LSP and navigation work is M1.
- Preview proxy and a minimal generic browser recorder sufficient to drive an owned fixture web app; OTLP HTTP ingestion; basic Action assembly/story builder; raw evidence.
- An owned fixture project (small web front end + backend + SQL; OTel spans and source maps) run by the engine; a click produces a visible Action with UI → HTTP → backend → SQL → response steps and a source-linked story with provenance labels. The fixture is test data, not a product adapter.
- Core-independence test scaffold; graceful shutdown/orphan cleanup for the fixture; initial CI.
- **Exit:** automated e2e test drives the fixture and asserts Action/step/source/provenance; core contains no adapter imports; UCM seed tests pass with no adapters; closing/killing leaves no orphaned fixture processes; the walking skeleton works from the documented developer setup.

### M1 — Universal code understanding and search

**Goal:** make any repository understood and searchable on-device, with no framework or runtime adapter involved.

- Full file accounting (all states, Index report), ignore/vendor policy + toggle, watcher, encoding/large/binary handling, rebuild.
- UCM core: neutral graph, merge rules, provider/confidence model; language-provider contract; bundled grammar provider + text provider; optional LSP provider (detected/configured local servers, read-only request subset, status/timeouts/fallback).
- UCM navigation surfaces in the UI (Code/Structure, go-to-definition/references, callers/callees, dependency/impact lists with confidence), functioning without Start and without adapters.
- Chunk document builder with UCM context; SQLite FTS5 BM25 + vector store; EmbeddingGemma 2 runtime/download/validation behind an embedder provider boundary; incremental indexing; hybrid retrieval; fast literal/regex search; index status/per-file errors.
- Search overlay + command palette integration + code viewer, including an exact/literal mode; optional AI search answer deferred to M4 but result model ready.
- Retrieval evaluation set and thresholds; performance measurements; BM25-only fallback.
- **Exit:** §4.3 universal-understanding and search acceptance on polyglot fixtures; unknown-language file searchable; literal/regex and short-keyword search pass; model-less fallback; indexing never blocks the UI; rebuild is deterministic; removing every adapter and every LSP server still yields the grammar/text UCM and navigation.

### M2 — Run system and preview

**Goal:** start real projects, show the app, and capture generic web Actions.

- Detection/adapters/generic launcher; plan model/editor/evidence; first-run confirmation; prepared commands; dependency ordering.
- Supervisor with process groups, ports, health, logs, crashes/restart; Compose ownership; session lifecycle; orphan cleanup; session storage.
- Productized preview proxy/injection; full generic browser recorder (Actions, input grouping, fetch/XHR/WS, console errors, trace injection safety, source maps, unload flush); capability readout; terminal mode; external-browser fallback.
- **Exit:** one-click start for detectable fixtures and manual command path; usable embedded preview; no orphan processes on stop/close/kill-and-recover; capability readout reflects injection/source-map/agent status; generic browser Actions recorded on an arbitrary web fixture.

### M3 — Evidence and first runtime adapter

**Goal:** deliver the deep, honest runtime flow on the reference stack without making it the basis of code understanding.

- OTLP HTTP/gRPC ingestion + authentication; engine agent ingest; normalization; provenance model; Action formation and correlation rules; story builder + raw evidence; derived storage; UCM links for observed source locations.
- JVM runtime adapter: launcher injection, method-level user-code spans, line tables, call-site frames, errors, integration with standard OTel instrumentation; capability reporting; agent/version handshake and fail-open behavior; a framework-free JVM demo fixture. Optional Spring Boot route/controller/data-access enrichment is validated on the reference fixture and can be removed without disabling the JVM adapter or the UCM.
- React component/handler mapping adapter layered on the browser recorder; source resolution (direct/mapped/inferred/unknown), library collapse, drift warnings.
- Values/redaction model and UI; outbound external/cloud calls as visible steps where instrumented.
- **Exit:** §4.3 onboarding acceptance on the Spring Boot + React fixture; an Action shows observed UI → controller → service → SQL → response with direct source locations where available; the JVM adapter works on a framework-free fixture with the Spring enrichment removed; inferred links visible; overhead measured and bounded; contract suite passes; no core adapter dependency.

### M4 — AI explanations and product polish

**Goal:** deliver the explanation layer and the full keyboard-first, polished interface.

- Provider profiles (OpenAI-compatible/Anthropic/Gemini/local), keychain/session-only keys, test connection/model selection, streaming/errors/cancel; context builder with redaction/token budgets/citations; remote consent + context preview; AI sheet, search answers, local answer history/delete.
- Command registry/palette, keymap model and remapping UI, Navigate/Insert, leader, Standard preset, help overlay, status bar, focus management.
- Design tokens and component gallery; shadcn-based custom components; welcome; action/step/code/structure/search/plan/settings/AI sheets; language-provider settings/status (grammar/text/LSP, enable/disable); every state; themes; accessibility; tiling-WM behavior and Wayland/Hyprland verification.
- Retention/settings UI, delete/prune, diagnostics export.
- **Exit:** AI acceptance with mock local/remote providers and consent tests; keyboard-only audit; every mouse action has a command path; UCM navigation verified with and without a language server; design review in both themes; accessibility findings closed; first-run experience complete.

### M5 — Release hardening

**Goal:** production release of the 0.1 scope.

- Packaging on Linux (deb/rpm/AppImage, Arch PKGBUILD/AUR goal) and macOS (dmg, signing/notarization where credentials exist); clean-machine/CI installation tests.
- Full test matrix green; CI on Linux + macOS; SBOM/licenses; consistency of docs; migration/update policy; known limitations; diagnostics.
- Security/privacy review; performance budgets; crash/kill recovery drills; orphan cleanup and retention tests.
- Release notes and user documentation (install, first project, search, AI providers/privacy, adapters/capabilities, troubleshooting).
- **Exit:** all §4.3 acceptance criteria; release gates in §12.4; signed artifacts where credentials allow; documented limitations; no open critical/high security issues.

### Post-0.1

In demand-driven order: a read-only **MCP server** exposing UCM navigation/search and recorded Actions/Steps to external AI developer tools (following the current MCP specification); optional OS-level/universal capture channels (OTel eBPF Instrumentation on Linux with explicit privilege opt-in, OTel Profiles/JFR/async-profiler sampled line profiles) and external-browser capture via WebDriver BiDi; runtime coverage/impact overlays and natural-language flow search; additional language providers (more bundled grammars, optional SCIP/LSIF/other read-only indexes, broader LSP coverage); Python runtime adapter (first non-web runtime proof), Node/TypeScript, .NET, Go, Ruby, PHP, Rust, C/C++; more framework mappings; cloud adapters and provider-side trace ingestion; IaC-to-resource linking; deep inspect via DAP (on-demand, opt-in); multimodal indexing with EmbeddingGemma 2's vision/audio encoders; Windows; multi-project/remote/team features. Each runtime/framework addition and language provider follows its contract and must not require core changes.

**Planning note:** Implementation plans are generated per milestone to keep scope and review manageable. The first plan covers M0 only; later milestones may be re-sequenced based on what M0/M1 reveal, without changing the guarantees in §3. The UCM and language-provider milestone (M1) is scheduled before any runtime adapter.

## 15. Risks and mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| Breadth of the program delays the core experience | Nothing feels finished | Milestone walking skeleton first; fixed 0.1 scope; adapter contract; explicit acceptance criteria. |
| JVM method-level instrumentation is complex/overhead heavy | Weak or slow deep path | Early JVM spike in M3; use established OpenTelemetry Java integration; agent filtering/caps; test fixtures; degrade to OTel spans + capability honesty. |
| Browser CORS, iframe/CSP/cookie limits, WebView origin/mixed-content constraints or missing source maps | Browser Actions or source mapping unavailable | Proxy-scoped injection, safe trace-header rules, source-map status, open-externally fallback, explicit capability labels; verify iframe/ATS behavior on WebKitGTK and WKWebView early; no app breakage. |
| Semantic depth varies with language providers/LSP availability; syntactic facts could be mistaken for exact semantics | Overpromising “understands everything” | UCM provider/confidence labels, capability readout, bundled grammar/text baseline, controlled LSP tests, documented limits; the discovery mechanism remains universal. |
| Language servers add external processes and trust surface (missing, slow, crashing, third-party code) | Fragile or unsafe semantic enrichment | User-installed/configured only; no auto-download or repository-supplied binaries; read-only LSP request subset; timeouts/resources; fallback to grammar/text with visible status. |
| Product perceived as JVM/Spring-specific despite the universal architecture | Fails the core universality requirement | UCM/language providers independent of runtime/framework adapters; framework enrichments optional; zero-adapter and zero-Spring tests; first-release UCM acceptance; docs/UI state capability levels. |
| Run detection cannot cover a given repo/dependency setup | “Any project” promise feels false | Visible evidence, editable plan/manual command, Compose support, manual recipe persistence; no silent assumptions. |
| EmbeddingGemma 2 runtime/precision/performance or retrieval quality | Slow/noisy search | Text-only validated artifact, no fp16 rule, M1 evaluation set including short keywords, literal/regex path, BM25 fallback, local model path; alternative models/rerankers are measured locally before adoption. |
| Multi-hop semantic search misses | User's example query fails | Context-enriched chunks, hybrid lexical+semantic, exact/literal/regex path, route/symbol boosts, evaluation set, optional AI answer on top; exact identifiers always work. |
| macOS build/signing needs hardware/credentials | Can't ship macOS | Linux primary; macOS CI/Mac early; signing tracked as external dependency; unsigned dev builds labeled. |
| Wayland/WebKitGTK/keyboard/focus quirks under Hyprland | Poor primary-environment experience | CachyOS/Hyprland test matrix; optional compact chrome; keyboard-only audits; WebKit fallbacks; no Super interception. |
| UI complexity overwhelms simplicity | “One simple app” lost | Three-pane default, palettes/sheets, progressive disclosure, component gallery reviews; no dashboard sprawl. |
| Local gateway/token or preview isolation flaw | Local data/control exposure | Loopback + token + Host/Origin/CORS tests; write-only ingest; separate preview origin; CSP; no root. |
| AI egress/privacy or provider API variance | Leaks/frustration | Off by default, explicit consent/preview, redaction, keychain, local endpoints, API-specific clients with mock-provider tests. |
| Unbounded evidence/values growth | Disk/memory pressure | Retention defaults, caps/truncation, pruning, dropped-event markers, bounded queues. |
| Third-party adapter trust/distribution later | Security/support burden | Built-ins only in 0.1; stable versioned contract; future explicit trust/permissions. |
| Scope pressure dilutes honesty | Wrong promise to users | Capability readout, provenance axes, acceptance tests, known-limitations docs. |

## 16. Deferred product decisions

These do not block implementation; defaults are recorded so the spec is actionable.

- **Final product name/branding.** Working title “Engine”, working folder `~/Developer/engine`; UI/app id may change. Engineering uses neutral names until then.
- **Application license.** To be chosen before public distribution; dependency and model licenses must stay compatible. Third-party notices are maintained from the start.
- **Apple Developer account and signing identity.** Required for notarized macOS distribution. Until available, macOS builds are verified but marked development/unsigned.
- **Cloud adapter priorities and provider-side trace ingestion.** Post-0.1, following the adapter contract; 0.1 shows instrumented outbound calls only.
- **Runtime adapter order after Python.** Proposed Node/TypeScript then .NET; demand may change the sequence without changing the contract. Code-understanding language providers are not gated by this order.
- **External adapter packaging/distribution.** 0.1 builds adapters in; a signed/permissioned external package model is future work.
- **Language-server provisioning and additional grammars.** 0.1 uses bundled grammar/text providers and locally installed/configured LSP servers; automatic server installation, a server registry and additional grammar packs are future work.
- **Semantic provider expansion.** Future optional providers may include SCIP/LSIF or other read-only code-intelligence indexes; the 0.1 baseline is bundled grammar/text plus optional LSP.
- **Read-only MCP integration.** Post-0.1, exposing UCM/search and recorded evidence to external AI developer tools through the current MCP specification; 0.1 has no MCP surface. Read-only by default with explicit permissions and redaction.
- **OS-level and profiling capture.** OTel eBPF Instrumentation (Linux, privileged/opt-in) and OTel Profiles/JFR/async-profiler sampled profiles are future capture channels; 0.1 stays with per-runtime agents and OTLP/HTTP/gRPC and no privileged capture.
- **External-browser capture.** WebDriver BiDi is the intended standard for future capture outside the embedded preview; 0.1 captures browser Actions only in the preview.
- **Alternative embedders/rerankers.** Code-specialized open-weight embedders and any reranker are evaluation-gated optional local models; EmbeddingGemma 2 remains the 0.1 default and generic rerankers are not enabled by default.
- **Future product features under evaluation:** runtime coverage/impact overlays on the UCM, natural-language flow search over recorded Actions, guided walkthroughs/shareable tours, and run-environment detection from devcontainers/Nix/mise in addition to current sources.
- **Optional feature timing:** multimodal indexing, Windows, remote/team features, deep inspect via DAP, external-browser capture. All are explicitly outside 0.1.
- **Model artifact selection within the allowed precision.** The model card forbids fp16; the validated bf16/fp32 or quantized ONNX artifact is chosen by retrieval evaluation in M1, not by preference.
- **AI provider expansion.** 0.1 ships OpenAI-compatible, Anthropic and Gemini profiles; additional providers can be added through the provider interface.

## 17. Glossary and references

### Glossary

- **Action** — user-level trigger (or external/background trigger) grouping the flow that followed.
- **Adapter** — pluggable stack knowledge and instrumentation implementing detect → plan → instrument → map, with capability declarations.
- **Agent** — in-process code (browser recorder, JVM agent) that reports runtime events.
- **Capability** — what the engine can actually do for this project, with reasons when absent.
- **Evidence** — observed events, frames, timings, attributes and stored values supporting a Step/Action.
- **Navigate/Insert** — the modal keyboard model; Insert is active when typing.
- **AI provider** — configured AI service profile (local endpoint or remote API).
- **Run plan** — DAG of commands/services/ports/health/dependencies with detection evidence.
- **Run session** — one engine-managed launch using a frozen plan snapshot.
- **Source resolution** — direct / mapped / inferred / unknown; how a step's file:line was determined.
- **Universal Code Model (UCM)** — the language-neutral static graph of files, modules, symbols, references, calls, dependencies and documents built from language providers; it powers navigation, analyses, search context and AI context.
- **Language provider** — a read-only source of language facts (bundled grammar/text or optional LSP); not a framework/runtime adapter.
- **LSP** — Language Server Protocol; the standard used by the optional semantic language provider.
- **UCM confidence** — `resolved`, `syntactic` or `heuristic`; how reliable a static fact is.
- **Step** — one observed runtime event in an Action's flow.
- **Story** — deterministic readable view of evidence, computed by the story builder.
- **MCP** — Model Context Protocol; the planned read-only interface for exposing UCM/search/evidence to external AI developer tools after 0.1.
- **Values mode** — opt-in per-session capture of redacted payload values.

### References

- [EmbeddingGemma 2 model card](https://huggingface.co/google/embeddinggemma-2) and [Google's developer guide](https://developers.googleblog.com/embeddinggemma-2-the-developer-guide/) — model capabilities, task prefixes, precision guidance, MRL.
- [Tauri 2](https://v2.tauri.app/) — desktop shell, Linux/macOS bundling and IPC (current stable 2.13 at the time of this revision).
- [W3C Trace Context](https://www.w3.org/TR/trace-context/) and [OpenTelemetry semantic conventions](https://opentelemetry.io/docs/specs/semconv/) / [OTLP](https://opentelemetry.io/docs/specs/otlp/) — trace propagation, span ingestion.
- [Source Map specification (ECMA-426)](https://tc39.es/ecma426/) — generated-to-source position mapping.
- [shadcn/ui](https://ui.shadcn.com/) with [Base UI](https://base-ui.com/) (current default since July 2026; [Radix UI](https://www.radix-ui.com/) remains selectable) — interface component foundation and accessibility primitives.
- [Tree-sitter](https://tree-sitter.github.io/tree-sitter/) — incremental parsing/grammar registry.
- [Language Server Protocol](https://microsoft.github.io/language-server-protocol/) — standard protocol for optional semantic language providers.
- [SCIP](https://github.com/sourcegraph/scip) — future precise code-intelligence index format (optional provider).
- [SQLite FTS5](https://www.sqlite.org/fts5.html) — local full-text search.
- [Debug Adapter Protocol](https://microsoft.github.io/debug-adapter-protocol/) — future deep-inspect surface.
- [Technology review (2026-12-19)](../../research/2026-12-19-technology-review.md) — sources and evaluation of the technologies and models considered in revision 2.
- [OpenTelemetry eBPF Instrumentation](https://opentelemetry.io/docs/zero-code/obi/) — future Linux OS-level capture (privileged, opt-in).
- [OpenTelemetry Profiles — public alpha](https://opentelemetry.io/blog/2026/profiles-alpha/) — future sampled line-level profiles.
- [Model Context Protocol 2026-07-28](https://modelcontextprotocol.org/specification/2026-07-28/changelog) — future read-only external-agent interface.
- [WebDriver BiDi (W3C Working Draft)](https://www.w3.org/TR/2026/WD-webdriver-bidi-20261112/) — future external-browser capture.

