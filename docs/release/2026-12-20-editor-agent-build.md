# Engine 0.1 post-baseline editor/agent build — 2026-12-20

> The later workspace focus, opt-in web, voice, API/OpenAPI and Quick Open
> increments are packaged in the
> [final branch build](2026-12-20-engine-0.1-final-build.md). This note remains
> the evidence for the `27b25f2` package and the code it shares with the final
> package.

Status: final local, unsigned Linux package build of the post-0.1 editor,
terminal, native agent, folder workspace and review/follow-up fixes. It is
**not a new approved Engine release version**: the package version remains
`0.1.0`, and Engine's own licence and AUR source decision remain open. Use the
source commit, artifact hashes and this note to identify the build. This
`27b25f2` build supersedes the earlier `b92d0a8` review-fix build and the
`5744cf0` build for the post-baseline work. The review-fix package details are
preserved in the
[archived `b92d0a8` build notes](2026-12-20-editor-agent-build-b92d0a8.md).

## Source and scope

- Branch `build/engine-0.1`, source commit `27b25f2`, built from the committed
  tree. The packages were built before this note and the final evidence commit;
  those later documentation files are not embedded in the packages.
- This round adds the native folder-picker **Open project → choose folder →
  Start** flow, Explorer folder creation/rename/delete, CodeMirror in-editor
  find, session-wide checkpoint restore with all-path preflight, held port
  reservations with cross-process locks and retry, atomic editor saves with
  ownership/mode preservation and hard-link refusal, no-replace renames, and
  PTY natural-exit/background-process cleanup beside the existing editor,
  terminal and native agent. The review fixes from `0d7919b`, `b92d0a8`,
  `5d65ebc` and the follow-up commits are included.
- The [final live-window check](../research/2026-12-20-editor-agent-final-live-check.md),
  [range review](../research/2026-12-20-post-0.1-range-review.md) and
  [agent-integration decision record](../research/2026-12-20-agent-integration-decisions.md)
  record the evidence and the final decisions on native tool calling, MCP/REA
  and A0 Lite ACP.

## Build and gates

- Built in Ubuntu 24.04.5 with Rust 1.100.1, Node.js 24.24.0 and system
  WebKitGTK 2.52.6, using `tauri build --ci --bundles deb,rpm,appimage,pacman`.
  The installed binary requires at most `GLIBC_2.39` (verified with `objdump
  -T`).
- Dependency changes from the previous build are the native dialog plugin
  (`tauri-plugin-dialog` 2.9 / `@tauri-apps/plugin-dialog` 2.9, with
  `tauri-plugin-fs`, `tauri-plugin` and `rfd`) and direct `nix`, `rustix` and
  `sysinfo` edges in the engine crates. The Rust graph now has **617**
  components, the production UI graph **309**, the JVM extension **19**, the
  OTel Java agent **64**, and the aggregate **1,013** recursively
  (617 + 309 + 19 + 64 + 4 nested root components). The BOMs were regenerated
  with cargo-cyclonedx 0.5.10 / npm and validated with the CycloneDX CLI
  0.33.1. The packaged aggregate BOM and notices match the repository; their
  SHA-256 values are
  `165c0f28d56f501f86afc4f2df2254465c3dca0c2996390b72b3e2cc234f864d` and
  `072eb4745c8712c4aaa51e8e1f98836d16f5f7dd5c13b3d9971838c346ccba19`.
- `cargo fmt --all -- --check`, `cargo test --workspace` and `cargo clippy
  --workspace --all-targets -- -D warnings` pass. The final UI gate passes 33
  test files / 215 tests, TypeScript check zero errors, lint zero errors (four
  pre-existing warnings) and the Vite production build (with the pre-existing
  >500 kB chunk warning). `cargo deny check` reports advisories, bans,
  licences and sources ok; both npm audits report 0 vulnerabilities.
- The packaged payload includes the CRLF-preserving editor, LineEndings and
  unsaved-buffer guards, PTY terminal, native agent, per-record and session-wide
  checkpoint restore, retention of agent history, accessible CSS motion, the
  native dialog capability and the `core:window:allow-destroy` capability
  required by the dirty-window close confirmation.

