# Elucid (Engine 0.1 codebase) — Story source fallback and visible brand build

Status: final local, unsigned Linux package build of branch `build/engine-0.1`
at `89b347d02de507f853208476ef50bd857c24491e`. This is **not a new approved
Engine release version**: the package version remains `0.1.0`, the artifacts
are unsigned, the Engine licence/public source decision remains open, and
macOS signing/notarization is still external. This build supersedes the earlier
`3f8407e` package for the Story source fallback and the visible product name
**Elucid**; the [3f8407e final branch build](2026-12-20-engine-0.1-final-build.md)
remains the record for that package and its tests.

The visible product name is Elucid. The package, binary, app identifier,
`.engine/` data, desktop-entry filenames and AppImage file name keep the Engine
identity for compatibility. In particular, the Tauri `productName` remains
`Engine`; the window title, in-app brand and all four Linux desktop-entry
display names use Elucid. The package version remains `0.1.0`.

## Scope of this build

### Story source fallback

The user reported **Unknown location** when selecting Story steps in the Neel
Consulting Next.js project. The project's server-rendered page had no React
fibers, so the React adapter and source maps had nothing to resolve; the stored
browser actions had no runtime source. Browser evidence can now receive a
conservative, explicitly inferred source through
`Engine::story_with_source_fallback`:

- Next.js App Router and Pages Router navigation URLs map to the matching page
  component. The fallback handles trailing slashes, route groups, parallel
  slots, dynamic segments, catch-all and optional catch-all segments. Static
  pages win over optional catch-all routes, and required catch-all routes win
  over optional ones (`48b41b4`). UCM function ranges supply the component
  location.
- A literal `Click "…"` or `Submit "…"` label maps to the unique component
  chunk that contains it in the search index. Generic DOM tag labels and
  ambiguous matches remain unknown.
- The browser recorder labels the nearest interactive control and excludes
  `aria-hidden` decoration, so an icon-span click inside a summary/button is
  labelled with the control's accessible text. This improves new evidence;
  stored action labels are not rewritten.
- Existing stored actions are repaired at Story read time. Runtime source-map,
  OTLP and React-adapter sources are never overwritten.

The fallback is deliberately labelled `SourceResolution::Inferred` with
`resolvedBy = next-route` or `static-ui-label`. The detailed root-cause
investigation, boundaries and live evidence are in the
[Story source fallback record](../research/2026-12-20-story-source-fallback.md).
The user's Next project and its hydration/CSP behavior were not modified.

Some data-driven link labels remain outside the literal-label rule (for
example the old `Click "Tjänster→"` action); the following `Load /tjanster/`
action maps to the route. HMR WebSocket steps keep their own direct resolution
as unknown while the action-level fallback still opens the mapped source.
The source fix is `cc85c76`, the precedence follow-up is `48b41b4`, and the
fallback tests are in `crates/engine/tests/source_fallback.rs`.

### Visible brand

- The top bar, window title, HTML title, onboarding, dialogs, product docs,
  AI/agent prompts and user-visible runtime errors use Elucid.
- All four generated Linux desktop entries (deb, rpm, AppImage and pacman) use
  `Name=Elucid`. They keep `Exec=engine-desktop`,
  `StartupWMClass=engine-desktop` and the `Engine.desktop` filename. The
  custom templates are in `apps/desktop/src-tauri/templates/`.
- The package, binary, app identifier (`dev.engine.desktop`), data directory,
  `.engine/` project folder, desktop-entry filenames and AppImage file name
  remain Engine. `productName` is tested to remain `Engine`, and the package
  version remains `0.1.0`.
- The desktop-entry change was verified in every package format after the
  build, not just in the configuration. The brand config tests are in
  `apps/desktop/src-tauri/src/commands.rs`; the UI brand test is in
  `ui/src/App.test.tsx`.

## Build and gates

- Built in Ubuntu 24.04.5 with Rust 1.100.1, Node.js 24.24.0, Tauri CLI 2.13.0,
  Tauri crate 2.13.1 and system WebKitGTK 2.52.6. The build used
  `npm --prefix ui run build` and
  `tauri build --ci --bundles deb,rpm,appimage,pacman` from `apps/desktop`.
  `SOURCE_DATE_EPOCH` was the source-commit epoch `1797800483`.
- `cargo fmt --all -- --check`, `cargo test --workspace` and
  `cargo clippy --workspace --all-targets -- -D warnings` pass.
- The UI gate passes **42 test files / 271 tests**; `pnpm exec tsc -b` passes;
  `pnpm lint` has zero errors and the four pre-existing warnings.
- The new code tests cover Next App/Pages route mapping (including optional
  catch-all precedence), literal and ambiguous/generic click labels, the jsdom
  recorder label rules, the brand name in the UI, the Tauri window title and
  package identity, and all desktop-entry templates.
- The final code is commit `9138850` plus the later notice/scope correction
  commit `89b347d`; the latter changes documentation and notices only. The
  full gates above are for the final code tree.

## Package identities and embedded resources

- Package version: `0.1.0`. Debian package name `engine`, RPM package name
  `Engine`, Arch package `engine-bin`; binary `engine-desktop`; app identifier
  `dev.engine.desktop`; data directory and project workspace keep the Engine
  names.
- The `.deb`, `.rpm`, AppImage and pacman source each carry the same
  `Name=Elucid` desktop entry. The AppImage file is
  `Engine_0.1.0_amd64.AppImage`; the desktop-entry filename remains
  `Engine.desktop`.
- The embedded `third-party-notices.md` in every format matches the repository
  at `89b347d` (SHA-256
  `40a1f4b5585eae44a647fd33fb625a7f9e7b294b1f5e977a811d7b6f81262b16`).
