# Elucid (Engine 0.1 codebase) — terminal workspace build

Status: final local, unsigned Linux package build of branch `build/engine-0.1`
at `e8991aac58dae9310d60fcaeac56923a707905db` (phase 2A close; supersedes the
earlier `2fbcf8a` bundle for this phase). This is **not a new approved
Engine release version**: the package version remains `0.1.0`, the artifacts
are unsigned, the Engine licence/public source decision remains open, and
macOS signing/notarization is still external. It supersedes the
[`883b5a6` build](2026-12-21-one-click-launcher.md) as the current
**phase-2A** package for the [phase 2A terminal workspace
plan](../superpowers/plans/2026-12-21-terminal-workspace.md) under the
[Elucid workspace program](../superpowers/specs/2026-12-21-elucid-workspace-program-design.md)
and the [terminal workspace
design](../superpowers/specs/2026-12-21-terminal-workspace-design.md).
**This is phase 2A only** — phase 2B is recorded separately as the final
Task 10 package in the [Test Explorer release record](2026-12-21-test-explorer.md)
(final review D accepted package `9b67661`/code `4e54f35` and recorded final 2B
sign-off; the previous blocking selected-scope finding was fixed by `4e54f35` and
live-verified); phases 3–9 and the deferred remote-access phase 10 are not
complete.

The visible product name is Elucid. The Tauri `productName` remains `Engine`;
the package names (`engine` deb, `Engine` rpm, `engine-bin` Arch), binary
`engine-desktop`, app identifier `dev.engine.desktop`, data directory and
`.engine/` workspace keep the Engine identity. The package version remains
`0.1.0`.

## Scope of this build (phase 2A: terminal workspace)

