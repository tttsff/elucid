> **Historical report — later outcome:** final review D accepted the final package (`9b67661`), code (`4e54f35`) and docs (`3909413`), and final 2B sign-off is recorded in Revision 5 of the accepted-decisions addendum. Statements below about the stale candidate, pending Task 10 rerun/package/docs, and D review describe the time of this report; the final package remains `9b67661` and is unchanged.

# Final 2B review fix wave report

**Base:** `5aaa20a` (`style: refine workspace surfaces`) on top of `57e46f5`; worktree clean.
**Commit:** `6f6015d` — `fix: close Test Explorer final-review findings` (18 files, +947/−46).
**Status:** required final-review fix items implemented and verified; optional cheap residuals implemented where noted. Task 10 finalization/package/docs and Phase 3 were not touched.

## Implemented

### C I-1 — visible locations-unavailable state
- Added pure `unlocatedTestRoots(catalog)` derivation in `ui/src/testing/testWorkspace.ts`: a root with discovered test/suite items where none carries a validated project file. It never invents locations or infers a provider fallback.
- `TestExplorer` renders a conservative visible note (`Source locations unavailable`) naming the affected provider/root(s) and explaining that tests remain listed but gutter markers/cursor navigation are limited. It is derived from the catalog, not a new model field; it does not replace `No tests detected`.
- Added `.test-explorer-locations` styling consistent with the design-pass surfaces.
- Tests: pure derivation coverage (located, unlocated, root-only, null) and TestExplorer rendering (note present for unlocated non-empty root, absent for located tests).

### C I-2 — Cargo owning-target file-scope fallback reachable from UI
- Added additive provider capability: `TestProvider::file_scope_fallback()` (default `false`, Cargo overrides `true`) and additive `ProviderStatus.file_scope_fallback` (wire `fileScopeFallback`). Registry and agent discovery provider details propagate it; UI types/validation mirror it.
- Added pure `fileScopeFallbackRoots(catalog, providers, projectRoot, file)` in `testWorkspace.ts`: only a capable provider, a supported Run profile, and a project file under that root qualify.
- `runFile` now includes capable fallback roots when no located runnable item matches; `narrowScopeError` accepts a File scope only for Run-profile fallback roots; Watch/Coverage file actions and cursor actions never use the fallback; non-capable providers keep the old restriction and never broaden to root/whole-command.
- Editor `Run tests in this file` action and the command handler enable/execute the fallback only when the file has no located runnable targets. No whole-command or root fallback.
- Tests: provider capability status (Cargo true; Vitest/CTRF false); `fileScopeFallbackRoots` capability/under-root/Run-profile cases; reducer fallback start with exact File scope and non-capable/outside-root rejections; EditorPane command starts the Cargo File scope; menu enables Run but disables Watch/Coverage; cursor no-guess behavior remains.

### B-M1 — late detached-reader mutation/emission after Finished
- `record_output` and `record_live_result` now take the channel emission lock before checking `entry.finished`, mutate/emit under that lock using `emit_run_locked`, and return without mutation or emission once finished. This also serializes them against the `Finished` emission.
- Test: after a finished run, late output and late (known/unknown) results emit nothing, produce no events, and leave results/output/unresolved state unchanged.

### B-M2 — watch start vs last-watch stop/config refresh/watcher teardown
- `start_test_watch` captures `config_epoch` with the catalog and revalidates it at reservation and again at the accept+insert critical section.
- Added `watcher_setups` tracking: a setup keeps the watcher alive across the ensure→insert window, so the last-watch teardown cannot drop it; setup failure/rejection decrements and drops only when no watch remains. Acceptance also revalidates that the watcher still exists.
- Added a test-only watcher-ready seam and deterministic tests:
  - last watch stopped during a second watch's setup still leaves the new watch with `watcher.is_some()`;
  - a config refresh during setup is rejected with a clear stale-config error and leaves no watch/watcher.

### B-M3 — unresolved item ids in agent result projection
- Agent `test_run_projection` now includes `unresolvedItemCount`, bounded `unresolvedItemIds` (10, redacted/bounded) and `unresolvedItemIdsOmitted`; the projection fitter can omit further ids explicitly.
- `test_run_metadata` no longer substitutes raw result ids as failure names: unresolved failure names are `null`; metadata includes `unresolvedItemCount`.
- Tests: 12 unresolved ids + 1 known failure verify count/list/omission, null unresolved failure names, known-name preservation, and that raw ids never appear as names.

### Optional cheap residuals
- **B-M4:** added a `catalog_items` id map in service state, maintained on discovery, artifact merge, config refresh, bind and shutdown; artifact item merge and live result item lookup now use the map instead of repeated linear scans. Existing report-override/merge coverage remains green.
- **C stale reveal:** EditorPane now clears a pending path-keyed reveal when the active file moves elsewhere before it was handled, preventing it from firing later when the old path is reopened. Added an interrupted-navigation regression test.
- **Not done (left for Task 10/finalization):** dark/light/contrast axe-theme coverage (jsdom has no paint/layout engine; contrast remains intentionally disabled in existing axe tests), and the project-guard documentation caveat (docs are Task 10).

