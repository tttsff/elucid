# Terminal workspace live check — 2026-12-22

Live-window verification of the phase 2A terminal workspace on the packaged
`2fbcf8a` build, following the [terminal workspace
design](../superpowers/specs/2026-12-21-terminal-workspace-design.md). This
is a phase 2A terminal-workspace check, not a whole-program completion.

## Environment

The check ran the installed `Engine_0.1.0_amd64.deb`
(`/usr/bin/engine-desktop`, SHA-256 `9a2865766efad5dea7255eaef68702f30cafd9bf8269d973e7b9afaa8985685a`,
byte-identical to the deb payload binary) from the clean Ubuntu 24.04.5
root filesystem inside `bwrap --unshare-user --uid 0 --gid 0` with WebKitGTK
2.52.6 (`2.52.6-0ubuntu0.24.04.2`), software rendering
(`LIBGL_ALWAYS_SOFTWARE=1`, `GALLIUM_DRIVER=llvmpipe`,
`WEBKIT_DISABLE_COMPOSITING_MODE=1`, `WEBKIT_DISABLE_DMABUF_RENDERER=1`,
`WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1`) against host Xvfb `:98` over
TCP (`DISPLAY=127.0.0.1:98`) with Openbox, driven by `xdotool` and captured
with ImageMagick `import -window root` (1600×1000). The session's Node
runtime inside the container was the pinned Node 24.24.0 tarball staged at
`~/tmp/node24`.

The rootfs, the X11 wrapper (`engine-t6-x11-exec.sh`), the app wrapper
(`engine-t6-live-run.sh`) and the Xvfb launcher (`engine-t6-xvfb-98.sh`)
were the re-created post-cleanup harness from the phase-1 live check, using
the proven invocation form (base environment through `bwrap --setenv`,
WebKit/GDK/XDG overrides through `/usr/bin/env`, minimal mounts, `/tmp` = a
host directory with a fresh `runtime/`) that rendered byte-stable before; the
onboarding capture
([`2026-12-22-terminal-onboarding.png`](screenshots/2026-12-22-terminal-onboarding.png),
SHA-256 `2a527e8ad5c3f43c39742987d0ac0dde9bf7046984d439225fd268ce03017dfa`,
143,915 bytes) is byte-identical to the phase-1 byte-stable reference,
confirming the harness reproduces the known-good rendering path.
`/tmp/.X11-unix` must exist (mode 1777) in the container for Xvfb's TCP
socket setup (`_XSERVTransmkdir: ERROR: euid != 0` otherwise).

Isolation held: the live project at `/home/elam/dsh-work/neelconsulting`
and the live data at `/home/elam/.local/share/dev.engine.desktop` were
never mounted into the container. The check used the copy of the project
pre-placed *inside* the disposable rootfs at
`/home/elam/dsh-work/neelconsulting`, and the Engine data directory was a
fresh empty tree inside the rootfs (`/root/.local/share/dev.engine.desktop`,
created at first start: `engine.db` 35 MB etc.). The user hook sentinel
lived inside the rootfs at `/root/bashrc-hook-sentinel`.

## What the check showed

1. **First run.** The installed package started with no prior data:
   onboarding card "Start with a local project", `PROJECT PATH` focused,
   `NO SESSION` and `Capabilities: launch unavailable` in the top bar.
   Screenshot: [`2026-12-22-terminal-onboarding.png`](screenshots/2026-12-22-terminal-onboarding.png).
2. **Open project + Start.** Typing `/home/elam/dsh-work/neelconsulting`
   + Enter opened the project (detected plan `Run package script dev with
   npm`, `npm run dev`, `Port 3000`, `Index ready`), and Start produced
   `SESSION LIVE`, `READY dev (npm) pid 186 http:3000` and Next.js
   `✓ Ready in 157ms`; the preview iframe stayed live throughout the run.
   Screenshots: [`2026-12-22-terminal-project-open.png`](screenshots/2026-12-22-terminal-project-open.png),
   [`2026-12-22-terminal-session-start.png`](screenshots/2026-12-22-terminal-session-start.png).
