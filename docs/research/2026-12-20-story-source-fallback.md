# Story source fallback for unhydrated Next.js pages

Date: 2026-12-20. Implementation record for the source-resolution fix in
`cc85c76` and its route-precedence follow-up `48b41b4` on `build/engine-0.1`. The user reported **Unknown location** when
clicking Story steps in the Neel Consulting Next.js project.

## Reproduction and root cause

The existing evidence for about 113 actions in the installed package's data was
inspected through a copy of the Engine database and a debug build. The selected
`Load "/"` action had a UI event root step, a navigation step, and Next.js HMR
WebSocket steps. Every step had `source = null`, `callSite = null` and
`sourceResolution = unknown`; the action's `sourceRefs` list was empty. The
navigation step did have `url.full`, but Engine had no rule that maps a Next.js
navigation URL to its route file.

The click actions had the same problem. The DOM had no React fiber on the
server-rendered page's nodes, so the React adapter could not read component or
handler attributes. The generic recorder's click frames only contained the
recorder itself, and the stored click actions had empty `react.*` attributes.
The UI's existing action-level fallback had nothing to fall back to, so Code
showed the **Unknown location** empty state.

This is a client-hydration issue in the inspected Next project, not a missing
row in the Engine database. As a separate observation, the project's dev CSP
did not allow `'unsafe-eval'` and its HMR WebSocket failed; stripping the CSP in
a controlled browser did not make React fibers appear, so the cause of the
unhydrated page was not reduced to that header. The user chose not to modify
the Next project. The fix therefore adds static source resolution in Engine and
does not claim that the Next page has become hydrated.

The live evidence for the fix is the same Neel Consulting session, now showing
`src/app/page.tsx:35` for `Load "/"` and
`src/components/MobileNav.tsx:18` for `Click "Öppna menyn"`. The product brand
in that debug build is Elucid; the package and executable identity remain
Engine/engine-bin for compatibility.

## Implementation

- New [`crates/engine/src/source_fallback.rs`](../../crates/engine/src/source_fallback.rs)
  enriches browser stories at read time. It is used by the async
  `Engine::story_with_source_fallback` path behind `get_story`, so existing
  stored actions' sources are repaired as well as new evidence.
- **Next.js routes.** The fallback detects a Next project from `next.config.*`
  files or root `package.json` dependencies. It maps URL paths to App Router
  or Pages Router files, including trailing slashes, route groups, parallel
  slots, dynamic segments, catch-all and optional catch-all segments. A
  matching page maps to the page file's first indexed function (with its UCM
  node); otherwise it maps to line 1. Route precedence prefers static segments
  over dynamic segments, fewer catch-all segments, and required catch-all over
  optional catch-all; a static page wins over an optional catch-all route for
  the same path (`48b41b4`).
- **Literal UI labels.** For `Click "…"`/`Submit "…"` steps it runs the
  existing FTS index, requires the exact label text in the chunk, accepts a
  unique function chunk before a unique file chunk, and rejects generic targets
  such as `span`, `div` and `button`. Ambiguous matches stay unknown.
- **Recorder labels.** Browser clicks now label the nearest interactive control
  (`button`, `a`, `summary`, roles, submit controls, label) instead of an inner
  icon span. Decorative `aria-hidden` descendants are excluded. This makes the
  inner hamburger-icon click label `Öppna menyn` and removes decorative arrows
  from link labels.
- Fallback references use `SourceResolution::Inferred` and
  `resolvedBy = next-route` or `static-ui-label`. Runtime source-map, OTLP and
  React-adapter mappings are never overwritten.

## Tests

- `crates/engine/tests/source_fallback.rs`: five integration tests cover a
  Next App Router page; App Router root, route-group, dynamic, catch-all and
  optional catch-all routes including the static-vs-optional precedence case;
  Pages Router through a package-only Next project; a literal click label; and
  generic/ambiguous label rejection.
- The engine-desktop command tests cover the async `get_story` wiring and the
  Tauri window title/product identity: `productName` stays `Engine`, while the
  window title and long description use `Elucid`.
