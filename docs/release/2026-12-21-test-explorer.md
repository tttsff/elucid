# Elucid (Engine 0.1 codebase) — Test Explorer candidate build

Status: **Task 10 candidate verification and local, unsigned Linux package build**
of branch `build/engine-0.1` at release-tree commit `8a9e98f` (product code
`deb223e` plus the refreshed Test Explorer SBOM and third-party notices). This
is **not** the final phase 2B package or release record: real-window checks
found blocking findings (below), and the final whole-branch review, its fix
wave, the final package and the final release record must follow. The package
version remains `0.1.0`; the artifacts are unsigned, not published, not pushed
and not submitted to the AUR. The Engine licence/public-source decision and
macOS signing/notarization remain open/external.

This is **phase 2B only**. Phases 1 and 2A are delivered; phase 2B is not
closed by this candidate and phases 3–9 plus the deferred remote-access
phase 10 are not complete. The whole Elucid program is not marked done. Links:
[Test Explorer plan](../superpowers/plans/2026-12-21-test-explorer.md),
[Test Explorer design](../superpowers/specs/2026-12-21-test-explorer-design.md),
[Elucid workspace program](../superpowers/specs/2026-12-21-elucid-workspace-program-design.md),
[Task 10 live-check record](../research/2026-12-21-test-explorer-live-check.md),
and the [accepted-decisions addendum](../superpowers/notes/2026-12-21-test-explorer/test-explorer-accepted-decisions.md).

## Scope of this increment (phase 2B: Test Explorer)

The product range is `a7c0e3e..deb223e` (Tasks 1–9, accepted); the candidate
release tree adds the refreshed SBOM/notices in `8a9e98f`. The visible product
name remains Elucid; the package, binary (`engine-desktop`), app identifier,
`.engine/` workspace and desktop-entry filename keep the Engine identity.

Delivered:

- A Tests view with provider → root → file → suite → test tree, status/counts/
  durations, provider/name/status filters, lazy discovery, explicit Refresh
  (no saved-file auto-rediscovery), and a visible unknown-location state.
- Gutter/inline markers at known definitions, test-at-cursor and
  run-file commands, failure-source navigation, and the command palette entries
  `Show Tests`, `Run all tests`, `Run tests in the active file`,
  `Rerun failed tests`, `Stop test runs and watches` and `Run test at cursor`.
- The Test Results tab in the phase-2A bottom panel: counts/summary, failure
  detail, bounded output, coverage summary, recent-run selector, Run All/
  Rerun Failed/Stop/Show Test Results, and a selected-test strip with
  Run Selected.
- Vitest, Cargo (optional already-installed nextest) and configured CTRF
  providers. No provider tool is installed or bundled; discovery and runs use
  exact argv without a shell or network/auto-install.
- Engine-owned Watch (file-change reruns) and a capability-gated Coverage
  profile; no Debug/DAP implementation.
- A project-scoped in-process Test Service that needs an open project but
  **no active preview/run session**, records a project-linked Command Action
  with a synthetic session id, and never creates a `run_sessions` row.
- Approval-gated agent tools `list_tests`, `run_tests` and `get_test_results`
  (12 agent tools total), with the structured `runTests`/`discoverTests`
  approval renderer.

Not in this build: Debug/DAP, embedded Vitest UI, per-line coverage, test
generation/fixing/retry/sharding, other providers, daemon/remote access, a
test-result database table, auto-install, and snapshot-update flags. The 2A
terminal default-title preference (shell/cwd-basename titles) is carried to
**phase 5** per ledger ruling R8, not implemented here.

## Gates and evidence

Run at product head `deb223e` in the Ubuntu 24.04.5 build rootfs (Rust 1.100.1,
Node 24.24.0 with npm 11.21.3, Tauri CLI 2.13.0 from `ui/node_modules`,
WebKitGTK 2.52.6). `8a9e98f` changes only `docs/release` SBOM/notices.
Evidence: `/home/elam/tmp/elucid-t10/evidence/logs/gates-*.log`.

