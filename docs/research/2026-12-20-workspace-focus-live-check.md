# Workspace focus and Story-source live-window check

Date: 2026-12-20. Scope: the editor shell work in commit `4b25105` on
`build/engine-0.1`: pane collapse, zen mode, in-app Preview focus, the unified
project onboarding, and action/step source resolution. This is a host debug
build under Xvfb, not a packaged-release check. The platform window and clean
rootfs for the earlier workspace work and the later increments are recorded in
the [final workspace live check](2026-12-20-editor-agent-final-live-check.md)
and the [final branch build notes](../release/2026-12-20-engine-0.1-final-build.md).
The final `.deb` clean-install separately exercised packaged pane collapse and
zen; the Preview-focus control remains covered by this host live check.

## Setup

- `npm --prefix ui run build` and `cargo build -p engine-desktop` from the phase
  commit; X11 debug window 1440x900 via the host Xvfb display.
- Project: `/home/elam/tmp/engine-final-check/project` with `src/app.ts`,
  `README.md` and a generated `index.html` used by the Preview check.
- The Story click check used one synthetic action inserted into the isolated
  Engine database with one action-level `source_refs` entry pointing at
  `src/app.ts` and no steps. This did not exercise a browser recorder; the
  action-level fallback and automatic selection paths were verified by the UI and
  Rust tests and then checked in the window as described below.
- The Preview check used a manual session (`python3 -m http.server 8787`) so
  the real loopback preview iframe could be expanded from the Local Control rail.

## Observed

| Step | Result |
|---|---|
| First run | The workspace showed the unified **Start with a local project** onboarding instead of empty Story/Code panes ([onboarding](screenshots/2026-12-20-focus-onboarding.png)). The native folder chooser, path field, **Open project** and **Start** remained available. |
| Project open | The Onboarding was replaced by Local Control, Observed Story and Source & Editing. Source & Editing received the flexible track; Local Control and Story kept fixed default widths. |
| Collapse Story | The Story pane closed into a 44px vertical **Observed Story** strip with a restore button; Source & Editing expanded ([collapsed Story](screenshots/2026-12-20-focus-story-collapsed.png)). |
| Collapse Source & Editing | The right pane closed into a vertical **Source & Editing** strip; the Story pane expanded, not an empty area ([collapsed Code](screenshots/2026-12-20-focus-code-collapsed.png)). |
| Zen | **Enter zen mode** hid the top bar, status bar, Local Control and Story, and gave the code workspace the full content area. Escape restored the prior layout ([zen](screenshots/2026-12-20-focus-zen.png)). |
| Preview focus | With a live manual session, the Preview header's expand control opened a large in-app dialog; the iframe filled the dialog and the rail Preview was not duplicated while open ([expanded Preview](screenshots/2026-12-20-focus-preview-expanded.png)). The close control restored the rail preview. |
| Story action source | Selecting the synthetic action opened the Code tab at `src/app.ts:1` and showed the source line, not **No source selected**. The action had no steps, so this specifically verified the action-level and empty-step fallback. A separate live action had previously shown the source flow through the Story pane; the current screenshot is [the Story/source state](screenshots/2026-12-20-focus-live-story-source.png). |
| Editor state across collapse | Automating an open, edited, unsaved Editor tab, collapsing Source & Editing and restoring it preserved the buffer; this is covered by the UI test `keeps open editor tabs mounted while Source & Editing is collapsed`. |

## Tests

- `ui`: 232 tests passed at `4b25105`; the workspace layout helper has eight
  tests, the App tests include action-level source fallback, selected-action
  re-click, pane collapse/restore, zen, and editor-state preservation.
- `npm --prefix ui run lint`, `tsc --noEmit` and `npm --prefix ui run build`
  passed. Lint retained only the four pre-existing warnings.
- The App accessibility checks passed with the new onboarding and pane controls.

## Boundaries

- This was not a rebuilt package and not a clean-install check.
- Resizable splitters were not added; collapse, the flexible remaining pane and
  zen cover the requested focus controls. Default widths are stored layout
  choices, not user-draggable widths.
- The Story live check did not run a real instrumented browser action; the
  resolver logic is covered by tests and the action fallback was exercised by the
  synthetic action.
- The Preview was exercised against a simple local HTML page; the Preview
  focus change does not alter the gateway, recorder or proxy.
