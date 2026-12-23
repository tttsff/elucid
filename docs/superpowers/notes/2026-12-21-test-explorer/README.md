# Phase 2B (Test Explorer) — durable decision and evidence notes

Committed 2026-12-23 for the final Task 10 package of the phase 2B branch
(`build/engine-0.1`, package `9b67661` on final code `4e54f35`). These records
are supporting evidence for the final 2B sign-off. Final scoped A and C reviews
accepted `d5169ba`; final review B accepted `4e54f35`; final review D accepted
the final package (`9b67661`), code (`4e54f35`) and docs (`3909413`), and final
2B sign-off is recorded in the sign-off docs commit (the phase 3 closure
baseline). The package remains
`9b67661`, unsigned and not published; phase 2B is closed, while phases 3–9 and
phase 10 remain pending. The previous blocking selected/rerun-scope finding was
fixed by `4e54f35` and live-verified.
Final review D's residual non-blocking evidence-record corrections
(dependency-audit-log provenance, genuine Run Selected/Rerun Failed attributes,
gate accounting, SBOM provenance, historical Task 5/interface and SBOM wording)
are recorded in Revision 5 §10 and the host evidence README/manifest.

| File | Purpose |
| --- | --- |
| `test-explorer-accepted-decisions.md` | **Revision 5** of the accepted-decisions addendum: controller rulings (including the option-(b) Cargo file-fallback ruling), accepted deviations/limitations, Task 1–10 acceptance, the final Task 10 package (`9b67661` on `4e54f35`), the resolved selected-scope finding and final review D acceptance/final 2B sign-off. The authoritative decision index. |
| `2026-12-23-final-review-2b-findings.md` | Final review A/B/C/D findings at the `3c7fc19` stage (A/B accepted; C and D rejected with fixes). Historical input to the final fix wave. |
| `2026-12-23-controller-ruling-file-fallback.md` | Controller's option-(b) ruling for Cargo file-scope fallback: no per-file pre-flight in 2B, truthful palette/error behavior, fallback only when no located target, future per-file preview API. |
| `2026-12-23-final-fix-2b-report.md` | Final-review fix wave at `6f6015d` (C I-1/I-2, B-M1–M4), the appended A/C fallback hardening at `d5169ba`, and the selected-scope result fix at `4e54f35`. |
| `2026-12-23-elucid-design-audit.md` | Design audit/topbar direction; topbar/statusbar/surface changes implemented in `57e46f5` and `5aaa20a`, accepted by final C. Remaining audit items are carries. |
| `livecheck-fixtures/README.md` | Task 10 live-check fixture set: isolation rules, tool prerequisites, fixture expectations and the durable-copy notes. |
| `livecheck-fixtures/harness/` | Fixture preflight, staging, self-check and the scripted local agent stub plus its Task 9 argument files. |
| `livecheck-fixtures/fixtures/` | Thirteen isolated Vitest, Cargo and CTRF fixture projects, including the final `t10-cargo-unlocated` (C I-1/C I-2) and `t10-cargo-overlap` fixtures (sources and lockfiles only). |
| `livecheck-fixtures/vendor/vitest/` | Provenance (`package.json`, `package-lock.json`) for the offline Vitest 5.1.2 tree and `node_modules.sha256` for its 598 excluded files. The fixture links `fixtures/*/node_modules` point at `../../vendor/vitest/node_modules` and are listed in `SYMLINKS.txt`. |
| `livecheck-fixtures/SHA256SUMS` | SHA-256 manifest of every committed fixture/harness source file except the manifest itself (66 files). Verify with `sha256sum -c SHA256SUMS` from that directory. |
| `livecheck-fixtures/2026-12-22-fixture-preparation-report.md` | Original fixture-preparation report (self-check 21/21 groups; not the live check). The Task 10 passes re-ran the fixture-only self-check with Node 24.24.0: 21/21 groups passed. |
| `2026-12-23-final-evidence-sha256.txt` | Historical Revision 3 manifest (188 files) of `/home/elam/tmp/elucid-t10-final-run/evidence/` for package `b7dc3e5`. Superseded by the final manifest below. |
| `2026-12-23-final-9b67661-evidence-sha256.txt` | Manifest (SHA-256) of the 165-file final host evidence tree at `/home/elam/tmp/elucid-t10-final-4e54f35/evidence/`: gates, SBOM provenance, package/clean-install, dependency-audit logs copied from the d5169ba root (with the unchanged-input source note), final live logs, DB queries and corrected Run Selected/Rerun Failed attributes, before/after process/file hashes, skips and screenshots. Selected screenshots are committed; the host tree remains external evidence. |

The executed final live-check results are in
`docs/research/2026-12-21-test-explorer-live-check.md`; the final release/package
evidence is in `docs/release/2026-12-21-test-explorer.md`. The T10P planning
runbook was executed and not committed (its stale provider/nextest examples were
reconciled in the fixture README, T10F and the live-check record).