| Gate | Command | Verified result |
| --- | --- | --- |
| Format | `cargo fmt --all -- --check` | exit 0. |
| Rust tests | `cargo test --workspace` | exit 0; 73 test binaries + 17 doc-test suites; **915 passed, 0 failed, 0 ignored** across 100 result groups (904 unique test names; the extra 11 result lines are shell-integration child self-reexecutions); no warnings. |
| Clippy | `cargo clippy --workspace --all-targets -- -D warnings` | exit 0; no warnings. |
| UI typecheck | `(cd ui && npm exec tsc -- -b)` | exit 0. |
| UI tests | `npm --prefix ui test -- --run` | **58 files, 624 tests passed**, 0 failed. |
| UI lint | `npm --prefix ui run lint` | 0 errors; **4 pre-existing warnings** (`LanguageServersPanel.tsx` set-state-in-effect; `StructurePane.tsx` set-state-in-effect and missing `focusNode` dependency; `AiSheet.tsx` immutability). |
| UI build | `npm --prefix ui run build` | exit 0; existing large-chunk warning (index 1,289.11 kB, RapiDoc 737.39 kB). |

Environment-gated notes, not hidden passes: the first clean-rootfs Cargo-test
attempt failed only `fixture_e2e` because the Playwright Chromium browser was
not present in the build rootfs; the second failed the same two tests because
`libnspr4`/`libnss3` were missing. The final run mounted the host Playwright
browser read-only and installed `libnspr4`/`libnss3` in the disposable build
rootfs; the final result above is the complete pass and both earlier logs are
retained in the evidence directory. A host cross-check (not release evidence)
also passed with 917 raw passed / 904 unique names, with the host D-Bus session
bus isolated to avoid a host keyring hang. The final gate counts are the
clean-rootfs results above.

Dependency/licence checks: the lockfile gains only the first-party
`engine-testing` crate; `engine` gains the already-present `rusqlite` as a
dev-dependency and no new third-party crate; UI `package*.json` is unchanged.
`cargo deny check` passes advisories, bans, licences and sources; both
`npm --prefix ui audit` and `npm --prefix ui audit --omit=dev` report zero
vulnerabilities. Evidence: `dependency-diff.txt`, `cargo-lock-added-names.txt`,
`cargo-deny.log`, `npm-audit-*.log`.

## Provider support and limitations

| Provider | Run | Watch | Coverage | Debug |
| --- | --- | --- | --- | --- |
| Vitest | installed local binary; exact file + anchored `-t` item scope | Engine-managed | only with installed coverage package (absent here: explicit skip) | unavailable |
| Cargo | installed cargo; optional already-installed nextest (absent here: explicit skip) | Engine-managed | only with installed `cargo-llvm-cov` (absent here: explicit skip) | unavailable |
| CTRF | configured commands from `.engine/tests.json` | Engine-managed | only when a report/coverage is declared | unavailable |

- **Vitest.** Local binary discovery `list --json --includeTaskLocation`; runs
  use TAP + JSON reports. There is **no line filter** in Vitest 5.1.2: item
  scope is the exact source file plus a fully anchored, regex-escaped literal
  full name via `-t`; line/column remain navigation/gutter metadata. Identical
  full names in one file collapse to one item. Older Vitest versions without
  list locations fall back to a bounded source scan with no locations and a
  visible locations-unavailable state.
- **Cargo.** Per-package roots; `cargo test ... -- --list`; exact target-kind
  selectors; source-scan locations only where determinable, so macro-generated
  tests have no marker. nextest is optional and never installed; accepted
  residuals include ignored-test/status, same-prefix collision, custom
  harness/bench, out-of-tree member, TOML-subset and coverage limits. Cargo's
  default stops after the first failing test target; the accepted Task 3
  decision explicitly did not add `--no-fail-fast` (see blocking finding 2).
- **CTRF.** `.engine/tests.json` version 1 is read-only and strictly
  validated; report/coverage paths are confined to `.engine/test-reports/`.
  Reports are read after exit and must be valid and newer than the run start;
  missing/invalid/stale/empty reports and non-zero exits are errors, never
  passes. Report-only items are non-runnable; narrow scopes are visible errors
  with no whole-command fallback; coverage is only a declared
  `istanbul-json-summary`; CTRF 0.3.x is accepted and unknown keys rejected.
  Engine never writes `.engine/tests.json`.