## Artifacts

Artifacts are in `target/post-0.1-bundle/2026-12-20-27b25f2/` (not published):

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `Engine_0.1.0_amd64.deb` | 49,404,206 | `c8b1d96daf2be32f329d72b95cf90f01b29b2e64cc866a246c04de06651f7bbb` |
| `Engine-0.1.0-1.x86_64.rpm` | 49,408,491 | `e104c6b57ddbcf2af3b79bd1976cf84452957bc9a7f79a42d1a6b7eeb83afd04` |
| `Engine_0.1.0_amd64.AppImage` | 124,893,688 | `a54ae99e489421cab31f4c026e3469e4ede4439cf7ad8677dafc23a3de81fbac` |
| `Engine_0.1.0_x86_64.tar.gz` (pacman source) | 49,403,162 | `dd20def02db5ed1f54c533cb0be986c8b661659f44f50c69aab185d7d4b6dc24` |

The directory also contains the generated `PKGBUILD` (SHA-256
`59bd000c46ab56b4b96a0ce9e66054f642f9424b893cd4c96e5e2079df000fd4`),
`.SRCINFO` (`0e0e595df93d77988551116dd4f23b8a223df18ce50c8e9a2c28b00a9bf380ca`),
`SHA256SUMS` and a local `README.md`. No `makepkg` package was rebuilt from
this pacman source.

Install the Debian package explicitly because the version equals the earlier
0.1.0 package:

```sh
sudo apt install --reinstall ./Engine_0.1.0_amd64.deb
```

## Clean-install verification

The dedicated Ubuntu 24.04.5 clean-install root filesystem had the previous
Engine package and its application data removed; the final `.deb` was then
installed with `apt-get -o APT::Sandbox::User=root install -y`. `dpkg-query`
reports `engine 0.1.0`, and the installed executable hash matches the payload
extracted from the final package
(`4493130ef6cc4fbbfdb96f2ae50e5381b01044364a8d7a44de14dd4f74e024a1`). The
packaged aggregate SBOM and notices match the repository byte for byte.

1. **First run was empty.** The project path, manual program, arguments and port
   fields showed empty values with example placeholders; the Story had no
   actions; no project, provider, saved plan or session was present
   ([final packaged first run](screenshots/engine-0.1-final-packaged-first-run.png)).
2. **Native folder picker and Start.** The packaged **Open project** button
   opened the GTK folder chooser. Browsing Home showed the bind-mounted test
   project; selecting it filled `/root/demo`, showed the separate **Start**
   button, and Start opened the project and reached Index ready
   ([selected path](screenshots/engine-0.1-final-packaged-folder-selected.png),
   [opened project](screenshots/engine-0.1-final-packaged-project-open.png)).
3. **Explorer folders.** In the packaged Editor, **New folder** created
   `src/final-pkg-folder` on disk and in the tree; the row pencil renamed it to
   `src/final-renamed`; the row trash opened the named confirmation and
   confirming removed it ([created folder](screenshots/engine-0.1-final-packaged-folder-created.png),
   [delete confirmation](screenshots/engine-0.1-final-packaged-folder-delete.png)).
4. **In-editor find in the light theme.** Opening `src/app.ts`, pressing Ctrl+F
   and typing `value` showed the find panel and match. This packaged run
   exposed that the light and contrast themes did not define the editor's
   raised-panel token; the first package left the panel dark on a light editor.
   The token was defined for both palettes in `27b25f2` and covered by
   `ui/src/theme.test.ts`. The rebuilt final package shows the light, readable
   find panel
   ([final packaged light-theme find](screenshots/engine-0.1-final-packaged-find-light.png)).
