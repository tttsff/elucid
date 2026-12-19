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

**M5 progress (2026-12-19):** Existing CI runs Linux and macOS matrices with Rust fmt/clippy/tests (workspace including AI/retention), UI tests/lint/build, JDK/Maven/pinned OTel agent/JVM extension Maven tests, Playwright and the gated JVM/Spring/React suites; no packaging smoke job and no cargo-deny/SBOM job were added. Packaging is blocked in this environment: Tauri's Linux build needs WebKitGTK/GTK development libraries that are absent, `tauri.conf.json` has `bundle.active = false`, and no installer/app bundle was built or smoke-installed. macOS signing/notarization credentials are external and no signed artifacts exist. Release notes and the known-limitations/privacy/security/acceptance summary are in `docs/release/2026-12-19-engine-0.1.md`; the README/spec/research/UI README were updated. A formal third-party licence/SBOM pass, cargo-deny/frontend audit, clean-machine install, both-theme design review and the final 0.1 whole-branch OCR review remain unresolved. The 0.1 release criteria in §4.3 and §13 are therefore not fully met; no 0.1 completion is claimed.

**Status:** In progress; blocked on unverified packaging, unresolved M4 exit gaps and the final review.