- **Coverage** is a summary only (not per-line); a missing/invalid coverage
  artifact never changes test pass/fail; no auto-install. **Debug** has no DAP
  implementation and must not be faked.

The full accepted-limitations list and dispositions are in the
[accepted-decisions addendum](../superpowers/notes/2026-12-21-test-explorer/test-explorer-accepted-decisions.md) §4.

## Watch and coverage semantics

Run is the default. Watch is Engine-managed, not a native watcher: it starts an
initial run, shows a watching state, has explicit Stop, debounces/coalesces
changes, and never overlaps runs. Only included project-file events count;
generated/dependency directories and `.engine/test-reports/` are excluded.
A `.engine/tests.json` change invalidates the catalog and stops watches without
auto-executing new commands. The accepted fallback is any included
project-file change when dependency metadata is unavailable; dependency-scoped
filtering is deferred. Coverage is a summary and never flips test status;
per-line coverage is deferred. These semantics are implemented and covered by
Rust/UI tests; live Watch/Coverage runs were not completed in this candidate
pass (see next section).

## No active-session requirement and Action evidence

Tests require an open project, not Start/preview/run-session/Story. A test run
does not create a `run_sessions` row, preview node or session Story action, and
does not inherit preview-session `ENGINE_SESSION_ID`/OTLP variables. The
service records a project-linked `ActionKind::Command` with a synthetic session
id, explicit project root and a `Process` step before/at run start; failed,
cancelled, compile-error and approval-denied paths do not fabricate success.
The live candidate verified `run_sessions = 0`, test Actions with explicit
project roots and synthetic session ids, and an approval denial that created no
Action. Project/Story views may list the test Action as project evidence; that
is not session attachment.

## Project-switch and app-exit cleanup

Opening another project with active runs/watches is guarded and cancels/clears
them; an idle switch shows no test-specific confirmation and leaves the new
project's Tests view to discover from scratch. App exit and project switch are
implemented to stop test process groups without touching terminals or preview
sessions. The live candidate verified an idle project switch without a test
confirmation; active-switch, app-exit and process-group snapshot checks were
not completed in this pass and are deferred to the review/fix-wave rerun.
Unit/integration tests cover cancellation and process-group cleanup.

## In-memory results vs Action evidence

Catalogs, results, watches and recent runs are bounded app-session memory.
Restart rediscovers; it does not fabricate statuses or rehydrate results from
Actions. Durable evidence is the project-linked Command Action/Process step
with bounded/redacted output; there is no test-result database table. The
candidate verified Discovery makes no Action, Run Selected makes one completed
Action, and Stop produces one failed Action with a truthful cancelled run
(0 tests, not passed).

## Agent approval contract

`run_tests` is approval-gated on every call through the existing per-call UI;
its structured details name provider/root/profile/scope and every command's
program, args, cwd and env **keys** (never values), plus preview id, run id and
expiry. `list_tests` reads an existing catalog without approval, joins an
already-running discovery, and requests approval only when discovery of an
available root would execute tooling (Build mode only). CTRF report reads and
status-only reads need no approval. `get_test_results` is read-only and
bounded. Denial starts no process, creates no run and creates no test Action;
approved previewed runs start only after the service consumes the preview.
The candidate verified the structured approval UI (all fields above) and
denial: the stub's Run tests request was denied, the card read "Denied test
run — The user denied this test run. It was not started; no process, test run
or Action was created.", the Actions count stayed at 1 and `run_sessions`
stayed 0. The scripted local provider (`live-t10`) was used; no real model or
remote consent was exercised. The final tool count is 12. `run_tests` awaits
completion up to 10 minutes and observes terminal cancellation for up to 30
seconds; model-tooled `run_tests`/`list_tests` are hidden in Ask/Plan where
appropriate.

## Candidate live-check result (blocking)

The installed `.deb` was exercised in the isolated Ubuntu 24.04.5 clean rootfs
with the prepared fixtures. Full environment, matrices, skips and evidence
paths are in the [live-check record](../research/2026-12-21-test-explorer-live-check.md).
The candidate does **not** pass 2B live acceptance; three blocking findings were
recorded, with no product code changed in Task 10:

