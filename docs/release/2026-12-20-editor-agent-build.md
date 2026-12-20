# Engine 0.1 post-baseline editor/agent build — 2026-12-20

Status: local, unsigned Linux package build of the post-0.1 editor/terminal/
agent work. It is **not a new approved Engine release version**: the package
version remains `0.1.0` and Engine's own licence and AUR source decision remain
open. Use the commit, artifact hashes and this note to identify the build.

## Source and build

- Branch `build/engine-0.1`, source commit `5744cf0`, containing the editor,
  PTY terminal, native agent, approval/restore, motion and review-hardening
  increments, plus refreshed SBOMs and notices.
- Built in Ubuntu 24.04.5 with Rust 1.100.1, Node.js 24.24.0 and system
  WebKitGTK 2.52.6, using `tauri build --ci --bundles deb,rpm,appimage,pacman`.
  The application binary requires at most `GLIBC_2.39`.
- SBOMs: Rust 611 components, production UI 308, JVM extension 19, OTel Java
  agent 64, aggregate 1,006 recursively. All four were validated with
  CycloneDX CLI 0.33.1. `cargo-deny` (advisories, bans, licences, sources) and
  both npm audits passed.
- The installed payload includes CodeMirror, xterm.js, PTY support, the native
  agent, the recovery/restore commands and the accessible CSS motion system.
  The packaged notices and aggregate SBOM match the repository byte for byte.

## Artifacts

Artifacts are in `target/post-0.1-bundle/2026-12-20-5744cf0/` (not published):

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `Engine_0.1.0_amd64.deb` | 49,162,788 | `a9f19b109c6ad86cf32ed5a02b16ffe27f06c0a8f7ea54b4ac9faa28294defe1` |
| `Engine-0.1.0-1.x86_64.rpm` | 49,165,759 | `8b6e92e34a3152c8b48a7708e7945dac2dcf46be84acd4ab7e3cac0459abbf4f` |
| `Engine_0.1.0_amd64.AppImage` | 124,701,176 | `6fc3fa4d30fa10d0d42b1bf228874d71c52bb70fc3bb8ee81e553c05217fa592` |
| `Engine_0.1.0_x86_64.tar.gz` (pacman source) | 49,161,695 | `30aebb3b6439ae46619eee98e5692f2543a577cbfef9a016e8e498212291bf87` |

The directory also contains the generated `PKGBUILD`, `.SRCINFO`, `SHA256SUMS`
and build README. No `makepkg` package was rebuilt from this newer pacman
source; the earlier baseline has a local `.pkg.tar.zst`.

Install the Debian package explicitly because the version equals the earlier
0.1.0 package:

```sh
sudo apt install --reinstall ./Engine_0.1.0_amd64.deb
```

## Clean-install verification

The existing Engine package and `/root/.local/share/dev.engine.desktop` data were
removed from the dedicated Ubuntu 24.04.5 clean-install root filesystem, then
the new `.deb` was installed with `apt`. `dpkg-query` reports `engine 0.1.0`.

1. **First run was empty.** The project path, manual program, arguments and port
   fields showed empty values with example placeholders; the Story had no
   actions; no project, provider, saved plan or session was present. The Agent
   tab showed “No AI provider is configured” before any test provider was
   created.
2. **Editor.** In `/work/demo-post0.1`, the packaged Editor created
   `src/packaged.ts`, renamed it to `src/packaged-renamed.ts`, and deleted it
   after confirmation. The explorer and tabs followed the changes.
3. **Terminal.** The packaged Terminal opened `/bin/bash` in the project root;
   `printf 'PACKAGED_TERMINAL_OK\n'` produced `PACKAGED_TERMINAL_OK` in the
   xterm surface.
4. **Agent and restore.** A local scripted provider (test-only, inserted into
   the clean rootfs database) returned a `write_file` tool call. The packaged UI
   showed the diff and awaited approval; after **Approve**, `src/app.js` changed
   to `console.log('agent live update')`, and the database contained four
   messages and one file-change record. **Restore** then returned the file to
   `console.log('packaged fixture')` and added a restore record. The database
   passed `PRAGMA integrity_check` after closing the app.
5. **Other formats.** The AppImage launched under Xvfb with isolated data and
   rendered the new workspace. The RPM payload binary was extracted and
   overlaid on the installed runtime; it also launched and rendered. The
   packaged first-run state stayed isolated from the host's original 0.1 data.

The test rootfs used the same single-UID bubblewrap/APT harness and software
rendering flags as the earlier clean-install audit. The test provider and
project were created only after the empty first-run check and are not part of
the package. The clean rootfs's Engine application data and test project were
removed after the verification; the installed package remains.

## Screenshots

- [Empty packaged first run](screenshots/engine-0.1-post0.1-first-run.png)
- [Packaged Editor with a file created](screenshots/engine-0.1-post0.1-editor-file.png)
- [Packaged terminal output](screenshots/engine-0.1-post0.1-terminal.png)
- [Packaged Agent with no provider](screenshots/engine-0.1-post0.1-agent-no-provider.png)
- [Packaged Agent approval card](screenshots/engine-0.1-post0.1-agent-approval.png)
- [Packaged checkpoint restored](screenshots/engine-0.1-post0.1-agent-restored.png)
- [AppImage launch](screenshots/engine-0.1-post0.1-appimage.png)
- [RPM payload launch](screenshots/engine-0.1-post0.1-rpm.png)

## Known boundaries

- The original `target/release/bundle` artifacts remain the earlier 0.1
  baseline packages; only `target/post-0.1-bundle/2026-12-20-5744cf0/` contains
  this build.
- No package-manager install was repeated for the `.rpm`; only its payload
  binary was launched. No macOS signing/notarization, AUR publication or
  clean-install on Fedora/Arch was performed. Engine's own licence remains
  undecided.
- The native agent is the local equivalent chosen after the
  [A0 Lite research](../research/2026-12-20-agent-zero-lite-and-rea.md); an
  optional A0 Lite ACP adapter is still backlog.
- The whole-app interactive review is not fully signed off. The cross-process
  port probe race remains open; duplicate preferred ports in a plan are
  rejected, and legacy manual plans are upgraded with readiness before they
  can run.
- Real-model quality and native provider tool calling were not evaluated here.
