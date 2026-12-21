# Elucid (Engine 0.1 codebase) — one-click launcher build

Status: final local, unsigned Linux package build of branch `build/engine-0.1`
at `883b5a682148add7cf05abc827835916c58f5a57`. This is **not a new approved
Engine release version**: the package version remains `0.1.0`, the artifacts
are unsigned, the Engine licence/public source decision remains open, and
macOS signing/notarization is still external. It supersedes the
[`89b347d` build](2026-12-20-elucid-story-fallback-build.md) as the current
package for the [phase 1 one-click launcher
plan](../superpowers/plans/2026-12-21-one-click-launcher.md) under the
[Elucid workspace program](../superpowers/specs/2026-12-21-elucid-workspace-program-design.md)
and the [one-click launcher design](../superpowers/specs/2026-12-21-one-click-launcher-design.md).
**This is phase 1 only** — the program's later phases (2–6) are not complete.

The visible product name is Elucid. The Tauri `productName` remains `Engine`;
the package names (`engine` deb, `Engine` rpm, `engine-bin` Arch), binary
`engine-desktop`, app identifier `dev.engine.desktop`, data directory and
`.engine/` workspace keep the Engine identity. The package version remains
`0.1.0`.

## Scope of this build (phase 1: one-click launcher)

Commits `49d7196`…`883b5a6` on top of the plan base `1488dc8` replace the
two-step Run plan flow on the first screen with a compact launch card:

- **Choose project → Start.** Opening a project (folder picker or typed path +
  Enter) runs detection and shows a single detected-plan summary on the
  onboarding card: plan title, the detected command (`npm run dev`) and the
  preview port, with **Start**. No Program, Port or Arguments fields and no
  Run plan panel appear before or after a start.
- **Customize launch.** A dialog with `PLAN` / `MANUAL COMMAND` tabs holds the
  full `RunPlanEditor` (title, node program/arguments/cwd/environment/ports,
  readiness, evidence) and the detected-candidate list. Edits are **save-only**
  (`Save plan`); the main **Start** button on the card confirms the selected
  saved plan in one action (`Start will confirm this plan`), and a manual
  command saves a manual plan the same way.
- **Session and preview appear after a start.** The Session panel
  (`READY <node> pid … http:…`, logs, Restart/Stop) and the `Preview` /
  `Terminal` tab strip render only once a session exists; before that the
  first screen shows just the card and the Story/Code panels.
- **No production build prep for dev.** `crates/launch/src/detect.rs`
  (`49d7196`) omits the `Build (npm run build)` preparation step from `dev`
  candidates even when `build` exists and `dist`/`.next` is absent; `start`
  and `serve` candidates keep it. Saved plans are never silently rewritten.

## Build and gates

- Built in the clean Ubuntu 24.04.5 (amd64) root filesystem with Rust 1.100.1
  (`rust-toolchain.toml`), Node.js 24.24.0, Tauri CLI 2.13.0, Tauri crate
  2.13.1 (`tauri-build` 2.8.1) and system WebKitGTK 2.52.6, using the
  committed SBOM and third-party notices. `SOURCE_DATE_EPOCH` was the
  source-commit epoch `1797858742` for a reproducible AppImage. The JVM agent
  was prepared with `scripts/prepare-jvm-agent.sh` and
  `mvn -B -q -DskipTests -f agents/jvm/pom.xml package`; packaging ran
  `tauri build --ci --bundles deb,rpm,appimage,pacman` from `apps/desktop`
  after `npm --prefix ui run build` (release finished in 2m 04s; the packager
  reported `Info Patching … with bundle type information` for all four
  formats).
- `cargo fmt --all -- --check`: exit 0.
- `cargo test --workspace`: exit 0 — **82 test-result suites, 603 tests
  passed, 0 failed, 0 ignored**.
- `cargo clippy --workspace --all-targets -- -D warnings`: exit 0.
- `npm --prefix ui run build`: exit 0.
- `npm --prefix ui test -- --run`: exit 0 — **45 test files passed, 321
  tests passed**.
- `npm --prefix ui run lint`: exit 0 — **0 errors, 4 pre-existing warnings**
  (the same four as on the prior build; 101 files, 116 rules).
- No new third-party dependencies: `Cargo.lock`, `ui/package.json`,
  `ui/package-lock.json`, `agents/jvm/pom.xml`, the SBOM and the notices are
  identical between `89b347d` and `883b5a6`.

## Clean-install and package verification

- In the recreated clean Ubuntu 24.04.5 rootfs the previous `engine` package
  and application data were removed, then the new `.deb` installed with
  `apt-get -o APT::Sandbox::User=root install -y` (exit 0). dpkg reports
  `Package: engine`, `Status: install ok installed`, `Version: 0.1.0`,
  depending on `libc6 (>= 2.39)`, `ca-certificates`, `xdg-utils`,
  `libasound2t64`, `libdbus-1-3`, `libwebkit2gtk-4.1-0` and `libgtk-3-0`.
  `ldd` on `/usr/bin/engine-desktop` reports no missing libraries.
- The installed `/usr/share/applications/Engine.desktop` reports `Name=Elucid`,
  `Exec=engine-desktop`, `StartupWMClass=engine-desktop` and `Icon=engine-desktop`.
- Embedded resources were read back from the installed package:
  `/usr/lib/Engine/notices/third-party-notices.md`
  (SHA-256 `40a1f4b5…2b16`) and `/usr/lib/Engine/notices/engine-0.1.cdx.json`
  (SHA-256 `267ef262…9371`) match the repository at `883b5a6`;
  `/usr/lib/Engine/agents/opentelemetry-javaagent.jar`
  (`da44154c…555d`) and `engine-jvm-agent.jar` (`9ed1bf30…e392`) match the
  prepared agent jars.