## Verification (host environment)

All commands from `/home/elam/Developer/engine/.worktrees/engine-0.1`:

- `cargo fmt --all -- --check` — exit 0.
- `cargo test -p engine-testing` — **196 passed** (31+65+55+14+31), 0 failed, 0 ignored; doc-tests 0.
- `cargo test -p engine` — **287 passed**, 0 failed across 42 `test result:` lines; doc-tests 0; no warnings.
- `cargo clippy -p engine-testing -p engine --all-targets -- -D warnings` — exit 0, no warnings.
- `(cd ui && npm exec tsc -- -b)` — exit 0.
- `npm --prefix ui test -- --run` — **59 files, 644 tests passed**, 0 failed.
- `npm --prefix ui run lint` — 0 errors, 4 pre-existing warnings (`LanguageServersPanel.tsx`; `StructurePane.tsx` ×2; `AiSheet.tsx`), same as Task 10 baseline.
- `npm --prefix ui run build` — exit 0; existing chunk-size advisories only (`index` 1,292.03 kB; RapiDoc 737.39 kB).
- Logs were kept under ignored `target/final-fix-2b-*.log`.

## Concerns / handoff

- The candidate package `target/post-0.1-bundle/2026-12-23-8a9e98f/` is stale; final Task 10 must rerun all gates, SBOM/notices, package build, clean-install and installed-package live checks from the final HEAD (`6f6015d` or later), including a live check of the Cargo file-command fallback and the locations-unavailable note.
- The additive `ProviderStatus.fileScopeFallback` wire field is consumed by UI types, AgentPanel validation and agent discovery details; all were updated together and all tests pass. Older saved/agent payloads without the field would fail the AgentPanel provider validator (no persisted provider payload exists in 2B).
- `narrowScopeError` permits the File fallback only for Run profiles; Watch/Coverage remain strict and cursor actions never fall back.
- Dark/light/contrast axe coverage remains an optional C minor; effective contrast auditing needs a real browser/CSS environment, not jsdom.
- Task 10 docs/records (D blockers/minors, including the single-window project-guard caveat and the Cargo fallback wording) remain for the Task 10 finalization pass.

**Worktree:** clean after `6f6015d`.

---

# Scoped follow-up fix (A/C rejected 6f6015d)

**Base:** `52f4ac8` (`chore: refresh final Test Explorer SBOM and notices`) on top of `6f6015d`; worktree clean.
**Commit:** `d5169ba` — `fix: harden Test Explorer file fallback` (11 files, +440/−16).
**Scope:** scoped A/C Important + optional minor only. No design, Task 10 docs/package, or Phase 3 changes.

## Implemented

### Fallback-root gating (overlapping Cargo roots)
- `fileScopeFallbackRoots` now returns no fallback roots when any located runnable test/suite/file target already matches the file. Overlapping workspace-root + member package roots therefore no longer both plan the same file; only the located target root runs. Non-capable providers and files outside the root remain unchanged. Confidence matches the provider capability; no new per-file preview/planning API or heuristic was added.
- Regression tests added:
  - overlapping Cargo workspace root + member (`crates/api/src/lib.rs`) runs only the member root;
  - mixed provider (located Vitest target + Cargo fallback root) runs only the Vitest root;
  - mixed provider with no located targets runs only the fallback-capable Cargo root;
  - pure helper coverage for located-target suppression.

### Truthful fallback-only labels
- Editor Test actions menu labels the Run file action as `Run tests in this file (Cargo owning-target fallback)` when fallback-only, while Watch/Coverage remain disabled with their truthful reasons.
- `EditorTestSummary` carries `activeFileFallbackLabel`; the command palette labels `test.runFile` as `Run tests in the active file (Cargo owning-target fallback)` and its detail as `Cargo owning-target fallback for this file` instead of `No runnable test in this file` when fallback-only.
- Tests cover the editor menu label and command-palette label/detail, and ensure the old “No runnable test in this file” detail is absent in the fallback-only state.

### Visible provider plan errors outside Tests view
- `EditorPane` now renders `testWorkspace.actionError` as an editor `role="alert"` banner whenever the Tests sidebar view is not active; the existing TestExplorer alert remains the path when Tests is active.
- A fallback-only non-Rust/unmapped file (`README.md`) that reaches Cargo and gets the provider “no discovered tests / no owning target” plan error now shows that error in the editor even with the Tests view inactive. The request stays a File scope (no whole-command/root broadening), and providers without fallback keep the existing no-target behavior.
- Test covers provider plan error visibility outside Tests view plus exact File-scope request and no local “No runnable test” notice.

### Backward-compatible additive wire field (optional A minor)
- `ProviderStatus.file_scope_fallback` now has `#[serde(default)]`; a status JSON payload without it deserializes to `false` (new Rust test).
- UI `TestProviderStatus.fileScopeFallback` is optional, and the AgentPanel provider validator tolerates a missing boolean while still accepting `true`/`false`; an AgentPanel test renders legacy discoverTests provider payloads without the field.

## Verification (host environment)

