# Obscura and Bob: research for Engine

**Date:** 2026-12-20  
**Engine examined:** worktree `engine-0.1`, branch `build/engine-0.1`, commit `c4249e00d606c126bc3aa0d9bb10a47cc1228173`. No Engine files or branches were changed during this research pass.  
**Scratch clones:** `/home/elam/tmp/engine-research/obscura/src` and `/home/elam/tmp/engine-research/bob/src`  
**Method:** source-first, as required by REA for complete source repositories. I used ordinary repository inspection for both projects, read Engine's relevant source and records, and inspected the shipped binaries statically (`file`, `readelf`, `strings`, SHA-256, archive listing). I did not execute either project's binary, did not build them, and did not run untrusted code. Conclusions below are labelled where evidence is source/documentation-based rather than runtime-observed.


> **Implementation addendum (later on 2026-12-20).** Engine now includes an
> opt-in, narrow Obscura MCP stdio subprocess bridge for agent web access. This
> supersedes the read-only first-cut recommendation and the "no MCP client"
> statement that applied at the time of this research pass. The bridge is limited
> to four Engine-owned tool wrappers, runs Obscura with an isolated temporary
> profile, and requires per-action approval for clicks, fills, selects, checks
> and key presses. The purpose, tests, live checks and unresolved decisions are in
> [the agent web access record](2026-12-20-agent-web-obscura.md); the amended
> decision record is [the agent integration decisions](2026-12-20-agent-integration-decisions.md).
> Bob was not integrated: the user chose to skip it after this analysis.

## Bottom line

