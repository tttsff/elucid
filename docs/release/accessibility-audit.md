# Engine 0.1 accessibility, layout and theme audit

Date: 2026-12-20. Environment: real Tauri release window on Hyprland 0.57.2 / Wayland with WebKitGTK 4.1, a 1.5x monitor scale, the `fixtures/web-sql` project and isolated application data. No pointer input was used for the checks below. The interface was inspected in dark, light and high-contrast themes at the default 1440×900 size, a 1265×1420 tiled size, the 900×600 minimum window and intermediate header widths (1366, 1440, 1501 and 1600).

## Result

The remaining M4 exit items are closed. Every visible Engine screen control is reachable through the command palette (`89e05e8`), the keyboard-only core flow passed, focus is trapped in modals and returns after modal close, and the populated-App/layout and both-theme reviews were completed with the findings below fixed. M4 is complete; 0.1 remains incomplete for the release-wide findings and M5 items listed in the release notes.

## Keyboard and focus

- Keyboard-only flow: open the project by typing its path, start the detected plan, open the preview, Tab into the preview iframe, activate its **Load order** button, inspect the observed Story, open and operate the command palette and every main dialog, switch between Code/Structure/Preview/Terminal, and cycle themes — all without a pointer.
- Focus-return finding: keyboard-opened dialogs and the command palette released focus to `document.body` on close. `8f14c86` adds a shared dialog focus-return hook using focus history and Base UI `finalFocus`; it is wired into the command palette, Keymap, Data, Design, Search and AI dialogs. `IndexDialog` already used a Base UI `Dialog.Trigger` and its existing focus-return test passes.
- Real-window AT-SPI checks confirmed focus returned to the **PROJECT PATH** entry after closing the command palette and the Keyboard shortcuts dialog, and focus moved into the opened dialog first.
- Focus trap: `742f272` adds a test that presses Tab six times in the command palette and verifies focus remains inside the dialog. The other modal dialogs share the same Base UI Dialog primitive; the Index dialog has its own Escape/Close focus-return test.
- Focus visibility: the shared `:focus-visible` ring, per-component focus styles, Base UI modal focus management and the palette's active-option highlight are present. The palette input row has an additional `:focus-within` accent. Focus styling was reviewed in the real window; a per-control pixel audit was not performed.

## Screen-reader smoke

`libatspi` was used to inspect WebKitGTK's accessibility tree while the real app was running (Orca is not installed in this environment, so no spoken screen-reader session was recorded).

- The application, frame, web document and Engine workspace landmark were exposed with Engine names.
- On the project-open main screen, all 18 interactive controls enumerated in the accessibility tree had accessible names; none were unnamed. Roles included buttons, entries, page tabs, combo boxes and a page-tab list, with headings and landmarks around the panes.
- The command palette was exposed as a dialog with the `Command search` entry and a `Commands` list box; its options were named. Opening it over the Keyboard shortcuts dialog kept both dialogs in the tree.
- The main dialogs exposed named dialogs and no unnamed interactive controls in the inspected states: Data & diagnostics (7), Keyboard shortcuts (26), AI explanation (13), Index report (19) and Search project (6). These counts are the interactive controls visible in each state, not the number of all accessible nodes.
- The preview iframe's **Load order** button and its surrounding document were reachable through the accessibility tree and keyboard focus; activating it populated Story evidence.

## Themes and layout

Reviewed in dark and light: first-run welcome, populated project, Story with observed actions, Code, Structure, Preview, Terminal, the live session controls, command palette, Data, Design, Keyboard shortcuts, Search, Index, AI provider settings and Capabilities. High contrast was reviewed on the shell, first-run, live session with Story/Preview and the workspace header. Populated Code had earlier dark/light screenshots; the search dialog, Data, Design, Keymap, Index and AI provider settings had prior light-theme captures and new dark-theme captures.

Findings fixed in `14106ce`:

- **Light-theme Structure and Capabilities surfaces.** `.structure-navigator`, `.structure-detail` and the capability popover used hard-coded dark backgrounds while their text used light-theme ink tokens. They now use the shared panel/background/popover tokens, with light hover and shadow overrides. The result is shown in [light Structure](screenshots/engine-0.1-light-structure.jpg) and [light Capabilities](screenshots/engine-0.1-light-capabilities.jpg).
- **Workspace header at narrow widths and in high contrast.** At the 900×600 minimum and at 1265–1501px widths the top bar overflowed or the brand badge collided with the project label; the longer “High contrast” label made the default 1440px width tight. The header now uses compact gaps below 1600px, hides the top-bar project context below 1440px, collapses button labels to icon plus tooltip/accessibility name below 1160px, hides the version badge below 980px and prevents the brand from shrinking into the context. The header was checked at 900, 1265, 1366, 1440, 1501 and 1600px; controls remained reachable through their labels, titles, tooltips or the command palette.
- **Palette focus and modal focus** are covered above. The palette input row receives a `:focus-within` accent; no text label was removed from the accessibility tree by the responsive rules (buttons retain `aria-label` and `title`).

Other layout results: dialogs and panes scroll at 900×600; the top bar remains a single row and all controls stay on-screen; the three-column workspace switches to the rail + stacked Story/Code arrangement below 1180px; the minimum window does not clip the command palette or the main dialogs. The first-run state and the minimum-size header are shown in [first-run light](screenshots/engine-0.1-first-run-light.jpg) and [minimum window](screenshots/engine-0.1-min-window.jpg).

## Automated coverage

- UI suite: 148 tests in 24 files pass, including axe-core audits of the main dialogs and first-run/project-open/live-session App states (preview iframe excluded), focus-return tests, the focus-trap test and dynamic screen-control coverage.
- `npm --prefix ui run lint`: 0 errors and the same four pre-existing React Compiler warnings; `npm --prefix ui run build` passes.
- The audit was an engineering audit, not a formal WCAG conformance test. The final whole-0.1 OCR review had already run once; the findings fixed here (focus restoration, modal focus-trap coverage, responsive header, light Structure/Capabilities surfaces) were discovered during this later audit and are not covered by that review. No second OCR review was run.

## Accepted boundaries

- Orca is not installed; the screen-reader smoke was the AT-SPI tree inspection described above, not a spoken screen-reader session.
- Text-only OS scaling was not separately exercised. The real window was tested at the 1.5x monitor scale and at the 900×600 minimum size.
- The preview is a cross-origin, sandboxed iframe. Engine's global shortcuts do not receive key events while focus is inside the previewed application; Tab moves focus back into Engine. The iframe content is external to Engine and is excluded from the axe traversal; its own accessibility is the previewed application's responsibility.
- Reduced-motion support is present as a global `prefers-reduced-motion` CSS rule; a separate OS-level reduced-motion launch was not captured.
