# One-click project launcher — phase 1 design

Date: 2026-12-21. Status: design approved in conversation; implementation plan
not written. Part of the
[Elucid workspace program](2026-12-21-elucid-workspace-program-design.md).
Branch `build/engine-0.1`, existing worktree.

## Problem

The left Local Control column exposes two launch mechanisms before a session
exists:

- the manual session form in `ui/src/components/StartForm.tsx` (Program, Port,
  Arguments); and
- the full run plan in `ui/src/components/RunPlanScreen.tsx` (saved/detected
  diffs, candidates, node command/working directory/environment/ports/readiness/
  dependencies/prep, Save, Confirm and Start).

Project selection also produces a project-open step before a session start, and
project statistics and empty session/preview panes fill the column. The user
asked for `choose project → start → running`, with the app filling the launch
details itself. The backend already has evidence-backed launch detection; the
problem is the exposed interaction and some detection/preparation logic.

## Goals and non-goals

Goals:

- Choosing a project folder opens the project immediately.
- The default launch surface shows the project and one detected/saved launch
  summary with one primary Start action.
- If no plan has been saved, the app selects the best current detection and
  Start saves, confirms and starts it in one user action.
- A saved user plan is preserved and remains the default launch source until the
  user explicitly chooses another detected candidate.
- Manual command entry and full plan editing remain available in an advanced
  dialog, never in the default pre-start column.
- Stop and the existing session/preview behaviour remain after a session starts.
- Detection no longer adds a production build step to a development candidate.

Non-goals for phase 1:

- No editor, terminal-tabs, test, skills, memory, daemon, remote or plugin work.
- No automatic process start just because a project was selected; the Start
  button is the explicit launch action.
- No removal of the backend's saved-plan/confirmation checks. The UI
  orchestrates the existing operations.
- No new release version and no package/binary identity change.

## Target flow

1. The user chooses a folder (or types a path and presses Enter). The project
   opens automatically and indexing/detection starts.
2. Before detection completes, the launcher shows a compact “Detecting launch…”
   status and Start is disabled.
3. If there is a saved launch plan, it is shown. If not, the first detected
   candidate is shown. The summary shows the command, port (when present), and
   source (for example `package.json`). The default column no longer shows plan
   fields, manual Program/Port/Arguments inputs, or run-plan buttons.
4. The user presses **Start**. The app uses the displayed launch source, saves
   the selected detected candidate if it is not yet saved, confirms it, and
   starts the session. The Start button is the confirmation. A failure is shown
   inline and the session is not started.
5. While running, Stop, the session/log panel and Preview/Terminal appear. The
   launch card may show the active command/session state rather than a second
   Start.
6. If no usable plan can be detected or saved, the launcher shows a compact
   “No automatic launch found” state with **Set up launch**. Start stays disabled
   until the advanced dialog supplies a manual command or plan.

Choosing a different project while a session is active remains blocked; the
existing unsaved-buffer guard remains.

## Launch sources and selection

A launch source is one of:

- **saved plan**: the existing plan in the store;
- **detected candidate**: a current detection candidate not yet saved; or
- **manual command**: the existing program/arguments/port manual start, only
  selected in the advanced dialog.

Selection rules:

- On project open, if a saved plan exists, the launch source is the saved plan.
  If the saved plan's `detectedFingerprint` differs from the current detection,
  the card shows the saved command and a non-destructive **Use detected launch**
  action. It does not silently replace the saved plan.
- If no saved plan exists, the first current detection candidate is the launch
  source. The detection module retains the ordering that puts package `dev`
  before `start` and `serve`; the launcher must not select a production start
  when a development candidate is the first package candidate.
- **Use detected launch** changes the local launch source to the first current
  candidate; it does not write the store until Start. The advanced dialog can
  show all candidates and the evidence.
- **Start** with a detected source saves that candidate, confirms it and starts
  it. This explicit Start is what replaces the saved plan. With a saved source,
  Start confirms the saved plan and starts it; it does not silently merge a
  different detection.
- The launcher must not choose a saved plan when none is loaded. It must not
  show “confirmed” while a required confirmation is outstanding.
- Starting with a saved plan after detection changed is still one click: Start
  re-confirms the saved plan as the user’s explicit choice and then starts it.
  The backend continues to reject a start if detection changes between that
  confirmation and the start.

Manual mode:

- The manual Program, Port and Arguments inputs move behind **Customize
  launch**, in an explicit manual mode. They are not rendered in the default
  launcher.
- Selecting manual mode changes the launch summary to the manual command and
  Start uses the existing manual-start backend. The plan editor and saved plan
  remain untouched.
- Manual mode is not the default for a project with a detected/saved plan and is
  not persisted as an implicit launch source.
- If detection and saved plans are both absent, the no-plan state offers the
  manual setup. It may show the fields only after the user opens the advanced
  dialog.

## UI composition

The left region becomes one compact launcher card plus a running-session state.

- Project chooser: project path field and **Choose project** button; typed path
  submit opens the project. The old separate “Start project” action is removed.
  The chooser selection opens the project directly.