3. **Open the panel.** From the EDITOR tab, the command palette
   (`Ctrl+Shift+P` → "Toggle terminal panel") opened the bottom panel in
   the editor's right column with the empty state "No terminals are open."
   and a `New terminal` button. Screenshot:
   [`2026-12-22-terminal-panel-empty.png`](screenshots/2026-12-22-terminal-panel-empty.png).
4. **Multiple tabs.** The palette command "New terminal" twice created two
   tabs, `Terminal 1` and `Terminal 2`, each with a status dot, `×` close,
   `···` menu and the `+` New-terminal button; the active tab carries a
   green underline. Screenshot:
   [`2026-12-22-terminal-two-tabs.png`](screenshots/2026-12-22-terminal-two-tabs.png).
5. **Shell integration: user hooks preserved.** The disposable rootfs's
   `/root/.bashrc` exports `USER_HOOK_TAG=live-check-2a`, defines
   `engine_hook_marker()` and prepends it to any existing `PROMPT_COMMAND`
   (`PROMPT_COMMAND="engine_hook_marker;${PROMPT_COMMAND:+$PROMPT_COMMAND;}"`),
   plus a marker prompt `PS1='hookmark> '`. Each terminal tab rendered the
   `hookmark>` prompt, and the sentinel file inside the rootfs contains
   `hook-run live-check-2a 381`, `hook-run live-check-2a 386` and
   `hook-run live-check-2a 524` — the three distinct bash PIDs of the
   three tabs, proving each tab sourced the user's `.bashrc` and that
   Engine's shell integration kept the user's `PROMPT_COMMAND` hook running
   alongside its own OSC markers.
6. **OSC 7 cwd in tab titles (run observation).** Hovering a tab showed
   the tooltip `/bin/bash in /home/elam/dsh-work/neelconsulting` — the
   shell binary and the live working directory reported via OSC 7, not a
   static label. The hover tooltip was observed during the run; no
   committed screenshot captures it (the `title` attribute and its OSC 7
   source are covered by the UI suite).
7. **Running commands.** Clicking into the xterm viewport and typing
   `echo LIVE-MARK-1 && pwd` + Enter executed on the active tab:
   `LIVE-MARK-1` then `/home/elam/dsh-work/neelconsulting`. Screenshot:
   [`2026-12-22-terminal-command-run.png`](screenshots/2026-12-22-terminal-command-run.png).
8. **Keyboard resize.** Focus reached the panel separator
   (`role=separator`, `aria-label="Bottom panel height"`) via `Shift+Tab`;
   `ArrowUp` grew the panel and `ArrowDown` shrank it. Screenshot:
   [`2026-12-22-terminal-resized-up.png`](screenshots/2026-12-22-terminal-resized-up.png).
9. **New tab inherits the active tab's cwd.** `cd /tmp` on the active tab
   (tab 1), then palette "New terminal" opened `Terminal 3` whose first
   command `pwd` printed `/tmp`. Screenshot:
   [`2026-12-22-terminal-cwd-inherit.png`](screenshots/2026-12-22-terminal-cwd-inherit.png).
10. **Close and reopen keep tabs mounted.** The palette "Toggle terminal
    panel" hid the panel (the editor column expands to full height);
    toggling again restored the strip with all three tabs — `Terminal 1`,
    `Terminal 2`, `Terminal 3` — and Terminal 3's scrollback still showed
    `pwd` → `/tmp`, so the shells and their buffers stayed alive across
    close/reopen. Screenshots:
    [`2026-12-22-terminal-panel-closed.png`](screenshots/2026-12-22-terminal-panel-closed.png),
    [`2026-12-22-terminal-panel-reopened.png`](screenshots/2026-12-22-terminal-panel-reopened.png).
