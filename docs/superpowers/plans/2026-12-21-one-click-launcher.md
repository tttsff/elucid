# One-Click Project Launcher Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the two pre-start launch forms with one detected/saved launch card and one Start action, while keeping the existing full plan editor and manual command available inside a `Customize launch` dialog.

**Architecture:** Keep the existing backend save/confirm/start contract. Add a pure launch-selection model in the UI, turn the run plan into a save-only embedded editor, put that editor and the manual command in a dialog, and make the App orchestrate selection → save-if-detected → confirm → start from the single Start click. The pre-session rail then contains only project selection and launch, with session/preview panels appearing once a session exists.

**Tech Stack:** Rust 2024 (`engine-launch`), Tauri 2.13/React 19/TypeScript/Vite, Vitest + Testing Library, CodeMirror-based UI, Base UI Dialog, npm scripts from the repository README.

**Spec:** [One-click project launcher design](../specs/2026-12-21-one-click-launcher-design.md)

**Program context:** [Elucid workspace program design](../specs/2026-12-21-elucid-workspace-program-design.md)

## Global Constraints

- Work only in the existing worktree/branch `build/engine-0.1`; no new branch or worktree.
- Keep the package version `0.1.0`, package/binary/app identity Engine, and visible brand Elucid.
- No automatic start on project open; the Start button is the launch confirmation.
- A saved plan is the default source. A changed detection is shown but not used until the user clicks `Use detected launch`; Start must not silently rewrite a saved plan.
- Keep one primary Start on the pre-start surface. Manual command and full plan editing live only in `Customize launch`.
- Keep the backend confirmation, plan validation, unsaved-buffer guard, session-active guard and path safety checks. The UI orchestrates existing `save_run_plan`, `confirm_run_plan`, `start_plan` and `start_manual` calls.
- No new runtime dependency is needed. Use the existing Button, Input, Dialog, focus-return and icon patterns.
- Use the repository commands: `cargo test`, `cargo fmt`, `cargo clippy`, `npm --prefix ui test -- --run`, `npm --prefix ui run build`, `npm --prefix ui run lint`.
- Live project checks use a copy of the live project and a copy of application data; never modify the user's live project or live Engine data.
- Update docs and release evidence with the implementation; no claim of package success without package evidence.

## Review Focus

The following failure modes are the primary review targets for this plan:

1. **Plan selection/overwrite:** A saved custom plan is silently replaced, or a changed detected candidate is started without an explicit `Use detected launch`/`Start` choice.
2. **Start sequence/state:** A failed save/confirm/start leaves a false running state or stale plan; duplicate save/confirm/start calls occur; project selection bypasses the unsaved-buffer or active-session guard.
3. **Detection prep:** Dev candidates still build, production candidates lose an install/build, or non-package plan sources regress.
4. **Test coverage loss:** Bulk label/test updates remove coverage of manual starts, folder-picker cancellation, project switching, command palette, error paths or accessibility.
5. **Layout/accessibility regression:** Pre-session Run plan/session/preview panels reappear, the advanced dialog exposes a second Start, focus is lost, or launch data is missing after project open.

## Files and Responsibilities

New files:

- `ui/src/launch.ts` — pure launch-source selection, primary command/port extraction and manual input validity.
- `ui/src/launch.test.ts` — unit tests for the selection model.
- `ui/src/components/RunPlanEditor.tsx` — the existing plan editor, save-only, embedded in the dialog.
- `ui/src/components/RunPlanEditor.test.tsx` — editor tests.
- `ui/src/components/LaunchSettingsDialog.tsx` — Plan/Manual command dialog; no Start button.
- `ui/src/components/LaunchSettingsDialog.test.tsx` — dialog, dirty-close and tab tests.
- `ui/src/components/StartForm.test.tsx` — compact launcher tests.

Modified files:

