# Clean-install and packaging verification — Engine 0.1.0 (2026-12-20)

This audit records the Linux package-manager install and lifecycle check for the
baseline 2026-12-20 Engine 0.1 package build (post-review source through code
commit `0fcdcec` with refreshed release SBOMs), the compatibility fixes
established in the earlier fresh-rootfs pass, and the repeated package smoke
checks. Later source changes require another rebuild and repeat of this check.
The artifact list and hashes are in the
[release notes](2026-12-19-engine-0.1.md). The later post-baseline
editor/agent rebuild has its own clean-install record in the
[post-baseline build notes](2026-12-20-editor-agent-build.md), and the final
branch package has its own in the
[final branch build notes](2026-12-20-engine-0.1-final-build.md).

## Result

The current Ubuntu `.deb` was installed with `apt` in the dedicated Ubuntu
24.04.5 clean-install root filesystem after the previous Engine package and all
Engine data were removed. It launched under X11, opened a project, started and
stopped a manual process, closed with the process stopped, and then closed while
a live session was running. Both closes exited Engine, stopped the project
process, removed its listener and left the database healthy. The current
AppImage and RPM payload binary also launched and rendered. No Engine process
or port 8787 listener remained after the checks. The recheck exposed no new
package-level issue.

## Current package baseline

- Built inside Ubuntu 24.04.5 (noble, amd64) rather than on the rolling host.
  The earlier host build required `GLIBC_2.43` in `libm` and could not run on
  Ubuntu 24.04's glibc 2.39. The current binary requires at most `GLIBC_2.39`.
- Tauri 2.13.1, Rust 1.100.1 and Node.js 24.24.0; system WebKitGTK 2.52.6 and
  GTK 3.24.41.
- Declared runtime dependencies:
  - `.deb`: `libc6 (>= 2.39)`, `ca-certificates`, `xdg-utils`,
    `libwebkit2gtk-4.1-0`, `libgtk-3-0`.
  - `.rpm`: `glibc >= 2.39`, `ca-certificates`, `xdg-utils`, plus the generated
    `libgtk-3.so.0()` and `libwebkit2gtk-4.1.so.0()` soname requirements.
  - Arch source/PKGBUILD: `ca-certificates`, `xdg-utils`, `webkit2gtk-4.1` and
    `gtk3`.
- The current `.deb` used for this recheck is `Engine_0.1.0_amd64.deb`,
  SHA-256
  `b301b484933d96c71685988c703ba89f7d2e6fbcafd40d862c256a27b2d55ff5`.
- The Rust and aggregate release SBOMs were regenerated for this build; the
  component counts remain 601 for the Rust BOM and 957 recursively for the
  aggregate.

## Harness

- Root filesystem: the dedicated Ubuntu 24.04.5 root filesystem originally
  provisioned from the official base tarball and used for the earlier fresh
  clean-install pass; runtime and test packages were installed from the Ubuntu
  archive. Before this recheck the previous Engine package was purged and all
  Engine data removed; the `.deb` was then installed with
  `apt-get -o APT::Sandbox::User=root install /root/Engine_0.1.0_amd64.deb`.
  The single-ID user namespace cannot switch to apt's `_apt` user, so that
  harness-only apt option was required; the Engine package itself was installed
  unmodified.
- The filesystem runs in an unprivileged bubblewrap user namespace that exposes
  one UID/GID mapping. Two dependency maintainer-script targets (`staff` and
  `messagebus`) were mapped to that group during rootfs setup so the stock
  dependency packages could configure. This is a test-harness constraint, not
  an Engine package modification.
- Display: Xvfb 1600x1000x24 with Openbox, xdotool and ImageMagick. Engine ran
  with WebKitGTK's sandbox disabled and software rendering
  (`WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1`,
  `WEBKIT_DISABLE_COMPOSITING_MODE=1`, `WEBKIT_DISABLE_DMABUF_RENDERER=1`,
  `LIBGL_ALWAYS_SOFTWARE=1`; the AppImage and RPM runs also used
  `GALLIUM_DRIVER=llvmpipe`). Network namespace and loopback port 8787 were
  shared with the test host. The project was `/work/demo` with two files
  (`README.md` and `sample.js`); no host project directory was bound.

