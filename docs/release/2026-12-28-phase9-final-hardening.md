# Phase 9 final hardening and package — 2026-12-28

Source: `build/engine-0.1` through the phase 6–10 implementation commits.

## Verified gates

- Full workspace clippy with `-D warnings`: pass.
- Full UI Vitest suite, production build and oxlint: pass (existing React/canvas warnings only).
- `cargo deny check`: advisories, bans, licences and sources pass; duplicate-version warnings remain.
- `npm audit --omit=dev` and `npm audit`: 0 vulnerabilities.
- Full Rust workspace run completed all targets; three timing-sensitive `agent_data` tests timed out under load. Each passed in isolation, and all 53 `memory_` tests passed together. The complete `agent_data` target passed after increasing the three timing-sensitive provider/seen timeouts to 30/60 seconds; all 65 tests passed.
- Aggregate CycloneDX SBOM regenerated and validated successfully. Rust graph: 710 components after normalization; UI graph: 376 components; JVM extension: 19; OTel agent: 64.

## Packages

Built with `tauri build --ci --bundles deb,rpm,appimage,pacman` in
`target/release/bundle/`:

- `deb/Engine_0.1.0_amd64.deb`
- `rpm/Engine-0.1.0-1.x86_64.rpm`
- `appimage/Engine_0.1.0_amd64.AppImage`
- `pacman/Engine_0.1.0_x86_64.tar.gz`, `PKGBUILD`, `.SRCINFO`

The final Pacman payload contains `data/usr/lib/Engine/bin/engine-daemon` and
`data/usr/bin/engine-desktop`, including the phase 10 SSH transport. An isolated extracted-payload launch opened the
Elucid window and started the daemon; ping, `listPlugins`, `listNocaTargets` and `remoteStatus`
returned successful IPC responses.

## Boundaries

Signing, AUR publication, macOS artifacts/notarization, packaged Fedora/Arch
clean installs and a live NOCA target remain external acceptance tasks. No
claim is made for those unavailable environments.
