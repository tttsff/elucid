# SDD ledger — phase 4 editor and LSP

Baseline: `a00249e` (phase 3 release docs).
Plan: `docs/superpowers/plans/2026-12-22-editor-lsp.md`.
Spec: `docs/superpowers/specs/2026-12-22-phase4-editor-lsp-design.md`.

Task 0 evidence is recorded in the plan. P4-1..P4-14 recommended defaults are
approved. Next migration expected: `0014` (now landed; `SCHEMA_VERSION = 14`).
Live TypeScript gate remains blocked because `typescript-language-server` is absent.

## Implementation status — 2026-12-26

Completed and verified in `build/engine-0.1`:

- Shared JSON-RPC core, path-aware language ids, bounded editor actor, exact
  capability advertisement, UTF-16/sync validation, safe configuration replies,
  and review fixes for notification accounting, event overflow, JSON ids,
  shutdown and nested batches.
- Shared child environment allowlist, project-binary/path validation,
  `process-wrap 11.1.0` process groups and Linux parent-death handling.
- Sequential UTF-16 document changes, Full/Incremental adaptation, versioned
  open/change/save/close, and idle shutdown.
- Store migration `0014_lsp_project.sql` with project settings and trust
  decisions. Engine requires a matching command fingerprint before editor LSP
  start; command changes invalidate the grant.
- Engine/Tauri editor LSP start/command/stop/subscription APIs and a shared
  webview client. Language servers panel has Start/Stop, Allow & start and
  Decline controls. Editor documents synchronize and LSP diagnostics render
  through CodeMirror lint.

Verification: `cargo test --workspace` passes; the full UI suite and
`npm --prefix ui run build` pass. The migration tests were updated for the new
schema head without weakening their migration-13 assertions.

Remaining work (not claimed complete):

- Finish the full Task 1 peer matrix (flood/overflow/cancellation and all
  capability cases), Task 2 owner ledger/restart/stderr hardening, Task 3
  diagnostics caps/generation/subscription semantics, and Task 4 snapshot /
  generation / bounded overflow behavior.
- Complete Tasks 5–14: workspace registries/write locks, UI controller and
  Problems view, completion resolve, navigation/outline/Quick Open, rename /
  formatting/code actions, keymaps/settings, trust dialog, and live/package
  verification.
- The live TypeScript gate is still blocked until a user-installed
  `typescript-language-server` is available; Elucid must not install it.

## Continued implementation — 2026-12-26 later

Additional completed work:

- Process owner ledger with atomic writes and identity-checked orphan cleanup;
  bounded/redacted stderr; a lifetime guard for process-wrap parent-death
  handling; generation-safe one-restart supervisor with document reopen.
- Diagnostics coalescing/version checks, 500-per-document and 5,000-snapshot
  bounds, explicit truncation, Tauri snapshots, and subscription-first snapshots
  with explicit lag overflow errors.
- Handle-based completion with retained raw items, safe labels, resolve indexes,
  stale-version rejection, Ctrl-Space picker, and additionalTextEdits apply.
- Problems view with severity filtering and F8 navigation; Mod+Shift+P symbol
  quick open; generic promise-based LSP requests; formatting, quick fixes and
  preflighted rename-symbol edits; project trust approval dialog.

Verification after these changes: `cargo test --workspace` passes; all **795**
UI tests pass; `npm --prefix ui run build` passes.

Still not complete / not claimed:

- The complete Task 1 peer flood/capability matrix and remaining Task 3/4
  generation/handle hardening.
- Task 5/6 workspace text registry, tokenized write locks and extension
  registries/migration.
- Full Task 10 hover/definition/outline/go-to-line coverage, Task 11
  cross-file anchor/write-lock semantics and format-on-save, Task 12 complete
  keymap/settings/multi-cursor behavior, and Task 14 live/package acceptance.
- Live TypeScript diagnostics and completion passed with user-installed
  `typescript-language-server` 6.1.0 and TypeScript 5.9.3; see
  `2026-12-26-live-typescript.md`.

## Dependency and editor-update pass — 2026-12-26 later

- Updated Rust lockfile dependencies and UI dependencies, including patch/minor
  updates and the tested major updates for Geist fonts 6.0.0, `@types/node`
  26.6.12 and RapiDoc 16.0.2. `npm outdated` reports no remaining direct UI
  updates; UI build and all **799** UI tests pass.
- Added editor settings (completion, format-on-save, auto-save), LSP keymap
  entries, token-owned document write locks and lock-reason UI.
- Live TypeScript verification is recorded separately in
  `2026-12-26-live-typescript.md` and passes with language-server 6.1.0 and
  TypeScript 5.9.3.
- The full Rust workspace test is being run with reduced parallelism because
  three agent-data tests are timing-sensitive under parallel load; their
  isolated `--test-threads=1` run passes.

Remaining phase-4 work is primarily Task 6 extension registries/migration,
full Task 1/3/4 hardening matrices, remaining Task 10–12 edge cases, and Task
14 package/regression acceptance.

Final verification: `cargo test --workspace -- --test-threads=1` passes, all
**799** UI tests pass, the UI production build passes, and the live TypeScript
diagnostics/completion test passes after the dependency updates.

Task 6: sidebar/command/decoration registries and the 2B migration are
implemented. Sidebar storage moves from v1 to v2 with one owner and handover;
activation remains session-only. Test commands execute through the command
registry and 2B test decorations through the decoration lane registry.
All **802** UI tests and the production build pass. The full phase-5-style
workspace/write-lock contract remains for Task 5 and final Task 6 acceptance.

