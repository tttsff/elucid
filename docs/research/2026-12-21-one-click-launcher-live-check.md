# One-click launcher live check — 2026-12-21

Live-window verification of the phase 1 one-click launcher on the packaged
`883b5a6` build, following the [one-click launcher
design](../superpowers/specs/2026-12-21-one-click-launcher-design.md). This is
a phase 1 launcher check, not a whole-program completion.

## Environment

The check ran the installed `Engine_0.1.0_amd64.deb` (`/usr/bin/engine-desktop`,
SHA-256 `6d596d69…`) from the [clean Ubuntu 24.04.5 root
filesystem](../release/2026-12-20-engine-0.1-final-build.md) inside `bwrap
--unshare-user --uid 0 --gid 0` with WebKitGTK 2.52.6 (`2.52.6-0ubuntu0.24.04.2`),
software rendering (`LIBGL_ALWAYS_SOFTWARE=1`, `GALLIUM_DRIVER=llvmpipe`,
`WEBKIT_DISABLE_COMPOSITING_MODE=1`, `WEBKIT_DISABLE_DMABUF_RENDERER=1`,
`WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1`) against host Xvfb `:98` over TCP
(`DISPLAY=127.0.0.1:98`) with Openbox, driven by `xdotool` and captured with
ImageMagick `import -window root`.

Both root filesystems and every wrapper script were **freshly recreated the
same day** after a disk cleanup removed the prior `~/tmp/engine-*` working
directories. Because the clean image ships Ubuntu's `nodejs` 18.19.1 and the
project's Next.js 16 requires Node `>=20.9.0`, the disposable rootfs was given
the same pinned Node 24.24.0 tarball the packages embed in spirit (copied to
`/usr/local/node24`, no host mount).

Isolation held: the live project at `/home/elam/dsh-work/neelconsulting` and
the live data at `/home/elam/.local/share/dev.engine.desktop` were never
mounted into the container. The live check used a copy of the project stored
*inside* the disposable rootfs at `/home/elam/dsh-work/neelconsulting`, and a
fresh empty Engine data directory inside the rootfs
(`/root/.local/share/dev.engine.desktop`).

## Environment quirk found while re-creating the harness

In the recreated single-UID `bwrap` environment, the packaged WebKit view
rendered a blank light window (uniform ~1.5 KB screenshots) whenever the
container command passed the WebKit/GDK/XDG overrides through `bwrap
--setenv`, or when extra `--bind`/`--ro-bind` mounts (host Engine data or the
host project copy) were added to that variant. The one invocation form that
painted reliably — reproduced byte-stable at 143,915/143,915/143,906-byte
onboarding captures — applies the base environment through `--setenv` and the
`WEBKIT_*`/`GDK_BACKEND`/`XDG_CACHE_HOME`/`XDG_CONFIG_HOME`/`XDG_STATE_HOME`
overrides through `/usr/bin/env` after `bwrap`, with the minimal mount set
(rootfs at `/`, `/dev`, `/sys`, the X11 runtime dir at `/tmp`). MiniBrowser
from the same rootfs rendered in every variant, and no Rust panic, missing
library (`ldd`: 0 missing) or version skew was found, so the trigger is an
environment interaction in the recreated harness, not a product defect; the
final run used the proven invocation and recorded it. A stale single-instance
lock in a shared `XDG_RUNTIME_DIR` also made later attempts silently attach to
the earlier blank instance; clearing `/tmp/runtime` between attempts resolved
the confusion.

Window closing was performed with `xdotool windowclose`; on this minimal
Openbox/Xvfb stack the process logged a GDK `BadDrawable` X error and exited on
signal (143) instead of a clean exit code 0. The *Stop* flow itself was
verified separately (below) and is the supported shutdown path. No panic or
`ERROR` lines were recorded in the app log.

## What the check showed

1. **First run.** The installed package started with no prior data: onboarding
   card "Start with a local project", the `PROJECT PATH` field focused,
   `Capabilities: launch unavailable` and `NO SESSION` in the top bar.
   Screenshot: [`2026-12-21-one-click-onboarding.png`](screenshots/2026-12-21-one-click-onboarding.png).