- `crates/launch/src/detect.rs`, `crates/launch/tests/detect.rs` — production-only build prep.
- `ui/src/components/StartForm.tsx` — project chooser + launch card + one Start.
- `ui/src/App.tsx` — launch state/selection/orchestration, auto-open project, dialog wiring, command palette.
- `ui/src/App.test.tsx` — helper updates, one-click tests and removal of obsolete two-step tests.
- `ui/src/App.a11y.test.tsx` — updated manual flow and no launcher-stats dependency.
- `ui/src/keymap.ts`, `ui/src/components/KeymapDialog.tsx` — one start command; remove plan confirm/start commands.
- `ui/src/components/WorkspaceOnboarding.tsx` — update the “start a session” step.
- `ui/src/styles.css` — launch card and launch-settings dialog styles.
- `README.md`, new phase release/live-check notes — document the new flow and evidence.

Removed in Task 5:

- `ui/src/components/RunPlanScreen.tsx` and `ui/src/components/RunPlanScreen.test.tsx` (replaced by `RunPlanEditor`).
- The App's separate plan launch handlers and related command palette entries.

---

### Task 1: Prepare production builds only for production candidates

**Files:**
- Modify: `crates/launch/src/detect.rs`
- Modify: `crates/launch/tests/detect.rs`

**Interface:** Keep `detect_run_plans`, `RunPlan`, `PrepStep` and existing candidate ordering unchanged. Only the per-candidate `prep` list changes.

- [ ] **Step 1: Add the failing detection test.** In `crates/launch/tests/detect.rs`, add a test with an inline package containing `dev`, `start`, `build`, no lockfile, `has_node_modules: false`, `has_dist: false`. Find the candidate whose package-script node ends in `dev` and the one ending in `start`; assert:
  - the dev candidate has an install step (`npm install`) and no `npm run build`;
  - the start candidate has both `npm install` and `npm run build`;
  - candidate titles still identify the script.
- [ ] **Step 2: Run the focused test.** Run:
  `cargo test -p engine-launch --test detect detect_dev_candidate_skips_build_prep_but_production_start_keeps_it`
  Confirm it fails because the dev candidate still includes the build prep.
- [ ] **Step 3: Move the build prep into the candidate loop.** In `package_plans`, keep the dependency-install step in the shared `prep` vector. Remove the eager `wants_build` push. Inside the `["dev", "start", "serve"]` loop, clone `prep` and append the build step only when `script != "dev"`, a `build` script exists and `!input.has_dist`. Keep the existing labels and `RunCommand` values.
- [ ] **Step 4: Run the focused and existing detection tests.** Run:
  `cargo test -p engine-launch --test detect`
  All existing start/Compose/Makefile/README expectations must remain green.
- [ ] **Step 5: Validate formatting/lints for the crate.** Run:
  `cargo fmt --all -- --check`
  `cargo clippy -p engine-launch --all-targets -- -D warnings`
- [ ] **Step 6: Commit.**
  `git add crates/launch/src/detect.rs crates/launch/tests/detect.rs && git commit -m "fix(launch): keep production build prep out of dev candidates"`

---

### Task 2: Add the launch selection model

**Files:**
- Create: `ui/src/launch.ts`
- Create: `ui/src/launch.test.ts`

**Interfaces:**

```ts
export type LaunchMode = 'plan' | 'manual'
export type LaunchSource = 'saved' | 'detected' | 'manual'

export type LaunchChoice = {
  mode: LaunchMode
  source: LaunchSource | null
  plan: RunPlan | null
  title: string | null
  command: string | null
  port: number | null
  changed: boolean
  hasSaved: boolean
  hasDetected: boolean
  startEnabled: boolean
}

export type LaunchChoiceInput = {
  view: RunPlanView | null
  mode: LaunchMode
  preferDetected: boolean
  program: string
  args: string
  port: string
}

export function primaryCommand(plan: RunPlan): string | null
export function primaryPort(plan: RunPlan): number | null
export function selectLaunch(input: LaunchChoiceInput): LaunchChoice
```