## Lifecycle

1. `apt-get install` completed. `dpkg-query` reported `engine 0.1.0`; the
   installed resources matched the repository: both agent jars, the
   third-party notices, the aggregate CycloneDX SBOM and the OTel agent
   licence report.
2. The current AppImage was launched with `APPIMAGE_EXTRACT_AND_RUN=1` under
   Xvfb and rendered the Engine window. The current RPM payload's
   `usr/bin/engine-desktop` binary was overlaid on the installed runtime layout
   and also rendered. Both packaged first-run screens showed Engine 0.1.
3. Engine launched and showed the first-run window. The empty project path
   field had keyboard focus. Typing `/work/demo` and pressing Enter opened the
   two-file test project; the index showed 2 files, 5 UCM nodes and 3 edges.
4. Through the command palette's dynamic Field commands, the manual Program
   was set to `python3` and the Arguments to
   `-m http.server 8787 --bind 127.0.0.1`. "Start the manual run" started the
   session; the status bar showed `SESSION LIVE`, the loopback URL returned
   HTTP 200, and the session row was stored.
5. "Stop the current session" returned the interface to `NO SESSION`; the
   listener closed on the first probe and the saved session row was marked
   `stopped`.
6. The window was closed. Engine exited, the window disappeared, port 8787
   stayed closed, and `PRAGMA integrity_check` returned `ok`.
7. The app was relaunched with the same data directory. The project was opened
   again, the manual program and arguments were entered again, and a manual
   session was started. The window was closed **while the session was live**.
   Engine exited, no Engine window remained, port 8787 closed, and both
   stored sessions were `stopped` with finish timestamps. `PRAGMA
   integrity_check` again returned `ok`; the persisted data contained one
   project, one saved manual run plan, two stopped sessions and no actions or
   steps (the manual Python server was not instrumented).
8. In the final state no Engine window, Engine process, port 8787 listener,
   Xvfb or Openbox process remained.

The only normal-run log message was the expected missing AT-SPI bus warning
under Xvfb. Window close produced GTK/GLib teardown warnings from the WebKit
view; despite those messages, the process exited, the window disappeared, the
project listener closed and the session was recorded as stopped. They are
recorded here as a headless-environment teardown observation.

## Findings fixed because of this audit

- The host-built `.deb`/`.rpm`/AppImage carried `GLIBC_2.43` requirements from
  the rolling host's `libm`; Ubuntu 24.04's glibc 2.39 cannot load them. The
  final bundles were rebuilt in Ubuntu 24.04.5. The `.deb` now declares
  `libc6 (>= 2.39)` and the `.rpm` declares `glibc >= 2.39`.
- A minimal Ubuntu install without `ca-certificates` let Engine start but made
  its evidence HTTP client fail with `builder error`, because the HTTP client
  built with rustls could not load a system trust store. The package now
  declares `ca-certificates`.
- The package's browser-opening path needs `xdg-open`, so `xdg-utils` is now a
  declared dependency. The Arch PKGBUILD also declares both packages.

## Evidence images

- [First run](screenshots/engine-0.1-clean-install-first-run.png)
- [Project opened](screenshots/engine-0.1-clean-install-project.png)
- [Manual session live](screenshots/engine-0.1-clean-install-session.png)
- [Session stopped](screenshots/engine-0.1-clean-install-stopped.png)

## Boundaries

- This run verifies the `.deb` clean install on Ubuntu 24.04 under X11. It does
  not claim a packaged Fedora install, a macOS clean install, Apple signing, or
  AUR publication. The AppImage and RPM checks verify their current payloads
  launch and render; the `.deb` carries the full worked lifecycle.
- The current Linux artifacts are not code-signed; signing credentials are an
  external release dependency. The Arch PKGBUILD still needs Engine's chosen
  licence and a public source URL before AUR publication.
