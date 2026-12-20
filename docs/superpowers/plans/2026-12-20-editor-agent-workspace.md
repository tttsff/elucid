# Post-0.1 editor and agent workspace plan

**Goal:** finish the in-app editor/agent workspace on top of Engine 0.1, verify
it end to end, and package it to the extent this environment allows, without
creating a new branch or worktree.

**Design:** [post-0.1 editor and agent design](../specs/2026-12-20-editor-agent-workspace-design.md).
This plan is prioritized and testable. Status is updated as work lands.

## Done

1. **Safe file backend** — read/write with project-boundary, protected-path,
   UTF-8/size and expected-hash checks (`13161f6`).
2. **Multi-file editor** — explorer, CodeMirror with lazy grammars, tabs,
   dirty guards and save conflict reporting (`684aa37`); create/rename/delete
   controls with live hash guards (`6c303cd`).
3. **PTY terminal** — project-root shell, xterm.js, channel I/O, resize and
   cleanup (`c19ec25`); real-window check with fish.
4. **Native agent** — durable sessions, modes, tools, approvals, diffs,
   cancellation, remote consent, command runner and file snapshots
   (`292bc27`, `8a474f5`); Agent workspace UI (`9f36b5f`); safe per-record
   restore (`7295d1c`).
5. **Clean first run** — no prefilled project/manual fields; project-scoped
   evidence; clean isolated-workspace checks.
6. **Motion system** — accessible CSS motion with reduced-motion repair and
   contract tests (`65753d7`).
7. **Review follow-ups** — legacy manual-plan readiness upgrade, duplicate
   preferred-port validation and symlink delete/rename guards (`eb1b254`).
8. **Evidence and docs** — editor/terminal, agent, checkpoint, file-operation
   and motion live checks; X animation-list research; UI/runtime contracts.
9. **Post-baseline Linux package build (initial)** — `.deb`, `.rpm`, AppImage
   and pacman source built from `5744cf0` in Ubuntu 24.04.5 with refreshed
   SBOM/notices; the `.deb` passed a clean-install, first-run, Editor, terminal,
   agent write, approval and restore check; AppImage and RPM payload binaries
   launched. That build remains in
   `target/post-0.1-bundle/2026-12-20-5744cf0/`.
10. **Whole-app range review and review-fix rebuild** — every reviewable file
    in `0fcdcec..bba4b71` was accounted for by delegated backend/frontend
    reviews and an integration pass. All critical/high and medium findings were
    fixed in `0d7919b`/`b92d0a8` with regression coverage; accepted low-risk
    items are recorded. The final `.deb` from `b92d0a8` passed clean-install,
    first-run, CRLF round-trip and unsaved-close checks; AppImage and RPM
    payloads launched. See the [range review](../../research/2026-12-20-post-0.1-range-review.md)
    and [final build notes](../../release/2026-12-20-editor-agent-build.md).

## Remaining priorities

### P0 — Package the new workspace (done for Linux; cross-distro checks remain)

The Linux packaging, SBOM/notices validation, `.deb` clean-install, first-run,
CRLF/unsaved-guard checks and AppImage/RPM payload launches are complete for
the review-fix build (see Done items 9-10 and the
[build notes](../../release/2026-12-20-editor-agent-build.md)). Remaining:
- Decide whether a new release version is approved; the build currently keeps
  `0.1.0`.
- Repeat clean-install lifecycle checks on Fedora/Arch for the new payload and
  add macOS signing/notarization.

### P0 — Whole-app review (closed for this range)

The range review is complete; see
[the report](../../research/2026-12-20-post-0.1-range-review.md). It records
every reviewable file and finding, fixes the high/medium issues with tests, and
explicitly accepts the remaining low-severity limitations. Remaining open
items are tracked below rather than silently dropped:
- Resolve or explicitly accept the cross-process port probe/release race.
  Duplicate preferred ports are now rejected; a real reservation or
  EADDRINUSE retry is still open.

### P1 — Agent integration depth

- Decide whether to build an optional A0 Lite ACP adapter. If built, it needs
  a bundled/declared Python 3.12+ runtime, a credential-isolating loopback
  broker, explicit warnings for the unapproved terminal, transcript capture,
  session cancellation and packaging notices. Otherwise keep the documented
  native-equivalent decision and do not claim literal a0lite support.
- Consider native provider tool calling to replace or complement the
  provider-neutral text JSON tool protocol; benchmark real models first.
- Consider MCP/REA as opt-in external tool providers with per-server consent;
  no REA/IDA/JEB redistribution or auto-install.
- Acceptance: either a secure, documented, tested ACP bridge or a final
  documented native-equivalent decision; no secret leakage or approval bypass.

### P1 — Editor and checkpoint depth

- In-editor find; folder create/rename/delete; session-wide restore or
  rollback with clear conflict reporting.
- Acceptance: tests and a real-window check for each added operation; hashes
  and path rules remain enforced.

### P2 — Product polish and external distribution

- More motion only where it improves state comprehension, with reduced-motion
  contract tests.
- macOS signing/notarization, Windows support, AUR publication and Engine's
  own licence remain external decisions.
- Acceptance: external items are listed in release notes, not silently
  omitted.

## Test and evidence gates

- `cargo fmt --all -- --check`
- `cargo test --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `npm --prefix ui test -- --run`
- `npm --prefix ui run lint`
- `npm --prefix ui run build`
- `npm --prefix ui audit` / `npm --prefix ui audit --omit=dev`
- real-window debug checks and clean-install packaged checks
- synchronized README, spec/plan, research, live-check and release notes.

## Current status

The editor, terminal, native agent, approval/restore, motion, first-run
cleanliness, whole-app range review and final post-baseline Linux package build
are implemented and tested on `build/engine-0.1`. The UI suite is 32 files /
204 tests, the Rust workspace tests and clippy pass, and the main UI chunk is
509 kB. Optional a0lite/ACP or MCP, real-model evaluation, cross-distro clean
installs, accepted low-severity limitations and external distribution decisions
remain.
