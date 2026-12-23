# Phase 2B (Test Explorer) — durable decision and evidence notes

Committed 2026-12-23 for the final whole-branch review of the phase 2B branch
(`build/engine-0.1`). These records are supporting evidence for the candidate
Task 10 verification; they are not a claim that the final review or the final
package has happened.

| File | Purpose |
| --- | --- |
| `test-explorer-accepted-decisions.md` | Revision 2 of the accepted-decisions addendum: controller rulings, accepted deviations, accepted limitations, Task 1–9 acceptance status and the pending Task 10 final-review gate. The authoritative decision index for the final review. |
| `livecheck-fixtures/README.md` | Task 10 live-check fixture set: isolation rules, tool prerequisites, fixture expectations and the execution-phase runbook. |
| `livecheck-fixtures/harness/` | Fixture preflight, staging, self-check and the scripted local agent stub plus its Task 9 argument files. |
| `livecheck-fixtures/fixtures/` | The eleven isolated Vitest, Cargo and CTRF fixture projects (sources and lockfiles only). |
| `livecheck-fixtures/vendor/vitest/` | Provenance (`package.json`, `package-lock.json`) for the offline Vitest 5.1.2 tree; the ~44 MB `node_modules` tree is **not** committed. The fixture links `fixtures/*/node_modules` point at `../../vendor/vitest/node_modules` and are listed in `SYMLINKS.txt`. |
| `livecheck-fixtures/SHA256SUMS` | SHA-256 manifest of every committed fixture/harness source file except the manifest itself. Verify with `sha256sum -c SHA256SUMS` from that directory (run inside `docs/superpowers/notes/2026-12-21-test-explorer/livecheck-fixtures`). |
| `livecheck-fixtures/2026-12-22-fixture-preparation-report.md` | Original fixture-preparation report (self-check 21/21 groups; not the live check). The Task 10 pass re-ran the fixture-only self-check with Node 24.24.0: 21/21 groups passed; that result is in the Task 10 evidence tree, not the live check. |

The executed live-check results, including the Vitest 6-discovery/7-run
static-skip limitation, Cargo 7-test (5 pass/1 fail/1 ignored) and CTRF
outcomes, are in `docs/research/2026-12-21-test-explorer-live-check.md`; the
T10P planning runbook itself was executed and not committed (its stale
provider/nextest examples were reconciled in the fixture README, T10F and the
live-check record).