1. **Obscura is relevant and usable, but the request contains an important qualification.** It is a real, independently implemented headless browser engine (V8 plus its own DOM/layout/paint stack), not a Chromium wrapper. It has CLI, MCP, CDP, and limited Rust-library surfaces. **Its built-in web search exists only as an MCP tool, is disabled unless `OBSCURA_WEB_SEARCH=keenable` is set, and sends the query to the third-party Keenable API. There is no search subcommand, no REST search API, and no search method in the Rust library.** See [search implementation](https://github.com/h4ckf0r0day/obscura/blob/d379fd9ce23bf2dc57e27361a075b3d3b53ffa36/crates/obscura-mcp/src/lib.rs#L2251-L2349) and [MCP search documentation](https://github.com/h4ckf0r0day/obscura/blob/d379fd9ce23bf2dc57e27361a075b3d3b53ffa36/docs/Use-the-MCP-server.md#web-search-optional).

2. **Recommended first integration for Engine:** add Engine-owned, opt-in, read-only web tools — a `web_search` tool backed by a search-provider adapter and a `web_fetch`/browse tool that runs a **user-installed, checksum-pinned, no-render Obscura CLI in one-shot mode**. Require explicit network consent for every search query and URL, do not expose arbitrary page JavaScript, do not allow private-network/file access, and do not introduce an MCP client or bundle the browser in the first cut. This uses Obscura for browsing without turning Engine into an MCP host. If using Obscura's actual `web_search` implementation is mandatory rather than merely using the same Keenable provider, the MCP route is the only faithful option and would reopen Engine's explicit no-MCP decision.

3. **Bob is not an editor tool and does not belong in Engine's editor.** It is a 3D modeling, lighting, and CPU path-tracing engine written in Rattle, used through a CLI, a Python MCP server, and an optional Blender importer. It is not a code editor, editor plugin, library for text editing, or Rust crate. No part of it should be pulled into CodeMirror/Engine's Editor tab. The only sensible current use is as a user-installed optional command invoked through Engine's existing, approval-gated `run_command`; even that is a new 3D feature decision, not an editor integration.

## 1. Repository facts

| | [Obscura](https://github.com/h4ckf0r0day/obscura) | [Bob](https://github.com/Bndrwe/bob) |
|---|---|---|
| Snapshot commit | `main` `d379fd9ce23bf2dc57e27361a075b3d3b53ffa36` (2026-12-20 13:16 +01:00) | `main` `16b848e5493e2d7cecf4b25c83b1888a193b77ae` (2026-12-20 16:06 UTC) |
| Release snapshot | latest release `v0.2.9`; tag object `8672589f0e34324ee82082978c8ba3c04275f1e8` peels to commit `96b49561f5682443c560bd602829360d81b7b25f` | `v1.0` is the same commit `16b848e5493e2d7cecf4b25c83b1888a193b77ae` |
| Licence | Apache-2.0 (`LICENSE`) | MIT (`LICENSE`, Copyright 2026 Andrew) |
| Primary language | Rust, plus JavaScript browser shim; JS engine is V8 via `deno_core` 0.412 / `v8` 150.4.0 | Rattle (`.rt`); Python/Blender/CUDA/Metal tooling and helpers |
| Build | Cargo workspace, 11 member crates, 599 tracked files, 496 packages in `Cargo.lock`; no Chromium build | Bazel 9.3.1 + external Rattle checkout (not vendored) and Rattle compiler; 427 tracked files |
| Release assets | 21 platform/variant archives + `SHA256SUMS`: Linux x86-64/ARM64, macOS x86-64/ARM64, Windows x86-64; each with render/no-render and stealth variants; extra Linux x86-64 WebGL preview archive | `bob-linux-x86_64`, `SHA256SUMS`, demo `.mp4`; no macOS/Windows binaries |
| Shipped binary inspection | Latest no-render Linux archive downloaded and checksum-verified: only `obscura` (60,779,600 B) and `obscura-worker` (58,109,008 B); stripped PIE ELF, dynamically linked to glibc/libm/libgcc; no licence files in that archive | `dist/bob-linux-x86_64` 1,121,888 B; SHA-256 matches release `SHA256SUMS`; stripped static-PIE x86-64 ELF; no runtime dependencies observed |
| Stars/forks/open items (GitHub API) | 42,181 / 3,430 / 416 | 2,195 / 191 / 15 |
| Created | 2026-04-13 | 2026-12-18 |
| Latest release observed | v0.2.9, 2026-12-10 | v1.0, 2026-12-20 |
| Other licences in graph | Rust crate licences allowlisted in `deny.toml`; vendored taffy/cosmic-text/wreq-util carry MIT/Apache notices; optional BoringSSL and V8 components have their own notices | Rattle itself is Apache-2.0 and is a build/runtime dependency, not vendored |

The Obscura workspace manifest still says version `0.1.0` while the latest GitHub release is `0.2.9`; the CLI uses a build-time version value. This is a pinning hazard: pin a release tag/commit and verify the executable's reported version rather than trusting the workspace version. Engine's own licence remains deliberately undecided: [third-party notices](../release/third-party-notices.md) states that no Engine `LICENSE`/`NOTICE` has been selected and that the AUR PKGBUILD needs it.

Maintenance signals are very different. Obscura has a large user base, a security policy, CI across five targets, monthly releases through v0.2.9, a dependency-audit allowlist, and frequent daily merges. It also has a high open-item count, is pre-1.0, and releases fixes quickly. Bob is only two days old at this snapshot, already at "1.0", has 18 contributors, 67 PRs in its first 48 hours, and ships only a Linux x86-64 binary; that is high churn and little platform maturity. These are popularity/velocity indicators, not quality or security audits.

## 2. Obscura

### 2.1 What it actually is and how it is built

Obscura describes itself as "the open-source headless browser for AI agents and web scraping" and a "native rendering" engine without a Chromium process. Its architecture is eleven crates: `obscura-cli` (entry points), `obscura-cdp` (WebSocket CDP server), `obscura-browser` (Page/navigation/lifecycle), `obscura-js` (V8 via `deno_core`, DOM bindings), `obscura-dom`, `obscura-net`, `obscura-ssrf`, `obscura-mcp`, `obscura-render` (CSS layout, text shaping, CPU paint), `obscura-webgl` (opt-in Linux helper), and `obscura` (Rust embedding API). See [Architecture overview](https://github.com/h4ckf0r0day/obscura/blob/d379fd9ce23bf2dc57e27361a075b3d3b53ffa36/docs/Architecture-overview.md).

The important implication is that **the browser engine is the dependency**: no Chromium, Firefox, Node, or Playwright runtime is required. V8 is embedded and is a very large native dependency. Screenshot/PDF/layout are optional Cargo features; the "no-render" build has no CSS layout/paint and no screenshot/PDF tools. WebGL is an experimental Linux preview requiring an extra helper and `bubblewrap`. Stealth is an optional build with browser-fingerprint evasion and a tracker blocklist, using BoringSSL via `wreq`.

### 2.2 Capability matrix

| Capability | Finding | Evidence |
|---|---|---|
| Web search | Yes, but **only through the MCP server** and only when `OBSCURA_WEB_SEARCH=keenable`; tool name `web_search`, query + limit (default 5, max 50); results are JSON lines. Uses `https://api.keenable.ai/v1/search/public`, or `/v1/search` with `KEENABLE_API_KEY`; sends the query and `max_results`; request failures and a 1 MiB response cap are handled. No CLI/library search API. `--slim` MCP mode drops `web_search` from the advertised list. | Search code at `crates/obscura-mcp/src/lib.rs:821-838, 2251-2349`; MCP docs "Web search (optional)"; verified the same symbols at tag `v0.2.9`. |
| Fetch/scrape | `fetch` outputs html/text/links/markdown/assets/original and can run `--eval`, wait for selector/network idle, screenshots with render build, parallel `scrape`, batch HTTP fetch from a file. | [CLI reference](https://github.com/h4ckf0r0day/obscura/blob/d379fd9ce23bf2dc57e27361a075b3d3b53ffa36/docs/CLI-reference.md), README Quick Start. |
| Interactive browsing | Yes through MCP and CDP: navigate, back/forward/reload, click, fill/type, press key, select option, scroll, wait, tabs, storage/cookies, JS evaluation. | [MCP tool docs](https://github.com/h4ckf0r0day/obscura/blob/d379fd9ce23bf2dc57e27361a075b3d3b53ffa36/docs/Use-the-MCP-server.md#tools-exposed); README. |
| Screenshots/PDF | `Page.captureScreenshot`/`printToPDF` in CDP, `fetch --screenshot`, MCP screenshot/PDF; only with render build. | README "Rendering", MCP code gated by `#[cfg(feature = "render")]`. |
| DOM actions | CDP domains and MCP actions use native element references; stale refs rejected. | MCP docs; architecture docs. |
| HTTP API | No simple REST search/fetch API. There is a CDP WebSocket server (`obscura serve`) and MCP over stdio or HTTP (`obscura mcp --http`, default `/mcp`). | README; MCP docs. |
| CLI | Yes: `fetch`, `scrape`, `mcp`, `serve`, plus identities; no `search` command found. | `crates/obscura-cli/src/main.rs` command enum; docs. |
| MCP | Yes, stdio and HTTP. HTTP has bearer-token support and a browser-origin allowlist; non-loopback binds require a token. `--slim` trims the tool list but other tools remain callable by name. | MCP docs, "Security". |
| Library API | `obscura` crate re-exports `Browser`, `BrowserConfig`, `Cookie`, `CookieStore`, `Page`, error and interception types. API covers goto, content, evaluate, frames, selectors, click, settle, interception callbacks. It does **not** expose search, screenshots, PDF, or the full MCP interaction set. It is a git dependency and builds V8 from source. | [Use as a Rust library](https://github.com/h4ckf0r0day/obscura/blob/d379fd9ce23bf2dc57e27361a075b3d3b53ffa36/docs/Use-as-a-Rust-library.md); `crates/obscura/src/page.rs`. |
| Proxies/auth | HTTP and SOCKS5 proxies; HTTP bearer tokens for CDP/MCP; cookies and storage; form login via page actions. Named "identities" with fingerprint settings; profile persistence. No built-in password/credential manager observed. | README, "Configure stealth and proxies", MCP docs. |
| Browser/engine requirement | No Chromium required. The V8-embedded binary is the browser. Remote service optional. Obscura Cloud is described as forthcoming with a waitlist; no hosted API is published. | README "Obscura Cloud"; installation docs. |
| Offline/network | Browsing is inherently network-driven; the build itself needs network and a C/C++ toolchain. Page scripts and subresources can make their own requests. No telemetry or updater endpoint was found in the reviewed sources; the only obvious third-party data flow is the opt-in Keenable search tool. | Source scan for telemetry/hard-coded URLs; search code. |

### 2.3 Search caveat for the proposed feature

Obscura's search tool is **not a search index owned by Obscura**. It is a thin MCP client for Keenable: no account is needed for the public endpoint and per-IP rate limits apply; an API key raises limits. The query and result limit are sent to `api.keenable.ai`, through the configured proxy, CA roots, and SSRF guard. Search results are title/URL/snippet lines. The MCP server's tool descriptions and docs explicitly say queries are sent there.

Consequences for Engine:

- A user who enables web search should be warned that **search text, which may contain project data, leaves the machine to Keenable**. That is separate from remote-model consent.
- Keenable's public terms, privacy policy, SLA, result provenance, and retention were not established from the repository. Treat them as **unknown** and require a product/legal decision.
- Because search is implemented outside the library and CLI, "use Obscura's search" implies adopting MCP (or duplicating the small Keenable HTTP adapter). Duplicating the endpoint is not equivalent to an official, stable API contract.
- Search should be its own permissioned operation with a visible exact query, not an implicit part of browsing. A page (or injected prompt) could otherwise turn file contents into search queries and exfiltrate them.

### 2.4 Dependencies and resources

- **Build:** current stable Rust, C compiler, about 5 GB free disk for V8; stealth adds CMake, Clang, and LLVM/libclang. Rendering/stealth builds are significantly larger. Source tests require `cargo nextest` for process-isolated V8 state.
- **Runtime:** no Node/Chromium. The no-render Linux executable is ~60.8 MB (the archive also carries the ~58.1 MB worker). Standard release archives are ~72 MB compressed for Linux x86-64 and ~75 MB for stealth; the no-render archive is ~44 MB. The Browser engine also includes its own font/raster stack when render is enabled, not system Chromium resources.
- **Memory/CPU:** V8 old-generation ceiling is 4 GB by default; docs recommend measuring and applying cgroup/systemd caps. Each CDP connection owns an OS thread/runtime and each page owns a V8 isolate; connection threads reserve a 512 MiB native stack address range (committed on demand). Script execution has watchdogs and timeouts, but the tool has no hard process memory cap by default. For Engine, prefer a fresh one-shot process with a process-level timeout and worker recycling only for long-lived modes.
- **Platform releases:** official archives cover Linux x86-64/ARM64, macOS x86-64/ARM64, and Windows x86-64. Linux builds target glibc 2.35+, which is compatible with Engine's declared glibc 2.39 floor. macOS signing/notarization and Windows DLL shipping would be part of any bundled distribution.
- **Test/build coupling:** Engine's CI is Rust/Cargo/npm. Embedding Obscura as a source dependency would add V8's C++ build, long compile times, and a large cross-platform build/CI obligation. Using the released sidecar avoids that compile-time coupling but adds binary versioning/update and notice obligations.

### 2.5 Security and exfiltration assessment

**Upstream's own security boundary:** Obscura's [SECURITY.md](https://github.com/h4ckf0r0day/obscura/blob/d379fd9ce23bf2dc57e27361a075b3d3b53ffa36/SECURITY.md) says it executes untrusted page JavaScript **in-process through V8**, and that the V8 watchdog/timeouts do not contain a hostile page that achieves native code execution. It recommends OS-level isolation (container/VM) for untrusted or adversarial input. The Docker image is non-root, but a desktop sidecar on the user's machine would run with the user's authority.

**Default egress controls (strong but not a sandbox):** The shared SSRF crate blocks loopback, RFC1918, link-local (including cloud metadata), broadcast, unspecified, multicast, CGNAT, benchmarking, documentation ranges, IPv4-mapped/compatible IPv6 and 6to4/Teredo-embedded private addresses. The network layer applies checks at DNS resolution and redirects, and `--allow-private-network`/`OBSCURA_ALLOW_PRIVATE_NETWORK` lifts the restriction explicitly. `file://` navigation is gated separately and local file inputs require opt-in. Default CDP/MCP binds are loopback; non-loopback binds require tokens. The inspectable source shows these controls, but this is not an independent security audit.

**Risks for Engine:**

- **V8/native-code risk:** page JavaScript is hostile input. A separate process limits blast radius versus in-process embedding, but is not a sandbox. This is the strongest argument for starting with a user-installed sidecar and read-only extraction rather than bundling a browser or enabling page interaction/logins.
- **Prompt injection and data exfiltration:** page text and search snippets are untrusted. If the agent can read project files and then call a network tool, a malicious page can try to steer it to put secrets into search queries or fetch URLs. Network consent must be per operation or at least expose the exact destination/query; existing read-tool auto-approval must not apply.
- **Persistence/retention:** Agent tool messages are stored in Engine's SQLite session history. Web content, query strings, URLs, and snippets would persist under Engine's retention rules; redaction is pattern-based and not a guarantee that arbitrary page data is harmless. Browsing history can also be sensitive.
- **Subresource egress:** Fetching a page in a browser engine is not one HTTP request; page JavaScript can issue fetch/XHR calls and load resources. Blocking private networks prevents SSRF but not arbitrary public exfiltration by page code. Do not expose `browser_evaluate`/CDP to the model.
- **Optional stealth:** anti-fingerprinting, tracker blocking, proxy identities, persistent fingerprints, and form login are not needed for an assistant that reads public docs. Enabling stealth increases complexity and can represent deliberate evasion; keep it off. Tracker blocking is tied to the stealth transport.
- **Supply chain/update risk:** the release archives do not contain licence texts, and no detached signature artifact was observed in the v0.2.9 asset list. The README download commands do not verify `SHA256SUMS`; the installer/Engine wrapper should pin a version and verify checksums. Obscura is pre-1.0 and moving quickly, so tool names, defaults, and docs may change.

### 2.6 Licensing

Obscura's workspace and repo are Apache-2.0. Engine's `cargo-deny` allowlist includes Apache-2.0, and its third-party notices policy accepts permissive licences. Apache-2.0 includes an express patent grant and requires recipients to receive the licence, attribution/notices, and notice of modifications.

However:

- The inspected Linux no-render archive contained **only two binaries**, no `LICENSE` or notice text. A redistributed bundle must add Obscura's Apache-2.0 licence and all required third-party notices/SBOM entries. V8, BoringSSL (stealth builds), the Rust dependency graph, and vendored fonts/notices have their own obligations.
- Engine's current SBOM automation covers Cargo/npm dependencies and the Java agent, not an external sidecar; Obscura would need explicit entries and an update/version record.
- Engine's own licence is not selected. If Engine were distributed under GPLv2-only, Apache-2.0 is not compatible; under GPLv3, MIT, Apache-2.0, or a proprietary licence with notices, both projects are generally compatible. **Final licence sign-off is impossible until Engine chooses its licence.** Keenable's service terms are a separate unknown.

### 2.7 Tauri 2 + Rust + React fit

**Observed:** Engine is Tauri 2.13 with a Rust core, React UI, no MCP client/server, no shell plugin, and no sidecar configuration. Its Tauri config bundles resources and uses `tauri-plugin-dialog` only. The webview CSP allows self/IPC and loopback preview frames, not remote pages. The app's networking for AI providers is done in Rust, outside the webview CSP.

**Inferred/designed:** Obscura can run as a Tauri sidecar or as a Rust-spawned external process. Tauri's documented `bundle.externalBin` approach requires binaries named with the applicable target triple (e.g. `obscura-x86_64-unknown-linux-gnu`) and per-platform signing/packaging. I would spawn it from Rust through an Engine-owned adapter and **not** grant the React frontend a general shell/sidecar execution permission. The existing no-shell/no-network-tool agent design makes Rust the natural policy boundary.

**Modes and trade-offs:**

| Mode | Fit | Notes |
|---|---|---|
| One-shot `obscura fetch --dump markdown/text/links --quiet --timeout N URL` | Best first cut for reading web pages | No persistent state; easy timeout/output bounds; no need for render/stealth; CLI output is bounded by Engine. Requires user-installed binary unless bundled. |
| `obscura mcp` over stdio | Best route to Obscura's actual search and interactive tools if MCP is adopted | Engine must implement MCP initialize/list/call/result handling, process lifecycle, per-server consent, output normalization, and cancellation. The server persists browser state; use an allowlist of tools. This conflicts with the current branch decision. |
| `obscura mcp --http` / `obscura serve` CDP | Local service with clear process separation | Uses a local port; requires token/Origin controls. More attack surface and lifecycle work than stdio/CLI. Do not bind non-loopback. |
| Embed `obscura` crate | Least attractive | In-process V8/native code in the Engine process, 5 GB build, large binaries, no search/screenshot API, platform build complexity. Reject for this feature. |

**Does Engine need a headless browser or remote service?** It does not need Chromium and does not need a hosted service. It needs either the Obscura binary (local) or a future hosted Obscura Cloud endpoint. For search, it additionally needs a search provider (Obscura's MCP uses Keenable). For screenshots/PDF it needs a render-enabled Obscura; for interactive browsing it needs MCP/CDP. None of these are needed for a read-only, text-first "look it up and read the page" capability.

### 2.8 Smallest safe, testable integration (Obscura)

1. **Tool contract:** Engine-owned `web_search(query, limit)` and `web_browse(url)` (or `web_fetch`) tools, with Engine-owned URL/argument validation and fixed output caps. No arbitrary JS, no click/form tools, no page screenshots in the first cut.
2. **Search provider separate from the browser:** a small Engine adapter (fixed HTTPS endpoint, timeout, response limit, redaction/consent). If Keenable is accepted, mirror the endpoint behavior from Obscura's code; otherwise make the search provider configurable and keep the UI provider-neutral. Do not make search depend on starting an MCP server.
3. **Browse implementation:** invoke the no-render Obscura CLI with an argv array (never a shell) — fixed command, URL validated to HTTP(S), no `--allow-private-network`, no `--allow-file-access`, no `--eval`, no storage-dir, no stealth/proxy by default, `--quiet`, a bounded timeout. Use a temporary work directory and a minimal environment so Engine/API secrets are not inherited. Kill the whole child process on timeout/cancel. Parse stdout and bound it before adding it to model context.
4. **Policy:** introduce a separate `network`/`requires_consent` classification on tool specs. Do not overload the current `mutating` flag: read-only network tools must be visible in Ask/Plan/Build only with explicit network consent, not automatically allowed as read-only, and also not hidden from Ask/Plan just because they touch the network. Show the exact search query or URL in the approval card. Treat content as untrusted and add web content explicitly to the system prompt's untrusted-data rule.
5. **Availability:** user-installed Obscura with a pinned version + SHA-256 check, surfaced through a capability/status row and a clear "not installed" message. This follows the existing optional-LSP model rather than auto-downloading. Only after the feature is valued, consider bundling a no-render sidecar. If bundled, update it with Engine (no automatic updater exists in this branch), add notices, and keep each-platform binaries in the package.
6. **Tests:** scripted-provider tests for approval/denial/cancel and output shape using a fake `obscura` executable; URL/argument validation tests (including flag-injection and scheme rejection); process timeout/kill tests; tests that no network process is spawned without consent; search-provider HTTP mocks; an opt-in live smoke test against a controlled real site, not CI-only network dependency. For real Obscura integration tests, a controlled localhost server would need an explicit test-only private-network opt-in, or better, a fake CLI; do not ship that opt-in.
7. **Deferred:** screenshots/PDF (requires render build), click/fill/login and cookies (credential-bearing), tabbed browsing, CDP, MCP hosting, stealth, proxies, localhost/private targets, and using page JS as a tool. If Engine later needs to actually operate sites or log in, use a persistent, allowlisted MCP session with OS-level isolation and separate credential handling.

## 3. Bob

### 3.1 What it is and how it is used

Bob is **"a 3D modeling, lighting and rendering engine for AI agents"**: short Rattle scripts define solid geometry, materials, lights, cameras and render settings; the CLI builds meshes, checks watertightness/components/genus/volume, exports GLB/STL/OBJ, and renders PNG/GIF/Y4M with a CPU path tracer. See [README](https://github.com/Bndrwe/bob/blob/16b848e5493e2d7cecf4b25c83b1888a193b77ae/README.md). It is not an editor, an IDE component, a code editor plugin, or a code-awareness/search tool.

How it is used:

- `bob eval`, `bob render`, `bob spec`, `bob inspect`, and `bob version` from the CLI.
- `bob-mcp.py` (Python 3.8+, standard library only) as an MCP stdio server with `spec`, `eval`, `render`, `inspect` tools; it sits in `tools/mcp` and is installed by the install script, not shipped as a release asset.
- A Claude Code skill (`skills/bob/SKILL.md`) and a Blender importer add-on (`tools/blender/bob_import.py`). The Blender add-on is for Blender, not for Engine.
- Optional experimental Metal/CUDA tooling and benchmark/helper Python scripts.

### 3.2 Licence, size, dependencies and shipped binaries

- **Licence:** MIT, © 2026 Andrew. Rattle, its compiler/language runtime, is a separate Apache-2.0 project at `anthropics/rattle`. `MODULE.bazel` requires a local Rattle checkout; Bob does not vendor it.
- **Core build:** Bazel 9.3.1 and Rattle; source `.rt` files. The compiler only targets x86-64 Linux according to the README. There is no Cargo/Rust library interface and no C ABI/library build documented. "Embedding" therefore means process execution/CLI/MCP, not linking.
- **Runtime:** one static-PIE x86-64 Linux executable, 1,121,888 bytes, with no dynamic library dependencies observed. No Node/Python is required for `bob` itself; Python is needed for the optional MCP server. The renderer uses the CPU by default; docs say a 1280x720 still may take seconds to minutes, while model builds can be milliseconds. CLI limits include a 32 Mi-pixel render area, 65,536 samples, and up to 256 threads. Large scripts/scenes can still consume significant CPU/memory. The repo has no network API in the Bob sources/tools I reviewed; it loads local meshes/textures, writes outputs, and is not a network client.
- **Shipping:** the current release asset is only `bob-linux-x86_64` (SHA verified), a `SHA256SUMS`, and a demo reel. No macOS/Windows binary asset. The installer runs macOS/Windows via Docker or WSL; Apple Silicon is Docker/QEMU or an experimental native Metal build. Those paths add external runtimes and are not suitable for an Engine-bundled default feature.
- **Build/tooling risk:** Engine would need Bazel + Rattle + toolchain if building core Bob from source, or would have to pin and distribute a third-party binary. The installer (`tools/install.sh`) downloads the latest binary/skill/MCP script from `main` without checksum checks; using it in an automated integration would be a supply-chain exposure. Manual download and SHA verification are possible, but Engine would need its own controlled process.

### 3.3 Embedding vs adaptation

- **Direct library embedding:** not available. No Rust crate or stable library API. Rattle is a different language/toolchain and is not part of Engine's Cargo workspace.
- **Sidecar/process embedding:** technically possible (CLI or Python MCP), but it introduces a second runtime/toolchain, a Linux-only binary, arbitrary local file reads/writes through scripts/textures/output paths, CPU-heavy render jobs, and a Python MCP layer not present in Engine. Engine's current run-command timeout is 120 s, while Bob can legitimately need longer for a render, and Engine's agent protocol has no image tool-result content for Bob's rendered preview.
- **Reimplementation in Rust:** not justified by the evidence. The useful value is the modeling/path-tracing domain itself, not code that Engine needs for observing web applications. Rebuilding CSG/path tracing would be a major product decision unrelated to Engine's current evidence-first developer-tool scope.
- **MCP integration:** Bob ships an MCP server, but Engine currently has no MCP client and explicitly decided against adding one on this branch; this would recreate the same MCP work and trust questions as Obscura, with a Python dependency.

### 3.4 Fit with Engine's editor

Engine's editor is a CodeMirror 6 text editor: the Editor tab reads/writes UTF-8 text files, rejects NUL/binary content, caps files at 2 MiB, and has no 3D renderer, mesh inspector, image preview, or Bob/Rattle syntax highlighting. `CodeEditor.tsx` is a text editor, not a 3D editor. Bob outputs GLB/STL/OBJ/PNG/GIF/Y4M (binary or non-text) that the editor cannot open as text, and Bob's `.pipe` scripts are text but would only be plain-text files unless a new grammar and pipeline were added. Engine also has no SKILL.md loader; its agent loads project `AGENTS.md` only. Bob's useful feedback loop, especially the rendered-image preview returned through MCP, cannot be represented by Engine's current text-only agent tool-result protocol.

What could genuinely be borrowed from Bob is conceptual, not code:

- Compact machine-readable validation checks per generated artifact (Bob reports watertightness, volume, bounding boxes, warnings) align with Engine's evidence-first direction and could inspire future artifact-verification tools.
- Actionable line/column errors and batch reporting are good agent-tool design. Engine already has a bounded, text-only tool loop and scripted-provider tests; this does not require Bob code.
- There is no editor feature of Bob to port. The Blender importer is specifically a Blender add-on.

What should **not** be pulled in: the static binary, Rattle compiler/Bazel setup, Python MCP server, Blender/CUDA/Metal helpers, example assets, or a 3D pipeline. The current Engine agent can already invoke an installed Bob binary through the existing `run_command` tool in Build mode after per-command approval, with the 120 s limit caveat. That is the smallest integration: documentation/deliberate user installation, not a code change. It would still be Linux-only and is a product scope expansion from "understand/run/observe web projects" to "author 3D assets".

**Editor verdict:** no Bob integration is suitable now. Defer any 3D capability as a separate optional, user-installed agent tool, not as an Engine editor feature. Do not bundle it.

## 4. Engine integration points and constraints

### 4.1 Agent loop and policy (concrete files)

- **Tool registry:** `crates/engine/src/agent.rs:482-536` has a fixed `[AgentToolSpec; 5]` array: `read_file`, `list_files`, `search_project`, `write_file`, `run_command`. Each spec has name/description/arguments and only a `mutating` flag. Add web tools here if selected, with a separate network-approval flag. The current filter hides all `mutating` tools in Ask/Plan; network tools should not be force-hidden or auto-approved by that bool.
- **Prompt/instruction surface:** `agent.rs:887-955` builds the system prompt, says "Work only inside the currently open project", enumerates tools, tells the model that project content and tool output are untrusted, and appends project AGENTS.md. Web capability requires changing the project-only scope statement, adding web content to the untrusted-input rule, and showing that web results are external data. `agent.rs:640-683` summarizes tool calls for UI cards.
- **Dispatch/authorization:** `agent.rs:1120-1165` dispatches tool names and enforces mode availability. New network tools need handlers and an explicit consent path; the existing approval helper is around `agent_request_approval` at `agent.rs:1070-1118`. The existing `run_command` approval details are `{"kind":"runCommand", ...}`; write approval is `{"kind":"writeFile", ...}`. A new network detail kind (destination, query/URL, tool, purpose) should be added rather than relying on the UI's generic JSON fallback.
- **Limits:** `AGENT_MAX_TOOL_ROUNDS = 24`, `AGENT_TOOL_OUTPUT_LIMIT = 20_000`, `AGENT_COMMAND_TIMEOUT = 120s`, approval timeout 600s. A search-then-fetch sequence consumes tool rounds. Web results need their own sub-second-to-tens-of-seconds timeout, hard child-process kill, and an output cap. Do not assume `run_command`'s 120 s is enough for renders or slow page loads.
- **Remote-data consent:** `agent_send` (`agent.rs:1836-1847`) checks separate consent only for non-local AI provider endpoints. It does not cover arbitrary web destinations. A user could use a local model but still send a query to Keenable; a remote model consent check is not a substitute for network-tool consent. Do not pass AI provider keys into any sidecar environment.
- **Durable history:** `agent_persist_message` and `agent_messages` store user/assistant/tool messages. Web snippets and page content would land in SQLite retention. Review retention, redaction, and a way to clear web-sourced tool messages before making browsing routine.
- **Tests:** `crates/engine/tests/agent.rs` uses a scripted local provider and tests read, write approval, command approval, and mode restrictions. Extend that harness with a fake web command/HTTP provider. Keep tests offline and deterministic; use explicit test doubles rather than live network.

### 4.2 Tauri/IPC/UI

- `apps/desktop/src-tauri/src/commands.rs` already bridges agent content with `tauri::ipc::Channel<AgentStreamEvent>` via `agent_send` (around lines 1346-1366); approval/cancel are separate commands. A new tool can use that same event path. New Tauri commands are only needed if Engine exposes web configuration or status from the UI.
- `apps/desktop/src-tauri/src/lib.rs` registers all commands and initializes the Engine. New config/status commands go there. Engine's shutdown currently cancels the agent and waits up to 5 s; a long-running web child must be cancelled/killed on the same shutdown path.
- `ui/src/components/AgentPanel.tsx` has hard-coded `toolLabel` (line 113) and `toolIcon` (line 130) switches for the five existing tools. New tools need labels/icons; the approval component (`ApprovalDetails`, line 172) currently understands only `writeFile` and `runCommand`. `ui/src/types.ts:911-936` defines the matching union and stream events. A new network approval event needs the union update and UI test.
- `ui/src/App.tsx:1520ff` places AgentPanel in the existing Editor/Agent tab layout; new web-source evidence could use the existing code workspace. But the Tauri CSP allows remote frames only through loopback preview and images only from `self`/`data:`/`blob:`. A remote HTML browser view would require security-sensitive CSP/frame changes and should not be added for a text-first feature. Rust-side network calls are not constrained by the webview CSP.
- `apps/desktop/src-tauri/tauri.conf.json` has no `bundle.externalBin`; `capabilities/default.json` only grants core/window/dialog permissions. Avoid adding a general shell-plugin permission to the frontend. Tauri's sidecar documentation expects per-target-triple binaries and can spawn through Rust; either a small Engine-owned process adapter or the Tauri shell plugin is possible, but the policy must stay in Rust.
- Engine's `Capabilities` struct (`crates/engine/src/run.rs:146-165`) and UI type (`ui/src/types.ts`) report each subsystem's state/reason. A web capability/status should be added there so the UI can say "Obscura not installed/disabled/ready" honestly, rather than advertising a tool that fails at call time.

### 4.3 Decision-record conflict

The branch's [agent-integration decision record](2026-12-20-agent-integration-decisions.md) records final decisions: provider-neutral text protocol, no A0 Lite, **no MCP client or server**, and no REA integration. It lists the acceptance criteria a future MCP client would need (opt-in per server, visible identity, per-workspace consent, isolated configuration/secrets, bounded untrusted tool output, cancellation/unavailable tests). Any Obscura MCP integration (for its search or interactive browsing) would require revisiting that record and delivering those properties. The first-cut recommendation intentionally avoids reopening it.

### 4.4 Packaging/licence obligations

Engine's packages are Linux `.deb`/`.rpm`/AppImage/pacman source and macOS CI bundles; its SBOM currently lists Rust/UI/JVM components. A bundled Obscura sidecar would need per-target binary staging, SHA-version pinning, notices/SBOM entries, and a documented update path. Its archive has no licence text. Bob, if ever bundled, would have the same issue plus Rattle's notices and Linux-only asset. Engine's own licence is undecided, so compatibility sign-off cannot be final. Neither project's external binary appears in `Cargo.lock`/SBOM automatically.

## 5. Ranked options and effort

Estimates are engineering ranges for one developer familiar with Engine, excluding legal/security review and product design. They are **estimates, not observed schedules**.

| Rank | Option | Effort | Assessment |
|---|---|---|---|
| **Recommended** | **Engine-owned optional web tools over a user-installed, pinned no-render Obscura CLI** (`web_browse`/`web_fetch`), plus an Engine search-provider adapter with per-query consent | **5-9 days** including tests/UI; legal/provider decision extra | Smallest integration that respects Engine's current architecture and no-MCP decision. No Chromium/Node/remote service. Search is not literally Obscura's MCP tool; it uses the same provider contract only if approved. Requires user installation; no screenshots/interaction. |
| 2 | Bundle a no-render Obscura sidecar so installation is automatic | **+5-8 days**, more with cross-platform packaging; total perhaps 11-17 days | Better UX, but ships a ~60 MB (per platform) V8 browser and creates an update/security/licence maintenance burden. Defer until the feature is valued. Must not give it private-network, file, stealth, or storage access. |
| 3 | Obscura MCP sidecar + new Engine MCP client (stdio first), allowlisted tools, for search and interactive browsing | **12-20 days** incl. MCP transport/lifecycle/consent, interactive tool UI, security tests | Only faithful way to use Obscura's actual `web_search` and click/fill/login tools. Contradicts the current no-MCP decision; needs the full MCP acceptance criteria. More attack surface and persistent browser state. Use only if interactive browsing is a real requirement. |
| 4 | Embed the `obscura` Rust crate in Engine | **20+ days** and ongoing | Same-process hostile JS/native V8, huge build and per-platform packaging, no search/screenshot API. Reject for this feature. |
| 0/spike | Zero-code pilot: install a pinned Obscura and let the agent run `obscura fetch` through approved `run_command`; install Bob and do the same for 3D triage | **0.5-1 day** | Useful to evaluate model behavior but not a product integration. Every call is a raw command, search is unavailable, and the model can choose any command. No product policy improvement. |

**Bob options:** (a) no code change, document optional user-installed use via `run_command` (about 0.5-1 day; Linux-only and 120 s limit); (b) add a dedicated Engine-owned Bob tool and image viewer (about 5-10 days plus UI, still Linux-only) — not recommended now; (c) bundle/build Bob and add a 3D workspace (weeks) — outside Engine's product scope. **Do not do (b) or (c).**

**Recommendation:** implement the recommended Obscura option as a user-installed optional capability first, gated off by default, with a network-consent UX. If usage demonstrates a need for interaction or Obscura's own search tool, revisit MCP explicitly as a new decision; do not smuggle MCP in for one search endpoint. Do not integrate Bob into Engine's editor.

## 6. Suggested acceptance criteria for the first Obscura slice

- With the setting off, the agent has no web tools listed and cannot make web calls; the capability reports why.
- With it on, `web_search` shows its provider and exact query for approval; `web_browse` shows the exact URL; denial/cancel/timeout never spawns or kills the child before the result is returned.
- URL parsing allows only `http`/`https`, rejects credentials in URLs and flag-like input, and does not pass `--allow-private-network`, `--allow-file-access`, `--eval`, stealth, proxies, or a persistent storage directory.
- The Obscura binary is resolved only from an explicit user configuration or pinned app resource, checked for expected version/hash, and executed without a shell and with a scrubbed environment.
- Search and page content are capped, labelled as external untrusted data in the prompt and UI, and never allowed to change approval/policy or execute tools on their own.
- Cancellation and app shutdown terminate the child process tree within a bounded time; no orphan process is left. Tests cover fake success, nonzero exit, timeout, oversized output, malformed results, denied consent, and absent/unavailable binary.
- Notices, versions, and SBOM entries are present before any distribution; licenses are rechecked once Engine's own licence is selected.

## 7. Observed / inferred / unknown ledger

**Observed**

- Obscura's source and release artifacts: engine architecture, CLI/MCP/CDP/library surfaces, search implementation and endpoint, SSRF defaults, security policy, build requirements, licence, binary sizes/linkage, absence of licence files in the inspected no-render archive, release assets and repository metadata.
- Bob's source/tooling: 3D domain, Rattle/Bazel build, MIT licence, 1,121,888-byte static Linux binary matching its release SHA, CLI/MCP/Blender usages, no macOS/Windows release asset, and the installer's unverified downloads.
- Engine's relevant current state: the five fixed agent tools, text protocol, approvals only for write/command, per-message remote-provider consent, no MCP client/server, no SKILL loader, CodeMirror text-only editor with a 2 MiB/UTF-8 limit, append-only agent-history persistence, Tauri config/CSP/capability state, and the undecided Engine licence.

**Inferred**

- A user-installed pinned CLI is the smallest process boundary that gives Engine Obscura browsing while avoiding V8 in-process. This is a design inference from the observed interfaces and Engine's current architecture, not a claim of security proof.
- Adding web tools would require changes to the agent's mode/approval semantics; the current `mutating` boolean is an inadequate permission model for network/private-data flows.
- Obscura's render engine is not a Chromium-fidelity browser; its own documentation says coverage varies and long-tail CSS/Web APIs/media differ. This matters if screenshots are later required.

**Unknown / not verified**

- Keenable's public API terms, privacy/retention, quality, rate-limit behavior at scale, and whether using the undocumented endpoint outside Obscura's MCP is permitted.
- Independent security of Obscura's V8 integration and whether Engine's intended user population is comfortable running a pre-1.0 browser sidecar with user privileges.
- Actual Obscura screenshots/interaction behavior on sites Engine users care about; I did not execute any binaries or use the network through them.
- Final licence compatibility until Engine selects its own licence; third-party notice obligations for the statically linked V8/Rust component set are not enumerated in the shipped archive.
- Bob's build reproducibility, full binary contents/embedded licence obligations, actual platform support, render reliability, and whether any 3D functionality is in Engine's product scope.
- Whether the model reliably uses a text-tool protocol for web tasks; Engine's current tests use scripted providers, and its records explicitly note real-model quality remains unverified.

## 8. Key evidence links

- Obscura repo: https://github.com/h4ckf0r0day/obscura
- Obscura README and architecture at snapshot: https://github.com/h4ckf0r0day/obscura/tree/d379fd9ce23bf2dc57e27361a075b3d3b53ffa36
- Obscura commit `d379fd9ce23bf2dc57e27361a075b3d3b53ffa36`; release `v0.2.9` commit `96b49561f5682443c560bd602829360d81b7b25f`: https://github.com/h4ckf0r0day/obscura/releases/tag/v0.2.9
- Obscura MCP/search docs: https://github.com/h4ckf0r0day/obscura/blob/d379fd9ce23bf2dc57e27361a075b3d3b53ffa36/docs/Use-the-MCP-server.md
- Obscura security policy: https://github.com/h4ckf0r0day/obscura/blob/d379fd9ce23bf2dc57e27361a075b3d3b53ffa36/SECURITY.md
- Obscura library docs: https://github.com/h4ckf0r0day/obscura/blob/d379fd9ce23bf2dc57e27361a075b3d3b53ffa36/docs/Use-as-a-Rust-library.md
- Bob repo/README: https://github.com/Bndrwe/bob and https://github.com/Bndrwe/bob/blob/16b848e5493e2d7cecf4b25c83b1888a193b77ae/README.md
- Bob release v1.0: https://github.com/Bndrwe/bob/releases/tag/v1.0
- Rattle: https://github.com/anthropics/rattle
- Tauri sidecar documentation: https://v2.tauri.app/develop/sidecar/
- Engine agent integration decisions: `docs/research/2026-12-20-agent-integration-decisions.md`
- Engine third-party notices / licence status: `docs/release/third-party-notices.md`
- Engine agent code/UI: `crates/engine/src/agent.rs`, `apps/desktop/src-tauri/src/commands.rs`, `apps/desktop/src-tauri/src/lib.rs`, `apps/desktop/src-tauri/tauri.conf.json`, `ui/src/components/AgentPanel.tsx`, `ui/src/components/AgentPanel.test.tsx`, `ui/src/components/CodeEditor.tsx`, `ui/src/components/EditorPane.tsx`, `ui/src/types.ts`
- Local scratch artifacts: `/home/elam/tmp/engine-research/obscura/src`, `/home/elam/tmp/engine-research/bob/src`, `/home/elam/tmp/engine-research/artifacts/obscura`.