Commits `46b2d1a`…`e8991aa` add a multi-tab terminal workspace to the editor
and a reusable bottom panel (the final two commits `8a99218`/`e8991aa` close
the whole-branch review findings, see
[Final whole-branch review](#final-whole-branch-review)):

- **Resizable bottom panel** (`1623e85`, `8ed4e4e`): a `role=separator`
  handle (`aria-label="Bottom panel height"`, `aria-valuemin/max/now`) with
  pointer-drag, `ArrowUp/Down/Home/End` keyboard resize, double-click
  maximize toggle, inline-height clamping to the measured maximum, and
  `Maximize`/`Restore` and `Close` buttons.
- **Multi-tab sessions** (`ef47eab`, `8a4684f`, `e365904`): a terminal
  client seam and a Rust-side multi-session controller; tabs (`Terminal 1`,
  `Terminal 2`, …) carry a live status dot, `×` close, `···` menu and `+`
  new-terminal button, a roving `tabIndex` with `ArrowLeft/Right/Home/End`
  and `Enter`/`Space` activation, and `aria-label="<title> — <state>"`.
  Closing another tab returns focus to the active tab. **Views stay
  mounted** across panel close/reopen: shells, scrollback and PTYs survive;
  only the DOM is hidden.
- **New tabs inherit the active tab's cwd** (`e61667d`, `8a4684f`): the
  open request sends the working directory reported by the active tab's
  OSC 7 sequence.
- **Search and links** (`ae4ae5f`): a lazy-loaded `@xterm/addon-search`
  bar (`Aa` case, `.*` regex, whole-word, Previous/Next, close) and
  `@xterm/addon-web-links` URL detection with scheme filtering
  (`openTerminalUrl` opens only `http:`/`https:`; `file://` and other
  schemes are not opened).
- **Safe shell integration** (`b91f239`, `4c95d82`, `2fbcf8a`): OSC 7 cwd
  and OSC 133 command markers for bash/zsh/fish; the cwd is
  percent-encoded, the fish helper emits a single OSC 7 frame, and the
  user's own `.bashrc`/`PROMPT_COMMAND` hooks are preserved. "Automatic
  shell integration" is a settings toggle; unsupported shells show
  "Shell integration unavailable for this shell."
- **Editor integration** (`f44c27a`): the panel lives in the editor's
  right column (`Terminal` head, empty state "No terminals are open."),
  palette commands `Toggle terminal panel` / `New terminal` /
  `Search terminal`, and a project-switch guard: opening another project
  while terminal sessions exist asks "Open terminal sessions will end
  when you open another project. Their shells and running processes will
  be terminated. Open anyway?" before terminating them.
- **Commands rename** (`f44c27a`): the right-rail pane tab and heading
  formerly labelled **Terminal** (the session command runner) is renamed
  **Commands** (`view.terminal` → "Show the Commands tab"); the top-bar
  ⌘ **Commands** command-palette button is the pre-existing control
  (since `23f5485`), not the renamed tab.

No session daemon (phase 6), NVIDIA NOCA (Open Computer Agent)
computer-use integration (phase 8, dedicated spec pending) or remote
access (deferred phase 10) ships in this build.

## Final whole-branch review

The phase 2A branch received a whole-branch audit across all commits:
**no Critical findings**. All **Important** findings (spec gaps) were
fixed in `8a99218` (`fix: close terminal 2A audit gaps for tabs, a11y,
maximize, and search`) with a follow-up in `e8991aa` (`fix: resync tab
action strips on tablist scroll`):

- **Close others** in the tab `···` menu (spec item): closes every other
  tab, preserves the chosen one, and prompts "Close other terminals? The
  running shells and their processes will be terminated." when live
  shells would end — the close confirmation policy is not bypassed.
- **Terminal settings with zero terminals**: the settings control is now
  rendered in the panel header row of the empty state, so "Automatic
  shell integration" is reachable before any tab exists.
- **Settings styling**: `.terminal-settings-button/-menu/-item/-note`
  gained minimal styling consistent with `.terminal-tab-menu` and
  existing tokens, including focus styles.
- **axe coverage**: new `BottomPanel.a11y.test.tsx` and
  `TerminalWorkspace.a11y.test.tsx` runs cover the terminal tabs, empty,
  search-open and error states (the tablist restructure resolved the
  surfaced `nested-interactive`/`aria-required-children` violations).
- **Accessible search result status**: the search addon's result count
  now drives a polite live region ("No results" / "N results") instead
  of being discarded.
- **Maximize over the editor-work area**: `.editor-main` receives
  `is-hidden` (`display: none`) while the terminal panel is open and
  maximized (outside zen), so the panel fills the editor-work area;
  Restore returns to the previous state.
- **Search lifecycle**: closing the search bar calls the active
  terminal's `clearSearch`, and closing the last tab resets
  `searchOpen`, so a stale search bar never reopens.
- **Menu accessibility**: the tab action menu and settings menu carry
  `aria-labelledby` to their trigger button.
- **`.terminal-workspace` positioning**: `position: relative` anchors
  the visually-hidden live region.
- **BottomPanel inline-height regression assertion**: a focused test
  persists an oversized height and asserts the rendered non-maximized
  inline height is clamped.
- **`e8991aa`**: the per-tab action strips (`×`/`···`) are positioned
  from measured DOM offsets and re-synced on a passive tablist `scroll`
  listener (subtracting `scrollLeft`), so they stay aligned when the
  tab list scrolls horizontally.

**Title-preference ruling:** the default automatic tab title remains
`Terminal N` for phase 2A (controller ruling); deriving the title from
the shell/cwd basename is deferred to **phase 5** (ledger ruling R8) and was not
changed.
**Residual deferred minors** (unrelated to the Important findings,
unchanged): `createId` outside the try block, early-queue exit drop,
PTY-failure wait, shell-helper path quoting, `PROMPT_COMMAND` array
handling, test-mock hygiene, double confirms, and `terminalTheme`.

## Build and gates

- Built in the clean Ubuntu 24.04.5 (amd64) root filesystem with Rust 1.100.1
  (`rust-toolchain.toml`), Node.js 24.24.0, Tauri CLI 2.13.0 (`tauri` crate,
  from `ui/node_modules/.bin/tauri`), system WebKitGTK 2.52.6, using the
  refreshed SBOM and third-party notices. `SOURCE_DATE_EPOCH` was the
  source-commit epoch `1797945878` for reproducible bundles; packaging ran
  `tauri build --ci --bundles deb,rpm,appimage,pacman` from `apps/desktop`
  (exit 0; the packager reported `Info Patching … with bundle type
  information` for `deb`, `rpm`, `appimage` and `pacman`).
- `cargo fmt --all -- --check`: exit 0.
- `cargo test --workspace`: exit 0 — **95 test-result suites, 627 tests
  passed, 0 failed, 0 ignored, 0 warnings** (phase 1: 82 suites / 603
  tests; unchanged from the `2fbcf8a` build — the review fixes touch UI
  code only).
- `cargo clippy --workspace --all-targets -- -D warnings`: exit 0.
- `(cd ui && npm exec tsc -- -b)`: exit 0.
- `npm --prefix ui test -- --run`: exit 0 — **53 test files passed, 426
  tests passed** (phase 1: 45 files / 321 tests; the `2fbcf8a` build had
  51 files / 411 tests before the review tests).
- `npm --prefix ui run lint`: exit 0 — **0 errors, 4 pre-existing warnings**
  (the same four as on prior builds; 118 files, 116 rules, 757 ms).
- `npm --prefix ui run build`: exit 0 — Vite 8.4.4, 2,623 modules,
  `dist/assets/index-CmSZf7uf.js` 932.69 kB (gzip 263.10 kB),
  `index-9hRnH3xK.css` 183.20 kB, `✓ built in 406ms`, with the one
  pre-existing `(!)` chunk-size warning.
- **New third-party dependencies:** `@xterm/addon-search@0.16.0` and
  `@xterm/addon-web-links@0.12.0` (both MIT), pinned in `ui/package.json`
  and `ui/package-lock.json`. The Rust dependency graph is unchanged
  (700 components).

## SBOM and notices refresh

- `ui`: `npm sbom --package-lock-only --omit=dev --sbom-format cyclonedx
  --sbom-type application` regenerated `docs/release/sbom/engine-0.1-ui.cdx.json`
  — **312 components** (phase 1: 310), including both add-ons with MIT
  licences and SHA-512 integrity hashes.
- Aggregate merged with the CycloneDX CLI 1.6 binary
  (`merge --hierarchical --name Engine --version 0.1.0 --output-version
  v1_6`): `docs/release/sbom/engine-0.1.cdx.json` — 4 roots, **1,099
  recursive components** (Rust 700 + UI 312 + JVM 19 + OTel 64 + 4 roots).
  `validate --input-file … --input-version v1_6 --fail-on-errors`: exit 0.
- `docs/release/third-party-notices.md`: the xterm.js row now names
  xterm.js 6 plus `@xterm/addon-fit`, `@xterm/addon-search` 0.16.0 and
  `@xterm/addon-web-links` 0.12.0 ("Interactive multi-tab PTY terminal
  workspace with search and safe URL links (lazy-loaded, bundled in
  desktop packages) | MIT"; SHA-256
  `7081b27fc3104f80d0b9cbbbc17947f3a3f96b6e63420054038af88e52919985`).
- The Rust and JVM/OTel SBOMs are byte-identical to the phase-1 build.

## Clean-install and package verification

- In the clean Ubuntu 24.04.5 rootfs the previous `engine` package was
  removed (`dpkg -r engine`, exit 0), then the new `.deb` installed with
  `apt-get -o APT::Sandbox::User=root install -y` inside `bwrap
  --unshare-user --uid 0 --gid 0`. dpkg reports `Package: engine`,
  `Status: install ok installed`, `Version: 0.1.0` ("Setting up engine
  (0.1.0)" completed), depending on `libc6 (>= 2.39)`, `ca-certificates`,
  `xdg-utils`, `libasound2t64`, `libdbus-1-3`. `ldd` on
  `/usr/bin/engine-desktop` reports no missing libraries, and the only
  half-configured package afterwards is the unrelated `openssh-client`
  left failed-config by its own chgrp (`dpkg -C` completed with exit 0;
  apt reported "1 not fully installed or removed" for that package).
  **Note:** the `apt-get` command itself exited 100 because the rootfs's
  unrelated `openssh-client` postinst failed its `chgrp /usr/bin/ssh-agent`
  with `Invalid argument` — a known single-UID `bwrap --unshare-user`
  limitation (the container cannot chgrp to a non-zero group id). The
  engine package's own install, configuration and removal status lines
  are clean; `openssh-client` was not requested and is not an Engine
  dependency.
- The installed desktop entry reports `Name=Elucid`,
  `Exec=engine-desktop`, `StartupWMClass=engine-desktop` and
  `Icon=engine-desktop`.
- Embedded resources were read back from the installed package:
  `/usr/lib/Engine/notices/third-party-notices.md`
  (SHA-256 `7081b27f…9985`) and `/usr/lib/Engine/notices/engine-0.1.cdx.json`
  (SHA-256 `f2b6d07f…87b8`) hash-match the repository at `e8991aa` (both
  files are unchanged since the `2918e45` refresh commit);
  `/usr/lib/Engine/agents/opentelemetry-javaagent.jar`
  (`da44154c…555d`) and `engine-jvm-agent.jar` (`9ed1bf30…e392`) match the
  prepared agent jars (unchanged since phase 1).
- The installed `/usr/bin/engine-desktop`
  (SHA-256 `928a26ceae90c25ef108ce7e6914f38990e5c565c7fed8ad42b3bcbf23203370`)
  is byte-identical to the binary inside the deb's `data.tar.gz` payload.
- **Live check.** The installed package ran the phase 2A terminal flow with
  the project copy inside the disposable rootfs and a fresh Engine data
  directory (the live project and live `~/.local/share/dev.engine.desktop`
  were never mounted or written): onboarding → open project → Start →
  `SESSION LIVE` (`READY dev (npm) pid 186 http:3000`) → palette "Toggle
  terminal panel" → empty state → "New terminal" ×2 (tabs with status dots;
  hover tooltips `/bin/bash in /home/elam/dsh-work/neelconsulting` from
  OSC 7, a run observation) →
  user `.bashrc` hook sentinel (`hook-run live-check-2a 381/386/524` —
  three tab PIDs, hooks preserved) → `echo LIVE-MARK-1 && pwd` executed →
  separator `ArrowUp/Down` resize → `cd /tmp` + "New terminal" → tab 3
  `pwd` `/tmp` → close/reopen kept all three tabs mounted with scrollback →
  `Space z` zen and back → Stop (`NO SESSION`) with terminals alive.
  Screenshots and the sandbox's synthetic-pointer limitations (repeated
  tab-2/maximize/search-bar clicks not registering; the confirmation
  dialog not appearing within the recorded timeout) are in the
  [live-check record](../research/2026-12-22-terminal-workspace-live-check.md).
  One GDK `BadDrawable` X error was logged during early `xdotool`
  interaction; the app ran normally for the remaining ~58 minutes and
  `windowclose` exited 1 on the minimal stack — the same environment
  quirk class as phase 1. No Rust panic or `ERROR` lines appeared.
  **Final-review refresh (same harness, `e8991aa` deb):** the installed
  final package was re-checked on the focused review features — the
  zero-tab empty state renders the settings control and its styled
  "Automatic shell integration" menu live, and maximize/restore was
  driven live (the panel fills the editor-work area with the editor
  main area hidden; the Explorer sidebar column stays visible). The
  tab `···` dropdown (Close others) and horizontal tablist scrolling
  (the `e8991aa` strip re-sync) were not driven under the sandbox's
  synthetic events (clicks registered — recorded as Story actions — but
  the dropdown did not render, and neither Shift+wheel nor horizontal
  wheel events scrolled the list); they rest on the 426-test UI suite.
  The `~/.bashrc` hook sentinel again recorded `hook-run live-check-2a
  <pid>` lines for the tab shells. See the
  [live-check record](../research/2026-12-22-terminal-workspace-live-check.md)
  ("Final whole-branch review refresh" section) for the focused
  screenshots.
- The Arch package `engine-bin-0.1.0-1-x86_64.pkg.tar.zst` was built on the
  host from the generated `PKGBUILD` with the same copy-only ownership
  workaround (`cp -a --no-preserve=ownership`) because the build sandbox
  blocks the fakeroot chown (`makepkg -f --skippgpcheck`, exit 0);
  `bsdtar -xOf` confirms the embedded notices (`7081b27f…`) and SBOM
  (`f2b6d07f…`) match the repository. It was not clean-installed and not
  published to the AUR.

## Artifacts

Artifacts are in `target/post-0.1-bundle/2026-12-22-e8991aa/` (not
published, not signed, not pushed; the phase-1 `2026-12-21-883b5a6/`
directory and the superseded `2026-12-22-2fbcf8a/` directory are
preserved as history — the `2fbcf8a` package predates the
`8a99218`/`e8991aa` review fixes):

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `Engine_0.1.0_amd64.deb` | 51,478,652 | `66c94d25a857de324e13d88393bac4fbced0c11ef8583af2cf3455633685a53e` |
| `Engine-0.1.0-1.x86_64.rpm` | 51,480,987 | `c4b181917e59f6879347cb4175f0e25b5bcf01dde61646a2fe82e612d655eec5` |
| `Engine_0.1.0_amd64.AppImage` | 126,724,600 | `2382a3d0d47f30bedb243320607ebe615cdc472e93602e6624cbbc8ba851fd28` |
| `Engine_0.1.0_x86_64.tar.gz` (pacman source) | 51,477,610 | `5744d1b8de3b2dfc64d0f02a491687318d54295ea7789a4cd56e7bde33aa7a95` |
| `engine-bin-0.1.0-1-x86_64.pkg.tar.zst` | 45,845,263 | `80e4d3e88f35464b3818f5e658bb9be7ffcca39ce3be9fa376059b977ef001c0` |

The directory also contains the generated `PKGBUILD` (SHA-256
`0d8479ba2a27ecf6064813787c9858850189a0c365f2ee3e5716abb58158dc65` —
patched with `cp -a --no-preserve=ownership`),
`.SRCINFO`
(`fc816dc4f93c4cb06fe25a2988ce43db678909d5e30f5999f34f64c2f1c70b50`),
`SHA256SUMS`, a local `README.md`, and copies of `third-party-notices.md`
(`7081b27fc3104f80d0b9cbbbc17947f3a3f96b6e63420054038af88e52919985`) and
`engine-0.1.cdx.json`
(`f2b6d07f68bf2af2106ad7bd9d3c78e36f0e9db17eb8880752c5d1f0b9a187b8`).
The AppImage's AppDir binary (`7690b116897a74d2ae7fd622402f980a9dacee5ee46b13289c6d2031535101b0`)
differs from the deb payload binary (`928a26ce…`) because Tauri patches
each bundle individually; both come from the same `cargo build --release`
output.

The Debian package version equals the earlier `0.1.0` package, so install
it explicitly:

```sh
sudo apt install --reinstall ./Engine_0.1.0_amd64.deb
```

For the generated Arch package:

```sh
sudo pacman -U ./engine-bin-0.1.0-1-x86_64.pkg.tar.zst
```

## Limits and external decisions

- **Phase 2A only.** The terminal workspace ships; the
  [program](../superpowers/specs/2026-12-21-elucid-workspace-program-design.md)'s
  phase 2B is recorded separately as the final Task 10 package (final review D
  accepted package `9b67661`/code `4e54f35` and recorded final 2B sign-off; the
  previous blocking selected-scope finding was fixed by `4e54f35` and
  live-verified), and phases 3–9 (agent skills and
  global memory, CodeMirror/LSP editor, Tern local workspace features, session
  daemon, NVIDIA NOCA (Open Computer Agent) computer-use integration, and final
  hardening/packaging as phase 9), plus the deferred remote-access phase 10,
  are **not** complete; the whole Elucid program is not marked done.
- **Live check depth.** The `.deb` verified panel open/close/reopen
  retention, tab creation, OSC 7 cwd, user-hook preservation, command
  execution, keyboard resize, cwd inheritance, zen and session-stop
  independence; the `e8991aa` refresh additionally verified the
  zero-tab settings control + styled settings menu and
  maximize/restore over the editor-work area live. Tab-click
  activation after the first switch, the `···` menu items (including
  Close others), horizontal tablist scroll strip re-alignment, the
  search query and result status, link clicking and the
  project-switch confirmation dialog were not driven successfully
  under the sandbox's synthetic events (see the live-check record) and
  rest on the 426-test UI suite. The AppImage, RPM and Arch packages
  were not re-launched; the RPM payload was not re-extracted (no host
  `rpm` tooling).
- **Other package depth.** Fedora, macOS, Windows, ARM builds, AUR
  publication, signing/notarization and the Engine licence/public source
  URL remain external. The artifacts are unsigned local builds.
- **The package version remains `0.1.0`.** No new release version was
  declared and nothing was published, signed or pushed.
