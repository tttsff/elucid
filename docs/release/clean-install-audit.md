# Clean-install and packaging verification — Engine 0.1.0 (2026-12-20)

This audit records the Linux package-manager install and lifecycle check for
the 2026-12-20 package checkpoint, the compatibility fixes it triggered, and
the package smoke checks. Later source fixes are not in that artifact; the
final package rebuild will repeat the clean-install check.
The final artifact list and hashes are in the
[release notes](2026-12-19-engine-0.1.md).

## Result

The final Ubuntu `.deb` was installed with `apt` in a fresh Ubuntu 24.04.5 root
filesystem and launched under X11. It opened a project, started and stopped a
manual process, closed with the process stopped, and closed again with a live
session. Both closes exited Engine, stopped the project process, removed its
listener and left the database healthy. The packaged AppImage launched and
rendered; the RPM payload's application binary launched and rendered after
being overlaid on the installed runtime layout. No Engine process or port 8787
listener remained after the checks.

## Final package baseline

- Built inside Ubuntu 24.04.5 (noble, amd64) rather than on the rolling host.
  The host build required `GLIBC_2.43` in `libm` and could not run on Ubuntu
  24.04's glibc 2.39. The final Ubuntu-built binary requires at most
  `GLIBC_2.39`.
- Tauri 2.13.1, Rust 1.100.1 and Node.js 24.24.0; system WebKitGTK 2.52.6 and
  GTK 3.24.41.
- Declared runtime dependencies:
  - `.deb`: `libc6 (>= 2.39)`, `ca-certificates`, `xdg-utils`,
    `libwebkit2gtk-4.1-0`, `libgtk-3-0`.
  - `.rpm`: `glibc >= 2.39`, `ca-certificates`, `xdg-utils`, plus the generated
    `libgtk-3.so.0()` and `libwebkit2gtk-4.1.so.0()` soname requirements.
  - Arch source/PKGBUILD: `ca-certificates`, `xdg-utils`, `webkit2gtk-4.1` and
    `gtk3`.
- The final `.deb` used for this audit is
  `Engine_0.1.0_amd64.deb`, SHA-256
  `762ecd9315b6d15ef768e77ccf73e471ef038d5a7ff07a887f247c9d97613333`.

## Harness

- Root filesystem: official Ubuntu 24.04.5 base tarball. Runtime and test
  packages were installed from the Ubuntu archive. The previous validation
  package was purged and all Engine data removed before the final `.deb` was
  installed with `apt-get install /root/Engine_0.1.0_amd64.deb`; no Engine
  configuration or user data remained.
- The filesystem runs in an unprivileged bubblewrap user namespace that exposes
  one UID/GID mapping. Two dependency maintainer-script targets (`staff` and
  `messagebus`) were mapped to that group during rootfs setup so the stock
  dependency packages could configure. The final Engine package itself was
  installed unmodified. This is a test-harness constraint, not an Engine
  package modification.
- Display: Xvfb 1600x1000x24 with Openbox, xdotool and ImageMagick. Engine ran
  with WebKitGTK's sandbox disabled and software rendering
  (`WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1`,
  `WEBKIT_DISABLE_COMPOSITING_MODE=1`, `WEBKIT_DISABLE_DMABUF_RENDERER=1`,
  `LIBGL_ALWAYS_SOFTWARE=1`). Network namespace and loopback port 8787 were
  shared with the test host.

## Lifecycle

1. `apt-get install` completed. `dpkg-query` reported `engine 0.1.0`; the
   installed resources matched the repository: both
   agent jars, the third-party notices, the aggregate CycloneDX SBOM and the
   OTel agent licence report.
2. The AppImage was launched with `APPIMAGE_EXTRACT_AND_RUN=1` under Xvfb and
   rendered the Engine window. The RPM payload was extracted with `rpm2cpio`;
   its `usr/bin/engine-desktop` binary was overlaid on the installed runtime
   layout and also rendered. The RPM's agent jars, notices and SBOM matched the
   repository byte for byte.
3. Engine launched and showed the first-run window. The empty project path
   field had keyboard focus. Typing `/work/demo` and pressing Enter opened the
   two-file test project, indexed by the bundled text provider.
4. Through the command palette, the manual Program was set to `python3` and
   the Arguments to `-m http.server 8787 --bind 127.0.0.1`. The project was
   started with "Start the manual run". The status bar showed `SESSION LIVE`,
   `http://127.0.0.1:8787/` returned HTTP 200, and the session row was stored.
5. "Stop the current session" returned the interface to `NO SESSION`; the
   listener closed on the first probe and the saved session row was marked
   `stopped`.
6. The window was closed. Engine exited, the window disappeared, port 8787
   stayed closed, and `PRAGMA integrity_check` returned `ok`.
7. The app was relaunched with the same data directory. It started normally.
   The project was opened again, a manual session was started, and the window
   was closed **while the session was live**. Engine exited, the project
   listener closed, no Engine window remained, and the session row was marked
   `stopped` with a finish timestamp. `PRAGMA integrity_check` again returned
   `ok`. The persisted data included one project, one saved manual run plan
   and the completed test sessions.
8. In the final state no Engine window, Engine process or port 8787 listener
   remained.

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
  AUR publication. The AppImage and RPM checks verify their final payloads
  launch and render; the `.deb` carries the full worked lifecycle.
- The final Linux artifacts are not code-signed; signing credentials are an
  external release dependency. The Arch PKGBUILD still needs Engine's chosen
  licence and a public source URL before AUR publication.