**Selection rules:**
- Plan mode with a saved plan and `preferDetected: false` selects the saved plan and keeps `changed` from the view.
- Plan mode selects the first detected candidate when there is no saved plan, or when `preferDetected` is true and the candidate exists.
- The first candidate is used; no re-ranking is added here.
- Manual mode always reports `source: 'manual'`; it uses `parseArgs`/`formatArgs` for the command and only enables Start for a non-empty program and an integer port 1–65535.
- No plan/source returns a null plan/source and `startEnabled: false`, so the UI can show the no-launch state.
- `changed` is true only for a plan source; manual selection never invents a detection change.

- [ ] **Step 1: Write the failing unit tests.** Cover:
  1. saved plan wins by default even when `changed` is true;
  2. no saved plan selects the first detected candidate;
  3. `preferDetected` selects detection while `hasSaved` remains true;
  4. no candidates/no saved plan yields no source and disabled Start;
  5. manual mode formats a quoted command, reports the port and disables Start for an empty program or invalid port;
  6. `primaryCommand` follows the preview node when it is not the first node and quotes arguments;
  7. `primaryPort` returns the preview node's preferred port and falls back to the first node.
- [ ] **Step 2: Run the focused tests to confirm the failure.** Run:
  `npm --prefix ui test -- --run src/launch.test.ts`
- [ ] **Step 3: Implement `ui/src/launch.ts`** using `parseArgs`/`formatArgs` from `ui/src/args.ts`.
  - `primaryCommand`: use the node referenced by `plan.preview?.nodeId` if present, otherwise the first node; return `formatArgs([program, ...args])` or null if there is no node.
  - `primaryPort`: find the preview node and its preview port name; fall back to the first node's first port; return `preferred` or null.
- [ ] **Step 4: Re-run the focused tests and typecheck.**
  `npm --prefix ui test -- --run src/launch.test.ts`
  `(cd ui && npm exec tsc -- -b)`
- [ ] **Step 5: Commit.**
  `git add ui/src/launch.ts ui/src/launch.test.ts && git commit -m "feat(ui): add the launch selection model"`

---

### Task 3: Extract the save-only run plan editor

**Files:**
- Create: `ui/src/components/RunPlanEditor.tsx` (adapted from `RunPlanScreen.tsx`; the old screen stays in use until Task 5)
- Create: `ui/src/components/RunPlanEditor.test.tsx`

**Interfaces:**

```ts
export type RunPlanEditorProps = {
  view: RunPlanView | null
  busy: boolean
  error: string | null
  onSave: (plan: RunPlan) => Promise<RunPlanView>
  onDirtyChange?: (dirty: boolean) => void
}
```

**Behavior:**
- Keep the plan title, node command/working directory/environment/ports/dependencies/readiness, prep editor, preview target, evidence, candidate list, `Use this plan`, `Save plan` and changed-detection diff.
- Remove `session`, `stopDisabled`, `onConfirm`, `onStart`, `onStop`, `confirmed`, `canConfirm` and all Confirm/Start plan/Stop buttons.
- After `onSave` resolves, replace the local draft from `next.saved` so saving a newly selected candidate leaves the editor populated. (The old App remount key no longer does this for the dialog.)
- Saved-plan status says `Start will confirm this plan`; an already-confirmed plan may say `Plan confirmed`. Dirty edits say `Unsaved edits. Save before pressing Start.`
- `onDirtyChange` reports edits to the dialog for its close guard.
- No-saved-plan guidance points to the manual command option in the surrounding dialog, not to fields that are not rendered there.

- [ ] **Step 1: Add the failing editor tests.** Preserve the useful RunPlanScreen cases:
  - candidate evidence and `Use this plan` calls `onSave`;
  - after a candidate save resolves with a saved view, the editor appears with that plan;
  - changed diff is shown and there is a `Start will confirm this plan` status;
  - quoted arguments round-trip through Save;
  - editable environment/ports/dependencies;
  - launch error with log tail;
  - no `Confirm`, `Start plan` or `Stop` buttons are rendered.
- [ ] **Step 2: Run the focused test.** Run:
  `npm --prefix ui test -- --run src/components/RunPlanEditor.test.tsx`
  Confirm the missing component/test fails first.
