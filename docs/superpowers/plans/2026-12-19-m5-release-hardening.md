# M5 — Release hardening (0.1)

**Goal:** make the completed M0–M4 0.1 scope releasable, documented and packaged to the extent this environment allows.

**Boundaries:** M5 is packaging, CI, SBOM/licences, release documentation, migration/update policy, known limitations, diagnostics and final verification. It does not add new runtime adapters, provider families or product scope. macOS signing/notarization and distribution credentials are external dependencies and must be reported honestly.

**Tasks**
1. CI matrix on Linux + macOS with Rust fmt/clippy/tests, UI typecheck/lint/unit/build, Java/Maven/OTel/JVM/Spring/React gated gates, Playwright and packaging smoke builds; `cargo-deny`/licence and frontend audit where available.
2. Linux packaging (deb/rpm/AppImage and Arch PKGBUILD status) and macOS app/dmg build where the environment supports it; clean-install smoke verification; clearly mark unsigned/unverified artifacts.
3. SBOM/third-party notices, EmbeddingGemma 2 attribution/notice, dependency-licence review; bundling/resource paths for the JVM agent artifacts and web fixtures.
4. Documentation pass: root README, spec status/boundaries, research note, M4/M5 plans, UI/fixtures/agents READMEs, migration/update policy, retention/privacy/security summary, known limitations, diagnostics, first-run and support instructions.
5. Security/privacy review (gateway/auth, keys, AI egress/consent, values/redaction, diagnostics, no telemetry), migration/backup/retention drills, performance/budget reporting, final acceptance matrix.
6. Final single whole-branch review of the 0.1 range (Alibaba OCR native mode if available; credential rule applies), fix every Critical/High/Important finding, no second review, verify all §4.3 acceptance criteria and release gates, commit and report honestly.

**M5 progress (2026-12-20):** CI runs Linux and macOS test matrices with Rust fmt/clippy/tests (workspace including AI/retention), UI tests/lint/build, JDK/Maven/pinned OTel agent/JVM extension Maven tests, Playwright and the gated JVM/Spring/React suites. A new `package` CI job builds the Linux `.deb` on Ubuntu and the macOS `.app`/`.dmg` on macOS and uploads them. Tauri bundle configuration, generated icons and the `@tauri-apps/cli` dev-dependency are committed. A Linux x86_64 `.deb` was built successfully in this environment using an extracted WebKitGTK 4.1 sysroot (the host lacks the system package): `target/release/bundle/deb/Engine_0.1.0_amd64.deb` (24 MiB, SHA-256 `674cb673ec39feb8e863e273945b06ab017b65aaa71abfd7abcd52d0c9d5727b`). It was not clean-installed or launched (headless host); the Tauri window still has not been launched here. rpm/pacman/AppImage, macOS `.app`/`.dmg`, signing/notarization and the clean-machine lifecycle acceptance are not verified. Third-party notices/SBOM inputs are recorded in `docs/release/third-party-notices.md` with the unresolved cargo-deny/SBOM/frontend-audit gaps. The both-theme design review, the remaining M4 exit gaps and the final 0.1 whole-branch OCR review remain unresolved. The 0.1 release criteria in §4.3 and §13 are therefore not fully met; no 0.1 completion is claimed. Release notes/limitations/security/privacy summary: `docs/release/2026-12-19-engine-0.1.md`.

**Status:** In progress; Linux bundle built; macOS/clean-install/signing, M4 exit gaps, SBOM and final review remain.