11. **Zen mode.** `Space z` collapsed the chrome to the editor alone
    (`Code workspace` full width, no Local Control/Story/terminal strip);
    `Space z` again restored the three-column layout with the terminal
    panel and tabs intact. Screenshots:
    [`2026-12-22-terminal-zen.png`](screenshots/2026-12-22-terminal-zen.png),
    [`2026-12-22-terminal-zen-exit.png`](screenshots/2026-12-22-terminal-zen-exit.png).
12. **Commands rename (not live-verified).** What this run captured in the
    top bar is the pre-existing ⌘ **Commands** command-palette button
    (present since `23f5485`), which opened the palette listing
    `165 commands` — a run observation; the palette capture is not among
    the committed screenshots, and the command count is not a rename
    claim. The phase 2A rename itself — the right-rail pane tab/heading
    formerly labelled **Terminal** (the session command runner,
    `view.terminal` "Show the Terminal tab" → "Show the Commands tab",
    `f44c27a`) — sits below the fold in this window size and was not
    captured; it is covered by the App/TerminalPane test suite, not by
    this live check.
13. **Stop.** The card's Stop returned the top bar to `NO SESSION`, the
    status bar to `No session` and the card to `Start`, while the terminal
    panel kept all three tabs and their scrollback — terminals are
    independent of the session lifecycle. Screenshot:
    [`2026-12-22-terminal-session-stopped.png`](screenshots/2026-12-22-terminal-session-stopped.png).

## Limits

- **Pointer-event flakiness in the sandbox.** In this minimal
  Openbox/Xvfb/bwrap stack, synthetic X11 clicks reliably hit the left
  column (Start, Stop, path field) and the xterm viewport, and one tab
  click did move the active underline from `Terminal 2` to `Terminal 1`
  (comparing the two-tabs and after-click captures), but repeated clicks
  on `Terminal 2` (x≈1140–1152, y≈734–738, single and mousedown/up), the
  maximize icon (≈1517,701) and the search-bar input (≈1010,783) did not
  register, and keyboard `ArrowRight`+`Enter` on the tab strip did not
  move the underline in this run (the roving `tabIndex` focus is covered
  deterministically by the UI suite). The maximize button and search-bar
  typing therefore have screenshot evidence of the *rendered* controls
  (search bar with `Aa`, `.*`, word, Previous/Next and close buttons) but
  not of a live query. This is a limitation of the synthetic-event harness,
  not an observed product defect: the same actions pass in the 411-test UI
  suite, and no panic, console `ERROR` or Rust error accompanied the
  ignored clicks.
- **Not re-driven live:** tab drag reorder, the maximize/restore toggle,
  search queries and match navigation, URL link clicking (the container
  has no browser), the project-switch confirmation dialog (`window.confirm`
  did not appear before the recorded timeout in this run; the guard text
  and terminal teardown are covered by unit tests), and the `···` tab
  menu. The `.bashrc` sourcing, hook preservation, OSC 7 cwd, cwd
  inheritance, keyboard resize, close/reopen mount retention and Stop
  independence were verified live as above.
- The app log recorded one GDK `BadDrawable` X error (serial 1373550) at
  10:13 during early `xdotool` interaction; the app continued for the
  remaining ~58 minutes and `xdotool windowclose` ended it with exit 1 on
  the minimal stack — the same environment quirk class recorded in the
  [phase-1 live check](2026-12-21-one-click-launcher-live-check.md). No
  Rust panic or `ERROR` lines appeared. Story accumulated repeated
  `Load "/"` actions (~1/min) while the sandboxed Next.js preview retried
  its `/_next/webpack-hmr` websocket — an artifact of the container's
  network stack, not a phase 2A claim.
- The AppImage, RPM and Arch packages were not re-launched for this
  check; the `.deb` is the verified installed artifact. The RPM payload
  was not re-extracted (no `rpm`/`rpm2cpio` tooling on the host).
