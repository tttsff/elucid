# Elucid (Engine 0.1 codebase) — third-party notices and SBOM

Elucid is the visible product name for the Engine 0.1 codebase. Engine 0.1 Linux release bundles and the macOS CI bundles are built from this repository. This notice was refreshed for the final phase 2B Test Explorer build. Phase 2B adds no third-party Rust or npm dependency on top of phase 2A: the Rust graph gains only the first-party `engine-testing` workspace crate (`publish = false`) and the `engine` crate gains an `engine` dev-dependency edge that reuses the already-present `rusqlite`; the production UI graph is unchanged at 312 components. The phase 2A terminal-workspace build had added the MIT `@xterm/addon-search` 0.16.0 and `@xterm/addon-web-links` 0.12.0 UI dependencies on top of the Elucid-visible-brand build with the Story source fallback and the web, voice, API/OpenAPI and Quick Open features. The package, binary, app identifier, `.engine/` workspace data, desktop-entry filenames and AppImage file name retain the Engine identity; the deb, rpm, AppImage and pacman desktop-entry display names use Elucid. The package version remains 0.1.0. The codebase has not been published as a package, and the project owner has not selected its own licence.
 Phase 3 adds only the first-party `engine-secrets` and `engine-skills`
workspace crates; there are no new third-party Rust or npm dependencies.

## Engine workspace licence

Engine's source is not published in this repository snapshot; no final workspace licence, `LICENSE` or `NOTICE` file has been selected. The workspace crates are marked `publish = false` and are treated as private by the dependency policy (`deny.toml`), so they are not subject to the dependency-licence allowlist. They have no licence metadata and no licence field in the SBOM. Before public distribution the owner must choose the Engine licence and add the corresponding files.

## Principal third-party components

