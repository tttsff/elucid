# Phase 9 — final hardening and local package

Date: 2026-12-28. Status: final acceptance phase.

## Scope

Run the complete Rust/UI/typecheck/lint/security/dependency gates, refresh
SBOM/notices, build all Linux package formats with the standalone daemon
resource, and perform an isolated install/launch smoke check. Phase 9 covers
the local program phases 1–8; phase 10 remote access remains separately
specified and deferred.

## Acceptance gates

- `cargo fmt --all --check`, workspace clippy with warnings denied, full Rust
  workspace tests, full UI tests, production build and lint.
- `cargo deny check` and both npm audits.
- Refreshed Rust/UI/aggregate CycloneDX SBOMs and third-party notices.
- `.deb`, `.rpm`, AppImage and Pacman source/PKGBUILD with `bin/engine-daemon`.
- Isolated package install/launch and daemon ping smoke check; release notes
  record any external distribution or live-target limitations honestly.

Signing, AUR publication, macOS artifacts/notarization and other external
distribution decisions remain external release tasks, not hidden claims of
completion.
