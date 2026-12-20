# Engine 0.1 — third-party notices and SBOM inputs

Engine 0.1 is not published as a package. This file records the principal third-party components, their role and the licence evidence available in this repository. The complete dependency graph is pinned by `Cargo.lock` (Rust) and `ui/package-lock.json`, `fixtures/*/package-lock.json` (npm). A formal automated licence audit (`cargo-deny`/`cargo-about`), a CycloneDX/SPDX SBOM and a frontend audit were **not** run in the environment used for this build; the lockfiles are the SBOM inputs and must be included in any release artifact.

## Licences of the Engine workspace

Engine's source is not published in this repository snapshot; no final workspace licence file was selected by the project owner. Before distribution, the owner must choose the Engine licence and add `LICENSE`/`NOTICE` files and per-crate `license` metadata.

## Principal third-party components

| Component | Use | Licence |
| --- | --- | --- |
| Tauri 2.13 / tao / wry | desktop shell | MIT or Apache-2.0 |
| Rust crates pinned in `Cargo.lock` | Engine core (tokio, serde, rusqlite, axum/http, tonic/prost, reqwest/rustls, roxmltree, regex, keyring, uuid, thiserror, ort, tokenizers, etc.) | per-crate; MIT/Apache-2.0/BSD/ISC/MPL-2.0/Unicode-3.0 families, pinned in Cargo.lock |
| OpenTelemetry Java agent 2.34.0 | JVM runtime evidence (downloaded by `scripts/prepare-jvm-agent.sh`, not committed) | Apache-2.0 |
| Engine JVM extension | optional method spans/hello | Engine source |
| Spring Boot 4.2.1, Spring Web/JDBC/Actuator, H2 | `fixtures/web-spring` demonstration/test only | Apache-2.0 / MPL-2.0 / EPL-2.0 (H2 dual) |
| Maven Wrapper 3.9.11 | builds/tests | Apache-2.0 |
| React 19, Vite 8, TypeScript 7, Tailwind CSS 4, Base UI, lucide-react, Geist fonts | UI | MIT / Apache-2.0 / ISC / SIL-OFL-1.1 |
| Shiki 4.6.1 with @shikijs packages, vscode-textmate and the Oniguruma WASM engine | Code-view syntax highlighting (lazy-loaded, bundled in desktop packages) | MIT (Shiki, vscode-textmate); BSD-2-Clause (Oniguruma) |
| Vitest, Testing Library, oxlint, jsdom | UI tests | MIT / Apache-2.0 / ISC |
| Playwright 1.66.1 + Chromium | gated fixture/onboarding tests only | Apache-2.0 (Playwright); Chromium licences |
| `google/embeddinggemma-2` @ `f9972ac22e696a105c482202646979e33e4b5a1e` | optional semantic search base model (Apache-2.0) | Apache-2.0 |
| `onnx-community/embeddinggemma-2-ONNX` @ `daa72c51243991dfcaf9f9137d2c573d8f7790c0` | pinned ONNX text conversion used by Engine's search | Apache-2.0 |
| `EmbeddingGemma` text model files | downloaded only after an explicit user action, cached under the application data directory | Apache-2.0 (per upstream model card) |

The EmbeddingGemma 2 model is **not** bundled with Engine 0.1. The app downloads only the pinned quantized text ONNX artifact after an explicit user action, verifies pinned byte lengths and SHA-256 hashes, and never automatically checks for model updates. Attribution and licence text must accompany any distribution that bundles or redistributes the model files. The OpenTelemetry agent is likewise not committed to source control; the prepare script pins its download to agent 2.34.0 with a published SHA-256. Built desktop packages bundle that pinned agent and the Engine extension under `agents/`; any redistributed package must include the agent's Apache-2.0 licence/notices.

## SBOM/release inputs and gaps

- `Cargo.lock` and the npm lockfiles are committed; they are the authoritative resolved versions.
- A generated SBOM (CycloneDX/SPDX), third-party licence bundle, `cargo-deny`/licence policy check and `npm audit` report were not produced. CI currently runs tests and the Tauri bundle build, not these release-tooling checks.
- The Linux `.deb` built for this release links against the host's WebKitGTK 4.1; its WebKitGTK package dependency and WebKitGTK's own licence notices are supplied by the target distribution's package manager.
- The macOS `.app`/`.dmg` artifacts, if produced by CI, are unsigned and unnotarized until the owner supplies signing credentials; the macOS CI artifacts are not a signed release.
