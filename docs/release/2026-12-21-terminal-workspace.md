# Elucid (Engine 0.1 codebase) — terminal workspace build

Status: final local, unsigned Linux package build of branch `build/engine-0.1`
at `2fbcf8abb82f516b073cdd82b1b7a42b700101f9`. This is **not a new approved
Engine release version**: the package version remains `0.1.0`, the artifacts
are unsigned, the Engine licence/public source decision remains open, and
macOS signing/notarization is still external. It supersedes the
[`883b5a6` build](2026-12-21-one-click-launcher.md) as the current package
for the [phase 2A terminal workspace
plan](../superpowers/plans/2026-12-21-terminal-workspace.md) under the
[Elucid workspace program](../superpowers/specs/2026-12-21-elucid-workspace-program-design.md)
and the [terminal workspace
design](../superpowers/specs/2026-12-21-terminal-workspace-design.md).
**This is phase 2A only** — the program's later phases (2B, 3–9, plus the
deferred remote-access phase 10) are not complete.

The visible product name is Elucid. The Tauri `productName` remains `Engine`;
the package names (`engine` deb, `Engine` rpm, `engine-bin` Arch), binary
`engine-desktop`, app identifier `dev.engine.desktop`, data directory and
`.engine/` workspace keep the Engine identity. The package version remains
`0.1.0`.

## Scope of this build (phase 2A: terminal workspace)

Commits `46b2d1a`…`2fbcf8a` add a multi-tab terminal workspace to the editor
and a reusable bottom panel:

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

## Build and gates

- Built in the clean Ubuntu 24.04.5 (amd64) root filesystem with Rust 1.100.1
  (`rust-toolchain.toml`), Node.js 24.24.0, Tauri CLI 2.13.0 (`tauri` crate,
  from `ui/node_modules/.bin/tauri`), system WebKitGTK 2.52.6, using the
  refreshed SBOM and third-party notices. `SOURCE_DATE_EPOCH` was the
  source-commit epoch `1797929992` for reproducible bundles; packaging ran
  `tauri build --ci --bundles deb,rpm,appimage,pacman` from `apps/desktop`
  (exit 0; the packager reported `Info Patching … with bundle type
  information` for `deb`, `rpm`, `appimage` and `pacman`).
- `cargo fmt --all -- --check`: exit 0.
- `cargo test --workspace`: exit 0 — **95 test-result suites, 627 tests
  passed, 0 failed, 0 ignored, 0 warnings** (phase 1: 82 suites / 603 tests).
- `cargo clippy --workspace --all-targets -- -D warnings`: exit 0.
- `(cd ui && npm exec tsc -- -b)`: exit 0.
- `npm --prefix ui test -- --run`: exit 0 — **51 test files passed, 411
  tests passed** (phase 1: 45 files / 321 tests).
- `npm --prefix ui run lint`: exit 0 — **0 errors, 4 pre-existing warnings**
  (the same four as on prior builds; 116 files, 116 rules, 882 ms).
- `npm --prefix ui run build`: exit 0 — Vite 8.4.4, 2,623 modules,
  `dist/assets/index-B42yuCn1.js` 930.91 kB (gzip 262.62 kB),
  `index-BTLARXr9.css` 181.67 kB, `✓ built in 1.20s`, with the one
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
  (SHA-256 `f2b6d07f…87b8`) hash-match the repository as committed in
  `2918e45` (the package's code tree is `2fbcf8a`, built alongside the
  refreshed SBOM/notices that `2918e45` records);
  `/usr/lib/Engine/agents/opentelemetry-javaagent.jar`
  (`da44154c…555d`) and `engine-jvm-agent.jar` (`9ed1bf30…e392`) match the
  prepared agent jars (unchanged since phase 1).
