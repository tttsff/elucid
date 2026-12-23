> **Historical input — later outcome:** final review D later accepted the final package (`9b67661`), code (`4e54f35`) and docs (`3909413`), and final 2B sign-off is recorded in Revision 5 of the accepted-decisions addendum. This file records the earlier review at `3c7fc19`; the findings below were inputs to the final fix wave.

# Phase 2B final review findings (2026-12-23, HEAD 3c7fc19)

Final review split: A providers/process ACCEPT; B Engine/Store/evidence/agent
ACCEPT with minor findings; C Tauri/UI/editor REJECT (no Critical); D
docs/package/SBOM/evidence REJECT (candidate only). Overall 2B final acceptance
is blocked. The candidate package `target/post-0.1-bundle/2026-12-23-8a9e98f/`
(product `deb223e`) is stale after `3c7fc19`; final gates/live checks/package/
release record must be rerun after the final fix wave (and the user-requested
topbar/statusbar design pass). Candidate docs/evidence are history and must not
be presented as final.

## Final review C — Important

1. **Missing visible "locations unavailable" state.** Addendum §3.3 requires a
   visible conservative note when a non-empty provider/root has no located
   test/suite items; no UI code derives/renders it. Task 6/7/8 files:
   TestExplorer.tsx, TestTree.tsx, workspace state. Release record currently
   falsely claims it. Implement + tests; or amend the contract with an explicit
   controller ruling and correct docs. Since addendum is authoritative, implement.
2. **Cargo owning-target fallback for "Run tests in file" unreachable from UI.**
   Task 3 provider supports file scope with no determinable test locations via
   bounded module scan (`cargo.rs:2642-2692`), but UI `runFile` requires a
   runnable item with `item.location.file === file` and EditorPane file targets
   only use located items; it returns "No runnable test is located" before any
   provider file-scope fallback. Add the documented provider fallback path in
   Task 6/8 UI (or amend §3.6/UI-14 explicitly; addendum says fallback where
   provider has one). Add tests; update Task 8 report wording.
3. Minors: axe coverage in dark/light/contrast themes (currently contrast/region
   disabled, default theme only); stale path-keyed reveal can fire after
   interrupted navigation; release record must document the single-window
   project-guard limitation (only live-observed runs/watches).

## Final review B — minor

- B-M1: detached readers on termination_failed can mutate/emit after Finished;
  add finished guard (no false pass, terminal-record immutability).
- B-M2: watch start vs last-watch stop/config refresh/watcher teardown race can
  leave watch without watcher or stale config; serialize/recheck.
- B-M3: agent projection omits unresolved_item_ids; accepted 6/7 result-only
  skipped row shows opaque id; consider counted unresolved ids.
- B-M4: artifact merge/record resolution O(N²) under service lock; use map.
- LC-1 accepted: Vitest static-skip 6 discovery/7 results is not blocking.

## Final review D — blocking and final task requirements

D blockers:
1. No final Task 10 gates/package/live record at `3c7fc19`; committed release/
   live records still present the three live-check findings as open and Cargo
   without `--no-fail-fast`; final records must supersede the candidate.
2. Addendum count error: candidate gate was 915 passed/100 result groups
   (904 unique), not 917/102 (917/102 was host cross-check). Correct.
3. Clean-install wording: `openssh-client` was half-configured; engine itself
   is `0.1.0 install ok installed`. Do not claim `dpkg -C` clean.
4. Package/gate provenance lacked full HEAD/clean status; final must record it.
5. Promised evidence skips/process/file-hash artifacts absent; final rerun must
   create them.
6. SBOM validation/tool-version evidence partial; final must validate each BOM
   with filenames/tool versions and record hashes.
7. Final record must document `3c7fc19` fixes, final Cargo argv, F1 6/7 and F2
   7-result expectations, live results/skips.
D minors: Process step timing wording; fixture README false "not in repo"
statements; spec/plan contradictions (locations unavailable; revealToken);
plan Step 2 checkbox prematurely checked; accepted reports/design notes only
in ~/tmp/ignored; vendor tree reproducibility; gate accounting wording.

Final Task 10 rerun (after final fix/design wave):
1. Freeze final release tree (clean HEAD, full SHA).
2. All seven gates at final HEAD in pinned env; actual new counts/warnings.
3. Regenerate/validate Rust/UI/aggregate SBOMs with tool versions; expected
   701/312/19/64/1100 unless deps change; refresh SBOM/notices hashes.
4. Build new package directory from final HEAD (never overwrite 2A/candidate);
   record source HEAD/clean/SOURCE_DATE_EPOCH; hash all artifacts.
5. Clean-install final `.deb` in fresh Ubuntu 24.04.5 rootfs; exact apt/dpkg/
   ldd/payload/notices/SBOM hashes; state openssh-client condition if present.
6. Rerun installed-package live checks: no-session discovery, Vitest F1 6/7
   (result-only skipped presentation), Cargo F2 7/5/1/1 with --no-fail-fast,
   CTRF F3 root-only visible/runnable + coverage 6666 bps + error canaries,
   watch/cancel/rerun failed/source nav, preview-active isolation, agent
   approval/denial, active switch/app-exit cleanup, before/after process and
   file hashes; record explicit skips.
7. Evidence hygiene: skips/processes/files/DB queries; keep failed attempts;
   correct all paths.
8. Final docs/release/live records naming final HEAD/package/gates/SBOM/live
   results; fix D blockers/minors and C/D docs contradictions.
9. Scoped final re-review of the fix diff + final package evidence; final
   package, HEAD and release record must name the same commit. No phase 3 or
   program-complete claim.