- `cargo fmt --all -- --check` — exit 0.
- `cargo test -p engine-testing` — **196 passed**, 0 failed.
- `cargo test -p engine` — **287 passed**, 0 failed.
- `cargo clippy -p engine-testing -p engine --all-targets -- -D warnings` — exit 0.
- `tsc -b` — exit 0.
- Full UI suite — **59 files, 650 tests passed**, 0 failed.
- `npm run lint` — 0 errors, 4 pre-existing warnings.
- `npm run build` — exit 0, existing chunk-size advisories only.
- Logs kept under ignored `target/final-fix-2b-scoped2-*.log`.

## Concerns / handoff

- The UI still cannot know file→target ownership without provider planning; that is the accepted 2B limitation (option b) to record in the accepted-decisions addendum/final Task 10 docs, with the future per-file preview API noted. The provider error is surfaced visibly rather than silently.
- `fileScopeFallback` gating is global by design (per controller ruling: globally or per provider/root); a located runnable target in any provider suppresses fallback for that file.
- At the time of this report the candidate package remained stale and the final Task 10 rerun/package/docs were pending; they later completed at package `9b67661`/code `4e54f35` (Revision 5). No Task 10 docs, design surfaces, or Phase 3 code changed in this fix wave.

**Worktree:** clean after `d5169ba`.

---

# Live-check fix: explicit selection result filtering

**Base:** `15acbeb` (`docs: record Test Explorer verification`) on top of `b7dc3e5`; worktree clean.
**Commit:** `4e54f35` — `fix: restrict explicit test results to the selected scope` (1 file, +631/−2).
**Scope:** service result-ingestion fix and tests only. No final docs/package/Task 10, design, or Phase 3 changes.

## Finding and implementation

Vitest explicit `Items`/`Failed` runs (e.g. Run Selected / Rerun Failed) can emit filtered-out sibling tests as skipped. The service now filters in the shared result-ingestion path (`record_live_result`), so both live parser/TAP results and artifact/JSON results are covered for every provider:

- `SelectionExpectation::accepts_result` allows all results for broad scopes (`All`, `File`, root-as-all), and for explicit scopes accepts only the selected leaf tests plus descendants expanded from selected suites.
- Provider run-level error results use the shared `run` sentinel and are always retained (even for explicit scopes).
- Dropped results are rejected before catalog-item resolution, record mutation or `Result` event emission: no extra UI events and no fabricated results.
- Missing selected items still become `NotRun`/`Incomplete` in `finish_run`; run-level errors, exit statuses, `result_error` and coverage outcomes are untouched.
- Broad `Run All` behavior is unchanged: result-only static-skip rows remain in results and `unresolved_item_ids`.

## Tests added/updated

- Existing explicit-selection test now asserts an unselected `fake:ghost` result is not ingested while selected missing test remains `NotRun`/`Incomplete`.
- `explicit_leaf_selection_reports_only_the_selected_item` — selected leaf with skipped siblings; summary total 1, one result event.
- `failed_scope_reports_only_selected_failed_items` — Failed scope with skipped sibling; only selected failed item.
- `selected_suite_keeps_descendants_and_drops_sibling_results` — two suites; selected suite descendants retained, sibling failure dropped, run stays passed.
- `explicit_tap_results_drop_filtered_skipped_siblings` — live Vitest TAP parser path with selected + filtered skipped sibling.
- `explicit_artifact_results_drop_filtered_siblings` — Vitest JSON artifact path with selected + filtered sibling.
- `explicit_scope_preserves_run_level_error_results` — explicit scope retains the `run` sentinel error alongside selected results.
- `broad_run_all_keeps_result_only_static_skip_and_unresolved_ids` — Run All still includes result-only static skip and its unresolved id.

## Verification

- `cargo fmt --all -- --check` — exit 0.
- `cargo test -p engine-testing` — **196 passed**, 0 failed.
- `cargo test -p engine` — **293 passed**, 0 failed (41 result groups). One earlier full-suite run hit the unrelated pre-existing flaky index test `tests::a_failed_refresh_keeps_the_last_committed_snapshot` (`AlreadyRunning`); it passed alone and the full engine suite then passed cleanly.
- `cargo clippy -p engine-testing -p engine --all-targets -- -D warnings` — exit 0.
- `tsc -b` — exit 0.
- Full UI suite — **59 files, 650 tests passed**, 0 failed.
- `npm run lint` — 0 errors, 4 pre-existing warnings.
- `npm run build` — exit 0, existing chunk-size advisories only.
- Logs kept under ignored `target/final-selection-filter-*.log`.

## Concerns / handoff

- The provider still emits filtered-out sibling results; the service owns the selection filter by controller ruling. This keeps provider output unchanged and applies uniformly to TAP/live and artifact/JSON ingestion.
- Only explicit `Items`/`Failed` scopes are filtered; broad `All`/`File`/root scopes intentionally remain unchanged, preserving the accepted Vitest static-skip 6/7 behavior.
- The b7dc3e5 package was stale at that point; final Task 10 later reran gates/package/live checks from `4e54f35` and built `9b67661` (Revision 5).

**Worktree:** clean after `4e54f35`.
