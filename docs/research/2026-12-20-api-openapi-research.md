# API client and OpenAPI workspace research

> **Implementation update (2026-12-20):** The first-party API workspace,
> native HTTP runner, keychain-backed secret variables, project-scoped origin
> approvals and read-only OpenAPI/Swagger docs were implemented after this
> research pass. The shipped implementation differs in three documented ways:
> the canonical file is Engine JSON at `.engine/api/workspace.json` rather than
> OpenCollection YAML; the read-only renderer is RapiDoc 15.2.1 rather than
> Scalar (the Scalar CSP/isolation spike was not completed); and there is one
> variable set rather than named environments. OpenAPI 3.0/3.1 operations can be
> imported; Swagger 2.0 is documentation-only. See the
> [API workspace implementation and live check](2026-12-20-api-workspace.md).

> Status: research basis for the first-party API workspace. No API runner,
> collection UI or OpenAPI renderer had been implemented at the time of this
> research pass; the recommendation is subject to the Scalar CSP/isolation spike
> described below.

**Date:** 2026-12-20  
**Worktree:** `/home/elam/Developer/engine/.worktrees/engine-0.1` (research only; no Engine files changed, no branch switch)  
**Question:** Which open-source API client and OpenAPI documentation/console stack should Engine embed or reuse, and how should a native, file-backed API workspace be built?

**Evidence tags used below**

- **[V] Verified** against official repository metadata, release/package metadata, official documentation, or Engine source at the date above.
- **[M] Measured** locally in a temporary directory outside the repository; not a production Vite/Tauri build.
- **[A] Assumption / spike required** — not proven by this research, or deliberately deferred.

---

## 1. Recommendation

**Build a first-party Engine API workspace with a native Rust HTTP runner, use OpenCollection YAML as the file format, and embed Scalar API Reference only for the OpenAPI documentation experience.** Do not embed a whole third-party API client.

Why this is the best fit:

1. **No 2026 open-source API client simultaneously satisfies Engine's constraints.** The closest embeddable product (Scalar API Client, MIT) is a Vue application backed by IndexedDB workspaces; the strongest file-backed clients (Bruno, Yaak) are Electron/Tauri desktop applications, not React component libraries; the best file format (OpenCollection YAML) comes from Bruno but its `.bru` format is deprecated in favor of YAML. [V]
2. **The native runner is the security boundary.** Engine's CSP currently allows connections only to itself, IPC and loopback preview origins, and the only bundled Tauri plugin is the dialog plugin. A browser-based "Try it" would be blocked by CSP and would not get Engine's file, keychain or approval model. A private loopback proxy to work around CORS would add an attack surface. A native Rust runner invoked over Tauri IPC avoids both. [V]
3. **Scalar API Reference uniquely offers a documented `customFetch` hook used for document loading and Test Request calls, plus a React 19 wrapper.** That creates a credible path to a native OpenAPI console later without changing CSP or adding a proxy. Swagger UI, Elements and RapiDoc use browser fetch; Redoc Community Edition has no Try-it. [V]
4. **Scalar is not free of integration work:** it is large (measured 1.59 MB gzip for the JS entry, plus 51 KB gzip CSS), its CSS contains global rules, and its Agent feature is enabled by default on `http://localhost` and may upload the OpenAPI document on first message. It must be lazy-loaded, style-isolated, and configured with Agent, client buttons, developer tools, external AI links and proxy features disabled. [V][M]

**Suggested delivery order**

- **MVP:** native runner + API tab + file-backed collections/environments + auth/bodies/responses + history + OpenAPI import/generation + **read-only** OpenAPI docs. No scripts or OAuth2.
- **Phase 2:** native docs console via Scalar `customFetch`, then collection runner/tests, exports/sync, OAuth2 and multipart.
- **Spike 0 before committing to Scalar:** prove it renders inside the Tauri 2 WebView under the current CSP without network access, that its CSS can be isolated, and that a `customFetch` bridge can route a Try-it request through the native runner with the approval flow.

**Client-layer alternatives, in overall fit order for Engine if embedding rather than building is chosen**

1. **Scalar API Client** 3.33.1, MIT — the most embeddable Postman-like UI; Vue 3 app/modal; OpenAPI-centric; workspace store persists to IndexedDB; request store is not Engine's file-backed model.
2. **Yaak** v2026.9.1, source MIT, official binaries require a paid commercial license after the 30-day evaluation — Tauri 2/Rust/React reference architecture, native reqwest runner, SQLite plus optional YAML directory sync, OS-keychain secrets; no reusable component package.
3. **Bruno** v4.4.0, MIT — strongest file-backed/Git workflow and format interoperability (OpenCollection YAML, OpenAPI import/export/sync, Postman import), but Electron/React and Node CLI.
4. **Insomnia** core 13.5.0, Apache-2.0 — mature Electron app using libcurl in the main process, OpenAPI/Postman/HAR import, Local Vault/Git Sync; no embeddable library and premium/account constraints.
5. **Hoppscotch** 2026.11.1, MIT — Vue web client plus Tauri 2 desktop shell; browser use needs CORS workarounds (Agent/Proxyscotch); workspace/account/self-host model, not per-request files.
6. **Voiden** 2.5.0, Apache-2.0 — attractive `.void` file-native, offline, Git-native design, but Electron, new and less proven.
7. **Others**: HTTPie CLI (BSD-3) and httpyac (MIT) are CLIs, not embeddable; Thunder Client is closed source; Firecamp is AGPL-3.0 and outside Engine's cargo-deny allowlist; Tiger 0.9.0 is MIT/Electron and too young to depend on. [V]

**Renderer-layer alternatives, in fit order for Engine**

1. **Scalar API Reference** 1.89.0 / `@scalar/api-reference-react` 0.9.107, MIT — React 19 peer, OpenAPI 3.1, native-fetch bridge, built-in client, modern theming. Chosen subject to Spike 0.
2. **Swagger UI** 5.36.0, Apache-2.0 — the most familiar and complete OpenAPI 2.0–3.2 compatibility, React 19 peer range; biggest drawback for Engine is no native-fetch hook. Its bundle contains a `new Function` fallback and WebAssembly references that need a CSP check. [V]
3. **RapiDoc** 15.2.1, MIT — tiny (measured 203 KB gzip), OpenAPI 3.1, React typings/web component, built-in Try; browser fetch only. Best fallback if Scalar's isolation or size fails.
4. **Stoplight Elements** 9.0.30, Apache-2.0 — OpenAPI 3.1, React/web components, Try; React 19 peer range exists but its browser package pull failed in a Vite-style bundling probe because of a Node `url` import inside `@stoplight/json-schema-ref-parser`, and no native-fetch hook was found. [V][M]
5. **Redoc** 3.4.1, MIT — excellent docs-only renderer with React 18/19 peers and OpenAPI 3.2/3.1 support, but Try-it ("Replay") is a commercial feature, not Community Edition. [V]

---

## 2. Engine constraints that shape the design

