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

## Remaining priorities

### P0 — Package the new workspace and verify a clean install

- Build a new Linux package (deb/rpm/AppImage and pacman source bundle) from
  the current branch in the Ubuntu 24.04 rootfs, with the new assets and
  notices. Decide and document the artifact/version label before publishing.
- Regenerate Rust/npm/OTel SBOMs and third-party notices for CodeMirror,
  xterm.js, `portable-pty` and `similar`; run `cargo-deny` and both npm audits.
- Install the new package in a clean rootfs, verify empty first-run state,
  project open, Editor create/rename/delete, terminal, Agent session/approval,
  checkpoint restore, close and relaunch, with no prefilled data.
- Acceptance: clean-install package opens; new controls work; no 0.1 fixture
  evidence/provider state appears; package resource and hash checks pass;
  release notes and notices match the artifact.

### P0 — Close the whole-app review

- Finish the end-to-end review of the remaining interactive flows, not only
  the originally reported failures. Record every finding with evidence,
  disposition and a regression test where fixed.
- Resolve or explicitly accept the cross-process port probe/release race.
  Duplicate preferred ports are now rejected; a real reservation or
  EADDRINUSE retry is still open.
- Acceptance: an updated review report with no unexamined P0 flow and no
  unreported critical/high issue.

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

The editor, terminal, native agent, approval/restore, motion and first-run
cleanliness increments are implemented and tested on `build/engine-0.1`. At
the time of writing, the UI suite is 31 files / 192 tests, the Rust workspace
tests and clippy pass, and the main UI chunk is 491 kB. The newest Linux
packages, SBOM/notices for the post-baseline dependencies, a whole-app review
sign-off, optional a0lite/ACP and external distribution decisions remain.