1. **Vitest Run All returned 14 results instead of 7** (10 passed, 1 failed,
   1 errored, 2 skipped, plus a run-level "non-zero exit without a reported
   test failure"). The fixture's own manual run produced the correct 7
   (5/1/1). The Vitest 5.1.2 TAP stream emits file/suite lines as
   `not ok 1 - file.ts # time=… {`; the TAP parser checks for a trailing `{`
   after stripping the `# time` comment, so file/suite lines are treated as
   tests and nested names lose their suite prefix. This is a blocking provider/
   parser finding for the final review.
2. **Cargo Run All returned 5 of the discovered 7 tests** (3 passed, 1 failed,
   1 skipped) because Cargo's default stops after the first failing test
   binary; the accepted Task 3 decision deliberately omitted
   `--no-fail-fast`, while the Task 10 fixture expectation was 7 (5/1/1). The
   final review must decide the controlling semantics and amend either the
   decision or the fixture/plan expectation.
3. **Configured CTRF command roots are hidden as "No tests detected".** The
   provider reported `CTRF Available — 3 roots`, but the Tests view's
   no-tests state hid the root-only tree because tree rendering requires a
   test-kind item. The configured commands therefore could not be started
   from the UI before a report existed. This is a blocking UI/catalog-rendering
   finding for the final review.

Verified live paths: installed-package first run and no-session project open;
Vitest discovery (6 items, static skip result-only); Run Selected (1 passed,
completed Action); Stop/cancel (Stopped, failed Action, 0 tests, not passed);
terminal baseline and persistence across Test Results/Terminal; Cargo
discovery (7 tests); Cargo compile-error discovery (`E0308`, visible error, no
false pass); CTRF provider availability (3 roots, but hidden); scripted-agent
structured approval and denial; idle project switch without a test
confirmation; no `T10_SHELL_PROBE`; CTRF `.engine/tests.json` byte-identical;
only expected tool writes (shared Vitest caches, Cargo `target/`).

Not completed in this pass (not claimed as passes): Watch, Vitest/Cargo/CTRF
coverage runs, preview-active coexistence, failure-detail/source navigation,
Rerun Failed, Cargo file/lib/bin/integration run flows beyond discovery,
active project switch, app-exit cleanup, cross-namespace child-process
snapshots. nextest, `cargo-llvm-cov` and Vitest coverage packages were absent
and are explicit skips. AT-SPI/screen-reader support is unavailable; keyboard
operation and visible labels are recorded in the live-check record.

## Packaging, SBOM and notices

- **Candidate package:** `target/post-0.1-bundle/2026-12-23-8a9e98f/`
  (built from `8a9e98f`, `SOURCE_DATE_EPOCH=1798025100`). It contains the
  `.deb`, `.rpm`, AppImage, pacman source tarball, `PKGBUILD`, `.SRCINFO`, the
  locally built Arch package, `third-party-notices.md`, the aggregate
  `engine-0.1.cdx.json`, `README.md` and `SHA256SUMS`. The README records the
  candidate status and the blocking findings.
- **Artifact hashes (SHA-256):** deb `6bb4b394…8d2d92`, rpm
  `4afb664c…bee8e7`, AppImage `615ceed2…39305c`, pacman source tarball
  `7e67c937…cfad16f`, Arch package `e5e09432…649a223`, `PKGBUILD`
  `70144e39…03c4e58` (local copy-only workaround), `.SRCINFO`
  `d8fd4b63…b4b2a86`, notices `aade7ebd…0a05f27`, aggregate SBOM
  `95a342b7…0ece42a`, bundle README `bdcd820a…542774`. Full values are in the
  bundle `SHA256SUMS`, copied to
  `/home/elam/tmp/elucid-t10/evidence/package/SHA256SUMS`; all entries verify.
- **SBOM refresh (2026-12-23):** Rust 701 (adds first-party `engine-testing`),
  UI 312 (refresh, unchanged membership), JVM extension 19 (unchanged), OTel
  agent 64 (unchanged), aggregate **1,100** recursively. Validated with
  CycloneDX CLI 0.33.1; generated with cargo-cyclonedx 0.5.10 and the pinned
  scripts. Hashes: Rust `baeaee8e…f83837e`, UI `806389ba…f68a54`, aggregate
  `95a342b7…0ece42a`. `docs/release/sbom/README.md` and the notices were
  updated for the 2B counts/status. The aggregate has no Engine licence
  assertion; workspace crates have no licence field. Tools `cargo-cyclonedx`
  0.5.10 and CycloneDX CLI 0.33.1 (output spec 1.6), not "CLI 1.6".
- **Clean install:** in the disposable Ubuntu 24.04.5 rootfs, `dpkg -r engine`
  (previous 2A package) exited 0; `apt-get install` of the deb exited 100 only
  because the rootfs's unrelated `openssh-client` postinst hit
  `chgrp: Invalid argument` under single-UID `bwrap`. `dpkg-query` reports
  `engine 0.1.0 install ok installed`, `dpkg -C` is clean, `ldd` shows no
  missing libraries, the installed binary hash equals the deb payload
  (`ec433644…c08f92`), and installed notices/SBOM/OTel licence report/JVM jars
  hash-match the release tree. Desktop entry: `Name=Elucid`,
  `Exec=engine-desktop`. Evidence: `evidence/package/{dpkg-status,ldd,dpkg-check,payload-binary.sha256,installed-resources.sha256,apt-install.log}`.
- **Other formats:** RPM, AppImage, pacman tarball and Arch package were
  built and hashed; only the `.deb` was clean-installed and live-driven. Their
  embedded resources/binary launch depth is not claimed.
- **Retention/rollback:** the phase 2A package
  `2026-12-22-e8991aa/` is retained and, with this candidate, copied off-target
  to `/home/elam/tmp/elucid-t10/packages-backup/` with both `SHA256SUMS`
  verified. The 2A package is the rollback target.
- **Status:** local, unsigned, not published/pushed/AUR; package `0.1.0`;
  licence/public-source and macOS signing decisions remain open/external. This
  candidate is not the final 2B package.

## Known limitations and carries

- **2A title preference:** shell/cwd-basename automatic titles are deferred to
  phase 5 (ledger ruling R8); the 2A record's old "phase 2B" wording is
  corrected. 2A keeps `Terminal N`.
- **Vitest static skip (accepted so far):** Vitest 5.1.2 `list` omits the
  statically skipped test; F1 has 6 discovery items and 7 run results
  (5/1/1) once correctly reported. The final review must decide whether that
  discovery gap blocks 2B and ensure the result-only skipped item is presented
  truthfully. The live candidate shows the run counted 2 skipped results but
  the TAP finding above prevents a clean judgment.
- **Tool skips:** no nextest, no `cargo-llvm-cov`, no Vitest coverage packages
  in the fixture environment; these paths are explicit skips, not passes.
- **Agent:** scripted local provider only; no real-model evaluation. Approval
  denial and preview/action shapes are covered live; structured approval fields
  are recorded; the 10-minute/30-second waits are tested through cancellation
  and released-preview paths, not wall-clock.
- **Carries:** accepted 2A and Task 1–4 ledger residuals, CTRF narrow/file
  scopes, nextest diagnostics/collisions, TOML/manifest subset, CTRF 0.3.x strict
  schema, coverage summary-only semantics, unknown locations and no Debug/DAP
  remain as documented in the addendum §4. The final whole-branch review must
  resolve or explicitly carry the blocking findings above.
- **Harness:** cross-namespace process snapshots could not be captured from the
  tool environment; no child process was observed as a product failure. App/
  Xvfb were stopped after the live pass; no listener remained. The live rootfs
  and evidence remain under `/home/elam/tmp/elucid-t10/` (not the repository).

## Rollback

The rollback package is phase 2A at
`target/post-0.1-bundle/2026-12-22-e8991aa/` (also copied off-target with
verified hashes). Reinstall explicitly with `sudo apt install --reinstall
./Engine_0.1.0_amd64.deb` (same 0.1.0 version). Source rollback target is
`e8991aa` (docs `a7c0e3e`); do not rewrite shared branch history. No
test-result table or `run_sessions` row was added; the candidate confirms no
schema migration for Test Explorer state. `.engine/tests.json` is user-authored
and untouched.
