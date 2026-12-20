# Engine 0.1 post-baseline editor/agent review-fix build — 2026-12-20

> Historical review-fix build. The `27b25f2` post-baseline package is documented in the [main build notes](2026-12-20-editor-agent-build.md); the later final branch package is in the [final branch build notes](2026-12-20-engine-0.1-final-build.md).

Status: local, unsigned Linux package build of the post-0.1 editor, terminal,
agent and whole-app review fixes. It is **not a new approved Engine release
version**: the package version remains `0.1.0` and Engine's own licence and AUR
source decision remain open. Use the commit, artifact hashes and this note to
identify the build. The earlier `5744cf0` build remains under
`target/post-0.1-bundle/2026-12-20-5744cf0/`; this `b92d0a8` build supersedes
it for the review fixes.

## Review source

The range review is [documented separately](../research/2026-12-20-post-0.1-range-review.md).
Its code fixes are in `0d7919b` (editor, agent, retention and terminal
hardening) and `b92d0a8` (agent turn-lifecycle serialization). The review report
is the final review sign-off required by the post-0.1 plan. The packages below
were built from code at `b92d0a8`; the review report and this note were
committed after the package build and are not embedded in it.

## Source and build

- Branch `build/engine-0.1`, source commit `b92d0a8`, containing the editor,
  PTY terminal, native agent, approval/restore, motion and review fixes.
- Built in Ubuntu 24.04.5 with Rust 1.100.1, Node.js 24.24.0 and system
  WebKitGTK 2.52.6, using `tauri build --ci --bundles deb,rpm,appimage,pacman`.
  The installed binary requires at most `GLIBC_2.39` (verified with `objdump
  -T`).
- Dependency manifests and lockfiles did not change from the earlier validated
  post-baseline build. SBOM counts remain Rust 611, production UI 308, JVM
  extension 19, OTel Java agent 64 and aggregate 1,006 recursively. The
  packaged notices and aggregate SBOM match the repository byte for byte.
  `cargo deny check` (cargo-deny 0.22.3) reports advisories, bans, licences and
  sources ok; both npm audits report 0 vulnerabilities.
- The installed payload includes the CRLF-preserving editor, LineEndings and
  unsaved-buffer guards, PTY terminal, native agent, checkpoint restore,
  retention of agent history, accessible CSS motion and the
  `core:window:allow-destroy` capability required by the dirty-window close
  confirmation.

## Artifacts

Artifacts are in `target/post-0.1-bundle/2026-12-20-b92d0a8/` (not published):

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `Engine_0.1.0_amd64.deb` | 49,173,360 | `c3b80457e3341592f231fbd67845a5fb702e94b6ea18b2eef6ccd6d77e14dcbf` |
| `Engine-0.1.0-1.x86_64.rpm` | 49,176,608 | `57e35eb74fac436aad47a470df9b5e1ddacd259dfb0eed74c5c2b02ba474ef13` |
| `Engine_0.1.0_amd64.AppImage` | 124,717,560 | `d92604e8d03052d34a2498c8e793d21a777d9d954d104ba777a06536922afa75` |
| `Engine_0.1.0_x86_64.tar.gz` (pacman source) | 49,172,379 | `a72c85696f0e28e6afb6eacbe861f726b82db1bd7257623abe7a1bcc743912e6` |

The directory also contains the generated `PKGBUILD` (SHA-256
`c40a25fa1c17e158adfd76da522361c4f047759ca87384650ef971c7f6291bb8`),
`.SRCINFO` (`ada5f2d1c4fe3d1ff44773d33afc2adc0e74844c356d986542fc21f954a3a828`),
`SHA256SUMS` and a local `README.md`. No `makepkg` package was rebuilt from
this pacman source.

Install the Debian package explicitly because the version equals the earlier
0.1.0 package:

```sh
sudo apt install --reinstall ./Engine_0.1.0_amd64.deb
```

## Clean-install verification

The dedicated Ubuntu 24.04.5 clean-install root filesystem had the previous
Engine package and its application data removed; the new `.deb` was then
installed with `apt-get -o APT::Sandbox::User=root install -y --reinstall`.
`dpkg-query` reports `engine 0.1.0`, and the installed executable hash matches
the payload extracted from the new package.

1. **First run was empty.** The project path, manual program, arguments and port
   fields showed empty values with example placeholders; the Story had no
   actions; no project, provider, saved plan or session was present
   ([packaged first run](screenshots/engine-0.1-review-packaged-first-run.png)).
2. **CRLF round-trip.** A CRLF file opened as saved, was edited and saved, and
   `file` still reported CRLF terminators
   ([packaged CRLF editor](screenshots/engine-0.1-review-packaged-crlf.png)).
3. **Unsaved close guard.** With a dirty editor tab, Openbox Alt+F4 showed the
   “Closing Engine will discard them” confirmation
   ([packaged close confirmation](screenshots/engine-0.1-review-packaged-close.png)).
   **OK** closed the app with exit code 0; the packaged capability therefore
   contains the Tauri close-requested path and the `allow-destroy` permission.
   Cancel/keep-open was exercised in the debug build.
4. **Other formats.** The new AppImage was extracted and launched under Xvfb
   with isolated data and rendered the clean first run
   ([AppImage launch](screenshots/engine-0.1-review-appimage.png)). The RPM
   payload binary was extracted and overlaid on the installed runtime; it also
   launched with a clean first run
   ([RPM payload launch](screenshots/engine-0.1-review-rpm.png)). Both closed
   with exit code 0.
5. **Cleanup.** The test project and Engine application data were removed from
   the clean rootfs after the checks; the installed package remains. The
   scripted provider, project and test database were not part of any package.

The base editor file operations, terminal, agent approval/restore and source
history checks from the earlier post-baseline build remain in the repository
history. This build rechecked the review-changed packaged paths above and the
agent-write → open-editor refresh path in the matching debug build
([editor after agent write](../research/screenshots/2026-12-20-review-editor-after-agent-write.png));
the full Rust and UI suites cover the changed agent, editor and retention
logic.

## Screenshots

- [Packaged clean first run](screenshots/engine-0.1-review-packaged-first-run.png)
- [Packaged CRLF editor](screenshots/engine-0.1-review-packaged-crlf.png)
- [Packaged unsaved-close guard](screenshots/engine-0.1-review-packaged-close.png)
- [Review-fix AppImage launch](screenshots/engine-0.1-review-appimage.png)
- [Review-fix RPM payload launch](screenshots/engine-0.1-review-rpm.png)

## Known boundaries

- These local packages are unsigned. No macOS signing/notarization, AUR
  publication, or clean-install on Fedora/Arch was performed. Engine's own
  licence remains undecided.
- The earlier `target/release/bundle` artifacts are the 0.1 baseline; the
  post-baseline packages live under `target/post-0.1-bundle/`. The earlier
  `target/post-0.1-bundle/2026-12-20-5744cf0/` build is preserved for
  comparison with this review-fix build.
- Native agent is the local equivalent chosen after the
  [A0 Lite research](../research/2026-12-20-agent-zero-lite-and-rea.md); an
  optional A0 Lite ACP adapter remains backlog. MCP and real-provider tool
  calling are not implemented.
- The cross-process port probe/release race remains open; duplicate preferred
  ports in a plan are rejected and legacy manual plans are upgraded with
  readiness before they can run.
- Accepted low-severity file/terminal limitations (non-atomic overwrites,
  rename destination race, PTY session lifetime and hard-link containment) and
  the remaining test gaps are listed in the
  [range review](../research/2026-12-20-post-0.1-range-review.md).
- Real-model quality and native provider tool calling were not evaluated here.
