# Elucid design audit + topbar direction

2026-12-23 · review of `ui/src` at `3c7fc19`; source crop, `docs/research/screenshots/2026-12-23-*` and terminal shots. The topbar and matching statusbar direction is implemented in this pass; the broader items remain follow-ups.

**Final status (Revision 5, 2026-12-23):** The design pass is implemented in `57e46f5`/`5aaa20a`; final reviews A and C accepted `d5169ba`; final review B accepted `4e54f35`; final review D accepted the final package (`9b67661`)/code (`4e54f35`) and final 2B sign-off is recorded. This audit is historical input; the package remains `9b67661`, unsigned and not published. The remaining audit items are accepted carries; phases 3–9 and phase 10 remain pending.

## 1. Direction — an instrument strip, not a pill kit

Elucid is a local, AI-native developer instrument. Its chrome should feel like the bezel of a precise tool: graphite/light metal surface, tight typography, one lime signal lamp, and controls that appear when touched. The current topbar instead gives every item the same rounded, bordered, capitalised pill. That is the generic SaaS default and the main reason it feels assembled rather than designed.

Four rules drive the redesign:

1. **Context earns ink; utilities earn icons.** Project and session are the job; AI/API/theme/Data/Commands are instruments around it. Search is the one command surface.
2. **One signal.** Lime means *live*, *identity*, *focus/selection* or *AI consent* — never “this is a healthy pill”. Healthy secondary status is neutral ink.
3. **Structure by rhythm, not boxes.** Grouping comes from 12px gaps and one hairline divider, not a border/background per control. Chrome should be felt, not counted. ([Linear’s refresh](https://linear.app/now/behind-the-latest-design-refresh) makes the same argument for nav, icons, and softer dividers.)
4. **A control is quiet at rest and confirms itself on interaction.** Icon buttons are transparent at rest and gain a surface on hover/focus, following the VS Code command-center direction ([VS Code #321948](https://github.com/microsoft/vscode/pull/321948)). Elucid keeps its own Geist/Geist Mono and lime identity rather than copying any one product.

**Changed versus the generic default:**

| Axis | Direction | Why, specifically for Elucid |
| --- | --- | --- |
| Colour | Keep cool graphite (`#07090d` … `#0d121a`), white/neutral light theme, lime `#c7f56b` / `#4f7d00`; add semantic chrome tokens only. | Preserve identity. Lime is currently spent on search pills, live dot, index-ready pill and focus rings at once. |
| Type | Geist for labels; Geist Mono only for paths, values, code and keycaps. Chrome labels 11–12px, title 14px, no tracked-out uppercase except the terminal mode. | `0.58rem` uppercase mono at `0.16em` tracking is the current default tic and hurts legibility. |
| Layout | 48px header, 24px statusbar, 12px grouping rhythm; brand → project → session → one flexing command bar → tool cluster → status glyphs. | The app already has the OS titlebar; 58px in-app chrome wastes vertical space. Context should survive narrow widths. |
| Radii | 4px keycaps, 6px compact controls, 8px command field, 10px cards, 12px overlays; 999px only for dots. | 231 radius declarations and pill triggers flatten hierarchy. |
| Borders | One bottom hairline on the strip; 1px only on fields/overlays. | Pills currently paint a border around every equal action. |
| Icons | Lucide at 16px, 1.75 stroke for topbar; 14px in panes; no tinted square behind every icon; no hover rotation/lift. | Linear’s refresh reduces icon treatments; instrument buttons should be calm under the pointer. |
| Motion | 120–160ms colour/underline transitions only. No springy icon pop, brand tilt, or panel-wide entrance. | The current spring motion makes a serious tool feel playful; keep reduced-motion behaviour. |
| Status | Capabilities and index are read-only readouts, not buttons competing with actions; detail stays on disclosure/dialog. | Their current bordered green pills look actionable and equal to AI/API. |

Spend the one bold move on the **lime dot + waypoint brand** and the **command bar**; everything else is quiet.

## 2. Topbar specification

### Order, grouping, and wireframe

DOM order stays exactly as today for tab order: brand (non-interactive), project, session, Search, AI, API (only with project), theme, Data, Commands, Capabilities, Index. The visual grouping is:

```
≥1440px  (48px high; 16px inset; 12px groups; one divider after brand)
┌──────────────────────────────────────────────────────────────────────────────────────────────────────────────┐
│ ◈ Elucid 0.1 │ ▸ t10-vitest  /home/elam/t10/…  ● Session live  [⌕ Search project          Ctrl K]  ✦  { }  ☾  ▤  ⌘  ◇ launch detected  ✓ Index ready │
└──────────────────────────────────────────────────────────────────────────────────────────────────────────────┘
       identity/context                       command bar                         UI actions            quiet status

900–1023px (window minimum; project basename never disappears)
┌──────────────────────────────────────────────────────────────────────────────────────────────────────────────┐
│ ◈ Elucid │ ▸ t10-vitest  ● No session  [⌕ Search project]  ✦  { }  ☾  ▤  ⌘  ◇  ✓ │
└──────────────────────────────────────────────────────────────────────────────────────────────────────────────┘
```

At 900px the labels still visible are brand, project basename, session, and Search. Secondary actions remain icon-only with `aria-label` + `title`; Capabilities/Index become glyph-only with their full state in `aria-label`/`title`. Project path, version, parent path, keycap, status labels and capability state are removed in that priority order as space tightens. Search keeps its label and shrinks its field; it never becomes an unlabeled icon at the supported minimum.

### Exact hierarchy and weights

| Element | Treatment | Weight / role |
| --- | --- | --- |
| Brand mark | 24px Waypoints glyph, lime, in a quiet 6px tile with a subtle signal-tinted rule; no hover animation. | First recognition cue; not a button. |
| Brand name / version | Geist 14px / 620, `-0.02em`; version Geist Mono 10px / 500, `--ink-muted`, separated by 6px, no pill. | Name leads. Version is metadata and hides below 1280. |
| Project | Folder glyph 14px; basename Geist 12px / 550, `--ink-primary`; parent path Geist Mono 10.5px / 400, `--ink-muted`, one line, ellipsis. `title` retains the full root. | Basename is the first context fact; full path is available on hover. Never ellipsis away the basename. |
| Session | 6px dot + Geist 11px / 550 sentence case; live dot lime with a 3px halo, idle dot `--ink-faint`; no border, no background, no breathing animation. Keep `aria-live="polite"`. | State readout, not a button. `Session live` / `No session` text remains. |
| Search | One 32px field, 8px radius, `--chrome-field`, 16px gap from context; icon 15px; label Geist 12px / 500; keycap Geist Mono 10px / 500. Hover/focus reveals a border and stronger fill. | The only bordered command surface and the strongest action. `aria-label="Search project"`, `aria-keyshortcuts="Control+K Meta+K"` retained. |
| AI / API / theme / Data / Commands | 32×32 hit area, 6px radius, transparent at rest; 16px/1.75 icons, `--ink-muted`; hover/focus gives `--chrome-hover` and `--ink-primary`; no border, no label. | Secondary actions; tooltip via `title`, accessible name via existing `aria-label`. This is the deliberate icon-only answer: five icons read as one cluster, whereas five labeled pills read as six equal destinations. |
| Capabilities | Shield 13px + `Capabilities` 11px + state 11px, both `--ink-muted`; no border/background. Details stay in the `<details>` popover. If `<details>` opens, only the glyph/state changes to focus colour. Error uses `--ink-danger`. | A readout. Keep `Capabilities` and state strings for the existing tests and add an explicit summary label so hiding words never changes the accessible name. |
| Index | 13px state glyph + label 11px, no border/background; ready check uses neutral/`--ink-success` not a lime fill. Running shows progress text. | A readout/button. `aria-label` must equal the current trigger label (`Index ready`, `Indexing · …`, `Index error`). |
| Dividers | 1px × 18px, `--chrome-divider`: brand/context and actions/status only. | Two rules, not ten. |

All topbar text is sentence case. Folder, shield and check glyphs are decorative (`aria-hidden`) and never substitute for the accessible label.

### Themes and tokens

Add chrome tokens next to the existing theme variables (no new palette):

- Dark: `--chrome-bg: #080b10`, field `#ffffff08`, hover `#ffffff0d`, divider `rgba(255,255,255,.075)`, key `#00000038`.
- Light: `--chrome-bg: #e9eef5`, field `rgba(255,255,255,.7)`, hover `rgba(18,24,34,.055)`, divider `rgba(18,24,34,.10)`, key `rgba(18,24,34,.05)`.
- Contrast: `--chrome-bg: #000`, field `#141414`, hover `#1e1e1e`, divider `rgba(255,255,255,.4)`, key `#101010`; focus remains `--ring` yellow.
- Status colour always comes from existing `--signal`, `--ink-success`, `--ink-danger`, `--ink-muted`, `--ink-primary`; no raw lime/blue/red in chrome rules.

Light and contrast currently patch the topbar with hardcoded overrides at the bottom of `styles.css`; these should disappear in favour of the tokens. The topbar must not depend on hover for operability: all controls are real buttons/`summary`; tooltips supplement, not replace, names.

### Responsive contract down to the 900px minimum

- **≥1440:** full context, version, parent path, both status labels, keycap.
- **1280–1439:** hide the project parent path; keep version, project basename, session, search label + keycap, both status labels.
- **1100–1279:** hide brand version and search keycap; keep search label and project basename.
- **1024–1099:** hide the `Capabilities` word (show shield + state); keep index label and search label.
- **900–1023:** status chips become glyph-only; search field flexes down to ~150px; project basename clamps to ~11ch; project parent/version/keycap/status words are hidden. No horizontal scroll or overlap. Under 900 (outside the Tauri minimum) the same rules degrade safely.
- The capability popover gets `max-height: min(70vh, 520px); overflow-y: auto` so long reasons cannot run off the 600px-minimum window. Details and the index report dialog remain unchanged functionally.

### Keyboard, focus, accessible-name contract

- Preserve the exact button names: `Search project`, `AI explanations and settings`, `Open the API workspace`, `Cycle theme (current: …)`, `Open data and diagnostics`, `Open command palette`, `Index ready` (and its state variants), plus `Capabilities …`, `Capabilities loading`, `Capabilities unavailable`.
- Preserve `aria-keyshortcuts` on Search and Commands; keep theme title `Theme: … · click to cycle`; keep project title = full root.
- Disabled Index remains a disabled button; project-absent hides API and disables Index as today. `Capabilities loading/unavailable` stay `role="status"`; session stays `aria-live="polite"`.
- Focus is always a 2px `--ring` outline with 2px offset (not a hardcoded lime). It must be visible in all three themes and on mouse-open details as well as keyboard. Do not use `:focus { outline: none }`.
- Tooltips: use the existing native `title` (zero dependency). Do not use hover-only pseudo-tooltips for the only label.
- Reduced motion: only colour/opacity transitions; the current spring/rotate/lift and breathing dot are removed. The existing global reduced-motion rule stays.

### Statusbar (matching)

Use the same chrome tokens and a 24px strip. Left: mode as bare mono uppercase with a 4px square mark (no bordered pill), then the project path in mono 10px. Right: `? Help`, `Mod+K Search`, `Mod+P Quick open`, `Space a AI` in Geist 10px with unboxed 9px keycaps. Drop the duplicate session and theme labels (both remain in the topbar, theme still named in its accessible label/title). Hairline top, no shadow, same hover/focus language. Keep `aria-label="Status bar"` and all existing keyboard behaviour.

### Implementation shape

- `App.tsx`: `.topbar-identity` (brand + divider + project + session), direct `.command-bar`, `.topbar-actions` (five `.topbar-action` buttons + divider + `.topbar-status` containing `CapabilityBadge` and `IndexDialog`); `.statusbar-mode-path` and `.statusbar-hints`. Use grid `auto minmax(0,1fr) auto`, not flex ordering, so DOM/tab order stays correct.
- Add a small pure `projectPathParts()` helper for basename/parent; no new dependency. Keep `title` on full path.
- `CapabilityBadge.tsx`: wrap “Capabilities” in its own span, add a visually hidden/accessible summary label, add `ChevronDown` (existing lucide) if it improves disclosure; retain every detail string. `IndexDialog.tsx`: add `aria-label={triggerLabel}` and wrap label for responsive hiding; keep `id="index-trigger"` (App command map uses it).
- CSS: replace, don’t stack, the old `.topbar`, `.search-trigger`, `.session-pill`, `.capability-badge`, `.index-trigger` and media blocks; update theme overrides. No new packages.

Checks the implementer must run: `npm test -- --run` (or the repo’s full UI test command), `npx tsc -b`, `npm run lint`, `npm run build`; inspect all four 2026-12-23 Test Explorer screenshots plus terminal at 1440 and 900; verify keyboard tab order, focus ring, hover/tooltips, dark/light/contrast, reduced motion. Tests that pin names/roles (`App.test.tsx`, `App.a11y.test.tsx`, `CapabilityBadge.test.tsx`, `IndexDialog.test.tsx`) should pass without selector edits; any intentional text edit must be documented. Add a design-regression test for exact topbar control names/order and accessible status labels if practical.

## 3. Prioritized audit of other opportunities

| # | Area / current issue | Recommendation | Priority / risk / effort |
| --- | --- | --- | --- |
| 1 | **Typography floor.** Chrome repeatedly uses `0.58rem` (~9.3px) uppercase mono at 0.16em (`pane-kicker`, `section-kicker`, labels); code tabs are 9.6px capitals. | Raise chrome labels to 11px, UI text to 12–13px, body 13px; Geist for labels, mono for paths/code/keycaps; remove tracked uppercase except terminal mode and short numeric badges. Keep hierarchy through colour/weight, not micro-caps. | P0 · CSS-only, broad visual diff; no behaviour tests. M. |
| 2 | **Radii and theme depth.** 231 radius declarations; 999px triggers next to 6/12/16px cards. Light theme leans on flat white plus late override shims (`styles.css:6890`, `7307`). | Establish 4/6/8/10/12 radius roles; use chrome/surface tokens in all themes. Light: cool grey chassis, white work surfaces, 1px hairline, elevation only for overlays. Delete one-off light overrides after tokens land. | P0 · CSS-only; watch axe contrast. M. |
| 3 | **Left rail / project form.** The same root appears in topbar, project input, launch card and statusbar; a 40px filled Start button and 38px input sit inside nested bordered cards with a lime focus glow. | Make the rail one continuous instrument: project basename as the section anchor, path as editable value, launch plan as an inset group (no card-in-card), Start as the single filled action and Choose project as a quiet inline action. Keep labels/roles. | P1 · markup/tests for StartForm; medium visual churn. M. |
| 4 | **Pane headers + code tabs.** Three equally loud kicker/title panes, then Code/Structure/Editor/Agent/API in uppercase mono with lime active text + lime underline + lime icon. | Let the working pane lead: 42px headers, single ink title, remove/demote kickers; tabs sentence case 12px with neutral active label and only the 2px lime underline as signal. Editor sub-tabs follow the same rule. | P0 · CSS plus minor class cleanup; tests pin labels not styles. S. |
| 5 | **Empty states.** Story/source “No actions yet”, “No source selected”, “No file open” are centered icon tiles + generic copy, repeating a badge-kit look. | Use a quiet left-aligned cue (reticle glyph, not a rounded square), one concrete next step, and a keyboard hint where it exists. Keep copy and required roles; no new flows. | P1 · visual-only; screenshot and empty-state tests. S. |
| 6 | **Tests view toolbar.** Run All (solid 28px pill), circular icon buttons, a green Test Results toggle, selects, filter labels, warning line and selection strip all compete at once. | Make the toolbar one flat row: title + count, then Run All as the only filled 28px control, secondary actions as quiet icon buttons; group filters under a single label row; let warnings occupy a quieter line. No interaction changes. | P1 · `TestExplorer` tests pin names; CSS/markup only. M. |
| 7 | **Agent approval.** The approval card is the correct focal point, but the toolbar stacks session select, New/delete, Ask-Plan-Build, provider, Configure links, web/voice rows before it; metadata inside the card is dense nested type. | Flatten the toolbar into one row (session menu + mode segment + provider chip), move secondary setup links into a single muted utility line, and set an 11px metadata floor inside approvals with stronger grouping of command/cwd/expiry. Keep Approve as the only filled action. | P1 · `AgentPanel` tests and approval fixtures; risk of overflow; medium. M. |
| 8 | **Dialogs + motion.** Index providers use a lime gradient angle and gradient cards; palette/search/AI surfaces use three different radii/elevations. Brand hover tilts, icons lift/scale, active tabs pop, live dot breathes. | One overlay language: 12px radius, 1px border, one shadow token, header with title + icon close; remove decorative gradient angles. Keep one orchestrated entrance for overlays only; replace spring/tilt/lift with 120–160ms fades/underlines. Keep reduced-motion. | P2 · CSS-only; motion tests/axe and screenshot review. S–M. |

Top 5 follow-ups, in order: **typography floor, left rail, pane headers/code tabs, empty states, Tests toolbar.** They are high-leverage, mostly visual, and preserve product behaviour.

## Evidence and references

- Baseline implementation (`3c7fc19`, before this pass): `ui/src/App.tsx:1750–1863` (topbar), `App.tsx:2176–2198` (statusbar), `ui/src/styles.css:217`, `1475–1590`, `4750–4789`, `5372–5423`, `6762–6817`; `CapabilityBadge.tsx:13–128`; `IndexDialog.tsx:332–346`.
- Screenshots: `docs/research/screenshots/2026-12-23-test-explorer-01-project-open-no-session.png`, `-02-tests-discovered.png`, `-03-run-all-results.png`, `-11-agent-approval.png`, and `-13-terminal-baseline.png`.
- [Linear: A calmer interface for a product in motion](https://linear.app/now/behind-the-latest-design-refresh) — supporting nav recedes, smaller icons, softer borders, compact tabs.
- [VS Code PR #321948](https://github.com/microsoft/vscode/pull/321948) and [design-guideline commit 24bf48a](https://github.com/microsoft/vscode/commit/24bf48ae5ef7ab98fe9ce47f4ea5a1d9f334ffde) — command center transparent at rest, hover/focus confirmation, keyboard-only focus borders.
- [Raycast manual](https://manual.raycast.com/llms-full.txt) — command-first entry point, compact mode, actions secondary to search.
- A compact-IDE design note surfaced in search (`github.com/ejmlabs/ejm-ide`,
  DESIGN.md) could not be fetched when checked (HTTP 404); its 38/37/22/32px
  compact-chrome reference points were used only as rough context, not as a
  verified citation.

## Implementation status

Topbar + statusbar implemented in `57e46f5` (`style: refine workspace chrome`). Full UI suite 632/632 passed; `tsc -b`, `vite build` and `oxlint` passed (4 pre-existing warnings in unrelated files). Static chrome previews were checked in dark/light/contrast at 1600px, at 900px, and with the capability popover open: `/home/elam/tmp/elucid-topbar-harness/{dark,light,contrast}-1600-final.png`, `dark-900-final.png`.

## Follow-up implementation: workspace surfaces (2026-12-23)

Commit `5aaa20a` (`style: refine workspace surfaces`) implements the five top non-topbar follow-ups on top of `57e46f5`:

- **Typography floor.** Removed every non-terminal `text-transform: uppercase`; all former micro-caps now use Geist 11px (labels) or 12px (section titles, group headings), with shared `--type-label-size` / `--type-label-title-size` tokens. Mono remains for paths, IDs and code metadata; uppercase remains only for terminal mode. Added `typography.test.ts` to guard the floor.
- **Left rail.** The launch plan is a flat rule-and-spacing group rather than a nested card; Choose project and Set up launch are ghost actions; Start is the only filled rail action. The statusbar now reads the project basename, keeping the full root for the editable field and title tooltip.
- **Pane headers + code tabs.** Labels are 11px Geist, titles 15px/620, pane headers tighter; Code/Structure/Editor/Agent/API tabs are 12px Geist, sentence case, with a neutral active label and only the 2px lime underline as the active signal.
- **Empty states.** Story/Source/Editor use a compact two-column left-aligned cue with a neutral 18px glyph (no tile), 14px title and 12.5px prose; path paragraphs stay mono. Copy, headings and roles are unchanged.
- **Tests toolbar.** Removed the repeated Workspace kicker; Run All is the only filled control; Rerun/Stop/Refresh/Test Results/All tests/Clear filters are ghost, Run Selected outline. Filters use one compact grid with hidden labels (accessible names retained); a container query stacks the selects below 250px. The selection strip moved into the same top block with a quiet left rule. No interaction changes.

Validation: 59 test files / 635 tests passed; `tsc -b`, `vite build`, `oxlint` pass (0 errors, 4 pre-existing warnings in `LanguageServersPanel`, `StructurePane`, `AiSheet`). Static previews after the pass: `/home/elam/tmp/elucid-topbar-harness/workspace-dark-1600-final.png`, `workspace-light-1600-final.png`, `tests-dark-280-final.png`, `tests-dark-240-final.png`.

Remaining from the audit: Agent approval density, dialog surfaces and decorative gradients, global radii/light-depth consolidation, and motion simplification (including the remaining spring/panel-entry effects).