| Evidence | Constraint | Implication |
|---|---|---|
| [ui/package.json](../../ui/package.json#L38-L47) | React 19.3.1/React DOM 19.3.1, Tauri API 2.13.0, Vite 8.4.4, TypeScript 7.1.2, Node >=24 | Scalar's React wrapper (peer React ^18 or ^19) fits; its Node >=22 engine requirement is satisfied. |
| [CodePane.tsx](../../ui/src/components/CodePane.tsx#L22) | Code tabs are `code`, `structure`, `editor`, `agent` | Add an `api` tab, or a top-level API workspace view, without breaking the roving-tablist/ARIA behavior. |
| [styles.css](../../ui/src/styles.css#L339-L346) | Three-column workspace at desktop widths: rail (300–336px), story, code; the code column is the narrowest flexible column at 1440px | A Postman-like client cannot live comfortably in the existing code column. When API is active it should span the story+code columns (or replace the story area); this needs a small layout/product decision. |
| [tauri.conf.json](../../apps/desktop/src-tauri/tauri.conf.json#L21-L23) | CSP: `script-src 'self'`; `connect-src 'self' ipc: http://ipc.localhost http://127.0.0.1:*`; `frame-src http://127.0.0.1:*` | External browser fetches are impossible. Do not weaken CSP for an API client. Keep `style-src 'unsafe-inline'` (already needed by the UI and Scalar). A same-app docs iframe would require adding `'self'` to `frame-src`; verify in a WebView spike. |
| [capabilities/default.json](../../apps/desktop/src-tauri/capabilities/default.json#L6) | Only `core:default`, window destroy and dialog open | Do not add `tauri-plugin-http` or broad network capabilities. Add Tauri commands only. |
| [lib.rs](../../apps/desktop/src-tauri/src/lib.rs#L16) | Only dialog plugin is initialized | Same. |
| [Cargo.lock](../../Cargo.lock#L2602-L2605) | keyring 3.6.3 and reqwest 0.13.5 already in the locked tree | Reuse keyring directly; reuse reqwest (with explicit rustls features) in a new crate. |
| [ai.rs](../../crates/engine/src/ai.rs#L21-L21) | Existing AI keychain service and set/get/clear pattern, including process-local fallback and `persisted` reporting | Copy the pattern with a separate API service namespace; never put secret values in SQLite or project files. |
| [engine.rs](../../crates/engine/src/engine.rs#L82-L83) | Editable files capped at 2 MiB; file reads/writes are project-relative, symlink-checked, hash-guarded and atomically staged | OpenAPI import and collection writes should use the same primitives. Docs/spec reads may need a separate bounded read-only limit if 2 MiB is too small. |
| [engine.rs](../../crates/engine/src/engine.rs#L2845-L2850) | `.git`, `.hg`, `.svn` protected; project data directory excluded | `.engine/api` would not be protected by default; it would be a normal project folder. Decide whether to hide/exclude it from indexing or show it in the Explorer. |
| [store lib.rs](../../crates/store/src/lib.rs#L29-L42) | Schema migrations through 0012 | Add migration 0013 for API history/approvals and any run bookkeeping. |
| [agent.rs](../../crates/engine/src/agent.rs#L1071-L1098) and [RunPlanScreen.tsx](../../ui/src/components/RunPlanScreen.tsx#L285-L289) | Existing patterns for tool-call approval with a timeout, and explicit pre-flight confirmation before starting a run | Reuse the UX and state-machine discipline; API sends must not be treated as ordinary UI actions. |
| [deny.toml](../../deny.toml#L7-L22) | Allowed Rust licenses exclude AGPL | Do not take Firecamp/AGPL code as a dependency. JS license/SBOM review is a separate release task. |

Baseline bundle evidence: current production assets (`ui/dist`) contain about 3.54 MB raw, with the main JS entry at 514,438 B raw / 153,318 B gzip and total JS gzip of 893,770 B. [M] A docs renderer should be a lazy chunk and must be budgeted, not added to the initial entry.

---

## 3. API client landscape

### 3.1 Comparison

| Candidate (version, license) | Data / formats | Request execution | Embeddability and reuse | Fit for Engine |
|---|---|---|---|---|
| **Scalar API Client** 3.33.1, MIT ([repo](https://github.com/scalar/scalar), [package](https://www.npmjs.com/package/@scalar/api-client)) | OpenAPI documents; app/modal mounts; workspace store persists to IndexedDB. Syncs/watches an OpenAPI document on disk. | Browser fetch by default; `customFetch` option for all outgoing requests in the v2 client; `proxyUrl` supported. | Mountable Vue 3 app/modal (`createApiClientApp`, `createApiClientModal`). The desktop app is Electron (ToDesktop), not Tauri. | Best if an off-the-shelf embeddable client is acceptable, but it duplicates Engine's workspace state and does not provide per-request file-backed collections. |
| **Yaak** v2026.9.1, source MIT; official binaries commercial after 30-day evaluation ([repo](https://github.com/mountain-loop/yaak), [license](https://github.com/mountain-loop/yaak/blob/main/LICENSE), [terms](https://yaak.app/terms)) | Local SQLite models; optional YAML directory sync for Git/Dropbox, one file per resource; OpenAPI 3.0/3.1, Postman v2/v2.1, Insomnia v4+, Bruno, Swagger 2.0, curl imports; workspace JSON export. | Tauri/Rust/React; `crates/yaak-http` uses reqwest; custom DNS and cookie modules; OS keychain for secrets. | No packaged React component/CLI reuse. Source is MIT and can be studied/reused with attribution; official binaries need a commercial license for use at work. | Best architecture reference for a native Tauri API client. The security-relevant parts (`yaak-http` DNS/cookies/decompression) are worth reading; copying them is a larger commitment than it appears. |
| **Bruno** v4.4.0, MIT ([repo](https://github.com/usebruno/bruno), [docs](https://docs.usebruno.com/)) | File-backed OpenCollection YAML is now default; legacy `.bru` is deprecated and supported through January 2028. OpenAPI import/export/sync, Postman import, CLI. | Electron/React; CLI is Node/axios. Requests execute outside the browser renderer, so no browser CORS. | No React/embeddable package; Electron not Tauri; CLI requires Node. Converter/import packages are reusable in a Node-based toolchain. | Best file-format and interoperability story; use its format ecosystem, not its desktop shell. |
| **Hoppscotch** 2026.11.1, MIT ([repo](https://github.com/hoppscotch/hoppscotch), [desktop](https://github.com/hoppscotch/hoppscotch/tree/main/packages/hoppscotch-desktop)) | App/self-host workspaces; Postman/Insomnia/OpenAPI/HAR import; JSON collection/environment export. Not a repo-file collection format. | Web: browser fetch is CORS-bound; official Agent/Proxyscotch/custom middleware exists. Desktop: Tauri 2 app (`tauri-plugin-http`, relay, kernel); desktop docs foreground Cloud/Self-Hosted access. | Built with Vue 3; no React embedding; Tauri shell but stores/app workspace model. CLI `@hoppscotch/cli` 0.31.4, MIT, Node. | Useful if Engine ever wants a full cloud/team API platform; poor fit for project-file/local-first ownership. |
| **Insomnia** core 13.5.0, Apache-2.0 ([repo](https://github.com/Kong/insomnia)) | API Collections with requests/environments/specs; Local Vault, Git Sync, Cloud Sync; CLI `inso` 13.5.0. README emphasizes account/premium tiers for most capabilities; Scratch Pad works without an account. | Electron; requests use libcurl in the main process (`packages/insomnia/src/main/network/libcurl*`) — native, no browser CORS. | Mature Electron app; not a reusable UI/library. | Strong feature completeness and sensitive-value handling references; heavy and not file-backed in a simple per-request way. |
| **Voiden** 2.5.0, Apache-2.0 ([repo](https://github.com/VoidenHQ/voiden)) | Offline, Git-native `.void` Markdown files with request blocks; import Postman, Insomnia, Swagger/OpenAPI. | Electron/TypeScript; not Tauri. | Not an embeddable React library. | Interesting new file-native alternative, but Electron and young; monitor, do not depend on yet. |
| **HTTPie CLI** 3.2.4, BSD-3-Clause ([CLI](https://github.com/httpie/cli), [desktop releases](https://github.com/httpie/desktop)) | CLI commands/sessions; desktop repo publishes releases, not source. | Native Python network client; desktop independent. | CLI only for practical reuse; not embeddable. | Not a candidate for an in-editor workspace; useful as import/export/copy-as target. |
| **Thunder Client** (proprietary) | VS Code extension collections; no source. | VS Code extension environment. | Not reusable; only its MCP server is MIT. | Excluded. |
| **httpyac** 6.16.7, MIT ([repo](https://github.com/AnWeber/httpyac)) | `*.http`/`*.rest` files; CLI and VS Code extension. | Node runtime; HTTP/gRPC/WebSocket/MQTT. | No UI component; `.http` format and Node runner are reusable only with a Node runtime. | Optional `.http` compatibility later; not the core runner. |
| **Tiger** 0.9.0, MIT ([repo](https://github.com/jtaoufik/tiger)) | `.tiger` per-request files, Git-native, Postman/OpenAPI import/export, scripts/tests. | Electron (package uses electron-vite, not Tauri). | Not embeddable. | Promising feature breadth, but only ~109 stars at the research date and a very young 0.9 release; not a dependency candidate for a high-quality product. |
| **Firecamp** AGPL-3.0 ([repo](https://github.com/firecamp-dev/firecamp)) | Postman-like app; AGPL. | Not investigated further. | AGPL conflicts with current Engine dependency-license policy and product reuse concerns. | Excluded. |

### 3.2 Maintenance and offline/local snapshot [V]

| Project | Latest stable version and date | Repository activity at research date | Local/offline model |
|---|---|---|---|
| Scalar API Client | `@scalar/api-client` 3.33.1 (Scalar release 2026-12-18) | Scalar repo pushed 2026-12-20; very active | Open-source client is described as offline-first; workspace uses IndexedDB, not project files. Desktop app is Electron. |
| Yaak | v2026.9.1 (2026-11-01) | Pushed 2026-12-20 | Offline-first; local SQLite, optional per-resource YAML directory mirror; keychain. |
| Bruno | v4.4.0 (2026-11-24) | Pushed 2026-12-19 | Offline-first; collections are files in the project. |
| Hoppscotch | 2026.11.1 (2026-11-30) | Pushed 2026-12-14 | Advertises offline/on-prem/cloud and self-hosting; its workspace/account model is prominent. Import/export exists, but not a repo-file collection store. |
| Insomnia | core 13.5.0 (2026-11-25) | Pushed 2026-12-20 | Local Vault, Git Sync and Cloud Sync; Scratch Pad works without an account, most other capabilities are account-gated. |
| Voiden | 2.5.0 stable; 2.5.1 beta available | Pushed 2026-12-18 | Offline; files are plain `.void` Markdown in the repo. |
| HTTPie CLI | 3.2.4 | CLI repo last pushed 2024-12-17; slower cadence | Local Python CLI. Desktop is separate binary-only distribution. |
| Thunder Client | Proprietary extension (active support repo) | Support repo active 2026-12-20 | VS Code extension; collections stored by the extension, not open source. |
| httpyac | 6.16.7 | Pushed 2026-03-04 | Local Node CLI/VS Code extension over `.http` files. |
| Tiger | 0.9.0 | Pushed 2026-11-17 | Local files; very young. |
| Firecamp | AGPL-3.0 | Last push 2026-03-04 | Excluded by license. |

Offline/local operation is not one thing: Bruno/Voiden/Tiger/Yaak keep the core request data local and file/DB accessible; Scalar API Client is offline-first but stores workspaces in browser storage; Hoppscotch's desktop can run without the browser but still centers on workspaces/self-hosted servers; Insomnia's local vault is account-gated for most capabilities. [V]

### 3.3 Important qualifications

- **Yaak is open source, but the official binaries are not free for commercial use.** The MIT license covers source; the distributed app is governed separately (free for personal use, commercial license after evaluation). If Engine copied source, it would still need ordinary MIT attribution and would own the maintenance. [V]
- **Scalar API Client is currently the best embeddable UI**, but its state model is the opposite of Engine's requirement: a browser workspace store with IndexedDB persistence, rather than collections and environments as diff-able files. The API client can watch an OpenAPI document on disk, but that is spec sync, not a general file-backed request store. [V]
- **Bruno's format migration matters.** `.bru` is deprecated; OpenCollection YAML is the default (Bruno 3.x onward), with `.bru` support ending January 2028. Engine should import `.bru` (later) but never make it the canonical write format. [V]
- **Bruno's OpenAPI import does not cover every schema composition construct** (the v4.4.0 changelog mentions oneOf/anyOf/allOf/not gaps for an OpenAPI import feature). This supports Engine's own import report and explicit "unsupported features" policy. [V]
- **Hoppscotch's web CORS handling is real work**, not a UI detail: it needs the Agent, Proxyscotch, a browser extension, or custom middleware. Its desktop app is Tauri, but the workspace is app/self-host based. [V]
- **Thunder Client is not open source.** Its docs say the extension source is not open source; a separate MCP server is MIT. [V]

Sources: [Bruno architecture (Electron packages)](https://github.com/usebruno/bruno/tree/main/packages/bruno-electron), [OpenCollection docs](https://docs.usebruno.com/opencollection-yaml/overview), [Bruno releases](https://github.com/usebruno/bruno/releases/tag/v4.4.0), [Yaak docs](https://yaak.app/docs), [Yaak local directory sync](https://yaak.app/docs/collaboration/local-directory-git-sync), [Hoppscotch interceptor docs](https://docs.hoppscotch.io/documentation/features/interceptor), [Hoppscotch desktop package](https://github.com/hoppscotch/hoppscotch/blob/main/packages/hoppscotch-desktop/package.json), [Insomnia README](https://github.com/Kong/insomnia#readme), [Insomnia import/export](https://developer.konghq.com/insomnia/import-export), [Insomnia changelog](https://insomnia.rest/changelog), [Voiden README](https://github.com/VoidenHQ/voiden#readme), [HTTPie desktop](https://github.com/httpie/desktop), [Scalar API client README](https://github.com/scalar/scalar/tree/main/packages/api-client), [Scalar workspace store persistence](https://www.npmjs.com/package/@scalar/workspace-store).

---

## 4. OpenAPI documentation / console landscape

### 4.1 Comparison (versions are latest on npm at the research date)

| Renderer (version, license) | React 19 / Tauri 2 fit | OpenAPI support | Try-it / native execution | Bundle/resource notes [M unless marked] | Theming/embedding |
|---|---|---|---|---|---|
| **Scalar API Reference** 1.89.0, `@scalar/api-reference-react` 0.9.107, MIT | React wrapper peer `^18 || ^19`, devDependency React 19.3.1; works under React 19. Scalar itself uses Vue 3 internally. | Swagger 2.0, OpenAPI 3.0, 3.1; 3.2 features landing incrementally. | Built-in API client; official config docs say `customFetch` is used for loading the document and for Test Request calls. Otherwise browser fetch/CORS or a proxy. | **JS 5,473,083 B (1,586,028 B gzip) + CSS 331,734 B (51,279 B gzip)** measured with React external. Contains its own Vue and client stack. System fonts (no web-font requirement; `withDefaultFonts` is now a no-op). | Themes/CSS variables; React wrapper; CSS must be isolated from Engine because the bundle contains global selectors (e.g. `html`, `*` within scoped rules, `.hljs*`). |
| **Swagger UI** 5.36.0 / swagger-ui-react 5.36.0, Apache-2.0 | React peer `>=16.8.0 <20`; README states initial React 19 support. No Vue. | Swagger 2.0 + OpenAPI 3.0.x, 3.1.x and 3.2.0 in compatibility table. | Classic per-operation Try It using browser fetch; CORS applies. `requestInterceptor` can modify requests but is not a native fetch bridge. | **JS 1,642,816 B (457,950 B gzip) + CSS 203,848 B (29,394 B gzip)**. CSP note: bundle contains a `new Function` fallback and WebAssembly/core-js references; test under Engine CSP rather than assuming. | Rich plugin API, but UI-wide dark mode isn't a documented built-in; custom CSS typical. |
| **Stoplight Elements** 9.0.30, Apache-2.0 | Peer React >=16.8 with no upper bound; React 19 compatibility not proven. Web components distribution. | OpenAPI 3.1 (README feature list); try it and React/web component use. | Interactive API console; browser fetch/CORS. No `customFetch` option found in the README. | Prebuilt web component **2,084,203 B (613,542 B gzip)**. React bundle measurement failed: `@stoplight/json-schema-ref-parser` imports Node `url`. | Design tokens, web components; can be isolated. |
| **RapiDoc** 15.2.1, MIT | Framework-agnostic `<rapi-doc>` custom element; React typings; no React dependency. | OpenAPI 3.0, 3.1, Swagger 2.0 (README). | Built-in Try with API keys/Basic/Bearer/OAuth; browser fetch; `before-try` events can mutate a request but no native fetch bridge was found. | **JS 738,514 B (203,207 B gzip)**, no runtime dependencies. | Theming via attributes/CSS variables; web component. |
| **Redoc** 3.4.1, MIT | React peer `^18.3 || ^19`; requires react-router 7/8 and styled-components 6. | OpenAPI 3.2, 3.1, 3.0, Swagger 2.0; also AsyncAPI/GraphQL/gRPC (README). | **No Try-it in Community Edition.** Replay/Try-it is listed as a commercial Redoc feature. | **JS 2,332,553 B (667,308 B gzip)** (standalone ≈ 719 KB gzip). | Three-panel docs, CSS variables/dark mode; excellent for read-only docs, not for a console. |

Maintenance snapshot: all five renderers were active at the research date. Scalar's latest GitHub release was 2026-12-18; Swagger UI v5.36.0 was 2026-11-23; Redoc 3.4.1 was 2026-12-15; RapiDoc's CLI release was 2026-12-20; Elements' npm package is 9.0.30 and its repository was pushed 2026-12-18, although its GitHub "latest release" marker is old (2021), so its release history is not a reliable activity signal. [V]

### 4.2 Renderer recommendation and caveats

**Target renderer: Scalar API Reference React wrapper.** It is the only one in this set with all of: React 19 compatibility, OpenAPI 3.1, a supported native-fetch hook, a built-in API client, a modern searchable UI, and a plausible path for a try-it console without weakening CSP. It also sanitizes Markdown descriptions through `rehype-sanitize` (via `@scalar/markdown`). [V]

Caveats that must be proven by Spike 0, not assumed:

1. **CSS isolation.** Scalar's 51 KB CSS contains global selectors and utility/highlight rules. Importing it into Engine's main document can affect Engine's own UI. Put the docs entry in its own local page (preferred) or a shadow root; do not import its CSS globally.
2. **CSP/WebView behavior.** The measured bundle has no obvious `new Function`/`eval` calls, but only a real Tauri 2 WebView test proves that Scalar's Vue app, modal client, style injection, and `adoptedStyleSheets` work under the `script-src 'self'` CSP. Swagger UI's WebAssembly references reinforce that CSP checks need to be runtime acceptance tests, not static assumptions.
3. **External features are on by default.** Scalar's Agent is enabled by default on `http://localhost` (production requires a key) and uploads the API description on first message. Configure `agent: { disabled: true }`. Hide the client button and AI links (`hideClientButton: true`, `hideOpenInAiLinks: true`), disable developer tools (`showDeveloperTools: 'never'`), do not configure an Agent key, do not configure `mcp`, do not set `proxyUrl`, and explicitly disable telemetry. Verify with a network monitor that loading and browsing docs causes no outbound requests.
4. **Keyboard conflicts.** Scalar's client binds Enter, `k`, `l`, `j`, `i`, `s`, etc. If it runs inside a same-app iframe, keyboard events are naturally isolated from Engine's window-level leader-key handling. If it runs in the same document, Engine's keymap handler must explicitly ignore Scalar's subtree. [V] (Scalar keybindings from its bundled client; Engine keymap exists in [keymap.ts](../../ui/src/keymap.ts)).
5. **Bundle size.** Scalar is ~1.6 MB gzip JS for the full reference/client bundle. It must be a lazy chunk available only when the Docs sub-tab is opened. If the product bundle budget cannot accept that, choose RapiDoc (203 KB gzip) or Swagger UI (458 KB gzip) and give up the native-fetch console for now.
6. **OpenAPI 3.2.** Scalar supports Swagger 2.0, 3.0 and 3.1 and is landing 3.2 features incrementally; Swagger UI and Redoc claim 3.2. Treat OpenAPI 3.2 as best-effort until tested. [V]
7. **Links and images.** CSP blocks remote images (`img-src 'self' data: blob:`). External anchors should be intercepted and opened through a validated external-open path (or not opened), not allowed to navigate the Engine WebView. Scalar's "Powered by Scalar" footer link and any other external links need the same treatment.

**Fallbacks**

- **RapiDoc** if small footprint and framework-neutral embedding matter more than Scalar's polished client/docs experience. It has no native-fetch bridge in this research, so its Try-it would remain browser fetch and would fail Engine CSP. Use it read-only, or only with a deliberate native bridge outside the renderer.
- **Swagger UI** if familiarity and full OpenAPI 3.2 support dominate. It is smaller than Scalar, but native try-it would require a proxy or request interception solution and would not integrate with Engine's approval model cleanly.
- **Redoc** only for read-only documentation; no console in Community Edition.
- **Stoplight Elements** is not recommended without a separate bundling and React 19 runtime spike.

Scalar references: [configuration docs](https://github.com/scalar/scalar/blob/main/documentation/configuration.md), [React wrapper package](https://www.npmjs.com/package/@scalar/api-reference-react), [API Reference README](https://github.com/scalar/scalar/tree/main/packages/api-reference), [Scalar vs Swagger UI (vendor comparison)](https://scalar.com/resources/migration/swagger-ui), [markdown sanitization package](https://www.npmjs.com/package/@scalar/markdown). Other renderer references: [Swagger UI](https://github.com/swagger-api/swagger-ui), [Redoc](https://github.com/Redocly/redoc), [RapiDoc](https://github.com/rapi-doc/RapiDoc), [Elements](https://github.com/stoplightio/elements).

---

## 5. Proposed Engine integration architecture

### 5.1 Module boundaries

**New Rust crate `engine-http` (workspace member under `crates/http`)**

- Purpose-built network policy + request executor. No Tauri or UI dependencies. It owns URL validation, DNS resolution/pinning, IP classification, redirect policy, TLS policy, request/response caps, cancellation, and redaction hooks.
- Built on the already-locked `reqwest` 0.13.5 with an explicit rustls feature set and `url`. Do not reuse the gateway's un-hardened client for arbitrary destinations.
- The public API is something like `execute(ResolvedRequest, ExecutionPolicy, CancellationToken) -> ApiResponse` plus a separate `prepare(...)` step used before approval. Files and keychain stay in the Engine service, not in this crate.
- Tests run against local HTTP servers and a deterministic resolver/policy harness.

**Engine service (`crates/engine/src/api.rs` or similarly named module)**

- Resolves project/collection/request files, validates OpenCollection YAML, resolves variables and auth references, checks/persists approvals, executes requests through `engine-http`, records redacted history, and exposes DTOs to Tauri.
- Adds API keychain access using a separate service such as `dev.engine.api`. Reuse the 3.6.3 keyring pattern from [ai.rs](../../crates/engine/src/ai.rs#L272-L334), including session fallback and persisted/not-persisted reporting.
- Reuses existing project-relative path safety, symlink checks, expected-hash writes, and atomic staging for folder/request files.

**Persistence**

- New SQLite migration `0013_api.sql`:
  - history entries (project id, collection/request ids, method, redacted URL, status, timing, sizes, error class, timestamp, optional redacted snippet);
  - project-scoped origin approvals (origin + scheme + port, address classification, granted/revoked timestamps, optional label);
  - later, run/test results linked to history.
- Integrate history with the existing retention policy and Data & diagnostics UI. Never add credential columns.

**Tauri**

- Register API commands in [lib.rs](../../apps/desktop/src-tauri/src/lib.rs) and implement them in `commands.rs` (or a new command module). Proposed command surface:
  - reads/tree: `api_tree`, `api_read_spec` (bounded, project-relative), `api_read_request`;
  - writes: `api_save_request` (validated OpenCollection YAML, expected hash, safe atomic write), `api_apply_import` (generated requests, no overwrite), collection/folder create/rename/delete through the same guarded path service;
  - execution: `api_prepare_request`, `api_execute_request`, `api_cancel_request`; later `api_prepare_run`/`api_execute_run` for collection runs;
  - environment/credentials: `api_environment_status`, `api_set_secret`, `api_clear_secret` (status only, never value reads);
  - history/approvals: `api_history`, `api_clear_history`, `api_approvals`, `api_revoke_approval`;
  - later docs console: `api_bridge_fetch` only if the iframe cannot invoke the prepare/execute commands directly, and only with the same policy checks.
  Command names are proposals; the invariant is that all network execution and all secret resolution occur in Rust.
- No new plugin-http and no change to CSP for requests. The API runner is reachable only through Tauri commands, not a loopback HTTP service.
- If the isolated-docs iframe is chosen, add only `frame-src 'self'` (and verify Tauri WebView behavior); do not add remote connect sources.
- File picker capability for external file imports can come later; project-relative file import can use the existing bounded read path first.

**UI (new `ApiPane` subtree, lazy-loaded)**

- Add `'api'` capability to the code workspace tab state and a `view.api` keymap/command-palette command. Use a short default chord once conflicts are checked (e.g. `Space a` is currently unused in [keymap.ts](../../ui/src/keymap.ts)).
- When API is active at desktop widths, expand it across the story+code columns rather than squeezing a three-pane client into the code column. Keep the rail visible (run/session controls remain useful), or add an explicit focus mode if the rail is hidden. This is a layout change requiring accessibility tests.
- Internal API navigation: **Client**, **Docs**, **History**. The Client view uses a collection/environment tree, request editor, and response pane. Docs opens the OpenAPI file/Scalar view. History is project-scoped and redacted.
- Use Engine's Base UI + Geist design language for the workspace; use CodeMirror/Shiki (already present) for JSON/YAML body editing and response highlighting. Do not add a second UI framework to the main app.
- Lazy-import the API workspace, OpenAPI parser/import module, and docs view. Follow the existing lazy `AgentPanel` pattern rather than growing [App.tsx](../../ui/src/App.tsx).

### 5.2 UI layout strategy

The existing workspace grid is `rail | story | code` ([styles.css](../../ui/src/styles.css#L339-L346)). A Postman-like client needs roughly a file tree, request editor, and response area. At 1440px the code column is not enough. Recommended behavior:

- API is still a labelled workspace tab (the user's "native API workspace tab"), but when active the workspace enters an expanded mode that gives API the story+code area. The Story pane can be hidden only in that mode (with its own scroll/selection state preserved), or API can be a full-width peer view with a clear way back to Story/Code.
- At narrower widths, keep the existing stacked responsive behavior and make the API client vertical (collection rail collapsible).
- Do not make the API tab a fifth entry that reflows only inside `.code-pane`; that would produce a hard-to-use request/response split.

### 5.3 File-backed data model

**Canonical format: OpenCollection 1.0 YAML.** It is the default format in Bruno, has a published JSON Schema, supports environment variables including `secret: true` variables without values, and is backed by MIT npm packages from Bruno Software Inc. (current npm packages are `@opencollection/schema`, `@opencollection/types`, `@opencollection/converters`; the packages are MIT, but the GitHub spec repository had **no top-level LICENSE file** at the research date — resolve that with Bruno before committing). [V]

- Store collections in a project-visible, Git-friendly tree, recommended under `.engine/api/` (configurable if product prefers). Use OpenCollection's root `opencollection.yml` + subfolder/request YAML structure.
- Preserve OpenCollection fields Engine does not implement (scripts, GraphQL/gRPC/WebSocket items, external secret providers, OAuth2 configs, etc.) on read/write so round-tripping does not destroy user data. Engine must not execute scripts it imports.
- Store Engine-only metadata (sort order, known-open tabs, origin approvals, source-spec links) in SQLite keyed by file path, not by inventing non-schema YAML fields.
- Environments live as OpenCollection environments. `secret: true` variables have **no value** in YAML; their values are keyed in the OS keychain by an opaque identifier derived from project ID, collection ID/path, environment, and variable name. A request can reference any environment variable via `{{name}}`. Auth too references variables (e.g. a bearer token variable) rather than embedding literal secrets.
- Enforce no unresolved variables at send time. Do not support JavaScript or arbitrary expressions in substitution for the near term; support nested/derived variables only if the format already requires it and with cycle/size limits.
- Ad-hoc requests that are not yet saved are stored only in memory (or as a normal saved request). History stores a redacted request snapshot; it must not be the credential source of truth.
- `.bru` is import-only in later scope. Do not write `.bru` as canonical because it is deprecated by Bruno with support ending January 2028. If a `.bru` importer needs parser work, Bruno's MIT `bruno-lang`/converters can be evaluated, but that would add a Node/JS dependency path and must be separately reviewed.
- The OpenCollection spec repository's missing top-level license is a known risk. The npm packages are MIT and the repository calls the spec "openly licensed", but the spec text/schema itself has no top-level license file; legal/provenance should still be confirmed with Bruno. If not resolved, treat the spec as an interoperability input/output format, not the core internal model, or keep a versioned adapter.

**Recommended import/export matrix**

| Format | MVP | Later |
|---|---|---|
| OpenCollection YAML | Read/write supported subset; validate with schema; preserve unknown fields | Full schema coverage; spec sync |
| Postman Collection v2.1 + environments | Import (requests, environments, auth/header/query/body basics); warn/reject scripts and unsupported features | Export |
| OpenAPI 3.0 / 3.1 | Import operations to requests; render docs | Sync/changes; console |
| Swagger 2.0 | Docs rendering via Scalar's parser/upgrader; request generation if the upgrader path passes tests | Full generation/export |
| Bruno legacy `.bru` | — | Import-only |
| Insomnia/Voiden | — | Later importer adapters |
| `.http`/curl | — | Paste-curl/later; copy-as-curl |

### 5.4 OpenAPI parsing and request generation

Use **`@scalar/openapi-parser` 0.29.38 (MIT)** in the lazy OpenAPI layer. It supports Swagger 2.0, OpenAPI 3.0, 3.1 and 3.2, with validation, dereferencing and an upgrader, and it shares the version family already shipping in Scalar. [V] This avoids maintaining two Rust parsers (`oas3` covers 3.1; `openapiv3` covers 3.0) and keeps request generation aligned with the renderer's document parsing. Rust remains authoritative for network execution and file writes.

- **Load:** project-relative local file (read-only; use a bounded read command; recommend 5 MiB max for API specs, separate from the 2 MiB editable-file cap). Do not import from URLs, accept remote `$ref`, or fetch external schemas in the MVP. Reject or clearly report external refs; support local sibling refs later.
- **Validate/normalize:** validate and dereference the document into a normalized operation list. Use the parser's upgrader for Swagger 2.0/3.0 but guard this as an adapter; test against a curated fixture set. Cap document size, reference traversal, operation count (e.g. 500) and generated file count.
- **Generate requests:** for selected operations, create OpenCollection request files:
  - folders by tag; sanitized names derived from operationId/summary; no path traversal from spec text;
  - servers/base URL chosen from OpenAPI `servers` and server variables; record the source spec path for later sync;
  - path/query/header/cookie parameters using examples/defaults/enums; missing required values become visible placeholders and prevent an accidental send only if unresolved;
  - body content type preference: JSON, then form-urlencoded; generate minimal examples from schema (objects/arrays/oneOf/anyOf/allOf handled conservatively), mark generated values;
  - security schemes become auth references to secret variables (Bearer/Basic/API key), not literal examples/credentials; OAuth2/OIDC are preserved but not executed;
  - never auto-send generated requests; show an import report listing generated operations, skipped features (webhooks, callbacks, links, unsupported composition, external refs, scripts, OAuth flows), and anything suspicious such as embedded credentials.
- **Security:** OpenAPI content is untrusted. Cap sizes, reject external loads, sanitize generated names, never interpret examples as executable code or credentials, never put example tokens in keychain automatically.
- **Alternatives:** If the import must later run headlessly/outside the UI, move normalization and generation to Rust (`oas3` for 3.1 plus `openapiv3` for 3.0), or wrap the Scalar parser behind a stable Engine import service. Either way, keep network/file policy in Rust.

### 5.5 Documentation viewer and later native console

- Open an OpenAPI document from the Editor/Explorer or API workspace. Detect OpenAPI by file content (`openapi`/`swagger` root) rather than only by filename.
- Render with Scalar in an isolated local document: a second Vite entry (e.g. `docs.html`) loaded from the Tauri asset protocol inside an iframe. This keeps Scalar's global CSS and keyboard handlers out of Engine. Use a same-origin, versioned `postMessage` protocol only if/when Try-it is enabled.
  - If Tauri WebView limitations make an iframe impractical, fall back to a Shadow DOM mount; do not load Scalar's CSS into the main document without scoping.
  - Add `frame-src 'self'` only if the iframe path is used, and verify the packaged app on Linux, macOS and Windows.
- Feed Scalar a local spec (`content`), not a URL. Disable all network-bearing/telemetry features and hide external CTAs. Verify no outbound requests. Intercept anchors.
- Render read-only docs in the MVP. The current CSP will block missed fetches; that is a safety net, not the plan.
- **Later console:** set Scalar's `customFetch` to a bridge that serializes the Fetch API request and calls the same native prepare/execute runner. Return a synthesized standard `Response`. Enforce approvals in Rust; support JSON/text/form bodies first, then form-data/files; defer OAuth2 flows and provider popups. Secrets typed into Scalar's auth panel remain ephemeral and never go to localStorage (`persistAuth: false`); they are not integrated into the Engine keychain in that first console version. Document that limitation.
- Do not enable Scalar's Agent, MCP, hosted proxy, dashboard/client upsells or Analytics. Keep `telemetry: false`, `agent: { disabled: true }`, `showDeveloperTools: 'never'`, and no `proxyUrl`.
- OAS 3.2 features and full AsyncAPI support are out of scope for the first version; show a clear unsupported-feature report.

---

## 6. Security design for the native runner

The desktop API client legitimately needs to contact loopback and private-LAN services during development. The threat model is therefore not "block all SSRF" but **prevent silent/automatic access to sensitive destinations, credential leakage, and policy bypass through redirects/DNS/renderers**. Imported collections, OpenAPI documents and environment files are untrusted input; the user is the authority for explicit sends.

### 6.1 Execution and approval flow

1. **Prepare (no network):** resolve variables, choose auth, and build a display-safe `PreparedRequest` (method, expiry/revision, origin, path, body size, auth usage count, environment, unresolved variables). Resolve the hostname with a bounded timeout and classify all returned addresses. The prepare result includes a short-lived approval token bound to a hash of the resolved request and address classes. [A] (this exact two-phase protocol is a design proposal).
2. **Approve:** if the project has no grant for that origin + address class, or the class changed, show an Engine approval dialog. For collection runs, always show a preflight listing all requests/origins/methods and require explicit confirmation (like the run plan). No request is sent from import, file save, docs rendering or background work.
3. **Execute:** the command takes the approval token, recomputes the request, verifies the origin/class and token binding, then sends. Cancel via a cancellation token. The opaque token is one-time or very short-lived; approvals for trusted origins may be persisted at project scope.
4. **Record:** store metadata and redacted history only after the response. Do not log bodies/headers by default.

Approval UX should be low-noise: project-scoped trusted origins (revocable in Settings/Data) avoid a prompt on every Send, but class changes, new origins, cross-origin redirect targets, and collection runs re-prompt. If the UI can't show approval in time, the request fails closed.

### 6.2 Network policy (proposed defaults)

| Control | Proposed default |
|---|---|
| Schemes | Only `http` and `https`. Reject `file:`, `data:`, `gopher:`, `ws:`/`wss:` (later, separately), FTP, etc. |
| URL credentials | Reject `user:password@host` in URLs; require explicit auth configuration so secrets don't end up in the visible URL/history. |
| Methods | `GET`, `POST`, `PUT`, `PATCH`, `DELETE`, `HEAD`, `OPTIONS`. Reject `CONNECT` and `TRACE` initially. |
| DNS resolution | Resolve once per request with a timeout; classify every returned IPv4/IPv6 address (including IPv4-mapped IPv6). Pin resolved addresses to the connection via per-request client resolution (`resolve_to_addrs`), preserving TLS SNI/verification. Each new send resolves again. [A] (API design; verify reqwest 0.13 behavior in tests). |
| Destination classes | Public internet, private RFC1918/ULA, loopback, and shared/CGNAT require the corresponding project approval. Hard-deny link-local (IPv4 169.254/16, IPv6 fe80::/10), cloud metadata addresses (including 169.254.169.254, fd00:ec2::254, 100.100.100.200), unspecified (0.0.0.0/::), broadcast and multicast. If any resolved address is hard-denied, reject the request. |
| Approvals | Per-project origin + address-class grant; class change requires fresh approval. Revocable. Loopback/private addresses always show their class explicitly. No approval is effective for auto-following a cross-origin redirect. |
| Redirects | Same-origin only, maximum 5 hops. Cross-origin or scheme/port changes stop and return the 3xx to the user; following requires a fresh approval. Never auto-follow a redirect from a public origin to loopback/private. Use reqwest's custom redirect policy. [V] (reqwest supports custom policies and strips sensitive headers cross-origin; stopping cross-origin is stricter.) |
| Proxies | Disable environment/system proxies for API requests in MVP (`no_proxy()`), so destination policy cannot be bypassed by a proxy resolving the target itself. A later explicit proxy setting must be aware of this and revalidate destinations. Scalar/remote proxies are never used. |
| TLS | rustls, platform verifier, certificate validation on. No "ignore certificate errors" toggle. Custom CA/client certs later when explicitly configured. |
| Cookies | No automatic cookie jar in MVP. `Set-Cookie` is shown redacted; cookies are manual. Later: opt-in, host-scoped jar with cross-origin stripping. |
| Timeouts | Connect timeout 10s; total timeout 60s; user can choose 1–300s with a 300s hard cap. Per-request cancellation. |
| Body limits | Request body ≤10 MiB; response body ≤10 MiB after decompression, with explicit truncation/denied error if exceeded. No file uploads in MVP. Use streaming reads and stop at the cap; do not trust `Content-Length`. |
| Headers | Validate names/values with `http` types. Strip/reject hop-by-hop and transport-managed headers (Host, Content-Length, Transfer-Encoding, Connection, Upgrade, Proxy-*, TE, Trailer). Allow explicit auth/cookies after approval. |
| Concurrency | At most 4 in-flight API requests per project; collection runs are serial by default or bounded. |
| Error/log redaction | Never include Authorization/Cookie/API-key values; redact known secret values and sensitive keys in errors, history, diagnostics and logs. |

The task-specific context is important: this is a **user-driven** desktop client, not a server-side SSRF endpoint. Blocking all private addresses would make the feature useless for local API development. The controls above make access to loopback/private/metadata explicit, bounded and non-persistent unless approved.

### 6.3 Credentials and secrets

- Reuse OS keychain for API secret variables. Store only opaque IDs as keyring usernames; store the variable name in the file. Don't use raw project paths as usernames; project IDs are more stable and less revealing.
- On keychain failure, keep values in a process-local map only and report `persisted: false`. No plaintext fallback in the app data directory.
- Never auto-load `.env` files. OpenCollection has `dotEnvFilePath`; imported files may reference `.env`; this must not be loaded silently. If later supported, require an explicit user action and apply redaction/bounds.
- External secret providers (Vault/AWS/Azure/GCP/1Password in OpenCollection) are preserved but not resolved in the MVP.
- Scalar docs: `persistAuth: false`; no Agent/analytics; the OpenAPI document and any auth entered into the docs client must stay local to the WebView. In the later console version, the native bridge performs policy checks; front-end credentials still need to be treated as untrusted input.
- Do not store `Authorization`, `Cookie`, `Set-Cookie`, API keys, or known secret values in history, SQLite, diagnostics, or logs. Use a per-request known-secret registry so arbitrary token formats are redacted, not just regex-matching cloud keys. Engine already has redaction helpers in evidence/AI code; extend with API-specific sensitive headers/keys and known-value replacement. [V] (Insomnia's sensitive-values registry is a useful reference for this pattern.)

### 6.4 Renderer and content security

- Keep `script-src 'self'` and remote `connect-src` denied. No browser fetch path is enabled for API execution.
- Runtime Check: Scalar loader must not trigger `proxy.scalar.com`, Scalar Agent, or telemetry. The bundle still contains strings for hosted services and the default Agent path. [V]
- OpenAPI descriptions are sanitized Markdown; still treat them as untrusted. Remote images remain blocked by CSP; external anchors need a safe-open handler. No raw HTML execution.
- No JS pre/post scripts, `pm.*` compatibility, or template eval in the MVP. Those are a separate sandboxed-execution project with timeouts, no network/files, and an explicit threat model.
- Parse limits for OpenAPI/YAML: file size, alias/anchor bombs, `$ref` cycles/depth. Do not resolve remote `$ref`.
- Tests should verify no secret text appears in API history, error payloads, process logs, or crash diagnostics.

---

## 7. MVP and later scope

### 7.1 MVP (recommended first deliverable)

1. **Native runner** (`engine-http`) with policy controls in §6, cancellation, limits and redaction. Tauri commands for prepare/execute/cancel/history/approvals.
2. **API tab** with collection tree, request editor (method, URL, params, headers, auth: none/bearer/basic/API key, body: none/raw JSON/text/form-urlencoded), environment selector, response viewer (status/time/size, headers, body; JSON/text rendering; no active HTML), and history. File operations for saving requests through Engine's safe write path.
3. **File-backed collections**: OpenCollection YAML read/write subset; non-secret environments; secret variables in OS keychain; secret status UI; missing-secret and unresolved-variable errors. Preserve unknown fields.
4. **Imports:** OpenAPI 3.0/3.1 → requests with an import report (Swagger 2.0 docs and import only if the upgrader tests pass), Postman Collection v2.1 + environments, existing OpenCollection trees. No remote spec URLs, no external `$ref`. No automatic sends.
5. **Docs:** read-only Scalar API Reference in an isolated view; config hardened per §5.5; no Try-it yet (hide the test button until the native bridge exists). OpenAPI docs can be opened from an OpenAPI file. No Agent/analytics/proxy.
6. **Persistence:** migration 0013 for redacted history and project origin approvals; retention integration; Data & diagnostics integration; clear history/revoke approvals.
7. **Tests/acceptance:** Rust policy/runner tests with local servers; YAML/OpenAPI/Postman fixture tests; UI tests; security tests; manual Tauri smoke with network disabled for docs. Accessible tab/dialog/keyboard behavior.
8. **No** OAuth2, file uploads, cookies jar, collection runner, scripts, WebSockets/GraphQL/gRPC/SSE, or custom CA/proxy.

This MVP covers running endpoints, collections, environments, headers, basic auth, bodies, responses, history, OpenAPI import, and a docs viewer. The "console" in this MVP is the API workspace's request/response experience (including requests generated from the spec); the embedded documentation Try-it console is delivered in Phase 2 so that it can use the same native runner and approval policy from the start.

### 7.2 Later phases (in priority order)

1. **Interactive OpenAPI console:** Scalar `customFetch` bridge → native prepare/execute. Support JSON/text/form bodies, approval UI and per-origin trust; document that OAuth2 and provider popups are unavailable. Add "Open in API workspace" from docs if native direct try isn't ready.
2. **Collection runner and tests:** collection/folder runner with preflight approval and stop; declarative assertions (status, headers, JSON path, response time/size, schema checks); move-only later to sandboxed JS scripts. Prefer adding Engine test metadata in SQLite or a clearly namespaced structure; do not silently execute imported OpenCollection/Bruno/Postman scripts.
3. **Form/multipart/file upload, binary/download responses, cookies (opt-in), OAuth2 (system browser + loopback, PKCE), custom CA/client certs, proxies** — each with security tests and explicit settings.
4. **OpenAPI export/sync and request diffing**, plus export to Postman v2.1 and (later) `.bru` import.
5. **Additional protocols**: SSE/WebSocket/GraphQL and gRPC only with separate runners/protocol policies. Do not lump them into the HTTP MVP.
6. **Engine integration opportunities:** source linked docs to code; base URL/ports from active run session; record API calls as Engine Actions/evidence if product wants more than an isolated client. Do not send platform telemetry.
7. **Spec/docs polish:** OpenAPI 3.2, local multi-file `$ref`, local images, source maps, spec linting, doc search.

### 7.3 Explicitly out of scope for now

- Importing/executing arbitrary JavaScript from Postman/Bruno/OpenCollection.
- Hosted proxies (Scalar's proxy, Hoppscotch Agent, etc.) and any loopback HTTP bridge.
- Browser-extension/agent-based CORS bypasses.
- Auto-fetching remote OpenAPI URLs or remote `$ref` during import/render.
- Commercial/enterprise clients or paid renderer features (Redoc Replay, Scalar Agent/hosted services).

---

## 8. Bundle footprint and external-network requirements

### 8.1 Measurements

Measured outside the repository with esbuild 0.25.10, release-mode minified ESM, React/ReactDOM external, no code splitting. Sources were installed in a temporary directory; nothing was added to Engine's dependencies or lockfile. [M]

| Renderer entry | JS raw | JS gzip | CSS raw | CSS gzip | Notes |
|---|---:|---:|---:|---:|---|
| Scalar API Reference React | 5,473,083 B | **1,586,028 B** | 331,734 B | **51,279 B** | includes Vue + client stack; React external |
| Swagger UI React | 1,642,816 B | **457,950 B** | 203,848 B | **29,394 B** | CSS separate; no React |
| Redoc (`RedocStandalone` React entry) | 2,332,553 B | **667,308 B** | (bundled) | — | React external; needs React Router/Styled Components. The standalone bundle measured 2,529,222 B raw / 718,603 B gzip. |
| RapiDoc | 738,514 B | **203,207 B** | — | — | custom element; no runtime deps |
| Stoplight Elements web components | 2,084,203 B | **613,542 B** | (bundled) | — | React entry measurement failed on Node `url` |
| Engine baseline main entry (`ui/dist/assets/index-*.js`) | 514,438 B | 153,318 B | — | — | current build |

Observations:

- Scalar is roughly **10.3× the initial Engine JS size gzipped** and nearly **1.8× the current total JS gzip** for the app. It is a desktop app, so this is not a catastrophic download, but it is a real product/install-size and startup-bundle cost. Keep it lazy; never import it at top level. Total Tauri installer resources also include SBOM/notices and the JVM agent jars. [V][M]
- RapiDoc is dramatically smaller; if the product cannot accept Scalar's size, use RapiDoc for read-only docs and a native request console separately.
- All renderers can be bundled from npm and served locally. None requires a CDN. Scalar currently uses a system font stack, so there is no web-font fetch requirement. [V]
- Swagger UI's bundle contains CSP-sensitive code (`new Function` fallback, WebAssembly references). If someone proposes it, run the actual CSP/WebView acceptance test first. [V][M]
- Engine's production app currently has no HTTP plugin. Adding no remote `connect-src` means a renderer's accidental direct fetch is blocked; that is desirable defense-in-depth, not a reason to skip configuration.

### 8.2 External network requirements

- **Docs and API workspace must work offline for rendering.** Spec and collection files come from the project; no spec URL fetch. OpenAPI components, fonts, icons and CSS are all local.
- Required Scalar flags/options for offline/privacy:
  - load spec via inline `content`, not URL;
  - `agent: { disabled: true }`, no Agent key;
  - `showDeveloperTools: 'never'`, no `mcp`; hide client button, AI links; no `proxyUrl`;
  - `telemetry: false`; `persistAuth: false`; `persistSelectedClient: false`;
  - customFetch must not forward to any hosted proxy; a local-only denial of external fetches is the safe default until the native bridge exists.
- External links found in docs should be opened only through a controlled engine action after validation; they should not navigate the app window. [A]
- No CDN, no remote fonts, no customer telemetry. Scalar's source includes hosted URLs; configuration plus CSP plus network-monitor acceptance tests are required. [V]

---

## 9. Delivery and test plan

### 9.1 Spike 0 (before Scalar commitment)

- Build a throwaway Tauri page (outside product code) that mounts Scalar from local assets, in a same-origin iframe or shadow root, with no Agent/analytics/client upload.
- Assert: no CSP errors, no outbound network from docs rendering, no CSS leakage into Engine's main DOM, keyboard shortcuts isolated, dark/light theme matching, accessible tab/focus behavior, and docs load from a local spec.
- Attempt a `customFetch` bridge for GET+JSON/multipart/text using a mock native command; record what part of the Fetch API Scalar actually needs (Request/Headers/Body types, streaming, redirects, OAuth).
- Decide isolation mechanism and add only the minimum CSP change if an iframe is used.

### 9.2 Automated tests for the MVP

**Rust (`engine-http` + Engine service)**

- Address classification table for IPv4, IPv6, IPv4-mapped IPv6, loopback, RFC1918, CGNAT, link-local, metadata, multicast, unspecified.
- DNS: mixed public/private, hard-denied address, rebinding/class change between approval and execution, per-request pinning, explicit loopback approval, metadata hard-deny even with approval.
- Redirects: same-origin follow limits, cross-origin stop, scheme downgrade stop, 3xx returned to UI, sensitive headers not forwarded.
- Limits: request/response size boundaries, gzip/decompression cap, timeouts, cancellation, concurrency.
- Headers/methods: forbidden headers, invalid CRLF, CONNECT/TRACE rejection.
- Redaction: known secret values, Authorization/Cookie/API-key headers, query keys, error strings, history rows, no secret in logs.
- Approval binding: token binds to method/URL/headers/body hash and address classes; tampering invalidates; credentials resolution never returns values to UI.
- Keychain fake/session fallback behavior and clear/revoke semantics.

**Formats/import**

- OpenCollection round-trip with unknown fields preserved.
- Secret variables are read from keychain and never emitted to YAML.
- Postman v2.1 import fixture with scripts/unsupported constructs yields a report and no code execution.
- OpenAPI 3.0/3.1 fixtures; external `$ref` rejected; remote URLs not fetched; operation count/size caps; path traversal names sanitized.
- OpenAPI generation output snapshots and no secrets from examples copied into auth fields.

**UI**

- Roving tablist, keyboard operation, focus return, accessibility (axe) for API tabs/dialogs.
- Request/response rendering cross-site scripting checks; no active content; no remote image loading.
- History redaction display; env secret masks.
- Regression: current app tests remain green; initial bundle does not import API/docs chunks.
- Add a bundle budget gate/report (e.g. docs chunk named and lazy-loaded; initial entry unchanged).

### 9.3 Manual/Tauri acceptance

- On Linux, macOS and Windows WebView: docs render, no CSP violations, no external network observed while loading/browsing.
- First Send to a new origin prompts; revoke and retry prompts; class change prompts; metadata and link-local denied; private/loopback allowed only after explicit approval; docs try-it (later) uses same prompt path.
- Stop/cancel mid-request; response over limit shows a clear failure and does not freeze UI; oversized request rejected.
- App restart: collections/environments still work from project files; non-secret data persists; secret values come only from keychain; missing keychain reports `persisted: false`.
- Import Petstore-like 3.0/3.1 specs and Postman fixture; inspect import report; no automatic sends.

---

## 10. Risks, assumptions and open decisions

| Risk / decision | Severity | Mitigation / what to verify first |
|---|---|---|
| Scalar CSS leaks into Engine or its modal teleports outside isolation | High | Spike 0; use a local-document iframe or shadow root; never import its CSS into the main document; test all Scalar overlays. |
| Scalar's Agent/default hosted features or analytics make network calls | High | Explicit disabling config, no Agent key/proxy, CSP deny, network-monitor tests; audit dependency versions on every upgrade. |
| Scalar bundle is far larger than the initial app and duplicates Vue | Medium-high | Lazy docs chunk; budget gate; fallback to RapiDoc/Swagger UI. (Scalar includes its own client; reuse it for console to get value from the weight.) |
| Scalar Try-it customFetch does not cover all request shapes (FormData, streams, redirects, OAuth) | Medium | Phase-2 spike with real Fetch API/body cases; constrain console to supported shapes initially; keep OAuth2 out. |
| Scalar CSP behavior differs across WebViews | High | Actual packaged Tauri smoke tests on all three OSes; fallback renderer; do not weaken CSP casually. |
| OpenCollection spec repo lacks a top-level license file | Medium | Confirm with Bruno; npm packages are MIT. Keep adapter/versioning; do not make the external spec the only internal representation. Spec/package versioning is young (spec 1.0.0, npm 0.16.1). |
| Format churn (Bruno deprecates `.bru`, OpenCollection evolves) | Medium | Canonical versioned adapter, round-trip tests, preserve unknown fields, import-only legacy formats, explicit migrations. |
| Per-request file writes and external edits | Medium | Reuse Engine's expected-hash/atomic writes and watcher; surface external changes and merge conflicts; no concurrent silent overwrite. |
| Approval fatigue → users click through | Medium-high | Project-scoped trust with visible/revocable grants; no prompts for trusted origins; don't prompt for every GET to the same origin; do prompt for class changes/redirects/collection runs. Keep display concise and accurate. |
| True SSRF/DNS bypasses (redirects, DNS rebinding, proxies) | High | Pin resolved addresses, validate at connect, stop cross-origin redirects, disable env proxies, hard-deny metadata/link-local, tests. |
| Secret leakage via responses, errors, history, copy-as-cURL | High | Known-secret-value redaction; no persistence of secrets; explicit reveal/copy; tests that scan persisted/console artifacts. |
| Credentials in files (user or imported) | High | Secret variables have no value in YAML; warn on literal auth values; offer "move to keychain"; imports never write example credentials. |
| OpenAPI parser resource exhaustion or malicious content | Medium | Size/operation/depth/alias caps; internal refs only on import; parse outside the main interaction path where possible; CSP marks. |
| Keychain unavailable on some Linux setups | Medium | Session fallback, surface `persisted: false`, never plaintext fallback on disk. |
| OAuth2 and scripting are underestimated | High | Defer; require separate design/security review. Use system browser + loopback + PKCE if OAuth2 is added; do not use embedded provider login. |
| Raw `fetch` bypass from future dependencies | Medium | CSP deny, no `tauri-plugin-http`, command-only network access, code review, no localhost bridge. |
| Package/license transparency | Medium | Pin exact versions, regenerate SBOM/third-party notices, run npm audits and license review for the high-dependency Scalar tree. |
| `.engine/api` directory visibility | Low-medium | Decide whether to show it in the Explorer or exclude from code index; document it and preserve Git usability. |
| No localhost proxy means browser-based renderers can't send requests | Low (by design) | Use native runner; don't enable try-it in renderers without a bridge. |
| Effort | — | Not estimated here. The native runner/security and format adapter are real work; treat the API workspace as a product slice, not a widget. |

**Assumptions not verified by this research**

- The exact Scalar configuration options behave as documented inside the Tauri WebView; customFetch covers all Try-it request shapes; an iframe/shadow-root prevents all CSS/telemetry leaks.
- Scalar's React wrapper and its internal UI client remain compatible with Engine's React/Vite/Tauri versions over time.
- `reqwest` per-request DNS pinning and redirect-policy behavior can be implemented exactly as described without breaking TLS SNI, HTTP/2 or proxy behavior. (Tests required.)
- OpenCollection's spec license and long-term governance are acceptable to the product.
- The Engine build's CSP can be amended with `frame-src 'self'` if needed without a Tauri/WebView regression.
- A lazily loaded ~1.6 MB gzip docs chunk is acceptable once it is excluded from the initial entry and the installer/bundle budget, third-party notices and SBOM impact are reviewed. This is a product decision.
- The keychain works in the target Linux distribution with the same behavior as Engine's existing AI-key path; headless/keyring-less sessions must show `persisted: false`.

---

## 11. Verification notes

- Engine repository was not modified. The worktree was clean after research. Dependencies were installed only in `/home/elam/tmp/api-research` for bundle measurements, not in the Engine repository. No Engine dependencies were upgraded.
- No full Tauri runtime or WebView integration was built for this research; Scalar React 19 and OpenAPI 3.1 support are verified from package metadata/source/docs, while runtime behavior in Tauri is explicitly a spike.
- Versions reflect docs/npm/GitHub as of **2026-12-20**. These are fast-moving projects; pin and re-check before implementation.

**Engine sources inspected (representative)**

- [ui/package.json](../../ui/package.json)
- [apps/desktop/src-tauri/tauri.conf.json](../../apps/desktop/src-tauri/tauri.conf.json)
- [apps/desktop/src-tauri/capabilities/default.json](../../apps/desktop/src-tauri/capabilities/default.json)
- [apps/desktop/src-tauri/src/lib.rs](../../apps/desktop/src-tauri/src/lib.rs)
- [crates/engine/src/ai.rs](../../crates/engine/src/ai.rs)
- [crates/engine/src/engine.rs](../../crates/engine/src/engine.rs)
- [crates/engine/src/agent.rs](../../crates/engine/src/agent.rs)
- [crates/store/src/lib.rs](../../crates/store/src/lib.rs)
- [ui/src/components/CodePane.tsx](../../ui/src/components/CodePane.tsx)
- [ui/src/App.tsx](../../ui/src/App.tsx)
- [ui/src/styles.css](../../ui/src/styles.css)
- [deny.toml](../../deny.toml)
- [Cargo.lock](../../Cargo.lock)

**Primary external sources**

- API clients: [Bruno](https://github.com/usebruno/bruno), [Bruno v4.4.0 release](https://github.com/usebruno/bruno/releases/tag/v4.4.0), [OpenCollection docs](https://docs.usebruno.com/opencollection-yaml/overview), [Hoppscotch](https://github.com/hoppscotch/hoppscotch), [Hoppscotch desktop docs](https://docs.hoppscotch.io/documentation/clients/desktop), [Insomnia](https://github.com/Kong/insomnia), [Insomnia 13.5.0](https://github.com/Kong/insomnia/releases/tag/core%4013.5.0), [Yaak](https://github.com/mountain-loop/yaak), [Yaak terms/pricing](https://yaak.app/terms), [Scalar API Client](https://github.com/scalar/scalar/tree/main/packages/api-client), [Voiden](https://github.com/VoidenHQ/voiden), [HTTPie CLI](https://github.com/httpie/cli), [Thunder Client support/license](https://github.com/thunderclient/thunder-client-support), [httpyac](https://github.com/AnWeber/httpyac), [Tiger](https://github.com/jtaoufik/tiger), [Firecamp](https://github.com/firecamp-dev/firecamp).
- OpenAPI renderers: [Swagger UI](https://github.com/swagger-api/swagger-ui) and [compatibility table](https://github.com/swagger-api/swagger-ui#compatibility), [Redoc](https://github.com/Redocly/redoc), [Scalar](https://github.com/scalar/scalar), [Scalar configuration](https://github.com/scalar/scalar/blob/main/documentation/configuration.md), [RapiDoc](https://github.com/rapi-doc/RapiDoc), [Stoplight Elements](https://github.com/stoplightio/elements).
- Formats and security: [OpenCollection](https://github.com/opencollection-dev/opencollection), [OpenCollection spec](https://spec.opencollection.com), [Scalar OpenAPI parser](https://www.npmjs.com/package/@scalar/openapi-parser), [reqwest](https://github.com/seanmonstar/reqwest), [reqwest 0.13.5 changelog](https://github.com/seanmonstar/reqwest/blob/master/CHANGELOG.md), [OWASP SSRF Prevention Cheat Sheet](https://cheatsheetseries.owasp.org/cheatsheets/Server_Side_Request_Forgery_Prevention_Cheat_Sheet.html).
- Engine's existing constraints and approval/keychain patterns were read directly from this worktree (links above).