Task 5 / phase-5-style: `EditorWorkspaceService` and `WorkspaceProvider` are
implemented and mounted in App. The registry owns open documents, versions,
cursor/selection/scroll, reveal clamping, token locks and serialized saves with
SHA-256 disk hashes. EditorPane synchronizes open/change/close/save through the
same service; App supplies one service instance and cleans it on project switch.
All **807** UI tests and the production build pass. Full read-only/multi-tab
registry extraction and the complete phase-5 write-guard contract remain.

Task 14 final gates and package record:

- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  and `cargo test --workspace -- --test-threads=1` pass. Two agent-data timeout
  failures seen under parallel load passed in isolation; the final full run is green.
- UI: **813 tests**, production build, `tsc -b`, and oxlint pass (26 warnings, no errors).
- `cargo deny check` passes (duplicate-version warnings only); npm production audit
  reports zero vulnerabilities. Rust/UI/aggregate CycloneDX SBOMs were regenerated
  (Rust 706, UI 312, aggregate with four nested roots).
- Live TypeScript diagnostics/completion passes with language-server 6.1.0 and
  TypeScript 5.9.3.
- Tauri packages built for deb, rpm, AppImage and pacman source/PKGBUILD. Final
  SHA-256: deb `da4f4ab0d1e02736268fb74608b715cd9b74eaf2e208b398af6b78fd2f06a1b6`,
  rpm `fb374b74792abfa89bd97a33cc83c161262bbd96b03eff34439fd5d0cc81196e`,
  AppImage `cbb9bf94a5bd32882fa4c8973aae7ada1c204227faa34a4953b89c4ff055027d`,
  pacman `cec15e36bf491308e8450ffbf14b59c0b48b25a1b8eb3bb9ed91a79139d2d0b4`.
- Package build emits the existing Tauri `__TAURI_BUNDLE_TYPE` warning; updater
  artifacts are disabled, so this does not block these unsigned bundles. No
  signing, publishing, AUR upload, Windows LSP, macOS orphan-window cleanup, or
  full phase-5 write-guard acceptance is claimed.

## Lifecycle hardening — 2026-12-27

Phase 4's editor session now fails closed on notification-queue overflow and
waits for the LSP server to process `exit` before forced cleanup. The new
regression coverage includes a delayed-exit peer and a notification-limit
unit test. Full Rust workspace tests and clippy pass; see the phase-4 SDD
ledger for the exact commands.

Generation-safe forwarding now rejects stale editor LSP events after restart or
project switch for every event type, not only `Ready`. The regression suite
covers stale-event suppression; core, desktop and clippy gates pass.

Diagnostics now drop stale, unknown/outside-project, malformed and invalid-range
notifications instead of merely omitting them from the snapshot while still
forwarding them to the webview. The notification disposition and validation
regressions pass with Engine lib, lifecycle and clippy checks.

The phase-5 apply-hold handoff is now implemented in the workspace registry:
token-owned multi-document holds block close/reopen and edits, refuse dirty
inputs by default, and release all associated write locks on release or lock
loss. The full UI gate passes with 816 tests.

Expanded folders and the active Code pane tab now have one shared
`WorkspaceUiStateService` owner with snapshot/restore support for phase 5.
`App` and `EditorPane` use the same service through `useSyncExternalStore`;
the full UI gate passes with 819 tests.

The phase-5 saved-hash contract is corrected: `savedContentHash` returns the
raw Engine disk hash (including BOM/EOL), while the editor buffer remains
LF-normalized for dirty comparison. CRLF/BOM regression coverage and all 820
UI tests pass.

## Refreshed Linux package — 2026-12-27

Rebuilt from the post-handoff source with the established Tauri flow after
regenerating Rust/UI/aggregate CycloneDX SBOMs. `cargo deny check` and npm
production audit pass (zero vulnerabilities). The pacman payload contains the
pinned JVM agents, third-party notices and aggregate SBOM. New SHA-256 values:

- deb `6de9337169cf9e4b264ad7b569000d41e15f7968c4f360a88d0952c493b1be8b`
- rpm `32cc320e266938a5c3c731dde19ddd1879a6a89c44722e1789f25c08f4e91631`
- AppImage `7e2d7565bfd53ef411959de726b3d4c38c3f7c92200d7e33d9b710b686b00706`
- pacman source tarball `bfae9efa7e1646d8f41bc6b23c16ff2bb1bb7a337af8eedde8bec4ccf6798552`
- PKGBUILD `82ed515e6829004dc4901c51cbffbee0e9a66a095c91cbf5cefef74348a296a0`
- `.SRCINFO` `25d8377f19432896c59b77764385212a9c7e5b463e572a948e3447d46a27a213`
- aggregate SBOM `240761ec7d37d4ba3c76de3cec4728eac7aca50643e6d0900bc21067b5ec5855`

Packages remain unsigned and unpublished. The bundle directory and launch
limits are recorded separately under `target/post-0.1-bundle/`.

The refreshed bundle is `target/post-0.1-bundle/2026-12-27-a832b07`; its
`SHA256SUMS` verifies all artifacts. An isolated AppImage launch remained alive
until the intentional 25-second timeout, with isolated HOME/XDG directories and
no user-data changes. Clean-install and the complete real-window matrix remain
unverified.
