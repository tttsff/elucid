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