| Component | Use | Licence |
| --- | --- | --- |
| Tauri 2.13 / tao / wry | desktop shell | MIT or Apache-2.0 |
| Rust crates pinned in `Cargo.lock` | Engine core (tokio, serde, rusqlite, axum/http, tonic/prost, reqwest/rustls, roxmltree, regex, keyring with native platform backends, serde_yaml, cpal, uuid, thiserror, ort, tokenizers, etc.) | per-crate; MIT/Apache-2.0/BSD/ISC/MPL-2.0/Unicode-3.0 families, listed in the SBOM |
| portable-pty 0.9 and similar 3 | PTY process management and agent diff generation | MIT / Apache-2.0 |
| tauri-plugin-dialog 2.9, @tauri-apps/plugin-dialog 2.9, tauri-plugin-fs 2.8, tauri-plugin 2.8 and rfd 0.18 | Native folder chooser and Tauri plugin support | Apache-2.0 OR MIT / MIT (rfd) |
| OpenTelemetry Java agent 2.34.0 | JVM runtime evidence (downloaded by `scripts/prepare-jvm-agent.sh`, not committed) | Apache-2.0; the jar embeds its dependency licence report and full licence files under `META-INF/licenses/` |
| Engine JVM extension | optional method spans/hello | Engine source |
| Spring Boot 4.2.1, Spring Web/JDBC/Actuator, H2 | `fixtures/web-spring` demonstration/test only | Apache-2.0 / MPL-2.0 / EPL-2.0 (H2 dual) |
| Maven Wrapper 3.9.11 | builds/tests | Apache-2.0 |
| React 19, Vite 8, TypeScript 7, Tailwind CSS 4, Base UI, lucide-react, Geist fonts | UI | MIT / Apache-2.0 / ISC / SIL-OFL-1.1 |
| Shiki 4.6.1 with @shikijs packages, vscode-textmate and the Oniguruma WASM engine | Code-view syntax highlighting (lazy-loaded, bundled in desktop packages) | MIT (Shiki, vscode-textmate); BSD-2-Clause (Oniguruma) |
| CodeMirror 6, @codemirror/* and @lezer/highlight | Editable code workspace (lazy-loaded, bundled in desktop packages) | MIT |
| RapiDoc 15.2.1 | Lazy-loaded read-only OpenAPI 3.x/Swagger 2.0 documentation viewer; Try-it, auth, mock and MCP disabled | MIT |
| cpal 0.18.2, hound 3.5.1, rubato 0.16.2, PulseAudio 0.3.2 and ALSA backend crates | Native agent voice capture, in-memory WAV conversion and resampling | Apache-2.0 (cpal, hound); Apache-2.0 or MIT (alsa); MIT (rubato, pulseaudio, alsa-sys) |
| keyring 3.6.3 with native platform backends, dbus-secret-service 4.2.1 | OS-keychain storage for AI/API secrets; session fallback when unavailable | MIT/Apache-2.0; uses D-Bus Secret Service on Linux, Keychain on macOS and the Credential Store on Windows |
| xterm.js 6, @xterm/addon-fit, @xterm/addon-search 0.16.0 and @xterm/addon-web-links 0.12.0 | Interactive multi-tab PTY terminal workspace with search and safe URL links (lazy-loaded, bundled in desktop packages) | MIT |
| Vitest, Testing Library, oxlint, jsdom | UI tests | MIT / Apache-2.0 / ISC |
| Playwright 1.66.1 + Chromium | gated fixture/onboarding tests only | Apache-2.0 (Playwright); Chromium licences |
| `google/embeddinggemma-2` @ `f9972ac22e696a105c482202646979e33e4b5a1e` | optional semantic search base model (Apache-2.0) | Apache-2.0 |
| `onnx-community/embeddinggemma-2-ONNX` @ `daa72c51243991dfcaf9f9137d2c573d8f7790c0` | pinned ONNX text conversion used by Engine's search | Apache-2.0 |
| `EmbeddingGemma` text model files | downloaded only after an explicit user action, cached under the application data directory | Apache-2.0 (per upstream model card) |

Linux packages declare runtime dependencies on ALSA and D-Bus for the native voice and keyring features. They do not bundle those system libraries. Native PipeWire is not compiled; PipeWire desktops use the PulseAudio compatibility server. The API workspace deliberately keeps RapiDoc's Try-it, authentication, mock-server and MCP features disabled; it never becomes a network send path.

The EmbeddingGemma 2 model is **not** bundled with Engine 0.1. The app downloads only the pinned quantized text ONNX artifact after an explicit user action, verifies pinned byte lengths and SHA-256 hashes, and never automatically checks for model updates. Attribution and licence text must accompany any distribution that bundles or redistributes the model files. Built desktop packages bundle the pinned OpenTelemetry agent and the Engine extension under `agents/`; any redistributed package must also include the agent's Apache-2.0 notices, which are embedded in the jar and copied into `notices/`.

## SBOM

The release SBOMs are in [sbom](sbom/README.md):

- `engine-0.1.cdx.json` is the aggregate CycloneDX 1.6 BOM, rooted at `Engine` 0.1.0, with nested BOMs for the Rust desktop application (703 components, including the first-party `engine-testing`, `engine-secrets` and `engine-skills` crates), the production UI dependencies (312 components, including RapiDoc and the phase 2A `@xterm/addon-search`/`@xterm/addon-web-links` add-ons), the Engine JVM extension (19 provided compile dependencies), and the bundled OpenTelemetry Java agent (64 shaded dependencies parsed from its own licence report); the aggregate has 1,102 components recursively.
- The Rust BOM is `cargo-cyclonedx` 0.5.10 output over the resolved workspace graph for all targets. It is a conservative inventory: it includes build/test-only and non-host-target dependencies, not a per-binary link map. Absolute checkout paths and Cargo target shims are normalized by `scripts/normalize-rust-sbom.py`.
- The UI BOM is `npm sbom` production-dependency output (development-only packages such as Vitest, Vite and TypeScript are omitted).
- The JVM-extension BOM is generated by `cyclonedx-maven-plugin` 2.9.3 with test scope off and provided scope on; the OpenTelemetry API it references is supplied at runtime by the agent.
- The agent BOM is generated by `scripts/generate-otel-agent-sbom.py` from `META-INF/licenses/licenses.md` inside the agent jar, and records only agent-to-component dependency edges. The extracted report is in [licenses/opentelemetry-javaagent-2.34.0-licenses.md](licenses/opentelemetry-javaagent-2.34.0-licenses.md).
- The aggregate and all ecosystem BOMs were validated with CycloneDX CLI 0.33.1. The aggregate BOM is shipped in each Linux package and in the macOS CI bundle with this file and the agent licence report under `notices/`.

## Dependency audits

- `cargo-deny` 0.22.3 `cargo deny check` passes advisories, bans, licences and sources with the repository's `deny.toml`. The allowlist covers the licences present in the graph (MIT, Apache-2.0, Apache-2.0 WITH LLVM-exception, BSD-2-Clause, BSD-3-Clause, ISC, 0BSD, BSL-1.0, CC0-1.0, CDLA-Permissive-2.0, MPL-2.0, Unicode-3.0, Unlicense and Zlib); the MPL-2.0 components are used unmodified.
- `npm --prefix ui audit --omit=dev` and the full `npm --prefix ui audit` both report zero vulnerabilities.
- The CI `dependency-policy` job runs these checks with a checksum-pinned cargo-deny download and Node.js 24.

## Remaining licensing and distribution gaps

- Engine's own licence, `LICENSE`/`NOTICE` and the public AUR source URL are not decided.
- Full licence texts for every Rust and npm dependency are not collected into one bundle; their SPDX identifiers and versions are recorded in the notices and SBOM, and the original packages contain their licence files. The agent's embedded licence files and report are included.
- Java dependency vulnerability scanning and signed SBOM attestations have not been produced.
- The baseline Linux packages were built locally in Ubuntu 24.04.5; the `.deb` passed a package-manager clean install and lifecycle in that distribution, and the AppImage/RPM payloads were smoke-launched. The current phase 2B Test Explorer build uses this refreshed notice and SBOM and has its own record in the [Test Explorer build notes](2026-12-21-test-explorer.md); the earlier [final branch build](2026-12-20-engine-0.1-final-build.md) and [post-baseline editor/agent build](2026-12-20-editor-agent-build.md) have their own records. AUR publication, packaged Fedora/Arch clean installs and macOS `.app`/`.dmg` signing/notarization remain unverified or external.