- The embedded aggregate SBOM in every format matches the repository at
  `89b347d` (SHA-256
  `267ef262fa285a179d5a5655f1bdcfc8bd96a13ac76f3bd801e4091e37869371`). The
  dependency counts are unchanged: Rust 700, production UI 310, JVM extension
  19, OpenTelemetry agent 64, aggregate 1,097. The aggregate SBOM root remains
  `Engine`, matching the package identity.

## Clean-install and package verification

- The clean Ubuntu 24.04.5 root filesystem had the previous `engine` package
  and its application data removed. The new `.deb` was installed with
  `apt-get -o APT::Sandbox::User=root install -y`. The installed
  `/usr/share/applications/Engine.desktop` reports `Name=Elucid`,
  `Exec=engine-desktop` and `StartupWMClass=engine-desktop`.
- The installed package was then launched with a copy of the user's Engine data
  and the `neelconsulting` project bind-mounted read-only at the same path. The
  installed `.deb` window title was `Elucid`. It indexed the project and showed:
  - `Load "/"` → `src/app/page.tsx:35`, **SOURCE: INFERRED**, Startsida UCM
    node. See
    [the packaged source view](../research/screenshots/2026-12-20-elucid-packaged-story-source.png).
  - `Click "Öppna menyn"` → `src/components/MobileNav.tsx:18`. See
    [the packaged click source](../research/screenshots/2026-12-20-elucid-packaged-click-source.png).
  - The no-project view showed the Elucid onboarding.
  This check used a data copy; the user's live data and project were not
  modified.
- The AppImage and the extracted RPM payload each reached an Elucid first run
  with a fresh data directory. The AppImage screenshot is
  [the packaged first run](../research/screenshots/2026-12-20-elucid-packaged-appimage-first-run.png).
  Those two smoke runs did not repeat the full `.deb` UI sequence.
- The generated Arch package was built locally from the generated PKGBUILD with
  a local copy-only ownership workaround (`cp -a --no-preserve=ownership`)
  because the build sandbox blocked fakeroot chown; the shipped PKGBUILD is the
  generated one. It was inspected (`.PKGINFO`, desktop entry, embedded
  notices/SBOM) and reports `engine-bin 0.1.0-1`, `Name=Elucid`, and the
  expected dependencies. It was not clean-installed on Arch and was not
  published to the AUR.
- The packager's `SOURCE_DATE_EPOCH` was fixed to the source commit epoch. The
  packaged binary and resources are the commit's release build; the final
  documentation/evidence commit is later and is not embedded in the packages.

## Artifacts

Artifacts are in `target/post-0.1-bundle/2026-12-20-89b347d/` (not published):

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `Engine_0.1.0_amd64.deb` | 51,446,204 | `1e8982d9de5ae91989a808b026f5b0c41ecdfc83fa9761cb5e91625afad5b84d` |
| `Engine-0.1.0-1.x86_64.rpm` | 51,451,076 | `3ecf9637cd9731e3ffcacbcf6687491dac3d7286d4f33bda5a012025e463e959` |
| `Engine_0.1.0_amd64.AppImage` | 126,712,312 | `3b6db371f99e6dbb3d74e8179b842edba9ac0b719266011aca55481115369580` |
| `Engine_0.1.0_x86_64.tar.gz` (pacman source) | 51,445,136 | `1a7237d393fae5b37ce326de6f2b04f4c9a11448b4549cd54d86202b606990c5` |
| `engine-bin-0.1.0-1-x86_64.pkg.tar.zst` | 45,810,186 | `b7738115c793faae0bdd45d0107c291d9468994f83c9a6f3b7264f32519ed120` |

The directory also contains the generated `PKGBUILD` (SHA-256
`bf337175a192789333c1ba6161b8f567c9cd69afcc083bd680db714c08638f2c`),
`.SRCINFO` (`51f065840135ef7f62ea294df8c50829c9b5c60bbbb83fc18a6011f062778611`),
`SHA256SUMS`, a local `README.md`, and copies of `third-party-notices.md`
(`40a1f4b5585eae44a647fd33fb625a7f9e7b294b1f5e977a811d7b6f81262b16`) and
`engine-0.1.cdx.json`
(`267ef262fa285a179d5a5655f1bdcfc8bd96a13ac76f3bd801e4091e37869371`).

The Debian package version equals the earlier `0.1.0` package, so install it
explicitly:

```sh
sudo apt install --reinstall ./Engine_0.1.0_amd64.deb
```

For the generated Arch package:

```sh
sudo pacman -U ./engine-bin-0.1.0-1-x86_64.pkg.tar.zst
```

## Limits and external decisions

- **Package identity remains Engine.** The user chose the visible brand. The
  package names, binary, app identifier, data directory, `.engine/` folder,
  desktop-entry filenames and AppImage file name were intentionally not
  renamed. The app menu and window title display Elucid; package-manager and
  file names still say Engine.
- **Source fallback is conservative.** It maps Next page files and unique
  literal UI labels only. It does not hydrate the Next project, fix its CSP/HMR
  warnings, infer data-driven link labels without a unique literal, or add
  non-Next route files. HMR steps remain directly unknown while the action-level
  fallback is used. See the
  [fallback record](../research/2026-12-20-story-source-fallback.md).
- **Other package depth.** The `.deb` received the installed-package source
  check; the AppImage and RPM received first-run smoke launches only. The Arch
  package was built and inspected, not clean-installed. Fedora, macOS, Windows,
  ARM builds, AUR publication, signing/notarization and the Engine licence/source
  URL remain external.
- **The package version remains `0.1.0`.** No new release version was declared.
  The artifacts are unsigned. The package's own notice/embedded SBOM and
  dependency graph are unchanged in scope; the source fallback and branding add
  no new third-party dependencies.
