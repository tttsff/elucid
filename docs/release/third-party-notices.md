# Elucid 0.1 third-party notices and SBOM

Elucid is released under the [MIT License](../../LICENSE). Release bundles embed this
notice, the aggregate CycloneDX SBOM and the OpenTelemetry Java agent licence report under
`notices/`.

## Principal third-party components

| Component | Use | Licence |
| --- | --- | --- |
| Tauri 2.13 / tao / wry | Desktop shell | MIT or Apache-2.0 |
| Rust crates pinned in `Cargo.lock` | Core runtime (tokio, serde, rusqlite, axum/http, tonic/prost, reqwest/rustls, roxmltree, regex, keyring with native platform backends, serde_json, sha2, zip, notify, portable-pty and others) | MIT / Apache-2.0 / BSD / ISC (see SBOM) |
| portable-pty 0.9 and similar 3 | PTY process management and agent diff generation | MIT / Apache-2.0 |
| tauri-plugin-dialog 2.9, @tauri-apps/plugin-dialog 2.9, tauri-plugin-fs 2.8, tauri-plugin 2.8 and rfd 0.18 | Native folder chooser and Tauri plugin support | Apache-2.0 |
| OpenTelemetry Java agent 2.34.0 | JVM runtime evidence (downloaded by `scripts/prepare-jvm-agent.sh`, not committed) | Apache-2.0; the jar embeds its dependency licence report |
| Elucid JVM extension (`agents/jvm`) | Optional method spans and JVM runtime evidence | MIT |
| Spring Boot 4.2.1, Spring Web/JDBC/Actuator, H2 | `fixtures/web-spring` demonstration/test only | Apache-2.0 / MPL-2.0 / EPL-2.0 (H2 dual) |
| Maven Wrapper 3.9.11 | Builds/tests | Apache-2.0 |
| React 19, Vite 8, TypeScript 7, Tailwind CSS 4, Base UI, lucide-react, Geist fonts | UI | MIT / Apache-2.0 / ISC / SIL-OFL-1.1 |
| Shiki 4.6.1 with @shikijs packages, vscode-textmate and the Oniguruma WASM engine | Code-view syntax highlighting (lazy-loaded, bundled in desktop packages) | MIT (Shiki: MIT; Oniguruma: BSD-2-Clause) |
| CodeMirror 6, @codemirror/* and @lezer/highlight | Editable code workspace (lazy-loaded, bundled in desktop packages) | MIT |
| RapiDoc 15.2.1 | Lazy-loaded read-only OpenAPI 3.x/Swagger 2.0 documentation viewer; Try-it, auth, mock and MCP disabled | MIT |
| cpal 0.18.2, hound 3.5.1, rubato 0.16.2, PulseAudio 0.3.2 and ALSA backend crates | Native agent voice capture, in-memory WAV conversion and resampling | Apache-2.0 (cpal, hound); Apache-2.0 or MIT (alsa); MIT (rubato, pulseaudio) |
| realfft 3.5.1 (rustfft) | Echo cancellation in voice mode | MIT (MIT or Apache-2.0) |
| `onnx-community/wespeaker-voxceleb-resnet34-LM` (WeSpeaker ResNet34-LM) | Optional Voice ID model; downloaded only after an explicit user action | CC-BY-4.0 (WeSpeaker) |
| Piper 2023.11.14-2 (rhasspy/piper) with ONNX Runtime and eSpeak NG | Optional fast voice on Linux; a separate program, downloaded only after an explicit user action and not bundled | MIT; ONNX Runtime MIT; eSpeak NG GPL-3.0 |
| Piper voices `sv_SE-nst-medium` and `en_US-ljspeech-medium` | Optional voices for it, downloaded with it | CC0 (NST); public domain (LJ Speech) |
| keyring 3.6.3 with native platform backends, dbus-secret-service 4.2.1 | OS-keychain storage for AI/API secrets; session fallback when unavailable | MIT/Apache-2.0; uses D-Bus Secret Service on Linux, Keychain on macOS |
| xterm.js 6, @xterm/addon-fit, @xterm/addon-search 0.16.0 and @xterm/addon-web-links 0.12.0 | Interactive multi-tab PTY terminal workspace with search and safe URL links (lazy-loaded, bundled in desktop packages) | MIT |
| Vitest, Testing Library, oxlint, jsdom | UI tests | MIT / Apache-2.0 / ISC |
| Playwright 1.66.1 + Chromium | Gated fixture/onboarding tests only | Apache-2.0 (Playwright); Chromium licences |
| `google/embeddinggemma-2` @ `f9972ac22e696a105c482202646979e33e4b5a1e` | Optional semantic search base model | Apache-2.0 |
| `onnx-community/embeddinggemma-2-ONNX` @ `daa72c51243991dfcaf9f9137d2c573d8f7790c0` | Pinned ONNX text conversion for semantic search | Apache-2.0 |
| `EmbeddingGemma` text model files | Downloaded only after an explicit user action, cached under the application data directory | Apache-2.0 (per upstream model card) |

Linux packages declare runtime dependencies on ALSA and D-Bus for the native voice and
keyring features; they do not bundle those system libraries. Native PipeWire is not
compiled; PipeWire desktops use the PulseAudio compatibility layer.

The EmbeddingGemma 2 model is **not** bundled with Elucid. The app downloads only the
pinned quantized text ONNX artifact after an explicit user action, verifies pinned byte
lengths and SHA-256 hashes, and never automatically downloads a model.

## SBOM

The release SBOMs are in [sbom](sbom/README.md):

- `engine-0.1.cdx.json` is the aggregate CycloneDX 1.6 BOM, rooted at Elucid 0.1.0, with
  nested BOMs for the Rust desktop application, the UI, the JVM extension and the
  OpenTelemetry Java agent.
- The Rust BOM is `cargo-cyclonedx` 0.5.10 output over the resolved workspace graph for all
  targets. It is a conservative inventory: it includes build/test-only and non-host-target
  dependencies, not a per-binary link map.
- The UI BOM is `npm sbom` production-dependency output (development-only packages such as
  Vitest, Vite and TypeScript are omitted).
- The JVM-extension BOM is generated by `cyclonedx-maven-plugin` 2.9.3 with test scope off
  and provided scope on; the OpenTelemetry API it references is supplied at runtime by the
  agent.
- The agent BOM is generated by `scripts/generate-otel-agent-sbom.py` from
  `META-INF/licenses/licenses.md` inside the agent jar, and records only agent-to-component
  dependency edges. The extracted report is in
  [licenses/opentelemetry-javaagent-2.34.0-licenses.md](licenses/opentelemetry-javaagent-2.34.0-licenses.md).
- The BOMs validate with CycloneDX CLI 0.33.1. The aggregate BOM is shipped in each release
  package with this file and the agent licence report under `notices/`.

## Dependency audits

- `cargo-deny` 0.22.3 `cargo deny check` passes advisories, bans, licences and sources with
  the repository's `deny.toml`.
- `npm --prefix ui audit --omit=dev` and the full `npm --prefix ui audit` both report zero
  vulnerabilities.
- The CI `dependency-policy` job runs these checks with a checksum-pinned cargo-deny
  download and Node.js 24.
- Full licence texts for every dependency are not collected into one bundle; their SPDX
  identifiers and versions are recorded in the notices and SBOM, and the original packages
  contain their licence files. Signed SBOM attestations are not produced yet.

## Elucid Form engine

`crates/form-core` and `crates/form-lang` include a fork of a third-party pure-Rust 3D
modeling kernel and pipe-language evaluator under the MIT License. The original copyright
notice and permission text are retained in `crates/form-core/LICENSE` and
`crates/form-lang/LICENSE`; the crates, language name and user-facing strings were renamed
and adapted for Elucid.