- [ ] **Step 3: Implement the editor.** Copy the existing editor pieces from `RunPlanScreen.tsx`, delete the launch actions/state and implement the draft refresh after Save and the dirty callback.
- [ ] **Step 4: Run the focused tests and typecheck.**
  `npm --prefix ui test -- --run src/components/RunPlanEditor.test.tsx`
  `(cd ui && npm exec tsc -- -b)`
- [ ] **Step 5: Commit.**
  `git add ui/src/components/RunPlanEditor.tsx ui/src/components/RunPlanEditor.test.tsx && git commit -m "refactor(ui): add a save-only run plan editor"`

---

### Task 4: Add the Customize launch dialog

**Files:**
- Create: `ui/src/components/LaunchSettingsDialog.tsx`
- Create: `ui/src/components/LaunchSettingsDialog.test.tsx`

**Interfaces:**

```ts
export type LaunchSettingsDialogProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
  mode: LaunchMode
  onModeChange: (mode: LaunchMode) => void
  view: RunPlanView | null
  busy: boolean
  error: string | null
  onSave: (plan: RunPlan) => Promise<RunPlanView>
  program: string
  args: string
  port: string
  onProgramChange: (value: string) => void
  onArgsChange: (value: string) => void
  onPortChange: (value: string) => void
}
```

**Behavior:**
- Base UI `Dialog` with focus return, `Customize launch` title, backdrop and close action.
- A two-tab accessible tablist: `Plan` and `Manual command`. Only the active tabpanel is mounted.
- Plan tab contains `RunPlanEditor`; Manual tab contains controlled Program, Arguments and Port fields and a note that the main Start uses this command while the dialog is on that tab.
- No Start, Confirm or Stop button inside the dialog. Footer `Done` closes it.
- Track plan dirty state from `RunPlanEditor`. Closing with dirty plan edits asks `window.confirm`; declining keeps the dialog open. Switching from the dirty Plan tab to Manual also confirms before discarding the draft.
- The dialog resets dirty tracking when it opens and when it closes.
- Use the existing `useDialogFocusReturn`, `Dialog.Portal`, `Dialog.Backdrop`, `Dialog.Popup`, and `Button` patterns from `PreviewFocusDialog`/`DataDialog`.

- [ ] **Step 1: Write the failing dialog tests.** Cover:
  - open dialog with a plan view shows the editor and no launch action buttons;
  - `Manual command` tab shows controlled Program/Arguments/Port fields and calls `onModeChange`;
  - dirty plan edit + `Done` + declined confirm keeps the dialog open and does not call `onOpenChange`;
  - dirty plan edit + `Done` + accepted confirm closes;
  - switching from a dirty Plan tab to Manual asks before discarding;
  - closing via the dialog close control follows the same guard.
- [ ] **Step 2: Run the focused test.** Run:
  `npm --prefix ui test -- --run src/components/LaunchSettingsDialog.test.tsx`
- [ ] **Step 3: Implement the dialog.** Use the tabpanel-scoped fields so tests and assistive technology can distinguish plan fields from manual fields. Keep the dialog free of any launch action.
- [ ] **Step 4: Run the focused tests and typecheck.**
  `npm --prefix ui test -- --run src/components/LaunchSettingsDialog.test.tsx`
  `(cd ui && npm exec tsc -- -b)`
- [ ] **Step 5: Commit.**
  `git add ui/src/components/LaunchSettingsDialog.tsx ui/src/components/LaunchSettingsDialog.test.tsx && git commit -m "feat(ui): add the customize launch dialog"`

---

### Task 5: Switch the App to one-click launch

This is the switchover task: the compact launcher, one-click orchestration, dialog, hidden pre-session panels, command palette and removal of the old plan screen must land together so the product never exposes two Starts.