- `ui/src/browserRecorder.test.ts` (jsdom) covers nearest-control label
  selection and aria-hidden decoration; `ui/src/App.test.tsx` covers the Elucid
  brand name in the workspace and onboarding.
- The full Rust and UI gates are recorded with the final build for this
  increment.

## Live check

Environment: the working-tree debug build with Xvfb/Openbox on display `:98`,
a copy of the user's Engine data, and the `/home/elam/dsh-work/neelconsulting`
project. The window title is `Elucid`.

1. Opening the project with the existing stored story auto-selected the first
   located step and rendered `src/app/page.tsx:35` in Source & Editing, labelled
   **SOURCE: INFERRED** with UCM linked. The `Load "/"` action's UI event root
   step still shows its own direct resolution as `observed · unknown`, but
   selecting it keeps the action-level fallback and the page source in Code
   instead of the Unknown location empty state. See
   [the Elucid source view](screenshots/2026-12-20-elucid-story-source.png).
2. Selecting `Click "Öppna menyn"` rendered
   `src/components/MobileNav.tsx:18` with the MobileNav function and UCM node.
   See [the click source view](screenshots/2026-12-20-elucid-click-source.png).
3. The Elucid onboarding and top bar are shown in
   [the Elucid onboarding](screenshots/2026-12-20-elucid-onboarding.png). The
   window title was also checked directly with `xdotool getwindowname` and
   reported `Elucid`.

## Packaged clean-install check

The final package built from `89b347d` was installed in the clean Ubuntu
24.04.5 root filesystem after removing the previous `engine` package and its
application data. The installed desktop entry is
`/usr/share/applications/Engine.desktop` with `Name=Elucid`,
`Exec=engine-desktop` and `StartupWMClass=engine-desktop`; the window title was
Elucid.

The installed `.deb` was then launched against a copy of the user's Engine data
and the `neelconsulting` project bind-mounted read-only at the same path. It
indexed the project and showed the same fallback:

- `Load "/"` opened `src/app/page.tsx:35`, labelled **SOURCE: INFERRED** with the
  Startsida UCM node. See
  [the packaged source view](screenshots/2026-12-20-elucid-packaged-story-source.png).
- `Click "Öppna menyn"` opened `src/components/MobileNav.tsx:18`. See
  [the packaged click source](screenshots/2026-12-20-elucid-packaged-click-source.png).
- The no-project view showed the Elucid onboarding. The final AppImage and the
  extracted RPM payload each reached the same Elucid first run with a fresh data
  directory; see
  [the packaged first run](screenshots/2026-12-20-elucid-packaged-appimage-first-run.png).

The package's embedded notices and aggregate SBOM were checked in the `.deb`,
RPM, AppImage and pacman source and match the repository at the build source
commit. The generated Arch package was built locally and inspected; it reports
`Name=Elucid` and `StartupWMClass=engine-desktop`. The clean install was
therefore a `.deb` clean install plus AppImage/RPM payload smoke runs, not an
Arch clean install. The package details are in the
[Elucid/Story-source-fallback build notes](../../release/2026-12-20-elucid-story-fallback-build.md).

## Boundaries

- A data-driven link label such as `Tjänster` is not a literal in the component
  that renders it; the old `Click "Tjänster→"` action therefore remains unknown.
  Its following `Load /tjanster/` action maps to the route page. New clicks get
  cleaner labels, but data-driven labels still require a unique literal source
  chunk.
- The direct source of an HMR WebSocket step remains unknown; because its
  action has a mapped source, selecting the step still uses the action-level
  fallback in Source & Editing. The step row continues to show its own
  resolution honestly.
- Next `basePath`, interception routes and non-file route conventions are not
  inferred. Only Next App Router and Pages Router page files are mapped.
- The code does not change or hydrate the user's Next project. The observed
  dev CSP/HMR warnings and the no-fiber state remain that project's issue.
- No production network or external service was used for the check; the
  evidence is local.