- The installed `/usr/bin/engine-desktop`
  (SHA-256 `9a2865766efad5dea7255eaef68702f30cafd9bf8269d973e7b9afaa8985685a`)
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
- The Arch package `engine-bin-0.1.0-1-x86_64.pkg.tar.zst` was built on the
  host from the generated `PKGBUILD` with the same copy-only ownership
  workaround (`cp -a --no-preserve=ownership`) because the build sandbox
  blocks the fakeroot chown (`makepkg -f --skippgpcheck`, exit 0);
  `bsdtar -xOf` confirms the embedded notices (`7081b27f…`) and SBOM
  (`f2b6d07f…`) match the repository. It was not clean-installed and not
  published to the AUR.

## Artifacts

Artifacts are in `target/post-0.1-bundle/2026-12-22-2fbcf8a/` (not published,
not signed, not pushed; the phase-1 `2026-12-21-883b5a6/` directory is
preserved):

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `Engine_0.1.0_amd64.deb` | 51,478,140 | `d874a12a9bc32ade6de1e7ba6747df0fd53b664692ea536f2d86c47c4a1558c5` |
| `Engine-0.1.0-1.x86_64.rpm` | 51,480,672 | `4360185b6cfa5feb30dd9e9effe415c1d7401eec7b2baf04769dcaddbaa41003` |
| `Engine_0.1.0_amd64.AppImage` | 126,720,504 | `7a272b55d64d07846d8b12c272eeabb605dd1f9af67bfa45b45e06b8f7e7e216` |
| `Engine_0.1.0_x86_64.tar.gz` (pacman source) | 51,477,123 | `2656cbbdf3dcc23a5a5b238d0f565dce7fa73c62b73b90cfdeac5cc7babf79a2` |
| `engine-bin-0.1.0-1-x86_64.pkg.tar.zst` | 45,844,757 | `dc6b4a1982a3bd41ed83c09832f3cfe7ec239bb912ae6dfb85a86f7218a6e552` |

The directory also contains the generated `PKGBUILD` (SHA-256
`e588f2f68635d9e4a4c1fb4e4800519d9039b60d9b782aa3dbca08a5190cd8d4`),
`.SRCINFO`
(`b4969bc2824da119d4a48e3ef34708975333181124161cb92b5bf612630b9ca6` —
identical to phase 1 except the updated `sha512sums`), `SHA256SUMS`, a
local `README.md`, and copies of `third-party-notices.md`
(`7081b27fc3104f80d0b9cbbbc17947f3a3f96b6e63420054038af88e52919985`) and
`engine-0.1.cdx.json`
(`f2b6d07f68bf2af2106ad7bd9d3c78e36f0e9db17eb8880752c5d1f0b9a187b8`).
The AppImage's AppDir binary (`15f0fbf8…`) differs from the deb payload
binary (`9a286576…`) because Tauri patches each bundle individually;
both come from the same `cargo build --release` output.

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
  phase 2B (Test Explorer) and phases 3–9 (agent skills and global memory,
  CodeMirror/LSP editor, Tern local workspace features, session daemon,
  NVIDIA NOCA (Open Computer Agent) computer-use integration, and final
  hardening/packaging as phase 9), plus the deferred remote-access
  phase 10, are **not**
  complete and the whole Elucid program is not marked done.
- **Live check depth.** The `.deb` verified panel open/close/reopen
  retention, tab creation, OSC 7 cwd, user-hook preservation, command
  execution, keyboard resize, cwd inheritance, zen and session-stop
  independence. Tab-click activation after the first switch, maximize,
  the search query, link clicking, the `···` menu and the project-switch
  confirmation dialog were not driven successfully under the sandbox's
  synthetic events (see the live-check record) and rest on the 411-test
  UI suite. The AppImage, RPM and Arch packages were not re-launched;
  the RPM payload was not re-extracted (no host `rpm` tooling).
- **Other package depth.** Fedora, macOS, Windows, ARM builds, AUR
  publication, signing/notarization and the Engine licence/public source
  URL remain external. The artifacts are unsigned local builds.
- **The package version remains `0.1.0`.** No new release version was
  declared and nothing was published, signed or pushed.
