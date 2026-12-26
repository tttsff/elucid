# Elucid (Engine 0.1 codebase) — Phase 3 Skills and global memory

Status: **implementation, focused review and local package delivered**. Phase 3
code head is `d37bcd1`; package source is `4269e52`. The bundle is
`target/post-0.1-bundle/2026-12-26-4269e52/`. Version remains `0.1.0`; artifacts
are unsigned, unpublished and not pushed. The complete real-window matrix,
clean-install verification and external distribution remain open. This is not
whole-program completion: phases 4–10 remain.

## Delivered scope

- Agent Skills discovery, validation, trust/pinning, precedence, manager UI,
  import/export, roots, invocation restrictions and agent delivery/resources.
- Global profile, global/project memory, review proposals, bounded search,
  pinned injection, export/import with preview and undo, retention and admin
  wipes.
- Redacted session History/recall, cross-project settings and agent context
  evidence/trimming.
- Review fixes: raw-secret redaction in manager/injection, recursive context
  metadata scanning, `SKILL.md` resource exclusion, and explicit read-only
  post-mutation rollback.

## Verification

- Final `cargo test --workspace` log: **1,226 passed, 0 failed**; earlier
  post-review run: 1,227. UI: **66 files / 786 tests passed**.
- `cargo clippy --workspace --all-targets -- -D warnings`, desktop build,
  `cargo deny check`, UI build and UI lint: PASS (four pre-existing UI warnings).
- Initial independent six-part review plus focused fix review: **GODKÄNDS** for
  the final rollback changes. Review artifacts are under
  `/home/elam/tmp/phase3-review/` and `/home/elam/tmp/phase3-review-final/`.
- CycloneDX aggregate validated: Rust **703**, UI **312**, JVM **19**, OTel **64**,
  aggregate **1,102** recursively. Notices and SBOM are included in the bundle.
- AppImage isolated launch created the `engine-desktop` and `Elucid` windows and
  stayed alive until intentional timeout. See
  [live-check record](../research/2026-12-22-phase3-skills-memory-live-check.md).

## Package and residuals

The bundle contains deb, rpm, AppImage, pacman source, locally built Arch
package, `PKGBUILD`, `.SRCINFO`, `SHA256SUMS`, notices and aggregate SBOM. Its
README records the exact artifact hashes and smoke limitations. Clean-install,
the full real-window matrix, macOS signing/notarization, AUR publication and
Engine's own licence/public-source decision are not claimed as complete.

Links: [plan](../superpowers/plans/2026-12-22-phase3-skills-memory.md),
[design](../superpowers/specs/2026-12-22-phase3-skills-memory-design.md),
[program design](../superpowers/specs/2026-12-21-elucid-workspace-program-design.md).