5. **Packaged agent approval and session restore.** A packaged run used the
   seeded agent fixture and a scripted local provider (not a real model). A new
   Build session approved one `write_file` call, then **Restore all changes**
   showed the fully visible confirmation and **Restore all** returned the file
   to its pre-session content, with **Restored 1 file to the state before this
   session.** ([approval](screenshots/engine-0.1-final-packaged-agent-approval.png),
   [restore confirmation](screenshots/engine-0.1-final-packaged-agent-restore-confirm.png),
   [restore result](screenshots/engine-0.1-final-packaged-agent-restore-done.png)).
6. **Other formats.** The final AppImage was extracted and launched under Xvfb
   with isolated first-run data and rendered the clean first run
   ([final AppImage launch](screenshots/engine-0.1-final-appimage.png)). The
   final RPM payload binary was extracted and overlaid on the installed runtime;
   it also launched with a clean first run
   ([final RPM payload launch](screenshots/engine-0.1-final-rpm.png)). All final
   packaged launches closed with exit code 0.
7. **Cleanup.** The test project and Engine application data were removed from
   the clean rootfs after the checks; the installed package remains. The
   scripted provider, project and test database were not part of any package.

The CRLF round-trip, unsaved-close-guard and other baseline packaged checks from
the earlier `b92d0a8` build are preserved in the archived build notes; their
code paths are unchanged by this follow-up and the automated suites pass. The
new and changed package paths above were rechecked on the final package.

## Boundaries

- These local packages are unsigned. No macOS signing/notarization, AUR
  publication, or clean-install on Fedora/Arch was performed. Engine's own
  licence remains undecided.
- No real-model run was performed; the local provider was scripted. Native
  provider tool calling, MCP/REA and an A0 Lite ACP runtime are not claimed;
  the position is recorded in the
  [agent-integration decision record](../research/2026-12-20-agent-integration-decisions.md).
- AppImage and RPM were checked for first-run launch; the full feature window
  checks above were performed on the installed `.deb`. Drag-and-drop file moves
  are not implemented (moves use the Explorer rename fields).
- The earlier `target/post-0.1-bundle/2026-12-20-5744cf0/` and
  `target/post-0.1-bundle/2026-12-20-b92d0a8/` builds are preserved. This
  `27b25f2` build supersedes them for the post-0.1 features and fixes.

## Later increments

This `27b25f2` package does not contain the work that landed after it:
workspace focus/onboarding/source navigation (`4b25105`), opt-in Obscura web
access (`78bbde8`), native agent voice (`6dc0384`), the native API workspace/
OpenAPI docs/keychain fix and Quick Open (`7847e00`), and the final voice
packaging adjustment (`3f8407e`). Their records are the
[workspace focus live check](../research/2026-12-20-workspace-focus-live-check.md),
the [agent web record](../research/2026-12-20-agent-web-obscura.md),
the [agent voice record](../research/2026-12-20-agent-voice.md),
the [API workspace record](../research/2026-12-20-api-workspace.md) and the
[Quick Open record](../research/2026-12-20-quick-open.md). They are now built
and verified in the [final branch build](2026-12-20-engine-0.1-final-build.md),
which supersedes `27b25f2` for these increments.

## Screenshots

- [Final packaged first run](screenshots/engine-0.1-final-packaged-first-run.png)
- [Final packaged folder path and Start](screenshots/engine-0.1-final-packaged-folder-selected.png)
- [Final packaged project open](screenshots/engine-0.1-final-packaged-project-open.png)
- [Final packaged folder created](screenshots/engine-0.1-final-packaged-folder-created.png)
- [Final packaged folder delete confirmation](screenshots/engine-0.1-final-packaged-folder-delete.png)
- [Final packaged light-theme find](screenshots/engine-0.1-final-packaged-find-light.png)
- [Final packaged agent approval](screenshots/engine-0.1-final-packaged-agent-approval.png)
- [Final packaged restore confirmation](screenshots/engine-0.1-final-packaged-agent-restore-confirm.png)
- [Final packaged restore result](screenshots/engine-0.1-final-packaged-agent-restore-done.png)
- [Final AppImage](screenshots/engine-0.1-final-appimage.png)
- [Final RPM payload](screenshots/engine-0.1-final-rpm.png)
