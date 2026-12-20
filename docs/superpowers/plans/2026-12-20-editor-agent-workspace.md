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
    items are recorded. The review-fix `.deb` from `b92d0a8` passed clean-install,
    first-run, CRLF round-trip and unsaved-close checks; AppImage and RPM
    payloads launched. See the [range review](../../research/2026-12-20-post-0.1-range-review.md)
    and the [archived `b92d0a8` build notes](../../release/2026-12-20-editor-agent-build-b92d0a8.md).
11. **Final workspace increment** — `8439666` adds the native folder chooser
    and Start flow; `11ba99b` adds folder create/rename/delete and visible empty
    folders; `a07eb52` adds session-wide checkpoint restore with all-path
    preflight and idempotency; `ceda959` adds cross-process port reservations
    and bind-race retry; `052b67e` adds atomic saves, no-replace renames,
    hard-link write refusal and PTY session cleanup. `ae920cb` themes CodeMirror's
    find controls, scopes pending approvals by call id and scrolls the restore
    confirmation into view; `27b25f2` adds the missing light/contrast editor
    panel tokens with a theme-token regression test. The final package is
    `target/post-0.1-bundle/2026-12-20-27b25f2/`. The final `.deb` clean-install
    verified the empty first run, the native **Open project** picker and Start,
    Explorer folder operations, light-theme find and packaged agent
    write/approval/session restore; the final AppImage and RPM payload launched.
    See the [final build notes](../../release/2026-12-20-editor-agent-build.md)
    and [final live-window check](../../research/2026-12-20-editor-agent-final-live-check.md).
    The final decisions on native tool calling, A0 Lite ACP, general MCP and REA
    are in the [decision record](../../research/2026-12-20-agent-integration-decisions.md).
12. **Workspace focus and source navigation** — `4b25105` adds collapsible
    Local Control/Observed Story/Source & Editing regions, zen mode, in-app
    Preview focus, the unified project onboarding, action-level Story source
    fallback and automatic located-step selection. The UI and live-window checks
    are in the [focus live check](../../research/2026-12-20-workspace-focus-live-check.md).
13. **Opt-in Obscura web access** — `78bbde8` adds the user-installed Obscura
    MCP stdio bridge and settings UI, with automatic read/search, approval-gated
    page actions, isolated temporary profiles, private-network blocks, output
    bounds and turn-local process cleanup. The implementation, tests, live
    checks and external decisions are in the
    [agent web record](../../research/2026-12-20-agent-web-obscura.md), with the
    [Obscura/Bob REA analysis](../../research/2026-12-20-obscura-bob-rea.md).
14. **Agent voice** — native cpal capture, in-memory 16 kHz WAV conversion,
    user-configured OpenAI-compatible STT/TTS, per-use remote consent, editable
    transcript review, explicit read-aloud, input backend/device selection and
    the voice settings/command surface. The implementation, tests, virtual
    microphone live check, screenshots and limits are in the
    [agent voice record](../../research/2026-12-20-agent-voice.md).

15. **API workspace and OpenAPI docs** — native `engine-http` runner, project
    `.engine/api/workspace.json`, collections/requests/variables, keychain
    secrets, prepare/approve/execute, redacted history, trusted origins, OpenAPI
    3.0/3.1 import and read-only RapiDoc OpenAPI/Swagger docs. The OS-keychain
    backend was fixed to use native platform stores. The implementation,
    automated tests, screenshots and live check are in the
    [API workspace record](../../research/2026-12-20-api-workspace.md).
16. **Quick Open** — `Mod+P` fuzzy path picker over indexed editable files,
    arrow/Enter/Escape handling, states, command-palette entry, status-bar hint,
    Editor open and CodeMirror focus. Tests and the live check are in the
    [Quick Open record](../../research/2026-12-20-quick-open.md).

## Remaining priorities

### P0 — Package the new workspace (Linux complete; external checks remain)

The final Linux packaging, SBOM/notices validation, `.deb` clean-install
(first run, native folder picker and Start, Explorer folder operations,
light-theme find and packaged agent restore) and AppImage/RPM first-run launches
are recorded in the [final build notes](../../release/2026-12-20-editor-agent-build.md)
(see Done items 9-11). Remaining external items:
- Decide whether a new release version is approved; the build currently keeps
  `0.1.0`.
- Repeat clean-install lifecycle checks on Fedora/Arch and add macOS
  packaging/signing/notarization.

### P0 — Whole-app review (closed)

The range review and its follow-up closure are complete; see
[the report](../../research/2026-12-20-post-0.1-range-review.md). All four low
backend items and the cross-process port race were fixed with tests. The
remaining review limits are the standalone Tauri command harness gap, real-model
evaluation and external distribution checks; they are documented rather than
silently dropped.

### P1 — Agent integration depth (decided)

The final decisions are in the
[agent integration decision record](../../research/2026-12-20-agent-integration-decisions.md):
the provider-neutral text tool protocol is retained, no a0lite ACP runtime is
bundled, and general MCP/REA remain opt-in future work with explicit acceptance
criteria. Obscura web access is the documented narrow MCP exception. No feature
claims native tool calling, literal a0lite support or approval isolation for an
ACP child. Bob was analyzed and not integrated at the user's direction.

### P1 — Editor and checkpoint depth (done)

In-editor find, folder create/rename/delete, and per-record plus session-wide
restore are implemented. Tests cover the operations, conflict preflights,
path/hash guards, atomic saves, hard links and PTY lifetime. See Done items
1-11 and the final live check. Cross-folder moves use the rename fields;
drag-and-drop remains an optional future UI convenience.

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
- `npm --prefix ui exec tsc -- --noEmit -p ui/tsconfig.app.json`
- `npm --prefix ui run build`
- `npm --prefix ui audit` / `npm --prefix ui audit --omit=dev`
- `cargo deny check`
- real-window debug checks and clean-install packaged checks
- synchronized README, spec/plan, research, live-check and release notes.

## Current status

The editor, terminal, native agent, approval/restore, folder workspace, find,
motion, first-run cleanliness, whole-app range review and final post-baseline
Linux package build are implemented and tested on `build/engine-0.1`. The later
increments add workspace focus/onboarding/source fixes (`4b25105`), opt-in
Obscura web access (`78bbde8`), agent voice (native cpal capture plus
OpenAI-compatible STT/TTS, explicit transcript review and read-aloud), the
native API workspace/OpenAPI docs (with the keychain backend fix) and Quick
Open. The UI suite is 41 files / 268 tests; Rust web settings, agent web, API,
Rust HTTP, voice and desktop command tests pass, full Rust gates cover
fmt/clippy, and the main UI chunk remains near the existing >500 kB warning.
The latest packaged artifact is still the prior `27b25f2` package at
`target/post-0.1-bundle/2026-12-20-27b25f2/`; the new increments are pending a
final package build in the final build notes. Optional a0lite/ACP or general
MCP, real-model evaluation, cross-distro clean installs, accepted low-severity
limitations, Obscura bundling/search-provider terms and external distribution
decisions remain.