- Launch summary: command, optional port, detection/saved/manual source label,
  and a small evidence/source line. It must be readable without expanding
  advanced controls.
- Primary action: one **Start** button. It shows a busy state while
  saving/confirming/starting, and is replaced by **Stop** when a session is
  active. There is no second Start button in the same pre-start surface.
- Advanced: **Customize launch** opens a dialog with the existing plan editor
  (all node/prep/readiness/environment fields and candidates) and the manual
  command form. The dialog can save the plan and close; the primary Start
  remains the single launch gesture. The dialog must show current detection and
  reject edits that fail plan validation through the normal error path.
- Project statistics move out of the launcher. The Index dialog/status remains
  the place for files/UCM/edge counts.
- Before a session exists, `Local Control` shows only the project chooser and
  launch summary. The run plan, session panel and Preview/Terminal app pane are
  not displayed until a session exists. After a session starts they appear as
  today, and Stop remains available.
- The manual fields and run-plan candidate controls are removed from the default
  column and kept in the dialog. Their ARIA labels and focus behavior remain
  accessible.

### Command palette and keymap

- Replace the separate “Start the manual run”, per-candidate “Use detected
  plan”, “Confirm the detected plan” and “Start the confirmed plan” entries
  with a **Start project** entry using the current launch source and a
  **Customize launch** entry that opens the dialog.
- The confirmed-plan keymap entry is removed; the start entry uses the same
  one-click orchestration as the primary button. Existing stop and project-open
  commands remain.
- The existing Quick Open, editor, terminal and session command-palette entries
  are unaffected.

## Detection changes in this phase

`crates/launch/src/detect.rs` currently computes `wants_build` once and applies
the same prep list to every package candidate. That makes a `dev` candidate
(such as `npm run dev`) execute a production build before the development
server.

Phase 1 changes preparation to be per candidate:

- dependency installation is included when the project has no installed
  dependencies and the candidate needs them;
- a production build is included only for a production-style candidate
  (`start`/`serve`) when a build script exists and no built output is available;
- a development candidate (`dev`) never receives a production-build prep step;
- the candidate command, port and readiness evidence stay the same.

The engine's existing detection/save/confirm/start path remains the enforcement
point. If a saved plan has obsolete prep, the launcher shows the saved command;
**Use detected launch** lets the user replace it explicitly. The app does not
silently rewrite a saved plan.

## Backend and frontend boundaries

No new session execution path is required. The UI composes the existing
`open_project`, `get_run_plan`, `save_run_plan`, `confirm_run_plan`,
`start_plan` and `start_manual` commands:

- project selection calls the existing open-project path immediately;
- saved/detected selection is derived from `RunPlanView`;
- Start with a detected source calls save, then confirm, then start;
- Start with a saved source calls confirm, then start;
- Start in manual mode calls `start_manual`.

The app must refresh the run-plan view after a start/stop and must keep a single
in-flight launch operation. If saving/confirmation succeeds but start fails, the
error is shown without claiming a running session. A later Save/Use detected
change may replace the saved plan only after explicit user action.

The one-click path must handle a detection change between confirmation and start
as an error: refresh the run-plan view, show the changed launch, and require the
user to press Start again. It must not retry with a silently different plan or
bypass the backend's confirmation/path checks.

## Tests and acceptance

- Detection tests: a missing-dependencies dev candidate gets install but no
  build; a production start candidate still gets the production build; existing
  start candidate expectations remain.
- UI tests (App/launcher):
  - choosing a folder opens the project without a second open action;
  - a saved plan appears with one Start and no manual/plan-edit fields in the
    default column;
  - no saved plan selects the first detected candidate and Start calls
    save/confirm/start once each;
  - saved plan with unchanged detection: Start confirms and starts without
    saving a replacement;
  - saved plan with changed detection: the saved command is shown, Use detected
    switches the displayed source, and Start still uses the source the user
    selected;
  - no detection/no saved plan: Start is disabled and the manual setup path is
    available only through the advanced dialog;
  - manual mode: Start uses the manual backend and the plan editor remains
    accessible only from the advanced dialog;
  - duplicate Start controls are absent; Stop appears only for an active
    session; errors are announced.
- Command-palette tests cover Start project and Customize launch; removed plan
  commands are not exposed.
- Accessibility: keyboard focus, labels, dialog focus restoration and no
  focusable hidden fields in the default column.
- Live check: with a copy of `neelconsulting`, choosing the project and pressing
  Start runs the development launch without a production build, and Preview
  reaches its readiness target. The check must use a data copy and a read-only
  project mount.
- Package check: the phase is built and packaged after its implementation; the
  package identity remains Engine, visible brand remains Elucid.

## Acceptance summary

The default pre-start surface contains no Program/Port/Arguments inputs, no
run-plan editor, no project-statistics row and no duplicate Start. A project
with a detected plan starts with one Start after the project opens; a project
with a saved plan uses that saved plan unless the user explicitly chooses a
detected one; manual and advanced plan control remain available on demand.