2. **Choose project.** Typing `/home/elam/dsh-work/neelconsulting` and
   pressing Enter opened the project (top bar `PROJECT /home/elam/dsh-wo…`,
   `Index ready`) and the launch card showed the detected plan: **`Run package
   script dev with npm`**, `npm run dev`, `Port 3000`, `Customize launch`, and
   an enabled **Start**. The top bar switched to `Capabilities: launch
   detected`. The card showed **no Program/Port/Arguments fields and no Run
   plan panel** — just the detected summary. Screenshot:
   [`2026-12-21-one-click-launch-card.png`](screenshots/2026-12-21-one-click-launch-card.png).
3. **Customize launch.** The dialog lists both detected candidates with
   evidence: `npm run dev · http:3000` from `package.json:9 scripts.dev: next
   dev` and `README.md:14 port 3000 from README.md`, and `npm run start ·
   http:3000` from `package.json:12 scripts.start: next start`. Screenshot:
   [`2026-12-21-one-click-customize-launch.png`](screenshots/2026-12-21-one-click-customize-launch.png).
4. **No production build prep for dev.** The expanded dev plan shows
   `SAVED · GENERIC LAUNCHER · 1 NODE`, "Start will confirm this plan", node
   `dev (npm)` with Program `npm`, Arguments `run dev`, working directory `.`,
   empty environment, port `http 3000`, readiness `HTTP http:// / 20000 ms`,
   evidence lines, and `Preview: app · port http · /`. **No `Build (npm run
   build)` preparation step is present** — Ports flows directly into
   Depends on. Screenshot:
   [`2026-12-21-one-click-plan-detail.png`](screenshots/2026-12-21-one-click-plan-detail.png).
5. **Start.** Pressing Start produced `SESSION LIVE` in the top bar and
   `Session live` in the status bar. The Session panel appeared with
   `READY dev (npm) pid 185 http:3000`, node `dev (npm)` (`HTTP http://
   (20000 ms)`, Restart) and Node logs reaching `▲ Next.js 16.2.2
   (Turbopack)` … `✓ Ready in 155ms` — the readiness target was reached
   without touching any manual field. Screenshot:
   [`2026-12-21-one-click-session-start.png`](screenshots/2026-12-21-one-click-session-start.png).
6. **Preview panel after start.** Below the Session panel the `Preview` /
   `Terminal` tab strip appeared; the Preview pane showed `LIVE URL
   http://127.0.0.1:43059/` (proxy port), session id
   `01JMAOF3YYPYRJ5DHBP2WLJ7S7`, `Recorder injected`, Reload/Open externally
   and the embedded site header. Screenshot:
   [`2026-12-21-one-click-preview-panel.png`](screenshots/2026-12-21-one-click-preview-panel.png).
7. **Story followed the preview.** The preview load was recorded: Story shows
   `Load "/"` (UI event 876 ms) with `UI NAVIGATION Load / observed · inferred
   src/app/page.tsx:35` opening the inferred UCM node, `WebSocket close/error
   /_next/webpack-hmr` network steps, and the Code tab reading
   `src/app/page.tsx` with the metadata facts. Screenshot:
   [`2026-12-21-one-click-story-recorded.png`](screenshots/2026-12-21-one-click-story-recorded.png).
8. **Stop.** The card's Stop returned the top bar to `NO SESSION`, the status
   bar to `No session`, the card to `Start`, and the Session/Preview panels
   disappeared from the column. Screenshot:
   [`2026-12-21-one-click-stopped.png`](screenshots/2026-12-21-one-click-stopped.png).

## Limits

The check exercised the one-click path (choose → Start), the Customize launch
plan detail (no build prep for dev), session readiness, the preview panel and
Stop. It did not verify the manual `MANUAL COMMAND` tab flow, plan re-confirm
diffs, dependency DAGs or restart — those are covered by the UI test suite
(45 files, 321 tests) and the earlier live audits. The environment quirk above
means the blank-render variants are an artifact of the recreated harness, not
a claim about the product.