- The installed `/usr/bin/engine-desktop`
  (SHA-256 `6d596d69…f3242`) is byte-identical to the binary inside the deb's
  `data.tar.gz` payload.
- **Live check.** The installed package ran the full one-click flow with a
  copy of the user's `neelconsulting` project inside the disposable rootfs and
  a fresh Engine data directory (the live project and live
  `~/.local/share/dev.engine.desktop` were never mounted or written):
  first run → detected `npm run dev` + `Port 3000` card with no manual fields
  and no Run plan panel → Customize launch plan detail with evidence and **no
  production build prep** for the dev candidate → **Start** → `SESSION LIVE`,
  `READY dev (npm) pid 185 http:3000`, Next.js `✓ Ready in 155ms`, Preview
  pane `LIVE URL http://127.0.0.1:43059/` with `Recorder injected`, Story
  recording `Load "/"` at `src/app/page.tsx:35` → Stop returns to
  `NO SESSION`. Screenshots and the recreated-environment rendering quirk
  (extra `--setenv`/`--bind` variants paint blank; the proven invocation form
  paints byte-stable) are in the
  [live-check record](../research/2026-12-21-one-click-launcher-live-check.md).
  A `xdotool windowclose` on the minimal Openbox/Xvfb stack logged a GDK
  `BadDrawable` X error and exited on signal instead of a clean exit code 0;
  no Rust panic or `ERROR` lines appeared, and the supported Stop flow was
  verified separately.
- The Arch package `engine-bin-0.1.0-1-x86_64.pkg.tar.zst` was built locally
  from the generated `PKGBUILD` with the same copy-only ownership workaround
  (`cp -a --no-preserve=ownership`) because the build sandbox blocks the
  fakeroot chown; the shipped `PKGBUILD`/`.SRCINFO` are the generated ones. It
  was built (`makepkg -f --skippgpcheck`, exit 0) but not clean-installed and
  not published to the AUR.

## Artifacts

Artifacts are in `target/post-0.1-bundle/2026-12-21-883b5a6/` (not published,
not signed, not pushed):

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `Engine_0.1.0_amd64.deb` | 51,447,660 | `e071647cfd9ded046ba33089218f811cb164858ef9b68e4c76e21e20d80b8857` |
| `Engine-0.1.0-1.x86_64.rpm` | 51,451,357 | `441610ec02976b4b16554b0012e950f5c4f8d2cbaa41073f93999e3231b37ea4` |
| `Engine_0.1.0_amd64.AppImage` | 126,732,792 | `224ec216bd9a867f8475c00c5421dcf413c4fe50e1c147795d596ab8d7f5e47a` |
| `Engine_0.1.0_x86_64.tar.gz` (pacman source) | 51,446,618 | `e34439c7e7d1ff26d022a3ad2c3964de70aaf6ce334a171b7c22371fbed8900d` |
| `engine-bin-0.1.0-1-x86_64.pkg.tar.zst` | 45,807,799 | `93709496adfb7130a689edc41d2ad0b64bdee30f39a9244dc208404485ae35b5` |

The directory also contains the generated `PKGBUILD` (SHA-256
`4d448a3fc3f2a5179528ddc894f025544e001ae13191d68c647d6669d190f7f6`),
`.SRCINFO`
(`cd6da58921d42123eac52b7bd73a12c8799802c19923cd5932e94eb54126fdb6`),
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

- **Phase 1 only.** The launcher simplification ships; the
  [program](../superpowers/specs/2026-12-21-elucid-workspace-program-design.md)'s
  phases 2–8 (terminal workspace and Test Explorer, agent skills and global
  memory, CodeMirror/LSP editor, Tern local workspace features, session daemon
  and remote access, Tern-inspired plugin SDK and final hardening) are **not**
  complete and the whole Elucid program is not marked done.
- **Live check depth.** The one-click path, dev-candidate prep rules,
  session readiness, preview panel, Story source mapping and Stop were
  verified on the installed `.deb`. The manual `MANUAL COMMAND` tab, plan
  re-confirmation diffs, dependency DAG editing and node Restart were not
  re-driven in this live run (covered by the UI/Rust suites). The AppImage,
  RPM and Arch packages were not re-launched for this check; the `.deb` is
  the verified installed artifact. The blank-render variants above are an
  artifact of the recreated test harness, not a product defect.
- **Other package depth.** Fedora, macOS, Windows, ARM builds, AUR
  publication, signing/notarization and the Engine licence/public source URL
  remain external. The artifacts are unsigned local builds.
- **The package version remains `0.1.0`.** No new release version was
  declared and nothing was published, signed or pushed.

## Final whole-branch review

An independent final review covered `8f42132..ea9dfc6`: the phase-1 code,
plan amendments, tests and documentation (package source remains `883b5a6`).
It found **no Critical issues**. Its one Important finding was a
documentation overstatement: the README attributed `start`/`serve`
production-build-prep retention to the live check even though the live check
expanded only the dev candidate. The README was corrected in `0ff1a1d` to
attribute the live-check evidence to the dev candidate and the production
retention to the detection code change (the Rust tests cover dev/start;
`serve` follows the same per-candidate gate). A scoped re-review confirmed the
finding was addressed with no new breakage. All remaining findings are
non-blocking follow-ups: add an explicit `serve` assertion, remove the dead
`.start-project-button` rule, pin the `Detecting launch…` and palette
busy/active-session states, surface a launch failure inside an open
`Customize launch` dialog, guard a zero-node plan's `startEnabled`, replace
the blank-manual-command string heuristic, handle a same-millisecond
`updatedAtMs` reload, and confirm before a palette project switch discards a
dirty dialog draft. The final review also accepted the earlier task-level
deferred minors and the environment/package limits above.