**Files:**
- Modify: `ui/src/components/StartForm.tsx`
- Modify: `ui/src/App.tsx`
- Create: `ui/src/components/StartForm.test.tsx`
- Modify: `ui/src/App.test.tsx`, `ui/src/App.a11y.test.tsx`
- Modify: `ui/src/keymap.ts`, `ui/src/components/KeymapDialog.tsx`
- Modify: `ui/src/components/IndexDialog.tsx`, `ui/src/components/IndexDialog.test.tsx`
- Modify: `ui/src/components/WorkspaceOnboarding.tsx`
- Modify: `ui/src/styles.css`
- Delete: `ui/src/components/RunPlanScreen.tsx`, `ui/src/components/RunPlanScreen.test.tsx`

**StartForm interface:**

```ts
export type StartFormProps = {
  projectPath: string
  summary: ProjectSummary | null
  launch: LaunchChoice
  launchLoading: boolean
  sessionActive: boolean
  busy: boolean
  busyAction: StartFormBusyAction
  stopDisabled?: boolean
  error: string | null
  onProjectPathChange: (value: string) => void
  onChooseProjectFolder: () => void
  onOpenProject: () => void
  onStart: () => void
  onStop: () => void
  onCustomize: () => void
  onSetUpLaunch: () => void
  onUseDetected: () => void
  onUseSaved: () => void
  onCollapse?: () => void
  collapseDisabled?: boolean
}
```

**StartForm behavior:**
- Remove manual Program/Arguments/Port fields and their props.
- Keep the project path input, `Choose project` folder action and typed-path submit. Selecting a folder is handled by the App and opens the project; there is no separate `Start project` button.
- On form submit: empty path invokes the folder chooser; a changed non-empty path opens it; the current project path is a no-op.
- Remove the project statistics row. Show the launch card only when a project is open.
- Launch card states:
  - `launchLoading`: `Detecting launch…`; no launch action.
  - saved/detected plan: source label, plan title, command, port and `Customize launch`.
  - changed detection with saved selected: show the saved command plus `Use detected launch`.
  - using detected with a saved plan: show `Use saved launch`.
  - no plan: `No runnable commands detected.` plus `Set up launch`.
  - manual: `Manual command`, the formatted command or `No manual command is set.`, and `Customize launch`.
- One primary action: `Start` when no session; `Stop` when a session is active. Start is disabled while loading, busy, no project, or `launch.startEnabled` is false.
- Keep the error alert and collapse control.
- Add `data-testid` only if a test cannot find a semantically labelled element; prefer roles/labels.

**App state and behavior:**
- Add state: `launchMode: LaunchMode` (default `plan`), `preferDetectedLaunch` (default false), `launchSettingsOpen` (default false).
- Compute `launch = selectLaunch({ view: runPlanView, mode: launchMode, preferDetected: preferDetectedLaunch, program, args, port })`.
- Compute `launchLoading = summary !== null && runPlanView === null && runPlanError === null` and pass `commandError ?? (runPlanView === null ? runPlanError : null)` as launcher error.
- Factor project opening into `openProjectAt(path)`; `handleOpenProject` uses the typed path and `handleChooseProjectFolder` opens the selected folder immediately. Both retain operation/session/unsaved guards. Reset launch mode, preference and the dialog when a project opens.
- Add `openLaunchSettings(mode?: LaunchMode)` with project/busy/session guards. The launcher's Customize uses the current mode; no-plan Set up opens manual.
- Add `handleLaunchProject`:
  - guard operation/session/project;
  - manual mode delegates to the manual-start handler;
  - plan mode rejects a missing plan;
  - when source is detected, call `saveRunPlan(launch.plan)` first;
  - call `confirmRunPlan()` and then `startPlan()`;
  - apply the returned session, set the pane, clear/refresh run plan and capabilities, close the dialog and clear `preferDetectedLaunch` after a successful detected launch;
  - on failures set command error, refresh the run plan and do not claim a running session;
  - no silent retry with a different detection after a backend rejection.
- Rename the manual start handler to `handleManualStart`; it remains the validation/manual execution path and refreshes the run plan.
- Render the StartForm with the new props. Remove the Run plan panel from the rail and render SessionPanel and the App pane only when `session !== null`.
- Render `LaunchSettingsDialog` with the App's mode, view, busy/error, save handler and manual field state.
- Remove `handleConfirmPlan`/`handleStartPlan`, the `confirm` busy state, and the now-unused `RunPlanScreen` import. Keep `handleSavePlan` for the dialog.
- Do not pass manual fields to StartForm.

