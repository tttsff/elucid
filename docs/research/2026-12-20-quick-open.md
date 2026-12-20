# Quick Open and editor focus

**Date:** 2026-12-20  
**Worktree:** `/home/elam/Developer/engine/.worktrees/engine-0.1`  
**Branch:** `build/engine-0.1`  
**Status:** implemented, tested and live-checked on the host debug build. The
final package's clean-install check is recorded in the
[final branch build note](../release/2026-12-20-engine-0.1-final-build.md).

## Why this increment

The [harness/editor gap research](2026-12-20-harness-editor-research.md) ranked
**Quick Open (Mod+P fuzzy path)** as a high-value, low-risk table-stakes editor
feature. Engine already had the project index, UCM structure and the native
file editor, but no way to jump from keyboard to a file by path.

This increment implements path Quick Open. Go-to-line, go-to-symbol, recent
files and a file-creation affordance remain future work.

## Implementation

- `Mod+P` (or the command palette entry **Quick Open files**) opens a Base UI
  dialog with an autofocused file search input.
- Files come from `getIndexReport` and are filtered to the same editable set as
  the editor Explorer; excluded/catalogued files never appear.
- Matching is case-insensitive, whitespace-tokenized and supports direct
  substrings plus subsequence matching. Results prefer the basename/path match
  ordering and are capped at 60.
- Arrow keys move the active row; Enter opens the selected file; and Escape or
  the close button dismisses the dialog.
- Loading, index errors, no-project and no-match states are explicit.
- The shortcut also appears in the command palette, the remappable keymap and
  the status bar.
- Selecting a file sets the Editor tab active, expands Source & Editing if
  needed, opens the file with the language from the index, and focuses the
  CodeMirror view. The focus is a one-shot request, so later tab switches do not
  steal focus.

The component lives in [QuickOpen.tsx](../../ui/src/components/QuickOpen.tsx).
The editor accepts a one-shot `openRequest` and forwards a focus token to
CodeMirror from [EditorPane.tsx](../../ui/src/components/EditorPane.tsx) and
[CodeEditor.tsx](../../ui/src/components/CodeEditor.tsx).

## Tests

- `QuickOpen.test.tsx`: 5 tests covering filtering/opening, arrow navigation,
  no matches, index errors and no-project behavior.
- `EditorPane.test.tsx`: external open request and reading the right file.
- `App.test.tsx`: real Mod+P key event opens Quick Open, Enter opens
  `src/app.ts` in the Editor and the dialog closes; also covers the API dirty
  guard.
- `keymap.test.ts`: verifies the Mod+P binding and the existing conflict check.

The full UI gate passes 41 files / 268 tests, TypeScript project build with zero
errors and oxlint with zero errors (four pre-existing warnings).

## Live check

The final debug desktop build was launched on display `:98` with the same API
live-check project. After opening the project:

1. `Ctrl+P` opened the Quick Open dialog with the project index list.
2. Typing `app` left `app.js` as the active choice and showed the filtered results.
3. Enter opened `src/app.js` in the Editor tab, focused CodeMirror (the status
   switched to INSERT because the editor is contenteditable, not because the
   project path field retained focus) and closed the dialog.

Screenshots:

- [Quick Open](screenshots/2026-12-20-quick-open.png)
- [Filtered Quick Open](screenshots/2026-12-20-quick-open-filtered.png)
- [Opened file and focused editor](screenshots/2026-12-20-quick-open-opened.png)

## Package check

In the clean-installed final `.deb`, `Ctrl+P` listed the four indexed files,
typing `app` selected `app.js`, and Enter opened `src/app.js` with CodeMirror
focused (status `INSERT`). The screenshots and full package scope are in the
[final branch build note](../release/2026-12-20-engine-0.1-final-build.md).

## Boundaries

- Path-only fuzzy search; no content search (the Search overlay does that).
- No go-to-line or go-to-symbol yet.
- No recent-file ranking and no create-file action.
- The dialog is intentionally simple: one flat list, no grouping by folder.