**Command palette/keymap:**
- Replace the manual-start command with a `Start the project` command that uses `handleLaunchProject` and the existing `session.start` shortcut. Its disabled condition must include no project, no Start, busy and active session.
- Remove the per-candidate `Use detected plan` commands, `Confirm the detected plan` and `Start the confirmed plan`.
- Add `Customize launch` via `openLaunchSettings`.
- Remove `plan.confirm`/`plan.start` from `STANDARD_KEYMAP` labels, `COMMAND_LABELS`, and the `KeymapDialog` order. Keep `session.start` with the label `Start the project`.
- The project chooser command uses the new immediate-open behavior.

**Statistics relocation:**
- The launcher no longer renders project file/UCM/edge counts. Add those three totals to the Index dialog's report summary using the existing `IndexReport`/`IndexStatus` fields, and cover them in `IndexDialog.test.tsx`. This keeps the totals available after they leave Local Control.

**Onboarding and CSS:**
- Update the onboarding session step to say the detected launch starts with Start and can be customized, rather than confirming a plan or starting manually first. Keep the existing Elucid lead phrase used by the brand test.
- Add launch-card and launch-settings-dialog styles using existing tokens and the existing dialog/backdrop classes. The dialog needs a bounded height with internal scrolling; the tab list and manual fields must be operable by keyboard.

**Tests to add/update:**
- `StartForm.test.tsx`: no Program/Arguments/Port in the default launcher; one Start; saved plan summary; changed-detection Use detected callback; no-plan Set up launch; manual summary; loading disables Start; Stop appears only with a session.
- App one-click tests:
  - detected plan: one Start calls save → confirm → start in order and shows preview;
  - saved plan: one Start calls confirm → start, never save;
  - saved + changed detection: shows saved command and `Use detected launch`; after that, Start saves the detected candidate;
  - project open does not call any start API until Start is pressed;
  - backend rejection shows an error and does not set a session;
  - manual mode through Customize launch uses `start_manual`.
- Project tests: selecting a folder calls `openProject` immediately; typed path opens on Enter; cancelled folder selection and unsaved-buffer/session guards remain.
- Command-palette test: `Start the project` performs the same one-click path and `Customize launch` opens the dialog; no plan confirm/start commands remain.
- `IndexDialog.test.tsx`: the report summary shows the file, UCM node and UCM edge totals.
- Update `App.test.tsx` helper usage:
  - replace `Start project` clicks with a typed-path Enter helper;
  - rename `Open project` folder-button expectations to `Choose project`;
  - make `fillManualSession` open either `Set up launch` (no-plan state) or `Customize launch`, select Manual, fill, and click Done;
  - remove pre-helper waits for `Start` to be enabled: a project with no plan intentionally has Start disabled until manual mode is supplied; wait for the project-open API or launch card instead;
  - move project-stat assertions to the Index dialog/status (the launcher no longer shows file/UCM/edge counts) while retaining index polling coverage;
  - remove the old two-step plan-start and palette-plan tests;
  - update the clean-first-run test to assert no manual fields until Customize launch.
- Update `App.a11y.test.tsx` to use a real empty run-plan view mock (not `null`) so the launcher is not stuck loading, use the typed-path flow, open Customize for manual entry, and add/adjust the project-open and manual-session axe checks. The package's 42 test files/271-test baseline must not shrink in coverage.
- Delete the old `RunPlanScreen.test.tsx` only after the replacement `RunPlanEditor.test.tsx` cases are in place.

- [ ] **Step 1: Add the new StartForm and App launch tests first.** Run them to establish the failing baseline. Some will fail to compile until the new prop shape exists; that is expected for this switchover. Do not delete old coverage yet.
- [ ] **Step 2: Refactor `StartForm.tsx`** to the interface/behavior above. Keep its existing collapse, error and busy conventions.
- [ ] **Step 3: Refactor `App.tsx`** to compute launch state, auto-open selected folders, orchestrate Start, render the dialog and hide pre-session session/preview panels.
- [ ] **Step 4: Update the command palette and keymap entries.** Remove old plan commands/handlers and make `session.start` use the one-click handler.
- [ ] **Step 5: Update the onboarding step and add CSS.**
- [ ] **Step 6: Replace the old plan components in the App.** The App imports only `LaunchSettingsDialog`; that dialog imports `RunPlanEditor`. Delete `RunPlanScreen.tsx` and its test, and ensure no `Use this plan`/`Start plan`/`Confirm` from the old rail remains.
- [ ] **Step 7: Update all App and accessibility tests** using the helper changes and added scenarios above. Run:
  `npm --prefix ui test -- --run src/components/StartForm.test.tsx src/App.test.tsx src/App.a11y.test.tsx`
- [ ] **Step 8: Run focused component tests and typecheck/lint.**
  `npm --prefix ui test -- --run src/launch.test.ts src/components/RunPlanEditor.test.tsx src/components/LaunchSettingsDialog.test.tsx src/components/StartForm.test.tsx`
  `(cd ui && npm exec tsc -- -b)`
  `npm --prefix ui run lint`
- [ ] **Step 9: Commit.**
  `git add ...` (all files listed for this task) and commit with `feat(ui): start projects with one action`.

---

### Task 6: Verify, document and package the phase

**Files:**
- Modify: `README.md` launch/preview instructions and status notes for the new flow.
- Add: `docs/release/2026-12-21-one-click-launcher.md` (build evidence, gates, artifacts, limitations).
- Add live-check notes if needed in `docs/research/`.
- No new dependency is expected; verify SBOM/notices are unchanged or refresh them if the final diff introduces one.

- [ ] **Step 1: Run the complete code gates.**
  `cargo fmt --all -- --check`
  `cargo test --workspace`
  `cargo clippy --workspace --all-targets -- -D warnings`
  `npm --prefix ui run build`
  `npm --prefix ui test -- --run`
  `npm --prefix ui run lint`
  Record the exact test-file/test counts and any pre-existing warnings.
- [ ] **Step 2: Run the live launch check.** Use a copy of the user's Next.js project and isolated Engine data; choose the project, confirm the detected dev command has no production build prep, press Start, wait for the preview readiness target and confirm no manual fields/Run plan panel were needed. Do not modify the live project or live data.
- [ ] **Step 3: Package the phase with the repository's documented Linux packaging procedure.** The prior temporary packaging wrapper/rootfs may need recreation after disk cleanup; do not present a dev build as a package. The package identity remains Engine and the package version remains `0.1.0`. Record artifact paths, hashes, embedded notices/SBOM checks and any clean-install evidence actually obtained.
- [ ] **Step 4: Update documentation.**
  - README: replace the two-step Run plan/manual start instructions with `Choose project → Start` and `Customize launch`; describe that session and preview panels appear after a start.
  - New release record: links to the spec/plan, gates, live check, package, and any remaining external limits.
  - Keep the Elucid program/spec/decomposition links current.
- [ ] **Step 5: Commit documentation/evidence.**
  `git add ... && git commit -m "docs: record the one-click launcher verification"`
- [ ] **Step 6: Report the result.** State what passed, what package/clean-install evidence exists, and any external items that remain. Do not mark the whole Elucid program complete; this plan covers only phase 1.

## Self-Review

- Spec coverage: single Start, auto-open selected project, saved-plan default and explicit detection switch, advanced/manual dialog, hidden pre-session panels, detection dev build fix, command palette cleanup, tests, live check and package are all assigned.
- Failure modes in Review Focus are addressed by the selection model, one-click handler, per-candidate prep change, test-migration instructions and layout/a11y checks.
- Interfaces are named and no new dependencies/backend commands are required. The existing backend confirmation contract remains authoritative.
- The plan intentionally leaves the final execution method (subagent-driven vs native) for the user to choose; it does not start implementation.
